#!/bin/zsh
# Runs the CI DAG (cicd/ci.yaml) with Dagu.
# Exits non-zero when a step fails. Dagu's data and logs go to the main checkout's cicd/.dagu (gitignored),
# also when this runs from a git worktree, so every run shows in the one dashboard (just ci-ui).
# Set DAGU_HOME to override. See cicd/README.md.
set -e
root=${0:A:h:h}
command -v dagu > /dev/null || { echo "dagu is not installed (see cicd/README.md)" >&2; exit 127; }
cd "$root"
. "$root/scripts/cargo-cache.sh"
"$root/scripts/install-hooks.sh"
common=$(git rev-parse --path-format=absolute --git-common-dir)
export DAGU_HOME=${DAGU_HOME:-${common:h}/cicd/.dagu}
exec dagu start cicd/ci.yaml
