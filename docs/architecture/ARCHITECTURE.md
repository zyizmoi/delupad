# Architecture

Delupad is a single-process GPUI application over a set of UI-free Rust crates. A page is a tree of blocks in memory (`delu-doc`'s `model.rs`) and a Markdown file on disk; the editor draws the tree as one virtualised page. Dependencies flow from the apps to the crates, and the core crates know nothing about the UI.

## Crates

The workspace is `crates/*`, `apps/*`, `xtask` and `vendor/xim-ctext`. A bare `cargo build`, `test` or `clippy` skips the GPUI app (`default-members`); name it with `-p delu-pad`. `vendor/gpui` is excluded from the workspace and built through the app.

The crates listed in `workspace.metadata.delu.core` in the root `Cargo.toml` must also build for `wasm32-unknown-unknown` (`cargo xtask core-wasm build`). They take time and ids as inputs and use no threads, filesystem or randomness of their own. `delu-doc` is the one exception: it reaches the clock, ids, the environment and files through its own shims (`vfs.rs`, `time.rs`), which the wasm build swaps.

| Crate | Job |
|---|---|
| `delu-md` | Markdown blocks with byte ranges, splice-only edits, wikilinks, tags, front matter |
| `delu-doc` | The document engine: block model, DocxXML, the editing core with undo, the library on disk, history, import and Markdown export |
| `delu-core` | UI-free app model over the ports: vault index, links, annotations, search |
| `delu-ports`, `delu-native` | Small traits for the vault, clock, ids, secrets and HTTP; the native adapters (folder vault, file watching, keychain) |
| `delu-annot` | Annotations: W3C-style anchors, the JSONL sidecar log, re-anchoring, the data format epoch |
| `delu-ai` | The `LlmClient` trait, the reader engine, prompts, schemas, cost and the offline stand-in (behind a test-only feature) |
| `delu-llm` | The provider layer: `LlmClient` over rig-core on desktop, Android and the web |
| `delu-reader` | The reader session that glues engine, model, workspace and feedback into the margin-note loop |
| `delu-graph` | The idea graph: typed relations, similarity, areas, layout and read-only AI tools |
| `delu-embed` | Local text embeddings: a static embedder, an int8 flat index, a lazy loader |
| `delu-sync`, `delu-crypt`, `delu-sync-server`, `delu-git` | Merge rules, Delu Sync cryptography and server core, built-in git sync (native only) |
| `delu-cloudflare` | Set up with Cloudflare: the sign-in and the upload of the finished sync server into the person's own account (desktop only) |
| `delu-share`, `delu-share-reader` | Read-only share links: the link and the locked page; the lock code of the reader page, for browsers |
| `delu-voice` | Voice capture core; built but off in every build |
| `delu-evals`, `delu-dev-proxy` | The eval harness; a localhost proxy for web dev builds that adds the dev key |

`apps/delu-pad` is the GPUI app for desktop, web and Android. `apps/delu-cli` is the `delu` command line: each command is one operation of `Session` with JSON in and out. `delu run` runs a script against the same operations in an embedded QuickJS with no files or network, and `delu mcp` serves them as two MCP tools. The MCP server is confined to the library (`confine.rs` allowlists commands and paths) and read-only as started: only a person starting it with `--allow-changes` permits writes, and even then each call previews first. Changes stay in memory until the command ends, then are written in one commit through `Store`; a file changed on disk in the meantime stops the commit.

## The app (`apps/delu-pad/src`)

| Area | Where |
|---|---|
| Window and workspace | `main.rs`; `app.rs` (`Workspace`, the window's root view); `shell/` and `delu_shell.rs` (sidebar, top bar and status bar as views of their own, so a caret blink does not re-render the root) |
| Library and sidebar | `shared_store.rs`, `entries.rs`, `sidebar*.rs`, `tree*.rs`, `folder_page.rs`, `trash.rs`, `tree_writes.rs` |
| Editor | `editor/` (`view.rs` handles events, `render.rs` and `page.rs` draw, the editing itself is `delu_doc::editor::Core`) |
| Delu | `delu_reader/` (margin notes), `delu_graph/` (Connections and the Graph), `delu_ai_page.rs` and `delu_settings.rs` (Settings › Delu AI), `delu_consent.rs`, `delu_egress.rs` |
| Sync and search | `delu_sync/` (git sync, the folder watcher, earlier-note search) |
| Phones and tablets | `delu_mobile/` (size classes, touch, platform pieces); `android.rs` and `android/` |
| Web | `web.rs`, `web/` (storage in the browser's file system, navigation) |
| Design system | `design/` (tokens and components, shown in the gallery panel), `delu_theme.rs`, `themes.rs` (document themes) |

`delu_egress.rs` is the one egress for every remote send. It owns the raw LLM and HTTP clients and checks its gate before either can touch a socket; the hosts and switches are those in [network.md](network.md). The document themes are CSS files described in [THEMES.md](THEMES.md); the file layout is in [FORMAT.md](FORMAT.md).

## Editing flow

1. On an edit event the view calls `core.checkpoint(kind)`: an undo snapshot is taken, `generation` rises and `dirty` is set. Typing in one block coalesces when keystrokes are less than 700 ms apart.
2. A `Core` method changes `core.doc` or `core.sel`. `Core` owns every structural edit; a few view modules set single block properties directly (image size, countdown settings, code block name, icon, title), always between `checkpoint` and `changed`. A new structural operation belongs in `Core` with a matching random step in the fuzzer.
3. `Editor::changed()` reveals the caret (unfolding what hides it) and scrolls to it; `changed_preserving_viewport()` is for actions on independent targets such as a checkbox or a column resize. Both emit `EditorEvent::Changed` and refresh find results, the slash menu and the mention panel.
4. `Workspace` calls `schedule_save`, and 500 ms after the last edit (`SAVE_DELAY`) `flush()` writes to disk. A failed save leaves the page unsaved, shows the error and offers retry, reload or a recovery copy (see [FORMAT.md](FORMAT.md)).

`crates/delu-doc/src/editor/fuzz_tests.rs` applies random edits and checks after each: both selection endpoints are visible caret stops in one scope; block ids are unique; style runs stay in bounds and do not overlap; table columns sum to one and merged cells do not overlap; only blocks that nest, and containers, have children; code blocks have no styles or inline objects; saving and reloading preserves the document; undoing and redoing every step returns to the same state. A second fuzzer does the same for Vim mode.

### Undo

Each `Snapshot` holds a complete `Document`. A `VecDeque` keeps up to 500 steps within a 32 MiB budget, and never fewer than 20 steps however long the page. `begin_group` … `end_group` makes everything between one step; Vim mode uses it so one command undoes as a unit. Every change, folding included, raises `generation` so caches, the outline and word counts can detect stale results.

File operations (create, duplicate, rename, move, delete, restore) have their own undo history, recorded under the store's write lock so changes from other instances stay outside the current operation. Undo checks file state and hierarchy and reads current content from disk.

### Tree writes

A rename or move rewrites every link that crosses the folder's edge, which can take over a second for a few hundred pages. So a drop in the sidebar, Move to, Rename and the file name that follows a title typed in the editor are shown at once and written afterwards (`tree_writes.rs`): the rows change, the write is queued, and a copy of the library (`Store::tree_writer`) makes the queued writes one at a time off the window's thread. A write names its page by id, so one queued behind a rename finds the page where it then is. Until a write lands, opening, deleting or importing into a page it moves waits for it; a save that cannot wait (⌘S, leaving the page, quitting) first makes every queued write. When a write fails, the rows go back and a toast says why. A top-level folder's rename is one rename and stays on the window's thread.

### When a title renames its file

Once, when the person is done with the title: the caret or the keys leave it (Enter, a tap in the text, another note or view), the app goes to the background, the window closes or the app quits. Never while they type it, and only when it then differs from what it was when they started. An empty title renames nothing, and the title shows the file's name again. Until then every save writes the text and leaves the name, and the typed title is kept beside the library (`.delu/local/<device>/titles/<note id>`), so an app ended mid-word loses no letters: the next open puts them back in the title. A rename made outside the app while the note is open is taken into the title. The rule is `Store::save_editor_titled`; `title_rename.rs` says when the person is done.

## Rendering and virtualisation

- One `NotePageElement` (`editor/page.rs`) draws the page: the title area, the visible top-level blocks and the references section, as child elements it measures and positions itself, as Zed's `EditorElement` does. A row's height is measured when it is first drawn at the current width and kept until a splice, a remeasure or a width change forgets it; only the rows around the viewport (plus overdraw) are laid out.
- Children of text, heading and list blocks get separate rows; containers draw their children inside the container row.
- `sync_items` keys each row by `hash_block`, compares with the previous frame and splices the page state on the interval between the unchanged prefix and suffix, so only changed rows are measured again. `hash_block` hashes text length and not the text, which was measured to cost milliseconds per keystroke on a very long page, so a same-length change can leave an offscreen row's cached height briefly stale.
- The scrollbar estimates unmeasured rows from the average row height.

## Memory and caches

- A shared cache keeps decoded pictures that any window shows; offscreen entries expire after about 30 seconds, and the cache evicts the least recently used first above its byte budget. Up to two decodes run at once and stale queued requests are skipped.
- Pictures with explicit dimensions start loading when painted in the visible region; folder pages cache a bounded number of document previews.
- The parse cache, window lists and file history share full-text search strings through `Arc<str>`.
- Nothing recurs while the app is idle except what [CONSTITUTION.md](../../CONSTITUTION.md) lists: the caret blink while the editor is focused, and OS file events for the library.

## Interface text

User-facing strings go through `settings::tr(zh, en)`; English is the default and the fallback. `cargo xtask guard english` checks that new strings follow the rule. User titles, body text and attachment names are content and never translated.
