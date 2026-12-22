#!/bin/sh
# Builds delu-sync-server with read-only share links: first the reader page's lock code for
# browsers, then the server with it inside (target/release/delu-sync-server).
# Needs: the wasm32 target (rust-toolchain.toml installs it) and wasm-bindgen-cli matching
# Cargo.lock's wasm-bindgen (WASM_BINDGEN=<path> to override).
# usage: crates/delu-sync-server/scripts/build.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
. "$repo/scripts/local-env.sh"
delu_run_queued sh "$here/build.sh" "$@"
# Readers download the lock code, so no path of this machine may be in it.
. "$repo/scripts/lib/build-paths.sh"
delu_remap_paths "$repo"
cd "$repo"
ver=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')
wb=${WASM_BINDGEN:-$HOME/.local/wasm-bindgen-$ver/bin/wasm-bindgen}
[ -x "$wb" ] || { echo "need wasm-bindgen $ver: cargo install wasm-bindgen-cli --version $ver --root ~/.local/wasm-bindgen-$ver" >&2; exit 1; }
target=${CARGO_TARGET_DIR:-$repo/target}
case $target in /*) ;; *) target=$repo/$target ;; esac
cargo build --locked --profile web --target wasm32-unknown-unknown -p delu-share-reader
"$wb" --target web --no-typescript --out-name reader --out-dir "$target/share-reader" \
    "$target/wasm32-unknown-unknown/web/delu_share_reader.wasm"
DELU_SHARE_READER=$target/share-reader cargo build --locked --release -p delu-sync-server --features share
