#!/usr/bin/env bash
# Packs the Linux tarball. DELU_DIST_DIR (default dist/linux) and DELU_PACKAGE_SUFFIX (e.g. -personal,
# scripts/linux-personal.sh) change where it goes and what it is called; DELU_APP_FEATURES adds
# delu-pad features (the CLI never takes them).
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Linux ]] || { echo 'Build this package on Linux.' >&2; exit 1; }
if command -v magick >/dev/null 2>&1; then resize=magick
elif command -v convert >/dev/null 2>&1; then resize=convert
else echo 'Install ImageMagick to generate the Linux icon.' >&2; exit 1
fi
features=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then features=(--features "$DELU_APP_FEATURES"); fi
cargo build --profile dist --locked -p delu-cli
cargo build --profile dist --locked -p delu-pad ${features[@]+"${features[@]}"}
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
name="delu-pad-$version${DELU_PACKAGE_SUFFIX:-}-linux-$(uname -m)"
out=${DELU_DIST_DIR:-dist/linux}
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/bin" "$stage/$name/share/applications" "$stage/$name/share/icons/hicolor/512x512/apps"
for px in 16 32 48 64 128 256; do mkdir -p "$stage/$name/share/icons/hicolor/${px}x${px}/apps"; done
install -m755 "${CARGO_TARGET_DIR:-target}/dist/delu-pad" "$stage/$name/bin/delu-pad"
install -m755 "${CARGO_TARGET_DIR:-target}/dist/delu" "$stage/$name/bin/delu"
install -m644 platforms/linux/app.delu.pad.desktop "$stage/$name/share/applications/"
for px in 16 32 48 64 128 256 512; do "$resize" apps/delu-pad/assets/branding/app-icon.png -resize ${px}x${px} "$stage/$name/share/icons/hicolor/${px}x${px}/apps/app.delu.pad.png"; done
install -m644 LICENSE "$stage/$name/"
ldd "$stage/$name/bin/delu-pad" > "$stage/$name/runtime-libraries.txt"
if grep -q 'not found' "$stage/$name/runtime-libraries.txt"; then cat "$stage/$name/runtime-libraries.txt" >&2; exit 1; fi
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
printf '%s\n' "$out/$name.tar.gz"
