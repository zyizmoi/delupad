# Delu Pad app: working rules

Read [CONSTITUTION.md](../CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

The root `CLAUDE.md` (one level up) is authoritative; read it and `docs/BRIEF.md` first. This file only adds rules for the GPUI app in `app/`, a fork of Delu Pad (see DELU.md and UPSTREAM.md). Keep AGENTS.md and CLAUDE.md identical whenever you edit either file.

## Product principles

- AI is mocked by default. Live calls go only through the dev keychain (`scripts/keys.sh`), with spend caps, and only when the owner runs them or asks. There are no env variables and no key files, and the AI never writes the user's text (root rules).
- Visual tokens come from `design/design-notes.md`. On visual details the design wins over the code: `design/mockup*.html`, `design/design-notes.md` and `DESIGN.md` are the reference, and a mismatch in the implementation or its `Theme` tokens is a bug in the code.
- Visual checks: only the web build, viewed through the Orca CLI built-in browser. On macOS only check that the native build compiles (`cd app && cargo build`). The native app may be launched only by the perf probes (`cicd/perf.yaml`, `tools/perf/idle_probe.py`), against a temporary `DELU_HOME`, killing only their own pid.

## Code

- **Formatting.** Run `cargo fmt` only on new Delu files (for example `src/delu.rs` and files you add). Do not reformat upstream Delu Pad files; match the compact style and comment density of the surrounding code and keep merge diffs small.
- **The document engine lives in `crates/core` (`fdl_core`) and is independent of GPUI.** Keep the model, format, editing engine, library, import and Markdown export there. Core modules may reference only other core modules. UI code belongs in the root crate. See docs/ARCHITECTURE.md.
- **Change document structure through `editor::Core`.** Call `checkpoint`, invoke the Core method, then call `Editor::changed()`. Add each new structural operation to the random choices in `step` in `fuzz_tests.rs`.
- Only blocks for which `BlockKind::nests()` is true and containers (quotes, callouts, column groups and columns) can have children. Code blocks contain neither styles nor inline objects.
- **Keep DocxXML output stable.** After reader or writer changes, `crates/core/tests/fixtures/all-blocks.xml` must still round-trip byte for byte.
- Use `Theme::*` semantic colour tokens first, then the `theme::craft` scale. Use a hex value only for a measured colour and cite its source (for Delu, the OKLCH value from design-notes.md). Use `design::shadow` for shadows and `ui::popover` / `ui::menu_row` for legacy menus.
- The design system is `crate::design` (`src/design/`, docs/design/DESIGN_SYSTEM.md, docs/design/COMPONENTS.md). New and migrated UI uses its components (`Button`, `Popover`, `MenuItem`, `Field`, `Switch`, `Dialog`...) and tokens (`design::{color, chip, geo, shadow}`), not `Theme` / `craft` directly; express states with `selected`, `disabled`, `destructive` rather than restyling hover. Add new components to the component gallery panel (`src/gallery/`, `scripts/components.sh`).
- `clippy.toml` denies std calls that panic in a browser (wasm32); keep core and shared code wasm-safe.
- Icons: look in Nucleo UI Outline 18 first; otherwise draw one and mark it as project artwork in a comment at the top of the SVG. Update THIRD_PARTY.md when adding or removing icons.
- The vendored Zed tree is a pinned upstream snapshot plus patches. After editing it, run the `save` command in `tools/vendor-sync` to record the patch and update vendor/PATCHES.md. A failed `check` indicates unrecorded changes.
- Increment `store::FORMAT` if older versions would misread a library layout change. Add `#[serde(default)]` to all new Meta fields.

## Protect user data

- Never touch real note libraries in `~/Documents` or anywhere else: do not commit, delete or modify their files, and do not run the app against them. Scripts refuse any library path outside `app/target`, the repo and `$TMPDIR`.
- Tests always use a temporary library with `DELU_HOME` set to its path.
- Leave other applications' processes and data alone. When terminating a process, match only one you started from this repository.
- Do not launch the native app except through the perf probes (temporary `DELU_HOME`, kill only their own pid), and do not use the `open` command.

## Before committing

```sh
scripts/check.sh        # release tests and clippy on all targets with zero warnings
```

After changes to the editing engine, run more random seeds with `FDL_FUZZ_SEEDS=2000 cargo test --release random_edits`. Commit with Conventional Commits, as in the root CLAUDE.md.

## Environment

- The shell is zsh. Quote glob arguments such as `'--include=*.rs'`.
- `grep` resolves to ugrep. On macOS use `sed -i ''`. The `timeout` command is unavailable.
