#!/usr/bin/env bash
# Linux release build: the dist-profile app and `delu`, packed as a tarball and an AppImage, in a
# container on this Mac. Ubuntu 22.04 in the image gives the release glibc baseline (2.35); the pinned
# Rust 1.100.1 toolchain is copied out of the official image (platforms/linux/Dockerfile.release).
#
#   scripts/linux-build.sh                     x86_64 tarball and AppImage (the release download)
#   scripts/linux-build.sh --arch aarch64      the same for arm64 Linux (native on this Mac)
# A numbered beta (X.Y.Z-beta.N) is built with the app's `beta` feature (sync greyed out) unless
# DELU_APP_FEATURES says otherwise (scripts/lib/channel.sh).
#   scripts/linux-build.sh --profile test      fast no-LTO build; artefacts carry -test, never release
#   scripts/linux-build.sh --preflight         image, free space and a cargo check; no artefacts
#   scripts/linux-build.sh --distro-matrix      after packaging, run the pinned cross-distro smoke matrix
#   scripts/linux-build.sh --smoke             build, then run the app headless under Xvfb and lavapipe
#   scripts/linux-build.sh --clean             remove the build state (targets, images, logs); keep artefacts
#   scripts/linux-build.sh --rebuild-image     after a Dockerfile or toolchain change
#   scripts/linux-build.sh --host-target       keep the target dir on this Mac (default when the Docker
#                                              disk has under 15 GB free)
#
# The build
# runs at CARGO_BUILD_JOBS=3 inside the image. The registry cache lives in the named volume
# delu-pad-linux-release-cargo and is shared by both architectures (the .crate files are the same);
# the target dir lives in delu-pad-linux-release-<arch>-target while the Docker VM disk has 15 GB
# free, and otherwise in the git-ignored target/linux-release/<arch>/target bind-mounted into the
# container. The run prints which one it uses and the measured free space, and stops before the build
# when neither place has room.
#
# x86_64 on an Apple silicon Mac runs under Rosetta, about 2.7x slower than native on the rustc probe; aarch64 runs natively. No release artefact is signed or published here:
# the .deb/.rpm/Flatpak/AppImage distribution story is in the plan.
#
#   docker volume rm delu-pad-linux-release-cargo     (after --clean, to drop the shared registry cache)
set -euo pipefail
set +x

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
# shellcheck source=local-env.sh
. "$here/local-env.sh"
delu_run_queued "$here/linux-build.sh" "$@"
export PATH="$HOME/.cargo/bin:$PATH"
# shellcheck source=lib/channel.sh
. "$root/scripts/lib/channel.sh"
# shellcheck source=lib/no-key-scan.sh
. "$root/scripts/lib/no-key-scan.sh"
# shellcheck source=lib/build-paths.sh
. "$root/scripts/lib/build-paths.sh"
# shellcheck source=lib/sync-server.sh
. "$root/scripts/lib/sync-server.sh"
if [ -z "${DELU_APP_FEATURES:-}" ] && numbered_beta "$root"; then
  export DELU_APP_FEATURES=beta
fi

arch=x86_64
preflight=0
smoke=0
clean=0
rebuild=0
host_target=0
profile=dist
matrix=0
while (( $# )); do
  case $1 in
    --arch)
      [ -n "${2:-}" ] || { echo "--arch needs a value (aarch64 or x86_64)" >&2; exit 2; }
      arch=$2
      shift
      ;;
    --preflight) preflight=1 ;;
    --profile)
      [ -n "${2:-}" ] || { echo "--profile needs a value (dist or test)" >&2; exit 2; }
      profile=$2
      shift
      ;;
    --smoke) smoke=1 ;;
    --distro-matrix) matrix=1 ;;
    --clean) clean=1 ;;
    --rebuild-image) rebuild=1 ;;
    --host-target) host_target=1 ;;
    -h | --help)
      awk 'NR > 1 && /^set -/ { exit } NR > 1 && /^#/ { sub(/^# ?/, ""); print }' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

