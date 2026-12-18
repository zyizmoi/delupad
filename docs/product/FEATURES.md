# Delupad features

One shared name for every feature, so briefs and code use the same words.
Plain English. "They" means the person using the app.
Status: **shipped** (in the app today), **partial** (works, with limits), **flag** (only in special builds).
Every UI feature has its own cropped screenshot (pear box shows the feature); interactions have a short clip. Shots come from the web build on the demo library. Android shots are pending (see the last section).

## Glossary

| Name | ID | One line |
|---|---|---|
| Window | `shell.window` | The whole app window: sidebar, page, margin, bars |
| Sidebar | `shell.sidebar` | The left column with library name, search, lists and folders |
| Top bar | `shell.topbar` | Back/forward, path, reader status, Check me |
| Status bar | `shell.statusbar` | Path, saved state, word count, format |
| Focus mode | `shell.focus` | Hides chrome so only writing (and pinned notes) show |
| Getting started | `shell.getting-started` | The first-run pop-up flow: six screens, appearance picks, folder step |
| Back and forward | `nav.history` | Move between places visited; on phone, system Back |
| Library | `library.root` | The folder of notes the app has open |
| Folders | `library.folders` | Notes grouped in folders, collapsible |
| Linked here | `library.linked-here` | Notes that link to the open note |
| Note page | `library.note-page` | A folder shown as its own page |
| Note details | `note.sheet` | One sheet: a note's Details, Properties and History |
| Block editor | `editor.blocks` | Writing made of blocks: headings, lists, to-dos, quotes |
| Slash menu | `editor.slash` | Type `/` at a line start to insert a block |
| Marks | `editor.marks` | Bold, italic, code, strike and link styling inside text |
| Wikilinks | `editor.wikilinks` | `[[note]]` links between notes |
| Tables | `editor.tables` | Grid blocks that save as Markdown tables |
| Images | `editor.images` | Pictures in a note, with captions |
| Code blocks | `editor.code` | Fenced code with a language and copy |
| Math | `editor.math` | LaTeX equations, inline and displayed |
| Mermaid diagrams | `editor.mermaid` | Diagrams drawn from text |
| Callouts and toggles | `editor.callouts` | Note boxes that fold shut |
| Heading outline | `editor.outline` | The list of headings at the top left of a page |
| Selection bar | `toolbar.selection` | Bar over selected text: Highlight, Note, Copy… |
| Keyboard toolbar | `toolbar.keyboard` | Keys above the phone keyboard: undo, styles, Check me |
| Text drag | `drag.text` | Drag selected words to a new place; text reflows around them |
| Block drag | `drag.block` | Lift a whole block and drop it elsewhere |
| Delu | `ai.reader` | The AI reader ("Delu") that reads and leaves margin notes |
| Check me | `ai.check-me` | Ask Delu to read this note now |
| Reader schedule | `ai.schedule` | When Delu reads on its own: after a paragraph, on a timer, or only on ask |
| Consent | `ai.consent` | The first-read prompt: what is sent, asked once ever |
| Bring your own key | `ai.byok` | Your own model provider key, kept in the OS keychain |
| Reader budget | `ai.budget` | Caps on runs and spend so Delu cannot run away |
| Margin note | `margin.card` | One reader note in the margin, closed or open |
| Fair point | `margin.fair-point` | Accept a reader note (it joins your open points) |
| Argue back | `margin.argue-back` | Reply and start a thread with Delu |
| Your highlight | `margin.own-highlight` | Your pear-yellow highlight and your own margin note |
| Detached notes | `margin.detached` | Notes whose text was deleted; kept in a list, never lost |
| Connections | `graph.connections` | This note's neighbours, in a side panel |
| Graph | `graph.canvas` | The whole library as dots and lines, grouped in areas |
| Tensions | `graph.tensions` | Passages that pull against each other |
| Proposed relations | `graph.proposed` | Relations Delu suggests; Confirm writes one frontmatter key |
| Loose notes | `graph.loose` | Notes not tied to anything yet |
| Palette | `palette.open` | ⌘K box: jump to notes, run commands, filter by tag |
| Search | `palette.search` | Find notes and folders by words |
| Speak a note | `voice.capture` | Planned, not in this build: dictate; the words are filed as a new note |
| Settings | `settings.open` | Every preference page (see Settings below) |
| Vault and files | `sync.vault` | Where notes live; the app watches for outside edits |
| Built-in git sync | `sync.git` | Optional commit/push to your git remote (native only) |
| Delu Sync | `sync.cloud` | Encrypted sync to a server you pick, or Delupad's hosted server (native builds, not the beta or web) |
| Trash | `lists.trash` | Deleted notes, kept for a while, then gone |
| Pinned | `lists.pinned` | Notes you pinned to the top of the sidebar |
| Today | `lists.today` | Notes edited today |
| Inbox | `lists.inbox` | Notes waiting to be filed |
| Motion | `motion.level` | Off / Gentle / Playful animation setting |
| Themes | `theme.page` | Light/dark and the page style (serif/sans/mono, sizes) |
| Phone dock | `phone.dock` | Bottom bar on a phone: search, notes count, Check me |
| Library drawer | `phone.drawer` | The sidebar slides over the page on a phone |
| Note sheet | `phone.sheet` | A reader note opens as a sheet above the keyboard |
| Android IME and insets | `android.ime` | Keyboard, safe zones and system Back on Android |
| Perf HUD | `dev.perf-hud` | Frame times and memory overlay (dev builds only) |
| Developer mode | `dev.mode` | Extra debug tools and the Developer settings page |

## App shell and navigation

