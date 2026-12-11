#!/bin/zsh
# Debug build on an Android emulator: build the APK (scripts/android-build.sh), boot the AVD if no device
# is attached, wait for it to boot, install the APK over the old one, launch the app and follow its logcat.
# The app's first launch unpacks the demo library (assets/demo.qmdb) into files/Demo, as the packaged app does;
# later launches keep its edits.
#   scripts/android-dev.sh                       all of it; logcat runs until Ctrl-C
#   AVD=delu_tablet scripts/android-dev.sh       another AVD (default delu_phone)
#   ATTACH_ORCA=1 scripts/android-dev.sh         also runs 'orca emulator attach <avd>'
#   ANDROID_SERIAL=emulator-5554 scripts/android-dev.sh   a particular attached device
#   ABI=x86_64 scripts/android-dev.sh            passed to the build (default arm64-v8a)
# The emulator's own output goes to target/android/emulator-<avd>.log.
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
avd=${AVD:-delu_phone}
apk=$root/target/android/delu-pad-latest.apk
pkg=app.delu.pad

"$root/scripts/android-build.sh"

# Serials of the devices that are online (state "device").
devices() { adb devices | awk 'NR > 1 && $2 == "device" { print $1 }'; }

# An emulator unless ANDROID_SERIAL names a device: the first attached device may be someone's phone (the
# owner's Pixel), and install -r would replace its build.
serial=${ANDROID_SERIAL:-$(devices | grep '^emulator-' | head -1 || true)}
if [ -z "$serial" ]; then
  emulator -list-avds | grep -qx "$avd" || { echo "no AVD named $avd (see emulator -list-avds)" >&2; exit 1; }
  logf=$root/target/android/emulator-$avd.log
  echo "no emulator running (set ANDROID_SERIAL for a device): booting $avd (output in $logf)"
  emulator -avd "$avd" -no-audio >"$logf" 2>&1 &
  tries=0
  until serial=$(devices | grep '^emulator-' | head -1) && [ -n "$serial" ]; do
    tries=$((tries + 1))
    [ $tries -lt 120 ] || { echo "$avd did not come online" >&2; exit 1; }
    sleep 2
  done
fi

echo "waiting for $serial to finish booting"
tries=0
until [ "$(adb -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do
  tries=$((tries + 1))
  [ $tries -lt 180 ] || { echo "$serial did not finish booting" >&2; exit 1; }
  sleep 2
done

adb -s "$serial" install -r "$apk"

launch=$(adb -s "$serial" shell am start -W -n "$pkg/.MainActivity" 2>&1) || true
echo "$launch"
case "$launch" in *Error*) echo "could not start $pkg/.MainActivity" >&2; exit 1 ;; esac

if [ "${ATTACH_ORCA:-0}" = 1 ]; then orca emulator attach "$avd"; fi

pid=
tries=0
until pid=$(adb -s "$serial" shell pidof -s "$pkg" 2>/dev/null | tr -d '\r') && [ -n "$pid" ]; do
  tries=$((tries + 1))
  [ $tries -lt 30 ] || { echo "$pkg is not running" >&2; exit 1; }
  sleep 1
done
echo "logcat for $pkg (pid $pid) on $serial, Ctrl-C to stop"
exec adb -s "$serial" logcat -v time --pid="$pid"
