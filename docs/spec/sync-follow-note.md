# Design: an edit goes to its own note

Status: designed, not built. When built, "The rules" replaces rules 2 to 5 of "One name on every device" in [sync-protocol.md](sync-protocol.md) section 4, "The id" goes to its section 7.4, and this file is deleted. Built-in git sync is unchanged: there a rename stays a delete and an add.

**The fault.** The engine takes "same name" for "same note". Once two notes can hold one name after each other, that is false. Rule 5 (`follow_numbers` in `names.rs`) guesses the note from what the lists look like now, and misses when a name was changed again, deleted, or numbered with an edited text.

**The decision.** Every note in the shared list carries an id. Two files are versions of one note when they share an id. Nothing is merged three ways without that, except the two joins in rule 4.

Not chosen: **reading the change history.** A change lists deleted and added paths but not which became which, so it is still a guess. A device drops old changes behind a summary, and a new key starts a new history. **"Not shown, so keep both"** alone would need the same guess to avoid copies when one side only changed capitals.

## The id

- `ManifestEntry` gets `n`: a sorted set of `NoteId` (8 random bytes, 13 Crockford characters). Pictures and other files have one too. Delupad's own files under `.delu/` have none and stay matched by path.
- The engine makes an id when it uploads a file that is no known note (`upload_file`'s caller, from `self.rng`). An edit, a new spelling, a number, a rename and a move keep it. A conflict copy or a note set aside is a new note: its entry starts with an empty set.
- The set has a second id only when two notes were joined (rule 4). Joining is the union, so every device gets the same set, and a device that knew either id still finds its note.
- An id is in one entry of a list. If a merge would put it in two, the entry at the path the synced list has keeps it, else the first in byte order. An entry left with none gets a new id from the device that publishes.
- `n` is part of the entry: a change of `n` alone is sent (the `same` test before the delta), and `merge_head_entries` takes the union where both sides have the path and share an id or have equal bytes.
- **Losing a base loses the text, not the id.** `drop_unseen_base` and the `dropped` step of the round empty the entry's `h` and `b` and keep path and `n`. Such an entry gives the planner no base, so nothing is deleted because of it.
- **The server learns nothing.** The list is encrypted, and ids are random and say nothing about name or text. A list of 5,000 files grows by about 110 KB, only in a summary (one in 100 changes).
- `MANIFEST_VERSION` and `STATE_VERSION` go up by one. Nothing is released, so there is no migration: a trial library is set up again.

## Which note a file on this disk is

A disk has no ids. The last synced list (the base) says which note was at which path. A file is **settled** when its path is in the base and its bytes are the base's, and it is that note. All others are **loose**, and so is each base note without a settled file. Only loose files are looked at (`own_notes`, a new pure function in `names.rs`).

**First, what a cut round recorded.** A round journals an apply intent before it writes a note: the path, the hash the file will hold, and their entry with its ids. A loose file with the path and hash of a pending intent is that intent's note. This is a record, not a guess, and it is the only thing that can name a file holding a merged text after the old base text is gone. It works because:

- the intent is stored before the write it describes (`crates/delu-sync/src/engine.rs:5945`, the write at 5957), and before a round renames a file that has one, it is journaled again under the new path (5464, the rename at 5467);
- it stays until the base is saved: compaction keeps every uncommitted intent (`compact_journal`, 1446), and several for one path replay as the last one (`apply_record`, 571);
- it is read before the round clears any (`notes_here` at 3344 runs before the pending pass at 5740);
- a finished one names nothing: committed ones are skipped, the round that needs no plan for one drops it (5812), one committed under the server's spelling is dropped as well (6039), and journals are kept per vault id (973), so a vault set up again reads none.

A person may type into the file after the cut. Then the path matches and the hash does not: if step 1 gives the file no other note and the intent's note has no other file, it is still that note, edited. A note deleted and made again there under the same name falls under "The limit". So does a file renamed and rewritten here that the round had not yet written: there is no record of it.

Then, for the files that are left:

1. A loose file picks the loose note whose base text it shares most lines with. Blank lines do not count. Files that are not notes, and notes whose base text is not stored here, share all or nothing, by hash. On a tie the note at the file's own path wins, then the first path in byte order.
2. A file whose own path is in the base picks another note by sharing more lines with it than with its own. At any other path, a new spelling included, it needs at least half of the lines of the longer text, as in [git's rename detection](https://git-scm.com/docs/git-diff#Documentation/git-diff.txt--Mltngt). A pick of another path's note counts only if no file is at that note's own path, or the file there picked another note too (two names swapped). If several files pick one note, the one at its own path wins, then the most lines, then the first path.
3. A file whose pick does not count is the note at exactly its own path, if that note is still free. This is the plain edit, however large.
4. Else, if their list has at exactly this path a note that is missing here, it is that note (a round was cut after its rename). Equal bytes alone never join a file to a note that is somewhere else.
5. Else it is new, with no id yet.

So a note renamed here keeps its id, edited or not, and so does one that took the name of a deleted note. Base texts come from the local store and are never fetched for this. Lines are counted through one index from line hash to loose notes. A line that more than 8 loose notes have is counted only against the note at the file's own path, so the work is one pass over the loose texts.

## The rules

`settle` stays the one pure place. Its input is the three lists, each file with path, hash and ids (here: from the step above). Rule 1 (folders) stays. Then:

2. **One note.** Entries that share an id are one note. Its path is that of the side that moved it from the base path, theirs if both did. A difference only in how an accent is stored is no move. The base and the other side move to that path, and the texts merge as always.
3. **A note that is gone on one side.** *Gone there, unchanged here:* deleted here. If another note now has its name there, the file here takes that note's spelling and is overwritten as a plain change, its version kept first. *Gone there, edited here:* the edit wins and the note keeps its id. *Gone here:* the same with the sides swapped; if the name there now belongs to another note, the base entry is dropped, so that note is never read as deleted here.
4. **Two notes, one name.** They are joined to one note in two cases only: neither is in the base and the paths are exactly the same, or differ only in how an accent is stored (both versions are kept, the owner's decision); or neither is in the base and the bytes are the same. Otherwise both stay and one takes a number: the note that has the name in the synced copy keeps it (between two heads, the first head's), else the one the base has there, else the first in byte order. Numbers are chosen as today.

Links on this device follow each move to another name, as `renumbered` already tells, numbered or not. The renaming device may have made the same change to them, and two identical changes are one.

If two files here trade names, one goes to a free numbered name first and then to its own. `respell_file` never renames onto a file.

**What a list left out** (sync-protocol.md §7.2) is named by path, and the name moves with the note. A device that has not heard of the new name yet finds its own base entry for it by their id, so it still knows its text is the named one and does not take the older text over it.

**Deleted:** rule 5 with `follow_numbers`, `number_of`, the `held` argument, `graph_held`, and the "same bytes, so it was numbered before" test in `number`. The tables of moves, `respell`, `as_sent` and the publishing "whole or not at all" stay. `two_spellings` also counts a note the heads hold at two paths, by id.

## The cases

| Case | What happens |
|---|---|
| a. The other note took B's spelling | B's id is at "meeting (2)": the edit goes there |
| b. "meeting (2)" was renamed | B's id is at "Meeting with Bo": the edit goes there |
| b. "meeting (2)" was deleted | B edited: B's note stays, as "meeting (2)". B did not edit: it is deleted |
| c. The number never held the synced text | Text is not asked. C's id is at "meeting (2)" |
| Two devices away, each edited B's note after it was deleted | Both keep the same id, so the second merges into the first's: one note |
| Away for months, history dropped or a new key | The current list has the ids, no history is read |
| Exactly the same new name on both | One note with both versions and both ids. Later edits from either merge |
| Plain edit on both sides, same path | One id, merged, no copy |
| Renamed on one side, edited on the other | The edit follows the rename. Today this leaves two notes |
| Deleted there, then a new note made with the same name, edited here | Two notes, one numbered |
| This device's sync state is lost | No base: rule 4, as when joining |

**The limit.** Before a device syncs, only text tells its own files apart. If a person deletes a note and makes a new one with exactly its name before the next round, that reads as a rewrite, and both versions stay in one note, as for two new notes of one name. If they rename a note and replace more than half of it before the next round, it reads as a new note, and an edit made elsewhere stays in a note of its own. If they move a synced note aside and make a new one at its old name, or swap it with a new one, the new one reads as that note rewritten (rule 2 counts no pick, since the old path is not empty). If it took exactly another synced note's name and shares no more lines with its old text than with that note's, it reads as a rewrite of that note. No text is lost in any of these.

## A round cut short

The order stays: replay, rename on disk, save the base, first record. No new state is saved.

| Cut after | What the next round sees |
|---|---|
| A file moved on disk, base not saved | A loose file with the note's text, or at the path the note has there (steps 1 and 4): the same note |
| A renamed file was written, the record of it not saved | Its intent has the path and the hash (or the path, after more typing): the same note |
| Some of two trading files have moved, one rename refused | The round ends there, as if cut: the next reads the folder afresh |
| One of two trading files is at its free name | Step 1 finds both by text and finishes |
| An edited, deleted note has its number | Step 1: the same note, so the id is kept |
| The base is saved, or some records are written | Base, disk and ids agree |
| Our rename or number, before it is published | The base has the server's path: read as our rename again |
| Published, state not saved | Their list has our path and id: the base moves |
| A new note uploaded, not published | No list has its id. It gets another |

## Cost (High 1)

- If the three lists have the same paths and ids, `settle` returns before it folds anything. That is every round without a new, renamed or deleted file.
- Otherwise it folds each path and each folder of each list once, into one map from name to paths. `number`, `two_spellings` and `Settled::leave` read that map; `sent_key` gets a map too. No loop over a list stands inside another.
- `own_notes` reads texts only when a file is loose.

Tests count and use no clock: a `cfg(test)` thread-local counter in `fold`. 5,000 notes unchanged or only edited: 0 folds. One new note, and 5,000 notes in a renamed folder: at most one fold for each path and folder of each list. A second counter on line lookups in `own_notes`: twice the edited notes, at most twice the lookups, plus a constant.

## Tests

- `names::` one for each rule and step above, both sides swapped, and: `a_note_follows_its_id_to_any_name`, `joined_notes_answer_to_both_ids`, `a_deleted_twins_name_taken_here_is_not_an_edit_of_it` (with a shared template, edited), `two_names_swapped_here`, `a_copy_is_a_new_note`, `text_moved_between_two_notes_moves_no_note`, `an_id_is_in_one_entry`. `settling_is_the_same_on_both_devices` gets ids in its lists and also checks that no two notes with different ids are joined outside rule 4.
- `one_name::` `an_edit_follows_a_rename_made_elsewhere`, `a_note_made_again_under_its_old_name_is_another`, `a_dropped_base_keeps_the_note` (a device is removed while another is away and twins change names).
- `cuts::` High 2 a, b (renamed, deleted), c, and trading names, each through `cut_everywhere` with a third device that also has an edit. `settles` also checks that the last round of each device published nothing. One story holds a link, with a hook that updates it as the library does.
- **The random test** (`follow_note.rs`, proptest, seeds kept). Three or four devices, folding and plain disks mixed. At most four edits of one note between two rounds of a device. Steps: new note, twin in other capitals, exact twin, edit, rename, other capitals, rename onto a deleted twin's name, swap, delete, round, two rounds at once, round cut at step n. Devices sync rarely. Each note starts with six lines that carry its mark, and each edit adds a line with that mark and a number.
  Then all devices sync until nothing is sent, at most 6 times each. Checked: no file has two marks, unless both notes were made new at exactly one path before either was synced; every line written is on every device, unless its note was deleted by a device that had that line; all devices hold the same files; no list has one name or one id twice; one more round of each publishes nothing.
  The generator leaves out the cases of "The limit", which have tests of their own. 64 cases in a normal run, 20,000 once by hand before merge.
- Taken out one at a time, a test must fail for: the id match in rule 2, the number in rule 4, step 1, step 4, and the kept id of a lost base.

## Order of work

1. The id in the entry, minted, carried, joined, sent; versions up. 2. `own_notes`. 3. `settle` on ids, rule 5 and its helpers deleted, the fold counts. 4. Trading names on disk, links on every move. 5. The cut stories and the random test. 6. sync-protocol.md takes the rules and the cut table, and this file goes.
