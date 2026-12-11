#!/bin/sh
# Assemble a Cloudflare Build Output directory (.cloudflare/output/v1) from the
# workers-rs crate, for `cf deploy --prebuilt`. No other deploy tool is used.
#
# Requires: cargo (wasm32-unknown-unknown installed) and worker-build 0.9.0
# (install: cargo install worker-build --version 0.9.0 --locked).
# Requires env: DEVICE_ED_PUB_HEX (64 hex chars, the harness device public key).
# All output lands in cf-out/ next to this script; nothing here is a secret.
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
worker_dir="$here/worker"
out="$here/cf-out/.cloudflare/output/v1"
bundle="$out/workers/default/bundle"

: "${DEVICE_ED_PUB_HEX:?set DEVICE_ED_PUB_HEX to the harness device public key (hex)}"
case "$DEVICE_ED_PUB_HEX" in
  *[!0-9a-fA-F]* | '') echo "DEVICE_ED_PUB_HEX must be hex" >&2; exit 1 ;;
esac
[ "$(printf '%s' "$DEVICE_ED_PUB_HEX" | wc -c | tr -d ' ')" = "64" ] || {
  echo "DEVICE_ED_PUB_HEX must be 64 hex chars" >&2; exit 1; }

command -v worker-build >/dev/null 2>&1 || {
  echo "worker-build not on PATH (cargo install worker-build --version 0.9.0 --locked)" >&2; exit 1; }

(cd "$worker_dir" && worker-build --release)

mkdir -p "$bundle"
cp "$worker_dir/build/index.js" "$bundle/index.js"
cp "$worker_dir/build/index_bg.wasm" "$bundle/index_bg.wasm"

printf '%s\n' '{"producer":{"name":"delu-sync-slice0/build-output.sh","version":"1"},"buildContext":{"isPreview":false,"mode":"production"}}' \
  > "$out/config.json"

# Worker settings (Build Output worker.config.json, partial-manifest shape).
# invocationLogs stays false on purpose (review issue 22): timings come back
# in responses instead of log lines that carry vault/blob ids.
sed "s/__DEVICE_ED_PUB_HEX__/$DEVICE_ED_PUB_HEX/" "$here/worker.config.json" \
  > "$out/workers/default/worker.config.json"

echo "built: $out"
echo "deploy (from $here/cf-out): cf deploy --prebuilt --message slice0"
