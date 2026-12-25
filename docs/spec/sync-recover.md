# Who stays after the recovery key was used

Status: built, 25 December 2026. It replaces how the key changes after Recover. The rule is also in [sync-protocol.md](sync-protocol.md) §7.2; what a thief can do is in [sync-hostile-device.md](sync-hostile-device.md).

**Thief**: whoever holds a device that was added, without the recovery key. **Ticked**: chosen under Keep these devices. **The change**: the new library key that follows a Recover.

## The rule

> The new key goes to this device and the ticked devices, and to nobody else. The list is closed when the person presses Recover. The change is part of Recover: until it is made, this device only reads, and nothing says "done".

- **Who decides:** the person, once. A device can be ticked only if a list the recovery key opened holds its entry with its own signature over its wrap key. That entry is what the key is later wrapped to, so nothing read afterwards adds or drops anyone.
- **Where it is saved:** in the same `SecretStore` entry as this device's keys: `recover: {from, stays, out}`. `from` is the key number at Recover, `stays` the ticked entries, `out` the devices to name as removed. Keys and choice are one write, so neither exists without the other.
- **When it ends:** in the write that saves the next key. That key is one this device made, or one from a record signed by a ticked device.
- **What the server is believed about:** a refusal, which can only stop us. Never who stays, who was added since, who is new, or that the change was made.

A second request is needed because signing out must work on a full server and with a broken key record, and the change cannot. So Recover signs out first, and the change follows at once.

## The steps

1. **Read** the slot, the records, the lists and the device rows with the recovery key. Fix `stays` and `out`. `out` is every other device named by a row or a list, rows first, at most 64. It only says who left; it never decides who gets the key.
2. **Recover** (`POST …/devices/recovery`). The server signs out everyone not ticked, and **keeps the door shut**: until this device changes the key, it refuses to open or approve an invite, to add a device, and to take another device's removal (`409 recover_waiting`). A later Recover takes over the wait.
3. **Save** the new identity, then the keys with `recover`, then drop the spare identity. In that order, a kill anywhere leaves either the old state or one that Use recovery key finishes at the first try.
4. **Change the key**, before the first-sync question, with no local file read or written:
   1. send a device list under the current key, naming `stays` and this device, so that ticked devices believe the record;
   2. send the root, built from the server's history alone, entry by entry, as Merge and sync does. A change from a newer version stops it only if a ticked device signed it;
   3. post the record, wrapped to every entry in `stays` and this device, whether or not the server lists them now. The key changes even when everybody was ticked;
   4. on `changes_arrived`, build again, at most three times.
5. **Then** ask about the first sync, as today.

While `recover` is there, every first-sync check and every round starts with step 4. If it fails, the round only reads, as when newer changes are missing. In that time this device takes a next key only from a ticked device, and only one that goes to ticked devices and this one alone. Any other is read as a second Recover: a ticked device that was told nothing can be led to give the key to a thief.

The result of the change says who was signed out, a ticked device removed while the person was choosing included, whether a round, the first-sync check or a removal made it.

## The questions

| Case | Answer |
|---|---|
| A thief's forged newest list | It changes nothing: `stays` was fixed from every list read, each entry signed by its own device |
| A ticked device adds one before the change | Our server refuses until the change is made. A server that lets it in gains nothing: that device gets no key, is signed out, and the result says so |
| A second Recover while the first waits | The later one wins. The first is refused, never signs the second out, and says to use the recovery key there |
| The server hides a device and shows it later | It is not in `stays`, so it gets no key |
| The server, or a full library, never lets the key change | This device reads and sends no notes. The Sync page says why, with **Try again** and **Make a new copy…** |
| A key record that does not open | The key cannot change. As today, this device reads up to the last good record and offers Make a new copy; no `recover` is saved, and the server is told not to shut the door (`owes_change: false`) |
| The person never presses yes | The key has changed already. The yes is only about merging notes on this device |
| The app is killed | The table below |

