# Delu Pad (app)

Delu Pad is a writing app for people who think by writing. As you draft, an AI reads along like a sharp friend and leaves notes in the margin: a counterpoint, an assumption you didn't state, a line that contradicts something you wrote last month. It helps you find the gaps and the links between your ideas, but it never writes a word for you. Your notes stay plain Markdown files in a folder you own.

This directory holds the desktop and web app, written in Rust on [GPUI](https://www.gpui.rs/). It is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md); see [Credits and licence](#credits-and-licence).

Early development. Feature status on each platform is in [docs/spec/parity.md](../../docs/spec/parity.md), and the product spec is [docs/spec/BRIEF.md](../../docs/spec/BRIEF.md).

## What it does now

- Markdown notes in real folders. Each note is a `.md` file, and Markdown shortcuts format as you type.
- Markdown only. New databases, boards and `.xml` documents are switched off (`DATABASES`, `BOARDS` and `XML_DOCS` in `src/delu.rs`). Existing files of those kinds still open.
- Delu, who reads along. Press ⌘↩ (Ctrl+Enter on Windows and Linux) or click **Check me**. It underlines phrases and writes notes in a margin beside the text. Notes are sidecar files under `.delu/annotations/`. Delu is a mock for now, and never writes into your note.
- No account. Telemetry is removed, and update checks are off (`NETWORK_ENABLED = false`).
- The web build runs the same code in a browser. Its notes are kept in the browser's storage (OPFS), and it opens a sample library from `platforms/web/delu-library/`.

## Build and run

### Native: macOS, Windows, Linux

You need the Rust toolchain. `rust-toolchain.toml` pins 1.100.1, and rustup installs it on first use.

- macOS: the Xcode Command Line Tools, and the Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain`.
- Windows: Visual Studio 2022 C++ Build Tools and the Windows SDK.
- Linux: the Debian or Ubuntu packages the build needs (`platforms/linux/linux-deps.sh` installs them, and more): `libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libfreetype6-dev libwayland-dev libx11-xcb-dev libvulkan-dev libssl-dev`.

```sh
cd app
cargo build                                 # debug build
cargo test --bin delu_md delu              # Delu tests
DELU_HOME=/path/to/scratch cargo run    # run against a scratch library, not your own notes
```

Without `DELU_HOME` the app opens your default library. While developing, point it at a scratch folder. The `delu` command line tool builds with `cargo build --bin delu`.

### Web: wasm32

One-time setup, from `app/`:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked --root ~/.local/wasm-bindgen-0.2.129
cargo install wasm-opt --locked
```

The wasm-bindgen version must match `Cargo.lock`. Then, from the repository root:

```sh
scripts/web-dev.sh      # quick build (release profile, no wasm-opt), served on http://127.0.0.1:8791/ (PORT=… to change)
scripts/web-build.sh    # release build (web profile, wasm-opt -Oz) into target/web-release
```

The release folder is about 28.5 MB (24.1 MB of it wasm). The sizes and how they were measured are in [DELU.md](../../docs/architecture/DELU.md#download-size-web-release).

### Checks

```sh
scripts/check-native.sh    # cargo build in app/, then the root workspace tests
```

## Layout

| Path | Contents |
|---|---|
| `src/` | The app (crate `delu-pad`): windows, editor, sidebar, settings, Delu (`src/delu_reader/`) and the web entry point (`src/web/`) |
| `crates/delu-doc` | `delu-doc`, the document engine. It does not depend on GPUI and must build for wasm32 |
| `apps/delu-cli` | `delu_cli`, the `delu` command line for scripts and agents |
| `web/` | Web build script, index page, fonts and the sample library |
| `vendor/` | A pinned snapshot of Zed's GPUI with our patches |
| `assets/`, `packaging/`, `scripts/` | Fonts and icons, installer and release scripts, build helpers |

## Read first

- [docs/spec/BRIEF.md](../../docs/spec/BRIEF.md): the product and build brief, which is the spec.
- [DELU.md](../../docs/architecture/DELU.md): what this fork changes from Quiet, build times and download size.
- [CLAUDE.md](CLAUDE.md): working rules for code in this directory. [AGENTS.md](AGENTS.md) is the same file.
- [CONTRIBUTING.md](CONTRIBUTING.md): building, testing and conventions inherited from Quiet.

## Credits and licence

Delu Pad is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu, released under the MIT licence. The document engine, the desktop app and much of the interface come from Quiet. The fork starts at upstream commit `3b1f4a33` ([UPSTREAM.md](../../docs/architecture/UPSTREAM.md)). Quiet's MIT licence and copyright notice are in [LICENSE-UPSTREAM](../../LICENSE-UPSTREAM), and third-party components are listed in [THIRD_PARTY.md](../../THIRD_PARTY.md). Quiet's name, icon and website are not used in this fork. Technical names such as `delu-pad` and the `delu` command keep their upstream names.
