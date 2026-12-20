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
> **Beta.** The beta has no sync and no AI key inside it. Delu stays idle until you connect a provider in Settings › Delu AI, and with none connected it makes no reads. What each platform has: [parity](docs/spec/parity.md). What changed: [CHANGELOG](CHANGELOG.md). Release channels: [VERSIONING](docs/spec/VERSIONING.md).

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
- Keep notes in folders, pin the ones you use often, and find today's notes and unfiled notes in the sidebar.
- Deleted notes rest in Trash for a while before they are gone for good.
- See how the open note connects to other notes, and open the Graph to see the whole library as dots and lines.

### Works everywhere

- Use the same app on macOS, Windows, Linux, Android and in a web browser, with a phone layout on small screens.
- Type with your system keyboard's dictation where your device offers it; the words land in the editor like any other text.
- Choose light or dark, a page theme and a text size, and hide the chrome with Focus mode when you only want to write.
- Sync to your own git remote from desktop and Android (the beta has no sync yet), or use any sync tool with the notes folder.

## Privacy and network

Delupad has no account, no telemetry, no crash reporting, no update check and no analytics. Your notes are plain Markdown in a folder you own; keys live in the OS keychain (memory only on the web). Nothing leaves the device unless you turn it on:

- **Delu** sends the paragraphs it reads, and up to five short passages from earlier notes when it looks for contradictions, to the provider you pick. A one-time sheet names the host before the first read.
- **Sync** sends this folder, including `.delu/`, to the git remote you name, or as encrypted envelopes to the Delu Sync server you name (Delupad has none of its own). Both syncs are off by default, off in the web build, and greyed out in the beta. Your own sync tool always works with the plain files.
- **Earlier-note search** downloads a 30 MB model once from huggingface.co, then runs on the device; matched passages can travel with a Delu read.
- **Web images** are off by default; a click loads one.
- **Voice** capture is planned, not available in this build: Delupad records no audio and no voice leaves the device. Groq transcription is likewise planned, not offered.
- **Links and web search** open in your browser and send the address or the selected text to the site you chose.

The guide in the app (`Learn/Network and privacy.md`) and [docs/architecture/network.md](docs/architecture/network.md) list every host and switch.

The download site counts downloads (file, version, country, curl or browser); the app sends nothing.

## Platforms

- macOS, Windows and Linux desktop apps
- Web
- Android app (the same GPUI code, run natively)

A native iOS app is planned much later, after Android; until then the web build runs in a browser there. The beta package is macOS and Linux only. Feature status on each platform is in [docs/spec/parity.md](docs/spec/parity.md).

## Repo layout

