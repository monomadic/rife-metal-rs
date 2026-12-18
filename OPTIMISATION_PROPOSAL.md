# Proposal: fused stage kernels for the RIFE Metal runtime

Status: proposal, not started. Written 2026-12-18.

## Summary

At 1920×1080, HQ tier, the runtime spends about 80–90 ms on each generated
frame. Only about 10–15 ms of that is convolution arithmetic. Most of the rest
is MPSGraph moving full-resolution tensors around inside each network stage:
concatenating the stage inputs, running the transposed output convolution, and
the pixel shuffle and slicing that follow it. Small Metal kernels between
stages take another ~12 ms.

This proposal keeps MPSGraph for the convolution cores, where it reaches about
6.5 TFLOPS. It replaces the full-resolution plumbing around them with
purpose-written Metal kernels, compiled from source at runtime the way
metal-bridge already compiles its kernels. The target is 1080p HQ at 25–35 ms
per generated frame, about 2.5–3× today's speed. That figure is an estimate
from the profile below, not a measurement. Task 1 exists to test it cheaply
before the larger work starts.

The current graph path stays in the runtime as the reference implementation.
Fusing will change floating-point rounding, so the new path is validated
against the reference by tolerance and by interpolation quality, not by bit
equality. See [Validation](#validation).

## Evidence

### Method

Measured on 2026-12-17 on an Apple M4 Pro (macOS 26.5) at runtime commit
`94c676c`. The method was an instrumented copy of `runtime/` outside the
repository:

- **Per-section times:** each section's command buffer was committed and waited
  on, and the time recorded from the end of the previous section. The CPU
  encode time is included and is small: about 1.2 ms per frame for all stages
  together.
- **Sub-graphs:** stage 4 was rebuilt one piece at a time with
  `graph::Builder`, and each prefix was timed as its own executable. There
  were 20 runs per piece after 3 warmups.
- **Convolution cores:** the 8-convolution core of blocks 0, 3 and 4 was timed
  alone at its working resolution.
- **Inputs:** synthetic frames, which is enough for timing. The model's cost
  does not depend on content.

A video player (Switchblade) was using about 95% CPU throughout, so absolute
times are inflated. The proportions were stable across repeated runs. Task 0
repeats the measurement on an idle machine, with a Metal System Trace.

### Per-frame breakdown, 1080p HQ, one phase, streaming reuse

| Section | Time | Notes |
|---|---:|---|
| CPU: RGB16 → BGRA8, pad, crop, BGRA8 → RGB16 | ~2–3 ms | Negligible |
| Prep: BGRA → RGB, head encoder, buffer → texture copies | ~5 ms | Head graph ~3.5 ms |
| Stage 0 graph (scale 16, 192 ch) | ~8.6 ms | ~1 ms of it is convolution |
| Stage 1 graph (scale 8, 128 ch) | ~12.4 ms | |
| Stage 2 graph (scale 4, 96 ch) | ~14.2 ms | |
| Stage 3 graph (scale 2, 64 ch) | ~18.3 ms | |
| Stage 4 graph (scale 1, 32 ch) | ~22.4 ms | |
| Flow/mask accumulate (stages 1–4) | ~3.3 ms | Separate graph or kernel per stage |
| Warps and texture/buffer copies (stages 0–3) | ~7.7 ms | 2 sides × (image warp, feature warp) |
| Final full-resolution warp and blend | ~1.3 ms | |
| **Total** | **~85–89 ms** | |

### Inside one stage (stage 4, built up piece by piece)

| Graph ends after | Cumulative | Increment |
|---|---:|---:|
| Concatenate 8 NHWC inputs (3+3+4+4+1+1+8+4 ch) into 28 ch at 1920×1088 | 13.8–14.9 ms | **~14 ms** |
| + `conv0` (two stride-2 3×3 convolutions with leaky ReLU) | 17.0–18.0 ms | ~3 ms |
| + 8 convblocks (conv, ×β, + residual, leaky) | 21.8–21.9 ms | ~4 ms |
| + `lastconv` (4×4 stride-2 transposed convolution, 32 → 52 ch) | 28.0–29.2 ms | ~6–7 ms |
| + pixel shuffle to 1920×1088×13 | 29.1–30.7 ms | ~1.4 ms |
| + slice into flow (4), mask (1) and feature (8) outputs | 32.3–33.7 ms | ~3 ms |

### Convolution cores timed alone

| Block | Working size | 8 convolutions | Throughput |
|---|---|---:|---:|
| block4 | 480×272×32 | 2.9–3.0 ms | 6.5 TFLOPS |
| block3 | 240×136×64 | 2.4–3.1 ms | 6.2–8.1 TFLOPS |
| block0 | 30×17×192 | 0.7–1.1 ms | 2.5–4.1 TFLOPS |

Adding the β-multiply, residual add and leaky ReLU to the core costs nothing
measurable, because MPSGraph fuses them. The arithmetic for the whole network
is about 60 GFLOP per generated frame. That would take about 10–15 ms at the
throughput above.

### What the evidence says

1. The concatenate is the single largest cost. It writes about 117 MB at full
   resolution in about 14 ms, roughly ten times what memory bandwidth needs. A
   likely cause is MPSGraph's handling of odd channel counts in NHWC (layout
   conversion, or unaligned channel packing), but this is an inference: the
   op-level cause has not been confirmed. Every stage pays this cost. In
   stages 0–3, a bilinear resize of the 28-channel tensor (and of the flow)
   follows the concatenate.
