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
    *)
      echo "usage: scripts/pixel-lock.sh [path|try]" >&2
      exit 2
      ;;
  esac
fi
