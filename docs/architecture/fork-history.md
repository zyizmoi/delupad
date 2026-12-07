# Fork history

Delu Pad's desktop app began as a fork of [Quiet.md](https://github.com/s1dashu/quiet-md) by s1dashu (MIT), imported with git subtree (squashed) at upstream commit `3b1f4a33`. Quiet's licence and copyright are in [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md), and the third-party list is [THIRD_PARTY.md](../../THIRD_PARTY.md). The licence does not cover the name "Quiet" or its icon. We own the code now: it is not merged from upstream and departs from upstream conventions freely.

## Names

Delu Pad is the only name a user or developer sees. The app package and binary are `delu-pad` (lib `delu_pad`), the command line is `delu` (crate `delu_cli`), the test and dev environment variable is `DELU_HOME`, and a dev run shows as "Delu Pad Dev" (`scripts/dev-bundle.sh` wraps the debug binary in `target/dev/Delu Pad Dev.app`). The library's hidden store folder is `.delu/library/`; libraries made by pre-rename dev builds are no longer migrated. `cargo xtask guard brand` fails when the old name returns outside our own docs. Only the README credit, `THIRD_PARTY_NOTICES.md`, `THIRD_PARTY.md` and our docs name the upstream project.

## What the fork changed

- **Telemetry removed.** `src/usage.rs` (app) and `apps/delu-cli/src/usage.rs` never count or send anything.
- **Updates hard-disabled.** `update::NETWORK_ENABLED = false`: no update check, no policy poll, no downloads. Nothing touches the network at startup. The update settings rows and the About update row are removed from the UI.
- **Markdown-only.** `src/delu.rs` flag (`XML_DOCS`, false) hides New document (.xml) and Import DocxXML; every new document is a Markdown file. The code stays compiled for now. Existing .xml files are still opened if present. The databases (.sqlite tables) were removed outright (feat!: remove databases). Boards (.excalidraw) were removed outright afterwards.
- **Rebrand.** User-visible "Quiet" is now "Delu Pad" (window title, menus, About, settings text, all locale tables), default library folder "Delu Notes", macOS bundle id `app.delu.pad` (scripts/release.sh), placeholder icon (pear-yellow rounded square with a dark "d", generated into assets/branding/). The CLI is `delu`, the data folder is `.delu/`, and Quiet's icon art and marketing site are removed.
- **Licence.** `THIRD_PARTY_NOTICES.md` keeps Quiet's MIT text verbatim; credited in `THIRD_PARTY.md`; upstream commit above.

## Known gaps

- Port 8787 can be taken by another dev server (wrangler), so `scripts/web-dev.sh` defaults to 8791; override with `PORT=<n>`.
- The translated READMEs were removed: Delu Pad launches English-only. `skills/` and `packaging/` keep Quiet's names. The README is rewritten and English-only.
- The first native build needs Xcode's Metal toolchain (about 840 MB download).

## Upstream performance work

Before the fork was renamed, Quiet's own issue `#497` (idle CPU and memory on desktop) was evaluated on Quiet v0.2.0 on an Apple M5 Pro; the full tables are in the git history (`docs/performance/idle-497.md` before this page). What still matters:

- Idle on v0.2.0, visible, one window: 0.17 to 0.31 % CPU and 148.9 to 156.3 MiB physical footprint with 2,001 notes or a 3,000-paragraph note. This is the baseline behind the 150 MB budget in [CONSTITUTION.md](../../CONSTITUTION.md).
- Cause of the idle cost: every open workspace polled the whole library tree every two seconds (`Store::shape_at` into `layout::scan`). The fix keeps the last shape and the Unix metadata of visited directories, and rescans only when a stamp changes (at least once a minute regardless). On 15,001 notes in 300 folders: a full scan takes 10 to 15 ms, an unchanged poll 0.26 to 0.30 ms. One window idle fell from about 1.0 % to 0.2 % CPU.
- A second cost: sidebar row springs integrated in absolute y stopped moving past about 50,000 pt (row 1,700) because `f32` steps got too small, never settled, and asked for a frame on every vsync. Springs now integrate relative to their target. With 15,000 notes open, a note added from outside went from 28.8 % to 0.11 % CPU.
- The folder page's list view built every row on every frame; it now draws only the rows in view (`uniform_list`): 444 to 479 ms per frame fell to 1.7 to 4.3 ms with 15,000 notes.
- Reproduce with `tools/perf/idle_probe.py` (scenes `short`, `large`, `long`, `photo`, `stress`, `multi`, `burst`) and the `add_folder_bench` example on a temporary library; editing frames with `tools/perf/edit_probe.py`. Open item from that work: two visible windows sometimes rose to 15 to 28 % CPU for tens of seconds with nothing changing on disk.
