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
cleanup() { rm -rf "$WORK"; }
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

echo "test-dmg-layout: all cases passed"
