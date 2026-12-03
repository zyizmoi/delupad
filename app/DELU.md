# Delu Pad app (fork of Quiet.md)

Forked from https://github.com/s1dashu/quiet-md (MIT) at upstream commit 3b1f4a33, imported with git subtree (squashed). Quiet's licence and copyright are in LICENSE-QUIET.

## Native build (macOS)

Needs Xcode's Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain`. The pinned Rust toolchain (rust-toolchain.toml, 1.99.1) installs itself.

```sh
export PATH="$HOME/.cargo/bin:$PATH"; cd app && cargo build
```

Time: about 72 s on an M-series Mac (44 s until the missing Metal toolchain stopped the first attempt, then 28 s), debug profile. Do not run the app from agents; only check that it compiles.

## Web build

One-time tools: `rustup target add wasm32-unknown-unknown` (run inside app/, the pinned toolchain needs its own copy), `cargo install wasm-bindgen-cli --version 0.2.129 --locked --root ~/.local/wasm-bindgen-0.2.129` (must match Cargo.lock), `cargo install wasm-opt --locked`.

```sh
cd app && web/build.sh target/web-out        # web profile + wasm-opt -Oz
```

Time: 2 m 50 s from a cold target dir; wasm is 26.6 MB (26,640,927 bytes) after wasm-opt. The page loads `libraries/<name>.qmdb`; Delu Pad bundles `web/delu-library/` (plain Markdown) as `libraries/delu.qmdb` and opens it by default. Serve the folder with any static server, for example `python3 -m http.server 8791 --bind 127.0.0.1` (port 8787 may be taken by wrangler on a dev machine).
