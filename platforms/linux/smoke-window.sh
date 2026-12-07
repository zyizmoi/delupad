#!/usr/bin/env bash
# Runs one packaged binary on a private Xvfb display and asserts that a real top-level window is
# mapped and that the app did not panic. Used by the release smoke and the distro matrix; unlike the
# built-in self-test this needs no fonts, clipboard or key-event plumbing inside a bare container.
#
#   smoke-window.sh <binary> <label>
set -euo pipefail

binary=${1:?usage: smoke-window.sh <binary> <label>}
label=${2:?usage: smoke-window.sh <binary> <label>}
[ -x "$binary" ] || { echo "smoke-window: $binary is not executable" >&2; exit 1; }

work=$(mktemp -d)
xvfb_pid=
app_pid=
cleanup() {
  if [ -n "$app_pid" ]; then kill "$app_pid" 2>/dev/null || true; wait "$app_pid" 2>/dev/null || true; fi
  if [ -n "$xvfb_pid" ]; then kill "$xvfb_pid" 2>/dev/null || true; wait "$xvfb_pid" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT

Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$work/xvfb.log" 2>&1 &
xvfb_pid=$!
ready=0
for _ in 1 2 3 4 5 6 7 8 9 10; do
  if [ -S /tmp/.X11-unix/X99 ]; then ready=1; break; fi
  sleep 0.2
done
if [ "$ready" -ne 1 ]; then
  echo "smoke-window: Xvfb did not start" >&2
  tail -n 20 "$work/xvfb.log" >&2
  exit 1
fi

export DISPLAY=:99
export DELU_HOME="$work/home"
mkdir -p "$DELU_HOME"
log="$work/app.log"
"$binary" > "$log" 2>&1 &
app_pid=$!

window=0
for _ in $(seq 1 40); do
  if xwininfo -root -tree 2>/dev/null | grep -q 'Delu Pad'; then window=1; break; fi
  if ! kill -0 "$app_pid" 2>/dev/null; then break; fi
  sleep 0.5
done
# End the bounded run before inspecting the log, as timeout(1) did before.
kill "$app_pid" 2>/dev/null || true
wait "$app_pid" 2>/dev/null || true
app_pid=

if [ "$window" -ne 1 ]; then
  echo "smoke-window: $label mapped no Delu Pad window" >&2
  tail -n 40 "$log" >&2
  exit 1
fi
if grep -qiE 'panicked at|PANIC ' "$log"; then
  echo "smoke-window: $label panicked" >&2
  tail -n 40 "$log" >&2
  exit 1
fi
echo "smoke-window: $label mapped a Delu Pad window and logged no panic"
