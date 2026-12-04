# Delu Pad (app)

Delu Pad is a notes app for your own computer. Notes are plain Markdown files in folders you choose, and a second reader can comment in the margin. This directory holds the desktop and web app, written in Rust on [GPUI](https://www.gpui.rs/). It is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md); see [Credits and licence](#credits-and-licence).

Early development. Feature status on each platform is in [docs/parity.md](../docs/parity.md), and the product spec is [docs/BRIEF.md](../docs/BRIEF.md).

## What it does now

- Markdown notes in real folders. Each note is a `.md` file, and Markdown shortcuts format as you type.
- Markdown only. New databases, boards and `.xml` documents are switched off (`DATABASES`, `BOARDS` and `XML_DOCS` in `src/delu.rs`). Existing files of those kinds still open.
- A second reader. Press ⌘↩ (Ctrl+Enter on Windows and Linux) or click **Check me**. It underlines phrases and writes notes in a margin beside the text. Notes are sidecar files under `.delu/annotations/`. The reader is a mock for now, and it never writes into your note.
- No account. Telemetry is removed, and update checks are off (`NETWORK_ENABLED = false`).
- The web build runs the same code in a browser. Its notes are kept in the browser's storage (OPFS), and it opens a sample library from `web/delu-library/`.

## Build and run

### Native: macOS, Windows, Linux

You need the Rust toolchain. `rust-toolchain.toml` pins 1.100.1, and rustup installs it on first use.

- macOS: the Xcode Command Line Tools, and the Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain`.
- Windows: Visual Studio 2022 C++ Build Tools and the Windows SDK.
- Linux: the Debian or Ubuntu packages the build needs (`scripts/linux-deps.sh` installs them, and more): `libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libfreetype6-dev libwayland-dev libx11-xcb-dev libvulkan-dev libssl-dev`.

```sh
cd app
cargo build                                 # debug build
cargo test --bin quiet_md delu              # Delu tests
QUIET_MD_HOME=/path/to/scratch cargo run    # run against a scratch library, not your own notes
```

Without `QUIET_MD_HOME` the app opens your default library. While developing, point it at a scratch folder. The `quiet` command line tool builds with `cargo build --bin quiet`.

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
scripts/web-build.sh    # release build (web profile, wasm-opt -Oz) into app/target/web-release
```

The release folder is about 28.5 MB (24.1 MB of it wasm). The sizes and how they were measured are in [DELU.md](DELU.md#download-size-web-release).

### Checks

```sh
scripts/check-native.sh    # cargo build in app/, then the root workspace tests
```

## Layout

| Path | Contents |
|---|---|
| `src/` | The app (crate `quiet_md`): windows, editor, sidebar, settings, the second reader (`src/delu_reader/`) and the web entry point (`src/web/`) |
| `crates/core` | `fdl_core`, the document engine. It does not depend on GPUI and must build for wasm32 |
| `crates/cli` | `quiet_cli`, the `quiet` command line for scripts and agents |
| `web/` | Web build script, index page, fonts and the sample library |
| `vendor/` | A pinned snapshot of Zed's GPUI with our patches |
| `assets/`, `packaging/`, `scripts/` | Fonts and icons, installer and release scripts, build helpers |

## Read first

- [docs/BRIEF.md](../docs/BRIEF.md): the product and build brief, which is the spec.
- [DELU.md](DELU.md): what this fork changes from Quiet, build times and download size.
- [CLAUDE.md](CLAUDE.md): working rules for code in this directory. [AGENTS.md](AGENTS.md) is the same file.
- [CONTRIBUTING.md](CONTRIBUTING.md): building, testing and conventions inherited from Quiet.

## Credits and licence

Delu Pad is a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu, released under the MIT licence. The document engine, the desktop app and much of the interface come from Quiet. The fork starts at upstream commit `3b1f4a33` ([UPSTREAM.md](UPSTREAM.md)). Quiet's MIT licence and copyright notice are in [LICENSE-QUIET](LICENSE-QUIET), and third-party components are listed in [THIRD_PARTY.md](THIRD_PARTY.md). Quiet's name, icon and website are not used in this fork. Technical names such as `quiet_md` and the `quiet` command keep their upstream names.
