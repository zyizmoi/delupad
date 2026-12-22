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

1. In **Delu Sync server**, type the address the server printed.
2. Under **Advanced**, add the **Creation secret**. Show it with `cat delu-sync-data/creation-secret`. You need it only to start a new library.
3. Press **Turn on Delu Sync**.

## Settings for the server

All are optional environment variables.

| Variable | What it does |
|---|---|
| `DELU_SYNC_ORIGIN` | The address people type in the app. Needed behind a proxy |
| `DELU_SYNC_TRUSTED_PROXY` | Your proxy's IP address, so limits count each visitor and not the proxy |
| `DELU_SYNC_CREATION_SECRET` | Use this creation secret instead of the file. Set it empty to stop new libraries |
| `DELU_SYNC_CHALLENGE_SECRET` | Use this key (64 hex characters) instead of the file |
| `DELU_SYNC_CORS_ORIGINS` | Extra web page addresses allowed to call the server, separated by commas |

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

If no device synced after the backup was made, everything carries on. Remove again any device you removed since then.

**If a device did sync after the backup, start the libraries again.** The app cannot yet carry on from an older server:

- A device that synced later can look fine while it misses other devices' changes.
- It then says "The server history no longer contains what this device last synced, so nothing was applied."
- Other devices can then say "Sync state on this device is damaged." Turning Delu Sync off and on does not fix either one.

Your notes are on your devices, so nothing needs to come from the server:

1. Stop the server.
2. Set the restored libraries aside: `mv delu-sync-data/vaults delu-sync-vaults-restored`
3. Start the server again.
4. On each device, press **Sync now**. It says the vault is gone from the server. Your files stay as they are.
5. On the device with the most complete notes, press **Turn on Delu Sync**.
6. On each other device, choose **Add this device…**. Do not press **Turn on Delu Sync** there: that starts a second library.

If you have lost every device, do not set the libraries aside. Restore the backup and choose **Recover…** with your recovery key.

## Update it

Back up first. Then get the new source, build, and start the new server:

```sh
git pull
cargo build --release -p delu-sync-server --features axum
```

A server never opens a folder made by a newer version, so keep the backup until you are happy.

## If something is wrong

The server does not start if the folder cannot be written, another server is using it, a secret file is missing, or a newer version made it. The message says which.

If the disk fills up, the server refuses new changes and keeps nothing half written. The app says "The server refused (storage_full)." Free some space and sync again.

Restarting the server also resets its one-minute limit on callers who are not signed in.
