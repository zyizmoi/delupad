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
# WITH_UPDATER=1 (dev only, ad-hoc only): also compile the `updater` feature, embed the
# vendored Sparkle framework, and inject SUFeedURL/SUPublicEDKey plus the feed URL and
# release public key from the untracked `.release-feed-local.sh` config (template:
# scripts/release-feed.local.example.sh). The build fails without that config. Shipped
# builds never set it: the updater stays off until Developer ID signing exists (owner
# decision, 14 Dec 2026; `cargo xtask guard no-updater` proves beta/release keep it out).
set -euo pipefail
# Packaging preview switches must never ride into a release: unset them here, before any
# queue re-exec, so make-dmg.sh always lays out and check-dmg.sh always gates.
unset DMG_PLAIN DMG_BG_TIFF DMG_EXPECT_BG_TIFF
root=$(cd "$(dirname "$0")/.." && pwd)
# The whole build (dist cargo, signing, packaging, notarization and the optional Android builds) is
# one queued heavy task (docs/development/build-queue.md), like the web and Android builds: queuing
# each cargo call alone would run this build beside the other heavy tasks, invisible as one unit.
# Inside the task DELU_QUEUED=1 makes the cargo shim and the nested android-build.sh runs direct, so
# nothing queues twice; DELU_NO_QUEUE=1 runs everything here and now. beta-mac.sh passes its own
# DELU_QUEUE_LABEL; priority stays queue.sh's (DELU_QUEUE_PRIORITY, then the per-worktree file).
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  if [ -z "${DELU_QUEUE_LABEL:-}" ]; then
    release_label_version=$("$root/scripts/version.sh" print 2>/dev/null || printf 'unknown')
    if [ "${DELU_APP_FEATURES:-}" = beta ]; then
      DELU_QUEUE_LABEL="beta-mac $release_label_version"
    else
      DELU_QUEUE_LABEL="release $release_label_version"
    fi
    if [ "${WITH_ANDROID:-0}" = 1 ]; then
      DELU_QUEUE_LABEL="$DELU_QUEUE_LABEL +android"
    fi
    export DELU_QUEUE_LABEL
  fi
  exec "$root/scripts/queue.sh" "$root/scripts/release.sh" "$@"
fi
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"
# shellcheck source=cargo-cache.sh
. "$root/scripts/cargo-cache.sh"
# shellcheck source=lib/channel.sh
. "$root/scripts/lib/channel.sh"
# shellcheck source=lib/mac-links.sh
. "$root/scripts/lib/mac-links.sh"
# shellcheck source=lib/build-paths.sh
. "$root/scripts/lib/build-paths.sh"
: "${SIGNING_IDENTITY:?Set SIGNING_IDENTITY to your Developer ID Application identity}"
if [ "$SIGNING_IDENTITY" != - ]; then
  : "${NOTARY_PROFILE:?Set NOTARY_PROFILE to a notarytool keychain profile}"
fi
with_android=${WITH_ANDROID:-0}
# A Developer ID release is the tagged commit and nothing else: a clean tree, HEAD at v<version>, no
# nightly or hand-set stamp left in the environment (scripts/version.sh would honour it). The ad-hoc CI
# package (SIGNING_IDENTITY=-) is never published and skips this.
if [ "$SIGNING_IDENTITY" != - ]; then
  for var in DELU_PRERELEASE DELU_STAMP DELU_BUILD_TIME DELU_BUILD_NUMBER DELU_BUILD_ID DELU_NIGHTLY_VERSION; do
    [ -z "${!var:-}" ] || { echo "release.sh: $var is set ('${!var}'); a signed release takes its stamp from the tag (unset it)" >&2; exit 1; }
  done
  [ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "release.sh: the tree has tracked changes; a signed release is built from the clean tag" >&2; exit 1; }
  release_version=$(scripts/version.sh print)
  release_tag=$(git describe --exact-match --tags --match "v$release_version" HEAD 2>/dev/null || true)
  [ "$release_tag" = "v$release_version" ] || { echo "release.sh: HEAD is not tagged v$release_version; tag the release commit first" >&2; exit 1; }
