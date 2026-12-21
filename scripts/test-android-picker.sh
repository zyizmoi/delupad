#!/usr/bin/env bash
# Host-run tests of the Android picker helpers (vendor/gpui ... android/picker_initial.rs and
# platform_values.rs: the initial folder URI, the save screen's MIME type, the font scale range).
# The files have no Android or GPUI types, so plain rustc builds their tests on the host: no NDK, no device.
# Run it with scripts/test-android-picker.sh.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/target/ime-host"
mkdir -p "$out"
for name in picker_initial platform_values; do
  src="$root/vendor/gpui/crates/gpui_platform_android/src/android/$name.rs"
  [ -f "$src" ] || { echo "test-android-picker: $src is missing" >&2; exit 1; }
  rustc --edition 2024 --test "$src" -o "$out/$name"
  "$out/$name"
done
