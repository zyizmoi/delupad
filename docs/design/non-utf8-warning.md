# Design spec: the non-UTF-8 note warning

> Status: design and implementation plan. Changes no code. Written against `7cde49a3`.
> The behaviour is decided in [note-envelope §8.1](../architecture/note-envelope.md): a
> non-UTF-8 `.md` is **refused and never rewritten**, and the user always sees
> "Not UTF-8 — left untouched" on that file's row, or once as a toast when sync or open
> meets it. This document designs those surfaces from the existing tokens, then plans the
> code. [BRIEF](../../docs/spec/BRIEF.md) and
> [design-notes](../../design/design-notes.md) win on any visual detail where the code
> already differs.

## 0. The rule, in one line

**Delu Pad never decodes, lossy-decodes or writes a file that is not UTF-8; it shows the
file and says why in the reader's own voice: factual, quiet, and impossible to miss.**

Four surfaces carry it, and no fifth is added:

| Surface | What it says | Where it lives |
|---|---|---|
| The row | `Not UTF-8 — left untouched` as the group label; `Not UTF-8` on the row | Every library list: desktop sidebar, tablet/phone drawer, phone library screen |
| The toast | `Not UTF-8 — left untouched` | Once per refused file per window session, when a list or a sync first finds it |
| The dialog | `Not UTF-8 — left untouched` | When the user opens the row, a wikilink, the palette or search does |
| The sync report | `Not UTF-8 — left untouched` as a row; `· 2 not UTF-8` in the sync line | Settings › Vault and files › Sync; the top bar's sync line |

```mermaid
flowchart LR
  A[".md bytes"] --> B{"valid UTF-8?"}
  B -- yes --> C["parse, list, open"]
  B -- no --> D["refuse: no decode, no write"]
  D --> E["delu-doc refused set"]
  E --> F["group + row badge"]
  E --> G["toast, once"]
  E --> H["open dialog"]
  D --> I["git: conflict copy, original untouched"]
  I --> J["sync report line + merge card"]
```

The word "note" is not used for these files in the UI: they are files the library cannot
open. Their names and paths are set as files (mono) everywhere they carry a path.

---

## 1. What counts as refused

A **refused file** is one the library's own read boundary could not decode as UTF-8:

- `crates/delu-doc/src/store.rs:4953` (`list_with`, the library scan) and
  `crates/delu-doc/src/store.rs:4052` (`list_flat`, the old layout) skip the file today
  with `continue`: it simply disappears from the library.
- `crates/delu-doc/src/store.rs:5353` (`read_doc_text`, used by `load` and
  `refresh_external`) returns an `InvalidData` I/O error today, which the app shows as a
  generic "Opening the document failed" toast
  (`apps/delu-pad/src/app.rs:1928`).

Only `std::io::ErrorKind::InvalidData` from `String::from_utf8` is a refusal. A missing
file, a permission error or an iCloud placeholder is not: those already have their own
path and copy (`NOT_DOWNLOADED`, `store.rs:5361`). A `.md` whose bytes start with a
UTF-16 BOM (`FF FE` / `FE FF`), or contain any invalid sequence, is refused. A UTF-8 BOM
(`EF BB BF`) and a mid-file `U+FEFF` are valid text and are never refused
([note-envelope §2](../architecture/note-envelope.md)).

The git side is already built: a non-UTF-8 blob on both sides is not merged, the original
bytes stay, and the other side is kept as a conflict copy
(`crates/delu-git/src/merge.rs:73`, `:199`;
`crates/delu-git/tests/envelope.rs::a_utf16_note_is_left_untouched_and_kept_on_both_sides`).
Nothing in this design changes those bytes.

---

## 2. The row badge

### 2.1 Where the group goes

The refused files are a **group at the end of the Notes tree**, after the last note and
folder and before "Linked here" (when that list is shown). They are not interleaved with
notes: a file the app cannot read is not a note, and a group makes the count and the
reason visible even when the tree is long. The rows are sorted lexicographically by their
library-relative path, so the order is stable and matches the sync scan
(`apps/delu-pad/src/delu_sync/scan.rs:17`).

Desktop sidebar (248 to 800 px), the group at the end of the tree:

```text
  Notes
    Essays
      Parking.md
      Minimum lot sizes…
    Not UTF-8 — left untouched                2
      Essays/Draft.md              Not UTF-8
      Letters/old.md               Not UTF-8
  Linked here
```

Phone library screen (60 px rows) and the drawer (44 px rows):

```text
  Not UTF-8 — left untouched                2
  Essays/Draft.md
  Not UTF-8 — left untouched
```

The group is always shown, never folded and never behind a "show more": the point is that
the user can see the file exists. A library with no refused files shows nothing at all
(no label, no count, no empty state).

### 2.2 Anatomy

