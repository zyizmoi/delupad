# Delupad: working rules

Rules for any agent (or person) changing this repo. [CONTRIBUTING.md](CONTRIBUTING.md) is the contributor guide: setup, tests, checks, pull requests. [CONSTITUTION.md](CONSTITUTION.md) lists the core values (memory footprint, power, token efficiency, latency): every change must respect them. [docs/spec/BRIEF.md](docs/spec/BRIEF.md) is the spec. [DESIGN.md](DESIGN.md) and `design/design-notes.md` hold the visual tokens; on visual details the design wins over the code (`design/mockup*.html`), and a mismatch in the code is a bug in the code. Rules for the GPUI app are in [apps/delu-pad/AGENTS.md](apps/delu-pad/AGENTS.md).

## Layout
One Cargo workspace, one `Cargo.lock`, one `rust-toolchain.toml`.
- `crates/` libraries (`delu-*`; `delu-doc` is the document engine). `apps/delu-pad` is the GPUI app, `apps/delu-cli` the `delu` CLI. `platforms/{web,android,macos,windows,linux}` are shells and packaging, no Rust. `vendor/` holds GPUI (`gpui`, the one that is built), `pele-rs` and `xim-ctext`, and `zed`, an old snapshot for reading only. `xtask/` and `tools/` are developer code.
- A bare `cargo build`, `test` or `clippy` skips the GPUI app (`default-members`). Name it with `-p delu-pad`.
- `cargo xtask guard <brand|changes|network|no-keychain-dev|no-hotpatch|no-perf-hud|no-mock|no-test-flush|no-updater|no-voice|no-trial-ledger|patches|secrets|version|size|temp-dirs|test-checks|screenshots|english|no-nucleo>` (and `no-dev-keys`, which needs macOS, and `build-paths <files>`, which every packaging script runs on what it hands out: no path of the build machine in a shipped file), `cargo xtask links`, `cargo xtask core-wasm <build|clippy>` and `cargo xtask vendor <check|save|sync>` are the repo gates; `.github/workflows/ci.yml` runs them. `just --list` is the menu, and `just check` runs the whole CI list.

## Rules
- Follow industry best practice: prefer the established practice for the problem (standards, platform vendor guidance, well-known projects such as Zed for GPUI). When unsure, check current guidance and cite the source in the spec or commit; record any deliberate departure with its reason. CONSTITUTION.md and the rules below stay authoritative where they are stricter.
- Rust workspace, edition 2024. Keep core crates free of UI code. Lints: `[workspace.lints]` is the strict tier; `delu-pad`, `delu-doc` and `delu-cli` write their own tables (unsafe denied or forbidden; scoped `#![allow(unsafe_code, reason = ...)]` where the app needs it).
- Every core crate (`workspace.metadata.delu.core`) must build for `wasm32-unknown-unknown` as well as native: `cargo xtask core-wasm build`. No threads, no `std::time::SystemTime::now`, no filesystem, no randomness inside core logic: take time and IDs as inputs. `delu-doc`, the document store, is the one exception: it reaches the clock, ids, the environment and files through its own shims (`vfs.rs`, `time.rs`), which the wasm build swaps in.
- Tests and CI use mocked transports (`MockLlm` behind delu-ai's test-only `mock` feature, cassette replay, fake upstreams on loopback); they never make live calls. The app has no mock: with no provider connected Delupad makes no reads and shows the connect state, in every build channel. `cargo xtask guard no-mock` proves no app build can select the mock. The app never reads a dev keychain in any build, and there are no env variables or key files for API keys.
- The AI never writes the user's text. No API may return replacement text for a note.
- The app never changes the content of a note, damages its file or deletes it unless the user does it; updating links after a rename or move is fine (CONSTITUTION Article 7).
- Let the UI do the talking (DESIGN.md §1): previews, states, motion and layout carry meaning; copy is short and only says what the UI cannot.
- Every feature shares one code path across platforms; split only for platform-specific features or input translation (OS integration, touch/IME input, platform chrome), and say why in the commit.
- Write tests next to the code (`#[cfg(test)]`) and in `tests/`. Before committing run the scoped checks: `cargo clippy -p <crate> --all-targets -- -D warnings`, the tests your change can affect (`cargo xtask test-affected`, [testing](docs/development/testing.md)), and `cargo xtask fmt` (not `cargo fmt --all`, which fails in nested worktrees). The whole-workspace runs are for the maintainer, on main.
- Visual checks: use the web build (`just web`) in a browser. Run the native app only against a scratch `DELU_HOME` (and `DELU_IN_MEMORY_SECRETS=1`), never your real library.
- Protect user data: never touch real note libraries. Scripts refuse a library path outside `target/`, the repo and `$TMPDIR`. Tests use a temporary library with `DELU_HOME` set to its path. Leave other applications' processes and data alone: end only a process you started from this repo.
- Avoid the word "quiet" in code, identifiers, scripts, config and strings: `cargo xtask guard brand` greps for it (the old fork name) in any case outside docs. Use "silent", "hush", "still" and so on.
- Commit often with Conventional Commits (`feat(delu-md): …`, `fix: …`, `test: …`, `docs: …`, `chore: …`).
- A change that a person with the last release would notice adds `changes/<branch>.md` in the same commit ([changes/README.md](changes/README.md)). Do not edit CHANGELOG.md: its sections are written from those files at a release.
- CI is GitHub Actions and **checks only** (`.github/workflows/ci.yml`): no signing, no release or packaging build, no publishing, no secrets, no job that writes to the repository; the workflow token stays `contents: read`. Every third-party action is pinned to a full commit SHA with its version in a comment (`.github/dependabot.yml` proposes updates), a workflow lints clean with `actionlint`, and the Rust version stays in `rust-toolchain.toml` only. A change to a workflow is checked with `actionlint` and by running its commands locally.

## Rust best practices
- Library code never panics on bad input: no unwrap/expect/panic!/indexing that can fail outside tests; return Result with a crate error type (thiserror) and use ? .
- Unsafe: forbidden in libraries; `#![warn(missing_docs)]` and doc comments with examples on public items; doc tests must pass.
- Make invalid states unrepresentable: newtypes for ids and offsets (e.g. NoteId, BlockId, CharOffset/ByteRange), enums over strings/bools, #[non_exhaustive] on public enums likely to grow, private fields with constructors where invariants exist.
- Borrow over clone; take &str/&[T]/impl AsRef where reasonable; return iterators or slices instead of allocating when cheap.
- Derive Debug, Clone, PartialEq, Eq (and Hash, Default where sensible) on public data types; implement Display for user-facing types and errors.
- Keep modules small and cohesive; pub(crate) by default, pub only for the intended API; re-export the API from lib.rs.
- Allow specific pedantic lints only with a reason comment; tests for error paths too.
- Minimal dependencies: shared versions live in `[workspace.dependencies]`, default-features = false where possible. `cargo deny check bans licenses sources` must pass (deny.toml).
