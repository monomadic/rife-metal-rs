# Task 0 · RIFE Metal baseline

Measured 2026-12-18 on runtime `b4cdf4e` with the profiling harness added
in this commit. No inference optimisations were enabled. These are
**active-desktop measurements**. An idle repeat and a Metal System Trace
remain outstanding.

## Test conditions

- Apple M4 Pro, 48 GiB, macOS 26.5 (25F71), AC, `pmset` power mode 2.
  No thermal or performance warnings reported in sampled `pmset -g therm`
  output. This does not establish constant GPU frequency. Switchblade and
  CoderBar each used about one CPU core at launch. Load varied during trials.
- Rust 1.98.1, locked release builds in the runtime and plugin workspaces.
  RIFE 4.26 model SHA-256 `01c6ce74e26a3b2eb3430eb2c0bdb490e2725cb2f2bf6136c2b0e98148bc0ee1`,
  metallib `eea398a2bd3f1b66a3b3dc0c76429dd48b26cc69b47d9bebae9272ae27942d8c`.
- Four repeating textured RGB16 frames at 30 fps. Each process primes with
  frame 0 and runs three complete warmup pairs followed by eight cached
  pairs. Three fresh processes per case rotate the order of bare, callback
  and plugin runs. Each case has 24 measured pairs. Single phase is 0.5.
  Three phases are 0.25, 0.5 and 0.75. The sampler checks a single RGB16
  value in the last generated frame for consistency across paths. This is
  a timing fixture, not a quality test.
- Bare measures `Pair::batch` into preallocated RGB16 outputs, including
  input/output conversion, padding, crop, inference and waits. No extra
  synchronisation. Callback measures `Pair::batch_with` with an empty
  successful callback and the normal per-stage waits. Both use feature-gated
  timestamps. Plugin measures only the real Abner `Session::process` call
  with 30→60 or 30→120 retiming, normal progress/cancellation logic and
  output allocations. Input construction, decode, encoding and mux are
  excluded. Plugin runs without the profiling feature.
- One pair produces one source copy plus one or three generated frames in
  the plugin. Throughput uses total generated frames divided by processing
  time. No source copies counted as inferences. Three-phase bare execution
  already waits after feature preparation and each phase.

## Steady-state results

Mean ms per **pair** with the range of the three run means in parentheses. P95 is the nearest-rank plugin pair latency across 24 calls. Rates count generated frames only.

| Size | Tier | Phases | Bare | Callback | Plugin | Plugin P95 | Generated/s |
|---|---|---:|---:|---:|---:|---:|---:|
| 1080p | hq | 1 | 87.75 (83.0–93.1) | 87.03 (80.0–90.7) | 88.21 (81.0–95.1) | 98.6 | 11.34 |
| 1080p | hq | 3 | 246.42 (229.6–267.6) | 277.15 (241.8–342.0) | 243.65 (228.7–266.8) | 276.2 | 12.31 |
| 1080p | balanced | 1 | 22.38 (22.1–22.8) | 22.39 (21.3–24.2) | 23.70 (21.7–26.4) | 27.1 | 42.20 |
| 1080p | balanced | 3 | 65.23 (60.4–67.9) | 68.33 (60.6–77.3) | 64.80 (60.6–68.7) | 70.0 | 46.29 |
| 1080p | fast | 1 | 10.13 (9.7–11.0) | 10.85 (9.7–12.1) | 11.31 (10.3–12.9) | 13.2 | 88.40 |
| 1080p | fast | 3 | 28.13 (24.6–34.7) | 27.03 (24.6–30.2) | 29.30 (25.6–31.3) | 36.6 | 102.39 |
| 4K | hq | 1 | 366.83 (315.3–452.3) | 341.85 (324.7–375.4) | 368.63 (324.4–444.8) | 560.4 | 2.71 |
| 4K | hq | 3 | 1026.43 (942.5–1101.2) | 950.08 (918.0–968.3) | 966.11 (923.5–1019.9) | 1037.3 | 3.11 |
| 4K | balanced | 1 | 89.61 (86.9–94.8) | 92.97 (89.4–99.9) | 95.61 (91.0–100.0) | 102.4 | 10.46 |
| 4K | balanced | 3 | 261.34 (252.7–269.7) | 278.31 (260.7–311.4) | 264.95 (260.7–271.3) | 285.4 | 11.32 |
| 4K | fast | 1 | 32.33 (30.9–34.2) | 32.55 (31.4–34.1) | 35.27 (33.7–37.0) | 36.6 | 28.36 |
| 4K | fast | 3 | 99.87 (87.4–119.0) | 85.48 (83.3–86.6) | 90.76 (85.1–100.7) | 102.7 | 33.05 |

### Startup and memory

Median open + median time for the first two input calls in ms, including the first generated batch. Fresh process, OS caches uncontrolled. Peaks are maximum process footprints in GiB from `/usr/bin/time -l`, including fixture storage, across three launches.

| Size | Tier | Phases | Bare startup | Plugin startup | Bare peak | Plugin peak |
|---|---|---:|---:|---:|---:|---:|
| 1080p | hq | 1 | 51.5 + 102.7 | 54.4 + 120.8 | 1.05 | 1.08 |
| 1080p | hq | 3 | 59.5 + 255.0 | 50.1 + 270.5 | 1.12 | 1.15 |
| 1080p | balanced | 1 | 62.6 + 34.9 | 62.8 + 43.3 | 0.60 | 0.64 |
| 1080p | balanced | 3 | 65.6 + 83.0 | 69.6 + 93.0 | 0.82 | 0.86 |
| 1080p | fast | 1 | 60.6 + 26.3 | 67.5 + 38.5 | 0.50 | 0.55 |
| 1080p | fast | 3 | 91.8 + 50.7 | 64.0 + 61.2 | 0.76 | 0.80 |
| 4K | hq | 1 | 49.1 + 380.6 | 49.2 + 384.3 | 3.58 | 3.74 |
| 4K | hq | 3 | 48.5 + 1008.8 | 51.1 + 1000.2 | 3.73 | 3.89 |
| 4K | balanced | 1 | 80.7 + 117.3 | 80.1 + 126.6 | 1.88 | 2.05 |
| 4K | balanced | 3 | 80.9 + 279.8 | 77.9 + 297.7 | 2.13 | 2.26 |
| 4K | fast | 1 | 65.9 + 53.8 | 83.9 + 74.8 | 1.42 | 1.58 |
| 4K | fast | 3 | 75.1 + 123.9 | 67.6 + 129.4 | 2.30 | 2.47 |

## 1080p HQ single-phase breakdown

Means in ms. Pre-commit is elapsed host time from command creation through encoding, including any intervening host setup. Commit/wait includes submission and completion. GPU span runs from the first underlying buffer’s GPU start to the last buffer’s GPU end and includes gaps. It overlaps both host columns and cannot be added to them.

| Mode | Pair | RGB in | Pad | Crop | RGB out | Pre-commit | Commit/wait | GPU spans |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| bare | 87.75 | 0.57 | 0.15 | 1.20 | 0.49 | 1.74 | 83.39 | 84.56 |
| step | 87.03 | 0.53 | 0.13 | 1.13 | 0.52 | 2.67 | 81.81 | 82.00 |
| split | 90.37 | 0.58 | 0.14 | 1.06 | 0.58 | 2.72 | 85.03 | 83.50 |

Split adds a wait after every section. The following elapsed times cover command creation through completion, excluding the small gaps between commands.

| Section | Wall ms | GPU span ms |
|---|---:|---:|
| Prep | 4.45 | 3.98 |
| Stage 0 | 7.79 | 7.25 |
| Stage 1 | 11.42 | 11.12 |
| Stage 2 | 13.45 | 13.14 |
| Stage 3 | 17.81 | 17.52 |
| Stage 4 | 23.39 | 23.08 |
| Accumulates | 2.14 | 1.13 |
| Warps and copies | 6.29 | 5.63 |
| Final | 1.02 | 0.65 |

The split commands sum to 87.75 ms before host transfers and gaps, versus
85.12 ms for the bare command. The complete split call averaged 90.37 ms
(range of run means 83.13–101.91), compared with 87.75 ms bare. The similar
figures in different columns are coincidental. The original 95–96 ms
section sum lies inside the current split spread. Earlier unsplit 77–85 ms
runs used a different revision and an external harness whose RGB conversion
boundary could not be verified. This experiment cannot assign their entire
difference to synchronisation.

The callback path averaged 0.72 ms less than bare at 1080p HQ for one
phase, with overlapping ranges and differences changing sign. No reliable
callback penalty or benefit emerges. Some multi-phase calls spiked sharply.
4K HQ plugin single-phase median was 335.85 ms, mean 368.63 ms and P95
560.36 ms. All samples are retained. Avoid drawing speedup conclusions
from a single run under these conditions.

### Metal allocation samples

Separate bare, single-phase processes sampled the Metal device's
`currentAllocatedSize` approximately every millisecond through open,
warmup and four measured pairs. Observed maxima in GiB were 0.813, 0.371,
0.266 at 1080p and 3.147, 1.334, 0.866 at 4K (HQ, balanced, fast).
Short-lived peaks can be missed. These values and process footprints
overlap on unified memory.

## Isolated stages and traffic controls

1080p HQ, padded to 1920×1088. Each graph was compiled separately, with
three warmups and 20 timed evaluations. Values below are median wall ms
from command creation through completion, with tensor data wrappers already
built. The inputs are fresh Metal allocations without a frame upload, so
these runs measure shapes and storage modes, not the cached video tensors.
Original uses `graph::stage`. Rebuilt uses the same operator order with
unused feeds omitted. Cat ends at the 15- or 24-channel concatenate.
Input includes any resize and flow append. Core includes both input
convolutions. Shuffle precedes the output resize, scaling and slicing.
Each column is cumulative within its own executable.

