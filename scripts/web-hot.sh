#!/bin/zsh
# Try Rust hot-patching of the web build: dx serve --hot-patch --platform web on ${PORT:-8827}.
# Open http://127.0.0.1:$PORT/ in a browser (the Orca built-in browser for visual checks).
# Needs dx 0.7.10: cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
dx=${DX:-$HOME/.local/dx-0.7.10/bin/dx}
[ -x "$dx" ] || { echo "dx 0.7.10 not found: cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10" >&2; exit 127; }
cd "$root/app"
exec "$dx" serve --hot-patch --platform web --renderer web --package quiet_md --bin quiet_md --features hotpatch --port "${PORT:-8827}" --open false "$@"
