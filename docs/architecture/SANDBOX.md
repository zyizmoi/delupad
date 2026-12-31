# macOS App Sandbox

The macOS build is sandboxed. The entitlements are in `platforms/macos/delu-pad.entitlements`. `scripts/release.sh` signs the app with them, for the ad-hoc CI package and for Developer ID alike, and fails if the seal lacks the sandbox key or the bundled `delu` tool has it. the native release build (step `sandbox-entitlements-macos`) checks both again.

| Entitlement | Why |
|---|---|
| `app-sandbox` | the sandbox |
| `files.user-selected.read-write` | folders and files the user picks in a panel, drops on the window or opens from Finder |
| `files.bookmarks.app-scope` | the library folders' bookmarks |
| `network.client` | AI providers, git sync, the embedding download, web images |
| `network.server` | the ChatGPT sign-in listens on 127.0.0.1 for its callback (`delu-native/src/loopback.rs`) |

No microphone entitlement ships and the Info.plist has no microphone usage description: voice capture is off in every build (`cargo xtask guard no-voice`). System-keyboard dictation still works, because macOS delivers it as committed text.

## Library folders

A sandboxed process may read a folder the user picked only until it quits, so each top-level folder keeps a security-scoped bookmark in `folders.json`:

- **Adding** (the Add Folder panel, a drop, Open With): `TopFolders::add` makes the bookmark while the folder is reachable.
- **Launch:** `TopFolders::open_with_access` resolves each bookmark before opening the library. A moved folder takes its new path, and a stale bookmark is made again and saved.
- **Bookmark no longer works** (folder replaced, access revoked, damaged): the folder is listed as `needs_access`, not opened, and a toast says so. Choosing the same folder again with Add Folder makes a new bookmark (`TopFolders::regrant`).

The logic and its tests are in `crates/delu-doc/src/folder_access.rs`, with the OS behind the `FolderAccess` trait. `apps/delu-pad/src/macos_access.rs` holds the only unsafe code (the Foundation `NSURL` bookmark calls). Access starts once per folder per launch and is held until quit; nothing runs at rest.

## Paths in the container

A sandboxed app's `$HOME` is `~/Library/Containers/app.delu.pad/Data`. `dirs` follows `$HOME`, so `folders.json`, the app's settings and the logs move there with no code change. A new person's notes do not: see below. The `.delu/` folder inside a library moves with the library. `DELU_HOME`, `DELU_FOLDERS` and `DELU_LOG_DIR` still work for a build run unsandboxed (tests, `cargo run`): the sandbox applies only to a package signed with the entitlements, and `platforms/macos/self-test-macos.sh` re-signs its copy without them.

The keychain is per app and works in the sandbox. Keys saved by an unsandboxed build are not shared with it.

## The first notes folder

Notes live in the person's own `Documents/Delupad/notes`, which the sandbox lets the app write only once the person has picked a folder in the system's panel (`apps/delu-pad/src/app_sandbox.rs`, `gs_ask_documents`).