| Pass | Stage | Original | Cat | Input | Conv0 | Core | Transpose | Shuffle | Rebuilt |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| a | 0 | 8.70 | 5.62 | 5.64 | 5.75 | 6.40 | 6.50 | 6.87 | 7.86 |
| a | 1 | 11.56 | 8.75 | 8.66 | 13.80 | 10.99 | 11.18 | 11.02 | 12.19 |
| a | 2 | 14.50 | 13.60 | 9.57 | 10.36 | 18.01 | 12.95 | 13.94 | 16.15 |
| a | 3 | 19.54 | 9.48 | 10.44 | 11.32 | 13.23 | 18.18 | 16.49 | 17.67 |
| a | 4 | 22.76 | 7.90 | 9.45 | 11.71 | 14.50 | 21.18 | 22.09 | 23.65 |
| repeat | 0 | 6.77 | 4.84 | 4.90 | 5.19 | 5.63 | 5.97 | 5.82 | 7.54 |
| repeat | 1 | 13.55 | 13.33 | 9.19 | 8.97 | 9.04 | 10.03 | 9.73 | 11.34 |
| repeat | 2 | 12.33 | 8.16 | 8.20 | 8.95 | 10.78 | 13.34 | 17.20 | 18.64 |
| repeat | 3 | 16.97 | 8.76 | 9.40 | 10.27 | 12.56 | 15.01 | 15.44 | 16.70 |
| repeat | 4 | 22.22 | 8.43 | 9.83 | 11.33 | 13.80 | 20.02 | 20.87 | 21.37 |

| Stage 4 pass | Flat cat | Flat full graph | Prepacked full graph | Copy | Pack |
|---|---:|---:|---:|---:|---:|
| a | 10.81 | 21.00 | 11.97 | 1.59 | 1.47 |
| repeat | 10.45 | 24.33 | 13.77 | 6.57 | 7.60 |

Pass a ran stages 0→4 and repeat ran 4→0. The order of prefixes within
each stage stayed fixed. Background compiler processes were active at
the start of both passes. Because copy and packing slowed sharply during
the repeat, I ran three additional stage 4 processes with identical settings.

| Additional pass | Original | Input | Flat cat | Flat full | Prepacked | Copy | Pack |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | 22.06 | 9.87 | 9.88 | 22.71 | 11.57 | 1.65 | 1.53 |
| 2 | 20.57 | 9.18 | 9.40 | 20.51 | 11.48 | 1.64 | 1.48 |
| 3 | 22.64 | 9.41 | 9.36 | 21.19 | 11.85 | 1.63 | 1.48 |

- **Input handling warrants attention.** Across five passes, feeding an
  already packed 28-channel input to the same stage 4 block reduced the
  isolated median by 8.45–10.79 ms within each pass. This control excludes
  producing that input and may change graph compilation. It does not
  establish recoverable time in the complete pipeline.
- The original author's one-op 28-channel concatenate (flat cat) measured
  9.36–10.81 ms here. The actual two-step input prefix measured 9.18–9.87 ms.
  Flattening the concatenate alone did not consistently improve the whole
  graph. The historical 14 ms is unconfirmed. Prefix times can even decrease
  when more operations are added, as stage 1 illustrates.
- Copy reads a private 28-channel buffer. Pack reads the original eight
  sources in stage 4 order with shared timestep and private remaining
  inputs. Both write private output and move 233,963,520 logical bytes
  (reads plus writes). Four of five runs gave 1.59–1.65 ms for copy
  (~142–147 GB/s) and 1.47–1.53 ms for pack (~153–159 GB/s). These are
  standalone Metal compute controls including submission and waiting.
  Logical bandwidth is not a physical DRAM measurement.
- Stage 4 in the split pipeline averaged 23.39 ms, close to the isolated
  original medians of 20.57–22.76 ms. The earlier ~29 ms isolated result
  did not recur consistently. Without a trace, internal dispatch counts,
  copies, gaps, layout decisions and the transpose's own duration remain
  unresolved. The host encodes nine explicit warp-related dispatches per
  intermediate stage (split plus four per side), independent of MPSGraph.
- A separate 16-pair plugin check after the reverse pass averaged
  83.91/25.77/10.81 ms at 1080p and 323.43/94.52/31.70 ms at 4K
  (HQ/balanced/fast, one phase). It is outside the three-round tables.
  Background activity persisted, so this is also a loaded result.

## Decision

At 88.21 ms per generated 1080p HQ frame, the measured plugin needs
about 2.65× throughput to fit 33.3 ms before decode and export. There is
no evidence yet of a 2× end-to-end improvement. Task 0 remains provisional
because the machine was busy and only Command Line Tools were installed
(`xcrun xctrace list templates` could not locate xctrace). No optimisation
or default change was made.

## Reproduce

Run from the repository root with prepared model and shader bundles under
`target/release`, or set `RIFE_METAL_RESOURCES` to their parent directory.
Choose a new output directory for each run.

```sh
cargo build --release --locked -p rife-runtime --features profile --example profile --example stagebreak
cargo build --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --example profile_plugin
bash runtime/examples/run-profile.sh /tmp/rife-profile
python3 runtime/examples/summarise.py /tmp/rife-profile
```

For one case use `target/release/examples/profile 1920 hq 1 8 bare`
with the resource environment variable set. Arguments are width, tier,
phase count, measured pairs and mode (`bare`, `step` or `split`).
The plugin accepts the first four arguments. The section rows are emitted
after all samples to avoid console I/O inside timing. Each `cmd` entry
contains host pre-commit, commit/wait and GPU span in ms. Split single-phase
order is prep, stage 0, warp, then graph/accumulate/warp for stages 1–3,
then graph/accumulate/final. The first command primes the cache.

For a Metal System Trace on a machine with Instruments, use the bare path
with the profiling feature and no extra section waits. Check for internal
MPSGraph submissions, command gaps, layout conversions and the actual
dispatches for both concatenations and the transpose. Repeat with callbacks
to isolate host waits before assigning operation-level costs.

To repeat the secondary checks, run `stagebreak` for indices 4 down to 0,
then `profile_plugin WIDTH TIER 1 16` for all six cases, then three more
`stagebreak 4` processes. The primary timings used the same algorithms as
the checked-in harness. The later diagnostic build added optional allocation
sampling and a 65,536-event log cap, well above the measured event counts.
The feature-enabled runtime passed its two unit tests and small-size Swift
parity grid. All 19 plugin unit tests passed.

## Task 1 · Prune the final feature output

Measured 2026-12-19 on the same M4 Pro, AC power and RIFE 4.26 resources
as Task 0. The default remains `graph`. Select `RIFE_METAL_BACKEND=pruned`
at engine creation to test the candidate. Only the last stage changes.
The graph keeps the first 20 output channels of each of the 16 spatial
weight taps and the matching biases. After pixel shuffle, these yield
four flow channels and one mask. The earlier stages still produce and
consume eight features. Their scratch buffers are still required.

### Exactness

The impulse test checks every input channel's spatial phase and destination
channel for both 52→13 and 20→5 shuffles. The cached comparison runs
both engines in one process on the same moving synthetic pattern with
deterministic noise. It reads back the private, unaccumulated f16 flow and
mask after each phase completes and compares their bit patterns, then
compares every output BGRA byte. Readbacks exist only in the unit test
build and are excluded from timings.

All twelve size/tier combinations passed (128×64, 130×66, 1920×1080,
3840×2160 × HQ, balanced, fast). Each uses three consecutive cached pairs
and phases 0.2, 0.5 and 0.8. **Zero differences across 623,554,560 f16
values and 1,121,555,376 output bytes in 108 frames.** This establishes
exactness for the tested inputs, device and OS. A different MPSGraph
implementation can select different arithmetic for a new channel count.

The independent Swift oracle also matched each backend on all 108 RGB16
outputs with a different fixture (`RIFE_PARITY_FULL_SIZE=1`). Both backends
passed all 19 Abner plugin unit tests and the legacy stream-history test.

### Paired timing

Both release processes stay warm. The driver alternates individual calls
on identical cached RGB16 frames, reversing which backend runs first for
each fixture on successive four-frame cycles. Each process primes once
and warms up on three pairs. Waiting for the driver happens outside the
timer. The comparison uses concurrent resident models but serial execution.
All measured calls are included. No readback or parity test runs in the
timed loop. The plugin measures only `Session::process` with normal progress
and cancellation. The bare path measures `Pair::batch`. Stage 4 uses the
Task 0 split timer around the whole graph, before accumulation.

Use the same-session graph baseline below. The Task 0 measurements came
from a different desktop load. Positive throughput is graph mean divided
by pruned mean minus one. Times are ms per pair, including all phases in
the three-phase case. Wins count pairs with lower pruned time.

| Path | Size | Tier | Phases | Graph | Pruned | Median paired saving | Wins | Throughput |
|---|---|---|---:|---:|---:|---:|---:|---:|
| Abner | 1080p | hq | 1 | 79.904 | 75.972 | 3.992 | 64/64 | +5.18% |
| Stage 4 | 1080p | hq | 1 | 20.838 | 16.901 | 3.916 | 64/64 | +23.30% |
| Bare | 1080p | hq | 1 | 77.901 | 74.098 | 3.776 | 64/64 | +5.13% |
| Abner | 1080p | hq | 3 | 228.975 | 217.517 | 11.303 | 24/24 | +5.27% |
| Abner | 1080p | balanced | 1 | 22.190 | 21.249 | 0.949 | 31/32 | +4.43% |
| Abner | 1080p | fast | 1 | 10.188 | 9.988 | 0.165 | 23/32 | +2.00% |
| Abner | 4K | hq | 1 | 315.674 | 299.486 | 15.987 | 32/32 | +5.41% |
| Abner | 4K | balanced | 1 | 89.557 | 85.072 | 4.362 | 32/32 | +5.27% |
| Abner | 4K | fast | 1 | 31.361 | 30.228 | 1.068 | 31/32 | +3.75% |

At 1080p HQ one phase, the 3.93 ms mean plugin saving closely tracks
the 3.94 ms saved inside stage 4. The stage took 18.9% less time, while
plugin latency fell 4.9% and generated throughput rose 5.18%. The three-phase
case saved 11.46 ms per pair. The result remains above the 33.3 ms per-pair
goal. The 1080p fast difference was only 0.20 ms and less consistent.
These are fixture-specific processing measurements on an active desktop.
They exclude decode and encode. No production default has changed.

A second 64-pair 1080p HQ plugin run after lint cleanup averaged 80.600 ms
for Graph and 76.715 ms for Pruned (+5.06% throughput, 62/64 wins). The
full direct bitwise comparison passed again on that build.

### Reproduce Task 1

