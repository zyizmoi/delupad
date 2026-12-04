# Delu Pad app (fork of Quiet.md)

Forked from https://github.com/s1dashu/quiet-md (MIT) at upstream commit 3b1f4a33, imported with git subtree (squashed). Quiet's licence and copyright are in LICENSE-UPSTREAM.

## Names

Delu Pad is the only name a user or developer sees. The app package and binary are `delu-pad` (lib `delu_pad`), the command line is `delu` (crate `delu_cli`), the test and dev environment variable is `DELU_HOME`, and a dev run shows as "Delu Pad Dev" (scripts/dev-bundle.sh wraps the debug binary in target/dev/Delu Pad Dev.app). The library's hidden store folder is `.delu/library/`; a library made with the old folder name is moved once when it is opened (`LEGACY_STORE_DIR` in crates/delu-doc/src/store.rs). cargo xtask guard brand fails when the old name returns outside our own docs. Only the README credit, `LICENSE-UPSTREAM` and `THIRD_PARTY.md` name the upstream project.

## Native build (macOS)

Needs Xcode's Metal toolchain once: `xcodebuild -downloadComponent MetalToolchain`. The pinned Rust toolchain (rust-toolchain.toml, 1.100.1) installs itself.

```sh
export PATH="$HOME/.cargo/bin:$PATH"; cd app && cargo build
```

Time: about 72 s on an M-series Mac (44 s until the missing Metal toolchain stopped the first attempt, then 28 s), debug profile. Do not run the app from agents; only check that it compiles. The one exception is the perf probes (`cicd/perf.yaml`, `tools/perf/idle_probe.py`), which launch it against a temporary `DELU_HOME` and stop only their own pid.

## Web build

One-time tools: `rustup target add wasm32-unknown-unknown` (run inside app/, the pinned toolchain needs its own copy), `cargo install wasm-bindgen-cli --version 0.2.129 --locked --root ~/.local/wasm-bindgen-0.2.129` (must match Cargo.lock), `cargo install wasm-opt --locked`.

```sh
cd app && platforms/web/build.sh target/web-out        # web profile + wasm-opt -Oz
```

`cargo check --target wasm32-unknown-unknown` and `cargo clippy --target wasm32-unknown-unknown` at app/ both pass with zero warnings. `delu_cli` compiles to an empty binary there (its body is in `apps/delu-cli/src/lib.rs` behind `cfg(not(target_family = "wasm"))`).

Time: about 4 m 30 s when the web profile changes; wasm is 24.1 MB (24,095,105 bytes) after wasm-opt. See Download size below. The page loads `libraries/<name>.qmdb`; Delu Pad bundles `platforms/web/delu-library/` (plain Markdown) as `libraries/delu.qmdb` and opens it by default. Serve the folder with any static server, for example `python3 -m http.server 8791 --bind 127.0.0.1` (port 8787 may be taken by wrangler on a dev machine).

## Android build

A native Android app: the same GPUI program (src/main.rs, built as the `delu_pad` cdylib from src/android_lib.rs) on the `gpui_android` backend (vendor patch 0061), loaded by a GameActivity host (platforms/android/, package `app.delu.pad`). The library is app-private storage, seeded on first launch from the demo bundle (`assets/delu.qmdb`, the same `platforms/web/delu-library` as the web build; src/bundle.rs, src/android.rs).

One-time tools: `cargo install cargo-ndk`, `rustup target add aarch64-linux-android` (run inside app/), the Android SDK with an NDK (tested with 30.0.16248370), platform 36 and build-tools, a JDK 17+ (`JAVA_HOME`), and network access for Gradle's first run.

```sh
scripts/android-build.sh                      # -> target/android/delu-pad-debug.apk (arm64-v8a)
adb install -r target/android/delu-pad-debug.apk
adb shell am start -n app.delu.pad/.MainActivity
```

The Rust side builds with `--profile android` (opt-level 2, no LTO, about a minute) and Gradle only packages it. Logs: `adb logcat -s delu:V RustStdoutStderr:V AndroidRuntime:E`. The debug APK is 74.9 MB (the stored `libdelu_pad.so` is 71.2 MB). `VARIANT=release scripts/android-build.sh` builds the size variant (profile `android-release`: opt-level s, fat LTO, one codegen unit, symbols stripped, panic=abort; the library deflated in the APK): 23.5 MB (`.so` 45.7 MB), measured 4 Dec 2026. It takes about 20 minutes with the machine free and is signed with the debug key. `scripts/size-gate.py apk` checks it against the 60 MB budget.

