#!/bin/zsh
# Release build of the native macOS app, bundled as target/delu-mac/Delupad.app and ad-hoc signed.
#   scripts/mac-app.sh             build and bundle (does not launch it)
#   OPEN=1 scripts/mac-app.sh      also quit the running copy of this bundle and open the new one; needs
#                                  DELU_HOME on a scratch library (target/, the checkout, $TMPDIR), which it
#                                  launches with, or DELU_OWNER_REAL_LIBRARY=1 (the owner: open on the default
#                                  library). scripts/lib/dev-library.sh holds the check.
# The bundle matches the one scripts/release.sh writes, minus the delu CLI, the document types,
# notarization and the DMG. OPEN quits only this bundle's executable; other copies of Delupad stay up.
# The whole build+bundle is one queued heavy task (docs/development/build-queue.md), like the web
# and release builds; DELU_NO_QUEUE=1 runs it directly here.
set -e
root=${0:A:h:h}
# One queued heavy task for the whole build; inside it DELU_QUEUED=1 runs cargo direct through
# the shim cargo-cache.sh puts first, so nothing queues twice.
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  if [ -z "${DELU_QUEUE_LABEL:-}" ]; then
    export DELU_QUEUE_LABEL="mac-app $("$root/scripts/version.sh" print)"
  fi
  exec "$root/scripts/queue.sh" "$root/scripts/mac-app.sh" "$@"
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
# Build-machine paths are remapped for the build and the finished bundle is scanned (scripts/lib/build-paths.sh).
. "$root/scripts/lib/build-paths.sh"
delu_remap_paths "$root"
app=$root/apps/delu-pad
out=$root/target/delu-mac
bundle=$out/"Delupad.app"
contents=$bundle/Contents
exe=$contents/MacOS/delu-pad
# The version comes from scripts/version.sh (root Cargo.toml is the source); the build stamp adds the
# UTC build time, the commit and -dirty. Apple wants up to three integers in CFBundleShortVersionString,
# so a pre-release suffix lives only in DeluVersion. CFBundleVersion is the build number (strictly
# increasing). A nightly (DELU_PRERELEASE=nightly.YYYYMMDD, DELU_STAMP=...; see scripts/version.sh
# nightly-env) is its own app: another bundle id and name, so it installs and keeps its data beside
# stable.
core=$("$root/scripts/version.sh" core)
stamp=$("$root/scripts/version.sh" stamp)
# The same stamp in About and the plist: one build, one time. DeluVersion below carries it.
export DELU_STAMP="$stamp"
build=$("$root/scripts/version.sh" build-number)
bundle_id=app.delu.pad
display="Delupad"
if [ -n "${DELU_PRERELEASE:-}" ]; then
  build=${DELU_BUILD_NUMBER:?DELU_BUILD_NUMBER is missing (eval scripts/version.sh nightly-env)}
  bundle_id=app.delu.pad.nightly
  display="Delupad Nightly"
fi
# About shows the same stamp: it is in DELU_STAMP for the app and in DeluVersion for the bundle.
DELU_BUILD_ID=$("$root/scripts/version.sh" build-id); export DELU_BUILD_ID

(cd "$root" && cargo build --release -p delu-pad --bin delu-pad)

# AppIcon.icns from the 1024 px source: the sizes iconutil expects, 1x and 2x.
iconset=$out/AppIcon.iconset
rm -rf "$iconset"
mkdir -p "$iconset"
src=$app/assets/branding/app-icon.png
for size in 16 32 128 256 512; do
  sips -z $size $size "$src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done

rm -rf "$bundle"
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "$root/target/release/delu-pad" "$exe"
iconutil -c icns "$iconset" -o "$contents/Resources/AppIcon.icns"
cp "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$root/THIRD_PARTY.md" "$contents/Resources/"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$display</string>
  <key>CFBundleDisplayName</key><string>$display</string>
  <key>CFBundleIdentifier</key><string>$bundle_id</string>
  <key>CFBundleExecutable</key><string>delu-pad</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$core</string>
  <key>CFBundleVersion</key><string>$build</string>
  <key>DeluVersion</key><string>$stamp</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$contents/Info.plist"

xattr -cr "$bundle"
codesign --force --sign - "$bundle"
codesign --verify --deep --strict --verbose=2 "$bundle"
# The bundle as it stands: a home folder in it stops the run, and the bundle is removed so it is not opened by mistake.
delu_build_paths_scan "$root" "$bundle" || {
  rm -rf "$bundle"
  echo "mac-app.sh: the bundle carried build-machine paths; removed $bundle" >&2
  exit 1
}
echo "built $bundle ($stamp)"

if [ "${OPEN:-0}" = 1 ]; then
  . "$root/scripts/lib/dev-library.sh"
  dev_library_scratch_or_owner "$root" "${DELU_HOME:-}" mac-app.sh
  # Sends SIGTERM to processes whose command line starts with this bundle's executable, then waits.
  # Only processes whose command line starts with this bundle's executable: SIGTERM, then wait for them to end.
  bundle_pids() {
    ps -axo pid=,command= | while read -r pid cmd; do
      case "$cmd" in "$exe"*) echo "$pid" ;; esac
    done
  }
  bundle_pids | while read -r pid; do kill -TERM "$pid" 2>/dev/null || true; done
  i=0
  while [ -n "$(bundle_pids)" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
  if [ -n "$(bundle_pids)" ]; then echo "$exe is still running; not opening" >&2; exit 1; fi
  if [ -n "${DELU_HOME:-}" ] && [ "${DELU_OWNER_REAL_LIBRARY:-0}" != 1 ]; then
    # A scratch library: start the bundle's executable on it directly (open would drop DELU_HOME).
    env DELU_HOME="$DELU_HOME" DELU_IN_MEMORY_SECRETS=1 "$exe" >"$out/delu-pad.log" 2>&1 &
    echo "running pid $! on $DELU_HOME (output in $out/delu-pad.log)"
  else
    open "$bundle"
  fi
fi
