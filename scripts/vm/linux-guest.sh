#!/usr/bin/env bash
# Runs INSIDE the Fedora Tart guest (never on the host). Installed to
# /usr/local/lib/delu-vm/linux-guest.sh by `provision`; `run-all` is driven by
# scripts/vm-test.sh over `tart exec`. Shares appear at /mnt/delu/{dist,demo,out}
# (run) and /mnt/delu-provision (provision).
#
#   linux-guest.sh provision
#   linux-guest.sh run-all <hyprland|sway|x11> <shots 0|1>
#
# Session order is the task's: Hyprland headless first (direct DRM/headless,
# then seatd, then nested under a headless sway), sway --headless next, Xvfb
# only when asked for. Screenshots are grim's (Wayland) or ImageMagick import
# (X11): the in-app devtools `shot` capture is macOS-only in-tree.
set -uo pipefail

LIB=/usr/local/lib/delu-vm
WORK=/tmp/delu-vm-run
XDG="$WORK/xdg"
OUT=/mnt/delu/out
log() { printf 'linux-guest: %s\n' "$*"; }
warn() { printf 'linux-guest: %s\n' "$*" >&2; }

if [ "$(id -u)" -eq 0 ]; then SUDO=(); else SUDO=(sudo -n); fi
run_priv() { "${SUDO[@]+"${SUDO[@]}"}" "$@"; }

mount_bundle() { # <mountpoint>: the virtiofs automount bundle (named shares are subdirs)
  local mp=$1
  run_priv mkdir -p "$mp"
  mountpoint -q "$mp" 2>/dev/null && return 0
  run_priv mount -t virtiofs com.apple.virtio-fs.automount "$mp"
}

share_dir() { # <bundle-mountpoint> <name>
  printf '%s/%s' "$1" "$2"
}


# ---------------------------------------------------------------- provision
provision() {
  mount_bundle /mnt/delu-provision
  local stage
  stage=$(share_dir /mnt/delu-provision provision)
  [ -d "$stage" ] || stage=/mnt/delu-provision
  log "provision stage: $stage"
  export DEBIAN_FRONTEND=noninteractive
  # Fedora 42 names (probed in the guest): ImageMagick is capitalised,
  # libwayland-client replaces `wayland`, and there is no xorg-x11-apps
  # (xwininfo is optional in wait_window; import covers X11 shots).
  run_priv dnf install -y \
    hyprland sway grim wtype ydotool wl-clipboard seatd dbus-daemon \
    mesa-vulkan-drivers mesa-dri-drivers vulkan-tools \
    xorg-x11-server-Xvfb xdotool ImageMagick \
    fontconfig freetype dejavu-sans-fonts \
    google-noto-sans-fonts google-noto-serif-fonts google-noto-sans-cjk-fonts \
    fcitx5 fcitx5-chinese-addons socat \
    libxkbcommon libxkbcommon-x11 libwayland-client vulkan-loader \
    tar procps-ng util-linux openssh-server \
    || { warn "dnf install failed; golden is NOT provisioned"; return 1; }
  local g
  for g in video input seat; do
    if getent group "$g" >/dev/null && id -nG admin 2>/dev/null | tr ' ' '\n' | grep -qx "$g"; then
      :
    elif getent group "$g" >/dev/null; then
      run_priv usermod -aG "$g" admin || warn "could not add admin to $g"
    fi
  done
  run_priv mkdir -p "$LIB" || { warn "mkdir $LIB failed"; return 1; }
  run_priv install -m 0755 "$stage/linux-guest.sh" "$LIB/linux-guest.sh" \
    || { warn "linux-guest.sh install failed"; return 1; }
  cat > "$WORK-hyprland.conf" <<'EOF'
monitor = ,1280x800,0x0,1
animations { enabled = false }
decoration {
    blur { enabled = false }
    active_opacity = 1.0
    inactive_opacity = 1.0
}
general {
    border_size = 2
    gaps_in = 0
    gaps_out = 0
}
misc { disable_hyprland_logo = true }
debug { disable_logs = false }
EOF
  cat > "$WORK-sway.conf" <<'EOFS'
# sway config for the VM run (scripts/vm-test.sh). Runtime scale changes go
# through swaymsg so they work on every wlroots version.
output * resolution 1280x800 position 0 0 scale 1
font pango:DejaVu Sans 10
default_border pixel 1
focus_follows_mouse yes
exec false
EOFS
  run_priv install -m 0644 "$WORK-hyprland.conf" "$LIB/hyprland.conf"
  run_priv install -m 0644 "$WORK-sway.conf" "$LIB/sway.conf"
  run_priv install -m 0755 "$stage/proxy-forward.py" "$LIB/proxy-forward.py" \
    || { warn "proxy-forward.py missing in provision stage"; return 1; }
  run_priv install -m 0755 "$stage/usage-report.py" "$LIB/usage-report.py" \
    || { warn "usage-report.py missing in provision stage"; return 1; }
  rm -f "$WORK-hyprland.conf" "$WORK-sway.conf"
  fc-cache -f >/dev/null 2>&1 || true
  # Hyprland needs a logind seat: a `tart exec` session has none, so
  # aquamarine's DRM backend never activates there. Autologin `admin` on
  # tty1 gives a real seat session; its .profile runs Hyprland on tty1
  # only (tart exec is not a login shell on tty1, so runs are unaffected).
  # If Hyprland cannot use the virtio DRM node it exits and the loop
  # retries every 5 s; run-all attempt 0 then simply falls through.
  if id admin >/dev/null 2>&1; then
    run_priv mkdir -p /etc/systemd/system/getty@tty1.service.d
    cat > "$WORK-getty-autologin.conf" <<'EOFG'
[Service]
ExecStart=
ExecStart=-/usr/sbin/agetty --autologin admin --noclear %I $TERM
EOFG
    if run_priv install -m 0644 "$WORK-getty-autologin.conf" \
      /etc/systemd/system/getty@tty1.service.d/autologin.conf; then
      rm -f "$WORK-getty-autologin.conf"
    else
      warn "getty autologin drop-in install failed"
    fi
    local admin_home
    admin_home=$(getent passwd admin | cut -d: -f6)
    # The loop itself lives in $LIB (one place to update); every shell
    # profile hooks it by marker line. (A .profile-only hook never ran:
    # the autologin shell does not source it.)
    cat > "$WORK-hypr-autologin.sh" <<'EOFH'
#!/usr/bin/env bash
# delu-vm hyprland autologin loop: on the tty1 seat session, run Hyprland
# (retrying; its stdout lands in ~/hypr-autologin.log for run-all diag).
[ "$(tty 2>/dev/null)" = /dev/tty1 ] || exit 0
[ -n "$HYPRLAND_INSTANCE_SIGNATURE" ] && exit 0
[ -f /usr/local/lib/delu-vm/hyprland.conf ] || exit 0
while true; do
  echo "=== hyprland start $(date) ===" >> "$HOME/hypr-autologin.log"
  XDG_RUNTIME_DIR=/run/user/$(id -u) Hyprland --config /usr/local/lib/delu-vm/hyprland.conf >> "$HOME/hypr-autologin.log" 2>&1
  echo "hyprland exited $?" >> "$HOME/hypr-autologin.log"
  sleep 5
done
EOFH
    if run_priv install -m 0755 "$WORK-hypr-autologin.sh" "$LIB/hypr-autologin.sh"; then
      rm -f "$WORK-hypr-autologin.sh"
    else
      warn "hypr-autologin.sh install failed"
    fi
    if [ -n "$admin_home" ]; then
      # Strip previous hooks/blocks, then hook every login profile by
      # marker line. (Python, not sed ranges: an old multi-line block in
      # .profile and one-line hooks elsewhere must both go, nothing else.)
      python3 - "$admin_home" <<'PYEOF'
import os, sys
home = sys.argv[1]
for name in (".profile", ".zprofile", ".bash_profile"):
    path = os.path.join(home, name)
    if not os.path.exists(path):
        continue
    out, lines, i = [], open(path).read().splitlines(), 0
    while i < len(lines):
        line = lines[i]
        if line.startswith('if [ "$(tty'):
            while i < len(lines) and lines[i] != "fi":
                i += 1
            i += 1  # the closing fi
            continue
        if "delu-vm hyprland autologin" in line or "hypr-autologin.sh" in line:
            i += 1
            continue
        out.append(line)
        i += 1
    open(path, "w").write("\n".join(out) + ("\n" if out else ""))
PYEOF
      local prof
      for prof in .profile .zprofile .bash_profile; do
        printf '%s\n' '# delu-vm hyprland autologin hook' \
          '[ -x /usr/local/lib/delu-vm/hypr-autologin.sh ] && /usr/local/lib/delu-vm/hypr-autologin.sh' \
          >> "$admin_home/$prof" 2>/dev/null \
          || warn "could not hook $prof for hyprland autologin"
      done
      log "hyprland autologin installed (shell: $(getent passwd admin | cut -d: -f7))"
    fi
  fi
  # tart stop can cut power before dirty pages land; dnf fsyncs, install
  # does not. The golden must survive the stop that follows this script.
  sync
  log "--- versions ---"
  mkdir -p /tmp/delu-xdg && chmod 700 /tmp/delu-xdg && XDG_RUNTIME_DIR=/tmp/delu-xdg Hyprland --version 2>&1 | head -2 || { warn "Hyprland missing after install"; return 1; }
  sway --version 2>&1 | head -2 || { warn "sway missing after install"; return 1; }
  grim -h >/dev/null 2>&1 || { warn "grim missing after install"; return 1; }
  ls /usr/share/vulkan/icd.d/
  vulkaninfo --summary 2>/dev/null | grep -iE 'deviceName|apiVersion' | head -4
  log "provision done"
}

