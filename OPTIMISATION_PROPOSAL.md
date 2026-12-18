# Proposal: faster RIFE Metal inference through graph changes and kernel fusion

Status: proposed, no implementation yet. Revised 2026-12-18.

## Summary

The original author measured **77–85 ms per generated 1080p HQ frame** in
unsplit streaming runs on an M4 Pro. That measurement predates per-stage
plugin cancellation. We need a current plugin baseline before forecasting
speedups.

Start by removing unused work in the existing graph and frame preparation.
Then test hardware-sampled warps that write directly to buffers. Only build
more specialised Metal kernels where the remaining cost justifies them.
Keep MPSGraph for the convolution cores and preserve today's graph as the
reference throughout.

The practical Abner goal is **≤33.3 ms per generated frame** for 30→60 fps.
That is the entire time budget for one source interval. Inference alone
meeting it leaves no margin for other serial work. Confirm sustained output
separately. The old 25–35 ms range is an aspiration, with no measured
speedup yet.

## Evidence and limitations

### Original profile

The author profiled an instrumented copy of `runtime/` outside the repository
on 2026-12-17 at `94c676c` (Apple M4 Pro, macOS 26.5). Switchblade was using
about 95% CPU. The impact on timing is unknown. Synthetic inputs exercise
the fixed tensor shapes. Real footage is still needed for sampling behaviour,
plugin throughput and quality.

| Measurement | Time | Interpretation |
|---|---:|---|
| Unsplit streaming, one phase, 1080p HQ | 77–85 ms (five runs: 77.4, 77.9, 80.9, 83.0, 84.7) | Historical frame timing |
| Sum of separately synchronised sections below | 95.2–96.2 ms | Diagnostic only |
| Stage 4 in the pipeline | 22.4 ms | Section timing |
| Standalone complete stage 4 | ~29 ms | About 30% slower in isolation |
| Rebuilt stage 4 with all prefix steps included | 32.3–33.7 ms | Separately compiled experiment |

The original 85–89 ms total was incorrect. Each section ended with a
command-buffer commit and wait. This includes CPU encoding (reported as
~1.2 ms across stages), adds synchronisation and limits overlap. The split
and unsplit runs have different execution boundaries. Task 0 will also
verify which host conversions the unsplit timer includes.

### Separately synchronised sections

| Section | Time | Notes |
|---|---:|---|
| CPU: RGB16 → BGRA8, pad, crop, BGRA8 → RGB16 | ~2–3 ms | Host work |
| Prep: BGRA → RGB, head encoder, buffer → texture copies | ~5 ms | Head graph ~3.5 ms |
| Stage 0 graph (scale 16, 192 ch) | ~8.6 ms | Core timed separately |
| Stage 1 graph (scale 8, 128 ch) | ~12.4 ms | |
| Stage 2 graph (scale 4, 96 ch) | ~14.2 ms | |
| Stage 3 graph (scale 2, 64 ch) | ~18.3 ms | |
| Stage 4 graph (scale 1, 32 ch) | ~22.4 ms | |
| Flow/mask accumulate (stages 1–4) | ~3.3 ms | Separate graph or kernel per stage |
| Warps and texture/buffer copies (stages 0–3) | ~7.7 ms | 2 sides × (image warp, feature warp) |
| Final full-resolution warp and blend | ~1.3 ms | |
| **Sum of sections** | **95.2–96.2 ms** | Includes extra waits |

### Inside one stage (stage 4, built up piece by piece)

| Graph ends after | Cumulative | Prefix delta |
|---|---:|---:|
| Concatenate 8 NHWC inputs in one op (3+3+4+4+1+1+8+4 ch) into 28 ch at 1920×1088 | 13.8–14.9 ms | **~14 ms** |
| + `conv0` (two stride-2 3×3 convolutions with leaky ReLU) | 17.0–18.0 ms | ~3 ms |
| + 8 convblocks (conv, ×β, + residual, leaky) | 21.8–21.9 ms | ~4 ms |
| + `lastconv` (4×4 stride-2 transposed convolution, 32 → 52 ch) | 28.0–29.2 ms | ~6–7 ms |
| + pixel shuffle to 1920×1088×13 | 29.1–30.7 ms | ~1.4 ms |
| + slice into flow (4), mask (1) and feature (8) outputs | 32.3–33.7 ms | ~3 ms |

