# Delupad (app)

The GPUI app for desktop, web and Android. The product, platforms, build and run commands (`just mac`, `just web`, `just android`) are in the [root README](../../README.md); contributing and release packaging are in [CONTRIBUTING.md](../../CONTRIBUTING.md); the spec is [docs/spec/BRIEF.md](../../docs/spec/BRIEF.md).

## App-only notes

- Run a native build against a scratch library, never your own notes: `DELU_HOME=/path/to/scratch cargo run -p delu-pad`. Scoped checks: `cargo check -p delu-pad`, `cargo test -p delu-pad <filter>`.
- Markdown only. New `.xml` documents are switched off (`XML_DOCS` in `src/delu.rs`). Existing `.xml` files still open. Databases (`.sqlite` tables) are removed.
- Delu reads along on ⌘↩ (Ctrl+Enter elsewhere) or **Check me**. Notes are sidecar files under `.delu/annotations/`; with no provider connected Delu makes no reads (connect one in Settings › Delu AI), and it never writes into your note.
- No account, no telemetry, no update checks (`NETWORK_ENABLED = false`).
- The web build runs the same code. Its notes live in the browser's storage (OPFS), and it opens a sample library from [platforms/web/delu-library/](../../platforms/web/delu-library/). Web setup needs `wasm32-unknown-unknown`, `wasm-bindgen-cli` matching `Cargo.lock` and `wasm-opt`; `scripts/web-dev.sh` and `scripts/web-build.sh` do the rest. Sizes: [CONSTITUTION.md](../../CONSTITUTION.md) Article 1.

## Layout

| Path | Contents |
|---|---|
| `src/` | The app (crate `delu-pad`): windows, editor, sidebar, settings, Delu (`src/delu_reader/`) and the web entry point (`src/web/`) |
| `assets/`, `packaging/` | Fonts, icons, themes and installer metadata |

Working rules for code here: [AGENTS.md](AGENTS.md). Origin and licence: [docs/architecture/APP.md](../../docs/architecture/APP.md), [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md), [THIRD_PARTY.md](../../THIRD_PARTY.md).
