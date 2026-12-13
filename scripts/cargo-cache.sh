# shellcheck shell=sh
# Sourced by this repo's scripts (and exported by the justfile): a shared compile cache for every checkout, and
# low priority for every build.
# sccache caches compiled dependencies on disk, so a fresh git worktree reuses what another already built.
# Repo-scoped on purpose: nothing changes in ~/.cargo. Missing sccache means plain cargo, no error.
# Set RUSTC_WRAPPER yourself (even to empty) to override.
if [ -z "${RUSTC_WRAPPER+x}" ] && command -v sccache > /dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
fi
# The justfile exports the resolved path (/opt/homebrew/bin/sccache), so match the wrapper's name,
# not only the bare command.
delu_sccache=0
case ${RUSTC_WRAPPER:-} in
  sccache | */sccache) delu_sccache=1 ;;
esac
if [ "$delu_sccache" = 1 ]; then
  export SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE:-30G}
  # The shared server outlives this shell and the worktree that started it, and it makes each
  # compile's temp dir under its own TMPDIR. Worker shells export TMPDIR=$PWD/target/tmp, so a
  # server started from one fails every compile machine-wide once that worktree is removed
  # (13 Dec 2026, twice). Start it only from this stable dir outside every worktree; this shell
  # and its builds keep their own TMPDIR, and SCCACHE_DIR (the cache) is unchanged.
  if [ "$(uname 2> /dev/null)" = Darwin ]; then
    delu_sccache_tmp=$HOME/Library/Caches/delu-sccache/tmp
  else
    delu_sccache_tmp=${XDG_CACHE_HOME:-$HOME/.cache}/delu-sccache/tmp
  fi
  mkdir -p "$delu_sccache_tmp" 2> /dev/null || true
  # Normalize the checkout paths in rustc's arguments, so a dependency compiled in one worktree has the
  # same cache key in another. Without this, every path under the source/target directory differs and the
  # 30 GB cache cannot serve a second checkout (docs/development/worktree-warming.md). sccache reads this
  # list when its server starts, so include every registered worktree: a list that knows only this checkout
  # would miss a sibling. If the running server predates this worktree, restart it once, but only when no
  # compiler is running (below). Set SCCACHE_BASEDIRS to override the computed list.
  delu_basedirs=${SCCACHE_BASEDIRS:-}
  delu_top=
  delu_basedirs_computed=0
  # Recompute after a new worktree appears. A value the user set themselves is kept; a value this script
  # exported on an earlier source (marked below) is refreshed from the current worktree list.
  if [ -z "$delu_basedirs" ] || [ "${DELU_SCCACHE_BASEDIRS:-}" = "$delu_basedirs" ]; then
    delu_basedirs=
    delu_basedirs_computed=1
    delu_main=$(git rev-parse --path-format=absolute --git-common-dir 2> /dev/null || true)
    delu_top=$(git rev-parse --show-toplevel 2> /dev/null || true)
    delu_basedirs=${ORCA_WORKSPACES_ROOT:-$HOME/workspaces/delu-pad}
    [ -z "$delu_main" ] || delu_basedirs="${delu_basedirs}:$(dirname "$delu_main")"
    [ -z "$delu_top" ] || delu_basedirs="${delu_basedirs}:$delu_top"
    # Every worktree, not only the one this shell runs in. `git worktree list` also names the main checkout.
    delu_worktrees=$(git worktree list --porcelain 2> /dev/null | sed -n 's/^worktree //p')
    while IFS= read -r delu_wt; do
      [ -n "$delu_wt" ] || continue
      case ":$delu_basedirs:" in *":$delu_wt:"*) ;; *) delu_basedirs="$delu_basedirs:$delu_wt" ;; esac
    done <<EOF
