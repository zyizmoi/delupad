# macOS App Sandbox (0.x decision)

Owner decision, 4 Dec 2026: the macOS build is sandboxed from now on, so it is App Store-ready. The entitlements are in `platforms/macos/delu-pad.entitlements` (the app) and `delu-cli.entitlements` (the bundled `delu` tool). `scripts/release.sh` signs with them, for the ad-hoc CI package and for Developer ID alike, and fails if the seal lacks the sandbox key. `cicd/release-native.yaml` (step `sandbox-entitlements-macos`) checks them again.

| Entitlement | Why |
|---|---|
| `app-sandbox` | the sandbox |
| `files.user-selected.read-write` | folders and files the user picks in a panel, drops on the window or opens from Finder |
| `files.bookmarks.app-scope` | the library folders' bookmarks |
| `network.client` | AI providers, git sync, the embedding download, web images |
| `network.server` | not in the first list; the ChatGPT sign-in listens on 127.0.0.1 for its callback (`delu-native/src/loopback.rs`). Drop it if sign-in is dropped |
| `device.audio-input` | voice notes (with `NSMicrophoneUsageDescription` in Info.plist) |

## Library folders

A sandboxed process may read a folder the user picked only until it quits. So each top-level folder keeps a security-scoped bookmark in `folders.json` (`bookmark`, base64):

- **Adding** (the Add Folder panel, a drop, Open With): `TopFolders::add` makes the bookmark while the folder is reachable.
- **Launch**: `TopFolders::open_with_access` resolves each bookmark (`startAccessingSecurityScopedResource`) before opening the library. A moved folder takes its new path; a stale bookmark is made again from the resolved folder; both are saved.
- **Bookmark no longer works** (folder replaced, access revoked, damaged text): the folder is listed as `needs_access`, not opened, and a toast says so. Choosing the same folder again with Add Folder makes a new bookmark and opens it (`TopFolders::regrant`).

The logic and its tests are in `crates/delu-doc/src/folder_access.rs` with the OS behind the `FolderAccess` trait; `apps/delu-pad/src/macos_access.rs` is the only unsafe code (Foundation `NSURL` bookmark calls). Zed (`vendor/zed`) is not sandboxed, so it has nothing to follow here. Nothing runs at rest; access is started once per folder per launch and held until quit.

## Paths in the container

A sandboxed app's `$HOME` is `~/Library/Containers/app.delu.pad/Data`. `dirs` follows `$HOME`, so these move there with no code change: `folders.json` and the app's settings (`Library/Application Support/delu-pad`), the logs (`Library/Logs/delu-pad`, `logging.rs`) and the default library `Documents/Delu Notes`. The `.delu/` folder inside a library is in the library itself and moves with it. `DELU_HOME`, `DELU_FOLDERS` and `DELU_LOG_DIR` still work for a build run unsandboxed (tests, perf probes, `cargo run`): the sandbox applies only to a package signed with the entitlements. `platforms/macos/self-test-macos.sh` therefore re-signs its copy without them.

The keychain (`keyring-core`, the file keychain) is per app and works in the sandbox; keys saved by an unsandboxed build are not shared with it.

## What changes for people who already use Delu Pad

The sandboxed app cannot see the old `~/Library/Application Support/delu-pad/folders.json` or `~/Documents/Delu Notes`. A first sandboxed launch starts a fresh library in the container; they add their old folders once with Add Folder (nothing is copied or moved). Apple can migrate the old data into the container with a `Container.migration` plist; that needs a decision about which paths, and is not done.

## Features and the sandbox

- **Git sync** (`delu-git`, libgit2 in process): https remotes with a token work (`network.client`). ssh remotes cannot read `~/.ssh` or reach the ssh agent socket: use https with a token, or a key the user picks in a panel. A library folder with a `.git` inside the picked folder works; a repository whose `.git` is elsewhere (a worktree pointing out, `gitdir:` files) does not. The user's global git config is not read.
- **External editors and "Show in Finder"**: a note is opened with the system (`open`, `cx.open_url`), which works for files in a picked folder. The other program gets its own access through Launch Services. Programs that watch the folder after (live preview) are fine; programs that need other files beside the note, outside the picked folder, are not Delu Pad's to grant. `open -a <browser>` for links works.
- **Notifications by `osascript`** (`app.rs`): Apple events are blocked in the sandbox, so these stop showing. Move them to `UNUserNotificationCenter` (follow-up).
- **Bundled `delu` tool**: signed with `inherit`, so it runs only when Delu Pad starts it; a copy run from Terminal is killed by the system. A command line tool for Terminal must ship outside the sandboxed bundle (follow-up). It also cannot see the container's `folders.json` from outside.
- **Web images** use `curl` as a child: it inherits the sandbox and `network.client`, and works. `qlmanage` previews and `ps`, `pmset` probes also work; `brctl` (iCloud download) and `security` (dev keys only) may be refused, which the code already treats as "no answer".
- **Files outside a picked folder** (an image linked by absolute path, an import from another app's folder in `~/Library`): refused until the user picks it. Import already uses a panel.

## Owner steps (a signed sandboxed build is needed; the app was not launched here)

1. `SIGNING_IDENTITY=- scripts/release.sh` (or with the Developer ID), then `codesign -d --entitlements - "dist-release.*/Delu Pad.app"`: the list above shows.
2. Run the .app from Finder. First launch: the default library appears under `~/Library/Containers/app.delu.pad/Data/Documents/Delu Notes`; logs under `.../Data/Library/Logs/delu-pad`.
3. Add Folder on a folder in Documents, quit (⌘Q), start again: it is listed and opens with no panel. `folders.json` in the container has its `bookmark`.
4. Rename the folder in Finder, start again: it follows (the path in `folders.json` changes).
5. Delete and recreate the folder, start again: a toast asks for it; Add Folder on it opens it.
6. Record a voice note (the microphone prompt appears once); sign in or use an AI key; a git sync over https.
7. In Console, filter on `sandbox` and `deny` while doing these; a `deny` line names the entitlement or path that is missing.