| Killed after | Next start |
|---|---|
| Reading | Nothing changed |
| The server accepted, nothing saved | A device that was added says "This device was removed" and offers Use recovery key first. A new device offers setup. Using the key again finishes it, as the same device |
| The new identity is saved, the keys not | "Key lost". Using the key again finishes it at the first try |
| The keys are saved | The change runs before anything else |
| The list or the root is sent | The same. A new root takes the old one's place |
| The record is accepted, not saved | The server holds a record this device signed. It opens it, and that write ends `recover` |
| The change is saved | The first-sync question is asked again |

## What it does not do

- **A ticked device a dishonest server never tells** stays on the old key with the thief (§7.2, Limits 1 and 3), as after any removal.
- **A thief the person ticks** stays.
- **If the recovering device is lost before the change,** the others keep syncing but cannot add or remove a device until the recovery key is used again. A server restored from a backup made in those seconds can do the same.

## The two choices

| | Open list: ticked devices, and those a ticked one signed in afterwards | Closed list (chosen) |
|---|---|---|
| A device added in between | Keeps syncing | Cannot be added yet |
| Is it provable? | No. See below | Yes: nothing after Recover is judged |
| New formats | A signed "added by" in every list entry, and proof that the adder knew of the Recover | None. One saved field, one server column |

The open list fails in the code as it is, and a signature with the key number does not mend it:

- A ticked device's list is not proof that it added what it names. Lists are merged, so it repeats whatever a thief's list named.
- "Afterwards" cannot be told from the key number. A ticked laptop may have added the stolen phone last year, under the same number. A server that hid the phone at Recover shows it now, with a true signature.

The same doubt holds for a next key: anyone with the old key can name a new device in a list and sign a record with it. That is why a waiting device takes a next key only from a ticked one, and why the first of two Recovers has to use the key again instead of following the second.

## A device that was removed

The key button there made a new copy and deleted the one the others use. That is the wrong first offer. The row is the page's one "Not syncing" row ([sync-settings.md](sync-settings.md)), with one button more:

> **Not syncing**
> Another device removed this one. Your notes here are unchanged.
> **Join…** · **Use key…** · **Make a new copy…** · **Turn off**

- **Use key…** opens Recover, with the server and the Library ID filled in and the key empty. It leads to Keep these devices. Nothing is deleted.
- **Make a new copy…** is its own step and asks for the recovery key: "Makes a new synced copy from the notes on this device. The copy your other devices use is gone on {date}, and they must be added again."

A Remove that fails offers Recover first too. Only "the recovery key was saved on that device" leads to a new copy, because there the thief can recover as well.

While a new copy is not finished the row says so, with **Finish…**. Where the key was used, **Delete the old copy…** stands beside it: finishing needs nothing of the old copy. Once it is finished, an old copy that is still there has its own row beside the switch.

New words:

- While it waits: "Your other devices are signed out, but the synced copy still has its old key. Until that changes, this device only reads." On a full server, first: "Your sync server is full."
- On another device that wants to add or remove one: "Finish using your recovery key on the other device first, or use it here."
- On the first of two Recovers: "Your recovery key was used on another device. Use it here to sync again."

**Make a new copy…** is offered on a waiting device only after its first sync has read the notes. Before that the new copy could lack them.

## The lower findings