- **Continue** on the first page, or closing the introduction, with nothing picked opens the panel on the real Documents (the home comes from the system's user record, not `$HOME`). Its button is "Use This Folder".
- **What is picked:** Documents itself gives `Delupad/notes` in it (`Store::default_in`); a `Delupad` folder or its `notes` folder is never nested in another; any other folder holds a new notes folder, as "Choose another place…" makes one. The new folder is bookmarked like any added folder.
- **Cancel** makes nothing and leaves the page.
- **Notes already in the container** stay there, with nothing asked and no migration. The app calls that place "Inside Delupad" wherever it would show its path.

## Upgrading from an unsandboxed build

The sandboxed app cannot see the old `~/Library/Application Support/delu-pad` or the folders listed in it.

1. **The app's own data comes across.** `platforms/macos/container-migration.plist` (copied into the bundle by `release.sh`) lists `${ApplicationSupport}/delu-pad`. On the first sandboxed launch the system moves that folder (`folders.json`, settings, downloaded models) into the container. It moves and does not copy, runs only when the container is first created, and can fail when the home folders live in iCloud Drive. The user's notes are not on the list and stay where they are.
2. **Each listed folder is chosen once.** The migrated `folders.json` has paths and no bookmarks. `folder_access::restore` sees a sandboxed process, an entry with no bookmark and a path outside the container, and returns `FirstGrant`: the folder is listed with "choose this folder once to let it in", not opened, and one toast names them all and says nothing was moved or changed. Add Folder on the same folder makes its bookmark and opens it. The sandbox is detected from `APP_SANDBOX_CONTAINER_ID`, which the system sets in every sandboxed process; other builds and tests never ask.

## Features and the sandbox

- **Git sync** (`delu-git`, libgit2 in process): https remotes with a token need nothing from the sandbox. ssh remotes cannot read `~/.ssh` or reach the ssh agent, so Settings › Sync shows an SSH key row for an ssh remote. Choose opens the system's open panel, the app reads that one file (at most 64 KiB), checks it with `delu_git::check_ssh_key` (a private key without a passphrase; errors never repeat the text) and keeps the text in the keychain under `git-ssh-key:<host>`. A key with a passphrase is refused, since the app cannot ask for one. A repository whose `.git` is elsewhere (a worktree, a `gitdir:` file) does not work, and the user's global git config is not read.
- **Other programs and Show in Finder:** a note is opened with the system (`cx.open_url`), and the other program gets its own access through Launch Services.
- **Notifications:** `UNUserNotificationCenter` through GPUI's `App::show_system_notification`, as in Zed. Nothing is touched until the first notification, so the permission prompt appears then and not at launch. A reminder's tag is `reminder:<note id>:<time>`, so a repeat replaces its banner.
- **Command-line tool** (`cli_install.rs`, `release.sh`): a sandboxed `delu` could not run from Terminal or read the user's folders, so it ships unsandboxed (hardened runtime, notarised, no entitlements) at `Delupad.app/Contents/MacOS/delu`, as Zed ships its CLI. The sandbox forbids the app to write `/usr/local/bin`, so Settings › Command line has Copy install command, which puts a `sudo ln -sf` line on the clipboard for Terminal. The Mac App Store rejects an unsandboxed executable in a sandboxed bundle, so a store build would have to drop `delu`; `release.sh` is the Developer ID path. The tool reads the app's data from the container (`app_dirs::macos_container_data_dir`) unless `DELU_HOME` is set. Folders it adds have no bookmark, so the app asks for them once.
- **Web images** use `curl` as a child, which inherits the sandbox and `network.client`. `brctl` and `security` may be refused, which the code treats as no answer.
- **Files outside a picked folder** (an image linked by absolute path) are refused until the user picks them.

## Checking a signed build

Do not run these against a real library on a developer Mac; use a macOS virtual machine or a scratch `DELU_HOME`.

1. `SIGNING_IDENTITY=- scripts/release.sh`, then `codesign -d --entitlements - <Delupad.app>` shows the entitlements above, and `Contents/Resources` has `container-migration.plist`.
2. First launch: Continue opens the folder panel on Documents. Cancel leaves the page. Continue again and press Use This Folder: `~/Documents/Delupad/notes` appears in Finder with the tour note, and after a restart it opens with no panel.
3. Add Folder on a folder in Documents, quit, start again: it opens with no panel and its `folders.json` entry has a `bookmark`. Rename it in Finder and start again: it follows. Delete and recreate it: a toast asks for it, and Add Folder opens it.
4. Upgrade over an old build with one folder under Documents and one elsewhere (back up the old Application Support folder first, and delete any existing container so the migration runs): both folders are listed with the first-grant line, and Add Folder opens each.
5. A reminder a minute ahead asks for notification permission on the first one, then shows a banner.
6. Copy install command, run it in Terminal: `delu list` works, `codesign -d --entitlements -` on the tool shows no `app-sandbox`.
7. With an ssh remote and a passphrase-free key, Sync now pushes; a `.pub` file and a key with a passphrase are each refused.
8. In Console, filter on `sandbox` and `deny` throughout; a `deny` line names the entitlement or path that is missing.
