# macOS App Sandbox (0.x decision)

Owner decision, 4 Dec 2026: the macOS build is sandboxed from now on, so it is App Store-ready. The entitlements are in `platforms/macos/delu-pad.entitlements` (the app) . The bundled `delu` tool has no entitlements on purpose (see "Command-line tool"). `scripts/release.sh` signs the app with them, for the ad-hoc CI package and for Developer ID alike, and fails if the seal lacks the sandbox key or the tool has it. `cicd/release-native.yaml` (step `sandbox-entitlements-macos`) checks both again.

| Entitlement | Why |
|---|---|
| `app-sandbox` | the sandbox |
| `files.user-selected.read-write` | folders and files the user picks in a panel, drops on the window or opens from Finder |
| `files.bookmarks.app-scope` | the library folders' bookmarks |
| `network.client` | AI providers, git sync, the embedding download, web images |
| `network.server` | not in the first list; the ChatGPT sign-in listens on 127.0.0.1 for its callback (`delu-native/src/loopback.rs`). Drop it if sign-in is dropped |
No microphone entitlement ships: voice capture is planned and off in every build (the
`voice` cargo feature, `cargo xtask guard no-voice`), so the entitlements carry no
`device.audio-input` and the Info.plist no microphone usage description. System-keyboard
dictation still works: macOS delivers it as committed text through the text system, which
needs neither.

## Library folders

A sandboxed process may read a folder the user picked only until it quits. So each top-level folder keeps a security-scoped bookmark in `folders.json` (`bookmark`, base64):

- **Adding** (the Add Folder panel, a drop, Open With): `TopFolders::add` makes the bookmark while the folder is reachable.
- **Launch**: `TopFolders::open_with_access` resolves each bookmark (`startAccessingSecurityScopedResource`) before opening the library. A moved folder takes its new path; a stale bookmark is made again from the resolved folder; both are saved.
- **Bookmark no longer works** (folder replaced, access revoked, damaged text): the folder is listed as `needs_access`, not opened, and a toast says so. Choosing the same folder again with Add Folder makes a new bookmark and opens it (`TopFolders::regrant`).

The logic and its tests are in `crates/delu-doc/src/folder_access.rs` with the OS behind the `FolderAccess` trait; `apps/delu-pad/src/macos_access.rs` is the only unsafe code (Foundation `NSURL` bookmark calls). Zed (`vendor/zed`) is not sandboxed, so it has nothing to follow here. Nothing runs at rest; access is started once per folder per launch and held until quit.

## Paths in the container

A sandboxed app's `$HOME` is `~/Library/Containers/app.delu.pad/Data`. `dirs` follows `$HOME`, so these move there with no code change: `folders.json` and the app's settings (`Library/Application Support/delu-pad`), the logs (`Library/Logs/delu-pad`, `logging.rs`) and the default library `Documents/Delupad/notes`. The `.delu/` folder inside a library is in the library itself and moves with it. `DELU_HOME`, `DELU_FOLDERS` and `DELU_LOG_DIR` still work for a build run unsandboxed (tests, perf probes, `cargo run`): the sandbox applies only to a package signed with the entitlements. `platforms/macos/self-test-macos.sh` therefore re-signs its copy without them.

The keychain (`keyring-core`, the file keychain) is per app and works in the sandbox; keys saved by an unsandboxed build are not shared with it.

## What changes for people who already use Delupad

The sandboxed app cannot see the old `~/Library/Application Support/delu-pad` or the folders listed in it. Two parts:

