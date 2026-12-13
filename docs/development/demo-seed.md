# Demo library seed

The content seed for the owner's test builds: a writer's library of **152 plain Markdown notes** that exercises
the library tree, the editor, links, tags, front-matter relations, the Graph, search, margin cards and the awkward
file cases QA keeps asking for.

It lives in [`platforms/web/delu-demo/`](../../platforms/web/delu-demo). `platforms/web/demo_library.py` reads that
folder, checks every wikilink, heading and margin-note quote, and stages it with the annotation and graph sidecars.
`platforms/web/build.sh` then packs the staged folder as `libraries/delu-demo.qmdb` for every web build, and it is
the page's default library (no `?lib=` in the address); `scripts/web-demo.sh` serves it on 8792 and the Mac dev recipes
(`just dev`, `just mac`, `just dev-release`, `just hot` and `just dev-demo`) copy it into `target/demo-home` for the
native app. `?lib=delu-demo` opens it explicitly, and `just web-demo` / `just dev-demo` work as before. It is also the
first-launch library of the desktop and Android builds (`apps/delu-pad/demo/demo.qmdb`, packed by
`platforms/web/demo_bundle.py`; see Wiring below).

Last update: 7 December 2026.

## Which dev command opens which library

Every dev entry point opens this seed. The one scratch path is `LIB=target/dev-library` for the native dev scripts:

| Entry point | Library it opens |
|---|---|
| `just dev`, `just mac`, `just dev-release` (`scripts/mac-dev.sh`) | The demo, seeded into `target/demo-home/Umbrella Notes` when missing or empty, kept as you left it otherwise. `LIB=target/dev-library` opens the scratch filler (`platforms/web/delu-library` plus `demo_filler.py`), `RESET=1` copies the demo again, `DRY_RUN=1` prints `DELU_HOME` only |
| `just hot` (`scripts/mac-hot.sh`) | The same demo, with the same `LIB`, `RESET` and `DRY_RUN` handling, through the shared `scripts/lib/dev-library.sh` |
| `just dev-demo` (`scripts/mac-demo.sh`) | The demo with its own `RUN_NAME` (pid file and log): an alias for a `LIB`-less `mac-dev.sh` run |
| `just web`, `just web-ai`, `just web-release` (`scripts/web-dev.sh` → `platforms/web/build.sh`) | The page's default `libraries/delu-demo.qmdb` (no `?lib=`); `?lib=delu` opens the 412-note mockup filler. The browser keeps its own copy of the library after the first visit |
| `just web-demo` (`scripts/web-demo.sh`) | `delu-demo`, set as `window.DELU_LIBRARY`; `LIB=<name>` picks another bundle and `/reset` drops the browser's copy |
| `just android` (`scripts/android-dev.sh`) | The APK's first launch unpacks `assets/demo.qmdb` into `files/Demo` (`src/android.rs`); later launches keep its edits |
| `just linux`, `just linux-personal` (builds only) | No library at build time. A fresh Linux first launch unpacks the demo into `Documents/Demo` |
| `just app` (`scripts/mac-app.sh`) | The installed app's own library: it sets no `DELU_HOME` |

## Inventory

The library has exactly six note folders. The old topic clusters are subfolders of them, so the Graph still gets
named areas (it reads the last folder in a path) while the sidebar stays at six shelves. `Start here.md` stays at
the root; the two loose root captures moved to `Inbox/`. `.assets/`, `.delu/` and `.web/` are hidden support
folders, not note folders.

| Folder | Notes | What is in it |
|---|---:|---|
| `Ideas/` | 59 | Short notes, many links. Includes `Ideas/Cities` (11), `Ideas/Drawing` (11), `Ideas/Sleep` (10) and `Ideas/Ines` (9) |
| `Essays/` | 14 | Long pieces, headings, quotes; the argument layer |
| `Reading notes/` | 16 | Books and papers, with `author:` and `title:` front matter on the nine newest |
| `Projects/` | 20 | Work in progress. Includes `Projects/Snailbox` (10): one correspondent, delay, paper |
| `Daily/` | 24 | Dated entries, `2026-08-17` to `2026-12-04`; the old `Journal/` renamed |
| `Inbox/` | 18 | Quick captures, the loose notes, and every file-format edge case. Includes `Inbox/Odds and ends` (3) |
| root | 1 | `Start here.md`; the welcome note |
| **Total** | **152** | 171,809 bytes of Markdown; two PNGs under `.assets/` |

The ten content clusters are City, Drawing, Sleep, Friendship, Snailbox, Reading, Essays, Ideas, Projects and
Daily. `Inbox` and `Odds and ends` are the loose edges on purpose.

## Links by kind

Occurrences, then distinct source→target pairs where the kind can repeat a pair (counted after resolution):

