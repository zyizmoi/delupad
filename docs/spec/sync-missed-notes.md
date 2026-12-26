# Sync never misses a note, never strands the last edit, never litters

Status: design, 26 December 2026. Not built. It covers three faults a two-device trial found. Sync has not been switched on for anyone, so nothing here migrates or cleans up an old library. The merge of two versions of one note does not change ([sync protocol](sync-protocol.md), section 3).

**Waits for the owner:** the numbering in 1.3, rule 4, and the sentence for the constitution in 1.6. Everything else can be built now.

What a person can rely on:

1. Every note reaches every device, whatever its name. A file that could not be saved here is named on the Sync page, and the page never says plain "Synced" while there is one.
2. The last edit is on disk before you leave the app, and it is sent then or at the next open. It is never forgotten.
3. Joining a synced copy adds no files of the app's own making.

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

Before a round plans anything, the three lists (last synced, here, there) are settled, folders first:

1. **A folder** has one spelling. If only one side changed it, that side's; if both did, theirs.
2. **One note, new spelling.** The last synced list has the name once and each side has it at most once: it is the same note. Its spelling is settled as in rule 1, and its text merges as always. A difference only in how an accent is stored is never sent as a rename; theirs stays.
3. **Same bytes, no history.** Both sides have it and the last synced list does not: one note, their spelling.
4. **Two notes** *(waits for the owner)*. The texts differ and there is no history: both stay. The one that is not in the synced copy yet becomes "Trial twin (2)", the app's own numbering, with the first free number. Of two on one device, the one that is not in the last synced list is numbered; if neither is, the later in byte order.
5. **A numbering made elsewhere is followed.** If a synced note here is gone from their list, a twin stands there, and their list has a new numbered name with the text we last synced, this device's note moves to that name, with any edit made since. Without this rule the edit would merge into the other note.

Pictures and other files follow the same rules. The app's own files under `.delu/` are left out: the app names them.

**Two devices at once.** When both publish before either pulls, each device merges the same two lists in the same order (by manifest id). The rules are a pure function of those lists: no clock, device name or random number. Both therefore write the same names and bytes, and the next merge finds nothing to do. Nothing bounces, because a spelling that this disk cannot take is mapped again before each plan and is never published.

**Exactly the same name today**, for comparison: two new notes called "Trial twin" on two devices become one note that shows both versions; two pictures become two files. That stays. It also covers the rare third device that picks the same number at the same moment: one note with both versions, and no text lost.

**If the owner chooses "one note with both versions" instead:** rule 4 across devices becomes "rename ours to their spelling", and the ordinary merge does the rest. That is one arm of `settle`, and rule 5 and the links in 1.4 are not built. Two on one device are still numbered.

### 1.4 The change

| Where | What |
|---|---|
| `crates/delu-sync/src/names.rs`, new | `fold(path) -> String`: NFD, case fold, NFD. An ASCII path takes a short way. `unicase` (`UniCase::to_folded_case`) and `unicode-normalization`; both are in `Cargo.lock` already. Lower-casing is not enough: "Straße" and "STRASSE" are one name on some of these disks |
| same | `settle(base, ours, theirs) -> Settled { base_moves, our_moves, their_moves }`, the only place that holds rules 1 to 5. Each move is (from, to) |
| same | `numbered(path, taken)`: "name (2).ext", then 3 and on. `taken` compares folded names in all three lists |
| `resolve_remote_once`, `engine.rs:2703` | Calls `settle` on (base, acc, head) before `merge_head_entries`, re-keys the three lists and `left_out`, and keeps the old spelling for `resolve_entry_conflict`, which looks versions up by path. A renamed entry keeps its blob: nothing is uploaded again |
| `sync_round`, before `plan_paths` (about `engine.rs:5085`) | Calls `settle` on (last synced, local, remote). Does `our_moves` on disk, then re-keys the lists. The plan that follows is an ordinary one, so `planner.rs` does not change and no new intent is needed: after a crash the next round finds the file at its new name |
| the same step | If a move is refused, both paths are skipped with that reason. The other file is not written |
| `rename_now`, `crates/delu-native/src/fs_vault.rs:145` | If `to` exists and is the same file as `from`, renames in place, each folder of the path whose spelling differs first. Today it answers `AlreadyExists` |
| `HistoryHook`, `engine.rs:225` | New `before_rename(path, bytes)`: keeps a version, as before an overwrite. The rename itself runs in `EditorLockedVault` under the library lock |
| `RoundReport` | New `renamed: Vec<(String, String)>`: the moves done on this disk |
| `Store::finish_sync_removed`, `crates/delu-doc/src/store.rs:8835` | Takes `renamed` and gives each note its new path before it lists the folder, so its versions, colour and place stay with it. Without this, the note's id would stay on the old name, which now holds the other note |
| same, after it | Links follow a numbered note (rule 4 or 5; a new spelling needs nothing, links ignore case). It builds the `relink::Rewrite` that a rename in the app builds (`store.rs:5710`), and leaves out the notes this round wrote: a link in those means the other note. An Obsidian vault set not to update links is respected, as it is today |