fi
if [ "$with_android" = 1 ]; then
  [ "$SIGNING_IDENTITY" != - ] || { echo "WITH_ANDROID=1 needs a real SIGNING_IDENTITY: the ad-hoc CI package is never published" >&2; exit 1; }
  scripts/android-keystore.sh check
fi
with_updater=${WITH_UPDATER:-0}
# The dev updater build: ad-hoc only until Developer ID signing can carry it (see the
# header). It fails before the long build when the untracked local feed config is missing
# or still carries the template placeholder: a beta/release build must never guess a host.
if [ "$with_updater" = 1 ]; then
  [ "$SIGNING_IDENTITY" = - ] || { echo "release.sh: WITH_UPDATER=1 needs SIGNING_IDENTITY=- (dev updater builds are ad-hoc until Developer ID signing ships the feature)" >&2; exit 1; }
  [ -f .release-feed-local.sh ] || { echo "release.sh: WITH_UPDATER=1 needs the untracked .release-feed-local.sh config (copy scripts/release-feed.local.example.sh and fill it in)" >&2; exit 1; }
  . ./.release-feed-local.sh
  case "${DELU_FEED_BASE:-}" in
    *\<* | '') echo "release.sh: .release-feed-local.sh DELU_FEED_BASE must be a real https URL with no placeholder (see scripts/release-feed.local.example.sh)" >&2; exit 1 ;;
  esac
  case "${DELU_FEED_BASE:-}" in
    https://*) ;;
    *) echo "release.sh: .release-feed-local.sh DELU_FEED_BASE must be https (the feed is signature-checked, but the transport is TLS too)" >&2; exit 1 ;;
  esac
  case "${DELU_RELEASE_PUBKEY_B64:-}" in
    *[!A-Za-z0-9+/=]*|'') echo "release.sh: .release-feed-local.sh DELU_RELEASE_PUBKEY_B64 must be the base64 Ed25519 public key (44 chars with padding, no placeholder)" >&2; exit 1 ;;
  esac
  [ ${#DELU_RELEASE_PUBKEY_B64} -eq 44 ] || { echo "release.sh: DELU_RELEASE_PUBKEY_B64 must be 44 base64 characters (an Ed25519 public key)" >&2; exit 1; }
  export DELU_FEED_URL="$DELU_FEED_BASE/beta.json"
  export DELU_RELEASE_PUBKEY_B64
  echo "release.sh: WITH_UPDATER=1 (dev updater build; feed injected from .release-feed-local.sh)"
fi
export MACOSX_DEPLOYMENT_TARGET=13.0
target=${MACOS_TARGET:-$(rustc -vV | sed -n 's/^host: //p')}
case "$target" in
  aarch64-apple-darwin) arch=arm64 ;;
  x86_64-apple-darwin) arch=x86_64 ;;
  *) echo "Unsupported macOS target: $target" >&2; exit 1 ;;
esac
# One build stamp for the names and the bundle metadata (docs/development/versioning.md): the version,
# the UTC build time and the commit; About and the delu tool show it through DELU_STAMP, which the
# child builds inherit too. A release at the tag v<version> drops the commit, never the time.
stamp=$(scripts/version.sh stamp); export DELU_STAMP="$stamp"
core=$(scripts/version.sh core)
build_number=$(scripts/version.sh build-number)
DELU_BUILD_ID=$(scripts/version.sh build-id); export DELU_BUILD_ID
export DELU_BUILD_NUMBER="$build_number"
feature_args=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then
  # A feature variant is a tester/dev package, never the signed release: refuse it with a
  # real signing identity, and refuse any value outside the allow-list (`beta`, the closed-
  # beta feature), so this passthrough cannot smuggle dev-keys, personal or perf-hud into a
  # shipped build unseen by the static script guards. The binary scan below still runs.
  if [ "$SIGNING_IDENTITY" != - ]; then
    echo "release.sh: DELU_APP_FEATURES is set but SIGNING_IDENTITY is a real identity; feature variants are ad-hoc packages only (unset DELU_APP_FEATURES for a signed release)" >&2
    exit 1
  fi
  case "$DELU_APP_FEATURES" in
    beta) ;;
    *)
      echo "release.sh: DELU_APP_FEATURES='$DELU_APP_FEATURES' is not allowed; only 'beta' may be passed (closed-beta packages)" >&2
      exit 1
      ;;
  esac
  echo "release.sh: DELU_APP_FEATURES=$DELU_APP_FEATURES (beta tester package, ad-hoc signed)"