| Part | Face | Size / weight | Colour | Notes |
|---|---|---|---|---|
| Group label | UI | 12 / 600 desktop, 12.5 / 650 touch | `--ink-3` | The exact sentence. The existing section label's height (29 px in the desktop list; `touch_label`'s on touch). 16 px left padding (8 in the drawer's rows, as the other labels). |
| Group count | Mono | 11 / 500 desktop, 11.5 / 500 touch | `--ink-3` | Right-aligned, 8 px from the edge. The only number in the group. |
| Row, desktop | Mono (the path) | 11.5 / 400 | `--ink-2` | The library-relative path, one line, ellipsis at the right. 28 px row, radius 6, 1 px apart as every row. |
| Row, drawer | Mono (the path) | 12 / 400 | `--ink-2` | 44 px row, full-width hit area. |
| Row, phone | UI (the path) then Mono | 15.5 / 400 title; 11.5 / 500 second line | `--ink-2` both | 60 px, two lines, exactly as a note row with an "edited" line. The second line is the exact sentence. |
| Badge, desktop and drawer | Mono | 11 / 500, 11.5 / 500 touch | `--ink-2` | `Not UTF-8`. No fill, no border, no icon, no radius: it takes the slot a row's count uses, so it reads as file metadata. |
| Footer count | Mono | 11 / 400 | `--ink-3`; the fragment `2 not UTF-8` in `--ink-2` | Appended to the library footer: `~/Notes · 412 files · 2 not UTF-8`. |

- **No tint, no new colour.** `--ink-2` on `--paper-2` is about 9.4:1, on a hovered
  `--paper-3` about 8.5:1; `--ink-3` on `--paper-2` is about 5.2:1. Both clear 4.5:1.
  This is a fact, not an error: no red, no pear, no kind hue.
- **No icon.** `octagon-x` belongs to errors; `delu-mark-error` is Delu's own failure.
  This is the app refusing to touch a file, and the words are enough.
- **Hover** is the ordinary row fill (`--paper-3` at 60 % for a pointer). **Pressed**
  moves down 1 px. **Focus** is the standard 2 px `--focus` ring, inside the row. The row
  never takes the selected fill: it does not open a document.
- **The title is a path, so it is mono.** The design's third rule ("Mono is the file")
  does what a folder tree cannot here: it says at a glance that this row is a file, not
  a note. On the phone the first line keeps the UI face because it is the file's name
  the writer typed; the second line is mono because it is a statement about the file.
- **Ellipsis, never wrapping.** The path ends in an ellipsis at the row's right edge; the
  full path is in the dialog and on the clipboard. The badge keeps its 9 characters.

### 2.3 Interaction

| Action | Result |
|---|---|
| Click / tap the row | Opens the dialog in §4. The editor, folder page and current note are not replaced. |
| Enter on the focused row | Same as click. |
| Right click / long press | Nothing. There is no row menu, no rename, no move, no delete, no pin. |
| Hover | The ordinary row fill only. No `…`, no `+`. |
| Drag | Not draggable. |
| Announced by a screen reader | "`Essays/Draft.md`, not UTF-8, left untouched". The group label is read once before the first row. |

The row has no action that could write, because every one of them (rename, move, trash)
would touch the file's name or bytes. The only way to change it is another program, which
is the point.

### 2.4 The persistent count

The library footer (desktop `delu_shell.rs:1291`, phone `delu_mobile/shell.rs:566`,
drawer `delu_mobile/shell.rs:825`) appends `· {n} not UTF-8` while `n > 0`, in mono 11.
It is the always-visible reminder when the group is scrolled out of view. The phone
library footer has room for the same string. When `n` falls to zero the fragment goes in
the same frame as the rows.

---

## 3. The toast

**When.** Once per refused file per window session, on the first list or sync that finds
it. Concretely:

- After the first listing (`Workspace::loaded`), and after a re-list
  (`relist`) or a sync (`sync_done`) whose fresh refusal set has a path not yet announced.
- Not on every list, not on every frame, not when the user opens the row (the dialog is
  the surface there), and not again for a file that was fixed and broken again in the same
  session.
- A batch is one toast, never one per file. The names are not listed beyond one file.

**What.** The existing `design::Toast` component (`apps/delu-pad/src/design/toast.rs`),
`ToastTone::Info`, bottom centre above the dock on phones, 356 wide, `--raised`,
1 px `--rule-2`, radius 10, the one popover shadow, 8 s because it has an action.

| Part | Copy |
|---|---|
| Title | `Not UTF-8 — left untouched` |
| Description, one file | `“Draft.md” was not opened or changed.` |
| Description, several | `2 files were not opened or changed.` |
| Action | `Show` |

The Info mark, not a success check and not a red mark: the app did the right thing by
not touching the file, but it is not the writer's action and nothing was achieved. The
toast is never shown for a valid file.

**`Show`** takes the user to the group and stops there:

- Desktop and tablet: opens the sidebar if it is closed, leaves focus mode if it is on,
  scrolls the group label to the top of the list.
- Phone: goes to the library screen (`View::Default`) if a note or another page is in
  front, closes the drawer, and scrolls the notes list to the group.
- It never opens the file; it never focuses the editor.

The announcement is driven by the same snapshot the rows read, so the toast and the rows
cannot disagree.

---

## 4. Opening a refused file

The user can ask for it from the group row, or from a stale wikilink or a pane that
still holds the note's id from an older list. (The palette and search only list notes
the library could read, so a refused file is never in them.) Every path lands on the same
dialog. The note area does not change, nothing is downloaded, nothing is written.

### 4.1 The dialog

`design::Dialog`, not an alert (nothing is being confirmed): 400 wide, `--raised`,
1 px `--rule-2`, radius 10, the dialog shadow, the standard scrim. It takes the keyboard
as the confirm dialog does (`trash.rs:1173`): Esc and ✕ close it, Tab stays inside, focus
returns to where it was.

