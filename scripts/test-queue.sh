#!/bin/sh
# Regression check for the build queue (docs/development/build-queue.md).
#
#   scripts/test-queue.sh        (or: just test-queue)
#
# Six queue properties:
#   1. A call from inside a queued task must not create a second task, even when the runner rebuilt the
#      environment and DELU_QUEUED is gone (Dagu does that to DAG steps). Queueing there would wait on
#      the slot the outer task holds.
#   2. A separate command (another worktree, another cwd) must wait when its group is full, not run
#      beside the tasks that fill it (the 5 Dec 2026 incident).
#   3. A group that does not exist yet is created with one slot; the worker lanes get their static
#      slot counts instead (`heavy` 2, `light` 3, docs/development/build-queue.md).
#   4. The light lane is elastic: six slots while no heavy task is Running or Queued and back to
#      three as soon as one is, recomputed by queue.sh on every lane enqueue and task finish. It is
#      checked on scratch heavy/light groups named through DELU_QUEUE_HEAVY_GROUP and
#      DELU_QUEUE_LIGHT_GROUP, never the live lanes.
#   5. Every enqueued task passes `--priority=N`: DELU_QUEUE_PRIORITY overrides the per-worktree
#      priority file, a missing file/name/value and a bad value mean 0, and `gate` always gets 0.
#      Checked with --print-group (no daemon), with a stub pueue capturing the `add` arguments,
#      and on the priorities recorded for scratch-group tasks by the real daemon.
#   6. The macOS release packaging queues whole: release.sh, beta-mac.sh, beta-linux.sh and
#      mac-app.sh classify `heavy` (--print-group), and beta-mac.sh reaches release.sh through
#      exactly one queue call (stub queue.sh in a stub repo: label `beta-mac 0.2.0-beta.1`,
#      DELU_QUEUE_PRIORITY passed through, the nested release.sh queues no second task,
#      DELU_NO_QUEUE=1 bypasses, exit 7 comes back; mac-app.sh likewise queues itself once and
#      returns the task's exit). queue.sh itself exits with the queued task's exit code.
# And the lane choice, checked with --print-group before any daemon call: `gate` for the coordinator's
# gate and main CI worktrees (and anything under them), otherwise the lane the command belongs to
# (`heavy` for release builds, full delu-pad tests and clippy-all-targets, the web/Android/Linux
# scripts and anything unrecognised; `light` for checks, fmt, filtered tests, small crates and plain
# delu-pad clippy), with DELU_QUEUE_LANE and DELU_QUEUE_GROUP (`rust` = the lane choice, `unit` =
# `light`) overriding both above the gate. The same section proves the fallbacks that need no daemon:
# DELU_NO_QUEUE runs directly, and a pueue that cannot be reached (a stub that always fails) does too.
#
# It uses throwaway groups, so no repo's or project's tasks are touched. It skips (exit 0) when pueued
# is unreachable, when pueue/python3 is missing, or when it itself runs inside a pueue task: there every
# queue call runs directly by design (the ancestor check), so the check would measure nothing. That is
# also why it is not a CI step. The --print-group and fallback checks need no daemon and run before that skip.

set -u

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1

