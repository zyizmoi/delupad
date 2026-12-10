#!/bin/zsh
# Try Rust hot-patching of the native macOS app: dx serve --hot-patch on the demo library.
# THIS LAUNCHES THE GUI APP (the project rule forbids agents from doing that; the owner may).
# It never touches a real library: scripts/lib/dev-library.sh picks the folder, the same helper and default as
# `just dev` (target/demo-home/Umbrella Notes). LIB=target/dev-library opens the old scratch filler library,
# RESET=1 copies the demo again, and DRY_RUN=1 prints DELU_HOME and stops without building or launching anything.
# Edit apps/delu-pad/src/delu_shell.rs (colours, strings, padding) and save: the running window redraws, no relaunch.
# Edits outside a render path (startup code, struct fields, new statics) need a restart: see
# docs/research/research-hot-reload.md. Needs dx 0.7.10 (installed once, 2 minutes):
#   cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
# The demo by default; the same choice, seeding and safety check as `just dev` (scripts/lib/dev-library.sh).
. "$root/scripts/lib/dev-library.sh"
dev_library_path "$root"
if [ "${DRY_RUN:-0}" = 1 ]; then
  dev_library_seed "$root"
  exit 0
fi
dx=${DX:-$HOME/.local/dx-0.7.10/bin/dx}
[ -x "$dx" ] || { command -v dx > /dev/null && dx=dx; }
[ -x "$dx" ] || { echo "dx 0.7.10 not found: cargo install dioxus-cli --version =0.7.10 --locked --root ~/.local/dx-0.7.10" >&2; exit 127; }
# dx builds with Cargo's dev profile, so the hot-patched app gets the same optimised dependencies as 'just dev'
# (Cargo.toml [profile.dev.package."*"]); only our own crates are patched.
dev_library_seed "$root"
export DELU_HOME="$dev_library_home"
# One stamp for the session: dx's warm-up and its patch rebuilds reuse it, so About names the time
# this `just hot` was started (scripts/version.sh stamp).
stamp=$("$root/scripts/version.sh" stamp); export DELU_STAMP="$stamp"
DELU_BUILD_ID=$("$root/scripts/version.sh" build-id); export DELU_BUILD_ID
# dx 0.7.10 builds with an adhoc `desktop-dev` profile (inherits `dev`), the host target triple, no
# default features, and Rust's `--target` layout. Cargo.toml names the profile, and this is the build
# dx's first serve would do, sent through the pueue queue (one task) so the heavy compile waits its
# turn instead of racing CI and the gates. dx then finds the dependency tree compiled; its own
# workspace wrapper still recompiles our crates, which is the small part. The serve and its patch
# rebuilds stay outside the queue, because they must answer at once on save. DELU_NO_QUEUE=1 runs
# this build here and now.
host=$(rustc -vV | sed -n 's/^host: //p')
echo "hot: queued warm-up build (dx reuses it; DELU_NO_QUEUE=1 skips the queue)"
cargo build --profile desktop-dev --config 'profile.desktop-dev.strip=false' \
  --target "$host" --no-default-features -p delu-pad --bin delu-pad \
  --features hotpatch,dev-keys,perf-hud,dock-mic
# The same "Delu Pad Dev.app" skeleton the plain dev run uses, from the shared desktop-dev tree just
# built; apps/delu-pad/Dioxus.toml names the bundle dx builds for itself the same way, so the
# hot-patched app also shows as "Delu Pad Dev".
"$root/scripts/dev-bundle.sh" "$root/target/$host/desktop-dev/delu-pad" >/dev/null 2>&1 || true
echo "hot: performance overlay with ⌘⇧P (⌘⌥⇧P if a browser or the system takes it)"
cd "$root/apps/delu-pad"
exec "$dx" serve --hot-patch --platform macos --renderer native --package delu-pad --bin delu-pad --features hotpatch,dev-keys,perf-hud,dock-mic --open false "$@"
