#!/bin/zsh
# The CI Pixel step (cicd/ci.yaml `pixel-frames`): optional and parallel.
# It runs only when the shared Pixel 7 is attached, unlocked and free (the
# lock in scripts/pixel-lock.sh); otherwise it prints
# `pixel: skipped (<reason>)` and exits 0, so CI stays green on a machine
# without the phone. When it does run, over-budget numbers fail the step:
#
#   1. just apk-personal (personal build, so the owner's phone is never
#      downgraded to a keyless build; the APK stays in target/android and
#      is never copied or published). Installed with `install -r` only,
#      by the probe.
#   2. tools/perf/android_frames_probe.py: cold/warm drawer open and note
#      switch frames against cicd/budgets.json (android.navigation_*), and
#      the idle blink draw against the probe's 10 ms target — a hard gate
#      since the partial-redraw fix (docs/plans/caret-blink-cost.md;
#      blink draw measured 5.0–5.9 ms after, 17.5–19.7 ms before).
#   3. An idle check with the demo library: 30 s of the android_main
#      thread's ticks and voluntary context switches against
#      android.idle_* in cicd/budgets.json.
#   4. Energy by ODPM power rail (slice 1a): one typing capture with
#      tools/perf/android_energy_probe.py, printed per rail (mJ/mW) against the proposed
#      android.energy_* budgets as a WARNING only. It never fails this step until the
#      owner accepts a binding number.
#
# Phone rules honored: no settings changed outside Delupad (no rotation,
# no screen timeout), no uninstall, no pm clear, demo library only, the
# only keyevent ever sent is KEYCODE_WAKEUP, and the app is force-stopped
# at the end (the probe force-stops too). A locked phone is a skip, never
# an unlock attempt.
#
# The personal APK size is a warning line only (see the budgets note on
# android.apk): the personal debug APK is over the proposed 60 MB budget,
# and the release APK keeps its blocking gate in cicd/release-native.yaml.
set -u
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"  # adb lives there on the CI Mac
setopt PIPE_FAIL  # the probe|tee pipeline below must report the probe's exit
root=${0:A:h:h}
cd "$root"
# ADB_SERIAL names the phone; unset, the only attached device is used (none, or several, leaves it empty).
serial=${ADB_SERIAL:-$(adb devices 2> /dev/null | awk 'NR > 1 && $2 == "device" { print $1 }' | awk 'NR == 1 { s = $0 } END { if (NR == 1) print s }')}
package=app.delu.pad
activity=app.delu.pad/.MainActivity
source "$root/scripts/pixel-lock.sh"
lock_dir=$(pixel_lock_dir)
started=0
hb_pid=0

skip() {
  print -r -- "pixel: skipped ($1)"
  exit 0
}

cleanup() {
  # Force-stop and release the lock, but only when this run got past the lock.
  if (( started )); then
    (( hb_pid )) && kill "$hb_pid" 2>/dev/null
    adb -s "$serial" shell am force-stop "$package" >/dev/null 2>&1 || true
    pixel_lock_release
  fi
}
trap cleanup EXIT INT TERM HUP

command -v adb >/dev/null 2>&1 || skip "adb not found"

# Attached as a real device (not unauthorized/offline)?
adb devices 2>/dev/null | awk -v s="$serial" '$1 == s && $2 == "device" { found=1 } END { exit(found ? 0 : 1) }' \
  || skip "Pixel $serial not attached as a device"

# Free? Take the lock for the whole step (released by the cleanup trap).
pixel_lock_acquire || skip "pixel lock held by another worker ($lock_dir)"
started=1
export PIXEL_HOLDER_PID=$$  # the probe's taps guard on this (pixel_input)
pixel_lock_heartbeat_loop & hb_pid=$!
# Heartbeat the lock dir while the step runs (build + probe + idle take
# minutes): a pid in another namespace looks dead to kill -0, so without
# this the lock looks stale after 300 s and can be stolen live (see
# scripts/pixel-lock.sh header).