skip() {
  echo "test-queue: skipped: $*"
  exit 0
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

# The group and cap choice, checked before the pueue probes: --print-group is a dry run (no daemon
# call, no task), so it holds on a machine without pueued. Throwaway checkouts stand in for the
# coordinator's gate and main CI worktrees, a plain repo for every worker. The first output line is
# the group; the lines after it are the environment the task would get (the worker cap).
# Under /tmp, not $TMPDIR: the nogit case below has no git repo of its own and queue.sh falls back
# to $PWD, which only matches the gate path when no enclosing checkout's toplevel is found first
# (a $TMPDIR inside this repo would resolve to this repo and read as a worker checkout).
qg_tmp=$(mktemp -d /tmp/delu-queue-group.XXXXXX) || {
  echo "test-queue: cannot create a temp dir" >&2
  exit 1
}
mkdir -p "$qg_tmp/plain" "$qg_tmp/plain/crates/delu-md" "$qg_tmp/internal-worktrees/gate" \
  "$qg_tmp/internal-worktrees/main-ci" "$qg_tmp/internal-worktrees/gatekeeper" \
  "$qg_tmp/unlisted" \
  "$qg_tmp/nogit/internal-worktrees/gate/sub"
for qg_repo in plain unlisted internal-worktrees/gate internal-worktrees/main-ci internal-worktrees/gatekeeper; do
  git -C "$qg_tmp/$qg_repo" init -q
done
qg_heavy=$(printf 'heavy\nCARGO_BUILD_JOBS=6\nRUST_TEST_THREADS=6\nQUEUE_PRIORITY=0')
qg_light=$(printf 'light\nCARGO_BUILD_JOBS=3\nRUST_TEST_THREADS=3\nQUEUE_PRIORITY=0')
qg_gate=$(printf 'gate\nQUEUE_PRIORITY=0')

# expect_print <what> <checkout> <expected output> [NAME=value…]: runs the dry run in a checkout path
# with a clean queue environment, then with the given assignments.
expect_print() {
  qg_what=$1
  qg_expected=$2
  qg_dir=$3
  shift 3
  qg_printed=$(cd "$qg_tmp/$qg_dir" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
    -u DELU_NO_QUEUE -u DELU_QUEUE_PRIORITY -u CARGO_BUILD_JOBS -u RUST_TEST_THREADS \
    DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority-missing" "$@" "$root/scripts/queue.sh" --print-group 2>&1) \
    || qg_printed=failed
  if [ "$qg_printed" = "$qg_expected" ]; then qg_rc=0; else qg_rc=1; fi
  check "--print-group $qg_what prints '$(printf '%s' "$qg_expected" | tr '\n' ' ')' (got '$(printf '%s' "$qg_printed" | tr '\n' ' ')')" "$qg_rc"
}
expect_print "in a worker checkout (no command: unknown is heavy)" "$qg_heavy" plain
expect_print "in the gate worktree" "$qg_gate" internal-worktrees/gate
expect_print "in the main CI worktree" "$qg_gate" internal-worktrees/main-ci
expect_print "under the gate worktree" "$qg_gate" nogit/internal-worktrees/gate/sub
expect_print "in a lookalike checkout" "$qg_heavy" internal-worktrees/gatekeeper
expect_print "with DELU_QUEUE_GROUP=heavy" "$qg_heavy" internal-worktrees/gate DELU_QUEUE_GROUP=heavy
expect_print "with DELU_QUEUE_GROUP=rust (legacy: the lane choice, no command is heavy)" "$qg_heavy" plain \
  DELU_QUEUE_GROUP=rust
expect_print "with DELU_QUEUE_GROUP=unit (legacy: light)" "$qg_light" plain DELU_QUEUE_GROUP=unit
expect_print "with DELU_QUEUE_LANE=light" "$qg_light" plain DELU_QUEUE_LANE=light
expect_print "with DELU_QUEUE_LANE=bogus (ignored)" "$qg_heavy" plain DELU_QUEUE_LANE=bogus
expect_print "with CARGO_BUILD_JOBS already set" "$(printf 'heavy\nRUST_TEST_THREADS=6\nQUEUE_PRIORITY=0')" plain \
  CARGO_BUILD_JOBS=2

# expect_lane <what> <checkout> <expected output> [NAME=value … ::] <command…>: the dry run for a
# command, with a clean queue environment plus the given assignments before the :: separator.
expect_lane() {
  qg_what=$1
  qg_dir=$2
  qg_expected=$3
  shift 3
  qg_env=
  while [ "$#" -gt 0 ]; do
    case $1 in
      *=*) qg_env="$qg_env $1"; shift ;;
      *) break ;;
    esac
  done
  if [ "$#" -gt 0 ] && [ "$1" = :: ]; then shift; fi
  # shellcheck disable=SC2086 # qg_env is a list of NAME=value assignments on purpose
  qg_printed=$(cd "$qg_tmp/$qg_dir" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
    -u DELU_NO_QUEUE -u DELU_QUEUE_PRIORITY -u CARGO_BUILD_JOBS -u RUST_TEST_THREADS \
    DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority-missing" $qg_env \
    "$root/scripts/queue.sh" --print-group "$@" 2>&1) || qg_printed=failed
  if [ "$qg_printed" = "$qg_expected" ]; then qg_rc=0; else qg_rc=1; fi
  check "--print-group $qg_what prints '$(printf '%s' "$qg_expected" | tr '\n' ' ')' (got '$(printf '%s' "$qg_printed" | tr '\n' ' ')')" "$qg_rc"
}
expect_lane "cargo check -p delu-pad" plain "$qg_light" cargo check -p delu-pad
expect_lane "cargo check (no package)" plain "$qg_light" cargo check
expect_lane "cargo fmt" plain "$qg_light" cargo fmt --all
expect_lane "cargo build --release -p delu-pad" plain "$qg_heavy" cargo build --release -p delu-pad
expect_lane "cargo build -p delu-pad" plain "$qg_heavy" cargo build -p delu-pad
expect_lane "cargo build (no package: the default members)" plain "$qg_heavy" cargo build
expect_lane "cargo build -p delu-md" plain "$qg_light" cargo build -p delu-md
expect_lane "cargo test -p delu-pad (full)" plain "$qg_heavy" cargo test -p delu-pad
expect_lane "cargo test -p delu-pad <filter>" plain "$qg_light" cargo test -p delu-pad some_filter
expect_lane "cargo test -p delu-pad --bin delu-pad <filter> -- --nocapture" plain "$qg_light" \
  cargo test -p delu-pad --bin delu-pad some_filter -- --nocapture
expect_lane "cargo test -p delu-pad --release <filter>" plain "$qg_heavy" \
  cargo test -p delu-pad --release some_filter
expect_lane "cargo nextest run -p delu-pad (full)" plain "$qg_heavy" cargo nextest run -p delu-pad
expect_lane "cargo nextest run -p delu-pad <filter>" plain "$qg_light" cargo nextest run -p delu-pad some_filter
expect_lane "cargo nextest run -p delu-pad -E <filterset>" plain "$qg_light" \
  cargo nextest run -p delu-pad -E 'test(some_filter)'
expect_lane "cargo nextest run -p delu-pad -P ci (the value is no filter)" plain "$qg_heavy" \
  cargo nextest run -p delu-pad -P ci
# A full run with the output options a person or xtask test-affected passes: their values are no filter, or the
# run is taken for a filtered one and gets the light lane's three test threads (a full delu-pad run did, for
# an hour of every day it was run).
expect_lane "cargo nextest run -p delu-pad --status-level slow --final-status-level fail (full)" plain "$qg_heavy" \
  cargo nextest run -p delu-pad --no-fail-fast --status-level slow --final-status-level fail
expect_lane "cargo nextest run -p delu-pad --no-tests pass --failure-output final (full)" plain "$qg_heavy" \
  cargo nextest run -p delu-pad --no-tests pass --failure-output final
expect_lane "cargo nextest run -p delu-pad --status-level slow <filter>" plain "$qg_light" \
  cargo nextest run -p delu-pad --status-level slow some_filter
expect_lane "cargo nextest run -p delu-pad --cargo-profile release" plain "$qg_heavy" \
  cargo nextest run -p delu-pad --cargo-profile release some_filter
expect_lane "cargo nextest run -p delu-md (small crate, full)" plain "$qg_light" cargo nextest run -p delu-md
expect_lane "cargo nextest list is not a test run (unknown: heavy)" plain "$qg_heavy" cargo nextest list -p delu-md
expect_lane "cargo test -p delu-md (small crate, full)" plain "$qg_light" cargo test -p delu-md
expect_lane "cargo test --workspace" plain "$qg_heavy" cargo test --workspace
expect_lane "cargo test --workspace --exclude foo (the value is no filter)" plain "$qg_heavy" \
  cargo test --workspace --exclude foo
expect_lane "cargo test -p delu-pad -F devtools (the value is no filter)" plain "$qg_heavy" \
  cargo test -p delu-pad -F devtools
expect_lane "cargo test in crates/delu-md (package from the path)" plain/crates/delu-md "$qg_light" cargo test
expect_lane "cargo clippy -p delu-pad --all-targets" plain "$qg_heavy" cargo clippy -p delu-pad --all-targets
expect_lane "cargo clippy --all-targets (no package)" plain "$qg_heavy" cargo clippy --all-targets
expect_lane "cargo clippy -p delu-pad (plain)" plain "$qg_light" cargo clippy -p delu-pad
expect_lane "cargo clippy -p delu-md --all-targets" plain "$qg_light" cargo clippy -p delu-md --all-targets
expect_lane "cargo xtask core-wasm clippy" plain "$qg_heavy" cargo xtask core-wasm clippy
expect_lane "cargo install x" plain "$qg_heavy" cargo install x
expect_lane "cargo doc -p delu-md (unrecognised subcommand is heavy)" plain "$qg_heavy" cargo doc -p delu-md
expect_lane "android-build.sh" plain "$qg_heavy" "$qg_tmp/plain/scripts/android-build.sh" --personal
expect_lane "android-check.sh" plain "$qg_light" "$qg_tmp/plain/scripts/android-check.sh"
expect_lane "the web build (zsh …/platforms/web/build.sh)" plain "$qg_heavy" zsh "$qg_tmp/plain/platforms/web/build.sh"
expect_lane "linux-build.sh" plain "$qg_heavy" "$qg_tmp/plain/scripts/linux-build.sh"
expect_lane "release.sh" plain "$qg_heavy" "$qg_tmp/plain/scripts/release.sh"
expect_lane "beta-mac.sh" plain "$qg_heavy" "$qg_tmp/plain/scripts/beta-mac.sh"
expect_lane "beta-linux.sh" plain "$qg_heavy" "$qg_tmp/plain/scripts/beta-linux.sh"
expect_lane "mac-app.sh" plain "$qg_heavy" "$qg_tmp/plain/scripts/mac-app.sh"
expect_lane "mac-app.sh via zsh" plain "$qg_heavy" zsh "$qg_tmp/plain/scripts/mac-app.sh"
expect_lane "an opaque sh -c" plain "$qg_heavy" sh -c 'cargo check -p delu-md'
expect_lane "an unknown command" plain "$qg_heavy" /usr/bin/some-tool run
expect_lane "cargo check in the gate worktree (gate wins over the lane)" internal-worktrees/gate "$qg_gate" \
  cargo check -p delu-md
expect_lane "DELU_QUEUE_LANE=light over a release build" plain "$qg_light" \
  DELU_QUEUE_LANE=light :: cargo build --release -p delu-pad
expect_lane "DELU_QUEUE_GROUP=rust over cargo check (the alias classifies)" plain "$qg_light" \
  DELU_QUEUE_GROUP=rust :: cargo check -p delu-md
expect_lane "a light cap clamps CARGO_BUILD_JOBS=6 (the cargo-cache.sh default)" plain "$qg_light" \
  CARGO_BUILD_JOBS=6 :: cargo check -p delu-md
expect_lane "a light cap keeps CARGO_BUILD_JOBS=2" plain "$(printf 'light\nRUST_TEST_THREADS=3\nQUEUE_PRIORITY=0')" \
  CARGO_BUILD_JOBS=2 :: cargo check -p delu-md

# Per-worktree priority, also --print-group only: the QUEUE_PRIORITY line queue.sh passes to
# `pueue add --priority=N`. DELU_QUEUE_PRIORITY_FILE points the lookup at throwaway files (the
# default is the coordinator's machine-local file, which no check may depend on). The name is
# the checkout basename (the git toplevel), so crates/delu-md inside `plain` still reads `plain`.
printf '# a comment\n\nplain 50\nplain 99\ngatekeeper 007\ngate 99\n' > "$qg_tmp/priority.txt"
printf 'unlisted\t30 # an inline comment\n' >> "$qg_tmp/priority.txt"
printf 'plain\n' > "$qg_tmp/priority-novalue.txt"
printf 'plain bogus\n' > "$qg_tmp/priority-bad.txt"

# expect_priority <what> <checkout> <expected priority> [NAME=value…]: the dry run's priority.
expect_priority() {
  pr_what=$1
  pr_dir=$2
  pr_expected=$3
  shift 3
  pr_printed=$(cd "$qg_tmp/$pr_dir" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
    -u DELU_NO_QUEUE -u DELU_QUEUE_PRIORITY -u CARGO_BUILD_JOBS -u RUST_TEST_THREADS "$@" \
    "$root/scripts/queue.sh" --print-group 2>&1) || pr_printed=failed
  pr_priority=$(printf '%s\n' "$pr_printed" | sed -n 's/^QUEUE_PRIORITY=//p')
  if [ "$pr_priority" = "$pr_expected" ]; then pr_rc=0; else pr_rc=1; fi
  check "--print-group priority $pr_what is $pr_expected (got '$pr_priority' from '$(printf '%s' "$pr_printed" | tr '\n' ' ')')" "$pr_rc"
}
expect_priority "from the file (first matching line wins; comment and blank line skipped)" plain 50 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt"
expect_priority "in a crate subdirectory (the checkout basename, not the cwd)" plain/crates/delu-md 50 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt"
expect_priority "normalised (leading zeros dropped)" internal-worktrees/gatekeeper 7 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt"
expect_priority "tab-separated with an inline comment" unlisted 30 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt"
expect_priority "when the name is missing from the file" unlisted 0 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority-bad.txt"
expect_priority "when the value is missing" plain 0 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority-novalue.txt"
expect_priority "when the value is bad" plain 0 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority-bad.txt"
expect_priority "when the file is missing" plain 0 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority-missing"
expect_priority "with DELU_QUEUE_PRIORITY=-5 overriding the file" plain -5 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt" DELU_QUEUE_PRIORITY=-5
expect_priority "with DELU_QUEUE_PRIORITY=007 normalised" plain 7 \
  DELU_QUEUE_PRIORITY=007
expect_priority "with a bad DELU_QUEUE_PRIORITY ignored (the file still applies)" plain 50 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt" DELU_QUEUE_PRIORITY=bogus
expect_priority "in the gate worktree (the file is ignored there)" internal-worktrees/gate 0 \
  DELU_QUEUE_PRIORITY_FILE="$qg_tmp/priority.txt"
expect_priority "in the gate worktree (DELU_QUEUE_PRIORITY is ignored there too)" internal-worktrees/gate 0 \
  DELU_QUEUE_PRIORITY=99

# The fallbacks, with no daemon: DELU_NO_QUEUE runs the command directly, and so does an unreachable
# pueued (a stub first on PATH that always fails; queue.sh must never break a build on the queue).
mkdir -p "$qg_tmp/fakebin"
printf '#!/bin/sh\nexit 1\n' > "$qg_tmp/fakebin/pueue"
chmod +x "$qg_tmp/fakebin/pueue"
qg_direct=$(cd "$qg_tmp/plain" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
  DELU_NO_QUEUE=1 "$root/scripts/queue.sh" sh -c 'echo direct-ran' 2>&1) || qg_direct=failed
case $qg_direct in *direct-ran*) qg_rc=0 ;; *) qg_rc=1 ;; esac
check "DELU_NO_QUEUE=1 runs directly (got '$qg_direct')" "$qg_rc"
qg_direct=$(cd "$qg_tmp/plain" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
  -u DELU_NO_QUEUE PATH="$qg_tmp/fakebin:$PATH" "$root/scripts/queue.sh" sh -c 'echo fallback-ran' 2>&1) \
  || qg_direct=failed
