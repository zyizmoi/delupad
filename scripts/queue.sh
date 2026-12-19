#!/bin/sh
# Run a command through the system-wide pueue queue (docs/development/build-queue.md).
#
#   scripts/queue.sh <command…>
#   scripts/queue.sh --print-group [<command…>]   (prints the group, caps and priority for that command, then exits)
#
# The command becomes one task in a worker lane (`heavy`, two slots, or `light`, three slots and six
# while no heavy task is running or queued: `refresh_light_parallel` below), chosen by what the
# command is (`lane_for` below), or in `gate` when it runs in the coordinator's pre-merge gate
# checkout or the main CI checkout. DELU_QUEUE_GROUP overrides the group (`rust` is the legacy name
# for the lane choice, `unit` resolves to `light`), DELU_QUEUE_LANE=heavy|light overrides the lane,
# and DELU_QUEUE_HEAVY_GROUP / DELU_QUEUE_LIGHT_GROUP rename the lane groups for the elastic count
# (the regression check's scratch groups). It runs with the caller's working directory and
# environment. A `heavy` task is capped at 6 build jobs and 6 test threads unless the caller set
# those; a `light` task is capped at 3 and 3 (a larger caller value is clamped, because
# cargo-cache.sh exports 6); a `gate` task is uncapped. Its
# output is streamed back here with `pueue follow`, and this script exits with the task's own exit code.
# Per-worktree priority (`queue_priority` below): every task is added with `--priority=N`, from
# DELU_QUEUE_PRIORITY or the per-worktree priority file, and always 0 in the `gate` group.
# Ctrl-C, SIGTERM or SIGHUP kills the queued task before this exits, so a stopped agent does not leave a build running.
#
# It runs the command directly, without the queue, when:
#   - DELU_QUEUED=1, set inside a queued task (a nested call would wait on itself), or
#   - DELU_NO_QUEUE=1, the documented bypass, or
#   - pueued is not reachable (one notice line, so a build never breaks on the queue), or
#   - scripts/warm-worktree.sh is cloning this worktree's target/ and the 120 s wait runs out.
#
# While a worktree warm is in progress (marker target/.delu-warming, written by warm-worktree.sh)
# this waits up to DELU_WARM_TIMEOUT (default 120) seconds first, so the first cargo command of a
# new Orca worktree never races the clone.

set -u

# Runs the command here instead of queueing it, marked so nothing below tries to queue it again.
run_direct() {
  DELU_QUEUED=1
  export DELU_QUEUED
  exec "$@"
}

# True when this process already runs inside a pueue task, even when the task's environment was rebuilt
# by an intermediate runner: Dagu gives each DAG step a clean environment, for one. Queueing a command
# from inside a task would wait on the queue slot that task itself holds, so it runs directly instead.
in_pueue_task() {
  walk_pid=$$
  walk_depth=0
  while [ "$walk_depth" -lt 24 ]; do
    walk_ppid=$(ps -o ppid= -p "$walk_pid" 2> /dev/null | tr -d ' ')
    case $walk_ppid in '' | *[!0-9]*) return 1 ;; esac
    [ "$walk_ppid" -gt 1 ] || return 1
    walk_comm=$(ps -o comm= -p "$walk_ppid" 2> /dev/null || true)
    case $walk_comm in *pueued*) return 0 ;; esac
    walk_pid=$walk_ppid
    walk_depth=$((walk_depth + 1))
  done
  return 1
}

