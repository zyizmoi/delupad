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
| Web | A small demo at [delupad.app](https://delupad.app/#try); the full web build runs from source with `just web` | No hosted app |
| Android | Build it from source with `just apk` | No public download yet |

macOS builds are unsigned for now, so macOS asks you to confirm the first launch. The [tester guide](docs/beta/tester-guide.md) walks through it.

Bugs and questions: [open an issue](https://github.com/zyizmoi/delupad/issues). Security: report it privately, see [SECURITY.md](SECURITY.md).

## Status

> [!NOTE]
> **Beta.** The beta has no sync and no AI key inside it. Delu stays idle until you connect a provider in Settings › Delu AI, and with none connected it makes no reads. What each platform has: [Platforms](#platforms). What changed: [CHANGELOG](CHANGELOG.md). Release channels: [versioning](docs/development/versioning.md).

## Features

Write in blocks, and let Delu ask questions about what you wrote. Delu never writes your text.

### Writing

- Write with blocks for headings, lists, to-dos, quotes, tables, code, pictures, equations and diagrams, saved as plain Markdown.
- Type `#` for a heading or `/` at the start of a line to add a block.
- Link notes together — type `@` or `[[` and pick a note; the other note shows it under Linked here.
- Drag selected words and whole blocks to a new place.
- Press ⌘K or Ctrl+K to jump to a note or run a command, and search inside the open note.

### Questions about your writing

- Delu reads the open note and leaves margin notes beside your text. A margin note points out a counterpoint, an unstated assumption, a fallacy, or a line that disagrees with an earlier note.
- Ask for a read with Check me, or let Delu read after each paragraph, every five minutes, or only when you ask.
- Answer a margin note with Fair point, Argue back, Dismiss or Pin. Highlight your own words and add your own margin note.
- Delu can suggest that two notes are related. You choose whether to confirm the suggestion.

### Notes and connections

- Your notes are plain Markdown files in a folder you own, saved as you write, with past versions to restore.
- Keep notes in folders, pin the ones you use often, and find today's notes and your inbox in the sidebar.
- Deleted notes rest in Trash for a while before they are gone for good.
- See how the open note connects to other notes, and open the Graph to see the whole library as dots and lines.

### Works everywhere

- Use the same app on macOS, Linux, Android and in a web browser, with a phone layout on small screens.
- Type with your system keyboard's dictation where your device offers it; the words land in the editor like any other text.
- Choose light or dark, a page theme and a text size, and hide the chrome with Focus mode when you only want to write.
- Sync to your own git remote from desktop and Android (the beta has no sync yet), or use any sync tool on the notes folder.

## Privacy and network

Delupad has no account, no telemetry, no crash reporting, no update check and no analytics. Your notes are plain Markdown in a folder you own; keys live in the OS keychain (memory only on the web). Nothing leaves the device unless you turn it on:

- **Delu** sends the paragraphs it reads, and up to five short passages from earlier notes when it looks for contradictions, to the provider you pick. A one-time sheet names the host before the first read.
- **Sync** sends this folder, including `.delu/`, to the git remote you name, or as encrypted envelopes to the Delu Sync server you name (Delupad has none of its own). Both are off by default and greyed out in the beta, and git sync is not in the web build. Your own sync tool always works with the plain files.
- **Earlier-note search** downloads a 30 MB model once from huggingface.co, then runs on the device; matched passages can travel with a Delu read.
- **Web images** are off by default; a click loads one.
- **Voice** capture is planned and off in every build: Delupad records no audio, and none leaves the device.
- **Links and web search** open in your browser and send the address or the selected text to the site you chose.

The guide in the app (`Learn/Network and privacy.md`) and [docs/architecture/network.md](docs/architecture/network.md) list every host and switch.

The install address may count installer requests (country, curl or browser), and GitHub keeps its own download counts; the app sends nothing.

## Platforms

- macOS and Linux desktop apps
- Web
- Android app (the same GPUI code, run natively)

The beta on GitHub Releases is macOS and Linux; Android beta builds go to testers directly. `platforms/windows` holds a manual packaging script, but no Windows build ships or is tested yet. A native iOS app is planned after Android; until then the web build runs in a browser there.

## Repo layout

| Path | Contents |
|---|---|
| `apps/delu-pad/` | The GPUI app (desktop, web, Android): windows, editor, sidebar and settings. Began as a fork of Quiet.md, see [Credits](#credits) |
| `apps/delu-cli/` | The `delu` command line for scripts and agents |
| `crates/` | Core crates with no UI: `delu-md`, `delu-doc` (the document engine), `delu-core`, `delu-annot`, `delu-ai`, `delu-llm`, `delu-embed`, `delu-graph`, `delu-sync`, `delu-crypt`, `delu-git`, `delu-reader` and more |
| `platforms/` | Per-OS packaging and the web build (`android`, `beta-host`, `linux`, `macos`, `web`, `windows`) |
| `vendor/` | A pinned snapshot of Zed's GPUI with our patches ([vendor/PATCHES.md](vendor/PATCHES.md)) |
| `design/` | Mockups and design notes |
| `docs/` | The brief, architecture, development and release docs: start at [docs/README.md](docs/README.md) |
| `scripts/`, `tools/`, `xtask/` | Dev scripts, perf and test tools, repo guards |

## Build from source

You need [rustup](https://rustup.rs) (the pinned toolchain installs itself) and, on macOS, the Xcode Command Line Tools; [CONTRIBUTING.md](CONTRIBUTING.md) lists the rest per OS. Then:

```sh
cargo build -p delu-pad                                   # the native app
DELU_HOME=/tmp/delu-lib DELU_IN_MEMORY_SECRETS=1 cargo run -p delu-pad   # on a scratch library, never your own notes
just web                                                  # the web build on http://127.0.0.1:8791 (needs zsh)
```

A plain `cargo build`, `test` or `clippy` at the root skips the GPUI app (name it with `-p delu-pad`). `just check` runs what CI runs, and [CONTRIBUTING.md](CONTRIBUTING.md) covers tests, pull requests and the Rust rules. User-facing strings go through `tr(zh, en)`; `cargo xtask guard english` checks that new strings follow the rule. Dev builds include a **Perf HUD** (`⌘⇧P`, `Ctrl+Shift+P` on a PC): see [docs/development/perf-hud.md](docs/development/perf-hud.md).

## Docs

- [docs/spec/BRIEF.md](docs/spec/BRIEF.md): the product and build brief. It is the spec.
- [docs/beta/tester-guide.md](docs/beta/tester-guide.md): installing the beta on macOS, Linux and Android, and reporting a bug.
- [docs/README.md](docs/README.md): the docs index.
- [design/](design/): mockups. Visual tokens are in [design/design-notes.md](design/design-notes.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).

See [Credits](#credits) below. The upstream MIT licence does not cover the Quiet name and icon.

## Credits

Delupad began as a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu, released under the MIT licence. Thank you for the foundations. Its notice is kept in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
