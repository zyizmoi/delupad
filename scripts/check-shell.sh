#!/bin/sh
# Runs shellcheck (warnings and errors) over the tracked sh and bash scripts. The zsh scripts are skipped:
# The tool cannot read zsh. Needs shellcheck (brew install shellcheck).
set -eu
cd "$(dirname "$0")/.."
command -v shellcheck >/dev/null || { echo "check-shell.sh: shellcheck is not installed" >&2; exit 1; }
files=$(git ls-files '*.sh' | while read -r f; do head -n 1 "$f" | grep -q zsh || echo "$f"; done)
# shellcheck disable=SC2086 # the file list has no spaces
shellcheck -S warning $files
echo "check-shell.sh: ok"