| Part | Copy and treatment |
|---|---|
| Title | `Not UTF-8 — left untouched`; 14 / 650, `--ink` |
| Description | `Delu Pad did not open this file and did not change it.`; 14 / 1.43, `--ink-2` |
| Path | The library-relative path in mono 12.5 / 1.65 on `--well`, 1 px `--rule-2`, radius 6, padding 8 10. It wraps; if a single segment is longer than the box it ends in an ellipsis and `Copy path` still has the whole value. |
| Facts | `{size} · modified {when}`, mono 11, `--ink-3`; the app's existing size and `ago` helpers. |
| Help | `A file has to be UTF-8 text to open here. Convert it to UTF-8 in another editor and it will appear in the library. Until then it stays on disk exactly as it is.` 13 / 1.42, `--ink-2` |
| Footer | `Copy path` (outline) and `Close` (primary). Copy path copies the absolute path on desktop, the relative path on the web (as `copy_path.rs` already does); the existing `Path copied` toast follows. |

No other button. There is no **Open anyway**, **Convert**, **Edit**, **Delete** or
**Rename**: the first does not exist by contract, and the rest would write.

### 4.2 What the user sees behind it

Nothing changes. The dialog is not a page: the current note, the folder page or the
library screen stays behind the scrim, and the dialog closes back to it. If the current
view is the phone library, the group is still where it was.

### 4.3 When the open note itself becomes non-UTF-8

This can happen while a note is open: a sync tool, another editor or a git checkout
replaces the bytes. `refresh_external` cannot read it
(`apps/delu-pad/src/app.rs:2909`). The note is not silently kept editable, because a save
would rewrite the file with UTF-8 and destroy the other side.

- The editor goes **read-only** (`editor/reading.rs:51`).
- The unsaved buffer, if any, is written to the note's version history first
  (`Store::keep_unsaved`, the same path as a failed save,
  `apps/delu-pad/src/app.rs:3250`), then `unsaved` is cleared. Nothing on disk changes.
- One toast, `Info`, title `Not UTF-8 — left untouched`, description `This note was
  changed outside Delu Pad and is no longer UTF-8. Editing is off; your unsaved text is
  in version history.`, action `Show file` → the dialog.
- The row in the group appears at the next list; the dialog's facts show the file.
- A save (`⌘S`, autosave, quit) is refused for this id until the file is UTF-8 again.
  The status bar shows `read only` in place of `saved` while the note is open.

This is the only case where the warning is attached to an open note, and it is a status
toast, not a banner: banners are reserved for a missing capability and sync conflicts,
and stacking a second banner would break the "never stack" rule
([DESIGN.md §7](../../DESIGN.md)).

### 4.4 When the file is fixed

The next list that reads it as UTF-8 drops it from the group and the footer count, adds
it to the library, and closes the dialog if it was open. No success toast: the row
appearing in the tree is the feedback, and the app does not toast when a file changes
outside it.

---

## 5. The sync report line

The report, in two places, plus the merge card:

**The line under the sync status.** `Status::line` gains the refused count and appends it
after the existing facts:

| State | Line |
|---|---|
| Nothing else | `synced 3 min ago · 2 not UTF-8` |
| With conflicts | `synced 3 min ago · 1 note to look at · 2 not UTF-8` |
| One file | `synced 3 min ago · 1 not UTF-8` |

The count is from the library's refusal snapshot after the sync re-lists, so a refused
file pulled by a fast-forward (which never reaches the merge) is included. `Status::Failed`
keeps its own sentence and drops the suffix: a failed sync has nothing to report about
files it did not read.

**Settings › Vault and files › Sync**, a row that exists only while the count is above
zero, after "Notes to look at":

| Part | Copy |
|---|---|
| Title | `Not UTF-8 — left untouched` |
| Description | `1 file in the library was not opened or changed.` / `2 files in the library were not opened or changed.` |
| Control | `Show` — the same action as the toast's: opens the sidebar or the library screen and scrolls to the group. |

The row title is the exact sentence, so the Settings page states the fact in full rather
than only a count.

**The sync card.** A conflict on a non-UTF-8 note is not offered a "keep this / keep the
other" choice: both actions would write. When the scan meets a conflict copy whose
original is not UTF-8, the item's card shows the same explanation and only `Got it`
(which dismisses the sync item; the copy stays on disk). The banner keeps its existing
count and words ("Both versions are kept"), which is true.

**No new banner.** The refusal is a file fact with its own rows, count, toast and card.
The one banner row the app already has is for two-device conflicts.

---

## 6. Copy table

All strings are English (the app's language, `settings::tr`'s second argument). Sentence
case, British spelling, no full stop on labels, full stops on sentences. The em dash is
the one in the owner decision, with spaces around it.

| Where | String |
|---|---|
| `NOT_UTF8_LABEL` (group label, toast title, dialog title, Settings row title) | `Not UTF-8 — left untouched` |
| `NOT_UTF8_BADGE` (desktop and drawer row) | `Not UTF-8` |
| Phone row, second line | `Not UTF-8 — left untouched` |
| Footer fragment | `{n} not UTF-8` |
| Toast, one | `“{name}” was not opened or changed.` |
| Toast, several | `{n} files were not opened or changed.` |
| Toast action | `Show` |
| Dialog description | `Delu Pad did not open this file and did not change it.` |
| Dialog facts | `{size} · modified {when}` |
| Dialog help | `A file has to be UTF-8 text to open here. Convert it to UTF-8 in another editor and it will appear in the library. Until then it stays on disk exactly as it is.` |
| Dialog buttons | `Copy path`, `Close` |
| Settings row description, one | `1 file in the library was not opened or changed.` |
| Settings row description, several | `{n} files in the library were not opened or changed.` |
| Settings row button | `Show` |
| Sync line suffix | `· {n} not UTF-8` |
| Open-note toast description | `This note was changed outside Delu Pad and is no longer UTF-8. Editing is off; your unsaved text is in version history.` |
| Open-note toast action | `Show file` |
| Sync card, refused | `This file is not UTF-8. Delu Pad left it untouched; the other device's version is beside it as a copy.` |

