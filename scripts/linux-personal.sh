#!/bin/zsh
# Personal Linux x86_64 build for the owner: Delu Pad with the Perf HUD and the opencode-go key
# baked in, packed as a tarball and an AppImage. Never published; the artifacts contain the key.
# It builds no library: a fresh Linux first launch unpacks the demo into Documents/Demo, as every build does.
#
#   scripts/linux-personal.sh                 build into target/dist/linux
#   scripts/linux-personal.sh --preflight     image, free space, key and cargo check; no package
#   scripts/linux-personal.sh --host-target   keep the target dir on this Mac (the default when the
#                                             Docker disk has under 15 GB free)
#   scripts/linux-personal.sh --rebuild-image rebuild the pinned Rust bookworm image
#   scripts/linux-personal.sh --clean         remove the target dirs, volumes, logs and artifacts
#   scripts/linux-personal.sh --provider NAME another key name from scripts/keys.sh (default opencode-go)
#
# The key comes only from the `delu-pad-personal` keychain service (scripts/keys.sh --service
# delu-pad-personal); the dev service `delu-pad-dev` is never a fallback.
#
# The build itself runs in a linux/amd64 container under Rosetta (OrbStack or Docker Desktop), the
# cheapest way to get a glibc 2.36 x86_64 build without zig or a Linux host. The whole run is one
# pueue task in the `rust` group (docs/development/build-queue.md); cargo inside uses the repo's
# CARGO_BUILD_JOBS=3 budget from the image. The registry lives in the named volume
# delu-pad-personal-cargo. The target dir lives in the volume delu-pad-personal-linux-target while
# the Docker disk has 15 GB free, and otherwise in the repo-local, git-ignored
# target/linux-personal/target bind-mounted into the container (--host-target forces it). The run
# prints which one it uses and the measured free space, and stops before the build when neither
# place has 15 GB.
#
# The key never touches a file on this Mac: scripts/keys.sh get pipes it into the container's stdin,
# where it goes to /dev/shm for build.rs. build.rs writes a masked byte array into OUT_DIR, never
# the key as text, so the bind-mounted target dir cannot hold it either. The script scans the image
# layers, the image metadata, the build logs and (for a bind-mounted target) the target dir's text
# files for a key tail (the last 6 characters; 12 in the target dir) and prints only "found" or
# "not found".
set -euo pipefail
set +x

here=${0:A:h}; root=${here:h}
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/linux-personal.sh" "$@"
fi
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"

provider=opencode-go
personal_service=delu-pad-personal
preflight=0
rebuild=0
clean=0
host_target=0
while (( $# )); do
  case $1 in
    --preflight) preflight=1 ;;
    --rebuild-image) rebuild=1 ;;
    --clean) clean=1 ;;
    --host-target) host_target=1 ;;
    --provider)
      [ -n "${2:-}" ] || { echo "--provider needs a name" >&2; exit 2 }
      provider=$2
      shift
      ;;
    -h|--help)
      awk 'NR > 1 && /^set -/ { exit } NR > 1 && /^#/ { sub(/^# ?/, ""); print }' "$0"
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
host_target_dir=$root/target/linux-personal/target
log=$root/target/personal-linux.log
image_log=$root/target/personal-linux-image.log
out=$root/target/dist/linux

die() { echo "linux-personal.sh: $*" >&2; exit 1; }

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$channel" ] || die "no channel in rust-toolchain.toml"
dockerfile=$root/platforms/linux/Dockerfile.personal
[ -f "$dockerfile" ] || die "no $dockerfile"
# The tag carries the Dockerfile's hash, so editing the base image or its packages rebuilds it
# instead of silently reusing the old image.
df_hash=$(shasum -a 256 "$dockerfile" | awk '{print $1}' | cut -c1-12)
image=delu-pad-personal-linux:$channel-$df_hash
df_rust=$(sed -n 's/.*rust:\([0-9.]*\)-bookworm.*/\1/p' "$dockerfile" | head -1)
[ "$df_rust" = "$channel" ] \
  || die "$dockerfile pins Rust ${df_rust:-unknown} but rust-toolchain.toml says $channel; update the image and its digest"