The author timed each prefix as a separate executable for 20 runs after
three warmups. The experiment concatenated all 28 channels in one op; the
real stage concatenates 24 and appends the flow separately. Changing the requested output can change fusion, layout and
intermediate writes throughout the executable. **The concatenate cost in
the running graph is unconfirmed.** The roughly 14 ms standalone result
is a lead, neither a bound nor a saving to subtract from every stage.

At 1920×1088, reading 28 f16 channels and writing 28 moves about 234 MB
logically (117 MB each way), or 16.7 GB/s over 14 ms. Writing 32 instead
raises that to ~251 MB. Compare with measured copy and packing throughput.
Odd channel counts, intermediate layouts and scheduling are hypotheses.
Actual external memory traffic can differ from logical tensor sizes.

### Convolution cores timed alone

| Block | Working size | 8 convolutions | Throughput |
|---|---|---:|---:|
| block4 | 480×272×32 | 2.9–3.0 ms | 6.5 TFLOPS |
| block3 | 240×136×64 | 2.4–3.1 ms | 6.2–8.1 TFLOPS |
| block0 | 30×17×192 | 0.7–1.1 ms | 2.5–4.1 TFLOPS |

### Convolution arithmetic

The isolated core timings above include only eight convolutions per block.
The author saw no measurable overhead from adding β, residuals and leaky
ReLU. A trace is needed to confirm which operations were fused.

Nominal GFLOP at 1920×1088 from the RIFE 4.26 weight shapes, counting
one multiply-add as two operations. Each row uses the core area
`N = 1920 × 1088 / (16 × s²)`, width `c` and input depth `d`.
The two input convolutions cost `2 × 9 × (4N × d × c/2 + N × c/2 × c)`,
the core costs `2 × 8 × 9 × N × c²` and the transpose costs
`2 × 16 × N × c × 52` before boundary adjustments.

| Block | Input convolutions | Core | Transpose | Total |
|---|---:|---:|---:|---:|
| 0 | 0.22 | 2.71 | 0.16 | 3.09 |
| 1 | 0.56 | 4.81 | 0.43 | 5.81 |
| 2 | 1.47 | 10.83 | 1.30 | 13.60 |
| 3 | 3.31 | 19.25 | 3.48 | 26.04 |
| 4 | 5.41 | 19.25 | 6.95 | 31.62 |
| **Five blocks** | **10.98** | **56.85** | **12.33** | **80.16** |

Totals use unrounded values. These counts exclude the head encoder,
resampling, activations and accumulation. At a uniform 6.5 TFLOPS the
blocks would take ~12.3 ms. Actual throughput varies by shape and operation.
For example, the stage 4 transpose prefix increment implies ~1–1.2 TFLOPS
if attributed entirely to the convolution. Verify that attribution before
replacing it.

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

## Implementation plan

