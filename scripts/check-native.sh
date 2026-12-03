#!/bin/zsh
# Native checks: debug build of the app (macOS needs Xcode's Metal toolchain), then the root crates' tests.
set -e
root=${0:A:h:h}
export PATH="$HOME/.cargo/bin:$PATH"
(cd "$root/app" && cargo build)
(cd "$root" && cargo test --workspace)