- **Window** (`shell.window`) — The main screen: sidebar left, page centre, margin right, top and status bars. Where: all platforms. Status: shipped. Media: [features/shell-window.webp](features/shell-window.webp). Code: `apps/delu-pad/src/shell/`, `delu_shell.rs`.
- **Sidebar** (`shell.sidebar`) — Library name on top, then search, Today/Inbox/Pinned/Graph, the folder tree, and the file count at the foot. Press ⌘\ to hide it. Where: desktop and web; a drawer on phone. Status: shipped. Media: [features/shell-sidebar.webp](features/shell-sidebar.webp), [features/clip-sidebar.webm](features/clip-sidebar.webm) (⌘\). Code: `sidebar.rs`, `sidebar_model.rs`.
- **Top bar** (`shell.topbar`) — Back and forward arrows, folder › note path, reader status ("Delu · read to ¶10"), a **Links** button (graph glyph and the word "Links", no counts), and the pear **Check me** button. The read schedule is not here: Settings › Delu AI is its one home, and the palette commands ("Read after each paragraph", "Read every 5 minutes", "Read only when I ask") set it from ⌘K; a non-default choice rides the reader status. Where: all. Status: shipped. Media: [features/shell-topbar.webp](features/shell-topbar.webp). Code: `shell/top_bar.rs`, `delu_shell.rs`.
- **Status bar** (`shell.statusbar`) — Bottom strip in mono: file path, "saved", word count, format. Where: desktop, tablet. Status: shipped. Media: [features/shell-statusbar.webp](features/shell-statusbar.webp). Code: `shell/status_bar.rs`.
- **Focus mode** (`shell.focus`; also called: writing mode) — The Focus preset in the ⋯ menu's View ▸ submenu (beside Write and Read, derived from the note's reading flag and focus mode, never stored): ⌘. hides the sidebar, bars and underlines; only your writing and pinned notes stay. Press ⌘. again, or pick Write, to leave. Where: all. Status: shipped. Media: [features/shell-focus.webp](features/shell-focus.webp), [features/clip-focus.webm](features/clip-focus.webm). Code: `focus.rs`, `docmenu.rs` (`view_preset`, `set_view_preset`).
- **Getting started** (`shell.getting-started`) — The first-run pop-up over the open note: what Delupad does, how typing works (`#` and `/`), how its questions work, how notes and ideas draw as a Graph, how to connect a model (ChatGPT, OpenAI or OpenCode) with nothing sent yet, and how it looks (Look, four page themes, Text size, Dim other paragraphs, each written through Settings at once). Screen 1 also shows where notes live and offers "Use a folder I already have", opening a picked Markdown folder in place, and a new desktop install defaults to `Documents/Delupad/notes`. Skip moves forward any time (and finishes on the last screen); the close button or Esc leaves any time. Reopen from the palette's "Getting started" or Settings › General, skipping the AI screen when a provider is already connected. The seen flag is per device in preferences. Where: all. Status: shipped. Media: pending QA shots. Code: `getting_started.rs`, spec [docs/spec/specs/getting-started.md](../spec/specs/getting-started.md).
- **Back and forward** (`nav.history`) — ⌘[ and ⌘] move through places you visited; the palette names the place each goes to. On a phone, system Back does the same. Where: all. Status: shipped. Media: [features/nav-history.webp](features/nav-history.webp), [features/clip-nav.webm](features/clip-nav.webm). Code: `nav_history.rs`, `nav_ui.rs`.
- **Text size** (`shell.zoom`; also called: zoom) — ⌘+ / ⌘− change text size a step; ⌘0 resets. The palette has Zoom in/out/Actual size. Where: all. Status: shipped. Media: [features/shell-zoom.webp](features/shell-zoom.webp). Code: `zoom.rs`.
- **New note** (`shell.new-note`) — ⌘N or the New note button creates a note and opens it. Where: all. Status: shipped. Media: [features/clip-newnote.webm](features/clip-newnote.webm). Code: `app.rs`, palette command `NewNote`.

## Library and drawer

- **Library** (`library.root`; also called: vault folder) — The folder of `.md` notes the app has open. Notes stay plain files you own. Where: all (folder on desktop; browser storage on web). Status: shipped. Code: `crates/delu-core` (vault), `apps/delu-pad/src/entries.rs`.
- **Folders** (`library.folders`) — Folders in the sidebar tree, with counts; click to collapse. Drag notes between folders. Where: all. Status: shipped. Media: [features/library-folders.webp](features/library-folders.webp). Code: `tree.rs`, `sidebar_drag.rs`, `folders.rs`.
- **Folder pages** (`library.note-page`) — A folder can open as its own page with its notes listed. Where: desktop. Status: partial. Media: [features/library-folder-page.webp](features/library-folder-page.webp). Code: `folder_page.rs`, `folder_card.rs`.
- **Note details** (`note.sheet`) — The ⋯ menu's Note… opens one sheet with three tabs: Details (words, character count, size, dates and where the file lives), Properties (the note's front matter, read-only) and History (past versions with what changed in each; picking one closes the sheet and opens it in the history drawer). Where: all. Status: shipped. Media: none — captured for ux-simplify slice 5 evidence. Code: `note_sheet.rs`, `docinfo.rs`, `history.rs`.
- **Linked here** (`library.linked-here`; also called: backlinks) — Inside the Connections panel's Links group: the notes that link to this one, with the lines that do; a line previews in place and its Open opens that note at its block. On touch screens a strip at the end of the note lists the same notes by title. Where: all. Status: shipped. Media: [features/library-linked-here.webp](features/library-linked-here.webp). Code: `delu_graph/ui/panel.rs`, `app.rs`, `entries.rs`.
- **Quick note** (`library.quick-note`) — A fast capture box for a thought, filed later. Where: desktop. Status: partial. Media: none — opens with ⌘⇧N on desktop; the web capture could not open it. Code: `quick_note.rs`.
- **Welcome and demo library** (`library.demo`) — On first run (and `?lib=` on web) the app opens a show-off library so people can try it without their own files. Where: all. Status: shipped. Media: [features/library-demo.webp](features/library-demo.webp). Code: `welcome.rs`, `seed.rs`, `platforms/web/demo_library.py`.
- **Print** (`library.print`) — Print the open note. Where: desktop. Status: partial. Media: none — desktop only. Code: `printing.rs`.
- **Import** (`library.import`) — Bring notes in from other tools/files. Where: desktop/web. Status: partial. Media: none — import/export controls live in Settings › General and on desktop. Code: `import_sources.rs`, `transfer.rs`.
- **Local files and folders view** (`library.local-files`) — Browse files on disk next to the library. Where: desktop. Status: partial. Media: none — desktop only. Code: `local_files.rs`, `local_folders.rs`.

## Editor and text

