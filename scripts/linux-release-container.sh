#!/usr/bin/env bash
# Runs inside the Linux release build image of scripts/linux-build.sh; never on the host.
#
#   linux-release-container.sh check   cargo check for the image's architecture (the preflight)
#   linux-release-container.sh build   dist build, then the tarball and the AppImage
#   linux-release-container.sh smoke   run the built tarball headless (Xvfb and Mesa's lavapipe)
#
# The architecture is the image's own: scripts/linux-build.sh builds linux/arm64 for aarch64 and
# linux/amd64 for x86_64. Nothing personal or dev-only is enabled here: the release graph is the
# default feature set, or `beta` for a numbered beta (scripts/linux-build.sh runs cargo xtask guard no-dev-keys --no-build on the
# tarball's binaries on the host after this build). DELU_BUILD_PROFILE
# (dist or linux-test) and DELU_PROFILE_NAME (dist or test) come from the host; a test build is
# named -test and never overwrites the release checksum list.
# The host run (scripts/linux-build.sh) is the one queued heavy task for this build; nothing
# queues from inside the container (there is no pueued here).
# The host also scans the tarball for build-machine paths; the AppImage is scanned here, unpacked (platforms/linux/package-appimage.sh).
set -euo pipefail
set +x

mode=${1:-check}
case $mode in
  check | build | smoke) ;;
  *) echo "usage: $0 check|build|smoke" >&2; exit 2 ;;
esac
[[ $(uname -s) == Linux ]] || { echo "run this inside the Linux container" >&2; exit 2; }

# The release baseline. platforms/linux/package-appimage.sh refuses a binary that needs more than
# this; Ubuntu 22.04 (the image) is glibc 2.35, so the default is the baseline itself.
export DELU_GLIBC_MAX=${DELU_GLIBC_MAX:-2.35}

cd /work

arch_args=()
case $(uname -m) in
  aarch64) arch_args=(--arch aarch64) ;;
  x86_64) arch_args=(--arch x86_64) ;;
  *) echo "unsupported build architecture: $(uname -m)" >&2; exit 2 ;;
esac
out=${DELU_DIST_DIR:-/out}
profile=${DELU_BUILD_PROFILE:-dist}
profile_name=${DELU_PROFILE_NAME:-dist}
case $profile in
  dist | linux-test) ;;
  *) echo "unsupported build profile: $profile" >&2; exit 2 ;;
esac
echo "linux-build: $(uname -m), profile $profile_name, $(rustc --version), $(ldd --version | head -1)"

if [ "$mode" = check ]; then
  started=$(date +%s)
  echo "linux-build: cargo check --locked -p delu-pad --bin delu-pad ($(uname -m))"
  cargo check --locked -p delu-pad --bin delu-pad
  echo "linux-build: check ok in $(( $(date +%s) - started ))s"
  exit 0
fi

# The host names the build (DELU_STAMP, DELU_BUILD_ID, DELU_BUILD_NUMBER): this container builds a
# bind-mounted checkout it does not own, so scripts/version.sh must not read the tree's git state.
: "${DELU_STAMP:?DELU_STAMP is missing: run this through scripts/linux-build.sh}"
tarball=$(scripts/version.sh artifact linux "${arch_args[@]+"${arch_args[@]}"}" --format tar --profile "$profile_name")
appimage=$(scripts/version.sh artifact linux "${arch_args[@]+"${arch_args[@]}"}" --format appimage --profile "$profile_name")

if [ "$mode" = build ]; then
  started=$(date +%s)
  # Build-machine paths: /work, the cargo home, the toolchain and the target volume are remapped to the same neutral
  # names as on the Mac (scripts/lib/build-paths.sh), for rustc and for the C dependencies.
  # shellcheck source=lib/build-paths.sh
  . /work/scripts/lib/build-paths.sh
  delu_remap_paths /work
  platforms/linux/package-linux.sh
  packed=$(date +%s)
  platforms/linux/package-appimage.sh
  finished=$(date +%s)
  [ -f "$out/$tarball" ] || { echo "missing $out/$tarball" >&2; exit 1; }
  [ -f "$out/$appimage" ] || { echo "missing $out/$appimage" >&2; exit 1; }
  manifest="delu-build-packages-$(uname -m)-$profile_name.txt"
  cp /etc/delu-build-packages.txt "$out/$manifest"
  checksums=SHA256SUMS
  [ "$profile_name" = dist ] || checksums=SHA256SUMS-$profile_name
  (cd "$out" && sha256sum "$tarball" "$appimage" "$manifest" > "$checksums")
  echo "linux-build: build and tarball $((packed - started))s, AppImage $((finished - packed))s"
  printf 'linux-build: %s\n' "$out/$tarball" "$out/$appimage" "$out/$manifest" "$out/$checksums"
  exit 0
fi

# smoke: the packaged tarball, not the build tree. The CLI answers without a display; the app gets a
# virtual X server with Mesa's software Vulkan, runs for a bounded time and must not panic or die
# before the timeout takes it down. DELU_HOME is a throwaway directory under the temp dir.
[ -f "$out/$tarball" ] || { echo "missing $out/$tarball: run build first" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tar -xzf "$out/$tarball" -C "$work"
bin_dir=$(echo "$work"/delu-pad-*/bin)
[ -x "$bin_dir/delu" ] || { echo "no delu in $bin_dir" >&2; exit 1; }
"$bin_dir/delu" version
[ -x "$bin_dir/delu-pad" ] || { echo "no delu-pad in $bin_dir" >&2; exit 1; }
case $(uname -m) in
  aarch64) machine='AArch64' ;;
  x86_64) machine='X86-64' ;;
  *) echo "unsupported arch $(uname -m)" >&2; exit 2 ;;
esac
readelf -h "$bin_dir/delu-pad" | grep -q "$machine" \
  || { echo "delu-pad is not a $(uname -m) binary" >&2; exit 1; }
bash /work/platforms/linux/smoke-window.sh "$bin_dir/delu-pad" "tarball $(uname -m)"
echo "linux-build: smoke ok (delu version, mapped window, no panic on $(uname -m))"