case $arch in
  arm64 | aarch64) arch=aarch64; platform=linux/arm64
    rust_digest=sha256:6757e19ce30d85d3a0bcbdcbdd629812e31e1ccc6e19a996e04a30777df51a8a
    ubuntu_digest=sha256:2926e8e6ef0b816e19849e33ccc728c72b921a428286e6595d52fa92c5716626 ;;
  amd64 | x86_64) arch=x86_64; platform=linux/amd64
    rust_digest=sha256:544d4010f765adba2f996d292a7c7e17ba6e980e9e55752568d861fa292bd601
    ubuntu_digest=sha256:b682e31336cc8e0a73ed91ab32b7a95e32591c5ff09994490a20accf9b3600f9 ;;
  *) echo "--arch: aarch64 or x86_64, got '$arch'" >&2; exit 2 ;;
esac

case $profile in
  dist) cargo_profile=dist ;;
  test) cargo_profile=linux-test ;;
  *) echo "--profile: dist or test, got '$profile'" >&2; exit 2 ;;
esac

cargo_volume=delu-pad-linux-release-cargo
target_volume="delu-pad-linux-release-$arch-target"
host_target_dir=$root/target/linux-release/$arch/target
log=$root/target/linux-release-$arch-$profile.log
image_log=$root/target/linux-release-image-$arch.log
out=$root/target/dist/linux

die() { echo "linux-build.sh: $*" >&2; exit 1; }

command -v docker >/dev/null 2>&1 || die "docker is not installed"
docker info >/dev/null 2>&1 || die "docker is not running (start OrbStack or Docker Desktop)"

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$channel" ] || die "no channel in rust-toolchain.toml"
dockerfile=$root/platforms/linux/Dockerfile.release
[ -f "$dockerfile" ] || die "no $dockerfile"
# The tag carries the Dockerfile's hash, so editing the image or its packages rebuilds it instead of
# silently reusing the old one.
df_hash=$(shasum -a 256 "$dockerfile" | awk '{print $1}' | cut -c1-12)
image="delu-pad-linux-release:$channel-$arch-$df_hash"

if (( clean )); then
  # A container that mounts a volume blocks its removal. Remove only the stopped containers that
  # hold these volumes; a running one is a build in progress, so stop the clean with an error.
  stale=$(docker ps -a --filter volume=$cargo_volume --filter volume=$target_volume --format '{{.ID}}')
  for id in $stale; do
    docker rm "$id" >/dev/null \
      || die "could not remove container $id (it may still be running); stop it and run --clean again"
    echo "removed container $id"
  done
  # Both architectures: the images above are removed for both, so the targets go with them.
  for v in $cargo_volume delu-pad-linux-release-aarch64-target delu-pad-linux-release-x86_64-target; do
    if docker volume inspect "$v" >/dev/null 2>&1; then
      docker volume rm "$v" >/dev/null \
        || die "could not remove volume $v; a container may still use it"
      echo "removed volume $v"
    else
      echo "no volume $v"
    fi
  done
  images=$(docker images --format '{{.Repository}}:{{.Tag}}' --filter reference='delu-pad-linux-release:*')
  if [ -n "$images" ]; then
    # shellcheck disable=SC2086 # one image reference per line, no spaces
    docker image rm $images >/dev/null || die "could not remove the release build images"
    printf 'removed image %s\n' $images
  else
    echo "no delu-pad-linux-release images"
  fi
  rm -rf "$root/target/linux-release"
  rm -f "$root"/target/linux-release-*.log
  echo "artefacts in $out are kept; remove a file by name if it is stale"
  exit 0
fi

mkdir -p "$root/target" "$out"

echo "linux-build: image $image ($platform, $arch, profile $profile / cargo $cargo_profile)"
if (( rebuild )) || ! docker image inspect "$image" >/dev/null 2>&1; then
  docker build --platform "$platform" \
    --build-arg "RUST_IMAGE=rust:$channel-bookworm@$rust_digest" \
    --build-arg "UBUNTU_IMAGE=ubuntu:22.04@$ubuntu_digest" \
    -f "$dockerfile" -t "$image" "$root/platforms/linux" \
    2>&1 | tee "$image_log"
else
  echo "linux-build: image present (--rebuild-image to rebuild it)"
  : > "$image_log"
fi
built_arch=$(docker run --rm --platform "$platform" "$image" uname -m)
[ "$built_arch" = "$arch" ] \
  || die "the image runs as $built_arch, not $arch (enable Rosetta for x86_64 containers in OrbStack/Docker)"