# ------------------------------------------------------------------- helpers
# Session state set by the start functions below: APP_DISPLAY (socket
# the app and wtype talk to), CAPTURE_DISPLAY (grim's socket; differs
# only when nested), HYP_SIG (hyprland instance), SWAY_SOCK (sway IPC).
APP_DISPLAY=
CAPTURE_DISPLAY=
HYP_SIG=
SWAY_SOCK=
HYP_PID=
SWAY_PID=

hyprctl_cmd() {
  if [ -n "$HYP_SIG" ]; then hyprctl -i "$HYP_SIG" "$@"; else hyprctl "$@"; fi
}

sway_cmd() {
  SWAYSOCK=$SWAY_SOCK swaymsg "$@"
}

wayland_socket_name() { # newest wayland-* socket basename in $XDG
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

first_output_name() { # <hyprland|sway>
  if [ "$1" = hyprland ]; then
    hyprctl_cmd monitors -j 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["name"])' 2>/dev/null
  else
    sway_cmd -t get_outputs 2>/dev/null | python3 -c 'import json,sys; print([o["name"] for o in json.load(sys.stdin) if o["active"]][0])' 2>/dev/null
  fi
}

set_scale() { # <comp> <scale>
  local name
  name=$(first_output_name "$1")
  [ -n "$name" ] || { warn "set_scale: no output name"; return 1; }
  if [ "$1" = hyprland ]; then
    hyprctl_cmd keyword monitor "$name,1280x800,0x0,$2" >/dev/null
  else
    sway_cmd "output $name scale $2" >/dev/null
  fi
}

app_env() { # prints exports for the app in this session
  local comp=$1 d=${APP_DISPLAY:-}
  if [ "$comp" = x11 ]; then
    printf 'DISPLAY=:99'
  else
    [ -n "$d" ] || d=$(wayland_socket_name || true)
    if [ -n "$d" ]; then
      printf 'WAYLAND_DISPLAY=%s XDG_RUNTIME_DIR=%s' "$d" "$XDG"
    else
      printf 'XDG_RUNTIME_DIR=%s' "$XDG"
    fi
  fi
}

screenshot() { # <comp> <path>
  if [ "$1" = x11 ]; then
    DISPLAY=:99 import -window root "$2" 2>/dev/null
  else
    local d=${CAPTURE_DISPLAY:-}
    [ -n "$d" ] || d=$(wayland_socket_name || true)
    WAYLAND_DISPLAY=$d XDG_RUNTIME_DIR=$XDG grim "$2" 2>> "$OUT/grim.log"
  fi
}

