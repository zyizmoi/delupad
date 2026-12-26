# Design: sync is told which note a file is

Status: design, not built. Start: e93cc491e. Delete this file when it is built; what lasts goes into [sync-protocol.md](sync-protocol.md) section 4. Line numbers are those of e93cc491e.

## Decision

The direction holds. The note store knows which note a file is, and the engine asks it. `own_notes` and everything that counts shared lines is deleted. Three things the brief did not expect:

1. **The store's id can change under a note that stays where it is.** So an id proves a move, and only a move. At the same path the path decides.
2. **In two cases the store gives a note's id to another file.** They have to be marked in the answer (section 1, rows 7 and 8).
3. **A cut round no longer needs its own record of which note it was writing.** The id says it.

**Equal bytes at a new path are not a move**, even with the old path empty. Two notes from one template have equal bytes, so this is the second high of review 2 again. Without the rule a move the host does not know is a delete and a new file: no text is lost, and an edit made elsewhere brings the old name back. Equal bytes stay in one place, the mass-delete guard (engine.rs:905), which only counts.

## 1. What the store can promise

"Run" means checked on 27 December 2026 with a throwaway test in `store.rs` on this Mac's disk, opening the library afresh each time, as a round does. The rest is read.

| # | Case | The store's answer | Where |
|---|---|---|---|
| 1 | Renamed or moved in the app | Same id. Run | `relocate`, store.rs:5571 |
| 2 | Renamed by another app, also with Delupad closed | Same id, by the file's number and birth time. Run, for a note the app had only found and never edited | store.rs:6403-6439, file_ids.rs:37 |
| 3 | Moved aside by another app and a new file put at the old name, before the store looks | The id stays at the **path**: the new file has it, the moved one is new. Run | store.rs:6417 |
| 4 | The same, done in the app; or another app does it after the store saw the move | The moved note keeps its id, the new file gets another. Run for the second | store.rs:6492-6513, 8123 |
| 5 | Deleted, and a new file of the same name | Made in the app: a new id (store.rs:8123). Found on the disk: the old id again. Run | store.rs:6507, `revive` 6980 |
| 6 | A copy; a file restored from a backup | At a new path a new id. At its old path the id of that path | store.rs:6507 |
| 7 | A note found at "t", renamed "tt" in the app, deleted; then another app makes "t" | **The deleted note's id, on another file.** Run | store.rs:6494 (the Trash is not asked, on purpose) |
| 8 | Git sync brought a delete and a new file that share half their lines | **The deleted note's id, on another file**, by a guess of the same kind | sync_removed.rs:76, store.rs:9054-9072 |
| 9 | Two devices find one file | The same id, made from the path | meta.rs:1846 |
| 10 | Another device's record for the same path arrives | **The id at the path can change** to the older of the two | meta.rs:558-600 |
| 11 | Two entries with one id | One gets a new id; the answer never holds an id twice | store.rs:4082-4087 |
| 12 | A disk that numbers no files (the web build) | Outside renames are not known | file_ids.rs:126 |
| 13 | Pictures, files that are no notes, notes the app does not list | No id | store.rs:6303 |

**Is it fresh?** Yes, if the store lists the folder when it is asked. A round already opens a `Store` of its own (dsync.rs:1885). `list` walks the folder, takes the library lock, reads what other copies wrote, and walks again if anything moved meanwhile (store.rs:6356-6372). A rename made a second ago, or with the app closed, is in the answer. The index as opened, without a listing, is not enough.

## 2. The port

One method on `HistoryHook` (engine.rs:220). It is the trait `AppHistory` implements, which holds the store and is already told of renames (`after_rename`).

```rust
/// Which note each file is, as the host knows it: path to an id that stays with the note
/// when it is renamed. The ids mean nothing to the engine and never leave this device.
/// `None`: this host does not know, and a path is its note.
fn note_ids(&mut self) -> Result<Option<BTreeMap<String, String>>, String> { Ok(None) }
```