# Which worker lane a command belongs to, by what the command is (docs/development/build-queue.md).
# Prints `heavy` or `light`; anything not recognised is `heavy`, so a new or opaque command (a script,
# `sh -c …`, an unknown cargo subcommand) serialises on one of the heavy slots instead of slipping into a
# light slot uncounted. A leading `nice [-n N]` and a leading shell (`zsh script.sh …`, the web
# build's shape) are skipped to reach the real command. The rules, from the 48 h history to 11 Dec
# 2026 (filtered delu-pad tests: median 23 s, p90 58 s; plain delu-pad clippy: max 39 s; delu-pad
# clippy --all-targets, full delu-pad tests, release builds, web and APK builds: minutes):
#   - release (`--release`/`--profile release`) anything, cargo install, cargo xtask (core-wasm
#     build/clippy): heavy
#   - cargo build: heavy for delu-pad, the default members or --workspace, light for a small crate
#   - cargo check (any package) and cargo fmt: light
#   - cargo clippy: heavy only for delu-pad/default/--workspace with --all-targets, else light
#   - cargo test: heavy for an unfiltered delu-pad/default/--workspace run, light for a filtered run
#     or a small crate. A filtered run whose binary is not built yet compiles the crate (p99 about
#     3 min in the history); it stays light on purpose: capped at 3 jobs it occupies one of three
#     light slots (six while no heavy task is pending), while a heavy slot would queue it behind
#     web/APK builds for longer.
#   - the web, Android, Linux and mac-hot scripts and the macOS release scripts (release.sh,
#     beta-mac.sh, beta-linux.sh, mac-app.sh): heavy; android-check.sh: light (a check)
# No package on the command line is read from the working directory's path (crates/<name>,
# apps/<name>), which is how a cargo run inside a crate directory names its crate.
lane_for() {
  [ "$#" -gt 0 ] || { printf '%s\n' heavy; return; }
  lf_guard=0
  while [ "$#" -gt 0 ] && [ "$lf_guard" -lt 4 ]; do
    lf_guard=$((lf_guard + 1))
    case ${1##*/} in
      nice)
        shift
        if [ "$#" -ge 1 ] && [ "$1" = -n ]; then
          if [ "$#" -ge 3 ]; then shift 2; else shift; fi
        fi
        ;;
      sh | bash | zsh)
        shift
        if [ "$#" -eq 0 ] || [ "$1" = -c ]; then
          printf '%s\n' heavy
          return
        fi
        ;;
      *) break ;;
    esac
  done
  [ "$#" -gt 0 ] || { printf '%s\n' heavy; return; }
  lf_cmd=$1
  lf_base=${lf_cmd##*/}
  case $lf_cmd in
    */platforms/web/build.sh) printf '%s\n' heavy; return ;;
  esac
  case $lf_base in
    android-check.sh) printf '%s\n' light; return ;;
    android-build.sh | linux-build.sh | linux-personal.sh | linux-flatpak.sh | linux-distro-matrix.sh | \
      web-build.sh | mac-hot.sh | ci-local.sh | dagu.sh | release.sh | mac-app.sh | \
      beta-mac.sh | beta-linux.sh) printf '%s\n' heavy; return ;;
  esac
  [ "$lf_base" = cargo ] || { printf '%s\n' heavy; return; }
  shift
  while [ "$#" -gt 0 ]; do
    case $1 in
      --config | --color | -Z)
        if [ "$#" -ge 2 ]; then shift 2; else shift; fi
        ;;
      -*) shift ;;
      +*) shift ;;
      *) break ;;
    esac
  done
  [ "$#" -gt 0 ] || { printf '%s\n' heavy; return; }
  lf_sub=$1
  shift
  # `cargo nextest run` is a test run: same lane rules as `cargo test`. Its other subcommands
  # (list, archive, show-config) are not queued here and run as an unknown command: heavy.
  if [ "$lf_sub" = nextest ]; then
    case ${1:-} in
      run | r)
        lf_sub='test'
        shift
        ;;
      *)
        printf '%s\n' heavy
        return
        ;;
    esac
  fi
  case $lf_sub in
    fmt) printf '%s\n' light; return ;;
    build | check | clippy | test) ;;
    *) printf '%s\n' heavy; return ;;
  esac
  lf_pkgs=
  lf_big=0
  lf_filtered=0
  lf_release=0
  lf_all=0
  lf_after=0
  while [ "$#" -gt 0 ]; do
    lf_a=$1
    shift
    if [ "$lf_after" -eq 1 ]; then
      case $lf_a in -*) ;; *) lf_filtered=1 ;; esac
      continue
    fi
    case $lf_a in
      --) lf_after=1 ;;
      --release) lf_release=1 ;;
      --all-targets) lf_all=1 ;;
      --workspace | --all) lf_big=1 ;;
      -p | --package)
        if [ "$#" -gt 0 ]; then lf_pkgs="$lf_pkgs $1"; shift; fi
        ;;
      --package=*) lf_pkgs="$lf_pkgs ${lf_a#*=}" ;;
      -p*) lf_pkgs="$lf_pkgs ${lf_a#-p}" ;;
      --profile | --cargo-profile)
        if [ "$#" -gt 0 ]; then
          if [ "$1" = release ]; then lf_release=1; fi
          shift
        fi
        ;;
      --profile=* | --cargo-profile=*)
        if [ "${lf_a#*=}" = release ]; then lf_release=1; fi
        ;;
      -E | --filterset)
        # nextest's filterset narrows the run, as a name filter does
        lf_filtered=1
        if [ "$#" -gt 0 ]; then shift; fi
        ;;
      --filterset=* | -E?*) lf_filtered=1 ;;
      -P | --partition | --retries | --test-threads | --build-jobs | --run-ignored | --archive-file | \
        --message-format | --message-format-version | --max-fail | --user-config-file | --config-file | \
        --tool-config-file | --status-level | --final-status-level | --success-output | --failure-output | \
        --show-progress | --max-progress-running | --no-tests | --stress-count | --stress-duration)
        # nextest options that take a value (the nextest profile after -P is not a cargo profile)
        if [ "$#" -gt 0 ]; then shift; fi
        ;;
      --jobs | -j | --target | --target-dir | --manifest-path | --color | --config | --features | -F | \
        --exclude | --bin | --test | --bench | --example)
        if [ "$#" -gt 0 ]; then shift; fi
        ;;
      -*) ;;
      *)
        if [ "$lf_sub" = test ]; then lf_filtered=1; fi
        ;;
    esac
  done
  if [ -z "$lf_pkgs" ]; then
    case $PWD in
      */crates/*) lf_rest=${PWD##*/crates/}; lf_pkgs=" ${lf_rest%%/*}" ;;
      */apps/*) lf_rest=${PWD##*/apps/}; lf_pkgs=" ${lf_rest%%/*}" ;;
      */xtask | */xtask/*) lf_pkgs=' xtask' ;;
    esac
  fi
  case " $lf_pkgs " in *" delu-pad "*) lf_big=1 ;; esac
  if [ -z "$lf_pkgs" ]; then lf_big=1; fi
  if [ "$lf_release" -eq 1 ]; then printf '%s\n' heavy; return; fi
  case $lf_sub in
    check) printf '%s\n' light ;;
    build)
      if [ "$lf_big" -eq 1 ]; then printf '%s\n' heavy; else printf '%s\n' light; fi
      ;;
    clippy)
      if [ "$lf_big" -eq 1 ] && [ "$lf_all" -eq 1 ]; then printf '%s\n' heavy; else printf '%s\n' light; fi
      ;;
    test)
      if [ "$lf_filtered" -eq 1 ]; then printf '%s\n' light;
      elif [ "$lf_big" -eq 1 ]; then printf '%s\n' heavy;
      else printf '%s\n' light; fi
      ;;
  esac
}

# The group a command joins. Precedence: DELU_QUEUE_GROUP (with the legacy names resolved: `unit` is
# the old other-project group and is now `light`; `rust` was the one worker group and now falls
# through to the lane choice, so a checkout still pinning it gets the lane its command belongs to),
# then DELU_QUEUE_LANE=heavy|light (an unrecognised value is ignored), then the coordinator's gate
# and main CI checkouts, which keep their own `gate` slot, then the command's lane (`lane_for`).
# Matches on the repository root, which for those two worktrees ends in /internal-worktrees/gate or
# /internal-worktrees/main-ci (a checkout under one still matches); no extra git call.
queue_group() {
  qg_repo=$1
  shift
  if [ -n "${DELU_QUEUE_GROUP:-}" ]; then
    case $DELU_QUEUE_GROUP in
      unit) printf '%s\n' light; return ;;
      rust) ;;
      *) printf '%s\n' "$DELU_QUEUE_GROUP"; return ;;
    esac
  fi
  case ${DELU_QUEUE_LANE:-} in
    heavy | light) printf '%s\n' "$DELU_QUEUE_LANE"; return ;;
  esac
  case $qg_repo in
    */internal-worktrees/gate | */internal-worktrees/gate/* | */internal-worktrees/main-ci | */internal-worktrees/main-ci/*)
      printf '%s\n' gate
      return
      ;;
  esac
  lane_for "$@"
}

# Per-worktree priority (owner, 13 Dec 2026: beta-related work first, the rest behind it).
# `queue_priority <repo> <group>` prints the integer every `pueue add` below passes as
# `--priority=N` (higher starts first within the group, pueue 4.0.4). Precedence: a valid
# DELU_QUEUE_PRIORITY (an invalid one is ignored, like DELU_QUEUE_LANE), then the first line in
# DELU_QUEUE_PRIORITY_FILE (default the coordinator's machine-local
# ~/Documents/repos/delu-pad/internal-notes/queue-priority.txt) whose first field is
# the checkout basename (${repo##*/}: the git toplevel, or $PWD when there is none, so a run in a
# crate subdirectory still reads as its worktree), then 0. File lines are
# "<worktree-name> <priority>" with `#` comments and blank lines ignored; a missing or unreadable
# file, a missing name, a missing value and a bad value all mean 0 (the first matching line
# wins, bad or not). The `gate` group keeps its own behaviour: always 0, from neither source,
# so the coordinator's slot is never reordered behind or ahead by this file.
priority_file=${DELU_QUEUE_PRIORITY_FILE:-~/Documents/repos/delu-pad/internal-notes/queue-priority.txt}