png_colors() { # <path> -> distinct colour count or 0
  identify -format '%k' "$1" 2>/dev/null || echo 0
}

wait_window() { # <comp> <pid> <seconds>
  local comp=$1 pid=$2 secs=$3 n=0
  while [ $n -lt "$secs" ]; do
    kill -0 "$pid" 2>/dev/null || { warn "app died waiting for window"; return 1; }
    case $comp in
      hyprland)
        hyprctl_cmd clients -j 2>/dev/null | grep -qi 'delu' && return 0 ;;
      sway)
        sway_cmd -t get_tree 2>/dev/null | grep -qi 'delu' && return 0 ;;
      x11)
        if command -v xwininfo >/dev/null 2>&1; then
          DISPLAY=:99 xwininfo -root -tree 2>/dev/null | grep -qi 'Delupad' && return 0
        elif [ "$n" -ge 5 ]; then
          return 0 # no xwininfo in this image: pid-alive settle is the wait
        fi ;;
    esac
    sleep 1; n=$((n + 1))
  done
  warn "no window matched in ${secs}s (pid still alive)"
  return 1
}

# Starts sway headless; sets SWAY_PID + SWAY_SOCK. Returns 0 when the IPC
# socket answers. Call directly (not in $()), it sets globals.
start_sway_comp() { # <logfile>
  rm -f "$XDG"/sway-ipc.* 2>/dev/null || true
  env -u LIBGL_ALWAYS_SOFTWARE WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    XDG_RUNTIME_DIR=$XDG sway -c "$LIB/sway.conf" > "$1" 2>&1 &
  SWAY_PID=$!
  local n=0 sock=''
  while [ $n -lt 10 ]; do
    kill -0 "$SWAY_PID" 2>/dev/null || return 1
    sock=$(ls "$XDG"/sway-ipc.*.sock 2>/dev/null | head -1 || true)
    [ -n "$sock" ] && break
    sleep 1; n=$((n + 1))
  done
  [ -n "$sock" ] || return 1
  SWAY_SOCK=$sock
  n=0
  while [ $n -lt 10 ]; do
    kill -0 "$SWAY_PID" 2>/dev/null || return 1
    sway_cmd -t get_version >/dev/null 2>&1 && return 0
    sleep 1; n=$((n + 1))
  done
  return 1
}

# Starts Hyprland (one attempt); sets HYP_PID + HYP_SIG. Returns 0 when
# hyprctl answers on the new instance. Stale instance dirs are removed
# first so readiness cannot come from a dead attempt.
start_hyprland() { # <logfile> [env assignments...]
  local logfile=$1; shift
  rm -rf "$XDG/hypr"
  env XDG_RUNTIME_DIR=$XDG "$@" Hyprland --config "$LIB/hyprland.conf" > "$logfile" 2>&1 &
  HYP_PID=$!
  local n=0 sig=''
  while [ $n -lt 10 ]; do
    kill -0 "$HYP_PID" 2>/dev/null || return 1
    sig=$(hypr_sig || true)
    [ -n "$sig" ] && break
    sleep 1; n=$((n + 1))
  done
  [ -n "$sig" ] || return 1
  HYP_SIG=$sig
  # The instance dir appears before the control socket listens; retry.
  n=0
  while [ $n -lt 15 ]; do
    kill -0 "$HYP_PID" 2>/dev/null || return 1
    hyprctl_cmd version >/dev/null 2>&1 && return 0
    sleep 1; n=$((n + 1))
  done
  return 1
}

collect_hypr_logs() { # <attempt-number>
  local n=$1 f
  [ -f "$HOME/.local/share/hyprland/hyprland.log" ] \
    && cp "$HOME/.local/share/hyprland/hyprland.log" "$OUT/hyprland-attempt$n-hyprland.log" 2>/dev/null || true
  for f in "$HOME"/.cache/hyprland/hyprlandCrashReport*.txt; do
    [ -f "$f" ] && cp "$f" "$OUT/hyprland-attempt$n-crash.txt" 2>/dev/null || true
  done
}

stop_pid() { kill "$1" 2>/dev/null; sleep 1; kill -9 "$1" 2>/dev/null; true; }

# ------------------------------------------------------------- live AI phase
# Seeds preferences.json in the guest DELU_HOME copy (never a key: the
# provider is the dev-proxy entry, key placeholder discarded by the proxy).
# $1 = home, $2 = provider serde name.
seed_prefs() {
  python3 - "$1" "$2" <<'PYEOF'
import json, os, sys
home, provider = sys.argv[1], sys.argv[2]
if os.path.exists(os.path.join(home, ".delu")):
    d = os.path.join(home, ".delu", "library")
else:
    d = home
os.makedirs(d, exist_ok=True)
p = os.path.join(d, "preferences.json")
try:
    data = json.load(open(p))
except Exception:
    data = {}
reader = data.get("reader") or {}
reader["provider"] = provider
reader["dev"] = True
reader["confirmed"] = ["proxy_open_code_go"]
reader["opencode_terms"] = True
reader.setdefault("cadence", "paragraph")
data["reader"] = reader
json.dump(data, open(p, "w"), indent=2)
print(f"seeded {p} provider={provider}")
PYEOF
}

