# A stolen device and the synced library

Status: design, 24 December 2026. All seven slices are built; the app screens have not been run. The protocol is [sync-protocol.md](sync-protocol.md) §7; the code read is `crates/delu-sync-server` at `4d4b7ff8d`, so sections 1 and 2 describe it before those slices.

**Thief** below means whoever holds one device that is still added, without the recovery key. "Read" marks what was found by reading the code and not run.

## The promise

What was asked for: whoever holds the recovery key can always get rid of the library and of any device, whatever an added device did before, and a thief cannot make that wait more than minutes.

**Today it is false.** The recovery key can only add a device, and the thief can hold or remove that device like any other. A library the thief is deleting cannot be opened with the key at all.

**With the four rules below it is true of everything our server decides**, in this form:

> With the recovery key, one request deletes the synced copy, gone 7 days later and taken back only by the key, and one request signs out every other device the person does not keep. Nothing an added device did can refuse either request or undo it, unless the person keeps the thief's device.

It cannot be had in full. What stays outside it:

1. **Cloudflare's free day.** Anyone who knows the server's address, added or not, can spend the account's 100,000 requests. The server then answers nobody until midnight UTC. The wait is up to a day, and a flood can start again at midnight. The way out is the Cloudflare account ([below](#cloudflares-daily-allowance)). On your own server, a full disk is the same kind of limit.
2. **A thief the person keeps.** The key signs out every device the person does not tick (decided 24 December 2026). Ticking the stolen one keeps it.
3. **Without the key there is no promise against a thief who fights back.** Any device may remove any other, so the first one wins. Remove and Delete do work against a thief who does nothing special, which is the usual theft.
4. **What the thief has already read** stays read, and notes they changed or deleted before being signed out stay changed in the synced copy.
5. **A recovery key saved on the stolen device** makes the thief equal to the person. Whoever acts first wins.

## 1. Every route today

"Library limit" is a count per minute shared by all devices of the library, so the thief can spend the person's share. "Room" is the 900 MB ceiling for files (980 MB for a root). "Hold" is the 10-minute write block a refused removal puts on the devices it names.

### Signed by an added device

| Route | Writes | Weighed by room | Limit | Hold blocks it | What a thief gains |
|---|---|---|---|---|---|
| `PUT blobs/{id}` | file rows, a feed row | yes | 120 a minute, library | yes, except a root | Fills 900 MB in under a minute. With small files, spends the share so the person's root is refused (read) |
| `POST epochs` (remove) | a record up to 160 KiB, removed rows, the root's feed row; **`held` rows when refused** | no | none | no | **H1a**: 512 unweighed rows a request. **H1b**: removals of nobody use up the root's room, and holds block the person. Records past 32 MiB in all stop every device from following (`MAX_KEY_RECORD_BYTES`, about 205 removals, read) |
| `POST devices` | a device row | no | **none** | yes | **H1c**: more devices than one removal can name |
| `POST pairings` | an invite row | no | 10 a minute and 16 open, library | yes | Keeps 16 open, so the person cannot add a device |
| `POST pairings/{id}/approve` | a device row, the wrap | no | none | yes | As `POST devices` |
| `POST pairings/{id}/end`, `hello`, `join-status/ack` | the invite row | no | none (`hello`: as the unsigned invite routes) | yes | Ends the person's invite if it knows the id |
| `DELETE` the library | the state, a replay row | no | none | **yes** | Starts the 7 days. The person cannot delete while held |
| `POST cancel-delete` | the state, a replay row | no | none | yes | Undoes the person's delete, every time |
| `GET changes`, `epochs` | a rate row | no | 600 a minute, library | no | Spends the share, so other devices cannot read. `GET epochs` loads every record before it cuts the page (read), so many large ones can exhaust the Worker's memory |
| `GET blobs/{id}`, `POST blobs:get` | a rate row | no | 6,000 and 1 GiB a minute, library | no | As above, and reads the library until removed |
| `GET devices`, `pairings/{id}` | nothing | - | none | no | Sees the list of devices |

### Not signed by a device

