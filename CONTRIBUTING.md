# Contributing to Delupad

[docs/spec/BRIEF.md](docs/spec/BRIEF.md) is the spec and [CONSTITUTION.md](CONSTITUTION.md) lists the core values (memory, power, tokens, latency) every change must respect. Everyone who takes part follows the [Code of Conduct](CODE_OF_CONDUCT.md); a security problem goes through the private report in [SECURITY.md](SECURITY.md), not a public issue.

## Quick start

You need [rustup](https://rustup.rs) (the Rust version is pinned in `rust-toolchain.toml` and installs itself). [just](https://github.com/casey/just) is optional: every recipe is a one-line wrapper you can run by hand.

| OS | Also install |
| --- | --- |
| macOS | Xcode Command Line Tools, then the Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain` |
| Linux | `platforms/linux/linux-deps.sh` (Ubuntu, Debian and Arch) |
| web build (any OS) | `zsh` (the web scripts are zsh), `rustup target add wasm32-unknown-unknown`, `wasm-bindgen-cli` at the version `platforms/web/build.sh` asks for (it prints the `cargo install` line), `wasm-opt` (binaryen) |
| tests | `cargo install cargo-nextest --locked` |

```sh
git clone <the repository> && cd delupad
cargo build -p delu-pad                  # the native app (debug, a minute or two the first time)
cargo test                               # the libraries, the CLI and xtask (no GPUI)
```

## Run it

A debug build opens a scratch library in `target/dev-home` and keeps API keys in memory, so it never touches your real notes or keychain:

```sh
cargo run -p delu-pad
```

The window title says `(dev scratch)`. The folder is kept between runs; `rm -r target/dev-home` starts it again. `DELU_HOME=<folder>` opens another scratch library, and `DELU_IN_MEMORY_SECRETS=1` forces memory keys in any build (release and beta builds keep the normal library and keychain). There is no switch to open your real library from a debug build.

`just dev` (macOS) rebuilds and relaunches the app on change on the demo library under `target/`. The web build is the quickest way to see a change: `just web` serves it on 127.0.0.1:8791 and reloads the page when a build lands (needs `watchexec`); `just web-demo` serves the demo library on 8792. A busy port stops the script with one line, and `PORT=<free port>` picks another. The web page loads `libraries/<name>.qmdb`; with no `?lib=` it opens the demo (`platforms/web/delu-demo`).

### Live AI in development

Tests and CI never call a provider. To try a real model yourself, use your own API key: `scripts/dev-keys.sh set <provider>` stores it in your OS keychain (macOS Keychain or Linux `secret-tool`; the prompt is hidden), `list` shows the names and `rm <name>` deletes one (`just dev-keys ...` runs the same script). Debug-build tools read it from there: `cargo test -p delu-llm --features live`, `delu-evals --client live`, and the dev proxy. The proxy lets the web build (`just web`, open with `?debug`, then pick "<Provider> via dev proxy" in Settings) call a provider without the key reaching the page: run `cargo run -p delu-dev-proxy -- --allow-port 8791` beside it (8791 is the page's port; 8830 is the proxy's). The native app never reads these keys, and release builds contain no code for them.

The repository is one Cargo workspace. `crates/delu-doc` is the document engine and does not depend on GPUI; `apps/delu-pad` is the app and `apps/delu-cli` the `delu` command line. GPUI is vendored in `vendor/gpui` (one upstream snapshot plus local patches, kept in sync by `cargo xtask vendor`; see [vendor/PATCHES.md](vendor/PATCHES.md)). `target/debug` can grow past 10 GB; `cargo clean --profile dev` clears it.

Other platforms: [Android](docs/development/android.md), [Linux packaging](platforms/linux/), [Windows](platforms/windows/README.md) (no Windows build ships or is tested yet).

## Tests

Two halves, because the app is slow to build:

```sh
cargo nextest run --workspace --exclude delu-pad     # every crate but the app
cargo nextest run -p delu-pad                        # the GPUI app (compiles GPUI)
cargo test --doc --workspace --exclude delu-pad      # doctests; nextest does not run them
cargo xtask test-affected                            # only what your change can affect (docs/development/testing.md)
```

- Write tests next to the code (`#[cfg(test)]`) and in `tests/`. Test the error paths too. Doc examples are doc tests and must pass.
- The editing core has a random test (`FDL_FUZZ_SEEDS=2000 cargo test --release random_edits` runs more seeds), and `crates/delu-doc/tests/fixtures/all-blocks.xml` must read and write back byte for byte.
- Tests use the mock AI (`MockLlm` in `delu-ai`, behind its test-only `mock` feature), never a live provider. The app itself has no mock: with no provider connected it makes no reads and shows the connect state.
- UI screenshots and scripted runs: [tools/harness/README.md](tools/harness/README.md).

## The checks

GitHub runs `.github/workflows/ci.yml` on every pull request. `just check` runs the same list on your machine (it needs `cargo-nextest` and `cargo-deny`; the app's tests are the separate command above):

- `cargo xtask fmt --check` (use `cargo xtask fmt`, not `cargo fmt --all`, which breaks in nested worktrees)
- `cargo xtask guard <name>` for each repo guard: brand, changes, network, no-keychain-dev, no-hotpatch, no-perf-hud, no-mock, no-test-flush, no-updater, no-voice, no-trial-ledger, patches, secrets, version, size, temp-dirs, test-checks, screenshots, english, no-nucleo (and `build-paths <files>`, which the packaging scripts run on finished packages)
- `cargo xtask links`, `cargo xtask vendor check`, `cargo deny check bans licenses sources`
- `cargo clippy --workspace --exclude delu-pad --all-targets -- -D warnings`, and the same for `-p delu-pad`
- `cargo xtask core-wasm build` and `cargo xtask core-wasm clippy` (the core crates for wasm32)
- `cargo xtask windows-clippy` (not part of `just check`, about 3 minutes from cold): Clippy of the app's Windows code from Linux or macOS. It needs `rustup target add x86_64-pc-windows-msvc` and `llvm-rc` (LLVM or an Android NDK). It compiles no C or HLSL, links nothing and runs nothing
- the tests above, and `cargo test -p delu-sync-server --features axum`

`just setup` turns on the repo's git hooks (secrets, brand and format checks on commit; format on push). Nothing else in the repo changes your git, shell or machine configuration.

## Pull requests and commits

- Keep a pull request focused, and say what changed and why. Run the checks that cover your change before you open it.
- Pull requests are squashed, so the **pull request title** is the commit message on `main`: a [Conventional Commit](https://www.conventionalcommits.org/) (`type(scope): summary`; types `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `ci`, `chore`; the scope is usually the crate, as in `feat(delu-md): parse wikilinks`). Commits inside a branch can be loose.
- A change that a person with the last release would notice adds a small file, `changes/<branch>.md`, in the same commit: its category and a sentence or two ([changes/README.md](changes/README.md)). Do not edit CHANGELOG.md; its sections are written from those files at a release.
- A user-facing feature isn't done until each platform has it or has an issue filed for it (BRIEF §8).
- Never commit credentials, API keys, `.env` files or private keys. No API keys in code, tests, fixtures or environment variables: BYOK keys live in the OS keychain at runtime.

## Rust rules

These apply to every crate under `crates/`.

- Library code never panics on bad input. No `unwrap`, `expect`, `panic!` or indexing that can fail outside tests. Return `Result` with a crate error type (`thiserror`) and use `?`.
- Unsafe is forbidden in libraries, and `#![warn(missing_docs)]` applies: public items have doc comments, with examples where they help.
- Make invalid states unrepresentable. Use newtypes for IDs and offsets (`NoteId`, `BlockId`, byte ranges), enums instead of strings or bools, `#[non_exhaustive]` on public enums that may grow, and private fields with constructors where there are invariants.
- Borrow rather than clone. Take `&str`, `&[T]` or `impl AsRef<str>`. Return iterators or slices when that is cheap.
- Derive `Debug`, `Clone`, `PartialEq` and `Eq` on public data types, plus `Hash` and `Default` where they make sense. Implement `Display` for user-facing types and errors.
- Keep modules small and cohesive. Use `pub(crate)` by default; re-export the intended API from `lib.rs`. Allow a pedantic lint only on the smallest item, with a comment that gives the reason.
- Keep dependencies minimal: shared versions live in `[workspace.dependencies]`, `default-features = false` where possible, and `cargo deny check bans licenses sources` must pass.
- Core crates (`workspace.metadata.delu.core`) must also build for `wasm32-unknown-unknown`. Core logic has no threads, no `Instant::now`, no `SystemTime::now`, no filesystem access and no randomness: pass in the time, the IDs and the results of I/O. `clippy.toml` bans the clock and thread calls.
- The AI never writes the user's text. No API returns replacement text for a note.