# Unlocked? KEYCODE_WAKEUP is the only keyevent allowed; then poll the
# read-only dumpsys state briefly (a just-woken screen is not instant).
# A phone that reports the keyguard or never wakes is skipped, never
# unlocked by us.
adb -s "$serial" shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1 || true
unlocked=0
locked=0
for _ in {1..10}; do
  window_dump=$(adb -s "$serial" shell dumpsys window 2>/dev/null || true)
  power_dump=$(adb -s "$serial" shell dumpsys power 2>/dev/null || true)
  if print -r -- "$window_dump" | grep -q 'isKeyguardShowing=true'; then
    locked=1
  fi
  if print -r -- "$window_dump" | grep -q 'isKeyguardShowing=false' \
    && print -r -- "$power_dump" | grep -q 'mWakefulness=Awake'; then
    unlocked=1
    break
  fi
  sleep 0.5
done
(( unlocked )) || skip "phone locked or not awake after KEYCODE_WAKEUP (locked=$locked)"

print -r -- "pixel: $serial attached, unlocked and free; building personal APK"
# The shared Pixel may carry a build from a checkout ahead of this one
# (higher versionCode); `install -r` refuses a downgrade, so build one code
# above the installed one (DELU_VERSION_CODE_MIN in scripts/version.sh).
installed_vc=$(adb -s "$serial" shell dumpsys package "$package" 2>/dev/null | sed -n 's/.*versionCode=\([0-9]*\).*/\1/p' | head -1)
if [[ -n "$installed_vc" ]]; then
  export DELU_VERSION_CODE_MIN=$(( installed_vc + 1 ))
  print -r -- "pixel: installed versionCode $installed_vc; building with DELU_VERSION_CODE_MIN=$DELU_VERSION_CODE_MIN"
fi
just apk-personal
apk="$root/target/android/delu-pad-personal-latest.apk"
[[ -f "$apk" ]] || { echo "pixel: expected personal APK not found: $apk" >&2; exit 1; }

# APK size vs the proposed budget: warning only, never fails this step.
python3 - "$apk" cicd/budgets.json <<'PY'
import json, os, sys
apk, budgets_path = sys.argv[1], sys.argv[2]
size = os.path.getsize(apk)
limit = json.load(open(budgets_path)).get("android.apk", {}).get("max")
verdict = "over (warning only)" if limit and size > limit else "ok"
print(f"pixel apk: {size:,} bytes personal debug APK, proposed max {limit:,} bytes: {verdict} "
      "(blocking gate is the release APK in cicd/release-native.yaml)")
PY

# Frame budgets on the phone (install -r inside the probe). The probe exits
# 1 for a navigation-frame failure and for a blink-draw over its 10 ms
# target alike; this step gates both, so the verdict below reads the
# probe's per-case JSON rows from its log instead of trusting the exit
# code alone. Blink draw is a hard gate since the partial-redraw fix
# (docs/plans/caret-blink-cost.md): measured 5.0–5.9 ms worst over three
# runs after, against 17.5–19.7 ms before.
out_dir="$root/target/pixel-probe/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$out_dir"
probe_rc=0
python3 tools/perf/android_frames_probe.py --apk "$apk" --case all --runs 3 --out "$out_dir" 2>&1 | tee "$out_dir/probe.log" || probe_rc=$?
verdict_rc=0
verdict=$(python3 - "$out_dir/probe.log" "$probe_rc" cicd/budgets.json <<'PY' || verdict_rc=$?
import json, sys
log_path, probe_rc, budgets_path = sys.argv[1], int(sys.argv[2]), sys.argv[3]
rows, blink_worst = [], None
for line in open(log_path):
    line = line.strip()
    if line.startswith('{"case"'):
        try:
            r = json.loads(line)
        except ValueError:
            continue
        rows.append(r)
        b = r.get("blink_draw_worst_ms")
        if b is not None:
            blink_worst = b if blink_worst is None else max(blink_worst, b)
nav_max = json.load(open(budgets_path)).get("android.navigation_frame_ms", {}).get("max") or 33.3
blink_target = 10.0  # the probe's BLINK_BUDGET_MS, unchanged for manual runs
if not rows:
    print(f"pixel frames: probe produced no case rows (exit {probe_rc}); treating as failure")
    sys.exit(1)
over = [f"{r['case']} run {r['run']}: {r.get('worst_ms')}" for r in rows
        if r.get("worst_ms") is None or r["worst_ms"] > nav_max]
if over:
    print(f"pixel frames: FAIL navigation worst over {nav_max} ms ({'; '.join(over)})")
    sys.exit(1)
print(f"pixel frames: navigation worst within {nav_max} ms over {len(rows)} runs")
if blink_worst is not None and blink_worst > blink_target:
    print(f"pixel blink: FAIL blink over target: worst draw {blink_worst:.1f} ms > {blink_target:.1f} ms target")
    sys.exit(1)
if blink_worst is not None:
    print(f"pixel blink: worst draw {blink_worst:.1f} ms within {blink_target:.1f} ms target")
sys.exit(0)
PY
)
print -r -- "$verdict"