- **Block editor** (`editor.blocks`) — Writing is blocks: text, headings, lists, to-dos, quotes. Type Markdown (`#`, `- `, `- [ ]`, `>`) and the block converts itself. Untouched parts of the file never change. Where: all. Status: shipped. Media: [features/editor-blocks.webp](features/editor-blocks.webp). Code: `apps/delu-pad/src/editor/`, `crates/delu-doc`, `crates/delu-md`.
- **Slash menu** (`editor.slash`) — `/` at a line start opens the block menu with ten rows in Basic and Rich sections: Text, Heading 1, Heading 2, Bulleted list, To-do, Quote, Callout, Code, Toggle, and Image or embed. Nothing else is offered in this menu. Where: all (docked list on phone). Status: shipped. Media: [features/editor-slash.webp](features/editor-slash.webp), [features/clip-slash.webm](features/clip-slash.webm). Code: `editor/menus.rs` (`DELU_SLASH`).
- **Block handles** (`editor.handles`) — `+` and a grip appear beside the block you are in: add below, drag to move, or open the block menu (turn into, duplicate, delete). Same actions by keyboard and palette. Where: all. Status: shipped. Media: [features/clip-blockmove.webm](features/clip-blockmove.webm) (block moves by keyboard; the grip needs a real hover). Code: `editor/drag.rs`, `editor/menus.rs`.
- **Marks** (`editor.marks`) — Bold, italic, underline, strike, inline code and links inside a block. Where: all. Status: shipped. Media: [features/editor-marks.webp](features/editor-marks.webp). Code: `editor/text.rs`, `highlight.rs`.
- **Wikilinks** (`editor.wikilinks`) — `[[note]]` shown as a chip; click to open. `[[` starts link autocomplete; ⌘K is "Add link" for selected text. Where: all. Status: shipped. Media: [features/editor-wikilinks.webp](features/editor-wikilinks.webp). Code: `editor/link.rs`, `editor/links.rs`.
- **Tables** (`editor.tables`) — Grid blocks saved as Markdown tables; resize and edit cells in place. Where: all. Status: shipped. Media: [features/editor-tables.webp](features/editor-tables.webp). Code: `editor/table.rs`, `editor/grid.rs`.
- **Images** (`editor.images`) — Insert pictures; caption them; they live beside the note. Where: all. Status: shipped. Media: [features/editor-images.webp](features/editor-images.webp). Code: `editor/image.rs`, `editor/caption.rs`.
- **Code blocks** (`editor.code`) — Fenced code blocks with a language name. Where: all. Status: shipped. Media: [features/editor-code.webp](features/editor-code.webp). Code: `editor/text.rs` (block kinds), `crates/delu-md`.
- **Math** (`editor.math`) — LaTeX formulas (KaTeX) inline or displayed, with equation numbers. Where: all. Status: shipped. Media: [features/editor-math.webp](features/editor-math.webp). Code: `editor/math.rs`.
- **Mermaid diagrams** (`editor.mermaid`) — A fenced `mermaid` block draws its diagram; bad diagrams show a plain error line. Where: all. Status: shipped. Media: [features/editor-mermaid.webp](features/editor-mermaid.webp). Code: `mermaid.rs`.
- **Callouts and toggles** (`editor.callouts`) — `> [!note]` boxes; a toggle folds shut. Saved as written. Where: all. Status: shipped. Media: [features/editor-callouts.webp](features/editor-callouts.webp). Code: `editor/text.rs`, `crates/delu-md`.
- **To-dos** (`editor.todos`) — `- [ ]` checklists; tap the box to tick. Where: all. Status: shipped. Media: [features/editor-todos.webp](features/editor-todos.webp). Code: `editor/text.rs`.
- **Heading outline** (`editor.outline`; also called: document catalogue) — The headings of the open note listed at the top left; click to jump. It pins or floats depending on width. On a phone, the ⋯ menu's Outline row (beside View ▸, only when the note has headings) opens a transient sheet instead: Back, a jump or a tap outside closes it, and it is never saved. The desktop catalogue pin is a separate preference and stays. Where: desktop/wide, sheet on phone. Status: shipped. Media: [features/editor-outline.webp](features/editor-outline.webp). Code: `editor/catalogue.rs`, `outline_sheet.rs`.
- **Find in note** (`editor.find`) — Search within the open note. Where: all. Status: shipped. Media: [features/editor-find.webp](features/editor-find.webp), [features/clip-find.webm](features/clip-find.webm). Code: `editor/find.rs`.
- **Emoji picker** (`editor.emoji`) — Insert emoji into text. Where: all. Status: shipped. Media: none — picker opens from the callout menu; not captured. Code: `editor/emoji.rs`, `editor/emoji_picker.rs`.
- **Subpages, buttons, reminders, countdowns** (`editor.blocks-extra`) — Page-style blocks (linked sub-notes), link buttons, reminders and countdown timers from the slash menu. Where: desktop/web. Status: partial. Media: [features/editor-blocks-extra.webp](features/editor-blocks-extra.webp). Code: `editor/subpages.rs`, `editor/button.rs`, `editor/reminder.rs`, `editor/countdown.rs`.
- **Autosave and file history** (`editor.autosave`) — Saves happen as you write (only edited blocks change in the file); past versions are kept to restore. Where: all. Status: shipped. Media: [features/editor-autosave.webp](features/editor-autosave.webp). Code: `autosave.rs`, `file_history.rs`, `history.rs`.
- **Spellcheck and CJK input** (`editor.input`) — System spellcheck where the platform gives it; typing Chinese/Japanese/Korean goes through the OS input method. Where: desktop/Android; web has no spellcheck. Status: partial. Media: none — system input method; no web shot. Code: `input.rs`, `editor/bidi.rs`.

## Selection toolbar and keyboard toolbar

