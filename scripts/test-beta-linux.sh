#!/usr/bin/env bash
# Proves platforms/beta-host/install.sh on Linux for real, in debian:stable-slim containers
# (aarch64 natively, x86_64 under emulation), against a local copy of the bucket layout.
# Docker only: it changes no Docker context or OrbStack setting, starts nothing on the host, and
# the web server lives inside each container on 127.0.0.1:8852 (an agent-range port,
# docs/development/ports.md; install.sh downloads over plain http only from a loopback address).
#
#   scripts/test-beta-linux.sh <beta-dir> [linux/arm64] [linux/amd64]
#
# <beta-dir> holds the built delu-pad-<version>-{x86_64,aarch64}.tar.gz files (target/beta/<version>).
# Each container run installs per user, upgrades, refuses while the real app runs, and refuses a
# checksum mismatch (scripts/lib/beta-linux-container.sh); the app is only ever started inside the
# container, on a virtual display. Transcripts go to target/beta-linux-test/<arch>.txt.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

die() { echo "test-beta-linux.sh: $*" >&2; exit 1; }
[ $# -ge 1 ] || die "usage: scripts/test-beta-linux.sh <beta-dir> [linux/arm64] [linux/amd64]"
dir=$(cd "$1" && pwd) || die "$1 is not a directory"
shift
platforms=("$@")
[ ${#platforms[@]} -gt 0 ] || platforms=(linux/arm64 linux/amd64)
command -v docker >/dev/null 2>&1 || die "docker is needed"

work="$PWD/target/beta-linux-test"
rm -rf "$work/bucket" "$work/bucket-bad"
mkdir -p "$work/bucket" "$work/bucket-bad"
version=""
for tarball in "$dir"/delu-pad-*-x86_64.tar.gz "$dir"/delu-pad-*-aarch64.tar.gz; do
  [ -f "$tarball" ] || continue
  base=${tarball##*/}
  v=${base#delu-pad-}
  v=${v%%+*}
  [ -z "$version" ] || [ "$version" = "$v" ] || die "$dir mixes versions ($version, $v)"
  version=$v
  mkdir -p "$work/bucket/releases/$version" "$work/bucket-bad/releases/$version"
  cp -c "$tarball" "$work/bucket/releases/$version/$base" 2>/dev/null || cp "$tarball" "$work/bucket/releases/$version/$base"
  ln -s "../../../bucket/releases/$version/$base" "$work/bucket-bad/releases/$version/$base"
  sum=$(shasum -a 256 "$tarball" | awk '{print $1}')
  printf '%s  releases/%s/%s\n' "$sum" "$version" "$base" >>"$work/bucket/SHA256SUMS"
  printf '%064d  releases/%s/%s\n' 0 "$version" "$base" >>"$work/bucket-bad/SHA256SUMS"
done
[ -n "$version" ] || die "no delu-pad-*-x86_64|aarch64.tar.gz in $dir"
cp platforms/beta-host/install.sh "$work/bucket/install.sh"

status=0
for platform in "${platforms[@]}"; do # nonempty-array
  out="$work/${platform#linux/}.txt"
  echo "test-beta-linux.sh: $platform -> $out"
  if docker run --rm --platform "$platform" \
    -v "$work/bucket:/bucket:ro" -v "$work/bucket-bad:/bucket-bad:ro" \
    -v "$PWD/platforms/linux/smoke-window.sh:/work/smoke-window.sh:ro" \
    -v "$PWD/scripts/lib/beta-linux-container.sh:/proof.sh:ro" \
    debian:stable-slim bash /proof.sh >"$out" 2>&1; then
    echo "test-beta-linux.sh: ok: $platform ($(grep -c '^CHECK ok' "$out") checks)"
  else
    echo "test-beta-linux.sh: FAIL: $platform; see $out" >&2
    grep '^CHECK FAILED' "$out" >&2 || tail -n 20 "$out" >&2
    status=1
  fi
done
exit $status