Build both release examples as in Task 0 and run from the repository root
with prepared resources. The comparison driver requires a fresh directory.
The two ignored tests read the actual weights and run on Metal.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib pruning -- --ignored --test-threads=1 --nocapture
python3 runtime/examples/compare-pruning.py /tmp/rife-task1
```

## Task 2 · Resize before concatenation

Measured 2026-12-19 on the same M4 Pro, macOS 26.5, AC and model resources
as Task 0. The default remains `graph`. Select a variant with
`RIFE_METAL_BACKEND` before creating the engine.

| Backend | Stages 0–3 | Stage 4 |
|---|---|---|
| `graph` | Concatenate then resize | All 13 channels |
| `pruned` (Task 1) | Concatenate then resize | Five retained channels |
| `resize-first` (Task 2) | Resize sources then concatenate | All 13 channels |
| `combined` | Resize sources then concatenate | Five retained channels |

The same NHWC bilinear operation now acts on five sources in stage 0 and
seven sources in stages 1–3 before concatenation. Each source uses the
original sampling settings. The flow resize, displacement scaling and
append remain separate. Task 2 leaves all weights, the scale-1 input,
frame preparation, caching and warps alone. No new Metal kernels.

### Method

One warmed release process per backend, paced by a single driver. For each
input pair, all four processes evaluate the same fixture sequentially.
A balanced Latin square rotates the order so that each backend occupies
each position equally often for each source frame. Driver waits and input
construction sit outside the timers. As in Task 1, each process primes
once and warms up on three pairs. The bare and split runs use the profiling
feature. The Abner plugin uses normal cancellation and no profiling feature.
These numbers exclude decoding and encoding.

The desktop was active. Switchblade used about 308% CPU at the start.
Load changed between cases. Only compare variants within the same row,
never against the absolute times of Task 0 or Task 1. Each value is mean
wall ms per pair, including all three phases for 30→120. Percentages
measure generated throughput (baseline time / candidate time − 1).

### Four-way comparison

The suffix is the number of generated phases. The last three columns show
Task 2 alone versus Graph, both changes versus Graph, and the incremental
effect of adding Task 2 to Task 1.

| Case | Pairs | Graph | Task 1 | Task 2 | Both | 2 vs Graph | Both vs Graph | Both vs 1 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 64 | 79.152 | 75.121 | 53.865 | 49.879 | +46.95% | +58.69% | +50.60% |
| plugin-1920-balanced-1 | 32 | 35.618 | 34.327 | 29.623 | 27.889 | +20.24% | +27.71% | +23.09% |
| plugin-1920-fast-1 | 32 | 14.488 | 13.681 | 13.652 | 13.069 | +6.12% | +10.86% | +4.68% |
| plugin-1920-hq-1 | 64 | 104.093 | 99.429 | 69.505 | 64.822 | +49.76% | +60.58% | +53.39% |
| plugin-1920-hq-3 | 32 | 357.583 | 337.490 | 255.809 | 237.262 | +39.79% | +50.71% | +42.24% |
| plugin-3840-balanced-1 | 32 | 138.155 | 136.885 | 106.006 | 101.599 | +30.33% | +35.98% | +34.73% |
| plugin-3840-fast-1 | 32 | 74.534 | 78.026 | 72.471 | 73.855 | +2.85% | +0.92% | +5.65% |
| plugin-3840-hq-1 | 32 | 481.768 | 458.857 | 376.099 | 348.690 | +28.10% | +38.17% | +31.59% |

For 1080p HQ at one phase, Task 2 alone saved 34.59 ms on average
(median paired saving 34.64 ms). The combined path saved 39.27 ms
(median paired saving 39.39 ms). Both beat Graph on all 64 pairs.
At 4K HQ, the same comparisons won 29/32 and 31/32 pairs respectively.
The 4K fast result was noisy. The combined path won 22/32 pairs but the
mean was only 0.68 ms lower. Treat this as inconclusive.

### What changed inside the graph

Separate 1080p HQ diagnostic run, 64 pairs per path. Times below are mean
ms per full stage with the extra Task 0 waits. Stage times include the new
resize operations. Their net effect is visible even though the individual
Metal dispatches inside MPSGraph were not traced.

| Stage | Graph | Task 2 | Both | Task 2 saving |
|---|---:|---:|---:|---:|
| 0 | 7.228 | 2.741 | 2.727 | 4.487 |
| 1 | 10.650 | 3.088 | 3.094 | 7.562 |
| 2 | 12.554 | 4.876 | 4.884 | 7.678 |
| 3 | 16.040 | 9.646 | 9.589 | 6.394 |
| 4 | 20.772 | 20.783 | 16.862 | −0.011 |

Task 2 cut the summed time for stages 0–3 from 46.47 to 20.35 ms.
Each improved in all 64 comparisons. Stage 4 stayed effectively flat
unless Task 1 was enabled. The 26.12 ms reduction across the first four
stages is close to the uninterrupted bare runtime saving of 25.29 ms.
The measurements establish that reordering the graph pays off. They
cannot determine exactly how many bytes MPSGraph materialised.

### Exactness

The Task 1 cached grid covers all three tiers at 128×64, 130×66, 1080p
and 4K, three pairs per case and phases 0.2, 0.5 and 0.8. For **each**
candidate against Graph, the normal stage graphs produced zero bit
differences across 623,554,560 retained stage 4 f16 flow and mask values
and 1,121,555,376 BGRA output bytes in 108 generated frames.

A separate diagnostic test replayed the live stage feeds through both
operation orders before each stage 0–3 execution. The comparison included
the scaled flow channels at the first convolution input. All 1,153,088,784
input f16 values and 6,484,967,424 f16 output values (flow, mask and
features) matched bit for bit across 432 stage comparisons. Requesting
extra graph outputs can change compilation, so these probes supplement
the normal graph comparison. No readbacks run in the benchmarks.

Each candidate also matched the separate Swift oracle on all 108 RGB16
outputs and passed the legacy stream-history test and all 19 Abner plugin
unit tests. This verifies the tested fixtures and MPSGraph implementation.

### Independent repeat

After validation, two cases were rerun for 64 pairs each with the same
four-way driver. Background load was lower at launch. All results below
are plugin processing at one phase.

| Case | Graph ms | Task 1 ms | Task 2 ms | Both ms | 2 vs Graph | Both vs Graph | Both vs 1 |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1080p HQ | 82.796 | 78.329 | 56.206 | 51.966 | +47.31% | +59.33% | +50.73% |
| 4K fast | 36.255 | 35.704 | 30.841 | 29.830 | +17.56% | +21.54% | +19.69% |

Task 2 and the combination both won all 64 HQ pairs again. Their paired
median savings were 26.13 and 29.95 ms. The combined mean was still
18.67 ms above the 33.3 ms budget. At 4K fast, Task 2 won 64/64 and the
combination won 63/64. The size of that gain varied substantially between
runs. No idle-machine or full-export claim follows from these timings.

### Reproduce Task 2

Use the release builds from Task 0. The driver takes a fresh directory.
For the Swift comparison, set `RIFE_SWIFT_REFERENCE` to the preserved
Swift library and resource bundles.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib resize -- --ignored --test-threads=1 --nocapture
for backend in resize-first combined; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task2 --resize
```

## Task 3 · Reuse prepared textures

Measured 2026-12-19 on the Task 0 M4 Pro and resources, AC power,
active desktop. The default remains `graph`. The four benchmark paths are
`graph`, `combined` (Tasks 1–2), `prep` (Task 3 alone), and `combined-prep`
(Tasks 1–3). The Task 1 pruning path now also checks the transpose weight
and bias shapes locally before slicing.

### Change and scope

At HQ the two resolutions share one image texture. Prepare it once per
new frame. At lower tiers keep both the internal image and the full-size
source for the final warp. Rotate texture handles only after the last phase,
progress callback and crop succeed. This reuses the previous source without
allocating a second texture pool. Reset, a push without inference, and
return from an isolated pair invalidate reuse. The next interpolated pair
rebuilds both sides.

| Conversion dispatches per pair after the head | Original | First Task 3 pair | Cached Task 3 pair |
|---|---:|---:|---:|
| HQ | 6 | 4 | 2 |
| Balanced or fast | 6 | 6 | 3 |

These are counts from the host dispatch logic. The benchmarks measure
both changes together. No warp, gather or new shader was implemented.

### Measurements

The same four-way driver and synthetic RGB16 fixture as Task 2 rotate
individual calls across four warmed release processes. Each process primes
once and warms up on three pairs. Timings exclude driver waits, decode and
export. Plugin timing includes cancellation and progress. The suffix is
the generated phase count. Values are mean ms per pair. Throughput changes
use baseline time divided by candidate time minus one. The final columns
compare Task 3 alone to Graph, all three to Tasks 1–2, and all three to Graph.

| Case | Pairs | Graph | 1–2 | 3 only | 1–3 | 3 vs Graph | 1–3 vs 1–2 | 1–3 vs Graph |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 64 | 78.856 | 49.517 | 78.288 | 49.207 | +0.72% | +0.63% | +60.25% |
| plugin-1920-balanced-1 | 32 | 23.188 | 17.406 | 22.735 | 17.355 | +1.99% | +0.29% | +33.61% |
| plugin-1920-fast-1 | 32 | 10.804 | 10.247 | 10.811 | 9.847 | -0.07% | +4.07% | +9.71% |
| plugin-1920-hq-1 | 64 | 82.218 | 52.039 | 81.519 | 51.514 | +0.86% | +1.02% | +59.60% |
| plugin-1920-hq-3 | 32 | 233.467 | 143.933 | 232.481 | 143.755 | +0.42% | +0.12% | +62.41% |
| plugin-3840-balanced-1 | 32 | 89.619 | 60.040 | 89.718 | 59.363 | -0.11% | +1.14% | +50.97% |
| plugin-3840-fast-1 | 32 | 31.470 | 25.900 | 31.123 | 25.893 | +1.11% | +0.03% | +21.54% |
| plugin-3840-hq-1 | 32 | 327.611 | 204.871 | 326.743 | 207.253 | +0.27% | -1.15% | +58.07% |

### Combined profile

Separate diagnostic trial at 1080p HQ with one phase, 64 measured calls
per variant. Each section ends in a wait. Values are mean wall ms and
include host encoding and command completion. Use the uninterrupted and
plugin measurements above for frame latency.

| Section | Graph | 1–2 | 3 only | 1–3 |
|---|---:|---:|---:|---:|
| Prep | 4.083 | 4.056 | 3.625 | 3.638 |
| Stage 0 | 7.129 | 2.743 | 7.187 | 2.749 |
| Stage 1 | 10.584 | 3.084 | 10.604 | 3.068 |
| Stage 2 | 12.374 | 4.894 | 12.509 | 4.870 |
| Stage 3 | 15.858 | 9.622 | 15.981 | 9.598 |
| Stage 4 | 20.596 | 16.861 | 20.656 | 16.790 |
| Accumulate | 1.956 | 1.910 | 1.983 | 1.897 |
| Warps and copies | 5.978 | 6.001 | 6.017 | 5.965 |
| Final | 0.977 | 0.979 | 0.970 | 0.986 |

