# Clearing old versions, and a new server that does not double a note

Status: design, second round, 29 December 2026. The server's side (slice 1) and what comes before the first beta with sync (slice 0 and section 5) are built; the app does not clear yet, and the server still says version 1. Nothing else here is built. It adds to [sync-protocol.md](sync-protocol.md) §7. What a stolen device can do is in [sync-hostile-device.md](sync-hostile-device.md).

**Content**: the encrypted bytes of a file. **List**: a manifest, the encrypted note of what changed. **Summary**: a snapshot manifest, the whole list of files, sent once in 100 changes. **Root**: the first list after a removal. **Old**: replaced or deleted before the newest summary.

**The rule in one line: the server clears old content, and keeps every list, summary and root for good.** The first design cleared lists too. That broke joining, removals and the recovery key (section 4), and it saves little once a list is small.

## 1. Before the first beta with sync

**One small format change has to go in first: a list is padded to 1 KiB, not 16.** An app refuses any other padding (`open_as` in `envelope.rs`), so once a beta is out, lists could not shrink while one such app is in use. A list usually holds about 0.6 KB.

- Only the list of changes (`Kind::Manifest`) is written in 1 KiB. Files, summaries, roots and secret bundles are still written in 16 KiB.
- A reader takes both sizes for every vault kind, so that a later build can write the others finer. Share links are out already and stay at 16 KiB. A writer of lists uses 1 KiB. The server checks no size.
- A cut or lengthened list is refused as before: the encryption tag and the signature cover every byte. The length check only allows one way to pad.
- **What the server learns:** roughly how many files a change names, in steps of about five. It already sees how many files were sent just before, and by whom. New is the size of a rename or a delete of many notes.

**Built at the same time, no format change:** the approving device gives its current head (section 5).

Everything else can follow:

| Case | With this design |
|---|---|
| A phone on the first beta joins a library that newer apps have cleared | It joins. It reads lists and current content, and both are there |
| A phone on the first beta adds a newer device | It joins. The first head it hands over is still on the server |
| A phone on the first beta never says what it does not need | It is always waited for, so nothing is cleared while it is added |

Old versions sent before clearing exists are named at the first contact with a server that can clear.

## 2. What is wrong

**A. Nothing is ever deleted,** but with a refused root or a deleted library. One sync of a short note leaves three objects of 16 KB.

**B. The common text is thrown away.** When a server or synced copy goes, the app deletes all it remembered of it, the last synced texts too (`dsync_forget_state`, `clear_vault_state`). In the new copy every note is then "added on both sides", and one that differs keeps both whole texts. So does a device that was merely behind.

## 3. Clearing: the rule

> The server deletes content when every device has said it does not need it, and seven days have passed since the last of them said so. A device not heard from for 30 days is not waited for.

The owner decided both numbers, and that no device is ever removed by itself. Safety needs neither to be longer.

1. **A device names old content** where it drops its own copies of old lists: behind a summary that everything else is built on (the prune step of the round). It names the content in those lists, except what is
   - in the summary, or in any list it keeps,
   - in its own last synced list or its upload journal,
   - a version named as left out (§7.2 "What cannot be read").
2. **It names before it drops**, so a lost request is made again. It names nothing while a list of its own is unsent, while it only reads, or before it has moved to the history of the newest key.
3. **The 30 days hold only for a device that has named something before.** One that never has is always waited for.
4. **The server's clock counts.**
5. **Removing a device forgets what it named.** So does Recover, for each device it signs out.
6. **What was old never becomes current again.** Two places could do that today, and slice 2 changes them:
   - A removal's root puts the last good version of a file back when the newest one is missing on the server (`server_copy`). It sends that text again under a new id. Without a text to send, it names the version as left out.
   - A list that was never acknowledged is sent again as it was, before anything is read. If the server has any list this device has not read, and not this one, the waiting list is dropped and made again from the files, as is done today for one that is outdated here.
7. **An old version that is not there is no missing file.** The card "is missing on your sync server" is for current content only. Today every failed read of content leads to it (`fetch_entry_text`).

### On the server

- `POST /v1/vaults/{id}/unneeded` with `{ids}`, at most 2,000, signed, inside the limit of 30 for calls that change the library. Ids the server does not hold, **and ids of anything but content, are ignored**. It is taken up to 980 MB, so a full library can still clear.
- Table `unneeded`: device, time, ids packed in one row for each request. Table `heard`: device, day; written once a day, at a device's first read of the feed.
- **Clearing** runs inside such a request, at most once an hour and 500 objects, in one transaction.
- Content loses its bytes and its row. Its number stays in the change feed, so every row a device remembers is still there.
- The version becomes 2. A server of version 1 answers 404, and nothing is named.

