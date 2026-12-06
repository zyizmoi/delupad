#!/usr/bin/env bash
# Packs the Linux tarball. DELU_DIST_DIR (default dist/linux) changes where it goes, DELU_PERSONAL=1
# (scripts/linux-personal.sh) marks it personal, and DELU_APP_FEATURES adds delu-pad features (the CLI
# never takes them). Every name and metadata value comes from scripts/version.sh (the build stamp).
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Linux ]] || { echo 'Build this package on Linux.' >&2; exit 1; }
if command -v magick >/dev/null 2>&1; then resize=magick
elif command -v convert >/dev/null 2>&1; then resize=convert
else echo 'Install ImageMagick to generate the Linux icon.' >&2; exit 1
fi
features=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then features=(--features "$DELU_APP_FEATURES"); fi
# The stamp for the names below, and the commit About shows. scripts/version.sh reads DELU_STAMP,
# DELU_BUILD_ID and DELU_BUILD_NUMBER back when the caller (scripts/linux-personal.sh) passes them.
DELU_BUILD_ID=$(scripts/version.sh build-id); export DELU_BUILD_ID
stamp=$(scripts/version.sh stamp)
personal=()
if [ "${DELU_PERSONAL:-0}" = 1 ]; then personal=(--personal); fi
name=$(scripts/version.sh artifact linux --arch "$(uname -m)" --format tar "${personal[@]+"${personal[@]}"}")
name=${name%.tar.gz}
out=${DELU_DIST_DIR:-dist/linux}
cargo build --profile dist --locked -p delu-cli
cargo build --profile dist --locked -p delu-pad ${features[@]+"${features[@]}"}
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/bin" "$stage/$name/share/applications" "$stage/$name/share/icons/hicolor/512x512/apps"
for px in 16 32 48 64 128 256; do mkdir -p "$stage/$name/share/icons/hicolor/${px}x${px}/apps"; done
install -m755 "${CARGO_TARGET_DIR:-target}/dist/delu-pad" "$stage/$name/bin/delu-pad"
install -m755 "${CARGO_TARGET_DIR:-target}/dist/delu" "$stage/$name/bin/delu"
# The desktop entry with the build stamp in it (X-Delu-Version: a private key, ignored by desktops),
# so the installed entry says which build it came from (docs/development/versioning.md).
desktop="$stage/$name/share/applications/app.delu.pad.desktop"
awk -v v="$stamp" '/^Terminal=/ { print "X-Delu-Version=" v } { print }' platforms/linux/app.delu.pad.desktop > "$desktop"
chmod 644 "$desktop"
grep -qx "X-Delu-Version=$stamp" "$desktop" || { echo "the desktop entry lost X-Delu-Version=$stamp" >&2; exit 1; }
for px in 16 32 48 64 128 256 512; do "$resize" apps/delu-pad/assets/branding/app-icon.png -resize ${px}x${px} "$stage/$name/share/icons/hicolor/${px}x${px}/apps/app.delu.pad.png"; done
install -m644 LICENSE "$stage/$name/"
ldd "$stage/$name/bin/delu-pad" > "$stage/$name/runtime-libraries.txt"
if grep -q 'not found' "$stage/$name/runtime-libraries.txt"; then cat "$stage/$name/runtime-libraries.txt" >&2; exit 1; fi
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
printf '%s\n' "$out/$name.tar.gz"
