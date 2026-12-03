#!/bin/zsh
# Quick web build of the Delu Pad app (release profile, no wasm-opt) served on
# 127.0.0.1:${PORT:-8787}. Ctrl-C stops the server. Set SKIP_BUILD=1 to only serve.
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
out="$root/app/target/web-dev"
[ -n "${SKIP_BUILD:-}" ] || FAST=1 "$root/app/web/build.sh" "$out"
port=${PORT:-8787}
echo "serving $out on http://127.0.0.1:$port/"
cd "$out" && exec python3 -m http.server "$port" --bind 127.0.0.1