| Kind | Written | Distinct pairs | Notes |
|---|---:|---:|---|
| Wikilinks `[[…]]` | 637 | 601 | Includes aliases and heading links; no image embeds |
| Markdown note links `[…](note.md)` | 9 | 9 | File-relative, e.g. `../Projects/The%20bench%20survey.md` |
| Markdown image links `![](…)` | 2 | 2 | `../.assets/harbour-bench.png` and `../.assets/bench-counts.png` |
| Front-matter relations | 49 | 48 | Eight keys; see the breakdown below |
| Tags (front matter and inline) | 277 | 277 note→tag pairs | 45 distinct tags |
| **Graph pairs** | — | **608 note↔note + 277 note→tag = 885** | The 608 note pairs include overlaps between kinds |

Front-matter relation breakdown: `supports` 16, `related` 13, `expands_on` 8, `same_question` 4, `up` 4,
`elaborates` 2, `pulls_against` 1, `contradicts` 1. Both tension keys are used, and both name a real
disagreement: `Essays/The beginner's bill` has a legacy `contradicts` against `Essays/Talent is a rumour`, and
`Ideas/Ines/A question I did not ask` has `pulls_against` against `Essays/Friendship is mostly logistics`. The
legacy read-only keys (`related`, `up`, `elaborates`, `contradicts`) are used on purpose, so the Graph's alias
reading is exercised.

The most used tags are `cities` 31, `daily` 24, `reading` 21, `drawing` 20, `sleep` 18, `friendship` 15,
`snailbox` 15, `walking` 13, `projects` 13, `attention` 9, `ideas` 9.

## Clusters

Content clusters are still the subfolders and the subject groups. Inbound and outbound count resolved note-to-note
pairs, including wikilinks, Markdown links and front-matter relations.

| Content cluster | Where it lives | Notes | Inbound | Outbound | Tags | Loose |
|---|---|---:|---:|---:|---:|---:|
| Cities | `Ideas/Cities` | 11 | 80 | 39 | 26 | 0 |
| Drawing | `Ideas/Drawing` | 11 | 66 | 38 | 22 | 0 |
| Sleep | `Ideas/Sleep` | 10 | 37 | 26 | 18 | 0 |
| Ines / friendship | `Ideas/Ines` | 9 | 45 | 36 | 19 | 0 |
| Snailbox | `Projects/Snailbox` | 10 | 59 | 30 | 20 | 0 |
| Reading notes | `Reading notes` | 16 | 49 | 68 | 40 | 0 |
| Essays | `Essays` | 14 | 103 | 86 | 35 | 0 |
| Ideas | `Ideas` (root) | 18 | 74 | 85 | 36 | 0 |
| Projects | `Projects` (root) | 10 | 55 | 75 | 23 | 0 |
| Daily | `Daily` | 24 | 24 | 84 | 24 | 0 |
| Inbox | `Inbox` (root) | 15 | 16 | 24 | 14 | 5 |
| Odds and ends | `Inbox/Odds and ends` | 3 | 0 | 0 | 0 | 3 |
| Welcome | root | 1 | 0 | 17 | 0 | 0 |

**Hubs** (inbound pairs): `Ideas/Cities/The bench test` 25, `Projects/Snailbox/Snailbox, the idea` 21,
`Ideas/Drawing/Learning to draw at thirty-four` 18, `Ideas/Cities/Night walk, Harbour Street` 16,
`Ideas/Ines/Ines` 14, `Essays/What the walk is for` 13, `Ideas/Cities/A square that empties` 12,
`Essays/Slowness is a feature` 11, `Essays/Reading as a form of walking` 11, `Projects/The bench survey` 10.

**Deliberate bridges**: `Start here` (8 other content clusters), `Essays/What I mean when I say slow` (8),
`Projects/Drawing every day for a year` (6), `Projects/Teach a drawing class` (5), `Projects/Open questions,
winter` (5), `Projects/The bench survey` (4), `Essays/Reading as a form of walking` (4) and
`Ideas/Attention is a budget` (4). Another 45 notes touch three or more clusters, which is the density of a
152-note library; these eight are the ones written to bridge.

