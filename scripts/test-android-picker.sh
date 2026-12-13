#!/usr/bin/env bash
# Host-run tests of the Android picker initial-URI helpers (vendor/gpui ... android/picker_initial.rs).
# The file has no Android or GPUI types, so plain rustc builds its tests on the host: no NDK, no device.
# cicd/ci.yaml step android-picker-host; just test-android-picker.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
src="$root/vendor/gpui/crates/gpui_platform_android/src/android/picker_initial.rs"
[ -f "$src" ] || { echo "test-android-picker: $src is missing" >&2; exit 1; }
out="$root/target/ime-host"
mkdir -p "$out"
rustc --edition 2024 --test "$src" -o "$out/picker_initial"
"$out/picker_initial"
