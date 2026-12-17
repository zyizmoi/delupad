#!/usr/bin/env bash
# x86_64 install+launch proof for the personal Flatpak bundle: installs it
# with flatpak --user in a privileged linux/amd64 container (Rosetta on this
# Mac), then launches the installed binary under Xvfb and requires a mapped
# Delupad window and a panic-free log. (flatpak run itself cannot create
# its sandbox in this nested container — the seccomp wall from packing — so
# the launch runs the installed binary directly; install+metadata are
# proved by flatpak itself.) This proves the x86_64 bundle installs and its
# binary starts on x86_64 Linux; it does not prove the sandbox run, Wayland,
# portal or GPU behaviour, which the aarch64 Tart VM run
# (scripts/vm-flatpak-test.sh) covers on arm64.
#
#   scripts/linux-flatpak-x86-proof.sh [bundle.flatpak]
#
# Default bundle: newest *-personal-x86_64.flatpak in target/dist/linux.
# The flatpak cache volume is shared with scripts/linux-flatpak.sh, so the
# runtime installed there is reused. The personal bundle runs only in this
# host container, never in a VM guest.
set -euo pipefail
set +x

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"

die() { echo "linux-flatpak-x86-proof: $*" >&2; exit 1; }
command -v docker >/dev/null 2>&1 || die "docker is not installed"
docker info >/dev/null 2>&1 || die "docker is not running (start OrbStack or Docker Desktop)"

bundle=${1:-}
if [ -z "$bundle" ]; then
  bundle=$(ls -t "$root"/target/dist/linux/*-personal-x86_64.flatpak 2>/dev/null | head -1 || true)
fi
[ -n "$bundle" ] && [ -f "$bundle" ] || die "no personal x86_64 bundle (build: scripts/linux-flatpak.sh --personal)"
outdir="$root/target/flatpak-x86-proof"
mkdir -p "$outdir"

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$channel" ] || die "no channel in rust-toolchain.toml"
dockerfile=$root/platforms/linux/Dockerfile.flatpak
df_hash=$(shasum -a 256 "$dockerfile" | awk '{print $1}' | cut -c1-12)
image="delu-pad-flatpak:$channel-x86_64-$df_hash"
docker image inspect "$image" >/dev/null 2>&1 \
  || die "packaging image $image missing (run scripts/linux-flatpak.sh once)"

echo "linux-flatpak-x86-proof: $bundle in a linux/amd64 container (Xvfb fallback-x11 launch)"
docker run --rm --platform linux/amd64 --privileged \
  -v "$bundle:/bundle.flatpak:ro" \
  -v "$outdir:/out" \
  -v delu-pad-flatpak-cache:/var/lib/flatpak \
  "$image" bash -euc '
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq && apt-get install -y -qq --no-install-recommends \
      xvfb x11-utils imagemagick dbus-daemon mesa-vulkan-drivers libvulkan1 >/dev/null
    flatpak remote-add --system --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user -y /bundle.flatpak
    flatpak info --user app.delu.pad
    Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > /out/xvfb.log 2>&1 &
    sleep 2
    export DISPLAY=:99
    DBUS_SESSION_BUS_ADDRESS=$(dbus-daemon --session --fork --print-address)
    export DBUS_SESSION_BUS_ADDRESS
    # flatpak run cannot create its sandbox here (nested-container seccomp,
    # same wall as packing); launch the installed binary itself under Xvfb.
    # Install correctness is already proved by flatpak install + info above.
    appbin=$(echo /root/.local/share/flatpak/app/app.delu.pad/current/active/files/bin/delu-pad-bin)
    mkdir -p /out/home
    rt=/var/lib/flatpak/runtime/org.freedesktop.Platform/x86_64/25.08/active/files
    # Runtime loader + libs together (the container libc is older than the
    # Platform runtime libc; mixing loaders fails with GLIBC_PRIVATE errors).
    HOME=/out/home LIBGL_ALWAYS_SOFTWARE=1 "$rt/lib64/ld-linux-x86-64.so.2" \
      --library-path "$rt/lib:$rt/lib/x86_64-linux-gnu:$rt/usr/lib" "$appbin" > /out/app.log 2>&1 &
    app_pid=$!
    window=0
    for _ in $(seq 1 40); do
      if xwininfo -root -tree 2>/dev/null | grep -q "Delupad"; then window=1; break; fi
      kill -0 "$app_pid" 2>/dev/null || break
      sleep 1
    done
    sleep 3
    import -window root /out/shot-x86-launch.png 2>/dev/null || true
    kill "$app_pid" 2>/dev/null || true
    wait "$app_pid" 2>/dev/null || true
    if [ "$window" != 1 ]; then echo "PROOF-FAIL no Delupad window"; tail -30 /out/app.log; exit 1; fi
    if grep -qiE "panicked at|PANIC " /out/app.log; then echo "PROOF-FAIL panic in app log"; tail -30 /out/app.log; exit 1; fi
    echo "PROOF-OK x86_64 bundle installed, launched under Xvfb, window mapped, no panic"
  ' 2>&1 | tee "$outdir/proof.log"
echo "linux-flatpak-x86-proof: log $outdir/proof.log, shot $outdir/shot-x86-launch.png"
