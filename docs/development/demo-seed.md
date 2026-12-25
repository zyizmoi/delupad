# Demo library seed

A writer's library of plain Markdown notes that exercises the library tree, the editor, links, tags, front-matter relations, the Graph, search, margin cards and the awkward file cases QA needs.

It lives in [`platforms/web/delu-demo/`](../../platforms/web/delu-demo), in six note folders (`Ideas`, `Essays`, `Reading notes`, `Projects`, `Daily`, `Inbox`) plus `Start here.md` at the root. Topic clusters (cities, drawing, sleep, friendship, a correspondence project) are subfolders, so the Graph gets named areas while the sidebar stays at six shelves. `Inbox/` holds quick captures and the file-format edge cases. A few notes are deliberately orphans with no links or tags.

`platforms/web/demo_library.py` reads that folder, checks every wikilink, heading and margin-note quote, and stages it with the annotation and graph sidecars. `platforms/web/build.sh` packs the staged folder as `libraries/delu-demo.qmdb` for every web build, where it is the default library. The desktop and Android first launch use the same seed (see Wiring).

## Which command opens which library

| Entry point | Library it opens |
|---|---|
| `just dev`, `just mac`, `just dev-release` (`scripts/mac-dev.sh`) | The demo, seeded into `target/demo-home` when missing or empty and kept as you left it otherwise. `LIB=target/dev-library` opens a scratch filler library, `RESET=1` copies the demo again, `DRY_RUN=1` prints `DELU_HOME` only |
| `just hot` (`scripts/mac-hot.sh`) | The same demo, through `scripts/lib/dev-library.sh`, with the same `LIB`, `RESET` and `DRY_RUN` |
| `just dev-demo` (`scripts/mac-demo.sh`) | The demo with its own run name: an alias for a `LIB`-less `mac-dev.sh` run |
| `just web`, `just web-release` | The page's default `libraries/delu-demo.qmdb`. `?lib=delu` opens the larger design-mockup filler library. The browser keeps its own copy after the first visit |
| `just web-demo` (`scripts/web-demo.sh`) | `delu-demo`, on 8792; `LIB=<name>` picks another bundle and `/reset` drops the browser's copy |
| `just android` | The APK's first launch unpacks `assets/demo.qmdb` into `files/Demo`; later launches keep its edits |
| `just linux` | Builds only. A fresh Linux first launch unpacks the demo into `Documents/Demo` |
| `just app` | The installed app's own library; it sets no `DELU_HOME` |

## Edge cases for QA

| File | What it exercises |
|---|---|
| `Inbox/A note from the old laptop.md` | CRLF line ends throughout, no bare LF. `.gitattributes` marks it `-text` |
| `Inbox/A note with a BOM.md` | A UTF-8 BOM before the front-matter fence; title and tags must still be read |
| `Inbox/Empty note.md` | A zero-byte note: list row, open, save, export, Graph loose note |
| `Inbox/My Post.md` | Hugo-style `title: My Post`, equal to the file stem; carries two margin notes |
| `Inbox/A post about umbrellas.md` | Hugo-style `title:` that differs from the file stem |
| `Ideas/The city at night.md` | A second differing `title:`, used by wikilinks under the file name |
| `Inbox/Working title.md` | `title:` plus a first H1: the H1 wins in `delu_md::title` |
| `Projects/The bench survey.md` | Two Markdown images in a note with a table; lazy-loaded by the web bundle |
| `Reading notes/*` | `author:` and `title:` front matter and no H1, so the graph data has another title than the file name |

`delu_md::title` reads the first H1, then front-matter `title`, then the file stem. The Graph's canvas shows a note under the name its card has, not under this title. The page title uses the full title, and an author's `title:` that the file name can hold whole is not rewritten.

The seed uses both the new relation keys (`supports`, `expands_on`, `pulls_against`, `same_question`) and the legacy read-only keys (`related`, `up`, `elaborates`, `contradicts`) on purpose, so the Graph's alias reading is exercised.

## Verification

```sh
python3 platforms/web/demo_library.py --check              # quotes, links, relations
python3 platforms/web/demo_bundle.py --verify apps/delu-pad/demo/demo.qmdb
cargo xtask links
```

`--verify` stages and packs the seed into a temporary folder and compares every file with the committed bundle (`.web/times` by path only). CI runs it as the `demo-seed` step in the local CI, so a stale bundle fails there and not in a shipped build.

## Wiring

`demo_library.py` walks the seed folder, so a new note needs no manifest. Nothing in Rust knows the note count.

The desktop and Android first launch is this seed. `platforms/web/demo_bundle.py` stages it and packs it with `bundle.py --inline-pictures` (a disk has no lazy picture fetcher) as `apps/delu-pad/demo/demo.qmdb`, with no annotation sidecars and no relations log, so a fresh install shows no made-up Delu reads.

- **Desktop.** The build embeds the bundle (`apps/delu-pad/src/welcome.rs`). On a first launch with no library it unpacks it into `Demo` in the user's Documents (`Store::demo_dir`) and opens it. A library that is there is never touched, merged into or overwritten. The library is staged in `.welcome-pending/` and checked against the bundle's `.web/seed.json` before it is published (notes and folders first, `.delu/` last), so a launch that stops halfway resumes. The `@NOW-<ms>@` markers and `.web/times` become real times at unpack, so the demo reads as written over the last months whatever the build's age. Beta builds ship no demo.
- **Android.** `scripts/android-build.sh` copies the bundle into the APK's assets, and the first launch unpacks it into `files/Demo` (`src/android.rs`, the same `welcome::seed`).

The bundle is committed, so a seed edit needs one regeneration:

```sh
python3 platforms/web/demo_bundle.py apps/delu-pad/demo/demo.qmdb
```

The mockup's larger library (`platforms/web/delu-library`, padded by `demo_filler.py`) is built as `libraries/delu.qmdb` and is reachable only as `?lib=delu`. `demo_filler.py` and `graph_variant.py` still create a `Journal` folder for those separate bundles; they are not used on this seed.

`apps/delu-pad/src/welcome.rs` tests the seed end to end in a temporary folder: every wikilink resolves, both pictures and the pins are there, an existing library stays byte-identical, a seeded Demo is never seeded again, and four launches at once leave one library. `apps/delu-pad/src/delu_graph/live_tests.rs` reads the same folders.
