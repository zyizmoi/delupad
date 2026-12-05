#!/usr/bin/env bash
# Runs inside the linux/amd64 build image of scripts/linux-personal.sh; never on the host.
#
#   linux-personal-container.sh check   cargo check for x86_64-unknown-linux-gnu (the preflight)
#   linux-personal-container.sh build   dist build + platforms/linux tarball and AppImage
#
# The personal key arrives on stdin and is written to a tmpfs file, then build.rs reads that file
# (DELU_PERSONAL_KEY_FILE). It is never an argument or an environment value, so it stays out of
# process listings and the container's metadata; the file and the container's writable layer are
# gone when this exits. The cargo target volume and the produced artifacts do carry the compiled
# key by design; `scripts/linux-personal.sh --clean` drops the volume and docs/development/
# personal-builds.md says what to do with the artifacts.
set -euo pipefail
set +x

mode=${1:-build}
case $mode in
  check | build) ;;
  *) echo "usage: $0 check|build" >&2; exit 2 ;;
esac
[ "$(uname -s)" = Linux ] || { echo "run this inside the Linux container" >&2; exit 2; }
[ "$(uname -m)" = x86_64 ] || { echo "the image is linux/amd64, found $(uname -m)" >&2; exit 2; }

# The pinned Debian bookworm image is glibc 2.36; the personal AppImage targets the owner's CachyOS,
# which is newer. The release packaging keeps the 2.35 default.
export DELU_GLIBC_MAX=${DELU_GLIBC_MAX:-2.36}

keyfile=/dev/shm/delu-personal-key
cleanup() { rm -f "$keyfile"; }
trap cleanup EXIT
(umask 077; cat > "$keyfile")
[ -s "$keyfile" ] || { echo "no personal key on stdin" >&2; exit 1; }
export DELU_PERSONAL_KEY_FILE="$keyfile"
export DELU_PERSONAL_PROVIDER=${DELU_PERSONAL_PROVIDER:-opencode-go}

cd /work
features=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then features=(--features "$DELU_APP_FEATURES"); fi

if [ "$mode" = check ]; then
  echo "linux-personal: cargo check --locked --target x86_64-unknown-linux-gnu -p delu-pad --bin delu-pad --features ${DELU_APP_FEATURES:-}"
  cargo check --locked --target x86_64-unknown-linux-gnu -p delu-pad --bin delu-pad \
    ${features[@]+"${features[@]}"}
  exit 0
fi

version=$(scripts/version.sh core)
out=${DELU_DIST_DIR:-dist/linux}
platforms/linux/package-linux.sh
platforms/linux/package-appimage.sh
suffix=${DELU_PACKAGE_SUFFIX:-}
tarball="delu-pad-$version$suffix-linux-x86_64.tar.gz"
appimage="delu-pad-$version$suffix-x86_64.AppImage"
[ -f "$out/$tarball" ] || { echo "missing $out/$tarball" >&2; exit 1; }
[ -f "$out/$appimage" ] || { echo "missing $out/$appimage" >&2; exit 1; }
(cd "$out" && sha256sum "$tarball" "$appimage" > SHA256SUMS)
printf 'linux-personal: %s\n' "$out/$tarball" "$out/$appimage" "$out/SHA256SUMS"