Preparation saved 0.458 ms by itself (63/64 wins), or 0.418 ms on top
of Tasks 1–2 (60/64 wins). At the plugin boundary, the corresponding
1080p HQ savings were 0.699 ms (44/64) and 0.525 ms (39/64). At three
phases the incremental paired median saving was only 0.009 ms (16/32).
The conversion work is shared across phases. Differences of this size can
be obscured by desktop load. No samples were removed.

### Checkpoint before shader work

Stage 4 still costs 16.79 ms with pruning. Intermediate warps and copies
together cost 5.97 ms. The Task 0 prepacked comparison used an unpruned
graph and excluded packing. It supports a focused experiment, but the
earlier 8.45–10.79 ms difference cannot be counted as a current saving.

I would budget one to two working days for a stage 4 input experiment
before the warp work. Start with 28 channels, time packing plus the
pruned graph against the current combined path, then test 32 channels
separately. Check the packed f16 tensor, retained outputs and full plugin
latency. Reassess the wider work after that measurement. No input gather
or warp fusion is part of this change.

### Confirmation runs

At 1080p HQ, the four-way plugin repeat used 128 single-phase pairs.
Task 3 alone went from 82.011 to 81.708 ms (+0.37% throughput, 76/128
wins). Adding it to Tasks 1–2 went from 51.768 to 51.384 ms (+0.75%,
90/128 wins). All three beat Graph in 128/128 comparisons, +59.60%
throughput overall. Task 3 accounts for only a small share of this gain.

At 4K HQ, adding Task 3 to Tasks 1–2 was 1.15% slower in the initial
four-way run (16/32 wins). To check this, the repeat kept only the two
relevant models resident and alternated them over 64 pairs. Time fell
from 197.620 to 195.874 ms (+0.89%, 54/64 wins). Given the direction
change, the 4K HQ plugin effect remains uncertain. Keep the path opt-in.

### Bitwise validation

For each of `prep` and `combined-prep` against Graph, the full cached grid
matched exactly across all 108 generated frames. The test compared all
623,554,560 raw final-stage f16 flow and mask values and 1,121,555,376
BGRA bytes per backend. It also compared the complete RGBA16Float texture
contents for both sources after each of 36 pairs, accounting for slot
rotation. The full-size and internal views intentionally alias at HQ.
Readbacks are test-only.

All three tiers passed the padded stream lifecycle test on both candidates.
It covers initial fill, rotation, a zero-phase push, isolated pair success
and failure interleaved with streaming, cancellation at steps 1, 3, 6
and 11 of a two-phase call, reset and retry. Both candidates passed the
19 plugin unit tests, legacy stream-history check and all 108 Swift oracle
output comparisons using the full grid. Exactness applies to the tested
hardware, software and fixtures.

### Reproduce Task 3

Rebuild both release examples using the Task 0 commands and use fresh
output directories. Set `RIFE_SWIFT_REFERENCE` to the preserved Swift
library and bundles for the independent reference test.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib prep -- --ignored --test-threads=1 --nocapture
for backend in prep combined-prep; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task3 --prep
python3 runtime/examples/compare-pruning.py /tmp/rife-task3-repeat-run --prep --confirm
```

## Task 6a · Stage 4 input packing

Measured 2026-12-19 on the Task 0 M4 Pro with the same resources, AC
power and desktop activity. No thermal warning was reported. The default
remains `graph`. No warp or earlier stage was changed for this experiment.

The new [Metal kernel](runtime/src/kernels/stage4.metal) copies raw f16
bits from eight buffers into one NHWC input. The order is RGB A/B,
warped features A/B, timestep, mask, eight previous features and flow.
The 32-channel variant writes four additional positive zeros per pixel.
Its first convolution uses [3, 3, 32, 16] HWIO weights. Each of nine
spatial taps gets four zero input rows, leaving the bias untouched.
Only a selected gather backend compiles the shader at open and allocates
one reusable private scratch buffer.

| Base | 28 channels | 32 channels |
|---|---|---|
| `graph` | `gather28` | `gather32` |
| `combined-prep` (Tasks 1–3) | `combined28` | `combined32` |

### Integrated timing

The Task 2 driver runs one warmed release process per backend. Evaluation
is serial, with balanced order across identical cached source pairs.
Each fixture visits each position equally often. The 4K HQ cases use
two separate three-process groups to limit memory. Compare each gather
with its own base there. Other rows interleave all six processes.
The first frame primes the cache, followed by three warmup pairs. The
fixture is the Task 0 synthetic RGB16 loop. The plugin measurements time
`Session::process` with callbacks, excluding decoder, encoder and driver
waits. The bare runtime uses `Pair::batch`. Split measures just stage 4
in the synchronised pipeline. **All gather times here include packing.**

Mean milliseconds per pair. The last number in each case is phase count.
The percentage pairs are throughput gains for 28 / 32 channels relative
to the corresponding base, computed from unrounded means.

| Case | Pairs | Graph | 28 | 32 | Tasks 1–3 | +28 | +32 | Alone | Added to 1–3 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 24 | 83.280 | 75.243 | 74.520 | 51.927 | 44.048 | 43.090 | +10.68% / +11.76% | +17.89% / +20.51% |
| plugin-1920-balanced-1 | 24 | 22.437 | 21.181 | 20.773 | 16.905 | 15.429 | 15.347 | +5.93% / +8.01% | +9.57% / +10.15% |
| plugin-1920-fast-1 | 24 | 10.522 | 10.515 | 10.409 | 9.706 | 9.611 | 9.383 | +0.07% / +1.09% | +0.99% / +3.44% |
| plugin-1920-hq-1 | 48 | 79.734 | 72.073 | 71.139 | 49.966 | 42.411 | 41.646 | +10.63% / +12.08% | +17.82% / +19.98% |
| plugin-1920-hq-3 | 24 | 233.047 | 210.979 | 207.583 | 143.292 | 120.007 | 118.542 | +10.46% / +12.27% | +19.40% / +20.88% |
| plugin-3840-balanced-1 | 24 | 89.123 | 81.636 | 80.625 | 58.878 | 51.105 | 50.388 | +9.17% / +10.54% | +15.21% / +16.85% |
| plugin-3840-fast-1 | 24 | 32.360 | 30.430 | 30.656 | 26.784 | 24.910 | 24.731 | +6.34% / +5.56% | +7.52% / +8.30% |
| plugin-3840-hq-1 | 24 | 322.659 | 290.326 | 289.008 | 202.642 | 170.089 | 165.967 | +11.14% / +11.64% | +19.14% / +22.10% |
| split-1920-hq-1 | 24 | 20.851 | 13.396 | 12.754 | 17.164 | 9.383 | 8.630 | +55.65% / +63.49% | +82.94% / +98.90% |

At 1080p HQ both gathers beat their matching base on all 48 one-phase
pairs. Alone, 28 saved 7.661 ms and 32 saved 8.595 ms. With Tasks 1–3,
the respective savings were 7.555 and 8.320 ms. Against Graph, the
combined variants reached 1.880× and 1.915× throughput. The faster
configuration generated 24.01 frames/s, still 8.35 ms per pair over
the 33.3 ms target before decode and export.

At 4K HQ both combined variants beat the Tasks 1–3 base on all 24 pairs.
The 32-channel version beat 28 on 21/24 combined pairs but only 12/24
standalone pairs. At 1080p fast the 28-channel standalone difference was
only 0.007 ms. Results on the smaller tiers warrant separate decisions.

### 1080p HQ confirmation

An independent repeat, 48 pairs per variant, ran under different desktop
load. Graph took 86.652 ms and the gathers alone took 78.783 and 77.612 ms
(+9.99% and +11.65%). Tasks 1–3 took 55.968 ms and the combined variants
took 47.664 and 46.749 ms (+17.42% and +19.72%). Combined 32 beat combined
28 on 43/48 pairs in the original run and 41/48 in the repeat. Their
paired median differences were 0.880 and 1.085 ms. All samples are included.

### Diagnostic controls

An extra command-buffer wait after the gather makes the next command
start from a prepacked input. These section times include submission and
synchronisation. The first sequential controls ran under changing load.
The mean graph times for standalone 28 and 32 were 12.86 and 11.18 ms,
but for combined 28 and 32 they were 16.87 and 15.52 ms. Even stage 3
in those combined trials averaged 19.09 and 20.75 ms versus about 10 ms
in the integrated comparison. The interleaved repeat below addresses
the ordering issue. Neither control replaces the integrated measurements.

Interleaved control means in ms (32 one-phase pairs per candidate, 1080p HQ).
Allocation columns are sampled Metal peaks in MiB in separate runs at
each HQ size using the Task 0 memory sampler. They can miss transient
allocations and include the model and graph workspaces.

| Backend | Pack | Prepacked graph | 1080p MiB | 4K MiB |
|---|---:|---:|---:|---:|
| graph | — | — | 832.2 | 3222.7 |
| gather28 | 1.472 | 11.689 | 831.8 | 3221.0 |
| gather32 | 1.496 | 10.779 | 847.8 | 3284.7 |
| combined-prep | — | — | 792.2 | 3126.5 |
| combined28 | 1.473 | 7.703 | 695.8 | 2740.7 |
| combined32 | 1.496 | 6.779 | 711.7 | 2804.5 |

The 32-channel pack took about 0.02 ms longer, while the graph after it
was about 0.92 ms faster with Tasks 1–3. This isolates the advantage to
the changed graph input and convolution shape without identifying the
specific MPSGraph kernel. The 32-channel buffer costs an extra 15.94 MiB
at 1080p HQ and 63.75 MiB at 4K HQ over 28. Sampled peak allocation for
combined 32 stayed below Tasks 1–3 alone at both sizes. Prefer combined
32 for further HQ measurements on this machine. Keep 28 as the narrower
alternative and Graph as the default.

### Exactness

Each of the four variants ran the full cached parity grid against Graph
(128×64, padded 130×66, 1080p and 4K, all tiers, three consecutive pairs,
phases 0.2, 0.5 and 0.8). After each phase, the test reads the actual
private packing buffer and separately executes the original stage 4
concatenations on the same live sources. Stage 3's accumulated state
remains in the opposite slots after stage 4. Readbacks and the reference
executable are test-only.

Per candidate, all 3,491,905,536 non-padding f16 input values matched,
as did 623,554,560 raw stage 4 flow and mask values and 1,121,555,376
BGRA bytes in 108 frames. Both 32-channel variants additionally matched
the expected positive-zero bit pattern in all 498,843,648 padding values
per variant. Exactness applies to the tested fixtures and device. Changed
convolution dimensions could select other arithmetic on another GPU or OS.

All four candidates passed the independent full-size Swift oracle
(108 RGB16 outputs each), legacy stream-history test and all 19 plugin
unit tests per backend.

### Reproduce Task 6a

Rebuild both release examples using the Task 0 commands. Use fresh output
directories and point `RIFE_SWIFT_REFERENCE` at the preserved Swift bundles
and library. Run correctness tests and benchmarks separately.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib packed_ -- --ignored --nocapture --test-threads=1
for backend in gather28 gather32 combined28 combined32; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
python3 runtime/examples/compare-pruning.py /tmp/rife-stage4 --gather
python3 runtime/examples/compare-pruning.py /tmp/rife-stage4-repeat --gather --confirm
python3 runtime/examples/compare-pruning.py /tmp/rife-stage4-controls --gather --controls
```