Keep `Backend::Graph` unchanged as the default and oracle. Select experimental
variants explicitly at engine creation, with a test override for the plugin.
Compare each change both alone against Graph and cumulatively against the
last accepted variant. Record regressions as well as wins. Keep a change
only if it passes [validation](#validation) and improves the intended
workload beyond run-to-run variation. Stop adding complexity when the
remaining cost no longer warrants it.

### Task 0 — Reconcile the baseline on current HEAD

- Record commit, hardware, OS, power mode, thermal state, warmups, sample
  counts and timer boundaries in `PROFILE.md`. Run idle at 1080p and 4K
  for HQ, balanced and fast. Use the same cached pairs and phases.
- Add a feature-gated `runtime/examples/profile.rs`. Measure uninterrupted
  runtime execution, runtime with progress callbacks, and actual Abner
  plugin processing separately. Since `408edb5`, callbacks introduce waits
  between stages for cancellation. Preserve that behaviour in plugin trials.
- Time normal execution without extra waits. Separately record synchronised
  sections, CPU encoding, host conversion, GPU work and waiting. Report
  single-phase latency, multi-phase throughput, cold start and peak memory.
- Reproduce the prefix experiments by stage in `runtime/examples/stagebreak.rs`.
  Compare the original compiled stage, reconstructed stage and full pipeline.
  Capture a Metal System Trace of normal 1080p HQ execution. Record dispatches,
  copies, gaps and any identifiable concatenate or transpose kernels. Where
  attribution remains ambiguous, use controlled whole-stage substitutions.
- Benchmark plain Metal copy and channel packing at matching sizes and
  storage modes. Count reads and writes consistently.

**Gate.** Publish reproducible baselines and the spread of repeated runs.
Explain remaining discrepancies and mark unresolved costs explicitly.

### Task 1 — Remove unused stage 4 feature outputs

Stage 4 has no successor. Keep only flow and mask. The current
[shuffle](runtime/src/graph.rs) groups four adjacent channels per output
channel. Verify with an impulse test, then retain the first 20 of 52 output
channels in the final transpose weights and bias, preserving the input axis.
Shuffle to five channels and omit the feature slice and output binding.
Keep earlier feature buffers where still needed.

This removes 61.5% of the final transpose's nominal work (~4.28 GFLOP)
and a 33.4 MB logical feature output at 1080p HQ. A different convolution
shape may change MPSGraph's algorithm. Require bit-exact retained outputs
and measure the whole stage before accepting it.

### Task 2 — Resize each input before concatenation

For stages 0–3, resize each source independently using the existing NHWC
bilinear settings (`centerResult = true`, `alignCorners = false`). Concatenate
at working resolution. Preserve the separate flow resize and factor of
`1/s` where applicable. Stage 4 stays at scale 1.

| Stage | Channels before flow | Current logical write | Resize first |
|---|---:|---:|---:|
| 0 | 15 | 62.7 MB | 0.24 MB |
| 1 | 24 | 100.3 MB | 1.57 MB |
| 2 | 24 | 100.3 MB | 6.27 MB |
| 3 | 24 | 100.3 MB | 25.07 MB |

The difference is ~330 MB of potential concatenate writes if materialised.
Check the cost of extra resize dispatches and their outputs. Resizing acts
independently per channel, so require exact agreement at the convolution
input and downstream.

### Task 3 — Avoid duplicate frame preparation

At HQ, [the internal textures alias the full-size textures](runtime/src/engine.rs).
Skip duplicate RGB conversion dispatches. Separately cache prepared image
and feature textures by source slot so the previous frame survives pair
rotation. Test initial fill, reset, cancellation, retry and switching
streams. Preserve distinct lower-tier resolutions and keep full-size source
textures for the final warp. Require exact equality.

**Checkpoint.** Tasks 1–3 need no new shaders. Reprofile the combined
result before choosing kernel work. Revise effort estimates at this point.

### Task 4 — Fuse intermediate warps using hardware sampling

Compile new sources under `runtime/src/kernels/` at engine creation via
metal-bridge's source compilation mechanism. Keep `default.metallib` for
the reference and any remaining upstream kernels.

Use the pinned upstream `BackwardWarp.metal` and its existing
`rifeBackwardWarpToBuffer` as references. Read accumulated flow directly,
sample both image and feature textures with pixel coordinates, linear
filtering and edge clamping, and write packed buffers directly. Preserve
texel centres and intermediate precision. Compare one dispatch for both
sides with one per side. Check edges and subpixel motion for exact agreement.
Only investigate manual bilinear sampling if profiling supports it.

### Task 5 — Combine intermediate warp and downsampling

For each destination pixel, identify the four source-grid points used by
the next resize. Read flow at **each** point, sample the warped image and
features there, round as the reference intermediate does, then blend with
the resize weights. Sampling once with interpolated flow changes the model
and is outside this optimisation.

For next-stage scale `s`, this evaluates roughly `4/s²` as many warps as
a full-resolution pass. Start at scales 8 and 4 (6.25% and 25%). Scale 2
saves intermediate traffic but no samples. Use direct sampling at scale 1.
Compare against Tasks 2 and 4 together and avoid resizing twice. Validate
the sampled values and temporal quality before integrating with packing.

### Task 6 — Test packed stage inputs only where still costly

Start at stage 4. Compare the current graph with a 28-channel Metal gather,
a 32-channel zero-padded gather, and prepacked 28/32-channel controls that
exclude gather time. Report gather plus graph for production decisions.
Preserve channel order and zero-pad the matching weight input axis once.
28 channels already fit seven `half4` vectors. Padding increases the first
convolution's nominal work and input size by 14.3%.

Extend winning variants selectively to other stages, testing 15 versus 16
channels for stage 0. Integrate Task 5 where beneficial. Reuse scratch by
lifetime. One 3840×2176×32 f16 buffer alone occupies ~535 MB. Consider
a fused first stride-2 convolution only if the measured bottleneck remains
there (~2.1 GMAC for stage 4 before padding).

### Task 7 — Fuse output processing and measure the final warp

Keep `lastconv` in MPSGraph. Read its 52 channels (20 for pruned stage 4)
and fuse shuffle indexing, bilinear upsampling, flow scaling, slicing and
accumulation. Write stage 0 directly and preserve the lower tiers' RNA
rounding in later stages. Emit features only for stages 0–3.

Independently test combining final flow split or upsampling, both hardware
warps, mask handling and blend into one output dispatch. Keep the full-size
source textures while any final sampler needs them. Measure prep conversion
fusion separately at lower tiers where downsampling actually runs.

### Task 8 — Investigate transposed convolution if still warranted

First test four ordinary convolutions with rearranged weights, one per
stride-2 spatial phase, or pack those phases into one convolution's output
channels. Compose the phase mapping with pixel shuffle. Verify bias,
orientation, explicit padding and boundary pixels with impulse tests.

Only then consider a custom tiled transpose. Compute each low-resolution
result once or reuse it across a tile. A naive full-resolution thread can
recompute shared values for every bilinear neighbour, with roughly 256
destination pixels per source pixel at scale 16. Compare complete stages
including layout conversions and temporary storage against Task 7.

## Validation

### Correctness and visual quality

- Compare Graph and experimental variants in the same process. Keep the
  Swift oracle in `runtime/tests/parity.rs` unchanged for Graph. Test all
  tiers at 128×64, 130×66, 1920×1080 and 3840×2160, with phases 0.2, 0.5
  and 0.8 across three consecutive cached pairs.
- **Exact changes** (Tasks 1–3 and pure data rearrangements) must match
  bit for bit on retained intermediates and final pixels. Investigate
  discrepancies before proceeding, including compiler-selected precision.
- **Changed arithmetic** requires independently specified acceptance limits
  before evaluating candidates. Record mean, maximum, P99 and P99.9 absolute
  errors, ULP distributions, flow displacement in pixels, mask error after
  sigmoid and final RGB step counts (0, 1, 2 and greater). Reject non-finite
  results. Retain the proposed final gate of ≥99.9% identical RGB samples
  and no difference above one 8-bit step. Never fit a ULP limit to the
  first implementation.
- Repeat the 2026-12-16 withheld-frame test (4 s of 1080p handheld footage,
  every other frame withheld, 2× retime). Add static and fine-detail clips,
  fast pans, thin crossing objects, occlusions, text, foliage, flashes and
  cuts. Per clip, allow at most 0.05 dB PSNR loss and 0.0005 SSIM loss
  against Graph's scores on the same withheld frames. Inspect worst frames
  and temporal difference sequences for visible regressions.
- Run plugin tests on both paths, including cache reuse, VFR phases, padding,
  tier changes, progress, cancellation and reset.

### Performance milestones

Use measured current Graph timings as the denominator. These are planning
milestones for 1080p HQ, one generated frame per source interval.

| Time per generated frame | Milestone |
|---|---|
| ≤60 ms | Meaningful initial improvement |
| ≤50 ms | Strong result, aim for 45–50 ms |
| ≤42.5 ms | Historical 2× marker against 85 ms only |
| ≤33.3 ms | 30→60 fps interval budget |
| 25–30 ms | Stretch goal |

The actual 2× target is half the measured baseline. For example, 77–85 ms
would require 38.5–42.5 ms under identical conditions. Set independent targets
for balanced and fast. Their internal dimensions scale by ½ and ¼ while
final output work remains full resolution.

### Task 9 — Sign-off and rollout

Repeat the [plugin benchmark](abner-plugins/rife-metal/BENCHMARK.md) and
[full-video benchmark](VALIDATION.md) in alternating paired runs. Report
median, spread, tail latency, peak GPU allocations, cold start, process and
wall rates. Separate generated frames from total output including source
copies. Verify sustained 60 output fps before claiming real-time 30→60
for the measured pipeline. State whether decode, encode and mux are included.

Record results in `VALIDATION-fused.md`. Require correctness, quality and
at least 2× current 1080p HQ plugin process throughput for the proposed
default switch. Investigate regressions in other tiers or peak memory before
rollout. Retain Graph as a selectable oracle and fallback. Update both
READMEs and `runtime/NOTICE`, preserving upstream attribution. Remove the
shader binary only when no supported path depends on it.

## Separate work

A higher-precision path would bypass the plugin's RGB16 → BGRA8 → RGB16
round trip. Evaluate normalised inputs and output quantisation separately.
Half precision cannot represent all 16-bit integer levels exactly. Measure
quality and CPU savings independently. Moving graph builders to metal-bridge
is also separate maintenance work with no assumed speedup.
