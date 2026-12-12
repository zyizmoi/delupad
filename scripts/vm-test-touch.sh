#!/usr/bin/env bash
# Host driver for the Linux touch probe (docs/plans/linux-touch.md):
# clones the Fedora golden, boots it headless with the dist/demo/out
# virtiofs shares, and runs scripts/vm/linux-touch-probe.sh in the guest
# (uinput touchscreen + tap/drag/hold/pinch under the autologin Hyprland
# session). Outputs land in target/vm-test/touch-<run>/out/. One VM at a
# time; the clone is always deleted. Mirrors scripts/vm-test.sh's helpers.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
delu_common=$(git -C "$root" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || true)
if [ -n "${delu_common:-}" ] && [ -d "$delu_common" ]; then
  export TART_HOME="${TART_HOME:-$(dirname "$delu_common")/target/vm/.tart}"
fi
command -v tart >/dev/null || { echo "vm-test-touch: tart is not on PATH" >&2; exit 1; }

ts=$(date +%Y%m%d-%H%M%S)
rundir="$root/target/vm-test/touch-$ts"
mkdir -p "$rundir/out"
cp "$here/vm/linux-touch-probe.sh" "$here/vm/uinput_touch.py" "$here/vm/uinput_pen.py" "$rundir/out/"

python3 "$root/platforms/web/demo_library.py" "$rundir/demo" --native >/dev/null \
  || { echo "vm-test-touch: demo staging failed" >&2; exit 1; }

# Only the newest non-personal arm64 tarball enters the guest, from a per-run folder: target/dist/linux
# can hold personal artefacts with a baked key.
tarball=
for f in "$root"/target/dist/linux/*aarch64*.tar.gz; do
  [ -f "$f" ] || continue
  case $f in *-personal-*) continue ;; esac
  if [ -z "$tarball" ] || [ "$f" -nt "$tarball" ]; then tarball=$f; fi
done
[ -n "$tarball" ] || { echo "vm-test-touch: no arm64 tarball in target/dist/linux (run scripts/linux-build.sh --arch aarch64 --profile test)" >&2; exit 1; }
mkdir -p "$rundir/dist"
cp "$tarball" "$rundir/dist/"

vm="delu-touch-$ts"
echo "vm-test-touch: clone delu-linux-base -> $vm (run dir $rundir)"
tart clone delu-linux-base "$vm" || exit 1
tart run --no-graphics \
  "--dir=dist:$rundir/dist:ro" \
  "--dir=demo:$rundir/demo:ro" \
  "--dir=out:$rundir/out" \
  "$vm" > "$rundir/tart-run.log" 2>&1 &
run_pid=$!
cleanup() {
  kill "$run_pid" 2>/dev/null || true
  tart stop "$vm" >/dev/null 2>&1 || true
  sleep 2
  tart delete "$vm" >/dev/null 2>&1 || true
}
trap cleanup EXIT

ok=0
for _ in $(seq 1 90); do
  tart exec "$vm" /bin/sh -c true >/dev/null 2>&1 && { ok=1; break; }
  sleep 2
done
[ "$ok" = 1 ] || { echo "vm-test-touch: guest exec never came up (see $rundir/tart-run.log)" >&2; exit 1; }

# The virtiofs bundle mounts lazily: mount it before reading the probe
# script from the out share (the probe's own mount then no-ops).
tart exec "$vm" /bin/sh -c \
  'sudo -n mkdir -p /mnt/delu && sudo -n mount -t virtiofs com.apple.virtio-fs.automount /mnt/delu || true; exec /bin/bash /mnt/delu/out/linux-touch-probe.sh' \
  2>&1 | tee "$rundir/probe.log"
code=${PIPESTATUS[0]}
echo "vm-test-touch: probe exit $code; shots and logs in $rundir/out"
exit "$code"