## Task 4 — Intermediate warps

The four intermediate warps each used nine dispatches (one flow split,
four texture warps and four conversions). The new Metal path reads the
accumulated half4 flow and samples RGB and features with the original
pixel-centred linear clamp sampler. It stores half values directly into
the existing packed buffers. The side variant dispatches twice per warp.
The both variant dispatches once. Neither changes resizing, accumulation,
cancellation boundaries or the final full-resolution warp.

The fused paths omit two RG16Float and four RGBA16Float scratch textures.
At 40 bytes per padded internal pixel this removes 79.69 MiB at 1080p HQ
and 318.75 MiB at 4K HQ before allocation alignment. These are nominal
payload sizes. Graph remains the default.

### Paired measurements

M4 Pro, active desktop, release build. Same warmed inputs and alternating
calls as Task 6a. Times are means in ms per call, excluding decode and
encode. The final number in each case is the number of generated frames
per call. The three-phase row therefore measures a whole three-frame
batch. Graph and combined32 each have their own two variants. The two
percentage columns give throughput change against the respective base
in side / both order. 4K HQ uses separate triplets to bound memory.
The split row sums the four separately synchronised warp commands at
1080p HQ and is diagnostic only.

| Case | Pairs | Graph | Side | Both | combined32 | + side | + both | Standalone gain | Incremental gain |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 24 | 80.660 | 77.656 | 77.854 | 41.171 | 38.343 | 38.139 | +3.87% / +3.60% | +7.37% / +7.95% |
| plugin-1920-balanced-1 | 24 | 23.792 | 22.894 | 22.777 | 15.757 | 15.324 | 15.033 | +3.92% / +4.46% | +2.83% / +4.82% |
| plugin-1920-fast-1 | 24 | 10.907 | 10.521 | 10.440 | 9.631 | 9.443 | 9.422 | +3.66% / +4.47% | +1.99% / +2.22% |
| plugin-1920-hq-1 | 48 | 81.675 | 78.872 | 79.056 | 44.034 | 40.028 | 39.473 | +3.55% / +3.31% | +10.01% / +11.56% |
| plugin-1920-hq-3 | 24 | 246.080 | 239.333 | 244.199 | 126.182 | 116.595 | 114.908 | +2.82% / +0.77% | +8.22% / +9.81% |
| plugin-3840-balanced-1 | 24 | 96.592 | 94.830 | 94.524 | 56.630 | 53.457 | 52.782 | +1.86% / +2.19% | +5.94% / +7.29% |
| plugin-3840-fast-1 | 24 | 32.733 | 31.106 | 31.380 | 23.862 | 23.149 | 23.195 | +5.23% / +4.31% | +3.08% / +2.87% |
| plugin-3840-hq-1 | 24 | 393.169 | 373.651 | 378.121 | 191.860 | 181.429 | 180.720 | +5.22% / +3.98% | +5.75% / +6.16% |
| split warp sum | 24 | 6.006 | 3.434 | 3.144 | 6.047 | 3.435 | 3.113 | +74.91% / +91.01% | +76.03% / +94.25% |
| plugin-1920-hq-1 repeat | 48 | 93.091 | 91.338 | 89.815 | 50.940 | 48.178 | 50.305 | +1.92% / +3.65% | +5.73% / +1.26% |

Single-dispatch plugin comparisons, ms per generated frame. P95 uses the
nearest rank. Wins compare matched calls.

| Case | Base | Median paired saving | Wins | Base P95 | Both P95 |
|---|---|---:|---:|---:|---:|
| plugin-1920-hq-1 | Graph | 2.748 | 46/48 | 87.922 | 82.511 |
| plugin-1920-hq-1 | combined32 | 2.925 | 48/48 | 44.659 | 42.018 |
| plugin-3840-hq-1 | Graph | 14.223 | 17/24 | 441.494 | 478.625 |
| plugin-3840-hq-1 | combined32 | 12.004 | 24/24 | 210.836 | 200.849 |
| plugin-1920-hq-1 repeat | Graph | 3.291 | 40/48 | 104.182 | 113.834 |
| plugin-1920-hq-1 repeat | combined32 | 2.938 | 42/48 | 62.452 | 74.068 |

In the first 1080p HQ comparison, a 124 ms combined32 sample inflated the
mean saving. In the repeat, combined32-both took 147 and 105 ms on two
calls, reducing its mean improvement to 1.26% and worsening P95. All
samples are retained. The paired median saving was 2.93 ms in both
runs to within 0.01 ms. The split measurement also suggests about 3 ms
saved across the four warps. These runs do not establish idle performance.

A third 1080p HQ run limited to the three combined paths gave the
following results over 96 matched plugin calls each.

| Backend | Mean ms | P95 ms | Median paired saving ms | Throughput gain | Wins vs combined32 |
|---|---:|---:|---:|---:|---:|
| combined32 | 41.637 | 43.076 | — | — | — |
| combined32-side | 38.955 | 40.274 | 2.626 | 6.88% | 96/96 |
| combined32-both | 38.768 | 39.779 | 2.825 | 7.40% | 96/96 |

Prefer combined32-both for the next HQ experiment. It beat the two-dispatch
version in 65 of 96 calls, a small 0.186 ms median advantage. Neither
layout was consistently faster across all workloads. At 38.768 ms the
single-dispatch path is still 5.47 ms above the 33.3 ms goal.

### Accuracy

All four variants matched Graph bit for bit across all tiers at 128×64,
padded 130×66, 1080p and 4K, with three consecutive cached pairs and
phases 0.2, 0.5 and 0.8. Per variant this covered 623,554,560 raw final
stage flow and mask values and 1,121,555,376 BGRA bytes. Each also passed
108 RGB16 comparisons against Swift, the legacy history test and 19
plugin tests. Both kernel layouts separately matched all 114,688 half
values in a direct RGB and feature test with signed fractional motion,
zero flow and offsets beyond every edge.

On a 30 fps real clip, 121 source frames (720×720 scaled to 1080×1080
and padded to 1920×1080) produced 60 withheld midpoints per backend.
All five alternatives including combined32 matched Graph byte for byte
at HQ before encoding. Identical predictions give identical scores
against any common reference. This checks preservation, not absolute
quality. The original native 1080p handheld fixture was not identified
and the wider multi-clip quality suite remains outstanding.

### Reproduce Task 4

