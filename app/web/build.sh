#!/bin/zsh
# Build the web demo (wasm32) into an output folder: quiet_md.js, the optimized
# wasm, fonts/ and index.html. Libraries go into <out>/libraries/ separately
# (web/bundle.py).
# usage: [FAST=1] web/build.sh <out dir>
# Needs: the wasm32 target (app/rust-toolchain.toml installs it), wasm-bindgen-cli matching
# Cargo.lock's wasm-bindgen (WASM_BINDGEN=<path> to override), wasm-opt (binaryen).
set -e
here=${0:A:h}; repo=${here:h}
out=${1:?usage: web/build.sh <out dir>}
mkdir -p "$out"; out=${out:A}
ver=$(grep -A1 '^name = "wasm-bindgen"$' "$repo/Cargo.lock" | sed -n 's/version = "\(.*\)"/\1/p')
wb=${WASM_BINDGEN:-$HOME/.local/wasm-bindgen-$ver/bin/wasm-bindgen}
[ -x "$wb" ] || { echo "need wasm-bindgen $ver: cargo install wasm-bindgen-cli --version $ver --root ~/.local/wasm-bindgen-$ver" >&2; exit 1; }
cd "$repo"
# FAST=1: the everyday release profile and no wasm-opt, for quick rebuilds.
profile=${FAST:+release}; profile=${profile:-web}
# FAST builds also get the "via dev proxy" providers (feature dev-proxy); the release build never does.
features=(); if [ -n "$FAST" ]; then features=(--features dev-proxy); fi
cargo build --profile $profile --target wasm32-unknown-unknown --bin quiet_md "${features[@]}"
"$wb" --target web --no-typescript --out-dir "$out" "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/$profile/quiet_md.wasm"
if [ -z "$FAST" ] && command -v wasm-opt > /dev/null; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types \
    "$out/quiet_md_bg.wasm" -o "$out/quiet_md_bg.wasm.opt" && mv "$out/quiet_md_bg.wasm.opt" "$out/quiet_md_bg.wasm"
fi
mkdir -p "$out/fonts" "$out/libraries"
cp "$here"/fonts/* "$out/fonts/"
mkdir -p "$out/icons"
cp "$here"/icons/* "$out/icons/"
cp "$here/index.html" "$here/manifest.webmanifest" "$out/"
cp "$repo/assets/branding/app-icon.png" "$out/icon.png"
# the demo library plus filler notes (counts as in design/mockup.html), staged outside the repo
stage=$(mktemp -d); cp -R "$here/delu-library/." "$stage"; python3 "$here/demo_filler.py" "$stage"
python3 "$here/bundle.py" "$stage" "$out/libraries/delu.qmdb"
# dev builds also get the phone mockup's abridged essay, for design/mobile parity checks (?lib=delu-phone)
if [ -n "$FAST" ]; then python3 "$here/parity_variant.py" "$stage" "$out/libraries/delu-phone.qmdb"; fi
rm -rf "$stage"
ls -la "$out/quiet_md_bg.wasm"
