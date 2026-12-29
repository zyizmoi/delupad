# Docs index

Start with [CONSTITUTION.md](../CONSTITUTION.md) (the core values) and [spec/BRIEF.md](spec/BRIEF.md) (the spec). Visual tokens are in [design/design-notes.md](../design/design-notes.md) and [DESIGN.md](../DESIGN.md).

| Doc | What it covers |
|---|---|
| [spec/BRIEF.md](spec/BRIEF.md) | The product, how it fits together, the files and formats, Delu, the design and the decisions that stand |
| [spec/sync-protocol.md](spec/sync-protocol.md) | The on-disk sync contract, the merge rules and Delu Sync |
| [spec/sync-settings.md](spec/sync-settings.md) | Settings › Sync: states, words and build slices |
| [spec/sync-server-button.md](spec/sync-server-button.md) | Setting up a sync server on Cloudflare without tools: ways, limits, build slices |
| [spec/sync-clash-and-caret.md](spec/sync-clash-and-caret.md) | Design: a clash in the editor, and the caret and undo when a change arrives |
| [spec/android-notes-folder.md](spec/android-notes-folder.md) | Design: notes on Android are files in Documents that outlive the app |
| [spec/list-saves.md](spec/list-saves.md) | Design: a save keeps the lines of a list you did not touch |
| [spec/note-identity.md](spec/note-identity.md) | Design: two folders can each hold a note of the same name |
| [spec/note-move.md](spec/note-move.md) | Design: a move never loses a word, and Undo gives back what was there |
| [spec/word-drop-speed.md](spec/word-drop-speed.md) | Design: dropping words in a very long note stays under a frame |
| [sync-server.md](sync-server.md) | Setting up a Delu Sync server: with Cloudflare or your own; start, data, TLS, backup, restore, update |
| [architecture/ARCHITECTURE.md](architecture/ARCHITECTURE.md) | Crates, the app, the editing flow, undo and rendering |
| [architecture/FORMAT.md](architecture/FORMAT.md) | The library layout, per-device metadata, Markdown and DocxXML files, version history |
| [architecture/network.md](architecture/network.md) | Every path that can reach a network, and the platform hardening |
| [architecture/SANDBOX.md](architecture/SANDBOX.md) | The macOS App Sandbox |
| [architecture/THEMES.md](architecture/THEMES.md) | Document themes as CSS |
| [architecture/ICONS.md](architecture/ICONS.md) | How icons are drawn and where they come from |
| [development/versioning.md](development/versioning.md) | Version numbers, channels and the build stamp |
| [development/testing.md](development/testing.md) | Running the affected tests, the app clock in tests |
| [development/profiling.md](development/profiling.md) | Which tool answers which performance question |
| [development/perf-hud.md](development/perf-hud.md) | The Perf HUD in dev builds |
| [development/android.md](development/android.md) | Building and running the Android app |
| [development/demo-seed.md](development/demo-seed.md) | The demo library seed |
| [../changes/README.md](../changes/README.md) | Release notes: the change files, their rules and the form of CHANGELOG.md |
| [beta/tester-guide.md](beta/tester-guide.md) | Installing the beta, what it does not do, and reporting a bug |