| Finding | |
|---|---|
| A failed change is only logged | Gone: it is shown, and nothing is sent |
| A full library never changes the key | Gone: same state, a new copy is the way out |
| A thief's change from a newer version stops the round | Gone: only a ticked device's counts |
| A quit between forgetting and saving keys costs failed tries | Gone: step 3's order |
| Found here: a thief's list naming 65 or more devices makes the server refuse the change for ever, as a removal names at most 64 | Gone: `out` is cut at 64 |
| "Delete the old copy…" stays for good once that copy is gone | A `vault_not_found` answer counts as deleted and clears `delu_old_copy`, as does `clear_dead_vault_binding`. The row stands beside Sync now, not in its place |
| Cancel after Finish can delete the new copy too | Once the server made the new copy, Cancel only closes the sheet |
| The old-copy sheet does not ask for the old key, and can bind to the old copy | It says "Type the old recovery key" and has only Delete |
| A quit before the new copy is marked made leaves an unused one | Run `finish_pending` on the saved ID before beginning again. A copy without its first snapshot counts as not made: this device's records pin it |
| Start over dates the delete by this device's clock | Use `recovery_delete_date`, as the delete sheet does |

## What goes away

- `finish_recovery`, with its guess at who is gone, and its call after a round in `run_round` that only logs.
- The `kept` entry, `kept_after_recovery` and `set_kept_after_recovery`.
- Forgetting the old keys first in `settle_recovery`.
- The server's refusal of an empty `remove`.
- The key-first Start over behind "Use recovery key…" on a removed device.

`split_recipients` stays, for ordinary removals only.

## Slices

Each test is written first and shown failing. One builder, in this order; 1 and 2 land together, as the client relies on the shut door.

1. **The server keeps the door shut.** One nullable column, `recovering`: the device that recovered. Set by Recover, cleared by that device's key change. An empty `remove` is taken. Both stores, and workerd.
   - `no_device_is_added_or_removed_while_a_recover_waits`: invite, approve, add, another device's removal
   - `a_later_recover_takes_over_the_wait`
   - `a_delete_is_not_held_by_a_waiting_recover`
   - `a_key_change_that_removes_nobody_is_taken`
2. **The change is part of Recover** (`delu-sync`). `look` returns the entries and `recover` takes them; `recover` in the keys entry; `change_key_after_recover`, first in `sync_round` and `join_preview`; reading only while it waits.
   - Reviewers', as written: `a_thiefs_list_cannot_sign_out_a_kept_device`, `a_device_the_server_hid_gets_no_new_key`, `a_lost_reply_is_asked_again`, `a_recover_that_never_reached_the_server_signs_nobody_out_later`, with the change in place of `finish_recovery`.
   - Reviewers', with a new ending: `a_device_a_kept_one_added_before_the_new_key_keeps_syncing` becomes `a_device_a_kept_one_adds_waits_for_the_new_key` (refused, then added after the change). `an_unfinished_recover_does_not_sign_out_a_later_one` keeps its last line, and the first device is told to use the key. `a_device_approved_here_after_a_recovery_keeps_syncing` approves after the change.
   - `a_waiting_recover_takes_no_key_from_a_device_not_ticked`: a thief's record for the next number, on a server that helps
   - `a_device_let_in_during_the_wait_gets_no_key`: a server that ignores the shut door
   - `a_waiting_recover_sends_no_notes`: storage full, and refused every time; reading still works
   - `a_thiefs_newer_version_does_not_stop_the_new_key`
   - `a_list_of_a_hundred_devices_does_not_stop_the_new_key`
   - `the_key_changes_before_the_first_sync_is_confirmed`: no local file read or written
   - `the_key_changes_when_everyone_stays`
   - `recover_killed_at_every_write`: stop after each secret write and each request, start again; the end is the same
3. **The app.** Recover shows "done" only after the change; the waiting row; the removed row and its two ways; the refused add and remove. Draw it in `design/mockup-sync-settings.html` first.
   - `a_removed_device_is_offered_its_way_back_first`, `start_over_is_a_step_of_its_own`, `a_waiting_recover_says_so_and_offers_try_again`
4. **Start over's loose ends**: the five fixes above.
   - `an_old_copy_already_gone_clears_its_row`, `cancel_never_deletes_a_copy_that_was_made`, `the_old_copy_sheet_only_deletes`, `a_new_copy_made_before_a_quit_is_used`, `start_over_says_the_servers_date`