**Orphans** (no links, no tags, so they appear in the Graph's loose list): `Inbox/Empty note`, `Inbox/Fix the
kitchen light`, `Inbox/Ferry timetable, winter`, `Inbox/Recipe, rough`, `Inbox/The last page`,
`Inbox/Odds and ends/Boiler pressure`, `Inbox/Odds and ends/Names for a cat` and `Inbox/Odds and ends/Sourdough,
attempt four`. All eight are deliberate, as the owner asked.

## Annotations and ids

The annotation fixture now covers the moved clusters as well as the original notes: **27 margin notes**, and
**37 notes carry ids** (25 pre-existing plus 12 new ones for the new cards). The 13 new entries span every
top-level folder:

| Folder | Notes and kinds |
|---|---|
| `Ideas` | `Cities/A square that empties` counterpoint, `Cities/The bench that moved` assumption, `Drawing/Edges, not outlines` steelman, `Sleep/The two-hour rule` question, `Ines/A question I did not ask` counterpoint |
| `Projects` | `Snailbox/The paper question` counterpoint, `The bench survey` evidence gap, `A slower website` assumption |
| `Reading notes` | `Dillard — The Writing Life` counterpoint |
| `Daily` | `2026-11-14` question |
| `Inbox` | `My Post` highlight (yours) and counterpoint |
| `Essays` | `What I mean when I say slow` counterpoint |

The existing 14 margin notes still cover the original essays, sleep, Snailbox and Ines notes. All quotes were
checked against their note (exactly once, inside one paragraph); the annotation anchors are generated by
`demo_library.py` as before. Ids are added only to notes that carry margin notes, matching the existing fixture;
the other new notes get an id when they are first annotated.

## Edge cases for QA

| File | Bytes | What it exercises |
|---|---:|---|
| `Inbox/A note from the old laptop.md` | 598 | CRLF throughout: 10 CRLF line ends, no bare LF. `.gitattributes` marks it `-text` |
| `Inbox/A note with a BOM.md` | 643 | UTF-8 BOM before the front-matter fence; title and tags must still be read |
| `Inbox/Empty note.md` | 0 | Zero-byte note: list row, open, save, export, Graph loose note |
| `Inbox/My Post.md` | 869 | Hugo-style `title: My Post`, which matches the file stem exactly; carries two margin notes |
| `Inbox/A post about umbrellas.md` | 821 | Hugo-style `title: The umbrella, again`, which differs from the stem |
| `Ideas/The city at night.md` | 734 | Second differing `title:` (`The city after dark`), used by wikilinks under the file name |
| `Inbox/Working title.md` | 778 | `title: A working title` plus `# The working title`; a first H1 wins in `delu_md::title` |
| `Essays/What I mean when I say slow.md` | 5,523 | The long note: six headings, a block quote, many links, one margin note |
| `Projects/The bench survey.md` | 2,076 | Two Markdown images in a table-bearing note; both are lazy-loaded by the web bundle |
| `Reading notes/*` (nine new) | 1.4–1.8 KB each | `author:` and `title:` front matter, no H1, so the graph title comes from `title:` |

The title stack is exercised deliberately: `delu_md::title` reads first H1, then front-matter `title`, then the file
stem; the page title uses Delu's `full_title` (an author `title:` the name can hold whole is not rewritten). The
four Inbox files and `Ideas/The city at night` cover match, mismatch and H1-wins.

## Verification

Run the seed's own checker:

```sh
python3 platforms/web/demo_library.py --check
# demo_library: 152 notes, 27 margin notes, 5 proposals: all quotes and links match
cargo xtask links
# links: 581 relative links all resolve
```

For a full staging and packing smoke test, without a Rust or web build:

```sh
python3 platforms/web/demo_library.py /tmp/demo-seed-stage
python3 platforms/web/bundle.py /tmp/demo-seed-stage /tmp/demo-seed.qmdb
# 175 files, 2 pictures in /tmp/demo-seed; QMZ1 bundle, 0.08 MB packed
python3 platforms/web/demo_bundle.py --verify apps/delu-pad/demo/demo.qmdb
# apps/delu-pad/demo/demo.qmdb: 179 files match the seed
```

Checked on 5 December 2026: all 637 wikilinks resolve (including heading links), all 9 Markdown note links resolve
as file-relative paths, all 49 relation values resolve, both image paths exist, the two edge-case files keep
their bytes, and the staged bundle lists both pictures in `.web/lazy`. `cargo xtask links` passes too.

The Rust side was checked on the same day through the build queue: `just clippy-app` passed, and
`just test -p delu-pad --bin delu-pad delu_graph::` passed 89 tests with 2 ignored benchmarks (623 filtered
out), including all seven live tests and the demo-area layout test. No web build was run.

## Wiring

**Loading `?lib=delu-demo` is already a data change only.** `demo_library.py` walks the seed directory, so new files
need no manifest or file list; `build.sh` already bundles that staged folder for the quick web builds. Nothing in
Rust knows the note count.

**The first launch of the native desktop and Android builds is this seed.** `platforms/web/demo_bundle.py` stages
it and packs it with `bundle.py --inline-pictures` (a disk has no lazy picture fetcher) as
`apps/delu-pad/demo/demo.qmdb`:

- **Desktop.** The build embeds that bundle (`apps/delu-pad/src/welcome.rs`, `include_bytes!`). On a first launch
  with no library it unpacks it into a library of its own, `Demo` in the user's Documents (`Store::demo_dir`,
  chosen in `src/main.rs`), and opens it. A library that is there is never touched, merged into or overwritten; two
  launches at once seed it in turn; one that stops halfway resumes, because the library is staged in
  `.welcome-pending/` and checked against the bundle's `.web/seed.json` before it is published (notes and folders
  first, `.delu/` last). The `@NOW-<ms>@` markers and `.web/times` become real at unpack, so the demo reads as
  written over the last months whatever the build's age.
