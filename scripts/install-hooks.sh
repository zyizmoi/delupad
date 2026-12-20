#!/bin/sh
# Points git at the versioned hooks in .githooks when core.hooksPath is unset. Idempotent and silent.
# The setting lives in the common git dir, so one run covers every worktree of this repository.
# Called by the justfile's dev and setup recipes (and by a local setup's env.sh, when there is one).
root=$(cd "$(dirname "$0")/.." && pwd)
[ -d "$root/.githooks" ] || exit 0
[ -n "$(git -C "$root" config --get core.hooksPath 2> /dev/null)" ] && exit 0
git -C "$root" config core.hooksPath .githooks && echo "git hooks enabled (core.hooksPath=.githooks)" >&2
exit 0
