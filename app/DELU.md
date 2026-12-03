# Delu Pad app (fork of Quiet.md)

Forked from https://github.com/s1dashu/quiet-md (MIT) at upstream commit 3b1f4a33, imported with git subtree (squashed). Quiet's licence and copyright are in LICENSE-QUIET.

## Native build (macOS)

Needs Xcode's Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain`. The pinned Rust toolchain (rust-toolchain.toml, 1.99.1) installs itself.

```sh
export PATH="$HOME/.cargo/bin:$PATH"; cd app && cargo build
```

Time: about 72 s on an M-series Mac (44 s until the missing Metal toolchain stopped the first attempt, then 28 s), debug profile. Do not run the app from agents; only check that it compiles.