An open note is saved before a round starts (`flush_inner` in `dsync_run`). If someone types while the file is renamed, the next save finds other text at the old name and takes the existing "changed on disk" path; it never writes over the other note.

### 1.5 A skipped file is shown

- `SkipReason` gets `NameNotAllowed`, for a path the system refuses because of its name. Today that is `UnwritablePath` together with a full disk.
- `dsync_round_done` keeps the last round's skips; the next round replaces them, so the line goes when the file is through. `Status::Synced` gets the number of skipped files, so no view can show it without them.
- `ChangedDuringRound` and `HistoryRefused` are tried again: once at once, then with the waits of `retry_edit_at`. The other reasons wait for the next ordinary round.

The Sync page says "Synced 2 minutes ago, except 1 file" ("except 3 files"), and under it one line for each file:

| Reason | Line |
|---|---|
| `NameNotAllowed` | Could not save "Plan?.md" here. This device does not allow that name. |
| `UnwritablePath` | Could not save "Plan.md" here. Check that there is free space and that the folder can be changed. |
| `HistoryRefused` | Could not save "Plan.md" here, because the version before it could not be kept. Check that there is free space. |
| `ChangedDuringRound` | "Plan.md" changed while it was syncing. Delupad tries again soon. |
| `BadEntry` | "Plan.md" arrived damaged, so your copy was left as it is. Save it again on the device that changed it. |

`UnknownVersion` already has its own state ("update Delupad").

### 1.6 The constitution

Article 7 says the app does not change, damage or delete a note unless the person does it. Numbering changes a file name and no text. Proposed sentence, for the owner to accept or refuse; nobody else adds it:

> Sync may add a number to a file name when two files cannot stand side by side on every device. The text stays as it is, and links to the note follow.

The reason: without it, one of the two notes cannot exist on the other device at all.

## 2. The last edit before you leave

### 2.1 Cause

"Something is waiting to be sent" is a flag (`delu_debounce.pending()`) that the folder watcher sets about a second late, and that three places lose:

| What happens | Where |
|---|---|
| **A rename, then Home: never sent.** Leaving finishes the title. The save returns, and the file's rename is queued in the background (`saved_ok`, `apps/delu-pad/src/app.rs:5466`; `tree_writes.rs:759`). `dsync_background_flush` runs at once, before the rename is on disk. A title being typed changes no synced file, so the watcher has said nothing, `pending()` is false, and no round starts. The rename lands a moment later and only starts the 120 s timer | `app.rs:5719-5740`, `dsync_ui.rs:2546` |
| An edit in the first 3 s after a round is dropped: the "calm window" takes it for the round's own writing | `native.rs:426-432`, `SETTLE_MS` at `native.rs:29` |
| An edit made while a round runs is dropped at its end: success resets the timer | `dsync_ui.rs:2424` |
| Leaving while a round runs does nothing: `dsync_run` returns, and nobody asks again | `dsync_ui.rs:2048` |
| An edit typed less than 800 ms before leaving is not reported yet | `watch.rs:11` |
| Coming back receives nothing for up to 120 s when an edit is waiting: "sync now" is written as an edit made 120 s ago, and `CommitDebounce::edited` keeps the later of the two times | `native.rs:526`, `crates/delu-ports/src/debounce.rs:51` |

### 2.2 The rule

**The disk is the owner.** What is unsent is what differs between the files and the last synced list. When you leave, the app asks the disk, not the flag. The watcher and its timer only choose a moment while you write; no edit can be lost there, because nobody relies on them.

### 2.3 The change

| Where | What |
|---|---|
| `Engine::has_unsent`, new, `engine.rs` | Reads the saved state and runs `scan_local` (size and time; it reads only changed files). True if a file differs from the snapshot, or a sealed manifest or an intent waits. No network, and it writes nothing |
| `dsync_leaving`, replaces `dsync_background_flush` | Runs `has_unsent` off the UI thread and starts a round if it is true. If a round is running, sets `delu_leave_again`, and `dsync_round_done` calls it again. It is not run while the server has asked for a pause or sync is stopped. The web build calls the same function when its page is hidden (`web.rs:276` and `307`) |
| `flush_on_window_inactive`, `app.rs:5719` | Calls it when everything is on disk: through `after_tree_writes` when a rename or move is queued, at the end of `spawn_landed_flush` on the busy path, else at once |
| `dsync_run` | Takes the timer when it starts (`committed()`). `dsync_round_done` no longer resets it on success, so an edit made meanwhile keeps its own 120 s |
| `sync_catch_up_on_focus` | Calls `dsync_run` directly, unless the server asked for a pause. The round receives and sends, so a waiting edit goes too |
| `RoundReport.written`, new | Each path the round wrote, with the size and time it left, or "removed" |
| `sync_drain`, `native.rs:413`, and `Digest` | An edit is a changed path that `is_synced` and that is not as `written` says. Paths reported while a round runs are held and judged at its end. "Look at everything" (`rescan`) asks `has_unsent` |
| `sync_status_refresh` | "Waiting" no longer looks at the calm window |

