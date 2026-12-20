# Optimisation playbook: lessons from the RIFE Metal work

A prompt for agents asked to make GPU or ML inference code faster. It is
written from how the rife-metal-rs runtime went from **~80–88 ms to ~25–30 ms
per generated 1080p HQ frame** (about 2.7–3× on an M4 Pro, opt-in backends,
output still bit-identical to the original) between 2026-12-17 and
2026-12-19. Sources: `OPTIMISATION_PROPOSAL.md` and its git history
(`f23a4b6` → `de824f7` → `b4cdf4e`), `PROFILE.md` (Tasks 0–8),
`VALIDATION.md` ("Sustained HQ export with combined-phases") and
`abner-plugins/rife-metal/BENCHMARK.md`.

Paste the **Prompt** section into a new agent's brief. The **Case study**
section is the evidence behind each rule.

---

## Prompt

You are optimising a performance-critical pipeline. Correctness is fixed
and speed is the variable. Work in this order and do not skip steps.

### 1. Set the target where the user feels it

- State the budget in user terms first, such as "≤33.3 ms per generated frame
  for 30→60 fps". Then name the boundary you measure at: the plugin call, the
  CLI wall time or the export. A faster kernel that doesn't move that number
  is not a result.
- Write the baseline down before you change anything: commit, hardware, OS,
  power mode, load, warmups, sample counts and **exactly what the timer
  includes**.

### 2. Build the measurement harness before you build any optimisation

- Add a profiling example behind a cargo feature, so production builds carry
  no timing code. Give it at least three modes:
  - **bare**: the uninterrupted call, which is the real latency;
  - **real caller**: the production API with its callbacks, cancellation and
    allocations;
  - **split**: a wait after every section, for attribution only.
- **Never add up split sections to predict latency.** Every wait adds
  synchronisation and removes overlap. The first RIFE profile summed
  sections to 85–89 ms (later 95–96 ms) while uninterrupted runs measured
  77–85 ms.
- **Never subtract prefix timings to price an operation.** If you rebuild a
  graph piece by piece and time each prefix, the compiler fuses and lays out
  each one differently. Prefix times can even go *down* as operations are
  added. Treat a prefix delta as a lead, not a saving.
- Write the reproduce commands next to every result.

### 3. Find where time is not explained by arithmetic or bandwidth

- **FLOP budget:** count the model's nominal arithmetic from the weight
  shapes and divide by the throughput you measured on the compute cores
  alone. RIFE: ~80 GFLOP at ~6.5 TFLOPS is about 12 ms, out of ~80 ms. So
  most of the time was plumbing, not maths.
- **Bandwidth control:** write a plain copy kernel and a pack kernel that
  move the same logical bytes as the suspicious operation. RIFE's stage 4
  input moved 234 MB in about 1.5 ms (~150 GB/s) as a plain Metal kernel.
  The same concatenate inside MPSGraph took ~10 ms. A gap that size means
  the framework is doing extra work you can remove.
- **Controlled substitution:** feed the next operation a pre-built input
  ("prepacked") and time it against the original. RIFE: prepacked stage 4
  input saved 8.5–10.8 ms in isolation. That justified a gather kernel, but
  it was still not counted as a saving until it was measured integrated.
