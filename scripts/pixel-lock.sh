#!/bin/zsh
# The Pixel lock: one holder at a time for the shared Pixel 7 (serial
# YOUR_PIXEL_SERIAL). CI's pixel step (scripts/pixel-perf.sh) takes it, and QA
# workers doing anything with the phone take it the same way, so a CI run
# and a hand session never drive the phone at once.
#
# There is no flock(1) on stock macOS, so the lock is an atomic mkdir: the
# directory under $TMPDIR is the lock, a pid file inside names the holder,
# and a lock whose pid is dead is stale and stolen (by an atomic rename,
# so two stealers cannot both win). Holding it is the caller's process
# lifetime: release on exit (trap) or explicitly.
# Holders whose pid sits in another pid namespace (Orca worker terminals
# see pids >= 2^30, invisible to kill -0 from here) cannot be kept alive by
# the pid alone: pixel_lock_stale then hinges on the lock dir's age, and a
# contender steals a live holder once the dir is older than the stale
# window. Such holders must heartbeat instead (touch the dir every 60 s):
#   pixel_lock_acquire && trap pixel_lock_release EXIT
#   while true; do pixel_lock_heartbeat; sleep 60; done
# A dead holder stops touching, its dir ages past the window, and only then
# is the lock stolen. Never `exec sleep` a namespace pid as the holder.
#
#   scripts/pixel-lock.sh path    print the lock directory path
#   scripts/pixel-lock.sh try     exit 0 if the lock is free, 1 if held
#
# From a zsh or bash script (source this file, then):
#   source scripts/pixel-lock.sh
#   pixel_lock_acquire || { echo "pixel: skipped (lock held)"; exit 0; }
#   trap pixel_lock_release EXIT
#   ... use the phone ...
#
# DELU_PIXEL_LOCK_DIR overrides the path (default $TMPDIR/delu-pixel.lockdir).
pixel_lock_dir() {
  printf '%s\n' "${DELU_PIXEL_LOCK_DIR:-${TMPDIR:-/tmp}/delu-pixel.lockdir}"
}

pixel_lock_holder() {
  cat "$(pixel_lock_dir)/pid" 2>/dev/null || true
}
pixel_lock_stale() {
  # Stale only when the holder pid is gone AND the lock is older than the
  # stale window (DELU_PIXEL_LOCK_STALE_S, default 300): the age grace keeps
  # a fresh lock held even where a recorded pid cannot be signalled from
  # another pid namespace, and a live holder is never stolen however long
  # its step runs.
  local dir pid age stale_s
  dir=$(pixel_lock_dir)
  pid=$(pixel_lock_holder)
  [[ -n "$pid" ]] || return 1
  kill -0 "$pid" 2>/dev/null && return 1
  stale_s=${DELU_PIXEL_LOCK_STALE_S:-300}
  age=$(python3 -c 'import os, sys, time; print(int(time.time() - os.path.getmtime(sys.argv[1])))' "$dir" 2>/dev/null || echo 0)
  (( age > stale_s ))
}


pixel_lock_acquire() {
  local dir pid tries=0
  dir=$(pixel_lock_dir)
  while (( tries < 3 )); do
    if mkdir "$dir" 2>/dev/null; then
      printf '%s\n' "$$" > "$dir/pid"
      return 0
    fi
    if pixel_lock_stale; then
      # Stale lock: the holder died without releasing. Rename it away
      # atomically (only one stealer wins the mv), then retry the mkdir.
      mv "$dir" "$dir.stale.$$" 2>/dev/null && rm -rf -- "$dir.stale.$$"
      tries=$((tries + 1))
      continue
    fi
    return 1
  done
  return 1
}

pixel_lock_release() {
  local dir
  dir=$(pixel_lock_dir)
  # Only remove our own lock (a lock this process did not take is not ours to remove).
  if [[ "$(pixel_lock_holder)" == "$$" ]]; then
    rm -rf -- "$dir"
  fi
}

# Refresh the lock dir's mtime so pixel_lock_stale keeps seeing a live holder
# whose pid kill -0 cannot verify (another pid namespace). No-op unless the
# pid file names this process. Holders loop this every 60 s (see header).
pixel_lock_heartbeat() {
  local dir
  dir=$(pixel_lock_dir)
  if [[ "$(pixel_lock_holder)" == "$$" ]]; then
    touch "$dir"
  fi
}

# Send one `adb shell input` command only under our lease and only while
# <package> is the resumed activity (protocol amendment, 2026-12-11: a lost
# lease once put taps on the launcher). Ownership: the pid file must name
# PIXEL_HOLDER_PID (default $$, the acquiring shell); a separate holder
# process exports its pid there in the driving shell. On any doubt this
# prints why and returns 1 having sent nothing.
#   pixel_input "$serial" app.delu.pad tap 540 1200
pixel_input() {
  local serial=$1 package=$2 expected holder fg
  shift 2
  expected=${PIXEL_HOLDER_PID:-$$}
  holder=$(pixel_lock_holder)
  if [[ -z "$holder" || "$holder" != "$expected" ]]; then
    printf '%s\n' "pixel_input: lease holder is '${holder:-none}', expected $expected; sending nothing" >&2
    return 1
  fi
  fg=$(adb -s "$serial" shell dumpsys activity activities 2>/dev/null | grep -m1 -E 'topResumedActivity|mResumedActivity')
  if [[ "$fg" != *"$package"* ]]; then
    printf '%s\n' "pixel_input: foreground is not $package (${fg:-no resumed activity}); sending nothing" >&2
    return 1
  fi
  adb -s "$serial" shell input "$@"
}

# CLI only when executed, not when sourced (ZSH_EVAL_CONTEXT is "toplevel"
# for an executed script and "toplevel:file" inside a sourced one; unset
# under bash, where sourcing defines the functions only).
if [[ "${ZSH_EVAL_CONTEXT:-}" == "toplevel" ]]; then
  case "${1:-try}" in
    path) pixel_lock_dir ;;
    try)
      if pixel_lock_acquire; then
        echo "pixel-lock: free ($(pixel_lock_dir))"
        pixel_lock_release
        exit 0
      fi
      echo "pixel-lock: held ($(pixel_lock_dir))" >&2
      exit 1
      ;;
    pixel_input)
      shift
      pixel_input "$@"
      exit $?
      ;;
    *)
      echo "usage: scripts/pixel-lock.sh [path|try|pixel_input <serial> <package> <input...>]" >&2
      exit 2
      ;;
  esac
fi
