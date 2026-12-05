#!/usr/bin/env bash
# Build on Ubuntu 22.04 (glibc 2.35) for the default release baseline; DELU_GLIBC_MAX raises it
# for a personal build whose image has a newer glibc (scripts/linux-personal.sh). Graphics drivers
# remain system-provided.
# DELU_DIST_DIR (default dist/linux) and DELU_PACKAGE_SUFFIX (e.g. -personal, scripts/linux-personal.sh)
# change where it goes and what it is called; DELU_APP_FEATURES adds delu-pad features (the CLI
# never takes them).
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] || { echo 'Build on Linux x86_64.' >&2; exit 1; }
features=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then features=(--features "$DELU_APP_FEATURES"); fi
cargo build --profile dist --locked -p delu-cli
cargo build --profile dist --locked -p delu-pad ${features[@]+"${features[@]}"}
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
out=${DELU_DIST_DIR:-$PWD/dist/linux}
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
tool="$stage/linuxdeploy.AppImage"
curl --fail --location --retry 3 --proto '=https' --proto-redir '=https' \
  https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage -o "$tool"
echo "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d  $tool" | sha256sum -c -
chmod +x "$tool"
appdir="$stage/Delu Pad.AppDir"
mkdir -p "$appdir/usr/share/doc/delu-pad"
cp LICENSE THIRD_PARTY.md "$appdir/usr/share/doc/delu-pad/"
mkdir -p "$appdir/usr/share/X11"
cp -a /usr/share/X11/locale "$appdir/usr/share/X11/"
# License notices for bundled shared libraries and their Compose data.
for package in libxkbcommon0 libxkbcommon-x11-0 libxau6 libxdmcp6 libxcb-xkb1 libbsd0 libmd0 libx11-data; do
  install -Dm644 "/usr/share/doc/$package/copyright" "$appdir/usr/share/doc/$package/copyright"
done
convert apps/delu-pad/assets/branding/app-icon.png -resize 512x512 "$stage/app.delu.pad.png"
export APPIMAGE_EXTRACT_AND_RUN=1
export OUTPUT="$out/delu-pad-$version${DELU_PACKAGE_SUFFIX:-}-x86_64.AppImage"
export VERSION="$version"
"$tool" --appdir "$appdir" --executable "${CARGO_TARGET_DIR:-target}/dist/delu-pad" --executable "${CARGO_TARGET_DIR:-target}/dist/delu" \
  --desktop-file platforms/linux/app.delu.pad.desktop \
  --icon-file "$stage/app.delu.pad.png" --custom-apprun platforms/linux/AppRun --output appimage
chmod +x "$OUTPUT"
# Inspect the packaged payload, not only the original executable.
(cd "$stage" && "$OUTPUT" --appimage-extract >/dev/null)
test -x "$stage/squashfs-root/AppRun"
# The CLI inside, reached through a link named delu and through --cli.
test -x "$stage/squashfs-root/usr/bin/delu"
ln -s "$OUTPUT" "$stage/delu"
DELU_NO_TELEMETRY=1 "$stage/delu" version | grep -q '^delu '
DELU_NO_TELEMETRY=1 "$OUTPUT" --cli version | grep -q '^delu '
payload="$stage/squashfs-root/usr/bin/delu-pad"
LD_LIBRARY_PATH="$stage/squashfs-root/usr/lib" ldd "$payload" > "$OUTPUT.libraries.txt"
if grep -q 'not found' "$OUTPUT.libraries.txt"; then cat "$OUTPUT.libraries.txt" >&2; exit 1; fi
objdump -T "$payload" | sed -n 's/.*(GLIBC_\([0-9.]*\)).*/\1/p' | sort -Vu > "$OUTPUT.glibc.txt"
max_glibc=$(tail -1 "$OUTPUT.glibc.txt")
baseline=${DELU_GLIBC_MAX:-2.35}
[[ $(printf '%s\n' "$baseline" "$max_glibc" | sort -V | tail -1) == "$baseline" ]] \
  || { echo "Requires glibc $max_glibc, above the $baseline baseline (DELU_GLIBC_MAX)" >&2; exit 1; }
(cd "$out" && sha256sum "$(basename "$OUTPUT")" > "$(basename "$OUTPUT").sha256")
printf 'AppImage: %s (glibc %s)\n' "$OUTPUT" "$max_glibc"
