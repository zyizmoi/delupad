# A note is named by its folder and its id

Status: 25 December 2026. Slices 1 to 6 are built, and the two link rules of slice 7. Moving a note
beside its namesake and the clean-up are not.

Two folders in the sidebar can each hold a "Note 00.md". Today Delupad mixes the two up. It must
open the one you clicked, and save what you type into that file only.

## The fault

- A file that Delupad finds gets its id from its path inside its folder (`meta::path_id`). So
  "Note 00.md" has the same id in every folder. So has a subfolder "Daily/".
- Inside one folder that is right: two devices that find the same file agree on its id.
- Above the folders the app passes the id alone. `TopFolders::owner` then guesses the folder:
  before a full listing the first folder with that id, after one the last. The guess can change
  while the note is open.
- An editor save compares the file with the text it opened. A folder that never opened the note has
  no such text, so the check is skipped and the other file is written over.

`TopFolders::rekey` was meant to prevent this. It gives new random ids to a folder's notes when the
folder opens, but it runs before a new folder has been listed, so it finds nothing to change.

## The design

One type names a note, or a subfolder, everywhere above a single library:

```rust
pub struct EntryKey { folder: FolderKey, id: EntryId }
```

- It lives in `delu-doc`. Its fields are private. It comes from a row (`Entry::key()`) or from a
  call that made or moved a note. It does not turn into a `&str` by itself.
- `TopFolders` and `SharedStore` take `&EntryKey`. They have no call that takes a bare id, so a
  forgotten place does not compile.
- `Store` is one folder and keeps taking a bare id. Ids are unique there.
- The sidebar row of a folder itself is not a note: `Row::Folder(FolderKey)` or `Row::Entry(EntryKey)`,
  in place of an id with a prefix.
- **Files on disk do not change.** The ids, `.delu/`, History, Trash and the last-opened times are
  already kept in each folder. An id stays a function of the path alone.
- One file seen through two nested folders is still two keys. `same_file` compares the paths, as today.

An editor save must also have the text it opened. Without it the save is refused with the normal
"Could not save" choices. This guards against any fault of this kind that is left.

A rename or an earlier visit can leave opened text in the second folder too. So slice 1 also has the
app remember which folder each open note was read from, and refuse a save, restore or re-read that
would go to another. Slice 2 replaces that memory: each window keeps the folder of the row that
was clicked, and its calls by id go there. When the `delu` command moves the open note, the window
follows it once its folder has it no longer and exactly one other does. Saves go on only if the file
there is the text that was opened; otherwise they are refused.

Slice 2 is in as behaviour, not yet as types. `current` and `SharedStore` still take an id, so a
forgotten place still compiles. Moving them to `&EntryKey` needs a compiler and comes with
slice 7.

### The other choice: make the ids unique

Run `rekey` after every listing, so that no two open folders share an id. The app would hardly change.
It is not the right fix:

- The id would depend on which folders are open and in what order. Two devices would give one file
  two ids, which is what `path_id` exists to prevent.
- History, Trash and the last-opened time are kept by id. A new id leaves the note's History behind.
- It writes to a library only because another folder was opened beside it.
- Nothing stops the next bare id.

## Where only an id is written

Two places outside the app's memory hold a bare id. They stay readable.

- **`delu://` links.** They can already name the folder (`top`), but opening one ignores it. Use it,
  and always write it.
- **A mention of a note in another folder** (`doc-id`). The file format stays.

The rule for an id without a folder: the folder of the note that holds the link, first; else the
only match. If several match, open none and say so, naming the folders. If the same message can let the
person choose one, it does; no screen is added for it. The `delu` command already refuses a name that
fits several notes.

## Moving a note beside its namesake

Not built: the move stays refused until it has a design of its own.

Today the move is refused: "That folder already has a page with this ID". A move a person asks for
must not be refused:

- The file gets a free name, as in the Finder, and the note a new id in its new folder.
- All that is kept under the old id goes with it: History, comments and their answers, and the links
  to it from other notes.
- The steps keep the order `across.rs` has today: the copy in the target is whole, with its History,
  before the source lets go. If the app stops halfway, the note and its History are together in one of
  the two folders, at worst in both.
- Undo of the move gives the old name and the old id back.

## Slices

Each lands alone. The first two stop the loss.

| | What | Tests, each failing without it |
|---|---|---|
| 1 | **No blind save.** An editor save with no opened text for the id is refused. | `delu-doc`: two folders with a Note 00.md, open one, save through the other: refused, both files unchanged. A new note, a second window and a reopened note still save. |
| 2 | **The open note knows its folder.** `EntryKey`; `current`, open, load, save, autosave, outside changes, undo and the close of a note use it. Sidebar rows, Today, Pinned, search and the switcher pass the row's key. Only the clicked row is marked. | Click the second note, type, read both files: only the second changed. The same for the first. Click from one straight to the other. Type, open a second window, type on. Type, move an unrelated note between folders, type on. Restore a version, type on. |
| 3 | **Places and the tree.** Back and forward, the note open at start, `expanded`, the tree's parents, the selection, web addresses. | Back returns to the right one of two. A restart opens the one read last. Two "Daily" folders each show their own notes and unfold alone. |
| 4 | **Everything done to a note.** Rename, move, pin, duplicate, delete, Trash, History, share, copy path. `TrashEntry` gets its folder. | Delete, rename, restore and share the second: the first is untouched. History shows the second's versions. Both in Trash: restore one, delete the other for good. |
| 5 | **Comments and AI reads.** The reader takes folder, path and text from the key, not from the first row. | With a mock: a check on the second sends the second's text and no word from the other folder. Its comment lands in the second folder. |
| 6 | **The command line.** `find_entry`, `find_linked` and all that follows return a key. A bare id in two folders is `ambiguous`. | `delu` reads, edits, pins and trashes "B/Note 00.md": A's file is unchanged. |
| 7 | **Links, moves, and the clean-up.** The two rules above; then delete what is unused. | A `delu://` link opens the folder it names. An id in two folders opens none. A move beside a namesake keeps both files, and its History, comments and links follow; Undo gives the old name and id back; a stop after each step leaves the note and its History together. A folder copied whole keeps its ids and History. |

Slice 2 is the largest. While it is in progress, the calls not yet moved keep taking an id, but they
are private to the old path and go in slice 7. Slices 3 to 6 can land in any order.

## What goes

- `TopFolders::owner` (the map and the lookup), `store_of`, `forget_owners`, `SharedStore::moved_across`,
  `top_of(id)` and `trash_top(id)`.
- `SharedStore`'s memory of each window's folder per id (`chosen`, `choose`, `follow_across`).
- `rekey`. The new library id for a folder copied whole (`renew_library_id`) stays. Ids that `rekey`
  already changed stay as they are.
- The checks that compare an id and then the folder by hand (`app.rs`, `non_utf8.rs`, `sidebar.rs`,
  `undo_kept.rs`), and the first-row searches by id.
- The claim in `across.rs` and `local_files.rs` that an id is unique across folders.
