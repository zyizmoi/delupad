#!/bin/sh
# Regression check for the build queue (docs/development/build-queue.md).
#
#   scripts/test-queue.sh        (or: just test-queue)
#
# Three properties:
#   1. A call from inside a queued task must not create a second task, even when the runner rebuilt the
#      environment and DELU_QUEUED is gone (Dagu does that to DAG steps). Queueing there would wait on
#      the slot the outer task holds.
#   2. A separate command (another worktree, another cwd) must wait when its group is full, not run
#      beside the tasks that fill it (the 5 Dec 2026 incident).
#   3. A group that does not exist yet is created with two slots, the owner's 8 Dec 2026 decision
#      (docs/development/build-queue.md).
#
# It uses throwaway groups, so no repo's or project's tasks are touched. It skips (exit 0) when pueued
# is unreachable, when pueue/python3 is missing, or when it itself runs inside a pueue task: there every
# queue call runs directly by design (the ancestor check), so the check would measure nothing. That is
# also why it is not a CI step.

set -u

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1

skip() {
  echo "test-queue: skipped: $*"
  exit 0
}

command -v pueue > /dev/null 2>&1 || skip "pueue is not installed"
command -v python3 > /dev/null 2>&1 || skip "python3 is not available"
pueue status > /dev/null 2>&1 || skip "pueued is not reachable"

# Inside a queued task? Then every queue.sh call runs directly by design.
walk_pid=$$
walk_depth=0
while [ "$walk_depth" -lt 24 ]; do
  walk_ppid=$(ps -o ppid= -p "$walk_pid" 2> /dev/null | tr -d ' ')
  case $walk_ppid in '' | *[!0-9]*) break ;; esac
  [ "$walk_ppid" -gt 1 ] || break
  case $(ps -o comm= -p "$walk_ppid" 2> /dev/null || true) in
    *pueued*) skip "running inside a pueue task" ;;
  esac
  walk_pid=$walk_ppid
  walk_depth=$((walk_depth + 1))
done

group=queue-test-$$
auto_group=queue-test-auto-$$
export DELU_QUEUE_GROUP=$group
out=$(mktemp "${TMPDIR:-/tmp}/delu-queue-test.XXXXXX") || {
  echo "test-queue: cannot create a temp file" >&2
  exit 1
}
fail=0

check() {
  if [ "$2" -eq 0 ]; then
    echo "ok: $1"
  else
    echo "FAIL: $1" >&2
    fail=1
  fi
}

group_tasks() {
  pueue status --json | python3 -c '
import json
import sys

group = sys.argv[1]
tasks = json.load(sys.stdin)["tasks"].values()
print(len([t for t in tasks if t.get("group") == group]))
' "$1"
}

group_task_ids() {
  pueue status --json | python3 -c '
import json
import sys

group = sys.argv[1]
print(" ".join(k for k, t in json.load(sys.stdin)["tasks"].items() if t.get("group") == group))
' "$1"
}

# Prints "command TAB start TAB end TAB result" for the one finished task whose command contains the
# marker.
group_task_row() {
  pueue status --json | python3 -c '
import json
import sys

group, marker = sys.argv[1], sys.argv[2]
for task in json.load(sys.stdin)["tasks"].values():
    if task.get("group") != group or marker not in task.get("command", ""):
        continue
    status = task.get("status")
    if not isinstance(status, dict) or "Done" not in status:
        continue
    done = status["Done"]
    print("%s\t%s\t%s\t%s" % (task["command"], done.get("start", ""), done.get("end", ""), done.get("result")))
' "$1" "$2"
}

cleanup() {
  for g in "$group" "$auto_group"; do
    pueue kill --group "$g" > /dev/null 2>&1 || true
    i=0
    while [ "$i" -lt 3 ]; do
      ids=$(group_task_ids "$g" 2> /dev/null || true)
      [ -z "$ids" ] && break
      for id in $ids; do pueue remove "$id" > /dev/null 2>&1 || true; done
      sleep 0.3
      i=$((i + 1))
    done
    ids=$(group_task_ids "$g" 2> /dev/null || true)
    if [ -z "$ids" ]; then
      pueue group remove "$g" > /dev/null 2>&1 || true
    else
      echo "test-queue: leaving group $g: it still has tasks ($ids)" >&2
    fi
  done
  rm -f "$out"
}
trap cleanup 0 1 2 15

