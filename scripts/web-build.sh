#!/bin/zsh
# Release web build of the Delu Pad app (web profile + wasm-opt -Oz) into app/target/web-release.
set -e
root=${0:A:h:h}
. "$root/scripts/cargo-cache.sh"
export PATH="$HOME/.cargo/bin:$PATH"
out="${1:-$root/app/target/web-release}"
"$root/app/web/build.sh" "$out"
ls -la "$out/delu_pad_bg.wasm"
echo "built $out (serve with: python3 -m http.server 8787 --bind 127.0.0.1 --directory $out)"