# Prints $1 normalised (a leading `+` and leading zeros dropped, the sign kept only when
# negative and non-zero), or nothing (return 1) when $1 is not a plain integer. More than nine
# digits is bad: nobody means that as a queue priority, and 999999999 is the largest safe value.
normalize_priority() {
  np_sign=
  case $1 in
    -*) np_sign=-; np_digits=${1#-} ;;
    +*) np_digits=${1#+} ;;
    *) np_digits=$1 ;;
  esac
  case $np_digits in '' | *[!0-9]* | ??????????*) return 1 ;; esac
  while true; do
    case $np_digits in 0?*) np_digits=${np_digits#0} ;; *) break ;; esac
  done
  [ "$np_digits" = 0 ] && np_sign=
  printf '%s%s\n' "$np_sign" "$np_digits"
}

queue_priority() {
  case $2 in gate) printf '0\n'; return ;; esac
  if [ -n "${DELU_QUEUE_PRIORITY:-}" ] && qp_value=$(normalize_priority "$DELU_QUEUE_PRIORITY"); then
    printf '%s\n' "$qp_value"
    return
  fi
  qp_name=${1##*/}
  [ -r "$priority_file" ] || { printf '0\n'; return; }
  # shellcheck disable=SC2034 # qp_line_rest only swallows fields after the value (an inline comment)
  while read -r qp_line_name qp_line_value qp_line_rest || [ -n "${qp_line_name:-}" ]; do
    case $qp_line_name in '' | '#'*) continue ;; esac
    [ "$qp_line_name" = "$qp_name" ] || continue
    if qp_value=$(normalize_priority "${qp_line_value:-}"); then
      printf '%s\n' "$qp_value"
    else
      printf '0\n'
    fi
    return
  done < "$priority_file"
  printf '0\n'
}

