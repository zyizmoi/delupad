#!/bin/sh
# Runs every flow against a web build that already exists; builds nothing. Exit code 0 only when
# all passed. Extra arguments go to Playwright.
#   tests/e2e/run.sh target/e2e-web
set -eu
here=$(cd "$(dirname "$0")" && pwd)
[ $# -ge 1 ] || { echo "usage: $0 <web build folder> [playwright arguments]" >&2; exit 2; }
build=$(cd "$1" 2>/dev/null && pwd) || { echo "no web build at $1" >&2; exit 2; }
shift
[ -f "$build/index.html" ] && grep -qsr __delu "$build" --include='*.wasm' --include='*.js' ||
  { echo "$build is not a FAST=1 web build (no __delu): FAST=1 platforms/web/build.sh <folder>" >&2; exit 2; }
[ -d "$here/node_modules/@playwright" ] ||
  { echo "run first: (cd $here && npm ci && npm run browsers)" >&2; exit 2; }
# The first free port, or E2E_PORT when set; Playwright starts the server there and ends it.
for port in ${E2E_PORT:-8863 8864 8865 8866} ""; do
  [ -n "$port" ] || { echo "no free port (tried ${E2E_PORT:-8863 to 8866})" >&2; exit 2; }
  lsof -nP -iTCP:"$port" -sTCP:LISTEN >/dev/null 2>&1 || break
done
cd "$here"
E2E_BUILD=$build E2E_PORT=$port exec npx --no-install playwright test "$@"
