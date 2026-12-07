#!/usr/bin/env bash
# Runs inside one pinned distro container (scripts/linux-distro-matrix.sh); never on the host.
# Installs that distro's runtime libraries, then runs the packaged tarball and AppImage headless:
# `delu version`, plus a private Xvfb display that must show a mapped Delu Pad window and no panic.
set -euo pipefail
set +x

distro=${1:?usage: distro-matrix-container.sh <distro>}
[[ $(uname -s) == Linux ]] || { echo "run this inside a Linux container" >&2; exit 2; }

log() { echo "distro-matrix[$distro]: $*"; }

case $distro in
  ubuntu-* | debian-*)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    # OpenSSL is a runtime dependency of git sync; libssl3 covers Ubuntu 22.04+ and Debian 12+.
    apt-get install -y -qq --no-install-recommends \
      ca-certificates openssl xz-utils xvfb x11-utils mesa-vulkan-drivers libvulkan1 \
      libxkbcommon0 libxkbcommon-x11-0 libxcb-xkb1 libxcb1 libfontconfig1 libfreetype6
    ;;
  fedora-*)
    dnf install -y -q \
      ca-certificates openssl-libs xz xorg-x11-server-Xvfb xorg-x11-utils \
      mesa-vulkan-drivers vulkan-loader libxkbcommon libxcb libX11 fontconfig freetype
    ;;
  arch-*)
    pacman -Syu --noconfirm --needed \
      ca-certificates openssl xz xorg-server xorg-x11-utils mesa vulkan-icd-loader \
      libxkbcommon libxcb libx11 freetype fontconfig
    ;;
  opensuse-*)
    zypper --non-interactive install \
      ca-certificates libopenssl3 xz xorg-x11-server-extra xorg-x11-utils \
      mesa-vulkan-drivers vulkan-loader libxkbcommon0 libxkbcommon-x11-0 \
      libxcb1 libX11-6 libfontconfig1 libfreetype6
    ;;
  *) echo "unknown distro: $distro" >&2; exit 2 ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

smoke() {
  local name=$1 binary=$2
  bash /work/platforms/linux/smoke-window.sh "$binary" "$distro $name"
  log "$name: mapped window and no panic"
}

tar -xzf /in/tarball.tar.gz -C "$work"
bin_dir=$(find "$work" -type d -name bin -print -quit)
[ -n "$bin_dir" ] && [ -x "$bin_dir/delu-pad" ] || { echo "no delu-pad in the tarball" >&2; exit 1; }
"$bin_dir/delu" version
smoke tarball "$bin_dir/delu-pad"

# The AppImage is extracted, not FUSE-mounted; it still resolves libssl/libcrypto from the distro.
export APPIMAGE_EXTRACT_AND_RUN=1
ln -s /in/app.AppImage "$work/delu"
"$work/delu" --cli version
smoke appimage "$work/delu"

log "tarball and AppImage both passed"
