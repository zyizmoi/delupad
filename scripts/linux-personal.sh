#!/bin/zsh
# Personal Linux x86_64 build for the owner: Delu Pad with the Perf HUD and the opencode-go key
# baked in, packed as a tarball and an AppImage. Never published; the artifacts contain the key.
#
#   scripts/linux-personal.sh                 build into target/dist/linux
#   scripts/linux-personal.sh --preflight     image + key check + cargo check in the container only
#   scripts/linux-personal.sh --rebuild-image rebuild the Ubuntu 22.04 + pinned Rust image
#   scripts/linux-personal.sh --clean         drop the cargo registry/target volumes and the log
#   scripts/linux-personal.sh --provider NAME another key name from scripts/keys.sh (default opencode-go)
#
# The build itself runs in a linux/amd64 container under Rosetta (OrbStack or Docker Desktop), the
# cheapest way to get a glibc 2.35 x86_64 build without zig or a Linux host. The whole run is one
# pueue task in the `rust` group (docs/development/build-queue.md); cargo inside uses the repo's
# CARGO_BUILD_JOBS=3 budget from the image. The registry and target live in named volumes, so a rerun
# is incremental.
#
# The key never touches a file on this Mac: scripts/keys.sh get pipes it into the container's stdin,
# where it goes to /dev/shm for build.rs. The script scans the image layers, the image metadata and
# the build log for the key's last 6 characters and prints only "found" or "not found".
set -euo pipefail

here=${0:A:h}; root=${here:h}
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/linux-personal.sh" "$@"
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"

provider=opencode-go
preflight=0
rebuild=0
clean=0
while (( $# )); do
  case $1 in
    --preflight) preflight=1 ;;
    --rebuild-image) rebuild=1 ;;
    --clean) clean=1 ;;
    --provider)
      [ -n "${2:-}" ] || { echo "--provider needs a name" >&2; exit 2 }
      provider=$2
      shift
      ;;
    -h|--help)
      sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
# scripts/keys.sh accepts the gateway's older name; build.rs bakes delu-llm's id.
[ "$provider" = vercel-gateway ] && provider=vercel-ai-gateway

cargo_volume=delu-pad-personal-cargo
target_volume=delu-pad-personal-linux-target
log=$root/target/personal-linux.log
image_log=$root/target/personal-linux-image.log
out=$root/target/dist/linux

die() { echo "linux-personal.sh: $*" >&2; exit 1; }

if (( clean )); then
  command -v docker >/dev/null 2>&1 || die "docker is not installed"
  for v in $cargo_volume $target_volume; do
    docker volume rm "$v" >/dev/null 2>&1 && echo "removed volume $v" || echo "no volume $v"
  done
  rm -f "$log" "$image_log"
  echo "removed the personal build volumes and logs; the toolchain image stays (docker image rm delu-pad-personal-linux:<channel>)"
  exit 0
fi

command -v docker >/dev/null 2>&1 || die "docker is not installed"
docker info >/dev/null 2>&1 || die "docker is not running (start OrbStack or Docker Desktop)"

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$channel" ] || die "no channel in rust-toolchain.toml"
image=delu-pad-personal-linux:$channel
mkdir -p "$root/target" "$out"

"$root/scripts/keys.sh" has "$provider" \
  || die "no '$provider' key in the keychain; add it once with scripts/keys.sh set $provider"
echo "linux-personal: key '$provider': present (value never printed)"

echo "linux-personal: image $image (linux/amd64, Rosetta on this Mac)"
if (( rebuild )) || ! docker image inspect "$image" >/dev/null 2>&1; then
  docker build --platform linux/amd64 --build-arg RUST_VERSION="$channel" \
    -f "$root/platforms/linux/Dockerfile.personal" -t "$image" "$root/platforms/linux" \
    2>&1 | tee "$image_log"
else
  echo "linux-personal: image present (--rebuild-image to rebuild it)"
  : > "$image_log"
fi
arch=$(docker run --rm --platform linux/amd64 "$image" uname -m)
[ "$arch" = x86_64 ] || die "the image runs as $arch, not x86_64: enable Rosetta for x86 containers in OrbStack/Docker"

key=$("$root/scripts/keys.sh" get "$provider")
[ -n "$key" ] || die "the '$provider' key read back empty"
tail=${key[-6,-1]}

mode=build
(( preflight )) && mode=check
started=$(date +%s)
echo "linux-personal: ${mode} in the container (target volume $target_volume)"
set +e
print -rn -- "$key" | docker run --rm -i --platform linux/amd64 \
  -v "$root:/work:ro" \
  -v "$out:/out" \
  -v "$cargo_volume:/usr/local/cargo/registry" \
  -v "$target_volume:/cargo-target" \
  -e CARGO_TARGET_DIR=/cargo-target \
  -e RUSTUP_TOOLCHAIN="$channel" \
  -e DELU_APP_FEATURES=personal,perf-hud \
  -e DELU_PACKAGE_SUFFIX=-personal \
  -e DELU_DIST_DIR=/out \
  -e DELU_PERSONAL_PROVIDER="$provider" \
  "$image" /work/scripts/linux-personal-container.sh "$mode" 2>&1 | tee "$log"
pipe_status=("${pipestatus[@]}")
set -e
unset key
container_status=$pipe_status[2]

# Prove the key stayed out of every layer and log that outlives the run. grep -c reads the whole
# stream (no SIGPIPE) and prints a count, so the secret itself never reaches the terminal.
scan() {
  local where=$1 n=0
  shift
  n=$("$@" 2>/dev/null | grep -a -c -F -- "$tail" || true)
  n=${n:-0}
  if (( n > 0 )); then
    echo "linux-personal: key in $where: found" >&2
    return 1
  fi
  echo "linux-personal: key in $where: not found"
}
leaked=0
scan "image metadata" docker image inspect "$image" || leaked=1
scan "image history" docker history --no-trunc --format '{{.CreatedBy}}' "$image" || leaked=1
# The merged root filesystem of a container from the image, as one uncompressed stream. A named
# container is used so it can be removed even if the scan fails.
cid=$(docker create --platform linux/amd64 "$image" true)
n=$(docker export "$cid" 2>/dev/null | grep -a -c -F -- "$tail" || true)
docker rm -f "$cid" >/dev/null 2>&1 || true
if (( ${n:-0} > 0 )); then
  echo "linux-personal: key in image layers: found" >&2
  leaked=1
else
  echo "linux-personal: key in image layers: not found"
fi
scan "build log" cat "$log" || leaked=1
scan "image build log" cat "$image_log" || leaked=1
if (( leaked )); then
  rm -f "$log"
  die "the key reached a place that outlives the build; removed the log. Remove the image (docker image rm $image) and rotate the key now"
fi

elapsed=$(( $(date +%s) - started ))
if (( container_status != 0 )); then
  die "the container ${mode} failed (exit $container_status); its log is $log"
fi
if (( preflight )); then
  echo "linux-personal: preflight ok in $((elapsed / 60))m $((elapsed % 60))s: image, key reading and the x86_64 cargo check pass. Run without --preflight for the release build."
else
  echo "linux-personal: done in $((elapsed / 60))m $((elapsed % 60))s"
  ls -la "$out"
  echo "linux-personal: these files contain the key. Keep them private, do not publish them."
  echo "linux-personal: rotate the '$provider' key afterwards (scripts/keys.sh set $provider) and run --clean."
fi