Build the Task 0 release examples and set `RIFE_SWIFT_REFERENCE` as for
Task 6a. Use fresh benchmark directories. The video test accepts raw
1920×1080 BGRA on stdin.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib fused_ -- --ignored --skip fused_video_midpoints --nocapture --test-threads=1
ffmpeg -loglevel error -i "$CLIP" -frames:v 121 -vf 'scale=1080:1080,pad=1920:1080:420:0' -pix_fmt bgra -f rawvideo - | cargo test --release --locked -p rife-runtime --lib fused_video_midpoints -- --ignored --nocapture
for backend in warp-side warp-both combined32-side combined32-both; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task4-grid --warp
python3 runtime/examples/compare-pruning.py /tmp/rife-task4-repeat --warp --confirm
python3 runtime/examples/compare-pruning.py /tmp/rife-task4-combined --warp --combined-only
```

## Task 5 — Warp and downsample

At each even scale s the centre of a destination pixel lies halfway
between source texels in both axes. For each axis the two source indices
are `s * destination + s/2 - 1` and the next index. Each of the four
neighbours uses its own accumulated flow at the original resolution.
Both sides keep the pixel-centred, linear, edge-clamped hardware sampler.
The kernel sums four half samples in float and rounds the mean to half.
The graph consumes the smaller RGB and feature views directly and still
resizes timestep, mask, recurrent features and flow. It reuses the existing
scratch buffers because the last intermediate warp needs their full size.

- `down84` fuses scales 8 and 4, sampling 6.25% and 25% of the original
  grid respectively. `down842` adds scale 2, which samples the whole grid
  but writes only a quarter as many pixels.
- Standalone runs use Graph elsewhere, including the unmodified scale 1
  warp. The changed stages necessarily resize the remaining inputs before
  concatenation, so the standalone delta includes that local graph change.
- `combined32-down84` and `combined32-down842` start from `combined32-both`
  (Tasks 1–4 and 6a). Their incremental changes measure the effect on
  the already optimised path. The default stays Graph.

### Measurements

M4 Pro, release builds, active desktop. Same paired method as Task 4,
with a prime and three warmups excluded. Means in ms per call. The last
number of each case is the phase count, so the three-phase time is for
the whole batch. The plugin boundary excludes decode and encode. The
split row sums four separately synchronised 1080p HQ warp sections and
excludes graph time. 4K HQ ran in separate triplets to limit memory.
Gains compare throughput against each triplet's baseline in 84 / 842 order.

| Case | Pairs | Graph | 84 | 842 | combined32-both | +84 | +842 | Standalone gain | Incremental gain |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 24 | 78.906 | 61.816 | 54.623 | 37.510 | 36.670 | 36.339 | +27.65% / +44.46% | +2.29% / +3.22% |
| plugin-1920-balanced-1 | 24 | 23.523 | 19.998 | 18.270 | 14.783 | 14.462 | 14.387 | +17.63% / +28.76% | +2.22% / +2.75% |
| plugin-1920-fast-1 | 24 | 12.827 | 12.371 | 12.122 | 11.048 | 11.003 | 11.016 | +3.69% / +5.82% | +0.41% / +0.28% |
| plugin-1920-hq-1 | 48 | 85.790 | 67.674 | 59.757 | 41.463 | 41.202 | 40.261 | +26.77% / +43.56% | +0.63% / +2.99% |
| plugin-1920-hq-3 | 24 | 244.859 | 189.544 | 166.313 | 113.454 | 111.858 | 109.646 | +29.18% / +47.23% | +1.43% / +3.47% |
| plugin-3840-balanced-1 | 24 | 97.562 | 78.355 | 70.482 | 52.822 | 51.258 | 51.003 | +24.51% / +38.42% | +3.05% / +3.57% |
| plugin-3840-fast-1 | 24 | 45.581 | 37.774 | 43.371 | 39.482 | 38.300 | 35.326 | +20.67% / +5.10% | +3.09% / +11.77% |
| plugin-3840-hq-1 | 24 | 465.261 | 399.482 | 372.450 | 218.578 | 218.603 | 211.509 | +16.47% / +24.92% | -0.01% / +3.34% |
| split warp sum | 24 | 5.931 | 3.824 | 2.922 | 3.148 | 2.379 | 2.196 | +55.13% / +102.99% | +32.35% / +43.34% |

For the 842 variants, median paired savings and nearest-rank P95 times
in ms per generated frame follow.

| Case | Base | Median saving | Wins | Base P95 | 842 P95 |
|---|---|---:|---:|---:|---:|
| plugin-1920-hq-1 | Graph | 26.143 | 48/48 | 92.664 | 64.116 |
| plugin-1920-hq-1 | combined32-both | 1.282 | 37/48 | 45.146 | 43.326 |
| plugin-3840-hq-1 | Graph | 97.201 | 23/24 | 543.702 | 482.520 |
| plugin-3840-hq-1 | combined32-both | 6.214 | 17/24 | 265.918 | 251.407 |

The standalone speedup overlaps with Task 2. At 1080p HQ the sum of
split stage 1–3 graph means fell from 38.38 to 16.93 ms standalone, but
only from 17.40 to 17.00 ms on the combined path. The four warp commands
fell from 3.15 to 2.20 ms on the combined path. These diagnostics have
extra synchronization and should not be added to predict plugin latency.

Longer paired plugin runs used only combined32-both (base) and its two
Task 5 variants. Each row covers 96 one-phase calls.

| Case | Variant | Mean ms | P95 ms | Median paired saving ms | Wins | Throughput gain |
|---|---|---:|---:|---:|---:|---:|
| plugin-1920-hq-1 | base | 52.659 | 72.746 | — | — | — |
| plugin-1920-hq-1 | 84 | 51.712 | 67.361 | 0.897 | 67/96 | +1.83% |
| plugin-1920-hq-1 | 842 | 51.136 | 69.478 | 1.594 | 75/96 | +2.98% |
| plugin-1920-fast-1 | base | 8.932 | 9.672 | — | — | — |
| plugin-1920-fast-1 | 84 | 8.877 | 9.288 | 0.038 | 53/96 | +0.62% |
| plugin-1920-fast-1 | 842 | 8.852 | 9.420 | 0.023 | 50/96 | +0.90% |
| plugin-3840-fast-1 | base | 22.932 | 24.255 | — | — | — |
| plugin-3840-fast-1 | 84 | 22.727 | 23.863 | 0.134 | 53/96 | +0.90% |
| plugin-3840-fast-1 | 842 | 22.624 | 24.135 | 0.282 | 61/96 | +1.36% |

Prefer combined32-down842 for HQ on this machine. Its 1080p HQ
throughput gain reproduced at 2.98% despite the slower second run.
At 4K HQ it won 17/24 pairs. For Fast the initial 4K mean gain of 11.77%
was unstable (10/24 wins, negative median saving). The longer runs
showed 0.023 ms median saving at 1080p and 0.282 ms at 4K. There is
little evidence of a useful benefit at 1080p Fast.

### Accuracy

The acceptance criterion was bitwise agreement. On this device each of
the four paths matched Graph on 623,554,560 raw final flow and mask half
values and 1,121,555,376 output bytes across the Task 4 grid (four sizes,
three tiers, three successive cached pairs, three phases). Direct checks
of both sides' RGB and signed feature buffers against the upstream warp
followed by MPSGraph resize matched all 37,632 half values across scales
8, 4 and 2, including fractional displacements and clamped borders.

An early test process crashed on exit in the MPSGraph compiler after
the assertions passed. The fixture now reuses one engine and executes
its graphs before the direct checks. Five consecutive processes exited
cleanly. This addresses the observed test failure without establishing
the underlying cause inside MPSGraph.

Each path passed all 108 full-size Swift RGB16 comparisons, the legacy
history check and 19 plugin tests. All 60 predicted midpoints per variant
also matched Graph byte for byte on the same real clip as Task 4 (121
frames at 30 fps scaled from 720×720 and padded to 1920×1080). This
checks temporal preservation on that clip. Native 1080p handheld and
the broader multi-clip quality suite remain unverified.

### Reproduce Task 5

Build the Task 0 release examples and set `RIFE_SWIFT_REFERENCE` as for
Task 6a. Use fresh benchmark directories. The video test accepts raw
1920×1080 BGRA on stdin.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib downsample_ -- --ignored --nocapture --test-threads=1
cargo test --release --locked -p rife-runtime --lib fused_border_samples -- --ignored --nocapture
ffmpeg -loglevel error -i "$CLIP" -frames:v 121 -vf 'scale=1080:1080,pad=1920:1080:420:0' -pix_fmt bgra -f rawvideo - | cargo test --release --locked -p rife-runtime --lib fused_video_midpoints -- --ignored --nocapture
for backend in down84 down842 combined32-down84 combined32-down842; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task5-grid --downsample
python3 runtime/examples/compare-pruning.py /tmp/rife-task5-combined --downsample --combined-only
python3 runtime/examples/compare-pruning.py /tmp/rife-task5-fast --downsample --combined-only --fast
```

## Task 6b — Packed inputs for stages 0–3

The Metal gather resizes directly into the next convolution's NHWC input.
At stage 0 it reads RGB, encoder features and the constant phase. Stages
1–3 also need mask, recurrent features and flow. Each flow component
rounds to half after the four-tap average and before displacement scaling.
On the combined path, the kernel reads Task 5's already resized RGB and
feature pairs directly. Stage 4 remains unchanged.

| Variant | Base | Stage 0 | Stages 1–3 |
|---|---|---:|---:|
| early | Graph | 15 | 28 |
| early-padded | Graph | 15 | 32 |
| combined-early | combined32-down842 | 15 | 28 |
| combined-early-padded | combined32-down842 | 15 | 32 |

The padded paths append four zeros per pixel and four zero input rows to
each spatial tap of the first convolution in stages 1–3. Combined variants
reuse the existing stage 4 buffer in command order. Standalone variants
allocate one buffer large enough for stage 3, a quarter of the internal
pixel count times the selected depth times two bytes.

### Rejected stage 0 padding

The initial 16/32 experiment matched at 1080p and 4K but changed outputs
in five of twelve grid cases. Padding just stage 0 reproduced the failures,
including 6,342 changed BGRA bytes over nine frames at 128×64 HQ. Padding
only stage 1, 2 or 3 passed all six small cases individually. Changing
the convolution shape may change the arithmetic selected by MPSGraph.
The exact internal mechanism is unconfirmed. The 16-channel option was
removed. In an exploratory 48-pair 1080p HQ run, 16/32 took 36.044 ms
combined versus 36.328 ms for 15/28. This comparison changes two widths
and cannot attribute the difference to stage 0. It is excluded below.

### Paired measurements

M4 Pro, release builds, warmed alternating calls on an active desktop.
All times include packing. Means are ms per call, excluding decode and
encode. The last number of each case is the phase count, so a three-phase
call produces three frames. The split row sums separately synchronised
stage 0–3 commands at 1080p HQ. 4K HQ used separate triplets to limit
memory. Gains are throughput relative to each triplet's own base in
28 / 32 order. Standalone replaces the original input concatenations and
resizes, so its savings overlap with Tasks 2 and 5.

| Case | Pairs | Graph | 28 | 32 | combined32-down842 | +28 | +32 | Standalone gain | Incremental gain |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 24 | 79.515 | 52.166 | 51.468 | 36.507 | 34.758 | 34.318 | +52.43% / +54.49% | +5.03% / +6.38% |
| plugin-1920-balanced-1 | 24 | 22.786 | 18.282 | 18.130 | 14.415 | 14.321 | 14.207 | +24.64% / +25.68% | +0.66% / +1.47% |
| plugin-1920-fast-1 | 24 | 10.270 | 9.803 | 9.689 | 8.808 | 8.852 | 8.734 | +4.76% / +5.99% | -0.50% / +0.85% |
| plugin-1920-hq-1 | 48 | 83.647 | 54.678 | 54.121 | 39.081 | 37.409 | 36.747 | +52.98% / +54.56% | +4.47% / +6.35% |
| plugin-1920-hq-3 | 24 | 236.547 | 152.563 | 150.779 | 106.641 | 101.041 | 100.197 | +55.05% / +56.88% | +5.54% / +6.43% |
| plugin-3840-balanced-1 | 24 | 91.878 | 63.457 | 65.082 | 48.033 | 45.713 | 45.093 | +44.79% / +41.17% | +5.08% / +6.52% |
| plugin-3840-fast-1 | 24 | 31.611 | 26.876 | 26.867 | 22.894 | 22.555 | 22.353 | +17.62% / +17.66% | +1.51% / +2.42% |
| plugin-3840-hq-1 | 24 | 330.526 | 213.231 | 211.496 | 146.686 | 137.319 | 136.386 | +55.01% / +56.28% | +6.82% / +7.55% |
| split stages 0–3 | 24 | 45.897 | 18.695 | 18.292 | 19.900 | 18.344 | 17.795 | +145.50% / +150.91% | +8.48% / +11.83% |

Paired plugin comparisons for 15/32. P95 is nearest rank. Times in ms.

| Case | Base | Median paired saving | Wins | Base P95 | 15/32 P95 |
|---|---|---:|---:|---:|---:|
| plugin-1920-hq-1 | Graph | 28.279 | 48/48 | 91.364 | 59.618 |
| plugin-1920-hq-1 | combined32-down842 | 2.162 | 46/48 | 43.436 | 40.386 |
| plugin-3840-hq-1 | Graph | 118.208 | 24/24 | 350.527 | 220.733 |
| plugin-3840-hq-1 | combined32-down842 | 11.391 | 23/24 | 154.388 | 143.093 |

Longer combined-only comparison with 96 matched one-phase plugin calls.
The base is combined32-down842.

