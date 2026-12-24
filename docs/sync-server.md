# Run your own Delu Sync server

Delu Sync copies your library between your devices through a server you run. Notes are encrypted on your device first: the server holds scrambled files, sizes and times, never names or words. There is no account.

**Delu Sync is switched off in the beta builds and the web build**, where Settings shows it as coming soon. You can run the server today, but those builds cannot connect to it.

## Start it

You need macOS or Linux and [Rust](https://rustup.rs). In the Delupad source folder:

```sh
cargo build --release -p delu-sync-server --features axum
./target/release/delu-sync-server --data delu-sync-data --addr 127.0.0.1:8846
```

It prints:

```text
delu-sync-server: the creation secret is in delu-sync-data/creation-secret
delu-sync-server: listening on 127.0.0.1:8846; in the app, type http://127.0.0.1:8846
```

It now answers this computer only. Without `--addr` it uses port 8787. Stop it with Ctrl-C; stopping it at any moment is safe.

To check that it answers, ask for a library that does not exist:

```sh
curl http://127.0.0.1:8846/v1/vaults/00000000000000000000000000/slot
```

The reply says `vault_not_found`.

## Where your data is

Everything is in the folder you named with `--data`:

| Item | What it is |
|---|---|
| `vaults/` | One folder per synced library: a database and the encrypted files |
| `creation-secret` | The password for starting a new library on this server |
| `challenge-secret` | The server's own key |
| `format`, `LOCK` | The folder's version, and a mark that a server is using it |

Removing a device starts the library's history afresh: the app first sends the server one encrypted list of the library's files. The server keeps at most one for each device until a removal is made, and deletes those it did not use.

The server makes the folder private to your user account. Keep it on a local disk, not a network share. One folder serves one server at a time.

## Reach it from your other devices

The app accepts only `https`, except for a server on the same device (`http://127.0.0.1` or `http://localhost`). The server speaks plain `http`, so put a TLS proxy in front of it and leave the server listening on `127.0.0.1`.

With [Caddy](https://caddyserver.com) on a machine that has a public name, this is the whole `Caddyfile`. Replace `sync.example.com` with your name. (This setup needs a real public name, so it has not been run for this page as written.)

```text
sync.example.com {
    reverse_proxy 127.0.0.1:8846
}
```

Start the two:

```sh
caddy run --config Caddyfile
```

```sh
DELU_SYNC_ORIGIN=https://sync.example.com DELU_SYNC_TRUSTED_PROXY=127.0.0.1 \
  ./target/release/delu-sync-server --data delu-sync-data --addr 127.0.0.1:8846
```

`DELU_SYNC_ORIGIN` must be exactly the address you type in the app, or every request is refused.

## Connect the app

In a build where Delu Sync is on, open Settings, then Sync:

1. Press **Set up…**, type the address the server printed, then press **Next**.
2. If the server asks for its **setup password**, show it with `cat delu-sync-data/creation-secret`. You need it only to start a new library.
3. Read what the server gets, keep the recovery key, tick the box and press **Turn on sync**.

## Remove a device

In Settings, under Sync, press **Remove…** next to the device. From then on it cannot sync: your other devices move to a new key that it never gets, and what they save with that key it cannot read. It keeps what it already has. A device that cannot be given the new key, such as one your other devices have not heard of yet, is named before you press and removed with it. Add it again afterwards. Then look down the list: a device you no longer trust could have added another before you removed it.

Anything the removed device had written but not yet synced stays on that device, in its own files. Nothing on it is deleted.

If your recovery key is saved on the device you remove, removing is not enough: the recovery key can add it again. Press **Start over…** and make a new synced copy instead (below).

## The recovery key

Keep the printed or saved page away from your devices: whoever has it can open your synced notes, sign out your devices and delete the synced copy. It names the server, the Library ID and the key, which is what **Use key** asks for. It works with no device left, and against a device that will not be removed:

- While the synced copy is being deleted, **Keep the synced copy** cancels the delete. It signs nobody out.
- **Recover** asks which devices stay, with nothing ticked. Every other one is signed out, and a delete that is running is cancelled. The synced copy then gets a new key that only this device and the ticked ones are given. Until it has it, on a full server for example, this device only reads, and Sync says why, with **Try again** and **Start over…**.
- **Delete the synced copy** removes it 7 days later. Only the recovery key can cancel that: no device can.
- When **Remove** fails, or this device was removed, **Use recovery key…** leads to **Recover** and deletes nothing.
- When the key was saved on a device you want out, **Start over…** makes a new synced copy from the notes on this device and then deletes the old one, which is gone 7 days later. Add your other devices again and keep the new recovery key.

Deleting from an added device, without the key, also takes 7 days, and any added device can cancel it.

**Turn off** is different. It stops syncing on one device, and that device stays on your list.

### What removing cannot do

These all need your server to be dishonest, or to have gone back to a backup. A server you run yourself and trust does none of the first three.

- **Keep the news from a device.** A device that has not yet heard of the removal still saves with the old key, which the removed device has. A dishonest server can keep it that way, showing one device something different from another. Once a device has heard, it never goes back to the old key without you pressing **Merge and sync**.
- **Pass on the removed device's changes, to a device that has not heard.** A device that has heard of the removal takes nothing the removed device wrote afterwards. A dishonest server working with that device can still hand such notes to a device that has not heard yet. Once that device hears, words added that way can reach your other devices, but text taken out and notes deleted that way do not: nothing is deleted. What you wrote yourself and the removed device changed there is put back in a second note beside it, as long as the server or the device still holds that text; otherwise it is in the note's History.
- **Fool a recovery.** If you have lost every device and come back with only your recovery key, the same pair can show you your library as it was before the removal, followed by changes that device made. The recovery key alone cannot tell the difference.
- **Undo the removal by going back.** A server restored from a backup made before the removal lets the removed device in again, and devices that never heard of the removal go on using the old key. On a device that did hear of it, press **Merge and sync**: it removes the device again. So sync that device soon after a restore. If no device you still have heard of the removal, remove it again yourself.

A device you add is given the recovery key's public half by the device that adds it, and checks it against your server's copy before it removes anything. If both lie, a removal made from that device can hand the new key to them. Removing from the device where you set up sync does not depend on either.

If you do not trust your server, check what came back before you carry on, and set up sync again with a new library on a server you do trust.

## Settings for the server

All are optional environment variables.

| Variable | What it does |
|---|---|
| `DELU_SYNC_ORIGIN` | The address people type in the app. Needed behind a proxy |
| `DELU_SYNC_TRUSTED_PROXY` | Your proxy's IP address, so limits count each visitor and not the proxy |
| `DELU_SYNC_CREATION_SECRET` | Use this creation secret instead of the file. Set it empty to stop new libraries |
| `DELU_SYNC_CHALLENGE_SECRET` | Use this key (64 hex characters) instead of the file |
| `DELU_SYNC_CORS_ORIGINS` | Extra web page addresses allowed to call the server, separated by commas |

## Libraries synced by an earlier source build

Delu Sync is switched off in every build given out, and the format of what it stores has changed without a way to carry the old one over. If you synced a library with a build you made from source, start again: turn sync off on each device, delete the server's data folder, start the server, and turn sync on again from one device, then add the others. Your notes are the files on your devices and are not touched.

## Read-only share links

The server can also keep notes that are shared by a link: one note, locked on the writer's device, read in a browser. The desktop and Android apps make these links: in **Settings › Sharing** type the server's address and the publish password, then open a note and choose **Share link…** in its menu. The web app cannot make them yet.

Build it with share links turned on. You also need `wasm-bindgen-cli`; the script says which version:

```sh
crates/delu-sync-server/scripts/build.sh
```

Start it as above. It prints where the **publish password** is (`delu-sync-data/shares/publish-password`). Whoever has it can add a sharing key, list the links and stop any of them, but cannot read or change one: only the sharing key that made a link can update it. To change it, delete the file and start the server again.

A link is `https://your-server/s/<id>#<key>`. The part after `#` opens the note. Browsers do not send it to the server, so the server keeps only locked bytes. Anyone with the whole link can read the note, and the link stays in a reader's browser history and in whatever carried it.

By default a link holds the note's title, text and pictures. In the Share link panel three boxes add to that. Each is off on every new link, what it covers is listed under it before you tick it, and unticking takes it back (the panel says so while your server cannot be reached). A link this device can no longer change, because its key is gone or the server refuses the device, shows no boxes, only what readers already see.

- **Comments**: your own comments with their replies, and the Delu comments you kept or answered, in a list under the note. Never a highlight, a dismissed comment, one whose words are gone from the note, or one that quotes or links another note.
- **Properties**: your own, in a small table under the title. Never a `delu-` key, nor a value that links a note the page does not hold or names a file.
- **Linked notes**: the notes this one links to, one step only, below it on the same page: title, text and pictures, live like the note. Never a note in a folder Delu skips, in the Trash, outside the library or with two clashing versions. A note linked later is not sent until you press **Share it**.

Attached files are never sent. The server learns nothing new from any of this: only how big the locked page is.

The server can still see roughly how big a note and its pictures are, when they change, and when and from where they are read. It also sends the page that opens them: a server changed on purpose could send one that keeps the key, show an older version, or go on serving a link you stopped.

A copy of the data folder holds the publish password as plain text. If a copy leaks, delete `shares/publish-password` and the folder `shares/keys`, then start the server again.

To see or take down links, also while the server runs:

```sh
./target/release/delu-sync-server list --data delu-sync-data
./target/release/delu-sync-server remove --data delu-sync-data LINK
```

`LINK` is the link's id or the whole link. Leave off the `#` and what follows: your shell keeps what you type. A removed id is never used again.

| Variable | What it limits | Unless set |
|---|---|---|
| `DELU_SHARE_LINK_MB` | Size of one link | 20 |
| `DELU_SHARE_LINKS` | Links at once | 500 |
| `DELU_SHARE_SERVER_MB` | Size of all links | 1024 |
| `DELU_SHARE_SENDS_PER_HOUR` | New versions an hour, for each sharing key | 240 |
| `DELU_SHARE_READS_PER_MINUTE` | Times a minute one visitor may open a link | 60 |
| `DELU_SHARE_DOWNLOAD_MB_PER_DAY` | Downloads of one link a day | 1024 |

Behind a reverse proxy, set `DELU_SYNC_TRUSTED_PROXY`, or all readers share one count.

After you restore a backup, copy the folder `shares/stopped` from the newer data folder into the restored one. Without it, a link you stopped after the backup comes back.

## Back it up

Stop the server first. A copy of the folder taken while it runs is not a backup.

```sh
(umask 077 && tar -czf delu-sync-backup.tar.gz delu-sync-data)
```

The backup holds both secret files. Keep it private.

## Restore a backup

Stop the server, then:

```sh
mv delu-sync-data delu-sync-data-old
tar -xzf delu-sync-backup.tar.gz
./target/release/delu-sync-server --data delu-sync-data --addr 127.0.0.1:8846
```

Your notes are on your devices, so there is nothing else to do on the server.

A device that did not sync after the backup was made carries on as before.

A device that did stops before it sends anything. In Settings it says "Syncing stopped: the server is older than what this device last saw. Nothing here has changed." Press **Merge and sync** there:

- Nothing is deleted, on the device or on the server.
- Notes changed in two places keep both versions.
- Notes deleted after the backup may come back.
- Notes written after the backup are sent to the server again.

Each such device asks once, in any order.

Check two things as well:

- **A device you removed after the backup was made is back.** A device that knows of the removal names it, and **Merge and sync** removes it again with a new key before anything is sent. A device that knows of no removal points you at the device list.
- **A device you added after the backup was made is unknown to the server.** It says so. Press **Add this device again**.
- **A device added after the restore has changed the key**, for instance by removing another. An older device cannot tell it from a removed device under a new name, so **Merge and sync** takes nothing and says "Syncing stopped: the sync key was changed by a device this one doesn't know." If you added that device, press **Add this device again** and get the code from it. What you wrote on the older device is kept and sent. If you added no device, do not add this one again: someone else may be using your server.

If you did not restore the server, find out why it went back before you press anything.

If you have lost every device, restore the backup and choose **Use key** with your recovery key.

## Update it

Back up first. Then get the new source, build, and start the new server:

```sh
git pull
cargo build --release -p delu-sync-server --features axum
```

A server never opens a folder made by a newer version, so keep the backup until you are happy. The first start of this version marks an older folder as version 2.

Update the server and the app together: an app that changes keys needs a server that keeps them.

## If something is wrong

The server does not start if the folder cannot be written, another server is using it, a secret file is missing, or a newer version made it. The message says which.

If the disk fills up, the server refuses new changes and keeps nothing half written. The app says "Your sync server is full. Your changes are saved on this device and will sync when there is room." Free some space. The app tries again on its own, or press **Sync now**.

The server sets no room aside: when its disk is full, sync stops saving, deletes and device removals included, until you free space.

If a device says syncing stopped because the server sent a change that can't be traced to one of your devices, or a key that Delupad could not check, and **Sync now** does not clear it, the copy on the server holds something none of your devices made. Removing a device still works while syncing is stopped, but does not clear the stop. You can restore the server from a backup, or press **Start over…** beside **Sync now**.

## Start over

**Start over…** deletes the synced copy on the server and makes a new one from the notes on the device you press it on. It does not need the server's owner, unless the server asks for its setup password to make the new copy and this device has none saved: type it in the same sheet.

- Nothing is deleted until you have kept the new recovery key and pressed **Finish**. The old recovery key stops working.
- Your notes stay on every device. Read-only share links are kept apart and go on working.
- On each other device, press **Add this device again** and type a code from the first one. No device comes back by itself, so one you do not trust stays out.
- What a device had not yet synced is merged in when it joins: a note that differs keeps both versions inside it, and comments from both are kept. A note deleted on one device may come back.
- If the server or the app stops half way, press **Finish starting over**. It carries on from where it got to.
- Press it on one device only. A second one is told that another already started over, and is asked for a code.

A note that only one device had ever sent, from a device you no longer have, is only in the synced copy if no other device received it. Restore a backup if you need it.

A device you add reads every change there is, at most 6,000 a minute, so a long history takes a few minutes and the app says it is waiting.

Restarting the server also resets its one-minute limit on callers who are not signed in.
