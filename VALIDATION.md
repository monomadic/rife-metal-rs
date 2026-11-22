# Rust runtime validation — 2026-11-23

## Implementations and provenance

Apple M4 Pro, macOS 26.5 (25F71), Apple silicon. The Swift reference is the pre-port
`8033e18` implementation; the independent installed runtime was preserved before
replacement, and the same commit was rebuilt independently with
`reference/build-swift.sh`. Production host/runtime code is Rust, using the
existing `topaz-rs/crates/metal-bridge` at
`23971fe646955a6b41e2937977369345672fab48`. No shared-project source was modified.
RIFE 4.26 model and precompiled Metal kernels are unchanged, from public
`cinemore/rife-metal` 0.1.7, commit
`1fef4869a44fca32848102b9f6a774a20eb50db6`.

The prior Rust CLI/Swift wrapper report is retained separately in
[reference/WRAPPER_VALIDATION.md](reference/WRAPPER_VALIDATION.md).

## Exact output parity

- GPU oracle: 128×64, 130×66 (padding), 1920×1080 and 3840×2160;
  HQ/balanced/fast; three consecutive cached pairs; phases 0.2, 0.5 and 0.8.
  All 108 generated frames matched every expanded RGB16 sample exactly:
  zero mismatches, maximum absolute difference zero. Both the preserved and
  independently rebuilt Swift references passed.
- Separate v1/v2 interleaving and reset checks verify that stateless pair calls
  do not disturb streaming history and reset does not retain the preceding clip.
- Complete video exports: the supplied 720×720, 30 fps, 235-frame live-action
  clip, each tier × HEVC/ProRes/AV1 (nine jobs per implementation). Every one of
  470 decoded frames per job matched exactly: 4,230 compared video frames.
  Comparison used FFmpeg native-format `framemd5`, without reducing output
  precision to hide differences. Scheduling/counts, duration and hardware flags
  also matched. Container metadata itself need not be byte-identical.

These establish implementation parity on the named workloads, not interpolation
accuracy against withheld real frames. The existing 8-bit BT.709 SDR pixel
contract remains; no HDR or source precision improvement is claimed.

## Sustained throughput

Output frames per second, 30→60 fps, warmed minute-long plugin trials:

| Size | Tier | Swift wall | Rust wall | Rust difference | Swift process | Rust process |
|---|---|---:|---:|---:|---:|---:|
| 1080p | hq | 24.44 | 23.82 | -2.53% | 25.26 | 24.61 |
| 1080p | balanced | 77.13 | 75.08 | -2.67% | 85.82 | 83.13 |
| 1080p | fast | 160.70 | 158.21 | -1.55% | 203.38 | 197.59 |
| 4K | hq | 6.13 | 6.13 | +0.07% | 6.33 | 6.33 |
| 4K | balanced | 20.32 | 20.08 | -1.17% | 22.67 | 22.47 |
| 4K | fast | 47.13 | 46.90 | -0.47% | 62.11 | 61.75 |

Complete hardware decode → RIFE → hardware HEVC export (output fps):

| Workload | Source duration | Swift wall | Rust wall | Swift fps | Rust fps |
|---|---:|---:|---:|---:|---:|
| 1080p balanced | 120 s | 84.30 s | 82.88 s | 85.41 | 86.87 |
| 4K fast | 60 s | 61.14 s | 60.97 s | 58.88 | 59.04 |

The final paired jobs show throughput parity on these workloads, rather than a
proven speedup. Absolute rates vary substantially on this desktop. An earlier
150-second 1080p baseline reached 94.06 fps; the initial Rust video path reached
57.50 fps. A sustained single-Rayon-worker diagnostic reached 87.01 fps.
Padding/cropping now use serial row copies instead of waking the Rayon pool on
every frame; RGB16 conversion remains parallel. Exact parity was repeated after
this change. The fresh paired video results above use the final code. These runs
do not prove that every timing difference was caused by the copy strategy.