# Slots a group is created with when it does not exist yet: the static defaults are heavy (2) and
# light (3, docs/development/build-queue.md); gate and any other group get one. Three is the light
# lane's floor, not its ceiling: it stretches to six while no heavy task is pending (below).
group_parallel() {
  case $1 in light) printf '3\n' ;; heavy) printf '2\n' ;; *) printf '1\n' ;; esac
}

# The elastic light lane (owner, 13 Dec 2026: heavy 2, light 3, and light up to 6 while no heavy
# task is running or queued, after load 37-52 on 18 cores slowed the gates from 2-4 minutes to
# 10-13 minutes). Every lane enqueue (after `pueue add`, so the new task itself counts) and every
# lane waiter that sees its task finish recomputes the light slot count from one
# `pueue status --json`: 3 while any heavy-group task is Running or Queued, 6 when none is, set
# with `pueue parallel N --group light` only when it changes. This script, not the daemon callback
# in pueue.yml, because a callback runs only when a task finishes: it could raise light after the
# last heavy ends but never lower it when a heavy starts, which is the direction that bounds load,
# and pueue.yml is machine-local and unversioned (its callback raises macOS notifications; changing
# it would also need a daemon restart and could not be regression-checked on scratch groups).
# Lowering with `pueue parallel` never stops a running task (pueue only consults the limit when
# scheduling), so when a heavy task arrives up to six light tasks may briefly run beside it until
# they finish; that brief overlap is accepted rather than killing work. Tasks are never reordered
# and `pueue switch` is never used.
#
# Only a task headed for one of the two lane groups refreshes, so gate and custom-group tasks (the
# regression check's throwaway groups) never touch the live lanes. Best-effort throughout: with no
# python3, no daemon or no light group yet (a fresh machine), the task here still runs and reports
# its own exit code.
lane_heavy_group=${DELU_QUEUE_HEAVY_GROUP:-heavy}
lane_light_group=${DELU_QUEUE_LIGHT_GROUP:-light}
refresh_light_parallel() {
  [ "$group" = "$lane_heavy_group" ] || [ "$group" = "$lane_light_group" ] || return 0
  rlp_status=$(pueue status --json 2> /dev/null) || return 0
  rlp_desired=$(printf '%s' "$rlp_status" | python3 -c '
import json
import sys

heavy, light = sys.argv[1], sys.argv[2]
doc = json.load(sys.stdin)
light_group = doc.get("groups", {}).get(light)
if not isinstance(light_group, dict):
    sys.exit(1)
pending = any(
    task.get("group") == heavy
    and isinstance(task.get("status"), dict)
    and ("Running" in task["status"] or "Queued" in task["status"])
    for task in doc.get("tasks", {}).values()
)
desired = 3 if pending else 6
print("" if light_group.get("parallel_tasks") == desired else desired)
' "$lane_heavy_group" "$lane_light_group" 2> /dev/null) || return 0
  [ -n "$rlp_desired" ] || return 0
  pueue parallel "$rlp_desired" --group "$lane_light_group" > /dev/null 2>&1 || true
  return 0
}

# The value a lane sets for one cap variable (CARGO_BUILD_JOBS or RUST_TEST_THREADS), or nothing when
# the caller's value stands. `heavy` fills an unset cap with 6 and keeps a set one. `light` is a
# ceiling of 3: it fills an unset cap and clamps a larger one, because scripts/cargo-cache.sh exports
# CARGO_BUILD_JOBS=6 in every repo shell, so without the clamp a light task would run at 6. A `gate`
# or custom group is uncapped (CI sets its own 3 per Dagu step).
lane_cap_value() {
  case $1 in
    heavy)
      if [ -z "${2:-}" ]; then printf '6\n'; fi
      ;;
    light)
      case $2 in
        '' | *[!0-9]*) printf '3\n' ;;
        *) if [ "$2" -gt 3 ]; then printf '3\n'; fi ;;
      esac
      ;;
  esac
}

