#!/bin/zsh
# Try Rust hot-patching of the native macOS app: dx serve --hot-patch on a scratch library.
# THIS LAUNCHES THE GUI APP (the project rule forbids agents from doing that; the owner may).
# It never touches a real library: DELU_HOME points at target/dev-library.
# Edit apps/delu-pad/src/delu_shell.rs (colours, strings, padding) and save: the running window redraws, no relaunch.
# Edits outside a render path (startup code, struct fields, new statics) need a restart: see
# docs/research/research-hot-reload.md. Needs dx 0.7.10 (installed once, 2 minutes):
#   cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
dx=${DX:-$HOME/.local/dx-0.7.10/bin/dx}
[ -x "$dx" ] || { command -v dx > /dev/null && dx=dx; }
[ -x "$dx" ] || { echo "dx 0.7.10 not found: cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10" >&2; exit 127; }
# dx builds with Cargo's dev profile, so the hot-patched app gets the same optimised dependencies as 'just dev'
# (Cargo.toml [profile.dev.package."*"]); only our own crates are patched.
mkdir -p "$root/target/dev-library"
export DELU_HOME="$root/target/dev-library"
# The same "Delu Pad Dev.app" skeleton the plain dev run uses, and apps/delu-pad/Dioxus.toml names the bundle dx
# builds for itself the same way, so the hot-patched app also shows as "Delu Pad Dev".
"$root/scripts/dev-bundle.sh" >/dev/null 2>&1 || true
cd "$root/apps/delu-pad"
exec "$dx" serve --hot-patch --platform macos --renderer native --package delu-pad --bin delu-pad --features hotpatch,dev-keys --open false "$@"
