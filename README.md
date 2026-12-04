<p><img src="design/logo/png/delu-pad-horizontal-color-1600.png" alt="Delu Pad" width="320"></p>

# Delu Pad

Read [CONSTITUTION.md](CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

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

## API keys for development

Add each key once, in the macOS Keychain (Linux: `secret-tool`). Debug builds, live tests and evals all read it from there. No environment variables, no key files; the key is never an argument, in shell history, in the repo, in a log or in a crash report.

```sh
scripts/keys.sh set anthropic      # hidden prompt; also openai, openrouter, opencode-go,
                                   # vercel-ai-gateway, google, deepseek
scripts/keys.sh list               # names and the last 4 characters only
scripts/keys.sh rm anthropic

cargo test -p delu-llm --features live -- --nocapture   # one tiny call per provider with a key (5 cent cap)
cargo run -p delu-evals -- --client live --provider anthropic --model claude-haiku-5-5 \
    --max-usd 0.50 --record evals/cassettes/haiku          # live run, saves each reply
cargo run -p delu-evals -- --client live --provider anthropic --model claude-haiku-5-5 \
    --replay evals/cassettes/haiku                         # offline and free, no key needed

scripts/dev-proxy                  # web build: http://127.0.0.1:8830, adds the key to /anthropic, /openai, ...
```

- **Native debug app:** when Settings has no key of its own for a provider, the key comes from the dev keychain. The key row reads "From dev keychain" and cannot be revealed. A pasted key takes precedence.
- **Web debug build:** a browser cannot read the Keychain, and the key must not reach the page. Start `scripts/dev-proxy`, open a quick web build (`scripts/web-dev.sh`, which builds with the `dev-proxy` cargo feature) with `?debug` and pick "<Provider> via dev proxy". The release web build (`scripts/web-build.sh`) is built without that feature and has none of this code or text. The proxy listens on 127.0.0.1 only, accepts pages on localhost only, drops the page's own credentials, and logs a method, a path and a status (never headers or bodies).
- **Release builds** never read dev keys: the reader is compiled in only with the `dev-keys` feature and `debug_assertions`. `scripts/check-no-dev-keys.sh` proves a release build carries no trace.
- Cassettes hold replies and token counts only, never keys or headers; a test scans them.
- Check the setup without real keys: `scripts/test-dev-keys.sh` (throwaway keychain service and the fake LLM server).

## Docs

- [docs/BRIEF.md](docs/BRIEF.md): the product and build brief. It is the spec.
- [docs/brief.html](docs/brief.html): the same brief as a web page.
- [design/](design/): mockups. Visual tokens are in [design/design-notes.md](design/design-notes.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).

The desktop app in `app/` is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md), which is MIT licensed. Quiet's license does not cover the Quiet name and icon.