| Case | Variant | Mean ms | P95 ms | Median paired saving ms | Wins | Throughput gain |
|---|---|---:|---:|---:|---:|---:|
| plugin-1920-hq-1 | base | 38.832 | 41.535 | — | — | — |
| plugin-1920-hq-1 | 28 | 37.251 | 39.645 | 1.538 | 89/96 | +4.24% |
| plugin-1920-hq-1 | 32 | 36.742 | 38.631 | 1.984 | 94/96 | +5.69% |

Prefer combined-early-padded for HQ on this machine. It beat the native
width combined path in 65/96 calls by a paired median of 0.462 ms. The
main benefit came from stage 3. In the split diagnostic its mean fell
from 9.275 to 7.654 ms including packing. Stages 0–2 together saved
0.484 ms. At 1080p Fast the mean saving against the base was only
0.074 ms. These are warmed runtime and plugin timings on one device,
not sustained export measurements.

### Accuracy

Each retained variant matched all 1,153,088,784 logical half values at
the four packed convolution inputs, checked against separate MPSGraph
executables on the same live feeds. Both padded variants also produced
positive-zero bits for every one of the 163,683,072 padding values per
variant. The checks read back each stage before buffer reuse. They are
test-only and absent from the timing runs.

Each variant matched Graph on 623,554,560 raw stage 4 flow and mask
values and 1,121,555,376 BGRA bytes. Coverage was 128×64, padded 130×66,
1080p and 4K, all three tiers, three cached pairs and phases 0.2, 0.5
and 0.8. Exactness is specific to these fixtures and device.

Each variant also passed 108 independent Swift RGB16 comparisons, the
legacy stream-history check and 19 plugin tests. The 60 predicted
midpoints on the Task 4 real clip matched Graph byte for byte before
encoding. This clip was scaled from 720×720 and padded to 1920×1080.
The original native 1080p handheld and broader multi-clip suite remain
unverified.

### Reproduce Task 6b

Build the Task 0 release examples and set `RIFE_SWIFT_REFERENCE` as for
Task 6a. Use fresh benchmark directories. The video test accepts raw
1920×1080 BGRA on stdin.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib early_ -- --ignored --nocapture --test-threads=1
ffmpeg -loglevel error -i "$CLIP" -frames:v 121 -vf 'scale=1080:1080,pad=1920:1080:420:0' -pix_fmt bgra -f rawvideo - | cargo test --release --locked -p rife-runtime --lib fused_video_midpoints -- --ignored --nocapture
for backend in early early-padded combined-early combined-early-padded; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task6b-grid --early
python3 runtime/examples/compare-pruning.py /tmp/rife-task6b-combined --early --combined-only
```

## Task 7 — Output fusion

All changes are opt-in. The default remains Graph. Each variant can run
on Graph or on the Task 6b baseline (`combined-early-padded`, labelled
6b in the tables). Use the `combined-` prefix for the latter.

- `stage-output` exposes the half output of the existing MPSGraph
  transposed convolution, 52 channels or 20 for pruned stage 4. One
  Metal dispatch per stage indexes the four shuffle phases, upsamples
  at pixel centres, scales flow, slices and accumulates flow and mask.
  Stage 0 writes directly. Only stages 0–3 write recurrent features.
  Two startup probes select the flow and mask addition rounding for each
  shape, including round-to-nearest with ties away from zero. The backend
  reports an error if neither supported rounding rule matches.
- `final-warp` reads the final accumulated state, interpolates it at
  lower tiers, samples both full-size textures, applies sigmoid and
  blends into the output texture. This replaces four dispatches with
  one and omits two RG16Float textures and two RGB half buffers.
- `output` combines those two changes. The last convolution scratch is
  reused between stages. Its largest payload is 26 bytes per internal
  pixel on Graph and 10 on 6b. The final warp removes 20 bytes per padded
  full-size pixel. These are buffer and texture payloads, not measured
  peak allocations. Graph workspaces may change.
- `prep-fusion` is a separate lower-tier experiment combining full-size
  BGRA conversion with downsampled RGB preparation. It retains the
  existing HQ path and is excluded from `output`.

### Measurement boundaries

M4 Pro, release plugin, active desktop. Alternate warm engines using
balanced call order with identical input checks. Exclude the first four
calls (prime and warmup), startup, decode and encode. Times are means
in ms per plugin call. The last number of a case is its phase count.
A three-phase call generates three frames. Percentages are throughput
gains relative to the base in the same row. The two bases were measured
in separate groups for the breakdown. Use the matched comparison for
cross-base speedups. Machine load varied substantially.

For HQ, the first experiment is stage output alone. For Balanced and
Fast it is the separate prep experiment. Final is the final warp alone.
Both always means stage output plus final warp.

| Case | Base | Pairs | Base ms | Stage (HQ) or prep | Final | Both |
|---|---|---:|---:|---:|---:|---:|
| 1920-balanced-1 | Graph | 32 | 24.346 | 24.448 (-0.42%) | 23.503 (+3.58%) | 22.547 (+7.98%) |
| 1920-fast-1 | Graph | 32 | 12.096 | 11.908 (+1.58%) | 11.372 (+6.37%) | 11.287 (+7.17%) |
| 1920-hq-1 | Graph | 48 | 97.354 | 89.849 (+8.35%) | 97.022 (+0.34%) | 89.475 (+8.81%) |
| 1920-hq-3 | Graph | 16 | 366.081 | 321.583 (+13.84%) | 367.652 (-0.43%) | 326.295 (+12.19%) |
| 3840-balanced-1 | Graph | 32 | 101.810 | 102.048 (-0.23%) | 100.662 (+1.14%) | 93.128 (+9.32%) |
| 3840-fast-1 | Graph | 32 | 33.957 | 34.145 (-0.55%) | 32.214 (+5.41%) | 31.331 (+8.38%) |
| 3840-hq-1 | Graph | 16 | 448.383 | 399.508 (+12.23%) | 451.647 (-0.72%) | 406.985 (+10.17%) |
| 1920-balanced-1 | 6b | 32 | 15.268 | 15.976 (-4.43%) | 14.788 (+3.24%) | 13.166 (+15.96%) |
| 1920-fast-1 | 6b | 32 | 10.111 | 10.068 (+0.43%) | 8.825 (+14.57%) | 8.964 (+12.79%) |
| 1920-hq-1 | 6b | 48 | 45.112 | 37.974 (+18.80%) | 44.572 (+1.21%) | 37.425 (+20.54%) |
| 1920-hq-3 | 6b | 16 | 125.161 | 103.730 (+20.66%) | 122.697 (+2.01%) | 102.725 (+21.84%) |
| 3840-balanced-1 | 6b | 32 | 53.322 | 53.398 (-0.14%) | 51.866 (+2.81%) | 45.245 (+17.85%) |
| 3840-fast-1 | 6b | 32 | 24.640 | 24.409 (+0.95%) | 22.892 (+7.63%) | 20.681 (+19.14%) |
| 3840-hq-1 | 6b | 16 | 172.724 | 144.607 (+19.44%) | 170.580 (+1.26%) | 143.558 (+20.32%) |
| 1920-hq-1 repeat | 6b | 96 | 44.548 | 37.907 (+17.52%) | 44.286 (+0.59%) | 37.462 (+18.92%) |

HQ paired savings and nearest-rank P95 times in ms for both output changes.

| Case | Base | Median saving | Wins | Base P95 | Both P95 |
|---|---|---:|---:|---:|---:|
| 1920-hq-1 | Graph | 7.601 | 48/48 | 105.552 | 101.388 |
| 3840-hq-1 | Graph | 35.513 | 16/16 | 547.154 | 501.362 |
| 1920-hq-1 | 6b | 7.407 | 48/48 | 48.817 | 40.166 |
| 3840-hq-1 | 6b | 28.584 | 16/16 | 184.193 | 149.782 |
| 1920-hq-1 repeat | 6b | 7.299 | 94/96 | 49.733 | 43.032 |

In the 96-pair repeat, combined-output beat combined-stage-output in
65/96 calls with a 0.398 ms median saving. In a separate 16-pair split
diagnostic on 6b, the five graphs plus accumulation fell from 34.136 to
27.240 ms with stage-output. The final warp section alone fell from
1.016 to 0.627 ms with final-warp. These sums include extra command
buffer waits and exclude startup probes. The original diagnostic harness
expected no HQ rounding probes and stopped on a command count assertion.
After accounting for the two probes the full benchmark was rerun.
The first completed Graph comparison before that stop was 81.631 to
75.043 ms (+8.78%). Retain separate prep as an experiment only. The
lower-tier results show no consistent win from it.

### Matched 1080p HQ comparison

A final run interleaved all four main configurations for 48 one-phase
plugin calls each. Gains use the matching base within this run.

| Backend | Mean ms | P95 ms | Throughput gain |
|---|---:|---:|---:|
| graph | 80.739 | 85.848 | — |
| output | 74.335 | 77.976 | +8.61% vs Graph |
| combined-early-padded | 35.903 | 38.064 | — |
| combined-output | 30.238 | 31.775 | +18.74% vs 6b |

Both output paths won 48/48 pairs over their respective bases. The
combined path delivered 2.67× Graph throughput and met 33.3 ms in
47/48 calls (maximum 36.372 ms). The 96-pair repeat in the breakdown
above had a 37.462 ms mean under higher load. The improvement reproduced,
but meeting the frame budget depends on load. This is not a sustained
30→60 playback or export measurement. Prefer combined-output for HQ.

### Accuracy

Each of the eight variants matched Graph bit for bit on 623,554,560 raw
stage 4 flow and mask half values and 1,121,555,376 BGRA bytes. The
cached grid includes 128×64, padded 130×66, 1080p and 4K, three tiers,
three consecutive pairs and phases 0.2, 0.5 and 0.8. The test shader
additionally writes the stage 4 deltas for readback. The release path
without those writes passed all 108 RGB16 comparisons per backend with
the independent Swift oracle, legacy history and all 19 plugin tests.

Each variant matched all 60 predicted midpoints per tier on the Task 4
clip (121 frames, 30 fps, scaled from 720×720 and padded to 1920×1080).
These comparisons establish preservation for the tested device and
fixtures. The original native 1080p handheld and broader multi-clip
quality suite remain unverified.

### Reproduce Task 7

Build the two release examples as in Task 0. Set `RIFE_SWIFT_REFERENCE`
as in Task 6a. Use fresh output directories and keep timing runs separate
from correctness checks. The example uses the square clip from Task 4.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib task7_ -- --ignored --nocapture --test-threads=1
for backend in stage-output final-warp output prep-fusion combined-stage-output combined-final-warp combined-output combined-prep-fusion; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
for tier in hq balanced fast; do
  ffmpeg -loglevel error -i "$CLIP" -frames:v 121 -vf 'scale=1080:1080,pad=1920:1080:420:0' -pix_fmt bgra -f rawvideo - | RIFE_VIDEO_TIER=$tier cargo test --release --locked -p rife-runtime --lib output_video_midpoints -- --ignored --nocapture
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task7-results --output
python3 runtime/examples/compare-pruning.py /tmp/rife-task7-repeat --output --confirm
python3 runtime/examples/compare-pruning.py /tmp/rife-task7-matched --output --matched
```

