# Design: a merge of two heads says the same to everyone

Status: design, not built. Start: eb009ad79. Delete this file when it is built; what lasts goes into [sync-protocol.md](sync-protocol.md). Line numbers are those of eb009ad79, in `crates/delu-sync/src/engine.rs` unless another file is named.

## Decision

**The merge of two heads is made from the heads alone. What this disk could not write never changes it.**

Where a file could not be written, the published list has the merge's own entry for it: its name, its note ids and its text, uploaded if it is new. This device keeps its old last synced entry for that file, so its next round merges what is on its disk against the published one.

Today such a file is published as something else: the entry a merge path by path would have there. That is the whole fault. The manifest format, the reader and the signatures do not change. Fix 1 goes, fix 2 stays, and three special cases go with fix 1.

**The note ids are not what makes this unsafe.** The merge that follows them was right in all three faults. Its result was then thrown away for one file.

## 1. Where the line is lost

Story 3 fails in all 32 variants where one write of the cut round fails and the round goes on, and in none of the 32 where the round stops there. So a **skipped file** is needed. A cut is not.

Short names: S, T and Z are the notes that start at `dir/second.md`, `dir/trial.md` and `z.md`. Z+ is Z with the edit. Device 2 merges the two heads:

| List | Content |
|---|---|
| Common ancestor | `dir/second.md` S, `dir/trial.md` T, `z.md` Z |
| Head 1 (device 1 swapped S and T) | `dir/second.md` T, `dir/trial.md` S, `z.md` Z |
| Head 2 (device 0: S deleted, T moved, Z edited and moved) | `c.md` T, `dir/trial.md` **Z+** |
| The merge, following ids | `c.md` T, `dir/trial.md` S, `dir/trial (2).md` **Z+**. Right |
| The merge path by path | `c.md` T, `dir/second.md` T, `dir/trial.md` S. **No Z at all** |
| Device 2's disk | as the merge, but `dir/trial (2).md` still holds Z: that write failed |
| **Published** | `c.md` T, `dir/trial.md` S. **No Z** |
| Named as left out | the hash of Z+, under `dir/trial (2).md` |

1. **The text leaves the shared list at line 6584.** For a skipped file the round takes `reader_base.get(path)`, the merge path by path. It has nothing at `dir/trial (2).md`, so the entry is removed. `z.md` and `dir/trial.md` are no help: one is gone in head 2, the other is S.
2. **The name does not help.** Device 0 holds the only Z+, at `dir/trial.md`. It looks for a left-out version by the id of the entry at the named path, else by the path itself (line 5416). The list has no entry there, and device 0 never had that path.
3. **The last copy is deleted on device 0.** Z is in its last synced list, unchanged here and gone there, so it is `Fate::GoingHere` (names.rs:405).
4. Device 2 then sends its old Z. The line is in no list and on no disk. Device 0's History has it.

**The builder's reading is half right.** The publisher follows ids and the fallback goes path by path: yes. Two parts are not so:

- **Readers do not rebuild anything different.** The delta is the difference between the published list and the path-by-path merge (lines 6658-6670), and a reader adds it to that same merge (graph.rs:645-650). A reader gets exactly what was published. What was published is wrong.
- In story 3 the version **was** named as left out, by fix 1. The name was one no device could find.

## 2. The rule, and why it closes the class

Call the merge's list **M** (`resolve_remote`, line 5382, before this disk's names are settled into it). It is made from the graph and the server's texts. Nothing of the disk goes in.

1. **M loses no head's edit.** For each note it holds one side, both merged, or a copy beside it. A text the server cannot give is named as left out (`resolve_entry_conflict`). This is so today.
2. **What is published is M, changed only by files this device wrote or read whole.** A held file is one that was skipped or not sent. For it the list has M's entry. So nothing in M can leave the list because of a disk. No name is needed, as nothing was left out.
3. **A held file is held with every name it trades with.** If a rename made on this device touches a held file, both its names are held, and so on until nothing is added. Then the held names have in M the same notes they have in the published list, and no note stands twice or not at all. Today the loop runs once (line 6549), so the result can depend on the order of the renames.
4. **Readers get the same list.** See the delta above.
5. **This device loses nothing of its own.** Its last synced entry for a held file stays the old one, also when the manifest is sent again after a lost reply (`sealed_keep`). The next round merges disk, old entry and M's entry, as for any change by another device.

With one head, M is the server's list and is what is taken today. Nothing changes there.

### A file that cannot be written for days

The first round publishes the merge, with the merged text for that file. The other devices have it at once. After that there is one head. Each round of this device skips the file, says so on the Sync page, and sends and takes everything else. It sends nothing for the file.

Run on the prototype, with one file refused for six days on one device: the other two had both edits by the second day, everybody's other notes went both ways each day, and an idle round sent nothing. The same with the manifest's reply lost, and with the manifest refused once. Once the file could be written, all three were alike.

## 3. What was compared