$delu_worktrees
EOF
  fi
  export SCCACHE_BASEDIRS=$delu_basedirs
  export DELU_SCCACHE_BASEDIRS=$delu_basedirs
  # Start the server now (the nice block below renices it), so no later client in this shell -
  # rustc through the wrapper included - is the one that starts it with this shell's TMPDIR.
  # A running server answers "address in use" at once; a stale one is replaced below.
  TMPDIR="$delu_sccache_tmp" sccache --start-server > /dev/null 2>&1 || true
  # sccache fixes its base-dir list and TMPDIR when the server starts. Restart it once when either
  # is stale: this worktree is not in its base-dir list, or its TMPDIR is missing or inside a
  # worktree (a server started from a worker shell before the stable TMPDIR above). Only when no
  # compiler is running; a build in progress keeps its server and the next idle invocation
  # restarts. A directory lock stops two shells restarting it at once. `sccache --show-stats` is a
  # cheap client call, and prefixed like every server start below, because it starts the server
  # when none is running.
  delu_restart_server=0
  if [ "$delu_basedirs_computed" = 1 ] && [ -n "$delu_top" ]; then
    delu_server_dirs=$(TMPDIR="$delu_sccache_tmp" sccache --show-stats 2> /dev/null | sed -n 's/^Base directories[[:space:]]*//p')
    if ! printf '%s\n' "$delu_server_dirs" | grep -Fq "$delu_top/"; then
      delu_restart_server=1
    fi
  fi
  # The running server's TMPDIR, from its environment (/proc on Linux, ps -E elsewhere). Unreadable
  # or unset leaves the server alone, as before, and so does a different existing dir outside every
  # worktree (only a missing or worktree TMPDIR is ours to replace). delu_basedirs holds the
  # worktree roots when computed above, the caller's list otherwise.
  for delu_pid in $(pgrep -fx '(/[^ ]*/)?sccache' 2> /dev/null); do
    delu_server_tmp=
    if [ -r "/proc/$delu_pid/environ" ]; then
      delu_server_tmp=$(tr '\0' '\n' < "/proc/$delu_pid/environ" 2> /dev/null | sed -n 's/^TMPDIR=//p' | head -n 1)
    else
      delu_server_tmp=$(ps -E -p "$delu_pid" -o command= 2> /dev/null | tr ' ' '\n' | sed -n 's/^TMPDIR=//p' | head -n 1)
    fi
    [ -n "$delu_server_tmp" ] || continue
    [ "$delu_server_tmp" = "$delu_sccache_tmp" ] && continue
    if [ ! -d "$delu_server_tmp" ]; then
      delu_restart_server=1
    else
      delu_oldifs=$IFS
      IFS=:
      # shellcheck disable=SC2086 # colon-split on purpose (delu_basedirs is a colon list)
      for delu_root in $delu_basedirs; do
        case "$delu_server_tmp" in
          "$delu_root"/*) delu_restart_server=1 ;;
        esac
      done
      IFS=$delu_oldifs
    fi
    break
  done
  if [ "$delu_restart_server" = 1 ]; then
    if ! pgrep -x cargo > /dev/null 2>&1 && ! pgrep -x rustc > /dev/null 2>&1 \
      && ! pgrep -x clippy-driver > /dev/null 2>&1; then
      delu_lock=$HOME/.cache/delu-pad/sccache-restart.lock
      mkdir -p "${delu_lock%/*}" 2> /dev/null || true
      if mkdir "$delu_lock" 2> /dev/null; then
        printf '%s\n' "$$" > "$delu_lock/pid"
        # Recheck after taking the lock: another shell may have started a build meanwhile.
        if ! pgrep -x cargo > /dev/null 2>&1 && ! pgrep -x rustc > /dev/null 2>&1 \
          && ! pgrep -x clippy-driver > /dev/null 2>&1; then
          TMPDIR="$delu_sccache_tmp" sccache --stop-server > /dev/null 2>&1 || true
          TMPDIR="$delu_sccache_tmp" sccache --start-server > /dev/null 2>&1 || true
        fi
        rm -rf "$delu_lock"
      else
        # A live owner is restarting it; a stale lock from a killed shell is removed for next time.
        delu_owner=$(cat "$delu_lock/pid" 2> /dev/null || true)
        case "$delu_owner" in
          '' | *[!0-9]*) rm -rf "$delu_lock" ;;
          *) kill -0 "$delu_owner" 2> /dev/null || rm -rf "$delu_lock" ;;
        esac
      fi
    fi
  fi
  unset delu_basedirs delu_main delu_top delu_worktrees delu_wt delu_basedirs_computed
  unset delu_server_dirs delu_lock delu_owner delu_restart_server delu_server_tmp delu_root delu_oldifs delu_pid
fi

# The build queue runs the worker lanes together: two heavy builds at 6 jobs and three light builds
# at 3 (six light while no heavy task is pending; docs/development/build-queue.md; queue.sh clamps a
# light task back to 3, so the 6 exported here is the heavy/default value), so a queued dev build
# can use more of the 18-core reference Mac than CI's three jobs per Dagu step
# (docs/development/build-budget.md). CI's explicit CARGO_BUILD_JOBS=3, the Android personal
# build's 3 and the Linux images' 3 all keep their values; this only fills an unset one.
# The Android debug APK is a single queued dev build, so 6 is in budget.
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-6}

# Low priority, so the owner's interactive apps always win over a build (docs/development/build-budget.md).
# Raises this shell's niceness to DELU_NICE (default 10; 0 turns it off). Every cargo, rustc, wasm-opt and test
# process started from here inherits it. rustc runs inside the sccache server when sccache is the wrapper, and a
# server started from an interactive shell would stay at normal priority for good, so the server is started niced
# too, and a running one is niced (only ever raised, never lowered). macOS only: renice means something else elsewhere.
if [ -z "${DELU_NICED:-}" ] && [ "$(uname 2> /dev/null)" = Darwin ]; then
  delu_nice=${DELU_NICE:-10}
  delu_cur=$(ps -o ni= -p "$$" 2> /dev/null | tr -d ' ')
  case "$delu_nice:$delu_cur" in *[!0-9:-]* | :* | *:) delu_nice=0 delu_cur=0 ;; esac
  if [ "$delu_nice" -gt "$delu_cur" ]; then
    renice -n "$((delu_nice - delu_cur))" -p "$$" > /dev/null 2>&1 || true
    if [ "$delu_sccache" = 1 ]; then
      # The eager start above normally has the server running already, so this answers "address in
      # use" at once; if it missed, the client forks it niced with this shell. Reniced below either way.
      TMPDIR="$delu_sccache_tmp" sccache --start-server > /dev/null 2>&1 || true
      for delu_pid in $(pgrep -fx '(/[^ ]*/)?sccache' 2> /dev/null); do
        delu_scur=$(ps -o nice= -p "$delu_pid" 2> /dev/null | tr -d ' ')
        [ -n "$delu_scur" ] || continue
        [ "$delu_scur" -lt "$delu_nice" ] 2> /dev/null || continue
        renice -n "$((delu_nice - delu_scur))" -p "$delu_pid" > /dev/null 2>&1 || true
      done
    fi
  fi
  export DELU_NICED=1
  unset delu_nice delu_cur delu_pid delu_scur