So a pull does not echo: its own writes match `written`. If a match is ever missed, the cost is one round that finds nothing to send.

**Power.** Nothing runs at rest. Leaving the window costs one look at the size and time of each file, off the UI thread, and no request unless something is unsent.

### 2.4 What is guaranteed

**Android.** When you leave the app, the text and any rename are written to disk first. Then the edit is sent, which usually takes one or two seconds. Android may stop an app in the background: from Android 14 it [freezes one 10 seconds after it is cached](https://source.android.com/docs/core/perf/cached-apps-freezer), and it may end it at any time. If that comes first, nothing is lost, and the edit is sent at the next open, before anything else. **So: always on this device, usually on the others within seconds, and otherwise when you next open Delupad here.** There is no background service and no scheduled job: they cost battery and a permission or a notice.

**Quitting a computer app:**

| | |
|---|---|
| macOS | ⌘Q saves and hides the app at once. If `has_unsent` says so, or a round is running, the app stays hidden for at most 5 seconds until the round ends, then quits. With nothing unsent it quits at once. A click in the Dock or a second launch in that time reaches the same process: the quit is cancelled and the window comes back as it was |
| Windows, Linux | Quits at once and sends at the next open. GPUI cannot hide the app there (`hide` is empty on both), and a second launch starts a second process (`main.rs:584`: no single-instance guard) that would run a round on the same sync state as the one still leaving. Switching to another window before quitting sends the edit already |
| Logging out, shutting down, a restart for an update | Quits at once and sends at the next open |

Built in `quit` (`app.rs:926`): after `save_for_close`, on macOS only, `cx.hide()` and a wait on the round raced with `SEND_WAIT` (5 s), in the shape of the `QuitDeadline` wait that is there. Becoming active again clears the wait. `cx.hide()` makes the window inactive, which must not start a second check.

**At the next open** the round that starts with the app already compares the disk with the last synced list, so it sends what was left. Nothing new is needed.

## 3. Joining a synced copy

### 3.1 Cause

A new device that already has a copy of the library has every app file too, some of them older than the synced ones, and no last synced list. `classify` (`crates/delu-sync/src/strategy.rs:46`) knows a rule for logs and two format files. All other app files get "keep both": a second file "05 (conflict …).json" for each of the 64 shards of each device. That made 262 files, and most of 520 uploads.

The extra shards change nothing a person sees, but they are read for ever: `kind_of` (`crates/delu-doc/src/meta.rs`) takes such a file for the shard it is a copy of. Any other extra file is never read.

A note written meanwhile waits because the list of files is published once, after the last upload. Sending notes first in the same round would not help: the round listed the files before that note existed.

### 3.2 Which file is what

| Under `.delu/` | Kind | When two versions meet without history |
|---|---|---|
| `library/meta/<device>/00…3f.json`, the older `<device>.json` | One writer; everyone reads | **Union:** for each item and field the later stamp, as the app does when it reads them |
| `library/meta/<device>/device.json` | One writer; no stamp | **Theirs.** The device it names writes it again when its name changes |
| `library/.gitignore` | Derived: the same text in every new library | **Theirs** |
| `graph/places.json` | Shared | **Union:** entries of both; where both have one, theirs |
| `folder-order` | Shared | **Theirs, then our lines that it lacks.** A second file is never read |
| `annotations/*.jsonl`, `graph/*.jsonl` | Shared logs | Union of lines, as today |
| `format.json`, `library/format.json` | Shared | As today |
| `drafts/`, `voice/`, `orphaned/`, `repairs/`, `library/trash/`, `library/themes/` | The person's words or files, one file for each thing | Keep both, as today. Two versions are rare, and dropping one could lose words |
| Everything else | This device only | Never sent (`is_synced`) |

The union of a shard is safe although it cannot see a removal: a field that its own device had dropped can come back, and that device drops it again when it next writes the shard (`clean` in `meta.rs`).

### 3.3 The change

| Where | What |
|---|---|
| `MergeStrategy`, `classify` | Three new arms, for paths under `.delu/` only: `StampedUnion` (shards), `EntryUnion` (`places.json`, `folder-order`), `TakeTheirs` (`device.json`, `.gitignore`) |
| `crates/delu-sync/src/own_files.rs`, new | The two unions as pure functions of the bytes. Stamped: `{v, items: {id: {field: [value, stamp]}}}`; at an equal stamp the larger bytes win, so both devices agree. Fields it does not know come from theirs. A file that does not parse gives way to the other one; if neither parses, theirs. The JSON shape is written down here, as `delu-sync` does not depend on `delu-doc` or `delu-graph` |
| `planner.rs`, the last arm | The unions plan as `Merged(text)`, the third as `TakeTheirs`. The same code settles two published versions in `resolve_entry_conflict` |
| push, `engine.rs:5744` | `to_send` is sorted: the person's files first (notes, pictures), then the app's. At most 50 of the app's own files (`OWN_FILES_A_ROUND`) go in one round. The rest go in `push_skips`, which already keeps a path out of the published list, and `RoundReport.more` (new) is set |
| `dsync_round_done` | `more` starts the next round at once, with a new look at the disk, and the status stays "Syncing…" |

All the person's files and all deletes go in the round that finds them, so a rename arrives whole and is never taken for a delete. A note written while the app's files go out waits for at most 50 of them: about 40 s at the trial's speed, instead of 7 minutes. The first upload of a whole library is still one round.

## 4. What goes

- The calm window for Delu Sync: its three uses of `calm_until_ms` in `native.rs` and the one in `dsync_ui.rs`. Git sync keeps its own.
- `dsync_background_flush`, and "an edit 120 s ago" as a way to say "now".
- The reset of the timer after a good round.
- "Keep both" for the files in 3.2 that have a rule now.
- `Places::merged` (`crates/delu-graph/src/places.rs:84`), written for syncing and called by nobody, with its tests.

## 5. Slices

Each can be merged by itself. 1 and 2 do not touch each other; 4 needs 3.

| | Slice | Proved by |
|---|---|---|
| 1 | **Leaving sends the last edit** (2.3): `has_unsent`, `dsync_leaving`, `written`, the calm window out | `a_rename_by_title_then_leaving_is_sent`, `an_edit_just_after_a_round_is_sent_on_leaving`, `an_edit_during_a_round_stays_waiting`, `leaving_during_a_round_sends_what_came_after`, `coming_back_receives_with_an_edit_waiting`, `a_pull_is_not_an_edit`, `leaving_with_nothing_unsent_asks_the_server_nothing` (`render_tests/dsync.rs`) |
| 2 | **Joining adds no files** (3.3) | `joining_with_an_older_copy_makes_no_second_file`, `a_note_does_not_wait_for_the_apps_own_files`, `a_rename_goes_whole_while_own_files_wait` (`engine_harness/joining.rs`); `the_later_stamp_wins_both_ways_round`, `a_damaged_shard_gives_way` (`own_files.rs`) |
| 3 | **A skipped file is shown** (1.5) | `a_skipped_file_is_never_plain_synced`, `a_skipped_file_is_tried_again`, `the_line_goes_when_the_file_is_through` (`render_tests/dsync.rs`) |
| 4 | **One name everywhere** (1.4). Rules 1 to 3 can start; rules 4 and 5 and the links wait for the owner | `names.rs`: `accents_and_capitals_fold_to_one_name`, `settling_is_the_same_on_both_devices` (random lists; settling twice changes nothing). `engine_harness/one_name.rs`: `twins_made_on_two_devices_both_reach_both`, `twins_published_at_once_settle_without_a_bounce`, `an_edit_follows_its_note_to_the_numbered_name`, `a_capitals_only_rename_never_leaves_the_note_missing`, `a_folder_spelling_is_published_once`, `twin_pictures_both_stay`. `fs_vault.rs`: `a_new_spelling_renames_in_place`. `delu-doc`: `a_numbered_note_keeps_its_versions_and_its_links` |
| 5 | **Quitting on a Mac sends first** (2.4). Needs 1 | `quit_waits_for_the_round_and_no_longer_than_five_seconds`, `quit_with_nothing_unsent_is_at_once`, `coming_back_cancels_the_quit` (`render_tests/dsync.rs`; the test platform's `hide` must stop panicking first) |

The engine tests need a disk that ignores capitals on every machine that runs them: `MemoryVault::folding()` in `crates/delu-ports/src/testing.rs`, which finds a file by its folded name and lists the spelling it was given. Each engine test runs with one folding and one ordinary vault, then with two of each.

**Once on real devices,** after slices 1 and 4: the trial's own steps with a phone and a computer. Rename by title, then Home, five times; twins made on both while offline; join with an older copy, then write a note at once.

When a slice is built, its rule moves into the [sync protocol](sync-protocol.md) (sections 1, 4, 7.4 and 7.6) and is cut here.
