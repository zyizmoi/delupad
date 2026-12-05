#!/bin/zsh
# Runs the CI DAG (cicd/ci.yaml) with Dagu.
# Exits non-zero when a step fails. Dagu's data and logs go to the main checkout's cicd/.dagu (gitignored),
# also when this runs from a git worktree, so every run shows in the one dashboard (just ci-ui).
# scripts/dagu.sh does that and runs any other DAG the same way. See cicd/README.md.
set -e
root=${0:A:h:h}
# One CI run is one queued task (docs/development/build-queue.md): the DAG keeps its own scheduler and
# 3 x CARGO_BUILD_JOBS budget, while the queue keeps another Rust build from competing with it. Inside
# the task DELU_QUEUED=1 makes the steps' cargo run directly, as CI intends.
if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$root/scripts/queue.sh" "$root/scripts/ci-local.sh" "$@"
fi
"$root/scripts/install-hooks.sh"
exec "$root/scripts/dagu.sh" start cicd/ci.yaml