case $qg_direct in *fallback-ran*) qg_rc=0 ;; *) qg_rc=1 ;; esac
check "an unreachable pueued runs directly (got '$qg_direct')" "$qg_rc"

# The release packaging guard, with a stub queue.sh for the daemon client: it records its arguments
# and environment, then runs the command the way a queued task would (DELU_QUEUED=1), or (mode
# fail) exits with a chosen code without running it. beta-mac.sh in a stub repo must reach
# release.sh through exactly one queue call, labelled "beta-mac 0.2.0-beta.1" with
# DELU_QUEUE_PRIORITY passed through untouched; the nested release.sh queues no second task, and
# its exit code (7) reaches beta-mac's caller. mac-app.sh must queue itself once, labelled
# "mac-app <version>", and return the task's exit.
rq_tmp=$(mktemp -d /tmp/delu-release-queue.XXXXXX) || {
  echo "test-queue: cannot create a temp dir" >&2
  exit 1
}
mkdir -p "$rq_tmp/scripts"
cp "$root/scripts/beta-mac.sh" "$rq_tmp/scripts/beta-mac.sh"
mkdir -p "$rq_tmp/scripts/lib"
cp "$root/scripts/lib/channel.sh" "$rq_tmp/scripts/lib/channel.sh"
cp "$root/scripts/mac-app.sh" "$rq_tmp/scripts/mac-app.sh"
printf '#!/bin/sh\nif [ "${1:-}" = print ]; then printf "%%s\\n" "${STUB_VERSION:-0.2.0-beta.1}"; fi\n' \
  > "$rq_tmp/scripts/version.sh"
