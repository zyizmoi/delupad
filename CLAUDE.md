# Delu Pad: working rules

Read `docs/BRIEF.md` first. It is the spec. `design/design-notes.md` holds the visual tokens.

## Rules
- Rust workspace, edition 2024. Crates live in `crates/`. Keep core crates free of UI code.
- Every core crate must build for `wasm32-unknown-unknown` as well as native:
  `cargo build -p <crate> --target wasm32-unknown-unknown`. No threads, no `std::time::SystemTime::now`, no filesystem, no randomness inside core logic: take time and IDs as inputs.
- AI responses are mocked for now (`delu-ai` `MockLlm`). Add no env variables, API keys or secrets.
- The AI never writes the user's text. No API may return replacement text for a note.
- Write tests next to the code (`#[cfg(test)]`) and in `tests/`. `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` must pass before committing.
- Commit often with Conventional Commits (`feat(delu-md): …`, `fix: …`, `test: …`, `docs: …`, `chore: …`).
- Visual checks: only the web build, viewed through the Orca CLI built-in browser. On macOS, only check that the native build compiles; don't launch the app.
