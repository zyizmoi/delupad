#!/usr/bin/env bash
# Proves the Flatpak keeps notes between runs, in the sandbox's own view of the files.
#
#   scripts/linux-flatpak-notes-proof.sh --delu <aarch64 delu> --app <aarch64 delu-pad>
#
# Both are Linux builds of this tree (a debug `cargo build -p delu-cli` / `-p delu-pad` in the
# Linux release image is enough). In a privileged container of the packaging image (Docker as
# scripts/linux-flatpak.sh uses it; arm64 only, where bubblewrap runs without emulation) a small
# app.delu.pad is built with the two binaries and the finish-args of the committed manifest. Per
# desktop: a note is written in the default place, the app is started and quit under Xvfb, also
# after a reinstall, and the note files must be the same, byte for byte, with none added.
# It needs the runtime in the delu-pad-flatpak-cache volume (any scripts/linux-flatpak.sh run)
# and network for Xvfb from apt.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
die() { echo "linux-flatpak-notes-proof: $*" >&2; exit 1; }

delu='' app=''
while (( $# )); do
  case $1 in
    --delu) delu=${2:-}; shift 2 ;;
    --app) app=${2:-}; shift 2 ;;
    *) die "unknown argument: $1" ;;
  esac
done
[ -f "$delu" ] || die "--delu <aarch64 Linux delu binary> is required"
[ -f "$app" ] || die "--app <aarch64 Linux delu-pad binary> is required"

manifest=$root/platforms/linux/flatpak/app.delu.pad.yml
finish_args=$(awk '/^finish-args:/ { f = 1; next } f && /^  - / { sub(/^  - /, ""); printf "%s ", $0; next } f { exit }' "$manifest")
channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
df_hash=$(shasum -a 256 "$root/platforms/linux/Dockerfile.flatpak" | awk '{print $1}' | cut -c1-12)
image="delu-pad-flatpak:$channel-aarch64-$df_hash"
docker image inspect "$image" >/dev/null 2>&1 \
  || docker build --platform linux/arm64 -f "$root/platforms/linux/Dockerfile.flatpak" -t "$image" "$root/platforms/linux"

mkdir -p "$root/target"
work=$(mktemp -d "$root/target/flatpak-notes-proof.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp "$delu" "$work/delu"
cp "$app" "$work/delu-pad"
cp "$here/linux-flatpak-notes-guest.sh" "$work/"

docker run --rm --platform linux/arm64 --privileged \
  -v "$work:/proof:ro" -v delu-pad-flatpak-cache:/var/lib/flatpak \
  -e DELU_FINISH_ARGS="$finish_args" \
  "$image" bash /proof/linux-flatpak-notes-guest.sh