Choices: targetSdk 34 and `WindowCompat.setDecorFitsSystemWindows(true)` keep the surface inside the system bars, because the app has no inset handling yet; `adjustResize` shrinks the surface when the keyboard opens; the activity handles configuration changes itself, so rotation resizes the window without recreating it.

Folders, git, power: "Open folder…" opens the Storage Access Framework tree picker (`MainActivity.java`, `Saf.java`, `src/android/saf.rs`). A picked folder is mirrored into `files/shared/<name>` and rescanned when the app opens, returns to the foreground and leaves it (a SAF tree cannot be watched); the three-way plan (shared folder, mirror, last-sync manifest; a conflict keeps both files) is `delu_sync::shared`. Git sync is the same `delu-git` over libgit2 with OpenSSL built for the NDK; its CA certificates are loaded from the system store from memory (that OpenSSL has no file I/O), and the token is kept by the Keystore secret store. Battery and Battery Saver feed the reader's power gates over JNI (`src/android/power.rs`). A developer can check git on a device by creating `files/probe-git` (first line may be an https URL to clone); the result is logged.

Gaps: the phone layout is not responsive here; the phone layout is the desktop layout at 393 dp (the responsive layout of `src/delu_mobile/` is another branch); a very short `adb input tap` does not click buttons (a 120 ms press does; real fingers not tested); no `x86_64` or `armv7` build was tried; no release signing. More in docs/research/research-android-port.md.

## Download size (web release)

4 Dec 2026, after the graph, phone shell, versioning and logo merges: wasm 26,177,032 bytes, folder 30,666,266, first load 28,316,827, folder brotli 9,676,417. The size gates are now guardrails (wasm 30 MB, folder and first load 35 MB), see CONSTITUTION Article 1. The tables below are the earlier opt-level comparison.

Measured on the output of `scripts/web-build.sh` (web profile, wasm-opt -Oz), this tree after the wasm32 cleanup. Every file is compressed on its own, as a static server would send it: `gzip -9 -c` and `brotli -q 11 -c` (Homebrew brotli 1.2.1), counted with `wc -c`. "Folder" is every file in the output folder. "First load" is what the page fetches at start: `delu_pad.js`, `delu_pad_bg.wasm`, `icon.png`, `libraries/delu.qmdb` and the five fonts `index.html` preloads.

| Bytes | raw | gzip -9 | brotli -q 11 |
|---|--:|--:|--:|
| wasm, opt-level s (before) | 27,199,020 | 11,637,923 | 8,354,510 |
| wasm, opt-level z (now) | 24,095,105 | 10,341,842 | 7,621,114 |
| folder, before | 31,627,938 | 13,748,297 | 10,067,952 |
| folder, now | 28,524,023 | 12,452,219 | 9,334,523 |
| first load, before | 29,366,634 | 12,638,491 | 9,167,874 |
| first load, now | 26,262,719 | 11,342,413 | 8,434,445 |

The 25.9 MB wasm figure quoted earlier in this file predates the current Cargo.lock. The before row is the current tree at opt-level s, which I did not compare against the commit before the cleanup.

The wasm before the change had a code section of 18.7 MB and data segments of 8.2 MB: embedded assets such as the Delu fonts, the 官方图库 cover JPEGs in `assets/covers` (about 0.8 MB at full size) and others. It has no name section (`strip = "symbols"`). The 10.7 MB emoji font is native only and is not in the web build.

**Applied:** `opt-level = "z"` in the `web` profile (was `s`). It removes 3.1 MB of wasm and takes the folder under the 30 MB budget in BRIEF §7. It favours size over speed; I did not measure typing speed in the web build.

**Measured, not applied:**
- `wasm-opt --converge`: 34 KB smaller (0.1%) for about three times the wasm-opt time.
- `--remove-unused-module-elements` and `--strip-producers`: under 50 bytes each.
- `--remap-path-prefix` for panic paths: about 106 KB of path text in total, not worth changing RUSTFLAGS for the whole build.
- wgpu on wasm: its default features include no naga GLSL or SPIR-V front ends, so there is nothing to trim.
- Fonts: the Delu fonts are already Latin subsets. Inter and JetBrains Mono are fetched on start (about 1.9 MB raw). A Latin-only subset would drop the Greek and Cyrillic glyphs that board text can use, so that is a visual decision for the owner.
- Covers: serving `assets/covers` from the web folder would save about 0.8 MB but changes how the web build loads them.

