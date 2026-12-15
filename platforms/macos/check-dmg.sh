#!/bin/bash
# Check a built installer disk image has the laid-out window, not a plain one.
#   platforms/macos/check-dmg.sh <disk-image.dmg> [expected-background.tiff]
# Mounts read-only with -nobrowse, asserts Delupad.app, the Applications link,
# .DS_Store and the background are present, the background is the expected
# 1x+2x TIFF, and the .DS_Store window size, icon size, icon positions and
# background reference match dmg-layout.env (see check-dmg-dsstore.py).
# Detaches only the image it mounted. Exit 1 with the reason on any mismatch.
set -euo pipefail
dir=$(cd "$(dirname "$0")" && pwd)
# shellcheck disable=SC1091
. "$dir/dmg-layout.env"
dmg=${1:?usage: check-dmg.sh <disk-image.dmg> [expected-background.tiff]}
expected_bg=${2:-${DMG_EXPECT_BG_TIFF:-$dir/dmg-background.tiff}}
[ -f "$dmg" ] || { echo "check-dmg: $dmg does not exist" >&2; exit 1; }
[ -f "$expected_bg" ] || { echo "check-dmg: expected background $expected_bg does not exist" >&2; exit 1; }

mount=$(mktemp -d "${TMPDIR:-/tmp}/delu-dmg-check.XXXXXX")
attached=0
cleanup() {
  # Detach only the mount this process made, with one retry and then force
  # (a first detach can report "Resource busy"); a failure that survives the
  # force is reported instead of leaving a lingering mount silently.
  local detach_failed=0
  if [ "$attached" = 1 ]; then
    hdiutil detach "$mount" >/dev/null 2>&1 || { sleep 1; hdiutil detach "$mount" >/dev/null 2>&1 || hdiutil detach -force "$mount" >/dev/null 2>&1 || detach_failed=1; }
  fi
  rmdir "$mount" 2>/dev/null || rm -rf "$mount"
  if [ "$detach_failed" = 1 ]; then
    echo "check-dmg: could not detach the image it mounted at $mount" >&2
    exit 1
  fi
}
trap cleanup EXIT
if ! hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg" >/dev/null 2>&1; then
  echo "check-dmg: could not mount ${dmg##*/} read-only" >&2
  exit 1
fi
attached=1

fail() { echo "check-dmg: ${dmg##*/}: $*" >&2; exit 1; }
[ -d "$mount/Delupad.app" ] || fail "Delupad.app is missing"
[ -L "$mount/Applications" ] || fail "the Applications link is missing"
[ "$(readlink "$mount/Applications")" = "/Applications" ] || fail "Applications is not a link to /Applications"
[ -f "$mount/.DS_Store" ] || fail ".DS_Store is missing (the window was not laid out; a plain image?)"
[ -f "$mount/$DMG_BG_PATH" ] || fail "the background ($DMG_BG_PATH) is missing"
cmp -s "$expected_bg" "$mount/$DMG_BG_PATH" || fail "the background inside differs from ${expected_bg##*/}"
dims=$(tiffinfo "$mount/$DMG_BG_PATH" 2>/dev/null || true)
printf '%s\n' "$dims" | grep -q "Image Width: $DMG_CONTENT_W" || fail "the background has no ${DMG_CONTENT_W} px (1x) image"
printf '%s\n' "$dims" | grep -q "Image Width: $((DMG_CONTENT_W * 2))" || fail "the background has no $((DMG_CONTENT_W * 2)) px (2x) image"
printf '%s\n' "$dims" | grep -q "Image Length: $DMG_CONTENT_H" || fail "the background has no ${DMG_CONTENT_H} px (1x) height"
printf '%s\n' "$dims" | grep -q "Image Length: $((DMG_CONTENT_H * 2))" || fail "the background has no $((DMG_CONTENT_H * 2)) px (2x) height"
python3 "$dir/check-dmg-dsstore.py" "$mount" "$dir/dmg-layout.env" || fail "the .DS_Store layout does not match dmg-layout.env (see above)"
printf 'check-dmg: %s has the laid-out window (app, Applications link, background, .DS_Store)\n' "${dmg##*/}"