2. The transposed convolution, shuffle and slices cost about 11 ms of stage
   4's ~33 ms, for very little arithmetic.
3. The warp step for each stage runs as 2 sides × 4 dispatches, each going
   through a texture and copying back to a buffer.
4. The convolution cores are not the bottleneck. Replacing them with custom
   kernels is not proposed.

## Current pipeline, for reference

For each new frame, `Engine::push_inner` does the following:

1. **Prep.**
   - `rifeBGRAToRGB` converts the frame. At lower tiers,
     `rifeBGRADownsampleToRGB` also runs.
   - The head graph runs: `encode.cnn0..3`, producing 4-channel features at
     the internal resolution.
   - Buffers are copied into `RGBA16Float` textures for the warps
     (`rifeRGBBufToRGBATex`, `rife4ChBufToRGBATex`).
2. **For each phase, for each stage `i` in `scale_list` = `[16, 8, 4, 2, 1]`:**
   - **Stage 0 inputs:** `cat(a, b, f0, f1, t)`, 15 channels.
   - **Stage 1–4 inputs:** `cat(warped0, warped1, wf0, wf1, t, mask, feat8)`,
     24 channels. The flow (4 channels) is concatenated after the resize.
   - **The block** (`graph::Builder::block`) runs these steps:
     - If the scale is not 1, resize the input and the flow (with ×1/s on the
       flow).
     - `conv0.0` and `conv0.1`: stride 2, leaky ReLU.
     - 8 convblocks.
     - `lastconv`: transposed convolution.
     - Pixel shuffle.
     - Resize ×s, with flow ×s.
     - Slice into flow, mask and feat.
   - **Accumulate:** stages 1–4 add to `flow` and `mask`. This is MPSGraph
     `addition`, or `rifeAccumulateFlowMaskRNA` when the tier's scale is ≤ 0.5.
     That kernel exists to reproduce the reference rounding.
   - **Warps:** for stages 0–3, `rifeFlowSplit`, then for each side
     `rifeBackwardWarp` → `rifeRGBATexToRGBBuf` and
     `rifeBackwardWarp` → `rifeRGBATexTo4ChBuf`.
3. **Final.** `rifeFlowSplit` (or `rifeFlowUpsampleSplit`), then
   `rifeBackwardWarpToBuffer` × 2, then `rifeBlendAndPack` (or
   `rifeBlendUpsampleMaskAndPack`).

The weights are RIFE 4.26 f16, with block channels `[192, 128, 96, 64, 32]`.
`conv0.0` takes 15 input channels in block 0 and 28 in blocks 1–4. Every
`lastconv` produces 52 channels, which become 13 after the shuffle.

## Design

### Principles

- **Keep MPSGraph for the convolutions.** It reaches 6.5 TFLOPS on the cores.
  The new kernels handle what MPSGraph does badly: wide concatenates, layout
  changes, resizes, shuffles, slices and elementwise accumulation at full
  resolution.
- **Kernels from source.** Kernel sources live in `runtime/src/kernels/*.metal`
  and are compiled at `Engine::open` with
  `newLibraryWithSource_options_error`, the same mechanism as metal-bridge's
  `kernel.rs`. This adds no Xcode toolchain step to `prepare.sh`. The
  precompiled `default.metallib` from cinemore stays for the reference path
  until Task 7.
