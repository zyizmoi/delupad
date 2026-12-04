#!/bin/zsh
# Runs dagu with this repository's CI settings: scripts/dagu.sh start cicd/perf.yaml, scripts/dagu.sh status ci, ...
# Dagu's data and logs go to the MAIN checkout's cicd/.dagu (gitignored), also from a git worktree, so every run of
# every DAG shows in the one dashboard (just ci-ui, http://127.0.0.1:8099). Set DAGU_HOME to override.
# DAGU_DAGS_DIR is this checkout's cicd/, so a DAG that calls another by name (call: ci) runs the file from the
# same checkout as the caller. cargo-cache.sh sets the shared compile cache for the cargo steps (and the sub-DAGs).
# See cicd/README.md.
set -e
root=${0:A:h:h}
command -v dagu > /dev/null || { echo "dagu is not installed (see cicd/README.md)" >&2; exit 127; }
cd "$root"
. "$root/scripts/cargo-cache.sh"
common=$(git rev-parse --path-format=absolute --git-common-dir)
export DAGU_HOME=${DAGU_HOME:-${common:h}/cicd/.dagu}
export DAGU_DAGS_DIR=${DAGU_DAGS_DIR:-$root/cicd}
exec dagu "$@"