# The timing test pins its own group to one slot: the point is that a command queues behind a full group,
# not the production slot count (checked separately below).
if ! pueue group add "$group" --parallel 1 > /dev/null 2>&1; then
  echo "test-queue: cannot create the test group $group" >&2
  exit 1
fi

before=$(group_tasks "$group")
if [ -z "$before" ]; then
  echo "test-queue: cannot read the group's tasks" >&2
  exit 1
fi

# The outer task stands in for a queued CI run: its Dagu-style child has no DELU_QUEUED and must run
# directly inside it. The second command stands in for another worktree and must wait behind the outer
# task, which fills the group's one slot for two seconds.
scripts/queue.sh sh -c 'env -u DELU_QUEUED scripts/queue.sh true; echo outer-ran; sleep 2' > "$out" 2>&1 &
outer=$!
sleep 1
separate_rc=0
(cd crates/delu-md && "$root/scripts/queue.sh" sh -c 'echo separate-ran') >> "$out" 2>&1 || separate_rc=1
wait "$outer"
outer_rc=$?

after=$(group_tasks "$group")
if [ "$after" -eq "$((before + 2))" ]; then added=0; else added=1; fi
check "nested call added no task, separate call added one (tasks $before -> $after)" "$added"

check "outer task exits 0" "$outer_rc"
check "separate command exits 0" "$separate_rc"
grep -q 'outer-ran' "$out"
check "the nested call ran inside the outer task" "$?"
grep -q 'separate-ran' "$out"
check "the separate command ran" "$?"

outer_row=$(group_task_row "$group" 'outer-ran')
separate_row=$(group_task_row "$group" 'separate-ran')
if [ -n "$outer_row" ] && [ -n "$separate_row" ]; then rows=0; else rows=1; fi
check "both tasks are in the group" "$rows"

printf '%s\n%s\n' "$outer_row" "$separate_row" | python3 -c '
from datetime import datetime
import sys

rows = []
for line in sys.stdin:
    line = line.rstrip("\n")
    if not line:
        continue
    command, start, end, result = line.split("\t")
    rows.append((command, datetime.fromisoformat(start), datetime.fromisoformat(end), result))

if len(rows) != 2:
    sys.exit(1)
rows.sort(key=lambda row: row[1])
first, second = rows
if first[3] != "Success" or second[3] != "Success":
    sys.exit(1)
sys.exit(0 if second[1] >= first[2] else 1)
'
overlap_rc=$?
check "the separate command did not start before the outer task ended" "$overlap_rc"

# A group that does not exist yet is created the way a new machine gets it. The first call goes through
# queue.sh's own creation path, and the finished task's group must have the two slots of the owner's
# 8 Dec 2026 decision (docs/development/build-queue.md).
auto_rc=0
DELU_QUEUE_GROUP=$auto_group "$root/scripts/queue.sh" true > /dev/null 2>&1 || auto_rc=1
check "queue.sh runs a task in a group it creates" "$auto_rc"
auto_parallel=$(pueue status --json 2> /dev/null | python3 -c '
import json
import sys
group = json.load(sys.stdin).get("groups", {}).get(sys.argv[1])
value = group.get("parallel_tasks") if isinstance(group, dict) else group
print(value if isinstance(value, int) else "")
' "$auto_group" 2> /dev/null || true)
if [ "$auto_parallel" = 2 ]; then auto_slots=0; else auto_slots=1; fi
check "a missing group is created with two slots (got '$auto_parallel')" "$auto_slots"
for id in $(group_task_ids "$auto_group"); do pueue remove "$id" > /dev/null 2>&1 || true; done
pueue group remove "$auto_group" > /dev/null 2>&1 || true

if [ "$fail" -ne 0 ]; then
  echo "test-queue: FAILED" >&2
  exit 1
fi
echo "test-queue: ok"
