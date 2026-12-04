#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Linux ]] || { echo 'Run this preview inside Linux.' >&2; exit 1; }
cargo build --release --locked -p delu-pad
export DELU_HOME="${DELU_HOME:-$(mktemp -d "${TMPDIR:-/tmp}/delu-pad-linux-preview.XXXXXX")}"
printf 'Preview library: %s\n' "$DELU_HOME"
exec "${CARGO_TARGET_DIR:-target}/release/delu-pad"