| Path | Contents |
|---|---|
| `apps/delu-pad/` | The GPUI app (desktop, web, Android): windows, editor, sidebar and settings. Began as a fork of Quiet.md, see [Credits](#credits) and [docs/architecture/APP.md](docs/architecture/APP.md) |
| `apps/delu-cli/` | The `delu` command line for scripts and agents |
| `crates/` | Core crates with no UI: `delu-md`, `delu-doc` (the document engine), `delu-core`, `delu-annot`, `delu-ai`, `delu-llm`, `delu-embed`, `delu-graph`, `delu-sync`, `delu-crypt`, `delu-git`, `delu-reader` and more |
| `platforms/` | Per-OS packaging and the web build (`android`, `beta-host`, `linux`, `macos`, `web`, `windows`) |
| `vendor/` | A pinned snapshot of Zed's GPUI with our patches ([vendor/PATCHES.md](vendor/PATCHES.md)) |
| `design/` | Mockups and design notes |
| `docs/` | Product brief, architecture, research and plans: start at [docs/README.md](docs/README.md) |
| `cicd/`, `scripts/`, `tools/`, `xtask/` | Local CI (Dagu), dev scripts, perf and test tools, repo guards |

## Build and test

You need Rust 1.100.1. `rust-toolchain.toml` pins it, and rustup installs it on first use, with clippy, rustfmt and the wasm32 and Android targets. `rust-version` in `Cargo.toml` (1.100) is the minimum the crates declare.

```sh
just test
just clippy
just clippy-app
cargo xtask fmt --check
```

A plain `cargo build`, `test` or `clippy` at the root skips the GPUI app, because the workspace default members exclude it. Name it with `-p delu-pad` when you mean the app.

The core crates must also build for the web:

```sh
cargo xtask core-wasm build
```

`scripts/ci-local.sh` runs the full checks: the CI DAG, `cicd/ci.yaml`, on Dagu.

Heavy builds share one queue. The queue runs at most two heavy tasks and three light tasks at a time, and six light tasks while no heavy task is running or queued. Each worktree can carry its own priority, so beta work can go first. See [build queue](docs/development/build-queue.md). `DELU_NO_QUEUE=1` bypasses the queue.

User-facing strings go through `tr(zh, en)` in the app. English is the default and the fallback when a translation is missing. `cargo xtask guard english` checks that new strings follow the rule.

## Dev builds

Run these from the repo root with [just](https://just.systems) (`brew install just`); `just --list` shows every recipe. `NAME=VALUE` arguments become environment variables, e.g. `just web PORT=8840`. Dev builds open a demo library under `target/`, never your own notes.

| Command | What it does |
|---|---|
| `just dev` | Debug mac app on the demo library; rebuilds and relaunches when the code changes (`just mac` runs it once). Needs `brew install watchexec` |
| `just web` | Web dev build on `http://127.0.0.1:8791`, rebuilt on changes |
| `just web-ai` | The web dev build plus the dev proxy, for live AI with your [dev keys](#api-keys-for-development) |
| `just android` | Debug APK on an emulator or attached phone; `just apk` only builds it |
| `just linux` | Linux tarball and AppImage, built in a container |
| `just keys` | Manage dev API keys in the Keychain |
| `just ci` | The full CI (`cicd/ci.yaml`) on Dagu |

Useful web URL flags: `?debug` (developer options, dev builds only), `?input=touch` (touch input), `?lib=<name>` (a bundled library).

Dev builds include a **Perf HUD**: press `⌘⇧P` (`Ctrl+Shift+P` on a PC). Release builds never carry it. See [docs/development/perf-hud.md](docs/development/perf-hud.md).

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

just proxy / just web-ai           # the same through just; web-ai also serves the page
scripts/dev-proxy                  # web build: http://127.0.0.1:8830, the app's endpoints for the page on 8791
```

- **Native debug app:** like every other build, it has no provider until one is connected in Settings › Delu AI with the user's own key. The app never reads the dev keychain (the `dev-keys` feature is inert); the dev proxy and the live test crates (delu-llm, delu-evals) read keys from `scripts/keys.sh` on their own side.
- **Web debug build:** a browser cannot read the Keychain, and the key must not reach the page. Start `scripts/dev-proxy`, open a quick web build (`scripts/web-dev.sh`, which builds with the `dev-proxy` cargo feature) with `?debug` and pick "<Provider> via dev proxy". The release web build (`scripts/web-build.sh`) is built without that feature and has none of this code or text. The proxy listens on 127.0.0.1 only, accepts pages on the web dev page's port only (8791 unless `PAGE_PORT` names another), forwards only the endpoints the app calls, drops the page's own credentials, and logs a method, a path and a status (never headers or bodies).
- **The app never reads dev keys in any build.** The reader lives in `delu-native` (compiled only with its `dev-keys` feature and `debug_assertions`) for the dev proxy and the live test crates; `cargo xtask guard no-dev-keys` proves a release build carries no trace of it and that the app's flag links none of it.
- Cassettes hold replies and token counts only, never keys or headers; a test scans them.
- Check the setup without real keys: `scripts/test-dev-keys.sh` (throwaway keychain service and the fake LLM server).

## Docs

- [docs/spec/BRIEF.md](docs/spec/BRIEF.md): the product and build brief. It is the spec.
- [docs/product/FEATURES.md](docs/product/FEATURES.md): every feature by name, what it does and where it runs.
- [docs/beta/tester-guide.md](docs/beta/tester-guide.md): installing the beta on macOS and Linux. The beta builds are hosted on the maintainers' beta host; the guide says where.
- [docs/README.md](docs/README.md): the docs index (architecture, research, plans, specs).
- [design/](design/): mockups. Visual tokens are in [design/design-notes.md](design/design-notes.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).

See [Credits](#credits) below. The upstream MIT licence does not cover the Quiet name and icon.

## Credits

Delupad began as a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu, released under the MIT licence. Thank you for the foundations. Its notice is kept in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