| Route | Who | Writes | Limit | What a hostile caller gains |
|---|---|---|---|---|
| `GET slot`, `recovery-challenge` | anyone with the library ID | nothing | 60 a minute a source, **and 120 a minute for the library over all sources** | Two requests a second from anywhere use up the library's 120, so **the person's recovery is refused** (read) |
| `POST devices/recovery` | holder of the recovery key | a used challenge, a device row | the same two | Same block. 410 while a delete is under way, so a thief's delete also shuts the key out |
| `pairings/{id}/join`, `join/end`, `join-status`, `GET hello` | anyone with the invite line | the invite row, at most 2 KiB | 120 a minute a source, 120 for the library, 60 polls an invite | Blocks or ends that invite |
| `POST /v1/vaults`, `GET /v1/creation` | holder of the setup password | a new library | 120 a minute a source | A stolen device that saved the setup password can start libraries and fill the account's 5 GB |
| Share links (own server only) | the sharing key | files | their own | Not part of the library. The server's owner ends a link with `remove` |

### Kept by the server itself

| Rows | Bound today | Gap |
|---|---|---|
| Replay records | pruned per device after 10 minutes | no limit on the calls that write them; written even when the call is then refused with a 4xx |
| `held` | never deleted | H1a |
| `rate_persist` | one row a counter | a row for each source with 15 bad signatures, never pruned; a stranger can add them (read) |
| Used challenges | pruned at expiry | only the key can write one |
| Feed | grows with files | none beyond the files |
| Epoch number | 65,535 | a thief making removals without pause uses them up in some days, and nothing can be removed after that (read). Delete is not affected |

A list of changes is padded to 1 KiB, so its size tells the server roughly how many files one change names, in steps of about five, also for a change that sends no file (a rename, a move or a delete of many notes). Names and text stay hidden.

### Cloudflare's daily allowance

