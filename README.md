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

Requires Apple silicon, macOS 14+, Rust/Cargo, Apple command-line linker tools,
and FFmpeg including libsvtav1 for AV1 output. The shared `metal-bridge` crate
comes from a sibling [topaz-rs](https://github.com/monomadic/topaz-rs) checkout:
`../topaz-rs/crates/metal-bridge`. Swift is not required for the production build.

```sh
xcode-select --install             # if developer tools are not installed
brew install rust ffmpeg           # if not already installed
# Keep rife-metal-rs and topaz-rs beside one another under your source directory.
cd /path/to/rife-metal-rs
./install.sh
```

The installer fetches pinned public RIFE assets, verifies the release archive's
SHA-256, builds the Rust workspace and installs `~/.local/bin/rife-metal-rs`.
It also builds the Abner processor plugin and installs
`~/.config/abner/plugins/libabner_plugin_abner_rife_metal.dylib` (Abner's standard name, the file `cargo install-plugins` also writes), which Abner loads when
`ABNER_PLUGIN_PATH` is unset (`ABNER_PLUGIN_DIR=none` skips it; see
[the plugin's README](abner-plugins/rife-metal/README.md#setup)).
`PREFIX=/other/path` changes the prefix. The executable, Rust dylib, model and
shader bundles live under `~/.local/libexec/rife-metal-rs/`; keep that directory
together when moving an installation. Installed files do not need either source
checkout. The `libRifeNative.dylib` name and `RifeMetal_*.bundle` resource names
are kept from the earlier Swift runtime; the dylib implementation is Rust.

For development:

```sh
./prepare.sh
cargo build --release --locked --workspace
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
python3 tests/integration.py target/release/rife-metal-rs --large
```

The build script stages model/shader resources only. No Swift compilation or
linking is performed. The verified upstream release supplies the precompiled
Metal shader library, so a full Xcode Metal compiler is not required either.
The shared bridge revision used for validation is recorded in [VALIDATION.md](VALIDATION.md).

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

All host/runtime code is Rust. The original RIFE Metal shaders and Apple's
Metal/MPSGraph, VideoToolbox, AVFoundation and CoreVideo frameworks remain.

- `src/` owns CLI validation, rational scheduling, output naming, compressed
  remux/audio mux, atomic publication and reporting.
- `runtime/` owns model parsing, all float16 NHWC/HWIO graphs, five IFBlock
  stages, cached frame features, Metal dispatch, pixel-buffer conversion,
  hardware decode/encode and the versioned C compatibility interface.
- The existing `metal-bridge` supplies the shared Metal device/queue, graph
  device, shape helpers, binary16 utilities and the common Apple binding
  versions. RIFE builds its float16 graphs directly: the existing F32 resident
  operations have different precision/layout contracts. The port follows the
  stage/shape/rounding validation practices used by SeedVR2 and the Topaz ports.
- VideoToolbox decode is hardware-required and verified. A bounded three-frame
  queue overlaps decode with inference/encoding. CVMetalTexture views let Metal
  consume and produce pixel buffers directly. Padding/cropping and RGB16 host
  conversion remain memory operations; they are not end-to-end zero-copy.
  Padding/cropping use serial row copies; RGB16 plugin conversion uses Rayon.
- Adjacent-frame encoder features, compiled graphs and buffers are retained.
  Batched phases reuse those features. Reset clears history without reloading
  the model. Legacy stateless pair calls use separate frame-cache slots without
  changing the streamed history or duplicating the compiled model.
- The original timestep midpoint rounding and the backend's probed half-add
  rounding are preserved. GPU commands drain before an error can permit buffer
  reuse, and temporary Apple objects are bounded by per-call autorelease pools.
- Public `cinemore/rife-metal` assets remain pinned to commit
  `1fef4869a44fca32848102b9f6a774a20eb50db6` (0.1.7/model 4.26). Every tensor's
  name, dtype, shape and range is checked before graph creation. No Topaz model
  assets or proprietary runtime components are required.

`reference/swift/` retains the pre-port source as an oracle only. It is outside
the production build. [VALIDATION.md](VALIDATION.md) distinguishes exact pixel
parity, complete-video checks and sustained performance measurements.

`--stats FILE` (`--report FILE`) writes frame counts, verified hardware flags,
model path, full wall time, and stage times. Stages overlap; do not add them.
Compare `wall_s` and `output_fps_end_to_end` using identical input, tier, encoder,
bitrate, and audio settings. See [VALIDATION.md](VALIDATION.md) for measured checks.
[OPTIMISATION_PROPOSAL.md](OPTIMISATION_PROPOSAL.md) profiles where a 1080p HQ frame's
time goes and proposes fused stage kernels to cut it.
[OPTIMISATION_PLAYBOOK.md](OPTIMISATION_PLAYBOOK.md) distils how those optimisations
were found into a reusable brief for future optimisation work, and
[OPTIMISATION_FIELD_REPORT.md](OPTIMISATION_FIELD_REPORT.md) tells the story of the non-obvious parts.

[Task 1 results](PROFILE.md#task-1--prune-the-final-feature-output) cover the
experimental `RIFE_METAL_BACKEND=pruned` path, which skips eight unused feature
channels in the last stage. The default is `graph`. Both use the same model
and shaders. Set the variable before opening the engine or plugin session.

[Task 2 results](PROFILE.md#task-2--resize-before-concatenation) compare all
four options. Use `RIFE_METAL_BACKEND=resize-first` for the stage 0–3 input
change alone, or `RIFE_METAL_BACKEND=combined` to also prune stage 4.

[Task 3 results](PROFILE.md#task-3--reuse-prepared-textures) cover texture
reuse. Select `RIFE_METAL_BACKEND=prep` for Task 3 by itself or
`RIFE_METAL_BACKEND=combined-prep` for Tasks 1–3 together.

[Task 6a results](PROFILE.md#task-6a--stage-4-input-packing) compare the
stage 4 input gathers. For the gather alone, set `RIFE_METAL_BACKEND` to
`gather28` or `gather32`. Use `combined28` or `combined32` to include Tasks
1–3. These paths compile the bundled Metal source at engine creation. The
default `graph` path does not compile it or allocate the packing buffer.

[Task 4 results](PROFILE.md#task-4--intermediate-warps) compare
`warp-side` (one dispatch per side) and `warp-both` (one for both sides).
Use `combined32-side` or `combined32-both` to add the same change to
`combined32`. All four keep the original full-resolution final warp.

[Task 5 results](PROFILE.md#task-5--warp-and-downsample) cover
`down84` (scales 8 and 4) and `down842` (also scale 2). To enable the
same fused warp and resize on top of `combined32-both`, select
`combined32-down84` or `combined32-down842`. Scale 1 stays unchanged.

[Task 6b results](PROFILE.md#task-6b--packed-inputs-for-stages-03) compare
`early` and `early-padded` for stages 0–3 on Graph. Use `combined-early`
or `combined-early-padded` on top of `combined32-down842`. Stage 0 always
uses 15 channels. Stages 1–3 use 28 channels or 32 with zero padding.

[Task 7 measurements](PROFILE.md#task-7--output-fusion) cover
`stage-output` (post-convolution processing), `final-warp` (full-resolution
sampling and blending), `output` (both) and `prep-fusion` (lower-tier
input conversion only). Prefix any of these names with `combined-` to
apply it to `combined-early-padded`. For example,
`RIFE_METAL_BACKEND=combined-output` enables both output changes on
top of Tasks 1–6b. Input conversion remains a separate experiment.

[Task 8 results](PROFILE.md#task-8--phase-convolutions) compare
`phases` against Graph and `combined-phases` against `combined-output`.
These experimental paths replace the transposed convolution in stages
2–4 with four ordinary convolutions. Stages 0 and 1 keep the original
operation because the rewrite changed output on small grids.

## In-memory host interface

[`abner-plugins/rife-metal`](abner-plugins/rife-metal/README.md) is the Abner
processor. It links the runtime crate and calls the runtime's safe `pair::Pair` API
(`open`, `batch`, `run`, `reset`) directly. For other hosts, the runtime library
also exports that interface over a C ABI as `rm_pair_open_v1`, `rm_pair_run_v1`,
`rm_pair_batch_v2`, `rm_pair_reset_v2` and `rm_pair_close_v1`. Each context retains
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
symbols remain available. RGB conversions use the existing Rayon worker pool across rows.

## Rebuild the Swift reference and compare

The optional reference build needs Swift 6.2+ and the pre-port Git commit
`8033e18`. It builds that source in a temporary tree and saves an independent
runtime under the ignored `reference/runtime/` directory.

```sh
./reference/build-swift.sh
RIFE_SWIFT_REFERENCE="$PWD/reference/runtime" \
RIFE_METAL_RESOURCES="$PWD/reference/runtime" \
RIFE_PARITY_FULL_SIZE=1 \
cargo test --release --locked -p rife-runtime --test parity -- --ignored --nocapture --test-threads=1
python3 tests/compare_runtimes.py input.mp4 \
  --reference reference/runtime/rife-metal-rs \
  --candidate target/release/rife-metal-rs --report parity.json
```

The default test suite marks the oracle-dependent tests ignored; the explicit
command above executes them. Full-size parity covers 1080p/4K, all three tiers,
multiple phases, feature caching, padding, reset and v1/v2 call interleaving.
The video comparison checks every decoded output frame across HEVC, ProRes
and AV1; it does not equate differing container metadata with pixel differences.

`tests/bench_runtimes.py` runs the same compiled Abner throughput driver against
each dylib, one minute per size/tier after warmup. `tests/bench_video_runtimes.py`
also measures complete hardware decode→RIFE→HEVC jobs on looped real-video
fixtures. Their help lists the required paths. Encoding is excluded from the
first benchmark and included in the second. Raw results and scope are linked
from [VALIDATION.md](VALIDATION.md).