- **App:** `Store::note_ids()` lists the folder without reading notes (`list_with(None, false)`) and gives path to id. A folder that is no library answers `None`. A store that will not open is an error and the round ends there, before anything is sent: read as "unknown", every rename would go out as a delete.
- **The two marked cases.** Row 7: an id that is also in the Trash is given with a mark after it (`<id>'`), so it is not the deleted note's. Row 8: the pass after a git sync notes each id it paired by text, with a count, in `.delu/library/local/<device>/paired.json` (never synced), and the answer has the count after the id. That file is written by this pass only. After a **Delu Sync** round the pass no longer pairs by text at all: the engine has said what was renamed, so what it removed was deleted.
- **Tests:** `MemoryVault` numbers its files. A new file gets the next number, a write keeps it, a rename carries it. `RecordingHistory` answers from it.
- **Other hosts:** none run the engine today. One that does nothing gets the path rule.

### The tie

`SyncState` gets `known: BTreeMap<NoteId, String>`: for each note of the last synced list, the host's id for it, under the first id of the note's set. One host id per note, the newest. It is keyed by note and not by path, so no respelling touches it.

It is in the same record as the last synced list, saved in the same write, and cannot be lost alone. If the record is lost, or the folder is another one (`FolderMark`, engine.rs:321), there is no last synced list either, and the device joins as new, as today. A tie whose note has left the list is dropped at the save.

The host's id is not sent. Two devices can have different ids for one note (rows 9 and 10), and `NoteId` already does that work.

### When it is asked

1. **After the scan**, only if there is something to tell: a file that is not as last synced, a synced file that is gone, or a synced note with no tie. A note the host has no id for is tied to an empty id, so it is not asked for again.
2. **At the end of a round that wrote files**, before the state is saved. A note that has just arrived is tied at once, so renaming it before the next round is a rename. It also takes in an id changed by row 10. A host id tied to another note still in the list is left alone.

**A rename between the scan and the answer.** The scan is older than the answer. If the answer has a tied id at a path the scan did not see, or a file it calls moved, or new at a synced path, no longer has the size and time of the scan, the round scans and asks once more. If that fails too it ends as a cut round does, and the next one starts afresh. Plain typing never triggers this.

**Cost with 5,000 notes.** Nothing in a round where nothing changed. Otherwise about 50 ms for opening and asking and 36 ms for asking again, off the UI thread (measured in the test profile on this Mac, warm; a phone was not measured). It saves reading the text of every changed file and its base, which `notes_here` does today (engine.rs:3313-3337). The record grows by about 55 bytes a note, 280 KB.

### Which note a file is

`names::known_notes`, in this order. A note is given once.

1. **Already theirs.** The file is not as last synced, and its path and bytes are exactly those of their list: their note. It came by git or iCloud, or a cut round wrote it. There is nothing left to send or take, so this comes first: a number here would be for one text under one name.
2. **Moved.** The file's host id is tied to a note whose synced path is another one: it is that note.
3. **As synced.** Path and bytes are those of the last synced list: that note.
4. **Same path.** The path is in the last synced list: that note, however it reads now.
5. **Their path.** Their list has a note at this path and no file here is it: that note. A cut round renamed it on a host without ids, or it is a picture.
6. Else it is new.

Rules 1 and 3 to 5 are all there is for pictures and for a host that answers `None`.

## 3. What goes, what comes

| Goes | Where | Lines |
|---|---|---|
| `own_notes`, `picks`, `lines_of`, `as_written`, `typed_since`, `note_of`, `Known`, `Here`, `Shared`, `COMMON_LINE`, `LOOKUPS` | names.rs:699-972 | about 265 |
| `notes_here` with its reading of texts | engine.rs:3293-3373 | 81 |
| Its unit tests, `owned` to `finding_notes_is_one_pass_over_their_lines` | names.rs:1031-1247 | about 215 |
| "First, what a cut round recorded", steps 1 to 5 and most of "The limit" | sync-protocol.md:184-213 | about 25 |
| `rewritten`, `without_rewritten` and the seed 19 story | honest_twin.rs:65, 175, 411-430, 485-498 | about 45 |
| The guards `EDITS`, `fresh` and `again` of the random run | follow_note.rs | about 35 |

The apply intent stays: it moves the merge base of a file a cut round finished (engine.rs:5774-5835). It stops being evidence of which note a file is. Journaling it again on a rename (engine.rs:5487-5500) stays for the base; its comment changes.