### A stolen device

A thief can name what others need. That does nothing while one honest device was heard from in the last 30 days. If the thief removes the others first, seven days are left, as with deleting the library. **A thief can never have a list deleted,** so nobody can use "that was cleared" to explain a gap in the history.

## 4. Every use of the past

Read from the code, one call at a time: every read by id or number in `engine.rs`, `own_words.rs`, `rotation.rs` and `client.rs`. "Breaks" says what clearing lists would have done.

**Lists**

| Who reads | What it needs | If lists were cleared |
|---|---|---|
| A round (`pull_feed`, `take_change`) | Each new list; from the first one when joining | Breaks through the pin, below |
| The pin (`round`) | The chain of lists from the pin to the newest | **Breaks:** "rollback", nobody joins |
| `start_history` | The root of the newest removal | **Breaks:** refused; or, if only the root is kept, it is a second head and deleted notes come back |
| `follow_once`, `fetch_list`: a new key, Recover, `look` | Summaries that name who signed each removal, back to the first | **Breaks:** the recovery key opens the library only in part |
| `unseen_by`, `held_unseen`: following a removal | Lists back from the root and from this device's last one | **Breaks:** own words are not put back, every note is joined without a base |
| `load_graph`, `refetch_manifests`: a lost local copy, a fork, a resend | A list by id, back to where two versions parted | Breaks for a device that lost its copies |
| `versions_since`: naming a version left out | The lists back to the last good version | Names too little |
| `merge`: Merge and sync | All lists, and the newest one both have held | Finds an older common state or none: doubled text |
| `join_preview`, a refold | All lists from the first | Breaks as joining does |
| `verify_seen`, `verify_head`, `feed_has` | One row, or one list, that was there before | "Rollback" for a row that is gone |
| `holds_first_snapshot`: finishing a new library after a lost reply | The very first summary | **Breaks:** creating it looks failed |

**Content**

| Who reads | What it needs | May the old go? |
|---|---|---|
| Writing and joining files (`take_theirs`, `commit_remote_base`, conflict copies) | Current content | It is never old |
| Joining two heads (`resolve_entry_conflict`) | Both versions and their common one | Yes, with rule 6. Naming waits until all heads are joined |
| The base of a merge (`round`) | The last synced text | Yes. Notes keep it on the device. Other text files do not; it is in the device's own last list, so it goes only after 30 days away |
| `restore_from_base` | The last synced version | Yes. The next round brings the newer one |
| Own words after a removal (`old_text`) | An older version this device wrote | Yes. Limit 5 of §7.2 already says so |
| A removal's check (`server_copy`) | Current content | It is never old, with rule 6 |
| An upload tried twice (`upload_file`) | What it has just sent | No list names it, so nobody can |

**Neither:** pairing itself reads messages and key records. Share links are copies in a folder of their own. A server restored from a backup has the lists, the content and the names of one moment.

The first design missed three, and more stand in the table. With lists kept, none has to be made safe one by one.

## 5. The pin

**What it is for.** A server, or a removed device or thief with its help, can show an old state or one cut short. A device that has seen more is protected by the last row it saw. A new device has seen nothing. It has only the head the approving device gives it, and must find that head behind the newest list.

**The rule stays: a pin is met only by following names, each with its hash, from the newest lists back to it.** A summary never stands for what is before it. As the server deletes no list, a missing one is always a fault.

**What was weak.** The approving device gave the first head it ever had (`keep_anchor` sets it once), and a server could show a new device any state since then. Two changes, both only in the app:

1. **Give the current head.** `approver_head` reads the pin of the saved sync state, and the first one only where nothing was synced yet. The head is taken once, when the invite is made, and used again at the approval: the new device refuses a wrap whose head is not the one it was shown. A saved pin from before the last removal gives the root of the new history.2. **Keep it across a removal.** `switch_history` moves the pin to the root only when the pin is of the older history (what was read of it, so signed by a device). Else it stays: a server that does not show it has gone back.

Turned down: a summary that stands for all before it (the first proposal for the fault). Any device still added can sign a summary of an old state, and with a dishonest server a new device could not tell.

## 6. What a person loses

**Nothing they can reach today.** No screen reads an old version from the server. Version history is on each device and is not touched. Someone who has only the recovery key gets the newest state, as today, and no history.

After more than 30 days away, a text file that is not a note, changed on both sides, keeps both texts.

## 7. Size and cost