cat > "$rq_tmp/scripts/release.sh" <<'EOF'
#!/bin/sh
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$(dirname "$0")/queue.sh" "$0" "$@"
fi
printf 'release-ran queued=%s label=%s priority=%s prerelease=%s\n' \
  "${DELU_QUEUED:-0}" "${DELU_QUEUE_LABEL:-}" "${DELU_QUEUE_PRIORITY:-}" "${DELU_PRERELEASE-<unset>}"
exit "${STUB_EXIT:-0}"
EOF
cat > "$rq_tmp/scripts/queue.sh" <<'EOF'
#!/bin/sh
printf 'queue-call label=%s priority=%s cmd=%s\n' "${DELU_QUEUE_LABEL:-}" "${DELU_QUEUE_PRIORITY:-}" "$*" >> "$QUEUE_STUB_LOG"
case ${STUB_QUEUE_MODE:-exec} in
  exec)
    DELU_QUEUED=1
    export DELU_QUEUED
    exec "$@"
    ;;
  fail) exit "${STUB_QUEUE_EXIT:-9}" ;;
esac
EOF
chmod +x "$rq_tmp/scripts/version.sh" "$rq_tmp/scripts/release.sh" "$rq_tmp/scripts/queue.sh"
rq_log=$rq_tmp/queue.log
: > "$rq_log"
rq_rc=0
rq_out=$(env -u DELU_QUEUED -u DELU_NO_QUEUE -u DELU_QUEUE_LABEL -u DELU_PRERELEASE \
  STUB_VERSION=0.2.0-beta.1 STUB_EXIT=7 DELU_QUEUE_PRIORITY=50 QUEUE_STUB_LOG="$rq_log" \
  bash "$rq_tmp/scripts/beta-mac.sh" 2>&1) || rq_rc=$?
