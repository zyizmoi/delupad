# Contributing to Delu Pad

Read [docs/spec/BRIEF.md](docs/spec/BRIEF.md) first. It is the spec. [CLAUDE.md](CLAUDE.md) has the working rules.

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): summary`.

- Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `ci`, `chore`.
- Scope is usually the crate, for example `feat(delu-md): parse wikilinks`.
- One logical change per commit. Keep the summary short, in the imperative, with no full stop.

## Tests

- Every change ships with tests. Unit tests go in `#[cfg(test)]` modules next to the code. Integration tests go in `tests/`.
- Test the error paths as well as the happy path.
- Doc examples are doc tests, and they must pass.
- `cargo test --workspace` must pass before you commit.

## Format and lints

- Run `cargo xtask fmt` (`--check` only reports; `cargo fmt --all` breaks in worktrees nested under another checkout). Settings are in `rustfmt.toml`.
- `cargo clippy --workspace --all-targets -- -D warnings -W clippy::pedantic` must pass.
- Allow a pedantic lint only where it is really needed. Put the allow on the smallest item, with a comment that gives the reason.

## Rust rules

These apply to every crate under `crates/`.

- Library code never panics on bad input. No `unwrap`, `expect`, `panic!` or indexing that can fail outside tests. Return `Result` with a crate error type (`thiserror`) and use `?`.
- Every crate has `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`. Public items have doc comments, with examples where they help.
- Make invalid states unrepresentable. Use newtypes for IDs and offsets (`NoteId`, `BlockId`, byte ranges), enums instead of strings or bools, `#[non_exhaustive]` on public enums that may grow, and private fields with constructors where there are invariants.
- Borrow rather than clone. Take `&str`, `&[T]` or `impl AsRef<str>`. Return iterators or slices when that is cheap.
- Derive `Debug`, `Clone`, `PartialEq` and `Eq` on public data types, plus `Hash` and `Default` where they make sense. Implement `Display` for user-facing types and errors.
- Keep modules small and cohesive. Use `pub(crate)` by default. Make an item `pub` only when it is part of the intended API, and re-export that API from `lib.rs`.
- Keep dependencies minimal. Pin them (exact versions before 1.0, as [BRIEF §3.2](docs/spec/BRIEF.md) says) and use `default-features = false` where possible.

## Core rules

- Core crates must build for the web: `cargo build --workspace --target wasm32-unknown-unknown` must pass.
- Core logic has no threads, no `Instant::now`, no `SystemTime::now`, no filesystem access and no randomness. Pass in the time, the IDs and the results of I/O. `clippy.toml` bans the clock and thread calls, and CI enforces it.
- The AI never writes the user's text. No API returns replacement text for a note.

## Secrets

- No API keys, tokens, passwords or other secrets in code, tests, fixtures or commits. Add no environment variables for keys. BYOK keys live in the OS keychain at runtime.
- Do not commit `.env` files, credential files or `.claude/settings.local.json`.
- Tests use the mock AI (`MockLlm` in `delu-ai`), never a live provider.

## Parity

When you add a user-facing feature, update [docs/spec/parity.md](docs/spec/parity.md). A feature isn't done until each platform has it or has an issue filed for it.

## Before you open a pull request

- The checks above pass locally.
- CI is green: `scripts/ci-local.sh` passes (format, clippy, tests, the wasm build and the app gates).
- The pull request is focused. Say what changed and why.
