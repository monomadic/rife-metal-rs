# Validation — 2026-10-17

Tested on Apple M4 Pro, macOS 26.5, with the installed `rife-metal-rs` command.
This is validation on one machine, not a promise of performance on other Macs.

## Correctness

- Rust scheduler tests: 24/25/30/50→60, copied-frame counts and phase bounds,
  fractional 24000/1001→60000/1001 over 1001 seconds, invalid rates/timestamps.
- Twelve real hardware integration cases passed: HEVC/ProRes/AV1, all three
  quality tiers, 10-bit HEVC input, 23.976→59.94, delayed audio, rotated HEVC/AV1,
  MKV input, VFR, and short 1920×1080 / 3840×2160 inputs.
- Checked decoded frame counts, exact output rate, duration, dimensions,
  orientation, audio timing, hardware requirements, and copied-frame PSNR.
- Missing model, existing output, input/output collision, and HDR rejection
  preserved existing files; normal-error staging cleanup passed.
- Automatic output naming/suffixes, CLI aliases, input integrity, and staging
  cleanup passed in `tests/cli.py`. Installed library and model paths were verified
  under `~/.local/libexec/rife-metal-rs`, independently of build directories.
- `cargo clippy --release --all-targets -- -D warnings` passed.

## Matched Metal comparison

Real supplied clip: 720×720 H.264, 30 fps, 235 input frames. Both programs used
RIFE Metal 0.1.7 / model 4.26 HQ, 60 fps output, hardware HEVC with identical
bitrate settings and audio handling. Each produced 470 frames: 234 copied,
234 synthesized, two tail holds. Three sequential passes per executable:

| Command | Median wall | Median output fps |
|---|---:|---:|
| rife-metal-rs | 5.786 s | 81.23 |
| rife-video --backend metal | 5.734 s | 81.96 |

Decoded output pixels were identical across all 470 frames: PSNR was infinite
for Y, U and V. The Rust front end preserves the existing inference result and
has approximately the same end-to-end performance; Rust alone does not make
these GPU kernels faster. Do not compare these timings with different-day
results as if power, thermal and system conditions were controlled.

The 1080p/4K runs above are functional smoke tests, not sustained benchmarks.
No claim of real-time HQ 1080p/4K performance is made. The interpolation pixel
contract remains 8-bit SDR, including for 10-bit input and ProRes output.

Reproduce a matched run with:

```sh
python3 tests/compare.py input.mp4 /tmp/new-comparison
```

The comparison needs the previous `rife-video` command only as a test reference;
normal builds and operation do not use it. It saves JSON, videos and logs, and
fails if decoded output differs. No PNG extraction is involved.
