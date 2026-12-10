#!/usr/bin/env bash
# Build the Flatpak from a release tarball. The manifest is a template because the tarball's stamp is
# decided by the build: this script fills $ARCHIVE with the newest release tarball for the architecture
# and writes the resolved manifest under target/flatpak/<arch>/. It refuses a -test artefact.
#
#   scripts/linux-flatpak.sh [--arch aarch64|x86_64]
#
# flatpak-builder is not installed on the Mac used for the Linux builds, so this script writes the
# manifest and stops unless the tool is present; the Flatpak is built on a Linux machine with the
# org.freedesktop.Platform 24.08 SDK. The queued build is one task in the rust group like the other
# heavy builds.
set -euo pipefail
set +x

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$here/linux-flatpak.sh" "$@"
fi

arch=x86_64
while (( $# )); do
  case $1 in
    --arch)
      [ -n "${2:-}" ] || { echo "--arch needs a value" >&2; exit 2; }
      arch=$2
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
  arm64 | aarch64) arch=aarch64 ;;
  amd64 | x86_64) arch=x86_64 ;;
  *) echo "--arch: aarch64 or x86_64, got '$arch'" >&2; exit 2 ;;
esac

out=$root/target/dist/linux
archive=$(find "$out" -maxdepth 1 -type f -name "delu-pad-*-${arch}.tar.gz" -print 2>/dev/null \
  | sort | tail -1)
[ -n "$archive" ] || { echo "no release tarball for $arch in $out" >&2; exit 1; }
case $(basename "$archive") in *-test-*) echo "refusing a test artefact: $archive" >&2; exit 1 ;; esac

work=$root/target/flatpak/$arch
mkdir -p "$work"
manifest=$work/org.delu.pad.DeluPad.json
sed "s|\$ARCHIVE|$archive|" "$root/platforms/linux/org.delu.pad.DeluPad.json.in" > "$manifest"
echo "linux-flatpak: manifest $manifest (source $archive)"

if ! command -v flatpak-builder >/dev/null 2>&1; then
  echo "linux-flatpak: flatpak-builder is not installed; the manifest is ready but no Flatpak was built"
  exit 0
fi

repo=$work/repo
rm -rf "$repo"
flatpak-builder --force-clean --repo "$repo" "$work/build" "$manifest"
flatpak-builder --user --install --force-clean "$work/build" "$manifest"
echo "linux-flatpak: built and installed org.delu.pad.DeluPad for $arch"
