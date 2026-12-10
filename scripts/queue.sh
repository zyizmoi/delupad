#!/bin/sh
# Run a command through the system-wide pueue queue (docs/development/build-queue.md).
#
#   scripts/queue.sh <command…>
#   scripts/queue.sh --print-group    (prints the group and the environment it would set, then exits)
#
# The command becomes one task in the `rust` group, or in `gate` when it runs in the coordinator's
# pre-merge gate checkout or the main CI checkout (DELU_QUEUE_GROUP overrides the group), and runs
# with the caller's working directory and environment. A `rust` task is capped at 6 build jobs and 6
# test threads unless the caller set those; a `gate` task is uncapped. Its output is streamed back
# here with `pueue follow`, and this script exits with the task's own exit code. Ctrl-C, SIGTERM or
# SIGHUP kills the queued task before this exits, so a stopped agent does not leave a build running.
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

# The group a command joins: the coordinator's pre-merge gate checkout and the main CI checkout get
# their own `gate` slot, so a worker build never waits behind a gate or CI run; every other checkout
# is `rust`. DELU_QUEUE_GROUP overrides both. Matches on the repository root, which for those two
# worktrees ends in /internal-worktrees/gate or /internal-worktrees/main-ci (a checkout under one still
# matches); no extra git call.
queue_group() {
  if [ -n "${DELU_QUEUE_GROUP:-}" ]; then
    printf '%s\n' "$DELU_QUEUE_GROUP"
    return
  fi
  case $1 in
    */internal-worktrees/gate | */internal-worktrees/gate/* | */internal-worktrees/main-ci | */internal-worktrees/main-ci/*)
      printf '%s\n' gate
      ;;
    *)
      printf '%s\n' rust
      ;;
  esac
}

# The worker slot's thread cap: a `rust` task runs with 6 build jobs and 6 test threads unless the
# caller set them, so one worker check and one gate or CI run stay about 24 threads together on the
# 18-core reference Mac. A `gate` task is uncapped (CI sets its own 3 per Dagu step). `worker_cap`
# prints the assignments the dry run reports; `apply_worker_cap` exports the same ones.
worker_cap() {
  [ "$1" = rust ] || return 0
  [ -n "${CARGO_BUILD_JOBS:-}" ] || printf '%s\n' CARGO_BUILD_JOBS=6
  [ -n "${RUST_TEST_THREADS:-}" ] || printf '%s\n' RUST_TEST_THREADS=6
}

apply_worker_cap() {
  [ "$1" = rust ] || return 0
  [ -n "${CARGO_BUILD_JOBS:-}" ] || CARGO_BUILD_JOBS=6
  [ -n "${RUST_TEST_THREADS:-}" ] || RUST_TEST_THREADS=6
  export CARGO_BUILD_JOBS RUST_TEST_THREADS
}

if [ "$#" -eq 1 ] && [ "$1" = --print-group ]; then
  repo=$(git rev-parse --show-toplevel 2> /dev/null || true)
  [ -n "$repo" ] || repo=$PWD
  group=$(queue_group "$repo")
  printf '%s\n' "$group"
  worker_cap "$group"
  exit 0
fi

if [ "${DELU_QUEUED:-0}" = 1 ] || [ "${DELU_NO_QUEUE:-0}" = 1 ]; then
  exec "$@"
fi
if [ "$#" -eq 0 ]; then
  echo "usage: scripts/queue.sh <command…>" >&2
  echo "       scripts/queue.sh --print-group" >&2
  exit 2
fi
if in_pueue_task; then
  run_direct "$@"
fi

repo=$(git rev-parse --show-toplevel 2> /dev/null || true)
[ -n "$repo" ] || repo=$PWD
cwd=$PWD
group=$(queue_group "$repo")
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

# One daemon call for reachability and the group list; a missing group is created once with the one
# slot both groups use (rust and gate, docs/development/build-queue.md).
if ! groups=$(pueue --color never group 2> /dev/null); then
  echo "queue: pueued is not reachable; running directly (no queue)" >&2
  run_direct "$@"
fi
case $groups in
  *"Group \"$group\""*) ;;
  *)
    if ! pueue group add "$group" --parallel 1 > /dev/null 2>&1; then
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

# The captured environment tells a nested scripts/queue.sh that it is already queued.
DELU_QUEUED=1
export DELU_QUEUED
if ! id=$(pueue add -p --group "$group" --label "$label" --working-directory "$cwd" -- "$task" 2> /dev/null); then
  echo "queue: pueue could not add the task; running directly (no queue)" >&2
  run_direct "$@"
fi
case $id in
  '' | *[!0-9]*)
    echo "queue: pueue returned no task id; running directly (no queue)" >&2
    run_direct "$@"
    ;;
esac

# Ctrl-C, a stopped agent or a closing terminal kills the task, not just this client.
interrupted() {
  trap - INT TERM HUP
  pueue kill "$id" > /dev/null 2>&1 || pueue remove "$id" > /dev/null 2>&1 || true
  exit "$1"
}
trap 'interrupted 130' INT
trap 'interrupted 143' TERM
trap 'interrupted 129' HUP

pueue follow "$id"
trap - INT TERM HUP

# Follow returns when the task is done; the wait is cheap insurance if it returned early. pueue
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
if [ -z "$code" ]; then
  echo "queue: cannot read the exit code of task $id; exiting 1" >&2
  exit 1
fi
exit "$code"