- **Selection bar** (`toolbar.selection`) — Over selected text: Highlight first, then Note, Copy, and an Aa toggle; the format group (turn into, align where the format allows, marks, equation, colour, and the grid menu on desktop; Cut, Paste, bold, italic, link on touch) shows only while Aa is open. Where: all. Status: shipped. Media: [features/toolbar-selection.webp](features/toolbar-selection.webp), [features/toolbar-selection-phone.webp](features/toolbar-selection-phone.webp). Code: `editor/overlays.rs`, `delu_mobile/selection.rs`, `delu_mobile/layer.rs`, `delu_mobile/toolbar.rs`.
- **Keyboard toolbar** (`toolbar.keyboard`) — A bar above the phone keyboard: undo/redo, block keys, styles, Check me, hide keyboard. It scrolls sideways. Highlight lives on the selection bar (with a keyboard, ⌘⇧Y). Where: phone/tablet with on-screen keyboard. Status: shipped. Media: none — needs a real phone keyboard; web emulation has none. Code: `delu_mobile/toolbar.rs`.
- **Touch selection** (`toolbar.touch-select`) — Long-press or double-tap selects a word; two handles drag to extend. With a stylus, dragging highlights at once. Where: phone/tablet/Android. Status: shipped. Media: [features/toolbar-touch-select.webp](features/toolbar-touch-select.webp). Code: `delu_mobile/input.rs`, `editor/touch.rs`.
- **Toasts and undo** (`toolbar.toast`) — Short messages with Undo (8 seconds) after actions like Dismiss or Moved. Where: all. Status: shipped. Media: none — the toast pill was not caught on camera. Code: `design/toast.rs`.

## Text drag and reflow

- **Text drag** (`drag.text`) — Drag selected words to a new place; the words lift, a gap opens, and the text reflows around them. Drop to land. Where: all (touch and pointer). Status: shipped. Media: [features/clip-textdrag.webm](features/clip-textdrag.webm). Code: `editor/text_drag.rs`, `editor/text_reflow.rs`, `editor/reflow_anim.rs`.
- **Block drag** (`drag.block`) — Drag a block by its grip: it lifts, the place it will land is marked, and "Moved · Undo" confirms. Dragging right nests it under the block above. Alt+↑/↓ and the toolbar arrows do the same. Where: all. Status: shipped. Media: [features/clip-blockmove.webm](features/clip-blockmove.webm). Code: `editor/drag.rs`.
- **Pin drag** (`drag.pin`) — Drag a pinned note in the sidebar to reorder pins. Where: desktop. Status: partial. Media: none — desktop sidebar pins. Code: `pin_drag.rs`.

## Delu AI

Delu is the AI reader. It only underlines, asks and objects in the margin — it never writes your text and has no way to edit a note.