`{name}` is the file's name (not the path). Curly quotes around a name follow the app's
existing “{name}” pattern. The copy never says "error", "damaged" or "corrupt": the file
is intact and in a different encoding, not broken.

---

## 7. Motion, focus, accessibility

- **Motion.** None of its own. The rows appear in the list's normal rebuild, the toast
  and dialog use the component's existing 240 ms entry, and nothing moves at rest.
  Respect reduced motion through the existing components.
- **Focus.** The dialog traps focus and returns it (the confirm pattern). The rows take
  the standard focus ring and Enter. `Show` moves focus with the scroll only as far as
  the list does; it does not steal the caret from the editor.
- **Screen reader.** The group label, the badge and the phone second line are text, so
  they are read. The row's accessible sentence is `Essays/Draft.md, not UTF-8, left
  untouched`; the dialog is ordinary text. The web build is still one canvas (§12's known
  limit), and nothing here claims more.
- **Contrast.** All pairs are existing tokens and clear 4.5:1, measured in §2.2.

---

## 8. Code plan

The plan keeps every surface on one source of truth: the refusal set in `delu-doc`'s
`Store`. The app never re-reads a file to paint a row, and the core never writes, decodes
or adds a dependency.

### 8.1 `delu-doc`: the refused set and the accessor

**New module** `crates/delu-doc/src/not_utf8.rs` (declared in
`crates/delu-doc/src/lib.rs`, after `pub mod natural;`):

```rust
/// A file the library refused to read because its bytes are not UTF-8.
/// It is never decoded and never written (note-envelope §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotUtf8File {
    /// The library id, when the index has one; the path id otherwise.
    pub id: String,
    /// The top-level folder key; the window fills it, empty from a lone `Store`.
    pub top: String,
    /// The path relative to the top-level folder, `/`-separated.
    pub rel: String,
    /// The file's name, for copy and the row.
    pub name: String,
    /// The file itself.
    pub path: PathBuf,
    /// Its size in bytes at the refused read.
    pub bytes: u64,
    /// Last modified, Unix seconds; 0 when unknown.
    pub modified: u64,
}

/// The one sentence every surface uses.
pub const NOT_UTF8_LABEL: &str = "Not UTF-8 — left untouched";
/// The compact row badge.
pub const NOT_UTF8_BADGE: &str = "Not UTF-8";

