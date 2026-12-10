#!/usr/bin/env bash
# Headless distro matrix for the packaged Linux tarball and AppImage, one queued task on this Mac.
#
#   scripts/linux-distro-matrix.sh [--arch x86_64|aarch64] [--profile dist|test]
#   just linux --distro-matrix            build, then run this on both artefacts
#
# Each row is a pinned container image (digest, not a moving tag). The container installs that
# distro's runtime libraries, runs `delu version`, the built-in release self-test under Xvfb and a
# 20 s window run for both packages. A row passes only when both packages pass. Arch's official
# image has no arm64 digest, so that row is skipped on aarch64 and reported as such.
set -euo pipefail
set +x

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/linux-distro-matrix.sh" "$@"
fi

arch=x86_64
profile=dist
while (( $# )); do
  case $1 in
    --arch)
      [ -n "${2:-}" ] || { echo "--arch needs a value" >&2; exit 2; }
      arch=$2
      shift
      ;;
    --profile)
      [ -n "${2:-}" ] || { echo "--profile needs a value" >&2; exit 2; }
      profile=$2
      shift
      ;;
    -h | --help)
      awk 'NR > 1 && /^set -/ { exit } NR > 1 && /^#/ { sub(/^# ?/, ""); print }' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
case $arch in
  arm64 | aarch64) arch=aarch64; platform=arm64 ;;
  amd64 | x86_64) arch=x86_64; platform=amd64 ;;
  *) echo "--arch: aarch64 or x86_64, got '$arch'" >&2; exit 2 ;;
esac
case $profile in
  dist) marker='' ;;
  test) marker=test- ;;
  *) echo "--profile: dist or test, got '$profile'" >&2; exit 2 ;;
esac

out=$root/target/dist/linux
latest() {
  find "$out" -maxdepth 1 -type f -name "delu-pad-*-$marker$arch.$1" -print 2>/dev/null | sort | tail -1
}
tarball=$(latest tar.gz)
appimage=$(latest AppImage)
[ -n "$tarball" ] && [ -f "$tarball" ] || { echo "no $arch $profile tarball in $out" >&2; exit 1; }
[ -n "$appimage" ] && [ -f "$appimage" ] || { echo "no $arch $profile AppImage in $out" >&2; exit 1; }

# name|repository|amd64 digest|arm64 digest. Pinned on 7 Dec 2026 from the registry manifest lists.
distros=(
  "ubuntu-22.04|ubuntu|sha256:b682e31336cc8e0a73ed91ab32b7a95e32591c5ff09994490a20accf9b3600f9|sha256:2926e8e6ef0b816e19849e33ccc728c72b921a428286e6595d52fa92c5716626"
  "ubuntu-24.04|ubuntu|sha256:b7521181b30c566b297c6b60a0a59124213353c05552c67c76285ffef2866486|sha256:0441d7a15b4d567b3e581c598cea45bd2f38cb2834c3b706550c8bebf075064f"
  "debian-12|debian|sha256:bcaa875e17c4f1b71b5713e1ae5ae9ae71d1c4613ddd356fce7a6f5c27b6a82e|sha256:4184f9eb21de4caff3f5437c44cabdd00732da98610ea65135159cba2d9d31dc"
  "debian-13|debian|sha256:1c2fd3096624441883bc13fd646c376664b3ee8a990fde0f6246e567349512e9|sha256:5f7804931eafcc35b5b18ed000c1858c88a5773ff78e1316e6bb6d10d0615fa0"
  "fedora-42|fedora|sha256:7c63468daf71fdc5bda3699cd483b169bb995b5137265d5ffe8f04e2ce87fbb8|sha256:e5c4111b7d6ddcf8186b6b2903644c9ddb930a86c183472770907536d4e93dda"
  "arch-latest|archlinux|sha256:5d5afbcdeaddc1d57f4ac5dcd65d71d9f4d68469aec2e5398ca9d1406548abc8|-"
  "opensuse-tumbleweed|opensuse/tumbleweed|sha256:abf72a96e5b401fe434e9255781ae70eaa60c586cfb28b315cc9246ba5f22861|sha256:1c522c2c413643e8e1503bdeeda06c79e292cfd8f97519ede3ed060de74bfa33"
)

results=$root/target/distro-matrix-$arch-$profile.txt
mkdir -p "$root/target"
{
  echo "distro matrix: $(date -u '+%Y-%m-%dT%H:%MZ') arch=$arch profile=$profile"
  echo "tarball: $(basename "$tarball")"
  echo "AppImage: $(basename "$appimage")"
} > "$results"

failed=0
for spec in "${distros[@]+"${distros[@]}"}"; do
  IFS='|' read -r name repo amd64 arm64_digest <<< "$spec"
  if [ "$platform" = amd64 ]; then digest=$amd64; else digest=$arm64_digest; fi
  if [ -z "$digest" ] || [ "$digest" = - ]; then
    printf 'SKIP  %-20s no %s image digest\n' "$name" "$arch" | tee -a "$results"
    continue
  fi
  log=$root/target/distro-matrix-$name-$arch-$profile.log
  echo "distro-matrix: $name $arch (${repo}@${digest})"
  set +e
  docker run --rm --platform "linux/$platform" \
    -v "$root:/work:ro" \
    -v "$tarball:/in/tarball.tar.gz:ro" \
    -v "$appimage:/in/app.AppImage:ro" \
    "${repo}@${digest}" /work/platforms/linux/distro-matrix-container.sh "$name" 2>&1 | tee "$log"
  status=${PIPESTATUS[0]}
  set -e
  if (( status == 0 )); then
    printf 'PASS  %s %s\n' "$name" "$arch" | tee -a "$results"
  else
    printf 'FAIL  %s %s (exit %s, log %s)\n' "$name" "$arch" "$status" "$log" | tee -a "$results"
    failed=1
  fi
done

printf 'distro-matrix: results %s\n' "$results"
exit "$failed"