rq_calls=$(wc -l < "$rq_log" | tr -d ' ')
if [ "$rq_rc" = 7 ] && [ "$rq_calls" = 1 ]; then rq_ok=0; else rq_ok=1; fi
check "beta-mac queues release.sh once and returns its exit 7 (rc=$rq_rc calls=$rq_calls, stub log: $(tr '\n' ';' < "$rq_log"))" "$rq_ok"
case $rq_out in
  *"release-ran queued=1 label=beta-mac 0.2.0-beta.1 priority=50 prerelease=<unset>"*) rq_ok=0 ;;
  *) rq_ok=1 ;;
esac
check "the nested release.sh ran inside the one task, labelled beta-mac 0.2.0-beta.1 with priority 50 (got '$rq_out')" "$rq_ok"
: > "$rq_log"
rq_rc=0
rq_out=$(env -u DELU_QUEUED -u DELU_QUEUE_LABEL -u DELU_PRERELEASE \
  STUB_VERSION=0.2.0-beta.1 STUB_EXIT=0 DELU_NO_QUEUE=1 DELU_QUEUE_PRIORITY=50 QUEUE_STUB_LOG="$rq_log" \
  bash "$rq_tmp/scripts/beta-mac.sh" 2>&1) || rq_rc=$?
rq_calls=$(wc -l < "$rq_log" | tr -d ' ')
if [ "$rq_rc" = 0 ] && [ "$rq_calls" = 0 ]; then rq_ok=0; else rq_ok=1; fi
check "DELU_NO_QUEUE=1 bypasses the beta-mac queue (rc=$rq_rc calls=$rq_calls, got '$rq_out')" "$rq_ok"
if command -v zsh > /dev/null 2>&1; then
  : > "$rq_log"
  rq_rc=0
  rq_out=$(env -u DELU_QUEUED -u DELU_NO_QUEUE -u DELU_QUEUE_LABEL -u DELU_QUEUE_PRIORITY \
    STUB_VERSION=0.1.0 STUB_QUEUE_MODE=fail STUB_QUEUE_EXIT=9 QUEUE_STUB_LOG="$rq_log" \
    zsh "$rq_tmp/scripts/mac-app.sh" 2>&1) || rq_rc=$?
  rq_calls=$(wc -l < "$rq_log" | tr -d ' ')
  if [ "$rq_rc" = 9 ] && [ "$rq_calls" = 1 ]; then rq_ok=0; else rq_ok=1; fi
  check "mac-app.sh queues itself once and returns the task exit 9 (rc=$rq_rc calls=$rq_calls, stub log: $(tr '\n' ';' < "$rq_log"))" "$rq_ok"
  case $(cat "$rq_log") in
    *"label=mac-app 0.1.0"*"mac-app.sh"*) rq_ok=0 ;;
    *) rq_ok=1 ;;
  esac
  check "mac-app.sh's queued task is labelled mac-app 0.1.0 (stub log: $(tr '\n' ';' < "$rq_log"))" "$rq_ok"
