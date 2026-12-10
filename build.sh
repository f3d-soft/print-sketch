#!/bin/sh
# Builds both plugins into dist/: the Sketch Print exporter (dist/sketch-print, sketch-print-<v>.zip)
# and the Print Sketch command (dist/print-sketch, print-sketch-<v>.zip).
set -e
cd "$(dirname "$0")"
# Keep the builder's home folder out of the binaries (panic messages name source paths).
CARGO_DIR=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}" 2>/dev/null || echo "${CARGO_HOME:-$HOME/.cargo}")
export RUSTFLAGS="--remap-path-prefix=$CARGO_DIR=cargo --remap-path-prefix=$(pwd -W 2>/dev/null || pwd)=sketch-print"
pack() { # <id> <manifest folder> <built wasm>
  rm -rf "dist/$1" && mkdir -p "dist/$1"
  wasm-tools component new "$3" -o "dist/$1/$1.wasm"
  cp "$2/plugin.json" "dist/$1/"
  cp -r "$2/tests" "dist/$1/"
  v=$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' "$2/plugin.json" | head -1)
  rm -f "dist/$1-$v.zip"
  # Forward slashes in the zip (PowerShell 5.1's Compress-Archive writes backslashes, which Install refuses).
  # The tests stay out of the shipped zip; plugin test runs them from dist/<id>.
  python -c "
import os, sys, zipfile
src, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for root, _, files in os.walk(src):
        if os.path.relpath(root, src).replace(os.sep, '/').split('/')[0] == 'tests':
            continue
        for f in sorted(files):
            full = os.path.join(root, f)
            z.write(full, os.path.relpath(full, src).replace(os.sep, '/'))
" "dist/$1" "dist/$1-$v.zip"
}
W=target/wasm32-unknown-unknown/release/sketch_print.wasm
cargo build --quiet --release --target wasm32-unknown-unknown
pack sketch-print . "$W"
cargo build --quiet --release --target wasm32-unknown-unknown --features print
pack print-sketch print-sketch "$W"
# The helper too, with the plugin it sets up beside it (as the installer puts it). The Sketch Print
# exporter is still built, for File > Export, but no longer shipped.
(cd helper && cargo build --quiet --release)
mkdir -p helper/target/release/plugins && rm -f helper/target/release/plugins/*.zip
cp dist/print-sketch-*.zip helper/target/release/plugins/
ls -la dist
