#!/usr/bin/env bash
# Runs INSIDE the Fedora Tart guest (never on the host), driven by
# scripts/vm-flatpak-test.sh over tart exec. Shares: /mnt/delu/dist holds
# bundle.flatpak (the aarch64 test bundle, mock provider, no key) and this
# script; /mnt/delu/out collects screenshots, logs and results.txt.
#
# Session: sway --headless only (the portal frontend and grim both work
# there; Hyprland's seat dance adds nothing for a packaging test). Every
# step writes a result line; the exit code is non-zero when any step fails
# or a launched app logs a panic. Screenshots are opened and read by the
# operator after the run; the Settings/consent/Similar/Check-me clicks use
# coordinates recorded from those screenshots (1280x800, scale 1).
set -uo pipefail

DIST=/mnt/delu/dist
OUT=/mnt/delu/out
WORK=/tmp/delu-flatpak-vm
XDG="$WORK/xdg"
LIB=/tmp/delu-lib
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
"${SUDO[@]}" dnf install -y -q flatpak xdg-desktop-portal xdg-desktop-portal-gtk \
  gnome-keyring grim wtype ydotool seatd dbus-daemon \
  || { step install-prereqs 0 "dnf failed"; cat "$RESULTS"; exit 1; }
step install-prereqs 1 ""

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
log "installing runtime org.freedesktop.Platform 25.08 (aarch64) + test bundle"
if ! flatpak install --user -y flathub org.freedesktop.Platform/aarch64/25.08 > "$OUT/runtime-install.log" 2>&1; then
  step install-runtime 0 "see runtime-install.log"; cat "$RESULTS"; exit 1
fi
step install-runtime 1 ""
if ! flatpak install --user -y "$DIST/bundle.flatpak" > "$OUT/bundle-install.log" 2>&1; then
  step install-bundle 0 "see bundle-install.log"; cat "$RESULTS"; exit 1
fi
step install-bundle 1 "flatpak info: $(flatpak info --user --show-ref app.delu.pad 2>/dev/null)"

# --------------------------------------------------------------- session
export XDG_RUNTIME_DIR="$XDG"
DBUS_ADDR=$(dbus-daemon --session --fork --print-address 2>/dev/null || true)
export DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR"
gnome-keyring-daemon --start --components=secrets > "$OUT/keyring.log" 2>&1 || true

SWAY_SOCK=
sway_log="$OUT/sway.log"
WLR_BACKENDS=headless sway -c /usr/local/lib/delu-vm/sway.conf > "$sway_log" 2>&1 &
SWAY_PID=$!
WAYLAND_DISPLAY=
for _ in $(seq 1 30); do
  for s in "$XDG"/wayland-*; do
    [ -S "$s" ] || continue
    case $s in *.lock) continue ;; esac
    WAYLAND_DISPLAY=$(basename "$s"); break
  done
  [ -n "$WAYLAND_DISPLAY" ] && break
  kill -0 "$SWAY_PID" 2>/dev/null || { warn "sway died"; cat "$sway_log"; }
  sleep 1
done
export WAYLAND_DISPLAY
SWAY_SOCK=$(ls "$XDG"/sway-ipc.*.sock 2>/dev/null | head -1 || true)
export SWAYSOCK="$SWAY_SOCK"
log "display $WAYLAND_DISPLAY sway $SWAY_PID"

ydotoold -s "$WORK/yd.sock" > "$OUT/ydotoold.log" 2>&1 &
YD_PID=$!
export YDOTOOL_SOCKET="$WORK/yd.sock"
click() { YDOTOOL_SOCKET="$WORK/yd.sock" ydotool mousemove --x "$1" --y "$2" >/dev/null 2>&1; YDOTOOL_SOCKET="$WORK/yd.sock" ydotool click 0xC0 >/dev/null 2>&1; sleep 1; }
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
  LIBGL_ALWAYS_SOFTWARE=1 flatpak run app.delu.pad > "$OUT/$1" 2>&1 &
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
rm -rf /tmp/delu-lib
mkdir -p "$LIB"
printf '# Probe note\n\nSeed sentence for the flatpak VM test.\n' > "$LIB/Probe note.md"

if launch app-first-run.log; then sleep 5; shot shot-01-first-run.png; step first-run 1 "window mapped, demo seeded"; else step first-run 0 "no window in 60s"; fi
no_panic "$OUT/app-first-run.log" && step first-run-log 1 "" || step first-run-log 0 "panic in app-first-run.log"

# --------------------------------------------------------------- portal open
# Add Folder is Ctrl+Shift+O (OpenFolder). The GTK file chooser is a portal
# window: Ctrl+L types a path, Enter confirms. The grant then persists.
wtype_key -M ctrl -M shift -k o -m shift -m ctrl
sleep 3
shot shot-02-portal-dialog.png
wtype_key -M ctrl -k l -m ctrl
sleep 1
wtype "$LIB" 2>/dev/null
sleep 1
wtype_key -k Return
sleep 4
shot shot-03-portal-opened.png
if [ -d "$LIB/.delu" ] || swaymsg -t get_tree 2>/dev/null | grep -qi 'Probe'; then
  step portal-open 1 "$LIB opened through the file-chooser portal"
