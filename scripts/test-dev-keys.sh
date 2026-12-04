#!/usr/bin/env bash
# End-to-end check of the dev key setup against a throwaway keychain service and the fake LLM
# server. No real key, no network beyond 127.0.0.1, nothing left behind.
#
#   scripts/test-dev-keys.sh
#
# 1. keys.sh set (on a pseudo-terminal), list and rm, on service "delu-pad-test-<random>".
# 2. The dev proxy reads that key from the keychain and forwards a keyless request to
#    scripts/fake-llm-server.py, which answers 401 unless a key arrives: a 200 proves the proxy
#    added it.
# 3. CORS, the origin allowlist, a missing key, and that no log line holds the key.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# shellcheck source=cargo-cache.sh
. "$(dirname "$0")/cargo-cache.sh"

[ "$(uname -s)" = "Darwin" ] || { echo "test-dev-keys.sh: macOS only (it uses the login keychain); skipped"; exit 0; }

SVC="delu-pad-test-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
FAKE_KEY="sk-ant-fake-test-key-7f3a9c1e"
KEYS="scripts/keys.sh --service $SVC"
work="$(mktemp -d)"
pids=()
fail=0

cleanup() {
  for p in "${pids[@]:-}"; do
    if [ -n "$p" ]; then kill "$p" 2>/dev/null || true; wait "$p" 2>/dev/null || true; fi
  done
  for n in anthropic openai; do $KEYS rm "$n" >/dev/null 2>&1 || true; done
  rm -rf "$work"
}
trap cleanup EXIT

check() { # check <description> <command...>
  local what="$1"; shift
  if "$@"; then echo "ok   $what"; else echo "FAIL $what"; fail=1; fi
}

echo "== keys.sh on service $SVC"
python3 -I scripts/tests/pty_set.py "$SVC" anthropic "$FAKE_KEY" "$PWD/scripts/keys.sh" >"$work/set.out"
check "set saved the key"            grep -q "saved 'anthropic'" "$work/set.out"
check "set printed no key"           bash -c '! grep -q "$0" "$1"' "$FAKE_KEY" "$work/set.out"
$KEYS list >"$work/list.out" 2>&1
check "list shows the name"          grep -q '^anthropic ' "$work/list.out"
check "list shows the last 4 only"   grep -q '\.\.\.9c1e$' "$work/list.out"
check "list shows no more of the key" bash -c '! grep -q "7f3a" "$0"' "$work/list.out"
check "'vercel-gateway' is accepted"  bash -c '$0 rm vercel-gateway | grep -q "no key named .vercel-ai-gateway."' "$KEYS"

echo "== dev proxy -> fake server"
cargo build -q -p delu-dev-proxy
target_dir="$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
FP=$((20000 + RANDOM % 10000)); PP=$((30000 + RANDOM % 10000))
python3 scripts/fake-llm-server.py --port "$FP" 2>"$work/fake.log" & pids+=($!)
"$target_dir/debug/delu-dev-proxy" --port "$PP" --service "$SVC" \
  --upstream "anthropic=http://127.0.0.1:$FP/anthropic" >"$work/proxy.out" 2>"$work/proxy.log" & pids+=($!)
for _ in $(seq 1 50); do
  fake_up=0; proxy_up=0
  curl -s -o /dev/null "http://127.0.0.1:$FP/" 2>/dev/null || fake_up=$?
  curl -s -o /dev/null "http://127.0.0.1:$PP/" 2>/dev/null || proxy_up=$?
  [ "$fake_up" != 7 ] && [ "$proxy_up" != 7 ] && break
  sleep 0.2
done

BODY='{"model":"claude-haiku-5-5","max_tokens":100,"messages":[{"role":"user","content":"hello"}]}'
call() { curl -s -i -X POST "http://127.0.0.1:$PP/$1" -H "Origin: $2" -H 'content-type: application/json' -H 'anthropic-version: 2023-06-01' -d "$BODY"; }

call anthropic/v1/messages http://localhost:8080 >"$work/ok.out"
check "a keyless request is answered 200 (the proxy added the key)" grep -q '^HTTP/1.1 200' "$work/ok.out"
check "the reply is the fake server's message"  grep -q '"msg_fake"' "$work/ok.out"
check "CORS allows the page's origin"           grep -qi '^access-control-allow-origin: http://localhost:8080' "$work/ok.out"
check "the key is not in the reply"             bash -c '! grep -q "$0" "$1"' "$FAKE_KEY" "$work/ok.out"

call anthropic/v1/messages https://evil.example >"$work/evil.out"
check "another site is refused (403)"           grep -q '^HTTP/1.1 403' "$work/evil.out"
check "...and gets no CORS grant"               bash -c '! grep -qi "^access-control-allow-origin" "$0"' "$work/evil.out"

call openai/v1/responses http://localhost:8080 >"$work/nokey.out"
check "a provider with no dev key is 401"       grep -q '^HTTP/1.1 401' "$work/nokey.out"
check "...and says how to add one"              grep -q 'scripts/keys.sh set openai' "$work/nokey.out"

curl -s -i -X OPTIONS "http://127.0.0.1:$PP/anthropic/v1/messages" -H 'Origin: http://localhost:8080' \
  -H 'Access-Control-Request-Method: POST' -H 'Access-Control-Request-Headers: content-type,x-api-key' >"$work/pre.out"
check "a preflight is answered 204"             grep -q '^HTTP/1.1 204' "$work/pre.out"

check "the proxy log has the request, no key"   grep -q 'POST /anthropic/v1/messages -> 200' "$work/proxy.log"
check "...and no key anywhere in the logs"      bash -c '! grep -rq "$0" "$1"' "$FAKE_KEY" "$work"
check "the banner lists the key as found"       grep -q 'anthropic .*key found' "$work/proxy.out"

echo "== cleanup"
$KEYS rm anthropic >/dev/null
$KEYS list >"$work/after.out" 2>&1 || true
check "rm removed the key"                      bash -c '! grep -q "^anthropic " "$0"' "$work/after.out"

[ "$fail" -eq 0 ] && echo "all dev key checks passed"
exit "$fail"