fi
rm -rf "$rq_tmp"
rm -rf "$qg_tmp"
if [ "$fail" -ne 0 ]; then
  echo "test-queue: FAILED" >&2
  exit 1
fi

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
elastic_heavy=queue-test-heavy-$$
elastic_light=queue-test-light-$$
prio_group=queue-test-prio-$$
prio_tmp=
export DELU_QUEUE_GROUP=$group
out=$(mktemp "${TMPDIR:-/tmp}/delu-queue-test.XXXXXX") || {
  echo "test-queue: cannot create a temp file" >&2
  exit 1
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

group_parallel_of() {
  pueue status --json 2> /dev/null | python3 -c '
import json
import sys
group = json.load(sys.stdin).get("groups", {}).get(sys.argv[1])
print(group.get("parallel_tasks", "") if isinstance(group, dict) else "")
' "$1" 2> /dev/null || true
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
  for g in "$group" "$auto_group" "$elastic_heavy" "$elastic_light" "$prio_group"; do
    pueue start --group "$g" > /dev/null 2>&1 || true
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
  [ -n "$prio_tmp" ] && rm -rf "$prio_tmp"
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

# An interrupted client removes its task while it still waits for a slot (I02-04): the group's one slot
# is busy, a second command queues behind it, and a TERM to that client (a stopped agent; a background
# sh ignores INT) must leave no task of it behind to run later.
scripts/queue.sh sh -c 'sleep 4' > /dev/null 2>&1 &
blocker=$!
sleep 1
scripts/queue.sh sh -c 'echo interrupted-marker' > /dev/null 2>&1 &
waiter=$!
marker_tasks() {
  pueue status --json | python3 -c '
import json
import sys
group = sys.argv[1]
print(len([t for t in json.load(sys.stdin)["tasks"].values()
           if t.get("group") == group and "interrupted-marker" in t.get("command", "")]))
' "$group"
}
i=0
while [ "$(marker_tasks)" = 0 ] && [ "$i" -lt 20 ]; do
  sleep 0.5
  i=$((i + 1))
done
# The client and its pueue follow get the signal together, as a terminal's process group does: sh
# runs a trap only once its foreground child has returned.
kill -TERM "$waiter" $(pgrep -P "$waiter") 2> /dev/null
wait "$waiter" 2> /dev/null
left=$(marker_tasks)
if [ "$left" = 0 ]; then left_rc=0; else left_rc=1; fi
check "an interrupted waiting client leaves no queued task (got $left)" "$left_rc"
wait "$blocker" 2> /dev/null

# A group that does not exist yet is created the way a new machine gets it. The first call goes through
# queue.sh's own creation path, and a custom group must get one slot; the worker lanes get their
# static defaults by name (`heavy` 2, `light` 3), which the live flip sets explicitly and the elastic
# light count then adjusts (docs/development/build-queue.md).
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
if [ "$auto_parallel" = 1 ]; then auto_slots=0; else auto_slots=1; fi
check "a missing group is created with one slot (got '$auto_parallel')" "$auto_slots"
for id in $(group_task_ids "$auto_group"); do pueue remove "$id" > /dev/null 2>&1 || true; done
pueue group remove "$auto_group" > /dev/null 2>&1 || true

# The elastic light lane, on scratch groups only: DELU_QUEUE_HEAVY_GROUP and DELU_QUEUE_LIGHT_GROUP
# point queue.sh's refresh at them, so the live heavy (2) and light (3) groups are never touched.
# A light task with no heavy pending raises light to 6 (its own enqueue refresh, and its finish
# refresh, both see no Running or Queued heavy task).
pueue group add "$elastic_heavy" --parallel 1 > /dev/null 2>&1 || true
pueue group add "$elastic_light" --parallel 3 > /dev/null 2>&1 || true
export DELU_QUEUE_HEAVY_GROUP=$elastic_heavy
export DELU_QUEUE_LIGHT_GROUP=$elastic_light
elastic_rc=0
DELU_QUEUE_GROUP=$elastic_light "$root/scripts/queue.sh" true > /dev/null 2>&1 || elastic_rc=1
elastic_parallel=$(group_parallel_of "$elastic_light")
if [ "$elastic_rc" -eq 0 ] && [ "$elastic_parallel" = 6 ]; then elastic_slots=0; else elastic_slots=1; fi
check "with no heavy pending a light task raises light to 6 (got '$elastic_parallel')" "$elastic_slots"

# A heavy task merely Queued counts: pause the scratch heavy group, so the enqueued heavy task stays
# Queued, and its enqueue refresh must drop light from 6 back to 3. Starting the group lets it run;
# its waiter's finish refresh must raise light to 6 again.
pueue pause --group "$elastic_heavy" > /dev/null 2>&1 || true
DELU_QUEUE_GROUP=$elastic_heavy "$root/scripts/queue.sh" sh -c 'sleep 1' > /dev/null 2>&1 &
elastic_pid=$!
i=0
while [ "$(group_parallel_of "$elastic_light")" != 3 ] && [ "$i" -lt 20 ]; do
  sleep 0.5
  i=$((i + 1))
done
elastic_parallel=$(group_parallel_of "$elastic_light")
if [ "$elastic_parallel" = 3 ]; then elastic_slots=0; else elastic_slots=1; fi
check "a queued heavy task drops light to 3 (got '$elastic_parallel')" "$elastic_slots"
pueue start --group "$elastic_heavy" > /dev/null 2>&1 || true
wait "$elastic_pid" 2> /dev/null
elastic_rc=$?
elastic_parallel=$(group_parallel_of "$elastic_light")
if [ "$elastic_rc" -eq 0 ] && [ "$elastic_parallel" = 6 ]; then elastic_slots=0; else elastic_slots=1; fi
check "when the queued heavy task finishes light rises to 6 (got '$elastic_parallel')" "$elastic_slots"

# A Running heavy task counts the same way: reset light to 6 by hand, enqueue a sleeping heavy task,
# and its enqueue refresh must drop light to 3 while it runs and raise it again on finish.
pueue parallel 6 --group "$elastic_light" > /dev/null 2>&1 || true
DELU_QUEUE_GROUP=$elastic_heavy "$root/scripts/queue.sh" sh -c 'sleep 5' > /dev/null 2>&1 &
elastic_pid=$!
i=0
while [ "$(group_parallel_of "$elastic_light")" != 3 ] && [ "$i" -lt 20 ]; do
  sleep 0.5
  i=$((i + 1))
done
elastic_parallel=$(group_parallel_of "$elastic_light")
if [ "$elastic_parallel" = 3 ]; then elastic_slots=0; else elastic_slots=1; fi
check "a running heavy task drops light to 3 (got '$elastic_parallel')" "$elastic_slots"
wait "$elastic_pid" 2> /dev/null
elastic_rc=$?
elastic_parallel=$(group_parallel_of "$elastic_light")
if [ "$elastic_rc" -eq 0 ] && [ "$elastic_parallel" = 6 ]; then elastic_slots=0; else elastic_slots=1; fi
check "when the running heavy task finishes light rises to 6 (got '$elastic_parallel')" "$elastic_slots"
unset DELU_QUEUE_HEAVY_GROUP DELU_QUEUE_LIGHT_GROUP

# Per-worktree priority at the `pueue add` call site (property 5, above): a stub pueue captures
# the add arguments (the gate worktree cannot be enqueued into the live gate group here), and
# scratch-group tasks on the real daemon record the priorities they were enqueued with.
prio_tmp=$(mktemp -d "${TMPDIR:-/tmp}/delu-queue-prio.XXXXXX") || {
  echo "test-queue: cannot create a temp dir" >&2
  exit 1
}
mkdir -p "$prio_tmp/fakebin" "$prio_tmp/plain" "$prio_tmp/internal-worktrees/gate"
git -C "$prio_tmp/plain" init -q
git -C "$prio_tmp/internal-worktrees/gate" init -q
printf 'plain 50\ngate 99\n' > "$prio_tmp/priority.txt"
cat > "$prio_tmp/fakebin/pueue" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_PUEUE_LOG"
case $1 in
  --color) shift 2 ;;
esac
case $1 in
  group) printf 'Group "heavy"\nGroup "light"\nGroup "gate"\n' ;;
  add) printf '42\n' ;;
  status) printf '%s' '{"tasks":{"42":{"group":"heavy","status":{"Done":{"result":"Success"}}}},"groups":{"heavy":{"parallel_tasks":2},"light":{"parallel_tasks":6}}}' ;;
