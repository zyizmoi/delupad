#!/bin/zsh
# Runs the CI DAG (cicd/ci.yaml) with Dagu.
# Exits non-zero when a step fails. Dagu's data and logs go to the main checkout's cicd/.dagu (gitignored),
# also when this runs from a git worktree, so every run shows in the one dashboard (just ci-ui).
# scripts/dagu.sh does that and runs any other DAG the same way. See cicd/README.md.
set -e
root=${0:A:h:h}
"$root/scripts/install-hooks.sh"
exec "$root/scripts/dagu.sh" start cicd/ci.yaml
