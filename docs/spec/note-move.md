# Moving a note never loses a word, and Undo gives back what was there

Status, 25 December 2026: slices 1 to 6 are built. It follows [note-identity.md](note-identity.md),
slice 7, which lets a note move beside a namesake. Line numbers are of commit `b639023af`, which holds
12 failing tests for the faults below. "By reading" marks what no test has shown yet.

"Folder" below is a top folder: one in the sidebar with its own `.delu/`. `Store::relocate` moves inside one
(also a rename, or into a subfolder), `Store::move_across` between two.

## What you can rely on

1. A move changes where a note is. Its words stay as they were; only links are updated.
2. It never replaces a file, whoever made it and whenever.
3. If another program writes during a move, its words are kept. To another disk, that can leave two copies.
4. A folder moves with everything in it. A file added meanwhile moves or stays; it is never deleted.
5. Beside a note of the same name both stay. Each keeps its own History and comments.
6. If Delupad stops halfway, the next start finishes the move or takes it back. In doubt both copies stay.
7. A link that opened a note before the move opens the same note after it.
8. Undo gives back the place, the name and every byte the move rewrote. In a file changed since, the new words
   stay and the links work. Redo is the same move again.

## What is wrong today

| Fault | Inside one folder (`relocate`) | Between two (`move_across`) |
|---|---|---|
| A file made at the target name is replaced | No: `rename_new` (store.rs:5429). Only taking back a failed move of several uses a plain rename (5441) | Yes (across.rs:1152-1160) |
| Words written between the read and the rewrite of links are lost | **Yes**, by reading. Under a caller's lock the text read before the move is written with no check (relink.rs:1018, 1059). Otherwise the file is read again, but not after the slow flush to disk | Yes (1179, 1255, 1386) |
| Undo leaves links in other notes broken | No: `Ledger` keeps the changed lines and gives them back | Yes: nothing is kept |
| A stop leaves links in other notes dead | Yes, by reading: there is no journal | Yes: the journal does not name them |
| The source is removed though it changed | Cannot happen: always a rename | Yes (1213) |
| Recovery takes a stranger's file for the note | Cannot happen: no journal | Yes (1591) |

A rename of a note is `relocate` too, so the second row can happen on any rename. That is why it comes first.
The cause is one: `move_across` is a second copy of the link code, without the checks and the memory that
`relink.rs` has, and both write what they read earlier without looking again.

## One mechanism

Three rules for every write:

- **Arrive** only by `vfs::rename_new`. A taken name stops the move with "A file with this name is already
  there". Nothing has changed, and the next try gets a free name.
- **Rewrite** only by `write_atomic_checked`, against the text the new one was made from. If the file
  changed, read it and work the links out again, three times at most; then leave it and name the note.
  A Markdown note changes only in the addresses that no longer lead there (`delu_md::addresses`) and in
  `[[…]]` names, never read and written again whole. A DocxXML page is written again.
- **Remove** an original, a note's, a History file's or a comment log, in one function, `release`. First
  everything written over it and the folders made for it are flushed to disk (folders on Unix). Then the copy
  is read back: a file and its original both have the sum that was copied, and a comment log has every event
  of the old one. Then the original goes, at once. Any "no" or error keeps it.
- **The gap left.** Another program can still delete or change the copy between that read and the delete.
  No file system can do both in one step, so this is accepted.

### The steps

| | Step | If it stops after this step |
|---|---|---|
| 1 | **Plan.** Names, ids, and the pages with links to follow. Nothing is written. | Nothing happened |
| 2 | **Journal**, in the source. Then the comments are copied to the target. | Back |
| 3 | **Arrive.** One disk: `rename_new`. Another disk: copy to `.delu/library/moving/`, note the SHA-256 of each file as it is copied, flush, `rename_new`. | Forward if the file at the target has the journal's number or sum, else back |
| 4 | **Let go** (another disk only). Rename the source out of the listing, delete each file whose copy is proved (`release`), put back what is not. Then, on one disk too, journal: `left`. | Forward |
| 5 | **Follow.** History, both indexes, then links in the moved pages, the pages that stay and the target's pages, by `relink_files`. | Forward |
| 6 | **Done.** The History originals whose copies are proved go, then the journal. History goes over file by file (one disk: `rename_new`), only the files listed in the journal. | - |

