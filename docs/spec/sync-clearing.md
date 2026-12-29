# Clearing old versions, and a new server that does not double a note

Status: design, 29 December 2026. Nothing here is built. It adds to [sync-protocol.md](sync-protocol.md) §7. What a stolen device can do is in [sync-hostile-device.md](sync-hostile-device.md). "Read" means found in the code and not run; numbers marked "counted" come from the table definitions.

**Content**: the encrypted bytes of a file. **List**: a manifest, the encrypted note of what changed. **Summary**: a snapshot manifest, the whole list of files, sent once in 100 changes. **Old**: replaced or deleted before the newest summary.

## 1. Before sync is on for beta users

**Nothing here has to be in first. No format, id or server record has to change now to make this possible later.**

| Could it be too late afterwards? | Answer |
|---|---|
| Format of lists and files | No. Clearing needs no new field. The fix for doubled notes adds one optional field, which older apps carry along or ignore (`extra` in `manifest.rs`) |
| Ids | No. Content ids are random and never used again. A list only ever names content from the list just read, or content just sent (`engine.rs`, `to_send` and `upload_file`) |
| What the server records | No. It keeps no dates today. A date that is missing is read as "keep" |
| Apps of the first beta that are never updated | No. A device that has never said "I do not need this" is always waited for (rule 3), so nothing is cleared under it |
| Old versions sent before clearing exists | No. The first contact with a server that can clear reads the history once from the start and names them all |

**Recommended:** do not hold the beta for this. Build slices 1 and 2 next, and put them in the first beta if they are ready. Two reasons, neither about safety: a forgotten device that has only ever run the first beta holds clearing up until it is removed, and the fewer servers there are, the easier the first real update is.

**The latest date** is about three months after sync is on. The measured worst case fills a server in about five.

**May follow at any time:** slice 3 (doubled notes) and slice 4 (which device holds things up). Until slice 3, a new server can double a note that differs, as today. No text is lost.

## 2. What is wrong

**A. Nothing is ever deleted.** The server drops content only with a refused root or a deleted library (`sql_store.rs`, `drop_unsent_blob`, `purge_vault`). One sync of a short note leaves three objects of 16 KB, the smallest size there is.

**B. The common text is thrown away.** When a server or synced copy goes, the app deletes everything it remembered of it, the last synced texts too (`dsync_forget_state` in `dsync_ui.rs`, `clear_vault_state` in `dsync.rs`). In the new copy every note is then "added on both sides", and one that differs keeps both whole texts. The same happens to a device that was merely behind: every note it had not yet received comes in twice, edited there or not (read).

## 3. Clearing: the rule

> The server deletes an object when every device has said it does not need it, and seven days have passed since the last of them said so. For **content**, a device not heard from for 30 days is not waited for. For **lists**, every device is waited for, however long.

1. **A device names what it no longer needs.** It does this where it already drops its own copies of old lists: behind a summary that everything else is built on (`engine.rs`, "Prune sealed manifests", rules 1 to 3). It names those lists, and the content they name, except content that is
   - in the summary, or in any list it keeps,
   - in its own last synced list or its upload journal,
   - a version named as left out (§7.2 "What cannot be read").
2. **It names before it drops**, so a lost request is made again. It names nothing while a list of its own is unsent, while it only reads, or before it has moved to the history of the newest key.
3. **The 30 days hold only for a device that has named something before.** One that never has is always waited for.
4. **The server's clock counts**, for the 7 and the 30 days. No device's clock is used.
5. **Removing a device deletes what it named.** So does Recover, for each device it signs out.

Only explicit names count. "Delete all that is not in this list" would be shorter, but it would take a file that another device is uploading right now.

### On the server

- `POST /v1/vaults/{id}/unneeded` with `{ids}`, at most 2,000. It is signed like any call, and counts against the limit of 30 for calls that change the library. Ids the server does not hold are ignored. It is taken up to 980 MB, so a full library can still clear.
- Table `unneeded`: device, time, ids packed in one row for each request. Table `heard`: device, day; written once a day, at a device's first read of the feed.
- **Clearing** runs inside such a request, at most once an hour and at most 500 objects. It takes the ids that every device waited for named more than 7 days ago, and deletes them in one transaction. Two devices at once are two requests in a row: the object handles one at a time.
- **Content** loses its bytes and its row; its number stays in the change feed (about 100 bytes), which clients pass over already. **A list** loses its feed row too, so a new device does not ask for it.
- The version becomes 2. A server of version 1 answers 404, and the app drops its own copies as it does today.