- **Two backends.** `Backend::Graph` is today's path, kept unchanged as the
  oracle. `Backend::Fused` is the new path. It is selected at `Pair::open` or
  `Engine::new` (and `RIFE_METAL_BACKEND` for tests), and defaults to `Graph`
  until Task 6 signs off.
- **Measure before building.** Each task has a timing gate. If a task's
  measured gain is under half its estimate, stop and reassess before the next
  task.
- **Phase batching is unchanged.** Features are still cached per frame, and
  phases are still submitted together.

### Target data layout

- **Stage inputs** become one contiguous buffer per stage at the stage's
  working input resolution (`iw/s × ih/s`). Channels are padded to a multiple
  of 4 or 8: 15 → 16 for stage 0, 28 → 32 for stages 1–4. The matching
  `conv0.0` weight input channels are zero-padded once at load, so the result
  is unchanged up to rounding.
- **Stage outputs** (flow 4, mask 1, feat 8) are written by the fused output
  kernel at full internal resolution. They go straight into the accumulated
  flow and mask buffers and the next stage's `feat` buffer, with no slice
  outputs in between.
- **Warp sources** stay as buffers instead of being copied into textures.
  Sampling is manual bilinear from buffers, to keep the reference's clamping
  and coordinate conventions.

## Tasks

The tasks are in dependency order. Estimates are working days for one person
familiar with Metal. The "gate" is what has to be true before moving on.

### Task 0: Profiling harness and clean baseline (1 day)

- Add `runtime/examples/profile.rs`, behind a `profile` cargo feature so the
  production build carries no timing code.
  - It opens a `Pair` at a given size and tier and warms up.
  - It reports steady-state wall time per generated frame, and the
    per-section time described under Method.
  - Sections are delimited by an opt-in `Gpu::mark(cb, label)` that commits,
    waits and records. When profiling is off, it is a no-op.
- Add `runtime/examples/stagebreak.rs`: the piece-by-piece stage builder from
  the Evidence section, parameterised by stage index.
- Run on an idle machine, with no video playback and Low Power Mode off, at
  1080p and 4K, for HQ, balanced and fast. Record the results in
  `PROFILE.md`.
- Capture one Metal System Trace of a 1080p HQ frame
  (`xcrun xctrace record --template 'Metal System Trace'`). From it, record the
  kernel names and durations that MPSGraph emits for the concatenate and
  `lastconv`, so the cause of the slow concatenate is observed rather than
  inferred.
- **Gate:** the idle-machine baseline is recorded, and the trace shows what
  the concatenate actually executes.

### Task 1: Spike, an aligned stage input for one stage (1–2 days)

This is the cheapest test of the main hypothesis.

- Write `stage_gather`, a kernel for stage 4 (scale 1). For each output pixel,
  it reads the 8 source buffers (`warped0`, `warped1`, `wf0`, `wf1`, `t`,
  `mask`, `feat8`, `flow`) and writes one 32-channel f16 pixel to a contiguous
  NHWC buffer, in the exact channel order of today's `cat`, with zeros in
  channels 28–31.
- Build a variant stage graph whose input is that single 32-channel tensor.
  Its `conv0.0` weights are zero-padded from 28 to 32 input channels.
- Time gather + graph against today's stage 4 graph. Compare the outputs (flow,
  mask, feat) element by element against the reference.
- **Gate:** stage 4 drops by at least 8 ms, and the outputs stay within the
  tolerances under Validation.
- **If it fails:** if the 32-channel input to MPSGraph's `conv0.0` is itself
  slow, move `conv0.0` into the gather kernel instead. That means a direct 3×3
  stride-2 convolution, 28 → c/2 channels, plus leaky ReLU, at about 2 GMAC at
  scale 1, writing at the half resolution the next convolution expects. This
  becomes Task 2b.

### Task 2: Fused stage input for every stage (2–3 days)

- Generalise `stage_gather` to all five stages.
  - Stage 0 uses 15 → 16 channels. Stages 1–4 use 28 → 32.
  - For scale > 1, the bilinear resize (MPSGraph `Bilinear`,
    `centerResult = true`, `alignCorners = false`, NHWC) happens inside the
    gather. The kernel samples the full-resolution sources directly at the
    stage's input resolution and writes only `iw/s × ih/s` pixels.
  - The flow channels are scaled by `1/s` during gathering, matching
    `block()`.
