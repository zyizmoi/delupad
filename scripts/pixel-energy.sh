#!/bin/zsh
# Pixel energy by power rail (slice 1a): `just pixel-energy <scenario>` with the scenario
# idle | typing | scrolling | checkme.
#
# This wrapper owns everything the probe must not improvise: the Pixel lease
# (scripts/pixel-lock.sh) with a 60 s heartbeat for the whole build+capture, the
# KEYCODE_WAKEUP-only unlock check (a locked phone stops here and asks; never an unlock
# attempt), and the personal APK build installed with `install -r` only by the probe.
# It exports PIXEL_HOLDER_PID=$$ so the probe's every tap/text/swipe goes through
# pixel_input's holder+foreground guard, and force-stops the app + releases the lease on
# exit. Env: SKIP_BUILD=1 reuses target/android/delu-pad-personal-latest.apk as-is,
# APK=<path> installs that file instead, ADB_SERIAL overrides the default Pixel serial,
# and checkme additionally needs DELU_PROBE_CHECKME_X/Y (see the probe).
set -u
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"  # adb lives there on the CI Mac
root=${0:A:h:h}
cd "$root"
# ADB_SERIAL names the phone; unset, the only attached device is used (none, or several, leaves it empty).
serial=${ADB_SERIAL:-$(adb devices 2> /dev/null | awk 'NR > 1 && $2 == "device" { print $1 }' | awk 'NR == 1 { s = $0 } END { if (NR == 1) print s }')}
package=app.delu.pad
scenario=${1:?usage: pixel-energy.sh <idle|typing|scrolling|checkme>}
shift  # the rest are probe flags (e.g. --out <dir>)
source "$root/scripts/pixel-lock.sh"

started=0
hb_pid=0
cleanup() {
  if (( started )); then
    (( hb_pid )) && kill "$hb_pid" 2>/dev/null
    adb -s "$serial" shell am force-stop "$package" >/dev/null 2>&1 || true
    pixel_lock_release
  fi
}
trap cleanup EXIT INT TERM HUP

command -v adb >/dev/null 2>&1 || { echo "pixel-energy: adb not found" >&2; exit 1; }
adb devices 2>/dev/null | awk -v s="$serial" '$1 == s && $2 == "device" { found=1 } END { exit(found ? 0 : 1) }' \
  || { echo "pixel-energy: Pixel $serial not attached as a device" >&2; exit 1; }

pixel_lock_acquire || { echo "pixel-energy: Pixel lease held by another worker ($(pixel_lock_dir)); retry when free" >&2; exit 1; }
started=1
export PIXEL_HOLDER_PID=$$
pixel_lock_heartbeat_loop & hb_pid=$!

# KEYCODE_WAKEUP is the only keyevent allowed; then prove awake + unlocked read-only.
# A locked phone is a stop-and-ask, never an unlock attempt.
adb -s "$serial" shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1 || true
unlocked=0
for _ in {1..10}; do
  window_dump=$(adb -s "$serial" shell dumpsys window 2>/dev/null || true)
  power_dump=$(adb -s "$serial" shell dumpsys power 2>/dev/null || true)
  if print -r -- "$window_dump" | grep -q 'isKeyguardShowing=false' \
    && print -r -- "$power_dump" | grep -q 'mWakefulness=Awake'; then
    unlocked=1
    break
  fi
  sleep 0.5
done
(( unlocked )) || { echo "pixel-energy: phone locked or not awake after KEYCODE_WAKEUP; unlock it and rerun" >&2; exit 1; }

apk=${APK:-}
if [[ -z "$apk" && -z "${SKIP_BUILD:-}" ]]; then
  # The shared Pixel may carry a build from a checkout ahead of this one (higher
  # versionCode); `install -r` refuses a downgrade, so build one code above the
  # installed one (DELU_VERSION_CODE_MIN in scripts/version.sh), as pixel-perf.sh does.
  installed_vc=$(adb -s "$serial" shell dumpsys package "$package" 2>/dev/null | sed -n 's/.*versionCode=\([0-9]*\).*/\1/p' | head -1)
  if [[ -n "$installed_vc" ]]; then
    export DELU_VERSION_CODE_MIN=$(( installed_vc + 1 ))
    print -r -- "pixel-energy: installed versionCode $installed_vc; building with DELU_VERSION_CODE_MIN=$DELU_VERSION_CODE_MIN"
  fi
  just apk-personal
  apk="$root/target/android/delu-pad-personal-latest.apk"
fi
[[ -n "$apk" ]] || apk="$root/target/android/delu-pad-personal-latest.apk"
[[ -f "$apk" ]] || { echo "pixel-energy: APK not found: $apk (build it first or unset SKIP_BUILD)" >&2; exit 1; }

rc=0
python3 tools/perf/android_energy_probe.py --scenario "$scenario" --apk "$apk" "$@" || rc=$?
exit $rc