# Where the target dir lives (see the header): the named volume while the Docker disk has room,
# otherwise the repo-local target dir through the VM's file sharing, or stop.
min_free_kb=$(( 15 * 1024 * 1024 ))
free_gb() { printf '%d.%d GB' $(( $1 / 1048576 )) $(( ($1 % 1048576) * 10 / 1048576 )); }
docker_free_kb=$(docker run --rm --platform "$platform" -v "$target_volume:/t" "$image" df -Pk /t \
  | awk 'NR == 2 { print $4 }')
case $docker_free_kb in '' | *[!0-9]*) die "could not read the free space on the Docker disk (df /t in the image)" ;; esac
host_free_kb=$(df -Pk "$root/target" | awk 'NR == 2 { print $4 }')
case $host_free_kb in '' | *[!0-9]*) die "could not read the free space at $root/target" ;; esac

if (( host_target )); then
  why="--host-target"
elif (( docker_free_kb < min_free_kb )); then
  why="the Docker disk has $(free_gb "$docker_free_kb") free, under the 15 GB minimum"
else
  why="the Docker disk has $(free_gb "$docker_free_kb") free"
fi
if (( host_target || docker_free_kb < min_free_kb )); then
  if (( host_free_kb < min_free_kb )); then
    if (( host_target )); then
      die "--host-target needs 15 GB free at $root/target, found $(free_gb "$host_free_kb") (the Docker disk has $(free_gb "$docker_free_kb")); free space, or drop --host-target"
    fi
    die "no room for the target dir: the Docker disk has $(free_gb "$docker_free_kb") free and the host has $(free_gb "$host_free_kb") at $root/target; both are under 15 GB"
  fi
  target_args=(-v "$host_target_dir:/cargo-target")
  mkdir -p "$host_target_dir"
  echo "linux-build: target: bind mount $host_target_dir ($why; the host has $(free_gb "$host_free_kb") free)"
else
  target_args=(-v "$target_volume:/cargo-target")
  echo "linux-build: target: volume $target_volume ($why)"
fi

# One build stamp for the run: the container builds a bind-mounted checkout it does not own, so it
# cannot ask git or the clock itself (scripts/version.sh reads these back). The time is taken here,
# once, and DELU_STAMP carries it into every artefact of the run.
stamp=$("$root/scripts/version.sh" stamp); export DELU_STAMP="$stamp"
build_id=$("$root/scripts/version.sh" build-id)
build_number=$("$root/scripts/version.sh" build-number)

mode=build
(( preflight )) && mode=check
# The finished sync server for Set up with Cloudflare, unless this is a beta. The image has no tools for
# it, and the files are the same for every system: built here (or handed in), mounted read-only.
server_args=()
if [ "$mode" = build ]; then
  delu_sync_server "$root" "${DELU_APP_FEATURES:-}" || die "no sync server to pack"
  if [ -n "${DELU_SYNC_SERVER_DIR:-}" ]; then
    server_args=(-v "$DELU_SYNC_SERVER_DIR:/sync-server:ro" -e DELU_SYNC_SERVER_DIR=/sync-server)
  fi
fi
started=$(date +%s)
echo "linux-build: ${mode} $arch in the container"
feature_args=()
if [ -n "${DELU_APP_FEATURES:-}" ]; then
  feature_args=(-e "DELU_APP_FEATURES=$DELU_APP_FEATURES")
  case $DELU_APP_FEATURES in
    beta) echo "linux-build: DELU_APP_FEATURES=beta (beta package: sync greyed out)" ;;
    *) echo "linux-build: DELU_APP_FEATURES=$DELU_APP_FEATURES (a dev-feature variant, never a release artefact)" ;;
  esac
fi
set +e
docker run --rm --platform "$platform" \
  -v "$root:/work:ro" \
  -v "$out:/out" \
  -v "$cargo_volume:/usr/local/cargo/registry" \
  "${target_args[@]+"${target_args[@]}"}" \
  -e CARGO_TARGET_DIR=/cargo-target \
  -e RUSTUP_TOOLCHAIN="$channel" \
  -e DELU_DIST_DIR=/out \
  -e DELU_GLIBC_MAX=2.35 \
  -e DELU_BUILD_PROFILE="$cargo_profile" \
  -e DELU_PROFILE_NAME="$profile" \
  -e DELU_STAMP="$stamp" \
  -e DELU_BUILD_ID="$build_id" \
  "${feature_args[@]+"${feature_args[@]}"}" \
  "${server_args[@]+"${server_args[@]}"}" \
  -e DELU_BUILD_NUMBER="$build_number" \
  "$image" /work/scripts/linux-release-container.sh "$mode" 2>&1 | tee "$log"
