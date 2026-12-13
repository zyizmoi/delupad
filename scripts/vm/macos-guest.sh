#!/bin/zsh
# Runs INSIDE the macOS Tart guest (never on the host). Installed to
# /usr/local/lib/delu-vm/macos-guest.sh by `provision`; `run-all` is driven by
# scripts/vm-test.sh over `tart exec`. Shares auto-mount under
# "/Volumes/My Shared Files"/{dist,demo,out} (run) and .../provision.
#
#   macos-guest.sh provision
#   macos-guest.sh run-all <shots 0|1> <live 0|1>
#
# Screenshots use the in-app devtools driver (FDL_SCRIPT `shot`, macOS-only
# capture in-tree); the release .app binary runs `--self-test` first. The
# live phase selects the dev-proxy OpenCode Go provider (no key in the
# guest: the host proxy adds it) and stops at the spend guard.
set -u

LIB=/usr/local/lib/delu-vm
WORK=/tmp/delu-vm-run
SHARES="/Volumes/My Shared Files"
die() { print -u2 "macos-guest: $*"; exit 1; }
log() { print "macos-guest: $*"; }

provision() {
  local stage="$SHARES/provision"
  [[ -f "$stage/macos-guest.sh" ]] || stage="$SHARES"
  [[ -f "$stage/macos-guest.sh" ]] || die "provision share not found at $SHARES (have: $(ls "$SHARES" 2>/dev/null | tr '\n' ' '))"
  # Headless-boot keychain workaround (Tart FAQ: macOS 15+ guests fail
  # headless with SecKeyCreateRandomKey_ios failed on a locked/missing
  # login keychain). This guest is a throwaway clone; an empty-password
  # keychain holds nothing.
  if [[ ! -f "$HOME/Library/Keychains/login.keychain-db" && ! -f "$HOME/Library/Keychains/login.keychain" ]]; then
    security create-keychain -p '' login.keychain || print -u2 "macos-guest: create-keychain failed (continuing)"
  fi
  security unlock-keychain -p '' login.keychain 2>/dev/null || print "macos-guest: login keychain unlock with empty password not applicable"
  # Keep the throwaway guest awake and unlocked for the run.
  defaults write com.apple.screensaver idleTime 0 >/dev/null 2>&1 || true
  defaults write com.apple.screensaver askForPassword -int 0 >/dev/null 2>&1 || true
  sudo mkdir -p "$LIB" || die "sudo mkdir $LIB failed (guest user needs passwordless sudo)"
  sudo rm -f "$LIB/macos-steps.txt" "$LIB/macos-steps-live.txt" "$LIB/macos-steps-dark.txt" "$LIB/proxy-forward.py" "$LIB/usage-report.py"
  sudo install -m 0755 "$stage/macos-guest.sh" "$LIB/macos-guest.sh" || die "install macos-guest.sh failed"
  sudo install -m 0644 "$stage/macos-steps.txt" "$LIB/macos-steps.txt" || die "install macos-steps.txt failed"
  sudo install -m 0644 "$stage/macos-steps-live.txt" "$LIB/macos-steps-live.txt" || die "install macos-steps-live.txt failed"
  sudo install -m 0644 "$stage/macos-steps-dark.txt" "$LIB/macos-steps-dark.txt" || die "install macos-steps-dark.txt failed"
  sudo install -m 0755 "$stage/proxy-forward.py" "$LIB/proxy-forward.py" || die "install proxy-forward.py failed"
  sudo install -m 0755 "$stage/usage-report.py" "$LIB/usage-report.py" || die "install usage-report.py failed"
  sync
  log "provision done: $(sw_vers -productVersion) user=$(whoami)"
}

