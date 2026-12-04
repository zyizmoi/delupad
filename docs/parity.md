# Feature parity

Status of each feature on each platform. The rule from [BRIEF §8](BRIEF.md#8-roadmap): a feature isn't done until each platform either has it or has an issue filed for it.

Status values:
- `verified`: checked by eye in the web build (Orca browser) or by tests on that platform.
- `built`: the code is in and compiles for that platform, but nobody has looked at it running.
- `inherited`: comes from the Quiet.md fork; not yet built or checked on this platform by us.
- `in progress`, `planned`, `n/a`.

During development only the web build is viewed; the macOS app is compiled, never launched. CI compiles `app/` on macOS, Windows and Linux and builds the web demo (the `app (…)` jobs in `.github/workflows/ci.yml`); nobody has run the app on Windows or Linux yet.

Phases are from [BRIEF §8](BRIEF.md#8-roadmap). Last updated 4 Dec 2026.

| Feature | Phase | macOS | Windows | Linux | Web | Android |
|---|:-:|---|---|---|---|---|
| Open folder | 1 | built | inherited | inherited | verified (OPFS); folder picker built, Chromium only | planned |
| Block editor | 1 | built | inherited | inherited | verified | planned |
| Wikilinks | 1 | built | inherited | inherited | verified | planned |
| Backlinks | 1 | built | inherited | inherited | built | planned |
| Search | 1 | built | inherited | inherited | built | planned |
| Command palette (⌘K) | 1 | built | inherited | inherited | built | planned |
| Themes (paper and ink, dark) | 1 | built | inherited | inherited | verified | planned |
| Byte-identical saves | 1 | verified (tests) | verified (core tests) | verified (core tests) | built | planned |
| Highlights (own pear highlight and own note, Cmd/Ctrl+Shift+Y and K) | 2 | built | built | built | verified (mouse events, touch emulated by `?input=touch`) | planned |
| Size classes and input mode (touch vs pointer, hardware-key switch) | 7 | built (tests) | built (tests) | built (tests) | verified | planned |
| Touch selection: long press, 44 px handles, selection bar | 7 | built | built | built | verified (mouse events, not a real touch) | planned |
| Keyboard accessory toolbar (48 px, full and reduced) | 7 | built | built | built | verified (on-screen keyboard height not tested) | planned |
| Bottom sheet, swipe cards, glyph gutter, phone bottom bar (gallery and `?demo=mobile`) | 7 | built | built | built | verified (demo) | planned |
| Installable web app (manifest, icons, safe areas, theme colour) | 7 | n/a | n/a | n/a | built (no service worker) | planned |
| Margin notes | 2 | built | inherited | inherited | verified | planned |
| Sidecar files (`.delu/`) | 2 | built | inherited | inherited | verified (persist in OPFS) | planned |
| Re-anchoring | 2 | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) | planned |
| Second reader triggers | 3 | built | inherited | inherited | verified (Check me) | planned |
| BYOK keys | 3 | planned | planned | planned | planned | planned |
| Mock AI (`MockLlm`) | 3 | built | built | built | verified | planned |
| Contradictions (card, double plum underline, click opens the earlier note; mock detection only, no embeddings) | 4 | built | inherited | inherited | verified | planned |
| Focus mode hides all but pinned notes (BRIEF 5.4) | 3 | built | inherited | inherited | verified | planned |
| Reader keys A / D / P / R, Alt+] / Alt+[ (next/previous note), 8 s undo | 3 | built | inherited | inherited | verified | planned |
| Underlines fade in over 160 ms | 3 | built | inherited | inherited | built (frame timing not measured) | planned |
| Narrow window: margin behind a toggle (below 1000 px) | 3 | built | inherited | inherited | verified | planned |
| Git sync | 5 | in progress (merge logic) | in progress | in progress | n/a for v1 (no CORS on git hosts) | planned |
| Delu Sync | 6 | planned | planned | planned | planned | planned |

"core tests" means the platform-neutral Rust crates in `crates/`, which CI tests on macOS, Windows and Linux and builds for wasm32.
