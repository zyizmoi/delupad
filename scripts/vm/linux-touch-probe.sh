#!/usr/bin/env bash
# Runs INSIDE the Fedora Tart guest (never on the host), driven by hand over
# `tart exec` (see docs/plans/linux-touch.md). Boots no compositor of its
# own: it uses the golden's autologin Hyprland session (logind seat, libinput
# devices live), adds a uinput touchscreen (uinput_touch.py, same directory
# on the out share), launches the app from the dist share, injects tap /
# drag / hold / pinch, and screenshots each step into the out share.
set -uo pipefail

OUT=/mnt/delu/out
WORK=/tmp/delu-touch-probe
XDG=/run/user/$(id -u)
export XDG_RUNTIME_DIR=$XDG
log() { printf 'touch-probe: %s\n' "$*"; }
warn() { printf 'touch-probe: %s\n' "$*" >&2; }
if [ "$(id -u)" -eq 0 ]; then SUDO=(); else SUDO=(sudo -n); fi
run_priv() { "${SUDO[@]+"${SUDO[@]}"}" "$@"; }

mount_bundle() {
  run_priv mkdir -p "$1"
  mountpoint -q "$1" 2>/dev/null && return 0
  run_priv mount -t virtiofs com.apple.virtio-fs.automount "$1"
}

HYP_SIG=
hyprctl_cmd() {
  if [ -n "$HYP_SIG" ]; then hyprctl -i "$HYP_SIG" "$@"; else hyprctl "$@"; fi
}

wayland_socket_name() {
  local s newest='' newest_t=0 t
  for s in "$XDG"/wayland-*; do
    case $s in *.lock) continue ;; esac
    [ -S "$s" ] || continue
    t=$(stat -c %Y "$s" 2>/dev/null || echo 0)
    if [ "$t" -ge "$newest_t" ]; then newest_t=$t; newest=$s; fi
  done
  [ -n "$newest" ] && basename "$newest"
}

