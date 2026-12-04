#!/bin/zsh
# Try Rust hot-patching of the native macOS app: dx serve --hot-patch on a scratch library.
# THIS LAUNCHES THE GUI APP (the project rule forbids agents from doing that; the owner may).
# It never touches a real library: QUIET_MD_HOME points at app/target/dev-library.
# Edit app/src/delu_shell.rs (colours, strings, padding) and save: the running window redraws, no relaunch.
# Edits outside a render path (startup code, struct fields, new statics) need a restart: see
# docs/research/research-hot-reload.md. Needs dx 0.7.10 (installed once, 2 minutes):
#   cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
dx=${DX:-$HOME/.local/dx-0.7.10/bin/dx}
[ -x "$dx" ] || { command -v dx > /dev/null && dx=dx; }
[ -x "$dx" ] || { echo "dx 0.7.10 not found: cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10" >&2; exit 127; }
mkdir -p "$root/app/target/dev-library"
export QUIET_MD_HOME="$root/app/target/dev-library"
cd "$root/app"
exec "$dx" serve --hot-patch --platform macos --renderer native --package quiet_md --bin quiet_md --features hotpatch --open false "$@"