# Together the worker lanes stay at 21 worker jobs while a heavy task is pending (2 x 6 + 3 x 3 = 21:
# two heavy at 6, three light at 3), or 18 when none is (six light at 3), on the 18-core reference
# Mac (refresh_light_parallel above).
worker_cap() {
  wc_jobs=$(lane_cap_value "$1" "${CARGO_BUILD_JOBS:-}")
  if [ -n "$wc_jobs" ]; then printf '%s\n' "CARGO_BUILD_JOBS=$wc_jobs"; fi
  wc_jobs=$(lane_cap_value "$1" "${RUST_TEST_THREADS:-}")
  if [ -n "$wc_jobs" ]; then printf '%s\n' "RUST_TEST_THREADS=$wc_jobs"; fi
  return 0
}

apply_worker_cap() {
  wc_jobs=$(lane_cap_value "$1" "${CARGO_BUILD_JOBS:-}")
  if [ -n "$wc_jobs" ]; then CARGO_BUILD_JOBS=$wc_jobs; fi
  wc_jobs=$(lane_cap_value "$1" "${RUST_TEST_THREADS:-}")
  if [ -n "$wc_jobs" ]; then RUST_TEST_THREADS=$wc_jobs; fi
  case $1 in
    heavy | light)
      # cargo-nextest does not read RUST_TEST_THREADS: give it the same cap through its own variable
      # (a value the caller set stands, and so does --test-threads on the command line).
      NEXTEST_TEST_THREADS=${NEXTEST_TEST_THREADS:-$RUST_TEST_THREADS}
      export CARGO_BUILD_JOBS RUST_TEST_THREADS NEXTEST_TEST_THREADS
      ;;
  esac
}

