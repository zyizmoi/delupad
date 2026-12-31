# Sync protocol: the on-disk contract

Everything Delupad syncs is a plain file. Any tool that copies files between devices (Syncthing, iCloud, Dropbox, OneDrive, git you run yourself) works, and none needs a Delu account. This document is the contract that makes that safe: what the files are, what may be copied, and how two diverged copies are put back together. The built-in git sync and the later Delu Sync server follow the same rules, so a note ends up the same whichever way it travels.

Sections 1 to 6 are the contract every method follows. Section 7 summarises Delu Sync, the optional end-to-end encrypted sync, which is built (`delu-crypt`, `delu-sync`, `delu-sync-server`, the app's `delu_sync/`), in beta and off in the web build.

Sources of truth in code: merge rules in [`crates/delu-sync`](../../crates/delu-sync), event log in [`crates/delu-annot`](../../crates/delu-annot), git sync in [`crates/delu-git`](../../crates/delu-git), folder watcher in [`crates/delu-native/src/watch.rs`](../../crates/delu-native/src/watch.rs). See also the [brief](BRIEF.md).

## 1. What is in a vault

| Path | What | Sync it? |
|---|---|---|
| `**/*.md` | Notes. Plain Markdown, edited by splicing only the changed block, so other bytes stay as they were | Yes |
| `.delu/annotations/<note-id>.jsonl` | One append-only event log per note: margin notes, highlights, replies, dismissals | Yes |
| `.delu/graph/**` | What was decided in Graph, and where the notes it names have moved | Yes |
| `.delu/folder-order`, `.delu/drafts/`, `.delu/voice/`, `.delu/orphaned/`, `.delu/repairs/` | The person's folder order, half-typed replies, voice transcripts, comment logs set aside, marks of repairs made to a log | Yes |
| `.delu/format.json` | The data format epoch of the files under `.delu/` | Yes |
| `.delu/library/format.json` | Library format marker and data epoch | Yes. Every device must agree on it |
| `.delu/library/meta/<device>/*.json` | Per-device library metadata (FORMAT 6 shards; FORMAT 5 `<device>.json` files). Each device writes only its own files | Yes. Per-device files do not contend |
| `.delu/library/trash/**` except `trash/index.json*` | Trashed documents | Yes. A delete travels with the note files |
| `.delu/library/themes/**`, `.delu/library/.gitignore` | Shared themes; the rules git reads | Yes |
| `.delu/library/index.json`, `settings.json`, `.lock`, `history/`, `history-trash/`, `moving/`, `removed-assets/`, `migration.json*`, `before-folders-*/`, `local/<device>/`, `meta/*.tmp/`, `meta/*.json.single`, `*.corrupt-*`, `index.json.bak` | Per-device or transient state: derived index, this-device settings, locks, version history, in-flight moves and migrations | Never. Rebuilt locally or owned by one device; syncing them causes conflicts and churn |
| `*.tmp`, `*.json.single`, `*.json.bak`, `*.corrupt-*`, `.DS_Store`, `Thumbs.db` under `.delu/` | Half-written and damaged files, the version before that is kept beside a metadata file, the system's own | Never |
| `.delu/identity.jsonl`, `.delu/move-records.jsonl`, `.delu/move-journal.json`, `.delu/pending/`, and **anything else under `.delu/` that is not named above** | What one device knows about its own files and reads | Never |
| `.assets/thumbs/` | Generated thumbnails | Never |
| `.gitattributes` | Written by the app in a git vault (section 5) | Yes |
| Other files (images, PDFs, any attachments) | Not interpreted by Delu | Yes, kept as they are |
| `.delu-tmp-*`, `*.delu-part` | Half-written files from an interrupted save or copy | Never. `.delu-tmp-*` is ignored by the file walk, the watcher and both syncs. The walk removes a `.delu-tmp-<pid>-<n>` file, the name the native atomic write gives, once it is 5 minutes old: a quit while downloading would otherwise leave a note's text there |
| `.git/` (any `.git` path segment, at any depth) | The repository | Never listed as vault content |

A note is tied to its annotations by an `id:` line (a ULID) in the note's frontmatter. The id is added the first time the note gets an annotation; notes without annotations are never touched. Renaming or moving a note keeps its id, so its log follows it. Other tools may rename files freely.


**Under `.delu/` it is an allow list.** Delu Sync and the built-in git sync carry what a row above marks "Yes" and nothing else under `.delu/`, at any depth ([`is_synced`](../../crates/delu-annot/src/synced.rs), the one list). Where the app's settings folder lies inside the library (Android, `DELU_HOME`), `.delu/library/` holds the preferences and Delu Sync's own state, so a deny list would upload any state file somebody forgot to add to it. A new kind of file that should travel is added to the list. A folder-sync tool does not read the list: it copies what it is told to. For git run by hand, a new library gets `.delu/library/.gitignore`, which says the same list in git's words. It is written once and never rewritten, so a folder added under `.delu/library/` later needs an answer for the libraries made before.

Paths are UTF-8, use `/` as the separator, and are relative to the vault folder. A path cannot climb out of the vault.

## 2. The annotation log

`.delu/annotations/<note-id>.jsonl` holds one JSON object per line, never edited in place, only appended to. Each line has a `type` (`created`, `replied`, `state_changed`, `reanchored`, `edited`, `deleted`), a unique `event_id` and a time `at` in Unix milliseconds. The current state of a note's annotations is the fold of its events in order of (`at`, `event_id`). Folding is deterministic, so every device that has the same set of events shows the same notes.

Rules a reader must follow:

- A line that does not parse is skipped when folding, not fatal (a half-written last line is expected sometimes).
- Unknown `type` values and unknown fields are ignored when folding, so newer versions can add events.
- Lines are never deleted, except by the explicit "delete" event.

### Compatibility rule: ignored is not the same as erased

A version that does not understand a line **ignores it when reading and preserves it when writing**. This is the whole rule, and it binds every writer of a log, not only the merge:

1. A merge never decodes a line into a program type and encodes it again. It copies the original bytes of the line, so unknown event types, unknown fields, key order, spacing and number formatting all survive.
2. A merge reads only two things from a line: the id (`event_id`; `eid` in the graph log) and `at`, an integer. A line that has both is *keyed*.
3. Keyed lines: one per id. If two lines share an id with different content, the smaller (`at`, then line bytes) wins, so every device picks the same one. They are written in (`at`, id) order.
4. Every other non-blank line (not JSON, truncated, no id, no integer `at`, a future format that moved the id) is kept as it is, one copy per distinct line, after the keyed lines in byte order.
5. Only blank lines are dropped. Every output line ends in `\n`.
6. The result is the same for (a, b) and (b, a), merging it again with either input changes nothing, and merging three logs gives the same result in any grouping. It never produces a conflict.
7. A writer that rewrites a log (instead of appending) must start from the raw text of the file, never from the parsed events. Appending a new event never touches the lines before it.

Old and new versions therefore converge: an older Delu that merges a newer device's log hands every line it could not read back unchanged, and the newer device still sees its own events after the next sync. The one place two devices can lose information is two lines with the same id and different content, which should not happen because ids are unique; there the rule above picks the same winner everywhere.

**Merge: union by `event_id`**, as above. Implemented by [`merge_jsonl`](../../crates/delu-annot/src/raw.rs) in `delu-annot`, used by [`merge_annotation_logs`](../../crates/delu-sync/src/lib.rs) and by the graph decision log (`.delu/graph/relations.jsonl`, keyed by `eid`, `merge_logs` in `delu-graph`).

## 3. Merging two copies of a note

When two devices changed the same note, the merge needs the last version both had (the base), plus the two edits. [`merge_markdown(base, ours, theirs)`](../../crates/delu-sync/src/markdown.rs) does a block-aware three-way merge:

1. The note is split into Markdown blocks (heading, paragraph, list, quote, code, table, callout, and so on). A block changed on one side only is taken from that side. Blocks neither side touched keep their exact bytes.
2. If both sides changed the same stretch of blocks, the text is merged word by word, so two edits that do not overlap, even inside one paragraph, both survive.
3. Only overlapping edits are a clash: the same words changed differently, or a block deleted on one side and edited on the other. Different insertions at one spot are both kept.
   - The two sides are lined up with the base by what the blocks say, not by counting them. A block of a side stands for every base block whose text it holds or stands in place of, and only a block that does neither is new, so both halves of a split paragraph stay tied to it. A list item's number is not part of what it says. Blocks are compared by their words; in Chinese and Japanese, by pairs of characters.
   - Where one side split, joined or rewrote a stretch that the other edited, the stretch is one pair with each version whole, however many blocks each has. What both sides wrote the same at either end of it is written once, outside the pair.
   - A block that a side moved is not part of a version: it is written beside the pair, or the pair is widened until no word can be lost with either choice.
4. Frontmatter is merged key by key. List values such as `tags` merge as sets. A property both sides changed keeps one device's value (the first in device-name order) in the frontmatter, and the other's lines go into a clash pair right after the closing fence.
5. Every line keeps its own bytes. Line endings are never normalised.

### The clash pair

A clash keeps both versions inside the note, between three HTML comments. A pair has one of three forms:

- **Block:** each mark on a line of its own, with whole blocks between them.
- **Sentence:** the three marks inline in one paragraph.
- **Property:** an open and a close mark, no divider, right after the frontmatter. Several stand one after another.

A note is well formed when every mark belongs to a pair in one of these forms, in order, and no pair is inside another. [`check_clash_pairs`](../../crates/delu-sync/src/resolve.rs) is that rule, and every merge result passes it. The block form looks like this:

```markdown
<!-- delu-clash -->
One version of the paragraph.
<!-- delu-clash-also -->
The other version.
<!-- /delu-clash -->
```

Editors that render Markdown hide the comments, so both versions read as ordinary text there and nothing is lost if the person never opens Delupad. Delupad shows each version under a label and lets the person keep one or both. When the clash is one sentence, the same three tokens sit inline. A frontmatter pair has no divider. The versions are ordered by device name, so every device writes the same bytes. No second file is made.

The merge reports where each pair is (byte range in the merged text), the base and both versions, and the app reads them back with [`find_clashes`](../../crates/delu-sync/src/resolve.rs).

**No pair inside a pair.** With a base, a pair already in the note is taken or left as one unit. A change to the text one of its versions was made from goes into that version. Where an old pair has to become part of a new version, its marks come off and both of its versions stay in it. In a note, where one version stands whole in the other, the other is taken. Else a paragraph or list both have is written once wherever it stands, by cutting it out of the second one; headings, rules and code stay, and no other byte is touched. The two are mostly two readings of one stretch and not two sections, so what they share is in the middle as often as at the ends, and each later merge would write it out again. The cost is that a plain label both have, such as "Notes:", is there once. A note that already holds a clash pair and has no base to merge from is not merged: if one side holds every line of the other, in order, that side is the note; otherwise the other device's version stays at the path and this device's goes beside it as a second file. So two devices that each kept both, one after the other, leave notes that still read.

**Two additions at one place.** After a cut round or a restored server the base can be older than what both sides hold, so a text both have looks added by each. For two additions at one place in a note:

- Where the whole of one text stands in the other as one unbroken stretch, the other is taken.
- Else what both start with, and what both end with, is written once. This stops at a heading, a rule or code, which belong to what stands around them.
- Else both are kept whole, one after the other. A line they share in the middle stands in both: a doubled line costs less than two sections run together.

An addition that stands whole in a version of a new pair right beside it goes into a version of that pair. Two whole notes with no base share their start and end up to the first difference, a title too. Text files that are not notes share lines at the start and end only. Two people who write the very same paragraph at one place get it once: the texts cannot be told apart, and no word is lost.

**A line the note repeats.** Text is compared by what it says, so repeats of a line cannot be told apart. Where the note already holds a line and both sides change the text around its repeats (an empty "- [ ]", a "---", or the same short line typed again), the merge may tie them differently on each side and write one repeat fewer than the side that has most. At least one always stands, so no word is gone, and a line the note did not have stands as often as the side that typed it most. Telling repeats apart would need an id on every line, which a plain Markdown file does not have.

**The one double a restore may leave.** The server goes back to a backup, a device had synced text that the backup does not have, and it has since typed text of its own that no other device has yet. If another device merges first, it sends only its merge, so the version both had is not on the server as a base, and the lost text can stand twice in the note. Nothing is lost, and the person can delete the second one. No other text may stand twice after a restore.

**Old callouts.** Earlier versions marked a clash with a `> [!conflict]` callout and kept a conflict copy beside the note. Delupad still reads and clears those callouts, and new merges never write one.

### The conflict copy

A file that cannot hold both versions (not UTF-8 text, or one of Delupad's own files under `.delu/` with no rule in section 4) keeps this device's version at its path, and the other device's goes beside it:

```
<folder>/<name> (conflict <YYYY-MM-DD> <device>).<ext>
```

`<device>` names the device that made the other version, `<date>` is the day of the sync. Characters that file systems reject (`/ \ : * ? " < > |` and control characters) become `-`, and an empty device name becomes `device`. If that name is already taken, the device part gets a counter (`laptop 2`) so no earlier copy is overwritten. Example: `Essays/Map (conflict 2026-12-04 laptop).png`. Implemented by [`conflict_copy_name`](../../crates/delu-sync/src/strategy.rs).

## 4. Rules per file, the same for every method

| File | Rule |
|---|---|
| `.md` notes | Three-way merge (section 3). A clash stays in the note as a clash pair |
| `.delu/annotations/*.jsonl` | Union by `event_id`, lossless (section 2) |
| `.delu/graph/relations.jsonl` | Union by `eid`, lossless, same rule (section 2) |
| `.delu/format.json` | The larger epoch wins |
| `.delu/library/format.json` | One device's file is taken whole, never merged: the newer `format`, else the synced one. Each device creates its own, and a mix of two would not parse |
| `.delu/library/meta/<device>/00…3f.json`, the older `<device>.json` | For each item and field the later stamp, as the app reads them |
| `.delu/library/meta/<device>/device.json`, `.delu/library/.gitignore` | The synced one. The device it names writes `device.json` again when its name changes, and every new library has the same `.gitignore` |
| `.delu/graph/places.json` | The entries of both; where both have one, the synced one |
| `.delu/folder-order` | The synced file, then the lines of this device's that it lacks |
| Other UTF-8 text files | Merged by line and by word. Where both changed the same words, both versions of that line sit in a clash pair |
| Files that are not UTF-8 text, and other synced files under `.delu/` | Keep both: this device's file stays at its path, the other device's goes to a conflict copy beside it |
| One side deleted, the other edited | The edit wins and is kept. The person is told, nothing is deleted |
| One side changed, the other did not | Take the changed side. A deletion counts as a change |
| Both sides made the identical change | Take it |
| No common ancestor (two vaults that started apart) | Merge as if both sides had added every file, with an empty base |

A path is classified by [`classify`](../../crates/delu-sync/src/strategy.rs): `.md` (not a dot-file) is a note, `.jsonl` under `.delu/annotations/` or `.delu/graph/` is a log, the files under `.delu/` named in the table have their own rules, and everything else is "other". A note that is not valid UTF-8 is treated as not text.

**The app's metadata files** ([`own_files.rs`](../../crates/delu-sync/src/own_files.rs)). A device that joins with a copy of the library has every app file too, some of them older than the synced ones, and no last synced list. The rules above join them without a second file, and each is a pure function of the two files' bytes, so every device writes the same one. The shard's shape is `{v, items: {id: {field: [value, stamp]}}}`; at one stamp the larger value bytes win, and fields of the file that are not known come from the synced one. A shard or places file that does not parse gives way to the other one; where neither parses, the synced one stays. The union cannot see a removal: a field that its own device had dropped can come back, and that device drops it again when it next writes the shard.

### One name on every device

macOS, Windows and Android's shared storage take "trial.md" and "Trial.md" for one file. So **one name is one name on every device**: two paths are the same name when they are equal after Unicode case folding and canonical decomposition (NFD), as [ext4 folders with casefold](https://www.kernel.org/doc/html/latest/admin-guide/ext4.html) compare and as [APFS](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/APFS_Guide/FAQ/FAQ.html) does. No disk is probed: a Linux device follows the same rule, or its notes could not reach the others. Before paths are matched, the three lists (last synced, here, there) are settled, folders first ([`settle`](../../crates/delu-sync/src/names.rs), the one place that holds these rules):

1. **A folder** has one spelling: that of the side that renamed it, theirs where both did. A new file in a second spelling of a folder that is still there is no rename of it.
2. **One note.** Every file in a list carries its note's id (section 7.4). Entries that share an id are one note. Its path is that of the side that moved it from the last synced path, theirs where both did; a difference only in how an accent is stored is no move. The last synced list and the other side follow, and the texts merge as always, so an edit goes with its note to whatever name it has.
3. **A note that is gone on one side.** Gone there and unchanged here, it is deleted here; where another note now has its name there, the file here takes that note's spelling and is overwritten as a plain change, its version kept first. Gone there and edited here, the edit wins and the note keeps its id. Gone here, the same with the sides swapped; where the name now belongs to another note there, the last synced entry is dropped, so that note is never read as deleted here.
4. **Two notes, one name.** They are joined to one note in two cases only: neither is in the last synced list and the paths are exactly the same, or differ only in how an accent is stored; or neither is in it and the bytes are the same. Both versions are kept. Otherwise both stay, as [Dropbox keeps both](https://help.dropbox.com/organize/case-conflict), and one takes a number: "Meeting" and "meeting (2)". The note that has the name in the synced copy keeps it (between two heads, the first head's), else the one the last synced list has there, else the first in byte order. The number is the first free one from 2; a name that already ends in one, "Meeting (2)", counts on from "Meeting" where that is taken too. A note of another folder never gets a number, and nor does a note whose capitals were changed.

So no list holds one name, or one id, twice after a round. Pictures and other files follow the same rules.

Delupad's own files under `.delu/` are left out.

**Links follow a move.** Links ignore case, so a new spelling needs nothing, but a link to a note given another name, a number included, would now mean nothing or another note. They are updated as after a rename in the app, at once and before the round writes anything: every link on the disk then means this device's file. The device that renamed the note made the same change, and two identical changes are one. The round scans again, so the changed notes go out with it. An Obsidian vault set not to update links is left as it is.

Settling is a pure function of the lists, so two devices settle the same way and nothing bounces. A rename reuses the file's blobs, is published whole or not at all, and is never counted as a delete. On the device, each file is renamed before anything is planned, its version kept first as before an overwrite, and never onto another file: two files that trade names go through a free numbered one. Where a rename is refused, or the folder still lists the old name after it, both spellings are skipped and nothing is written over either; where other files had moved already, the round ends there and the next reads the folder afresh.

**What a list left out** (section 7.2) is named by path, and the name moves with the note. A device that has not heard of the new name finds its own entry by the note's id, so it still knows that its text is the named one. Only a text that cannot be read is left out: a file this device could not write is not.

**One name, one entry, however a round is cut.** Replayed commit records go into the saved base when a round starts, before any rename. The disk is renamed next, then the base is saved with the server's current spelling of each name, and only then is the round's first record written, keyed the same. A published list has one spelling. A file this device could not write, or has not sent yet, is published as the merge of the heads has it (section 7.4), and so is every name it trades with in a rename made on this device; this device's base keeps the old entry, also when a resend applies the change later, so its next round merges what is on its disk against the published file. A folder's new spelling is sent for all that is in the folder or for none of it, and a file of a skipped name is not sent under its other spelling: on a disk that ignores capitals, renaming one file can change what the others are listed as.

| Cut after | What the next round sees |
|---|---|
| Their rename is made on disk, base not saved | The host says the note moved; without ids, a file at the path the note has there is that note |
| A renamed file is written, the record of it not saved, also when typed into since | The host's id: the same note. The apply intent gives its merge base |
| Some of two trading files have moved | Each note is found by its id, and the trade is finished. A picture in its place is taken; one may stay as a numbered copy |
| The base is saved, or some records are written | Base, disk and ids agree |
| Our rename or number, before it is published | The host's id: our note, moved |
| Published, state not saved | Their list has our path and id: the base moves |
| A new note uploaded, not published | No list has its id, and it gets another |

Where a file will not take its number, it is left under its name and the other note is listed as a skipped file.

The library gives a renamed note its new path as each file is renamed, so its versions, colour and place stay with it, and the app reads the index again before it looks at an open note's file. An edit saved in the instant between the two writes the old name and both texts stay, the new file numbered at the next round. An app killed in that instant keeps both notes, but links to the numbered one are not updated.

### Which note a file on this disk is

A disk has no ids, but the note store does: it knows which note a file is, through renames by the app and by other programs. The engine asks it ([`HistoryHook::note_ids`](../../crates/delu-sync/src/engine.rs): path to an id that stays with the note) and never guesses from text. Shared lines and equal bytes prove nothing: a note pasted into another, or one made from the template of a deleted one, would be taken for it. The host's ids mean nothing to the engine and never leave the device. A host that answers `None` has no ids, and a path is its note.

**What the note store can promise.** It lists the folder when it is asked, so a rename made a second ago, or while the app was closed, is in the answer.

| Case | The store's answer |
|---|---|
| Renamed or moved in the app, or by another program | Same id (outside the app by the file's number and birth time) |
| Moved aside by another program and a new file put at the old name before the store looks | The id stays at the path: the new file has it, the moved one is new |
| The same in the app, or after the store saw the move | The moved note keeps its id, the new file gets another |
| Deleted and made again under the same name | A new id when made in the app, the old id when found on the disk |
| A copy, or a file restored from a backup | A new id at a new path, the id of the path at its old one |
| A deleted note's id on another file, because the store found the name again, or paired a git delete and add by their text | The answer marks it: `id'` for an id that is also in the Trash, `id+n` for one paired by text `n` times |
| Two devices find one file | The same id, made from the path |
| Another device's record for the path arrives | The id at the path can change to the older one |
| A disk that numbers no files (the web build) | Renames by other programs are not known |
| Pictures and other files that are no notes | No id |

So an id proves a move, and only a move: at the same path the path decides.

**The port.** The app opens a store and lists the folder without reading notes. A folder that is no library answers `None`. A store that will not open ends the round before anything is sent: read as unknown, every rename would go out as a delete. The pass after a git sync pairs a removed note with a new file by their text and counts it in `.delu/library/local/<device>/paired.json`, which is never synced. After a Delu Sync round the pass pairs nothing by text: the engine has said what was renamed, so what it removed was deleted.

**The tie.** The state holds, beside the last synced list (the base), the host's id of each note in it, saved in the same write. It is asked for after the scan, only when there is something to tell, and again at the end of a round that wrote files, so that a note which has just arrived is followed when renamed. A rename between the scan and the answer makes the round scan and ask once more, and then end as a cut round does. A name the first answer had, for the same note, that the second scan still does not see is no file and is passed over: a store can go on naming a note in a folder the app ignores.

**The rules** ([`known_notes`](../../crates/delu-sync/src/names.rs)), in this order, each note given once:

1. The file is not as last synced, and its path and bytes are exactly those of their list: their note. It came by git or iCloud, or a cut round wrote it.
2. The file's host id is tied to a note whose synced path is another one: it is that note, moved.
3. The path is in the base: that note, however it reads now.
4. Their list has a note at this path and no file here is it: that note. A cut round renamed it on a host without ids, or it is a picture.
5. Else it is new.

A cut round also leaves an apply intent for the file it was writing (path, hash, their entry). It gives the merge base of a file that holds a merged text, and says nothing about which note a file is.

**When an id tells a move.** A file at another path with the same id is that note, moved, only when the other side's history holds every change this device last synced, named by id and hash. Otherwise the history was not seen: a removal started a new one, the server was restored, or a removed device's summary stands in for it. Files are then matched by path, as if they had no ids, and ids are only carried. After a removal, the id of a note whose path the new history lacks is dropped with its base text.

Matched by path, a file here and their file at its path that share no id are still known to be two notes in two cases. (a) This device's last synced list holds both ids: both stay, one numbered. (b) Their list has our id at another path: our note lives there, and the edit goes with it. Where neither holds, nothing is known and the two are one file by path. Its last synced text is then no ancestor of their file, so an edit made here is joined to theirs with both texts whole and marked, never merged into it unsaid. A note renamed here, across history this device has not seen, is matched by path the same way: the old name goes there if nobody edited it, and stays beside the new one if somebody did. So a paragraph one device removed can come back where another moved the same note across a removal.

**The limit.** None of these loses text.

1. Another program moves a note aside and writes a new file at its name before Delupad looks: the path wins. Programs that save by moving the old file away and writing a new one do just this, and there the path is right.
2. Deleted and made again at the same path between two rounds reads as a rewrite.
3. A rename the host cannot know is a delete and a new file, and an edit made elsewhere brings the old name back: the web build, a picture, a rename git or iCloud made, and a file replaced and then renamed by other programs before Delupad looked. Where git carried the rename and both devices then edited the note before Delu Sync ran, it can end as two notes, one numbered.
4. Two notes that a round brought and was cut before saving have no tie yet: swapped before the next round, both read as rewritten.
5. A trade of two pictures cut in the middle can leave a numbered copy.
6. Across unseen history a renamed note can come as a second one.
7. If the store's id for a note changes and the note is renamed before the next round, the rename reads as a delete and a new note.

### Conflict copies made by other tools

A folder-sync tool that cannot merge leaves a copy next to the original. Delu recognises these names and finds the file they belong to, so the app can offer the same merge view (the base is unknown, so it is a two-way merge that keeps both versions):

| Tool | Name | Original |
|---|---|---|
| Syncthing | `name.sync-conflict-20261204-101500-ABCDEFG.md` | `name.md` |
| Dropbox | `name (conflicted copy).md` or `name (Ann's conflicted copy 2026-12-04).md` | `name.md` |
| Delu | `name (conflict 2026-12-04 laptop).md` | `name.md` |

[`detect_conflict_copy`](../../crates/delu-sync/src/detect.rs) does the recognising; `SyncBackend::conflict_copies` lists them in a git vault. The merge view itself belongs to the app (`apps/delu-pad/src/delu_sync/`; `delu_sync::find_clashes` and `apply_clash_action` read and clear the clash pairs).

## 5. Built-in git sync

An optional switch. The app commits after 2 minutes without edits and on quit, then pulls and pushes to any remote the person chooses (GitHub, Gitea, Forgejo, a server of their own). The person never sees a git word: no "commit", "branch" or "rebase" appears in the UI, and git's conflict markers never appear in a note. Errors have plain-English messages (`Error::user_message`).

**Repository.** The vault folder itself is the repository (a repository further up the tree is never used). A fresh folder is initialised with branch `main` and remote `origin`. An existing repository keeps its current branch.

**`.gitattributes`.** The app makes sure it holds the line below, appending it to an existing file and never duplicating it. It lets git itself union annotation logs for anyone who runs git on the folder by hand:

```
.delu/annotations/*.jsonl merge=union
```

**Commits.** One commit holds every change since the last (new, edited and deleted files) to what section 1 says travels; a person's own `.gitignore` leaves out more. A file that does not travel but is already in git, as an earlier version committed it, is taken out by the next commit: it stays on disk, and earlier commits are not rewritten, so the git host keeps those copies in its history. The author is the device name, the time is passed in by the caller. Nothing is committed if nothing changed. Debounce: [`CommitDebounce`](../../crates/delu-git/src/debounce.rs), 120 s after the last edit, and immediately on quit if anything is pending.

**Sync.** One call does, in order:

1. Commit pending edits.
2. Fetch the remote branch.
3. Integrate. What the remote holds that does not travel is left out of what is taken, so another device's state is never written here, and a commit takes it out of git before the push:
   - remote empty, or we are ahead: nothing to take;
   - the remote is ahead and we have nothing it lacks: fast-forward (files are updated);
   - both sides have new commits: merge **with Delu's rules, path by path** (sections 3 and 4) on the trees of the two heads and their common ancestor. Git's own merge is never used, so there are no git conflict markers. The result is a merge commit with both heads as parents, then the folder is updated;
   - if the merge result equals the remote's version (our only change was already there, such as the attributes file on a new device), the remote head is taken as it is, with no merge commit.
4. Push. If the remote moved in between (someone pushed), start again from step 2, up to 3 times, then report "changed while syncing".

The folder is updated with a *safe* checkout: a file the person changed since step 1 is never overwritten. The sync stops with "files changed while syncing" and can simply be run again. Renames are not detected: a rename is a delete plus an add, and the "edit beats delete" rule keeps the content either way.

**Report.** Each sync returns what it did: the commit made, whether anything came in (nothing, updated, merged), whether it pushed, which notes were merged and which files need a look (kind: same text edited on both, file edited on both, edited and deleted) with the path of any conflict copy. The conflict banner reads this.

**Credentials.** Never in the repository, never in a settings file, never in an environment variable.

| Remote | Credential | Where it comes from |
|---|---|---|
| HTTPS | Access token | `SecretStore` key `git-token:<host>` (the OS keychain on desktop), sent as the password with a user name from settings (default `git`) |
| SSH | SSH agent | The running agent (`SSH_AUTH_SOCK`, Pageant). Tried once per operation |
| SSH | Private key | `SecretStore` key `git-ssh-key:<host>` (PEM text, no passphrase). Tried once, then the agent |
| Local path | none | Used by the tests, against temporary bare repositories |

`<host>` is the remote's host name in lower case. Each credential is offered at most once per operation, so a wrong token ends in "sign-in was refused", not a retry loop.

**Platforms.** Native only (desktop and Android). The web build has no git sync because git hosts send no CORS headers. A browser vault is synced by the folder it was opened from, or by Delu Sync.

## 6. External folder sync and the watcher

With Syncthing, iCloud, Dropbox and the like, the app does not merge anything itself on arrival; the other tool puts files in the folder. The app:

- watches the folder (debounced, about a second) and re-reads what changed; notes changed by another program are re-indexed and their annotations are **re-anchored** from the old text to the new text, using the same anchoring rules as for the app's own edits. Nothing is written to the note;
- re-reads the whole folder on start and whenever the watcher reports lost events;
- recognises conflict copies from those tools (section 4) and offers the merge view.

[`VaultWatcher`](../../crates/delu-native/src/watch.rs) reports changed and removed paths, skipping `.git/` and temporary files. On Android the shared-folder API cannot be watched, so a shared folder is re-read whenever the app opens; app storage plus built-in git is the recommended mode there.

## 7. Delu Sync

Optional end-to-end encrypted sync of **whole encrypted files**. It carries the same files with the same merge rules (sections 1 to 6), and the merge happens on the devices, never on the server. The server is a deliberately dumb store: encrypted blobs in, sequenced change list out. Anyone can write one, and the reference server (`crates/delu-sync-server`) is MIT and self-hostable ([how to run it](../sync-server.md)). The app has no built-in server: the person types the address in Settings › Sync, as for a git remote. The web build, and a beta build on a system where Delu Sync has not been tried (today Windows), show its row greyed out; so does a beta build for git sync. `apps/delu-pad/src/delu_sync/gate.rs` decides both. The code is the reference for every detail below: `delu-crypt` (envelopes, keys, pairing, slot), `delu-sync` (manifests, planner, engine), `delu-sync-server` (the handler and its stores) and `apps/delu-pad/src/delu_sync/`.

### 7.1 What it promises

File contents and file names stay confidential and tamper-evident against everyone except a device enrolled in the vault, and every change says which device made it (§7.2 "Who a change counts from"). A server that rolls history back, reorders it or swaps blobs is detected by an up-to-date device (the manifest parent chain, a locally pinned head, and the last change-feed row the device saw, §7.6). That is detection and not prevention: a malicious server can withhold or delete data. It does not protect against a compromised device or OS, against the host that serves the web build (which serves the code that runs in the tab), or against a server that refuses to serve.

The server sees blob sizes (padded to a multiple of 16 KiB, a list of changes to one of 1 KiB; files over 1 MiB are fixed 1 MiB chunks), request times and counts, a `vault_id`, device public keys and fingerprints, and client IP addresses. It never sees file names, text, or the manifest. The 1 KiB step tells it roughly how many files one change names, in steps of about five: it already saw the files sent just before the list, their sizes and the sender, so what is new is the size of a change that sends no file (a rename, a move or a delete of many notes). Uploads happen on the existing edit debounce, on background and on quit, never per keystroke.

### 7.2 Keys, pairing, recovery

| Key | What it is | Where it lives |
|---|---|---|
| Device signing key (Ed25519) | Signs every request, every change, key records and the device's own wrap key | `SecretStore` (the OS keychain; a non-extractable-at-rest key in the browser) |
| Device wrap key (X25519) | Receives the vault key during pairing and after a removal | Same |
| Vault key `VK` (256-bit random), one per key epoch | Encrypts every blob and manifest | Only as wrapped copies: per device, in the recovery slot and in key records. Never on the server in the clear |
| Recovery key (128-bit, generated) | Unwraps the recovery slot when no enrolled device remains, and the key records after it | Shown while setting up. Until "Turn on sync" has succeeded, the creating device keeps it, with the prepared vault, in its `SecretStore`, so that a copy saved before "Not now" still opens the vault ([sync-server-button.md](sync-server-button.md), slice 7); then it is deleted and never stored again. Devices keep only an X25519 public key derived from it |

**One entry per library** (decided 31 December 2026). Everything a synced device needs is one `SecretStore` entry, `delu-sync/<library>/device`: a version, the two private keys, every vault key it has (wrapped), the device list it verified, the devices it knows were removed, the rollback anchor and whether the copy is made ready but not turned on. macOS asks a person about each entry an updated build reads, so one entry is one question. Two more exist only for a while: the key kept until sync is turned on, and a new identity that a Restore under way waits to give the device. The setup password is its own entry per server, read only to talk to that server.

A change is a read, an edit and one write, with three rules. One lock is held from the read to the write, so a sync and an approval cannot undo each other. A read that fails or does not parse never leads to a write: it is an error the person sees, never a reason to start over. Only setting up, joining and Restore make the entry, so a late write cannot bring back a deleted one, and a write for another identity is refused. A join, a Restore and a key change are one write each.

**How long a device holds its keys.** Desktop and Android read each stored entry once and hold it in memory until the app quits, sync is turned off, the device loses its place in the vault or Delupad's data is removed: a key store that asks the person at every read would otherwise ask again in every round. A write or delete goes to both. An entry that is not there is read again each time, and a refusal is never held as a value. Each value is wiped as it is dropped. The browser build reads its own store every time.

- **Creating a vault.** The first device generates `VK`, its key pairs and a recovery key, and shows the recovery key once, beside the server's address and the Library ID (the vault id), with save-as-file, and print where the app can print. The saved file and the printed page hold all three, each on its own labelled line (`Server address:`, `Library ID:`, `Recovery key:`), and say that whoever has the three can read the notes. The file is readable by its owner only, where the system has such permissions. Creation completes after the person confirms they kept it. The recovery slot is an XChaCha20-Poly1305 envelope of `VK` under `HKDF(Argon2id(recovery_key, salt), "delu-sync-slot-v1")` (64 MiB, 3 passes, 1 lane, bound into the AAD; clients refuse a slot outside 16–256 MiB or 1–4 passes), at most 4 KiB. The server stores the slot and `enrol_pub`, an Ed25519 public key derived from the recovery wrapping key (never from `VK`, so a removed device that kept `VK` cannot enrol again). It also stores `recovery_pub`, the recovery public key every later removal wraps the new key to, as the creating device sent it.
- **Pairing a device.** No account, no email. An enrolled device (Settings › Sync › Add a device) opens a pairing session on the server (10-minute expiry) and shows a typed 8-digit code, the vault id and the pairing id. On the new device the person types the server address and those three values. The two devices run SPAKE2 over the code, and the key that comes out seals the messages between them. The new device's message (version 2) carries its public keys, its name and its signature over its wrap key. The enrolled device shows the new device's name and fingerprint for the person to approve, then sends back a sealed, signed wrap (version 2, 379 bytes) of the newest `VK`, its epoch, a head manifest id, which the new device pins as its rollback anchor, and the recovery public key. The head is the newest the adding device has pinned (a new device therefore refuses a server that shows an older state), taken once when the invite is made and signed again at the approval, so a round in between changes nothing. A device that has synced nothing gives the head it was given. Where the saved head is of a history from before the last removal, it gives the root of the new one. An app from before this gives the first head it ever had, and a new device takes that too: a new device moves a pin of an older history to the root, and keeps any other ([sync-clearing.md](sync-clearing.md) §5). The server refuses an approval for an older epoch. The server never learns the code, so it cannot plant its own key. The new device's name travels only inside this sealed message and in the encrypted device list, so the server never learns it; a device starts named by its kind ("Mac", "Windows PC"), never by the computer's name, which may hold its owner's. Git sync writes the same name into each commit, where the git host reads it. The enrolled device can copy one line with the server address, the vault id and the pairing id, to paste on the new device. It never holds the code: none of the three is a secret from the server, and joining still takes the code and the approval against the fingerprint. Before approval either side can end the session, so that the other is told at once and the invite takes no further message: wrong digits, "They differ" or Cancel on the adding device (a signed `POST …/pairings/{id}/end`, reason `digits` or `refused`), and Cancel on the new one (`POST …/pairings/{id}/join/end`, which carries the first message of its digit exchange as proof; the server records `stopped`). Wrong digits end the invite at the first try. The adding device reads the ended session on its signed poll, the new one on `join-status?proof=…`; to anyone else an ended session answers like an unknown one. The reason only chooses the sentence on screen: no key is ever sent because of it. A server without these routes answers not found, and both screens wait out the invite as before. **There is no QR pairing in the app:** `delu-sync` still implements a QR exchange (a 256-bit secret and the approver's fingerprint in the code), but no screen draws or scans one.
- **Recovery.** For when no enrolled device is left. One paste of the saved page fills in the server address, the vault id and the recovery key, and the server's name is shown before anything is sent; the three can also be typed by hand. A file saved by an earlier build holds the key alone, and the other two are typed. A device that still knows the server and vault of the library that is open asks for the key only, and refuses a page made for another server or vault, saying where that page does open. A device keeps one server; a new library on it takes the page of another vault on that server. The new device unwraps the first `VK` from the public slot, signs a server challenge with the enrolment key over the list of devices to keep, enrols, and follows the key records to the newest key with a secret derived from the recovery key (`"delu-sync-recovery-wrap-v1"`). A device that was enrolled before recovers with new device keys. Recovery has no rollback anchor, so its first round trusts the history the server presents.
  - **Who stays.** Before anything changes the app reads the device list with the enrolment key itself and shows the other devices with nothing ticked. Every device left unticked is removed, and every invite, in the same transaction. If the list cannot be read, all go. The request is sent only once the device has read what it needs, and once more, the same, if the reply is lost.
  - **Who gets the new key** (decided 25 December 2026; [sync-recover.md](sync-recover.md)). This device and the ticked ones, each under the wrap key it signed itself, as read before the person chose. Nobody else, whatever any list or the server says later. The choice is saved in one write with this device's keys, tied to the key number at Recover, and ends in the write that saves the next key. The change is part of Recover and comes before the first-sync question. Until it is made this device only reads, takes a next key only from a ticked device and only one wrapped to ticked devices and itself, and offers **Try again** and **Make a new copy**. Where no change can follow (a record the recovery key cannot open), Recover says `owes_change: false` and nothing is held. The server meanwhile adds no device and takes no other device's removal (`recover_waiting`); that keeps an honest person from being surprised, and nothing depends on it. A later Recover replaces an earlier one that has not finished.
  - **A record that does not open.** A record that cannot be read or opened, or records past what a device reads, end the reading at the last good one. That device then only reads: newer changes may be missing, and the app offers Start over.
  - **Deleting with the key.** The same challenge, signed under its own label, starts the 7-day delete on `…/recovery-delete`. Only the recovery key cancels it: by recovering, or by `…/recovery-cancel`, which signs nobody out. Deleting and cancelling read no list of changes.
- **The first round on a new device.** After pairing or recovery the app reads the synced copy without writing anything, says how many notes exist on both sides and how many of them differ, and waits for the person to turn sync on. The count puts every note on either side in exactly one of four groups: the same, differs, only here, only in the synced copy; the sheet words the first two. Identical notes stay as they are. A note that differs is merged (section 4): a change on one side only is taken, and where the merge cannot choose it keeps both versions inside the note.
- **Removing a device.** Everything saved from then on is sealed with a new key the removed device never sees. An enrolled device syncs, publishes the device list, uploads the **root** of a new history sealed with the new key (below, "A removal starts a new history"), then sends one signed request (`POST …/epochs`) naming the devices to remove, the devices that stay, how far it has read, the root, and carrying a **key record** for the next epoch. The server refuses the request when a device that stays has sent a newer manifest (`changes_arrived`); the client reads again and tries up to three times. What a device being removed sends does not count, so it cannot put its removal off, and a refusal leaves nothing behind. It takes the sender from the signed request, not from the file. What that device sent after the remover last read is not in the new history: it stays in the device's own files, and a device that had already taken it keeps both texts (rule 3 below). Any device may remove any other, so of two the first one wins. Otherwise the server deletes the public keys of **every device that does not stay, named or not**, says which in its reply, stores the record, lets the named root into the feed, drops every other manifest not in it, and from that moment refuses a new blob or an approval sealed under an older epoch (`stale_epoch`). Every call checks the device record, so the removed device's reads and writes stop at once. It keeps any ciphertext and keys it already had: files that have not changed since stay under the old key, and the app's copy says it keeps what it has.
  - **The recovery public key** a removal wraps to was derived from the recovery key on the device that made the vault, and on one that recovered. A paired device was handed its copy by the device that added it, which could have handed over its own. So a paired device compares its copy with the server's before it removes anything, and refuses when they differ, naming the device that added it. Removing from the first device, or recovering with the recovery key, needs no comparison, so neither a wrong copy nor a server that lies about its own blocks a removal for good. A server and the adding device acting together defeat the comparison.
  - **The key record** holds the new `VK` wrapped to each remaining device and to the recovery public key, the previous `VK` sealed under the new one (the key chain, so older files still open), the root of the new history (its blob id and the SHA-256 of its envelope), the removed fingerprints, the SHA-256 of the record before it (zeros for the first), and a confirmation tag, HMAC-SHA256 under a key derived from the new `VK`. All of it is signed by the removing device under `"delu-sync-record-v2"` with the vault id. The tag stops a removed device, which can sign, from writing a record again with other names in it for an epoch it was removed at: it never had that key. It does hold the keys of earlier epochs, so the tag alone would let it write one of those records again. The hashes stop that: each record pins every one before it, and the newest is tagged with a key the removed device never had. MLS binds each epoch to the ones before it through its transcript hash ([RFC 9420 §8.2](https://www.rfc-editor.org/rfc/rfc9420#section-8.2)).
  - **Who gets the key.** Only devices on the server that are also in an encrypted device list this device has opened, under a wrap key the device itself signed. Each entry carries that signature (as an MLS KeyPackage is signed with its owner's key), so neither a list written by the device being removed nor a server that agrees with it can put another key under a device's name. A device whose entry was altered puts it right the next time it syncs.
  - **No device is left without the key.** A device on the server that cannot be given it (in no list this device has opened, or listed without its signature) is removed in the same record. The app names each one before the person confirms. One that turns up after that (added while the removal is made, or met by **Merge and sync**) is signed out by the same request and never silently: the result says "1 other device was signed out too. Add it again if it is yours.", and it is gone from the list. Nothing on such a device is deleted; it can be added again.
  - **Following it.** A device sees the new epoch in the change feed, fetches the records, checks that each names the hash of the one before, and takes a new key from one only if it is signed by a device named in a list sealed under a key it already holds, not removed by an earlier record, its chain link opens to that key and its confirmation tag holds. A record of an epoch the device already holds is believed if it carries the tag made with that key, whoever signed it, so that a server hiding the list that names the signer cannot hide the removal with it. The records come 16 to a reply. The new keys are saved in the same `SecretStore` entry as the old, before anything is sealed with them.
  - **A removed fingerprint stays removed.** It is left out of every later list and wrap. The device can only come back with new keys.
  - **Turning sync off** on a device keeps its record and keys. A device cannot remove itself and the last device cannot be removed; **Delete vault on server** deletes everything.
  - **The recovery key.** It opens the new keys too. If it is saved on the removed device, the app offers to make a new synced copy and then delete the old one with that key (gone after 7 days, and only that key cancels it). It gets a new recovery key, and the other devices are added again.
  - **What it cannot do** is listed below ("Limits").

#### A removal starts a new history

The old history is closed at a removal and one full copy of the library, the **root**, starts the next one. This is the shape of an MLS epoch ([RFC 9420 §3.2](https://www.rfc-editor.org/rfc/rfc9420#section-3.2)) and of what joining does: take the shared copy, bring your own files to it, delete nothing you cannot account for. No change is ever judged afterwards: it is in the new history or it is not.

1. **A removal starts a new history.** The remover pulls, and builds a snapshot manifest of what the server's history merges to: nothing it has not sent yet. Its parents are the old heads, each with the SHA-256 of its envelope, and it carries the device list without the removed devices. It is sealed with the new key under its own envelope kind (§7.3), and the key record names its id and hash. Both arrive or neither does (§7.5). A change from a newer version stops the removal ("Update Delupad, then remove the device."), unless a device being removed signed it. Changes another device sent that are not yet merged make the remover sync again and retry.
2. **A device that holds the new key applies nothing sealed with an older one**, whoever sends it and whenever. It folds the history from the root. A root that is not the bytes the record names, not signed by the record's signer, or that does not open or read, is refused and nothing changes.
3. **The last-synced copy still counts as a merge base if the new history has seen it**, or for a file that is the same in both. Any other file is treated as when joining: different texts are both kept and nothing is deleted.
4. **If the new history has not seen it, a device puts back what it wrote itself.** For each note a removed device changed in the history this device had synced, and the new one does not have that change, the newest version this device wrote underneath it is written beside the note, never over it, when it holds a line more often than each of the two notes does. The copy is an ordinary file and syncs like one.
5. **Everything in the new history counts.** A removed device never had its key, so nothing has to be refused.

**Has seen** is checked, not taken from a clock. A device keeps the heads it last synced with their hashes, and walks the root's parents, each named by id and hash, until it has reached every one of them. A manifest the server does not have, or one that is not the bytes it was named as, leads nowhere, and the history counts as not seen; so does a walk past 20,000 manifests. A walk the server's read limits cut short carries on where it was the next round. A change counts as seen only when this device really folded it, so two more rules hold. The heads a round folded are saved before anything of them reaches the last-synced copy. And a summary signed by a device since removed is followed only when it holds every file as this device last synced it, the same bytes (a file it lacks counts as changed): its files need not come from the changes it names, so naming them proves nothing, and what it names is still searched for the words this device wrote (rule 4).

With an honest server the answer is yes, because the server refuses a removal made from an old view and anything sealed with the old key afterwards, with one exception where a person sees both texts although nobody did anything wrong: a device that has not synced since before a summary the removed device wrote, where a file it holds has changed since, keeps both texts and says notes may have come back (a note deleted meanwhile can come back, and one deleted elsewhere can stay deleted, with this device's edit kept beside it). Otherwise edits, deletions and moves made offline merge as usual. A device added or recovered afterwards reads from the root and needs nothing older. Two removals unheard are walked in one go.

**Merge and sync** removes a returned device with a root built from what the server holds, never from this device's merged files: nothing is uploaded under a key a removed device holds, and this device's own changes go out afterwards under the new one. No round can run there, so two versions the server holds that no device had joined are joined entry by entry: where both changed a file, one of them is taken and the root does not name the other as a parent, so a device holding it keeps both (rule 3). The price is that a third device can be left with one more version kept beside a note. What a removed device wrote on a restored server is not dropped: that server cannot show which side of the removal it was written on. It is carried into the new history, nothing this device holds is replaced by it, and the card says notes may have come back. Who made a removal is read from its signed record, whenever a record is taken. So a removal this device only heard of from a history the server no longer holds does not bar the device that signed it here, and a device that was shown a false removal gets back; a removal the person made on this device still does.

**What a person sees.** Normally nothing: the device that removes sends one extra upload (about 1.5 MiB at 10,000 notes) and each other device downloads it once; no note or picture is sent again. After a restored or dishonest server some notes can show both texts or appear twice, and a note deleted or moved can come back. Nothing is deleted. A device where that happens says so once: "Some notes may have come back after a device was removed. Nothing was deleted."

#### What cannot be read

A change or a file the server cannot give whole is a problem of that change or that file, never of the round. It does not stop the other devices, and it does not stop a removal, so no device can make itself impossible to remove by what it sends.

- **A change** that is missing, carries no signature that holds, does not open or does not read is left out, with all that is built on it, and is never counted as seen. It is read again when something new arrives: another change, or a new key, key record or list of devices (a device added a moment ago can look the same until its key is known). Nothing is sent over it without joining: once it can be read, both texts are kept. A change from a newer version is not left out: the round stops and asks for the update. The card says, once: "A change from another device could not be read, so it was left out. Your notes are unchanged."
- **Nothing of the other devices arriving** is not a healthy server. One change left out after others of theirs were read is only left out. More than one in a row since one of theirs was last read, or one where none of theirs was ever read, says so on every round until one of theirs reads again: "Your other devices' changes cannot be read from this sync server. Your notes here are unchanged. Check the server address, or ask whoever runs the server." Rounds go on, this device keeps sending its own changes over what it can read, the sidebar shows the sign, and the card offers **Sync now** and, beside it, **Start over…**. A change that cannot be read names no parents anyone can check, so the rule counts what arrived and not the server's heads.
- **A device list** nobody can read names nobody.
- **A file whose content** the server does not have, or holds bytes that do not open, is left as it is on each device. The card says, once: "“Plan.md” is missing on your sync server, so your copy was left as it is. To send it again, save it on the device that changed it." (or how many files, with their names in the log). An unchanged save sends nothing: the file is sent again when its text changes.
- **A version left out is named.** Whoever publishes a file list without a version it could not take in names that version's hash beside the path. The name stays in the shared list, through every change, summary, merge and root, until a device that holds the version has merged it. A device whose base is a named version has no base for that path: both texts are kept and nothing is deleted. A removal is one such case: it checks the files that changed since the remover last synced and those already known to be missing, and the root keeps the last good version of such a file, or leaves it out. A file that could be read and only not written here is not left out: the list has the merge's own entry for it (section 7.4).
- A change this device has already folded that can no longer be read is a server that went back (§7.6).

The card shows one of these lines at a time, the newest, until the person closes it.

What this does not cover:

- A version no remaining device holds is lost. Its name stays in the list, about 100 bytes.
- While a file's newest version cannot be read, edits and deletions of it on other devices wait, until it is saved again or a removal starts a new history.
- After a crash, or where two devices held the lost version, a text can be kept twice.
- A member can name versions falsely. That makes copies and deletes nothing. A member that leaves a name out deletes like any edit of its own, until it is removed; a device that had the text keeps it in History.

#### Limits

What a stolen device that is still added can do, and the design that ends it: [sync-hostile-device.md](sync-hostile-device.md).

Only a dishonest or restored server gets a removed device further than this.

1. Until a device hears of the removal, the removed device working with a dishonest server can still feed it changes. Words it adds that way can spread to the other devices once that device hears. Its cuts and deletions do not.
2. What the removed device did before the removal, and the remover saw, counts, deletions included. History holds the old text.
3. A server that never passes on the removal keeps that device on the old history, sealing under the old key.
4. A member who is not yet removed, the remover included, can change or delete notes, as any member can. The new copy is signed, so a server cannot make one up.
5. A version a device wrote is put back from the text the server or that device still holds. A server that has lost or withholds it leaves those words in History only.
6. A person who has only the recovery key can be shown a history that ends before the removal and continues under the removed device's keys.
7. A server restored from before a removal lets the removed device in again until a device that knows of the removal presses **Merge and sync**. What it writes there meanwhile, and what it sent before its removal and a device had not read, is taken as any device's: a device that has not heard of the removal applies it, its cuts and deletions too, and Merge and sync carries it into the new history. So is what such a device had applied from a dishonest server before the restore (limit 1): after it merges, that goes out as its own change. The same restored or dishonest server can show a device a removal of the remover, signed by the removed device, which Merge and sync then believes. If this device only heard of the removal, pressing **Merge and sync** on such a server can hand the key to the removed device, which then reads everything written afterwards, until it is removed again. In plain words: restoring an old copy of the server lets a removed device back in until it is removed again. What it deletes meanwhile can leave your other devices' notes too, and History keeps it. So can a word left out of a file list it sent before its removal that claimed more than it held: a device that could not read that file then takes the list later, and the word stays in that device's History. After a restore, remove that device again before you carry on: **Merge and sync** on a device that had heard of the removal does that first; where none had, remove it in Settings.
8. A paired device trusts the device that added it and the server not to agree on a false recovery public key. MLS (RFC 9420) has the same dependence on its delivery service for withheld commits.

#### Signed changes

Every manifest is signed by the device that made it (§7.3). File blobs carry no signature: a signed manifest names their ids and the SHA-256 of each file. MLS signs every message with its sender's key and not only with the group's ([RFC 9420 §6.1](https://www.rfc-editor.org/rfc/rfc9420#section-6.1)); Signal signs each group message with the sender's own signing key ([`SenderKeyMessage`](https://github.com/signalapp/libsignal/blob/main/rust/protocol/src/protocol.rs)). A manifest names each parent by id and by the SHA-256 of its envelope, so other bytes under the same id vouch for nothing.

A reader checks each signature as the bytes arrive. A change with no signature that holds is not applied (above, "What cannot be read"). Writer clocks are never read.

- **A device offline while another was removed** merges what it had not sent into the new history and sends it under the new key. What it had sent is in the root.
- **What the removed device had not sent** stays on it, in its own files, and reaches no other device. It is told it was removed and can no longer sync. Nothing it holds is changed or deleted.
- **What it had sent** before the removal is in the root. The server refuses a removal made without having read the newest of it.
- **A device removed and added again** has new keys, and joins as any device does.
- **Trimmed history.** A snapshot is signed by the device that publishes it and its contents are taken on that device's word; it carries none of the signatures of what it replaced.
- **Cost.** 96 bytes a change, one signature to write and one check the first time a manifest is read. No extra request and no new secret.

### 7.3 Envelope

Every stored object holds one envelope: a 28-byte plaintext header (version, kind, epoch, a 24-byte nonce; the epoch says which `VK` opens it) then XChaCha20-Poly1305 ciphertext with a 16-byte tag, the plaintext padded with zeros to a multiple of 16 KiB. A list of changes (kind 2, delta or merge manifest) is padded to a multiple of 1 KiB instead: every sync writes one of about 0.6 KB and the server keeps it for good (decided 29 December 2026, [sync-clearing.md](sync-clearing.md) §1). A reader takes every vault kind at either length: libraries synced on 28 December hold lists of 16 KiB, and an app that is out refuses a padding it does not know for good, so the finer one is taken before anything else is written in it. Share kinds, already released, are taken at 16 KiB only, and no third length is taken anywhere. The length check protects nothing the tag does not (a cut or lengthened object fails authentication); it only allows one way, or two, to pad a content. The header is authenticated, and the kinds (data blob, manifest, snapshot manifest, root of a new history, and the share kinds) are one registry in `delu-crypt`, with a different AAD label per domain so objects cannot be confused. Ids are 128 random bits in Crockford base32, not ULIDs. The crates are pure and build for wasm.

A manifest (delta or snapshot) is stored as `envelope || signer (32) || signature (64)`: the signer's Ed25519 public key and its signature over `"delu-sync-change-v1" || vault_id || blob_id || kind (u8) || epoch (u16 BE) || SHA-256(envelope)`. A device's wrap key is signed as `"delu-sync-wrap-key-v1" || x25519 public key`. Test vectors for both, the key record and the join message are in `crates/delu-crypt/tests/vectors.rs`.

Apart from the 16 KiB lists of changes, these formats replaced earlier ones while Delu Sync was switched off in every build given out, so there is no migration and no old form is read: a library synced by a build from source before them is started again.

### 7.4 Data model

- **Blobs.** A file of 1 MiB or less is one blob. A larger file is fixed 1 MiB chunks, each its own blob, at most 1,024 chunks (1 GiB per file). There is no deduplication.
- **Note ids.** Each entry of a manifest has `n`, a sorted set of note ids.
  - `ManifestEntry` gets `n`: a sorted set of `NoteId` (8 random bytes, 13 Crockford characters). Pictures and other files have one too. Delupad's own files under `.delu/` have none and stay matched by path.
  - The engine makes an id when it uploads a file that is no known note. An edit, a new spelling, a number, a rename and a move keep it. A conflict copy or a note set aside is a new note: its entry starts with an empty set.
  - The set has a second id only when two notes were joined (section 4). Joining is the union, so every device gets the same set, and a device that knew either id still finds its note.
  - An id is in one entry of a list. If a merge would put it in two, the entry at the path the synced list has keeps it, else the first in byte order. An entry left with none gets a new id from the device that publishes.
  - `n` is part of the entry: a change of `n` alone is sent (the `same` test before the delta), and `merge_head_entries` takes the union where both sides have the path and share an id or have equal bytes.
  - **Losing a base loses the text, not the id.** `drop_unseen_base` and the `dropped` step of the round empty the entry's `h` and `b` and keep path and `n`. Such an entry gives the planner no base, so nothing is deleted because of it.
  - **The server learns nothing.** The list is encrypted, and ids are random and say nothing about name or text. A list of 5,000 files grows by about 110 KB, only in a summary (one in 100 changes).
- **Manifests.** The state is a graph of immutable encrypted manifests. A delta manifest lists `upserts` (path → blob ids, plaintext size, SHA-256) and `deletes` against its parent. Each manifest names its parents by id and by the SHA-256 of their envelopes (`parent_hashes`). A snapshot manifest carries the full file map and the device roster (each entry with the device's signature over its wrap key and, where known, `added`, the Unix time in milliseconds the device was added), and a writer emits one after 100 deltas. Both carry `left_out` (path → SHA-256 of each version left out, below); in a delta each set replaces the path's, and an empty one clears it. The root of a new history is a snapshot manifest under a kind of its own. The server never interprets a manifest.
- **Heads and forks.** A head is a manifest no other manifest names as a parent. A device that sees more than one head merges them, with the same entry-merge rules on every device (parents in id order, a common ancestor chosen from the graph structure), before it writes any file, then publishes a merge manifest naming all of them. Delivery order and writer clocks never decide a merge. The merge is made from the heads alone: what a disk could not write never changes it, so for such a file the published list has the merge's own name, note ids and text.
- **Device lists across heads.** Only a snapshot changes the device list, so two devices that each add one can leave two heads with different lists. Merged heads list every device that any of them names, one entry for each pair of signing key and wrap key. A copy without the device's own signature over its wrap key never takes the place of a signed one; between two signed copies, the one from the later parent in id order stays. A list may go on naming a removed device until a device that knows of the removal publishes it again. Devices that know of the removal give it no key and believe no record it signs (§7.2).
- **Merging.** A remote state is applied as a three-way merge per path against this device's last-synced snapshot, by the rules in section 4. Content hashes are compared first. A device with no base keeps both versions and never takes one side, except for the two format files (section 4).
- **Change log.** The server gives each committed blob a per-vault sequence number. `GET …/changes?since=&limit=500` returns `{seq, blob_id, size, kind}` rows and a `next_cursor`. The reply also carries the key `epoch` and the `record` that started it (its SHA-256, null at epoch 1). v1 servers do not prune the log.
- **Local state.** The cursor, head, snapshot map, base texts, upload journal, sealed-manifest store, the key epoch of the history the base belongs to, the heads last synced with their hashes and the last row seen (its number and blob id) live in app data (`delu-sync-state/` in the settings folder; OPFS on the web), never inside the notes folder.

### 7.5 Protocol

Every authenticated call carries `X-Delu-Device` (a fingerprint), `X-Delu-Timestamp`, `X-Delu-Nonce` and `X-Delu-Signature`, an Ed25519 signature over a canonical string that binds the method, server origin, path with query and the body hash. The server checks device, signature, scope and a 5-minute clock window in that order, so an unsigned request writes nothing. There are no cookies or bearer tokens. Errors are `{"error":{"code","message"}}`. On `clock_skew` the client re-signs once with the corrected time.

| Call | Meaning |
|---|---|
| `POST /v1/vaults` | Create a vault (the creator signs; a server may require an operator's creation secret or be closed) |
| `GET /v1/creation` | Would `POST /v1/vaults` be let in with the secret presented (`X-Delu-Creation-Secret`, as on creation)? 204, or 403 `creation_closed` (another secret is needed) or `creation_off` (the server takes no new vault from anyone). No signature, nothing read or written. It spends the same per-source budget and the same constant-time comparison as creation, so it is no easier a way to guess the secret. A client asks when the address or the secret is set and before showing a new recovery key; a server without the route answers 404 and the client goes on as before. Any other answer stops set-up before a key is shown |
| `GET /v1/vaults/{id}/slot` | The recovery slot, `enrol_pub` and `recovery_pub`, public to a `vault_id` holder and useless without the recovery key |
| `GET …/recovery-challenge`, `POST …/devices/recovery` | Recover: `{ed_pub, x25519_pub, keep, owes_change?, signature, expires_at_ms}`, signed by the enrolment key over the challenge, both public keys and `keep` (`"delu-recover-v1"`). Enrols this device, removes every device not in `keep` and every invite, and cancels a running delete; the reply is `{fingerprint, removed}`. A second request for an enrolled device answers the same; a removed one is refused (`device_removed`). Until this device has changed the key, invites, new devices and other devices' removals answer `409 recover_waiting`, unless the request said `owes_change: false` (not signed: the hold is a courtesy) ([sync-recover.md](sync-recover.md)) |
| `POST …/recovery-delete` | `{signature, expires_at_ms}`, signed over the challenge (`"delu-recovery-delete-v1"`). Starts the 7-day delete that only Recover cancels, or takes over a running one and keeps its date; the reply is `{status, purge_after_ms, by_key}` |
| `POST …/recovery-cancel` | `{signature, expires_at_ms}`, signed over the challenge (`"delu-recovery-cancel-v1"`). Cancels a running delete and changes nothing else; the reply is `{status}` |
| `GET`, `POST …/devices` | List and enrol devices. A 33rd device is refused (`too_many_devices`), here and at `approve`; recovery is not |
| `POST …/epochs` | Remove devices and start the next key epoch: `{epoch, remove, record, keep, after, root}`, `remove` at most 64 devices, a record of at most 16 KiB. It closes every invite not yet approved. `keep` names the devices that stay and `after` the newest feed number the caller read. Every enrolled device not in `keep` is removed, and the ones in `remove`; the reply is `{epoch, removed}`. `changes_arrived` when a device that stays has sent a manifest after `after`. `stale_epoch` when the epoch is not the next one, `self_remove` when the caller is in `remove` or not in `keep`. A fingerprint in `remove` that is not enrolled is taken too: it is kept out like the rest, and enrolling a removed fingerprint answers `device_removed`. `root` is the blob id of the root the caller holds back (below), `root_missing` when it is not |
| `GET …/epochs?since=` | The key records after an epoch, 16 to a reply, with `has_more` |
| `POST …/pairings` and `…/pairings/{id}/…` (`join`, `approve`, `hello`, `join-status`, `ack`, `end`) | The pairing session, with sealed bodies |
| `PUT`, `GET …/blobs/{blob_id}` | Store and fetch one envelope (data at most 2 MiB, manifests at most 16 MiB). A PUT is create-only and idempotent, authorised before any byte is written. Once the key has changed, a new object is taken only under the newest one (`stale_epoch`); a root only under the one to come. A manifest is taken only under the current key, before the first change too |
| `POST …/blobs:get` | Fetch several envelopes in one reply: `{ids}`, at most 256. |
| `POST …/unneeded` | Name file content this device no longer needs: `{ids}`, at most 2,000; the reply is `{cleared}`. See "Clearing old versions" below |
| `GET …/changes?since=&limit=` | The sequenced feed, at most 500 rows, each with the `sender` that put it |
| `DELETE /v1/vaults/{id}`, `POST …/cancel-delete` | Soft-delete with a 7-day grace, then purge. Any device cancels, unless the recovery key asked (`409 key_delete`). While a delete runs every device call but these answers `410 vault_deleting` with `purge_after_ms` and `by_key`; the slot, the challenge, the recovery calls and the enrolment key's signed reads still answer |

The enrolment key signs reads like a device (`GET …/devices`, `epochs`, `changes`, blobs) and nothing else (`403 wrong_scope`). `GET …/devices` also says `deleting`: null, or `{purge_after_ms, by_key}`, and `now_ms`, the server's time, so that the date a delete would have is the server's.

**A new history's root.** A removal starts a new history, whose first manifest it names: the root. It has to be on the server before the removal, and be nothing to anyone until then. So a manifest whose header says it is a root, under the epoch after the current one, is **held back**: its PUT answers `seq` 0, it is not in the feed, and reading it answers as for a blob that is not there. `POST …/epochs` naming it gives it its number in the same write as the record and the removal, or nothing happens at all. Only the device that put a root can name it. Nothing held back piles up: a device holds one root, so its next one takes that one's place, and any removal that lands drops every root it did not name, with their bytes. Of two removals made at once, one lands, the other gets `stale_epoch`, and its root is gone. That root is sealed with a key nobody has, and the epoch in its header is now the current one. Putting it again is refused (`stale_epoch`), because the header says it is a root and the server takes a root only for the key to come.

**Limits**, per minute, each counted for the device that signed, so a device that spends its own share leaves the others theirs: 120 blob PUTs, 6,000 blob GETs returning at most 1 GiB, 600 feed and key record reads, 10 new invites, and 30 calls that change who is in or delete the library (`POST …/devices`, `…/epochs`, `…/pairings`, `approve`, `end`, `…/unneeded`, `DELETE` and `cancel-delete`; these are also the calls taken only once, so this bounds the replay records); past one, 429 `rate_limited` with `Retry-After`. A device does not pace itself: the limits are the server's setting, and it is the server that says when to go on. Waiting as asked is part of syncing, so the app keeps saying "Syncing" and holds how many files of how many are up; an upload goes on from the journal. A first upload of 300 notes meets the limit two or three times. There is no batched PUT, and one would not help: each blob counts against the limit however it travels. A new device reads one small blob for every change there is, so reads are bounded by their bytes, with a count high enough that 10,000 changes take about a minute of waiting and not 17. Storage services limit requests and bytes apart in the same way ([Azure Storage targets](https://learn.microsoft.com/en-us/azure/storage/common/scalability-targets-standard-account)). A feed reply holds at most 500 rows and a device reads the feed from its start to join and to remove a device, so the feed limit has to pass a long history. A blob read in a batch counts as one read, and its bytes, like any other.

**Known limit.** A first sync, or a removal, that is cut off reads the change feed from its start again (the manifests it read are kept). At 600 feed reads a minute, a history past about 300,000 changes may never finish.

**Batched reads.** A device that joins has one small manifest to read for every change there is, and one request each makes the round trip the cost. `POST …/blobs:get` answers, for the ids in the order asked, the 16-byte id, the length as a little-endian `u32`, then the bytes; a blob that is not there has the length `0xFFFFFFFF`. The reply stops before 8 MiB, though never before its first blob, and where the minute's allowance ends, so it always answers the start of what was asked and the caller asks for the rest; with nothing left of the allowance it is a 429. A client takes no other shape of reply, so each request gets further. It asks for the manifests a feed page names, 64 at a time, as a reply is held whole, and keeps only those whose signature holds; anything else it reads alone, where it is needed, as before. File blobs, and history fetched again by id, are read one at a time. On Cloudflare the object answers it from its own database. A server without the route answers 404 like any other: Delu Sync has not been released with one.

**What is kept, and all of it at once.** A `PUT` is stored by one request in one transaction, so an upload that does not finish leaves nothing to read and nothing behind. Whatever drops a blob drops its bytes: a root a removal did not name, and after its grace everything in a deleted vault. The Cloudflare server keeps the bytes in its Durable Object's database, in rows of at most 1 MiB (Cloudflare limits [the size of one row](https://developers.cloudflare.com/durable-objects/platform/limits/)); the self-hosted server keeps them as files.

**Clearing old versions.** A device names content it no longer needs, and the server deletes its bytes once every enrolled device has named it and 7 days have passed since the last of them first did. A device that has named something before and has not named or read the feed for 30 days is not waited for; one that never has is always waited for. Removing a device, also by recovery, forgets what it named. **Only content goes** (kind 1): an id of anything else is ignored, so no list, summary, root, key record or secret bundle is ever deleted, and the feed keeps every row. Clearing runs inside such a request, at most once an hour and 500 files, in one transaction with it: all of them go or none. A time that went back clears nothing. The server keeps two things for this: what each device named, and the day each last read the feed. The route counts against the 30 a minute for calls that change the library and is taken only once. A server without it answers 404.

**A server that cannot take more.** With no room left, either server answers 507 `storage_full`; a full Cloudflare database still reads. It does not take an INSERT or an UPDATE, so a delete and a removal, which write rows, would be refused too ([Durable Object limits](https://developers.cloudflare.com/durable-objects/platform/limits/): 1 GB, 10^9 bytes, an object on the free plan). The server therefore stops short of full, on one scale by [`sql.databaseSize`](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/#databasesize) with the request's own size counted, checked after the signature and before anything is written:

| Database size | What is still taken |
|---|---|
| up to 900 MB (`STORAGE_CEILING`) | everything |
| up to 980 MB (`ROOT_CEILING`) | the root of a removal (after the roots other devices hold back are dropped), removals, new devices and invites, and naming content to clear. Above it a read of the feed no longer notes who read |
| the last 20 MB | delete, cancelling a delete, recovery, deleting with the recovery key |

A blob the server already has answers as before. A removal does not wait for a round to join two versions when the server has no room for that round's manifest: it joins them entry by entry, as Merge and sync does. The self-hosted server keeps its files beside the database, so its disk is what bounds them, and its owner frees it. On Cloudflare's free plan a spent [daily allowance](https://developers.cloudflare.com/durable-objects/platform/pricing/) answers 429 `daily_limit`, with `Retry-After` up to midnight UTC. Cloudflare also refuses with pages of its own, which have no error envelope, and a client reads them by their number: [1027](https://developers.cloudflare.com/workers/platform/limits/#daily-requests) (the day's requests are used up) as `daily_limit`, [1102](https://developers.cloudflare.com/workers/observability/errors/) (the request ran over a resource limit) as `server_limit`, and any other 429 as `rate_limited`.

**The server's version.** Every answer carries `X-Delu-Sync-Version`, a whole number, now 1; Cloudflare's own pages carry none. A server is raised with a change an app can tell apart and keeps serving the app release before it. A client that gets a successful answer with no version, or with one older than it needs, uses nothing of it and keeps the notes on the device; a newer version is used. It says the server is older than the app, except where the answer names no version and is neither empty nor a JSON object: that is a page from something in between, such as a hotel's sign-in page, and it says it could not read the answer.

**The Cloudflare server's secret.** It has one, `DELU_SYNC_CREATION_SECRET`, the setup password. The server takes only what a generator makes: 32 or more characters of `0-9` and `a-f`, at least 8 of them different, as `openssl rand -hex 32` prints (128 random bits or more). Anyone who has a vault id can test guesses at a recovery challenge's key away from the server, so a password a person thought up is refused rather than measured. `POST /v1/vaults` asks for it, and the key of recovery challenges is HMAC-SHA256 of `delu-sync-challenge-key-v1` under it. With none, or one that is not of that form, every route answers 500 `internal_error`. Changing it keeps every library and every device; a challenge already out stops working and the next one works. The self-hosted server keeps its two values apart.

There is no socket, no log pruning and no server read cache in v1. Replay protection beyond the clock window covers enrol, removal, approve and delete.

### 7.6 Client rounds
**A skipped file is shown.** A file the round could not save here is named on the Sync page with the reason, one line each, and the page then says "Synced 2 minutes ago, except 1 file", never plain "Synced". The reasons: the system refuses the name, the file or folder cannot be written, the version before it could not be kept, it changed while syncing, or it arrived damaged (an unknown version is "update Delupad"). The next round replaces the lines. A file that changed, or whose history could not be kept, is tried again once at once and then with the waits of a failed round; the others wait for the next ordinary round. A file of the app's own under `.delu/` that changed during a round is not named.

**Quitting.** On macOS ⌘Q (and Quit in the menu bar) saves and hides the app at once. If a round is running it ends first; then, if the disk has something unsent, one more round runs. The app stays hidden for at most 5 seconds and then quits. With nothing to send it quits at once. A click in the Dock or a second launch in that time reaches the same process: the quit is cancelled and the window comes back. A second ⌘Q quits at once. Hiding the app makes its window inactive, which starts no look of its own. Windows and Linux quit at once: GPUI cannot hide the app there, and a second launch would start a second process that runs a round on the same sync state. A quit the system asks for (logging out, shutting down, an update's restart, Quit in the Dock menu) is not held. What is left goes with the round the next open runs.

A round runs on app start, focus return, edits settling (120 s), leaving the app with something unsent, Sync now and the browser `online` event. It also runs when a person does something in a window that stayed in front: a key, a press, a tap, a scroll or opening the Sync page, when the last round started more than a minute before. So a device in use takes in what another sent, and a device nobody touches asks nothing. Such a look waits its turn: never while something is being written or waits its 120 s, during a pause the server asked for, after a failed round or with sync stopped or off. There is no timer at rest.

**The disk is the owner of what is unsent:** what differs between the files and the last synced list, plus a manifest not yet published (`Engine::has_unsent`). A file the last round had to leave (a refused name or write, damaged bytes, no room for its history) does not count while it stays as it was: only an ordinary round's try can help, so leaving does not start one for it each time. On leaving (another window in front, Home, the screen off, the page hidden) the app first writes what is open, and any rename or move, to disk, then asks the disk and runs a round if there is something. Asking costs a look at the size and time of each file, off the UI thread, and no request. Left while a round runs, the app asks again when it ends. It does not ask while the server has asked for a pause or sync is stopped. The watcher and the 120 s wait only choose a moment while the person writes; no edit can be lost there, because nobody relies on them. A round takes the wait when it starts, so an edit made while it runs keeps its own. Coming back runs a round at once, which also sends what waits.

**A round's own writing is not an edit.** A round says what it left at each path it wrote (`RoundReport::written`: size and time, or removed). A synced path the watcher reports is an edit only if it is not as the round left it; paths reported while a round runs are judged when it ends. When the watcher loses events, the app asks the disk. Git sync keeps its own calm time after a sync.

**Android** may stop an app in the background: from Android 14 it [freezes one 10 seconds after it is cached](https://source.android.com/docs/core/perf/cached-apps-freezer), and it may end it at any time. The words and any rename are on disk first, so then nothing is lost, and the next open sends it: always on this device, usually on the others within seconds, otherwise when Delupad is next opened here. There is no background service and no scheduled job: they cost battery and a permission or a notice. A failed round is tried again: every 2 minutes while the app is in front, growing to 30 minutes while it is not, and at once when the person comes back to the app. A spent daily limit waits for midnight UTC instead. That is how a server that is back is found on the desktop, which has no "network is back" event here; Zed reconnects the same way, with a doubling wait and a fixed cap. It pulls (changes, blobs, graph fold, three-way apply) and then pushes (diff, blob uploads, sealed manifest), and never blocks typing.

- **The person's files first.** An upload sends notes and pictures before the app's own files under `.delu/`. After a library's first upload, which is one round, at most 50 of the app's own files go in one (`OWN_FILES_A_ROUND`), and the rest go in rounds that start at once. So a note written while they go out waits for at most 50 of them. All the person's files and all deletes go in the round that finds them: a rename arrives whole and is never taken for a delete. A file of the app's own that waits after a merge of two heads is published as that merge has it.
- **One folder's record.** What a device remembers of its last sync holds for one folder, at one path: the record carries the path and a stamp the folder has under `.delu/library/`, and counts only when both match. A folder moved, renamed or copied, or put back from an older backup, is synced as new, which keeps both sides: nothing is deleted, changed notes keep both versions, and a note deleted while the folder was away comes back.
- **Pulling never overwrites typing.** The round hashes each local file when it plans, and again before replacing it. A changed file is skipped and left for the next round. Writes go through a temporary file and a rename, the history hook keeps the previous text as a version first, and an open note takes the merged text through the same path as the folder watcher.
- **Two commits and a journal.** A sealed manifest is journaled before it is sent. One the server did not acknowledge waits, and is sent again byte for byte at the start of the next round: it may be on the server already, when only the reply was lost or an error came after it was stored. It is dropped in one case, when both of these hold: this device has since taken in changes it does not build on, and the server never took it. Sent then, it would put the merge base back to before those changes, and they would be added to a note a second time. The device knows the server never took it from the change feed: it checks the newest row it knows and the keys, then reads the feed to its end, and the manifest's blob id is in no row, there or in any earlier read since it was sealed. When that read fails or is not whole, it does not know, and sends the manifest again as it was. After a drop the same round sends the changes from the files, where they still are, in a new manifest. A manifest has no number of its own; its blob id is random and new each time, so no id ever names two contents. A server that hid the stored one and shows it later shows a side branch by an enrolled device, which merges like any other. No text is lost, but a line can stand twice, and an edit or a delete the person took back since can be made again; the text it replaces is in History or the Trash. The manifest PUT is the push's commit point, and data blobs uploaded before it are inert until it lands. A killed round resumes without repeating a conflict. While a manifest the server answered with 429 or a 5xx is still waiting, the app never shows the library as synced: after a 429 it says "Syncing", after a 5xx it says why.
- **Bounded work.** Files are skipped by recorded size and time (anything within two seconds of the last scan is rehashed), and a feed page that does not advance its cursor stops the loop. A manifest entry over the 1 GiB cap or with bytes that fail the hash costs that path and not the round.
- **A server that went back.** The change feed only grows, so a device remembers the newest row it knows the server holds, read or acknowledged, and every round checks that the server still shows that blob under that number before anything is applied or sent. The check is part of the pull request (one row is read again); only a round with an unsent manifest asks separately. A device whose state was saved before that row was kept asks for its pinned head once, and keeps the row from then on. If the row is gone or names something else, or the pinned head is unreachable, the round stops and nothing is uploaded, so no manifest ever names a parent the server has lost.
- **Following a removal.** The round that first folds a history from a new root asks whether it has seen what this device had synced (§7.2) before it merges. It puts back its own words where they are missing, after its old-base entries for differing files are dropped. A sealed manifest still unsent from before is dropped, as the server takes nothing under an old key, and its changes go out again from the files.
- **Carrying on from an older server.** A restore from a backup and a deliberate rollback look the same, so no device accepts either on its own. This is the one thing now allowed that was refused before: on the person's word (**Merge and sync**), a device takes the server as it is as the history to carry on from. Without it the only way out was on the server, and a restored server is an ordinary event. The merge base of each path is what this device last synced if the server still holds exactly that, or if another device has written exactly that there again since the newest state both have held (theirs was then made from it), else the newest state both have held (named by id, followed back through the device's own copies of the lost manifests), else nothing, as when joining. A path on one side only is copied to the other, so the merge deletes nothing; a path changed on both sides keeps both (§4). A lying server can use it to bring back deleted notes and old files, but cannot delete anything or replace newer text on the device. One press accepts the server as it is at that moment: a later rollback stops sync again. A restore from before a removal also takes the server back to the older key and lets the removed device in again. The older key counts as a server that went back, so nothing is sent. The app names the removed devices the server lists again, and **Merge and sync** first removes them with a new key; if the server refuses that, nothing is sent and the stop stays. A removed device the restored server has never heard of (added and removed after the backup) is removed again too: it still holds the key the server went back to. A device that saw the removal the restore lost stops too, and presses the same button. A device added after the backup is unknown to the restored server (`bad_signature`) and offers to be added again; it still has its old sync state, so the same merge runs before the first-round preview, sending nothing. While a removal is under way, **Merge and sync** waits for it.
- **Mass-delete guard.** A round that would delete every synced file from the other devices, whatever the count, or more than half of them and at least 3 (`MOST_DELETES_FLOOR`), is refused before anything is sent. The app says how many are gone, and the person restores them from the synced copy or confirms the deletions. The files a person sees are judged on their own first, then all synced files: notes removed in a file manager leave the hidden folders (`.delu/`, `.assets/`) behind, and those do not make up for the notes. A rename or a folder move (the same bytes at a new path) is not a delete. A folder that is missing or cannot be read fails the round and is never read as empty.
- **Web.** The web build ships with Delu Sync switched off ([`gate.rs`](../../apps/delu-pad/src/delu_sync/gate.rs)): its rows are greyed out and no round runs. The client itself compiles for wasm over the `HttpClient` port and an OPFS vault; a server would answer CORS only to its configured origins, and the page's CSP gets a sync origin at build time ([network.md](../architecture/network.md)).

### 7.7 Not in v1

Clearing old versions from the server ([sync-clearing.md](sync-clearing.md)) is built on the server (§7.5, "Clearing old versions") and not yet called by the app, so nothing is cleared. A new server that does not double a note is designed there and not built.

Live notifications over a socket, change-log pruning, a server read cache, client-driven blob collection, changing the key without removing a device, finer device scopes, deduplication, and manifest sharding for vaults beyond about 20,000 files.

## 8. Rules for anyone writing another client

1. Never rewrite a note you were not asked to edit. Change only the bytes of the block that changed.
2. Never delete a line from an annotation log. Append events; merge by union.
3. Never write git-style conflict markers into a note. Keep both versions in the note between the three clash comments (section 3); make a second file only for a file that is not text, for a note that already holds a clash and has no base (section 3), and for words put back after a removal (§7.2).
4. When in doubt keep both.