- Remove the `cat` and the input `resize` from `graph::stage` for the fused
  backend.
- Pad `conv0.0` weights at load, in `weights.rs`, or in a fused-backend
  constant builder.
- **Task 2b, only if Task 1 called for it:** implement `conv0.0` directly in
  the gather.
- **Gate:** all five stages together save at least 30 ms per 1080p HQ frame,
  within tolerance.

### Task 3: Fused stage output (3–4 days)

Replace `lastconv` (transposed convolution), shuffle, resize ×s, flow ×s,
slice and the separate accumulate with one kernel, `stage_scatter`.

- **Graph change:** the stage graph ends after the convblocks and outputs the
  `c`-channel tensor at `iw/(4s) × ih/(4s)`.
- **Kernel:** `stage_scatter` computes the 4×4 stride-2 transposed convolution
  (c → 52 channels) and bias.
  - It applies the 2× pixel shuffle in its index arithmetic, so it writes
    13-channel pixels at `iw/s × ih/s` without materialising the 52-channel
    tensor.
  - When s > 1, it bilinearly upsamples to full internal resolution.
  - It then writes the outputs:
    - flow: scaled by s, and either written (stage 0) or added to
      `flow[acc]` (stages 1–4),
    - mask: written, or added to `mask[acc]`,
    - feat8: written to the next stage's `feat` buffer.
  - The accumulate must honour the tier's rounding mode. Today
    `rifeAccumulateFlowMaskRNA` reproduces round-to-nearest-away at scale
    ≤ 0.5. Either keep that mode as an option, or accept the tolerance and
    record it.
- **Alternative if the transposed convolution is too slow by hand:** keep
  `lastconv` in MPSGraph, outputting 52 channels at `iw/(2s)`, and fuse only
  shuffle, resize, scale, slice and accumulate into the kernel. Compare both
  with the Task 0 harness and keep the faster one.
- **Gate:** at least 8 ms saved per 1080p HQ frame beyond Task 2, within
  tolerance.

### Task 4: Fused warps (2 days)

- Replace the per-stage sequence of `rifeFlowSplit`, then for each side
  `rifeBackwardWarp` and `rifeRGBATexToRGBBuf`, `rifeBackwardWarp` and
  `rifeRGBATexTo4ChBuf`, with one `stage_warp` kernel. It reads `flow[acc]`
  and the source image and feature buffers for both sides, and writes
  `warped0/1` and `wf0/1` in one dispatch.
  - It uses manual bilinear sampling with the reference's edge clamping and
    texel-centre convention. Read the cinemore shader source at the pinned
    commit before writing it.
- Drop the prep copies into textures (`rifeRGBBufToRGBATex` ×2,
  `rife4ChBufToRGBATex`), since nothing samples textures any more.
- **Optional, decided by measurement:** fold the warp into Task 2's
  `stage_gather`, sampling warped values directly at the stage's input
  resolution. This saves a full-resolution write and read per stage, but
  changes numerics more, because warp-then-resize becomes a single resample.
  Treat it as a separate, flagged experiment.
- **Gate:** warps and prep copies drop from about 9 ms to under 3 ms per 1080p
  HQ frame.

### Task 5: Final warp, blend and input conversion (1 day)

- Fuse `rifeFlowSplit` or `rifeFlowUpsampleSplit`, the two
  `rifeBackwardWarpToBuffer` calls and the blend into one kernel that writes
  the output frame.
- Merge `rifeBGRAToRGB` and `rifeBGRADownsampleToRGB` into a single prep
  kernel.
- **Gate:** final step and prep together under 1.5 ms at 1080p HQ.

### Task 6: Validation and sign-off (2 days)

This runs alongside each task; this task is the final pass.

- Run the tolerance tests (below) for every tier, at 128×64, 130×66, 1920×1080
  and 3840×2160, with phases 0.2, 0.5 and 0.8, for three consecutive cached
  pairs. This is the same grid as today's Swift oracle.
- Rerun the end-to-end quality benchmark from 2026-12-16: 4 s of 1080p
  handheld footage, every other frame withheld, 2× retime, PSNR and SSIM on
  the withheld frames. Add two more clips: a static camera and fine detail.
- Run the throughput benchmark in `abner-plugins/rife-metal/BENCHMARK.md` and
  the full-video benchmark in `VALIDATION.md` for both backends, on an idle
  machine.
