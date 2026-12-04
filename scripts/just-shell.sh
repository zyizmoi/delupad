#!/bin/sh
# The shell of every just recipe (set shell in the justfile): sources scripts/cargo-cache.sh (sccache and low priority,
# docs/development/build-budget.md), then runs the recipe line like sh would: scripts/just-shell.sh -cu '<line>' args...
. "$(dirname "$0")/cargo-cache.sh"
exec sh "$@"