esac
exit 0
EOF
chmod +x "$prio_tmp/fakebin/pueue"
prio_log=$prio_tmp/log
: > "$prio_log"
(cd "$prio_tmp/plain" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
  -u DELU_NO_QUEUE -u DELU_QUEUE_PRIORITY PATH="$prio_tmp/fakebin:$PATH" FAKE_PUEUE_LOG="$prio_log" \
  DELU_QUEUE_PRIORITY_FILE="$prio_tmp/priority.txt" "$root/scripts/queue.sh" true > /dev/null 2>&1)
prio_rc=$?
grep -q -- '--priority=50' "$prio_log" || prio_rc=1
check "pueue add passes --priority=50 from the file (stub log: $(tr '\n' ';' < "$prio_log"))" "$prio_rc"
: > "$prio_log"
(cd "$prio_tmp/plain" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
  -u DELU_NO_QUEUE -u DELU_QUEUE_PRIORITY PATH="$prio_tmp/fakebin:$PATH" FAKE_PUEUE_LOG="$prio_log" \
  DELU_QUEUE_PRIORITY_FILE="$prio_tmp/priority.txt" DELU_QUEUE_LABEL='beta-mac 0.2.0-beta.1' \
  "$root/scripts/queue.sh" true > /dev/null 2>&1)
