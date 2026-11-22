# rife-metal-rs

A Rust video CLI for Apple silicon: hardware H.264/HEVC decode, resident RIFE
Metal interpolation, hardware HEVC/ProRes export, and software SVT-AV1 export.
No PNG intermediates, raw-frame files, Python runtime, or NCNN dependency.

```sh
rife-metal-rs input.mp4                       # input.60fps.mp4 beside the source
rife-metal-rs input.mp4 -o output.mp4 --tier hq --stats run.json
rife-metal-rs input.mp4 -o output.mov --codec prores --tier balanced
rife-metal-rs input.mp4 -o output.mkv --codec av1 --tier fast --crf 25 --preset 8
rife-metal-rs input.mp4 --target-fps 60000/1001 --encoder hevc
```

`--fps` defaults to 60 and preserves playback speed. Rational presentation-time
scheduling handles 24–50 fps, fractional rates, and VFR without integer-doubling
approximations. Coincident frames are copied; other timestamps use the correct
RIFE phase. The final source frame is held to the source end, rounding duration
up by less than one output frame. HQ/balanced/fast select full/half/quarter
resolution motion estimation; output dimensions stay unchanged.

## Build and install on another Mac

Requires Apple silicon, macOS 14+, Rust/Cargo, current Apple command-line tools
with **Swift 6.2 or newer**, and FFmpeg including libsvtav1 for AV1 output.

```sh
xcode-select --install             # if developer tools are not installed
brew install rust ffmpeg           # if not already installed
cd /path/to/rife-metal-rs
./install.sh
```

This is currently a local standalone repository; copy/clone this repository to
the other machine first. No upstream GitHub repository is assumed. The installer
fetches pinned public RIFE sources/model/shaders, verifies the release archive's
SHA-256, builds, and installs to `~/.local/bin/rife-metal-rs`. `PREFIX=/other/path`
changes the prefix. The executable, dylib, model and shader bundles live together
under `~/.local/libexec/rife-metal-rs/`; keep that directory together when moving
an installation. The installed runtime does not need the source checkout.

For development:

```sh
./prepare.sh
cargo build --release --locked
cargo test --release --locked
python3 tests/integration.py target/release/rife-metal-rs --large
```

Use release builds for measurement. `cargo build` invokes SwiftPM for the native
adapter after preparation. No full Xcode Metal compiler is needed: the verified
upstream release supplies the matching precompiled shader library.

## Export and safety

- HEVC and ProRes **require** hardware encoding, without a silent CPU fallback.
  HEVC defaults to 20 Mbps at 1080p scaled by pixel count (minimum 2 Mbps);
  override with `--mbps`. ProRes defaults to 422 HQ; select
  `--prores-profile proxy|lt|standard|hq|4444|xq`.
- AV1 uses one persistent FFmpeg process fed by a bounded raw BGRA pipe.
  It is software encoding. `--crf` is 0–63 and `--preset` is 0–13.
- `--audio copy|aac|none` defaults to copy, preserves relative audio timing, and
  trims audio to the output duration. Incompatible audio/container copy fails;
  select AAC explicitly. Subtitles, chapters, and data streams are not copied.
- Explicit outputs must be MP4, MOV, or MKV. ProRes requires MOV. Auto output names
  add a numeric suffix on collisions. Existing explicit outputs fail unless
  `--overwrite` is given. Source and destination cannot be the same file.
- Encoded staging files live in a private directory beside the destination.
  Publication is atomic (and no-clobber by default). Normal failures clean up
  staging and preserve the destination. Force-killing the process can leave its
  hidden staging directory, which can be removed after confirming the process stopped.
- Inputs incompatible with AVFoundation, including MKV and `hev1`, get a
  compressed-packet remux before decoding. This may require temporary disk space
  comparable to the source video stream; it does not create frame images.

## Pixel contract

**8-bit BT.709 SDR interpolation.** 10-bit SDR inputs are accepted but reduced to
8-bit for RIFE; higher-bit-depth output does not restore lost source precision.
PQ/HLG HDR, tagged non-BT.709 color, non-square pixels, changing formats, and
non-increasing presentation timestamps are rejected. Untagged video is assumed
BT.709. No tone mapping or scene-cut detection is performed. Native export
preserves display transforms; AV1 supports right-angle rotation without mirroring.

## Architecture and optimization

The setup/export pattern follows `interpolate-resolve`, but uses the public
RIFE Metal library rather than Apple's VT frame interpolation model.

- Rust owns argument validation, exact rational scheduling, output naming,
  compressed remux/audio mux, atomic publication, buffer ownership, and reporting.
- `native/Sources/NativeRife` is a Swift C-ABI adapter for public Apple frameworks
  and upstream `RifeMetal`. **The model implementation is not a Rust port.** It is
  linked into the Rust process; the CLI does not shell out to `rife-video` or
  the upstream image CLI.
- VideoToolbox decode is explicitly hardware-required and verified. A bounded
  three-frame decode queue overlaps decoding with inference/encoding. One RIFE
  stream caches adjacent-frame features across the clip. Pixel buffers cross
  the FFI as retained opaque handles, with Rust RAII releases.
- HEVC/ProRes take pixel buffers directly. AV1 gets an in-memory pipe. Internal
  GPU transfers/conversions remain: no PNG does not imply end-to-end zero-copy.
- Upstream `cinemore/rife-metal` is pinned to
  `1fef4869a44fca32848102b9f6a774a20eb50db6` (0.1.7/model 4.26). Its code is
  unchanged; preparation only supplies a minimal library package manifest and
  the matching shader resource. Dependencies/build products are gitignored.

`--stats FILE` (`--report FILE`) writes frame counts, verified hardware flags,
model path, full wall time, and stage times. Stages overlap; do not add them.
Compare `wall_s` and `output_fps_end_to_end` using identical input, tier, encoder,
bitrate, and audio settings. See [VALIDATION.md](VALIDATION.md) for measured checks.

## In-memory host interface

The native library also exports `rm_pair_open_v1`, `rm_pair_run_v1` and
`rm_pair_close_v1` for the external Abner RIFE Metal plugin. Each context retains
one model/graph cache and two input buffers. It accepts packed full-range RGB16
SDR Rec.709, rounds to 8-bit BGRA for RIFE, and expands the generated BGRA result
back to RGB16. This is an 8-bit inference path, not a 16-bit model.

Call on one thread; pass arrays of `width * height * 3` elements and a phase
strictly between zero and one. `open` returns an opaque context or null; `run`
returns 1 on success or 0 on error. Both accept a caller-owned error buffer and
its capacity, filled with a terminated UTF-8 message on failure. Release each
context with `close` before unloading the library. Runtime resources remain
beside the dylib. No media decoding, encoding or files are used by this API.

Re-run `./install.sh` to make this interface available to plugins. The video CLI
continues to use its existing resident streaming interface.

The plugin's version 2 interface adds `rm_pair_batch_v2` and `rm_pair_reset_v2`.
`batch` accepts the context, left/right RGB16 pointers, a pointer/count of phases,
a reuse flag, an array of caller-owned output RGB16 pointers (one per phase),
and an error buffer/capacity. It returns 1/0 like `run`. At most 16 phases are
accepted. All pointers must cover their declared lengths and geometry. Set reuse
only when this left frame is exactly the preceding batch's right frame; otherwise
use zero to rebase. This caches encoder features and converts the right input
once per interval, regardless of phase count. Reset discards temporal cache
validity while retaining the loaded model, graph and allocations. Old version 1
symbols remain available. RGB conversions use up to sixteen parallel row groups.
