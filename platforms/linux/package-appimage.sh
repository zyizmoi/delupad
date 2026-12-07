#!/usr/bin/env bash
# Build on Ubuntu 22.04 (glibc 2.35) for the default release baseline; DELU_GLIBC_MAX raises it
# for a personal build whose image has a newer glibc (scripts/linux-personal.sh). Graphics drivers
# remain system-provided.
# Builds x86_64 and aarch64: the linuxdeploy release is picked by the host architecture.
# DELU_DIST_DIR (default dist/linux) changes where it goes, DELU_PERSONAL=1 (scripts/linux-personal.sh)
# marks it personal, and DELU_APP_FEATURES adds delu-pad features (the CLI never takes them). Every
# name and metadata value comes from scripts/version.sh (the build stamp).
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Linux ]] || { echo 'Build on Linux.' >&2; exit 1; }
case $(uname -m) in
  x86_64)
    linuxdeploy_arch=x86_64
    # 1-alpha-20251107-1
    linuxdeploy_sha=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
    ;;
  aarch64)
    linuxdeploy_arch=aarch64
    # 1-alpha-20251107-1
    linuxdeploy_sha=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff
    ;;
  *) echo "No linuxdeploy recipe for $(uname -m)." >&2; exit 1 ;;
esac
arch_args=(--arch "$(uname -m)")
features=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then features=(--features "$DELU_APP_FEATURES"); fi
# One stamp for the names and the binaries, the host's (scripts/linux-personal.sh passes DELU_STAMP).
stamp=$(scripts/version.sh stamp); export DELU_STAMP="$stamp"
DELU_BUILD_ID=$(scripts/version.sh build-id); export DELU_BUILD_ID
personal=()
if [ "${DELU_PERSONAL:-0}" = 1 ]; then personal=(--personal); fi
out=${DELU_DIST_DIR:-$PWD/dist/linux}
output_name=$(scripts/version.sh artifact linux "${arch_args[@]+"${arch_args[@]}"}" --format appimage "${personal[@]+"${personal[@]}"}")
cargo build --profile dist --locked -p delu-cli
cargo build --profile dist --locked -p delu-pad ${features[@]+"${features[@]}"}
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
tool="$stage/linuxdeploy.AppImage"
curl --fail --location --retry 3 --proto '=https' --proto-redir '=https' \
  "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-$linuxdeploy_arch.AppImage" -o "$tool"
echo "$linuxdeploy_sha  $tool" | sha256sum -c -
chmod +x "$tool"
appdir="$stage/Delu Pad.AppDir"
mkdir -p "$appdir/usr/share/doc/delu-pad"
cp LICENSE THIRD_PARTY_NOTICES.md THIRD_PARTY.md "$appdir/usr/share/doc/delu-pad/"
mkdir -p "$appdir/usr/share/X11"
cp -a /usr/share/X11/locale "$appdir/usr/share/X11/"
# License notices for bundled shared libraries and their Compose data.
for package in libxkbcommon0 libxkbcommon-x11-0 libxau6 libxdmcp6 libxcb-xkb1 libbsd0 libmd0 libx11-data; do
  install -Dm644 "/usr/share/doc/$package/copyright" "$appdir/usr/share/doc/$package/copyright"
done
convert apps/delu-pad/assets/branding/app-icon.png -resize 512x512 "$stage/app.delu.pad.png"
export APPIMAGE_EXTRACT_AND_RUN=1
export OUTPUT="$out/$output_name"
# linuxdeploy writes VERSION into the AppImage's metadata (X-AppImage-Version in the desktop entry).
export VERSION="$stamp"
# The desktop entry carries the stamp too, so a tool that reads the entry alone still knows the build.
desktop="$stage/app.delu.pad.desktop"
awk -v v="$stamp" '/^Terminal=/ { print "X-AppImage-Version=" v } { print }' platforms/linux/app.delu.pad.desktop > "$desktop"
"$tool" --appdir "$appdir" --executable "${CARGO_TARGET_DIR:-target}/dist/delu-pad" --executable "${CARGO_TARGET_DIR:-target}/dist/delu" \
  --desktop-file "$desktop" \
  --icon-file "$stage/app.delu.pad.png" --custom-apprun platforms/linux/AppRun --output appimage
chmod +x "$OUTPUT"
# Inspect the packaged payload, not only the original executable.
(cd "$stage" && "$OUTPUT" --appimage-extract >/dev/null)
test -x "$stage/squashfs-root/AppRun"
# The packaged metadata names this build.
packed_desktop=$(ls "$stage/squashfs-root"/*.desktop | head -1)
grep -qx "X-AppImage-Version=$stamp" "$packed_desktop" \
  || { echo "the AppImage metadata lost X-AppImage-Version=$stamp" >&2; exit 1; }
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
