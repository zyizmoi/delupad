#!/usr/bin/env bash
# Runs INSIDE the Fedora Tart guest (never on the host), driven by
# scripts/vm-flatpak-test.sh over tart exec. Shares: /mnt/delu/dist holds
# bundle.flatpak (the aarch64 test bundle, no provider connected, no key) and this
# script; /mnt/delu/out collects screenshots, logs and results.txt.
#
# Session: sway --headless only (the portal frontend and grim both work
# there; Hyprland's seat dance adds nothing for a packaging test). Every
# step writes a result line; the exit code is non-zero when any step fails
# or a launched app logs a panic. Smoke scope (owner, 11 Dec): install,
# launch, open a folder through the portal, type and save, cold relaunch,
# panic-free logs. Screenshots are opened and read by the operator after
# the run.
set -uo pipefail

DIST=/mnt/delu/dist
OUT=/mnt/delu/out
WORK=/tmp/delu-flatpak-vm
XDG="$WORK/xdg"
LIB="$HOME/delu-lib"
mkdir -p "$OUT" "$WORK" "$XDG"
chmod 700 "$XDG"
RESULTS="$OUT/results.txt"
: > "$RESULTS"
fail=0

step() { # <name> <ok 0|1> <detail>
  if [ "$2" = 1 ]; then echo "PASS $1 $3" >> "$RESULTS"; else echo "FAIL $1 $3" >> "$RESULTS"; fail=1; fi
  echo "guest: step $1 ok=$2 $3"
}
log() { echo "linux-flatpak-guest: $*"; }
warn() { echo "linux-flatpak-guest: $*" >&2; }
SUDO=(); [ "$(id -u)" -ne 0 ] && SUDO=(sudo -n)

# --------------------------------------------------------------- prereqs
log "installing flatpak, portals and keyring in the guest clone"
${SUDO[@]+"${SUDO[@]}"} dnf install -y -q flatpak xdg-desktop-portal xdg-desktop-portal-gtk \
  gnome-keyring grim wtype ydotool seatd dbus-daemon tesseract desktop-file-utils \
  || { step install-prereqs 0 "dnf failed"; cat "$RESULTS"; exit 1; }
step install-prereqs 1 ""

# System installs: a --user-only guest has no /var/lib/flatpak/repo and
# flatpak run dies opening it; system-wide is the desktop-normal path here.
${SUDO[@]+"${SUDO[@]}"} flatpak remote-add --system --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
log "installing runtime org.freedesktop.Platform 25.08 (aarch64) + test bundle"
if ! ${SUDO[@]+"${SUDO[@]}"} flatpak install --system -y flathub org.freedesktop.Platform/aarch64/25.08 > "$OUT/runtime-install.log" 2>&1; then
  step install-runtime 0 "see runtime-install.log"; cat "$RESULTS"; exit 1
fi
step install-runtime 1 ""
if ! ${SUDO[@]+"${SUDO[@]}"} flatpak install --system -y "$DIST/bundle.flatpak" > "$OUT/bundle-install.log" 2>&1; then
  step install-bundle 0 "see bundle-install.log"; cat "$RESULTS"; exit 1
fi
step install-bundle 1 "flatpak info: $(flatpak info --show-ref app.delu.pad 2>/dev/null)"

# Exported desktop entry + icons after a --user install (the Surface path):
# ~/.local/share/flatpak/exports/share/applications/app.delu.pad.desktop
# must exist, validate, and carry exported icons.
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo >/dev/null 2>&1 || true
flatpak install --user -y "$DIST/bundle.flatpak" > "$OUT/bundle-install-user.log" 2>&1 || true
exp="$HOME/.local/share/flatpak/exports/share/applications/app.delu.pad.desktop"
if [ -f "$exp" ]; then
  step exports-desktop 1 "$exp"
  if desktop-file-validate "$exp" > "$OUT/desktop-validate.log" 2>&1; then step desktop-validate 1 ""; else step desktop-validate 0 "see desktop-validate.log"; cat "$OUT/desktop-validate.log"; fi
  cp "$exp" "$OUT/exported-app.delu.pad.desktop" || true
else
  step exports-desktop 0 "missing $exp"