container_status=${PIPESTATUS[0]}
set -e
(( container_status == 0 )) || die "the container ${mode} failed (exit $container_status); its log is $log"

# (The AppImage gets the same check inside the container, where it can be unpacked:
# platforms/linux/package-appimage.sh.)
# The packaged binaries, not the build tree: no dev-key reader, personal-build marker or dev-proxy entry
# in what ships (cargo xtask guard no-dev-keys --no-build, as release-native.yaml does for the APK and
# the .app). A DELU_APP_FEATURES variant is a dev build and is not scanned, except the allow-listed
# shipping feature `beta` (the beta package, scripts/beta-linux.sh), which is scanned exactly
# like the plain build: a scan failure here stops the run before the artefacts are handed out.
scan_ok=0
case "${DELU_APP_FEATURES:-}" in
  '' | beta) scan_ok=1 ;;
esac
# No build-machine path in what is handed out, for every build: the tarball (the binaries, the licences, the desktop entry),
# the package list beside it, and the container's own paths (/work, /cargo-target, the toolchain). The AppImage is
# scanned inside the container, on its unpacked contents (platforms/linux/package-appimage.sh), because a
# squashfs cannot be read here. A failing build is removed.
if [ "$mode" = build ]; then
  tarball=$("$root/scripts/version.sh" artifact linux --arch "$arch" --format tar --profile "$profile")
  appimage=$("$root/scripts/version.sh" artifact linux --arch "$arch" --format appimage --profile "$profile")
  [ -f "$out/$tarball" ] || die "missing $out/$tarball after the build"
  paths_status=0
  # shellcheck disable=SC2086,SC2154 # the denials are separate words, assigned in lib/build-paths.sh
  delu_build_paths_scan "$root" $delu_container_denials "$out/$tarball" "$out/delu-build-packages-$arch-$profile.txt" || paths_status=$?
  if (( paths_status != 0 )); then
    rm -f "$out/$tarball" "$out/$appimage" "$out/$tarball.sha256" "$out/SHA256SUMS"
    [ "$profile" = dist ] || rm -f "$out/SHA256SUMS-$profile"
    die "the packaged files in $out carry build-machine paths; removed the tarball and the AppImage"
  fi
fi
if [ "$mode" = build ] && (( scan_ok )); then
  tarball=$("$root/scripts/version.sh" artifact linux --arch "$arch" --format tar --profile "$profile")
  [ -f "$out/$tarball" ] || die "missing $out/$tarball after the build"
  scan=$(mktemp -d "${TMPDIR:-/tmp}/delu-linux-scan.XXXXXX")
  tar -xzf "$out/$tarball" -C "$scan"
  scan_status=0
  no_keys "$root" "$scan"/delu-pad-*/bin/* || scan_status=$?
  rm -rf "$scan"
  (( scan_status == 0 )) || die "the packaged binaries in $out/$tarball carry dev-key or personal-build strings"
fi

if (( smoke )); then
  set +e
  docker run --rm --platform "$platform" \
    -v "$root:/work:ro" -v "$out:/out" -e DELU_DIST_DIR=/out -e DELU_STAMP="$stamp" \
    -e DELU_BUILD_PROFILE="$cargo_profile" -e DELU_PROFILE_NAME="$profile" \
    "$image" /work/scripts/linux-release-container.sh smoke 2>&1 | tee -a "$log"
  smoke_status=${PIPESTATUS[0]}
  set -e
  (( smoke_status == 0 )) || die "the smoke run failed (exit $smoke_status); its log is $log"
fi

if (( matrix )); then
  (( preflight )) && die "--distro-matrix needs artefacts; run without --preflight"
  echo "linux-build: distro matrix on $arch $profile artefacts"
  "$root/scripts/linux-distro-matrix.sh" --arch "$arch" --profile "$profile" \
    || die "the distro matrix failed; see $root/target/distro-matrix-$arch-$profile.txt"
fi

elapsed=$(( $(date +%s) - started ))
if (( preflight )); then
  echo "linux-build: preflight ok in $((elapsed / 60))m $((elapsed % 60))s: image, free space and the $arch cargo check pass. Run without --preflight for the release build."
else
  echo "linux-build: done in $((elapsed / 60))m $((elapsed % 60))s"
  ls -la "$out"
fi