# Idle with the demo library, measured the repo way (PERFORMANCE.md,
# "Android at rest"): the android_main thread's ticks (100/s) and voluntary
# context switches from /proc/<pid>/task/<tid>/{stat,status} over 30 s.
# The process-leader counters miss the loop entirely on Android.
#
# Before sampling, dismiss the IME the probe's cases raised (drawer toggle
# open, then scrim close, the probe's own taps): relaunching with the IME
# connection live can spin android_main in an InputConnection reconnect
# loop (100+ text events/s, no frames presented; logcat 10 Dec 2026), which
# is launch state, not idle. Then wait for a calm 5 s slice (on the note,
# nothing scheduled) before the 30 s window; if it never goes calm the
# window still runs and the busy numbers fail the budgets honestly.
idle_rc=0
adb -s "$serial" shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1 || true
adb -s "$serial" shell am start -n "$activity" >/dev/null 2>&1 || idle_rc=1
if (( idle_rc == 0 )); then
  for _ in {1..25}; do
    adb -s "$serial" shell pidof "$package" 2>/dev/null | grep -q . && break
    sleep 0.2
  done
  sleep 5
  pixel_input "$serial" "$package" tap "${DELU_PROBE_TOGGLE_X:-58}" "${DELU_PROBE_TOGGLE_Y:-203}" >/dev/null 2>&1 || true
  sleep 1.5
  pixel_input "$serial" "$package" tap "${DELU_PROBE_SCRIM_X:-950}" "${DELU_PROBE_SCRIM_Y:-1200}" >/dev/null 2>&1 || true
  sleep 2
  idle_out=$(adb -s "$serial" shell sh -s <<'SH' 2>/dev/null || true
pid=$(pidof app.delu.pad)
t=""
for x in /proc/$pid/task/*; do
  [ "$(cat $x/comm 2>/dev/null)" = android_main ] && t=$(basename $x)
done
[ -n "$t" ] || exit 1
ticks() { awk '{print $14 + $15}' /proc/$pid/task/$t/stat; }
voluntary() { awk '/^voluntary_ctxt_switches/ {print $2}' /proc/$pid/task/$t/status; }
calm=0
polls=0
while [ $polls -lt 12 ]; do
  a=$(ticks); v0=$(voluntary)
  sleep 5
  b=$(ticks); v1=$(voluntary)
  polls=$((polls + 1))
  if [ $((b - a)) -le 5 ] && [ $((v1 - v0)) -le 25 ]; then calm=1; break; fi
done
a=$(ticks); v0=$(voluntary)
sleep 30
b=$(ticks); v1=$(voluntary)
echo "ticks_delta=$((b - a)) voluntary_delta=$((v1 - v0)) window_s=30 calm=$calm polls=$polls"
SH
)
  [[ "$idle_out" == ticks_delta=* ]] || idle_rc=1
fi
if (( idle_rc == 0 )); then
  python3 - "$idle_out" cicd/budgets.json <<'PY' || idle_rc=1
import json, sys
vals = dict(kv.split("=") for kv in sys.argv[1].split())
ticks, voluntary, window = int(vals["ticks_delta"]), int(vals["voluntary_delta"]), float(vals["window_s"])
cpu = 100 * (ticks / 100) / window           # 100 ticks/s, one core is 100 %
wakeups = voluntary / window                 # repo method: voluntary switches are the wake-ups
budgets = json.load(open(sys.argv[2]))
cpu_max = budgets.get("android.idle_cpu_pct", {}).get("max")
wake_max = budgets.get("android.idle_ctxt_switches_per_s", {}).get("max")
print(f"pixel idle: android_main cpu {cpu:.2f}% (max {cpu_max}%), voluntary wake-ups {wakeups:.2f}/s (max {wake_max}/s), "
      f"{window:.0f} s with the demo library (calm={vals.get('calm')}, polls={vals.get('polls')})")
failed = (cpu_max is not None and cpu > cpu_max) or (wake_max is not None and wakeups > wake_max)
sys.exit(1 if failed else 0)
PY
else
  echo "pixel idle: could not sample the android_main thread" >&2
fi


# Energy by rail (slice 1a): one typing capture under the lease this step already holds
# (PIXEL_HOLDER_PID=$$ is what the probe's pixel_input guard checks). Warning only: the
# budgets are 'proposed' until the owner accepts them, so an over-max or missing-rails
# result prints a WARNING line and never fails the step.
export PIXEL_HOLDER_PID=$$
energy_rc=0
python3 tools/perf/android_energy_probe.py --scenario typing --apk "$apk" --skip-install \
  --out "$out_dir/energy" 2>&1 | tee "$out_dir/energy.log" || energy_rc=$?
python3 - "$out_dir/energy.log" "$energy_rc" cicd/budgets.json <<'PY' || true
import json, sys
log_path, energy_rc, budgets_path = sys.argv[1], int(sys.argv[2]), sys.argv[3]
budgets = json.load(open(budgets_path))
rows = {}
for line in open(log_path):
    line = line.strip()
    if line.startswith('{"scenario"'):
        try:
            r = json.loads(line)
        except ValueError:
            continue
        rows[r.get("window")] = r
if not rows:
    print(f"pixel energy: WARNING probe produced no rail numbers (exit {energy_rc}); not failing the step (slice 1a, warning first)")
    sys.exit(0)
for window, key in (("typing", "android.energy_typing_mw"), ("idle-tail", "android.energy_idle_mw")):
    r = rows.get(window)
    limit = budgets.get(key, {}).get("max")
    if r is None:
        print(f"pixel energy: WARNING no {window} window in the capture; not failing the step")
        continue
    total = r.get("total_mw")
    top = max(r.get("rails") or [], key=lambda x: x.get("avg_mw") or 0, default=None)
    top_s = f", top rail {top['rail']} {top['avg_mw']:.0f} mW" if top else ", no rails reported (ODPM absent?)"
    if total is None:
        print(f"pixel energy: WARNING {window}: no rail totals{top_s}; not failing the step")
    elif limit is not None and total > limit:
        print(f"pixel energy: WARNING {window} total {total:.0f} mW over proposed max {limit:.0f} mW{top_s} (warning only until the owner accepts the budget)")
    else:
        print(f"pixel energy: {window} total {total:.0f} mW within proposed max {limit} mW{top_s}")
PY
adb -s "$serial" shell am force-stop "$package" >/dev/null 2>&1 || true
if (( verdict_rc != 0 )); then
  echo "pixel: frame budgets failed (see pixel frames FAIL above)" >&2
  exit 1
fi
if (( idle_rc != 0 )); then
  echo "pixel: idle budget failed or sampling failed" >&2
  exit 1
fi
print -r -- "pixel: PASS"
