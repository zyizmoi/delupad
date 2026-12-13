# Delupad: working rules

Read [CONSTITUTION.md](CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

Read `docs/spec/BRIEF.md` first. It is the spec. `design/design-notes.md` holds the visual tokens. On visual details the design wins over the code: `design/mockup*.html`, `design/design-notes.md` and `DESIGN.md` are the reference, and a mismatch in the code is a bug in the code. Rules for the GPUI app are in `apps/delu-pad/AGENTS.md`. Dev-server ports (reserved and agent ranges, clash handling): `docs/development/ports.md`.

## Layout
One Cargo workspace, one `Cargo.lock`, one `rust-toolchain.toml` (1.100.1).
- `crates/` libraries (`delu-*`; `delu-doc` is the document engine). `apps/delu-pad` is the GPUI app, `apps/delu-cli` the `delu` CLI. `platforms/{web,android,macos,windows,linux,beta-host}` are shells and packaging, no Rust. `vendor/` holds GPUI (`zed`), `pele-rs` and `xim-ctext`; `xtask/` and `tools/` are developer code; `cicd/` the Dagu DAGs.
- A bare `cargo build`, `test` or `clippy` skips the GPUI app (`default-members`). Name it with `-p delu-pad`.
- `cargo xtask guard <brand|network|no-dev-keys|no-hotpatch|no-perf-hud|patches|secrets|version|size|screenshots|english>`, `cargo xtask links`, `cargo xtask core-wasm <build|clippy>` and `cargo xtask vendor <check|save|sync>` are the repo gates (cicd/ci.yaml runs every guard and `vendor check`). `just --list` is the menu.

## Rules
- Follow industry best practice: when choosing an approach, prefer the established practice for that problem (standards, platform vendor guidance, well-known projects such as Zed for GPUI). When unsure, check current guidance with web research and cite the source in the spec or commit; record any deliberate departure with its reason. [CONSTITUTION.md](CONSTITUTION.md) and the rules below stay authoritative where they are stricter.
- Rust workspace, edition 2024. Keep core crates free of UI code. Lints: `[workspace.lints]` is the strict tier; `delu-pad`, `delu-doc` and `delu-cli` write their own tables (unsafe denied or forbidden; scoped `#![allow(unsafe_code, reason = ...)]` where the app needs it).
- Every core crate (`workspace.metadata.delu.core`) must build for `wasm32-unknown-unknown` as well as native: `cargo xtask core-wasm build`. No threads, no `std::time::SystemTime::now`, no filesystem, no randomness inside core logic: take time and IDs as inputs. `delu-doc`, the document store, is the one exception: it reaches the clock, ids, the environment and files through its own shims (`vfs.rs`, `time.rs`), which the wasm build swaps in (root `Cargo.toml`, `workspace.metadata.delu`).
- AI is mocked by default (`delu-ai` `MockLlm`). Live calls go only through the dev keychain (`scripts/keys.sh`), with spend caps, and only when the owner runs them or asks. There are still no env variables and no key files. `dev-keys` and `live` are off by default; dev recipes turn them on.
- The AI never writes the user's text. No API may return replacement text for a note.
- Let the UI do the talking (DESIGN.md §1): previews, states, motion and layout carry meaning; copy is short and only says what the UI cannot.
- Every feature shares one code path across platforms; split only for platform-specific features or input translation (OS integration, touch/IME input, platform chrome), and say why in the commit.
- Write tests next to the code (`#[cfg(test)]`) and in `tests/`. Before committing run the scoped checks: `cargo clippy -p <crate> --all-targets -- -D warnings` and `cargo test -p <crate>`. The whole-workspace runs (`cargo test --workspace`, `scripts/ci-local.sh`, release builds) are the owner's, on main.
- Heavy builds share one queue ([build queue](docs/development/build-queue.md)). After `. scripts/cargo-cache.sh` (every repo script and `just` recipe does it) a plain `cargo build`, `check`, `clippy`, `test` or `xtask core-wasm` becomes one pueue task in the `heavy` lane (at most two at a time) or the `light` lane (three at a time, six when no heavy task is running or queued); the web build, `just apk` and a CI run queue themselves whole. Watch with `pueue status --group heavy` or `--group light` and `pueue follow <id>`. The queue adds about 1.5 s per command; it runs the command directly when the daemon is down, and `DELU_NO_QUEUE=1` bypasses it. Do not start a second build around the queue.
- Avoid the word "quiet" in code, identifiers, scripts, config and strings: `cargo xtask guard brand` greps for it (the old fork name) in any case outside docs. Use "silent", "hush", "still" and so on.
- Commit often with Conventional Commits (`feat(delu-md): …`, `fix: …`, `test: …`, `docs: …`, `chore: …`). `cargo xtask fmt` (not `cargo fmt --all`, which fails in nested worktrees) is enforced by the pre-commit hook and CI.
- Visual checks: only the web build, viewed through the Orca CLI built-in browser. On macOS, only check that the native build compiles. The native app may be launched only by the perf probes (`cicd/perf.yaml`, `tools/perf/idle_probe.py`), against a temporary `DELU_HOME`, killing only their own pid.
- Protect user data: never touch real note libraries (in `~/Documents` or anywhere else) and never run the app against them; scripts refuse a library path outside `target/`, the repo and `$TMPDIR`. Tests use a temporary library with `DELU_HOME` set to its path. Leave other applications' processes and data alone: end only a process you started from this repo, and do not use `open`.
- CI is local only: cicd/*.yaml on Dagu (scripts/ci-local.sh). Main runs `scripts/ci-local.sh --post-gate` after the pre-merge gate (it skips the steps the gate already ran); the plain run is the full set. Do not add GitHub Actions workflows.

## Rust best practices
- Library code never panics on bad input: no unwrap/expect/panic!/indexing that can fail outside tests; return Result with a crate error type (thiserror) and use ? .
- Unsafe: forbidden in libraries; `#![warn(missing_docs)]` and doc comments with examples on public items; doc tests must pass.
- Make invalid states unrepresentable: newtypes for ids and offsets (e.g. NoteId, BlockId, CharOffset/ByteRange), enums over strings/bools, #[non_exhaustive] on public enums likely to grow, private fields with constructors where invariants exist.
- Borrow over clone; take &str/&[T]/impl AsRef where reasonable; return iterators or slices instead of allocating when cheap.
- Derive Debug, Clone, PartialEq, Eq (and Hash, Default where sensible) on public data types; implement Display for user-facing types and errors.
- Keep modules small and cohesive; pub(crate) by default, pub only for the intended API; re-export the API from lib.rs.
- Allow specific pedantic lints only with a reason comment; tests for error paths too.
- Minimal dependencies: shared versions live in `[workspace.dependencies]`, default-features = false where possible. `cargo deny check bans licenses sources` must pass (deny.toml).
