#!/bin/sh
# Runs shellcheck (warnings and errors) over the tracked sh and bash scripts. The zsh scripts are skipped:
# The tool cannot read zsh. Upstream's own script in vendor/accesskit_android is left as it came. Needs shellcheck (brew install shellcheck).
set -eu
cd "$(dirname "$0")/.."
command -v shellcheck >/dev/null || { echo "check-shell.sh: shellcheck is not installed" >&2; exit 1; }
files=$(git ls-files '*.sh' ':!vendor/accesskit_android' | while read -r f; do head -n 1 "$f" | grep -q zsh || echo "$f"; done)
# shellcheck disable=SC2086 # the file list has no spaces
shellcheck -S warning $files
# macOS bash 3.2 treats an empty array as unbound under set -u: "${arr[@]}" and ${arr[*]} fail there (shellcheck cannot see it).
# Write ${arr[@]+"${arr[@]}"} (or ${arr[*]+"${arr[*]}"}), or mark a line whose array is never empty with "# nonempty-array".
bad=$(for f in $files; do
  grep -Eq '^set -[a-z]*u' "$f" || continue
  grep -nE '\$\{[A-Za-z_]+\[[@*]\]\}' "$f" | grep -v 'nonempty-array' | grep -v '^[0-9]*:[[:space:]]*#' | grep -v '+"' | sed "s|^|$f:|" || true
done)
if [ -n "$bad" ]; then echo "check-shell.sh: bare array expansion under set -u (breaks on bash 3.2 when empty):" >&2; echo "$bad" >&2; exit 1; fi
echo "check-shell.sh: ok"
