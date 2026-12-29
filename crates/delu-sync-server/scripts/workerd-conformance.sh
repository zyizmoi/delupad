#!/bin/sh
# Runs the conformance client against the real Rust Worker in LOCAL
# workerd (wrangler dev --local): no deploy, no account resource.
# Usage: scripts/workerd-conformance.sh [PORT]   (default 8841)
#
# The whole run (worker-build included) is one task, the
# way platforms/web/build.sh runs; state lives in a
# per-run --persist-to directory, never in the crate.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
crate=$(dirname -- "$here")
repo=$(CDPATH='' cd -- "$crate/../.." && pwd)

. "$repo/scripts/local-env.sh"
delu_run_queued sh "$here/workerd-conformance.sh" "$@"

cd "$crate"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_INCREMENTAL=0
PORT="${1:-${PORT:-8841}}"

command -v worker-build >/dev/null 2>&1 || {
  echo "worker-build not found: cargo install worker-build" >&2
  exit 2
}
# Engine floors (package.json `engines`): Bun does not enforce `engines`,
# so check them here rather than failing later inside Wrangler.
# Wrangler's bin runs under node (its shebang), so node >=22.19.0 is
# required; bun >=1.2 is required for the install tooling below.
command -v node >/dev/null 2>&1 || {
  echo "node not found: Wrangler needs node >=22.19.0 (see package.json engines)" >&2
  exit 2
}
command -v bun >/dev/null 2>&1 || {
  echo "bun not found: bun >=1.2 required (see package.json engines)" >&2
  exit 2
}
node_version=$(node --version | sed 's/^v//')
node_major=$(printf '%s' "$node_version" | cut -d. -f1)
node_minor=$(printf '%s' "$node_version" | cut -d. -f2)
if [ "$node_major" -lt 22 ] || { [ "$node_major" -eq 22 ] && [ "$node_minor" -lt 19 ]; }; then
  echo "node $node_version too old: Wrangler needs node >=22.19.0 (see package.json engines)" >&2
  exit 2
fi
bun_version=$(bun --version)
bun_major=$(printf '%s' "$bun_version" | cut -d. -f1)
bun_minor=$(printf '%s' "$bun_version" | cut -d. -f2)
if [ "$bun_major" -lt 1 ] || { [ "$bun_major" -eq 1 ] && [ "$bun_minor" -lt 2 ]; }; then
  echo "bun $bun_version too old: bun >=1.2 required (see package.json engines)" >&2
  exit 2
fi

# Wrangler is a repo-local pinned dev dependency (owner decision):
# installed here with `bun install` and run from this crate's
# node_modules copy by direct path, never a global or fetched one
# (a bare `bunx wrangler` would fetch the latest if the local .bin
# were missing). The cf CLI stays for everything else.
[ -x "$crate/node_modules/.bin/wrangler" ] || {
  echo "local wrangler missing: cd crates/delu-sync-server && bun install --frozen-lockfile" >&2
  exit 2
}
# The [build] command in wrangler.toml runs worker-build; run it here
# too so a stale build/ can never pass for the current code.
worker-build --release --features worker

LOG_FILE="$(mktemp -t delu-sync-workerd.XXXXXX.log)"
PERSIST_DIR="$(mktemp -d -t delu-sync-workerd-state.XXXXXX)"
STATE_FILE="$(mktemp -t delu-sync-workerd-recovery.XXXXXX)"
cleanup() {
  [ -n "${WPID:-}" ] && kill "$WPID" 2>/dev/null || true
  rm -f .dev.vars "$LOG_FILE" "$STATE_FILE"
  rm -rf "$PERSIST_DIR" build .wrangler
}
trap cleanup EXIT INT TERM

# serve SECRET: the Worker on the same storage with that one secret; an empty
# SECRET binds none. Local-only values, removed on exit.
serve() {
  {
    [ -z "$1" ] || echo "DELU_SYNC_CREATION_SECRET=$1"
    echo "DELU_SYNC_ORIGIN=http://127.0.0.1:$PORT"
  } > .dev.vars
  "$crate/node_modules/.bin/wrangler" dev --local --port "$PORT" --ip 127.0.0.1 --persist-to "$PERSIST_DIR" >"$LOG_FILE" 2>&1 &
  WPID=$!
  # Wait (bounded) for the local server to answer.
  ready=0
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do
    if bun -e "fetch('http://127.0.0.1:$PORT/nope').then(async (r) => process.exit((await r.json()).error?.code ? 0 : 1)).catch(() => process.exit(1))" 2>/dev/null; then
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
}

