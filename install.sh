#!/bin/sh
# Install the Rust executable and its native resources as one runtime directory.
set -eu
cd "$(dirname "$0")"
for tool in cargo ffmpeg ffprobe; do
  command -v "$tool" >/dev/null || { echo "Missing $tool; see README.md" >&2; exit 1; }
done
./prepare.sh
prefix="${PREFIX:-$HOME/.local}"
runtime="$prefix/libexec/rife-metal-rs"
# Baked into the runtime so a statically linked host (the Abner plugin) finds
# the resources under any PREFIX, not only the default one.
export RIFE_METAL_INSTALL_DIR="$runtime"
cargo build --release --locked --workspace
mkdir -p "$runtime" "$prefix/bin"
# Refuse to write through an unrelated live symlink.
[ ! -L "$prefix/bin/rife-metal-rs" ] || { echo "Remove the existing rife-metal-rs symlink before installing." >&2; exit 1; }
install -m 755 target/release/rife-metal-rs "$runtime/rife-metal-rs"
install -m 755 target/release/libRifeNative.dylib "$runtime/libRifeNative.dylib"
for bundle in target/release/RifeMetal_*.bundle; do ditto "$bundle" "$runtime/$(basename "$bundle")"; done
cp native/.build-deps/rife-metal/LICENSE "$runtime/RifeMetal-LICENSE"
cp runtime/LICENSE "$runtime/RustRuntime-LICENSE"
cp runtime/NOTICE "$runtime/RustRuntime-NOTICE"
# Resolve from the deployed launcher, independent of the source checkout location.
cat > "$prefix/bin/rife-metal-rs" <<'SH'
#!/bin/sh
bin_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$bin_dir/../libexec/rife-metal-rs/rife-metal-rs" "$@"
SH
chmod 755 "$prefix/bin/rife-metal-rs"
echo "Installed $prefix/bin/rife-metal-rs"

# Abner processor plugin (rife.metal) as a dylib in Abner's per-user plugin
# folder. ABNER_PLUGIN_DIR=none skips it.
plugin_dir="${ABNER_PLUGIN_DIR:-$HOME/.config/abner/plugins}"
[ "$plugin_dir" != none ] || exit 0
# Abner refuses a library whose ABI fingerprint (rustc, target, processor API
# source) differs from its own, so build against the Abner checkout it runs
# from when there is one; otherwise against the revision Cargo.toml pins.
abner_src="${ABNER_SRC:-$(cd .. && pwd)/abner}"
plugin=abner-plugins/rife-metal
if [ -f "$abner_src/crates/processor-api/Cargo.toml" ]; then
  echo "Building the Abner plugin against $abner_src"
  # The patch rewrites the plugin's lockfile; keep the committed one.
  cp "$plugin/Cargo.lock" "$plugin/Cargo.lock.install-bak"
  trap 'mv -f "$plugin/Cargo.lock.install-bak" "$plugin/Cargo.lock"' EXIT
  (cd "$plugin" && cargo build --release -p rife-metal-plugin \
    --config "patch.'https://github.com/monomadic/abner'.abner-processor-api.path='$abner_src/crates/processor-api'")
else
  echo "No Abner checkout at $abner_src (set ABNER_SRC); building against the pinned revision" >&2
  (cd "$plugin" && cargo build --release --locked -p rife-metal-plugin)
fi
built=librife_metal_plugin.dylib
# Installed under Abner's standard name, libabner_plugin_<package>.dylib, the
# same file `cargo install-plugins` writes for this crate: either install
# replaces the other's copy instead of leaving a duplicate, and Abner's pruning
# recognises it.
lib=libabner_plugin_abner_rife_metal.dylib
mkdir -p "$plugin_dir"
# Write beside, then rename: a running Abner never sees a half-written file.
install -m 755 "$plugin/target/release/$built" "$plugin_dir/.$lib.tmp"
mv -f "$plugin_dir/.$lib.tmp" "$plugin_dir/$lib"
# The name earlier installs used.
rm -f "$plugin_dir/$built"
echo "Installed $plugin_dir/$lib (check: abner --list-processors)"
