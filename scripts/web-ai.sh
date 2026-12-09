#!/usr/bin/env bash
# Live AI in the web build, development only: the dev proxy (scripts/dev-proxy) and the quick web dev build
# (scripts/web-dev.sh, built with the dev-proxy feature, ${PORT:-8791}). --dry-run prints the ports and exits.
# Prints the page address with ?debug&ai=proxy, which preselects "OpenCode Go via dev proxy". It never opens a browser.
# The page is web-dev.sh's build, so its default library is the demo (libraries/delu-demo, unless ?lib= says otherwise).
# A delu-dev-proxy that already listens on the port is reused and left running. One this script started stops with it.
#   WATCH=0 scripts/web-ai.sh   serve once, no rebuild on change (default: watch when watchexec is installed)
set -euo pipefail
cd "$(dirname "$0")/.."
pp=${PROXY_PORT:-8830}
port=${PORT:-8791}
dry_run=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) dry_run=1 ;;
    PROXY_PORT=*) pp=${arg#PROXY_PORT=} ;;
    PORT=*) port=${arg#PORT=} ;;
    *) echo "web-ai: unknown argument '$arg' (try --dry-run PROXY_PORT=8845 PORT=8844)" >&2; exit 2 ;;
  esac
done
for p in "$pp" "$port"; do
  case "$p" in
    ''|*[!0-9]*) echo "web-ai: ports must be decimal" >&2; exit 2 ;;
  esac
done
if [ "$dry_run" = 1 ]; then
  echo "proxy: 127.0.0.1:$pp (page origin http://127.0.0.1:$port)"
  echo "DELU_PROXY_PORT=$pp"
  echo "page: http://127.0.0.1:$port/?debug&ai=proxy"
  exit 0
fi
log="target/dev-proxy.log"
mkdir -p target

# A running delu-dev-proxy answers "/" with a 404 that lists its providers.
is_proxy() { curl -s --max-time 2 "http://127.0.0.1:$pp/" 2>/dev/null | grep -q "no such provider"; }
listener() { lsof -nP -tiTCP:"$pp" -sTCP:LISTEN 2>/dev/null || true; }

started=
web=
cleanup() {
  trap - EXIT INT TERM
  # A background job ignores Ctrl-C in a script, so web-dev.sh (and its server and watcher) is stopped here.
  if [ -n "$web" ]; then kill "$web" 2>/dev/null || true; wait "$web" 2>/dev/null || true; fi
  if [ -n "$started" ]; then
    # cargo run is the parent of the proxy binary: stop the listener and the launcher.
    for pid in $(listener) $started; do kill "$pid" 2>/dev/null || true; done
    echo "dev proxy stopped"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Resolve the page port first: the proxy allows only that page origin to call it.
port=$(scripts/port-check.sh "$port" web-ai) || exit 1
echo "proxy: 127.0.0.1:$pp (page origin http://127.0.0.1:$port)"

if is_proxy; then
  echo "dev proxy already on 127.0.0.1:$pp, reusing it"
  echo "  (it may have been started with another allowlist; restart it to narrow it to localhost:$port)"
elif [ -n "$(listener)" ]; then
  echo "port $pp is in use by something that is not delu-dev-proxy (PROXY_PORT=... picks another)" >&2
  scripts/port-check.sh "$pp" dev-proxy || true
  exit 1
else
  scripts/dev-proxy --port "$pp" --allow-port "$port" > "$log" 2>&1 &
  started=$!
  for _ in $(seq 1 240); do
    is_proxy && break
    kill -0 "$started" 2>/dev/null || { echo "dev proxy exited:" >&2; cat "$log" >&2; started=; exit 1; }
    sleep 0.5
  done
  is_proxy || { echo "dev proxy did not come up, see $log" >&2; exit 1; }
  echo "dev proxy started on 127.0.0.1:$pp for the page on localhost:$port (log: $log)"
fi

if [ -z "${WATCH:-}" ]; then
  if command -v watchexec > /dev/null 2>&1; then WATCH=1; else WATCH=0; fi
fi
echo "page: http://127.0.0.1:$port/?debug&ai=proxy   (after the build below finishes; Ctrl-C stops everything)"
echo "performance overlay: ⌘⇧P, or ⌘⌥⇧P where the browser keeps it (first press turns developer mode on)"
# Not exec: this shell must outlive web-dev.sh to stop the proxy.
export DELU_PROXY_PORT="$pp"
WATCH=$WATCH PORT=$port scripts/web-dev.sh &
web=$!
wait "$web"