### The cases asked about

| Case | What happens |
|---|---|
| Offline for months | It keeps the last synced text of every note itself (`base_text`), so it needs no old content. It does need the chain of lists, to prove that the new state grew from its own. Those are kept for it. Its edits merge as usual |
| In the middle of a download | It has named nothing, so nothing goes. If it stays away for 30 days in the middle, a file can be gone; its next round reads a newer list |
| A half-finished upload | No list names it, so nobody can. It stays: a small leak, accepted |
| Two devices clear at once | See above. The order makes no difference |
| A wrong clock | A device's clock has no effect. If the server's jumps ahead, waiting ends early, but only for what honest devices named |
| A removed device | It is not waited for, and what it named is forgotten |
| Joined after a removal | It reads the older lists on its way (`behind`) and names them, so it does not hold up what is older than itself |
| The recovery key | It reads the newest summary, what follows it, and the key records. None of these is ever old. Key records are never cleared |
| A server restored from a backup | Merge and sync reads from the start, so everything is named again |

### A stolen device

A thief can name what others need. That does nothing while one honest device has been heard from in the last 30 days. If the thief removes the other devices first, the seven days are left, as with deleting the library, and Recover in that time forgets what the thief named. A thief who does it, unnoticed, for longer can make the server lose content. The person's devices keep their files. That is no more than a thief can do today by emptying the notes.

A thief who names nothing keeps old versions from being cleared until removed. They can fill the server today as well.

## 4. What a person loses

**Nothing they can reach today.** No screen reads an old version from the server. Version history is on each device and is not touched.

The engine reads old content in four places (`fetch_entry_text`):

| Use | After clearing |
|---|---|
| A merge base that is missing on this device | Both texts are kept, as today when it cannot be read |
| A merge of two versions that crossed on the server | Their common text is newer than the summary, so it is there. One exception is tested in slice 2 |
| Restoring files after "many files were deleted" | Notes come from this device. A picture replaced elsewhere more than 30 days ago may not |
| Putting back own words after a removal that was not seen | Those words may be in History only. This is already limit 5 of §7.2 |

Said plainly: someone who loses every device and has only the recovery key gets the newest state, as today. They get no history.

## 5. Size and cost

Counted from three objects of 16 KB for each sync, on Cloudflare:

| Syncs a day | Today, a year | With clearing | One forgotten device in the list |
|---|---|---|---|
| 30 | 550 MB | about 15 MB of old versions at any time | 15 MB, and 180 MB a year |
| 100 | 1,800 MB | about 40 MB | 40 MB, and 600 MB a year |

