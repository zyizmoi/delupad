# Demo library seed

The content seed for the owner's test builds: a writer's library of **152 plain Markdown notes** that exercises
the library tree, the editor, links, tags, front-matter relations, the Graph, search and the awkward file cases QA
keeps asking for.

It lives in [`platforms/web/delu-demo/`](../../platforms/web/delu-demo). `platforms/web/demo_library.py` reads that
folder, checks every wikilink, heading and margin-note quote, and stages it with the annotation and graph sidecars.
`platforms/web/build.sh` then packs the staged folder as `libraries/delu-demo.qmdb` for the quick web builds;
`scripts/web-demo.sh` serves it on 8792 and `scripts/mac-demo.sh` copies it into `target/demo-home` for the native
demo. Open it as `?lib=delu-demo`, or run `just web-demo` / `just dev-demo`.

Last update: 5 December 2026.

## Inventory

| Top-level folder | Notes | Role |
|---|---:|---|
| `Ideas/` | 18 | Short notes, many links; the bridge layer between clusters |
| `Essays/` | 14 | Long pieces, headings, quotes; the argument layer |
| `Reading notes/` | 16 | Books and papers, with `author:` and `title:` front matter on the nine newest |
| `Projects/` | 10 | Work in progress: the bench survey, Snailbox, the walk book, the zine, the class |
| `Daily/` | 24 | Dated entries, `2026-08-17` to `2026-12-04`; the old `Journal/` renamed |
| `Inbox/` | 13 | Quick captures, the loose notes, and every file-format edge case |
| `Cities/` | 11 | The city cluster: benches, streets, parking, shops |
| `Drawing/` | 11 | The drawing cluster: practice, hands, edges, the class |
| `Sleep/` | 10 | The sleep cluster: the committee, logs, the two-hour rule |
| `Ines/` | 9 | The friendship-in-Lisbon cluster |
| `Snailbox/` | 10 | The product cluster: one correspondent, delay, paper |
| `Odds and ends/` | 3 | Deliberately loose household notes |
| root | 3 | `Start here.md`, `A thought about umbrellas.md`, `Jotted on the walk.md` |
| **Total** | **152** | 171,419 bytes of Markdown; two PNGs under `assets/` |

The requested six folders are all present. The five existing topic folders (`Cities`, `Drawing`, `Sleep`, `Ines`,
`Snailbox`) were kept as clusters because the Graph names areas from folders and from hubs; folding them into the
six would make every area "Ideas" or "Essays". `Odds and ends` is the loose household cluster.

## Links by kind

Occurrences, then distinct source→target pairs where the kind can repeat a pair (counted after resolution):

| Kind | Written | Distinct pairs | Notes |
|---|---:|---:|---|
| Wikilinks `[[…]]` | 637 | 601 | Includes aliases and heading links; no image embeds |
| Markdown note links `[…](note.md)` | 9 | 9 | Library-relative, e.g. `Projects/The%20bench%20survey.md` |
| Markdown image links `![](…)` | 2 | 2 | `../assets/harbour-bench.png` and `../assets/bench-counts.png` |
| Front-matter relations | 49 | 48 | Eight keys; see the breakdown below |
| Tags (front matter and inline) | 277 | 277 note→tag pairs | 45 distinct tags |
| **Graph pairs** | — | **608 note↔note + 277 note→tag = 885** | The 608 note pairs include overlaps between kinds |

Front-matter relation breakdown: `supports` 16, `related` 13, `expands_on` 8, `same_question` 4, `up` 4,
`elaborates` 2, `pulls_against` 1, `contradicts` 1. Both tension keys are used, and both name a real
disagreement: `Essays/The beginner's bill` has a legacy `contradicts` against `Essays/Talent is a rumour`, and
`Ines/A question I did not ask` has `pulls_against` against `Essays/Friendship is mostly logistics`. The
legacy read-only keys (`related`, `up`, `elaborates`, `contradicts`) are used on purpose, so the Graph's alias
reading is exercised.

The most used tags are `cities` 31, `daily` 24, `reading` 21, `drawing` 20, `sleep` 18, `friendship` 15,
`snailbox` 15, `walking` 13, `projects` 13, `attention` 9, `ideas` 9.

