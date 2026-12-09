#!/bin/zsh
# Release web build of the Delu Pad app (web profile + wasm-opt -Oz) into target/web-release.
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
out="${1:-$root/target/web-release}"
"$root/platforms/web/build.sh" "$out"
# A release page never carries the watcher's reload poll, even if a build copied target/web-dev by mistake.
if [ -e "$out/dev-reload.js" ] || grep -Eq 'build-stamp\.txt|build-status\.txt|dev-reload\.js' "$out/index.html"; then
  echo "web-build.sh: a release page must not carry the dev reload poll" >&2
  exit 1
fi
ls -la "$out/delu_pad_bg.wasm"
echo "built $out (serve with: python3 -m http.server 8787 --bind 127.0.0.1 --directory $out)"
