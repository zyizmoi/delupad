#!/bin/zsh
# The dev bundle: a minimal target/dev/"Delu Pad Dev.app" around the debug binary, so macOS shows
# "Delu Pad Dev" (menu bar, Dock, Cmd-Tab) instead of the executable's file name. Prints the path of
# the executable inside it; callers launch that path directly (not with open), so pid tracking and
# logs work as for a bare binary.
#   scripts/dev-bundle.sh [path of the debug binary]    default target/debug/delu-pad
# The binary is cloned in on every call (an APFS clone costs no space or time), after the old copy
# is removed: a running copy is never overwritten, so call this only after stopping the app.
set -e
root=${0:A:h:h}
app=$root/apps/delu-pad
src=${1:-$root/target/debug/delu-pad}
bundle=$root/target/dev/"Delu Pad Dev.app"
contents=$bundle/Contents
exe=$contents/MacOS/delu-pad
[ -f "$src" ] || { echo "dev-bundle: no binary at $src (build it first)" >&2; exit 1; }
mkdir -p "$contents/MacOS" "$contents/Resources"

# AppIcon.icns from the dev icon, rebuilt only when the png is newer.
png=$app/assets/branding/app-icon-dev.png
icns=$contents/Resources/AppIcon.icns
if [ ! -f "$icns" ] || [ "$png" -nt "$icns" ]; then
  iconset=$root/target/dev/AppIcon.iconset
  rm -rf "$iconset"; mkdir -p "$iconset"
  for size in 16 32 128 256 512; do
    sips -z $size $size "$png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$icns"
fi

plist=$(cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Delu Pad Dev</string>
  <key>CFBundleDisplayName</key><string>Delu Pad Dev</string>
  <key>CFBundleIdentifier</key><string>app.delu.pad.dev</string>
  <key>CFBundleExecutable</key><string>delu-pad</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.0.0</string>
  <key>CFBundleVersion</key><string>0</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
)
[ "$(cat "$contents/Info.plist" 2>/dev/null)" = "$plist" ] || printf '%s\n' "$plist" > "$contents/Info.plist"

rm -f "$exe"
cp -c "$src" "$exe" 2>/dev/null || cp "$src" "$exe"
echo "$exe"