fi
icon_count=$(ls "$HOME"/.local/share/flatpak/exports/share/icons/hicolor/*/apps/app.delu.pad.png 2>/dev/null | wc -l)
if [ "$icon_count" -ge 1 ]; then step exports-icons 1 "$icon_count icon sizes exported"; else step exports-icons 0 "no exported app.delu.pad.png icons"; fi
ls -R "$HOME/.local/share/flatpak/exports/share" > "$OUT/exports-tree.txt" 2>&1 || true

# --------------------------------------------------------------- session
# Sway first (pixman headless recipe from scripts/vm/linux-guest.sh), then
# the D-Bus session and portal/keyring services inherit WAYLAND_DISPLAY.
export XDG_RUNTIME_DIR="$XDG"
SWAY_SOCK=
sway_log="$OUT/sway.log"
rm -f "$XDG"/sway-ipc.* 2>/dev/null || true
env -u LIBGL_ALWAYS_SOFTWARE WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
  sway -c /usr/local/lib/delu-vm/sway.conf > "$sway_log" 2>&1 &
SWAY_PID=$!
WAYLAND_DISPLAY=
for _ in $(seq 1 30); do
  SWAY_SOCK=$(ls "$XDG"/sway-ipc.*.sock 2>/dev/null | head -1 || true)
  [ -n "$SWAY_SOCK" ] && break
  kill -0 "$SWAY_PID" 2>/dev/null || { warn "sway died"; cat "$sway_log"; break; }
  sleep 1
done
export SWAYSOCK="$SWAY_SOCK"
for _ in $(seq 1 15); do
  for s in "$XDG"/wayland-*; do
    [ -S "$s" ] || continue
    case $s in *.lock) continue ;; esac
    WAYLAND_DISPLAY=$(basename "$s"); break
  done
  [ -n "$WAYLAND_DISPLAY" ] && break
  sleep 1
done
export WAYLAND_DISPLAY
DBUS_ADDR=$(dbus-daemon --session --fork --print-address 2>/dev/null || true)
export DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR"
gnome-keyring-daemon --start --components=secrets > "$OUT/keyring.log" 2>&1 || true
# Portal frontend up front (activation races were flaky in this session).
/usr/libexec/xdg-desktop-portal > "$OUT/xdg-portal.log" 2>&1 &
sleep 2
log "display $WAYLAND_DISPLAY sway $SWAY_PID sock $SWAY_SOCK"

ydotoold -s "$WORK/yd.sock" > "$OUT/ydotoold.log" 2>&1 &
export YDOTOOL_SOCKET="$WORK/yd.sock"
# Reset the pointer to (0,0): a huge relative move clamps at the corner
# whatever the start position was, making tracked-relative moves exact.
YDOTOOL_SOCKET="$WORK/yd.sock" ydotool mousemove --x -100000 --y -100000 >/dev/null 2>&1 || true
# Tracked-relative moves: ydotool --absolute takes normalized coordinates in
# this build (clicks landed in a corner); relative deltas from tracked
# position are exact, starting from the pointer's (0,0) sway start.
MPX=0; MPY=0
moveto() { YDOTOOL_SOCKET="$WORK/yd.sock" ydotool mousemove --x $(($1 - MPX)) --y $(($2 - MPY)) >/dev/null 2>&1; MPX=$1; MPY=$2; }
click() { moveto "$1" "$2"; YDOTOOL_SOCKET="$WORK/yd.sock" ydotool click 0xC0 >/dev/null 2>&1; sleep 1; }
dblclick() { moveto "$1" "$2"; YDOTOOL_SOCKET="$WORK/yd.sock" ydotool click 0xC0 >/dev/null 2>&1; sleep 0.2; YDOTOOL_SOCKET="$WORK/yd.sock" ydotool click 0xC0 >/dev/null 2>&1; sleep 2; }
shot() { grim "$OUT/$1" 2>> "$OUT/grim.log" && log "shot $1"; }
wtype_key() { wtype "$@" 2>/dev/null; }

cleanup_app() {
  [ -n "${APP_PID:-}" ] || return 0
  kill "$APP_PID" 2>/dev/null || true
  wait "$APP_PID" 2>/dev/null || true
  APP_PID=
}
trap cleanup_app EXIT

launch() { # <logname>
  flatpak run --env=LIBGL_ALWAYS_SOFTWARE=1 app.delu.pad > "$OUT/$1" 2>&1 &
  APP_PID=$!
  local n=0
  while [ $n -lt 60 ]; do
    swaymsg -t get_tree 2>/dev/null | grep -qi 'delu' && return 0
    kill -0 "$APP_PID" 2>/dev/null || return 1
    sleep 1; n=$((n + 1))
  done
  return 1
}
no_panic() { ! grep -qiE 'panicked at|PANIC ' "$1" 2>/dev/null; }

# --------------------------------------------------------------- first run
# No DELU_HOME: a true first launch. The Demo library seeds into the app's
# private home; the window opens on its first note.
rm -rf "$LIB"
mkdir -p "$LIB"
printf '# Probe note\n\nSeed sentence for the flatpak VM test.\n' > "$LIB/Probe note.md"

if launch app-first-run.log; then sleep 5; shot shot-01-first-run.png; step first-run 1 "window mapped, demo seeded"; else step first-run 0 "no window in 60s"; fi
no_panic "$OUT/app-first-run.log" && step first-run-log 1 "" || step first-run-log 0 "panic in app-first-run.log"

# --------------------------------------------------------------- portal open
# Escape first (ends the tour when it holds focus). Add Folder is
# Ctrl+Shift+O (OpenFolder); the grant then persists across launches.
wtype_key -k Escape
sleep 2
shot shot-02-tour-dismissed.png
# Settle, then prove keys reach the app (palette probe) before the pick:
# a portal request fired too early after launch was rejected silently in
# earlier runs (no dialog, no toast in shots).
sleep 8
wtype_key -M ctrl -k k -m ctrl
sleep 2
shot shot-02b-palette-probe.png
wtype_key -k Escape
sleep 1
gdbus call --session --dest org.freedesktop.portal.Desktop \
  --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.DBus.Properties.GetAll org.freedesktop.portal.FileChooser \
  > "$OUT/portal-probe.log" 2>&1 || true
dlg_seen=0
for attempt in 1 2; do
  [ "$attempt" = 1 ] || wtype_key -M ctrl -M shift -k o -m shift -m ctrl
  for _ in $(seq 1 45); do
    sleep 1
    tree=$(swaymsg -t get_tree 2>/dev/null || true)
    printf '%s' "$tree" | grep -o '"name": "[^"]*"' >> "$OUT/tree-names.log" || true
    if printf '%s' "$tree" | grep -qiE 'open folder|add to sidebar'; then dlg_seen=1; break; fi
  done
  [ "$dlg_seen" = 1 ] && break
  warn "portal dialog not seen (attempt $attempt)"
done
log "portal dialog seen=$dlg_seen"
shot shot-03-portal-dialog.png
sleep 3
if [ "$dlg_seen" = 1 ]; then
# The chooser opens maximized on Recent and typing a path goes to its search
# (observed: "No Results Found"), so drive it like a user: Home place, open
# delu-lib, Add to Sidebar. Targets are fractions of the dialog rect
# measured from shot-03 of the previous run; the folder row is found by OCR.
dlg=$(swaymsg -t get_tree 2>/dev/null | python3 -c '
import json, sys
def walk(n):
    if "Open Folder" in (n.get("name") or ""):
        r = n["rect"]; print(r["x"], r["y"], r["width"], r["height"]); sys.exit(0)
    for c in n.get("nodes", []) + n.get("floating_nodes", []):
        walk(c)
walk(json.load(sys.stdin))' 2>/dev/null || true)
set -- $dlg
dx=${1:-30}; dy=${2:-3}; dw=${3:-1202}; dh=${4:-795}
log "dialog rect $dx $dy $dw $dh"
click $((dx + dw * 79 / 1000)) $((dy + dh * 135 / 1000))
sleep 2
shot shot-04-home-list.png
tesseract "$OUT/shot-04-home-list.png" stdout tsv 2>/dev/null \
  | awk -F '\t' '$12 ~ /delu/ { printf "%d %d\n", $7 + $9 / 2, $8 + $10 / 2; exit }' \
  > "$WORK/ocr-xy.txt" || true
read -r ox oy < "$WORK/ocr-xy.txt" || true
if [ -n "${ox:-}" ] && [ -n "${oy:-}" ]; then
  log "delu-lib row at $ox $oy"
  dblclick "$ox" "$oy"
  sleep 1
  shot shot-05-in-folder.png
  click $((dx + dw * 928 / 1000)) $((dy + dh * 28 / 1000))
else
  warn "OCR found no delu-lib row (see shot-04-home-list.png)"
fi
fi
sleep 5
shot shot-06-portal-opened.png
portal_ok=0
if [ -d "$LIB/.delu" ] || swaymsg -t get_tree 2>/dev/null | grep -qi 'Probe'; then
  portal_ok=1
  step portal-open 1 "$LIB opened through the file-chooser portal"
else
  step portal-open 0 "folder not opened (see shot-03..06)"
fi
cleanup_app

# --------------------------------------------------------------- typing + saving
if [ "$portal_ok" = 1 ]; then
  # Cold relaunch: the portal grant persists, the folder reopens by itself.
  if launch app-relaunch.log; then sleep 4; step relaunch-after-portal 1 ""; else step relaunch-after-portal 0 "no window"; fi
  # Open the probe note from the palette, focus the editor, type.
  wtype_key -M ctrl -k k -m ctrl; sleep 2
  wtype "Probe" 2>/dev/null; sleep 2
  wtype_key -k Return; sleep 2
else
  step relaunch-after-portal 0 "portal grant not proved; demo-library fallback"
  if launch app-relaunch.log; then sleep 6; step folder-access-fallback 1 "relaunched into seeded Demo library (sandbox private data, NOT portal folder)"; else step folder-access-fallback 0 "fallback launch failed"; fi
  wtype_key -k Escape; sleep 1
fi
# The tour traps plain keys while visible (Escape only works when it holds
# focus); click Skip tour (OCR point, then the measured (364,412) center
# from run 11's shot) and verify it is gone before typing.
shot shot-04a-before-type.png
tesseract "$OUT/shot-04a-before-type.png" stdout tsv 2>/dev/null \
  | awk -F '\t' '$12 ~ /Skip/ { printf "%d %d\n", $7 + $9 / 2, $8 + $10 / 2; exit }' \
  > "$WORK/skip-xy.txt" || true
read -r sx sy < "$WORK/skip-xy.txt" || true
for round in 1 2 3; do
  if [ -n "${sx:-}" ] && [ -n "${sy:-}" ]; then log "Skip tour OCR at $sx $sy (round $round)"; click "$sx" "$sy"; sleep 1; fi
  wtype_key -k Escape; sleep 1
  click 364 412; sleep 1
  wtype_key -k Escape; sleep 1
  shot "shot-04skip-$round.png"
  if ! tesseract "$OUT/shot-04skip-$round.png" stdout 2>/dev/null | grep -qi "Skip tour"; then log "tour gone after round $round"; break; fi
  log "tour still up after round $round"
done
# Close any palette the earlier probe/seek clicks opened, focus the editor
# body, and confirm via OCR before typing (typing into the palette was the
# run-12 failure: marker never reached the note).
wtype_key -k Escape; sleep 1
click 800 400; sleep 1
shot shot-04c-editor-focus.png
if tesseract "$OUT/shot-04c-editor-focus.png" stdout 2>/dev/null | grep -qiE "quick switcher|Commands"; then
  log "palette still open; Escape + refocus"
  wtype_key -k Escape; sleep 1; click 800 400; sleep 1
fi
wtype " Flatpak VM sentence marker-9917 settles." 2>/dev/null
sleep 9
shot shot-04-typed.png
find / -maxdepth 10 -name 'Start here.md' 2>/dev/null | head -3 > "$OUT/demo-note-path.txt" || true
ls -la ~/.var/app/app.delu.pad/ >> "$OUT/demo-note-path.txt" 2>&1 || true
if grep -q "marker-9917" "$LIB/Probe note.md" 2>/dev/null; then
  step typing-saving 1 "marker reached the real probe file on disk"
elif grep -rl --include='*.md' "marker-9917" ~ 2>/dev/null | grep -q .; then
  step typing-saving 1 "marker reached the seeded Demo note in sandbox private data (portal folder save unverified)"
else
  step typing-saving 0 "marker in neither probe file nor seeded Demo note (see shot-04)"
fi

# --------------------------------------------------------------- cold relaunch (smoke)
cleanup_app
if launch app-final.log; then sleep 4; shot shot-05-final-relaunch.png; step final-relaunch 1 ""; else step final-relaunch 0 "no window"; fi
cleanup_app
for f in "$OUT"/app-*.log; do
  no_panic "$f" && step "log-$(basename "$f")" 1 "" || step "log-$(basename "$f")" 0 "panic found"
done

cat "$RESULTS"
log "done fail=$fail"
exit "$fail"