An earlier 120-second 4K Swift job reached 34.44 fps, versus 58.88 fps on the
final 60-second fixture. Its candidate trial was stopped for investigation after
a two-second diagnostic stack sample. The sample and incomplete original run
are retained, not silently discarded or used as a clean final candidate timing.
No thermal/power cause has been established. A minute-long comparison supports
the named workload and relative comparison, not a guaranteed long-clip rate.


The plugin benchmark uses the identical compiled Abner throughput driver with
only the loaded dylib changed. Three source frames warm up the runtime, followed
by at least 60 seconds per trial. The 30→60 fps output contains half source copies
and half interpolated frames. Wall throughput includes FFmpeg CPU decoding,
bicubic scaling, RGB16 transport/conversion and output consumption; it excludes
encoding. Process throughput covers `Session::process`, including inference,
conversions and frame copies. Swift compiles some streaming graphs lazily, while
Rust compiles them at open, so recorded `load_s` values have different scopes.
Neither is a complete comparable cold-start measurement.

The source is the user's short square clip, looped and stretched to 1080p and
4K. These exercise full-sized inference/buffer workloads; they are not claims
about native 4K scene detail. Trials run sequentially on a normal desktop with
uncontrolled background work and thermals. One paired run per case provides no
confidence interval: small differences are timing noise, not proven speedups.
Maximum resident-set measurements exclude some GPU/unified-memory accounting
and are not total device-memory comparisons.

Complete-CLI trials use the same looped/scaled HEVC source fixtures, hardware
decode and HEVC encode, 60 fps output, no audio, and default matched output
bitrates (20 Mbps at 1080p, 80 Mbps at 4K). They include cold start, decode,
inference, encode, mux and output publication. Each job takes at least 60 seconds.

## Other validation

- Rust workspace unit/CLI scheduling tests, model validation and half-rounding
  tests passed. Default oracle tests are explicitly ignored until a Swift
  reference is provided; they were run explicitly above.
- Clippy with `-D warnings` and formatting checks passed.
- Twelve video integration cases passed, including fractional/VFR scheduling,
  audio timing, rotation, MKV, all codecs, 1080p/4K and rejection/safety checks.
- CLI naming, collision, overwrite, alias, staging and source-integrity checks
  passed.
- The unchanged Abner plugin passed all 15 runtime tests and its seven export
  cases against the Rust dylib.
- Installed CLI naming/collision checks and a real-video HEVC export passed;
  the installed Abner retime-to-60 probe also passed with no library override.
- Production builds invoke no Swift compiler or adapter. The executable uses
  the Rust runtime directly; the compatible Rust dylib serves the Abner plugin.
  Apple frameworks and the unchanged Metal shader library remain required.

## Reproduce

See [README.md](README.md) for the locked workspace build, oracle rebuild,
full-size GPU parity command and complete-video comparison. Sustained commands:

```sh
python3 tests/bench_runtimes.py input.mp4 \
  --driver /path/to/abner/plugins/defaults/rife-metal/target/release/examples/throughput \
  --reference /path/to/swift-reference/libRifeNative.dylib \
  --candidate target/release/libRifeNative.dylib --directory /tmp/rife-plugin-bench
python3 tests/bench_video_runtimes.py input.mp4 \
  --reference /path/to/swift-reference/rife-metal-rs \
  --candidate target/release/rife-metal-rs \
  --directory /tmp/rife-video-bench --fixtures /tmp/rife-video-fixtures
```

Raw evidence for this run is under
`/Users/nom/.codex/visualizations/2026/10/14/01a13b37-7a72-72d3-817e-9ebe3ac0d235/rife-rust-port/`:
`video-parity-final.json`, `integration-final.json`, `final-provenance.json`,
`throughput-final/metadata.json`, `throughput-final/paired.jsonl`,
`throughput-final/video-paired.jsonl`, and validation logs. Earlier diagnostic
measurements remain under `throughput/` and the `rife-copy-probe-*.json` files.
Benchmark metadata pins the source, driver and both dylib SHA-256 values;
video rows pin the generated input fixture SHA-256 values.