## Clusters

Folders are the first-order clusters; inbound and outbound count resolved note-to-note pairs, including wikilinks,
Markdown links and front-matter relations.

| Folder | Notes | Inbound | Outbound | Tags | Loose |
|---|---:|---:|---:|---:|---:|
| `Cities` | 11 | 80 | 39 | 26 | 0 |
| `Drawing` | 11 | 66 | 38 | 22 | 0 |
| `Sleep` | 10 | 37 | 26 | 18 | 0 |
| `Ines` | 9 | 45 | 36 | 19 | 0 |
| `Snailbox` | 10 | 59 | 30 | 20 | 0 |
| `Reading notes` | 16 | 49 | 68 | 40 | 0 |
| `Essays` | 14 | 103 | 86 | 35 | 0 |
| `Ideas` | 18 | 74 | 85 | 36 | 0 |
| `Projects` | 10 | 55 | 75 | 23 | 0 |
| `Daily` | 24 | 24 | 84 | 24 | 0 |
| `Inbox` | 13 | 9 | 24 | 14 | 5 |
| `Odds and ends` | 3 | 0 | 0 | 0 | 3 |
| root | 3 | 7 | 17 | 0 | 0 |

Ten clusters plus loose notes: the ten are City, Drawing, Sleep, Friendship, Snailbox, Reading, Essays, Ideas,
Projects and Daily. `Inbox` and `Odds and ends` are the loose edges on purpose.

**Hubs** (inbound pairs): `Cities/The bench test` 25, `Snailbox/Snailbox, the idea` 21,
`Drawing/Learning to draw at thirty-four` 18, `Cities/Night walk, Harbour Street` 16, `Ines/Ines` 14,
`Essays/What the walk is for` 13, `Cities/A square that empties` 12, `Essays/Slowness is a feature` 11,
`Essays/Reading as a form of walking` 11, `Projects/The bench survey` 10.

**Deliberate bridges**: `Start here` (7 other folders), `Essays/What I mean when I say slow` (8), `Projects/Open
questions, winter` (5), `Projects/The bench survey` (4), `Ideas/Attention is a budget` (4),
`Essays/Reading as a form of walking` (4) and `Projects/Teach a drawing class` (5). Another 46 notes touch
three or more other folders, which is the density a 152-note library has; these seven are the ones written to do it.

