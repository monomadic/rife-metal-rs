# Sustained RIFE plugin throughput — 2026-11-23

Measured on an Apple M4 Pro. One sequential before/after pair per configuration,
60 seconds per trial after three warmup frames. 30 fps input → 60 fps output.
Source: the supplied `amona_re [DccFm9MDYa4_1].mp4` (720×720), looped and
bicubic-scaled to each test size. This measures full-size processing allocations
and inference, not detail from a native 1080p/4K camera source. Half the output
frames are source copies. No encoding or PNG/disk frame intermediates.

Before: pair API/plugin at Abner `7bb6a8d`, installed native runtime from
`3c1f304`. After: exact/bounded scheduler and cached-stream adapter. Same model
4.26 and HQ/balanced/fast tiers. Trials run before then after for each size/tier;
no compilation or validation tests run during the final timings. Ordinary desktop
background activity and thermal state were not controlled. Single paired trials
show measured differences, not statistical confidence intervals.

| Size | Tier | Before wall fps | After wall fps | Change | Before process fps | After process fps |
|---|---|---:|---:|---:|---:|---:|
| 1080p | hq | 20.25 | 22.49 | +11.1% | 20.79 | 23.17 |
| 1080p | balanced | 58.37 | 62.84 | +7.6% | 63.11 | 69.42 |
| 1080p | fast | 103.70 | 164.14 | +58.3% | 119.43 | 208.00 |
| 4K | hq | 5.66 | 6.31 | +11.5% | 5.83 | 6.52 |
| 4K | balanced | 16.14 | 21.08 | +30.6% | 17.58 | 23.57 |
| 4K | fast | 29.87 | 48.67 | +62.9% | 35.18 | 64.35 |

Wall fps includes FFmpeg decode/scaling/RGB16 delivery, unpacking, processing and
output consumption. Process fps covers `Session::process` only (including source
copies, allocation, CPU color conversion and Metal inference); it is not a GPU
kernel-only measure. Loading and the first three source frames are excluded.
The benchmark does not call finish inside the timed loop and does not measure
audio, hardware encoding, muxing, cold-start latency or reset performance.

Reproduce the after trial from this plugin directory:

```sh
cargo run --release --locked --example throughput -- /path/to/30fps-video.mp4 60
```

`RIFE_BENCH_CASE=3840:fast` selects one configuration. Raw JSON, source SHA-256,
machine metadata and the paired runner are retained with the session artifacts.

Validation: 15 hardware unit tests cover rational rates, bounded/terminal failures,
reset and cancellation, exact fractional tails, all tiers and textured multi-phase
stream/pair comparisons within one 8-bit sample step. The export integration test
covers seven actual native decode → RIFE → ProRes mux cases at 24/25/30/50,
23.976 and 29.97 fps, preserving source duration to within 2 µs. On-grid source
samples remain exact. No claim of 16-bit generated precision or image quality
improvement is made by these performance changes.

## Switchblade playback feasibility, 2026-12-19

Timing requires runtime revision 53c2de9 from the local development checkout. The combined-phases backend is absent from the base branch.

M4 Pro, release dylib, opt-in combined-phases backend, one midpoint per
30 fps source interval. Four synthetic RGB16 frames repeat after priming
and three warmup pairs. Times cover the loaded session's process call.
Each row has 64 pairs. The 30→60 budget is 33.33 ms per pair.

| Output | Tier | Mean ms | P95 ms | Max ms | Over budget |
|---|---|---:|---:|---:|---:|
| 1080p | Fast | 8.11 | 9.39 | 11.17 | 0 |
| 1080p | Balanced | 11.63 | 12.32 | 12.61 | 0 |
| 1080p | HQ | 26.76 | 27.55 | 48.56 | 1 |
| 2160p | Fast | 19.13 | 23.30 | 25.17 | 0 |
| 2160p | Balanced | 34.15 | 35.46 | 35.86 | 55 |
| 2160p | HQ | 95.79 | 101.70 | 120.25 | 64 |

Start with one Quickview stream at 1080p Balanced or native 4K Fast.
Switchblade currently fits frames to RGBA8 and defaults to 1080p height.
For a separate Switchblade integration use libRifeNative's pair API,
budget for RGB16 conversion or add an RGBA8 path. Prewarm off the render
thread, buffer a future source frame, reset on seek and present originals
when predictions are late. Measure presentation misses including decode,
conversion, upload and concurrent grid rendering before enabling by default.
These short runs exclude those costs and startup. 24→60 requires 48
predictions/s for exact timestamps (12 originals align), so test that
cadence separately.

```sh
cd abner-plugins/rife-metal
cargo build --release --locked
cargo build --release --locked --example profile_plugin
export RIFE_PROFILE_PLUGIN_DIR="$PWD/target/release" RIFE_METAL_BACKEND=combined-phases
for w in 1920 3840; do
  for tier in fast balanced hq; do
    target/release/examples/profile_plugin "$w" "$tier" 1 64
  done
done
```

Use process rows with index 4 and above. P95 is the 61st sorted time.