- **Android.** `scripts/android-build.sh` copies the same file into the APK's assets (`assets/demo.qmdb`) and the
  first launch unpacks it into `files/Demo` (`src/android.rs`, the same `welcome::seed`). The old
  `assets/delu.qmdb` (the raw `platforms/web/delu-library`) is gone.

The bundle is committed, so a seed edit needs one regeneration:

```sh
python3 platforms/web/demo_bundle.py apps/delu-pad/demo/demo.qmdb
python3 platforms/web/demo_bundle.py --verify apps/delu-pad/demo/demo.qmdb
```

`--verify` stages and packs into a temporary folder and compares every file with the committed bundle
(`.web/times` by path only: its ages are relative to the day it was packed). CI runs it as the `demo-seed` step in
`cicd/ci.yaml`, so a stale bundle fails there, not in a shipped build.

The **web** default (no `?lib=`) is this Demo library too: `platforms/web/build.sh` packs it as
`libraries/delu-demo.qmdb`. The mockup's 412-file library is built from `platforms/web/delu-library` padded by
`platforms/web/demo_filler.py` as `libraries/delu.qmdb`, because those counts are the design mockup's
(`design/mockup.html`); it stays reachable only as `?lib=delu`.

`platforms/web/demo_filler.py` and `platforms/web/graph_variant.py` still create a `Journal` for the separate
`delu-library` and `delu-graph` bundles: those bundles match the mockup. They are not used on this seed.

### Rust tests

`apps/delu-pad/src/welcome.rs` covers the seed end to end in a temporary folder: 152 notes with every wikilink
resolving, the six folders, both pictures and the pins (the shipped bundle carries no annotation
sidecars and no relations log: `demo_bundle.py` stages with `--no-delu`, so a fresh install shows
no made-up Delu reads; the annotated staging above is what the dev demo commands serve); an
existing library left byte-identical; a seeded Demo never seeded again; four launches at once leaving one library;
and the Graph's density (it prints the numbers).

Measured on 5 December 2026 on a seeded temporary library, through `delu_graph::build_graph` (the app's pipeline):
**152 notes, 643 note↔note edges** (593 links to, 1 embed, and the 49 frontmatter relations: 17 related,
16 supports, 10 expands on, 4 same question, 2 pulls against), **277 note→tag edges**, 524 distinct note pairs
(counted unordered, where the table above counts directed ones), and 47 notes citing a `Reading notes` source.
Links resolve through `delu_core::LinkIndex`, the app's link index, so all nine file-relative Markdown note links
(`[…](../…)`) are edges (before the shared resolver the Graph missed eight of them: 585 links to, 521 pairs).
`delu_md::links` carries note links only, so the two Markdown image links are links in neither place.

### Rust live tests

`apps/delu-pad/src/delu_graph/live_tests.rs` now reads the six-folder seed:
`Projects/Snailbox/Snailbox, the case against.md`, its renamed path, and
`Inbox/Odds and ends/Talent is a rumour.md`. `folder_id(cx, &ws, "Odds and ends")` still finds the subfolder by
title. The other `Journal` strings under `apps/` and `crates/` are local test fixtures, not this seed.

The live tests run in CI: `cicd/ci.yaml`'s `app-test` runs `cargo test -p delu-pad --locked`, which includes the
whole bin suite. They can also be run on demand with
`just test -p delu-pad --bin delu-pad delu_graph::live_tests`.

## Open questions for the owner

1. **Mockup parity library.** The web default (no `?lib=`) is now this seed; `delu-library` + `demo_filler.py`
   remains only as `?lib=delu` for the mockup's 412-file counts. Say if that parity bundle should stay in release
   builds or move to quick builds only.
2. **Reading-note titles.** Nine reading notes carry `author:`/`title:`; the seven older ones keep their
   author–title file names and no `title:` key. Say if the old seven should be made consistent; that changes their
   Graph labels but not their files' display titles.
3. **Images.** The two PNGs are deliberately simple line art and a bar chart, generated for the seed, not
   photographs. Replace them before a public showcase if the library is reused there.
4. **Mirror budget.** The seed is 171,809 bytes of Markdown; `MIRROR_BYTES` in
   `apps/delu-pad/src/delu_reader/glue.rs` is 200,000 bytes. Growing the seed much further will start truncating
   earlier-note retrieval on the web demo.