if (( clean )); then
  command -v docker >/dev/null 2>&1 || die "docker is not installed"
  docker info >/dev/null 2>&1 || die "docker is not running (start OrbStack or Docker Desktop)"
  # A container that mounts a volume blocks its removal. Remove only the stopped containers that
  # hold these volumes; a running one is a build in progress, so stop the clean with an error.
  stale=$(docker ps -a --filter volume=$cargo_volume --filter volume=$target_volume --format '{{.ID}}')
  for id in ${(f)stale}; do
    [ -n "$id" ] || continue
    docker rm "$id" >/dev/null \
      || die "could not remove container $id (it may still be running); stop it and run --clean again"
    echo "removed container $id"
  done
  for v in $cargo_volume $target_volume; do
    if docker volume inspect "$v" >/dev/null 2>&1; then
      docker volume rm "$v" >/dev/null \
        || die "could not remove volume $v; a container may still use it"
      echo "removed volume $v"
    else
      echo "no volume $v"
    fi
  done
  # The personal artifacts carry the key, so --clean removes them (and their checksum list).
  arts=( "$out"/*-personal-*(N) )
  if (( ${#arts} )); then
    rm -f -- "${arts[@]}" || die "could not remove the personal artifacts in $out"
    printf 'removed %s\n' "${arts[@]}"
  else
    echo "no *-personal-* artifacts in $out"
  fi
  rm -f "$out/SHA256SUMS-personal" || die "could not remove $out/SHA256SUMS-personal"
  # The bind-mounted target dir is large and holds compiled artifacts, which bake the key by
  # design, like the volume.
  if [ -d "$root/target/linux-personal" ]; then
    rm -rf "$root/target/linux-personal" || die "could not remove $root/target/linux-personal"
    echo "removed $root/target/linux-personal"
  else
    echo "no $root/target/linux-personal"
  fi
  rm -f "$log" "$image_log" || die "could not remove the build logs"
  echo "the toolchain image stays: docker image rm $image"
  exit 0
fi

command -v docker >/dev/null 2>&1 || die "docker is not installed"
docker info >/dev/null 2>&1 || die "docker is not running (start OrbStack or Docker Desktop)"

mkdir -p "$root/target" "$out"

"$root/scripts/keys.sh" --service "$personal_service" has "$provider" \
  || die "no personal $provider key; add it with: scripts/keys.sh --service $personal_service set $provider"
echo "linux-personal: key '$provider': present in $personal_service (value never printed)"

echo "linux-personal: image $image (linux/amd64, Rosetta on this Mac)"
if (( rebuild )) || ! docker image inspect "$image" >/dev/null 2>&1; then
  docker build --platform linux/amd64 \
    -f "$dockerfile" -t "$image" "$root/platforms/linux" \
    2>&1 | tee "$image_log"
else
  echo "linux-personal: image present (--rebuild-image to rebuild it)"
  : > "$image_log"
fi
arch=$(docker run --rm --platform linux/amd64 "$image" uname -m)
[ "$arch" = x86_64 ] || die "the image runs as $arch, not x86_64: enable Rosetta for x86 containers in OrbStack/Docker"

# Where the target dir lives. It is many gigabytes, and the named volume sits on the Docker VM disk
# that other projects' images and volumes share. When that disk is tight, cargo would fill it and
# fail with ENOSPC halfway through the build, so measure both places first: keep the volume while it
# has 15 GB free, otherwise bind-mount the repo-local target dir (git-ignored, and on the host
# filesystem through the VM's file sharing). Stop before the build when neither place has room.
min_free_kb=$(( 15 * 1024 * 1024 ))
free_gb() { printf '%d.%d GB' $(( $1 / 1048576 )) $(( ($1 % 1048576) * 10 / 1048576 )); }
docker_free_kb=$(docker run --rm --platform linux/amd64 -v "$target_volume:/t" "$image" df -Pk /t \
  | awk 'NR == 2 { print $4 }')
[[ $docker_free_kb == <-> ]] || die "could not read the free space on the Docker disk (df /t in the image)"
host_free_kb=$(df -Pk "$root/target" | awk 'NR == 2 { print $4 }')
[[ $host_free_kb == <-> ]] || die "could not read the free space at $root/target"

if (( host_target )); then
  why="--host-target"
elif (( docker_free_kb < min_free_kb )); then
  why="the Docker disk has $(free_gb $docker_free_kb) free, under the 15 GB minimum"
else
  why="the Docker disk has $(free_gb $docker_free_kb) free"
fi
if (( host_target || docker_free_kb < min_free_kb )); then
  use_host=1
  if (( host_free_kb < min_free_kb )); then
    if (( host_target )); then
      die "--host-target needs 15 GB free at $root/target, found $(free_gb $host_free_kb) (the Docker disk has $(free_gb $docker_free_kb)); free space, or drop --host-target"
    fi
    die "no room for the target dir: the Docker disk has $(free_gb $docker_free_kb) free and the host has $(free_gb $host_free_kb) at $root/target; both are under 15 GB"
  fi
  target_args=(-v "$host_target_dir:/cargo-target")
  mkdir -p "$host_target_dir"
  echo "linux-personal: target: bind mount $host_target_dir ($why; the host has $(free_gb $host_free_kb) free)"
else
  use_host=0
  target_args=(-v "$target_volume:/cargo-target")
  echo "linux-personal: target: volume $target_volume ($why)"
fi

# One build stamp for the run: the container does not own the checkout, so it cannot ask git or the
# clock itself. The time is taken here, once; DELU_STAMP carries it into every artefact.
stamp=$("$root/scripts/version.sh" stamp); export DELU_STAMP="$stamp"
build_id=$("$root/scripts/version.sh" build-id)
build_number=$("$root/scripts/version.sh" build-number)
key=$("$root/scripts/keys.sh" --service "$personal_service" get "$provider")
[ -n "$key" ] || die "the personal '$provider' key read back empty"
tail=${key[-6,-1]}

mode=build
(( preflight )) && mode=check
started=$(date +%s)
echo "linux-personal: ${mode} in the container"
set +e
print -rn -- "$key" | docker run --rm -i --platform linux/amd64 \
  -v "$root:/work:ro" \
  -v "$out:/out" \
  -v "$cargo_volume:/usr/local/cargo/registry" \
  "${target_args[@]}" \
  -e CARGO_TARGET_DIR=/cargo-target \
  -e RUSTUP_TOOLCHAIN="$channel" \
  -e DELU_APP_FEATURES=personal,perf-hud,dock-mic \
  -e DELU_PERSONAL=1 \
  -e DELU_DIST_DIR=/out \
  -e DELU_STAMP="$stamp" \
  -e DELU_BUILD_ID="$build_id" \
  -e DELU_BUILD_NUMBER="$build_number" \
  -e DELU_PERSONAL_PROVIDER="$provider" \
  "$image" /work/scripts/linux-personal-container.sh "$mode" 2>&1 | tee "$log"
pipe_status=("${pipestatus[@]}")
set -e
# The bind-mounted target dir holds megabytes of text (generated sources, fingerprint hashes). A
# 12-character tail cannot occur there by chance, while a 6-character one could in a hex digest.
dir_tail=${key[-12,-1]}
unset key
container_status=$pipe_status[2]

# Prove the key stayed out of every layer, log and bind-mounted target dir that outlives the run.
# The tails are never arguments (ps would show them): grep reads the pattern from stdin (`-f -`)
# and the data from a file, a directory or a process substitution. grep -c reads the whole stream
# (no SIGPIPE) and prints a count, so the secret itself never reaches the terminal.
scan_file() {
  local where=$1 file=$2 n=0
  n=$(grep -a -c -F -f - "$file" <<< "$tail" || true)
  n=${n:-0}
  if (( n > 0 )); then
    echo "linux-personal: key in $where: found" >&2
    return 1
  fi
  echo "linux-personal: key in $where: not found"
}
scan_stream() {
  local where=$1 n=0
  shift
  n=$(grep -a -c -F -f - <("$@" 2>/dev/null) <<< "$tail" || true)
  n=${n:-0}
  if (( n > 0 )); then
    echo "linux-personal: key in $where: found" >&2
    return 1
  fi
  echo "linux-personal: key in $where: not found"
}
# The bind-mounted target dir lives inside the repo. Scan its text files only, for the key's last 12
# characters: compiled binaries there bake the key by design, and a shorter tail could match a
# fingerprint hash by chance.
scan_dir() {
  local where=$1 dir=$2 n=0
  if [ -d "$dir" ]; then
    n=$(grep -rIl -F -f - "$dir" <<< "$dir_tail" 2>/dev/null | wc -l | tr -d ' ' || true)
  fi
  n=${n:-0}
  if (( n > 0 )); then
    echo "linux-personal: key in $where: found" >&2
    return 1
  fi
  echo "linux-personal: key in $where: not found"
}
leaked=0
scan_stream "image metadata" docker image inspect "$image" || leaked=1
scan_stream "image history" docker history --no-trunc --format '{{.CreatedBy}}' "$image" || leaked=1
# The merged root filesystem of a container from the image, as one uncompressed stream. A named
# container is used so it can be removed even if the scan fails.
cid=$(docker create --platform linux/amd64 "$image" true)
n=$(grep -a -c -F -f - <(docker export "$cid" 2>/dev/null) <<< "$tail" || true)
docker rm -f "$cid" >/dev/null 2>&1 || true
if (( ${n:-0} > 0 )); then
  echo "linux-personal: key in image layers: found" >&2
  leaked=1
else
  echo "linux-personal: key in image layers: not found"
fi
scan_file "build log" "$log" || leaked=1
scan_file "image build log" "$image_log" || leaked=1
if (( use_host )); then
  scan_dir "bind-mounted target dir (text files)" "$host_target_dir" || leaked=1
fi
if (( leaked )); then
  rm -f "$log"
  die "the key reached a place that outlives the build; removed the log. Remove the image (docker image rm $image) and rotate the key now"
fi

elapsed=$(( $(date +%s) - started ))
if (( container_status != 0 )); then
  die "the container ${mode} failed (exit $container_status); its log is $log"
fi
if (( preflight )); then
  echo "linux-personal: preflight ok in $((elapsed / 60))m $((elapsed % 60))s: image, free space, key reading and the x86_64 cargo check pass. Run without --preflight for the release build."
else
  echo "linux-personal: done in $((elapsed / 60))m $((elapsed % 60))s"
  ls -la "$out"
  echo "linux-personal: these files contain the key. Keep them private, do not publish them."
  echo "linux-personal: rotate the '$provider' key afterwards (scripts/keys.sh set $provider) and run --clean."
fi
