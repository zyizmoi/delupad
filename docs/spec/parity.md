# Feature parity

Status of each feature on each platform. The rule from [BRIEF §8](BRIEF.md#8-roadmap): a feature isn't done until each platform either has it or has an issue filed for it.

Status values:
- `verified`: checked by eye in the web build (Orca browser) or by tests on that platform.
- `built`: the code is in and compiles for that platform, but nobody has looked at it running.
- `inherited`: comes from the Quiet.md fork; not yet built or checked on this platform by us.
- `in progress`, `planned`, `n/a`.

During development only the web build is viewed; the macOS app is compiled and never launched by hand. CI (`cicd/ci.yaml`, on the owner's Mac) compiles and lints `apps/delu-pad` and builds the FAST web demo. Linux builds run in a container (`just linux`, `just beta-linux`). Windows packaging is a manual script in [CONTRIBUTING.md](../../CONTRIBUTING.md#windows) and is not built in CI. Linux has had interactive testing on one Wayland setup; Windows interactive testing is still open. Rows below were rechecked against the code and [FEATURES.md](../product/FEATURES.md) on 13 Dec 2026, not re-run on every platform.

Phases are from [BRIEF §8](BRIEF.md#8-roadmap). Last updated 13 Dec 2026. The Android column was checked on the `delu_phone` and `delu_tablet` emulators; see [research-android-port.md](../research/research-android-port.md).

Web download of the release build: 28.5 MB for the whole folder (9.3 MB brotli), 24.1 MB of it wasm. Method and history: [docs/architecture/APP.md](../architecture/APP.md#download-size-web-release).

| Feature | Phase | macOS | Windows | Linux | Web | Android |
|---|:-:|---|---|---|---|---|
| Open folder | 1 | built | inherited | inherited | verified (OPFS); folder picker built, Chromium only | built (app-private library seeded with the demo; Storage Access Framework folder picker, mirrored into app storage and rescanned on open) |
| Block editor | 1 | built | inherited | inherited | verified | verified (emulator: render, scroll, soft keyboard typing, long-press selection and format toolbar; IME quality not reviewed) |
| Wikilinks | 1 | built | inherited | inherited | verified | built |
| Backlinks | 1 | built | inherited | inherited | built | built |
| Search | 1 | built | inherited | inherited | built | built |
| Command palette (⌘K) | 1 | built | built | built | built | built |
| Themes (paper and ink, dark) | 1 | built | inherited | inherited | partly matched (see docs/spec/design-parity.md) | built |
| Byte-identical saves | 1 | verified (tests) | verified (core tests) | verified (core tests) | built | built (core tests run on the host) |
| Highlights | 2 | built | inherited | inherited | verified | built |
| Size classes and input mode (touch vs pointer, hardware-key switch) | 7 | built (tests) | built (tests) | built (tests) | verified | built |
| Touch selection: long press, 44 px handles, selection bar | 7 | built | built | built | verified (mouse events, not a real touch) | built |
| Keyboard accessory toolbar (48 px, full and reduced) | 7 | built | built | built | verified (on-screen keyboard height not tested) | built |
| Bottom sheet, swipe cards, glyph gutter, phone bottom bar (gallery and `?demo=mobile`) | 7 | built | built | built | verified (demo) | built |
| Installable web app (manifest, icons, safe areas, theme colour) | 7 | n/a | n/a | n/a | built (no service worker) | n/a |
| Margin notes | 2 | built | inherited | inherited | verified | verified (emulator, tablet) |
| Sidecar files (`.delu/`) | 2 | built | inherited | inherited | verified (persist in OPFS) | built |
| Re-anchoring | 2 | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) |
| Delu triggers (real focus, battery and low-power gates, 90 s gap, hourly and daily-dollar caps, one scheduled wake-up instead of a poll) | 3 | built | inherited | inherited | verified (Check me, fake server) | verified (emulator: Check me) |
| BYOK keys (provider and key from the store, Mock default, dev-only fake server) | 3 | built (keychain; compile-checked only) | in progress (store compiles) | in progress (Secret Service + encrypted file) | in progress (session-only store; encrypted store stubbed) | built (Keystore round trip verified in the emulator; Settings › Delu key field present) |
| Eval harness and dataset (`delu-evals`, mock baseline) | 3 | built | built | built | built | planned |
| Mock AI (`MockLlm`) | 3 | built | built | built | verified | verified (emulator, tablet: one margin note) |
| Contradictions (card, double plum underline, click opens the earlier note; mock detection only; earlier notes found by keywords, meaning-based search is a Settings switch on desktop: model downloaded on first use, SHA-256 checked) | 4 | built | inherited | inherited | verified | built |
| Focus mode hides all but pinned notes (BRIEF 5.4) | 3 | built | inherited | inherited | verified | built |
| Reader keys A / D / P / R, Alt+] / Alt+[ (next/previous note), 8 s undo | 3 | built | inherited | inherited | verified | built |
| Underlines fade in over 160 ms | 3 | built | inherited | inherited | built (frame timing not measured) | built |
| Narrow window: margin behind a toggle (below 1000 px) | 3 | built | inherited | inherited | verified | verified (emulator, tablet portrait: Show notes toggle) |
| Provider layer (`delu-llm`, rig-core `=0.47.2`, one code path: exact cache breakpoints, usage with cache read and write, ChatGPT bearer with refresh) | 3 | verified (32 scenarios, tests) | built | built | verified (the 32 scenarios in a browser, and a call from the app wasm) | built (compiled with the NDK, ring TLS; mock provider only run in the emulator) |
| Git sync (`delu-git`: commit after 2 minutes idle and on quit, merge with Delu's rules, push; Settings section, status line, conflict banner and merge view; tested on local bare repos; off on web and greyed out in the closed beta) | 5 | built | in progress (CI builds it) | in progress (CI builds it) | n/a for v1 (no CORS on git hosts; Settings says so) | built (compiles for Android with vendored OpenSSL; not run on a device) |
| External-edit watcher (`delu-native` `VaultWatcher` on the open library: reloads the note in place, re-anchors annotations; conflict copies from other tools found) | 1 | built | in progress (CI builds it) | in progress (CI builds it) | n/a (no folder events) | n/a (rescan on open) |
| Delu Sync (encrypted envelopes to Delupad's hosted server or your own; device pairing by code; `delu-sync`, `delu-crypt`, `delu-sync-server`) | 6 | built (native builds; greyed out in the closed beta) | built (same native code) | built (same native code) | off (build gate in `delu_sync/gate.rs`; browser-held key rewrite pending) | built (native build; greyed out in the closed beta) |

"core tests" means the platform-neutral Rust crates in `crates/`, which CI tests on the owner's Mac and builds for wasm32.