| | a. Do not publish the merge | b. The full result in the merge | c. One function for both | **d. Publish M (chosen)** |
|---|---|---|---|---|
| Fixes story 3 | Yes | **No**, not alone: the full list is made at the same line 6584 | **No**, not alone, for the same reason | Yes, all 64 variants |
| A file unwritable for days | **Fails.** With nothing published, this device's edits wait for days. Published on one head only, they carry the other head's text as this device's own, and the next merge can add it twice | Good | Good | Good |
| List size | None | About 1.5 MiB for each merge at 10,000 notes, against a few hundred bytes | None | None. Left-out names get fewer |
| Rounds | More: two heads stay until a device can write everything | Same | Same | Same. One upload more where the held file's text was merged |
| Code | A new state, "merged here, not sent" | A new manifest shape | Large. A merge needs the texts, so every reader would fetch them for each old merge, and the rules could never change again | About 80 lines fewer (estimate) |
| Signatures | Same | Same | Same | Same |
| Dishonest server | Same | Same | Can hold back a text and stop the fold | Same |
| Dishonest device | Same | Same | Its merge could be checked | Same as today: a member can publish any list ([sync-hostile-device.md](sync-hostile-device.md)) |
| Removing a device | **Worse.** A removal waits while two heads differ (`changes_arrived`), so for days | Same | Same | Same |

What b wants is there already: a delta against the path-by-path merge says the full result in few bytes.

**Removal has its own merge, path by path** (`join_heads`). It stays. A removal the person asks for waits until the heads are alike. **Merge and sync** names as parents only the heads it holds whole, so a device with another text keeps both. One case is known and loses nothing: a note given two names on two heads can stand there twice.

## 4. What goes and what stays

| | Verdict |
|---|---|
| **Fix 1** (842902ce5): names what a skipped merge dropped | **Goes**, lines 6690-6705. Its story stays and passes without it |
| The names for the other heads' versions of a skipped file, lines 6684-6689, and `contested` | Go. M has those versions |
| `two_spellings` and the block that publishes the merge's entry for some names, lines 6601-6644 | Go. This is the new rule, made for one case; now it holds for all |
| `respelled` | Goes. M has the new names already |
| The exception that a head merge's own files are not counted among the 50 a round, lines 6484-6487 | Goes. A file that waits is published as in M |
| **Fix 2** (16391b986): a note a round brings back keeps its id | **Stays.** It is about which note a file is, not about what is published. Its story fails without it, also with the new rule |
| `left_out`, for a text the server cannot give | Stays |
| `sealed_keep` | Stays, and is simpler: every held name |

## 5. Build, for one Sonnet worker

One branch from eb009ad79. The prototype was about 60 lines in `round`.

**Slice 1: the rule.**

1. After `remote` is filtered (line 5382 on) keep M: `files`, `texts` and `left_out`, before anything is settled with this disk. Copy only when there is more than one head; with one, M is `reader_base`.
2. Start `intended` from M and not from `reader_base` (line 6457). `reader_base` is then used for one thing: the difference that is sent.
3. Hold both names of each of this device's renames (`settled.all()`) that touches a held file or a held folder. Repeat, with the held folders worked out again, until nothing is added.
4. For each held path take M's entry, or none, into `reader_intended`, and M's names into `left_out`. `pushed_snapshot` takes `sent` as today.
5. Upload the text of each entry of `reader_intended` that has no blobs yet and a text in M. Keep its ids.
6. `sealed_keep` is every held name, folded.
7. Where `pushed_snapshot` and `reader_intended` have the same hash at a path, take the whole entry and not only its ids (line 6655). Otherwise a file that waits its turn can be saved without its blob ids.
8. Delete what section 4 says goes.

Tests, all in `engine_harness`:

- **Story 3, word for word**, as the fifth list of `the_runs_that_failed_once_hold`, on 3 devices: `Rename(0, 2, 2, false), Swap(1, 3, 4), Delete(0, 1), Round(2), Edit(3, 2), Swap(3, 2, 1), Together(3, 1), Aside(2, 7, 0), New(2, 2, false), Cut(2, 17, false), New(0, 0, false)`. The `false` of `Cut` is what makes it fail; the others do not matter. It fails on eb009ad79.
- The same as a story a person can read, in `left_out.rs`: `an_edit_is_published_under_the_name_a_merge_gives_it_though_this_disk_refused_it`. It looks at the published list after the one round, and then at every disk.
- `a_file_that_cannot_be_written_for_days_holds_up_nothing_else`: section 2, with its three variants (as it is, reply lost, manifest refused). It passes on eb009ad79 too; it guards against choice a.
- `renames_that_wait_for_a_held_file_are_held_together`: three notes that trade names in a ring, one of them refused, for each of the three. No id is twice in the published list and none is missing. This case was read from the code and not run.
- The stories of fixes 1 and 2 stay as they are.

**Slice 2: the words.** In sync-protocol.md: section 4 "What a list left out" and "One name, one entry" (the merge's entry is published for every file this disk could not write, not only for two spellings), section 7.2 "A version left out is named" (only where the text cannot be read), section 7.4 "Heads and forks" (the rule of section 2 above, in one sentence). Delete this file. No file in `changes/`: sync is off in every release.

**Seeds.** Keep the four lists of steps that are there, and story 3 as the fifth. No `proptest-regressions` file: a saved seed means another run when the steps change.

**Checks.** The tests above by name, then `left_out::`, `one_name::` and `cuts::`, then the skip and typing tests of `slice4_invariants`. Once at the end the random run at 20,000 cases.

## 6. What was run, and what was not

On a throwaway prototype of slice 1, steps 1 to 7, which left the old code in place behind a switch:

- Story 3: 64 of 64 variants pass (every flag, 0 to 3 disks that fold names). Without the rule 32 fail.
- 97 tests by name (cuts, left out, one name, skips, typing, own files) and the unwritable file.
- The random run, twice 3,000 cases. **This proves little:** the old code passes 3,000 as well. The proof is section 2 and story 3.

Not run: the rest of the crate's tests, the ring of three renames, and a build with the old code really deleted.