1. **The app's own data comes across.** `platforms/macos/container-migration.plist` (copied by `release.sh` to `Contents/Resources/container-migration.plist`; Apple's name and format, an array of paths with `${ApplicationSupport}` variables) lists `${ApplicationSupport}/delu-pad`. On the first sandboxed launch the system **moves** that folder (`folders.json`, settings, downloaded models) into the container. Facts about Apple's mechanism: it moves, there is no copy option; it runs only when the container is first created, so a Mac that already ran a sandboxed build is not migrated; and it can fail when the home folders live in iCloud Drive. The user's notes are deliberately not on the list: `~/Documents/Delupad/notes` and every folder they added stay where they are, untouched.
2. **Each listed folder is chosen once.** The migrated `folders.json` has paths and no bookmarks, and the sandbox cannot read them. `folder_access::restore` sees a sandboxed process, an entry with no bookmark and a path outside the container, and returns `FirstGrant`: the folder is listed in the sidebar with the line "Delupad now runs in a macOS sandbox: choose this folder once to let it in", not opened, and one toast names them all and says nothing was moved or changed. Add Folder on the same folder makes its bookmark and opens it (`TopFolders::regrant`, as for a lost bookmark). `TopFolder.first_grant` tells the copy apart. The sandbox is detected from `APP_SANDBOX_CONTAINER_ID`, which the system sets in every sandboxed process (`macos_access.rs`); other builds and tests never ask. The tests use temporary folders and fake access only (`folder_access.rs`, `top_folders.rs`).

## Features and the sandbox

- **Git sync** (`delu-git`, libgit2 in process): https remotes with a token work (`network.client`). ssh remotes cannot read `~/.ssh` or reach the ssh agent socket. Two ways, one built:
  - **Recommended and built: choose your SSH key.** Settings > Sync shows an "SSH key" row for a remote that is not https; Choose... opens the system's open panel (`user-selected.read-write` gives the app that one file), the app reads it once (at most 64 KiB), checks it with `delu_git::check_ssh_key` (a private key, no passphrase; errors never repeat the text) and keeps the text in the keychain under `git-ssh-key:<host>` (`SecretStore`, the port `delu-git` already reads). Sync then offers it first, then the agent. A security-scoped bookmark to the key was the alternative: it would keep a file the user may rotate or delete reachable all the time and still needs the text in memory for libgit2, so it is more code for no gain. Keys with a passphrase are refused with a message, since the app cannot ask for one.
  - **https with a token** needs nothing from the sandbox and stays the simplest path; the row's text says so.
  - Host keys: libgit2 is not given a known_hosts check by the app today (see `delu-git` `Error::HostKey`), so the sandbox changes nothing there. A library folder with a `.git` inside the picked folder works; a repository whose `.git` is elsewhere (a worktree pointing out, `gitdir:` files) does not. The user's global git config is not read.