hypr_sig() {
  local d
  d=$(ls -dt "$XDG"/hypr/*/ 2>/dev/null | head -1)
  [ -n "$d" ] && basename "$d"
}

screenshot() { # <path>
  WAYLAND_DISPLAY=${APP_DISPLAY:-} grim "$1" 2>> "$OUT/grim.log"
}

wait_window() { # <pid> <seconds>
  local pid=$1 secs=$2 n=0
  while [ $n -lt "$secs" ]; do
    kill -0 "$pid" 2>/dev/null || { warn "app died waiting for window"; return 1; }
    hyprctl_cmd clients -j 2>/dev/null | grep -qi 'delu' && return 0
    sleep 1; n=$((n + 1))
  done
  warn "no window matched in ${secs}s (pid still alive)"
  return 1
}

mount_bundle /mnt/delu
DIST=/mnt/delu/dist
DEMO=/mnt/delu/demo
rm -rf "$WORK"; mkdir -p "$WORK/home" "$OUT"
cp -a "$DEMO"/. "$WORK/home"/ || { warn "demo copy failed"; exit 1; }

tarball=$(ls -t "$DIST"/*aarch64*.tar.gz 2>/dev/null | head -1)
[ -n "$tarball" ] || { warn "no aarch64 tarball in $DIST"; exit 1; }
mkdir -p "$WORK/app"
tar -xzf "$tarball" -C "$WORK/app"
appbin=$(echo "$WORK"/app/delu-pad-*/bin/delu-pad)
[ -x "$appbin" ] || { warn "delu-pad binary missing after untar"; exit 1; }
log "app: $appbin ($(basename "$tarball"))"

icd=$(ls /usr/share/vulkan/icd.d/*lvp*.json 2>/dev/null | head -1)
export VK_ICD_FILENAMES=${icd:-}

# Autologin Hyprland on tty1 (the golden's provisioned session).
n=0
while [ $n -lt 30 ]; do
  HYP_SIG=$(hypr_sig || true)
  if [ -n "$HYP_SIG" ] && hyprctl_cmd version >/dev/null 2>&1; then break; fi
  HYP_SIG=''
  sleep 1; n=$((n + 1))
done
[ -n "$HYP_SIG" ] || { warn "no autologin Hyprland answering"; hyprctl_cmd devices > "$OUT/hypr-devices.txt" 2>&1; exit 1; }
APP_DISPLAY=$(wayland_socket_name || true)
log "hyprland sig=$HYP_SIG display=${APP_DISPLAY:-none}"
hyprctl_cmd monitors -j > "$OUT/monitors.json" 2>/dev/null || true

# Virtual touchscreen (uinput). Commands go through a fifo; the python side
# prints ready/done lines to its log.
rm -f "$WORK/cmd.fifo"; mkfifo "$WORK/cmd.fifo"
run_priv cp "$OUT/uinput_touch.py" "$WORK/uinput_touch.py"
run_priv python3 "$WORK/uinput_touch.py" < "$WORK/cmd.fifo" > "$OUT/uinput.log" 2>&1 &
py_pid=$!
# Hold the fifo's write end open for the whole probe: closing it between
# commands reads as EOF to the python side, which would exit (and the
# next send would block forever with no reader).
exec 3> "$WORK/cmd.fifo"
sleep 3
hyprctl_cmd devices -j > "$OUT/hypr-devices.json" 2>/dev/null || true
log "devices: $(hyprctl_cmd devices 2>/dev/null | grep -i -A2 -B2 touch | head -5)"

DELU_HOME="$WORK/home" LIBGL_ALWAYS_SOFTWARE=1 WAYLAND_DISPLAY=$APP_DISPLAY \
  "$appbin" > "$OUT/app.log" 2>&1 &
app_pid=$!
if wait_window "$app_pid" 60; then sleep 3; else warn "window wait failed; continuing"; sleep 3; fi
hyprctl_cmd clients -j > "$OUT/clients.json" 2>/dev/null || true
screenshot "$OUT/shot-00-home.png"
log "shot-00-home colours=$(identify -format '%k' "$OUT/shot-00-home.png" 2>/dev/null)"

send() { echo "$1" >&3; log "sent: $1"; }

send "tap 180 220"; sleep 2; screenshot "$OUT/shot-01-tap.png"
send "drag 640 620 640 240"; sleep 2; screenshot "$OUT/shot-02-drag.png"
send "hold 640 420 1200"; sleep 2; screenshot "$OUT/shot-03-hold.png"
send "pinch 640 400 40 150"; sleep 2; screenshot "$OUT/shot-04-pinch-text.png"
# The Graph is the one place touch pinch may zoom (design-notes 11.6):
# open it with the keyboard path and pinch the canvas.
WAYLAND_DISPLAY=$APP_DISPLAY wtype -M ctrl -M shift -k g -m shift -m ctrl 2>/dev/null || true
sleep 3; screenshot "$OUT/shot-05-graph.png"
send "pinch 640 400 40 170"; sleep 2; screenshot "$OUT/shot-06-graph-pinch.png"
send "quit"
wait "$py_pid" 2>/dev/null || true

# --- Pen phase (0159 linux-pen): fresh launch, uinput pen as a tablet tool.
kill "$app_pid" 2>/dev/null; sleep 2; kill -9 "$app_pid" 2>/dev/null; true
rm -f "$WORK/pen.fifo"; mkfifo "$WORK/pen.fifo"
run_priv cp "$OUT/uinput_pen.py" "$WORK/uinput_pen.py"
run_priv python3 "$WORK/uinput_pen.py" < "$WORK/pen.fifo" > "$OUT/uinput-pen.log" 2>&1 &
exec 4> "$WORK/pen.fifo"
sleep 3
hyprctl_cmd devices -j > "$OUT/hypr-devices-pen.json" 2>/dev/null || true
log "devices(pen): $(hyprctl_cmd devices 2>/dev/null | grep -i -A2 -B2 'pen\|tablet' | head -8)"

DELU_HOME="$WORK/home" LIBGL_ALWAYS_SOFTWARE=1 WAYLAND_DISPLAY=$APP_DISPLAY \
  "$appbin" > "$OUT/app-pen.log" 2>&1 &
app_pid=$!
if wait_window "$app_pid" 60; then sleep 3; else warn "pen-phase window wait failed; continuing"; sleep 3; fi
WAYLAND_DISPLAY=$APP_DISPLAY wtype -k Escape 2>/dev/null || true
sleep 1
WAYLAND_DISPLAY=$APP_DISPLAY wtype -k Escape 2>/dev/null || true
sleep 2
screenshot "$OUT/shot-07-pen-home.png"

sendp() { echo "$1" >&4; log "sent pen: $1"; }

# Pen coords compensate the VM tablet mapping's (-2,-48) offset (measured
# in the app log): aim +2/+48 so events land on the intended pixels.
sendp "hover 182 282"; sleep 2; screenshot "$OUT/shot-08-pen-hover.png"
sendp "tip 182 282"; sleep 2; screenshot "$OUT/shot-09-pen-tap.png"
sendp "barrel 642 448"; sleep 2; screenshot "$OUT/shot-10-pen-barrel.png"
WAYLAND_DISPLAY=$APP_DISPLAY wtype -k Escape 2>/dev/null || true
sleep 1; screenshot "$OUT/shot-11-pen-closed.png"
sendp "eraser 642 448"; sleep 2; screenshot "$OUT/shot-12-pen-eraser.png"
sendp "tipdown 642 398"; sleep 1
sendp "move 642 498"; sleep 1
sendp "tipup"; sleep 2; screenshot "$OUT/shot-13-pen-drag.png"
sendp "out"
sendp "quit"

kill "$app_pid" 2>/dev/null; sleep 1; kill -9 "$app_pid" 2>/dev/null; true
cat "$OUT/uinput.log" >> "$OUT/probe.log" 2>/dev/null || true
md5sum "$OUT"/shot-*.png > "$OUT/shot-md5.txt" 2>/dev/null || true
log "shots:"
cat "$OUT/shot-md5.txt" 2>/dev/null
log "probe done"
