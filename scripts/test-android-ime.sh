#!/usr/bin/env bash
# Host-run tests of the Android IME edit helpers (vendor/gpui ... android/ime_edit.rs, repo review V02-06).
# The file has no Android or GPUI types, so plain rustc builds its tests on the host: no NDK, no device.
# It also checks that window.rs logs no note text. the local CI step android-ime-host; just test-android-ime.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
src="$root/vendor/gpui/crates/gpui_platform_android/src/android/ime_edit.rs"
[ -f "$src" ] || { echo "test-android-ime: $src is missing" >&2; exit 1; }
out="$root/target/ime-host"
mkdir -p "$out"
rustc --edition 2024 --test "$src" -o "$out/ime_edit"
"$out/ime_edit"
