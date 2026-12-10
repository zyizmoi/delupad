#!/usr/bin/env bash
# Dry-run check that one build-time proxy port reaches the page, the CSP and the shell scripts.
# No build, no bind, no target/web-dev access. Run in the cheap CI gates.
set -euo pipefail
cd "$(dirname "$0")/../.."

out=$(scripts/web-ai.sh --dry-run PROXY_PORT=8845 PORT=8844)
grep -Fxq 'proxy: 127.0.0.1:8845 (page origin http://127.0.0.1:8844)' <<<"$out"
grep -Fxq 'DELU_PROXY_PORT=8845' <<<"$out"
grep -Fxq 'page: http://127.0.0.1:8844/?debug&ai=proxy' <<<"$out"

out=$(DELU_PROXY_PORT=8845 PORT=8844 scripts/web-dev.sh --print-proxy-port)
grep -Fxq 'DELU_PROXY_PORT=8845' <<<"$out"
grep -Fxq 'PORT=8844' <<<"$out"

out=$(FAST=1 DELU_PROXY_PORT=8845 platforms/web/build.sh --print-dev-connect)
[ "$out" = 'http://127.0.0.1:8845 http://localhost:8845' ]
out=$(platforms/web/build.sh --print-dev-connect)
[ -z "$out" ]
echo 'proxy-port.test.sh: ok'
