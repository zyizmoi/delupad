#!/usr/bin/env bash
# Runs inside the Linux release build image of scripts/linux-build.sh; never on the host.
#
#   linux-release-container.sh check   cargo check for the image's architecture (the preflight)
#   linux-release-container.sh build   dist build, then the tarball and the AppImage
#   linux-release-container.sh smoke   run the built tarball headless (Xvfb and Mesa's lavapipe)
#
# The architecture is the image's own: scripts/linux-build.sh builds linux/arm64 for aarch64 and
# linux/amd64 for x86_64. Nothing personal or dev-only is enabled here: the release graph is the
# default feature set (cargo xtask guard no-dev-keys checks the artefacts).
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
echo "linux-build: $(uname -m), $(rustc --version), $(ldd --version | head -1)"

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
tarball=$(scripts/version.sh artifact linux "${arch_args[@]+"${arch_args[@]}"}" --format tar)
appimage=$(scripts/version.sh artifact linux "${arch_args[@]+"${arch_args[@]}"}" --format appimage)

if [ "$mode" = build ]; then
  started=$(date +%s)
  platforms/linux/package-linux.sh
  packed=$(date +%s)
  platforms/linux/package-appimage.sh
  finished=$(date +%s)
  [ -f "$out/$tarball" ] || { echo "missing $out/$tarball" >&2; exit 1; }
  [ -f "$out/$appimage" ] || { echo "missing $out/$appimage" >&2; exit 1; }
  (cd "$out" && sha256sum "$tarball" "$appimage" > SHA256SUMS)
  echo "linux-build: build and tarball $((packed - started))s, AppImage $((finished - packed))s"
  printf 'linux-build: %s\n' "$out/$tarball" "$out/$appimage" "$out/SHA256SUMS"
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
export DELU_HOME="$work/home"
mkdir -p "$DELU_HOME"
log="$work/delu-pad.log"
status=0
timeout 20 xvfb-run -a "$bin_dir/delu-pad" >"$log" 2>&1 || status=$?
# timeout(1) ends a healthy app with 124; SIGTERM gives 143.
if [ "$status" -ne 0 ] && [ "$status" -ne 124 ] && [ "$status" -ne 143 ]; then
  echo "linux-build: delu-pad exited $status in the smoke run" >&2
  tail -n 40 "$log" >&2
  exit 1
fi
if grep -qi 'panicked at' "$log"; then
  echo "linux-build: delu-pad panicked in the smoke run" >&2
  tail -n 40 "$log" >&2
  exit 1
fi
echo "linux-build: smoke ok (delu version and 20 s of delu-pad under Xvfb on $(uname -m))"