- Get a GPU trace (Metal System Trace or the vendor's equivalent) as early
  as you can. The RIFE work never had one (no Instruments on the machine),
  so several operation-level costs stayed inferred. Say so where that is
  the case.

### 4. Order the changes cheapest and most exact first

Re-profile after each tier and only go down a tier if the remaining cost
justifies it.

1. **Delete work nobody reads.** Dead outputs, unused channels, duplicated
   preparation. (RIFE Task 1: the last stage computed 8 feature channels
   with no consumer: −3.9 ms. Task 3: duplicate texture prep: ≤1%.)
2. **Reorder by exact identities.** Linear per-channel operations commute
   with concatenation, slicing and permutation. Resize *before* you
   concatenate, slice *before* you upsample. (RIFE Task 2: resizing each
   source before concatenating, instead of resizing a 24-channel
   full-resolution tensor, was the biggest single win: −34.6 ms, +47–50%,
   bit-exact, no new shaders.)
3. **Fuse the plumbing in purpose-written kernels.** Keep the framework for
   what it does well (convolution cores) and replace what it does badly:
   wide concatenates, layout changes, resizes, shuffles, slices,
   elementwise accumulation and the chains of small dispatches between
   stages. (RIFE Tasks 4–7: warp fusion 9 dispatches → 1, stage input
   gathers, output scatter with accumulation: together roughly another 2×.)
4. **Replace an expensive operation with a cheaper equivalent.** Prove the
   equivalence with index algebra and impulse tests first. (RIFE Task 8: a
   4×4 stride-2 transposed convolution equals four ordinary 2×2
   convolutions, one per output phase, with reordered weights and
   asymmetric padding: +10–17%.)
5. **Hand-write the hard kernel only if the measured cost is still there.**
   RIFE never needed a hand-written convolution.

### 5. Keep the original as an oracle, and make every candidate opt-in

- Add a backend switch (RIFE: `RIFE_METAL_BACKEND`, read at engine
  creation) and keep the original path as the default until sign-off.
  Shaders and scratch buffers for a candidate are created only when that
  candidate is selected.
- Measure each change **alone** against the original and **cumulatively**
  against the last accepted stack. The two can differ a lot: RIFE Task 5
  gave +44% alone but +3% on top of Task 2, because both removed the same
  traffic.

### 6. Gate on bit-exactness where the change is a rearrangement

- Compare candidate and oracle **in the same process** on identical inputs.
  Read back raw intermediates (test builds only, never in timed loops) and
  final pixels, and compare bit patterns.
- Use a size grid that includes **tiny and odd sizes**, not just the
  production size. RIFE used 128×64, 130×66, 1080p and 4K × 3 tiers ×
  3 cached pairs × 3 phases. Both rejected RIFE candidates passed at 1080p
  and 4K and failed only on small inputs.
- Keep an **independent oracle** too (RIFE: the original Swift
  implementation, 108 RGB16 comparisons), plus the production integration
  tests on every backend.
- Use **impulse tests** for any index rewrite: shuffles, phase splits,
  padding and orientation.
- **The framework may change its arithmetic when you change a shape.**
  Padding channels (15→16), merging convolutions or changing a channel count
  can make the compiler pick a different algorithm with different rounding.
  Treat every shape change as a numerics change until a test says
  otherwise. Where you need to reproduce framework rounding in your own
  kernel, probe it at startup and refuse to run if no known rule matches
  (RIFE Task 7 detects round-to-nearest-ties-away per shape).
- When arithmetic genuinely changes, set the tolerances **before** you look
  at the candidate's results. Never fit a tolerance to the first
  implementation.

### 7. Benchmark on a noisy machine as if the noise were hostile

- Keep one warm process per variant and drive them with **interleaved,
  balanced-order calls** on identical inputs (RIFE used a Latin square).
  Prime and warm up, and keep driver waits outside the timer.
- Report the mean, the **median paired saving**, **wins/N**, P95 and all
  samples. Only compare variants **within one run**, never across runs.
- Repeat any result you plan to act on. RIFE Task 3's 4K effect changed
  sign between runs, so it stayed opt-in. Task 8's Fast-tier slowdown did
  not repeat in a 96-pair rerun.
- A small effect with mixed wins is "inconclusive". Write it down as that.

### 8. Close with an end-to-end check

- Run the real workload (RIFE: a 90 s 1080p HEVC export through decode,
  interpolation, encode and mux). Compare output **after decoding**, frame by
  frame. RIFE: every decoded frame matched the original backend's,
  2.86× / 2.08× wall-time speedup in two runs, with load average up to 61.
- Measure the deployment budget separately (playback deadline misses, P95,
  max), because a mean under budget is not a deadline met.

### 9. Write it up as you go

- One section per task: what changed, method, paired tables, exactness
  coverage, decision, reproduce commands. Record **rejected** candidates
  and why they failed.
- Keep estimates, measurements and inferences apart in your wording. Name
  what stays unverified (here: no GPU trace, no idle-machine baseline, and
  the multi-clip quality suite not yet run).
- Commit each task separately so the history shows the sequence.

---

## Case study: how the RIFE optimisations were found

### The trajectory

| Step | Commit | What was learned or changed | 1080p HQ effect (paired, same run) |
|---|---|---|---|
| First proposal | `f23a4b6` | Split-section profile and stage 4 prefix rebuild. Concluded "concatenate ~14 ms, write custom fused kernels, 2.5–3× expected". | — |
| Review and revision | `de824f7`, `b4cdf4e` | The section sum was inflated by waits, prefix deltas could not be attributed, and the 14 ms was unconfirmed. Exact graph changes were moved ahead of shader work, bit-exact gates added, and the target restated as 33.3 ms. | — |
| Task 0 harness | `e6d51cb` | bare / callback / plugin / split modes, stagebreak, copy and pack controls. Plugin baseline 88.2 ms. Packing could run at ~150 GB/s. | baseline |
| Task 1 prune | `43e938f` | Stage 4's 8 feature channels had no consumer. Keep 20 of 52 transpose outputs. | −3.9 ms (+5%) |
| Task 2 resize first | `59462ca` | Stages 0–3 resized a concatenated full-resolution tensor. Resize each source first. | −34.6 ms (+47–50%) |
| Task 3 prep reuse | `c292784` | Duplicate RGB conversions at HQ. | ≤1%, sign varied at 4K: kept opt-in |
| Task 6a stage 4 gather | `ca18d48` | Metal kernel packs 8 sources into one NHWC buffer. 32 channels beat 28 despite 14% more nominal work. | +18–20% on Tasks 1–3 |
| Task 4 warp fusion | `e278ae7` | 9 dispatches per warp (split, 4 texture warps, 4 conversions) → 1. | −2.8 ms (+7%) |
| Task 5 warp + downsample | `950df0d` | Sample the warp only at the points the next resize reads. | +3% incremental (+44% alone, overlapping Task 2) |
| Task 6b gathers, stages 0–3 | `8cfeeb2` | Stage 0 padding to 16 channels **rejected**: it changed outputs at small sizes. 15/32 kept. | +5.7% |
| Task 7 output fusion | `0d863dc` | One kernel for shuffle, upsample, flow scale, slice and accumulate. Startup probes match framework rounding. | +18.7%: 30.2 ms, 2.67× Graph |
| Task 8 phase convolutions | `112ba4e` | Transposed conv → four 2×2 convs. A single grouped 3×3 variant was **rejected** (changed dense reductions), and stages 0–1 were left alone (small-input mismatches). | +10–17%: 25.4 ms in a quiet run |
| Sustained export | `53c2de9` | 90 s HEVC export, byte-identical decoded frames. | 2.86× / 2.08× wall time |
| Playback check | `6588ecb` | Loaded-session budget table. | 1080p HQ mean 26.8 ms, P95 27.6, 1/64 over budget |

The default backend is still `graph`. The fast path is
`RIFE_METAL_BACKEND=combined-phases`.

### What actually led to each discovery

- **Arithmetic vs wall time.** Counting ~80 GFLOP against ~6.5 TFLOPS showed
  that convolutions were about 15% of the time. That pointed the search at
  data movement, not maths.
- **Reading the graph for redundant work, not the profiler.** The two
  cheapest big wins came from reading `graph.rs` with a question in mind:
  "what does each op write, and does anyone read it at that size?" Stage 4's
  unused features, and the resize applied after a 24-channel concatenate,
  were both visible in the source once logical bytes per op were written
  down (100 MB of concatenate writes per stage, against 0.24–25 MB if
  resized first).
- **Copy and pack controls.** Timing a plain copy that moved the same bytes
  turned "the concat seems slow" into "the framework is ~6× off bandwidth
  here". That justified the gather kernels.
- **Dispatch counting.** Counting host-encoded dispatches per stage (9 per
  intermediate warp, 4 for the final warp) found the fusion targets without
  needing a trace.
- **Algebra for the transposed convolution.** Writing out "input x, tap k →
  output 2x + k − 1" gave the phase decomposition directly, which avoided
  a hand-written kernel.
- **The review step.** A critical second pass over the first proposal
  caught the inflated section sum, the unattributable prefix deltas and the
  missing exactness gates, and reordered the plan so that the no-shader
  changes (Tasks 1–3) came first. Those alone gave ~1.6×.

### Dead ends worth remembering

- Flattening the concatenate into one op did not consistently help, and the
  14 ms historical figure never recurred (9.4–10.8 ms).
- Padding stage 0 from 15 to 16 channels changed 6,342 output bytes at
  128×64 HQ. Padding stages 1–3 was fine.
- A single 3×3 convolution with zeroed weights outside each phase passed
  impulse tests but changed 5,166 of 19,968 values on dense input.
- Four 2×2 phase convolutions failed on 2×3, 2×4 and 3×4 inputs, so they
  were limited to stages 2–4, whose inputs are at least 4×4.
- Lower-tier prep fusion showed no consistent win and was left as an
  experiment.

### Open items when this was written

- No idle-machine baseline and no Metal System Trace. Every timing was
  taken on an active desktop.
- The multi-clip quality suite (static, fine detail, fast pans, occlusion)
  was not run, and the native 1080p handheld fixture was not identified.
  Bit-exactness makes this a preservation check, not a quality claim.
- Exactness is established for this device, OS and fixture grid only.
  Another GPU or MPSGraph version may choose different arithmetic for the
  changed shapes. Re-run the grid before switching the default anywhere.
