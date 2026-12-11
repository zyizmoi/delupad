#!/usr/bin/env bash
# Headless Tart VM test of the Flatpak bundle (aarch64 test bundle, mock AI):
# clones the Fedora 42 golden, installs the bundle with flatpak --user inside
# the guest, and drives every user path under sway headless (first run,
# portal folder open, typing/saving, search, Graph, Connections, Settings,
# the AI consent sheet, Similar with the real model download, Check me with
# the mock provider, cold relaunch). Screenshots and logs land in
# target/vm-test/flatpak-<timestamp>/out; cited shots are copied to
# ~/Documents/repos/delu-pad/internal-notes/flatpak/.
#
# The personal (key-bearing) bundle never enters a guest: only the
# non-personal test bundle from scripts/linux-flatpak.sh --test-arm64 does.
# One VM at a time (the clone is deleted after the run).
#
#   scripts/vm-flatpak-test.sh              build test bundle if missing, run the VM test
#   scripts/vm-flatpak-test.sh --no-build   reuse the newest test bundle in target/dist/linux
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd)
export PATH="$HOME/.cargo/bin:$PATH"
delu_common=$(git -C "$root" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || true)
delu_main=''
[ -n "$delu_common" ] && delu_main=$(dirname "$delu_common")
if [ -n "$delu_main" ] && [ -d "$delu_main" ]; then
  default_tart_home="$delu_main/target/vm/.tart"
else
  default_tart_home="$root/target/vm/.tart"
fi
export TART_HOME="${TART_HOME:-$default_tart_home}"
LINUX_BASE=delu-linux-base
SHOTS_DIR=~/Documents/repos/delu-pad/internal-notes/flatpak
WAIT_S=${DELU_VM_WAIT_S:-240}

die() { echo "vm-flatpak-test: $*" >&2; exit 1; }
info() { echo "vm-flatpak-test: $*"; }

build=1
[ "${1:-}" = "--no-build" ] && build=0
case "${1:-}" in '' | --no-build) ;; *) die "unknown argument: $1" ;; esac

command -v tart >/dev/null 2>&1 || die "tart is not on PATH (brew install openai/tools/tart)"
info "tart $(tart --version)  TART_HOME=$TART_HOME"

vm_exists() { tart list 2>/dev/null | awk '{print $2}' | grep -qx "$1"; }
vm_exists "$LINUX_BASE" || die "no golden $LINUX_BASE (run: scripts/vm-test.sh provision linux)"

have=$(df -Pk "$root" | awk 'NR==2 { printf "%d", $4/1048576 }')
[ "$have" -ge 18 ] || die "not enough disk: ${have}G free, need >= 18G (clone + runtime download)"
info "disk: ${have}G free"

if [ "$build" = 1 ]; then
  info "building aarch64 test bundle (scripts/linux-flatpak.sh --test-arm64)"
  "$root/scripts/linux-flatpak.sh" --test-arm64
fi
bundle=$(ls -t "$root"/target/dist/linux/*test-aarch64.flatpak 2>/dev/null | head -1 || true)
[ -n "$bundle" ] && [ -f "$bundle" ] || die "no test bundle under target/dist/linux (run scripts/linux-flatpak.sh --test-arm64)"
info "bundle: $bundle"

run_id="flatpak-$(date +%Y%m%d-%H%M%S)"
rundir="$root/target/vm-test/$run_id"
distdir="$rundir/dist"
mkdir -p "$rundir/out" "$distdir"
cp "$bundle" "$distdir/bundle.flatpak"
cp "$root/scripts/vm/linux-flatpak-guest.sh" "$distdir/linux-flatpak-guest.sh"
chmod +x "$distdir/linux-flatpak-guest.sh"

WORK_VM="delu-flatpak-$(date +%Y%m%d-%H%M%S)-$$"
RUN_PID=
cleanup() {
  if [ -n "$RUN_PID" ]; then kill "$RUN_PID" 2>/dev/null || true; wait "$RUN_PID" 2>/dev/null || true; RUN_PID=; fi
  tart stop "$WORK_VM" >/dev/null 2>&1 || true
  if vm_exists "$WORK_VM"; then tart delete "$WORK_VM" >/dev/null 2>&1 || echo "vm-flatpak-test: could not delete clone $WORK_VM (tart delete it by hand)" >&2; fi
}
trap cleanup EXIT

info "clone $LINUX_BASE -> $WORK_VM"
tart clone "$LINUX_BASE" "$WORK_VM"
info "starting $WORK_VM headless (log $rundir/tart-run.log)"
tart run --no-graphics --dir="dist:$distdir:ro" --dir="out:$rundir/out" "$WORK_VM" > "$rundir/tart-run.log" 2>&1 &
RUN_PID=$!

n=0
while [ $n -lt $((WAIT_S / 2)) ]; do
  kill -0 "$RUN_PID" 2>/dev/null || die "tart run exited early (see $rundir/tart-run.log)"
  if tart exec "$WORK_VM" /bin/sh -c true >/dev/null 2>&1; then info "guest exec is up"; break; fi
  sleep 2; n=$((n + 1))
done
[ $n -lt $((WAIT_S / 2)) ] || die "guest agent did not answer tart exec within ${WAIT_S}s"

code=0
set +e
tart exec "$WORK_VM" sudo mkdir -p /mnt/delu >/dev/null 2>&1
tart exec "$WORK_VM" sudo mount -t virtiofs com.apple.virtio-fs.automount /mnt/delu >/dev/null 2>&1
tart exec "$WORK_VM" /bin/bash /mnt/delu/dist/linux-flatpak-guest.sh 2>&1 | tee "$rundir/guest-run.log"
code=${PIPESTATUS[0]}
set -e

info "run dir: $rundir"
[ -f "$rundir/out/results.txt" ] && cat "$rundir/out/results.txt" || true

# Near-blank screenshot guard: ImageMagick on the host counts colours.
if command -v identify >/dev/null 2>&1; then
  for p in "$rundir"/out/shot-*.png; do
    [ -f "$p" ] || continue
    c=$(identify -format '%k' "$p" 2>/dev/null || echo 0)
    info "shot $(basename "$p") colours=$c"
    [ "${c:-0}" -gt 40 ] || { echo "vm-flatpak-test: shot near-blank: $p" >&2; code=1; }
  done
fi

mkdir -p "$SHOTS_DIR"
cp "$rundir"/out/shot-*.png "$SHOTS_DIR"/ 2>/dev/null || true
info "screenshots copied to $SHOTS_DIR"
cleanup
trap - EXIT
exit "$code"