- The target's index still names what comes before it arrives, as today. Going back takes the names out.
- A gesture that moves several times (a folder's own page renamed) is followed once, after its last move, as one
  move. Followed move by move, a page read after the last one no longer matches the first: links from outside stayed dead.
- Taking back a failed move inside one folder stays a plain rename: every caller moves one entry, so there is
  never one to take back.
- Comments go early: their ids are random, so no other note can pick them up. History goes late: its id can
  come from a path, which a stranger's file may get.
- Links are read **after** the file arrived, so a rename carries another program's last words along. They are read
  as from the old folder; the second read in `relinked_text` uses the new one, which breaks pictures (by reading).
- Step 4 renames first and compares after: what another program then saves at the old place stays there.
- The originals are compared in `.delu/library/leaving/`, not in `moving/`, which the next move empties.
- If step 4 puts something back, the source keeps its entry, id and History, and the target has the copy,
  listed under a new id.
  Delupad says: "“Plan” changed while it was moving. The newer version is still in Work."

### The journal

Token, target, `begin` or `left`, one disk or not; for each entry its two paths, two ids (its own, and the one the
target's copy takes if it has to stay behind) and index fields; the sums from step 3, written before the arrival;
the mark of what moves (the file's number with its creation time, and a file's sum); a sum of each page that has
links to rewrite, moved or not; the History files; and, once `left`, what went back.

Each move and rename keeps its record in a file of its own, named by its token (`.delu/moves/`, `.delu/renames/`),
so one that waits for its target is never written over, and each is finished on its own. Beta 5 had one file,
`.delu/move-journal.json`: this build finishes what it left there, and beta 5 does not see the new ones (its rules
would finish such a move and strand what is under `leaving`).

**A path is not a note.** A file standing somewhere never shows by itself that it is the one that moved.
**Unsure means keep.**

- **Not arrived**, decided first: on one disk, the original still at its old place with the journal's number
  (its bytes only where no number was recorded) is the note, whatever is at the other name. From another disk,
  a copy still staged never arrived.
- **Arrived** at the name it was going to, or where that index now lists the id: there is a file with the
  number or the sum in the journal. The step `left` is no proof, however much later. The journal notes the
  mark of what arrived, and the moved page's again as soon as the move has rewritten it.
- **Renamed there outside the app**: else the one file or folder of the target folder with the number, told
  with its creation time. Never by its bytes (empty notes, templates and copies are equal).
- **Back** when it is nowhere in the target and either originals under `leaving` could all be put back, or the
  step is not `left` and what was to move is still at the old place (its number on one disk, the sum it was
  copied with from another). A file at the target is then not ours: its entry and History stay. If the note
  never went in (the source, or from another disk the copy, is still there), the entry loses only what the
  move wrote in it.
- **At its old place after its History went over** (a note dragged back): the History comes back with it. If
  it cannot, the journal stays and Delupad says where the versions are.
- **To another disk**, each original's number is noted before it is let go: only a file at the old place with
  that number stayed behind, not one made there since.
- **Unsure** otherwise: delete nothing, move no History, turn no link, and keep the journal. Delupad says once:
  "Delupad cannot tell where “Plan” went when a move was interrupted. Its earlier versions are kept in Work."
  A comment log named by a journal that is still there is not cleared.
- Recovery writes `left` before it follows anything, as the move does, so a stop during it is finished too.
- A file at an old place that did not go back is another note: it keeps its entry and History, and then links
  change only in pages that still have the journal's sum.
- A new file takes the id its path gives. An id belongs to a note also while its file is away: where a record
  under another name holds that id, it takes the next one. The same name gets it back. A note moved in asks the
  same of the folder it goes to, and of its Trash.
  A found file does not ask Trash: devices yet to get each other's records of it must still give one id
  (sync.md 3.3). So a file made at the name of a deleted note has its id, and Trash keeps the deleted one apart.
  Emptying Trash deletes History only of an id that no page outside Trash has.
- Following links twice is safe in a page that stayed: its new link no longer names an old place. In a page
  that moved it is not, so it is done only while the page still has the journal's sum.
- Target folder not reachable: wait, as today.
- Inside one folder the same journal is written, but only when links must follow. A rename lets the library's lock
  go between files, so while it runs it holds a lock of its own: another process that opens the folder leaves a
  rename still running alone.
- Taking names out of an index, first write that nothing is said of them: ids can come from paths, and a file found
  there later must not get the note's pin and place.

### How others do it

- GNU `mv` renames with `RENAME_NOREPLACE` and copies only on `EXDEV`; then it removes the source without
  looking again ([copy.c](https://github.com/coreutils/coreutils/blob/master/src/copy.c), [mv.c](https://github.com/coreutils/coreutils/blob/master/src/mv.c)).
  We look, as rsync does: "Skipping sender remove for changed file" ([sender.c](https://github.com/RsyncProject/rsync/blob/master/sender.c)).
- `git mv` refuses with "destination exists" ([mv.c](https://github.com/git/git/blob/master/builtin/mv.c)). Zed renames with `RENAME_EXCL` or
  `RENAME_NOREPLACE` ([fs.rs](https://github.com/zed-industries/zed/blob/main/crates/fs/src/fs.rs)). Not every file system can refuse
  ([rename(2)](https://man7.org/linux/man-pages/man2/rename.2.html)); there `rename_new` looks just before it renames.

### What is deleted

- `across.rs`: the three link loops (`docs`/`written`, `staying`, `repoint_mentions`), `point_mentions`,
  `written_like`, `theirs`, the second test for one disk, `identical_at`, `tree_equal`, and the journal steps
  `carried`, `arrived` and `leaving`. In its tests: `DIE_AT`'s numbers and the threads that race a move.
- `relink.rs`: the unchecked write, and the `locked` case that trusts the text read before the move.

New: links are worked out on whole paths (`paths::resolve`, `paths::portable`), so `Rewrite` serves both moves.
## Undo and Redo

A move already hands the app a `Moved`, which Undo gives back as `Wanted`. It also gets the changed lines of
each file it rewrote (`LineEdits`, as `Ledger` keeps for a move inside one folder), with the folder and id.
For each file, in this order:

1. The lines the move changed are still as it left them: they come back byte for byte, `./`, letter case and
   picture name included. New words on other lines stay.
2. Otherwise the links follow like in any move. They work, so nothing is said; `./f.pdf` may become `f.pdf`.
3. The file cannot be read or written: it stays as it is, and a message names the note.
- A picture is copied only when the text to be written needs it. So Undo copies none back, and
  `.assets/p.png` is `p.png` again. The copy in the other folder stays; "unused pictures" finds it.
- Mentions in old-format (DocxXML) pages are lines like any other. Over the limits `relink.rs` has (32 KB a
  file, 256 KB and 2,048 files a move), case 2 applies.
- If the old name is taken, the note comes back numbered, as today, and links name that.
- A folder that moved but for what changed while it was going has no Undo: it is in both folders then, under two
  ids, and putting it back would mean merging two folders file by file.
- In the app, `cross_tree_history` (file_history.rs:213) must compare folder and id, not the id alone: today
  Undo can miss a namesake's old place in the order (by reading).

## Links that cross two folders

Inside one folder a mention (old-format pages) is a path. **Between two it stays an id.** The app knows a
mention by its id: written as a path it would read "This document was deleted" and open nothing. So a mention
can mean a namesake only when that one has the same id, as the note-identity rule for bare ids already says.

**`[[Plan]]` has the same fault, and it is the link Delupad itself writes.** A name is looked up in one folder
only, so a link that opened a note before the move is written as a path when the note is then out of its reach:
`[[Plan]]` becomes `[Plan](../Work/Plan.md)`, in the pages that stay and in the moved pages' own links to what
stayed. Only the link's own bytes change, and Undo brings `[[Plan]]` back.

- `[[Plan|my words]]` keeps "my words" as the text; `[[Plan#Heading]]` keeps the heading as the address's anchor.
- A link that led nowhere, or to a namesake that stays, is left. A move inside one folder changes nothing.
- A vault set not to update links (`alwaysUpdateLinks`) is left alone.
- A page that moved and now stands beside what it links to has a path that went out of the folder and back
  in (`../Work/Trees.md` in `Work`) written the short way (`Trees.md`): the Graph follows no path that leaves
  its folder. So two notes moved one after the other stay linked. Undo gives the line back.
- What lists links reads addresses too: `delu links` and the Connections panel count a link by path to a
  note, wherever it was written from. The Graph is built for one main folder;
  a direct link to or from a note in another one is drawn to that note.
- **Known limit.** A note's words change only where the result is the same link, still working. No ordinary
  link embeds a page, so `![[Plan]]` stays as written, as do `![[pic.png]]` and `[[file.pdf]]` whose file
  left with a folder (a page that moved has its own copies of its pictures). Links in front matter, such as
  `related: "[[Plan]]"`, stay too: a property cannot hold an ordinary link. After such a move they open
  nothing until the note or file is back.

## Two copies with one `delu-id`

A folder copied in the Finder gives two notes with one `delu-id` line, each with its own comments. Moved beside
each other, one id would name two logs.

| Rule | For | Against |
|---|---|---|
| **A. New id, line written at once** | The file says what is true. Simple | The app writes to a note because it was moved. Not on the closed list of moments that may write this line (`IdMoment`), and against Article 7.1 |
| **B. New id, kept in `.delu/`; the line follows at the next comment or answer** | No byte changes. It is what already happens to two such notes in one folder. Syncs, as the log does | The file shows the old id for a while. The reader must learn to trust the log's recorded home here |
| C. One log for both | No code | Each note shows the other's comments |

**Recommended: B.** It needs no new permission to write to notes. In detail:

- The moved note's log is copied under the new id, with a `Home` event for its new path. The namesake's log is
  not touched. If the source has two copies, only the one at the log's recorded home takes the log along.
- The move record gets the new id, so late comments settle into the right log. `resolve_move_chain` returns
  folder and id. `Home` events are not carried between ids: a home is true in one folder only.
- Undo moves back with the old id and joins what was added meanwhile to the old log.
- The reader drops a doubled id for the note not at the log's home. It must then take the log whose home **is**
  this note, even when both texts are equal (`strip_duplicate_carriers`, `try_adopt`).
- `has_carrier` counts a page not read yet as a copy. It must read it, or ordinary notes would get new ids.

## Tests

| Test | Passes by |
|---|---|
| `a_file_made_at_the_target_during_a_move_is_not_written_over` | Step 3, `rename_new` |
| `an_edit_made_while_a_move_copies_is_not_lost` | Step 4, compare before delete |
| `a_file_added_to_a_folder_while_it_is_copied_is_not_lost` | Step 4, put back what was not copied |
| `an_edit_made_before_the_links_are_rewritten_is_not_lost` | Step 5, read after arrival, checked write |
| `a_stranger_at_the_free_name_never_takes_the_versions` | Recovery goes back; History goes in step 5 |
| `undo_of_a_move_puts_a_link_back`, `undo_of_a_move_beside_a_namesake_puts_a_link_back` | Undo, case 1 |
| `undo_of_a_move_keeps_how_a_link_was_written`, `undo_of_a_move_gives_the_picture_its_name_back` | Undo, case 1 |
| `undo_beside_a_copy_gives_the_note_only_its_own_comments`, `a_settle_after_a_move_beside_a_copy_keeps_the_comments_apart` | Rule B |

**One hook for the rest.** Each write of a move calls `step(name)`; a test stops there, or acts as another
program there. No threads, no window to miss, and a new step is covered by itself. Every step runs with one
folder, two on one disk, two disks; a note, a folder; with and without a namesake.

- **Stop at each step**, open again, twice. Every note is whole and its History and comments are with it; no
  link is dead; the second start changes nothing.
- **Another program at each step**: appends to the source, the target and a page with a link; makes a file at the
  target name; adds one to the folder. Its words are all in a note or in History, and its own files unchanged.
- **Move, then Undo**: a property test over random links (plain, `./`, escaped, `[[ ]]`, pictures).
  All files have their first bytes. With an edit in between, the edit is there and all links work.
- Existing tests that keep both copies after a stop still hold.

## Slices

| | What | Its tests |
|---|---|---|
| 1 | **Rename and move inside one folder keep every word.** The checked write in `relink_one`, the read from the old folder, one rewrite for a gesture. The `step` hook. | Another writer at each step of `relocate` |
| 2 | **Undo between folders gives links back.** `move_across` uses `Rewrite`; `Moved` keeps the lines; pictures are copied last; the app's compare by folder. | The 4 Undo tests, the property test, and the edit before links |
| 3 | **Nothing is lost between folders.** Steps 3 and 4. | Made at the target, edited while copied, added to a folder |
| 4 | **A stop is finished or taken back.** The journal and its two directions, for both moves. | The stranger, a stop at each step |
| 5 | **Links that cross keep their meaning.** `[[ ]]` written as paths; mentions stay by id. | `[[ ]]` both ways, what stays as written |
| 6 | **Copies keep their own comments.** Rule B. | The 2 comment tests, the reader with two equal copies |

Slice 2 needs slice 1. Slice 3 is small and needs neither, so it can go earlier.

## Left out

- The few milliseconds between the last look and the rename in a checked write. Every save has them.
- A program that keeps the old file open and writes after it was removed. No tool here covers it.
- Links in a third folder: they break when a note moves on from the second (by reading).
- Undo after a restart. History has every text a move rewrote.
- Folders inside each other, symlinks, and one folder spread over two disks: as today.
- The web gives a folder neither a number nor a sum: after a stop there, a folder found where it was going is
  taken for the moved one.
- Two stopped moves of notes that link to each other leave one of the two links dead: the first to be finished
  rewrites a page the second then takes for changed.
- A rename that waits, followed by a move of the renamed folder to another top folder, leaves its links as they were.
- Records are in `.delu/`, which iCloud or Dropbox carry, but the locks that show their owner lives are each
  computer's own. Delu Sync does not carry them.
- A rename made while another process holds the rename lock has no record, so a stop leaves its links as they were.