| Comes | Lines, estimated |
|---|---|
| `known_notes` | 50 |
| Engine: ask, check, tie | 65 |
| Port and app | 25 |
| Store: `note_ids`, the two marks, the pass without pairing | 45 |

Product code: about 345 lines go and 185 come, **160 fewer**. Tests: about 295 go and 250 come. No threshold is left in the engine.

## 4. Seen and unseen history

The rules stay as they are (`descends`, engine.rs:718; `Seen`, names.rs:225-270). They are about what **their** list proves, and the host knows only this device's files. (a), (b) and "no shared id, no base" still hold and do not get simpler. What changes is their input: the ids of the files here are known, not guessed.

A note renamed here, across history this device has not seen, is still matched by path: the old name goes there if nobody edited it, and stays beside the new one if somebody did. Letting the id decide would need proof that their old entry is not a newer note, and that is what is missing.

## 5. Every order

A is this device, B the other. "Seen" history unless said. In no row is text lost.

| What happened before A syncs | What both end with |
|---|---|
| A edits, B edits the same note | One note, merged as today |
| A renames, B edits | One note, new name, B's edit in it |
| A renames and rewrites all of it, B edits | The same, with clash marks where they overlap. Today: two notes |
| A renames in another app with Delupad closed, B edits | One note, new name, B's edit |
| Both rename | Their name, as today |
| A deletes, B edits | The note stays with B's edit |
| A renames, B deletes | The note stays under A's name |
| A renames N to "b" and writes a new "a" (seed 19), B edits "a" | N is "b" with B's edit; the new "a" is a note of its own. No number |
| The same in another app, before Delupad looks | "a" is N rewritten, B's edit meets it with marks; "b" is new. Limit 1 |
| A deletes "a" and makes a new "a", B edits "a" | One "a" with both texts, marked. Limit 2 |
| A pastes C into "a" and deletes C, B edits "a" (review 2, high 1) | "a" has all of it; C is gone. No number, no link changed |
| A pastes C into "a" and deletes C, B edits C | "a" as A has it; C stays with B's edit |
| A deletes "Standup 25" and makes "26" from the template, B edits 25 (high 2) | 25 stays with B's edit, 26 is new, links to 25 stay |
| The same, B does nothing | 25 is gone, 26 is new, no link changed |
| An empty note deleted, another empty one made | One gone, one new |
| A copies a note, then edits either | The copy is new, whichever was edited |
| A trades two names | Both traded, each with its edits. Two notes with the very same bytes: nothing changed on the disk, so nothing is sent |
| Capitals only | One note, new spelling |
| "Meeting" on A and "meeting" on B, both new | Both stay, one numbered, as today |
| The numbered note renamed, deleted or edited on a third device that was away | Its edit goes to its note (by `NoteId`, as today) |
| Two new notes at exactly one path | One note with both texts, as today |
| B's note arrives on A and A renames it before the next round | A rename |
| Cut after their rename is on the disk, base not saved | Moved by host id; without one, rule 5 |
| Cut after a renamed file was written, also when typed into since | The same: the id does not depend on the text |
| Cut in the middle of a trade | Notes: each found by id, the trade is finished. Pictures: rule 1 finds those in place; one may stay as a numbered copy. Limit 5 |
| Cut between the rename on the disk and `after_rename` | The next listing finds the file by its number (row 2) |
| Cut after our number, not yet published | The id says it is our note, moved |
| Cut before the end of the first round that brought two notes, then the two are swapped | No tie yet: both read as rewritten. Limit 4 |
| Cut after publishing, state not saved | Their list has our path: rule 1 or 5. The tie is made in the same round |
| A device was removed, or the server restored | As today: by path, with (a) and (b) |
| The folder is an older backup, a copy, or was moved | No record for this folder: joined as new, nothing deleted |
| Git or iCloud brought B's rename before Delu Sync did | The file is as in their list: rule 1, B's note |
| Git or iCloud brought it and B has not synced yet | A sends a delete and a new file. When B syncs, its file is as in the list: rule 1, one note. If A edited it first, B's note takes a number beside it: limit 3 |
| Git brought "26" for a deleted "25" and the library paired them | The mark (row 8) makes 26 new to sync |
| iCloud has not downloaded a file | As today: the scan decides what is there |

