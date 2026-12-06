#!/bin/zsh
# Debug build of the native macOS app, run on a scratch library (never your own notes).
#   scripts/mac-dev.sh                   build, then run in the foreground (quit the window to stop)
#   WATCH=1 scripts/mac-dev.sh           rebuild and relaunch on changes (needs watchexec)
#   LIB=~/somewhere scripts/mac-dev.sh   another scratch library (default target/demo-home/Umbrella Notes)
#   RESET=1 scripts/mac-dev.sh           copy the demo library again over its target/demo-home copy
#   RELEASE=1 scripts/mac-dev.sh         the release profile (with dev-keys), for true release smoothness; slower to build
# The default build is the dev profile: Cargo.toml optimises every dependency (GPUI, taffy, font shaping) and our own
# crates at opt-level 1, so scrolling is smooth without a release build.
# The default library is the show-off demo (platforms/web/delu-demo staged by platforms/web/demo_library.py --native:
# margin notes, tensions, proposals and pins), copied into target/demo-home/Umbrella Notes. A missing or empty copy is
# seeded; a copy that is there is kept as you left it until RESET=1. LIB=target/dev-library opens the scratch library
# instead: platforms/web/delu-library with the filler counts (demo_filler.py --native). No seeding ever changes a
# library that already has files.
# A watched run sends its app's output to target/mac-dev.log. RUN_NAME=<name> gives a run its own pid file and log
# (target/<name>.pid, target/<name>.log), so two watched runs on two libraries do not stop each other (scripts/mac-demo.sh).
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
app=$root/apps/delu-pad
# About shows this dev build's stamp (scripts/version.sh stamp): the version, the time this launch was
# built and the commit (-dirty on a changed tree). One stamp for the build; the app embeds it.
stamp=$("$root/scripts/version.sh" stamp); export DELU_STAMP="$stamp"
DELU_BUILD_ID=$("$root/scripts/version.sh" build-id); export DELU_BUILD_ID
if [ "${RELEASE:-0}" = 1 ]; then
  profile_args=(--release)
  built=$root/target/release/delu-pad
else
  profile_args=()
  built=$root/target/debug/delu-pad
fi
# The binary runs from inside a minimal "Delu Pad Dev.app" (scripts/dev-bundle.sh) so macOS names the app
# "Delu Pad Dev" in the menu bar, Dock and Cmd-Tab. It is launched directly, not with open: the pid and logs stay ours.
bin=$root/target/dev/"Delu Pad Dev.app"/Contents/MacOS/delu-pad
run=${RUN_NAME:-mac-dev}
case "$run" in (*[!A-Za-z0-9_-]*|'') echo "RUN_NAME must be letters, digits, - or _" >&2; exit 2;; esac
pidfile=$root/target/$run.pid
log=$root/target/$run.log
demo_home="$root/target/demo-home/Umbrella Notes"
lib=${LIB:-$demo_home}
lib=${lib/#\~/$HOME}
# Only a scratch library: under target, this checkout, or the temp folder. Never a real library.
case "$lib" in
  "$root"/target/*|"$root"/*|"${TMPDIR:-/tmp}"/*|/tmp/*|/private/tmp/*|/private/var/folders/*) ;;
  *) echo "refusing: $lib is outside target, the repo and \$TMPDIR (it may be a real library)" >&2; exit 2 ;;
esac

seed() {
  if [ "$lib" = "$demo_home" ]; then
    # The demo with its margin notes, tensions, proposals and pins; RESET=1 rereads the notes and refreshes the times.
    if [ "${RESET:-0}" = 1 ] || [ ! -d "$lib" ] || [ -z "$(ls -A "$lib" 2>/dev/null)" ]; then
      rm -rf "$root/target/demo-home"
      echo "seeding $lib from platforms/web/delu-demo"
      python3 "$root/platforms/web/demo_library.py" "$lib" --native
    else
      echo "keeping $lib as you left it (RESET=1 copies platforms/web/delu-demo again)"
    fi
    return 0
  fi
  if [ -d "$lib" ] && [ -n "$(ls -A "$lib")" ]; then return 0; fi
  echo "seeding $lib from platforms/web/delu-library"
  mkdir -p "$lib"
  cp -R "$root/platforms/web/delu-library/." "$lib"
  python3 "$root/platforms/web/demo_filler.py" "$lib" --native
}

build() {
  # perf-hud: the two personal dev builds (debug and RELEASE=1) carry the Perf HUD; the
  # release, web and CI builds never pass the feature.
  (cd "$root" && cargo build "${profile_args[@]}" -p delu-pad --bin delu-pad --features dev-keys,perf-hud)
}

# Quits the process this script started, and only while it still runs this checkout's binary.
stop_app() {
  [ -f "$pidfile" ] || return 0
  local pid
  pid=$(cat "$pidfile")
  if [ -n "$pid" ] && ps -p "$pid" -o command= 2>/dev/null | grep -qF -- "$bin"; then
    kill "$pid" 2>/dev/null || true
    local i=0
    while kill -0 "$pid" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    kill -0 "$pid" 2>/dev/null && kill -9 "$pid" 2>/dev/null || true
  fi
  rm -f "$pidfile"
}

start_app() {
  stop_app
  "$root/scripts/dev-bundle.sh" "$built" >/dev/null
  DELU_HOME="$lib" "$bin" >>"$log" 2>&1 &
  local pid=$!
  echo $pid > "$pidfile"
  sleep 1
  if kill -0 "$pid" 2>/dev/null; then
    echo "running pid $pid on $lib (output in $log)"
  else
    echo "the app exited at once: see $log" >&2
  fi
}

# One rebuild and relaunch. A failed build leaves the running app as it is.
cycle() {
  if build; then start_app; else echo "build failed: the running app is unchanged" >&2; fi
}

# Stops the watched run: watchexec first, then the app this script started.
wexec=
cleanup_watch() {
  if [ -n "$wexec" ]; then kill "$wexec" 2>/dev/null || true; fi
  stop_app
}

# The command watchexec runs on each change.
if [ "${1:-}" = --cycle ]; then
  cycle
  exit 0
fi

seed
echo "performance overlay: ⌘⇧P (first press turns developer mode on)"

if [ "${WATCH:-0}" = 1 ]; then
  command -v watchexec >/dev/null || { echo "watchexec is not installed: brew install watchexec" >&2; exit 127; }
  trap cleanup_watch EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  cycle
  echo "watching apps/, crates/, vendor/ and the Cargo files (Ctrl-C stops)"
  # --no-vcs-ignore: in a worktree under internal-worktrees/ the VCS ignore rules dropped every change, so they are off here.
  watchexec --postpone --on-busy-update=queue --debounce 500ms --no-vcs-ignore \
    -w "$root/apps" -w "$root/crates" -w "$root/vendor" \
    -w "$root/Cargo.toml" -w "$root/Cargo.lock" \
    -- "$root/scripts/mac-dev.sh" --cycle &
  wexec=$!
  wait "$wexec"
  exit 0
fi

build
"$root/scripts/dev-bundle.sh" "$built" >/dev/null
echo "running $bin on $lib (quit the window to stop)"
exec env DELU_HOME="$lib" "$bin"
