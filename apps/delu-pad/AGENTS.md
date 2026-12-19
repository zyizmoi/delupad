# Delupad app: working rules

The root [AGENTS.md](../../AGENTS.md) is authoritative (product rules, mocked AI, visual checks, user data, commits); read it and [CONSTITUTION.md](../../CONSTITUTION.md) first. This file only adds what is specific to the GPUI app in `apps/delu-pad/`, which began as a fork of Quiet.md (docs/architecture/fork-history.md); we own it now and depart from upstream conventions freely.

## Code
- Industry best practice: follow the root rule in [AGENTS.md](../../AGENTS.md); for GPUI work, check Zed's patterns first and cite the source or any deliberate departure.
- The document engine is `crates/delu-doc` (`delu_doc`), independent of GPUI: model, format, editing engine, library, import and Markdown export. Its modules reference only each other. UI code belongs here. See docs/architecture/ARCHITECTURE.md.
- Change document structure through `editor::Core`: `checkpoint`, the Core method, then `Editor::changed()`. Add each new structural operation to the random choices in `step` in `fuzz_tests.rs`. Only blocks for which `BlockKind::nests()` is true and containers can have children; code blocks have neither styles nor inline objects.
- Keep DocxXML output stable: `crates/delu-doc/tests/fixtures/all-blocks.xml` must round-trip byte for byte.
- Colours: `Theme::*` tokens first, then `theme::craft`. A hex value only for a measured colour, citing its source (the OKLCH value from design-notes.md). Shadows: `design::shadow`.
- The design system is `crate::design` (`src/design/`, docs/ui/DESIGN_SYSTEM.md, docs/ui/COMPONENTS.md). New UI uses its components and tokens (`design::{color, chip, geo, shadow}`) and states (`selected`, `disabled`, `destructive`). Add components to the gallery (`src/gallery/`, `scripts/components.sh`).
- `unsafe` is denied crate-wide. A module that needs it (AppKit, Win32, the allocator, JNI) carries `#![allow(unsafe_code, reason = "...")]` and a `SAFETY:` comment at each block.
- `clippy.toml` denies std calls that panic in a browser (wasm32); keep shared code wasm-safe.
- Icons: Lucide pinned 0.544.0 first, drawn at 0.83 geometry scale (24 viewBox, stroke 2 before the scale — see docs/architecture/ICONS.md); otherwise draw one to the same rules (effective stroke 1.66) and mark it as project artwork in a comment at the top of the SVG. Update THIRD_PARTY.md. `cargo xtask guard no-nucleo` must pass.
- The app builds GPUI from `vendor/gpui`, a pinned snapshot plus patches. `vendor/zed` is an old snapshot kept for reading Zed's patterns; nothing builds it, so never judge what Delupad does from it. After editing it run `cargo xtask vendor save <slug>`; a failing `cargo xtask vendor check` means unrecorded changes.
- Increment `store::FORMAT` if older versions would misread a library layout change. Add `#[serde(default)]` to every new Meta field.
- Changing an existing preference default: bump `PREFS_SCHEMA` in `settings.rs` and add its step to `migrate_prefs` (a value equal to the old default at the previous schema moves to the new default). A new preference key needs no bump: a missing key takes the current default.

## Checks
- Scoped: `cargo check -p delu-pad`, `cargo clippy -p delu-pad --all-targets -- -D warnings`, `cargo xtask test-affected` (the modules a change can reach, see docs/development/testing.md), `cargo nextest run -p delu-pad <filter>`. More fuzz seeds: `FDL_FUZZ_SEEDS=2000 cargo test --release random_edits`. The full pass is `scripts/ci-local.sh` (cicd/).
- Features are all off by default: `dev-keys` (inert in the app: it enables nothing and no recipe passes it; the app never reads the dev keychain), `devtools`, `dev-proxy`, `dev-seed`, `hotpatch`, `voice` (voice capture, built but off in every shipped and dev build since 15 Dec 2026; `cargo xtask guard no-voice` keeps it out of every graph and script, and `--features voice` is a by-hand test switch only). `cargo xtask guard no-hotpatch` keeps them out of release graphs.
- The shell is zsh. Quote glob arguments such as `'--include=*.rs'`. `grep` resolves to ugrep. On macOS use `sed -i ''`.