## Task 8 — Phase convolutions

Two opt-in paths keep the existing model and replace only the stride-2
transposed convolutions in stages 2, 3 and 4. `phases` starts from Graph
and interleaves the results before the regular pixel shuffle.
`combined-phases` starts from Task 7 (`combined-output`), retains 20
output channels for stage 4 and reads the phase-major tensor directly
in the stage output kernel. All other backends keep their original
convolutions. Graph remains the default.

For each axis, the reference sends input x and tap k to 2x + k − 1.
At output 2q + p the input q + d therefore uses tap 1 + p − 2d.
Even pixels use offsets −1 and 0, odd pixels use 0 and 1. Four ordinary
2×2 convolutions use explicit asymmetric zero padding and reordered HWIO
weights. The graphs concatenate the four phases and add the corresponding
bias once per output. Rearrangement happens at graph construction.
The combined path uses the existing Task 7 buffer with a quarter as many
spatial positions and four times the channel count.

### Accuracy decisions

A single 3×3 convolution with four groups of output channels and zero
weights outside each phase's footprint passed the isolated corner and
interior impulse checks but changed dense reductions. In the 8×12 probe
it differed from the reference on 5,166 of 19,968 stage 0 half values.
At 1080p HQ the all-stage version changed 3,499,729 BGRA bytes across
nine predictions. This candidate was removed.

Four 2×2 convolutions across all stages matched 1080p and 4K in the
cached grid, but failed on small inputs. Isolated dense probes reproduced
differences on grids including 2×3, 2×4 and 3×4. The exact reason inside
MPSGraph is unknown. With the model's 64-pixel alignment, the smallest
stage 2 input to the transpose is 4×4. Stages 0 and 1 can be smaller,
and the exploratory split profile found little benefit there. Both
retained backends leave those stages unchanged. The exploratory timing
logs cover rejected candidates and are excluded from the tables.

### Measurements

M4 Pro, release builds, active desktop. Use matching calls on warmed
engines in balanced order. The main grid and rerun interleave Graph,
phases, combined-output and combined-phases. The 96-pair HQ repeat
compares only the last two. Exclude startup, the prime and three warmups,
decode and encode. Means in ms per call include all layout conversions.
The last number of each case is the phase count, so the three-phase
row covers three frames per call. Gains compare throughput within each
pair. Compare backends within runs because load varied across runs.

| Case | Pairs | Graph | phases | Standalone gain | Task 7 | combined-phases | Incremental gain |
|---|---:|---:|---:|---:|---:|---:|---:|
| bare-1920-hq-1 | 16 | 127.870 | 119.539 | +6.97% | 42.683 | 38.923 | +9.66% |
| plugin-1920-balanced-1 | 32 | 34.375 | 36.533 | -5.91% | 18.778 | 17.622 | +6.56% |
| plugin-1920-fast-1 | 32 | 15.907 | 18.602 | -14.49% | 11.484 | 12.801 | -10.29% |
| plugin-1920-hq-1 | 48 | 112.038 | 106.441 | +5.26% | 41.404 | 37.460 | +10.53% |
| plugin-1920-hq-3 | 16 | 332.180 | 314.385 | +5.66% | 106.815 | 100.052 | +6.76% |
| plugin-3840-balanced-1 | 32 | 128.888 | 125.791 | +2.46% | 54.657 | 50.565 | +8.09% |
| plugin-3840-fast-1 | 32 | 47.711 | 45.830 | +4.11% | 28.023 | 26.090 | +7.41% |
| plugin-3840-hq-1 | 32 | 426.884 | 406.869 | +4.92% | 148.973 | 132.604 | +12.34% |
| plugin-1920-hq-1 repeat | 96 | — | — | — | 40.385 | 36.231 | +11.47% |
| plugin-1920-hq-1 rerun | 48 | 79.773 | 74.440 | +7.16% | 29.820 | 25.360 | +17.59% |
| plugin-1920-fast-1 repeat | 96 | 10.514 | 10.134 | +3.75% | 8.057 | 7.772 | +3.67% |
| plugin-3840-fast-1 repeat | 96 | 32.045 | 30.596 | +4.73% | 19.576 | 18.348 | +6.69% |

The HQ split diagnostic includes all five stages and accumulation.
On the combined path at 1080p it fell from 30.496 to 25.884 ms across
32 matched pairs. The stage 4 graph comparison alone fell from 10.052 to
7.893 ms, including the gather but excluding the subsequent Task 7
output dispatch. Extra waits make these figures diagnostic only. The
ordinary convolutions already give an end-to-end HQ gain without a new
custom tiled transpose. No hand-written convolution was added.

Median paired savings and nearest-rank P95 in ms for single-phase HQ
and Fast plugin calls. Positive savings mean the new path was faster.

| Case | Base | Median saving | Wins | Base P95 | Task 8 P95 |
|---|---|---:|---:|---:|---:|
| plugin-1920-fast-1 | Graph | -2.012 | 9/32 | 25.795 | 25.272 |
| plugin-1920-fast-1 | Task 7 | -0.106 | 15/32 | 16.205 | 17.609 |
| plugin-1920-hq-1 | Graph | 5.500 | 29/48 | 123.731 | 118.826 |
| plugin-1920-hq-1 | Task 7 | 4.102 | 34/48 | 47.986 | 44.409 |
| plugin-3840-fast-1 | Graph | 3.034 | 18/32 | 58.488 | 56.249 |
| plugin-3840-fast-1 | Task 7 | 1.796 | 17/32 | 33.503 | 33.421 |
| plugin-3840-hq-1 | Graph | 23.320 | 27/32 | 450.216 | 434.772 |
| plugin-3840-hq-1 | Task 7 | 11.606 | 24/32 | 169.422 | 155.943 |
| plugin-1920-hq-1 repeat | Task 7 | 4.123 | 65/96 | 46.053 | 43.070 |
| plugin-1920-hq-1 rerun | Graph | 5.307 | 48/48 | 81.161 | 75.335 |
| plugin-1920-hq-1 rerun | Task 7 | 4.349 | 48/48 | 30.525 | 25.892 |
| plugin-1920-fast-1 repeat | Graph | 0.336 | 84/96 | 11.021 | 10.771 |
| plugin-1920-fast-1 repeat | Task 7 | 0.275 | 80/96 | 9.127 | 8.351 |
| plugin-3840-fast-1 repeat | Graph | 1.565 | 91/96 | 33.357 | 31.857 |
| plugin-3840-fast-1 repeat | Task 7 | 1.231 | 92/96 | 20.524 | 19.257 |

The lower-latency 1080p HQ rerun averaged 25.360 ms with combined-phases
versus 29.820 ms with Task 7. The slowest of 48 calls took 26.414 ms.
Under heavier load the first run and the 96-pair repeat both averaged
over 33.3 ms. The median paired saving was 4.102–4.349 ms across the
three comparisons. This is a plugin benchmark, not a sustained export
or playback test. Prefer combined-phases for further HQ comparisons.
The initial 1080p Fast slowdown did not repeat. The 96-pair rerun saved
0.275 ms at the median with 80 wins.

### Temporary storage

Sampled bare runtime Metal allocation peaks in MiB at HQ, measured
separately with the Task 0 sampler. These include graph workspaces and
can miss short-lived allocations.

| Backend | 1080p | 4K |
|---|---:|---:|
| graph | 832.25 | 3190.83 |
| phases | 832.41 | 3191.03 |
| combined-output | 599.80 | 2357.75 |
| combined-phases | 599.88 | 2357.83 |

### Accuracy

For both retained paths all 623,554,560 raw stage 4 flow and mask half
values and 1,121,555,376 BGRA bytes per backend matched Graph bit for bit.
The grid covered 128×64, padded 130×66, 1080p and 4K across three tiers,
three consecutive cached pairs and phases 0.2, 0.5 and 0.8. The direct
convolution test compared 52-channel stages 2–4 and 20-channel stage 4
with the original transpose on 4×4, 8×12 and 17×30 grids. It checked
bias-only, four corner impulses, an interior impulse and dense inputs.

Both paths passed 108 RGB16 comparisons each against Swift, legacy stream
history and all 19 plugin tests each. On the Task 4 clip, 60 predictions
per tier per backend matched Graph byte for byte. This checks preservation
on a 720×720 clip scaled and padded to 1920×1080. The native 1080p
handheld and broader multi-clip quality suite remain unverified.
Exactness on these fixtures and this device is not a guarantee for all
graph shapes, OS versions or GPUs.

### Reproduce Task 8

Build the two release examples as in Task 0. Set `RIFE_SWIFT_REFERENCE`
as in Task 6a. Use fresh output directories and keep timing runs separate
from correctness checks. The example uses the square clip from Task 4.

```sh
export RIFE_METAL_RESOURCES="$PWD/target/release"
cargo test --release --locked -p rife-runtime --lib task8_ -- --ignored --nocapture --test-threads=1
for backend in phases combined-phases; do
  RIFE_METAL_BACKEND=$backend RIFE_PARITY_FULL_SIZE=1 cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture
  RIFE_METAL_BACKEND=$backend cargo test --release --locked --manifest-path abner-plugins/rife-metal/Cargo.toml --lib
done
for tier in hq balanced fast; do
  ffmpeg -loglevel error -i "$CLIP" -frames:v 121 -vf 'scale=1080:1080,pad=1920:1080:420:0' -pix_fmt bgra -f rawvideo - | RIFE_VIDEO_TIER=$tier cargo test --release --locked -p rife-runtime --lib phase_video_midpoints -- --ignored --nocapture
done
python3 runtime/examples/compare-pruning.py /tmp/rife-task8-grid --phases
python3 runtime/examples/compare-pruning.py /tmp/rife-task8-repeat --phases --confirm
python3 runtime/examples/compare-pruning.py /tmp/rife-task8-matched --phases --matched
python3 runtime/examples/compare-pruning.py /tmp/rife-task8-fast --phases --fast
python3 runtime/examples/compare-pruning.py /tmp/rife-task8-memory --phases --memory
```