Method for a fresh check: `zsh scripts/web-build.sh`, then for each file in `target/web-release` run `stat -f%z`, `gzip -9 -c` and `brotli -q 11 -c`.

## Scripts (repo root)

| Script | What it does | Time (M-series Mac) |
|---|---|---|
| `scripts/web-dev.sh` | `FAST=1` web build (release profile, no wasm-opt, ~48 MB wasm) into `target/web-dev`, then serves it on `127.0.0.1:${PORT:-8791}`. `SKIP_BUILD=1` only serves. | about 1 min incremental |
| `scripts/web-build.sh [out]` | Release web build (web profile + wasm-opt -Oz) into `target/web-release`. | about 4 m 30 s after a profile change; wasm 24.1 MB (24,095,105 bytes) |
| `scripts/check-native.sh` | `cargo build` in app/ (debug), then `cargo test --workspace` for the root crates. | about 30 s warm for the app, more cold |

## What the fork changed

- **Telemetry removed.** `src/usage.rs` (app) and `apps/delu-cli/src/usage.rs` never count or send anything.
- **Updates hard-disabled.** `update::NETWORK_ENABLED = false`: no update check, no policy poll, no downloads. Nothing touches the network at startup. The update settings rows and the About update row are removed from the UI.
- **Markdown-only.** `src/delu.rs` flags (`DATABASES`, `BOARDS`, `XML_DOCS`, all false) hide New database, New board, New document (.xml), Import DocxXML and New database from CSV; every new document is a Markdown file. The code stays compiled to keep upstream merges small. Existing .xml, .sqlite and .excalidraw files are still opened if present.
- **Rebrand.** User-visible "Quiet" is now "Delu Pad" (window title, menus, About, settings text, all locale tables), default library folder "Delu Notes", macOS bundle id `app.delu.pad` (scripts/release.sh), placeholder icon (pear-yellow rounded square with a dark "d", generated into assets/branding/). Cargo package and binary names, the `quietmd://` URL scheme, the `quiet` CLI and the `.quiet/` data folder keep their upstream names. Quiet's icon art and marketing site/ are removed.
- **Licence.** `LICENSE-UPSTREAM` keeps Quiet's MIT text; credited in `THIRD_PARTY.md`; upstream commit in `UPSTREAM.md`.

## Theme and fonts

- `src/delu_theme.rs` holds the design-notes tokens in OKLCH (light and dark), converted to sRGB at runtime; its test checks them against the hex values in design/design-notes.md. The craft/feishu neutral ramps (`craft::N*`, `ud::N*`) are now the warm paper-and-ink tokens and `B*` is the pear highlighter, so older code that names a ramp step follows the palette; `theme::adapt` maps those light tokens to their exact dark values (other colours still use the lightness mirror). `design::color` (shadcn names) and `Theme::*` read the tokens directly.
- The default document theme (id `feishu`, now named Delu) is Delu's page: Newsreader 20/31, 620 px measure, Bricolage Grotesque headings, Geist Mono code. The checked-in `assets/themes/*.css` are generated: `cargo test --bin delu-pad write_base_css -- --ignored`.
- Fonts live in `assets/fonts/delu/` (static, Latin-subset instances cut with fontTools from the official variable fonts of google/fonts and the static Geist Mono of vercel/geist-font; OFL texts beside them). They are embedded in the binary and the wasm (`src/delu_fonts.rs`), so platforms/web/build.sh needs no extra files; Inter and JetBrains Mono are still fetched on the web for the board's Arial substitute only.
- Appearance defaults to following the system; Settings › Appearance can force Light or Dark.

## Known gaps

- Port 8787 can be taken by another dev server (wrangler), so `scripts/web-dev.sh` defaults to 8791; override with `PORT=<n>`.
- The translated READMEs were removed: Delu Pad launches English-only. `skills/` and `packaging/` keep Quiet's names. The README is rewritten and English-only.
- The first native build needs Xcode's Metal toolchain (about 840 MB download).

## Palette, slash menu, Bring your own key settings