if [ "${1:-}" = --print-group ]; then
  shift
  repo=$(git rev-parse --show-toplevel 2> /dev/null || true)
  [ -n "$repo" ] || repo=$PWD
  group=$(queue_group "$repo" "$@")
  printf '%s\n' "$group"
  worker_cap "$group"
  printf 'QUEUE_PRIORITY=%s\n' "$(queue_priority "$repo" "$group")"
  exit 0
fi

if [ "${DELU_QUEUED:-0}" = 1 ] || [ "${DELU_NO_QUEUE:-0}" = 1 ]; then
  exec "$@"
fi
if [ "$#" -eq 0 ]; then
  echo "usage: scripts/queue.sh <command…>" >&2
  echo "       scripts/queue.sh --print-group [<command…>]" >&2
  exit 2
fi
if in_pueue_task; then
  run_direct "$@"
fi

repo=$(git rev-parse --show-toplevel 2> /dev/null || true)
[ -n "$repo" ] || repo=$PWD
cwd=$PWD
group=$(queue_group "$repo" "$@")
apply_worker_cap "$group"

# Wait for a worktree warm in progress. The marker holds the warming script's pid; a marker whose
# process is gone (or is no longer a warm-worktree.sh) is stale and removed.
marker=$repo/target/.delu-warming
warm_alive() {
  [ -f "$marker" ] || return 1
  pid=$(tr -dc '0-9' < "$marker" 2> /dev/null || true)
  if [ -n "$pid" ] && ps -p "$pid" -o command= 2> /dev/null | grep -q 'warm-worktree'; then
    return 0
  fi
  rm -f "$marker"
  return 1
}
if [ -f "$marker" ]; then
  warm_timeout=${DELU_WARM_TIMEOUT:-120}
  case $warm_timeout in '' | *[!0-9]*) warm_timeout=120 ;; esac
  echo "queue: waiting for the worktree warm (target/ clone) to finish" >&2
  warm_started=$(date +%s)
  while warm_alive; do
    if [ "$(($(date +%s) - warm_started))" -ge "$warm_timeout" ]; then
      echo "queue: warm still running after ${warm_timeout}s; running without waiting" >&2
      rm -f "$marker"
      break
    fi
    sleep 0.2
  done
fi

# One daemon call for reachability and the group list; a missing group is created once with its lane's
# slot count (static defaults: heavy two, light three, gate one; the light lane stretches
# elastically below, docs/development/build-queue.md).
if ! groups=$(pueue --color never group 2> /dev/null); then
  echo "queue: pueued is not reachable; running directly (no queue)" >&2
  run_direct "$@"
fi
case $groups in
  *"Group \"$group\""*) ;;
  *)
    if ! pueue group add "$group" --parallel "$(group_parallel "$group")" > /dev/null 2>&1; then
      # Something else may have created it between the two calls.
      groups=$(pueue --color never group 2> /dev/null || true)
      case $groups in
        *"Group \"$group\""*) ;;
        *)
          echo "queue: cannot create pueue group \"$group\"; running directly (no queue)" >&2
          run_direct "$@"
          ;;
      esac
    fi
    ;;
