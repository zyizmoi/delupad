# Feature parity

Status of each feature on each platform. The rule from [BRIEF §8](BRIEF.md#8-roadmap): a feature isn't done until each platform either has it or has an issue filed for it.

Status values:
- `verified`: checked by eye in the web build (Orca browser) or by tests on that platform.
- `built`: the code is in and compiles for that platform, but nobody has looked at it running.
- `inherited`: comes from the Quiet.md fork; not yet built or checked on this platform by us.
- `in progress`, `planned`, `n/a`.

During development only the web build is viewed; the macOS app is compiled, never launched. CI compiles `app/` on macOS, Windows and Linux and builds the web demo (the `app (…)` jobs in `.github/workflows/ci.yml`); nobody has run the app on Windows or Linux yet.

Phases are from [BRIEF §8](BRIEF.md#8-roadmap). Last updated 4 Dec 2026.

Web download of the release build: 28.5 MB for the whole folder (9.3 MB brotli), 24.1 MB of it wasm. Method and history: [app/DELU.md](../app/DELU.md#download-size-web-release).

| Feature | Phase | macOS | Windows | Linux | Web | Android |
|---|:-:|---|---|---|---|---|
| Open folder | 1 | built | inherited | inherited | verified (OPFS); folder picker built, Chromium only | planned |
| Block editor | 1 | built | inherited | inherited | verified | planned |
| Wikilinks | 1 | built | inherited | inherited | verified | planned |
| Backlinks | 1 | built | inherited | inherited | built | planned |
| Search | 1 | built | inherited | inherited | built | planned |
| Command palette (⌘K) | 1 | built | built | built | built | planned |
| Themes (paper and ink, dark) | 1 | built | inherited | inherited | partly matched (see docs/design-parity.md) | planned |
| Byte-identical saves | 1 | verified (tests) | verified (core tests) | verified (core tests) | built | planned |
| Highlights | 2 | built | inherited | inherited | verified | planned |
| Size classes and input mode (touch vs pointer, hardware-key switch) | 7 | built (tests) | built (tests) | built (tests) | verified | planned |
| Touch selection: long press, 44 px handles, selection bar | 7 | built | built | built | verified (mouse events, not a real touch) | planned |
| Keyboard accessory toolbar (48 px, full and reduced) | 7 | built | built | built | verified (on-screen keyboard height not tested) | planned |
| Bottom sheet, swipe cards, glyph gutter, phone bottom bar (gallery and `?demo=mobile`) | 7 | built | built | built | verified (demo) | planned |
| Installable web app (manifest, icons, safe areas, theme colour) | 7 | n/a | n/a | n/a | built (no service worker) | planned |
| Margin notes | 2 | built | inherited | inherited | verified | planned |
| Sidecar files (`.delu/`) | 2 | built | inherited | inherited | verified (persist in OPFS) | planned |
| Re-anchoring | 2 | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) | planned |
| Second reader triggers (real focus, battery and low-power gates, 90 s gap, hourly and daily-dollar caps, one scheduled wake-up instead of a poll) | 3 | built | inherited | inherited | verified (Check me, fake server) | planned |
| BYOK keys (provider and key from the store, Mock default, dev-only fake server) | 3 | built (keychain; compile-checked only) | in progress (store compiles) | in progress (Secret Service + encrypted file) | in progress (session-only store; encrypted store stubbed) | in progress (store compiles) |
| Eval harness and dataset (`delu-evals`, mock baseline) | 3 | built | built | built | built | planned |
| Mock AI (`MockLlm`) | 3 | built | built | built | verified | planned |
| Contradictions (card, double plum underline, click opens the earlier note; mock detection only; earlier notes found by keywords, meaning-based search is a Settings switch on desktop: model downloaded on first use, SHA-256 checked) | 4 | built | inherited | inherited | verified | planned |
| Focus mode hides all but pinned notes (BRIEF 5.4) | 3 | built | inherited | inherited | verified | planned |
| Reader keys A / D / P / R, Alt+] / Alt+[ (next/previous note), 8 s undo | 3 | built | inherited | inherited | verified | planned |
| Underlines fade in over 160 ms | 3 | built | inherited | inherited | built (frame timing not measured) | planned |
| Narrow window: margin behind a toggle (below 1000 px) | 3 | built | inherited | inherited | verified | planned |
| Provider layer (`delu-llm`, rig-core `=0.47.2`, one code path: exact cache breakpoints, usage with cache read and write, ChatGPT bearer with refresh) | 3 | verified (32 scenarios, tests) | built | built | verified (the 32 scenarios in a browser, and a call from the app wasm) | built (aarch64-linux-android compiled with the NDK, ring TLS; not run on a device) |
| Git sync (`delu-git`: commit after 2 quiet minutes and on quit, merge with Delu's rules, push; Settings section, status line, conflict banner and merge view; tested on local bare repos) | 5 | built | in progress (CI builds it) | in progress (CI builds it) | n/a for v1 (no CORS on git hosts; Settings says so) | planned |
| External-edit watcher (`delu-native` `VaultWatcher` on the open library: reloads the note in place, re-anchors annotations; conflict copies from other tools found) | 1 | built | in progress (CI builds it) | in progress (CI builds it) | n/a (no folder events) | n/a (rescan on open) |
| Delu Sync | 6 | planned | planned | planned | planned | planned |

"core tests" means the platform-neutral Rust crates in `crates/`, which CI tests on macOS, Windows and Linux and builds for wasm32.
