#!/bin/zsh
# Replace the running hand-test build (dist-preview) with target/release. It
# runs as dist-preview/Delupad Preview.app (so it is never mistaken for the installed app) on the
# saved preview library, or the default one (the old default name in Documents if it is there, else
# the previous default when it is a library, else ~/Documents/Delupad/notes, as the app picks; a stranger's
# folder at that path takes the next free name). The app initializes the
# bundled welcome notes on first launch, just like an installed build.
# When that library is the one an installed build opens (the default place, or where
# library.json says), the preview runs as installed: no DELU_HOME, so it finds the
# library the same way and renaming it is remembered for the installed app too. Any other
# library (a temporary or test one, or DELU_HOME given) is pinned with DELU_HOME.
# An owner's hand-test tool: a library outside target/, the checkout and $TMPDIR (the default
# ones above are real libraries) needs DELU_OWNER_REAL_LIBRARY=1 (scripts/lib/dev-library.sh;
# AGENTS.md: agents never run the app against a real library).
# Only this checkout's own binaries are stopped:
# pkill matches this checkout's absolute path. Log: /tmp/delu-pad-preview.log
set -e
cd "$(dirname "$0")/../.."
old_default="$HOME/Documents/Delu"" Pad"  # the pre-rename default folder, as it is on disk
prev_default="$HOME/Documents/Delu Notes"
default_library="$HOME/Documents/Delupad/notes"
if [ -d "$old_default" ]; then
  default_library="$old_default"
elif [ -f "$prev_default/.delu/library/format.json" ]; then
  default_library="$prev_default"
else
  n=2
  while [ -e "$default_library" ] && [ ! -f "$default_library/.delu/library/format.json" ]; do
    default_library="$HOME/Documents/Delupad/notes $n"; n=$((n + 1))
  done
fi
preview_library="${DELU_HOME:-$(cat dist-preview/library-path 2>/dev/null || printf '%s' "$default_library")}"
# An empty path would put the library in the current directory.
[ -n "$preview_library" ] || { echo "preview.sh: no preview library" >&2; exit 1; }
source scripts/lib/dev-library.sh
dev_library_scratch_or_owner "$PWD" "$preview_library" preview.sh
located=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("path",""))' "$HOME/Library/Application Support/delu-pad/library.json" 2>/dev/null || true)
installed="${located:-$default_library}"
as_installed=
# the old default still named after a rename: library.json says where it went
if [ -z "${DELU_HOME:-}" ] && { [ "$preview_library" = "$installed" ] || { [ -n "$located" ] && [ "$preview_library" = "$old_default" ]; }; }; then as_installed=1; fi
if [ -n "$as_installed" ]; then unset DELU_HOME; echo "preview.sh: the installed app's library ($installed), found as installed"; else export DELU_HOME="$preview_library"; fi
app="$PWD/dist-preview/Delupad Preview.app"
bin="$app/Contents/MacOS/delu-pad"
pkill -f "^$bin" || true
# The bundle's earlier name, from before it said Preview.
old="$PWD/dist-preview/Delu"" Pad.app"
pkill -f "^$old/Contents/MacOS/delu-pad" || true
sleep 1
rm -rf "$old"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp apps/delu-pad/assets/branding/app-icon-dev.png "$app/Contents/Resources/app-icon.png"
icon_tmp=$(mktemp -d)
iconset="$icon_tmp/app-icon.iconset"
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
  sips -z $s $s apps/delu-pad/assets/branding/app-icon-dev.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) apps/delu-pad/assets/branding/app-icon-dev.png --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/app-icon.icns"
rm -rf "$icon_tmp"
cp target/release/delu-pad "$bin.bin"
# Finder launches must use the same library as this script.
if [ -n "$as_installed" ]; then printf '#!/bin/zsh\nunset DELU_HOME\nexec "${0:A:h}/delu-pad.bin" "$@"\n' > "$bin"
else printf '#!/bin/zsh\nexport DELU_HOME=%q\nexec "${0:A:h}/delu-pad.bin" "$@"\n' "$preview_library" > "$bin"; fi
chmod +x "$bin"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Delupad Preview</string>
  <key>CFBundleDisplayName</key><string>Delupad Preview</string>
  <key>CFBundleIdentifier</key><string>local.delupad.preview</string>
  <key>CFBundleExecutable</key><string>delu-pad</string>
  <key>CFBundleIconFile</key><string>app-icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSDocumentsFolderUsageDescription</key><string>Delupad 把文档库放在「文稿」里的 Delu Notes 文件夹。</string>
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
</dict></plist>
PLIST
# No CFBundleURLTypes: delu:// links (`delu open`) go to the installed Delupad only, never to
# this preview. To try them against a build, see the retired design notes (测试 URL scheme).
codesign --force --sign - "$app" >/dev/null 2>&1 || true
# The Dock and Finder cache a bundle's icon by path: tell them it changed.
touch "$app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" 2>/dev/null || true
(nohup "$bin" >/tmp/delu-pad-preview.log 2>&1 &)
sleep 2; pgrep -fl "^$bin"
