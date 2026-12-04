#!/bin/zsh
# Native checks: debug build of the app (macOS needs Xcode's Metal toolchain), then the library crates' tests.
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
. "$root/scripts/cargo-cache.sh"
(cd "$root" && cargo build -p delu-pad)
# The default members: every library crate, the CLI and xtask (not the GPUI app).
(cd "$root" && cargo test)
