# Network paths

Delu Pad makes no network call except the ones the user turns on: AI provider calls, git sync remotes, the pinned embedding-model download, and ChatGPT sign-in. There is no telemetry, no crash reporting, no update check, no font download and no analytics. This file lists every path that can reach a network, audited 4 Dec 2026 across `app/`, `crates/` and the packaging files.

The check `cargo xtask guard network` (step `check-network` in `cicd/ci.yaml`) fails if a shipped source names a host that is not in `cicd/network-allowlist.txt`. Adding a host needs a row here and the owner's sign-off.

## What can reach a network

| Path | Where in the code | Host | What it sends | When | The user turns it on |
|---|---|---|---|---|---|
| AI provider calls | `crates/delu-llm` (rig-core client), `crates/delu-ai`, `apps/delu-pad/src/delu_reader` | the provider the user picked: api.openai.com, api.anthropic.com, openrouter.ai, opencode.ai, ai-gateway.vercel.sh, generativelanguage.googleapis.com, api.deepseek.com; or a local server (Ollama, LM Studio) on localhost; or an endpoint URL the user typed | the prompt the feature builds (the passage or note it works on) and the user's API key in the auth header | only when the user runs an AI action | Yes: needs a key (or a local endpoint) entered in Settings. Mock by default |
| Voice transcription over the user's own Groq key | `crates/delu-voice/src/cloud.rs` (the request description; no network code of its own) | api.groq.com (`/openai/v1/audio/transcriptions`) | the recorded audio of one voice note, the language code, the model name and the user's API key. No prompt, no note titles, no library text | only when the user records a voice note with Groq picked as the speech engine | Yes: needs a Groq key entered in Settings and Groq chosen in Settings, Voice. **Off by default**; the on-device engine is the default (owner approval 4 Dec 2026) |
| ChatGPT sign-in | `crates/delu-native/src/chatgpt_auth.rs` | auth.openai.com (authorize and token), then api.openai.com | OAuth code and PKCE verifier; later the access token | only during sign-in and for AI calls made with that sign-in | Yes: the user starts the sign-in. The callback listens on 127.0.0.1 only |
| Git sync | `crates/delu-git` (libgit2: https and ssh) | the remote the user typed (any host) | the notes repository, over the git protocol, with the user's token or ssh key | when the user turns sync on, then on a sync | Yes: Settings, Sync. Off by default |
| Embedding model download | `apps/delu-pad/src/delu_sync/embed.rs` | huggingface.co, which redirects the file download to its CDN host `us.aws.cdn.hf.co` (both over HTTPS; a redirect to any other host is refused by the allowlist and the web CSP) | a plain GET of two files pinned by commit and SHA-256: `model.safetensors` (about 30 MB) and `vocab.txt`. No identifier, no note text | once, when the user turns on "Search by meaning" | Yes |
| Web images in notes | `apps/delu-pad/src/editor/image.rs` (`curl`) | whatever host the note's own `http(s)` image link names | a GET with a browser User-Agent | when a note with a remote image is shown, or one is pasted | Yes: Settings, Network and privacy, "Download web images". **Off by default** (it was on in the fork). Off, a click on the placeholder loads one image |
| Opening a link | `apps/delu-pad/src/editor/link.rs` | the link's host, in the user's browser | nothing from the app: the system opens the URL | when the user clicks a link, or types a search in the link box (google, bing, baidu or duckduckgo, per the setting) | Yes: a click |
| Web build: its own files | `apps/delu-pad/src/web.rs` | the same origin that served the page (relative URLs: the sample library bundle, its lazy pictures, `fonts/`) | a GET for static files | at page load, and when a lazy picture is shown | Not optional: it is the page's own site, no third party |
| Local loopback | `crates/delu-native/src/loopback.rs`, `crates/delu-dev-proxy` | 127.0.0.1 | the ChatGPT callback; the dev proxy is a developer tool, never in a release build (`cargo xtask guard no-dev-keys`) | during sign-in; dev only | Yes |

Opening a link or a file with the system (`cx.open_url`, `open`, `xdg-open`, `qlmanage`) hands the address to another program. The app sends nothing itself.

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
- Build time: cargo, the Android Gradle wrapper and scripts download dependencies. That is the developer's machine, not the shipped app.
- Dev scripts (`scripts/keys.sh`, `scripts/web-dev.sh`, the dev proxy, `scripts/update-contributors.py`) call hosts but are not shipped.

## Other Quiet leftovers fixed here

- The URL scheme `quietmd://` is now `delu://` (`delu_doc::app_url`, the macOS `CFBundleURLSchemes`, the Windows installer registry keys, the Linux desktop file, `quiet open` and its help). Old `quietmd://` links are no longer accepted.
- Release asset names are `delu-pad-<version>-...` (macOS zip and dmg, Windows setup, AppImage, Linux tarball) instead of `quiet-md-...`.
- The `quiet` command line tool's help no longer points at quiet.md or the s1dashu repository.
- Kept on purpose: internal crate and binary names (`delu-pad`, `delu-doc`, the `quiet` CLI), the `DELU_*` environment names, and the license files crediting the upstream author.
