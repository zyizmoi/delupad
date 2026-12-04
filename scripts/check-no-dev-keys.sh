#!/usr/bin/env bash
# Proves a release build has no trace of the dev-key reader (crates/delu-native, dev_keys.rs).
#
# 1. A debug build of delu-native with the dev-keys feature must contain the reader (so the check
#    below can fail at all).
# 2. A release build of delu-native with the dev-keys feature on must contain none of it: not the
#    service name, not the keychain command. The reader is behind cfg(debug_assertions).
# 3. Any binaries given as arguments (a release app or evals build) must not contain the strings.
#
#   scripts/check-no-dev-keys.sh [release-binary ...]
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

needles=("delu-pad-dev" "find-generic-password")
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
  for n in "${needles[@]}"; do
    if has "$bin" "$n"; then echo "FAIL: $bin contains '$n'"; fail=1; fi
  done
done

[ "$fail" -eq 0 ] && echo "ok: release builds carry no dev-key reader"
exit "$fail"
