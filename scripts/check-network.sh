#!/usr/bin/env bash
# Fails if a shipped source names a host that is not in cicd/network-allowlist.txt.
# Delu Pad makes no network call except the ones the user turns on (docs/network.md).
# Scans the shipped sources only: crates/*/src, app/src, app/crates/*/src, app/web, app/assets,
# app/packaging, app/android. Test code (from the first #[cfg(test)] line of a file) and
# comment lines are skipped; vendored code, docs, tests/ and dev scripts are not shipped.
# Usage: scripts/check-network.sh [--list]   (--list prints every host found, with its file)
set -euo pipefail
cd "$(dirname "$0")/.."
allow=cicd/network-allowlist.txt
[ -f "$allow" ] || { echo "missing $allow" >&2; exit 2; }

files=$(git ls-files | grep -E '^(crates/[^/]+/src/|app/src/|app/crates/[^/]+/src/|app/web/|app/assets/|app/packaging/|app/android/)' \
  | grep -Ev '^app/vendor/|(^|/)tests?/|(^|/)tests?\.rs$|_tests\.rs$|gradlew|(^|/)(LICENSE|OFL|COPYING)[^/]*$|\.(txt|md|png|jpe?g|tiff?|bmp|ico|icns|ttf|otf|woff2?|zlib|gz|zip|webp|svg|wasm|so|jar|bin|lock)$' || true)

# Every scheme://host in the non-comment, non-test lines: "host<TAB>file".
awk_prog='
  /#\[cfg\(test\)\]/ { exit }
  /^[[:space:]]*\/\// { next }
  { s = $0
    while (match(s, /[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\/"\047 )>\\?#]*/)) {
      u = substr(s, RSTART, RLENGTH); s = substr(s, RSTART + RLENGTH)
      sub(/^[^:]*:\/\//, "", u); sub(/^[^@]*@/, "", u)
      if (u ~ /^\[/) { sub(/\].*/, "]", u) } else { sub(/:.*/, "", u) }
      if (u != "" && u !~ /^[{$%]/) print tolower(u) "\t" F
    } }'
found=$(for f in $files; do
  { [ -f "$f" ] && grep -Iq . "$f"; } || continue
  awk -v F="$f" "$awk_prog" "$f"
done | sort -u)

if [ "$#" -gt 0 ] && [ "$1" = "--list" ]; then echo "$found"; exit 0; fi

allowed=$(grep -Ev '^[[:space:]]*(#|$)' "$allow" | tr 'A-Z' 'a-z')
bad=0
while IFS=$'\t' read -r host file; do
  [ -n "$host" ] || continue
  ok=0
  while IFS= read -r pat; do
    case "$pat" in
      \*.*) suffix=$(printf %s "$pat" | cut -c2-); [[ "$host" == *"$suffix" ]] && ok=1 ;;
      *) [ "$host" = "$pat" ] && ok=1 ;;
    esac
    [ $ok = 1 ] && break
  done <<< "$allowed"
  if [ $ok = 0 ]; then echo "host not in $allow: $host ($file)" >&2; bad=1; fi
done <<< "$found"
[ $bad = 0 ] && echo "check-network: ok"
exit $bad
