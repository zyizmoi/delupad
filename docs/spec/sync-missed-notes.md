# Sync never misses a note, never strands the last edit, never litters

Status: design, 26 December 2026. Slices 1 and 3 are built. It covers three faults a two-device trial found. Sync has not been switched on for anyone, so nothing here migrates or cleans up an old library. The merge of two versions of one note does not change ([sync protocol](sync-protocol.md), section 3).

**Waits for the owner:** the numbering in 1.3, rule 4, and the sentence for the constitution in 1.6. Everything else can be built now.

What a person can rely on:

1. Every note reaches every device, whatever its name. A file that could not be saved here is named on the Sync page, and the page never says plain "Synced" while there is one.
2. The last edit is on disk before you leave the app, and it is sent then or at the next open. It is never forgotten.
3. Joining a synced copy adds no files of the app's own making. **Built.**

## 1. Names that differ only in capitals

### 1.1 Cause

- "trial twin.md" and "Trial twin.md" are two paths to the engine and one file to macOS, Windows and Android's shared storage. `write_path` (`crates/delu-sync/src/engine.rs:2997`) creates the second with "only if nothing is there". The disk finds the first one, the port answers `Changed`, and the path is skipped as `ChangedDuringRound`, in every round, for ever.
- Nobody is told. The app never reads `RoundReport::skip_reasons` (`engine.rs:757`), and `dsync_round_done` (`apps/delu-pad/src/delu_sync/dsync_ui.rs:2277`) says "Synced".
- A rename that only changes capitals goes wrong too. The plan runs in byte order: `Trial.md` is skipped because `trial.md` is there, then `trial.md` is deleted. The note is missing here until a later round.
- A folder has the same fault without an end: the disk goes on listing its own spelling, so two computers can each publish theirs in turn.

### 1.2 What others do