## 6. Limits

**Gone:** a rename with more than half rewritten; a note moved aside and written anew in the app; a new note with another's lines or bytes; a file renamed and rewritten after a cut; the text stored here being needed to know a note.

**Stay, none loses text:**

1. Another app moves a note aside and writes a new file at its name before Delupad looks: the path wins. Programs that save by moving the old file away and writing a new one do just this, and there the path is right.
2. Deleted and made again at the same path between two rounds reads as a rewrite.
3. A rename the host cannot know is a delete and a new file: the web build, a picture, a rename git or iCloud made, and a file replaced and then renamed by other apps before Delupad looked. Where git carried the rename and both devices then edited the note before Delu Sync ran, it can end as two notes, one numbered.
4. Two notes a cut round brought, swapped before the next one, read as rewritten.
5. A trade of two pictures cut in the middle can leave a numbered copy.
6. Across unseen history a renamed note can come as a second one.

**New:** if the store's id for a note changes (row 10) and the note is renamed before the next round, the rename reads as a delete and a new note. Asking at the end of a round that wrote files leaves this to records that come by iCloud or git.

## 7. Build

One branch from e93cc491e. Each slice compiles and passes its tests.

**Slice 1: the host answers.** `Store::note_ids` with the Trash mark; the port with its default; `AppHistory`; numbers in `MemoryVault`; `RecordingHistory`. Tests in delu-doc, each opening the store afresh: rows 1 to 7 and 10. The probe behind section 1 was these.

**Slice 2: the engine asks.** `known` in `SyncState`, the two asks, the check against the scan, `known_notes`; delete all of section 3's first table. Tests:

- Review 2's two, word for word: `a_note_put_into_another_leaves_that_one_its_name`, and the Standup story as `a_note_from_a_template_is_not_the_deleted_one`. Both must fail on e93cc491e.
- `a_note_written_at_the_name_of_one_moved_aside_is_new` (seed 19 as a story).
- `a_note_that_just_arrived_is_followed_when_renamed`; it fails without the ask at the end.
- `a_host_id_that_changes_in_place_changes_nothing` (row 10).
- `a_rename_between_the_scan_and_the_answer_waits`, for a rename and for a swap.
- `a_host_that_does_not_know_goes_by_path`: a rename with an edit elsewhere leaves two notes and no text lost.
- `a_file_that_came_another_way_is_their_note` (rule 1), also where the device that renamed it syncs last.
- One unit test for each rule of `known_notes`, and one that a round with no change does not ask.

**Slice 3: no guess behind the engine's back.** The Delu Sync pass stops pairing by text; the git pass writes `paired.json`. Tests: a note deleted elsewhere while one like it arrives keeps its versions in the Trash and not on the new note; row 8 through `note_ids`. Git sync itself behaves as in the last release.

**Slice 4: the random run and the spec.** `follow_note.rs` gets three steps: put one note into another and delete it; make a note from a fixed template, sometimes right after deleting one made from it; move a note aside and write a new one at its name. `EDITS`, `fresh` and the swap guard for new notes go. The guard for a new file at a name **deleted** since the last round stays (limit 2), and so does the one for a swap after a cut (limit 4). New check: no note takes a number unless two notes wanted that name, and every note nobody renamed keeps its path. The four saved seeds mean other cases once the steps change: write them out as plain lists of steps first (the file has each one in a comment). The twin run drops `without_rewritten`. Then move sections 1, 2 and 6 into sync-protocol.md and delete this file.

**Stays as it is:** `settle` and its tests with the settling proptest, all of cuts.rs (`typing_after_a_cut_keeps_the_note` and the swap story included), left_out.rs, clash_names.rs, one_name.rs, removal_rule.rs, the fold counts. Many tests there rename through the vault, which now carries the number, so they need no change. A test that renames by writing a new file and removing the old one means "a host that does not know": the worker lists each one it has to touch, with the reason.

**Check once at the end:** the random run at 20,000 cases, and a build of delu-pad, which e93cc491e never had.
