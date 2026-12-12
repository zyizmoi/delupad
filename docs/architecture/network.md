# Network paths

Delu Pad makes no network call except the ones the user turns on: AI provider calls, git sync remotes, the pinned embedding-model download, and ChatGPT sign-in. There is no telemetry, no crash reporting, no update check, no font download and no analytics. This file lists every path that can reach a network, audited 5 Dec 2026 across `app/`, `crates/` and the packaging files. Last checked: 5 Dec 2026.

The check `cargo xtask guard network` (step `check-network` in `cicd/ci.yaml`) fails if a shipped source names a host that is not in `cicd/network-allowlist.txt`. Adding a host needs a row here and the owner's sign-off.

## What can reach a network

| Path | Where in the code | Host | What it sends | When | The user turns it on |
|---|---|---|---|---|---|
| AI provider calls | `crates/delu-llm` (rig-core client), `crates/delu-ai`, `apps/delu-pad/src/delu_reader` | the provider the user picked: api.openai.com, api.anthropic.com, openrouter.ai, opencode.ai, ai-gateway.vercel.sh, generativelanguage.googleapis.com, api.deepseek.com; or a local server (Ollama, LM Studio) on localhost; or an endpoint URL the user typed | the prompt the feature builds (the passage or note it works on) and the user's API key in the auth header | only when the user runs an AI action | Yes: needs a key (or a local endpoint) entered in Settings. Mock by default |
| Browser cloud speech (not an app call) | the browser's own speech stack (`apps/delu-pad/src/voice/web_engine.rs` only asks for consent and stores the answer) | Google (Chrome), Apple (Safari); every other browser's speech service, named only as "this browser's speech service" (owner decision 5 Dec 2026) | the audio of one voice note, while the user speaks | after the consent sheet, only while speaking | Yes: the sheet |
| Voice transcription over the user's own Groq key | `crates/delu-voice/src/cloud.rs` (the request description; no network code of its own) | api.groq.com (`/openai/v1/audio/transcriptions`) | audio, language, model and key | **Planned; no Settings row in this build.** When it ships: audio goes to `api.groq.com` with the user's own key, only while the user records with Groq picked. Off by default; the on-device engine stays the default | — |
| ChatGPT sign-in | `crates/delu-native/src/chatgpt_auth.rs` | auth.openai.com (authorize and token), then api.openai.com | OAuth code and PKCE verifier; later the access token | only during sign-in and for AI calls made with that sign-in | Yes: the user starts the sign-in. The callback listens on 127.0.0.1 only |
| Git sync | `crates/delu-git` (libgit2: https and ssh) | the remote the user typed (any host) | the notes repository, over the git protocol, with the user's token or ssh key | when the user turns sync on, then on a sync | Yes: Settings, Sync. Off by default |
| Delu Sync | `crates/delu-sync` over the app's ports (`apps/delu-pad/src/delu_sync/dsync.rs`) | `delu-sync.example.workers.dev` (our hosted server, the default) or a server the user typed under Advanced (any host, like a git remote) | Encrypted envelopes with random blob ids (no file names, no note text), a sequenced change list (ids, sizes, times), device public keys and fingerprints, the scrambled recovery slot, and signed requests (Ed25519). The pairing secret and recovery key never leave the device | On app start, focus return, edits settling (2 min), backgrounding, and manual Sync now; never on a timer at rest. Work pending at quit stays in the sealed journal and runs on the next start | Yes: Settings, Sync, Delu Sync. Off by default; creation on our server needs the creation secret until the hosted beta. A user-typed server needs no allowlist row, exactly as a typed git remote does not |
| Embedding model download | `apps/delu-pad/src/delu_sync/embed.rs` (native fetch; the web build fetches through the page, `apps/delu-pad/src/web/persist.js`) | huggingface.co, which redirects the file download to its CDN host `us.aws.cdn.hf.co` (both over HTTPS; a redirect to any other host is refused by the allowlist and the web CSP) | a plain GET of two files pinned by commit and SHA-256: `model.safetensors` (about 30 MB) and `vocab.txt`. No identifier, no note text | once, when the user turns on "Search by meaning" — in the browser build the same opt-in download lands in the browser's private storage (OPFS), and no other host is contacted | Yes |
| Web images in notes | `apps/delu-pad/src/editor/image.rs` (`curl`) | a public `https` host only: the note's own image link must name one; loopback, private, link-local and carrier-NAT addresses are refused; redirects are followed by hand (curl `--max-redirs 0`, at most 3 hops), and every hop must be https to a public address under the same check before it is requested | a GET with a browser User-Agent | when a note with a remote image is shown, or one is pasted | Yes: Settings, Network and privacy, "Download web images". **Off by default** (it was on in the fork). Off, a click on the placeholder loads one image |
| Opening a link | `apps/delu-pad/src/editor/link.rs` | the link's host, in the user's browser | nothing from the app: the system opens the URL | when the user clicks a link | Yes: a click |
| Web search | `apps/delu-pad/src/editor/link.rs` | google.com, bing.com, baidu.com or duckduckgo.com (one, per the setting) | the selected text, in a browser search URL | when the user picks Web search | Yes: a click |
| Web build: its own files | `apps/delu-pad/src/web.rs` | the same origin that served the page (relative URLs: the sample library bundle, its lazy pictures, `fonts/`) | a GET for static files | at page load, and when a lazy picture is shown | Not optional: it is the page's own site, no third party |
| Local loopback | `crates/delu-native/src/loopback.rs`, `crates/delu-dev-proxy` | 127.0.0.1 | the ChatGPT callback; the dev proxy forwards only the app's endpoints, for the web dev page's port (8791 by default), and is a developer tool, never in a release build (`cargo xtask guard no-dev-keys`) | during sign-in; dev only | Yes |