- **Requests:** one for each device in 100 changes.
- **Rows:** sending a file writes 6. Clearing content writes 3 and a list 4 (counted; [deletes count as writes](https://developers.cloudflare.com/durable-objects/platform/pricing/)). For 100 changes that is about 1,000 beside the 1,800 for sending. 500 objects an hour is at most about 45,000 rows a day, under half of the free 100,000.
- **Is the space given back?** For our limit, yes. `databaseSize`, which the 900 MB is measured by, [leaves out free pages](https://github.com/cloudflare/workerd/blob/main/src/workerd/api/sql.c%2B%2B) (`getDatabaseSize`), and SQLite fills them again. When full, [a DELETE still works](https://developers.cloudflare.com/durable-objects/platform/limits/). **Not found:** whether Cloudflare's own count for the account (5 GB) shrinks too. The first real try should look at the dashboard.
- **The whole list once in 100 changes:** 475 KB in the large library, about 5 KB a sync. It stays as it is. It is what makes clearing possible, and old ones are cleared with the lists.

**The self-hosted server** follows the same rule. Its files go after the transaction, as for a dropped root (`take_dropped`).

## 6. Three uploads for one typed change

| Upload | Why |
|---|---|
| The note | Its new text |
| The list | Says that it changed |
| `.delu/library/meta/<device>/<nn>.json` | The app stamps the note's `modified` time in its own file (`meta.rs`, `KNOWN`). A change made by another program does not, so it costs two |

**It can be fewer without a change to the protocol:** hold the app's own file back while only that time changed. **Not now.** The folder would then always have something unsent, so leaving the app would start a round each time (`has_unsent`), and the other device would sort by an old time. With clearing it saves requests and no lasting space.

## 7. A new server does not double a note

**When is an old text surely the common one?** When both sides say that what they have grew from it. Each device knows this of itself: its file is its last synced text plus its own edits.

1. **Keep it.** When a synced copy goes, the device keeps its record of it (list, texts, lists since the last summary) until the first round with the next copy has finished. Then it is deleted. It is deleted at once when the person turns sync off for good. It counts only for the same folder (`is_this_folder`).
2. **Say it.** The device that sends its files to a new copy puts `grew_from` in the list that first names them: the id of the old copy and, for each note, the hashes of the texts it knows its own grew from. Those are its last synced text and the earlier ones in the lists it still holds, about the last 100 changes. Versions named as left out are not among them. The field is encrypted like everything in a list, is sent once and is not carried on.
3. **Use it.** A joining device takes its own last synced text as the base of a note only if **all** of these hold: it comes from the same old copy; the note is at the same path; the hash is among those named; the text it kept still has that hash. The usual merge follows.
4. **Otherwise as today:** both whole texts, marked.

Why it is safe: the new copy's text grew from T, because its sender says so of its own file. This device's file grew from T, because T is what it last synced. So T is an ancestor of both, which is all a three-way merge asks. Two texts that merely look alike prove nothing, and are not used.

This also covers a device that was behind: its old text is among the hashes, so an unedited note just takes the newer text.

**A false `grew_from`** can come only from an added device, since lists are signed. It can do what an edit by that device can do, and History keeps the text before.

**What stays:** a device more than about 100 changes behind, a note renamed in between, or a second new copy made before this device joined keeps both texts. A note deleted in between comes back, as when joining. The sync-protocol rule (§4, "Which note a file on this disk is") stays: across a history nobody has seen, there is no base. `grew_from` is how it is seen, note by note.

## 8. Servers and apps already there

Only ours, from 28 December. Sync was locked in every beta up to 0.3.0-beta.1.

| | Server 1 | Server 2 |
|---|---|---|
| App of 28 December | as today | syncs; nothing is cleared while it is added |
| App with clearing | syncs; nothing is cleared | clears |

So the least version an app needs stays 1 (`MIN_SERVER_VERSION`), and nobody is forced to update. `SERVER_VERSION` becomes 2 in `delu-sync-server` and `delu-cloudflare`, which shows the Update row. This is its first real use.

**Before a beta brings it:**

- Update a real server of version 1 from the app itself, with notes in it; every file is the same after, and both devices go on. So far only a test program has done this on Cloudflare.
- An app updated in place then updates its server, in one go. This was not seen yet.
- A database made by version 1 opens in version 2 and gets the two tables (as `RECOVERING_TABLE` does).
- Stopping half way leaves version 1 or version 2 working. This was seen against the stand-in.
- Quitting in the middle gives the permission back at the next start, or the page says it has not been given back.
- The row says that only the device that made the server can update it.

## 9. How others do it

| System | What it does | What we take |
|---|---|---|
| [Git](https://git-scm.com/docs/git-gc) | Deletes only what nothing refers to, and only when it is two weeks old. Its manual says running beside a writer still has some risk | A waiting time. We add the devices' word, because a waiting time alone is a guess |
| [CouchDB](https://docs.couchdb.org/en/stable/maintenance/compaction.html) | Drops old texts and keeps small records of the old revisions, to settle conflicts later | Exactly our split: content goes early, lists stay for whoever is behind |
| [Cassandra](https://cassandra.apache.org/doc/latest/cassandra/managing/operating/compaction/tombstones.html) | Forgets a delete after ten days. A node away for longer brings the data back | The warning: never drop lists by time alone |
| [restic](https://restic.readthedocs.io/en/stable/060_forget.html) | Locks the store while it prunes | Nothing. Devices that are offline cannot be locked out |
| [Obsidian Sync](https://obsidian.md/help/sync/version-history) | Keeps old notes 1 or 12 months by plan, attachments two weeks, then deletes for good | Old versions on a server may end. Ours are not offered to anyone, so they can end sooner |
| [Automerge](https://github.com/automerge/beelay/blob/main/docs/sedimentree.md) | Keeps the whole history and packs it | Nothing. Our files are whole, so there is little to pack |

We found nothing on Syncthing's clean-up that is current enough to cite.

## 10. Turned down

- **Time alone** (delete after 90 days). One rule and no names. But the server cannot tell an old version from a note nobody has touched for a year, and a device away for longer would double its notes.
- **One device decides.** Half the traffic. But a thief, or one fault in one device, deletes what everybody needs.
- **A new history every so often, as after a removal.** It is built already. But a device that was away has not seen it, and gets both texts of every changed note.
- **The server is told which content is current.** Simple for the server. But it deletes a running upload, and tells the server which files belong together.
- **Notes inside the list, one upload for each change.** A third of the size. But it is a new format, and then content cannot go while the list stays.
- **A trail of earlier hashes on every note, for good.** It would cover a device any time behind. But it makes every list larger, for a server that is replaced once in years.

**Left out:** cleaning up uploads that were never finished; a button "clear now"; a setting for the days; a history on the server; packing the feed's numbers.

## 11. Slices

Each is about half a day for one builder. Tests come first and are shown failing.

**1. The server can clear** (`delu-sync-server`). The route, two tables, version 2, both stores and workerd.
- `nothing_goes_until_every_device_named_it`, `and_not_before_seven_days`
- `content_does_not_wait_for_a_device_away_for_30_days_and_a_list_does`
- `a_device_that_never_named_anything_is_always_waited_for`
- `a_removed_devices_names_are_forgotten`, `recover_forgets_what_a_thief_named`
- `a_cleared_list_leaves_the_feed_and_the_last_row_seen_stays`
- `a_full_library_clears_and_takes_files_again`, `clearing_stops_at_500_objects`
- `a_database_of_version_1_opens`
- Accepted when the database is smaller after clearing, in workerd too.

**2. The app names what it does not need** (`delu-sync`). One step before the existing prune, and one full read at the first contact with version 2.
- **Random model test** `clearing_loses_no_text`, built on the runner in `slice4_invariants.rs` (`prop_sync`). Two to four devices edit, rename, delete, go away for up to 60 days, stop at any write, join, are removed; the clock moves by days. The same steps run twice, with clearing and without. After every device has synced: the folders are the same on all, every line somebody typed and nobody deleted is in a note, and **the two runs end with the same lines in the same notes, each as often**. (Not byte for byte: the extra requests use up random numbers, and ids decide which version stands first.)
- A second run of it has one hostile device that names everything. No honest device loses a file or a line.
- `a_device_away_for_a_year_merges_its_edit`: no doubled text
- `a_new_device_joins_after_clearing`, `the_recovery_key_opens_after_clearing`, `joined_after_a_removal_it_holds_nothing_up`
- `an_unsent_list_from_before_30_days_doubles_nothing`: a list that was never acknowledged is sent before anything is read, so its common text can be gone. If it fails, such a list counts as outdated when the feed has anything newer. It is then made again from the files, as is done today for one that is outdated here.
- `a_server_of_version_1_is_asked_once_a_session`
- Accepted when 1,000 syncs of one note, on two devices over 30 days, leave less than 60 MB on the server.

**3. A new server does not double a note** (`delu-sync`, then the calls to `dsync_forget_state`).
- `one_line_on_each_side_merges_after_a_new_server`: the case that was seen
- `a_device_that_was_behind_takes_the_newer_text`
- `the_same_after_a_new_synced_copy_of_a_full_server`
- `no_base_without_proof`: another old copy, another folder, a hash not named, a kept text that was changed, a version left out. Both texts are kept each time
- Random: the model test above, with "the server goes, one device makes a new one" as a step. No line is lost, and a text is merged only where the model knows the common one.
- `the_old_record_is_deleted_after_the_first_round`, `a_quit_before_that_keeps_it`

**4. Who holds things up** (app, small; drawn first). The device list says when each device last synced, which also tells two called "Mac" apart. On a server more than half full, a device away for over 30 days gets one line: "Old versions are kept for this device. Remove it if you no longer use it."

**Then the real try** of section 8, with the owner's sign-in.

## 12. For the owner

1. **30 and 7 days?** Recommended. Shorter saves little: at 100 syncs a day, a week is about 35 MB.
2. **Never remove a device by ourselves,** however long it is away? Recommended. A person does it, and slice 4 shows which one.