# Polls app-live.log's delu-usage lines; stops the app at the spend guard
# (40 calls or ~$0.50). $1 = pid, $2 = comp. Returns 0 if any call landed.
live_poll() {
  local pid=$1 comp=$2 i=0 last=-1 idle_n=0 calls=0 micro=0 guard=0
  while [ $i -lt 120 ]; do
    kill -0 "$pid" 2>/dev/null || break
    read -r calls micro <<EOF
$(python3 "$LIB/usage-report.py" poll "$OUT/app-live.log" 2>/dev/null || echo "0 0")
EOF
    local mock=0
    mock=$(python3 "$LIB/usage-report.py" mock "$OUT/app-live.log" 2>/dev/null || echo 0)
    if [ "${mock:-0}" -gt 0 ] && [ "${calls:-0}" -eq 0 ]; then
      printf 'live poll: model=mock: the dev-proxy provider did not take effect\n'
      return 1
    fi
    if [ "${calls:-0}" != "$last" ]; then last=${calls:-0}; idle_n=0; else idle_n=$((idle_n + 1)); fi
    if [ "${micro:-0}" -ge 500000 ] || [ "${calls:-0}" -ge 40 ]; then guard=1; break; fi
    if [ "${calls:-0}" -ge 3 ] && [ $idle_n -ge 15 ]; then break; fi
    sleep 2; i=$((i + 1))
  done
  printf 'live poll: calls=%s cost_micro=%s guard=%s\n' "${calls:-0}" "${micro:-0}" "$guard"
  [ "${calls:-0}" -gt 0 ]
}

