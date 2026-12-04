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
| Highlights | 2 | planned | planned | planned | planned | planned |
| Margin notes | 2 | built | inherited | inherited | verified | planned |
| Sidecar files (`.delu/`) | 2 | built | inherited | inherited | verified (persist in OPFS) | planned |
| Re-anchoring | 2 | verified (core tests) | verified (core tests) | verified (core tests) | verified (core tests) | planned |
| Second reader triggers | 3 | built | inherited | inherited | verified (Check me) | planned |
| BYOK keys | 3 | planned | planned | planned | planned | planned |
| Mock AI (`MockLlm`) | 3 | built | built | built | verified | planned |
| Contradictions (card, double plum underline, click opens the earlier note; mock detection only; earlier notes found by keywords, meaning-based search built in `delu-embed` but not switched on in the app) | 4 | built | inherited | inherited | verified | planned |
| Focus mode hides all but pinned notes (BRIEF 5.4) | 3 | built | inherited | inherited | verified | planned |
| Reader keys A / D / P / R, Alt+] / Alt+[ (next/previous note), 8 s undo | 3 | built | inherited | inherited | verified | planned |
| Underlines fade in over 160 ms | 3 | built | inherited | inherited | built (frame timing not measured) | planned |
| Narrow window: margin behind a toggle (below 1000 px) | 3 | built | inherited | inherited | verified | planned |
| Git sync (`delu-git`: commit on idle, merge with Delu's rules, push; tested on local bare repos, not wired into the app) | 5 | built | in progress (CI builds it) | in progress (CI builds it) | n/a for v1 (no CORS on git hosts) | planned |
| External-edit watcher (`delu-native` `VaultWatcher`; re-anchors annotations; not wired into the app) | 1 | built | in progress (CI builds it) | in progress (CI builds it) | n/a (no folder events) | n/a (rescan on open) |
| Delu Sync | 6 | planned | planned | planned | planned | planned |

"core tests" means the platform-neutral Rust crates in `crates/`, which CI tests on macOS, Windows and Linux and builds for wasm32.
