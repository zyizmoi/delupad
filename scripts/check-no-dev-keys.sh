#!/usr/bin/env bash
# Proves a release build has no trace of the dev-key reader (crates/delu-native, dev_keys.rs).
#
# 1. A debug build of delu-native with the dev-keys feature must contain the reader (so the check
#    below can fail at all).
# 2. A release build of delu-native with the dev-keys feature on must contain none of it: not the
#    service name, not the keychain command. The reader is behind cfg(debug_assertions).
# 3. Any files given as arguments (a release app or evals build, a release web .wasm) must contain
#    none of the dev-key strings and none of the dev-proxy strings.
# 4. With --web: the app's wasm built the way the release web build is (web profile, no dev-proxy
#    feature) must contain none of them, and the same wasm built with the dev-proxy feature (the
#    FAST build) must contain them, so the scan can fail at all. Slow: two wasm builds of app/.
#
#   scripts/check-no-dev-keys.sh [--web] [release-binary-or-wasm ...]
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

web=0
if [ "${1:-}" = "--web" ]; then web=1; shift; fi

needles=("delu-pad-dev" "find-generic-password")
# The web build's "via dev proxy" providers: their label, and the proxy's address. (The bare
# number 8830 can turn up by chance in a binary, so the address is matched with its host.)
proxy_needles=("dev proxy" "127.0.0.1:8830" "scripts/dev-proxy")
fail=0

has() { # has <file> <needle>
  grep -aq -- "$2" "$1"
}

target_dir="$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"

echo "== debug build with dev-keys (the reader must be there)"
cargo build -q -p delu-native --features dev-keys
dbg="$target_dir/debug/libdelu_native.rlib"
for n in "${needles[@]}"; do
  has "$dbg" "$n" || { echo "FAIL: the debug build does not contain '$n', so this check proves nothing"; fail=1; }
done

echo "== release build with dev-keys (the reader must be gone)"
cargo build -q -p delu-native --features dev-keys --release
rel="$target_dir/release/libdelu_native.rlib"
for n in "${needles[@]}"; do
  if has "$rel" "$n"; then echo "FAIL: the release build contains '$n'"; fail=1; fi
done

for bin in "$@"; do
  echo "== $bin"
  for n in "${needles[@]}" "${proxy_needles[@]}"; do
    if has "$bin" "$n"; then echo "FAIL: $bin contains '$n'"; fail=1; fi
  done
done

if [ "$web" -eq 1 ]; then
  echo "== web: release profile with dev-proxy (the entries must be there)"
  (cd app && cargo build -q --locked --profile release --target wasm32-unknown-unknown --bin quiet_md --features dev-proxy)
  fast="$root/app/target/wasm32-unknown-unknown/release/quiet_md.wasm"
  for n in "${proxy_needles[@]}"; do
    has "$fast" "$n" || { echo "FAIL: the dev-proxy wasm does not contain '$n', so this check proves nothing"; fail=1; }
  done
  echo "== web: the release web profile, as scripts/web-build.sh builds it (the entries must be gone)"
  (cd app && cargo build -q --locked --profile web --target wasm32-unknown-unknown --bin quiet_md)
  rel_wasm="$root/app/target/wasm32-unknown-unknown/web/quiet_md.wasm"
  for n in "${needles[@]}" "${proxy_needles[@]}"; do
    if has "$rel_wasm" "$n"; then echo "FAIL: the release web wasm contains '$n'"; fail=1; fi
  done
fi

[ "$fail" -eq 0 ] && echo "ok: release builds carry no dev-key reader and no dev-proxy entries"
exit "$fail"
