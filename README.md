<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/logo/png/delu-pad-horizontal-on-dark-1600.png">
  <source media="(prefers-color-scheme: light)" srcset="design/logo/png/delu-pad-horizontal-color-1600.png">
  <img src="design/logo/png/delu-pad-horizontal-color-1600.png" alt="Delupad" width="320">
</picture></p>

# Delupad

[![CI](https://github.com/zyizmoi/delupad/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/zyizmoi/delupad/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/zyizmoi/delupad?include_prereleases)](https://github.com/zyizmoi/delupad/releases)
[![MIT licence](https://img.shields.io/github/license/zyizmoi/delupad)](LICENSE)

Delupad is a thinking and writing app that connects ideas and sharpens arguments. Your notes stay plain Markdown files in a folder you own. Available on macOS, Linux, and Android.

Written in Rust and drawn on the GPU by [GPUI](https://gpui.rs), the UI framework behind the [Zed](https://zed.dev) editor.

<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/readme/hero-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/readme/hero-light.png">
  <img src="docs/screenshots/readme/hero-light.png" alt="Delupad's writing page: an essay called A street is a room without a ceiling, with the writer's own note beside a highlighted line and, further down, a counterpoint from the AI beside an underlined claim" width="900">
</picture></p>

## Light and fast

<p><picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/screenshots/readme/performance-narrow-dark.svg">
  <source media="(max-width: 600px)" srcset="docs/screenshots/readme/performance-narrow-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/readme/performance-dark.svg">
  <img src="docs/screenshots/readme/performance-light.svg" alt="Installed on a Mac: 64 MB, from a 21.4 MB download. At rest with 2,000 notes: 129 MB RAM usage with all features enabled. Opening a note in a library of 5,000 takes 10.9 ms. Typing in a note of a million characters takes 4.4 ms and scrolling through it 4.2 ms, both under one frame at 120 Hz (8.3 ms)." width="900">
</picture></p>

Measured in December 2026 on an Apple M5 Pro with release builds; the sizes are 0.3.0-beta.1 for Apple silicon. Typing and scrolling are 95th percentiles, opening a note is a median, and all three count the app's own work, not the display's delay. RAM usage is a median of three launches of 0.2.0-beta.3 in a virtual Mac, at rest with 2,000 notes, the AI connected and the related-notes model loaded; it grows with the library. The limits we hold ourselves to are in [CONSTITUTION.md](CONSTITUTION.md), and [profiling.md](docs/development/profiling.md) lists the measuring tools.

## Install

```sh
curl -fsSL https://delupad.app/install.sh | sh
```

| Platform | Get it | State |
|---|---|---|
| macOS (Apple silicon, Intel) | The installer above, or a `.dmg` from [Releases](https://github.com/zyizmoi/delupad/releases) | Beta |
| Linux (x86_64, aarch64) | The installer above, or an AppImage or `.tar.gz` from [Releases](https://github.com/zyizmoi/delupad/releases) | Beta |
| Android 8 or newer (64-bit ARM) | An `.apk` from [Releases](https://github.com/zyizmoi/delupad/releases), or [build it from source](docs/development/android.md) | Experimental |
| Web | Build it from source with `just web` | Experimental |

The web build is experimental and mainly for local development. AI features in the web build need a small proxy running on your computer that adds your API key, so the key never reaches the page ([setup](CONTRIBUTING.md#live-ai-in-development)). Windows and iOS have no build yet.

macOS builds are unsigned for now, so macOS asks you to confirm the first launch. The [tester guide](docs/beta/tester-guide.md) walks through it.

Bugs and questions: [open an issue](https://github.com/zyizmoi/delupad/issues). Security: report it privately, see [SECURITY.md](SECURITY.md).

## Status

Delupad is in beta. Delu Sync, encrypted sync between your devices, is marked Beta: keep a backup of your notes while you use it. Git sync is not in the beta builds. The AI features stay off until you add an AI provider, or choose a model on your own computer, in Settings › Delu AI. Changes are listed in the [CHANGELOG](CHANGELOG.md).

## Features

### Writing

- Headings, lists, to-dos, quotes, tables, code, pictures, equations and diagrams, all saved as plain Markdown.
- Type `#` for a heading, or `/` at the start of a line to add a list, table, picture and more.
- Link one note to another by typing `@` or `[[` and picking it. The note you linked to shows which notes point to it.
- Select words or whole paragraphs and drag them to a new place.
- Press ⌘K (Ctrl+K on Linux) to jump to a note or run a command, and search inside the open note.

### Questions about your writing

- Delu, the AI in Delupad, reads the note you have open and adds short comments beside your text. A comment might raise a counterargument, point out an assumption you didn't state, flag a hole in your reasoning, or notice that you said the opposite in an earlier note.
- Use your own AI account, or a model on your own computer through Ollama, LM Studio, llama.cpp and others (Mac and Linux). A model on your computer asks questions; it doesn't look for tensions between notes yet.
- Ask for comments with the Check me button, or let Delu read after each paragraph, every five minutes, or only when you ask.
- Reply to a comment: agree with it, argue back, dismiss it, or pin it to keep it. You can also highlight your own words and write your own comment.
- Delu can suggest that two notes are about the same thing. You decide whether to link them.

### Notes

- Each note is a plain Markdown file in a folder you choose. Delupad saves as you type and keeps earlier versions you can go back to.
- Drag notes and folders into folders, pin the ones you use often, and find today's notes and your inbox in the sidebar.
- A folder's page shows cards with each note's first lines and how many of Delu's comments are open.
- Deleted notes go to the Trash and stay there for a while before they are removed for good.
- See which notes link to the one you have open, or open the Graph: a map of all your notes and the links between them.
- Hold a note's card (with the mouse, the trackpad or a finger) to see which words connect it to other notes.
- Share a note with a link anyone can read, through a [server you run](docs/sync-server.md#read-only-share-links) (not from the web build).

### On your devices

- macOS, Linux and Android run the same app, with a layout made for phones on small screens.
- Dictate with your keyboard's voice typing where your device offers it.
- Screen readers such as VoiceOver read your notes and what you type.
- Choose light or dark, a page style and a text size. Focus mode hides everything but your writing.
- Sync your notes between your devices, encrypted, with Delu Sync (Beta) through a [server of your own](docs/sync-server.md), or keep the folder in a sync service you already use. Sync with your own git repository is not in the beta builds yet.

## Privacy and network

Delupad has no account, no telemetry, no crash reporting, no update check and no analytics. Keys live in the OS keychain (on the web, and on Linux with no keyring, only in memory). Nothing leaves the device unless you turn it on:

- **The AI** sends the paragraphs it reads to the AI provider you pick, or to the AI app on your computer that you choose, plus up to five short passages from earlier notes when it checks whether you contradict yourself. Before it reads for the first time, Delupad shows you where the text will go.
- **Sync** sends the notes folder, including its hidden `.delu/` folder, to a git repository you choose, or encrypted to a Delu Sync server you choose (Delupad runs no server of its own). Both are off by default. Delu Sync is in beta; git sync is not in the beta builds. Neither is in the web build.
- **Share links** send a note you choose, locked on your device, to a server you run, and its later changes until you stop the link. Not in the web build.
- **Finding related notes** uses a 30 MB model, downloaded once from huggingface.co, that then runs on your device. Passages it finds can be sent along when the AI reads.
- **Images from the web** in your notes stay unloaded until you click one.
- **Voice** capture is planned and off in every build, so Delupad records no audio.
- **Links and web search** open in your browser and send the address or the selected text to the site you chose.

The guide in the app (`Learn/Network and privacy.md`) and [docs/architecture/network.md](docs/architecture/network.md) list every host and switch. The install address may count installer requests (country, curl or browser), and GitHub keeps its own download counts. The app sends nothing.

## Repo layout

| Path | Contents |
|---|---|
| `apps/delu-pad/` | The GPUI app (desktop, web, Android): windows, editor, sidebar and settings |
| `apps/delu-cli/` | The `delu` command line for scripts and agents |
| `crates/` | Core crates with no UI: `delu-md`, `delu-doc` (the document engine), `delu-core`, `delu-annot`, `delu-ai`, `delu-llm`, `delu-embed`, `delu-graph`, `delu-sync`, `delu-crypt`, `delu-git`, `delu-reader` and more |
| `platforms/` | Per-OS packaging and the web build (`android`, `linux`, `macos`, `web`, `windows`) |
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