Counted by filling the server's tables in SQLite with the real row shapes; not measured on Cloudflare. One sync, a note and the app's own file, leaves 51.6 KB for good today. With content cleared it is 17.4 KB with lists of 16 KiB, 5.1 with 4, 4.6 with 2 and **2.1 KB with lists of 1 KiB**. (2 KiB is no better than 4: one row fits on a page of the database.)

**Summaries stay too, and in a large library they weigh more than the lists:** 49 KB with 200 files, 458 KB with 2,500. One in 100 changes is 167 MB a year at 100 syncs a day. So they are sent less often there: **when the lists since the last summary take as much room as the summary would, and never before 100 changes.** Then summaries at most double what the lists take, however large the library. No format says when, so this can come later (slice 5).

Years until the server is full (900 MB), all devices together, with short notes and no pictures:

| Syncs a day | 200 files, today | 200 files, new | 2,500 files, today | 2,500 files, new | 2,500 files, summary each 100 |
|---|---|---|---|---|---|
| 10 | 4.7 | over 50 | 4 | over 50 | 34 |
| 30 | 1.6 | 31 | 1.4 | 18 | 11 |
| 100 | under 0.5 | 9 | under 0.5 | 5 | 3.4 |

That is good enough. A library that does fill up moves to a new copy, and slice 3 makes that harmless. Old summaries are not cleared: they are links of the chain, and the recovery key reads them.