- **External editors and "Show in Finder"**: a note is opened with the system (`open`, `cx.open_url`), which works for files in a picked folder. The other program gets its own access through Launch Services. Programs that watch the folder after (live preview) are fine; programs that need other files beside the note, outside the picked folder, are not Delupad's to grant. `open -a <browser>` for links works.
- **Notifications** (`notify_system` in `app.rs`): `UNUserNotificationCenter`, through GPUI's `App::show_system_notification` (`vendor/zed/crates/gpui/src/platform.rs`, the macOS side in `vendor/zed/crates/gpui_macos/src/system_notifications.rs`: a worker thread owns the center, nothing is touched until the first notification, so the permission prompt appears then and not at launch, and a run outside an app bundle posts nothing). This is Zed's own pattern and needs no unsafe code in the app. The `osascript` call (blocked Apple events) is gone. A reminder's tag is `reminder:<note id>:<time>`, so a repeat replaces its banner. Nothing runs at rest.
- **Command-line tool** (`cli_install.rs`, `release.sh`): the sandbox would kill a copy of `delu` signed with `inherit` that is run from Terminal, and a sandboxed tool could not read the folders as the user. Options weighed: (A) ship it unsandboxed (hardened runtime, notarized, no entitlements) at `Delupad.app/Contents/MacOS/delu` and offer an install action; (B) a separate download beside the app; (C) leave it sandboxed and document that it cannot be used from Terminal. **Recommended and built: A**, as Zed does (Zed's `crates/cli` binary in its bundle plus an "Install CLI" action that links it to `/usr/local/bin/zed`; upstream zed-industries/zed, not vendored here). One difference: the sandbox forbids the app to write `/usr/local/bin`, so Settings > Command line has "Copy install command", which puts `sudo mkdir -p /usr/local/bin && sudo ln -sf '<app>/Contents/MacOS/delu' /usr/local/bin/delu` on the clipboard for Terminal. The trade-off: an unsandboxed executable inside a sandboxed bundle is fine for Developer ID and notarization, but the **Mac App Store rejects it**. A store build must drop `delu` from the bundle (B or C for that channel); `release.sh` is the Developer ID path. The tool reads the app's data from the container: `delu_cli` calls `app_dirs::macos_container_data_dir` and uses its `folders.json` when the container has one (not with `DELU_HOME`). Folders it adds have no bookmark, so the app asks for them once, as above.
- **Web images** use `curl` as a child: it inherits the sandbox and `network.client`, and works. `qlmanage` previews and `ps`, `pmset` probes also work; `brctl` (iCloud download) and `security` (dev keys only) may be refused, which the code already treats as "no answer".
- **Files outside a picked folder** (an image linked by absolute path, an import from another app's folder in `~/Library`): refused until the user picks it. Import already uses a panel.

## Owner steps (a signed sandboxed build is needed; the app was not launched here)

1. `SIGNING_IDENTITY=- scripts/release.sh` (or with the Developer ID), then `codesign -d --entitlements - "dist-release.*/Delupad.app"`: the list above shows.
2. Run the .app from Finder. First launch: the default library appears under `~/Library/Containers/app.delu.pad/Data/Documents/Delupad/notes`; logs under `.../Data/Library/Logs/delu-pad`.
3. Add Folder on a folder in Documents, quit (⌘Q), start again: it is listed and opens with no panel. `folders.json` in the container has its `bookmark`.
4. Rename the folder in Finder, start again: it follows (the path in `folders.json` changes).
5. Delete and recreate the folder, start again: a toast asks for it; Add Folder on it opens it.
6. Sign in or use an AI key; a git sync over https. (No microphone prompt appears: voice capture is off.)
7. In Console, filter on `sandbox` and `deny` while doing these; a `deny` line names the entitlement or path that is missing.

## Owner steps for the follow-ups (not launched here; a signed build is needed)

Use a Mac that still has the old unsandboxed build's data, or make some: with the old build, add one folder under Documents and one under another place. Back up `~/Library/Application Support/delu-pad` first: the migration moves it.

1. **Migration.** `SIGNING_IDENTITY=- scripts/release.sh`, then `ls "dist-release.*/Delupad.app/Contents/Resources"` shows `container-migration.plist`. Delete `~/Library/Containers/app.delu.pad` if it exists (the migration runs only when the container is made), then start the .app from Finder. `~/Library/Application Support/delu-pad` is gone and `~/Library/Containers/app.delu.pad/Data/Library/Application Support/delu-pad/folders.json` has the old list. Your notes folders are untouched.
2. **First grant.** The sidebar lists each old folder with "choose this folder once to let it in" and one toast names them. Add Folder on one: it opens and stays after quitting and starting again, with no panel. The entry now has a `bookmark` in `folders.json`.
3. **Notifications.** Add a reminder a minute ahead on a note. The first one asks for permission to send notifications (System Settings > Notifications > Delupad afterwards); then a banner with the note's title appears. Console, filter `sandbox` and `deny`: no `appleevent` denial.
4. **Command-line tool.** Settings > Command line > Copy install command; paste it in Terminal (it asks for your password); `delu --help` and `delu list` work and list the folders the app has. `codesign -d --entitlements - "/Applications/Delupad.app/Contents/MacOS/delu"` shows no `app-sandbox`; the same on the .app shows it.
5. **SSH key.** In Settings > Sync, turn sync on and type an ssh remote (`git@github.com:you/notes.git`). An "SSH key" row appears. Choose... and pick a key without a passphrase (press ⌘⇧. to see `.ssh`); the toast says saved and the row says saved. Sync now pushes. Pick a `.pub` file and a key with a passphrase: each is refused with its own message. Keychain Access shows an item under service `Delupad sync and git` named `git-ssh-key:<host>` (an SSH key saved by an older build sits under the legacy service `app.delu.pad` until its remote is next used, then moves).