esac

# The task runs through the system shell, so every argument is single-quoted for it. The existing
# nice level is carried over: the daemon's children start at nice 0, not at the caller's level.
quote() {
  printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}
task=
for arg in "$@"; do
  task="$task $(quote "$arg")"
done
nice_level=${DELU_NICE:-10}
case $nice_level in '' | *[!0-9]*) nice_level=10 ;; esac
if [ "$nice_level" -gt 0 ] && command -v nice > /dev/null 2>&1; then
  task="nice -n $nice_level$task"
fi

repo_name=$(basename "$repo")
common=$(git rev-parse --path-format=absolute --git-common-dir 2> /dev/null || true)
[ -n "$common" ] && repo_name=$(basename "$(dirname "$common")")
worktree_name=$(basename "$cwd")
[ "$worktree_name" = "$repo_name" ] && worktree_name=main
if [ -n "${DELU_QUEUE_LABEL:-}" ]; then
  label="$repo_name/$worktree_name: $(printf '%s' "$DELU_QUEUE_LABEL" | tr '\n' ' ' | cut -c1-90)"
else
  label="$repo_name/$worktree_name: $(printf '%s ' "$@" | tr '\n' ' ' | cut -c1-90)"
fi

priority=$(queue_priority "$repo" "$group")
# The captured environment tells a nested scripts/queue.sh that it is already queued.
DELU_QUEUED=1
export DELU_QUEUED
if ! id=$(pueue add -p --group "$group" --priority="$priority" --label "$label" --working-directory "$cwd" -- "$task" 2> /dev/null); then
  echo "queue: pueue could not add the task; running directly (no queue)" >&2
  run_direct "$@"
fi
case $id in
  '' | *[!0-9]*)
    echo "queue: pueue returned no task id; running directly (no queue)" >&2
    run_direct "$@"
    ;;
esac

# The light lane follows the heavy lane's pending count, this task included (refresh_light_parallel).
refresh_light_parallel

# Ctrl-C, a stopped agent or a closing terminal kills the task, not just this client. A task still
# waiting for a slot (Queued or Stashed) is removed, so it never starts later on its own; kill alone
# may report success on such a task and leave it queued. A running task is killed; remove then fails
# harmlessly and its log stays.
interrupted() {
  trap - INT TERM HUP
  pueue kill "$id" > /dev/null 2>&1 || true
  pueue remove "$id" > /dev/null 2>&1 || true
  refresh_light_parallel
  exit "$1"
}
trap 'interrupted 130' INT
trap 'interrupted 143' TERM
trap 'interrupted 129' HUP

pueue follow "$id"

# Follow returns when the task is done; the wait is cheap insurance if it returned early (a task
# still queued, for one). The interrupt traps stay set until the exit code is read, so a Ctrl-C
# during the wait still removes the task. pueue
# stores the exit code in the task status (Success, Failed(n), Killed), so read it back exactly.
pueue wait -q "$id" > /dev/null 2>&1 || true
code=$(pueue status --json 2> /dev/null | python3 -c '
import json
import sys

task_id = sys.argv[1]
try:
    done = json.load(sys.stdin)["tasks"][task_id]["status"]["Done"]
except (KeyError, TypeError, ValueError):
    sys.exit(1)
result = done.get("result")
if result == "Success":
    print(0)
elif result == "Killed":
    print(143)
elif isinstance(result, dict) and isinstance(result.get("Failed"), int):
    code = result["Failed"]
    # pueue reports a signal death as a negative code; the shell convention is 128 + the signal.
    print(128 - code if code < 0 else code)
else:
    sys.exit(1)
' "$id" 2> /dev/null)
trap - INT TERM HUP
# Our task is done, so the heavy pending count may have dropped (refresh_light_parallel).
refresh_light_parallel
if [ -z "$code" ]; then
  echo "queue: cannot read the exit code of task $id; exiting 1" >&2
  exit 1
fi
exit "$code"
