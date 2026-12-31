# Storage format

How a Delupad library is laid out on disk, and what the app promises about the files in it. The code is the source of truth: `crates/delu-doc/src/store.rs` (layout, `FORMAT`), `meta.rs` (metadata), `shown.rs` (what a folder lists), `layout.rs` and `paths.rs` (names and paths), `versions.rs` (history). The annotation sidecars under `.delu/` are described in the [brief](../spec/BRIEF.md#3-files-and-formats) and their data format epoch in `crates/delu-annot/src/format.rs`.

## The library directory (FORMAT 6)

The default library is `~/Documents/Delupad/notes` (`Store::default_in`); a sandboxed Mac build gets there through the system's folder panel ([SANDBOX.md](SANDBOX.md)). A library saved under an earlier default name stays the default, and a folder at that path that is not a Delupad library is never adopted or written into. The first launch of a non-beta build seeds a Demo library from `apps/delu-pad/demo/demo.qmdb`; beta builds ship no demo. The chosen location is kept in `delu-pad/library.json` in the local application data folder. `DELU_HOME` overrides it, and tests always use it.

The sidebar mirrors the filesystem. Folders are directories and each page is a file named after its title (`layout::file_name_for`). A duplicate gets a suffix such as ` (2)`.

```text
Notes/
├── Work/
│   ├── Weekly report.md      a Markdown page
│   └── Old page.xml          a DocxXML page (legacy, still read and written)
├── .assets/                  pasted or inserted pictures and attachments
└── .delu/
    ├── library/              application data
    │   ├── format.json       {"format": 6}, the layout version (store::FORMAT)
    │   ├── meta/<device id>/ this device's metadata shards (below)
    │   ├── trash/            deleted files
    │   ├── history/<id>/     version snapshots of each page
    │   ├── local/<device id>/files.json   this device's own file numbers, never merged
    │   └── settings.json, preferences.json, themes/ …
    ├── annotations/          margin notes (see the brief)
    └── graph/                relations (see the brief)
```

The scanner skips names that begin with a dot (`.delu`, `.assets`, `.git`, `.obsidian`). A file of a kind the library does not list is not shown and is left alone. The write lock is local to the computer (`delu-pad/locks/<library id>.lock` in application data) and held briefly per write; a lock inside the library would only sync to other devices.

Older builds refuse a library whose `format.json` is newer than they know (`format > FORMAT`). `FORMAT` rises whenever an older build would misread a layout change. A library in a synced folder stays at its format until the person agrees to move it. Moves from FORMAT 3, 4 and 5 are in `migrate.rs` and `meta.rs`, and a pre-migration backup is kept 30 days in `.delu/library/before-folders-4/`.

### Titles and file names

A title typed in the editor renames its file once, when the person is done with it, and an empty one renames nothing (ARCHITECTURE.md, When a title renames its file).

A file name is a shortened, cleaned form of the title (at most 120 bytes, `:` and `/` swapped, spaces folded), so it cannot always hold the whole title. Delupad never edits or removes front matter it did not write. A Markdown page whose title its name cannot say whole keeps the title in front matter: `title:` when the key is absent or Delupad's own, otherwise `delu-title:` beside the author's key, and only while it is needed. `delu_md::frontmatter_end` is the one parser that finds the front matter block.

### What a folder shows

One list for the whole app, in `shown.rs`; a folder added from anywhere (a code checkout, a home folder) shows only what Delupad opens, and nothing else is read or written down.

- **Files:** `.md`, `.markdown`, `.mdown`, and `.xml` that is DocxXML (judged by its first element; an empty file counts). Pictures and PDFs are shown in pages but not listed.
- **Folders not entered:** version control, dependency and build folders (`node_modules`, `.venv`, `DerivedData` and so on), and names such as `target`, `build` or `dist` only beside the project file that makes them build output. `shown::skips_dir` has the list.
- **`.gitignore`:** every one at any level and `.git/info/exclude`, with git's pattern rules; the global excludes file is not read.
- **Folders** show when something listed is inside, when they are empty, or when the person made, renamed, pinned or emptied them in Delupad (`kept`). A folder holding only unlisted files stays hidden.

Nothing that is not shown gets an entry, so adding a code checkout writes a few hundred entries and not one per `node_modules` folder.

### Child pages

A folder holding a DocxXML page with the folder's own name is that page, and the rest of the folder are its child pages (`Plan/Plan.xml`). The rule reads only the disk, so older builds read the same files as a folder holding a document. Markdown pages take no child pages. The sidebar shows the folder as one row with the page's title and icon. Renaming the page renames the folder and the file together.

### Links and pictures

- Every path a file keeps is relative and uses `/` on every system, so a library written on Windows reads the same on a Mac. DocxXML pictures are relative to the library (`.assets/…`); a Markdown file's are relative to the file itself (`../.assets/x.png`), as Obsidian and GitHub read them. `delu_doc::paths` holds the functions that write and read them; in memory a page's own files are absolute paths on this computer.
- Page and file links are relative to the current file in both formats. Moving or renaming a page, a folder, or a file a link points at rewrites the links that cross the folder's edge, and only those (`Store::relocate`).
- In an Obsidian vault (a folder above holds `.obsidian/`), `app.json` is read and never written. Renaming or moving a page rewrites the `[[…]]` links and `![[…]]` embeds that resolve to it in every note of the vault, keeping the way each link was written, its `#heading` and `|alias`, and every other byte (`relink.rs`). `alwaysUpdateLinks: false` turns that off. Attachment settings decide where a pasted picture goes and how it is linked.

## Metadata by device

What the files cannot say (page ids, pins, order, trash records, reading position, folder look) is split by device so two computers never write one file (`meta.rs`). A device writes only its own folder, `.delu/library/meta/<device id>/`, made of `device.json` and up to 64 shards `00.json` … `3f.json`. The shard is the low six bits of the first byte of the SHA-1 of the item id, so a change writes about 1/64 of the data. The device id is made once per computer and kept in local application data.

```json
{ "v": 1, "items": { "3e5c…": { "path": ["Work/Weekly report.md", 1763800000123],
                                "pinned": [true, 1763800000456] } } }
```

- **Every field is `[value, stamp]`.** The stamp is a hybrid logical clock in milliseconds. Reading merges every device's shards and takes, per item and field, the value with the latest stamp (ties: the larger device id). `null` puts a field back to its default. A write stamps only what changed since the store last read the files.
- **Items are ids**, with the entry's place in `path` (folders end in `/`). A file with no entry gets an id derived from its NFC relative path (`meta::path_id`), the same on every device. A file that is not on disk keeps its entry, so metadata that arrives before its file is not lost.
- **Folder settings** live in the item `_root`: `history_limit` and the folder's look.
- **Deletions.** `trashed` records where a deleted item was and when; `purged` hides it everywhere; `gone` is written by a device that saw a file here and later finds it missing outside the app. A file that reappears at the `from` of a recent `gone` gets its old id and fields back. Old tombstones and dead items are cleaned by each device for its own fields, after 30 days once every active device has seen them.
- **Hand order** (`order`, `root_order`, `pin_order`) is a fractional index string, so a move writes one key and siblings are not renumbered.
- **Writes are atomic.** A shard is written to a temporary file and renamed, its previous version kept as `<nn>.json.bak`. A damaged shard is kept as `.corrupt-<seconds>` and the backup loaded.
- Fields this build does not know are kept. New fields use `#[serde(default)]` and are omitted at their default.

Deleting the metadata keeps every note, folder and link, and loses pins, hand order and similar settings.

## Markdown pages

A page is standard Markdown, one block after another with a blank line between them (`markdown::write_file`). A file is not rewritten while what it says is unchanged, and blocks that did not change keep their lines as they are on disk. **Saving is a splice:** only an edited block is rewritten, and it is given back what the file had where that reads the same (`markdown::as_written`): list markers, tabs, `~~~` fences, a table's alignment row. The result is read back before it is written; if it does not read as the document, the edited blocks are escaped fully, and only then is the whole file written in standard form.

Things a reader drops are written so they read back as typed: an empty paragraph is a line holding `&nbsp;` and trailing spaces keep their last one as a character reference. A line break inside a paragraph, list item or quote is CommonMark's hard one, a backslash at the end of the line, and such lines open as one paragraph. In a heading or a table cell, and for a break that ends a block, it is `<br>`, which is read everywhere (older files hold it for every break, and it keeps that spelling when its block is edited). Comments and highlights read a break the same in either spelling. Text that would read as one of these is escaped.

Front matter typed at the top of a note (`---`, `---`, and between them only `key: value` lines whose key starts with a lowercase letter, list items under a key, and blank lines) is taken out of the page and written above the body; one Undo takes it back. A note that already has front matter is left alone.

**Markdown that leaves the library** (Copy as Markdown, Download as) goes through one function, `leaving::leaving`. Copy as Markdown of a whole note then gives `# Title`, a blank line and the text, with no front matter (`leaving::copied`); a note that already starts with that heading gets no second one, and a copied selection is the selection only. Pasted into a new note's empty title, such a copy gives that note its title and text. A downloaded `.md` keeps the note's front matter and drops only the `delu-id:` line: a `title:` or `delu-title:` Delupad wrote stays, as it is where the whole title is kept. An empty paragraph is a plain blank line, with the next list's marker changed where two lists would otherwise join. A picture that does not go along leaves its caption as words, and a file its name; web links stay. So no text that leaves names a path on this device. A copy pasted back into Delupad brings its pictures, from memory, not from the clipboard. Everything else is the note's own bytes. A callout is `> [!tip]+ Title` and keeps its type and folding sign as written; a footnote reference `[^1]` is kept with its definition line.

## DocxXML pages

DocxXML is Feishu/Lark's XML document format, read and written for pages that already exist in it. `crates/delu-doc/tests/fixtures/all-blocks.xml` holds every block, and `fixture_round_trips` requires byte-for-byte equality after reading and writing it. The reader discards only source formatting whitespace and keeps unrecognized elements verbatim (`BlockKind::Raw`), and inline objects keep their original XML. Local extensions (countdowns, all-day reminders, local pictures with `path="…"`, a table caption, mermaid diagrams as `<pre lang="mermaid">`) are unknown elements or attributes to other tools. A right-click converts a page between the two formats (`Store::convert`): the page keeps its id and history, the old file goes to the trash, links follow, and the app lists what the new format cannot keep first.

## Version history

Each file in `.delu/library/history/<id>/` is the page body **before** a save, stored verbatim and named by a millisecond timestamp and a short id; a named version has a `.name` file beside it. The directory is the index.

- **Capture.** After a write, `Store::save_now` keeps the previous on-disk text; identical text is skipped. The library's own autosaves of one session are spaced at least 5 minutes apart. A text the library read (opened, written by another device or program) is always kept, and so is whatever any other rewrite replaces (links rewritten by a move, a page back from the trash).
- **Retention.** 20 snapshots per page by default, 1 to 30 in Settings, and a 200 MiB cap over the library, oldest first. Deleting a page moves its snapshots to `history-trash/`.
- **Restore** first keeps a snapshot of the current body, so a restore can itself be reversed. Previewing a version is read-only and never writes it back. Block-level highlighting (`changes.rs`) and line counts (`diff.rs`) come from the previous snapshot.
- Snapshots use the page's id, so renaming or moving keeps its history; the layout needs no `FORMAT` bump.

## Saving, failures and recovery

Autosave writes 500 ms after the last edit (`SAVE_DELAY`). Each write goes to a unique temporary file in the destination folder, is synced, and replaces the destination with a rename, so a crash leaves the old or the new contents. If the library lock is unavailable, notes can still be read. If another instance changed the page on disk, the app keeps that version and offers to reload or save a copy. A failed save leaves the page unsaved, shows the error, and offers retry, reload from disk or a recovery copy. If a save still fails at system shutdown, the body goes to `delu-pad/recovery/<library id>/` in application data, and the next open of that library makes a recovered copy.

Export checks canonical paths and rejects files outside the library, including symlinks that escape it.
