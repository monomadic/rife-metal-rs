# RIFE Metal for Abner

An in-process Abner processor (`rife.metal`) that links this repository's Rust
runtime (`../../runtime`) directly: RIFE Metal 0.1.7 / model 4.26. It keeps one
loaded model, graph cache, streaming frame features and two reusable input pixel
buffers per session. No subprocesses, PNGs, video encoding
or intermediate files are involved in processing.

## Setup

Abner's plugin installer builds this plugin and installs it where Abner looks
for per-user plugins, with the model and shader resources. Link the plugin into
an Abner checkout once, then install:

```sh
cd ~/src/abner
ln -s ../../rife-metal-rs/abner-plugins/rife-metal plugins/rife-metal
cargo install-plugins --dylib rife-metal   # or every plugins/ entry: cargo install-plugins
target/release/abner --list-processors
```

This writes `~/.config/abner/plugins/libabner_plugin_abner_rife_metal.dylib`,
which Abner loads whenever `ABNER_PLUGIN_PATH` is unset, built against that
checkout so its ABI fingerprint matches the host. Re-run it after updating Abner
or Rust: a stale library is refused at load with the field that differs.
[`abner-bundle.sh`](abner-bundle.sh) is the hook the installer sources: it runs
the repository's `prepare.sh` when the pinned assets are not fetched yet, and
stages the model and shader bundles into
`libabner_plugin_abner_rife_metal.dylib.runtime` beside the library, so the
installed plugin needs neither `RIFE_METAL_RESOURCES` nor this checkout.
`cargo bundle --with-plugins` carries that folder into `Abner.app`.

For development, build in place and point Abner at the build:

```sh
cd abner-plugins/rife-metal
cargo build --release --locked
export ABNER_PLUGIN_PATH="$PWD/target/release"
~/src/abner/target/release/abner --list-processors
```

The plugin workspace builds `target/release/librife_metal_plugin.dylib`.
The small cdylib crate exports Abner's ABI fingerprint and entry point.
The processor crate stays reusable for tests and Abner's installer, which
generates its own cdylib shim. A library built in place carries no resources
and reads them from this checkout (`./prepare.sh` fetches them).

Requires Apple silicon and macOS 14+. At session creation the runtime looks for
`RifeMetal_RifeMetal.bundle` (the `.rmw` weights) and
`RifeMetal_RifeMetalCore.bundle` (`default.metallib`) in `RIFE_METAL_RESOURCES`
if set, otherwise in the library's `.runtime` folder, beside the library, beside
the executable, and then in the checkout the library was built from. Listing plugins does not need them; a missing
resource produces an actionable error.

`abner-processor-api` is pinned to an Abner Git revision for standalone builds;
Abner's installer patches it to the host's local SDK.

Choose **RIFE Metal** in Abner's processor strip, or launch:

```sh
~/src/abner/target/release/abner input.mp4 --processor rife.metal
```

## Controls

- **Quality:** `hq` estimates motion at full resolution; `balanced` at half;
  `fast` at quarter. Output dimensions stay unchanged.
- **Leave-one-out** (default): reconstruct each interior frame from its two
  neighbours using their actual timestamp spacing. Compare against the original
  or use the difference view to inspect reconstruction error. First and last
  frames pass through; empty and one-frame clips are supported.
- **In-between:** synthesize between each frame and its successor, at **Phase**
  (0.05–0.95, default midpoint). The result retains the earlier frame's timestamp
  for comparison; only the last frame passes through.

- **Retime:** generates frames on a new grid at 2x, 3x, 4x, or a fixed target
  rate. Frames that land on the source grid keep the original samples.

The host contract is full-range RGB16 SDR Rec.709. RIFE consumes rounded 8-bit
BGRA and returns 8-bit samples expanded to RGB16; this does not preserve 16-bit
precision. Pass-through frames retain original samples. Geometry is limited to
16–8192 by 16–4320, with internal model padding. Dimensions/time base cannot
change mid-session and timestamps must increase. Recreate sessions at cuts,
seeks or settings changes. Abner resets sessions between ranges/renders while
retaining the model and allocated stream buffers. Errors terminate the session.

Cancellation is checked between GPU steps: each frame's features and each
network stage of each phase run as their own command buffer (outputs are
bit-identical to the unstepped batch), so a cancel waits for at most one stage.
Measured 2026-12-17 (M4 Pro, macOS 26.5), cancel to return: at most 17 ms at
1080p 2x and 85 ms at 4K 4x, against 78 ms and 865 ms when it was checked only
around inference. Frame progress counts the same steps, at most one report per
100 ms. The phase reads `Interpolating` while working and between calls
(`Waiting for the next frame` before the first pair) and, at the end of the
stream, `Complete · N of M frames interpolated`.

## Validation

```sh
cd ~/src/rife-metal-rs/abner-plugins/rife-metal
cargo test --release -- --test-threads=1
cargo clippy --all-targets -- -D warnings
ABNER_PLUGIN_PATH="$PWD/target/release" ~/src/abner/target/release/abner --check-processor rife.metal '{}'
```

The hardware tests cover moving-bar reconstruction, midpoint synthesis, exact
VFR phase selection, RGB channel order, non-aligned geometry, all quality tiers,
short-stream flushing, terminal errors, and cancellation.

## Scheduling and resource bounds

The host calls `configure_input_rate` before feeding each segment, using the
same nominal rational rate used by `Factory::output_rate`. Multipliers never
infer a rate from rounded frame durations. Grid boundaries and matching source
frames use integer arithmetic; only the model phase becomes float32. The last
output cell is shortened when necessary to retain the exact source end.
Rates are limited to 240 fps. A returned interval is capped at 16 frames and
256 MiB of RGB16 pixels before any inference/allocation; a larger gap fails
with an explicit error. This bound excludes Metal graphs/caches and transient
native output buffers. Errors in either processing or flushing are terminal
until reset; reset replaces the cancellation token and clears temporal state.

Generated phases for a source interval are submitted together. In retime and
in-between modes, the next interval reuses the previous frame's encoded Metal
features. Leave-one-out uses distinct neighbour pairs and rebases the cache.
RGB conversions run in sixteen independent row groups with unchanged integer
rounding. Tests compare cached multi-phase outputs against the retained pair
interface within one 8-bit sample step; on-grid frames remain bit-exact copies.

## Sustained throughput benchmark

```sh
cargo run --release --locked --example throughput -- /path/to/input.mp4 60
```

The input must be 30 fps. The driver loops it, scales it to 1920×1080 and
3840×2160, converts to in-memory RGB16, and retimes to 60 fps. Each tier runs for
at least 60 seconds after three warmup frames. `process_output_fps` measures
only session processing; `wall_output_fps` includes FFmpeg frame delivery and
RGB16 unpacking. Output frames are consumed without encoding or disk writes.
Half the output frames are source copies in this 30→60 case. These are plugin
throughput numbers, not end-to-end hardware video export rates. Use
`RIFE_BENCH_CASE=3840:fast` to run only one configuration.

See [BENCHMARK.md](BENCHMARK.md) for measured before/after results and scope.
