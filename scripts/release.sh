#!/bin/bash
# Build, sign, notarize and package this checkout as a .dmg (the download) and a .zip (the in-app
# updater's package, latest/update-*.json); never launches the app.
# MACOS_TARGET=x86_64-apple-darwin cross-compiles Intel on Apple Silicon.
# SIGNING_IDENTITY=- creates an ad-hoc signed, unnotarized CI package only.
# WITH_ANDROID=1 also builds the signed Android release APK and AAB (scripts/android-build.sh). They are
# signed with the release key from the macOS keychain (scripts/android-keystore.sh setup), the same
# pattern as scripts/keys.sh, never a file or an environment variable. The script stops before the long
# build when the key is missing, and never signs a release with the debug key (privacy audit F10).
# Not allowed with SIGNING_IDENTITY=-, which is the unpublished CI package.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${SIGNING_IDENTITY:?Set SIGNING_IDENTITY to your Developer ID Application identity}"
if [ "$SIGNING_IDENTITY" != - ]; then
  : "${NOTARY_PROFILE:?Set NOTARY_PROFILE to a notarytool keychain profile}"
fi
with_android=${WITH_ANDROID:-0}
if [ "$with_android" = 1 ]; then
  [ "$SIGNING_IDENTITY" != - ] || { echo "WITH_ANDROID=1 needs a real SIGNING_IDENTITY: the ad-hoc CI package is never published" >&2; exit 1; }
  scripts/android-keystore.sh check
fi
export MACOSX_DEPLOYMENT_TARGET=13.0
target=${MACOS_TARGET:-$(rustc -vV | sed -n 's/^host: //p')}
case "$target" in
  aarch64-apple-darwin) arch=arm64 ;;
  x86_64-apple-darwin) arch=x86_64 ;;
  *) echo "Unsupported macOS target: $target" >&2; exit 1 ;;
esac
# The dist profile (root Cargo.toml): LTO, no symbols, line tables in a dSYM.
binary="${CARGO_TARGET_DIR:-target}/dist/delu-pad"
if [ -n "${MACOS_TARGET:-}" ]; then
  cargo build --profile dist --locked --target "$target" -p delu-pad -p delu-cli
  binary="${CARGO_TARGET_DIR:-target}/$target/dist/delu-pad"
else
  cargo build --profile dist --locked -p delu-pad -p delu-cli
fi
# The `delu` command line tool (apps/delu-cli), shipped inside the app.
cli="$(dirname "$binary")/delu"
lipo "$binary" -verify_arch "$arch"
lipo "$cli" -verify_arch "$arch"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=$(mktemp -d "$PWD/dist-release.XXXXXX")
app="$out/Delu Pad.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$cli" "$app/Contents/MacOS/"
# Kept beside the package, not in it: resolves the addresses a panic logs
# (`atos -o <dSYM> -l <base> <addresses>`) and crash reports, matched by UUID.
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$binary.dSYM/" "$out/dSYM-delu-pad-$version-macos-$arch.zip"
cp LICENSE THIRD_PARTY.md "$app/Contents/Resources/"
# Apple's container migration: the old folders.json and settings move into the sandbox container once.
cp platforms/macos/container-migration.plist "$app/Contents/Resources/container-migration.plist"
plutil -lint "$app/Contents/Resources/container-migration.plist"
icons="$out/AppIcon.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" apps/delu-pad/assets/branding/app-icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" apps/delu-pad/assets/branding/app-icon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/AppIcon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Delu Pad</string>
<key>CFBundleDisplayName</key><string>Delu Pad</string>
<key>CFBundleIdentifier</key><string>app.delu.pad</string>
<key>CFBundleExecutable</key><string>delu-pad</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSMicrophoneUsageDescription</key><string>Delu Pad records a voice note when you press the microphone button.</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSDocumentsFolderUsageDescription</key><string>Delu Pad keeps your notes in the Delu Notes folder in Documents.</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Markdown</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string></array>
    <key>CFBundleTypeExtensions</key><array><string>md</string><string>markdown</string><string>mdown</string></array>
  </dict><dict>
    <key>CFBundleTypeName</key><string>Folder</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>public.folder</string></array>
  </dict></array>
<key>CFBundleURLTypes</key><array><dict>
    <key>CFBundleURLName</key><string>app.delu.pad.open</string>
    <key>CFBundleURLSchemes</key><array><string>delu</string></array>
  </dict></array>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
# The nested tool first: notarization wants every executable signed.
# The app gets the App Sandbox entitlements (platforms/macos/delu-pad.entitlements). The `delu` tool
# gets none: unsandboxed, so it runs from Terminal and reads the folders as the user (a sandboxed or
# `inherit` tool is killed outside the app). A Mac App Store build must drop it
# (docs/architecture/SANDBOX.md, "Command-line tool").
if [ "$SIGNING_IDENTITY" = - ]; then
  codesign --force --sign - "$app/Contents/MacOS/delu"
  codesign --force --sign - --entitlements platforms/macos/delu-pad.entitlements "$app"
