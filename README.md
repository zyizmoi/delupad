<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/logo/png/delu-pad-horizontal-on-dark-1600.png">
  <source media="(prefers-color-scheme: light)" srcset="design/logo/png/delu-pad-horizontal-color-1600.png">
  <img src="design/logo/png/delu-pad-horizontal-color-1600.png" alt="Delupad" width="320">
</picture></p>

# Delupad

[![CI](https://github.com/zyizmoi/delupad/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/zyizmoi/delupad/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/zyizmoi/delupad?include_prereleases)](https://github.com/zyizmoi/delupad/releases)
[![MIT licence](https://img.shields.io/github/license/zyizmoi/delupad)](LICENSE)

Delupad is a writing app with an AI reader that asks questions in the margin.<br>
It never writes a word for you.<br>
Your notes stay plain Markdown files in a folder you own.

<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/readme/hero-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/readme/hero-light.png">
  <img src="docs/screenshots/readme/hero-light.png" alt="Delupad's writing page: a paragraph of an essay with a margin note beside it, a counterpoint that asks a question" width="900">
</picture></p>

## Install

```sh
curl -fsSL https://delupad.app/install.sh | sh
```

| Platform | Get it | State |
|---|---|---|
| macOS (Apple silicon, Intel) | The installer above, or a `.dmg` from [Releases](https://github.com/zyizmoi/delupad/releases) | Beta |
| Linux (x86_64, aarch64) | The installer above, or an AppImage or `.tar.gz` from [Releases](https://github.com/zyizmoi/delupad/releases) | Beta |
| Android | Build it from source with `just apk` | No public download yet |
| Web | Build it from source with `just web` | Experimental |

The web build is experimental and mainly for local development. Delu AI features on the web need a local proxy that adds your API key, so the key never reaches the page ([setup](CONTRIBUTING.md#live-ai-in-development)). Windows and iOS have no build yet.

macOS builds are unsigned for now, so macOS asks you to confirm the first launch. The [tester guide](docs/beta/tester-guide.md) walks through it.

Bugs and questions: [open an issue](https://github.com/zyizmoi/delupad/issues). Security: report it privately, see [SECURITY.md](SECURITY.md).

## Status

Delupad is in beta. The beta has no sync, and Delu AI stays off until you connect a provider in Settings › Delu AI. Changes are listed in the [CHANGELOG](CHANGELOG.md).

## Features

### Writing

- Write with blocks for headings, lists, to-dos, quotes, tables, code, pictures, equations and diagrams, saved as plain Markdown.
- Type `#` for a heading or `/` at the start of a line to add a block.
- Link notes by typing `@` or `[[` and picking a note. The other note lists the link under Linked here.
- Drag selected words and whole blocks to a new place.
- Press ⌘K or Ctrl+K to jump to a note or run a command, and search inside the open note.

### Questions about your writing

- Delu reads the open note and leaves margin notes beside your text. A margin note points out a counterpoint, an unstated assumption, a fallacy, or a line that disagrees with an earlier note.
- Ask for a read with Check me, or let Delu read after each paragraph, every five minutes, or only when you ask.
- Answer a margin note with Fair point, Argue back, Dismiss or Pin. Highlight your own words and add your own margin note.
- Delu can suggest that two notes are related. You decide whether to link them.

### Notes and connections

- Your notes are plain Markdown files in a folder you own, saved as you write, with past versions to restore.
- Keep notes in folders, pin the ones you use often, and find today's notes and your inbox in the sidebar.
- Deleted notes stay in Trash for a while before they are gone for good.
- See how the open note connects to other notes, and open the Graph to see the whole library as dots and lines.

### Everywhere you write

- The same app runs on macOS, Linux and Android, with a phone layout on small screens.
- Dictate with your system keyboard where your device offers it.
- Choose light or dark, a page theme and a text size, and hide the chrome with Focus mode when you only want to write.
- Sync to your own git remote from desktop and Android (not in the beta yet), or use any sync tool on the notes folder.

## Privacy and network

Delupad has no account, no telemetry, no crash reporting, no update check and no analytics. Keys live in the OS keychain (in memory only on the web). Nothing leaves the device unless you turn it on:

- **Delu** sends the paragraphs it reads to the provider you pick, plus up to five short passages from earlier notes when it looks for contradictions. Before the first read, a sheet names the host.
- **Sync** sends this folder, including `.delu/`, to the git remote you name, or as encrypted envelopes to the Delu Sync server you name (Delupad runs no server of its own). Both are off by default and greyed out in the beta. Git sync is not in the web build.
- **Earlier-note search** downloads a 30 MB model once from huggingface.co, then runs on the device. Matched passages can travel with a Delu read.
- **Web images** are off by default; a click loads one.
- **Voice** capture is planned and off in every build, so Delupad records no audio.
- **Links and web search** open in your browser and send the address or the selected text to the site you chose.

The guide in the app (`Learn/Network and privacy.md`) and [docs/architecture/network.md](docs/architecture/network.md) list every host and switch. The install address may count installer requests (country, curl or browser), and GitHub keeps its own download counts. The app sends nothing.

## Repo layout

| Path | Contents |
|---|---|
| `apps/delu-pad/` | The GPUI app (desktop, web, Android): windows, editor, sidebar and settings |
| `apps/delu-cli/` | The `delu` command line for scripts and agents |
| `crates/` | Core crates with no UI: `delu-md`, `delu-doc` (the document engine), `delu-core`, `delu-annot`, `delu-ai`, `delu-llm`, `delu-embed`, `delu-graph`, `delu-sync`, `delu-crypt`, `delu-git`, `delu-reader` and more |
| `platforms/` | Per-OS packaging and the web build (`android`, `beta-host`, `linux`, `macos`, `web`, `windows`) |
| `vendor/` | A pinned snapshot of Zed's GPUI with our patches ([vendor/PATCHES.md](vendor/PATCHES.md)) |
| `design/` | Mockups and design notes |
| `docs/` | The brief, architecture, development and release docs: start at [docs/README.md](docs/README.md) |
| `scripts/`, `tools/`, `xtask/` | Dev scripts, perf and test tools, repo guards |

## Build from source

You need [rustup](https://rustup.rs) (the pinned toolchain installs itself) and, on macOS, the Xcode Command Line Tools. [CONTRIBUTING.md](CONTRIBUTING.md) lists the rest per OS.

```sh
cargo build -p delu-pad                                   # the native app
DELU_HOME=/tmp/delu-lib DELU_IN_MEMORY_SECRETS=1 cargo run -p delu-pad   # on a scratch library, never your own notes
just web                                                  # the web build on http://127.0.0.1:8791 (needs zsh)
```

A plain `cargo build`, `test` or `clippy` at the root skips the GPUI app, so name it with `-p delu-pad`. `just check` runs what CI runs. User-facing strings go through `tr(zh, en)`, and `cargo xtask guard english` checks new ones. Dev builds include a Perf HUD (`⌘⇧P`, or `Ctrl+Shift+P`): see [docs/development/perf-hud.md](docs/development/perf-hud.md).

## Docs

- [docs/spec/BRIEF.md](docs/spec/BRIEF.md): the product and build brief. It is the spec.
- [docs/beta/tester-guide.md](docs/beta/tester-guide.md): installing the beta on macOS, Linux and Android, and reporting a bug.
- [docs/README.md](docs/README.md): the docs index.
- [design/](design/): mockups. Visual tokens are in [design/design-notes.md](design/design-notes.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE). The upstream MIT licence does not cover the Quiet name and icon.

## Credits

Delupad began as a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu, released under the MIT licence. Thank you for the foundations. Its notice is kept in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
