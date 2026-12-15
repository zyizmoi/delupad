#!/usr/bin/env bash
# Local tests for the installer disk image window layout: make-dmg.sh writes
# the .DS_Store directly (no Finder), check-dmg.sh proves a built image
# carries it, a plain image (DMG_PLAIN=1, the explicit choice) fails that
# check and is refused by beta-upload.sh, and the shipped background TIFF
# must be the render of its SVG. Builds a tiny ad-hoc fixture Delupad.app
# (the /bin/sleep stand-in the beta-host tests use); nothing is launched and
# only images mounted here are detached.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

fail() { echo "test-dmg-layout: FAIL: $*" >&2; exit 1; }
pass() { echo "test-dmg-layout: ok: $*"; }

case $(uname -m) in
  arm64 | aarch64) HOST_ARCH=arm64 ;;
  x86_64) HOST_ARCH=x86_64 ;;
  *) fail "unsupported host arch $(uname -m)" ;;
esac

WORK=$(mktemp -d "${TMPDIR:-/tmp}/delu-dmg-layout-test.XXXXXX")
cleanup() {
  # The stale-relative case below appends a byte to the wired TIFF; put it back
  # even if the test dies mid-case.
  if [ -f "$WORK/wired-backup.tiff" ]; then cp "$WORK/wired-backup.tiff" platforms/macos/dmg-background.tiff; fi
  rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

# --- fixture app -------------------------------------------------------------
APP="$WORK/fixture/Delupad.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp /bin/sleep "$APP/Contents/MacOS/delu-pad"
cp /bin/sleep "$APP/Contents/MacOS/delu"
chmod +x "$APP/Contents/MacOS/delu" "$APP/Contents/MacOS/delu-pad"
cat >"$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Delupad</string>
<key>CFBundleIdentifier</key><string>app.delu.pad</string>
<key>CFBundleExecutable</key><string>delu-pad</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
codesign --force --sign - --deep "$APP" >/dev/null 2>&1 || fail "could not ad-hoc sign the fixture app"
codesign --verify --deep --strict "$APP" >/dev/null 2>&1 || fail "fixture app signature does not verify"

# --- laid-out image passes -----------------------------------------------------
platforms/macos/make-dmg.sh "$APP" "$WORK/laid-out.dmg" >/dev/null 2>&1 || fail "make-dmg.sh could not build the laid-out fixture image"
OUT=$(platforms/macos/check-dmg.sh "$WORK/laid-out.dmg" 2>&1) || fail "check-dmg.sh refused the laid-out image: $OUT"
printf '%s' "$OUT" | grep -q "matches the layout" || fail "check-dmg.sh did not report the layout match: $OUT"
pass "make-dmg.sh lays out the window and check-dmg.sh accepts the image"

# --- plain image (explicit DMG_PLAIN=1) fails the check --------------------------
DMG_PLAIN=1 platforms/macos/make-dmg.sh "$APP" "$WORK/plain.dmg" >/dev/null 2>&1 || fail "make-dmg.sh could not build the plain fixture image"
if OUT=$(platforms/macos/check-dmg.sh "$WORK/plain.dmg" 2>&1); then fail "check-dmg.sh accepted the plain image: $OUT"; fi
printf '%s' "$OUT" | grep -q ".DS_Store is missing" || fail "plain-image refusal gave the wrong message: $OUT"
pass "check-dmg.sh refuses a plain image (no .DS_Store)"

# --- beta-upload refuses the plain image -----------------------------------------
PLAIN_BETA="$WORK/delu-pad-0.2.0-beta.1+20261213T0000Z-macos-$HOST_ARCH-unsigned.dmg"
cp "$WORK/plain.dmg" "$PLAIN_BETA"
(cd "$WORK" && shasum -a 256 "$(basename "$PLAIN_BETA")" >"$(basename "$PLAIN_BETA").sha256")
if OUT=$(scripts/beta-upload.sh "$PLAIN_BETA" 2>&1); then fail "beta-upload.sh accepted a plain image: $OUT"; fi
printf '%s' "$OUT" | grep -q "layout check failed" || fail "beta-upload refusal gave the wrong message: $OUT"
pass "beta-upload.sh refuses a disk image without the laid-out window"

# --- background TIFF must be in date with its SVG --------------------------------
OUT=$(platforms/macos/check-dmg-background.sh 2>&1) || fail "check-dmg-background.sh refused the wired pair: $OUT"
printf '%s' "$OUT" | grep -q "matches" || fail "stale check did not report the match: $OUT"
cp platforms/macos/dmg-background.tiff "$WORK/stale.tiff"
printf 'x' >>"$WORK/stale.tiff"
if OUT=$(platforms/macos/check-dmg-background.sh platforms/macos/dmg-background.svg "$WORK/stale.tiff" 2>&1); then fail "check-dmg-background.sh accepted a stale TIFF: $OUT"; fi
printf '%s' "$OUT" | grep -q "out of date" || fail "stale refusal gave the wrong message: $OUT"
pass "check-dmg-background.sh accepts the wired pair and refuses a stale TIFF"

# --- DMG_PLAIN other than exactly 1 still lays out --------------------------------
DMG_PLAIN=0 platforms/macos/make-dmg.sh "$APP" "$WORK/not-plain.dmg" >/dev/null 2>&1 || fail "make-dmg.sh could not build with DMG_PLAIN=0"
OUT=$(platforms/macos/check-dmg.sh "$WORK/not-plain.dmg" 2>&1) || fail "DMG_PLAIN=0 image was not laid out: $OUT"
pass "DMG_PLAIN=0 builds a laid-out image (only exactly 1 is plain)"

# --- background alias field mutants are refused -------------------------------------
# Copies of the laid-out fixture with one background-alias field changed, as in the
# review's mutant matrix: wrong volume mountpoint, wrong target volume path, and
# wrong carbon path plus filename. check-dmg.sh must refuse each one.
mutant_dmg() {
  # $1 = mode (volume-mountpoint|target-path|carbon-filename|incomplete), $2 = output dmg
  local rw="$WORK/mutant-rw-$1.dmg" mnt="$WORK/mutant-mnt-$1"
  rm -f "$rw"
  hdiutil convert "$WORK/laid-out.dmg" -format UDRW -o "$rw" >/dev/null 2>&1 || fail "could not copy the fixture for the $1 mutant"
  mkdir -p "$mnt"
  hdiutil attach -readwrite -nobrowse -noverify -noautoopen -mountpoint "$mnt" "$rw" >/dev/null 2>&1 || fail "could not mount the fixture copy for the $1 mutant"
  python3 - "$mnt" "$1" <<'PY'
import os, sys
sys.path.insert(0, "platforms/macos/dmgtools")
mnt, mode = sys.argv[1], sys.argv[2]
from ds_store import DSStore
from mac_alias import Alias
store_path = os.path.join(mnt, ".DS_Store")
if mode == "incomplete":
    with DSStore.open(store_path, "w+") as store:
        store["."]["vSrn"] = ("long", 1)
elif True:
  with DSStore.open(store_path, "r+") as store:
    icvp = dict(store["."]["icvp"])
    alias = Alias.from_bytes(icvp["backgroundImageAlias"])
    if mode == "volume-mountpoint":
        alias.volume.posix_path = b"/Volumes/Other"
    elif mode == "target-path":
        alias.target.posix_path = b"/Volumes/Other/.background/background.tiff"
    elif mode == "carbon-filename":
        alias.target.carbon_path = b"Other:.background:\x00background.tiff"
        alias.target.filename = b"evil.tiff"
    else:
        raise SystemExit("unknown mutant mode " + mode)
    icvp["backgroundImageAlias"] = alias.to_bytes()
    store["."]["icvp"] = icvp
PY
  sync
  hdiutil detach "$mnt" >/dev/null 2>&1 || { sleep 1; hdiutil detach "$mnt" >/dev/null 2>&1 || hdiutil detach -force "$mnt" >/dev/null 2>&1; }
  rmdir "$mnt" 2>/dev/null || rm -rf "$mnt"
  mv "$rw" "$2"
}
for mode in volume-mountpoint target-path carbon-filename; do
  mutant_dmg "$mode" "$WORK/mutant-$mode.dmg"
  if OUT=$(platforms/macos/check-dmg.sh "$WORK/mutant-$mode.dmg" 2>&1); then fail "check-dmg.sh accepted the $mode alias mutant: $OUT"; fi
  printf '%s' "$OUT" | grep -q "background" || fail "$mode mutant refusal gave the wrong message: $OUT"
done
pass "check-dmg.sh refuses wrong-volume and wrong-path background aliases"

# --- corrupt or incomplete .DS_Store fails plainly, no traceback -----------------------
# A non-buddy .DS_Store cannot be kept on a live read-write mount (macOS deletes
# an invalid one within seconds, and hdiutil create drops the file from a staging
# folder), so the mounted-image case uses a valid buddy file with the layout
# records missing, and the non-buddy case runs the checker directly on a folder.
mutant_dmg incomplete "$WORK/mutant-incomplete.dmg"
if OUT=$(platforms/macos/check-dmg.sh "$WORK/mutant-incomplete.dmg" 2>&1); then fail "check-dmg.sh accepted an incomplete .DS_Store: $OUT"; fi
printf '%s' "$OUT" | grep -q "corrupt or incomplete" || fail "incomplete-store refusal gave the wrong message: $OUT"
printf '%s' "$OUT" | grep -q "Traceback" && fail "incomplete .DS_Store died with a traceback: $OUT" || true
mkdir -p "$WORK/fake-store"
printf 'not a buddy file\n' >"$WORK/fake-store/.DS_Store"
if OUT=$(python3 platforms/macos/check-dmg-dsstore.py "$WORK/fake-store" platforms/macos/dmg-layout.env 2>&1); then fail "checker accepted a non-buddy .DS_Store: $OUT"; fi
printf '%s' "$OUT" | grep -q "corrupt or incomplete" || fail "non-buddy refusal gave the wrong message: $OUT"
printf '%s' "$OUT" | grep -q "Traceback" && fail "non-buddy .DS_Store died with a traceback: $OUT" || true
pass "check-dmg reports corrupt or incomplete .DS_Store plainly, without a traceback"

# --- a short background fails the height check ----------------------------------------
mkdir -p "$WORK/short-frames"
sips -c 200 640 platforms/macos/dmg-background.tiff --out "$WORK/short-frames/bg@1x.png" >/dev/null 2>&1 || fail "could not crop the 1x short background"
sips -z 400 1280 "$WORK/short-frames/bg@1x.png" --out "$WORK/short-frames/bg@2x.png" >/dev/null 2>&1 || fail "could not resize the 2x short background"
tiffutil -cathidpicheck "$WORK/short-frames/bg@1x.png" "$WORK/short-frames/bg@2x.png" -out "$WORK/short.tiff" >/dev/null 2>&1 || fail "could not assemble the short background TIFF"
if OUT=$(DMG_BG_TIFF="$WORK/short.tiff" platforms/macos/make-dmg.sh "$APP" "$WORK/short.dmg" 2>&1); then fail "make-dmg.sh accepted a 640x200 background: $OUT"; fi
printf '%s' "$OUT" | grep -q "height" || fail "short-background refusal gave the wrong message: $OUT"
pass "a 640x200 background is refused on height, not just width"

# --- a relative spelling of the wired TIFF still gets the stale check ------------------
cp platforms/macos/dmg-background.tiff "$WORK/wired-backup.tiff"
printf 'x' >>platforms/macos/dmg-background.tiff
if OUT=$(DMG_BG_TIFF="platforms/macos/../macos/dmg-background.tiff" platforms/macos/make-dmg.sh "$APP" "$WORK/stale-relative.dmg" 2>&1); then
  cp "$WORK/wired-backup.tiff" platforms/macos/dmg-background.tiff
  fail "a relative-spelling DMG_BG_TIFF skipped the stale check: $OUT"
fi
cp "$WORK/wired-backup.tiff" platforms/macos/dmg-background.tiff
cmp -s "$WORK/wired-backup.tiff" platforms/macos/dmg-background.tiff || fail "could not restore the wired TIFF after the stale case"
printf '%s' "$OUT" | grep -q "out of date" || fail "relative-spelling refusal gave the wrong message: $OUT"
pass "a relative spelling of the wired TIFF still gets the stale check"

echo "test-dmg-layout: all cases passed"