| | Two names that differ only in capitals |
|---|---|
| [Dropbox](https://help.dropbox.com/organize/case-conflict) | Keeps both, and adds "(Case Conflict)" to one name |
| [Syncthing](https://docs.syncthing.net/users/syncing.html) | Does not sync the second one, reports a case conflict, and the person renames it by hand |
| [Obsidian Sync](https://forum.obsidian.md/t/sync-two-notes-differing-only-by-case-note-md-note-md-from-linux-are-merged-on-windows-and-android-and-the-merge-deletes-one-of-them-on-every-device/120801) | One user reports that the two are merged on Windows and Android and one is then deleted everywhere. No answer from the makers |
| [git](https://git-scm.com/docs/git-config) | `core.ignoreCase` is probed for each disk. A clone writes one of the two and [warns](https://support.atlassian.com/bitbucket-cloud/kb/warning-the-following-paths-have-collided-during-clone-in-bitbucket-cloud/) |

We follow Dropbox. A device that may be a phone has nobody to rename files by hand.

### 1.3 The rule

**One name is one name on every device.** Two paths are the same name when they are equal after Unicode case folding and canonical decomposition (NFD). That is how [ext4 folders with casefold](https://www.kernel.org/doc/html/latest/admin-guide/ext4.html) compare, and APFS is [insensitive to both](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/APFS_Guide/FAQ/FAQ.html). So "é" typed as one character or as two is the same name. No disk is probed: a Linux device follows the same rule, or its notes could not reach the others.

Rules 1 to 3 (folders, one note with a new spelling, the same bytes with no history) are built: [sync protocol](sync-protocol.md), "One name on every device". `settle` holds them, and takes rules 4 and 5.

The app learns of renames as they are made, through `HistoryHook::after_rename`, not from a list in the round's report: a round that fails later would lose the report, and with it the renamed note's id.

4. **Two notes** *(waits for the owner)*. The texts differ and there is no history: both stay. The one that is not in the synced copy yet becomes "Trial twin (2)", the app's own numbering, with the first free number. Of two on one device, the one that is not in the last synced list is numbered; if neither is, the later in byte order.
5. **A numbering made elsewhere is followed.** If a synced note here is gone from their list, a twin stands there, and their list has a new numbered name with the text we last synced, this device's note moves to that name, with any edit made since. Without this rule the edit would merge into the other note.

Pictures and other files follow the same rules.

**Exactly the same name today**, for comparison: two new notes called "Trial twin" on two devices become one note that shows both versions; two pictures become two files. That stays. It also covers the rare third device that picks the same number at the same moment: one note with both versions, and no text lost.

**If the owner chooses "one note with both versions" instead:** rule 4 across devices becomes "rename ours to their spelling", and the ordinary merge does the rest. That is one arm of `settle`, and rule 5 and the links in 1.4 are not built. Two on one device are still numbered.

### 1.4 What rules 4 and 5 still need

| Where | What |
|---|---|
| `crates/delu-sync/src/names.rs` | Rules 4 and 5 in `settle`, and `numbered(path, taken)`: "name (2).ext", then 3 and on. `taken` compares folded names in all three lists |
| `Store::follow_sync_renames`, `crates/delu-doc/src/store.rs` | Links follow a numbered note (rule 4 or 5; a new spelling needs nothing, links ignore case). It builds the `relink::Rewrite` that a rename in the app builds, and leaves out the notes this round wrote: a link in those means the other note. An Obsidian vault set not to update links is respected, as it is today |

### 1.5 A skipped file is shown

Built: see [sync protocol](sync-protocol.md), section 7.6.

### 1.6 The constitution

Article 7 says the app does not change, damage or delete a note unless the person does it. Numbering changes a file name and no text. Proposed sentence, for the owner to accept or refuse; nobody else adds it:

> Sync may add a number to a file name when two files cannot stand side by side on every device. The text stays as it is, and links to the note follow.

The reason: without it, one of the two notes cannot exist on the other device at all.

## 2. The last edit before you leave

Leaving the app sends the last edit: built, see [sync protocol](sync-protocol.md), section 7.6. What is left is quitting.

### 2.4 Quitting a computer app

| | |
|---|---|
| macOS | ⌘Q saves and hides the app at once. If `has_unsent` says so, or a round is running, the app stays hidden for at most 5 seconds until the round ends, then quits. With nothing unsent it quits at once. A click in the Dock or a second launch in that time reaches the same process: the quit is cancelled and the window comes back as it was |
| Windows, Linux | Quits at once and sends at the next open. GPUI cannot hide the app there (`hide` is empty on both), and a second launch starts a second process (`main.rs:584`: no single-instance guard) that would run a round on the same sync state as the one still leaving. Switching to another window before quitting sends the edit already |
| Logging out, shutting down, a restart for an update | Quits at once and sends at the next open |

Built in `quit` (`app.rs:926`): after `save_for_close`, on macOS only, `cx.hide()` and a wait on the round raced with `SEND_WAIT` (5 s), in the shape of the `QuitDeadline` wait that is there. Becoming active again clears the wait. `cx.hide()` makes the window inactive, which must not start a second check.

**At the next open** the round that starts with the app already compares the disk with the last synced list, so it sends what was left. Nothing new is needed.

## 3. Joining a synced copy

Built. The rules are in the [sync protocol](sync-protocol.md) (sections 4 and 7.6).

## 4. Slices

Each can be merged by itself. Slices 1 (leaving sends the last edit), 2 (joining adds no files) and 3 (a skipped file is shown) are built.

| | Slice | Proved by |
|---|---|---|
| 4 | **One name everywhere**: rules 4 and 5 and the links, which wait for the owner (rules 1 to 3 are built) | `engine_harness/one_name.rs`: `twins_made_on_two_devices_both_reach_both`, `an_edit_follows_its_note_to_the_numbered_name`, `twin_pictures_both_stay`. `delu-doc`: `a_numbered_note_keeps_its_versions_and_its_links` |
| 5 | **Quitting on a Mac sends first** (2.4). | `quit_waits_for_the_round_and_no_longer_than_five_seconds`, `quit_with_nothing_unsent_is_at_once`, `coming_back_cancels_the_quit` (`render_tests/dsync.rs`; the test platform's `hide` must stop panicking first) |

**Once on real devices,** after slice 4: the trial's own steps with a phone and a computer. Rename by title, then Home, five times; twins made on both while offline; join with an older copy, then write a note at once.

When a slice is built, its rule moves into the [sync protocol](sync-protocol.md) (sections 1, 4, 7.4 and 7.6) and is cut here.
