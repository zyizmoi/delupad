#!/bin/sh
# The shell of every just recipe (set shell in the justfile): sources scripts/local-env.sh (the optional local
# setup, none by default), then runs the recipe line like sh would: scripts/just-shell.sh -cu '<line>' args...
. "$(dirname "$0")/local-env.sh"
exec sh "$@"