fi
# A numbered beta (X.Y.Z-beta.N) is the beta package whoever builds it, signed or not: sync is greyed
# out (scripts/lib/channel.sh), as in the Linux and Android builds.
if [ -z "${DELU_APP_FEATURES:-}" ] && numbered_beta "$root"; then
  export DELU_APP_FEATURES=beta
  echo "release.sh: DELU_APP_FEATURES=beta (numbered beta: sync greyed out)"
fi
if [ -n "${DELU_APP_FEATURES:-}" ]; then
  feature_args=(--features "$DELU_APP_FEATURES")
fi
# The one other feature this script may add, and only through the WITH_UPDATER gate above
# (ad-hoc dev builds with the local feed config): never through DELU_APP_FEATURES, which
# stays beta-only, and never in a shipped build.
if [ "$with_updater" = 1 ]; then
  if [ ${#feature_args[@]} -eq 0 ]; then
    feature_args=(--features updater)
  else
    feature_args[1]="${feature_args[1]},updater"
  fi
fi
# No build-machine path in a shipped file: the workspace, CARGO_HOME, the sysroot and the target directory are
# remapped for rustc and the C compilers (scripts/lib/build-paths.sh), and everything handed out is scanned.
delu_remap_paths "$root"
# The dist profile (root Cargo.toml): LTO, no symbols, line tables in a dSYM.
binary="${CARGO_TARGET_DIR:-target}/dist/delu-pad"
if [ -n "${MACOS_TARGET:-}" ]; then
  cargo build --profile dist --locked --target "$target" -p delu-pad -p delu-cli "${feature_args[@]+"${feature_args[@]}"}"
  binary="${CARGO_TARGET_DIR:-target}/$target/dist/delu-pad"
else
  cargo build --profile dist --locked -p delu-pad -p delu-cli "${feature_args[@]+"${feature_args[@]}"}"
fi
# The `delu` command line tool (apps/delu-cli), shipped inside the app.
cli="$(dirname "$binary")/delu"
lipo "$binary" -verify_arch "$arch"
lipo "$cli" -verify_arch "$arch"
# What ships carries no dev-key reader, personal-build marker or dev-proxy entry: checked on the built
# binaries before anything is signed (cicd/release-native.yaml checks the CI package the same way).
# The build-path scan builds xtask (without the remapping flags, which are for the shipped build) and fails
# closed: a home folder found here stops the run before anything is packaged, signed or sent to Apple.
delu_build_paths_scan "$root" "$binary" "$cli" \
  || { echo "release.sh: the built binaries carry build-machine paths; refusing to package them" >&2; exit 1; }
scripts/xtask.sh guard no-dev-keys --no-build "$binary" "$cli"
# What ships links only macOS's own libraries: a dylib from Homebrew or a toolchain would crash at
# launch on a tester's Mac that does not have it.
mac_links_ok "$binary" "$cli"
out=$(mktemp -d "$PWD/dist-release.XXXXXX")
app="$out/Delupad.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$cli" "$app/Contents/MacOS/"
# The dev updater build embeds Sparkle (vendor/sparkle, pinned there) with symlinks
# preserved; shipped builds never carry the framework. Nested code is re-signed ad-hoc
# further below, before the app seal.
if [ "$with_updater" = 1 ]; then
  mkdir -p "$app/Contents/Frameworks"
  ditto "vendor/sparkle/Sparkle.framework" "$app/Contents/Frameworks/Sparkle.framework"
fi
# Kept beside the package, not in it: resolves the addresses a panic logs
# (`atos -o <dSYM> -l <base> <addresses>`) and crash reports, matched by UUID.
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$binary.dSYM/" "$out/$(scripts/version.sh artifact macos --arch "$arch" --format dsym)"
cp LICENSE THIRD_PARTY_NOTICES.md THIRD_PARTY.md "$app/Contents/Resources/"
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
# Sparkle's keys, only in a WITH_UPDATER dev build: the feed URL and public key come from
# the untracked local config above, never from a tracked file. Automatic checks stay off
# in the plist (Sparkle must not prompt); our Settings switch is the only consent, and
# the shared cadence calls Sparkle's background check, so the plist interval is a backstop.
sparkle_plist=""
if [ "$with_updater" = 1 ]; then
  sparkle_plist="<key>SUFeedURL</key><string>$DELU_FEED_BASE/appcast.xml</string>
<key>SUPublicEDKey</key><string>$DELU_RELEASE_PUBKEY_B64</string>
<key>SUEnableAutomaticChecks</key><false/>
<key>SUScheduledCheckInterval</key><integer>86400</integer>
<key>SUAutomaticallyUpdate</key><false/>
<key>SUVerifyUpdateBeforeExtraction</key><true/>
<key>SUEnableInstallerLauncherService</key><true/>
"
fi
# No microphone usage description: voice capture is off in every build (the `voice`
# feature, guard no-voice), so the app never opens the microphone. System-keyboard
# dictation still works: macOS delivers it as committed text through the text system,
# which needs no usage description and no audio-input entitlement.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Delupad</string>
<key>CFBundleDisplayName</key><string>Delupad</string>
<key>CFBundleIdentifier</key><string>app.delu.pad</string>
<key>CFBundleExecutable</key><string>delu-pad</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$core</string>
<key>CFBundleVersion</key><string>$build_number</string>
<key>DeluVersion</key><string>$stamp</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSDocumentsFolderUsageDescription</key><string>Delupad keeps your notes as plain files in a folder in Documents.</string>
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
$sparkle_plist</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
# The whole bundle, before it is signed and before notarization sends it to Apple.
delu_build_paths_scan "$root" "$app" \
  || { echo "release.sh: $app carries build-machine paths; refusing to sign or notarize it" >&2; exit 1; }
# The nested tool first: notarization wants every executable signed.
# The app gets the App Sandbox entitlements (platforms/macos/delu-pad.entitlements). The `delu` tool
# gets none: unsandboxed, so it runs from Terminal and reads the folders as the user (a sandboxed or
# `inherit` tool is killed outside the app). A Mac App Store build must drop it
# (docs/architecture/SANDBOX.md, "Command-line tool").
# Sparkle's nested code, re-signed ad-hoc (WITH_UPDATER is ad-hoc only today) before the
# app seal below: helpers first, framework last, never --deep (Sparkle's sandboxing
# guide). The framework was copied in above, so its seal is fresh again.
if [ "$with_updater" = 1 ]; then
  fw="$app/Contents/Frameworks/Sparkle.framework"
  for xpc in "$fw"/Versions/B/XPCServices/*.xpc; do
    [ -d "$xpc" ] || continue
    codesign --force --sign - "$xpc"
  done
  codesign --force --sign - "$fw/Versions/B/Autoupdate"
  codesign --force --sign - "$fw/Versions/B/Updater.app"
  codesign --force --sign - "$fw"
  codesign --verify --deep --strict "$fw"
fi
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
  || { echo "Delupad.app is not signed with the App Sandbox entitlement" >&2; exit 1; }
codesign --verify --deep --strict --verbose=2 "$app"
if [ "$SIGNING_IDENTITY" = - ]; then
  if [ "${DELU_APP_FEATURES:-}" = beta ]; then
    echo "Beta package: ad-hoc signed, without notarization (testers open it via docs/beta/tester-guide.md)."
  else
    echo "CI package only: ad-hoc signed, without notarization; do not publish."
  fi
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
if [ "$SIGNING_IDENTITY" = - ]; then
  archive="$out/$(scripts/version.sh artifact macos --arch "$arch" --format zip --unsigned)"
  dmg="$out/$(scripts/version.sh artifact macos --arch "$arch" --format dmg --unsigned)"
else
  archive="$out/$(scripts/version.sh artifact macos --arch "$arch" --format zip)"
  dmg="$out/$(scripts/version.sh artifact macos --arch "$arch" --format dmg)"
fi
# No extended attributes: ditto stores them as `._*` entries, which unzip and
# other tools unpack as real files inside the bundle, breaking its signature
# ("damaged and can't be opened", #407). The bundle goes in under its own name.
legacy="$out/zip-root/Delupad.app"
mkdir "$out/zip-root"
ditto --norsrc --noextattr --noqtn "$app" "$legacy"
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$legacy" "$archive"
rm -rf "$out/zip-root"
# The in-app updater's package, as it is handed out.
delu_build_paths_scan "$root" "$archive" || {
  rm -f "$archive"
  echo "release.sh: $archive carries build-machine paths; removed it" >&2
  exit 1
}
if unzip -l "$archive" | grep '/\._' >/dev/null; then echo "AppleDouble entries in $archive" >&2; exit 1; fi
(cd "$out" && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
# The download people install from: the same stapled .app beside an /Applications link to drag it onto,
# in a laid-out window (make-dmg.sh), about a fifth smaller than the zip.
# The zip above stays the in-app updater's package (latest/update-*.json); both hold the same bundle.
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
# The installer window must carry its layout (.DS_Store, background, icon positions), never a
# plain image: refuse to publish a disk image people would see undecorated.
platforms/macos/check-dmg.sh "$dmg" || { echo "$dmg: the installer window layout check failed; refusing to publish it" >&2; exit 1; }
# Mounted read-only, the copy inside must still pass the strict signature check.
mount=$(mktemp -d)
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg"
check=0
codesign --verify --deep --strict "$mount/Delupad.app" && [ -L "$mount/Applications" ] || check=1
# The disk image as people open it: the volume's own files, the layout metadata included.
paths_check=0
delu_build_paths_scan "$root" "$mount" || paths_check=1
hdiutil detach "$mount"; rmdir "$mount"
[ $check = 0 ] || { echo "$dmg: the app inside does not verify" >&2; exit 1; }
[ $paths_check = 0 ] || { rm -f "$dmg" "$archive" "$archive.sha256"; echo "$dmg: it carries build-machine paths; removed it and the updater package" >&2; exit 1; }
(cd "$out" && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256")
if [ "$with_android" = 1 ]; then
  # android-build.sh reads the key from the keychain, builds, and verifies the signature of what it wrote.
  VARIANT=release zsh scripts/android-build.sh
  VARIANT=release FORMAT=aab zsh scripts/android-build.sh
  apk_name=$(scripts/version.sh artifact apk --abi arm64 --variant release)
  aab_name=$(scripts/version.sh artifact aab --abi arm64)
  cp "target/android/$apk_name" "$out/$apk_name"
  cp "target/android/$aab_name" "$out/$aab_name"
  delu_build_paths_scan "$root" "$out/$apk_name" "$out/$aab_name" \
    || { rm -f "$out/$apk_name" "$out/$aab_name"; echo "release.sh: the Android release files carry build-machine paths; removed them" >&2; exit 1; }
  (cd "$out" && shasum -a 256 "$apk_name" "$aab_name" > "${apk_name%.apk}.sha256")
fi
printf 'Release artifacts: %s (download), %s (in-app update)\nDebug symbols (keep, do not publish): %s\n' "$dmg" "$archive" "$out/$(scripts/version.sh artifact macos --arch "$arch" --format dsym)"
