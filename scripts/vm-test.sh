#!/usr/bin/env bash
# Headless VM testing of the native app with Tart: one golden image per OS,
# a fresh clone per run (deleted after), screenshots and logs in
# target/vm-test/<run>/. The app never runs on this host's desktop; builds
# happen on the host through the queue and are copied into the guest.
#
#   scripts/vm-test.sh provision linux|macos        build/refresh the golden image
#   scripts/vm-test.sh linux [--session hyprland|sway|x11] [--shots] [--build] [--live]
#   scripts/vm-test.sh macos [--shots] [--build] [--live]
#   scripts/vm-test.sh prune                        prune Tart caches + report disk
#
# --live exercises live OpenCode Go through the host dev proxy (bound to the
# NAT address only, key stays in the host keychain; guest forwarder in the
# golden). Spend guard: 40 calls or ~$0.50 per run, then the guest stops
# the app; the host audits the totals. With no provider seeded the app makes no AI calls; --live seeds the dev-proxy provider.
#
# Linux is Wayland-first: Hyprland headless (direct, then seatd, then nested
# under headless sway), else sway --headless; Xvfb is explicit-only. Guest
# drivers live in scripts/vm/ and are baked into the golden images.
# Tart data lives in the main checkout (resolved via --git-common-dir, the
# scripts/cargo-cache.sh idiom) so goldens survive worktree removal:
# TART_HOME defaults to <main>/target/vm/.tart, falling back to this
# checkout outside a git tree. Override TART_HOME to move it.
# See docs/development/vm-testing.md.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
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
MAC_BASE=delu-mac-base
LINUX_BASE=delu-linux-base
MAC_IMAGE=ghcr.io/cirruslabs/macos-tahoe-base:latest
LINUX_IMAGE=ghcr.io/cirruslabs/fedora:latest
WAIT_S=${DELU_VM_WAIT_S:-240}

usage() {
  sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
}

die() { echo "vm-test: $*" >&2; exit 1; }
info() { echo "vm-test: $*"; }
warn() { echo "vm-test: $*" >&2; }

check_tart() {
  command -v tart >/dev/null 2>&1 || die "tart is not on PATH (brew install openai/tools/tart)"
  info "tart $(tart --version)  TART_HOME=$TART_HOME"
}

free_gb() { df -Pk "$root" | awk 'NR==2 { printf "%d", $4/1048576 }'; }

ensure_free_gb() { # <gb> <what>
  local have; have=$(free_gb)
  [ "$have" -ge "$1" ] || die "not enough disk for $2: ${have}G free, need >= $1G (see docs/development/vm-testing.md: disk, tart prune)"
  info "disk: ${have}G free"
}

vm_exists() { tart list 2>/dev/null | awk '{print $2}' | grep -qx "$1"; }

disk_report() {
  info "--- disk ---"
  df -h "$root" | tail -1
  if [ -d "$TART_HOME" ]; then du -sh "$TART_HOME" | awk '{print "TART_HOME " $1 "  " $2}'; fi
  tart list 2>/dev/null || true
}