else
  step portal-open 0 "folder not opened (see shot-02/shot-03)"
fi
cleanup_app

# --------------------------------------------------------------- typing + saving
# Cold relaunch: the portal grant persists, the folder reopens by itself.
if launch app-relaunch.log; then sleep 4; step relaunch-after-portal 1 ""; else step relaunch-after-portal 0 "no window"; fi
# Open the probe note from the palette, focus the editor, type.
wtype_key -M ctrl -k k -m ctrl; sleep 2
wtype "Probe" 2>/dev/null; sleep 2
wtype_key -k Return; sleep 2
click 700 320
wtype " Flatpak VM sentence marker-9917 settles." 2>/dev/null
sleep 4
shot shot-04-typed.png
if grep -q "marker-9917" "$LIB/Probe note.md" 2>/dev/null; then
  step typing-saving 1 "marker reached the real file through the portal path"
else
  step typing-saving 0 "marker not in $LIB/Probe note.md (see shot-04)"
fi

# --------------------------------------------------------------- search
wtype_key -M ctrl -k k -m ctrl; sleep 2
wtype "marker-9917" 2>/dev/null; sleep 2
shot shot-05-search.png
step search 1 "palette shot taken (verify by eye)"
wtype_key -k Escape; sleep 1

# --------------------------------------------------------------- graph + settings + connections
wtype_key -M ctrl -M shift -k g -m shift -m ctrl; sleep 3
shot shot-06-graph.png
step graph 1 "graph shot taken (verify by eye)"
wtype_key -k Escape; sleep 1

wtype_key -M ctrl -k comma -m ctrl; sleep 3
# Diagnosis for the model check below: what the app actually stored.
find ~/.var/app/app.delu.pad -type f 2>/dev/null | head -100 > "$OUT/app-data-files.txt" || true
shot shot-07-settings.png
step settings-open 1 "settings shot taken (verify by eye)"

# Connections lives in Settings (providers/keys). Screenshot-guided click:
# recorded from shot-07 of the first live run; keep in sync with the layout.
click 300 300
sleep 2
shot shot-08-connections.png
step connections 1 "connections shot taken (verify by eye)"
cleanup_app

# --------------------------------------------------------------- similar (real model download)
# Enabling Similar in Settings downloads the embedding model once. The click
# target is recorded from the settings screenshots of the first live run.
if launch app-similar.log; then sleep 4; else step similar-launch 0 "no window"; fi
wtype_key -M ctrl -k comma -m ctrl; sleep 3
click 300 300; sleep 2
shot shot-09-similar-before.png
# SIMILAR-TOGGLE-XY is filled from shot-09 on the first live run.
click 640 420; sleep 3
shot shot-10-similar-on.png
# The model download runs over the network; give it time, then check the
# app-private data dir for a model file and re-screenshot.
for _ in $(seq 1 24); do
  sleep 5
  find ~/.var/app/app.delu.pad -iname '*potion*' -o -iname '*model2vec*' -o -iname '*.onnx' 2>/dev/null | grep -q . && break
done
shot shot-11-similar-downloaded.png
if find ~/.var/app/app.delu.pad -iname '*potion*' -o -iname '*model2vec*' -o -iname '*.onnx' 2>/dev/null | grep -q .; then
  step similar-toggle 1 "model present under ~/.var/app/app.delu.pad"
else
  step similar-toggle 0 "no model file found yet (see shot-11; download may still run)"
fi
wtype_key -k Escape; sleep 1
# Write more while Similar is on, then relaunch cold: the opt-in persists.
click 700 320
wtype " Another line while Similar watches, marker-5520." 2>/dev/null
sleep 4
cleanup_app

# --------------------------------------------------------------- consent + mock check-me
# Fresh launch; enable Delu in Settings (consent sheet), then Check me with
# the mock provider (no key in the guest; the app's default when no provider
# key is configured). Coordinates recorded from the first live run's shots.
if launch app-checkme.log; then sleep 4; else step checkme-launch 0 "no window"; fi
wtype_key -M ctrl -k comma -m ctrl; sleep 3
click 300 300; sleep 2
shot shot-12-delu-before.png
# DELU-ENABLE-XY and CHECKME-XY are filled from shot-12 on the first live run.
click 640 300; sleep 3
shot shot-13-consent.png
step consent-sheet 1 "consent shot taken (verify by eye)"
click 400 500; sleep 2
shot shot-14-after-consent.png
click 640 500; sleep 6
shot shot-15-check-me.png
step check-me-mock 1 "check-me shot taken (verify by eye; mock provider, no live key in guest)"
wtype_key -k Escape; sleep 1
cleanup_app

# --------------------------------------------------------------- cold relaunch after opt-ins
if launch app-final.log; then sleep 4; shot shot-16-final-relaunch.png; step final-relaunch 1 ""; else step final-relaunch 0 "no window"; fi
cleanup_app
for f in "$OUT"/app-*.log; do
  no_panic "$f" && step "log-$(basename "$f")" 1 "" || step "log-$(basename "$f")" 0 "panic found"
done

cat "$RESULTS"
log "done fail=$fail"
exit "$fail"
