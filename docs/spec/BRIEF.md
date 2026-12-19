# Delupad: product and build brief

Read [CONSTITUTION.md](../../CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

*Written 4 Dec 2026. Working name. Owner: Claude (planning and spec). Updated 4 Dec 2026 with the owner's decisions on the idea graph: storage, the frontmatter write on Confirm, and the reader's reason line (§2 rule 3, §3.2, §4.5, §5.7, §8, §10).*

Delupad is a writing app for people who think by writing. As you draft, an AI reads along like a sharp friend and leaves notes in the margin: a counterpoint, an assumption you didn't state, a line that contradicts something you wrote last month. It helps you find the gaps and the links between your ideas, but it never writes a word for you. Your notes stay plain Markdown files in a folder you own.

It is a fast native app with Notion-style blocks, stores everything as plain Markdown files the way Obsidian does, and adds **Delu**, an AI that reads your draft like a sharp friend and writes in the margin. It points out counterpoints, fallacies, hidden assumptions and contradictions with your earlier notes. It never writes your text.

![Desktop writing view with AI margin notes](../../design/desktop-main.png)

---

## 1. The product in one page

| | |
|---|---|
| **Platforms** | macOS, Windows and Linux desktops, the same app in a web browser, and Android. Phones and tablets get the full app, not a companion: first the web build in a mobile browser (installable), then a native Android build. A native iOS app is planned much later, after Android; until then the web build runs there |
| **Who it's for** | People who write to think: essayists, researchers, students, engineers with a notes habit |
| **The job** | Get the words down, then get challenged on them |
| **Promise 1** | Starts in under 400 ms, stays light on memory, uses no CPU when idle (targets in §7) |
| **Promise 2** | Your notes are `.md` files in a folder you own. Quit the app and nothing is lost |
| **Promise 3** | The AI reads and comments. It has no way to edit your files, and it never writes your text. When it finds that two notes agree or disagree, it says so in the app and writes nothing: a note changes only when **you** pick a word in the card's menu, which writes a frontmatter key and a link (§4.5) |
| **Promise 4** | Bring your own API key (BYOK) for any provider, including a model running on your own machine |
| **Promise 5** | Works anywhere: plain, documented file formats, any sync tool, and no Delu account needed for any feature |
| **Not in v1** | Real-time collaboration, databases, whiteboards, plugins, a chat panel |

**Why now.** Each part exists somewhere, but no one product combines them:

| Product | Native and fast | Open files | Blocks | AI that critiques without writing |
|---|:-:|:-:|:-:|:-:|
| Notion | ✗ Electron | ✗ cloud | ✓ | ✗ AI writes for you |
| Obsidian | ✗ Electron | ✓ | ✗ | ✗ plugins only |
| Quiet.md (GPUI, Nov 2026, 3.4k★) | ✓ | partly (`.md`, but rich notes are `.xml`) | ✓ | ✗ AI agents edit notes |
| Parallax, Antinomia (Obsidian plugins) | ✗ | ✓ | ✗ | partly, on request only |
| **Delupad** | ✓ | ✓ | ✓ | ✓ |

*Electron apps run inside a bundled web browser. GPUI is the native, GPU-drawn UI framework from the Zed code editor.*

Quiet is the closest competitor. Because it is MIT-licensed, §3 proposes forking its code as our starting point.

---

## 2. How it fits together

One Rust core holds all the logic. Each platform gets a thin UI on top.

```mermaid
flowchart TB
  subgraph D["Desktop app: macOS · Windows · Linux (GPUI)"]
    UI["Editor · sidebar · margin · palette"]
  end
  subgraph WB["Web (same GPUI app as WebAssembly)"]
    WUI["Browser tab: WebGPU or WebGL2 canvas"]
  end
  subgraph M["Phones and tablets"]
    MUI["Same GPUI app:<br/>web build on mobile, then native Android (phase 5)"]
  end
  subgraph C["delu-core (Rust, no UI code)"]
    V["Vault: read and write .md"]
    IX["Index: links, tags, search"]
    AN["Annotations: store and re-anchor"]
    RD["Delu: critique engine"]
    EM["Local embeddings"]
    SY["Sync: built-in git"]
  end
  UI --> C
  MUI -- UniFFI --> C
  WUI -- wasm-bindgen --> C
  V <--> F[("Your folder of .md files")]
  AN <--> S[(".delu/ sidecar files")]
  IX <--> DB[("Cache DB in app data<br/>(rebuildable)")]
  IX <--> GR[("Idea graph: in memory<br/>+ .delu/graph/relations.jsonl")]
  RD -- "read only" --> V
  SY <--> G[("Any git remote<br/>(or use your own sync tool)")]
  RD --> P["Your model:<br/>Anthropic · OpenAI · Google ·<br/>OpenRouter · Ollama · LM Studio"]
```

Five rules shape the design:

1. **Files are the truth.** The cache database can be deleted at any time and rebuilt from the folder.
2. **Annotations live beside the note,** in separate "sidecar" files. The `.md` file stays clean for Obsidian, git and every other tool.
3. **The AI has no write path, and it never writes your text.** The `delu-ai` crate (Rust package) gets read-only text and returns annotations and relations it found. Its output formats have no field for replacement text, and no API returns text for a note. The AI's own words (a margin note, a question, the one-line reason on a relation it found) are shown in the app and kept in `.delu/`; nothing inserts them into a note. A relation the AI found never writes to a note. **Your** own pick of agrees or disagrees does: a frontmatter key made of the relation type and a wikilink to a note (§4.5). Neither part is text the AI wrote, the function that writes it takes no string from the model, and it can be undone.
4. **Nothing runs when nothing changes.** No timers redraw the screen, no background indexing loops run, and no AI call goes out unless a trigger fires and the budget allows it.
5. **Platform-agnostic, no account.** Everything the app writes is Markdown or JSONL in a documented layout, so any device, tool or sync method can read it. All logic lives once in `delu-core`, which also compiles to WebAssembly; each platform only adds UI and storage adapters.

---

## 3. The stack

### 3.1 Desktop UI: GPUI, and two ways to get an editor

Decision (4 Dec 2026): the desktop app uses GPUI, with no web engine. GPUI ships no text field, so the editor decides whether this project succeeds. Someone has to build a block editor with text input, spellcheck, accessibility and IME support (the input method editor, the system tool for typing Chinese, Japanese and Korean, or CJK).

| | **A. Fork Quiet** (pick) | B. Own editor on gpui-kit (fallback) |
|---|---|---|
| What it is | Fork `s1dashu/quiet-md`, cut it down to Markdown only, add our crates | `gpui-component` 0.12 widgets plus a block editor we write, reusing MIT code from `quiet-md-editor` and `zorite-editor` |
| Editor ready? | Yes: blocks, a `/` menu, callouts saved as written, wikilinks, backlinks and CJK input. Quiet reports 5 ms typing on a 1M-character note | No. Our estimate: 6 to 12 engineer-months for three desktop OSes |
| Memory | Low. Quiet reports 330 MB for 15k notes in two windows. Zorite, another GPUI app, reports 86 to 138 MB | Probably lowest (unmeasured) |
| Main risk | Beta and one month old. It ships every 4 to 5 days, and one author wrote 1,120 commits against 51 from the next four contributors: a fast upstream with one key person | Time |
| License | MIT (the Quiet name and icon excluded) | Apache-2.0 |

*Ruled out:* Tauri 2 with the ProseMirror web editor. The UI researcher favoured it, because the browser engine brings IME, spellcheck, accessibility and a mobile build for free. It puts a web engine in the app, which breaks the decision above. The case for it is in [research-ui.md](../research/research-ui.md).

**Pick A, confirmed by a two-week spike** (a throwaway prototype, phase 0). A gives us a GPUI editor good enough for writing on day one. To keep the fork manageable:

- All Delu code lives in separate `delu-*` crates. The fork only gets thin hooks: an underline style per text range, a margin column, and editor events.
- Turn off what we don't need: databases, boards, Feishu `.xml` notes, telemetry. That keeps the binary small and leaves less code to maintain.
- We own the fork. It was imported once (see [fork-history](../architecture/APP.md)) and is not merged from upstream; we take a specific upstream fix by hand only when it matters.
- During the spike, also build one block type on B to size the fallback. If the fork can't keep untouched Markdown byte-identical, or its code is too tangled to cut down, switch to B.

**Spike acceptance tests.** A must pass every test with a pass mark. Tests marked "Recorded" are measured but don't decide the pick.

| Test | Pass mark |
|---|---|
| Open and save an unedited Obsidian note | Byte-identical file |
| Cold start to typing, 5k-note vault (notes folder) | Under 400 ms on an M-series Mac |
| Idle memory, 5k notes, one window | Under 150 MB |
| Typing latency, 10k-word note | Under 8 ms per frame |
| Runs on Linux: Wayland and X11, GNOME and KDE, Mesa drivers | Works (Quiet calls its Linux build experimental) |
| Runs on Windows 10 and 11, including high-DPI scaling | Works |
| CJK input (macOS, Windows, Linux fcitx5 and ibus) | Recorded (launch is English only) |
| Draw a margin note aligned to a text range | Works, stays aligned on scroll and resize |
| Idle CPU after 30 s | 0 % (no redraw loop) |
| Screen reader (VoiceOver, NVDA on Windows, Orca on Linux) reads a paragraph | Recorded |
| Spellcheck on macOS, Windows and Linux | Recorded |
| Battery drain, 30 min idle with a note open | Recorded |

### 3.2 Crates and libraries

Versions as of Dec 2026. Pin exact versions (`=x.y.z`) on everything before 1.0.

| Area | Library | What it does here | Watch out for |
|---|---|---|---|
| UI framework | GPUI: Quiet's patched copy (option A) or `gpui-pre` 0.3.15 (option B) | Drawing, layout, input | The API breaks weekly. Pin exactly |
| Widgets | `gpui-component` 0.12.0 (Apache-2.0) | Settings, lists, dialogs, palette, where Quiet lacks them | Must match the GPUI snapshot |
| Markdown parsing | `pulldown-cmark` 0.13.6 (MIT) | Parse, keeping each block's byte offsets | Never rewrite a whole file: replace only the edited block |
| Frontmatter (YAML header) | `saphyr` 0.4.1 | Read YAML | `serde_yaml` is deprecated. Edit our own key by string splice so user comments survive. The relation keys your own pick writes (§4.5) use the same splice: one key touched, every other byte kept |
| Text buffer | `ropey` 1.6.1 (MIT) | Per-block text, if the editor needs it | 2.0 is still beta |
| File watching | `notify` 9.0.0 + `notify-debouncer-full` 0.8.0 | See edits made in other apps | Two weeks old, needs Rust 1.91. Rescan on startup anyway |
| Cache, search | `rusqlite` 0.43.0, bundled SQLite with FTS5 (full-text search) | File index, links, backlinks, tags, full-text search, vectors | Keep it in the app-data folder, never in the synced folder. Not used for the idea graph (next row) |
| Idea graph | `petgraph` 0.8 (MIT/Apache-2.0) behind our own `GraphEngine` trait, in the new `delu-graph` crate. Optional: `relate` 1.5 (Neo4j's embedded graph database, Apache-2.0) as a Cypher adapter on the same trait, in `delu-graph-relate`, off by default | Typed relations between notes, neighbourhoods, paths, tensions, decision history; typed read-only graph tools for Delu, plus Cypher where relate is present | **This replaces the SQLite plan for the idea store** (owner decision, 4 Dec 2026). The graph is held in memory and rebuilt from the notes and `.delu/graph/` files (§4.5). petgraph is the default core on every platform; relate stays optional and native-only for now (it needs Rust 1.99, adds 2.9 MB gzip of wasm and a thread). See [research-graph-engine-spike.md](../research/research-graph-engine-spike.md) and [specs/idea-visualisation.md](specs/idea-visualisation.md) §8.5 |
| Quick switcher | `nucleo` 0.5.0 (MPL-2.0) | Fuzzy match on titles | |
| Anchoring | `similar` 3.2.1, `diff-match-patch-rs` 0.5.1, `strsim` 0.11.1 | Re-find annotated text after edits | `diff-match-patch-rs` fuzzy-match API unverified; a hand-written one is about 80 lines |
| Hashing | `blake3` 1.8.9 | Detect which blocks changed | |
| LLM access | `genai` 0.7.6, behind our own `LlmClient` trait | One API for Anthropic, OpenAI, Gemini, OpenRouter, Ollama, LM Studio | Mostly one author; breaking changes every minor version. Always name the provider explicitly: unknown model names fall back to Ollama |
| Ollama | Thin `reqwest` 0.13 call to Ollama's own API | Set `num_ctx` (context size) and `keep_alive` | Ollama's default 4,096-token context silently cuts long notes |
| Structured output | `schemars` 1.2.3 + `jsonschema` 0.64.1 | Generate the annotation schema, check every reply | Many providers silently ignore schema features |
| API keys | `keyring-core` 1.1.0 + per-OS stores (incl. `android-native-keyring-store` 2.0.0), `secrecy` 0.10.3 | Keys in macOS Keychain, Windows Credential Manager, Linux Secret Service, Android Keystore | Linux needs a keyring service running, so plan an encrypted-file fallback |
| Model list | Bundled `models.dev` snapshot (about 60 KB after trimming) + each provider's live `/models` | Model picker, with prices for the budget meter | Refresh in the background |
| Embeddings | `model2vec-rs` 0.5.1 + `potion-base-8M` (about 30 MB) | Turn text into vectors on device, to find earlier notes that might conflict | Downloaded once, when the user turns it on |
| Vector search | Flat int8 table, brute-force cosine | 50k chunks take about 13 MB, so no index is needed | |
| Android platform layer (phase 5) | GPUI on Android: our own thin platform crate, or the community `gpui-mobile` port (AGPL-3.0, so a licence decision) | Run the same GPUI app natively on Android | Zed has no Android backend; upstream PR #61057 was closed. See [research-delta-mobile.md](../research/research-delta-mobile.md) |
| Git sync | `git2` 0.21.0 (MIT/Apache-2.0) with vendored libgit2 and OpenSSL | Built-in commit, pull and push to any remote, the same code on desktop and Android | The pure-Rust `gix` 0.91 still lists push as not done. libgit2 is GPLv2 with a linking exception, which allows use in an MIT app. Use HTTPS with a token in the keychain; skip SSH on mobile at first |
| Packaging | `cargo-bundle` or Quiet's scripts for a signed, notarised macOS `.dmg`; a signed MSIX or installer on Windows (winget too); AppImage and Flatpak (Flathub) on Linux; Android APK on F-Droid and Google Play | Install and update | Flatpak sandboxing needs portal access to the notes folder |

**Left out on purpose:**
- **relate as the core graph store**: one month old on GitHub, 440 MB above the dataset at 20,000 notes, needs Rust 1.99. It is in the table above only as an optional Cypher adapter behind `GraphEngine`, so the app never depends on it. The earlier plan here (SQLite with recursive queries behind an `IdeaStore` trait) is dropped: the web build has no SQLite and the graph fits in memory.
- **tantivy** (search engine): only if FTS5 proves too slow or can't split Chinese or Japanese text into words.
- **sqlite-vec**: still alpha.
- **rig**: an agent framework, larger than we need.
- **Zed's editor crates**: GPL-3.0.
- **AppFlowy and Logseq code**: AGPL.

### 3.3 Web build: the same app in a browser

Zed showed this works. In 2026 it shipped Delta, its app for working with agents, to the web as "the same Rust application, compiled to WebAssembly", using GPUI's `gpui_web` backend (merged Feb 2026). Quiet already builds the same way for its browser demo. We follow that path, so the web app is the desktop app with different storage.

**How it runs**

| Part | Choice |
|---|---|
| Rendering | One `<canvas>`. `wgpu` uses WebGPU and falls back to WebGL2. Repaints only when something changes |
| Build | Stable Rust, `wasm32-unknown-unknown`, single-threaded. `cargo build` → `wasm-bindgen --target web` (CLI pinned to the `Cargo.lock` version) → `wasm-opt -Oz`. Quiet's `platforms/web/build.sh` is the template |
| Text input | GPUI's hidden `<textarea>` bridge for typing and IME. Fonts ship with the app |
| Notes storage | An in-memory vault saved behind the scenes to the browser's private file system (OPFS). On Chromium browsers, "Open folder" (`showDirectoryPicker`) edits a real folder. Other browsers import and export a zip |
| Search index | Rebuilt in memory on load. No SQLite on the web in v1 |
| API keys | Kept for the session only, or encrypted with a passphrase in IndexedDB. The browser has no keychain |
| AI calls | Straight from the browser. Anthropic, OpenAI, OpenRouter and Gemini accept browser requests; Anthropic needs its `anthropic-dangerous-direct-browser-access` header. Local Ollama works on desktop builds first |
| Git sync | Not in web v1. GitHub and GitLab git endpoints block browser requests (no CORS) |

**What changes in the core.** Each platform-specific piece sits behind a trait in a `delu-ports` crate, with native, web and Android adapters:

| Native crate | On the web, use instead |
|---|---|
| `std::fs` / `notify` | `Vault` trait: OPFS or File System Access; poll for outside changes |
| `rusqlite` | In-memory index (`sqlite-wasm-rs` later, in a worker, if needed) |
| `keyring-core` | `SecretStore` trait: WebCrypto + IndexedDB |
| `git2` | Off on the web |
| `reqwest` | `HttpClient` trait over the browser's `fetch` |
| `tokio`, `Instant::now` | Injected `Clock` and `Spawner`; `web-time` |
| `model2vec-rs` | Same crate with its `wasm` feature, in a Web Worker |

`clippy.toml` bans `Instant::now`, `SystemTime::now` and `thread::spawn`, and CI builds every core crate for `wasm32` on every push.

**Limits to accept for now:**
- Screen readers see one canvas.
- There is no browser spellcheck.
- The download is 9 to 16 MB compressed (Quiet's demo: 9.2 MB).
- Safari may evict stored data unless the user exports or syncs.

The web build is the "try it in a browser" version and the development preview. The desktop apps stay the main product.

**Development loop.** `scripts/web-dev.sh` builds a debug wasm and serves it on `127.0.0.1:8791`. The page is checked through the Orca CLI's built-in browser (`orca tab create`, `orca screenshot`, `orca console`). The native macOS build is only compiled, never launched, during development.

### 3.4 Repo layout

```
delu-pad/
├── apps/
│   ├── delu-pad/        GPUI app for desktop, web and Android (began as a fork, cut down)
│   └── delu-cli/        the `delu` command line for scripts and agents
├── crates/
│   ├── delu-core/       vault, Markdown splicing, watcher, SQLite index
│   ├── delu-annot/      annotation model, sidecar files, re-anchoring
│   ├── delu-ai/         LlmClient, providers, critique engine, prompts
│   ├── delu-embed/      model2vec, vector table
│   ├── delu-graph/      idea graph: GraphEngine trait, petgraph engine, relations log, areas, layout
│   ├── delu-sync/       sync conflict rules: block-aware merge, annotation log union
│   ├── delu-git/        built-in git sync (native only)
│   ├── delu-ports/      traits for vault, secrets, http, clock, ids
│   └── (also delu-md, delu-doc, delu-llm, delu-reader, delu-native, delu-evals, delu-dev-proxy)
├── platforms/           android, linux, macos, web, windows packaging
├── vendor/              pinned GPUI snapshot with our patches
├── cicd/                local CI on Dagu
├── scripts/             dev, build and release scripts (web-dev.sh, web-build.sh, ci-local.sh)
├── evals/               test set of paragraphs for scoring critiques
├── design/              mockups and design notes
└── docs/                this brief, research
```

---

## 4. Files and formats

### 4.1 Notes are plain Markdown

CommonMark/GFM with a YAML frontmatter header, limited to what Obsidian also reads. Notion-style blocks map like this:

| Block | Saved as | Opens in Obsidian? |
|---|---|:-:|
| Heading, list, quote, code, table, image | Standard Markdown | ✓ |
| To-do | `- [ ] task` | ✓ |
| Callout | `> [!note] Title` | ✓ |
| Toggle | `> [!note]- Title` (folded callout) | ✓ (as a callout) |
| Columns | `> [!columns]` containing `> > [!column]` | as nested callouts |
| Link, embed | `[[note#heading\|alias]]`, `![[note#^id]]` | ✓ |

**Block IDs are added only when needed.** A block gets a `^id` suffix in the file only when something links to it, as in Obsidian. Other blocks use IDs held in memory, so annotating a note never changes the file.

**Saving is a splice.** The editor keeps each block's byte range in the file. On save, only the edited block's bytes are replaced. Untouched blocks stay byte-identical, which keeps git diffs clean.

### 4.2 Annotations are sidecar files

```
~/Notes/
├── Essays/stop-making-cities-build-parking.md   ← your text, untouched
└── .delu/
    ├── annotations/01JF3K….jsonl                ← highlights, margin notes, AI notes, replies
    └── graph/relations.jsonl                    ← what Delu found and your choices, append-only
```

- **One append-only JSONL file per note** (JSON Lines: one record per line). Each line is one event: created, replied, dismissed, pinned. Because lines are only ever added, copies merge cleanly under git, Syncthing or Dropbox.
- **Linking the file to the note.** A note's frontmatter gets a `delu-id:` (a ULID, a sortable unique ID) only at these moments: when the note gets its first comment, the person's or Delu's, and when the person answers, keeps (Fair point) or dismisses a comment. Nothing else writes it (not a pin, an edit, a delete, a reopen or a re-anchor, "Keep here"), and it is never removed; it is what makes the link survive renames. `delu-id:` is the only frontmatter key Delupad writes: it never writes, adopts or removes a person's own `id:`. A beta.2 library kept its identity in a ULID-shaped `id:`; that shape is read as legacy identity so those libraries stay whole, and any other `id:` value is the person's alone. Identity is never derived from a path. A note that carried a log and was seen deleted or put in the Trash while Delupad ran never gets that log back by a quote: only the restored note (the same whole text) or the same file does. Otherwise, at the same path, a log is adopted by quotes only when every open card's quote that can be judged is in the new text and one of them is at least 40 characters and unique in the library. One leftover is accepted: a template note deleted while Delupad was closed can still be adopted by its long template quotes. Notes without annotations are never touched by the annotation system. (The one other thing that edits frontmatter is your own Confirm of a relation, §4.5.)
- **Anchor format:** the W3C Web Annotation quote selector, as used by the Hypothesis annotation tool. It stores the exact quote, 32 characters of context on each side, and a position hint.

```json
{"id":"01JF…","kind":"assumption","by":"ai","model":"claude-sonnet-5-5",
 "anchor":{"exact":"developers will build exactly as much parking",
           "prefix":"Scrap the mandates and ","suffix":" as their tenants are willing",
           "start":812,"end":857,"block_hash":"b3:9f2c…"},
 "title":"Who carries the cost?","body":"This holds only if…","confidence":"high",
 "sources":[],"state":"open","at":1764806400000}
```

### 4.3 Keeping annotations attached when text changes (re-anchoring)

```mermaid
flowchart TB
  A["Note opened"] --> B{"File hash<br/>unchanged?"}
  B -- yes --> OK["Use stored offsets"]
  B -- no --> C{"Edited inside<br/>Delu?"}
  C -- yes --> M["Shift offsets<br/>through each edit"]
  C -- no --> D["Diff old vs new text<br/>(similar)"]
  D --> E{"Quote found?"}
  M --> E
  E -- "exact or near" --> OK2["Re-anchored"]
  E -- "found, paragraph changed" --> ST["Stale: grey,<br/>dropped next read unless pinned"]
  E -- "not found" --> DT["Detached: kept in a list,<br/>never silently deleted"]
```

A fuzzy match can land on a similar-looking paragraph (Hypothesis bug #7571). So every match needs a minimum score and a heading hint, and a doubtful match shows as "uncertain" in the margin.

### 4.4 Sync: no account, any tool

Everything is plain files in a documented layout, so any sync method works and none needs a Delu account.

| Stage | How | Account needed |
|---|---|---|
| **v1, external** | Any folder sync: Syncthing, iCloud, Dropbox, OneDrive, or git you run yourself. The app watches the folder and handles conflicts | None |
| **v1, built-in git** (phase 5) | An optional switch. The app commits after 2 minutes idle and on quit, then pulls and pushes to any remote you choose (GitHub, Gitea, Forgejo, your own server). Same code on desktop and Android | Only your git host's |
| **Delu Sync** (built) | Optional end-to-end encrypted sync with an open protocol and a self-hostable server (spec below). Ships in native desktop and Android builds, off in the web build, and greyed out in the closed beta | None. Devices pair with each other |
| **Only if needed** | CRDT (a structure that merges simultaneous edits; `loro` 1.19, MIT), for live collaboration | n/a |

**Conflict rules, the same for every method:**

| File | Rule |
|---|---|
| `.md` notes | Three-way merge with diff-match-patch against the last synced version. If both sides changed the same block, keep both: write `Note (conflict 2026-12-04 laptop).md` (original name, then the day and the other device) beside the original and show a banner |
| `.delu/annotations/*.jsonl` | Union of lines, deduplicated by event ID. For git, the app writes `.gitattributes` with `merge=union` |
| Conflict copies from other tools | Detect Syncthing `.sync-conflict-` and Dropbox "conflicted copy" files, and offer the same merge view |
| Other files | Keep both |

Built-in git never shows git terms to the user: no "rebase", no conflict markers in notes.

**Android files.** Android's shared-folder access (the Storage Access Framework) doesn't support file watching. So Android offers two vault modes: app storage synced by built-in git (recommended), or a shared folder for Syncthing users, rescanned whenever the app opens.

#### Delu Sync (built, optional)

```mermaid
flowchart LR
  D1["Desktop"] -- "encrypted blobs" --> S["Delu Sync server<br/>(MIT, self-host or hosted)"]
  D2["Android"] -- "encrypted blobs" --> S
  S -- "change feed" --> D1
  S -- "change feed" --> D2
```

- **The server sees** only random blob IDs, sizes and times: no file names and no text.
- **Encryption:** XChaCha20-Poly1305, with the key derived from a vault passphrase by Argon2id (RustCrypto's `chacha20poly1305` and `argon2` crates). If you lose the passphrase you lose the cloud copy. Local files are unaffected.
- **Identity:** each device has its own key pair. A new device joins by typing a pairing code shown on a device already in the vault. No email and no password on the server.
- **API:** `PUT /v1/blobs/{id}`, `GET /v1/blobs/{id}`, `GET /v1/changes?since={cursor}`, and an optional WebSocket nudge. The protocol is documented in `docs/spec/sync-protocol.md` so anyone can write a client or server.
- **Server:** one Rust binary (`axum`, SQLite for metadata, local disk or S3-compatible storage for blobs). Delupad's hosted instance is the default server in Settings, and anyone can point the app at their own.
- **Merging** happens on the devices, using the rules above.
- **Don't double up:** the app warns if it detects another sync tool on a folder that uses Delu Sync.

### 4.5 Relations between notes: graph files and frontmatter

The idea graph (typed relations between notes: links, similar topic, same question, agrees, expands on, disagrees) is specified in [specs/idea-visualisation.md](specs/idea-visualisation.md), and what the app does with what Delu finds in [specs/ai-connections.md](specs/ai-connections.md) §5. Its storage follows the same rules as everything else here.

**Storage: in memory, plus files.** There is no graph database on disk and no SQLite store (this replaces the earlier plan).

| What | Where | Synced? |
|---|---|:-:|
| The graph itself | In memory, rebuilt on load from the notes and the files below | |
| Relations you wrote | In the notes: links, tags, and frontmatter keys | ✓ (they are the notes) |
| What Delu found and your choices | `.delu/graph/relations.jsonl`: **append-only** JSONL, one event per line (`proposed` means found by Delu; confirmed, dismissed, removed), merged by union like annotations | ✓ |
| Derived data (vectors, neighbour lists, areas, layout) | A cache in the app-data folder (OPFS on the web). It can be deleted at any time | ✗ |

**What Delu finds counts at once and stays in `.delu/`; your own pick writes to the note.** There is nothing to confirm (16 Dec 2026, [specs/ai-connections.md](specs/ai-connections.md) §5.1). When you pick *Agrees* or *Disagrees* in a card's menu, Delu writes it into the open note's frontmatter, so Obsidian and every other tool see it:

```yaml
---
status: draft
tags: [cities, housing]
supports:
  - "[[Minimum lot sizes are the same trick]]"
---
```

- **The key is the relation type** in snake_case: `supports`, `expands_on`, `pulls_against`, `same_question`.
- **The value is a YAML list of `"[[Note]]"` wikilinks.** Obsidian shows that as a linked list property, and relate's Markdown codec reads it as a relationship of that type.
- **Only that key is touched.** The edit is a string splice: comments, key order, quoting, line endings and the body stay byte for byte as they were. If the frontmatter does not parse, nothing is written and the card says "Could not save. Nothing changed."
- **It can be undone:** a message with Undo for 8 seconds, Cmd+Z, or picking another word later. Undo removes exactly what was added.
- **It is not the AI writing.** The write runs only when you pick. What goes into the file is a fixed relation name and a link to one of your own notes. The reader's reason line stays in `.delu/`. "Just a similar topic", "Just linked" and "Not related" write nothing to any note.

Delu also reads these keys back (and the aliases `related`, `up`, `contradicts`, `elaborates`, read-only), so a relation typed by hand in Obsidian shows up in the graph.

---

## 5. Delu, Delu (AI)

![Settings screen: bring your own key](../../design/settings.png)

**v1 rule: the AI never suggests wording.** An opt-in "how could I say this better?" on a selection is undecided, to be settled after real use. The annotation format reserves a disabled `wording` kind, so adding it later won't change the file format, and its text would still only appear in the margin.

**The AI never writes the user's text.** This holds for every AI feature, the relations of §5.7 included. No API returns replacement text for a note. What the AI writes is shown in the margin, the Connections panel or the Graph, in sans, and stored in `.delu/`. A note changes only by the user's own action.

### 5.1 One critique run

```mermaid
sequenceDiagram
  actor You
  participant Ed as Editor
  participant R as Delu
  participant LLM as Your model
  You->>Ed: finish a paragraph, move on
  Ed->>R: block settled (new or word-changed, hash changed)
  Note over R: checks: window focused? on battery?<br/>budget left? 90 s since last run?
  R->>LLM: cached prefix (rules + rest of note)<br/>+ changed blocks + related earlier notes
  LLM-->>R: JSON annotations, each with a verbatim quote
  Note over R: check schema · find each quote<br/>drop misses · dedupe · cap at 3
  R->>Ed: underline + closed margin note<br/>(no sound, no badge)
  You->>Ed: Fair point · Dismiss · Argue back · Pin
  Ed->>R: feedback tunes the next run
```

### 5.2 When it reads

A 2026 study of 16 writers and 1,100 AI interventions (arXiv 2609.01588) found writers ignored 64 % of interventions triggered by a pause in typing, but only 35 % of those triggered by selecting text. So a pause alone never triggers the reader: the paragraph must have been finished (cursor left, or 20 s idle) and its words must be new or changed.

| Trigger | Default | Notes |
|---|---|---|
| **Check me** (⌘↵), or select text and ask | On | Always allowed, even on battery |
| **Paragraph settled**: cursor left the block or 20 s without edits; the paragraph is new or its words changed (any length: a letter or a number in it is enough; unchanged, empty and spacing-only changes never read) | On | The main trigger |
| **Sweep** every 5 min while writing | Off | Also keeps the provider's 5-minute prompt cache warm (repeated prompt starts are billed at a discount) |
| **On manual save** | Off | Explicit saves only (⌘S or the menu Save); autosaves do not count |

**Gates on every automatic run:** window focused; not on battery (default, can be changed) and not in low-power mode; at least 90 s since the last run; under the hourly run cap (default 12); under the daily dollar cap.

**Where you choose it:** Settings › Delu AI, beside the key (the cost-related home); the palette commands "Read after each paragraph", "Read every 5 minutes" and "Read only when I ask" (⌘K) set the same choice anywhere, and the consent sheet asks once before the first live read. The margin shows no schedule control and the top bar carries no schedule control; a non-default choice rides the reader status ("Delu · … · reads only when you ask"), and the default says nothing.

**Settings › Delu AI in two tiers:** provider, key, model, when it reads, today's spend and the one privacy line first; what it looks for, the caps and battery rows, the daily-cap stepper and the full privacy list behind one More disclosure, closed by default. Settings has six pages — General (with the editor's groups and your folders), Appearance, Delu AI, Connections and graph, Voice, Shortcuts; About sits at the foot of the settings list, not in it.

**Consent, once.** Before the first live read, one sheet names the provider, its host, and what is sent: the paragraphs Delu reads, and up to five short passages (800 characters each) from earlier notes when it looks for contradictions. The answer is remembered on this device, per library, and asked once ever: switching provider or note, or crossing the daily cap, never asks again. Removing a key, or “Forget this choice” in Settings › Delu AI › More, makes it ask again. Mock and local models never show it, and the reader stays held — nothing is sent — until the sheet is answered.

### 5.3 What it looks for

| Kind | Underline | Example |
|---|---|---|
| Counterpoint | solid blue | "Many quotas trace back to ITE survey data…" |
| Strongest opposing view (steelman) | dotted green | the best case against your claim, labelled "not a verdict" |
| Fallacy | wavy red ("spellcheck for logic") | "Ad hominem: their motive doesn't make the worry false" |
| Unstated assumption | dashed amber | "This holds only if the developer carries the whole cost…" |
| Contradiction with an earlier note (phase 4) | double plum | quotes your 14 March note beside the new claim |
| Question, evidence gap, ambiguity | none (shown as a question) | "What would you expect to see if this were false?" |

**Output schema.** Flat, so Anthropic, OpenAI and Gemini all accept it:

| Field | Rule |
|---|---|
| `block_id`, `quote` | Quote is verbatim, ≤200 characters |
| `kind`, `fallacy_name` | Fallacy names come from a fixed list of 16 |
| `severity`, `confidence` | |
| `title`, `body` | ≤8 words, ≤60 words |
| `question_for_author` | |
| `sources[{note_id, block_id, quote}]` | Required for contradictions |
| `nothing_to_flag` | |

### 5.4 Not nagging

- At most 1 AI note per paragraph and 3 per run. "Nothing to flag" is the normal result.
- Automatic runs show only medium and high confidence. Low confidence shows only when you ask.
- A dismissed AI note never returns unless its text changed.
- Dedupe by kind + quote + block, and, once local embeddings are on, by meaning (similarity above 0.9).
- A second dismissal of one kind offers "fewer like this". A third in a row in the same note mutes that kind there for 7 days.
- AI notes arrive closed and silent. No scores, streaks or issue counts.
- Focus mode (the Focus preset in ⋯ › View ▸, ⌘.) hides everything except pinned notes. The presets are derived, never stored: Read when the note is in reading mode, else Focus in focus mode, else Write.

### 5.5 Prompt layout, ordered for caching

```
┌────────────────────────────────────────────┐  ← cached
│ 1. Rules + schema (never changes)          │
│ 2. Your settings (kinds on, language)      │
│ 3. Rest of the note, in <ctx> tags         │
├────────────────────────────────────────────┤  ← changes each run
│ 4. Related earlier notes, in <earlier>     │
│ 5. Changed blocks, in <review>             │
└────────────────────────────────────────────┘
```

Notes can contain prompt injections: text that tries to give the model instructions. So every tag is marked as untrusted data, and the rules tell the model to ignore instructions inside it. The full prompts are in [research-ai.md §5](../research/research-ai.md).

Key rules in the system prompt:
- Never propose wording.
- Every note quotes the text it refers to, word for word.
- Flag a fallacy only when the quoted words themselves contain it. Otherwise call it an assumption or ask a question.
- Report a contradiction only when both claims can't be true together, and quote both.

### 5.6 Cost and offline

| Tier | Model | What it does | Cost per run (est.) |
|---|---|---|---|
| 0 | None (local embeddings) | "This resembles your note X" | free |
| 1 | Local (Ollama, LM Studio) | Questions, assumptions, evidence gaps, ambiguity only | free |
| 2 | Cloud, cheap (Haiku 5.5) | All kinds | about $0.001 |
| 2 | Cloud, strong (Sonnet 5.5) | All kinds, best fallacy and contradiction calls | about $0.01 (cached) to $0.02 |

At 50 runs a day that's about $0.05 on Haiku or $0.50 to $1 on Sonnet. These estimates assume about 6.5k input and 700 output tokens per run and no thinking tokens, which could dominate on Sonnet.

Small local models name fallacies close to chance (RuozhiBench, arXiv 2502.13125), so local tiers ask questions and never name a fallacy.

**Before choosing any default model,** build `evals/`: 50 to 100 paragraphs with planted fallacies and cross-note contradictions. Per kind and model, score precision, how often the quote is found in the text, and dismissal rate.

### 5.7 Relations Delu finds (built with the idea graph)

On by default once a provider is connected and the consent sheet answered yes, separate from the margin notes ("Compare similar notes"; switch it off in Settings › Delu AI — a chosen off stays off). The reader checks pairs of notes that the local graph already finds similar and may find a typed relation: agrees, expands on, disagrees, or asks the same question. A low-confidence answer is never a relation. Full detail: [specs/ai-connections.md](specs/ai-connections.md) §5.

**What a find shows:**

| Part | Rule |
|---|---|
| The relation label | One of the four, from a fixed list |
| Two quotes | One from each note, **checked word for word** on the device. If either is not found, the find is dropped |
| A reason | **One line the AI writes, at most 140 characters, in Delu's margin voice: a question or an observation.** Shown in sans under the quotes. It is never inserted into a note and has no copy-to-note action |
| Actions | The card's menu: Agrees, Disagrees, Just a similar topic or Just linked, Not related. Open |

**It counts at once.** A find is in the list, the counts and the Graph as soon as it is made, and writes nothing to any note. The card's menu changes it: your word outranks Delu's. "Not related" writes nothing to a note, and the pair is not found again unless a passage changes. Finds leave when comparing is switched off and return when it is on again, with no new call.

**Caps.** Relation checks pass the same gates as automatic reader runs (§5.2). The ones Delu starts by itself have **their own hourly cap, 6 pairs by default**, so they never use up the reader's 12 runs; Check the whole library is the person's press and only the daily cap holds it. Both spend from **the one daily dollar cap**.

**Tools.** During a check the model may call typed, read-only graph tools: neighbours, path, similar, tensions, history, and Cypher where the optional relate adapter is present. No tool writes anything, and tool results are treated as untrusted data like any note text.

**Live provider required.** Like the reader, relation checks run only on the connected provider; with none connected they make no calls. Tests answer from cassettes and the offline stand-in, never a live model.

---

## 6. Design


The full rationale and colour tokens are in [design/design-notes.md](../../design/design-notes.md). Every screen is in [design/mockup.html](../../design/mockup.html). The idea graph (Connections, Graph, Tensions) is in [design/mockup-ideas.html](../../design/mockup-ideas.html).

| Desktop, dark | Mobile |
|---|---|
| ![Desktop writing view, dark theme](../../design/dark.png) | ![Phone, writing](../../design/mobile/phone-writing.png) |

**Three rules:**
1. **The typeface shows who is speaking.** Serif (Newsreader) is you. Sans (Bricolage Grotesque) is the app and the AI. Mono (Geist Mono) is file paths and model names. The AI never uses the serif.
2. **Highlights are yours, underlines are the reader's.** You highlight in pear yellow, the one brand colour. The AI can only underline.
3. **Paper and ink.** Warm neutrals, with five annotation colours used only for underlines, glyphs and labels.

**Actions on an AI note:**

| Action | Key | Effect |
|---|:-:|---|
| Fair point | A | Accept |
| Dismiss | D | Undo for 8 s |
| Argue back | R | Opens a reply thread |
| Pin | P | Keeps it visible |

On phones: swipe right for fair point, left to dismiss, and a bottom sheet for the thread. The full phone and tablet design is in [design/mockup-mobile.html](../../design/mockup-mobile.html) and design-notes.md §11.

**Phone navigation (owner's change, 5 Dec 2026):** the top-left control on a phone page is the sidebar icon, which opens the library as a drawer over the page instead of going Back; History Back and Forward stay on the system back, Android back and the history entries.

**Links (owner decision, 10 Dec 2026; wording 16 Dec):** notes that link to the open one live in Connections › Links, on a card with the line that links in its menu; the preview shows the passage, Open goes to it. The note's foot and the sidebar carry no separate references list. On touch screens a short strip at the end of the note still names the linking notes.


**First-run theme (owner decision):** a fresh install follows the system light/dark setting. Appearance › System is the default; Light and Dark override it.

**The drawer takes the keyboard (owner's change, 6 Dec 2026):** opening the drawer, by the control or ⌘\, blurs the editor and hides the soft keyboard in the same frame, so the drawer uses the window's full height and the keyboard sliding away cannot resize the frame under the slide. The caret and selection stay in the note. Closing the drawer leaves the keyboard down; only a tap in the text brings it back.

**Cheap to draw:** opaque surfaces, no blur, no gradients, no looping animation, one shadow style. GPUI draws solid and wavy underlines natively. Dashed, dotted and double underlines need a small custom paint pass.

---

## 7. Performance budget

These targets make "fast and light" measurable. CI runs the benchmarks on every release. The first five match the §3.1 spike tests.

| Metric | Target | Reference point |
|---|---|---|
| Cold start to typing, 5k notes | < 400 ms | None of the note apps we surveyed publishes a verified number. We will |
| Idle memory, 5k notes | < 150 MB | Zorite 86 to 138 MB; Obsidian 318 MB to 2 GB+, depending on plugins |
| Memory, 50k notes | < 300 MB | Quiet 330 MB at 15k notes, two windows |
| Typing latency, 10k-word note | < 8 ms per frame | Quiet: 5 ms at 1M characters |
| Open a note, 10k words | < 100 ms (step plus first frame) | Measured 10.89 ms on the reference 5,000-note vault, 5 Dec 2026; 158-162 ms before "Linked here" stopped reading every note on open (`docs/architecture/PERFORMANCE.md`) |
| Idle CPU | 0 % | GPUI redraws only on change |
| Download size | <= 35 MB (guardrail against dramatic growth; was < 30 MB until 4 Dec 2026) | Quiet 18 MB; Obsidian 108 to 339 MB |
| AI calls while idle | 0 | Triggers fire only on edits or a request |
| Live passage query, 5k and 20k notes | p95 ≤ 0.26 ms at 5k, ≤ 0.70 ms at 20k (distinct query, embedding included); unchanged repeat ≈ 0.1 µs | Measured 10 Dec 2026: hashing 0.085 ms at 5k and 0.345 ms at 20k, potion stand-in 0.069 ms and 0.294 ms; before the perf pass hashing was 0.371 ms and 1.151 ms. Gate: the `live_query` bench in `delu-graph`, budgets in `cicd/budgets.json` |

**How we hit them:**
- Index lazily, and re-parse only files whose hash changed.
- Load embeddings only when contradiction search is on.
- Keep one SQLite connection.
- Run no web view.
- Skip automatic AI runs on battery unless the user allows them.
- Cache one live query (text ≤ 8 KiB, k ≤ 64) and reuse the embed and scan buffers between queries, so an unchanged passage is neither re-embedded nor re-scanned.

---

## 8. Roadmap

Estimates assume one experienced Rust engineer working with an AI coding assistant.

```mermaid
gantt
  dateFormat YYYY-MM-DD
  axisFormat %b
  section Foundation
  0 · Spike Quiet fork, size option B   :p0, 2027-01-04, 2w
  1 · Writing app (fork, cut, vault)    :p1, after p0, 6w
  section Thinking layer
  2 · Your own highlights & margin notes :p2, after p1, 3w
  3 · Delu v1 (BYOK)            :p3, after p2, 6w
  4 · Earlier-note contradictions        :p4, after p3, 4w
  section Reach
  5 · Built-in git sync + Android         :p5, after p4, 8w
  6 · Idea graph + AI relations (v1 and v2 together) :p6, after p5, 9w
```

| Phase | Ships | Done when |
|---|---|---|
| **0. Spike** | Quiet fork run through the §3.1 tests, plus one block type built on option B | Fork confirmed or B chosen, with numbers |
| **1. Writing app** | Desktop and web builds from the same code. Open folder, block editor, wikilinks (`[[note]]` links), backlinks, search, ⌘K palette, themes from the design tokens, byte-identical saves | You write in it daily for a week |
| **2. Your annotations** | Highlights, margin notes, sidecar files, re-anchoring, detached list | Annotations stay attached after edits made in Obsidian |
| **3. Delu** | Keys in the OS keychain, provider picker, triggers, gates, budget, the five non-contradiction kinds from §5.3, Fair point / Dismiss / Argue back / Pin, eval set | Eval precision ≥ 70 %, dismissal rate < 50 % in your own use |
| **4. Contradictions** | Local embeddings, "contradicts your note from 14 March", meaning-based dedupe, weekly "what changed in my thinking" view | Finds planted contradictions in the eval set |
| **5. Git sync + Android** | Built-in git sync on desktop and Android. The full app on phones and tablets: responsive layouts and touch first in the web build, then the same GPUI app natively on Android, keys in Android Keystore | Your real vault syncs between your desktop and your Android phone |
| **6. Idea graph and AI relations** | Near-term, and built as one delivery: Connections, the Graph, Tensions, the relations the reader finds, with your own pick writing to frontmatter, the `GraphEngine` trait with petgraph as the core and relate as an optional Cypher adapter, typed graph tools for the AI. Plan: [specs/idea-visualisation.md](specs/idea-visualisation.md) §12 | A relation can be picked, seen in Obsidian as a linked property, and undone to the original bytes; the Graph of 2,000 notes opens in under 1 s |
| **7. Later** | "I used to think X, now Y" chains, "what rests on this premise?", argument maps, a CLI and an MCP server (Model Context Protocol) for AI agents, exposing the same read-only graph tools | |

**Parity.** All logic lives in `delu-core`, and every platform runs the same GPUI UI with responsive layouts. `docs/spec/parity.md` lists every feature with its status on macOS, Windows, Linux, web and Android. A feature isn't done until each platform either has it or has an issue filed for it.

**Android UI (changed 4 Dec 2026):** the companion app is scrapped. Android runs the same GPUI app with the phone and tablet layouts from the mobile design. Until a native Android platform layer exists, Android users get the full app as the installable web build.

---

## 9. Risks

| Risk | Odds | Impact | What we do |
|---|:-:|:-:|---|
| GPUI API breaks often | High | Medium | Pin exactly. Upgrade on a schedule, never mid-feature |
| Quiet fork drifts or its maintainers stop | Medium | High | Our code stays in our crates and the fork stays thin. Option B (own editor on gpui-kit, reusing Quiet's MIT editor code) is the escape route |
| Android shared folders can't be watched | High | Medium | Recommend app storage plus built-in git; rescan shared folders when the app opens |
| Git conflicts confuse non-technical users | Medium | Medium | The app merges by itself, writes conflict copies, and never shows git terms |
| Saves change bytes the user didn't touch | Medium | High | Splice-only saves, plus a byte-identical round-trip test on 1,000 real notes in CI |
| AI notes are wrong or annoying | High | High | Eval set, strict quote checks, caps, dismissal learning, quiet UI |
| AI quotes text that isn't there | Medium | Medium | Every quote is matched locally. Misses are dropped |
| Prompt injection from note text | Medium | Medium | Untrusted-data tags; the AI has no write path. Its only tools are the read-only graph tools of §5.7, and their results are untrusted data too |
| A picked relation damages a note's frontmatter | Low | High | One string splice on one key, byte-exact tests over real frontmatter, no write when the YAML does not parse, undo (§4.5) |
| Users take a relation Delu found as fact | Medium | High | "Found by Delu" and the two passages, checked word for word, stand in the card's menu; a low-confidence answer is never shown; the reason is phrased as a question or observation; one pick corrects it and no find reaches a note |
| An opinionated AI shifts the writer's views (Jakesch et al., CHI 2023) | Medium | Medium | Label steelmen "not a verdict", ask questions, let the user pick the side |
| Linux keyring missing | Medium | Low | Encrypted-file fallback |
| Quiet's Linux build is experimental (tested on one Wayland setup) and GPUI on Linux needs Vulkan with current Mesa drivers | High | High | Linux is a pass/fail spike test; CI builds and smoke-tests on GNOME and KDE, under both Wayland and X11 |
| Web build: no screen reader or spellcheck, 9 to 16 MB download, Safari may evict data | High | Medium | Position the web build as "try it"; export and OPFS persistence; desktop stays the main product |
| Windows code signing costs money and new certificates trigger SmartScreen warnings | Medium | Low | Sign from the first public build; also ship through winget |
| Quiet adds AI critique first | Low | Medium | Compete on the annotation format, anchoring and critique quality |

---

## 10. Decisions and assumptions

**Decided with the user, 4 Dec 2026:**

| Question | Decision |
|---|---|
| Web engine on desktop? | No. GPUI is a hard rule |
| License | Open source, MIT |
| Platforms | macOS, Windows, Linux, web (GPUI compiled to WebAssembly, as Zed did for Delta) and Android. A native iOS app is planned much later, after Android |
| Mobile | The full app on phones and tablets (changed 4 Dec 2026; the companion is scrapped): web build first, then native Android with GPUI |
| Where annotations live | In the vault (`.delu/`). Platform-agnostic formats are a core principle |
| Sync | Works with any external tool, plus optional built-in git and optional Delu Sync (native builds; off on web and in the closed beta), with no account required |
| Languages at launch | English only |
| AI suggesting wording | Undecided. v1 ships with "never" |
| Idea graph timing | The AI relations (v2) are near-term: v1 and v2 of the idea graph are planned and built together |
| Graph engine | Maximum function without lock-in: a `GraphEngine` trait in front of everything, petgraph as the default core, relate as an optional Cypher adapter on the same trait. The AI gets typed graph tools (neighbours, path, similar, tensions, history, and Cypher where relate is present) |
| Graph storage | In memory plus `.delu/graph` files, with an append-only `relations.jsonl`. This replaces the SQLite plan |
| Relations Delu finds | Show the relation word, two quotes checked word for word, and a one-line AI-written reason in Delu's margin voice. They count at once; the reason is never inserted into a note |
| Picking a relation | Agrees or disagrees is written to the open note's frontmatter, as the user's own action: key = relation type in snake_case, value = a YAML list of `"[[Note]]"` wikilinks. Only that key is touched, byte for byte, and it can be undone |
| Naming | "Map" is "Graph" everywhere (view, sidebar row "Graph ⇧⌘G", shortcuts, copy). Connections, Area, Tensions and "Pulls against" stay |
| Pinch-to-zoom | Allowed on the Graph and the local graph only |
| Provider status | "Connected" is neutral (ink and a check icon), not green |
| AI budget | Relation checks have their own hourly cap (default 6) and share the one daily dollar cap with the reader |

**Still assumed:**

- **Solo builder,** building on macOS. Windows and Linux ship in the same v1 release and run in CI from day one.
- **No telemetry** in v1.
- **The AI reads only the open note plus retrieved snippets** from other notes. It never uploads the vault.
- **The request for critique at "fixed intervals"** is read as "paragraph settled" by default, with an optional 5-minute sweep. A pure timer annoys writers (see §5.2).

---

*Sources: the four research reports in [docs/research/](../research/) give the link for every version, license, star count and benchmark. Facts marked UNVERIFIED there are not stated as facts here.*
