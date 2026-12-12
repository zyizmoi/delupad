#!/bin/sh
# Runs the conformance client against the real Rust Worker in LOCAL
# workerd (wrangler dev --local): no deploy, no account resource.
# Usage: scripts/workerd-conformance.sh [PORT]   (default 8841)
#
# The whole run (worker-build included) is ONE build-queue task, the
# way platforms/web/build.sh queues itself (m6); state lives in a
# per-run --persist-to directory, never in the crate.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
crate=$(dirname -- "$here")
repo=$(CDPATH= cd -- "$crate/../.." && pwd)

if [ -z "${DELU_QUEUED:-}" ] && [ -z "${DELU_NO_QUEUE:-}" ]; then
  exec "$repo/scripts/queue.sh" sh "$here/workerd-conformance.sh" "$@"
fi

cd "$crate"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_INCREMENTAL=0
PORT="${1:-${PORT:-8841}}"

command -v worker-build >/dev/null 2>&1 || {
  echo "worker-build not found: cargo install worker-build" >&2
  exit 2
}

# Wrangler is a repo-local pinned dev dependency (owner decision):
# always the copy in this crate's node_modules, never a global or
# npx-fetched one. The cf CLI stays for everything else.
WRANGLER="$crate/node_modules/.bin/wrangler"
[ -x "$WRANGLER" ] || {
  echo "local wrangler missing: cd crates/delu-sync-server && npm install" >&2
  exit 2
}
# The [build] command in wrangler.toml runs worker-build; run it here
# too so a stale build/ can never pass for the current code.
worker-build --release --features worker

# Local-only secrets/vars for this run (removed on exit).
cat > .dev.vars <<EOF
DELU_SYNC_CHALLENGE_SECRET=1111111111111111111111111111111111111111111111111111111111111111
DELU_SYNC_CREATION_SECRET=slice5-test-secret
DELU_SYNC_ORIGIN=http://127.0.0.1:$PORT
EOF

LOG_FILE="$(mktemp -t delu-sync-workerd.XXXXXX.log)"
PERSIST_DIR="$(mktemp -d -t delu-sync-workerd-state.XXXXXX)"
cleanup() {
  [ -n "${WPID:-}" ] && kill "$WPID" 2>/dev/null || true
  rm -f .dev.vars "$LOG_FILE"
  rm -rf "$PERSIST_DIR" build .wrangler
}
trap cleanup EXIT INT TERM

# shellcheck disable=SC2086
$WRANGLER dev --local --port "$PORT" --ip 127.0.0.1 --persist-to "$PERSIST_DIR" >"$LOG_FILE" 2>&1 &
WPID=$!

# Wait (bounded) for the local server to answer.
ready=0
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do
  if node -e "fetch('http://127.0.0.1:$PORT/nope').then(async (r) => process.exit((await r.json()).error?.code === 'not_found' ? 0 : 1)).catch(() => process.exit(1))" 2>/dev/null; then
    ready=1
    break
  fi
  sleep 1
done
if [ "$ready" != 1 ]; then
  echo "workerd did not start; log follows:" >&2
  cat "$LOG_FILE" >&2
  exit 1
fi

SYNC_PORT="$PORT" SYNC_ORIGIN="http://127.0.0.1:$PORT" node tests/workerd_conformance.mjs
