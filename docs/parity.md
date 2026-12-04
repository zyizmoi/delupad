# Feature parity

Status of each feature on each platform. The rule from [BRIEF §8](BRIEF.md#8-roadmap): a feature isn't done until each platform either has it or has an issue filed for it.

Status values:
- `verified`: checked by eye in the web build (Orca browser) or by tests on that platform.
- `built`: the code is in and compiles for that platform, but nobody has looked at it running.
- `inherited`: comes from the Quiet.md fork; not yet built or checked on this platform by us.
- `in progress`, `planned`, `n/a`.

During development only the web build is viewed; the macOS app is compiled, never launched. CI compiles `app/` on macOS, Windows and Linux and builds the web demo (the `app (…)` jobs in `.github/workflows/ci.yml`); nobody has run the app on Windows or Linux yet.

Phases are from [BRIEF §8](BRIEF.md#8-roadmap). Last updated 4 Dec 2026. The Android column was checked on the `delu_phone` and `delu_tablet` emulators with `adb` (the Orca emulator commands did not list the Android AVDs here); see [research-android-port.md](research/research-android-port.md).

Web download of the release build: 28.5 MB for the whole folder (9.3 MB brotli), 24.1 MB of it wasm. Method and history: [app/DELU.md](../app/DELU.md#download-size-web-release).

| Feature | Phase | macOS | Windows | Linux | Web | Android |
|---|:-:|---|---|---|---|---|
| Open folder | 1 | built | inherited | inherited | verified (OPFS); folder picker built, Chromium only | built (app-private library seeded with the demo; no folder picker yet) |
| Block editor | 1 | built | inherited | inherited | verified | verified (emulator: render, scroll, soft keyboard typing, long-press selection and format toolbar; IME quality not reviewed) |
| Wikilinks | 1 | built | inherited | inherited | verified | built |
| Backlinks | 1 | built | inherited | inherited | built | built |
| Search | 1 | built | inherited | inherited | built | built |
| Command palette (⌘K) | 1 | built | built | built | built | built |
| Themes (paper and ink, dark) | 1 | built | inherited | inherited | verified | built |
| Byte-identical saves | 1 | verified (tests) | verified (core tests) | verified (core tests) | built | built (core tests run on the host) |
| Highlights | 2 | built | inherited | inherited | verified | built |
| Margin notes | 2 | built | inherited | inherited | verified | verified (emulator, tablet) |
| Sidecar files (`.delu/`) | 2 | built | inherited | inherited | verified (persist in OPFS) | built |
| Re-anchoring | 2 | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) |
| Second reader triggers | 3 | built | inherited | inherited | verified (Check me) | verified (emulator, tablet: Check me) |
| BYOK keys | 3 | in progress (keychain store built, no settings UI) | in progress (store compiles) | in progress (Secret Service + encrypted file) | in progress (session-only store; encrypted store stubbed) | in progress (store compiles) |
| Eval harness and dataset (`delu-evals`, mock baseline) | 3 | built | built | built | built | planned |
| Mock AI (`MockLlm`) | 3 | built | built | built | verified | verified (emulator, tablet: one margin note) |
| Contradictions (card, double plum underline, click opens the earlier note; mock detection only, no embeddings) | 4 | built | inherited | inherited | verified | built |
| Focus mode hides all but pinned notes (BRIEF 5.4) | 3 | built | inherited | inherited | verified | built |
| Reader keys A / D / P / R, Alt+] / Alt+[ (next/previous note), 8 s undo | 3 | built | inherited | inherited | verified | built |
| Underlines fade in over 160 ms | 3 | built | inherited | inherited | built (frame timing not measured) | built |
| Narrow window: margin behind a toggle (below 1000 px) | 3 | built | inherited | inherited | verified | verified (emulator, tablet portrait: Show notes toggle) |
| AI SDK harness on native (`delu-js-host`, QuickJS; stand-in harness, real one pending) | 3 | verified (tests) | built | built | n/a (the browser runs the SDK itself) | n/a (QuickJS host is being replaced by rig-core; rquickjs-sys has no Android bindings) |
| Git sync | 5 | in progress (merge logic) | in progress | in progress | n/a for v1 (no CORS on git hosts) | planned |
| Delu Sync | 6 | planned | planned | planned | planned | planned |

"core tests" means the platform-neutral Rust crates in `crates/`, which CI tests on macOS, Windows and Linux and builds for wasm32.