- **Content waiting to go** is 6, 11 and 30 MB at 10, 30 and 100 syncs a day.
- **Reading all lists when joining** grows for good: a year at 30 syncs a day is 13 MB, at 100 it is 42 MB (today 180 and 600 MB). Slice 4 ends it.
- **Rows:** clearing content writes 2 (measured in local workerd, one for each table), about 400 for 100 syncs. 500 objects an hour is at most 24,000 a day of the free 100,000 ([deletes count](https://developers.cloudflare.com/durable-objects/platform/pricing/)).
- **Is the space given back?** For our limit, yes: `databaseSize` [leaves out free pages](https://github.com/cloudflare/workerd/blob/main/src/workerd/api/sql.c%2B%2B). Not known: whether Cloudflare's own count for the account shrinks. The first real try looks at the dashboard.

## 8. A new server does not double a note

**When is an old text surely the common one?** When both sides say that what they have grew from it. Each device knows this of itself: its file is its last synced text plus its own edits.

1. **Keep it.** When a synced copy goes, the device keeps its record of it (list, texts, lists since the last summary) until the first round with the next copy has finished. It is deleted at once when the person turns sync off for good. It counts only for the same folder (`is_this_folder`).
2. **Say it.** The device that sends its files to a new copy puts `grew_from` in the list that first names them: the id of the old copy and, for each note, the hashes of the texts it knows its own grew from. Those are its last synced text and the earlier ones in the lists it still holds. Versions named as left out are not among them. The field is optional and encrypted, is sent once and is not carried on. An older app ignores it.
3. **Use it.** A joining device takes its own last synced text as the base of a note only if **all** of these hold: it comes from the same old copy; the note is at the same path; the hash is among those named; the text it kept still has that hash. The usual merge follows.
4. **Otherwise as today:** both whole texts, marked.

It is safe because the text named is an ancestor of both files, which is all a three-way merge asks. Two texts that merely look alike prove nothing. A device that was behind is covered too: its old text is among the hashes.

**A false `grew_from`** can come only from an added device and can do no more than an edit by it.

**What stays:** a device behind more than those lists, a note renamed in between, or a second new copy made before this device joined keeps both texts. A note deleted in between comes back, as when joining.

## 9. Servers and apps already there

| | Server 1 | Server 2 |
|---|---|---|
| App of the first beta | as today | syncs; nothing is cleared while it is added |
| App with clearing | syncs; nothing is cleared | clears |

`MIN_SERVER_VERSION` stays 1. `SERVER_VERSION` becomes 2 in `delu-sync-server` and `delu-cloudflare`, which shows the Update row. This is its first real use. **Before a beta brings it:**

- Update a real server of version 1 from the app itself, with notes in it; every file is the same after, and both devices go on. An app updated in place then updates its server.
- A database of version 1 opens in version 2 and gets the two tables.
- Stopping half way leaves version 1 or 2 working. Quitting in the middle gives the permission back, or the page says it has not.
- The row says that only the device that made the server can update it.

## 10. How others do it

| System | What it does | What we take |
|---|---|---|
| [Certificate Transparency](https://www.rfc-editor.org/rfc/rfc9162.html) | The log only grows. Whoever holds an old head can have it proved that the new one contains it | The pin, and the reason to keep every list: the chain is our proof |
| [TUF](https://theupdateframework.github.io/specification/latest/) | A client remembers the newest state it trusted and refuses an older one | Give a new device the newest head, not the first |
| [Git, shallow](https://git-scm.com/docs/shallow) | Cuts history by pretending some commits have no parents | The warning: a cut root is what brought deleted notes back |
| [CouchDB](https://docs.couchdb.org/en/stable/maintenance/compaction.html) | Drops old texts and keeps small records of the old revisions, to settle conflicts | Exactly our split |

## 11. Turned down

- **Clearing lists,** with a summary as the new start: sections 4 and 5.
- **Clearing lists but for roots and each sender's newest summary.** It mends the recovery key, not joining.
- **Time alone.** The server cannot tell an old version from a note nobody has touched for a year.
- **One device decides.** One fault or one thief deletes what everybody needs.
- **The server is told which content is current.** It deletes a running upload, and learns which files belong together.

**Left out:** cleaning up uploads that were never finished; a button "clear now"; a history on the server.

## 12. Slices

Tests come first and are shown failing.

**0. Before the beta** (`delu-crypt`; the head in `delu-sync` and the app). Built.
- `a_list_of_changes_is_padded_to_1_kib`, `one_of_16_kib_still_opens`, `every_vault_object_opens_at_either_length`, `any_other_length_is_refused`, `a_cut_or_lengthened_one_is_refused`, `a_share_object_of_1_kib_is_refused`
- `a_new_device_is_not_shown_a_state_from_before_it_was_added`, with and without a removal; `a_round_between_invite_and_approval_does_not_stop_it`

**1. The server can clear** (`delu-sync-server`, built; `SERVER_VERSION` is raised to 2 by slice 2). Against what was asked for first:
- `may_go` is true for `Kind::DataBlob` only. Out go: the list branch of the 30 days, the rule for the newest row, the rule for roots and each sender's newest summary, `from_feed` in `drop_object`, and their tests.
- New: `no_list_summary_or_root_ever_goes`, whoever names it, and `the_feed_keeps_every_row`.
- The rest stays: route, two tables, 7 and 30 days, 500 an hour, version 2, both stores and workerd.

**2. The app names old content** (`delu-sync`), rules 1 to 7.
- **Random model test** `clearing_loses_no_text`, on the runner of `slice4_invariants.rs`. Two to four devices edit, rename, delete, go away for up to 60 days, stop at any write; the clock moves by days. Steps that must occur in every run: **a device joins, the recovery key opens the library, a device is removed, the server is restored from a backup, each of them after everything that may go has gone**. The same steps run twice, with clearing and without. At the end the folders are the same on all devices, no deleted note is back, every line somebody typed and nobody deleted is in a note, and both runs have the same lines in the same notes, each as often. A device away for over 30 days may have both texts of a file that is no note.
- A second run has one hostile device that names everything, lists too. A third has a device of the first beta, which names nothing.
- `a_server_that_went_back_is_still_caught`: for an old device and for a new one, after clearing
- `a_root_never_names_old_content_again`, `an_unsent_list_from_before_30_days_doubles_nothing`, `an_old_version_that_is_gone_is_not_said_to_be_missing`, `a_server_of_version_1_is_asked_once_a_session`
- Accepted when 1,000 syncs of one note, on two devices over 30 days, leave less than 20 MB on the server.

**3. A new server does not double a note** (`delu-sync`, then the calls to `dsync_forget_state`).
- `one_line_on_each_side_merges_after_a_new_server`, `a_device_that_was_behind_takes_the_newer_text`, `the_same_after_a_new_synced_copy_of_a_full_server`
- `no_base_without_proof`: another old copy, another folder, a hash not named, a kept text that was changed, a version left out
- The model test with "the server goes, one device makes a new one" as a step.
- `the_old_record_is_deleted_after_the_first_round`, `a_quit_before_that_keeps_it`

**4. Joining reads from the newest summary.** Only reading changes: the newest summary and what follows, then older lists by id until the pin is met and every fork is settled. Measure first, with 10,000 and 40,000 lists; build it when that is slow.

**5. Summaries by weight** (section 7). `the_summaries_never_outweigh_the_lists` in a library of 2,500 files; a device that counts to 100 and one that weighs work together.

**6. Who holds things up** (app, small; drawn first). The device list says when each device last synced. On a server more than half full, a device away for over 30 days that never named anything gets one line: "Old versions are kept for this device. Remove it if you no longer use it."

**Then the real try** of section 9, with the owner's sign-in.
