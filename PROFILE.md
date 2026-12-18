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
