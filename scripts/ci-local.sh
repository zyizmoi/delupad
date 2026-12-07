#!/bin/zsh
# Runs the CI DAG (cicd/ci.yaml) with Dagu.
# Exits non-zero when a step fails. Dagu's data and logs go to the main checkout's cicd/.dagu (gitignored),
# also when this runs from a git worktree, so every run shows in the one dashboard (just ci-ui).
# scripts/dagu.sh does that and runs any other DAG the same way. See cicd/README.md.
#
#   scripts/ci-local.sh               full: every step
#   scripts/ci-local.sh --post-gate   after the pre-merge gate: skips the steps it already ran on the same tree
#
# `--post-gate` is passed to the DAG as the DELU_CI_MODE parameter (cicd/ci.yaml, top).
set -e
root=${0:A:h:h}
case "${1:-}" in
  "") mode=full ;;
  --post-gate) mode=post-gate ;;
  *)
    echo "usage: scripts/ci-local.sh [--post-gate]" >&2
    exit 2
    ;;
esac
# One CI run is one queued task (docs/development/build-queue.md): the DAG keeps its own scheduler and
# 3 x CARGO_BUILD_JOBS budget, and the queue keeps the run from being buried under other Rust builds. Inside
# the task DELU_QUEUED=1 makes the steps' cargo run directly, as CI intends.
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$root/scripts/ci-local.sh" "$@"
fi
"$root/scripts/install-hooks.sh"
exec "$root/scripts/dagu.sh" start cicd/ci.yaml -- "DELU_CI_MODE=$mode"
