#!/bin/zsh
# History-scrub slice 3 frame check on the shared Pixel 7: while scrubbing
# the compact banner's version track, no frame may exceed the phone frame
# budget (33.3 ms, android.navigation_frame_ms in cicd/budgets.json, the
# history_scrub_frame_ms Android ceiling in docs/plans/history-scrub.md §5).
#
# Run this ONLY after the owner has approved design/mockup-history-scrub.html,
# and as ONE long-lived shell process (the lease + heartbeat below must live
# in the same process for the whole run):
#
#   scripts/pixel-scrub-check.sh        # foreground, or under a harness job
#
# It mirrors scripts/pixel-perf.sh's lease discipline: source the lock,
# acquire it, heartbeat from this same shell, KEYCODE_WAKEUP only (a locked
# phone is a skip, never an unlock attempt), personal APK built one
# versionCode above the installed one and installed with `install -r` only
# by the probe, every tap/swipe through `pixel-lock.sh pixel_input` (the
# probe guards on PIXEL_HOLDER_PID), demo library only, force-stop and
# lease release on every exit path (trap).
#
# The probe case (`scrub` in tools/perf/android_frames_probe.py) drives:
# editor -> more menu -> note sheet History tab -> a version row (opens the
# preview + banner track), then one long swipe along the track under a
# Perfetto capture. Tap/track coordinates are DELU_PROBE_SCRUB_* env
# overrides with layout-estimated defaults; stage screencaps land beside
# each trace (scrubN-menu/history/banner.png) so the first run can be
# calibrated: read them, adjust the env defaults in the probe, rerun.
set -u
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
setopt PIPE_FAIL
root=${0:A:h:h}
cd "$root"
# ADB_SERIAL names the phone; unset, the only attached device is used (none, or several, leaves it empty).
serial=${ADB_SERIAL:-$(adb devices 2> /dev/null | awk 'NR > 1 && $2 == "device" { print $1 }' | awk 'NR == 1 { s = $0 } END { if (NR == 1) print s }')}
package=app.delu.pad
source "$root/scripts/pixel-lock.sh"
lock_dir=$(pixel_lock_dir)
started=0
hb_pid=0

skip() {
  print -r -- "pixel-scrub: skipped ($1)"
  exit 0
}

cleanup() {
  if (( started )); then
    (( hb_pid )) && kill "$hb_pid" 2>/dev/null
    adb -s "$serial" shell am force-stop "$package" >/dev/null 2>&1 || true
    pixel_lock_release
  fi
}
trap cleanup EXIT INT TERM HUP

command -v adb >/dev/null 2>&1 || skip "adb not found"
adb devices 2>/dev/null | awk -v s="$serial" '$1 == s && $2 == "device" { found=1 } END { exit(found ? 0 : 1) }' \
  || skip "Pixel $serial not attached as a device"

pixel_lock_acquire || skip "pixel lock held by another worker ($lock_dir)"
started=1
export PIXEL_HOLDER_PID=$$
( while true; do pixel_lock_heartbeat; sleep 60; done ) & hb_pid=$!

adb -s "$serial" shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1 || true
unlocked=0
locked=0
for _ in {1..10}; do
  window_dump=$(adb -s "$serial" shell dumpsys window 2>/dev/null || true)
  power_dump=$(adb -s "$serial" shell dumpsys power 2>/dev/null || true)
  # Pattern matches, not `print | grep -q`: under PIPE_FAIL a grep -q that
  # exits on its match SIGPIPEs the print side and the pipeline reads as
  # failed however large the dump is.
  if [[ $window_dump == *"isKeyguardShowing=true"* ]]; then
    locked=1
  fi
  if [[ $window_dump == *"isKeyguardShowing=false"* && $power_dump == *"mWakefulness=Awake"* ]]; then
    unlocked=1
    break
  fi
  sleep 0.5
done
(( unlocked )) || skip "phone locked or not awake after KEYCODE_WAKEUP (locked=$locked)"

print -r -- "pixel-scrub: $serial attached, unlocked and free; building personal APK"
installed_vc=$(adb -s "$serial" shell dumpsys package "$package" 2>/dev/null | sed -n 's/.*versionCode=\([0-9]*\).*/\1/p' | head -1)
if [[ -n "$installed_vc" ]]; then
  export DELU_VERSION_CODE_MIN=$(( installed_vc + 1 ))
  print -r -- "pixel-scrub: installed versionCode $installed_vc; building with DELU_VERSION_CODE_MIN=$DELU_VERSION_CODE_MIN"
fi
just apk-personal
apk="$root/target/android/delu-pad-personal-latest.apk"
[[ -f "$apk" ]] || { echo "pixel-scrub: expected personal APK not found: $apk" >&2; exit 1; }

out_dir="$root/target/pixel-scrub/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$out_dir"
probe_rc=0
python3 tools/perf/android_frames_probe.py --apk "$apk" --case scrub --runs "${RUNS:-3}" \
  --out "$out_dir" 2>&1 | tee "$out_dir/probe.log" || probe_rc=$?

verdict_rc=0
verdict=$(python3 - "$out_dir/probe.log" "$probe_rc" cicd/budgets.json <<'PY' || verdict_rc=$?
import json, sys
log_path, probe_rc, budgets_path = sys.argv[1], int(sys.argv[2]), sys.argv[3]
rows = []
for line in open(log_path):
    line = line.strip()
    if line.startswith('{"case"'):
        try:
            rows.append(json.loads(line))
        except ValueError:
            continue
nav_max = json.load(open(budgets_path)).get("android.navigation_frame_ms", {}).get("max") or 33.3
if not rows:
    print(f"pixel scrub: probe produced no case rows (exit {probe_rc}); treating as failure (see stage screencaps in the out dir for calibration)")
    sys.exit(1)
over = [f"run {r['run']}: {r.get('worst_ms')}" for r in rows
        if r.get("worst_ms") is None or r["worst_ms"] > nav_max]
if over:
    print(f"pixel scrub: FAIL worst frame over {nav_max} ms ({'; '.join(over)})")
    sys.exit(1)
worst = max(r["worst_ms"] for r in rows)
print(f"pixel scrub: PASS worst scrub frame {worst:.1f} ms within {nav_max} ms over {len(rows)} runs")
sys.exit(0)
PY
)
print -r -- "$verdict"
adb -s "$serial" shell am force-stop "$package" >/dev/null 2>&1 || true
if (( verdict_rc != 0 )); then
  echo "pixel-scrub: FAIL (see above; traces and stage screencaps in $out_dir)" >&2
  exit 1
fi
print -r -- "pixel-scrub: PASS (traces in $out_dir)"
