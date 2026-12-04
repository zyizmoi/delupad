# Delu Pad

Delu Pad is a fast native app for notes and long-form writing. It has Notion-style blocks and stores everything as plain Markdown files, as Obsidian does. It adds a second reader: an AI that comments in the margin on counterpoints, fallacies, hidden assumptions and contradictions with your earlier notes, and never writes your text.

**Status: pre-alpha.** The repo holds the product brief, the design and the first Rust crates, which are still stubs. There is no app to run yet.

## Platforms

- macOS, Windows and Linux desktop apps
- Web
- Android companion app

iOS is not planned. Feature status on each platform is in [docs/parity.md](docs/parity.md).

## Repo layout

| Path | Contents |
|---|---|
| `crates/` | Rust core crates: `delu-md` (Markdown blocks), `delu-annot` (annotations), `delu-ai` (second reader). More are planned, see [docs/BRIEF.md](docs/BRIEF.md) §3.3 |
| `app/` | Desktop app, a fork of Quiet.md. Not added yet. It builds separately, and its steps will be in `app/DELU.md` |
| `design/` | Mockups and design notes |
| `docs/` | Product brief, research and feature parity table |

## Build and test

You need Rust 1.100.1. `rust-toolchain.toml` pins it, and rustup installs it on first use, with clippy, rustfmt and the wasm32 and Android targets. `rust-version` in `Cargo.toml` (1.100) is the minimum the crates declare.

```sh
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings -W clippy::pedantic
```

The core crates must also build for the web:

```sh
cargo build --workspace --target wasm32-unknown-unknown
```

CI runs these checks on every push and pull request.

## Docs

- [docs/BRIEF.md](docs/BRIEF.md): the product and build brief. It is the spec.
- [docs/brief.html](docs/brief.html): the same brief as a web page.
- [design/](design/): mockups. Visual tokens are in [design/design-notes.md](design/design-notes.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).

The desktop app in `app/` is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md), which is MIT licensed. Quiet's license does not cover the Quiet name and icon.
