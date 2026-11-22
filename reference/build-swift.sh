#!/bin/sh
# Build the exact pre-port CLI/runtime as an independent numerical oracle.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
./prepare.sh
reference_commit=8033e18
work=$(mktemp -d "${TMPDIR:-/tmp}/rife-swift-reference.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
git archive "$reference_commit" | tar -x -C "$work"
ln -s "$root/native/.build-deps" "$work/native/.build-deps"
(cd "$work" && cargo build --release --locked)
dest="${RIFE_REFERENCE_DIR:-$root/reference/runtime}"
mkdir -p "$dest"
install -m 755 "$work/target/release/rife-metal-rs" "$dest/rife-metal-rs"
install -m 755 "$work/target/release/libRifeNative.dylib" "$dest/libRifeNative.dylib"
for bundle in "$work"/target/release/RifeMetal_*.bundle; do ditto "$bundle" "$dest/$(basename "$bundle")"; done
printf '%s\n' "$reference_commit" > "$dest/reference-commit.txt"
echo "Swift reference built at $dest"