**Orphans** (no links, no tags, so they appear in the Graph's loose list): `Inbox/Empty note`, `Inbox/Fix the kitchen
light`, `Inbox/Ferry timetable, winter`, `Inbox/Recipe, rough`, `Inbox/The last page`, `Odds and ends/Boiler
pressure`, `Odds and ends/Names for a cat`, `Odds and ends/Sourdough, attempt four`. Eight is a handful; drop the
three Odds notes if a smaller loose list is wanted.

## Edge cases for QA

| File | Bytes | What it exercises |
|---|---:|---|
| `Inbox/A note from the old laptop.md` | 598 | CRLF throughout: 10 CRLF line ends, no bare LF. `.gitattributes` marks it `-text` |
| `Inbox/A note with a BOM.md` | 643 | UTF-8 BOM before the front-matter fence; title and tags must still be read |
| `Inbox/Empty note.md` | 0 | Zero-byte note: list row, open, save, export, Graph loose note |
| `Inbox/My Post.md` | 838 | Hugo-style `title: My Post`, which matches the file stem exactly |
| `Inbox/A post about umbrellas.md` | 821 | Hugo-style `title: The umbrella, again`, which differs from the stem |
| `Ideas/The city at night.md` | 734 | Second differing `title:` (`The city after dark`), used by wikilinks under the file name |
| `Inbox/Working title.md` | 778 | `title: A working title` plus `# The working title`; a first H1 wins in `delu_md::title` |
| `Essays/What I mean when I say slow.md` | 5,492 | The long note: six headings, a block quote, many links |
| `Projects/The bench survey.md` | 2,039 | Two Markdown images in a table-bearing note; both are lazy-loaded by the web bundle |
| `Reading notes/*` (nine new) | 1.4–1.8 KB each | `author:` and `title:` front matter, no H1, so the graph title comes from `title:` |

The title stack is exercised deliberately: `delu_md::title` reads first H1, then front-matter `title`, then the file
stem; the page title uses Delu's `full_title` (an author `title:` the name can hold whole is not rewritten). The
four Inbox files and `Ideas/The city at night` cover match, mismatch and H1-wins.

## Verification

Run the seed's own checker:

```sh
python3 platforms/web/demo_library.py --check
# demo_library: 152 notes, 14 margin notes, 5 proposals: all quotes and links match
```

For a full staging and packing smoke test, without a Rust or web build:

```sh
python3 platforms/web/demo_library.py /tmp/demo-seed-stage
python3 platforms/web/bundle.py /tmp/demo-seed-stage /tmp/demo-seed.qmdb
# 163 files, 2 pictures in /tmp/demo-seed; QMZ1 bundle, 0.07 MB packed
```

Checked on 5 December 2026: all 637 wikilinks resolve (including heading links), all 9 Markdown note links resolve
as library-relative paths, all 49 relation values resolve, both image paths exist, the two edge-case files keep
their bytes, and the staged bundle lists both pictures in `.web/lazy`. No `cargo` or web build was run, as this
work is content only.

## Wiring

**Loading `?lib=delu-demo` is already a data change only.** `demo_library.py` walks the seed directory, so new files
need no manifest or file list; `build.sh` already bundles that staged folder for the quick web builds. Nothing in
Rust knows the note count.

**The first-launch "Demo" library is not wired here.** Today the default web/Android `delu` bundle is
`platforms/web/delu-library` padded to 412 files by `platforms/web/demo_filler.py`. To make this seed the first-launch
Demo library, a later dev worker can either:

1. bundle this staged folder as `libraries/delu.qmdb` in `platforms/web/build.sh`, replacing the
   `delu-library` + `demo_filler.py` step, and let the existing `delu` name carry through the web entry and the
   Android `assets/delu.qmdb` seed (`apps/delu-pad/src/bundle.rs`, `src/android.rs`): a build/data change, no Rust;
   or
2. add a new bundle name and point the web default and the Android first-launch seed at it: a Rust change in
   `apps/delu-pad/src/web.rs` and the Android seed path.

If the seed replaces `delu`, `demo_filler.py` must stop adding its filler notes (Essays 3, Reading notes 31,
Life admin 10, Archive 138, Journal 205), or they will sit on top of this library and take it back to 412 files.

The margin notes, tensions, proposals and pins still refer to the existing curated notes by id. The 93 new notes
have no `id:` and no sidecars, so Delu has not read them; add `MARGIN` entries in `demo_library.py` (data) if the
first-launch demo should show annotations in the new clusters too.

## Open questions for the owner

1. **Folder shape.** The six requested folders exist, but the five topic folders remain beside them. Keep both (best
   for Graph areas), or make the six top-level the only shelf and move the topic notes into `Ideas/`/`Projects/`
   subfolders? The latter also means updating the path constants in `demo_library.py` (`ESSAY`, `LIVELY`, `SLEEP`,
   `LIE_IN`, `TALENT`, `SEE_BETTER`, `SLOW`, `CALL`, `RULES`, `EIGHT`, `AGAINST`, `IDEA`, `PINNED`, `RECENT`).
2. **`Journal` → `Daily`.** The folder and the tag were renamed (`journal` → `daily`); the QA log and the design
   mockup still say "Journal". They are history, so they were left alone.
3. **Loose notes.** Eight orphans is the current count. Say if the first-launch demo should have fewer and a few
   Inbox/Odds notes should gain a link.
4. **Images.** The two PNGs are deliberately simple line art and a bar chart, generated for the seed, not
   photographs. Replace them before a public showcase if the library is reused there.
5. **Reading-note titles.** Nine new reading notes carry `author:`/`title:`; the seven older ones keep their
   author–title file names and no `title:` key. Say if the old seven should be made consistent; that changes their
   Graph labels but not their files' display titles.
6. **Mirror budget.** The seed is 171 KB of Markdown; `MIRROR_BYTES` in `apps/delu-pad/src/delu_reader/glue.rs` is
   200,000 bytes. Growing the seed much further will start truncating earlier-note retrieval on the web demo.