else
  codesign --force --options runtime --timestamp --sign "$SIGNING_IDENTITY" "$app/Contents/MacOS/delu"
  codesign --force --options runtime --timestamp --entitlements platforms/macos/delu-pad.entitlements --sign "$SIGNING_IDENTITY" "$app"
fi
# The tool must not: it would not start from Terminal.
if codesign -d --entitlements - "$app/Contents/MacOS/delu" 2>/dev/null | grep -q 'com.apple.security.app-sandbox'; then
  echo "the delu tool must be signed without the App Sandbox" >&2; exit 1
fi
# The seal must carry the sandbox: a package without it would pass every other check.
codesign -d --entitlements - "$app" 2>/dev/null | grep -q 'com.apple.security.app-sandbox' \
  || { echo "Delu Pad.app is not signed with the App Sandbox entitlement" >&2; exit 1; }
codesign --verify --deep --strict --verbose=2 "$app"
suffix=
if [ "$SIGNING_IDENTITY" = - ]; then
  suffix=-unsigned
  echo "CI package only: ad-hoc signed, without notarization; do not publish."
else
  ditto -c -k --norsrc --noextattr --noqtn --keepParent "$app" "$out/notarization.zip"
  xcrun notarytool submit "$out/notarization.zip" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json > "$out/notarization.json"
  python3 - "$out/notarization.json" <<'PYTHON'
import json, sys
result = json.load(open(sys.argv[1]))
if result.get("status") != "Accepted":
    raise SystemExit("Notarization was not accepted; see " + sys.argv[1])
print("Notarization accepted:", result["id"])
PYTHON
  xcrun stapler staple "$app"
  xcrun stapler validate "$app"
  spctl --assess --type execute --verbose=2 "$app"
fi
archive="$out/delu-pad-$version-macos-$arch$suffix.zip"
# No extended attributes: ditto stores them as `._*` entries, which unzip and
# other tools unpack as real files inside the bundle, breaking its signature
# ("damaged and can't be opened", #407). The bundle goes in under its own name.
legacy="$out/zip-root/Delu Pad.app"
mkdir "$out/zip-root"
ditto --norsrc --noextattr --noqtn "$app" "$legacy"
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$legacy" "$archive"
rm -rf "$out/zip-root"
if unzip -l "$archive" | grep '/\._' >/dev/null; then echo "AppleDouble entries in $archive" >&2; exit 1; fi
(cd "$out" && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
# The download people install from: the same stapled .app beside an /Applications link to drag it onto,
# in a laid-out window (make-dmg.sh), about a fifth smaller than the zip.
# The zip above stays the in-app updater's package (latest/update-*.json); both hold the same bundle.
dmg="$out/delu-pad-$version-macos-$arch$suffix.dmg"
SIGNING_IDENTITY="$SIGNING_IDENTITY" platforms/macos/make-dmg.sh "$app" "$dmg"
if [ "$SIGNING_IDENTITY" = - ]; then
  codesign --force --sign - "$dmg"
else
  codesign --force --timestamp --sign "$SIGNING_IDENTITY" "$dmg"
  xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json > "$out/notarization-dmg.json"
  python3 - "$out/notarization-dmg.json" <<'PYTHON'
import json, sys
result = json.load(open(sys.argv[1]))
if result.get("status") != "Accepted":
    raise SystemExit("DMG notarization was not accepted; see " + sys.argv[1])
print("DMG notarization accepted:", result["id"])
PYTHON
  xcrun stapler staple "$dmg"
  xcrun stapler validate "$dmg"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
fi
codesign --verify --strict --verbose=2 "$dmg"
hdiutil verify "$dmg"
# Mounted read-only, the copy inside must still pass the strict signature check.
mount=$(mktemp -d)
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg"
check=0
codesign --verify --deep --strict "$mount/Delu Pad.app" && [ -L "$mount/Applications" ] || check=1
hdiutil detach "$mount"; rmdir "$mount"
[ $check = 0 ] || { echo "$dmg: the app inside does not verify" >&2; exit 1; }
(cd "$out" && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256")
if [ "$with_android" = 1 ]; then
  # android-build.sh reads the key from the keychain, builds, and verifies the signature of what it wrote.
  VARIANT=release zsh scripts/android-build.sh
  VARIANT=release FORMAT=aab zsh scripts/android-build.sh
  cp target/android/delu-pad-release.apk "$out/delu-pad-$version-android.apk"
  cp target/android/delu-pad-release.aab "$out/delu-pad-$version-android.aab"
  (cd "$out" && shasum -a 256 "delu-pad-$version-android.apk" "delu-pad-$version-android.aab" > "delu-pad-$version-android.sha256")
fi
printf 'Release artifacts: %s (download), %s (in-app update)\nDebug symbols (keep, do not publish): %s\n' "$dmg" "$archive" "$out/dSYM-delu-pad-$version-macos-$arch.zip"
