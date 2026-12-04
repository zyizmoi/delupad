# Delu Pad: working rules

Read [CONSTITUTION.md](CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

Read `docs/BRIEF.md` first. It is the spec. `design/design-notes.md` holds the visual tokens. On visual details the design wins over the code: `design/mockup*.html`, `design/design-notes.md` and `DESIGN.md` are the reference, and a mismatch in the code is a bug in the code.

## Rules
- Rust workspace, edition 2024. Crates live in `crates/`. Keep core crates free of UI code.
- Every core crate must build for `wasm32-unknown-unknown` as well as native:
  `cargo build -p <crate> --target wasm32-unknown-unknown`. No threads, no `std::time::SystemTime::now`, no filesystem, no randomness inside core logic: take time and IDs as inputs.
- AI is mocked by default (`delu-ai` `MockLlm`). Live calls go only through the dev keychain (`scripts/keys.sh`), with spend caps, and only when the owner runs them or asks. There are still no env variables and no key files.
- The AI never writes the user's text. No API may return replacement text for a note.
- Write tests next to the code (`#[cfg(test)]`) and in `tests/`. `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` must pass before committing.
- A pre-commit hook runs cargo fmt --check on staged Rust; run cargo fmt --all before committing.
- Commit often with Conventional Commits (`feat(delu-md): …`, `fix: …`, `test: …`, `docs: …`, `chore: …`).
- Visual checks: only the web build, viewed through the Orca CLI built-in browser. On macOS, only check that the native build compiles. The native app may be launched only by the perf probes (`cicd/perf.yaml`, `app/tools/perf/idle_probe.py`), against a temporary `DELU_HOME`, killing only their own pid.
- CI is local only: cicd/*.yaml on Dagu (scripts/ci-local.sh). Do not add GitHub Actions workflows.

## Rust best practices
- Library code never panics on bad input: no unwrap/expect/panic!/indexing that can fail outside tests; return Result with a crate error type (thiserror) and use ? .
- #![forbid(unsafe_code)] in our crates; #![warn(missing_docs)] and doc comments with examples on public items; doc tests must pass.
- Make invalid states unrepresentable: newtypes for ids and offsets (e.g. NoteId, BlockId, CharOffset/ByteRange), enums over strings/bools, #[non_exhaustive] on public enums likely to grow, private fields with constructors where invariants exist.
- Borrow over clone; take &str/&[T]/impl AsRef where reasonable; return iterators or slices instead of allocating when cheap.
- Derive Debug, Clone, PartialEq, Eq (and Hash, Default where sensible) on public data types; implement Display for user-facing types and errors.
- Keep modules small and cohesive; pub(crate) by default, pub only for the intended API; re-export the API from lib.rs.
- cargo clippy --all-targets -- -D warnings -W clippy::pedantic (allow specific pedantic lints only with a reason comment); cargo fmt; tests for error paths too.
- Minimal dependencies, pinned to major versions, default-features = false where possible.