fi
unset delu_sccache delu_sccache_tmp

# The build queue: the repo's cargo shim goes first on PATH, so a plain `cargo build`, `test`, `clippy`,
# `check` or `xtask core-wasm` becomes one pueue task (scripts/queue.sh, docs/development/build-queue.md).
# The real binary is resolved here, once, and exported: the shim runs it for every other subcommand and
# inside a queued task (DELU_QUEUED=1), so nothing recurses. Skipped outside a checkout of this repo.
delu_repo=${root:-}
if [ -z "$delu_repo" ]; then
  delu_repo=$(git rev-parse --show-toplevel 2> /dev/null || true)
fi
if [ -n "$delu_repo" ] && [ -x "$delu_repo/scripts/queue-bin/cargo" ]; then
  # A parent shell may have remembered the real cargo or a shim from another checkout; a remembered
  # shim would exec itself here (or a deleted path after that worktree went away), so discard it.
  case ${DELU_REAL_CARGO:-} in
    */scripts/queue-bin/cargo) DELU_REAL_CARGO= ;;
  esac
  if [ -n "${DELU_REAL_CARGO:-}" ] && [ ! -x "$DELU_REAL_CARGO" ]; then
    DELU_REAL_CARGO=
  fi
  # Rebuild PATH without any checkout's shim directory: ours goes first and once, and a stale or other
  # checkout's shim can neither shadow it nor be run through a command name the shell hashed earlier.
  delu_rest=$(printf '%s\n' "$PATH" | awk '
    BEGIN { FS = ":"; OFS = ":" }
    {
      out = ""
      for (i = 1; i <= NF; i++)
        if ($i != "" && $i !~ /\/scripts\/queue-bin$/) out = out (out == "" ? "" : OFS) $i
      print out
    }')
  if [ -z "${DELU_REAL_CARGO:-}" ]; then
    DELU_REAL_CARGO=$(PATH=$delu_rest command -v cargo 2> /dev/null || true)
    # This shell may not have ~/.cargo/bin on PATH (the worker shells do not); rustup's default still is.
    if [ -z "$DELU_REAL_CARGO" ] && [ -x "$HOME/.cargo/bin/cargo" ]; then
      DELU_REAL_CARGO=$HOME/.cargo/bin/cargo
    fi
  fi
  if [ -n "${DELU_REAL_CARGO:-}" ]; then
    export DELU_REAL_CARGO
    PATH=$delu_repo/scripts/queue-bin:$delu_rest
    export PATH
    # Forget a cargo path hashed before the PATH change, so the shim resolves again.
    hash -r 2> /dev/null || true
  fi
  unset delu_rest
fi
unset delu_repo

# Every script that sources this also makes sure the repo's git hooks are enabled (no-op once set).
[ -n "${root:-}" ] && [ -x "$root/scripts/install-hooks.sh" ] && "$root/scripts/install-hooks.sh"
true