# ---------------------------------------------------------------------- run
run_all() {
  local session=$1 shots=$2 live=${3:-0}
  mount_bundle /mnt/delu
  local DIST DEMO
  DIST=$(share_dir /mnt/delu dist); DEMO=$(share_dir /mnt/delu demo)
  rm -rf "$WORK"; mkdir -p "$XDG" "$WORK/home" "$OUT"
  chmod 700 "$XDG"
  cp -a "$DEMO"/. "$WORK/home"/ || { warn "demo copy failed"; return 1; }

  local tarball
  tarball=$(ls -t "$DIST"/*aarch64*.tar.gz 2>/dev/null | head -1)
  [ -n "$tarball" ] || { warn "no aarch64 tarball in $DIST"; return 1; }
  mkdir -p "$WORK/app"
  tar -xzf "$tarball" -C "$WORK/app"
  local appbin
  appbin=$(echo "$WORK"/app/delu-pad-*/bin/delu-pad)
  [ -x "$appbin" ] || { warn "delu-pad binary missing after untar"; return 1; }
  log "app: $appbin ($(basename "$tarball"))"

  # Software Vulkan determinism: lavapipe only. LIBGL_ALWAYS_SOFTWARE is
  # set per app launch below, never globally: it breaks sway's EGL choice.
  local icd
  icd=$(ls /usr/share/vulkan/icd.d/*lvp*.json 2>/dev/null | head -1)
  export VK_ICD_FILENAMES=${icd:-}
  [ -n "$icd" ] || unset VK_ICD_FILENAMES

  local comp='' comp_pid='' seatd_pid='' parent_pid='' fallback=none
  if [ "$session" = hyprland ]; then
    # Attempt 0: the autologin tty1 session's Hyprland (a logind seat;
    # provisioned in the golden). Its sockets live in the login runtime
    # dir, so XDG switches there for the whole run when it answers.
    local auto_xdg
    auto_xdg=/run/user/$(id -u)
    local auto_n=0 auto_sig=''
      local saved_xdg=$XDG
      XDG=$auto_xdg
      while [ $auto_n -lt 20 ]; do
        auto_sig=$(hypr_sig || true)
        if [ -n "$auto_sig" ]; then
          HYP_SIG=$auto_sig
          hyprctl_cmd version >/dev/null 2>&1 && break
        fi
        sleep 1; auto_n=$((auto_n + 1))
      done
      if [ -n "$auto_sig" ] && hyprctl_cmd version >/dev/null 2>&1; then
        comp=hyprland; fallback=autologin-seat
        comp_pid=$(pgrep -x Hyprland | head -1 || true)
        APP_DISPLAY=$(wayland_socket_name || true); CAPTURE_DISPLAY=$APP_DISPLAY
        log "hyprland autologin session live (sig=$auto_sig display=$APP_DISPLAY)"
      else
        # Why not: sessions, the getty unit, and Hyprland's own log (the
        # autologin user's home, not necessarily this shell's $HOME).
        local admin_home_diag
        admin_home_diag=$(getent passwd admin 2>/dev/null | cut -d: -f6)
        {
          echo "== loginctl list-sessions =="; loginctl list-sessions 2>&1
          echo "== getty@tty1 enabled/active =="
          systemctl is-enabled getty@tty1 2>&1; systemctl is-active getty@tty1 2>&1
          echo "== autologin drop-in =="
          cat /etc/systemd/system/getty@tty1.service.d/autologin.conf 2>&1
          echo "== admin .profile tail =="
          tail -8 "$admin_home_diag/.profile" 2>&1
          echo "== hyprland.log (admin home) =="
          tail -40 "$admin_home_diag/.local/share/hyprland/hyprland.log" 2>&1
          echo "== hypr-autologin.log =="
          tail -40 "$admin_home_diag/hypr-autologin.log" 2>&1
          echo "== crash reports =="
          ls -lt "$admin_home_diag/.cache/hyprland/" 2>&1 | head -5
          echo "== aquamarine env vars in binary =="
          strings "$(command -v Hyprland)" 2>/dev/null | grep -E "^AQ_|HEADLESS" | sort -u | head -20
          echo "== journal getty@tty1 =="
          run_priv journalctl --no-pager -n 30 -u getty@tty1 2>&1
          echo "== /run/user =="; ls /run/user 2>&1; ls "$auto_xdg" 2>&1
        } > "$OUT/hyprland-autologin-diag.txt" 2>&1 || true
        XDG=$saved_xdg; HYP_SIG=''
        warn "autologin hyprland not answering after 20s; trying direct"
      fi
    # Attempt 1: direct (aquamarine headless + DRM if a seat grants it).
    if [ -z "$comp" ]; then
    if start_hyprland "$OUT/hyprland-attempt1.log"; then
      comp=hyprland; fallback=direct; comp_pid=$HYP_PID
      APP_DISPLAY=$(wayland_socket_name || true); CAPTURE_DISPLAY=$APP_DISPLAY
    else
      collect_hypr_logs 1; stop_pid "$HYP_PID"
      warn "hyprland direct failed; trying seatd"
      run_priv seatd -g seat > "$OUT/seatd.log" 2>&1 &
      seatd_pid=$!; sleep 2
      if start_hyprland "$OUT/hyprland-attempt2.log" LIBSEAT_BACKEND=seatd; then
        comp=hyprland; fallback=seatd; comp_pid=$HYP_PID
        APP_DISPLAY=$(wayland_socket_name || true); CAPTURE_DISPLAY=$APP_DISPLAY
      else
        collect_hypr_logs 2; stop_pid "$HYP_PID"
        warn "hyprland+seatd failed; trying nested under headless sway"
        if start_sway_comp "$OUT/sway-parent.log"; then
          parent_pid=$SWAY_PID
          CAPTURE_DISPLAY=$(wayland_socket_name || true)
          if start_hyprland "$OUT/hyprland-attempt3.log" WAYLAND_DISPLAY=$CAPTURE_DISPLAY; then
            comp=hyprland; fallback=nested-sway; comp_pid=$HYP_PID
            APP_DISPLAY=$(wayland_socket_name || true)
            [ "$APP_DISPLAY" != "$CAPTURE_DISPLAY" ] || APP_DISPLAY=$CAPTURE_DISPLAY
          else
            collect_hypr_logs 3; stop_pid "$HYP_PID"
            warn "nested hyprland failed; keeping the sway parent"
          fi
        fi
      fi
    fi
    fi
    if [ -z "$comp" ]; then
      warn "hyprland unavailable after 3 attempts; falling back to sway --headless"
      if [ -n "$parent_pid" ] && kill -0 "$parent_pid" 2>/dev/null; then
        comp=sway; fallback=sway-after-hyprland-fail; comp_pid=$parent_pid
        APP_DISPLAY=$CAPTURE_DISPLAY
      elif start_sway_comp "$OUT/sway.log"; then
        comp=sway; fallback=sway-after-hyprland-fail; comp_pid=$SWAY_PID
        APP_DISPLAY=$(wayland_socket_name || true); CAPTURE_DISPLAY=$APP_DISPLAY
      else
        warn "sway fallback also failed (see sway-parent.log / sway.log)"
        return 1
      fi
    fi
    printf '%s (%s)\n' "$comp" "$fallback" > "$OUT/session.txt"
    log "session=$session effective=$comp via=$fallback app_display=${APP_DISPLAY:-none} capture=${CAPTURE_DISPLAY:-none}"
  elif [ "$session" = sway ]; then
    start_sway_comp "$OUT/sway.log" || { warn "sway failed (see $OUT/sway.log)"; return 1; }
    comp=sway; comp_pid=$SWAY_PID
    APP_DISPLAY=$(wayland_socket_name || true); CAPTURE_DISPLAY=$APP_DISPLAY
    printf 'sway (direct)\n' > "$OUT/session.txt"
  else # x11
    Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$OUT/xvfb.log" 2>&1 &
    comp=x11; comp_pid=$!
    sleep 2
    printf 'x11 (xvfb)\n' > "$OUT/session.txt"
  fi

  # ---- self-test (release binary, in-process, needs the display up)
  local st_exit=0
  eval "export $(app_env "$comp")"
  [ "$comp" = x11 ] && unset WAYLAND_DISPLAY
  LIBGL_ALWAYS_SOFTWARE=1 timeout 300 "$appbin" --self-test "$WORK/selftest-lib" "$OUT/selftest-report.json" \
    > "$OUT/selftest.log" 2>&1 || st_exit=$?
  printf '%s\n' "$st_exit" > "$OUT/selftest.exit"
  log "self-test exit $st_exit"
  cp "$WORK"/selftest-lib/failed-*.png "$OUT"/ 2>/dev/null || true

  local fail=$st_exit
  # ---- live AI phase (dev-proxy provider via the guest forwarder)
  if [ "$live" = 1 ]; then
    seed_prefs "$WORK/home" proxy_open_code_go
    python3 "$LIB/proxy-forward.py" > "$OUT/forwarder.log" 2>&1 &
    local fwd_pid=$!
    sleep 1
    DELU_HOME="$WORK/home" LIBGL_ALWAYS_SOFTWARE=1 "$appbin" > "$OUT/app-live.log" 2>&1 &
    local live_pid=$!
    if wait_window "$comp" "$live_pid" 60; then sleep 2; else warn "live: no window; continuing"; sleep 2; fi
    # Click into the editor and type a settled paragraph: the paragraph
    # cadence then fires an automatic read (and the decision gate).
    if [ "$comp" != x11 ] && command -v ydotoold >/dev/null 2>&1 && command -v ydotool >/dev/null 2>&1; then
      ydotoold -s "$WORK/yd.sock" > "$OUT/ydotoold.log" 2>&1 &
      local yd_pid=$!
      sleep 1
      YDOTOOL_SOCKET=$WORK/yd.sock ydotool mousemove --x 700 --y 320 >> "$OUT/ydotoold.log" 2>&1 || true
      YDOTOOL_SOCKET=$WORK/yd.sock ydotool click 0xC0 >> "$OUT/ydotoold.log" 2>&1 || true
      sleep 1
      wtype "This paragraph settles and Delu reads it on its own. " 2>/dev/null
      sleep 25
      kill "$yd_pid" 2>/dev/null || true
    fi
    if [ "$comp" = x11 ]; then
      DISPLAY=:99 xdotool key ctrl+Return 2>/dev/null
    else
      wtype -M ctrl -k Return -m ctrl 2>/dev/null
    fi
    live_poll "$live_pid" "$comp" || fail=1
    kill -0 "$live_pid" 2>/dev/null && screenshot "$comp" "$OUT/shot-live-margin.png"
    kill "$live_pid" 2>/dev/null; sleep 1; kill -9 "$live_pid" 2>/dev/null; true
    python3 "$LIB/usage-report.py" extract "$OUT/app-live.log" "$OUT/usage.jsonl" "$OUT/usage-totals.txt" \
      || warn "usage extract failed"
    cat "$OUT/usage-totals.txt" 2>/dev/null || true
    stop_pid "$fwd_pid"
    seed_prefs "$WORK/home" not_connected
  fi

  # ---- shots + probes (own launch on the demo library)
  if [ "$shots" = 1 ]; then
    DELU_HOME="$WORK/home" LIBGL_ALWAYS_SOFTWARE=1 "$appbin" > "$OUT/app.log" 2>&1 &
    local app_pid=$!
    if wait_window "$comp" "$app_pid" 60; then sleep 3; else warn "window wait failed; continuing"; sleep 3; fi
    screenshot "$comp" "$OUT/shot-home.png"
    local colours; colours=$(png_colors "$OUT/shot-home.png")
    log "shot-home colours=$colours"
    [ "${colours:-0}" -gt 50 ] 2>/dev/null || fail=1

    if [ "$comp" != x11 ]; then
      set_scale "$comp" 1.25; sleep 2
      screenshot "$comp" "$OUT/shot-scale125.png"
      set_scale "$comp" 1.5; sleep 2
      screenshot "$comp" "$OUT/shot-scale150.png"
      set_scale "$comp" 1; sleep 2
      log "scale shots done"
    fi

    # Keyboard-driven screens (real compositor keys, not in-process dispatch).
    if [ "$comp" = x11 ]; then
      DISPLAY=:99 xdotool key ctrl+comma 2>/dev/null; sleep 2
      screenshot x11 "$OUT/shot-settings.png"
      DISPLAY=:99 xdotool key ctrl+shift+g 2>/dev/null; sleep 2
      screenshot x11 "$OUT/shot-graph.png"
    else
      wtype -M ctrl -k comma -m ctrl 2>/dev/null; sleep 2
      screenshot "$comp" "$OUT/shot-settings.png"
      wtype -M ctrl -M shift -k g -m shift -m ctrl 2>/dev/null; sleep 2
      screenshot "$comp" "$OUT/shot-graph.png"
      wtype -k Escape 2>/dev/null; sleep 1
    fi

    # Resize / tiling record.
    if [ "$comp" = hyprland ]; then
      hyprctl_cmd clients -j > "$OUT/clients-before.json" 2>/dev/null || true
      local addr
      addr=$(python3 -c 'import json,sys
for c in json.load(open(sys.argv[1])):
    if "delu" in (c.get("class","")+c.get("title","")).lower(): print(c["address"]); break' "$OUT/clients-before.json" 2>/dev/null)
      if [ -n "$addr" ]; then
        hyprctl_cmd dispatch togglefloating "address:$addr" >/dev/null 2>&1
        hyprctl_cmd dispatch resizewindowpixel "exact 900 700,address:$addr" >> "$OUT/resize.log" 2>&1 \
          || hyprctl_cmd dispatch resizewindowpixel "900 700,address:$addr" >> "$OUT/resize.log" 2>&1 || true
        sleep 2
        hyprctl_cmd clients -j > "$OUT/clients-after.json" 2>/dev/null || true
      fi
      screenshot hyprland "$OUT/shot-resized.png"
    elif [ "$comp" = sway ]; then
      sway_cmd -t get_tree > "$OUT/tree-before.json" 2>/dev/null || true
      sway_cmd "resize set width 900 height 700" >> "$OUT/resize.log" 2>&1 || true
      sleep 2
      sway_cmd -t get_tree > "$OUT/tree-after.json" 2>/dev/null || true
      screenshot sway "$OUT/shot-resized.png"
    else
      local wid
      wid=$(DISPLAY=:99 xdotool search --name "Delupad" 2>/dev/null | head -1)
      [ -n "$wid" ] && DISPLAY=:99 xdotool windowsize "$wid" 900 700 >> "$OUT/resize.log" 2>&1 || true
      sleep 2
      screenshot x11 "$OUT/shot-resized.png"
    fi

    # ---- Desktop audit probes: window states (best effort, logged).
    {
      # Scale 2.0 and a long hover (tooltip / handle reveal), best effort.
      set_scale "$comp" 2 >/dev/null 2>&1; sleep 2
      screenshot "$comp" "$OUT/shot-scale200.png"
      set_scale "$comp" 1 >/dev/null 2>&1; sleep 1
      if [ "$comp" = hyprland ]; then
        hyprctl_cmd dispatch movecursor 300 200 >/dev/null 2>&1 || true
      else
        sway_cmd "seat seat0 cursor set 640 400" >/dev/null 2>&1 || true
      fi
      sleep 3; screenshot "$comp" "$OUT/shot-hover.png"
      # Focus mode on Linux is Ctrl+Shift+Enter (app.rs/focus.rs hint differs per platform).
      wtype -M ctrl -M shift -k Return -m shift -m ctrl 2>/dev/null; sleep 2
      screenshot "$comp" "$OUT/shot-focus.png"
      wtype -M ctrl -M shift -k Return -m shift -m ctrl 2>/dev/null; sleep 1
      local a2=""
      if [ "$comp" = hyprland ]; then
        a2=$(python3 -c 'import json,sys
for c in json.load(open(sys.argv[1])):
    if "delu" in (c.get("class","")+c.get("title","")).lower(): print(c["address"]); break' "$OUT/clients-after.json" 2>/dev/null)
        [ -n "$a2" ] && hyprctl_cmd dispatch resizewindowpixel "exact 800 600,address:$a2" >/dev/null 2>&1
        sleep 2; screenshot hyprland "$OUT/shot-window-small.png"
        [ -n "$a2" ] && hyprctl_cmd dispatch fullscreen 1 "address:$a2" >/dev/null 2>&1
        sleep 2; screenshot hyprland "$OUT/shot-window-fullscreen.png"
        hyprctl_cmd clients -j > "$OUT/clients-fullscreen.json" 2>/dev/null || true
        [ -n "$a2" ] && hyprctl_cmd dispatch fullscreen 0 "address:$a2" >/dev/null 2>&1
        sleep 1
        [ -n "$a2" ] && hyprctl_cmd dispatch fakefullscreen "address:$a2" >/dev/null 2>&1
        sleep 2; screenshot hyprland "$OUT/shot-window-fakefull.png"
        [ -n "$a2" ] && hyprctl_cmd dispatch fakefullscreen "address:$a2" >/dev/null 2>&1
        sleep 1
        [ -n "$a2" ] && hyprctl_cmd dispatch pseudo "address:$a2" >/dev/null 2>&1
        sleep 2; screenshot hyprland "$OUT/shot-window-pseudo.png"
        hyprctl_cmd dispatch workspace 2 >/dev/null 2>&1
        sleep 2; screenshot hyprland "$OUT/shot-workspace2.png"
        hyprctl_cmd dispatch workspace 1 >/dev/null 2>&1
        sleep 1
        local spare=""
        for t in foot alacritty kitty wezterm xterm weston-terminal; do
          command -v "$t" >/dev/null 2>&1 && { spare=$t; break; }
        done
        if [ -n "$spare" ]; then
          hyprctl_cmd dispatch exec "$spare" >/dev/null 2>&1
          sleep 3
          [ -n "$a2" ] && hyprctl_cmd dispatch togglegroup "address:$a2" >/dev/null 2>&1
          sleep 2; screenshot hyprland "$OUT/shot-window-grouped.png"
          [ -n "$a2" ] && hyprctl_cmd dispatch togglegroup "address:$a2" >/dev/null 2>&1
          hyprctl_cmd dispatch closewindow "class:$spare" >/dev/null 2>&1 || true
        else
          echo "no spare terminal in image; grouping not reached" > "$OUT/grouping.txt"
        fi
      elif [ "$comp" = sway ]; then
        sway_cmd "resize set width 800 height 600" >/dev/null 2>&1 || true
        sleep 2; screenshot sway "$OUT/shot-window-small.png"
        sway_cmd "fullscreen enable" >/dev/null 2>&1 || true
        sleep 2; screenshot sway "$OUT/shot-window-fullscreen.png"
        sway_cmd -t get_tree > "$OUT/tree-fullscreen.json" 2>/dev/null || true
        sway_cmd "fullscreen disable" >/dev/null 2>&1 || true
        sleep 1
        sway_cmd "floating enable" >/dev/null 2>&1 || true
        sleep 1; screenshot sway "$OUT/shot-window-floating.png"
        sway_cmd "workspace 2" >/dev/null 2>&1 || true
        sleep 2; screenshot sway "$OUT/shot-workspace2.png"
        sway_cmd "workspace 1" >/dev/null 2>&1 || true
        sleep 1
      fi
      # Live resize while typing + paste probe (palette focus, as below).
      if [ "$comp" != x11 ]; then
        wtype -M ctrl -k k -m ctrl 2>/dev/null; sleep 1
        wtype "Start here" 2>/dev/null; sleep 1
        wtype -k Return 2>/dev/null; sleep 2
        wtype " resizeprobe-a" 2>/dev/null; sleep 1
        if [ "$comp" = hyprland ]; then
          hyprctl_cmd dispatch resizewindowpixel "exact 1000 750,address:$a2" >/dev/null 2>&1 || true
        else
          sway_cmd "resize set width 1000 height 750" >/dev/null 2>&1 || true
        fi
        sleep 1
        wtype " resizeprobe-b" 2>/dev/null; sleep 2
        screenshot "$comp" "$OUT/shot-resize-typing.png"
        printf 'delu paste probe' | wl-copy 2>/dev/null || true
        sleep 1
        wtype -M ctrl -k v -m ctrl 2>/dev/null; sleep 2
        screenshot "$comp" "$OUT/shot-paste.png"
        { grep -o "resizeprobe-[ab]" "$WORK/home/Start here.md" 2>/dev/null | sort | uniq -c;
          grep -c "delu paste probe" "$WORK/home/Start here.md" 2>/dev/null; } \
          > "$OUT/resize-paste-probe.txt" 2>&1 || true
        wtype -k Escape 2>/dev/null || true
      fi
    } >> "$OUT/audit-probes.log" 2>&1 || true
    log "audit window-state probes done (see shot-window-*.png, audit-probes.log)"
    # Clipboard: type into the focused editor (after the Escape above the
    # note holds the keys), screenshot-verify it landed, select all, copy,
    # read back with wl-paste: types offered and text. (ydotool clicks do
    # not work in this image: no uinput permission; keyboard focus is
    # verified by the typed screenshot instead.)
    if [ "$comp" != x11 ]; then
      screenshot "$comp" "$OUT/shot-clipboard-before.png"
      { ydotoold --version 2>&1; ydotoold --help 2>&1 | head -5; ls -l /dev/uinput 2>&1; id; } \
        > "$OUT/ydotool-diag.txt" 2>&1 || true
      # Focus the editor by opening the note from the palette (Escape from
      # Graph does not reliably refocus it; ydotool clicks do not work in
      # this image — no uinput permission — see ydotool-diag.txt).
      wtype -M ctrl -k k -m ctrl 2>/dev/null; sleep 1
      wtype "Start here" 2>/dev/null; sleep 1
      wtype -k Return 2>/dev/null; sleep 2
      wtype "vm clipboard probe" 2>/dev/null; sleep 1
      screenshot "$comp" "$OUT/shot-clipboard-typed.png"
      wtype -M ctrl -k a -m ctrl 2>/dev/null; sleep 1
      wtype -M ctrl -k c -m ctrl 2>/dev/null; sleep 1
      timeout 5 wl-paste --list-types > "$OUT/clipboard-types.txt" 2> "$OUT/clipboard-types.err" \
        && log "clipboard types offered (see clipboard-types.txt)" || warn "wl-paste --list-types failed (see clipboard-types.err)"
      timeout 5 wl-paste --no-newline > "$OUT/clipboard.txt" 2> "$OUT/clipboard.err" \
        && log "clipboard readback ok" || warn "clipboard readback failed (see clipboard.err)"
      wtype -k Escape 2>/dev/null || true
    else
      printf 'x11 clipboard probe not run (no xclip in image)\n' > "$OUT/clipboard.txt"
    fi

    # IME probe (best effort): fcitx5 with a pinyin engine, real keys via wtype.
    if [ "$comp" != x11 ] && command -v fcitx5 >/dev/null 2>&1; then
      mkdir -p "$WORK/home/.config/fcitx5"
      cat > "$WORK/home/.config/fcitx5/profile" <<'EOF'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=keyboard-us

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=pinyin
Layout=
EOF
      if command -v dbus-daemon >/dev/null 2>&1; then
        _dbus_out=$(dbus-daemon --session --fork --print-address=1 --print-pid=1 2>/dev/null || true)
        DBUS_SESSION_BUS_ADDRESS=$(printf '%s\n' "$_dbus_out" | sed -n '1p')
        DBUS_SESSION_BUS_PID=$(printf '%s\n' "$_dbus_out" | sed -n '2p')
        export DBUS_SESSION_BUS_ADDRESS DBUS_SESSION_BUS_PID
      fi
      XDG_CONFIG_HOME="$WORK/home/.config" GTK_IM_MODULE=fcitx QT_IM_MODULE=fcitx \
        XMODIFIERS=@im=fcitx fcitx5 -d 2> "$OUT/fcitx5.err" || true
      sleep 3
      fcitx5-remote -n pinyin >> "$OUT/fcitx5.log" 2>&1 || true
      fcitx5-remote -o >> "$OUT/fcitx5.log" 2>&1 || true
      # Focus the editor by opening the note from the palette (Escape does
      # not reliably refocus it; the first probe typed into Settings).
      # Compose, commit the first candidate with Space, and grep the
      # autosaved library copy afterwards.
      wtype -M ctrl -k k -m ctrl 2>/dev/null; sleep 1
      wtype "Start here" 2>/dev/null; sleep 1
      wtype -k Return 2>/dev/null; sleep 2
      wtype "nihao" 2>/dev/null; sleep 2
      screenshot "$comp" "$OUT/shot-ime-preedit.png"
      wtype -k space 2>/dev/null; sleep 2
      screenshot "$comp" "$OUT/shot-ime.png"
      sleep 3
      { grep -rl "nihao" "$WORK/home" 2>/dev/null; grep -rl "你好" "$WORK/home" 2>/dev/null; } \
        > "$OUT/ime-committed-files.txt" 2>&1 || true
      grep -rho "nihao\|你好" "$WORK/home" 2>/dev/null | sort | uniq -c \
        > "$OUT/ime-matches.txt" 2>&1 || true
      cp "$WORK/home/Start here.md" "$OUT/ime-note-copy.md" 2>/dev/null || true
      { fcitx5-remote -m pinyin 2>/dev/null; fcitx5-remote; } >> "$OUT/fcitx5.log" 2>&1 || true
      pkill fcitx5 2>/dev/null || true
      [ -n "${DBUS_SESSION_BUS_PID:-}" ] && kill "$DBUS_SESSION_BUS_PID" 2>/dev/null || true
      log "ime probe done (see shot-ime.png / ime-committed-files.txt; treat as indicative)"
    fi

    # Idle CPU from /proc, app left open and untouched.
    if kill -0 "$app_pid" 2>/dev/null; then
      local hz t1 t2 u1 u2 f1 f2
      hz=$(getconf CLK_TCK)
      read -r _ _ _ _ _ _ _ _ _ _ _ _ _ f1 f2 _ < "/proc/$app_pid/stat" || f1=0
      u1=$((f1 + f2))
      sleep 15
      read -r _ _ _ _ _ _ _ _ _ _ _ _ _ f1 f2 _ < "/proc/$app_pid/stat" || f1=0
      u2=$((f1 + f2))
      t1=$u1; t2=$u2
      python3 -c 'import sys
hz=int(sys.argv[1]); d=(int(sys.argv[3])-int(sys.argv[2]))/hz
print(f"idle cpu over 15s: {d/15*100:.3f}% ({d:.3f}s cpu)")' "$hz" "$t1" "$t2" \
        > "$OUT/idle-cpu.txt" 2>&1 || warn "idle cpu measure failed"
      ps -o pid,%cpu,rss,comm -p "$app_pid" >> "$OUT/idle-cpu.txt" 2>&1 || true
      cat "$OUT/idle-cpu.txt"
    fi
    # Dark appearance relaunch (best effort): seed the pref, relaunch.
    kill "$app_pid" 2>/dev/null; sleep 2; kill -9 "$app_pid" 2>/dev/null; true
    python3 - "$WORK/home" <<'PYEOF' >> "$OUT/audit-probes.log" 2>&1 || true
import json, os, sys
home = sys.argv[1]
d = os.path.join(home, ".delu", "library") if os.path.exists(os.path.join(home, ".delu")) else home
p = os.path.join(d, "preferences.json")
try:
    data = json.load(open(p))
except Exception:
    data = {}
data["appearance"] = "dark"
json.dump(data, open(p, "w"), indent=2)
print(f"seeded {p} appearance='dark'")
PYEOF
    DELU_HOME="$WORK/home" LIBGL_ALWAYS_SOFTWARE=1 "$appbin" > "$OUT/app-dark.log" 2>&1 &
    local dark_pid=$!
    if wait_window "$comp" "$dark_pid" 60; then sleep 3; else sleep 3; fi
    screenshot "$comp" "$OUT/shot-home-dark.png"
    if [ "$comp" = x11 ]; then
      DISPLAY=:99 xdotool key ctrl+comma 2>/dev/null; sleep 2
    else
      wtype -M ctrl -k comma -m ctrl 2>/dev/null; sleep 2
    fi
    screenshot "$comp" "$OUT/shot-settings-dark.png"
    kill "$dark_pid" 2>/dev/null; sleep 1; kill -9 "$dark_pid" 2>/dev/null; true
    log "dark relaunch done (see shot-home-dark.png)"
    kill "$app_pid" 2>/dev/null; sleep 1; kill -9 "$app_pid" 2>/dev/null; true
  fi

  stop_pid "$comp_pid"
  [ -n "$seatd_pid" ] && stop_pid "$seatd_pid"
  [ -n "$parent_pid" ] && stop_pid "$parent_pid"
  log "run-all done fail=$fail"
  [ "$fail" -eq 0 ]
}

case ${1:-} in
  provision) provision ;;
  run-all) run_all "${2:?session}" "${3:-0}" "${4:-0}" ;;
  *) echo "usage: $0 provision | run-all <session> <shots0|1> <live0|1>" >&2; exit 2 ;;
esac