- **Delu, the reader** (`ai.reader`; also called: the AI, the critic) — Reads the open note and leaves closed, silent margin notes. Nothing pops up or counts. Where: all. Status: shipped (needs a connected provider; with none connected Delu makes no reads) Media: [features/ai-reader.webp](features/ai-reader.webp). Code: `crates/delu-reader`, `delu_reader/`, `crates/delu-ai`.
- **Check me** (`ai.check-me`) — ⌘↵ or the pear button: "Ask Delu to read now", even on battery. "Check from cursor to end" reads only below the caret. Where: all. Status: shipped. Media: [features/ai-checkme.webp](features/ai-checkme.webp), [features/clip-checkme.webm](features/clip-checkme.webm). Code: palette command `CheckMe`, `delu_reader/runtime.rs`.
- **Reader schedule** (`ai.schedule`; also called: triggers, cadence) — When Delu reads on its own: **After each paragraph** (default), **Every 5 minutes**, or **Only when I ask**. One home: Settings › Delu AI's three-way choice, beside the key; the palette commands set the same choice anywhere (⌘K), the consent sheet asks once before the first live read, and a non-default choice shows in the reader status. The margin shows no schedule control. Where: all. Status: shipped. Media: [features/ai-schedule.webp](features/ai-schedule.webp). Code: `delu_reader/clock.rs`, `decide.rs`, Settings › Delu AI, palette (`delu_palette.rs`).
- **Consent** (`ai.consent`) — Before the first live read: what text leaves the device, and to which provider. Asked once ever per library, remembered; switching provider or note, or crossing the daily cap, never re-asks. Where: all. Status: shipped. Media: [features/ai-consent.webp](features/ai-consent.webp). Code: `delu_consent.rs`, `delu_reader/bridge.rs`.
- **Bring your own key** (`ai.byok`) — Connect ChatGPT by signing in, or paste an OpenAI or OpenCode key. Providers outside the shown choices keep their code and appear as an extra row when one is already saved. Keys live in the OS keychain (Keychain / Credential Manager / Secret Service / Android Keystore), never in your notes, and the keychain is opened only when an AI action is about to use the key: not at start, in the tour or in Settings (whether a provider is set up, and the key hint, come from a non-secret record in the settings, which one owner, `key_state.rs`, keeps true to the keychain). If you refuse the system prompt, automatic reads stop and nothing asks again until you press Check me, Test or Try again, replace the key or restart; a saved key the keychain no longer holds shows as gone with Add key. On web, the key lasts for the session. Where: all. Status: shipped. Media: [features/ai-byok.webp](features/ai-byok.webp). Code: Settings › Delu AI, `delu_settings.rs`, `crates/delu-llm`.
- **Provider and model picker** (`ai.provider`) — Choose a provider and model, see prices, test the key ("Key works"), and see Connected/neutral state plainly. "via dev proxy" entries exist only in quick web builds. Where: all. Status: shipped (dev-proxy entries: flag) Media: [features/ai-provider.webp](features/ai-provider.webp). Code: `delu_settings.rs`, `delu_reader/provider.rs`.
- **Reader budget and limits** (`ai.budget`) — Caps: at most 3 notes per read, 1 per paragraph; automatic runs at least 90 s apart, hourly run cap, daily spend cap; nothing runs on battery by default. "Nothing to add" shows nothing. Where: all. Status: shipped. Media: [features/ai-budget.webp](features/ai-budget.webp). Code: `delu_reader/decide.rs`, `delu_egress.rs`.
- **Reader kinds** (`ai.kinds`) — What Delu looks for: Counterpoint, Strongest opposing view ("not a verdict"), Fallacy (named, e.g. "appeal to motive"), Unstated assumption, Contradicts an earlier note, plus questions/evidence gaps. Each kind can be switched off. Where: all. Status: shipped. Media: [features/ai-kinds.webp](features/ai-kinds.webp). Code: `delu_reader/kinds.rs`.
- **Fair point / Dismiss / Argue back / Pin** (`ai.actions`) — On an open note: A accepts (joins open points), D dismisses (undo 8 s; twice offers "fewer like this"), R opens a reply thread, P pins it. Shortcuts work while a note is open; Alt+] / Alt+[ jump between notes. Where: all. Status: shipped. Media: [features/ai-actions.webp](features/ai-actions.webp), [features/margin-card.webp](features/margin-card.webp). Code: `delu_reader/bridge.rs`, `margin.rs`.
- **Failures** (`ai.failures`) — When a read fails (no key, network, bad reply), Delu's mark turns worried and the status line says so in plain words; the note text is untouched. Where: all. Status: shipped. Media: none — needs a failing provider. Code: `delu_face.rs` (worried mark), `delu_reader/runtime.rs`.
- **No-network mode** (`ai.offline`) — With no provider chosen, Delu stays idle and makes no reads; the app works fully offline. Connect a provider in Settings › Delu AI to turn reads on. Where: all. Status: shipped. Media: none — shown in the top bar reader status. Code: `delu_egress.rs` (the refusing no-provider client), `delu_settings.rs`.
- **Local embeddings** (`ai.embeddings`) — On-device vectors find earlier notes that may conflict or resemble this one, and power Similar while you write in Connections (a debounced pause, silent dot, sticky Not related). Downloads once when turned on — into the app cache, or in the browser build into the browser's private storage — then runs on this device. Where: all. Status: partial. Media: [features/settings-graph.webp](features/settings-graph.webp). Code: `crates/delu-embed`, `delu_sync/embed.rs`, `delu_sync/stub.rs`.

## Margin notes

- **Margin note** (`margin.card`) — A note sits in the margin at the paragraph it is about, with a coloured underline under the exact words. Closed notes are plain text; opening one raises a card with a leader line. Exactly one is open at a time. Where: desktop column; glyph gutter + card/sheet on narrower screens. Status: shipped. Media: [features/margin-card.webp](features/margin-card.webp), [features/clip-margin.webm](features/clip-margin.webm). Code: `delu_reader/margin.rs`, `layout.rs`.
- **Your highlight** (`margin.own-highlight`) — Select text → Highlight fills it pear-yellow (yours). Tap it again to add your note. Your words are serif italic; Delu's are always sans. Where: all. Status: shipped. Media: [features/margin-own-highlight.webp](features/margin-own-highlight.webp). Code: `highlight.rs`, `delu_reader/own.rs`.
- **Your margin note** (`margin.own-note`) — A note you write on your own highlight, shown with the "You" tile. Where: all. Status: shipped. Media: [features/margin-own-note.webp](features/margin-own-note.webp). Code: `delu_reader/own.rs`.
- **Open points** (`margin.open-points`) — Notes you accepted with Fair point, counted in the top bar; the list lives in the reader panel. Nothing is written into your text. Where: all. Status: shipped. Media: [features/margin-open-points.webp](features/margin-open-points.webp). Code: `delu_reader/state.rs`.
- **Detached notes** (`margin.detached`) — If the anchored words are deleted, the note moves to a Detached list. It is never silently deleted; you can reattach or drop it. Where: all. Status: shipped. Media: none — the demo library has no detached notes. Code: `delu_reader/anchor.rs`, `crates/delu-annot`.
- **Annotations storage** (`margin.storage`) — Notes live in `.delu/` sidecar files beside your notes, never inside the `.md` file, so other tools see clean Markdown. On first annotation the note's frontmatter gains an `id:` so renames keep the link. Where: all. Status: shipped. Code: `crates/delu-annot`, `delu_reader/vault.rs`.
- **Re-anchoring** (`margin.reanchor`) — After edits (yours or another app's), notes find their words again by exact quote plus context; doubtful matches show as grey "text changed". Where: all. Status: shipped. Code: `delu_reader/anchor.rs`.

## Connections, graph and tensions

- **Connections** (`graph.connections`) — ⌘⇧C or the top bar's Links button toggles this note's panel from any view (with no note open, ⌘⇧C opens the Graph): one ranked grouped list of quoted passages — Tensions, Proposed, Related, Links (Linked here inside it) and Similar passages as a bar, never a score — behind filter chips (All, Similar while you write, Tensions, Related, Links). A row previews in place; only its Open navigates, highlighting the quoted words. **Show in graph** (panel header and each preview) opens the Graph page focused on the note, highlighting the previewed edge. There is no local map. Where: all. Status: shipped. Media: [features/graph-connections.webp](features/graph-connections.webp). Code: `delu_graph/ui/panel.rs`, `delu_graph/page.rs`, `glue.rs`.
- **Graph** (`graph.canvas`; also called: map — don't; the name is Graph) — ⇧⌘G: the whole library as dots grouped into areas, lines by relation type (Links, Similar, Same question, Cites, Tags, Backs up, Expands on, Pulls against). Pinch/scroll zooms; click a dot to focus. Show in graph (Connections panel header and previews) focuses a note and highlights the previewed edge; tap still selects, and the inspector's Open note navigates. Where: all. Status: shipped. Media: [features/graph-canvas.webp](features/graph-canvas.webp), [features/clip-graph.webm](features/clip-graph.webm). Code: `delu_graph/`, `crates/delu-graph`.
- **Tensions** (`graph.tensions`) — Passages that pull against each other (plum, ≠): the Tensions group (and Tensions filter) of the Connections panel, with a side-by-side compare card in the panel, and a view of the Graph (the whole library, or scoped to one note); there is no standalone page — the palette's "Tensions — in Graph" opens the Graph's view. Where: all. Status: shipped. Media: [features/graph-tensions.webp](features/graph-tensions.webp). Code: `delu_graph/checks.rs`, `model.rs`, `delu_graph/ui/lists.rs`, `delu_graph/ui/panel.rs`.
- **Proposed relations** (`graph.proposed`; also called: proposals) — Delu suggests a typed relation with a quote from each note (checked word for word) and a one-line reason. **Confirm** writes only a frontmatter key (e.g. `supports:`) to the left note — never Delu's words — with Undo. **Not related** writes nothing. Where: all. Status: shipped (demo seed in quick web builds). Media: [features/graph-proposed.webp](features/graph-proposed.webp). Code: `delu_graph/build.rs`, `checks.rs`, BRIEF §4.5/§5.7.
- **Relations from frontmatter** (`graph.frontmatter`) — Relation keys you (or Obsidian) write by hand are read back into the graph. Where: all. Status: shipped. Code: `delu_graph/vault.rs`.
- **Loose notes** (`graph.loose`) — Notes tied to nothing yet, listed in the Graph side panel. Where: all. Status: shipped. Media: [features/graph-loose.webp](features/graph-loose.webp). Code: `delu_graph/library.rs`.
- **Graph filters and table** (`graph.filters`) — Filter by relation type, search notes, switch between canvas and table, pick depth for a note's neighbourhood. Where: all. Status: shipped. Media: [features/graph-filters.webp](features/graph-filters.webp). Code: `delu_graph/page.rs`, `prefs.rs`.
- **Areas** (`graph.areas`) — Graph groups named after folders or their most connected note. Where: all. Status: shipped. Media: [features/graph-areas.webp](features/graph-areas.webp). Code: `crates/delu-graph` (layout).

## Palette and search

- **Palette** (`palette.open`; also called: search box, quick switcher) — ⌘K: one box opening on notes — recent notes first, then the frequent commands (Check me, New note, Find in note, Focus mode, Connections, Graph, Settings, Add link) — with folders, commands (`>` prefix lists every command) and tags (`#` prefix shows tags with counts); a prefix chips row (under the input on desktop, over the keyboard on the phone) sets `>`, `#`, `[[` or `/`. Keys are shown on every command. Where: all (full-screen on phone). Status: shipped. Media: [features/palette-open.webp](features/palette-open.webp), [features/palette-open-phone.webp](features/palette-open-phone.webp), [features/clip-palette.webm](features/clip-palette.webm). Code: `delu_palette.rs`.
- **Search** (`palette.search`) — "Search or jump to…" in the sidebar searches note titles and text. Where: all. Status: shipped. Media: [features/palette-search.webp](features/palette-search.webp). Code: `search.rs`, `delu_palette.rs`.
- **Palette commands** (`palette.commands`) — Go back/forward, Check me, Check from cursor, Turn block into to-do, Focus mode, Toggle sidebar, Open graph, Connections, Loose notes, Tensions, Proposed relations, Open settings, Trash, Add link, New note, Zoom in/out, Actual size, Find in note, Write, Read, Page width Default/Wide/Full, Keep window on top, Move to folder, Pin this note, Duplicate this note, New child note, Open in new window, Copy as Markdown, Print note, Keyboard shortcuts. Where: all. Status: shipped. Media: [features/palette-commands.webp](features/palette-commands.webp), [features/clip-palette.webm](features/clip-palette.webm). Code: `delu_palette.rs` (`COMMANDS`).

## Voice (planned, off in every build)

Voice capture is built behind the `voice` cargo feature and ships nowhere: no recipe passes the feature, so there is no mic, shortcut, palette command or Voice settings page in any build. Your system keyboard's dictation still types into the editor.

- **Speak a note** (`voice.capture`) — Planned: ⌘⇧M or Speak would dictate, and the words would be filed as a new note with a suggested title and place. Where: all (when it ships). Status: planned (compiled out behind the `voice` cargo feature; no build carries it). Media: [features/voice-capture.webp](features/voice-capture.webp), [features/clip-voice.webm](features/clip-voice.webm). Code: `voice/`, `crates/delu-voice`, `voice/web_engine.rs`.
- **Voice card** (`voice.card`) — Planned: the listening card with live words, a title proposal, where to file it, and Undo after filing. Where: all (when it ships). Status: planned. Media: [features/voice-card.webp](features/voice-card.webp). Code: `voice/ui.rs`, `voice/flow.rs`, `voice/maker.rs`.
- **Voice settings** (`voice.settings`) — Planned: engine and consent choices (some engines send audio to the browser vendor's cloud). Where: all (when it ships). Status: planned (no Voice page in this build). Media: [features/settings-voice.webp](features/settings-voice.webp). Code: `voice/prefs.rs`, Settings › Voice.

## Settings (every page)

Open with ⌘, or the palette. On a phone it is a list first, then one page at a time.

- **General** (`settings.general`) — How the app opens, saves and finds notes; how the editor behaves while you write (the Editing group, typewriter included); and where your notes live and how long Trash keeps them (the Vault and files groups, General's second half). Where: all. Status: shipped. Media: [features/settings-general.webp](features/settings-general.webp). Code: `settings.rs` (`general_page`, `editing_groups`, `library_groups`).
- **Editor** (`settings.editor`) — Retired (ux-simplify slice 10): its Editing group is in General now. See `settings.general`.
- **Appearance** (`settings.appearance`) — Theme, fonts and size, with a live preview page. Where: all. Status: shipped. Media: [features/settings-appearance.webp](features/settings-appearance.webp). Code: `settings.rs` (`appearance_page`).
- **Delu AI** (`settings.delu`; also called: Reader settings) — Two tiers: providers, key, model, when it reads, today's spend and the privacy line first; kinds on/off, caps and battery, the daily-cap stepper, earlier-note search and the full privacy block behind one More disclosure (closed by default). Consent stays per the privacy line's Review. Where: all. Status: shipped. Media: [features/settings-delu.webp](features/settings-delu.webp). Code: `delu_settings.rs` (`reader_page`, `reader_caps`).
- **Connections and graph** (`settings.graph`) — What is worked out on this device with no network vs what Delu does with your model. Where: all. Status: shipped. Media: [features/settings-graph.webp](features/settings-graph.webp). Code: `delu_graph/page.rs`.
- **Voice** (`settings.voice`) — Planned: Speak-a-note options. Where: all (when it ships). Status: planned (no Voice page in this build). Media: [features/settings-voice.webp](features/settings-voice.webp). Code: `voice/page.rs`.
- **Vault and files** (`settings.library`) — Retired (ux-simplify slice 10): its groups are General's second half now. See `settings.general`.
- **Shortcuts** (`settings.shortcuts`) — One key for each command; click a key to change it. The palette's Keyboard shortcuts command opens this page (the ⋯ menu's Shortcuts row moved here). Where: all. Status: shipped. Media: [features/settings-shortcuts.webp](features/settings-shortcuts.webp). Code: `settings.rs` (`shortcut_settings`), `shortcuts.rs`.
- **Developer** (`settings.developer`) — Frame times, input latency and caches. Where: dev builds only. Status: flag (`perf-hud`) Media: [features/settings-developer.webp](features/settings-developer.webp). Code: `settings.rs` (`developer_page`), `perf_hud.rs`.
- **About** (`settings.about`) — Version, licences and the small print, from the footer row at the foot of the Settings list (not one of the settings pages). Where: all. Status: shipped. Media: [features/settings-about.webp](features/settings-about.webp). Code: `settings.rs` (`about_page`), `changelog.rs`.

## Sync and files

- **Plain Markdown files** (`sync.files`) — Notes are `.md` files in your folder; quit the app and nothing is lost. Any sync tool (Syncthing, iCloud, Dropbox, your own git) just works. Where: all. Status: shipped. Code: `crates/delu-core`, BRIEF §4.
- **Outside edits** (`sync.external`) — The app watches the folder and picks up edits made in other apps; conflicts keep both copies with a banner. Where: desktop (web polls/imports). Status: shipped. Code: `fs_watch.rs`, `delu_sync/watch.rs`.
- **Built-in git sync** (`sync.git`) — Optional switch (native only): commit and push/pull to any git remote, with no git words shown to people. Where: desktop/Android. Status: partial (off on web — browsers cannot use git endpoints) Media: none — native only; off on web. Code: `crates/delu-git`, `delu_sync/native.rs`.
- **Delu Sync** (`sync.cloud`) — Optional encrypted sync to Delupad's hosted server or a server you type in yourself, with device pairing by a code and a recovery key. Notes are encrypted on this device first. Where: desktop/Android native builds. Status: partial (off in the web build and greyed out with a Coming soon tag in the closed beta). Code: `crates/delu-sync`, `crates/delu-crypt`, `crates/delu-sync-server`, `apps/delu-pad/src/delu_sync/dsync.rs`.
- **Merge view** (`sync.merge`) — When two copies disagree, side-by-side blocks with Keep left/right; annotation files merge by union. Where: desktop. Status: partial. Media: none — needs a real conflict on desktop. Code: `delu_sync/model.rs`, `engine.rs`.
- **Import/export zip** (`sync.zip`) — On web (and anywhere): pack the library into a zip and back out again. Where: all. Status: shipped. Media: [features/settings-library.webp](features/settings-library.webp). Code: `transfer.rs`, `web/storage.rs`.
- **Web storage** (`sync.web-storage`) — In a browser, notes are kept in the browser's private storage (OPFS) per site; "Open folder" edits a real folder on Chromium. Where: web. Status: shipped. Media: [features/sync-web-storage.webp](features/sync-web-storage.webp). Code: `web/storage.rs`.

## Trash, Pinned, Today and Inbox

- **Trash** (`lists.trash`) — Deleted notes rest here for the period set in Settings › General, then are gone for good. Reachable from the sidebar foot and the palette. Where: all. Status: shipped. Media: [features/lists-trash.webp](features/lists-trash.webp). Code: `trash.rs`.
- **Pinned** (`lists.pinned`) — Notes pinned to the sidebar; pinned reader notes also stay visible in focus mode. Where: all. Status: shipped. Media: [features/lists-pinned.webp](features/lists-pinned.webp). Code: `sidebar_model.rs`, `delu_reader/state.rs`.
- **Today** (`lists.today`) — Notes edited today, as a capped section at the sidebar top: the first five, then "Show all"; the header folds it. Where: all. Status: shipped. Code: `delu_shell.rs` (`quick_section_header`), `sidebar_model.rs`. (No Media: the section replaced the old page.)
- **Inbox** (`lists.inbox`) — Unfiled notes waiting for a folder, as a capped section at the sidebar top like Today; hidden entirely when empty. Where: all. Status: shipped. Code: `delu_shell.rs`, `sidebar_model.rs`. (No Media: the section replaced the old page.)

## Motion settings

- **Motion level** (`motion.level`) — **Off** (nothing moves), **Gentle** (short fades, no springs), **Playful** (default; springs, Delu reacts). In Appearance settings. Where: all. Status: shipped. Media: [features/motion-level.webp](features/motion-level.webp). Code: `settings.rs` (Motion row), `design/motion.rs`.
- **Reduced motion** (`motion.reduced`) — The OS setting overrides Motion to Off, always. Where: all. Status: shipped. Code: `design/motion.rs`, `settings.rs`.
- **Delu reactions** (`motion.delu`) — The Delu mark in the sidebar reacts in short moments (and hops on Check me); a worried face marks Delu's own failures. Nothing loops at rest. Where: all. Status: shipped. Media: [features/clip-checkme.webm](features/clip-checkme.webm). Code: `delu_face.rs`, `design/motion.md`.

## Themes and appearance

- **Light and dark** (`theme.mode`) — Warm paper tones; dark mode lifts surfaces instead of glowing. A first run follows the system: Appearance › System is the default until Light or Dark is picked. Where: all. Status: shipped. Media: [features/theme-mode-dark.webp](features/theme-mode-dark.webp), [features/theme-mode-light.webp](features/theme-mode-light.webp). Code: `delu_theme.rs`, `theme.rs`, `settings.rs` (`resolved_look`).
- **Page themes** (`theme.page`; also called: document themes) — Built-in page styles (Craft, Feishu, Notion, Obsidian looks) plus your own copies you can edit. Where: all. Status: shipped. Media: [features/theme-page.webp](features/theme-page.webp). Code: `themes.rs`, `apps/delu-pad/assets/themes/`.
- **Editor font** (`theme.font`) — Serif (default), sans or mono for your words; Delu's words stay sans whatever you pick. Where: all. Status: shipped. Media: [features/theme-font.webp](features/theme-font.webp). Code: `delu_fonts.rs`, `fonts.rs`, `font_classes.rs`.
- **Typewriter scrolling** (`theme.typewriter`) — Keeps the line you are writing centred while you type. A global preference with its switch in Settings › General › Editing ("Typewriter scrolling — keeps the line you write in the middle. Everywhere, in all notes.") and ⌘⇧T; no View preset changes it. Where: all. Status: shipped. Media: [features/theme-typewriter.webp](features/theme-typewriter.webp). Code: `typewriter.rs`, `settings.rs` (`editing_groups`).

## Phone-specific

Phones and tablets get the whole app; only the layout moves.

- **Phone dock** (`phone.dock`) — Bottom bar: search, "7 notes" reader button, and Check me; the mic is in dev builds only (production-pending, TODO in `bottom_bar.rs`). Where: phone (compact width). Status: shipped. Media: [features/phone-dock.webp](features/phone-dock.webp). Code: `delu_mobile/bottom_bar.rs`.
- **Library drawer** (`phone.drawer`) — The sidebar icon (top-left) slides the library over the page; opening it hides the keyboard in the same frame so focus stays put. Where: phone/tablet portrait. Status: shipped. Media: [features/phone-drawer.webp](features/phone-drawer.webp), [features/clip-phone-drawer.webm](features/clip-phone-drawer.webm). Code: `delu_mobile/shell.rs`, `layer.rs`.
- **Note sheet** (`phone.sheet`) — Tapping a glyph or underline raises a reader sheet above the drawn sentence; glyph tabs move between notes; Argue back grows it to full height. Swipe right = Fair point, left = Dismiss (Undo 8 s). Where: phone. Status: shipped. Media: [features/phone-sheet.webp](features/phone-sheet.webp), [features/clip-phone-sheet.webm](features/clip-phone-sheet.webm). Code: `delu_mobile/sheet.rs`, `delu_reader/touch_card.rs`, `delu_mobile/swipe.rs`.
- **Glyph gutter** (`phone.gutter`) — On narrow screens each note is one kind glyph at the top of its block (pear for yours). Where: phone/tablet. Status: shipped. Media: [features/phone-gutter.webp](features/phone-gutter.webp). Code: `delu_mobile/gutter.rs`.
- **Back order** (`phone.back`; also called: system Back) — Back closes the top layer first (sheet, palette, drawer), then goes to the library. Escape does the same. Where: phone/Android/web history. Status: shipped. Media: [features/clip-phone-drawer.webm](features/clip-phone-drawer.webm). Code: `web/nav.rs`, `delu_mobile/input.rs`.
- **Size classes** (`phone.sizes`) — Under 600 px: phone (one pane, sheet); 600–999: tablet portrait (drawer, in-flow cards); wider: side panes plus the margin column when it fits. Type/target sizes follow touch vs pointer. Where: all. Status: shipped. Media: [features/phone-sizes.webp](features/phone-sizes.webp). Code: `delu_mobile/size_class.rs`, `metrics.rs`.

## Android-specific

- **Android app** (`android.app`) — The same GPUI app natively on Android (APK), with phone/tablet layouts. Where: Android only. Status: partial. Media: pending (Android). Code: `android.rs`, `android_lib.rs`, `platforms/android/`.
- **IME and insets** (`android.ime`) — The on-screen keyboard (IME) and safe areas: bars sit above the keyboard and clear the notch/gesture zone. Where: Android only. Status: partial. Media: pending (Android). Code: `android.rs`, `delu_mobile/input.rs`.
- **Android keychain and folders** (`android.storage`) — Keys in Android Keystore; shared folders (SAF) cannot be watched, so they rescan on open, or use app storage with built-in git. Where: Android only. Status: partial. Media: pending (Android). Code: `android/saf.rs`, `android/power.rs`.
- **Battery and low-power** (`android.battery`) — On battery/low-power, automatic Delu reads pause (Check me still works). Where: all, wired on Android/desktop. Status: partial. Media: pending (Android). Code: `android/power.rs`, `delu_reader/decide.rs`.

## Dev and debug

- **Perf HUD** (`dev.perf-hud`) — Translucent overlay of frame times, input latency, CPU, memory and cache hits; ⌘⇧P. Where: dev builds only. Status: flag (`perf-hud` feature; never in release/CI) Media: [features/dev-perf-hud.webp](features/dev-perf-hud.webp). Code: `perf_hud.rs`, `perf_hud/process.rs`.
- **Developer mode** (`dev.mode`) — Turns on the extra debug surface in dev builds (first ⌘⇧P press enables it). Where: dev builds. Status: flag. Media: [features/settings-developer.webp](features/settings-developer.webp). Code: `devtools.rs`, `web/motion_dev.rs`.
- **Page debug API** (`dev.debug-api`) — `window.__delu` lets a script read reader state and act (open notes, select, accept…). Where: quick web builds only. Status: flag (`debug-api`). Code: `delu_reader/debug.rs`.
- **Dev proxy providers** (`dev.proxy`) — "<Provider> via dev proxy" entries route web AI calls through the local dev proxy (port 8830). Where: quick web builds only. Status: flag (`dev-proxy`). Code: `crates/delu-dev-proxy`, `scripts/dev-proxy`.
- **Dev keys and personal builds** (`dev.keys`) — The app never reads keys saved by `scripts/keys.sh` (its `dev-keys` flag is inert); the dev proxy and the live test crates (delu-llm, delu-evals) read them on their own side. Personal builds bake one key in at build time. Never in release builds. Where: dev-proxy/live tests and personal only. Status: flag (`dev-keys` inert in the app, `personal`). Code: `apps/delu-pad/Cargo.toml` features, `crates/delu-native`.
- **Hotpatch** (`dev.hotpatch`) — Live code reload while developing (`just hot`). Where: macOS dev only. Status: flag (`hotpatch`). Code: `hot.rs`, `apps/delu-pad/Cargo.toml`.
- **Scripted driver** (`dev.driver`) — `devtools` feature: probes that drive the UI and report perf for QA. Where: dev builds. Status: flag (`devtools`). Code: `devtools.rs`, `devtools/priority.rs`.

## Specced, not built

Short list from [BRIEF](../spec/BRIEF.md), [DESIGN](../../DESIGN.md) and [design-notes](../../design/design-notes.md) with no code path yet:

- **relate graph adapter** — optional Cypher graph engine behind the same trait. No crate in the workspace.
- **AI wording suggestions** — deliberately never in v1; the format reserves a disabled kind.
- **Real-time collaboration, CRDT merge, plugins, chat panel, whiteboards, databases** — out of v1 by decision (BRIEF §1).
- **Native iOS app** — planned much later, after Android; until then the web build runs there.
- **Screen-reader support on web** — the web build is one canvas; recorded as a known limit, not built.

## How this catalogue was made

Inventory from `apps/delu-pad/src`, `crates/`, BRIEF, DESIGN.md, design-notes and the mockups, cross-checked against the code and the palette command table. Screenshots: web demo build on a fresh origin (port 8840), demo library, desktop and 390 px phone, captured through the Orca browser; mock AI only. Clips are canvas recordings of the real interaction, 2–6 s each. Features marked "none" could not be shot in the web build (desktop-only, needs a real phone keyboard, or needs a real pointer hover). Android media is pending: recordings in the main repo's `internal-notes/ui-audit/rec/` are referenced once they exist.
