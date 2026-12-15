<p><picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/logo/png/delu-pad-horizontal-on-dark-1600.png">
  <source media="(prefers-color-scheme: light)" srcset="design/logo/png/delu-pad-horizontal-color-1600.png">
  <img src="design/logo/png/delu-pad-horizontal-color-1600.png" alt="Delupad" width="320">
</picture></p>

# Delupad

Delupad is a writing app for people who think by writing. As you draft, an AI reads along like a sharp friend and leaves notes in the margin: a counterpoint, an assumption you didn't state, a line that contradicts something you wrote last month. It helps you find the gaps and the links between your ideas, but it never writes a word for you. Your notes stay plain Markdown files in a folder you own.

## Credits

Delupad began as a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu, released under the MIT licence. Thank you for the foundations. Its notice is kept in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The author of Quiet.md does not endorse or maintain Delupad.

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
- Sync to your own git remote from desktop and Android (the closed beta has no sync yet), or use any sync tool with the notes folder.

**Status: in development (0.1.0 on main).** The desktop app (GPUI), the web build and the Android build run from this repo, with Delu idle until you connect a provider in Settings › Delu AI (ChatGPT sign-in, an OpenAI key, or one OpenCode option); with none connected it makes no reads. A closed beta for macOS and Linux is hosted at beta.example.com with no key in the build and the one-line installer in [docs/beta/tester-guide.md](docs/beta/tester-guide.md). The beta builds are unsigned and not notarized yet. The owner's alpha builds carry the owner's key and stay local only. Channels are in [docs/spec/VERSIONING.md](docs/spec/VERSIONING.md). First runs open the six-screen Getting started flow instead of a tour, and a new desktop install defaults to `Documents/Delupad/notes`. See [docs/spec/parity.md](docs/spec/parity.md) for what each platform has.

## Privacy and network

Delupad has no account, no telemetry, no crash reporting, no update check and no analytics. Your notes are plain Markdown in a folder you own; keys live in the OS keychain (memory only on the web). Nothing leaves the device unless you turn it on:

- **Delu** sends the paragraphs it reads, and up to five short passages from earlier notes when it looks for contradictions, to the provider you pick. A one-time sheet names the host before the first read.
- **Sync** sends this folder, including `.delu/`, to the git remote you name, or as encrypted envelopes to the Delu Sync server you name (Delupad's hosted server by default). Both syncs are off by default, off in the web build, and greyed out in the closed beta. Your own sync tool always works with the plain files.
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

A native iOS app is planned much later, after Android; until then the web build runs in a browser there. The closed beta package is macOS and Linux only. Feature status on each platform is in [docs/spec/parity.md](docs/spec/parity.md).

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

Run these from the repo root. [just](https://just.systems) runs them (`brew install just`); `just` or `just --list` lists every recipe. Each recipe runs the script in the last column, and `NAME=VALUE` arguments become environment variables for it: `just web PORT=8840`, `just dev LIB=target/dev-library`. Watch mode needs `brew install watchexec`.

| Command | What it does | Runs |
|---|---|---|
| `just mac` | Debug run of the mac app: the show-off demo library (`platforms/web/delu-demo`: 152 linked notes with margin notes, tensions, proposals and pins), copied into `target/demo-home`. `LIB=target/dev-library` opens the old scratch library instead. Never your own notes | `scripts/mac-dev.sh` |
| `just dev` | The same, with watch: rebuilds and relaunches when `apps/delu-pad/src`, `apps/delu-pad/assets`, `vendor`, `crates/` or a Cargo file changes. Output in `target/mac-dev.log` | `scripts/mac-dev.sh` with `WATCH=1` |
| `just dev-demo` | Alias for the default of `just dev` (the demo library in `target/demo-home`). `RESET=1` copies it again, `WATCH=1` rebuilds on change | `scripts/mac-demo.sh` |
| `just dev-release` | Release build of the mac app on the demo library, once. `just dev-release WATCH=1` rebuilds on change | `scripts/mac-dev.sh` with `RELEASE=1` |
| `just app` | Release build bundled as `target/delu-mac/Delupad.app` (ad-hoc signed), then opened. Opening needs `DELU_HOME` on a scratch library, or `DELU_OWNER_REAL_LIBRARY=1` for the owner's real library. `OPEN=0` builds without opening | `scripts/mac-app.sh` |
| `just web` | Web dev build on `http://127.0.0.1:8791` (`PORT` changes it), rebuilt on changes. The open page reloads when a build lands. The dev server sends `Cache-Control: no-cache` on every file, and the wasm URL carries its content hash, so a reload never gets an older build (QA 56 E1) | `scripts/web-dev.sh` with `WATCH=1` |
| `just web-demo` | The show-off library as the default library of the quick web build, on `http://127.0.0.1:8792` (`PORT` changes it). Shares `target/web-dev` with `just web` and skips its own build while that one watches; `SKIP_BUILD=1` only serves. The browser keeps its copy of the library: `/reset` starts it again | `scripts/web-demo.sh` |
| `just web-release` | Release web build in `target/web-release` | `scripts/web-build.sh` |
| `just beta-mac` | Closed-beta macOS package for the beta host: ad-hoc signed, not notarized, no key in the build, sync greyed out | `scripts/beta-mac.sh` |
| `just beta-linux` | Closed-beta Linux AppImage: no key in the build, sync greyed out | `scripts/beta-linux.sh` |
| `just linux` | Linux release build (tarball and AppImage) in a container. `--arch aarch64` for arm64, `--distro-matrix` for the pinned smoke matrix | `scripts/linux-build.sh` |
| `just android` | Debug APK (with the Perf HUD) on an emulator: builds, boots `AVD` (default `delu_phone`) if no device is attached, installs, launches `app.delu.pad` and follows its logcat. `ATTACH_ORCA=1` also runs `orca emulator attach` | `scripts/android-dev.sh` |
| `just apk` | Debug APK only (with the Perf HUD), into `target/android/delu-pad-<stamp>-arm64-debug.apk` (and the stable `target/android/delu-pad-latest.apk` link; [versioning](docs/development/versioning.md)) | `scripts/android-build.sh` |
| `just proxy` | Dev proxy for live AI in the web build, on `http://127.0.0.1:8830`; reads the `delu-pad-dev` keychain key. Serves only the app's endpoints, and only pages on the web dev page's port (8791 unless `PAGE_PORT` says otherwise); `--allow-port` overrides. Flags pass through: `just proxy --allow-port 8840` | `scripts/dev-proxy` |
| `just web-ai` | Dev proxy plus the web dev build together; prints `http://127.0.0.1:8791/?debug&ai=proxy`, which preselects "OpenCode Go via dev proxy". `PORT` changes the page port, `PROXY_PORT` moves both the proxy and the page's build-time URL/CSP (dev only; a release build names no localhost). `WATCH=0` stops watching. Reuses a proxy already running, stops its own on exit | `scripts/web-ai.sh` |
| `just keys` | Dev API keys in the Keychain: `just keys set anthropic`, `list`, `rm` (see [API keys](#api-keys-for-development)) | `scripts/keys.sh` |
| `just ci` | The CI: the DAG in `cicd/ci.yaml`, run with Dagu | `scripts/ci-local.sh` |
| `just hot` | Opt-in hot patching of the native macOS app on the demo library, the same seed `just dev` opens in `target/demo-home`. `LIB=target/dev-library` opens the old scratch library; `DRY_RUN=1` prints `DELU_HOME` and stops without building or launching. Launches the GUI (see [docs/research/research-hot-reload.md](docs/research/research-hot-reload.md)). Its first full build goes through the pueue queue; `dx serve` and its patch rebuilds stay outside it | `scripts/mac-hot.sh` |
| `just ci-ui` | Dagu's web UI for the DAGs, on `http://127.0.0.1:8099` | `dagu server` ([cicd/README.md](cicd/README.md)) |
| `just owner-release` | Cut the next alpha or beta release tag on `main`. Alpha is for the owner's own devices with the owner's key and stays local only. Beta is for testers with no key. `--dry-run` prints the plan ([versioning](docs/development/versioning.md#owner-releases)) | `scripts/release-internal.sh` |
| `?debug` (dev builds only) | Web URL flag: development options, the local fake provider and, with `scripts/dev-proxy`, the dev-key providers. Release builds ignore it. | web page |
| `?input=touch` | Web URL flag: forces touch input (`?input=pointer` forces the mouse), for testing | web page |
| `?ai=proxy` | Web URL flag, dev build with `?debug`: preselects "OpenCode Go via dev proxy" (`just web-ai` prints the address) | web page |
| `?lib=<name>` | Web URL flag: opens the library bundled as `libraries/<name>.qmdb` (default `delu-demo`; the build also carries `delu`, the 412-note mockup library, and quick builds carry `delu-graph`) | web page |
| `?demo=mobile` | Web URL flag: the phone and tablet components instead of the app | web page |

Every dev recipe carries the **Perf HUD**: `just dev`, `mac`, `dev-release`, `dev-demo`, `hot`, `web`, `web-demo`, `web-ai`, `android`, `apk`, `apk-personal` and `linux-personal`, plus `PERF_HUD=1 just android-check`. Press `⌘⇧P` (`Ctrl+Shift+P` on a PC), or `⌘⌥⇧P` where a browser keeps the first; the first press in a dev build also turns developer mode on. The web build has no process to sample, so it leaves the CPU, memory and wake-up line out. No release or CI build has it (`cargo xtask guard no-perf-hud`). Each command's startup banner prints the key. [docs/development/perf-hud.md](docs/development/perf-hud.md) has the details.

By default, changing Rust code rebuilds and relaunches the app (`just dev`) or rebuilds the page (`just web`). `just hot` patches a running native app instead; it is opt-in and never in a release build. Theme CSS files reload live: a `.css` file in the library's `themes/` folder takes effect while the app runs, with no rebuild. The web dev page's reload poll goes only into the dev copy of `index.html` in `target/web-dev`; the release build never has it.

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
- [docs/beta/tester-guide.md](docs/beta/tester-guide.md): installing the closed beta on macOS and Linux. The beta builds are hosted at beta.example.com.
- [docs/README.md](docs/README.md): the docs index (architecture, research, plans, specs).
- [design/](design/): mockups. Visual tokens are in [design/design-notes.md](design/design-notes.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).

See [Credits](#credits) above. The upstream MIT licence does not cover the Quiet name and icon.