# Seeds preferences.json in the guest DELU_HOME copy (never a key: the
# provider is the dev-proxy entry, key placeholder discarded by the proxy).
seed_prefs() {
  /usr/bin/python3 - "$1" "$2" <<'PYEOF'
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

seed_appearance() {
  /usr/bin/python3 - "$1" "$2" <<'PYEOF'
import json, os, sys
home, value = sys.argv[1], sys.argv[2]
if os.path.exists(os.path.join(home, ".delu")):
    d = os.path.join(home, ".delu", "library")
else:
    d = home
p = os.path.join(d, "preferences.json")
try:
    data = json.load(open(p))
except Exception:
    data = {}
data["appearance"] = value
json.dump(data, open(p, "w"), indent=2)
print(f"seeded {p} appearance={value!r}")
PYEOF
}

# Harvest evidence for the cold-load stall: Spotlight state/indexer load
# and the app's own log (its "library: listed N entries in Xs" lines time
# the listing itself, in the shots launch and the self-test launches).
collect_diag() {
  local tag=$1
  {
    print "== mdutil -s / (after $tag) =="
    mdutil -s / 2>&1
    print "== mdworker processes =="
    ps aux 2>/dev/null | grep -i "[m]dworker" | head -5
    print "== app logs =="
    ls -lt "$HOME/Library/Logs/delu-pad" 2>&1 | head -5
  } > "$OUT/diag-$tag.txt" 2>&1 || true
  local f
  ls -t "$HOME"/Library/Logs/delu-pad/*.log 2>/dev/null | head -3 | while read -r f; do
    cp "$f" "$OUT/app-log-$tag-$(basename "$f")" 2>/dev/null || true
  done
}

run_all() {
  local shots=${1:-0} live=${2:-0}
  local DIST="$SHARES/dist" DEMO="$SHARES/demo" OUT="$SHARES/out"
  [[ -d "$DIST" && -d "$DEMO" && -d "$OUT" ]] || die "shares missing under $SHARES (have: $(ls "$SHARES" 2>/dev/null | tr '\n' ' '))"
  rm -rf "$WORK"
  mkdir -p "$WORK/home" "$OUT/shots"
  cp -a "$DEMO"/. "$WORK/home"/ || die "demo copy failed"

  local appbin="$DIST/Delupad.app/Contents/MacOS/delu-pad"
  [[ -x "$appbin" ]] || die "release app binary missing: $appbin"
  local devbin="$DIST/delu-pad-devtools"
  local fail=0 st=0
  # Release self-test: compiled-in scenarios, own library under $WORK.
  "$appbin" --self-test "$WORK/selftest-lib" "$OUT/selftest-report.json" > "$OUT/selftest.log" 2>&1
  st=$?
  print "$st" > "$OUT/selftest.exit"
  log "self-test exit $st"
  collect_diag after-selftest
  (( st == 0 )) || fail=1
  local f; for f in "$WORK"/selftest-lib/failed-*.png(N); do cp "$f" "$OUT"/; done

  # ---- live AI phase (dev-proxy provider via the guest forwarder)
  if [[ "$live" == 1 ]]; then
    [[ -x "$devbin" ]] || die "devtools binary missing: $devbin (build it on the host first)"
    seed_prefs "$WORK/home" proxy_open_code_go
    /usr/bin/python3 "$LIB/proxy-forward.py" > "$OUT/forwarder.log" 2>&1 &
    local fwd=$!
    sleep 1
    mkdir -p "$OUT/shots-live"
    # The first launch after the self-test can stall on the loading page
    # past the script's row step (which exits 3); relaunching on the
    # warmed library loads promptly. Up to 3 attempts, guard throughout.
    local attempt=0 calls=0 micro=0 guard=0
    while (( attempt < 3 )); do
      (( attempt++ ))
      sleep 5
      DELU_HOME="$WORK/home" FDL_SCRIPT="$LIB/macos-steps-live.txt" FDL_SHOTS="$OUT/shots-live" \
        "$devbin" > "$OUT/app-live.log" 2>&1 &
      local live_pid=$!
      local i=0 last=-1 idle_n=0
      while (( i < 180 )) && kill -0 $live_pid 2>/dev/null; do
        read -r calls micro <<< "$(/usr/bin/python3 "$LIB/usage-report.py" poll "$OUT/app-live.log" 2>/dev/null || print "0 0_idle")"
        calls=${calls%_idle}; micro=${micro%_idle}
        local mock=0
        mock=$(/usr/bin/python3 "$LIB/usage-report.py" mock "$OUT/app-live.log" 2>/dev/null || print 0)
        if (( mock > 0 && calls == 0 )); then guard=2; break; fi
        if [[ "$calls" != "$last" ]]; then last=$calls; idle_n=0; else (( idle_n++ )); fi
        if (( micro >= 500000 || calls >= 40 )); then guard=1; break; fi
        if (( calls >= 3 && idle_n >= 15 )); then break; fi
        sleep 2; (( i++ ))
      done
      kill $live_pid 2>/dev/null || true
      sleep 1; kill -9 $live_pid 2>/dev/null || true
      wait $live_pid 2>/dev/null || true
      log "live attempt $attempt: calls=$calls cost_micro=$micro guard=$guard"
      (( guard == 2 )) && break
      (( calls > 0 )) && break
    done
    (( calls > 0 )) || fail=1
    /usr/bin/python3 "$LIB/usage-report.py" extract "$OUT/app-live.log" "$OUT/usage.jsonl" "$OUT/usage-totals.txt" \
      || log "usage extract failed"
    [[ -f "$OUT/usage-totals.txt" ]] && cat "$OUT/usage-totals.txt"
    kill $fwd 2>/dev/null || true
    seed_prefs "$WORK/home" not_connected
  fi

  if [[ "$shots" == 1 ]]; then
    [[ -x "$devbin" ]] || die "devtools binary missing: $devbin (build it on the host first)"
    printf 'delu paste probe' | pbcopy 2>/dev/null || true
    DELU_HOME="$WORK/home" FDL_TRACE=1 FDL_SCRIPT="$LIB/macos-steps.txt" FDL_SHOTS="$OUT/shots" \
      "$devbin" > "$OUT/shots.log" 2>&1
    local rc=$?
    log "devtools shots exit $rc"
    (( rc == 0 )) || fail=1
    [[ -s "$OUT/shots/home.png" ]] || fail=1
    collect_diag after-shots
    pbpaste > "$OUT/clipboard.txt" 2>/dev/null || true
    log "clipboard harvest: $(head -c 120 "$OUT/clipboard.txt" 2>/dev/null)"
    # Audit theme launches (best effort): forced Dark pref, then System
    # follow with the guest appearance set to Dark.
    mkdir -p "$OUT/shots-dark" "$OUT/shots-sysdark"
    seed_appearance "$WORK/home" dark || true
    DELU_HOME="$WORK/home" FDL_SCRIPT="$LIB/macos-steps-dark.txt" FDL_SHOTS="$OUT/shots-dark" \
      "$devbin" > "$OUT/shots-dark.log" 2>&1 || log "dark shots launch rc=$?"
    defaults write -g AppleInterfaceStyle Dark >/dev/null 2>&1 || true
    seed_appearance "$WORK/home" "" || true
    DELU_HOME="$WORK/home" FDL_SCRIPT="$LIB/macos-steps-dark.txt" FDL_SHOTS="$OUT/shots-sysdark" \
      "$devbin" > "$OUT/shots-sysdark.log" 2>&1 || log "sysdark shots launch rc=$?"
    defaults delete -g AppleInterfaceStyle >/dev/null 2>&1 || true
    seed_appearance "$WORK/home" "" || true
  fi
  log "run-all done fail=$fail"
  exit $fail
}

case ${1:-} in
  provision) provision ;;
  run-all) run_all "${2:-0}" "${3:-0}" ;;
  *) print -u2 "usage: $0 provision | run-all <shots0|1> <live0|1>"; exit 2 ;;
esac