/// The typed read error: the file's bytes are not UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotUtf8;
impl std::fmt::Display for NotUtf8 { /* "not valid UTF-8" */ }
impl std::error::Error for NotUtf8 {}
```

`delu-doc` has no error enum of its own (it uses `anyhow`); this unit error is
downcastable from `anyhow::Error` without a new dependency.

**`Store` state** (`crates/delu-doc/src/store.rs`, fields beside `parsed` at `:515`):

```rust
/// Files the last list refused as non-UTF-8, by `rel`, with the stamp they were read at.
/// Bounded by the files in the library; cleared as they go or become UTF-8.
not_utf8: HashMap<String, (Option<(web_time::SystemTime, u64)>, NotUtf8File)>,
/// `not_utf8` sorted by path, the accessor's slice.
not_utf8_list: Vec<NotUtf8File>,
```

No timer, no walker, no thread: the set is filled by the list's existing read attempt.
The stamp is the same `(modified, len)` the parse cache uses, so an unchanged refused file
is not read again on every list.

**Recording points.** Replace the two silent skips:

- `crates/delu-doc/src/store.rs:4953` (`list_with`):
  ```rust
  let text = match crate::vfs::read_to_string(&p) {
      Ok(t) => t,
      Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
          self.note_not_utf8(&id, &m.rel, stamp, md.as_ref());
          continue;
      }
      Err(_) => continue, // an I/O problem, not an encoding one
  };
  ```
  Before the read, and only when `stamp.is_some()`, if `not_utf8` already holds this
  `rel` at the same stamp, `continue` without reading. After a successful read,
  `self.clear_not_utf8(&m.rel)`: the file was fixed.
- `crates/delu-doc/src/store.rs:4052` (`list_flat`): the same, with
  `rel = p.strip_prefix(&self.top_dir)` and the old layout's id.
- Prune after the walk, beside the parse-cache prune at `:5031`:
  `self.not_utf8.retain(|rel, _| keys.contains(rel));` (and the same in `list_flat`).
  A refusal never outlives the file at that path.
- `Store::mark_not_utf8(&mut self, id: &str) -> Option<NotUtf8File>` for an open that
  failed outside the list (the race in §4.3): the id's `Meta` gives `rel`, `name` and the
  path; `metadata` gives the stamp. It records and returns the record. No read: the open
  already read the bytes.

Rebuilding `not_utf8_list` means sorting the map's values; it happens only when a value
is added, removed or its stamp/metadata changed, not per list when nothing moved.

**Read errors.** `read_doc_text` (`crates/delu-doc/src/store.rs:5350`) maps
`ErrorKind::InvalidData` to `NotUtf8` before the `anyhow` conversion; every caller
(`load` `:5374`, `load_for_edit`, `refresh_external` `:5395`) propagates it. `MarkdownLoad::run`
(`crates/delu-doc/src/store.rs:830`) does the same for the off-thread path. The generic
I/O and `NOT_DOWNLOADED` paths stay as they are.

**Accessors** (`impl Store`):

```rust
/// The files the last list (or an open) refused as non-UTF-8, sorted by path.
/// Empty when there are none. Never tries to read or decode them again.
pub fn not_utf8(&self) -> &[NotUtf8File];
/// The refusal for a note id, for the pre-open check.
pub fn not_utf8_for(&self, id: &str) -> Option<&NotUtf8File>;
```

No generation counter is needed: the window copies the slice into its own snapshot after
every `list` (`Workspace::refresh_refusals`), so the rows, footer and toast read one
immutable value per frame.

**WASM and the plain-store rule.** The module uses only `Path`, `PathBuf` and the bytes
the vault already read: no `std::time::SystemTime::now`, no threads, no new I/O, no
randomness. It builds for `wasm32-unknown-unknown` like every core crate.

### 8.2 `delu-pad`: the window's snapshot

`apps/delu-pad/src/shared_store.rs` gains the tagging read (the same pattern as
`replace_entries`, `:704`):

```rust
/// Every top-level folder's refused files, tagged with `top`.
pub fn not_utf8(&self) -> Vec<NotUtf8File>;
```

It iterates `tops.folders`, reads each store's `not_utf8()`, sets `top`, and returns the
list. The call happens only after a list or an open, never per frame:

- `Workspace` fields (`apps/delu-pad/src/app.rs`, beside `warnings` at `:525`):
  ```rust
  /// The refused files as of the last list, shared by every surface.
  refused: Vec<delu_doc::not_utf8::NotUtf8File>,
  /// Files already announced in a toast, once per session (the path is unique across tops).
  announced_not_utf8: std::collections::HashSet<std::path::PathBuf>,
  /// The dialog's file, by path.
  refused_dialog: Option<std::path::PathBuf>,
  refused_focus: FocusHandle,
  ```
- `Workspace::refresh_refusals(&mut self, cx)`:
  `self.refused = self.store.not_utf8();` then `self.announce_not_utf8(cx)`.
- Call it after every `entries.set(...)` that can change the library: `loaded`
  (`app.rs:1491`), the `relist` completion (`app.rs:1600`), `sync_done`
  (`delu_sync/native.rs:488`), and after `mark_not_utf8` in the open path. `show_warnings`
  (`app.rs:1453`) is the one place the window already reports library problems; the
  first announcement can ride there, but the list calls are the reliable hooks.

### 8.3 The rows

**`apps/delu-pad/src/sidebar_model.rs`**

- Extend the pure `Layout` (`:87`): a `refused: usize` field, `Item::RefusedLabel` and
  `Item::Refused(usize)`, placed **after the tree and before the "Linked here" label**:
  ```
  tree, refused_label, refused, linked_label, linked, show_all, pad
  ```
  `len` (`:118`), `at` (`:131`), and the two layout tests (`:257`, `:277`) get the
  fourth argument; `refused_label()` returns `tree` for the toast's scroll; a new test pins the order for `Layout::new(3, 2, true, 2)`.
- The window builds the layout per frame with
  `Layout::new(tree.len(), linked_n, show_all.is_some(), self.refused.len())`
  (`delu_shell.rs:1153`). The tree rows themselves are unchanged, so `build_tree_rows`
  (`:213`) does not touch refused files.
- `RowsKey` (`:42`) is unchanged: the list is rebuilt from the window's snapshot and its
  length moves with the refusal count.

**`apps/delu-pad/src/delu_shell.rs`**

- `Item::RefusedLabel` renders in the same 29 px label slot and baseline as the in-list
  "Linked here" label (`delu_shell.rs:1202`): `NOT_UTF8_LABEL` at 12/600 `--ink-3`, the
  count at the right in mono 11 `--ink-3`.
- `Item::Refused(k)` indexes `w.refused` and renders through `shell_row`
  (`delu_shell.rs:455`) with a new `refused: Option<&NotUtf8File>` argument:
  - title = the `rel` path, `font_family(MONO_FONT)`, `text_size(12.)`, `--ink-2`;
  - a right-aligned `NOT_UTF8_BADGE` in mono 11/500 `--ink-2` instead of the count;
  - no hover buttons (`shell_row_buttons`, `:617`, is skipped: `key != "doc"` already
    does this, and the refused branch is explicit for the right click);
  - the right-click handler (`:597`) returns early for `key == "refused"`;
  - the click handler captures the record's `path` when the row is built and calls
    `w.open_refused(&path, window, cx)` before `w.open`.
- The footer (`:1291`) appends `· {n} not UTF-8` when `w.refused` is not empty, the
  fragment in `--ink-2`.

**`apps/delu-pad/src/delu_mobile/shell.rs`**

- `touch_row` (`:149`) gains a `refused: bool`:
  - phone (`two == true`): the second line is `NOT_UTF8_LABEL` in mono 11.5/500
    `--ink-2`, not the usual `--ink-3`; no right badge;
  - tablet/drawer: a right-aligned `NOT_UTF8_BADGE` in mono 11.5/500 `--ink-2`;
  - the click branch for `key == "refused"` calls `w.open_refused(&f.path, …)`;
  - no menu and no long-press row (the id is not an entry, so `row_has_menu` already
    returns false; the right-click branch is guarded too).
- `touch_list` (`:345`), after the notes loop (`:406`): if `self.refused` is not empty,
  add a label row (`touch_label`'s style, `:470`, with `NOT_UTF8_LABEL` and the count)
  then one row per refusal. This is shared by the phone library (`mobile_library`, `:485`)
  and the drawer (`render_touch_sidebar`, `:657`).
- The phone footer (`:566`) and the drawer footer (`:825`) append `· {n} not UTF-8`.

### 8.4 The toast and the snapshot

- `Workspace::announce_not_utf8(&mut self, cx)`:
  - `new = self.refused.iter().filter(|f| !self.announced_not_utf8.contains(&f.path))`;
  - if empty, return; insert every new path first, so a re-entrant call cannot double-toast;
  - build one `Toast::new(ToastKind::Info, NOT_UTF8_LABEL)` with the description from
    §6 and `.action("Show", …)`. The action captures `cx.entity()` and the first path, then
    `me.update(cx, |w, cx| w.show_refused_group(&first, window, cx))`;
  - `self.show_toast_with(t, cx)` (`app.rs:2577`).
- `Workspace::show_refused_group(&mut self, path: &Path, window, cx)`:
  desktop and tablet: `self.set_sidebar(true, cx)`; if `focus_mode.on()` then
  `self.leave_focus(window, cx)`; `self.sidebar_model.scroll.scroll_to_item(index,
  ScrollStrategy::Top)` where `index` is `Layout::refused_label()` (the label's slot).
  Phone (Compact): `self.view = View::Default; self.mobile.drawer = false;
  self.list_scroll.scroll_to_bottom();` (the group is the last thing before the footer).
  No note opens.
- Hook it after `refresh_refusals` in `loaded`, `relist` and `sync_done`. A second call
  with the same set is a no-op.

### 8.5 The dialog and the open path

- `Workspace::open_refused(&mut self, path: &Path, window, cx)`: sets
  `self.refused_dialog = Some(path.to_owned())`, focuses `self.refused_focus`, notifies.
  `close_refused` clears it.
- `render_refused_dialog(&self, cx)` (`app.rs`): finds the record in `self.refused` by
  path; returns `None` when it is gone (the file became UTF-8). Builds
  `design::dialog::scrim().child(Dialog::new("refused-dialog") ...)` with the copy in §6,
  the mono path well, the facts line and the two buttons. `Copy path` copies
  `f.path` (native) / `f.rel` (web) through the same clipboard code as
  `copy_path.rs:51`, and shows the existing `Path copied` toast.
- `render_root`: `let refused_dlg = self.render_refused_dialog(cx);` and
  `.children(refused_dlg)` beside `.children(sync_dlg)` (`app.rs:3854` and the
  `render_root` children, `:4450`).
- Esc/focus: `refused_focus` synced in `render` beside `sync_confirm_focus`
  (`app.rs:3528`); the dialog uses `crate::design::focus::trap` with a `DialogFocus`
  like `render_confirm` (`trash.rs:1173`). Esc closes it before the page's own Esc.
- `try_open` (`app.rs:1830`), before the load:
  ```rust
  let top = self.store.top_of(id);
  if let Some(f) = self.refused.iter().find(|f| f.id == id && Some(&f.top) == top.as_ref()) {
      let path = f.path.clone();
      self.open_refused(&path, window, cx);
      return false;
  }
  ```
  and the error branch (`app.rs:1928`):
  ```rust
  Err(e) if e.downcast_ref::<delu_doc::not_utf8::NotUtf8>().is_some() => {
      // store.mark_not_utf8 + refresh, no read; the dialog opens on the record's path
      if let Some(f) = self.mark_refused(id, cx) {
          self.open_refused(&f.path, window, cx);
      }
      cx.notify();
      return false;
  }
  ```
  The generic "Opening the document failed" toast stays for every other error.
- `refresh_external` (`app.rs:2909`): match the typed `NotUtf8` before the catch-all:
  `open_note_refused(&id, cx)` (below) and return `false`. `open_note_refused`:
  1. `store.with(Some(&id), |s| s.mark_not_utf8(&id))`, push into `self.refused`;
  2. if `self.unsaved`, `store.with(Some(&id), |s| s.keep_unsaved(&id, &doc))` with the
     editor's document (the `resolve_save_failed` pattern, `app.rs:3250`), then
     `self.unsaved = false`;
  3. `editor.update(cx, |e, cx| e.set_read_only(true, cx))`;
  4. the open-note toast from §6, action `Show file` → `open_refused`;
  5. `self.announced_not_utf8.insert(path.clone())` for the record's path, so the
     startup toast is not repeated for it.
- `flush` and the autosave path: return early when the current id is in `self.refused`.
  The editor is already read-only, but the quit/open flush must not write either.

### 8.6 Sync

- `delu_sync/model.rs:42`: `Status::line(now, last_sync, needs_look, not_utf8)` appends
  `· {n} not UTF-8` after the existing facts (`1` takes `not UTF-8`; no plural change).
  The `Failed` arm returns before it. The unit test at `:143` gains the fourth argument
  and cases for 1, 2 and with conflicts.
- `delu_sync/ui.rs:206`: pass `self.refused.len()`.
- `delu_sync/ui.rs:514` (after "Notes to look at"): the Settings row from §5, with a
  `sync-refused-show` button that calls `show_refused_group` on the first refused path.
  The row is skipped when the count is zero.
- `delu_sync/native.rs:488` (`sync_done`, `Ok(report)`): after the status and before the
  rescan, if `report.pulled != Pulled::Nothing` re-list
  (`self.entries.set(self.store.list()); self.sort();`) and `refresh_refusals(cx)`.
  A fast-forward that pulled a refused file is then counted and announced. The rescan
  and open refresh stay in their order.
- `delu_sync/scan.rs:40`: when a conflict copy's original exists, decide its kind by
  reading the original (capped at `MAX_NOTE_BYTES`, `:11`):
  `ItemKind::NotUtf8 { copy: rel }` when `read_to_string` fails, else `Copy { copy }`.
- `delu_sync/model.rs:85`: `ItemKind::NotUtf8 { copy: String }`.
- `delu_sync/native.rs:722` (`load_view`): the arm returns empty panes and no error; the
  card explains. `:773` (`apply_choice`): the arm returns `Ok(Applied::Ignored)` for
  every choice, so the `Both`/Got it path dismisses the item and no bytes are written.
  The merge dialog (`ui.rs:292`, the `(kind, labels)` match) maps it to the "kept" shape
  (no panes) and the copy from §6.
- The banner (`ui.rs:246`) is unchanged.

### 8.7 Files, in order

| # | File | Change |
|---|---|---|
| 1 | `crates/delu-doc/src/not_utf8.rs` (new) | `NotUtf8File`, `NotUtf8`, the two constants |
| 2 | `crates/delu-doc/src/lib.rs` | `pub mod not_utf8;` |
| 3 | `crates/delu-doc/src/store.rs:515` | the `not_utf8` map and sorted list |
| 4 | `crates/delu-doc/src/store.rs:4953`, `:4052` | record a refused read, skip the re-read, clear on success, prune |
| 5 | `crates/delu-doc/src/store.rs:5350`, `:830` | the typed `NotUtf8` error |
| 6 | `crates/delu-doc/src/store.rs`, `impl Store` | `not_utf8`, `not_utf8_for`, `mark_not_utf8` |
| 7 | `apps/delu-pad/src/shared_store.rs:704` | `not_utf8()` tagging the tops |
| 8 | `apps/delu-pad/src/sidebar_model.rs:87` | `Layout` refused items |
| 9 | `apps/delu-pad/src/delu_shell.rs:455`, `:1153`, `:1202`, `:1291` | group label, refused row, footer |
| 10 | `apps/delu-pad/src/delu_mobile/shell.rs:149`, `:345`, `:566`, `:825` | phone and drawer rows, footer |
| 11 | `apps/delu-pad/src/app.rs:525` | the snapshot, the announced set, the dialog state, focus |
| 12 | `apps/delu-pad/src/app.rs:1453`, `:1491`, `:1575`, `:1928`, `:2909` | refresh, announce, open, read-only |
| 13 | `apps/delu-pad/src/app.rs:3854`, `:4450` | the dialog in the root |
| 14 | `apps/delu-pad/src/delu_sync/model.rs:42`, `ui.rs:206`, `ui.rs:514`, `native.rs:488` | the line, the Settings row, the re-list |
| 15 | `apps/delu-pad/src/delu_sync/scan.rs:40`, `model.rs:85`, `native.rs:722`, `ui.rs:292` | the refused merge card |
| 16 | docs | this file, and the link from `note-envelope §8.1` |

No new dependency. No `delu-git` change: its refusal path and its byte test already
exist.

### 8.8 Tests

Scoped only, as `AGENTS.md` requires; no workspace-wide run.

**`crates/delu-doc/tests/not_utf8.rs` (new)**, using `Store::open_at` (the
`bom_matrix.rs` `Lib` pattern):

| Test | Proves |
|---|---|
| `a_utf16_note_is_left_out_of_the_list_and_reported` | `list` returns the valid notes; `not_utf8()` has the file with id, rel, name, size and a `modified` stamp; the bytes are unchanged |
| `the_read_error_is_the_typed_not_utf8` | `load(id)` on an indexed note that became UTF-16 returns `Err(NotUtf8)`; a missing file still returns its I/O error |
| `a_utf8_bom_and_a_mid_file_fe_ff_are_not_refused` | valid UTF-8 edge cases stay in the library |
| `the_refusal_clears_when_the_file_becomes_utf8` | after a rewrite and a `list`, it leaves `not_utf8()`, enters `entries`, and the cached stamp no longer skips the read |
| `an_unchanged_refused_file_is_read_once` | two lists read it once (`DOC_READS`); a touched file is read again |
| `mark_not_utf8_reports_an_open_that_failed` | the index-driven record has the right rel/name/path and no read |
| `nothing_writes_a_refused_file` | bytes and mode are identical through list, open attempt and mark |
| `a_binary_attachment_is_not_in_the_group` | a `.png` (not in `LIBRARY_FILES`) is not listed; a binary named `.md` is refused |

**`apps/delu-pad/src/sidebar_model.rs`** (unit): `layout_places_the_refused_group_before_linked`
with `Layout::new(3, 2, true, 2)`.

**`apps/delu-pad/src/delu_sync/model.rs`** (unit): the line with 1 and 2 refused files,
and with a conflict; `Failed` drops the suffix.

**`apps/delu-pad/src/delu_sync/scan.rs`** (unit): a conflict copy beside a UTF-16
original gives `ItemKind::NotUtf8 { copy }`, not `Copy`.

**`apps/delu-pad/src/delu_sync/native.rs`** (unit): `apply_choice` on a `NotUtf8` item
returns `Ignored` for `This`, `Other` and `Both`, and the original bytes are unchanged.

**`apps/delu-pad/src/app/render_tests.rs`** (real GPUI test platform, the
`open_files`/`open_files_with` harness at `:696`):

| Test | Proves |
|---|---|
| `a_refused_file_is_badged_and_opens_the_explanation` | after a list with a UTF-16 file, `w.refused` has it; the desktop sidebar and the phone library draw without a GPUI debug assert; `open_refused` sets the dialog; the editor's `current` is unchanged; the bytes are unchanged |
| `the_notice_is_shown_once_per_file` | `toast::titles` has one `NOT_UTF8_LABEL` after the first list and still one after a second list; a second refused file makes a second toast |
| `try_open_on_a_refused_note_does_not_open_it` | `try_open` returns false, the dialog is set and `current` stays as it was |
| `an_open_note_that_turns_utf16_goes_read_only` | `refresh_external` marks the editor read-only, clears `unsaved`, keeps the buffer as a version and does not write the file; `flush` leaves the bytes alone |
| `the_phone_row_says_the_whole_sentence` | at 390 the row's second line is `NOT_UTF8_LABEL`; at 820 with the drawer open the badge is `NOT_UTF8_BADGE` |

The copy constants are asserted directly, so the four surfaces cannot drift:
`assert_eq!(delu_doc::not_utf8::NOT_UTF8_LABEL, "Not UTF-8 — left untouched")` in the
core test and the render test.

Run, on the implementation branch:

```sh
cargo test -p delu-doc --test not_utf8
cargo test -p delu-pad --bin delu-pad --features devtools app::render_tests
cargo test -p delu-pad --bin delu-pad delu_sync::
cargo clippy -p delu-doc --all-targets -- -D warnings
cargo clippy -p delu-pad --all-targets -- -D warnings
cargo xtask core-wasm build
```

The visual check is the web build in the Orca browser: the desktop sidebar, the phone
library at 390 and the tablet drawer at 820, light and dark. The native build is only
compiled.

---

## 9. Budgets and the five articles

| Article | This change |
|---|---|
| 1. Memory | One small record per refused file (path, name, id, two numbers), bounded by the number of such files and dropped when they go. The window's snapshot is a `Vec` of the same records, replaced only after a list or an open, never per frame. No dependency. |
| 2. Power | No timer, no poll, no animation. The announcement rides the list and sync events the app already has. The rows are static text in the existing virtual list. |
| 3. Tokens | No AI path. The file is never in `entries`, so the reader, search, the graph and the AI never see it. |
| 4. Latency | The list already attempted the read; the only addition is a map lookup and, for an unchanged refused file, a skipped re-read. The rows add no per-frame work beyond a slice length. |
| 5. AI rule | Untouched: no model output, no note text. |
| 6. Privacy | The file's bytes never leave the device; the path is shown on screen and copied only by the user. Nothing is logged, and the dialog contains no note text (there is none readable). |

The only deliberate cost is one `NotUtf8File` clone into the window's snapshot after a
list; at most a handful of refused files exist in a real library, and a library with
thousands is a broken library, not a normal one.

---

## 10. Owner decisions

All five were decided by the owner on 5 Dec 2026. They are binding for the
implementation; the notes below keep the reasoning of each.

1. **The exact sentence on a 28 px row: Decided — the compact badge.** The desktop and
   drawer row carry `Not UTF-8` in the slot a count uses; the full sentence
   `Not UTF-8 — left untouched` is the row's tooltip, the group label, the toast title
   and the dialog title. The 29 px uniform list is not broken for a per-row sentence.
2. **Refusals in every listed format: Decided — the same warning.** The read boundary is
   the same, so a non-UTF-8 `.xml` (DocxXML) and any other file the library lists get the
   row, the toast, the dialog and the sync line. No extension filter.
3. **The group on a folder page: Decided — yes.** A folder's page shows the group for the
   refused files that live directly in it (the top-level folder's page, those at its top
   level), above its list or grid, so a folder with nothing else still says why it is
   empty. The library tree keeps its own group as designed.
4. **The dialog's `Copy path`: Decided — keep it.** The dialog has `Copy path` (outline)
   and `Close` (primary); it copies the absolute path on desktop, the relative one on the
   web, with the existing `Path copied` toast. Nothing else that could write.
5. **The read-only open-note case: Decided — read-only, with the warning.** The note
   keeps the text on screen, is never saved or overwritten while the file is not UTF-8,
   its unsaved buffer goes to version history, and the status bar says `read only`. The
   warning is the §4.3 status toast plus that line; §4.3's "no new banner" stands
   (DESIGN.md §7 forbids stacking banners), and the toast is raised again, with the
   reason, if editing is attempted while locked.

The implementation follows this document, with these answers applied; where the plan's
file names or signatures changed to fit the code (`app/non_utf8.rs`, a shared
`DialogFocus`, the editor's `locked` flag), the behaviour is the one described here.