- Record everything in a new `VALIDATION-fused.md`. Keep the existing
  `VALIDATION.md`.
- **Sign-off:** quality is within the thresholds below on every clip. The 1080p
  HQ speedup is at least 2× in the plugin benchmark.

### Task 7: Rollout and clean-up (1 day)

- Make `Backend::Fused` the default in `Pair::open` and in the Abner plugin.
  Keep `Backend::Graph` selectable for one release as the oracle.
- Update `README.md`, `runtime/NOTICE` (the new kernel sources are this
  repository's own; the remaining upstream pieces are the weights and, while
  the graph backend remains, `default.metallib`), and the plugin README.
- **Follow-up, not in scope:** remove `default.metallib` and the graph backend
  once Fused has run in practice for a while. After that, the shader binary is
  no longer needed from upstream.

### Optional, separate from the speed work

These are listed because they touch the same code. They change output, so
they need their own decision.

- **16-bit input path.** The runtime currently rounds RGB16 input to 8-bit
  BGRA before inference and expands the 8-bit result back (see the plugin
  README). Feeding the RGB16 host frame to the prep kernel as `half`, and
  writing `half` or 16-bit output, would remove an 8-bit quantisation step.
  This is a quality improvement, not a speed one. It also removes the CPU
  RGB16 ↔ BGRA8 conversions.
- **Move the remaining graph builders onto metal-bridge's `graph` module.**
  This is a code-sharing clean-up with topaz-rs, and it has no expected speed
  effect.

## Validation

### Tolerances

Tolerances are compared against `Backend::Graph` on identical inputs.

- **Per-stage intermediates** (flow, mask, feat after each stage): maximum
  absolute difference ≤ 2 ulp of f16 at the value's magnitude, and mean
  absolute difference ≤ 0.25 ulp. These limits are provisional. Task 1 sets
  them from what one reordered summation actually produces, and records them.
- **Final 8-bit output:** at least 99.9% of samples identical, and none more
  than 1 step (of 255) apart. Differences of 2 or more steps fail the test.
- **Quality:** on each benchmark clip, PSNR on withheld frames no more than
  0.05 dB below the graph backend, and SSIM no more than 0.0005 below.

### Tests

- Add tolerance tests to `runtime/tests/` that run without the Swift
  reference. They compare Fused against Graph in the same process, so they can
  run in CI on any Apple-silicon machine.
- Keep `parity.rs` (the Swift oracle) unchanged for the graph backend.
- The existing plugin tests (`abner-plugins/rife-metal`) must pass on both
  backends: cache reuse, VFR phases, padding, tiers and cancellation.

## Expected outcome

The rows are 1080p HQ estimates, worked out by subtracting each task's
expected saving from today's profile. They are not measurements.

| After | Est. ms per generated frame | Est. speedup |
|---|---:|---:|
| Today | ~85 | 1× |
| Task 2 (fused inputs) | ~45–55 | ~1.7× |
| Task 3 (fused outputs) | ~35–45 | ~2.1× |
| Tasks 4 and 5 (warps, final, prep) | ~25–35 | ~2.5–3× |

Lower tiers gain less in absolute terms but similar proportions, because the
same full-resolution plumbing runs at every tier.

## Risks

- **The slow concatenate may be specific to MPSGraph's NHWC handling**, and
  might be fixed by a simpler change, for example feeding NCHW or a single
  pre-concatenated tensor. Task 1's gate tests exactly this. A cheap fix would
  be a good outcome, and would shrink Tasks 2–3.
- **The transposed convolution by hand** may not beat MPSGraph. Task 3 has the
  fallback of keeping `lastconv` in MPSGraph.
- **Rounding drift.** Fusing changes summation order and intermediate
  precision. The tolerances above, and keeping the graph backend, limit the
  risk. If an output difference is visible in the worst-frame review, keep the
  affected step's accumulation in f32.
- **Measurement noise** on a shared desktop. Every gate compares both backends
  in the same session, alternating runs, as on 2026-12-17.
- **Upstream conventions** (warp clamping, resize centring) are visible only
  in the cinemore shader source and MPSGraph's documented modes. Each fused
  kernel must cite which reference behaviour it reproduces.

## Effort

About 13–16 working days for Tasks 0–7. Task 1 (1–2 days) decides whether the
rest goes ahead as written.
