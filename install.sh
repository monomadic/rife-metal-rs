#!/bin/sh
# Install the Rust executable and its native resources as one runtime directory.
set -eu
cd "$(dirname "$0")"
for tool in cargo ffmpeg ffprobe; do
  command -v "$tool" >/dev/null || { echo "Missing $tool; see README.md" >&2; exit 1; }
done
./prepare.sh
cargo build --release --locked --workspace
prefix="${PREFIX:-$HOME/.local}"
runtime="$prefix/libexec/rife-metal-rs"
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