prio_rc=$?
grep -qF -- '--label plain/main: beta-mac 0.2.0-beta.1' "$prio_log" || prio_rc=1
check "pueue add passes the caller's --label beta-mac 0.2.0-beta.1 (stub log: $(tr '\n' ';' < "$prio_log"))" "$prio_rc"
: > "$prio_log"
(cd "$prio_tmp/internal-worktrees/gate" && env -u DELU_QUEUE_GROUP -u DELU_QUEUE_LANE -u DELU_QUEUED \
  -u DELU_NO_QUEUE PATH="$prio_tmp/fakebin:$PATH" FAKE_PUEUE_LOG="$prio_log" \
  DELU_QUEUE_PRIORITY_FILE="$prio_tmp/priority.txt" DELU_QUEUE_PRIORITY=99 \
  "$root/scripts/queue.sh" true > /dev/null 2>&1)
prio_rc=$?
grep -q -- '--priority=0' "$prio_log" || prio_rc=1
grep -q -- '--priority=99' "$prio_log" && prio_rc=1
check "pueue add passes --priority=0 in the gate group (file and env ignored; stub log: $(tr '\n' ';' < "$prio_log"))" "$prio_rc"

pueue group add "$prio_group" --parallel 2 > /dev/null 2>&1 || true
printf '%s 50\n' "$(basename "$root")" > "$prio_tmp/priority-root.txt"
prio_rc=0
DELU_QUEUE_GROUP=$prio_group DELU_QUEUE_PRIORITY=-10 "$root/scripts/queue.sh" true > /dev/null 2>&1 || prio_rc=1
env -u DELU_QUEUE_PRIORITY DELU_QUEUE_GROUP=$prio_group \
  DELU_QUEUE_PRIORITY_FILE="$prio_tmp/priority-root.txt" "$root/scripts/queue.sh" true > /dev/null 2>&1 || prio_rc=1
prio_seen=$(pueue status --json 2> /dev/null | python3 -c '
import json
import sys
group = sys.argv[1]
values = sorted(str(t.get("priority")) for t in json.load(sys.stdin)["tasks"].values() if t.get("group") == group)
print(" ".join(values))
' "$prio_group" 2> /dev/null || true)
case " $prio_seen " in *" -10 "*) ;; *) prio_rc=1 ;; esac
case " $prio_seen " in *" 50 "*) ;; *) prio_rc=1 ;; esac
check "enqueued tasks record --priority -10 (DELU_QUEUE_PRIORITY) and 50 (the file) (got '$prio_seen')" "$prio_rc"

# The client's exit code is the task's own, so an exec'd packaging script returns its build's code.
exit_rc=0
DELU_QUEUE_GROUP=$prio_group "$root/scripts/queue.sh" sh -c 'exit 7' > /dev/null 2>&1 || exit_rc=$?
if [ "$exit_rc" = 7 ]; then exit_ok=0; else exit_ok=1; fi
check "queue.sh exits with the queued task's exit code 7 (got $exit_rc)" "$exit_ok"

if [ "$fail" -ne 0 ]; then
  echo "test-queue: FAILED" >&2
  exit 1
fi
echo "test-queue: ok"
