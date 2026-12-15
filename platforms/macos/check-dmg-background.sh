#!/bin/bash
# Fail when the shipped background TIFF is not the render of its SVG.
#   platforms/macos/check-dmg-background.sh [input.svg [committed.tiff]]
# Defaults are the wired pair (dmg-background.svg / .tiff). DMG_BG_SVG and
# DMG_BG_TIFF override. Re-render to a temp file and compare bytes; the
# renderer is deterministic, so a mismatch means the SVG changed without a
# re-render (or the TIFF was edited by hand). Fix: run
# platforms/macos/render-dmg-background.sh
set -euo pipefail
dir=$(cd "$(dirname "$0")" && pwd)
svg=${1:-${DMG_BG_SVG:-$dir/dmg-background.svg}}
tiff=${2:-${DMG_BG_TIFF:-$dir/dmg-background.tiff}}
[ -f "$svg" ] || { echo "check-dmg-background: $svg is missing" >&2; exit 1; }
[ -f "$tiff" ] || { echo "check-dmg-background: $tiff is missing (run platforms/macos/render-dmg-background.sh)" >&2; exit 1; }
work=$(mktemp -d "${TMPDIR:-/tmp}/delu-dmg-bg-check.XXXXXX")
trap 'rm -rf "$work"' EXIT
if ! "$dir/render-dmg-background.sh" "$svg" "$work/background.tiff" >"$work/render.log" 2>&1; then
  cat "$work/render.log" >&2
  exit 1
fi
if ! cmp -s "$work/background.tiff" "$tiff"; then
  echo "check-dmg-background: ${tiff##*/} is out of date with ${svg##*/}; run platforms/macos/render-dmg-background.sh" >&2
  exit 1
fi
printf 'check-dmg-background: %s matches %s (%s bytes, 1x + 2x)\n' "${tiff##*/}" "${svg##*/}" "$(stat -f %z "$tiff")"