- **Command palette** (`src/delu_palette.rs`, `search.rs`): Cmd/Ctrl+K opens it (Link moved to Cmd+Shift+K). Commands, then notes, with matched letters highlighted, key caps and a footer. Search rows still share `Workspace::search_sel`. Not built: Cmd+Enter "open beside" and the `#` tag prefix (the footer shows them as the mockup does).
- **Slash menu** (`editor/menus.rs` `DELU_SLASH`, `editor/overlays.rs`): ten Markdown blocks in Basic and Rich, tile, name, and the Markdown each writes. Quiet's other blocks are no longer offered. Toggle writes a folding callout (`> [!note]-`). Cmd+/ selects the block and opens turn-into.
- **Block handle and drag**: bare "+" and grip; the drop slot is a 2px ink line with a ring; the lifted card has the pop shadow. Quiet's slot-gap model is kept.
- **Settings** (`src/delu_settings.rs`, `settings.rs`): pages General, Editor, Appearance, Delu, Shortcuts, Documents, About. Quiet's Agent page is removed (`agent_connect.rs` deleted). Delu: provider list, key field backed by the in-memory `delu_ports` `MemorySecretStore` (nothing is written to disk), model picker, cadence, battery, notes per read, per-kind switches. "Test key" and "Connect" call the mock and say so. Non-secret choices persist in `Preferences.reader` and drive the reader session live (`ReaderPrefs::to_settings`, `reader_apply_prefs`). Providers and what each can do come from one table, `Provider::caps()`; ChatGPT sign-in is hidden on web and OpenCode Go needs an opt-in. No key is seeded.

## Delu (margin)

`src/delu_reader/` wires delu-core into the editor. `bridge.rs` keeps a delu-core `Workspace` over a `SidecarVault` (a `MemoryVault` mirror of the library Markdown) and a `ReaderSession<MockLlm>`. The editor feeds it block edits, cursor-left, a focused-only tick, and Check me (Cmd/Ctrl+Enter or the top-bar button; ToggleTodo moved to Cmd+Shift+Enter). Annotations are located by quote with prefix/suffix scoring (`anchor.rs`), underlined by `marks.rs`, and shown as notes in a margin beside the text column (`margin.rs`, stacked by `layout.rs`). On a wide pane the editor centres the text column and the margin as one composition (`EditorMargin::reserve`); below 1000 px the margin hides behind the status toggle. Each note sits level with the first underlined line of its quote and is nudged down only to avoid overlap; clicking an underline or a note selects it, Esc deselects. The mock reader is allowed 6 notes per run. Sidecars live at `.delu/annotations/<note-id>.jsonl`: written to the library folder on native; on web they go into the in-memory library, which `src/web/storage.rs` saves to OPFS (or the opened folder), so they survive reloads. AI text never enters the note.

