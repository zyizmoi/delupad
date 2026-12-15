#!/bin/bash
# make-dmg.sh <Delupad.app> <out.dmg>: the disk image people install from (release.sh calls it; it
# signs and notarizes the result). One window, written directly into the image's .DS_Store at
# build time, the way dmgbuild does it (vendored ds_store + mac_alias, see dmgtools/README.md):
# the designed background (platforms/macos/dmg-background.svg, rendered to the .tiff beside it),
# Delupad on the left, the Applications link on the right, 128 pt icons, no toolbar, sidebar or
# status bar. No Finder, no Apple Events, no automation permission and no GUI are involved, so
# the layout is the same on every run; it needs only hdiutil mounts. A failed layout fails the
# build for every signing identity: there is no silent plain fallback. DMG_PLAIN=1 is the one
# explicit exception (an undecorated window, no .DS_Store). DMG_BG_TIFF overrides the background
# TIFF (used to build the concept previews); the wired TIFF must be in date with its SVG.
# LZMA-compressed (ULMO, macOS 10.15+).
set -euo pipefail
cd "$(dirname "$0")/../.."
dir="$PWD/platforms/macos"
# shellcheck disable=SC1091
. "$dir/dmg-layout.env"
[ $# -eq 2 ] || { echo "usage: make-dmg.sh <Delupad.app> <out.dmg>" >&2; exit 1; }
app=$1 dmg=$2
[ -d "$app" ] || { echo "make-dmg.sh: $app is not a directory" >&2; exit 1; }
bg_tiff=${DMG_BG_TIFF:-$dir/dmg-background.tiff}
[ -f "$bg_tiff" ] || { echo "make-dmg.sh: background $bg_tiff is missing (run platforms/macos/render-dmg-background.sh)" >&2; exit 1; }
if [ "$bg_tiff" -ef "$dir/dmg-background.tiff" ]; then
  "$dir/check-dmg-background.sh" >/dev/null || { echo "make-dmg.sh: the background TIFF is out of date with its SVG (run platforms/macos/render-dmg-background.sh)" >&2; exit 1; }
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/delu-pad-dmg.XXXXXX")
mount=""
attached=0
cleanup() {
  if [ "$attached" = 1 ]; then
    hdiutil detach "$mount" >/dev/null 2>&1 || hdiutil detach -force "$mount" >/dev/null 2>&1 || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
stage="$work/root"
mkdir -p "$stage/.background"
ditto --norsrc --noextattr --noqtn "$app" "$stage/Delupad.app"
ln -s /Applications "$stage/Applications"
cp "$bg_tiff" "$stage/$DMG_BG_PATH"
if [ "${DMG_PLAIN:-}" = "1" ]; then
  echo "make-dmg.sh: DMG_PLAIN=1: building an undecorated window (no .DS_Store layout)" >&2
  # hdiutil now and then fails with "Resource busy" on CI runners; a retry gets through.
  for try in 1 2 3; do
    rm -f "$dmg"
    hdiutil create -volname "$DMG_VOLUME_NAME" -srcfolder "$stage" -fs HFS+ -format ULMO "$dmg" && break
    [ $try = 3 ] && exit 1; sleep 5
  done
  exit 0
fi
# Laid-out path: build a read-write image, mount it without opening any window,
# write .DS_Store into the mount, detach and convert. The background alias is
# retargeted at the final volume name by write-dmg-dsstore.py. Any failure
# here exits non-zero (the trap detaches only the mount above).
rw="$work/rw.dmg"
hdiutil create -volname "$DMG_VOLUME_NAME" -srcfolder "$stage" -fs HFS+ -format UDRW "$rw"
mount="$work/mnt"
mkdir -p "$mount"
hdiutil attach -readwrite -nobrowse -noverify -noautoopen -mountpoint "$mount" "$rw" >/dev/null
attached=1
python3 "$dir/write-dmg-dsstore.py" "$mount" "$dir/dmg-layout.env"
rm -rf "$mount/.fseventsd" "$mount/.Trashes" "$mount/.Spotlight-V100"
sync
hdiutil detach "$mount"
attached=0
rm -f "$dmg"
for try in 1 2 3; do
  hdiutil convert "$rw" -format ULMO -o "$dmg" && break
  [ $try = 3 ] && { echo "make-dmg.sh: hdiutil convert failed" >&2; exit 1; }
  sleep 5
done
# Prove the shipped image carries the layout before calling it done.
"$dir/check-dmg.sh" "$dmg" "$bg_tiff"