[100,000 Worker requests](https://developers.cloudflare.com/workers/platform/limits/#daily-requests) and [100,000 rows written](https://developers.cloudflare.com/durable-objects/platform/pricing/) a day on the free plan, deletes counted as writes. Past the rows, Cloudflare says objects "cannot start until the limits reset", so even a read fails. Today 200 refused removals (512 rows each) spend the rows. Without the hold it takes many thousands of requests, but refused requests count too, so **no code of ours stops a flood.**

What then: the thief cannot read or change anything either while the server is out. The person can

- try again just after midnight UTC, when one request is enough; or
- sign in to Cloudflare and [turn off the server's address](https://developers.cloudflare.com/workers/configuration/routing/workers-dev/), which stops everyone, then delete the server. Cloudflare documents that deleting the *storage class* [destroys its data](https://developers.cloudflare.com/durable-objects/reference/durable-objects-migrations/#delete-a-durable-object-class). We found no page saying that deleting the Worker in the dashboard does the same: check it in the first real try.

On the paid plan there is no daily stop, and the owner pays for the flood.

## 2. The rules

### Rule 1. The recovery key acts by itself

The key's signing half is already on the server (`enrol_pub`, set when the library is made; no route changes it). Three requests use it, each signed over a fresh challenge under its own label:

- **Delete with the key** (`POST …/recovery-delete`). Starts the 7 days, as an ordinary delete does, whatever a device did before: no room, no limit shared with devices, no 410. **Only the recovery key cancels it**, by Recover; a device that asks is told so (`409 key_delete`). It writes a used challenge and the state, which fit in the last 20 MB that no device's call can fill. If the storage refuses, the answer is an error and never "deleted".
- **Keep** (`POST …/recovery-cancel`). Cancels a running delete, the key's or an ordinary one, and does nothing else, so taking a delete back signs nobody out.
- **Recover** (`POST …/devices/recovery`). It carries the list of devices that stay, inside what the key signs. In one transaction it removes every device not named, every invite, approved ones too, and every held-back root, adds this device, which always stays, and makes the library active again if a delete was under way. A second request for the same device, over a new challenge, answers the same. This is rule 2's "every device that does not stay goes", and one piece of code on the server does both.

A key delete **takes over** an ordinary delete that is running and **keeps its date**: the copy is never kept longer than a person was already told, and a thief gains nothing by the time left, as no device reads or writes during a delete. Sent again, it keeps its own date.

**While a delete is running** devices get `410` on everything, with the purge date and whether the key asked for it, as during an ordinary delete. The key gains nothing for a thief, so what it reaches stays open: the slot, the challenge, Recover, the key delete, and reads signed by the key itself (the device list, the key records, the changes and the pieces). The key writes nothing by those reads.

With nothing kept, this device is alone, so nobody can race it. It then changes the key, as part of Recover: who gets it, and what happens when it cannot, is [sync-recover.md](sync-recover.md). A thief that was kept stays an added device and gets the new key with the others: that is the price of the choice.

Two things must not stand in front of these routes:

- a limit for the library over all sources. There is none; the limit per source stays;
- the 410 of a library being deleted, on `slot`, `recovery-challenge` and the two requests above.

A thief can spoil what Recover then reads, with a false key record or too many of them. So Recover opens what it can, up to the last good record, and syncs that library for reading only: the screen says newer changes may be missing and offers Start over.

### Rule 2. The hold goes; the devices that stay decide

The hold exists so that a device being removed cannot keep the removal out of date by sending changes. It costs a table, two exceptions in the signature check, and both H1a and H1b. The same end is reached without storing anything:

- `POST epochs` keeps its list of devices that **stay**. **Every other device goes**, named or not, and the reply says which went.
- The request is out of date only if a device that stays sent a newer change (`changes_arrived`). What a leaving device sends does not count. The server records which device sent each change, from the signed request and not from the file's own text, which a thief could forge.
- The caller has to be among those that stay.

`held`, `HOLD_MS`, `removal_pending`, `devices_changed` and the app's "a device turned up, look again" loop are deleted. A removal is never refused for a device nobody named, and never silent about one: if a device other than the chosen one went, the result says "1 other device was signed out too. Add it again if it is yours.", and it is gone from the list.

**No "must remove somebody" rule.** An earlier draft refused a removal that named no added device. It breaks Merge and sync: a server is backed up; a phone is added; the phone is removed, so the key changes; the server is restored to the backup, which has never heard of the phone and is back on the key the phone holds; Merge and sync removes the phone again and names only it, every added device stays. The rule would refuse, and the key would never change. A thief gets past the rule by adding a device first, so it only slows them, and it would be a second behaviour that shows only on a full library. The last 20 MB for delete, cancel and Recover, and the limit per device, are what hold.

**The price.** What a leaving device sent in the seconds between the last read and the removal is not in the new history. It stays in that device's own files, and a device that had already taken it keeps both texts (§7.2, rule 3). Likewise, a device added in those same seconds has to be added again. Nothing is deleted on any device.

### Rule 3. One scale for every write, and a last slice for getting out

| Database size | What is still taken |
|---|---|
| up to 900 MB | everything |
| up to 980 MB | roots, removals, devices, invites |
| the last 20 MB | delete, cancel, Recover, the key delete |

The check sits in one place, after the signature and before the replay record, and counts the request's own size. Writes that need no signature are bounded in another way: an invite's row by its size and by the 16 open ones, bad-signature rows by pruning past minutes.

### Rule 4. Limits count per device, and there are at most 32 devices

- Every limit on a signed call counts for the device that signed it. A thief then spends only their own share.
- Calls that add a device, open or approve an invite, remove, delete or cancel get a limit of their own: 30 a minute a device. This bounds replay records.
- `POST devices` and `approve` refuse the 33rd device. Recover removes the others first, so it always fits. One removal then names at most 64 devices and a record is at most 16 KiB.
- A removal also closes every open invite.
- `GET epochs` reads one page from the database, not all of it.

### What this does to the findings

| Finding | Closed by |
|---|---|
| H1a, rows nothing weighs | 2 (no such rows), 3 |
| H1b, the removal's room used up | 2 (delete is never blocked), 3 (delete has its own room), 1 (the key signs the device out and deletes with no removal room). Remove can still be refused for room |
| H1c, too many devices to name | 2 (unnamed ones go too), 4 |
| The thief cancels the delete | section 3, and 1 in any case |
| A stranger blocks recovery | 1 |
| The thief's delete shuts the key out | 1 |
| The thief spends the shared limits | 4 |
| Too many key records | 4 slows it; the key delete does not read them |

The reviewer's five rules: the one scale is kept (3). "A delete is never held" and "hold only added devices" fall away with the hold. The cap is kept (4). "Only added names past the ceiling" is dropped (rule 2).

## 3. Who may cancel an ordinary delete

**Decided, 24 December 2026: any added device can cancel an ordinary delete.** A delete asked for with the recovery key is cancelled only by the key. Rule 1 does not depend on it: Recover cancels any delete too.

What it leaves open: a thief can undo every ordinary delete. A person without the recovery key cannot get rid of the synced copy except in Cloudflare or on their own server.

## 4. How others do it

| Service | A stolen signed-in device |
|---|---|
| **1Password** | [Its guide](https://support.1password.com/lost-device/): sign in on the web, make a new Secret Key, save the new Emergency Kit, deauthorize the device. Every other device then asks for the new Secret Key and the account password |
| **Bitwarden** | [Changing the master password](https://bitwarden.com/help/change-your-master-password/) makes all other apps log in again, some only after up to an hour. [Deleting the account](https://bitwarden.com/help/delete-your-account/) asks for the master password even when signed in, or goes through the account's email |
| **Signal** | The phone is the primary. [At most 5 linked devices](https://support.signal.org/hc/en-us/articles/360007320551-Linked-Devices), and only the primary can link one again. For a [lost phone](https://support.signal.org/hc/en-us/articles/360007062452-What-do-I-do-if-my-phone-is-lost-or-stolen), registering the number on a new one stops the old one |

What they share, and what this design takes:

- **Something the stolen device does not hold outranks every device.** For us that is the recovery key: we have no account, no email and no primary device.
- **Signing everything else out is an accepted price** in the bad case.
- **A small limit on devices is normal.**

What we do not take: asking for the recovery key on every delete, as Bitwarden asks for the password. People would keep the key on their devices, which is where it must not be.

## 5. What a person sees and does

Words follow [sync-settings.md](sync-settings.md): "synced copy", "added", "recovery key". Every screen that deletes says who can cancel and the date it is gone.

| Delete | Who can cancel | Gone |
|---|---|---|
| Delete the synced copy, on an added device | any added device, or the recovery key | 7 days later, on the date shown |
| Delete the synced copy, with the recovery key | only the recovery key | 7 days later, on the date shown |

Every added device shows the date while a delete runs: with **Cancel deletion** for an ordinary one, and for the key's with "Only the recovery key can cancel this."

**You still have another device**

1. Settings › Sync › Devices › the stolen one › **Remove**. "It can no longer sync or read anything new. It keeps what it already has."
2. Only if that fails, or this device was removed: the same place offers **Use recovery key…**, which is Recover: you choose which devices stay, and nothing is deleted.
3. **Start over…**, a step of its own, is for a recovery key the thief may have, or a server too full to change the key. It makes a new synced copy from the notes on this device and deletes the old one with the key: **gone after 7 days**, and only the old recovery key can cancel that. "Your other devices must be added again. You get a new recovery key."

If the synced copy is being deleted and the person has the key, **Use key** says so and offers **Keep the synced copy**, which signs nobody out. Choosing devices is a step of its own after it. The stopped row of a key delete has **Use recovery key…**.

If the recovery key was saved on the stolen device, go straight to step 3. The Remove sheet says so and has the button.

**You have no other device left**

1. On a new device: Settings › Sync › **Use key**. Type the server address, the Library ID and the recovery key.
2. **Keep these devices**: the devices added now, with nothing ticked, each with when it was added. Names come from the device lists; a device no list names is shown as unknown. Every device left unticked is signed out, the stolen one too. A device the new key cannot be given to cannot be ticked. If the list cannot be read, all go, and it says so.
3. **Recover** brings the library back. While a delete runs the sheet first says "This synced copy is being deleted, gone on <date>. Opening it with your key keeps it." and offers **Keep the synced copy**.

The same sheet has, on its first step and not as its main button, **Delete the synced copy**. It needs only the address, the Library ID and the key, and reads no list: it confirms with the date and says the notes on your devices stay.

**If newer changes could not be opened:** "Newer changes may be missing. Start over to make a new synced copy from these notes." This device sends nothing.

**If the server is out for the day:** "Your sync server has used up today's allowance. Try again after 01:00, or delete the server in your Cloudflare account." The app shows midnight UTC in local time.

**If the stolen device had the setup password** (the one sync was set up on): change it too ([sync-server-button.md](sync-server-button.md), New setup password). It cannot open notes, but it can start new libraries on the server.

**The recovery page,** printed or saved, holds what the Use key sheet asks for:

> **Recovery key** … **Server** … **Library ID** …
> Keep this page away from your devices. Whoever has it can open your synced notes, sign out your devices and delete the synced copy.
> **If a device is stolen:** in Delupad, open Settings › Sync and choose Remove, or Use key if you have no other device.
> Delupad keeps no copy of this key.

**Start over with the key** makes the new copy first and deletes the old one second, so a failure in between leaves both and never none.

## 6. Slices

One worker each, in this order. In each, the named tests are written first and shown failing. "Thief" sequences run on both stores (`tests/conformance.rs`, `tests/sql_store.rs`), and those marked **w** also in local workerd.

1. **Delete with the key** (`delu-crypt`, server). The label and signature with a test vector, the route, `VAULT_LIMITER` and its budget deleted.
   - `the_key_deletes_a_library_a_thief_has_filled` **w**: H1a's 53 files and refused removals, INSERT and UPDATE failing, then the key's delete: 200, no device cancels it, and Recover still gets in.
   - `the_key_deletes_while_a_thief_deletes_or_holds`
   - `a_stranger_cannot_spend_the_recovery_limit`: 120 slot reads from other sources in a minute, then the person's challenge: 200.
   - `a_delete_the_storage_refused_is_not_called_done` **w**
   - `a_signature_to_add_a_device_does_not_delete`, and the reverse; a wrong key; an expired challenge.
2. **Recover signs out the others** (server).
   - `recover_leaves_one_device_whatever_was_added`: H1c's 512 devices, 16 invites, a held-back root, nothing kept; afterwards the thief gets `revoked` on every route.
   - `recover_keeps_only_the_devices_named`
   - `recover_stops_a_thiefs_delete`
   - `recover_sent_twice_answers_the_same`
3. **No hold** (server, `delu-sync`). Built.
   - `a_thief_sending_changes_does_not_delay_its_removal`: a change from the thief between the read and the removal: 201.
   - `a_device_not_named_goes_too`: more devices than one removal can name, gone with one removal.
   - `a_change_from_a_device_that_stays_still_makes_it_stale`
   - `a_removal_that_leaves_the_caller_out_is_refused`
   - `a_refused_removal_writes_no_row`: H1a, 3,178 times, same size.
   - `removals_of_nobody_do_not_stop_the_delete`, and in the SQL store `removals_of_nobody_until_refused_leave_the_delete`: H1b, then the person's delete: 200.
   - `what_a_leaving_device_sent_last_is_never_deleted_elsewhere` (engine harness).
4. **One scale, limits per device, 32 devices** (server). Built.
   - `a_thief_cannot_use_the_last_slice` **w**: H1b in full with devices the thief adds, then the person's delete: 200.
   - `a_thief_spends_only_its_own_limit`: 120 small files in a minute, then the person's root: 201.
   - `the_33rd_device_is_refused_and_recover_is_not`
   - `a_page_of_records_reads_a_page`; `old_bad_signature_rows_go`.
   - Property test `only_getting_out_writes_past_the_ceiling`: any sequence of device calls leaves the database at or under 980 MB plus the last slice's own rows.
   - The last-slice tests run on the SQL store, the one that ships, and in workerd: the memory store counts only file bytes, so it has no 980 MB to fill.
5. **Who may cancel** (server). No change to the rule: one test, `any_added_device_cancels`, built. Slice 1 adds `a_delete_made_with_the_recovery_key_is_cancelled_by_no_device` with its route.
6. **The client** (`delu-sync`). Calls for the key's delete and Recover (with the devices to keep), the new history after Recover, Recover opening what it can.
   - `recover_opens_the_library_up_to_the_last_good_record`: a false record, and more than 32 MiB of them.
   - `recover_then_starts_a_new_key`; `start_over_with_the_key_makes_the_new_copy_first`.
7. **The app and the guide.** The two ways in section 5 and the Keep these devices list, the recovery page with address and Library ID, [sync-server.md](../sync-server.md). Drawn first. Tests: the page holds all three; a failed Remove offers the key; the daily limit names a local time.

Slices 1 and 2 alone make the promise true on the server. Sync stays off in released builds until 7 is in, so no old library or older server has to be handled. sync-protocol.md §7.2 and §7.5 change with each slice.

## 7. Not worth building

- **Stopping a flood on the free plan.** Every request counts, refused ones too. The Cloudflare account is the way out.
- **A self-hosted server's full disk.** Its owner can free it or delete the folder.
- **Clearing a thief's files** out of a library that is kept. The server cannot tell them from the person's. Start over does it.
- **Winning the race without the key:** a primary device, votes, a delay on removals. Each brings its own way to lock the person out.
- **More than 65,535 removals,** or a daily count of removals. The key's delete covers both.
- **Wiping notes on the stolen device.** It would only have to stay offline. The maker's own Find and Erase does this.

## For the owner

1. **Who may cancel an ordinary delete?** Decided 24 December 2026: any added device, as today. No device can cancel the key's delete.
2. **May deleting with the recovery key be final at once, with no 7 days?** Decided 24 December 2026: no, it keeps the 7 days, and only the key cancels it.
3. **Does using the recovery key sign out every other device, always?** Decided 24 December 2026: no, the person chooses which devices stay, and none is ticked to begin with. The price: a kept thief stays.