**Behaviours.** Focus mode (the Quiet mode, Cmd+. on macOS, Ctrl+Shift+Enter elsewhere) keeps only pinned notes: their underline stays and the note shrinks to its glyph in a 40 px gutter, the other paragraphs dim to 40 %, the top right reads "N pinned · Focus" and the footer "reader is quiet in focus". With a note selected: A Fair point, D Dismiss (the card turns into an 8 s Undo strip), R Argue back, P Pin; Alt+] and Alt+[ (anywhere in the window) select the next or previous note in reading order, wrapping, and scroll it into view (opening the panel when the window is narrow). New underlines fade in over 160 ms (`marks::fade`, one animation-frame request per frame while fading). A contradiction card shows the earlier claim in a tinted block with the earlier note's title and its frontmatter `created` date ("14 Mar") in mono, then the question; clicking the block opens that note and scrolls to the block holding the quote. The mock reader emits a contradiction when a sentence and an earlier block share three key words and one has a negation or an antonym pair (more/fewer, raise/lower, ...); the seed pair is "Parking, March notes" against "Cities and cars". Below 1000 px (pane width) the margin is hidden behind the "Show notes" button (`state::margin_mode`).

### Your annotations (phase 2)

Highlights are yours, in pear yellow (`Token::HlMark`), drawn as a soft fill, not an underline. Select plain text and press Cmd/Ctrl+Shift+Y (Highlight, toggles off when the selection is already covered or the caret sits in one), or use the selection context menu. Cmd/Ctrl+Shift+K (Margin note) adds your own note on the selection or highlight. Both are stored in the sidecar through delu-annot, never in the Markdown, and re-anchor on edits like AI notes; a selection with formatting is refused. Your notes show in the margin in Newsreader with a pear left rule and "you" meta, visually apart from the AI's sans cards; Edit (E, Enter saves, Esc cancels) and Delete (D) work on them, and the AI's cards cannot be edited. Annotations whose text is gone appear in a "Detached (N)" panel at the bottom of the margin: select new words, then Re-attach to selection, or Delete. Pure plan logic is in `own.rs`.

Debug API additions: `__delu.select(quote)` selects text in the note; `__delu.own(what, id, body?)` with what one of `delete`, `reattach`, `submit`.

### Phones and tablets (`src/delu_mobile/`)

Platform pieces, not the responsive shell (phase two). `Env` (global, refreshed each frame by `delu_mobile::sync`) holds the size class (compact under 600, medium 600 to 999, expanded 1000 and up, three-pane at 1324; 20 px hysteresis), the input mode (touch or pointer; a physical key press switches to pointer, shows shortcut hints and hides the toolbar), the safe-area insets and the keyboard height (from the visual viewport on web). `layer.rs` draws the touch layer over the document: long press (500 ms) selects a word, 44 px handles, the selection bar (Highlight, Note, Copy, more; Highlight and Note call the reader's own actions, so the sidecar and the margin card are the desktop's); the 48 px keyboard toolbar (`toolbar.rs`) sits at `fully_visible_bounds` and calls existing editor actions. Components in `sheet.rs`, `swipe.rs`, `gutter.rs`, `bottom_bar.rs`, shown in the gallery and at `?demo=mobile`. Hooks into upstream code are marked "delu_mobile". Web: `?input=touch|pointer` forces the input mode; `platforms/web/index.html` has viewport-fit=cover, theme-color, the manifest and `window.__deluInput`. `__delu.mobile()` and `__delu.longPress(x, y)` are the debug entries.

### Web debug API (wasm32 only)

`window.__delu`: `state()` (JSON: note, status, notes with id/kind/state/quote/thread/rect, undo, fewer), `checkMe()`, `open(title)`, `act(id, action, body?)` with action one of `accept`, `dismiss`, `pin`, `undo`, `select`, `reply` (body is the reply), `fewer`, `keep`, `focus` (body `on` or `off`).

### Provider, gates and wake-up

- `delu_reader/provider.rs` builds the `LlmClient` from settings; `new_client` is the one place that picks the real implementation. Mock is the default.
- `?debug` in the web URL (or `reader.dev` in the desktop settings file) shows a "Local fake server (dev)" provider. Run `scripts/fake-llm-server.py` (port 8819); it answers Anthropic and OpenAI-compatible requests with canned notes and usage.
- Automatic runs are gated in `reader_evaluate` (focus, power, daily cap, 90 s gap, 12 per hour). There is no poll: the glue schedules one wake-up from `ReaderSession::next_wake` (`delu_reader/glue.rs`), plus a 60 s recheck (`HELD_RECHECK`) while a gate such as battery or the daily limit holds it; with the window unfocused it schedules nothing. Check me bypasses the gates.
- ChatGPT sign-in (desktop): Settings > Delu > ChatGPT runs `delu_reader/chatgpt.rs` (PKCE over `LoopbackRedirect`, system browser, tokens in the secret store under `chatgpt/tokens`, account shown from the token's email claim, Sign out deletes them). Tests use a fake authorize/token server; a real sign-in is never run. Running the reader on the plan is not wired yet (the provider is refused as "not built yet").
- `__delu.state()` also returns `held`, `spend`, `provider`, `mock` and `refusal`.

## Sync, watcher and earlier-note search (native)

`src/delu_sync/` (see docs/spec/sync-protocol.md, docs/architecture/embeddings.md). Pure parts (`model`, `prefs`) build for the web; `engine`, `scan`, `watch`, `embed`, `native`, `ui` are native only, and `stub` gives the web its entry points (Settings shows "Not available in the browser").

- **Watcher.** `LibraryWatch` (`delu_native::VaultWatcher`) follows the open library's top folder, polled every 500 ms (`TICK` in `delu_sync/native.rs`; moving to OS file events is the sync agent's work, so this timer is expected to go). A change to the open note calls `refresh_external` at once. The 2 s loop in `app.rs` (top-folder check, open-file stat, folder shape poll) still runs and is still a poll; only the reader's poll is gone (it has one scheduled wake-up, see "Provider, gates and wake-up"), the editor reloads in place and the reader re-anchors; other changed notes are pushed into the reader mirror (`Bridge::sync_note` / `remove_note`).
- **Git sync.** Settings > Vault and files > Sync, saved in its own file `delu-sync.json` (settings folder), off by default. The access token is in the OS keychain (`NativeSecretStore`, key `git-token:<host>`), or in memory for the session if there is no keychain; never in a file. `CommitDebounce` (2 min) is fed by watcher events; the sync runs on a background thread (`engine::sync_once`), once on open and when due; quit commits pending edits without pushing. The sync folder is the library open when the switch is turned on.
- **Status and conflicts.** Top bar "Sync · synced 3 min ago"; a banner under the header when notes need a look; the merge view (dialog) shows this device and the other device side by side and keeps either or both (`delu_sync::find_conflicts` / `resolve_conflict`; conflict copies: keep this note and delete the copy, use the other version, keep both). A scan of the library finds callouts and conflict copies (also Syncthing and Dropbox names).
- **Earlier-note search.** Settings switch "Search by meaning". On first use `embed::ensure` fetches `model.safetensors` and `vocab.txt` of potion-base-8M from a URL pinned to one revision through `curl` (the `Fetch` port), checks size and SHA-256, and keeps them in the app cache (`dirs::cache_dir()/delu-pad/models`). The model is never bundled. A `LazyEmbedder` is given to `ReaderSession` and reads the files at the first run that needs related notes; switching off drops it.
- **Tests.** `cargo test --bin delu-pad delu_sync`: temp bare repo (two devices, a conflict), file watcher on a temp library with annotation re-anchoring, merge-view file operations, download checks with a fake network (`HashingEmbedder` / lazy double for the reader).

## AI providers (delu-llm, rig-core)

One provider layer on every platform: `crates/delu-llm` implements `delu_ai::LlmClient` over rig-core (pinned `=0.47.2`). The app holds the client behind the trait; `MockLlm` stays the default and no keys or secrets come from the environment.

- **Constructor.** `delu_llm::client_for(&ProviderConfig, SharedSecrets) -> Result<BoxedClient, ConfigError>` reads the key from the `SecretStore` (`provider/<id>`) on every call. `client_with_bearer` is the same for the ChatGPT plan: `src/delu_reader/chatgpt.rs`'s `Bearer` reads the tokens at `chatgpt/tokens`, refreshes them near expiry through `delu_llm::NativeHttp`, stores the rotated set, and delu-llm sends the access token on rig's plain OpenAI Responses provider with `store: false`. `src/delu_reader/provider.rs::new_client` is the one place the app builds a client.
- **Web.** rig runs in the wasm over the browser's `fetch` (reqwest's wasm backend); no JS bundle, no bun. Anthropic gets `anthropic-dangerous-direct-browser-access`. Only providers whose `available_on_web()` is true are offered (Anthropic, OpenAI, OpenRouter, and the local servers if the user's server allows CORS). Debug: `__delu.ai(provider, baseUrl, key)` makes one call with both cache breakpoints and a schema and resolves to the reply and usage as JSON.
- **Native / Android.** The same crate; TLS is rustls with ring (no aws-lc). Android: bundled Mozilla roots, since the platform verifier needs a JNI handle. Calls run on one `delu-llm` worker thread, so any executor can poll them.
- **Cache breakpoints** are written exactly (two, with their own TTL; none extra) by a body hook in the transport; see `crates/delu-llm/PATCHES.md` for what rig does instead and the proposed upstream change. No patch of rig is carried.
- **Checks.** `cargo test -p delu-llm` (unit tests and the 32 scenarios against a loopback mock). Browser: `cargo run -p delu-llm --example mock_serve -- 8826`, build `crates/delu-llm/web-test` for wasm32, bind it with wasm-bindgen into a folder with its `index.html`, serve it, open it in the Orca browser: "PASS: 32 scenarios, 90 checks, 0 failed" (`docs/screenshots/web-rig-32-scenarios-in-browser.png`). Android: `cargo build -p delu-llm --target aarch64-linux-android` with the NDK's `aarch64-linux-android30-clang` as `CC_aarch64_linux_android`.
