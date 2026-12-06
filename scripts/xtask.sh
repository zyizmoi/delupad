#!/bin/bash
# Runs the already-built xtask binary (the CI's xtask-build step builds it) and always says why it failed.
# CI used to call `cargo xtask` (an alias of `cargo run -q -p xtask --`) from many parallel steps: each one
# raced for the build and the artifact lock, and -q hid every cargo message, so a failed step could leave an empty log.
# The binary resolves the repository root at run time from the current directory (xtask/src/util.rs), which is
# this script's root, so a binary cloned into a warmed worktree checks that worktree (XTASK_VERBOSE=1 prints it).
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/debug/xtask
[ -x "$bin" ] || { echo "xtask: $bin is not built (run: cargo build -p xtask --locked)" >&2; exit 127; }
cd "$root" || exit 1
"$bin" "$@"
rc=$?
if [ "$rc" -ne 0 ]; then
  if [ "$rc" -gt 128 ]; then why="killed by signal $((rc - 128))"; else why="exit code $rc"; fi
  echo "xtask $*: failed, $why (root $root, cwd $PWD, binary $bin)" >&2
fi
exit "$rc"
