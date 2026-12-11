#!/bin/zsh
# The Pixel lock's rules (scripts/pixel-lock.sh): acquire/release, the stale
# steal (dead pid + aged dir only), heartbeat keeping a live holder's dir
# fresh, and pixel_input refusing to send input without ownership or with
# the wrong app in front. Runs against a throwaway lock dir: no phone, no
# network. The foreground refusal uses a bogus serial (dumpsys yields no
# resumed activity), so it holds with or without a phone attached.
set -u
here=${0:A:h}
base=$(mktemp -d "${TMPDIR:-/tmp}/delu-pixel-lock-test.XXXXXX")
export DELU_PIXEL_LOCK_DIR="$base/lock"
export DELU_PIXEL_LOCK_STALE_S=2
trap 'rm -rf "$base"' EXIT
source "$here/pixel-lock.sh"
dir=$(pixel_lock_dir)
fails=0
check() { # check <name> <0=pass>
  if (( $2 == 0 )); then print -r -- "ok    $1"; else print -r -- "FAIL  $1"; fails=$((fails+1)); fi
}
mtime_dir() { python3 -c 'import os,sys; print(os.path.getmtime(sys.argv[1]))' "$dir"; }
backdate() { python3 -c 'import os,sys,time; t=time.time()-10; os.utime(sys.argv[1],(t,t))' "$dir"; }

# Acquire: our pid lands in the pid file; a second acquire by the same live
# pid must fail (not stale while the holder is alive).
pixel_lock_acquire; [[ $(pixel_lock_holder) == $$ ]]; check "acquire writes our pid" $?
pixel_lock_acquire; rc=$?; (( rc != 0 )); check "second acquire fails while holder alive" $?

# Heartbeat refreshes the mtime; without it the aged dir reads stale.
m0=$(mtime_dir); sleep 1.2; pixel_lock_heartbeat; m1=$(mtime_dir)
(( $(python3 -c "print(1 if $m1 > $m0 else 0)") )); check "heartbeat refreshes dir mtime" $?
pixel_lock_release; [[ ! -e "$dir" ]]; check "release removes only our lock" $?
pixel_lock_heartbeat; [[ ! -e "$dir" ]]; check "heartbeat after release is a no-op" $?

# Foreign dead pid (the pid-namespace case: kill -0 cannot see it): a fresh
# dir is never stolen; an aged one is.
mkdir "$dir"; print -r -- 1073741999 > "$dir/pid"
pixel_lock_acquire; rc=$?; (( rc != 0 )); check "fresh foreign lock is not stolen" $?
backdate
pixel_lock_acquire; rc=$?; (( rc == 0 )) && [[ $(pixel_lock_holder) == $$ ]]; check "aged foreign lock is stolen" $?
pixel_lock_release

# pixel_input: wrong expected holder -> send nothing, exit 1 (checked
# before any adb input runs).
mkdir "$dir"; print -r -- $$ > "$dir/pid"
PIXEL_HOLDER_PID=bogus pixel_input bogus-serial app.delu.pad tap 1 1 2>/dev/null; rc=$?
(( rc != 0 )); check "pixel_input refuses a foreign lease" $?
# Right holder, bogus serial: no resumed activity -> refuse, exit 1.
pixel_input bogus-serial app.delu.pad tap 1 1 2>/dev/null; rc=$?
(( rc != 0 )); check "pixel_input refuses without the package in front" $?
# CLI form (tools/perf/android_frames_probe.py shells out to this).
PIXEL_HOLDER_PID=bogus "$here/pixel-lock.sh" pixel_input bogus-serial app.delu.pad tap 1 1 2>/dev/null; rc=$?
(( rc != 0 )); check "CLI pixel_input refuses a foreign lease" $?
pixel_lock_release

# Orphan heartbeat (I03-05): a holder SIGKILLed mid-run must not leave its
# heartbeat touching the lock forever; the loop exits and the lock ages out.
DELU_PIXEL_LOCK_HEARTBEAT_S=1 zsh -c '
  source "$1"; pixel_lock_acquire || exit 3
  pixel_lock_heartbeat_loop & print -r -- $! > "$2"
  sleep 0.5; kill -9 $$' _ "$here/pixel-lock.sh" "$base/hb" 2>/dev/null
hb=$(cat "$base/hb" 2>/dev/null)
sleep 2.5
[[ -n "$hb" ]] && ! kill -0 "$hb" 2>/dev/null; check "heartbeat exits when its holder is killed" $?
[[ -n "$hb" ]] && kill "$hb" 2>/dev/null
backdate
pixel_lock_acquire; rc=$?; (( rc == 0 )) && [[ $(pixel_lock_holder) == $$ ]]; check "a killed holder's lock is stolen once aged" $?
pixel_lock_release

# A pid-less lock dir (holder died between mkdir and the pid write, I03-10):
# fresh, it is held; aged, it is stale.
mkdir "$dir"
pixel_lock_acquire; rc=$?; (( rc != 0 )); check "fresh pid-less lock is not stolen" $?
backdate
pixel_lock_acquire; rc=$?; (( rc == 0 )) && [[ $(pixel_lock_holder) == $$ ]]; check "aged pid-less lock is stolen" $?
pixel_lock_release

# Steal race (I03-10): the dead holder's lock was stolen and re-taken by a
# live contender between our stale check and our rename. Simulated by a
# pixel_lock_stale that swaps the dir before answering "stale".
mkdir "$dir"; print -r -- 1073741999 > "$dir/pid"; backdate
sleep 300 & live=$!
functions[orig_stale]=$functions[pixel_lock_stale]
pixel_lock_stale() { rm -rf -- "$dir"; mkdir "$dir"; print -r -- $live > "$dir/pid"; return 0; }
pixel_lock_acquire; rc=$?
functions[pixel_lock_stale]=$functions[orig_stale]
(( rc != 0 )) && [[ $(pixel_lock_holder) == $live ]]; check "a steal that raced a live holder puts its lock back" $?
kill $live 2>/dev/null; rm -rf -- "$dir"

(( fails == 0 )) && print -r -- "pixel-lock: PASS" || print -r -- "pixel-lock: $fails FAILURES"
exit $(( fails != 0 ))