Opening a link or a file with the system (`cx.open_url`, `open`, `xdg-open`, `qlmanage`) hands the address to another program. The app sends nothing itself.

Browser speech is the browser's own network call, not the app's: it goes through the browser's speech stack. The app's only part is the sheet that names the recipient and stores the answer.

> **Groq is planned; no Settings row in this build.** When it ships: audio goes to `api.groq.com` with the user's own key, only while the user records with Groq picked. Off by default; the on-device engine stays the default.

## Web hosting

Owner decision, 4 Dec 2026 (audit F5, D8): the web release is hosted on **Cloudflare Pages**, on a dedicated origin (OPFS and IndexedDB are kept per origin, so no other site shares it).

- `platforms/web/_headers` is **authoritative**. Pages applies it to every response: `frame-ancestors 'none'`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff` and the `Permissions-Policy`. A meta tag cannot carry `frame-ancestors` or any of the others. The release build copies the file into `dist/delu-web` (`platforms/web/build.sh`).
- The `Content-Security-Policy` meta tag in `platforms/web/index.html` stays as a **fallback**: it covers a host that ignores `_headers`, and a page opened from disk. It lists the same hosts as `cicd/network-allowlist.txt`. When a host is added, both the allowlist and the meta tag change together (and a row goes in the table above, with the owner's sign-off).
- `cicd/release-web.yaml` builds the files; the owner publishes them to Pages by hand from `dist/delu-web`. No account token is stored in the repo or in CI.

## Platform hardening

- **macOS (F31, D7).** App Sandbox on, from 0.x (owner decision, 4 Dec 2026). `scripts/release.sh` signs the app with the hardened runtime and the entitlements in `platforms/macos/delu-pad.entitlements` (`app-sandbox`, `files.user-selected.read-write`, `files.bookmarks.app-scope`, `network.client`, `network.server` for the 127.0.0.1 sign-in callback, `device.audio-input`), then notarises. Every library folder the user picks keeps a security-scoped bookmark in `folders.json` (`crates/delu-doc/src/folder_access.rs`). The app's old data moves into the container once (`container-migration.plist`), each old library folder is chosen once, reminders use `UNUserNotificationCenter`, the bundled `delu` tool is signed without the sandbox so it runs from Terminal, and ssh remotes use a key the user chooses (kept in the keychain). Details, limits and owner verification steps: [SANDBOX.md](SANDBOX.md). The Article 6 sandbox gate is met once the owner has checked a signed build.
- **Android (F10, F32, F33).** The manifest sets `usesCleartextTraffic="false"`, `allowBackup="false"`, `fullBackupContent="false"` and `dataExtractionRules` that exclude every domain from cloud backup and device transfer; the only exported component is the launcher activity. The Gradle wrapper is pinned by `distributionSha256Sum`. Release builds are signed with a key kept in the macOS keychain (service `delu-pad-android-release`, set up once with `scripts/android-keystore.sh setup`, never a repo file or an environment variable); `scripts/android-build.sh` and `scripts/release.sh` (`WITH_ANDROID=1`) sign from it and refuse a release APK or AAB signed with the debug key. CI builds the release APK unsigned (`ALLOW_UNSIGNED=1`) for the size gate only.

## Removed in this change (they all went to the fork's host, quiet.md)

| Was | Host | What it sent | Now |
|---|---|---|---|
| Usage statistics (`src/usage.rs`) | telemetry.quiet.md | a random id, version, OS, CPU architecture and daily open counts, every six hours | Deleted, with the `usage_stats` and `auto_update` settings, the `DO_NOT_TRACK` / `QUIET_NO_TELEMETRY` handling and the stats worker (`app/services/stats`). It was already hard-off; the code is gone. Delu never had a first-run prompt for it |
| Updater (`src/update.rs`) | download.quiet.md | the platform name, then a package download (curl) | Deleted: the check, the policy file, the package fetch, the Settings row, the sidebar pill, the "Check for Updates" menu item, the update self-test and the release key. `src/update.rs` keeps only `newer()` for the "what's new" card and a TODO to add an opt-in updater with a release feed (docs/spec/VERSIONING.md) |
| Font downloads (`src/font_downloads.rs`) | download.quiet.md/fonts | a GET per font file | The download code is deleted and `apps/delu-pad/packaging/fonts.json` is empty: no font is offered or fetched. Fonts Delu needs ship in `assets/fonts` |
| GitHub sync over curl (`crates/delu-doc/src/remote`) | api.github.com | the Quiet GitHub REST client and its curl transport | Deleted (nothing called it; git sync is `delu-git`). The engine and its in-memory test remote stay |
| Publishing and packaging | download.quiet.md, s1dashu/quiet-md releases | upload of packages and the update manifest, the Homebrew cask | `scripts/publish-downloads.sh`, `scripts/update-cask.sh`, `packaging/homebrew`, `packaging/update-key.pub` deleted |

## Not changed, not a network call

- Crash reporting: none. The app writes logs to a local folder only.
- The "what's new" card (`src/changelog.rs`) is compiled-in text. It still holds Quiet's upstream notes, which docs/spec/VERSIONING.md says to empty before 0.1.5.
- Build time: cargo, the Android Gradle wrapper and scripts download dependencies. That is the developer's machine, not the shipped app. The Linux release image resolves apt packages from `snapshot.ubuntu.com` at one fixed timestamp, and `just linux --distro-matrix` pulls pinned images through `registry-1.docker.io`/`auth.docker.io`; both are build-time hosts in `cicd/network-allowlist.txt`, never reachable from the product. No note text, path or identifier is sent to them.
- Dev scripts (`scripts/keys.sh`, `scripts/web-dev.sh`, the dev proxy, `scripts/update-contributors.py`) call hosts but are not shipped.

## Other Quiet leftovers fixed here

- The URL scheme `quietmd://` is now `delu://` (`delu_doc::app_url`, the macOS `CFBundleURLSchemes`, the Windows installer registry keys, the Linux desktop file, `quiet open` and its help). Old `quietmd://` links are no longer accepted.
- Release asset names are `delu-pad-<version>-...` (macOS zip and dmg, Windows setup, AppImage, Linux tarball) instead of `quiet-md-...`.
- The `quiet` command line tool's help no longer points at quiet.md or the s1dashu repository.
- Kept on purpose: internal crate and binary names (`delu-pad`, `delu-doc`, the `quiet` CLI), the `DELU_*` environment names, and the license files crediting the upstream author.