stop() {
  kill "$WPID" 2>/dev/null || true
  wait "$WPID" 2>/dev/null || true
  WPID=
  # The port is free again before the next one starts.
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    curl -s -m 1 "http://127.0.0.1:$PORT/nope" >/dev/null 2>&1 || break
    sleep 1
  done
}

# client PHASE SECRET: one run of the conformance client.
client() {
  SYNC_PHASE="$1" SYNC_SECRET="$2" SYNC_STATE_FILE="$STATE_FILE" \
    SYNC_PERSIST_DIR="$PERSIST_DIR" SYNC_PORT="$PORT" SYNC_ORIGIN="http://127.0.0.1:$PORT" \
    bun run tests/workerd_conformance.mjs
}

# Made as the guide says to make one, fresh each run.
SECRET="$(openssl rand -hex 32)"
NEW_SECRET="$(openssl rand -hex 32)"

# A library filled to the ceiling, about 1 GB: first, on storage of its own,
# removed at once.
serve "$SECRET"
client full "$SECRET"
stop
rm -rf "$PERSIST_DIR"
PERSIST_DIR="$(mktemp -d -t delu-sync-workerd-state.XXXXXX)"

# Clearing old versions, on storage of its own. The server is stopped between
# the naming and the run, to make the names old.
serve "$SECRET"
client clear-name "$SECRET"
stop
client clear-age "$SECRET"
serve "$SECRET"
client clear-run "$SECRET"
stop
client clear-check "$SECRET"
rm -rf "$PERSIST_DIR"
PERSIST_DIR="$(mktemp -d -t delu-sync-workerd-state.XXXXXX)"

# No secret, then a short one and a long one a person made up: nothing is served.
for weak in "" "slice5-test-secret" "workerd-setup-secret-7Kq2mZx9"; do
  serve "$weak"
  client refused "$weak"
  stop
done

serve "$SECRET"

# CORS on the DO path (review H1): a Durable Object response has immutable
# headers in workerd, so stamping in place throws and the browser gets an
# opaque failure. Assert both a preflight (entry-built) and an actual
# vault-route answer (DO-built) carry the allow-origin header.
VAULT="11111111-1111-4111-8111-111111111111"
preflight_headers=$(curl -s -i -X OPTIONS "http://127.0.0.1:$PORT/v1/vaults" \
  -H "Origin: http://localhost:8840" \
  -H "Access-Control-Request-Method: POST" \
  -H "Access-Control-Request-Headers: x-delu-device,content-type" | tr -d '\r' | tr 'A-Z' 'a-z')
case "$preflight_headers" in
  *"204"*"access-control-allow-origin: http://localhost:8840"*) ;;
  *) echo "CORS preflight failed (want 204 + allow-origin):" >&2; echo "$preflight_headers" >&2; exit 1 ;;
esac
slot_headers=$(curl -s -i "http://127.0.0.1:$PORT/v1/vaults/$VAULT/slot" \
  -H "Origin: http://localhost:8840" | tr -d '\r' | tr 'A-Z' 'a-z')
case "$slot_headers" in
  *"access-control-allow-origin: http://localhost:8840"*) ;;
  *) echo "CORS header missing on DO response (review H1):" >&2; echo "$slot_headers" >&2; exit 1 ;;
esac
# A browser reads a header of another origin only when it is exposed.
case "$slot_headers" in
  *"access-control-expose-headers: retry-after, x-delu-sync-version"*) ;;
  *) echo "the version header is not exposed to a page:" >&2; echo "$slot_headers" >&2; exit 1 ;;
esac
echo "workerd CORS: preflight + DO response carry allow-origin and expose the version"

# The conformance client runs under Bun (the `bun -e` readiness probe
# above and `bun run` here), so its fetch is Bun's fetch, not Node's
# undici fetch. Header behaviour such as Origin handling could differ
# from Node in future; if a failure looks client-side, rerun the
# client under node before blaming workerd.

client main "$SECRET"
stop
client stored "$SECRET"

serve "$NEW_SECRET"
client changed "$NEW_SECRET"
stop
client gone "$NEW_SECRET"