# Background `tart run` bookkeeping for the cleanup trap.
RUN_PID=
WORK_VM=
PROXY_PID=
cleanup() {
  if [ -n "$PROXY_PID" ]; then
    kill "$PROXY_PID" 2>/dev/null || true
    wait "$PROXY_PID" 2>/dev/null || true
    PROXY_PID=
  fi
  if [ -n "$WORK_VM" ]; then
    tart stop "$WORK_VM" >/dev/null 2>&1 || true
  fi
  if [ -n "$RUN_PID" ]; then
    kill "$RUN_PID" 2>/dev/null || true
    wait "$RUN_PID" 2>/dev/null || true
    RUN_PID=
  fi
  if [ -n "$WORK_VM" ] && vm_exists "$WORK_VM"; then
    tart delete "$WORK_VM" >/dev/null 2>&1 || warn "could not delete clone $WORK_VM (tart delete it by hand)"
    WORK_VM=
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

start_vm() { # <vm> <logfile> <extra tart-run args...>
  local vm=$1 log=$2; shift 2
  info "starting $vm headless (log $log)"
  tart run --no-graphics "$@" "$vm" > "$log" 2>&1 &
  RUN_PID=$!
}

wait_for_exec() { # <vm> <seconds>
  local vm=$1 secs=$2 n=0
  while [ $n -lt $((secs / 2)) ]; do
    if [ -n "$RUN_PID" ] && ! kill -0 "$RUN_PID" 2>/dev/null; then
      die "tart run for $vm exited early (see its log)"
    fi
    if tart exec "$vm" /bin/sh -c true >/dev/null 2>&1; then
      info "$vm exec is up"
      return 0
    fi
    sleep 2; n=$((n + 1))
  done
  die "guest agent of $vm did not answer tart exec within ${secs}s"
}

exec_guest() { # <vm> <logfile> <cmd...> ; returns the guest command's exit code
  local vm=$1 log=$2; shift 2
  info "guest: $*"
  set +e
  tart exec "$vm" "$@" 2>&1 | tee "$log"
  local codes=${PIPESTATUS[*]-}
  set -e
  # PIPESTATUS is "tart-code tee-code"; the guest code is what counts.
  local code=${codes%% *}
  if [ "$code" != 0 ]; then
    warn "guest command exited $code (full log: $log)"
    tail -n 30 "$log" >&2 || true
  fi
  return "$code"
}

stage_demo() { # <dest>
  local dest=$1
  rm -rf "$dest"
  mkdir -p "$(dirname "$dest")"
  python3 "$root/platforms/web/demo_library.py" "$dest" --native >/dev/null
  info "demo library staged at $dest"
}

png_colours() { # <png...> ; exit 1 if any file is missing, unreadable or near-blank
  python3 - "$@" <<'PYEOF'
import struct, sys, zlib

def colours(path):
    data = open(path, "rb").read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return 0
    pos, idat, w, h, depth, ctype = 8, b"", 0, 0, 0, 0
    while pos < len(data):
        ln, kind = struct.unpack(">I4s", data[pos:pos+8])
        chunk = data[pos+8:pos+8+ln]
        if kind == b"IHDR":
            w, h, depth, ctype = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            idat += chunk
        elif kind == b"IEND":
            break
        pos += 12 + ln
    if depth != 8 or ctype not in (2, 6) or not idat:
        return 0
    ch = 3 if ctype == 2 else 4
    raw = zlib.decompress(idat)
    stride = w * ch
    prev = bytearray(stride)
    seen = set()
    step = max(1, (w * h) // 200000)
    idx = 0
    for y in range(h):
        row = bytearray(raw[y*(stride+1)+1:(y+1)*(stride+1)])
        f = raw[y*(stride+1)]
        for x in range(stride):
            a = row[x-ch] if x >= ch else 0
            b = prev[x]
            c = prev[x-ch] if x >= ch else 0
            if f == 1: row[x] = (row[x] + a) & 255
            elif f == 2: row[x] = (row[x] + b) & 255
            elif f == 3: row[x] = (row[x] + (a+b)//2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p-a), abs(p-b), abs(p-c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[x] = (row[x] + pr) & 255
        for x in range(0, stride, ch*step):
            seen.add(bytes(row[x:x+3]))
        prev = row
    return len(seen)

bad = 0
for p in sys.argv[1:]:
    try:
        n = colours(p)
    except Exception as e:
        print(f"png-check: {p}: unreadable ({e})")
        bad = 1
        continue
    print(f"png-check: {p} colours={n}")
    if n <= 40:
        bad = 1
sys.exit(bad)
PYEOF
}

unique_work_vm() { # <prefix>
  local name
  name="$1-$(date +%Y%m%d-%H%M%S)-$$"
  vm_exists "$name" && name="$name-x"
  printf '%s' "$name"
}

# --------------------------------------------------------------- host builds
# The newest arm64 tarball that is not a personal build (those carry the owner's key and never enter
# a guest).
latest_linux_tarball() {
  local f best=
  for f in "$root"/target/dist/linux/*aarch64*.tar.gz; do
    [ -f "$f" ] || continue
    case $f in *-personal-*) continue ;; esac
    if [ -z "$best" ] || [ "$f" -nt "$best" ]; then best=$f; fi
  done
  [ -n "$best" ] && printf '%s\n' "$best"
}

ensure_linux_build() { # <force 0|1>
  local force=$1 tarball
  tarball=$(latest_linux_tarball || true)
  if [ -z "$tarball" ] || [ "$force" = 1 ]; then
    info "building arm64 Linux test tarball on the host (scripts/linux-build.sh, queued)"
    "$root/scripts/linux-build.sh" --arch aarch64 --profile test
    tarball=$(latest_linux_tarball || true)
  fi
  [ -n "$tarball" ] || die "no arm64 Linux tarball under target/dist/linux (build failed?)"
  info "linux artefact: $tarball"
}

ensure_mac_builds() { # <force 0|1>
  local force=$1
  local app="$root/target/delu-mac/Delupad.app"
  local triple devbin
  triple=$(rustc -vV | sed -n 's/^host: //p')
  devbin="$root/target/$triple/desktop-dev/delu-pad"
  if [ "$force" = 1 ] || [ ! -x "$app/Contents/MacOS/delu-pad" ]; then
    info "building release .app on the host (scripts/mac-app.sh, queued)"
    "$root/scripts/mac-app.sh"
  fi
  if [ "$force" = 1 ] || [ ! -x "$devbin" ]; then
    info "building devtools binary on the host (desktop-dev, dev-proxy for live runs, no dev-keys)"
    (cd "$root" && cargo build --profile desktop-dev --config 'profile.desktop-dev.strip=false' \
      --target "$triple" -p delu-pad --bin delu-pad --features devtools,dev-proxy)
  fi
  info "mac artefacts: $app ; $devbin"
}

# ---------------------------------------------------------- live AI (proxy)
# DELU_APP_FEATURES is forwarded by scripts/linux-build.sh into the build
# container (package-linux.sh honours it); the tarball keeps its -test name,
# so live runs use their own dist dir holding only that tarball.
ensure_linux_devproxy_build() { # <force 0|1> <destdir>
  local force=$1 destdir=$2 tarball
  mkdir -p "$destdir"
  tarball=$(ls -t "$destdir"/*aarch64*.tar.gz 2>/dev/null | head -1 || true)
  if [ -z "$tarball" ] || [ "$force" = 1 ]; then
    info "building arm64 Linux dev-proxy test tarball on the host (queued)"
    DELU_APP_FEATURES=dev-proxy "$root/scripts/linux-build.sh" --arch aarch64 --profile test
    tarball=$(latest_linux_tarball || true)
    [ -n "$tarball" ] || die "dev-proxy Linux build produced no tarball"
    cp "$tarball" "$destdir/"
    tarball="$destdir/$(basename "$tarball")"
  fi
  info "linux live artefact: $tarball"
}

nat_ip() {
  # Tart's NAT gateway is 192.168.64.1 on some bridge (not always
  # bridge100: that name holds other networks on this Mac). Find the
  # interface that actually has it; fall back to bridge100's address.
  local ip
  if ifconfig 2>/dev/null | grep -q "inet 192\.168\.64\.1 "; then
    printf '192.168.64.1'
    return
  fi
  ip=$(ifconfig bridge100 2>/dev/null | awk '/inet / {print $2; exit}')
  printf '%s' "${ip:-192.168.64.1}"
}

# Host dev proxy for one live run: bound to the NAT address only, killed
# by the cleanup trap. Key never leaves the host keychain.
start_proxy() { # <rundir>
  local rundir=$1 ip bin n=0
  "$root/scripts/keys.sh" has opencode-go || die "no opencode-go key in the delu-pad-dev keychain (scripts/keys.sh set opencode-go)"
  bin="$root/target/debug/delu-dev-proxy"
  # Always build: an older binary has no --max-calls and would refuse the flag (a no-op when up to date).
  info "building delu-dev-proxy on the host (queued)"
  (cd "$root" && cargo build -p delu-dev-proxy)
  ip=$(nat_ip)
  info "starting dev proxy on $ip:8830 (log $rundir/proxy.log)"
  # The spend cap is enforced here on the host as well as in the guest: the proxy refuses call 41 on.
  "$bin" --host "$ip" --port 8830 --max-calls 40 > "$rundir/proxy.log" 2>&1 &
  PROXY_PID=$!
  while [ $n -lt 30 ]; do
    kill -0 "$PROXY_PID" 2>/dev/null || die "dev proxy exited at once (see $rundir/proxy.log)"
    nc -z "$ip" 8830 >/dev/null 2>&1 && return 0
    sleep 1; n=$((n + 1))
  done
  die "dev proxy did not listen on $ip:8830 (see $rundir/proxy.log)"
}

# Post-run spend audit: the guest guard stops at 40 calls / ~$0.50; a few
# in-flight calls may land past it. Fail only a clear breach.
audit_usage() { # <rundir> ; returns 1 on breach
  local totals="$1/out/usage-totals.txt" calls micro
  [ -f "$totals" ] || { warn "live run produced no usage totals"; return 1; }
  info "usage: $(head -1 "$totals")"
  calls=$(sed -n 's/.*calls=\([0-9]*\).*/\1/p' "$totals" | head -1)
  micro=$(sed -n 's/.*cost_micro_usd=\([0-9]*\).*/\1/p' "$totals" | head -1)
  [ -n "$calls" ] && [ -n "$micro" ] || { warn "usage totals unparsable"; return 1; }
  local mockcalls
  mockcalls=$(sed -n 's/^mock_calls=\([0-9]*\).*/\1/p' "$totals" | head -1)
  if [ -n "$mockcalls" ] && [ "$mockcalls" -gt 0 ]; then
    warn "live run ran the mock model ($mockcalls mock call(s), model=mock): the dev-proxy provider never took effect"
    return 1
  fi
  if [ "$calls" -gt 48 ] || [ "$micro" -gt 600000 ]; then
    warn "spend guard breached: calls=$calls cost_micro_usd=$micro (guard was 40 / 500000)"
    return 1
  fi
  if [ "$calls" -gt 40 ] || [ "$micro" -gt 500000 ]; then
    warn "spend guard overshot slightly (in-flight calls): calls=$calls cost_micro_usd=$micro"
  fi
  return 0
}

# ----------------------------------------------------------------- provision
provision_linux() {
  check_tart
  ensure_free_gb 18 "the Fedora golden image"
  local stage="$root/target/vm-test/provision-linux"
  mkdir -p "$stage"
  cp "$root/scripts/vm/linux-guest.sh" "$stage/linux-guest.sh"
  cp "$root/scripts/vm/proxy-forward.py" "$stage/proxy-forward.py"
  cp "$root/scripts/vm/usage-report.py" "$stage/usage-report.py"
  if vm_exists "$LINUX_BASE"; then
    info "golden $LINUX_BASE exists; refreshing its guest software in place"
  else
    info "cloning $LINUX_IMAGE -> $LINUX_BASE (one-time pull)"
    tart clone "$LINUX_IMAGE" "$LINUX_BASE"
    tart set "$LINUX_BASE" --cpu 4 --memory 4096 --disk-size 30
  fi
  WORK_VM=
  start_vm "$LINUX_BASE" "$root/target/vm-test/provision-linux.log" \
    --dir="provision:$stage:ro"
  wait_for_exec "$LINUX_BASE" "$WAIT_S"
  tart exec "$LINUX_BASE" sudo mkdir -p /mnt/delu-provision
  tart exec "$LINUX_BASE" sudo mount -t virtiofs com.apple.virtio-fs.automount /mnt/delu-provision
  exec_guest "$LINUX_BASE" "$root/target/vm-test/provision-linux-guest.log" \
    /bin/bash /mnt/delu-provision/provision/linux-guest.sh provision
  tart stop "$LINUX_BASE" >/dev/null 2>&1 || true
  wait "$RUN_PID" 2>/dev/null || true; RUN_PID=
  info "linux golden ready: $LINUX_BASE"
  disk_report
}

provision_macos() {
  check_tart
  ensure_free_gb 45 "the macOS golden image"
  local stage="$root/target/vm-test/provision-macos"
  mkdir -p "$stage"
  cp "$root/scripts/vm/macos-guest.sh" "$stage/macos-guest.sh"
  cp "$root/scripts/vm/macos-steps.txt" "$stage/macos-steps.txt"
  cp "$root/scripts/vm/macos-steps-dark.txt" "$stage/macos-steps-dark.txt"
  cp "$root/scripts/vm/macos-steps-live.txt" "$stage/macos-steps-live.txt"
  cp "$root/scripts/vm/proxy-forward.py" "$stage/proxy-forward.py"
  cp "$root/scripts/vm/usage-report.py" "$stage/usage-report.py"
  if vm_exists "$MAC_BASE"; then
    info "golden $MAC_BASE exists; refreshing its guest setup in place"
  else
    info "cloning $MAC_IMAGE -> $MAC_BASE (one-time ~25G pull)"
    tart clone "$MAC_IMAGE" "$MAC_BASE"
    tart set "$MAC_BASE" --cpu 4 --memory 8192 --display 1440x900
  fi
  WORK_VM=
  start_vm "$MAC_BASE" "$root/target/vm-test/provision-macos.log" \
    --dir="provision:$stage:ro"
  wait_for_exec "$MAC_BASE" "$WAIT_S"
  exec_guest "$MAC_BASE" "$root/target/vm-test/provision-macos-guest.log" \
    /bin/zsh "/Volumes/My Shared Files/provision/macos-guest.sh" provision
  tart stop "$MAC_BASE" >/dev/null 2>&1 || true
  wait "$RUN_PID" 2>/dev/null || true; RUN_PID=
  info "macos golden ready: $MAC_BASE"
  disk_report
}

# ---------------------------------------------------------------------- runs
run_linux() { # <session> <shots 0|1> <force-build 0|1> <live 0|1>
  local session=$1 shots=$2 force=$3 live=$4
  check_tart
  vm_exists "$LINUX_BASE" || die "no golden $LINUX_BASE (run: scripts/vm-test.sh provision linux)"
  local run_id rundir distdir
  run_id="linux-$session-$(date +%Y%m%d-%H%M%S)"
  rundir="$root/target/vm-test/$run_id"
  mkdir -p "$rundir/out"
  if [ "$live" = 1 ]; then
    distdir="$root/target/vm-test/dist-linux-live"
    ensure_linux_devproxy_build "$force" "$distdir"
  else
    ensure_linux_build "$force"
    # Only the chosen tarball enters the guest, from a per-run folder: target/dist/linux can hold
    # personal artefacts with a baked key (as scripts/vm-flatpak-test.sh does for its bundle).
    distdir="$rundir/dist"
    mkdir -p "$distdir"
    cp "$(latest_linux_tarball)" "$distdir/"
  fi
  stage_demo "$rundir/demo"
  WORK_VM=$(unique_work_vm delu-linux-run)
  info "clone $LINUX_BASE -> $WORK_VM"
  tart clone "$LINUX_BASE" "$WORK_VM"
  start_vm "$WORK_VM" "$rundir/tart-run.log" \
    --dir="dist:$distdir:ro" \
    --dir="demo:$rundir/demo:ro" \
    --dir="out:$rundir/out"
  wait_for_exec "$WORK_VM" "$WAIT_S"
  [ "$live" = 1 ] && start_proxy "$rundir"
  local code=0
  exec_guest "$WORK_VM" "$rundir/guest-run.log" \
    /usr/local/lib/delu-vm/linux-guest.sh run-all "$session" "$shots" "$live" || code=$?
  info "run dir: $rundir"
  [ -f "$rundir/out/session.txt" ] && info "effective session: $(cat "$rundir/out/session.txt")"
  [ -f "$rundir/out/selftest.exit" ] && info "self-test exit: $(cat "$rundir/out/selftest.exit")"
  [ -f "$rundir/out/idle-cpu.txt" ] && info "idle cpu: $(head -1 "$rundir/out/idle-cpu.txt")"
  if [ "$live" = 1 ]; then
    audit_usage "$rundir" || code=1
  fi
  if [ "$shots" = 1 ]; then
    png_colours "$rundir/out/shot-home.png" || code=1
    local p
    for p in "$rundir"/out/shot-*.png; do
      [ -f "$p" ] || continue
      case $p in *shot-home.png) continue ;; esac
      png_colours "$p" || warn "probe shot near-blank or unreadable: $p"
    done
  fi
  cleanup
  disk_report
  return "$code"
}

run_macos() { # <shots 0|1> <force-build 0|1> <live 0|1>
  local shots=$1 force=$2 live=$3
  check_tart
  vm_exists "$MAC_BASE" || die "no golden $MAC_BASE (run: scripts/vm-test.sh provision macos)"
  ensure_mac_builds "$force"
  local run_id rundir triple
  run_id="macos-$(date +%Y%m%d-%H%M%S)"
  rundir="$root/target/vm-test/$run_id"
  mkdir -p "$rundir/out" "$rundir/dist"
  stage_demo "$rundir/demo"
  triple=$(rustc -vV | sed -n 's/^host: //p')
  cp -Rc "$root/target/delu-mac/Delupad.app" "$rundir/dist/Delupad.app" 2>/dev/null \
    || cp -R "$root/target/delu-mac/Delupad.app" "$rundir/dist/Delupad.app"
  cp -c "$root/target/$triple/desktop-dev/delu-pad" "$rundir/dist/delu-pad-devtools" 2>/dev/null \
    || cp "$root/target/$triple/desktop-dev/delu-pad" "$rundir/dist/delu-pad-devtools"
  WORK_VM=$(unique_work_vm delu-mac-run)
  info "clone $MAC_BASE -> $WORK_VM"
  tart clone "$MAC_BASE" "$WORK_VM"
  start_vm "$WORK_VM" "$rundir/tart-run.log" \
    --dir="dist:$rundir/dist:ro" \
    --dir="demo:$rundir/demo:ro" \
    --dir="out:$rundir/out"
  wait_for_exec "$WORK_VM" "$WAIT_S"
  [ "$live" = 1 ] && start_proxy "$rundir"
  local code=0
  exec_guest "$WORK_VM" "$rundir/guest-run.log" \
    /usr/local/lib/delu-vm/macos-guest.sh run-all "$shots" "$live" || code=$?
  info "run dir: $rundir"
  [ -f "$rundir/out/selftest.exit" ] && info "self-test exit: $(cat "$rundir/out/selftest.exit")"
  if [ "$live" = 1 ]; then
    audit_usage "$rundir" || code=1
  fi
  if [ "$shots" = 1 ]; then
    png_colours "$rundir/out/shots/home.png" || code=1
    local p
    for p in "$rundir"/out/shots/*.png; do
      [ -f "$p" ] || continue
      case $p in *home.png) continue ;; esac
      png_colours "$p" || warn "probe shot near-blank or unreadable: $p"
    done
  fi
  cleanup
  disk_report
  return "$code"
}

prune_cmd() {
  check_tart
  info "tart prune --space-budget 2 (OCI/IPSW caches only; golden VMs are kept)"
  tart prune --space-budget 2
  info "to reclaim everything: rm -rf $TART_HOME  (goldens re-clone on next provision)"
  disk_report
}

# ---------------------------------------------------------------------- main
cmd=${1:-}
case $cmd in
  provision)
    case ${2:-} in
      linux) provision_linux ;;
      macos) provision_macos ;;
      *) usage; die "provision needs linux|macos" ;;
    esac
    ;;
  linux)
    shift
    session=hyprland; shots=0; force=0; live=0
    while [ $# -gt 0 ]; do
      case $1 in
        --session) session=${2:?--session needs hyprland|sway|x11}; shift 2 ;;
        --shots) shots=1; shift ;;
        --build) force=1; shift ;;
        --live) live=1; shift ;;
        *) usage; die "unknown linux flag: $1" ;;
      esac
    done
    case $session in hyprland|sway|x11) ;; *) die "--session must be hyprland|sway|x11" ;; esac
    run_linux "$session" "$shots" "$force" "$live"
    ;;
  macos)
    shift
    shots=0; force=0; live=0
    while [ $# -gt 0 ]; do
      case $1 in
        --shots) shots=1; shift ;;
        --build) force=1; shift ;;
        --live) live=1; shift ;;
        *) usage; die "unknown macos flag: $1" ;;
      esac
    done
    run_macos "$shots" "$force" "$live"
    ;;
  prune) prune_cmd ;;
  -h | --help | help) usage ;;
  *) usage; die "usage: vm-test.sh provision|linux|macos|prune ..." ;;
esac
