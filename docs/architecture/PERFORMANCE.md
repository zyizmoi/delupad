# Editor performance benchmarks

Launch, opening, typing and scrolling for any build (shipped binaries included) are measured with [tools/perf/launch](../../tools/perf/launch/README.md).

The README reports results from this procedure. Use the same scripts to reproduce it on your own machine.

## Environment

| Item | Value |
|---|---|
| Date | 2026-11-03 |
| Source | `0e92b51`, built with `cargo build --release --locked` |
| Machine | Apple M5 Pro, 48 GiB, macOS 26.5 |
| Window | 1280 × 800 pt at 2× scale, Craft theme |
| Document | 1,001,307 characters in 549 chapters with paragraphs, lists, tables and code, created by the [sample generator](../../tools/perf/gen_library.py) |

## Method

The [harness](../../tools/harness/README.md) replays [readme-performance.txt](../../tools/harness/examples/readme-performance.txt). It opens the document, types 100 individual `x` characters at the end of the first paragraph, presses Backspace 100 times, then scrolls down 100 times.

After each operation, `bench` synchronously calls `window.draw` and records the frame processing time as `frame`. P50 is the median and P95 the 95th percentile. These figures measure in-app processing on one machine. End-to-end keyboard-to-screen latency also includes presentation time. No other apps were benchmarked.

## Results

| Operation | Frame P50 | Frame P95 | Maximum |
|---|---:|---:|---:|
| Typing | 5.06 ms | 5.78 ms | 6.94 ms |
| Backspacing | 4.99 ms | 5.55 ms | 5.69 ms |
| Scrolling | 2.08 ms | 4.14 ms | 9.23 ms |

Raw output in milliseconds:

```text
bench "type x" x100: step [p50 0.03 p95 0.05 max 5.29] frame [p50 5.06 p95 5.78 max 6.94] editor render [p50 3.77 p95 4.31 max 4.99] ms
bench "key backspace" x100: step [p50 0.02 p95 0.05 max 3.91] frame [p50 4.99 p95 5.55 max 5.69] editor render [p50 3.64 p95 4.12 max 4.24] ms
bench "wheel 900 500 40" x100: step [p50 0.01 p95 0.02 max 0.02] frame [p50 2.08 p95 4.14 max 9.23] editor render [p50 0.02 p95 0.03 max 1.83] ms
```

## Reproduce the benchmark

The test uses a temporary library and leaves the default library (`~/Documents/Notes`, or an earlier default name from earlier versions) untouched.

```sh
cargo build --release --locked --features devtools
python3 tools/perf/gen_library.py /tmp/delu-perf/library
printf '{"english":true,"theme":"craft"}\n' > /tmp/delu-perf/library/preferences.json
python3 tools/harness/run.py tools/harness/examples/readme-performance.txt /tmp/delu-perf/library /tmp/delu-perf/run
grep -a bench /tmp/delu-perf/run/log
```

## Dragging the scrollbar

[scrollbar-drag.txt](../../tools/harness/examples/scrollbar-drag.txt) opens the 1,000,000-character compilation, presses the page thumb and drags it 4 pt a step: 90 steps to halfway, 90 to the end, then 180 back to the top, with `bench` drawing a frame after each step. Every step lands on rows that may not have been laid out yet, so this is the editor's most expensive scrolling. `mean` is the average frame and `drops` the frames over 16.7 ms (one 60 Hz frame); screenshots at halfway, the end and the top check that the thumb is under the pointer and the page where the thumb says.

Two documents: the compilation as generated, and with `--tall-start` (three images, a 60-row table and two 120-line code blocks first). The thumb's length estimate counts rows not yet laid out at the average height of those on screen, so a tall first screen overestimates the document many times over.

Measured 2026-11-25 on an Apple M6 Mac mini (16 GiB, macOS 27.2.1), 1280 × 800 pt window, Craft theme, `--features devtools` release builds. Frame mean / drops (of 90) per quarter of the drag:

| Build | Document | Down 1 | Down 2 | Up 1 | Up 2 | Thumb under the pointer |
|---|---|---:|---:|---:|---:|---|
| v0.1.14 | as generated | 12.96 / 8 | 13.72 / 12 | 11.50 / 3 | 14.96 / 28 | yes |
| v0.1.14 | tall start | 5.85 / 6 | 3.03 / 0 | 3.00 / 0 | 6.34 / 9 | no: the page reaches its end at 1/10 of the track, the thumb stops there |
| 6df2232 | as generated | 14.21 / 21 | 14.90 / 19 | 12.03 / 6 | 11.16 / 1 | yes |
| 6df2232 | tall start | 3.25 / 5 | 3.35 / 0 | 1.84 / 0 | 3.47 / 4 | no (as v0.1.14) |
| 67d6145 | as generated | 16.19 / 33 | 23.19 / 79 | 11.02 / 4 | 10.83 / 7 | yes |
| 67d6145 | tall start | 16.70 / 24 | 26.23 / 83 | 23.57 / 75 | 15.83 / 32 | yes |
| this change | as generated | 12.77 / 7 | 15.20 / 23 | 11.88 / 6 | 9.81 / 0 | yes |
| this change | tall start | 13.10 / 8 | 14.93 / 19 | 11.18 / 4 | 10.26 / 1 | yes |

- With a tall start, v0.1.14 and 6df2232 are fast only because the page stops moving: holding the length estimated at the press, it reaches its end a tenth of the way down, and the rest of the drag redraws the same rows.
- 67d6145 made the page follow the thumb to the end, and aimed the page again on every frame in which newly measured rows had changed the estimate. During a drag that is nearly every frame, so each one laid out a second set of rows nobody saw: about 10 ms more a frame going down, and most frames dropped.
- Now a move aims the page by the latest estimate, and it is aimed again only once the pointer rests (80 ms) or the thumb is let go, the thumb held in place until the page is there. Frames are back to v0.1.14's; the thumb stays under the pointer, the end of the track is the end of the document, and letting go mid-drag leaves the thumb where it was (same pixels before and after).
- The rest of the cost, about 12 ms a frame going down, is laying out a screen of rows not seen before (text shaping); it has not changed since v0.1.14. The editor's own `render` stays under 0.2 ms.

Reproduce (the same temporary libraries; `run.py` copies them per run):

```sh
cargo build --release --locked --features devtools
python3 tools/perf/gen_library.py /tmp/delu-perf/library
python3 tools/perf/gen_library.py --tall-start /tmp/delu-perf/tall
for lib in library tall; do
  printf '{"english":true,"theme":"craft"}\n' > /tmp/delu-perf/$lib/preferences.json
  python3 tools/harness/run.py tools/harness/examples/scrollbar-drag.txt /tmp/delu-perf/$lib /tmp/delu-perf/drag-$lib
  grep -a bench /tmp/delu-perf/drag-$lib/log
done
```

### Toward 120 Hz

The same replay, aiming at 8.3 ms (one 120 Hz frame). A sampling profile of the drag (`sample`, main thread) put about 60% of the frame in `CTLineCreateWithAttributedString`, and most of that not in shaping but in CoreText setting up fonts: `TFont::InitShapingGlyphs`, `InitASCIIDataCache` and variable-font advances (`HVAR`), work CoreText keeps on each CTFont object. GPUI made a new sized CTFont for every run of every line, and CoreText made new fallback faces for the Chinese text of every line. Three changes:

1. Each font is made once per size (vendor patch 0080 reuse-coretext-fonts). The ASCII and HVAR setup left the profile.
2. The face CoreText fell back to for a CJK character is kept and set on that character in later lines (same patch), so CoreText no longer falls back, and makes new faces, line after line. Shaping went from about 415 to 105 samples in the same 10 s of dragging. It is the face CoreText chose itself: one picked with `CTFontCreateForString` instead lost a bold heading's weight.
3. While the thumb is held the page lays out no rows beyond the window (`PageState::set_overdraw`, the same rule as vendor patch 0081; 600 pt above and below otherwise), and goes back to 600 pt once the thumb is let go and the page has settled.

Measured 2026-11-25 on the same Mac mini, but with another build of the app busy in the background (30-40% CPU) the whole time: main (c6498c2) ran 1.3-1.5× slower than in the table above, and single runs varied by up to 2×. Each build was therefore run three times, alternating with the other. Per quarter of the drag, over the three runs: frame mean, mean P95, and frames over 8.3 ms and over 16.7 ms (of 270):

| Build | Document | Down 1 | Down 2 | Up 1 | Up 2 | Whole drag |
|---|---|---|---|---|---|---|
| main | as generated | 16.6 / 35.2 / 267 / 72 | 20.2 / 37.4 / 266 / 147 | 18.6 / 33.2 / 244 / 138 | 16.5 / 30.6 / 244 / 108 | mean 18.0 ms; 95% over 8.3, 43% over 16.7 |
| this change | as generated | 6.1 / 14.5 / 55 / 10 | 4.7 / 9.0 / 44 / 0 | 6.2 / 10.9 / 94 / 0 | 4.6 / 8.8 / 34 / 0 | mean 5.4 ms; 21% over 8.3, 0.9% over 16.7 |
| main | tall start | 14.3 / 27.8 / 247 / 62 | 20.4 / 32.1 / 270 / 184 | 18.9 / 28.1 / 260 / 162 | 18.2 / 28.3 / 244 / 159 | mean 17.9 ms; 95% over 8.3, 53% over 16.7 |
| this change | tall start | 7.1 / 14.3 / 80 / 9 | 5.9 / 10.7 / 82 / 0 | 7.1 / 10.8 / 118 / 0 | 4.6 / 9.0 / 56 / 0 | mean 6.2 ms; 31% over 8.3, 0.8% over 16.7 |

- Frames are about three times faster, and 60 Hz drops are nearly gone. The 120 Hz target is met on average but not yet at P95 (9-11 ms past the first quarter, on this busy machine). What is left is shaping characters seen for the first time (their fallback face too), taffy layout of the new rows and painting.
- The thumb stays under the pointer, the end of the track is the end of the document, and letting go mid-drag leaves the thumb where it was, on both documents.
- Rendering is unchanged: screenshots of the compilation (top and three wheel positions), the guides (Writing and formatting, Welcome, Playground), and a Chinese page with quotes in the default face, Songti SC, PingFang SC, Hiragino Sans GB and Heiti SC are identical to main's, pixel for pixel (`tools/harness/compare.py`).
- Wheel scrolling did not slow down: five alternating runs of 300 steps of 40 pt each way, mean 3.48 / 2.90 ms (down / up) against main's 3.57 / 2.92, with fewer frames over 8.3 ms (65 against 160). Opening the compilation, first frame 30.8-34.0 ms against 33.2-35.8. Typing and backspacing ([readme-performance.txt](../../tools/harness/examples/readme-performance.txt)) are unchanged within the noise.

## Dragging blocks

[block-drag.txt](../../tools/harness/examples/block-drag.txt) opens the 1,000,000-character compilation, presses the handle of its first paragraph and drags it 4 pt a step: 120 steps down (480 pt, past 14 blocks), 120 back up, then 120 frames held at the window's bottom edge, where the page scrolls under it. `bench` draws a frame after each step. Dragged blocks now open a grey slot their size where they would land and the blocks between slide aside on springs; the slides are drawn moved (`Shift`, an offset at prepaint), not laid out again, so no row is measured again while it slides.

Measured 2026-11-25 on an Apple M6 Mac mini (16 GiB, macOS 27.2.1), 1280 × 800 pt window, Craft theme, `--features devtools` release builds, three runs each, alternating. Means of the three: frame mean, frames over 16.7 ms and over 8.3 ms (of 120), and the p50 of the step (the drag event: finding the drop), of the frame and of the editor's own `render`:

| Build | Phase | Frame mean | Over 16.7 / 8.3 | Step p50 | Frame p50 | Render p50 |
|---|---|---:|---:|---:|---:|---:|
| main (cc0a4c0) | down | 14.9 ms | 59 / 101 | 5.6 ms | 16.5 ms | 14.2 ms |
| main | up | 18.6 ms | 100 / 118 | 6.9 ms | 19.4 ms | 16.4 ms |
| main | held at the edge | 20.0 ms | 100 / 118 | 6.9 ms | 20.8 ms | 16.3 ms |
| this change | down | 4.1 ms | 0 / 0 | 0.04 ms | 4.1 ms | 0.07 ms |
| this change | up | 4.2 ms | 0 / 0 | 0.05 ms | 4.3 ms | 0.08 ms |
| this change | held at the edge | 6.9 ms | 1 / 27 | 0.04 ms | 6.4 ms | 0.09 ms |

- Before, a drag cost about 16 ms of `render` a frame whatever moved, from walks of the whole document: the set of selected blocks was listed again every frame (`block_sel_ids` walks every block twice and indexes their paths). A dragged block is selected, so every frame paid it. It is now kept until the selection or the document changes. (The selection's word count, which walked it too, has since gone.) The same cost was paid by any frame with blocks selected, not only while dragging.
- Finding the drop under the pointer (each drag event and each frame) walked every top-level block (tens of thousands) and indexed every block: 5-7 ms. It now walks only the top-level blocks the page drew rows of.
- Held at the edge, the page scrolls 600 pt/s and lays out rows it has not shown yet; that is what is left (as when scrolling).
- Pages not being dragged draw as before: screenshots of the test document (still, hovered, block menu, selected, scrolled), the compilation (top and two wheel positions) and [menus.txt](../../tools/harness/examples/menus.txt) are identical to main's, pixel for pixel (`tools/harness/compare.py`).

Reproduce (the same temporary library as above):

```sh
cargo build --release --locked --features devtools
python3 tools/harness/run.py tools/harness/examples/block-drag.txt /tmp/delu-perf/library /tmp/delu-perf/block-drag
grep -a bench /tmp/delu-perf/block-drag/log
```

To watch the slides themselves in a scripted run, set `FDL_ANIMATE=1` (tools/harness/README.md): a scripted window's animation frames are otherwise throttled.

## Large libraries

Renaming a note that others link to (`cargo bench -p delu-doc --bench relink_bench`, 15,000 notes from `gen_library.py --vault 15000`, release, 4 Dec 2026): finding the linking notes from the link index takes 22 ms; the note with the most links (13) renamed takes 330 ms and its undo 288 ms, most of it the 13 durable rewrites (a version, a synced write each); an unlinked note renamed takes 24 ms. No file text is read but the linking notes'.
A second pass (5 Dec 2026) moved the rewrites out of the rename's lock: each file now takes its own save-queue ticket and a short library lock, so other saves, note switches and quitting interleave. Measured on a generated 2,002-note vault (`gen_library.py --vault 2002`), with 2,000 notes given a `[[link]]` to one of them, debug build on this worktree: the rename took 111 s (55 ms a file: a lock's meta re-read plus a durable history snapshot, both outside the UI thread), while a second window saved another note 2,009 times and waited at most 107 ms for the lock. Before the change one save waited 462 ms of a 458 ms rename. Version snapshots are still kept for every rewritten file rather than skipped: the undo ledger is in memory and bounded, while history is the durable record; writing the snapshot before the file's lock keeps it off the blocking path.

A user who imported an Obsidian vault of more than 15,000 Markdown notes found browsing almost unusable. This section measures that case before and after the fix on `perf/big-library`.

### Environment

| Item | Value |
|---|---|
| Date | 2026-11-25 |
| Source | `ce2dd1d` (before) and `perf/big-library` on top of it (after), `cargo build --release --locked --features devtools` |
| Machine | Mac mini, Apple M6 (2 performance and 4 efficiency cores), 16 GiB, macOS 27.2 |
| Window | 1280 × 800 pt at 2× scale |
| Library | `gen_library.py --vault 15000`: 15,000 Markdown notes in 174 folders up to three deep, one flat `Inbox` of 3,016 notes, 200 images, wiki links, relative Markdown links, tags and front matter, plus `.obsidian/` |

### Method

[big-library.txt](../../tools/harness/examples/big-library.txt) opens the vault and times idle frames with `bench 60 noop` in seven views, each 4 seconds after getting there so that card previews have loaded. `Inbox` changed last, so the window opens on its page with `Inbox` open in the sidebar:

| View | What is on screen |
|---|---|
| Inbox open | The `Inbox` page of 3,016 cards, `Inbox` open in the sidebar (about 3,500 rows) |
| Inbox closed | The same page, `Inbox` closed in the sidebar (about 460 rows) |
| Opened again | As the first |
| Sidebar scrolled | The same, the sidebar scrolled |
| Home | 主页 with the `Inbox` folder card |
| Home scrolled | The same, 主页 scrolled |
| Document | A note from `Inbox` |

Each build ran the script five times, the two builds alternating (`ce2dd1d` has no `row` step yet, so both were driven by the same clicks given as coordinates). On this machine the main thread runs either on a performance core or, when those are busy, on an efficiency core, where every frame takes two to three times as long; a run can switch between the two at any point, and a library of 300 notes shows the same two levels. The frame table gives the best P50 of the five runs, which is the frame on a performance core, and the median of the five P50s.

Because frame times move with the machine's load, four views were also profiled with `sample` for 8 seconds of `bench 1500 noop`: the main thread's share of samples in `Window::draw`, `Workspace::render` and `render_sidebar`, times the mean frame, is the time each of them takes in a frame. These numbers change much less from run to run.

### Results

Frame P50 in milliseconds, best of five runs (median of five):

| View | Before | After | 300 notes, before |
|---|---:|---:|---:|
| Inbox open | 15.8 (16.0) | 9.5 (10.5) | 6.4 |
| Inbox closed | 21.1 (28.7) | 10.1 (20.6) | 6.8 |
| Opened again | 23.6 (29.7) | 7.2 (20.8) | 8.6 |
| Sidebar scrolled | 24.6 (29.0) | 7.7 (22.6) | 10.3 |
| Home | 29.5 (30.4) | 9.6 (23.9) | 8.4 |
| Home scrolled | 27.2 (29.2) | 10.2 (22.1) | 13.5 |
| Document | 24.8 (26.8) | 2.7 (11.3) | 7.3 |

The last column is the same script on `gen_library.py --vault 300` (best of three). After the fix a frame in the 15,000-note vault costs about what it costs in a library of 300 notes.

Main-thread time per frame in milliseconds, before → after (`sample`):

| View | `Window::draw` | `Workspace::render` | of which `render_sidebar` |
|---|---:|---:|---:|
| Inbox open | 7.2 → 0.9 | 6.7 → 0.6 | 6.7 → 0.5 |
| Inbox closed | 8.1 → 2.7 | 6.7 → 1.2 | 6.1 → 0.9 |
| Home | 7.9 → 1.9 | 5.2 → 0.5 | 5.1 → 0.4 |
| Document | 5.0 → 1.4 | 4.8 → 0.9 | 4.7 → 0.8 |

Before the fix, most of each frame went to work that grows with the library and was redone on every frame, even with nothing changing:

- The sidebar copied all 15,000 entries and sorted them to order the pinned ones, rebuilt the whole page tree, hashing every id, twice (once more for a drag that was not happening), and copied the entry of every row in the tree, links and reminders included.
- A folder card on Home walked every entry once for each folder under it and copied every document below it, to paint the newest four.
- Home and a folder's page copied and sorted their whole level, 3,016 entries for `Inbox`, and copied it once more for the grid.

Now only the pinned entries are sorted, and the rest is built once and kept until the entries change, so an unchanged frame does none of it. The tree build itself looks up only the folders instead of every id. Screenshots of every view above, the row menu and `examples/menus.txt` are pixel-identical before and after (`compare.py`).

The rows and cards were first kept by a hash of every field they show (`tree::shape_key`), computed a few times a frame, because the window's entries were assigned in some 70 places and nothing said when they changed. They are now an `Entries` ([entries.rs](../../apps/delu-pad/src/entries.rs)): read as a slice, changed only through `set`, `edit` and `take`, each giving them a new `generation` from one counter (a list replaced whole never repeats a number). The sidebar's rows, Home's level and the folder cards' papers are rebuilt when it moves; assigning a `Vec` to the field no longer compiles. Browsing the views above moves it six times in all (the load, the first sort, opening a document). Measured 2026-11-26 against `032e2fb`, three runs alternating, `bench 600 noop` with a 4 s `sample` in each view, medians, ms a frame:

| View | `Window::draw` | `Workspace::render` | of which `render_sidebar` | `shape_key` |
|---|---:|---:|---:|---:|
| Inbox open | 2.81 → 1.56 | 0.93 → 0.30 | 0.67 → 0.28 | 0.49 → 0 |
| Inbox closed | 2.18 → 0.88 | 0.62 → 0.10 | 0.43 → 0.08 | 0.41 → 0 |
| Sidebar scrolled | 2.96 → 1.48 | 1.16 → 0.37 | 0.90 → 0.35 | 0.50 → 0 |
| Home | 3.35 → 0.92 | 1.01 → 0.21 | 0.78 → 0.20 | 1.17 → 0 |
| Home scrolled | 3.64 → 1.78 | 0.97 → 0.46 | 0.75 → 0.41 | 1.28 → 0 |
| Document | 1.21 → 0.85 | 0.68 → 0.41 | 0.66 → 0.38 | 0.22 → 0 |

Home hashed the entries three times a frame (its level, the folder cards, the sidebar). Frame P50 from the same runs jumps with the core the main thread lands on (performance or efficiency, above) and says little; the samples are steadier. The screenshots of the seven views in all three runs, `examples/menus.txt`, and a script that adds a page, opens folders and goes to Home are pixel-identical before and after, except the new page's row, which differs by up to 4/255 between two runs of the same build too.

### Still on the main thread

These grow with the library too. Times are for the 15,000-note vault, with a library of 300 notes in parentheses, taken directly from `Store` ([store_bench.rs](../../crates/delu-doc/benches/store_bench.rs), median of 15):

| Operation | When | Before | After |
|---|---|---:|---:|
| `Store::list`, the first time | Opening a library for the first time: every note is read | 2.0 s | off the main thread (below) |
| `Store::list` | Every time the window comes forward (`app.rs`, window activation), and 2 s after files change on disk | 70-78 ms (4 ms) | 38-44 ms (3 ms); since 2026-11-28 off the main thread both times ([Folder pages](#folder-pages-hover-card-previews-and-opening)) |
| `Store::save_editor` | Every autosave while typing | 52-57 ms (8 ms) | 12 ms (8 ms) |

Measured 2026-11-25 on the Mac mini above, five runs alternating between `86317e7` and `perf/meta-cache`. Saving waits on the disk (the note and this device's 4.5 MB metadata file, each written with a backup and `fsync`): with other builds busy on the same disk it took 64-143 ms before and 20-79 ms after.

Before, every `list` and every save started with `Store::begin_write` merging every device's metadata again (`load_meta`: a copy of the merged view, the index rebuilt from it, every entry turned into JSON fields and compared), and every save compared the whole index before writing (`save_meta`): about half of `list` and most of a save. In a loop of `list` and save, `begin_write` took 2,083 of 5,093 samples before and 91 of about 5,000 after.

Now memory is known to be what the disk says while nothing has changed since this store last read or wrote it, and then nothing is read again:

- No device file in `.delu/library/meta/` was added, removed or rewritten: each is compared by name, size, modification time and, since a sync (iCloud, a git checkout, `rsync -t`) can put a file back with the time it had where it was written, its inode and change time (ctime), which every write or replacing rename moves and nothing sets back. Windows has no change time, so a hash of each file's contents stands in (a placeholder still in the cloud is not read). Any difference reads every file again, as before.
- No read on the way took in another device's write that memory has not (a setting saved outside `begin_write` merges what it finds).
- This computer's file about the library, the index, the entries kept for others and the 回收站 are as they were when last read or written; a change not written (a failed write) reads everything again.
- `list` left nothing out: an entry whose file is not here (another device's, still on its way) is kept on disk but not in memory, so the next write reads everything again and the file keeps its settings when it arrives. A library with such entries is as fast as before, not faster.

A save compares only the entries that changed since the last write and the folders they left or went to (their order keys), not the whole index. Tests check both against the old way: in the test build every skipped read is compared with reading everything again, and every save with comparing the whole index.

What is left of `list` is finding the files (`layout::scan` and a `stat` for each note, most of its 40 ms); of a save, writing this device's metadata file whole, as FORMAT 6 keeps it.

### Opening a big library the first time

The first `list` reads every note (no parse cache yet), and the first folder opened under 手动排序 numbers every page (`initialize_manual_order`, a write of every entry). Both ran on the main thread before the window's first frame, which stayed empty meanwhile.

Now ([loading.rs](../../apps/delu-pad/src/loading.rs)) a `tree_writer` of each top-level folder lists it (and numbers its pages) on a background thread, counting into a `ListProgress`, and hands everything back at once; the main store takes over what it read (`Store::adopt`). The window waits up to 150 ms for it before its first frame, so a small or already-read library opens exactly as before. Past that, sidebar and 主页 stay empty until 300 ms, then grey rows and a drifting light show how far it got (正在载入 3,214 / 15,000 篇), and fade out over what was found, from the second frame after the hand-back.

Meanwhile search, 新建 and the imports say the library is still loading and do nothing, rather than queue work that would happen by surprise later; a Markdown file opened from the Finder or dropped on the window opens where it is. Listing meanwhile (after such a write) reads no note, and the hand-back then lists once more, with every note already read.

`initialize_manual_order` also no longer rewrites the index when the numbers are already right. A FORMAT 5/6 library never kept `home_manual_initialized` (its settings live in the device files, which hold only some of them), so every folder opened under 手动排序 rewrote the whole index: 184 ms for 15,000 notes.

Cold first open (no parse cache), measured 2026-11-25 on the Mac mini above, [harness](../../tools/harness/README.md) with `FDL_RECORD_START`:

| | 300 notes | 15,000 notes | 60,000 notes |
|---|---:|---:|---:|
| Before the first frame | as before (listed within the 150 ms) | 150 ms | 150 ms |
| Listing in the background | — | 0.6-1.0 s | 2.4-7.8 s |
| Main-thread frame while loading, P50 | — | 1-7 ms | 0.6-1.2 ms |
| Taking the result in (one frame) | — | 55-71 ms | 300-420 ms |

An import (Markdown files, a folder, an Obsidian vault) is written by a `tree_writer` off the main thread the same way; it now lists the library there too, and the window's store takes over the writer (`Store::adopt`) instead of reading the whole library again to find the new pages. Taking an import of 20 notes in, on the main thread (two runs each, against `b9c78d1`): 35-38 ms → 2-3 ms in a 2,000-note library, 173-206 ms → 15-18 ms in the 15,000-note one. `tools/harness/import_open.py` checks that what was imported is in front.

Before, the 15,000-note window showed nothing for the 2.0 s of the `list` plus 1.1 s for the first folder's numbering. A file opened during loading costs one more `list` at the hand-back (264 ms for 60,000 notes). What the hand-back still takes is `begin_write` and `settings()` in opening the start folder, sorting the entries and the first frame laying out the rows.

### Adding a code folder

添加文件夹 on a folder of code checkouts used to stall the window for seconds: `list` went into every `node_modules`, `target` and `.venv`, wrote an entry for each of their folders and read every Markdown file there, and the 2 s check walked the whole tree again on the main thread. Now (see [What a folder shows](FORMAT.md#what-a-folder-shows)) the scan does not go into dependency and build folders or what `.gitignore` leaves out, lists only Markdown, DocxXML, whiteboards and 数据表, and writes no entry for a folder with nothing to show. The listing after adding runs on a background thread under the window's loading layer drawn over what is already shown (the sidebar keeps its rows), and when the 2 s check sees a top-level folder change, that folder is listed in the background and handed back (`SharedStore::begin_relist` / `end_relist`); if the window saved meanwhile, its own store lists again instead. Before adding, a folder with a project file at its top or one level down, or with more than 20,000 files, asks first (`shown::survey`, off the main thread; a folder that already has `.delu/library/` does not ask).

A generated tree of 40 checkouts (`tools/perf/gen_code_tree.py`, 315,285 files, 50,406 of them `.md` / `.xml` and folders the old scan took in), measured 2026-11-26 on the Mac mini above against `fdf3684`. Core steps with `add_folder_bench` (two runs each); the window with the harness, a timer on the main thread logging how late it fires:

| | Before | After |
|---|---:|---:|
| First `list()` | 1,091-2,946 ms | 75-82 ms |
| Later `list()` (window activated) | 584-611 ms | 62-66 ms |
| `shape_at` (the 2 s check) | 521-613 ms | 60-114 ms |
| Entries listed | 50,406 | 206 (126 notes, 80 folders) |
| `.delu/library/` written | 14 MB | 60 KB |
| Core memory | 324 MB | 8 MB |
| Longest main-thread stall adding it (window) | 1.26 s + 0.6 s (4.6 s cold) | under 100 ms |
| Opening its folder page | 3.7 s, then ~110 ms frames | no stall |
| Window peak memory | 846-852 MB | 152 MB |
| 20 s of builds writing into `target/` | stalls up to 1.05 s, 3.07 s in all; `.delu/library/` 28 MB | none over 80 ms; 128 KB |
| 20 s of notes written into `docs/` | stalls up to 1.02 s | none over 80 ms |

The same tree with its `Cargo.toml` / `package.json` / `pyproject.toml` (`--project-files`, the usual case, where `target`, `build` and `dist` are known for build output): `list()` 9-11 ms (28-30 ms the first time), `shape_at` 9-15 ms. The harness window misses its timer by 60-80 ms some 220 times a minute even idle, in both builds (its frame cadence parked off screen), so only longer delays count as stalls above. Activating the window still lists on the main thread: 63 ms at worst on this tree, 9-11 ms with project files.

### Reproduce

```sh
cargo build --release --locked --features devtools
python3 tools/perf/gen_library.py --vault 15000 /tmp/delu-big/vault
python3 tools/harness/run.py tools/harness/examples/big-library.txt /tmp/delu-big/vault /tmp/delu-big/run
grep -a bench /tmp/delu-big/run/log
# list and save: on a copy, opened once by the app or by the first run
cp -R /tmp/delu-big/vault /tmp/delu-big/store
DELU_HOME=/tmp/delu-big/store cargo bench -p delu-doc --bench store_bench -- /tmp/delu-big/store
# first open: a fresh copy under $TMPDIR (its parse cache goes there too), recorded from the first frame
FDL_RECORD_START=/tmp/delu-big/launch.mp4 python3 tools/harness/run.py <script> /tmp/delu-big/vault $TMPDIR/delu-big-run
grep -a 'library:' $TMPDIR/delu-big-run/log
# adding a code folder: the tree under $TMPDIR, so what this computer keeps about it goes there too
python3 tools/perf/gen_code_tree.py $TMPDIR/codetree        # --project-files for the usual case
TMPDIR=$TMPDIR cargo bench -p delu-doc --bench add_folder_bench -- $TMPDIR/codetree 3
```

## Folder pages: hover, card previews and opening

A folder card opens a little when the pointer is on it (the papers inside rise, springs driven by `request_animation_frame`). Users saw it drop a few frames now and then, at random. Measured 2026-11-28 on the Mac mini above against `66ee92a` (`perf/round-2026-11`), on the 15,000-note vault plus `tools/perf/gen_gallery.py` (`Gallery/`: 24 albums of four photo notes and 30 loose ones, 3024 × 2016 JPEGs), a `Data/` folder with a 1.3 MB document (the 30,000-record 数据库 it also held is gone with the feature).

### Method

`FDL_FRAMES` ([harness](../../tools/harness/README.md)) logs every frame: its draw time, the gap since the last one and the instructions the process retired meanwhile (`minstr`), plus any main-thread work over 1 ms between frames (`busy <what>`: window activation, the 2 s checks, the picture sweep, a card preview built, a listing taken over, opening a page). `wait` drives frames every 8 ms as a 120 Hz display link would. A script moves the pointer between two folder cards every 400 ms for 20 s while `sample` records the main thread; another does the same while a second program writes a note into the library every 3 s. The Mac mini's load was 5-11 (other builds), which moves the main thread between performance and efficiency cores and makes frame times jump by 2-3×; the instruction count does not move with it, so it says what a frame costs.

### Why frames dropped

A hover frame on `Gallery` costs about 45 M instructions (2.7-5 ms on a performance core): the whole window is laid out and painted again each frame, of which the folder cards' papers are about a fifth (`Paper::paint` builds their outlines as paths, which GPUI bins on the CPU every frame). That fits 120 Hz. The drops were frames that also did something else:

| What else ran in the frame | Before | After |
|---|---:|---:|
| A card preview asking the disk (`stat` of its image, of its folder) while being built | 5-10 samples of `stat` in 10 s of hovering | none (paths resolved once per document change) |
| A listing handed back after a file changed on disk (`Store::adopt`, the old entries freed, sorted) | 21-27 ms | 8.5-10 ms |
| Sorting the entries after it | 2.9 ms | 1.6 ms (an index permutation, entries moved once) |
| The window coming forward: `Store::list` on the main thread | 38-44 ms | 0 (listed in the background like the 2 s check) |

Hovering on `Gallery` for 20 s, frame draw in ms (one run each; the second pair of runs gave 5.4 → 2.7 ms P50 and 10 → 0 frames over 8.3 ms):

| | P50 | P90 | P99 | Max | Over 8.3 ms | M instructions P50 |
|---|---:|---:|---:|---:|---:|---:|
| Before | 5.22 | 7.00 | 8.71 | 13.41 | 11 of 420 | 45.3 |
| After | 3.75 | 6.31 | 8.17 | 10.51 | 5 of 404 | 44.8 |

The frames still over 8.3 ms after the fix are the efficiency core under load: their instruction count is the usual one. Home of the 15,000-note vault (its folder cards plus a few hundred document cards) costs 59 M instructions a hover frame, P50 8.4-9.2 ms on this loaded machine; it has not been measured on a faster one.

### Opening pages

Opening a page or folder set its opened time in memory and wrote this computer's metadata file later, but neither told the store that memory was still what the disk says, so the next write (the 手动排序 check of every folder opened, the view state itself) read and merged every device's metadata file again. Main-thread time, 15,000-note vault, median of six to thirteen opens:

| Opening | Before | After |
|---|---:|---:|
| A folder (`initialize_manual_order`) | 48-85 ms | 9-22 ms |

The rest of opening the table is loading its records into the view. With the harness, a click reaches the screen 200-400 ms later on this machine, but most of that is its 8 ms timer firing late under load: the main thread is idle for about 80 % of it.

### Starting

Starting with the 60,000-note vault (`gen_library.py --vault 60000`): the first frame comes 0.45 s after launch the first time (the listing then takes 6.5-9 s in the background on this loaded machine, taken over in 27-31 ms) and 0.95 s the next time (listed in 0.53 s). Before the window is made, `start` waits for each top-level folder's store to open (`TopFolders::load`: every device's metadata merged, the parse cache read, about 200-300 ms for 60,000 notes) and then up to 150 ms for the listing; that is what a large library adds to a launch.

## Memory by scenario

Physical footprint (Activity Monitor's 内存 column) by `tools/perf/mem_probe.py`, measured 2026-11-28 on the Mac mini above at 1× scale (on a 2× display the window's surfaces, glyph atlases and decoded pictures take about four times as much). `small` is malloc's small and tiny regions (entries, metadata, layout), `pixels` its large blocks and untagged VM (decoded images, big buffers), `gpu` textures. Each point is taken some seconds after getting there. The same step differs by up to 90 MB between runs, depending on when a background listing or a metadata merge last ran: compare trends, not single numbers.

The library is the 15,000-note vault with `Gallery/` and `Data/` as in [Folder pages](#folder-pages-hover-card-previews-and-opening), plus a note with 30 of the photos (`Gallery/Many photos.md`). Three rounds of: `Inbox` scrolled through, the 1.3 MB document scrolled through, `Gallery`, the photo note scrolled, then Home for 35 s. MB, mean of two runs:

| Step | Total | small | pixels | gpu |
|---|---:|---:|---:|---:|
| Started (listed) | 294 | 150 | 98 | 27 |
| `Inbox` (3,016 cards) | 334 | 179 | 101 | 27 |
| 1.3 MB document | 364 | 210 | 107 | 27 |
| `Gallery` (album cards with photos) | 420 | 263 | 104 | 35 |
| 30 photos in one note | 517 | 251 | 146 | 101 |
| Home, 35 s later | 346 | 188 | 104 | 35 |

- **Pictures** are the largest step and are given back: the photo note adds about 66 MB of textures and 40-45 MB of pixels, gone again a page later (`DocImages` decodes at the size shown, keeps only the atlas texture once drawn, and drops what no window drew for 30 s or past 64 MiB). The folder page's photo cards add about 8 MB of textures.
- **Long use** does not only grow: after each round Home is at 299-307 MB in one run and 476, 379, 310 MB in the other, and at the end of the third round both are back within 30 MB of the start. No leak (the earlier `leaks` run found 2.4 KB).
- **Many notes** cost about 10 KB each, all the time: 280-316 MB for the 15,000-note vault and 700-750 MB for 60,000 notes (`small` 444-487 MB, `pixels` 210 MB), most of it the entries (each with its whole text for search and previews) and the metadata kept in several copies (the merged view, the index, and a copy of the index to tell whether memory is still what the disk says).

Handing freed pages back to the system (`malloc_zone_pressure_relief`) on every 2 s picture sweep instead of only after pictures went was tried: under a millisecond each time, but the footprint stayed within the runs' spread (mean 394 → 380 MB), so it was left out. The small region holds live data and fragments, not whole free pages.

### Reproduce

```sh
cargo build --release --locked --features devtools
python3 tools/perf/gen_library.py --vault 15000 $TMPDIR/perf/vault
python3 tools/perf/gen_gallery.py $TMPDIR/perf/vault
python3 tools/perf/gen_scenarios.py $TMPDIR/perf/vault $TMPDIR/perf/work
# hover: frame log and the main thread meanwhile
FDL_FRAMES=1 python3 tools/harness/run.py tools/harness/examples/hover-cards.txt $TMPDIR/perf/vault $TMPDIR/perf/hover &
sleep 12; sample delu-pad 10 -file $TMPDIR/perf/hover.sample; wait
grep -a 'frame-time\|busy' $TMPDIR/perf/hover/log
# memory by scenario
python3 tools/perf/mem_probe.py tools/perf/mem/library.txt $TMPDIR/perf/vault $TMPDIR/perf/mem after
```

## Shell baseline: render counts per view (4 Dec 2026)

Taken on main before any batch of [perf-shell-plan.md](perf-shell-plan.md), by `perf_run.py bench` on a release build with `--features devtools` (batch 1 of that plan), 1280 x 800 pt window, Craft theme, 5,000-note vault (graph: 500 notes), mocked AI. `renders` is how many times each view type rendered per step and its frame (counted by the `render-counts` GPUI patch, `vendor/zed/patches/0099-render-counts.patch`, reachable only through `devtools`); `reused` is how many times a cached view replayed instead. Counts are deterministic; times are one run on one machine. `root` is the Workspace's own render time (its children not included). Later batches are judged against this table.

Nothing in the app is embedded with `.cached()` yet, so `reused` is empty everywhere, and every notify renders the Workspace and, because the Editor is a plain child, the Editor with it.

| Scene and step | Frame p50 | Frame p95 | Root p95 | Renders per step |
|---|---:|---:|---:|---|
| graph: wheel zoom (60 steps) | 0.81 ms | 0.99 ms | 0.36 ms | Workspace 1 |
| graph: pinch zoom (40 steps) | 0.77 ms | 0.82 ms | 0.27 ms | Workspace 1 |
| graph: drag pan (12 steps, one each) | 0.77 ms | 0.79 ms (p95 of the 12) | 0.25 ms | Workspace 1 |
| shell: hover over 20 sidebar rows | 14.9 ms | 17.79 ms (p95 of the 20) | 5.04 ms | Workspace 1 |
| shell: sidebar wheel scroll (10 + 10) | 5.4 and 12.0 ms | 5.65 and 15.39 ms | 4.14 ms | Workspace 1 |
| shell: folder chevron click (6) | 5.68 ms | 7.04 ms | 1.22 ms | Workspace 1 |
| shell: palette open (cmd-k) | 6.74 ms | | 1.35 ms | Workspace 3, TextField 2 |
| shell: palette keystroke (4) | 6.5 to 8.3 ms | | 1.3 to 1.6 ms | Workspace 1, TextField 1 |
| shell: sidebar toggle (6) | 4.88 ms | 5.06 ms | 1.23 ms | Workspace 2 |
| search: keystroke (12) | 6.1 to 15.5 ms | | 1.3 to 2.9 ms | Workspace 1, TextField 1 |
| open: Enter on a 10k-word note (5) | 103.6 to 127.5 ms | | 94 to 118 ms | Workspace 1, Editor 1, MarginView 1, TextField 1, TouchLayer 1 |
| typing_scroll: type, backspace, wheel | 0.59, 0.34, 0.68 ms | 0.79, 0.42, 1.58 ms | 0.04 to 0.09 ms | Workspace, Editor, TouchLayer 1 (backspace 2.02) |

Idle (`idle <ms>`, draws counted in `Window::draw`):

| Scene | Window | Draws | Renders |
|---|---|---:|---|
| graph, 2 s after the last drag | `idle 5000` | 0 | none |
| shell, a note open and focused, never typed in | `idle 11000` (the caret blinking) | 18 | Workspace, Editor, MarginView, TouchLayer 18 each |
| shell, same, after the blink | `idle 5000` | **0** | none |
| shell, after typing one character and 15 s | `idle 4000` | 5 | Workspace, Editor, MarginView, TouchLayer 5 each |

Findings, for the batches to act on:

- **Idle is 0 draws on main** for the Graph and for a note that was opened and not typed in (budgets `graph.idle_draws`, `shell.idle_draws`).
- **After a keystroke the window never settles** (FIXED by batch 2, see below; the last row): about 1.2 draws a second keep coming 25 s after the last key, long past the 10 s blink window. Every draw renders the Workspace, Editor and margin. Something notifies after a typed edit, probably the reader's mock run or its wake timer (`delu_reader/glue.rs`); it needs finding before batch 2 can claim idle at 0 after typing.
- **A graph pan does not render GraphCanvas** in any step: only the Workspace renders. The canvas paints through its own cached lines, so batch 4's "canvas render 1 per drag step" has to be restated against what a notify of the canvas really renders.
- **Sidebar hover costs 15 to 18 ms**, over both the 16.7 and the 8.3 ms line, with the Workspace's own render at 2.6 to 5 ms: the sidebar is rebuilt for each hover step (plan section 2.1). `shell.hover_frame_p95_ms` is guarded at 20 ms until batch 3 brings it to 8.3.
- **Opening a 10k-word note is 104 to 128 ms**, over the 100 ms budget (`latency.open_note_ms`), nearly all of it in the root's render.
- **The typing_scroll scene is stale.** Typing and backspace frames of 0.3 to 0.8 ms, against 5.06 to 5.78 ms recorded in November, mean the scene no longer opens the 1,000,000-character document (it finds it by the Chinese title in `readme-performance.txt`); the Editor renders 1 time per keystroke on whatever is open. `latency.typing_p95_ms` is therefore not a measure of the large document until the scene is repaired.
- **`row` finds no Delu sidebar row.** The tree rows of `delu_shell.rs` carry no `devtools::row_probe`, so `row`, `hoverrow` and `clickrow` fail on them (`no sidebar row ... shown: []`); `perf-shell.txt` clicks by point. The harness scripts that name sidebar rows (`sort_stable.py`, `pins_order.py`, `manual_order.py`) need the probe added before batch 3 can promise they pass unchanged.
- `perf_run.py`'s bench pattern no longer matched the `frame mean ... drops` part of the bench line, so every latency metric came out `missing`. It matches again, and `report` now shows the real values.

Reproduce: `python3 tools/perf/perf_run.py bench --binary target/release/delu-pad`, then `perf_run.py counts` prints this table's rows for every step. The shell scene is [perf-shell.txt](../../tools/harness/examples/perf-shell.txt).


## Profile comparison and unobtrusive probe windows (4 Dec 2026)

Machine: the owner's, in use. Other agents were building during these runs (load average 100 to 150 on a shared multi-core Mac), so every P95 here is inflated by contention and a single outlier can move it; P50 is the figure to trust. Window 1280 × 800 pt, Craft theme, `tools/perf/gen_library.py --md` library, frames timed by `bench` (synchronous `window.draw` after each step). Builds: (a) `cargo build -p delu-pad --features dev-keys,devtools` (new dev profile, deps at opt 3, app crate opt 0), (b) `cargo build -p delu-pad --release --features devtools`, (c) the old dev profile binary (all opt 0).

### Note scrolling (`perf-note-scroll.txt`, frame ms, P50 / P95)

| Step | (a) new dev | (b) release, lowest of 5 runs | (b) release, median of 5 runs | (c) old dev |
|---|---:|---:|---:|---:|
| wheel notch (60) | 4.23 / 6.43 | 2.61 / 4.78 | 2.95 / 6.25 | 36.64 / 112.15 |
| fast flick (300) | 6.59 / 10.43 | 3.23 / 5.07 | 3.59 / 11.28 | 50.98 / 125.95 |
| trackpad swipe (14, 2) | 3.95 / 4.97 | 1.87 / 2.74 | 1.91 / 3.62 | 55.74 / 132.32 |
| fast back up (-400) | 3.59 / 4.66 | 2.24 / 3.01 | 2.43 / 4.81 | 64.69 / 196.79 |
| back up (-120) | 2.57 / 3.20 | 1.26 / 1.60 | 1.30 / 2.24 | 34.21 / 95.13 |
| worst row P95 (the budget metric) | 10.43 | 5.07 | 12.58 | 196.79 |

The new dev profile is 6 to 15 times faster than the old one at scrolling and within about 1.7 times of release at P50. Release P95 for the worst row ranged from 5.07 ms (the lowest of the runs; each column takes its lowest value per cell) to 29.31 ms across five runs; it was over the 8 ms budget in four of five, all while the machine was saturated. A clean run on an idle machine is still needed before judging the budget (the owner's CI run on main).

### Typing in the 1,000,000-character note (`readme-performance.txt`, one run each)

| Step | (a) new dev: frame P50 / P95 | (b) release: frame P50 / P95 | (c) old dev |
|---|---:|---:|---|
| type x (100) | 61.48 / 89.33 | 34.36 / 87.96 | no result (see below) |
| key backspace (100) | 24.58 / 30.46 | 2.47 / 4.02 | no result |
| wheel 40 (100) | 28.42 / 34.74 | 4.56 / 6.58 | no result |

The old binary printed no bench line: it never got past opening the library in 240 s (the run was stopped by `FDL_TIMEOUT`).

The typing click (`click 700 248`) lands in a paragraph: the screenshot `typed` shows the caret in the first chapter's paragraph and the typed `x` run inside it.

**Typing regression, not caused by the window change.** The `step` time of `type x` is 261 ms P50 in release (284 ms in dev) and `key backspace` 130 ms, against 0.03 and 0.02 ms in the table above (3 Nov). Each keystroke does work proportional to the whole note before the frame is drawn. Running with the app as a regular (not accessory) app gave the same step time, so it is not the probe window. 

**Cause and fix (4 Dec 2026, Time Profiler on a release `--features devtools` build, headless, `xctrace record --attach` to the harness's pid).** Of about 28,800 main-thread samples, 43 % were under `Workspace::reader_changed` (writing the whole note out as Markdown for the reader's mirror, `Bridge::sync_note`: re-parse, `BlockTracker::sync` matching every block, the vault write) and the autosave's `write_file` took another 300 ms each time. `reader_changed` ran on every edit. Now it only refreshes the remembered text of the caret's block and (re)arms a 350 ms timer; the mirror syncs once typing pauses, or at once when the reader needs it (`reader_sync_due`: a paragraph left, focus change, `reader_evaluate`, Check me). A second cost: `schedule_save` called `entries.edit()` on every key to keep the list title live, which bumps the entries' generation and so recounted the whole body's words for the status bar every frame; it now touches the entries only when the title changed.

| Release, 1,000,000-character note, one run each (machine busy with other builds) | Before | After |
|---|---:|---:|
| type x: step P50 / P95 | 181.7 / 390.6 ms | 0.27 / 0.34 ms |
| type x: frame P50 / P95 | 29.2 / 49.2 ms | 6.1 / 8.4 ms |
| key backspace: step P50 | 216.9 ms | 6.6 ms (a frame is drawn inside the step on the off-screen bench window) |

Still O(blocks) per frame and not touched here: the editor's render walks the block tree (`for_each_block`, `sync_items`, `visible_with_gaps`, `catalogue::entries`) and the autosave serialises the whole note on the main thread (about 300 ms on this note, every 2 s of continuous typing at most). Both are worth their own fix.

### Release note scrolling profile (Instruments Time Profiler, `xctrace`, headless, release build)

About 2,100 main-thread samples across startup and the scene; 1,150 are inside the scripted steps and 1,494 inside `Window::draw`. Shares of the draw time:

| Where | Share of draw | What |
|---|---:|---|
| Layout (`TaffyLayoutEngine::compute_layout`, `request_layout`) | about 28 % (425 samples) | Taffy block and flexbox layout of every visible list item on each frame, including `ListState::layout_items` (444 incl.) |
| Glyph rasterisation on atlas misses (`paint_glyph` 292, `MetalAtlas::get_or_insert_with` 217: CoreGraphics `cache_render` 204, `raster_bounds` 78, Clipper2 64) | about 20 % | New Chinese glyphs scrolling into view are rasterised on the main thread mid-frame |
| Allocation (`_xzm_free_main`, `malloc`, `memmove`) | about 9 % self | Per-frame element and style allocation |
| Text shaping (`shape_text`) | about 13 % (195) | Shaping of paragraphs entering the window |

The `thumbnail` and Markdown parse samples belong to background work at start and are not in the frame.

Proposed fix (for the owner of `app.rs` and the editor list, not done here): (1) warm the glyph atlas for the next screens ahead of the scroll on an idle tick (bounded to one screen of unseen glyphs), which removes the 20 % rasterisation spike that makes P95 worse than P50; (2) cache the laid-out height of unchanged list items and skip `request_layout` for items whose content and width did not change, so a scroll only lays out items entering the window; (3) reuse shaped lines across frames for paragraphs already shaped (the shaping cache is per frame for the `RichTextElement`).

### Probe windows (what changed)

The perf bench and probes used to park a floating window on every Space (`canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary`, level 3) with a 24 pt sliver on screen, which showed over the owner's work on every desktop. Now, for scripted runs only (`apps/delu-pad/src/devtools.rs`):

- The window opens and stays wholly past the edge of a display that has no neighbour (no sliver), at the normal window level, on its own Space only (`NSWindowCollectionBehaviorDefault | IgnoresCycle`), ordered to the back, never made key.
- The app runs as an accessory app (`NSApplicationActivationPolicyAccessory`): no Dock icon, no menu bar, and nothing a script does activates it. The `activate` step (IME checks only) switches back to regular first.
- Zed's pattern: `vendor/zed/crates/gpui_macos/src/window.rs` opens a window with `orderFront` and no `makeKeyAndOrderFront` when `focus` is false, and keeps the normal level for ordinary windows; only popups and panels get another level or all-Spaces behaviour. Apple: [NSWindow.CollectionBehavior](https://developer.apple.com/documentation/appkit/nswindow/collectionbehavior), [NSApplication.ActivationPolicy.accessory](https://developer.apple.com/documentation/appkit/nsapplication/activationpolicy/accessory), [NSWindow.OcclusionState](https://developer.apple.com/documentation/appkit/nswindow/occlusionstate).
- Why measurements stay valid: a wholly off-screen window is reported occluded and loses its display-link callbacks, but `bench` does not use them: it calls `window.draw` synchronously after each step, so frame times are the same work. Checked: the scenes ran to the end, produced all bench lines and screenshots with real content, and the typing scene's frame times in this table come from such a window. While the scenes ran, a probe of the process's on-screen windows (CGWindowList through `tools/perf/idle_window.m`) counted 0 windows eight times in a row, and the app was never active.
- `tools/harness/run.py` now owns the app's pid: it is stopped on normal exit, on timeout (`FDL_TIMEOUT`, default 600 s), on Ctrl-C and on SIGTERM or SIGHUP; `perf_run.py` stops its `run.py` child the same way and `idle_probe.py` stops its app on SIGTERM or SIGHUP. The scene scripts end with `quit`, which closes the window.
- `idle_probe.py` is the exception that cannot be hidden: it measures an on-screen window's idle CPU and footprint, so its window is shown by design (about 90 s per scene). Run it only when the owner is away.

## Shell frame (batch 2 of perf-shell-plan.md, 4 Dec 2026)

Same machine and builds as above (release, `--features devtools`), but a 200-note and a 5,000-note vault with the owner using the machine, so times are noisy; counts are exact.

**The idle-after-typing bug.** Not the reader, a status ticker or autosave: the library watcher. Saving a note writes a history snapshot under `.delu/library/history`; the watcher reported that `.md` file as a changed note; `sync_drain` handed it to the reader bridge, whose `sync_note` wrote it back (it is not indexed, so it counts as new); the watcher saw that write about 0.8 s later, and so on forever, each round ending in `cx.notify()` on the Workspace. Found by logging the notify's call site (`#[track_caller]` on `Context::notify`) and polling file mtimes. Fix: `delu_sync/watch.rs` ignores paths inside hidden folders, and `sync_drain` notifies only when a note, a removal, a conflict copy or a rescan was in the batch. Budget `shell.idle_after_typing_draws` = 0, step `idle 6000` at the end of perf-shell.txt.

| Step (200-note vault) | Before | After |
|---|---|---|
| idle 6000 ms, 15 s after typing | 8 draws (Workspace, Editor, MarginView, TouchLayer 8 each) | **0 draws** |
| idle 5000 ms after the blink window | 0 | 0 |
| caret blink, 11 s (18 draws) | renders Workspace, Editor, MarginView, TouchLayer 18 each | renders Workspace, Editor 18 each; reused MarginView, StatusBar, TopBar, TouchLayer 18 each |
| typing, per key (x3) | Workspace, Editor, MarginView, TouchLayer 1; frame p95 2.32 ms | Workspace, Editor, MarginView, TouchLayer, TopBar, StatusBar 1; frame p95 2.42 ms |

On the 5,000-note vault (after only, a loaded machine): idle after the blink 0, idle 6000 after typing 0, typing frame mean 12.5 ms against 24.6 before (noise dominated). Hover and wheel steps there still render only the Workspace, root 1.5 to 2.5 ms (3 to 5 ms before): in this scene the sidebar region was not on screen, so the sidebar's hover is covered by the unit test below, not by the harness; check it in a window where the sidebar is open.

Typing re-renders TopBar and StatusBar once per key because `schedule_save` notifies the Workspace (the "saving" state); the editor, margin and touch layer are the only others.

**Not met or not shown.**
- Graph pan: the Workspace root p95 is 0.28 to 0.35 ms per drag step (baseline 0.25 to 0.36); batch 2 does not change it because the Graph page is still built inline (`gx_view`, batch 4). The sidebar, top bar, status bar and editor are not on that page. Also: the graph scene did not reach the Graph page in these runs (no `GraphCanvas`/`GraphModel` notify at all), so its pan numbers are the Workspace redrawing something else. The plan's batch 4 line is restated accordingly.
- Unit test `app::render_tests::region_counts` (needs `--features devtools`): a blink renders the Editor and none of Sidebar, TopBar, StatusBar; a Workspace notify renders each of those once and the Editor 0 times.

Other changes: status bar word count memoised by (note, entries generation); the 15 s reminders loop is one timer at the next due time (re-planned on an entries change and on window activation, because a timer does not count sleep); the editor's 30 s reminder tick redraws only with its panel open; `shell/modal_layer.rs` (Zed's ModalLayer) exists for batch 5.


## Sidebar (batch 3, 4 Dec 2026)

Machine: the owner's, in use by other agents (frame times move by 2 ms between identical runs; P50 and the render counts are the figures to trust). Release `--features devtools`, the 5,000-note bench vault (`gen_library.py --vault 5000`), `perf-shell.txt`.

**What the old scene measured.** At 1280 pt the window is the Expanded layout (the Wide layout starts at 1324 pt, `delu_mobile/size_class.rs`), whose sidebar is the touch sidebar (`render_touch_sidebar`), not the desktop one: the batch 1 and 2 hover numbers were that sidebar, uncached, and the Delu desktop sidebar was never on screen. The scene now opens at 1440 pt and starts with `hoverrow Pinned`, which stops the run (exit 3) when the desktop sidebar's rows are not drawn.

What changed ([sidebar_model.rs](../../apps/delu-pad/src/sidebar_model.rs), [delu_shell.rs](../../apps/delu-pad/src/delu_shell.rs)):

- `SidebarModel` keeps the counts, the Today, Inbox and Pinned lists and the Notes tree's flattened rows. Counts and lists are rebuilt when `entries.generation()` or the day moves, the rows when that, the unfolded set, the folder order or the single-library flag moves. A hover, a scroll or a repaint builds none of it (before: two `HashMap`s, four filters over all entries, a `Tree`, a `reorder` and a `String` per row, every frame).
- Notes and "Linked here" are one `uniform_list` (`dl-tree`, rows 29 px: 28 plus the gap); a frame builds the rows in view (test: 461 rows, 31 built in a 900 pt window, whatever the count). The "Linked here" label is a list item of one row's height (11 px less air above it than the mockup's 18). Today, Inbox and Pinned build at most 40 rows each (the block does not scroll, so more could never be seen).
- `more_bounds` is no longer cleared per sidebar render (a cached region does not paint again, so it would lose the anchors of its neighbours).
- Every row of the desktop and the touch sidebar carries `devtools::row_probe`, so `row`, `hoverrow` and `clickrow` find them. The touch sidebar's counts, footer count and quick lists come from the same model.
- Hover is GPUI's own style on the row: it notifies the `Sidebar` region view, not the Workspace's other regions.

Before and after, same machine, back to back (hover: 20 steps, frame ms):

| | touch sidebar at 1280 pt (the old scene; code unchanged but for the shared lists) | desktop sidebar at 1440 pt (new scene) |
|---|---:|---:|
| hover P50 / P95, run 1 | 9.30 / 11.27 | 7.64 / 9.17 |
| hover P50 / P95, run 2 | 8.29 / 9.87 | 8.30 / 9.69 |
| hover P50 / P95, calm moment (earlier run) | 8.9 / 11.3 | 6.5 / 7.6 |
| renders per hover step | Workspace 1 | Workspace 1, Sidebar 1 (Editor, TopBar, StatusBar 0) |
| root render | 1.9 to 2.9 ms | 0.12 to 0.29 ms |
| sidebar wheel, P50 | 8.5 | 5.8 to 8.3 |
| folder toggle (6), P50 / P95 | 11.6 / 16.8 | 8.6 to 10.3 / 13.2 to 14.0 |
| idle 5000 and idle 6000 after typing | 0 draws | 0 draws |

The unmodified code's figures in the table above (17.79 ms P95 on 4 Dec) were taken on a loaded machine. The target of 8.3 ms P95 is met in the calm run and missed (9.2 to 10.3) when the machine is busy: what is left is the frame's floor, not the sidebar. The whole window is repainted on every hover frame, and behind the sidebar in this scene is the folder page's grid of cards (the page paint is the 5 ms of a `type x` frame, which renders nothing but is repainted). With the sidebar's own work gone, the remaining lever is a page that replays its paint (batch 4/5) or a cheaper page. Not done here: building the model on a background thread for libraries over 5,000 notes (the 5,000-note rebuild after a folder toggle is within the frame), and a cached/virtualised touch sidebar for the Expanded layout (it still builds every row of the tree).

Findings: the three harness scripts now find their sidebar rows (`row Project` resolves at once), but still stop on controls that no longer exist in the Delu UI: `anchor page-view` (sort_stable, manual_order), the "Pin" context-menu item (pins_order), and a row for the library's own name when one library is open (manual_order). They are out of this batch's files.

## Graph page (batch 4 of perf-shell-plan.md, 4 Dec 2026)

**The scene was measuring the empty page.** The graph is built when a note is opened (`graph_open`); `perf-graph.txt` went straight to the palette's "Open graph", so the page said "Nothing to draw yet" and the canvas never existed (the 0.78 ms and "Workspace 1" rows above and in batch 2 are that page). The script now opens a note first, and `perf_run.py bench` exits with an error when no `GraphCanvas` is in the drag, wheel and pinch counts of a devtools build.

**What moved.** `gx_view` is now a thin composer. The top bar, chips row, overlays (zoom buttons, loose pill, peek card, notice, first-open card), side panel (wide layouts) and status strip are cached views (`delu_graph/ui/page.rs`: GxTop, GxChips, GxOverlay, GxSide, GxStrip, which observe the Workspace like the shell regions). The canvas is cached too and pulls its input from the Workspace when it renders (`gx_input`), instead of being handed it on every draw; it observes the Workspace, so a filter, a pick, a zoom button or a Back restore still reach it. The edge peek notifies the overlay only; a flip of the hairball guard (the strip's "Showing area links only") notifies the strip only (`Out::Guard`). Phone sheets and tablet drawers stay inline.

Release, 1280 x 800, 500-note graph, mocked AI, release with `--features devtools`, loaded desktop (times noisy; counts exact). Frame = synchronous `window.draw`.

| Step | Before: frame p50 / p95, root p95 | After: frame p50 / p95, root p95 | Renders per step, after |
|---|---|---|---|
| wheel zoom (60) | 9.71 / 11.49 ms, 0.91 ms | 9.24 / 11.05 ms, 0.69 ms | GraphCanvas 1, Workspace 1; the five Gx views reused |
| pinch zoom (40) | 8.47 / 9.73 ms, 0.90 ms | 9.65 / 10.53 ms, 0.68 ms | same, GxStrip 0.05 (the guard flips) |
| drag pan (11 settled steps) | 10.05 / 11.62 ms, 0.89 ms | 8.79 / 9.61 ms, 0.52 ms | same |
| idle 5000 after the drag | 0 draws | 0 draws | none |

Before, each step rendered GraphCanvas 1 and Workspace 1 and built the whole page inline. The first drag step after a click renders every Gx view once (18.5 ms; a Workspace notify at the press, not a pan).

New dev profile (deps at opt 3, `cargo build --features devtools`), same scene: wheel 15.5 / 21.9 ms, pinch 13.6 / 19.1 ms, drag 13.0 / 15.6 ms (root p95 1.8 to 4.2 ms).

**Not met: the 8.3 ms drag line.** The Workspace now costs 0.5 ms of a 9 ms frame, so the rest is the canvas's paint and the synchronous draw. In the dev profile the canvas paint is 3.2 ms for 500 nodes, 1,100 lines and 80 labels (lines 0.6, notes 1.0, labels 1.2 ms), and the real window adds the scene's encoding. Gathering the lines' arrowheads into one cached path (tried) made no measurable difference. Next candidates: skip dashed and tile styles while a pan is in flight, draw notes as one instanced batch, fewer labels while moving. `graph.pan_frame_p95_ms` is guarded at 12 ms until then.

Tests: `delu_graph::ui::perf_tests::a_pan_renders_no_cached_sibling` (a cached sibling renders 0 times over a pan), `an_idle_canvas_draws_no_frames` still passes.

Reproduce: `python3 tools/perf/perf_run.py bench`, then `perf_run.py counts`.

## Graph frame (batch 5, 4 Dec 2026)

**Profile first.** Release with `debug = "line-tables-only"` and no strip (set per run with `CARGO_PROFILE_RELEASE_DEBUG` and `CARGO_PROFILE_RELEASE_STRIP=none`), `sample <pid> 12 1` over a scripted 1,200-step drag (`tools/harness/run.py` with the perf-graph setup and `bench 150 dragby 4 2` repeated; xctrace was not needed, `sample` reads the same stacks and the symbols are now there). Main thread, 1280 x 800, 500 notes, quiet machine, frame about 3.7 ms CPU:

| Share of a drag frame (before) | ms | What |
|---|---|---|
| taffy `compute_layout` plus `request_layout` | about 1.8 | the whole Workspace tree: `render_root` was 0.5 ms and 85 % of it was `render_touch_sidebar` / `touch_list` (Expanded layout, windows under 1324 px), rebuilt and measured on every draw |
| canvas `paint_path` (`PaintedPath::new`, binning curves into tiles) | 0.45 | the line paths, with the 360 px margin; dashed lines are many short curves |
| quads (`BoundsTree::insert` self time) | 0.25 | 500 notes, rings, halos |
| labels, scene finish, replay of cached views | 0.3 | |

`window.draw` does not include the Metal submit (`present` runs after it in the display-link callback), so the bench frame is CPU only. `FDL_SUBMIT=1` adds a `submit` column: `render_to_image` after each frame (encode, GPU, wait, and a readback that is most of the 10 ms floor).

**What changed.**
- The touch sidebar is a cached view (`shell::TouchSidebar`, like the library sidebar): the Workspace's own render drops from 0.4 to 0.07 ms and the layout work with it.
- While the view moves (a drag step, a wheel or pinch step, until 160 ms after the last) the canvas paints `Detail::Pan` or `Detail::Zoom`: no dashed lines (kept in the cache and moved into place at the settle), no glyph tiles or count pills, at most 40 labels. A zoom step strokes only the lines the canvas shows, not the margin kept for a pan (a zoom restrokes every line each step); that cache entry serves only its exact view, and a pan after it strokes with the margin. One timer fires after the last step and the canvas draws the whole picture; nothing runs at rest (`an_idle_canvas_draws_no_frames`).
- Rest is unchanged: `the_rest_picture_returns_when_a_move_settles` compares the primitives painted at rest before a move and after it settles (and the Frame).
- `FDL_BASELINE=1` (devtools builds only) switches both off, so one binary measures before and after.

**Numbers** (same binary, A/B, quiet machine, loaded machines scale these up about 2.5 times, as batch 4's 9 ms were):

| | release before p50 / p95 | release after | dev before | dev after |
|---|---|---|---|---|
| drag (1,200 steps) | 4.84 / 7.55 | 2.20 / 3.17 | 7.6 / 11.4 | 3.2 / 4.3 |
| wheel | 4.4 / 7.9 | 1.6 / 3.2 | 12.7 / 14.7 | 3.6 / 5.6 |
| pinch | 7.1 / 9.7 | 3.7 / 5.7 | 9.8 / 11.6 | 5.6 / 7.2 |

Submit column (encode + GPU + readback), drag: 14.6 / 30 before, 13.5 / 22 after.

**Left.** Path binning is now the largest piece of a drag frame (about 0.8 ms of 2.2). The first drag step after keyboard use still redraws the whole window once: `design::focus::set_visible(false)` calls `window.refresh()` to hide the focus rings (a ring must hide; it is one frame, not a Workspace notify). Windows of 1324 px and wider use the library sidebar, already cached; the 1280 px bench is the Expanded case.

## Palette, folder page, save notifies and shared components (batch 5 of perf-shell-plan.md, 4 Dec 2026)

Measured by render counts (deterministic, `cargo test -p delu-pad --bin delu-pad --features devtools region_counts`). No release build was run for this batch (the worktree build policy allows scoped checks only), so there are no new frame times: the owner's consolidated run on main should fill the "after" column of the shell scene.

| Interaction | Before (by reading the code, and batch 2's counts) | After (asserted by a test) |
|---|---|---|
| Key in the palette field | Workspace, Sidebar, TopBar, StatusBar all render; rows computed on each of 4 calls per key | Palette 1; Sidebar, TopBar, StatusBar, Editor 0. Same for an arrow step and a row hover |
| Sidebar hover frame | Sidebar plus the folder page (the 5 ms paint behind the sidebar) laid out and painted | Sidebar 1, FolderView 0 and reused |
| Workspace notify with a folder page open | folder page inline | FolderView 1 (it follows what it shows) |
| A key in the note (schedule_save) | Workspace notified per key: TopBar, StatusBar and Sidebar render per key | one notify at the start of a burst ("saving…") or when the live title changed; none for the next keys |

**What changed.**
- `PaletteView` (`shell::Palette`): the palette is a cached region over the window. Its query, arrow steps and hovers call `Workspace::notify_palette`, which notifies the view and not the Workspace. `palette_rows` is memoised by (query text, library generation, case option): the empty-query recency list is sorted once per generation, and the four callers per key share one result. `ModalLayer` stays unused (the palette's field, focus and Esc handling still live on the Workspace; moving them is a larger change with no measured gain yet).
- `FolderView` (`shell::FolderView`): the folder page is a cached region. This is the "investigate caching the cards view" item: GPUI repaints every view on each frame but a cached view replays its recorded prepaint and paint, so the folder page's cards no longer cost layout and paint on a sidebar hover. The scene reuse GPUI offers is exactly this per-view replay; there is no whole-scene reuse.
- `schedule_save` compares before it notifies (status, live title). `mirror_note` the same. `entries.edit()` is no longer called when the title is unchanged, which also stops a sidebar model rebuild per key.
- `window.refresh()` removed from the menu rows' hover tracking (now `cx.notify(view)` of the view that painted the row, as `gpui/src/elements/animation.rs:447` does) and from `design::scroll::redraw` (the notify alone). Left as they are: `focus.rs` (the focus ring is global state drawn in every region), `toast.rs` (close), menu key navigation (`window.focus` itself calls `refresh`, in GPUI and in Zed), `delu_mobile/swipe.rs` and `layer.rs` (touch only), and `editor/scrollbar.rs`, `editor/text.rs` (editor files belong to the typing batch).

**Audit of the 54 `cx.notify()` sites of `app.rs`.** Per-frame or per-key paths: `schedule_save` and `mirror_note` (fixed). Per save: `flush` (one notify per save, needed for "saved"). Timers: `check_folders` returns before notifying when nothing changed; `relist` runs only on a changed folder shape. The rest are user-driven (clicks, menus, dialogs) or load events: a compare would save nothing.

**Test isolation.** The flake in `the_sidebar_builds_the_rows_in_view_and_rebuilds_on_change` came from `delu_mobile::metrics`: the layout, margin shape, margin width and "beside" flags were process-wide atomics, so a phone-size draw in a parallel test turned the sidebar off in this one. They are thread-local now (the UI thread is the only one that draws), so each test thread has its own.

**Harness scripts.** `sort_stable.py`, `manual_order.py` and `pins_order.py` were updated to the Delu sidebar (a folder row only unfolds; a folder's page opens from its card; back is `cmd-[`; the sidebar has no drag handlers and no 置顶 heading, so the sidebar, pin_drag, pin_undo, top_drag and top_undo cases are removed and pin order is read from the library's files). They could not be run here (a native launch is for the perf probes only): they compile (`py_compile`) and need a run on main.

**Not done in this batch.** The note-scroll items (glyph atlas warm-up on an idle tick, laid-out height cache, shaped-line reuse): the editor's list already splices by item key and GPUI's `List` keeps measured heights, and rebuilding visible items per frame is GPUI's list design; all three live in `editor/` and the glyph warm-up needs a paint-time hook, so they need their own batch with release profiles (the p95 targets 6 ms release and 10 ms dev cannot be judged without them). `ReaderState` as a model: the margin is already a cached view following the editor's `follow_key` and `reader_notify_margin`; its per-render clone of cards happens only when it renders.

## Autosave off the window's thread, editor frame keys (batch 6)

Autosave used to serialise the whole note on the window's thread: about 300 to 450 ms on the 1M-character "Perf Million" note, every 2 s of typing. It now runs on the background executor (`apps/delu-pad/src/autosave.rs`).

Design:
- `Store::save_writer` hands the job a Send copy of the library (`tree_writer`) plus the note's loaded, written and copied state. The job serialises (a splice against the disk text), writes the temp file and renames it, snapshots history and saves the index. The window's thread only clones the document (shared blocks) and spawns.
- One job at a time. `Store::adopt_saved` takes the writer's result back on the window's thread. Edits typed meanwhile bump `Workspace::edits`; the note stays dirty, and a new save is armed. The "saving..." / "saved" status follows the job, so order is kept: the later text is always written last.
- Anything that must read the disk (flush on quit, switching notes, tree writes pending, a file task busy, a preview, wasm/OPFS) waits for the job (`settle_autosave`) or uses the old synchronous `flush`. Wasm always takes the synchronous path.
- Finding: the 2 s poll in `refresh_external` ran a synchronous full save whenever the note was unsaved. That was the larger stall (`key backspace` step p95 40 to 45 ms); it now starts the background save.
- Editor frame: the outline/catalogue entries and item rows are keyed on a structure key (`struct_gen`), so typing in a paragraph no longer rebuilds them; a heading edit still does.
- Budget: `latency.autosave_main_ms` (max 40, proposed) from the `autosave main` row that `tools/perf/perf_run.py` collects.

Measured (release, devtools, noisy shared machine; before = base binary, after = this batch):

| metric | before | after |
| --- | --- | --- |
| autosave main-thread time (1M note) | 300 to 450 ms | 10 to 15 ms |
| `key backspace` step p95 | 40 to 45 ms | 10 to 13 ms |
| typing step p95 (`type x`) | about 1 ms | about 0.5 to 1 ms |
| editor render p95 while typing | 2 to 3 ms | 2 to 3 ms (noise-dominated, no measurable gain) |
| note scroll frame p95 | 3.7 to 7.5 ms | not improved, not claimed |

Not done: glyph-atlas warm-up and a laid-out-height cache (no paint-time hook was tried), so the scroll p95 target of 6 ms release is unproven. Timings vary run to run on a loaded machine; read them as ranges.

### Autosave with two windows, and what the job is handed (review of batch 6)

- One save queue per file (`crates/delu-doc/src/save_order.rs`, used by `Store::save_editor`): every save takes a ticket when its text is taken (a background job in `save_writer`, a window's own save at its call), and a file's writes go one at a time. A save whose ticket is below the last one written has been overtaken by another window's newer save: it writes nothing (`Superseded`), and the window saves again what it holds (a no-op when equal). `Store::adopt_saved` takes a job's baseline (`loaded`, `written`, the `title:` Delu wrote, modified time) only when that job is the newest write, so a late-landing job never restores an older baseline, and the 2 s check never reads the app's own save as an outside edit. A window whose own save is on its way is not made clean by a sibling's, and the 2 s check skips a note while a save of it is on its way.
- `save_writer` hands the job only what saving one page reads: that page's index entry, parsed entry, inode record and baseline text. A save re-reads the library's index under its lock, so the rest was never used. Layouts older than FORMAT 6 keep the whole copy.
- Measured on generated vaults (`tools/perf/gen_library.py --vault N`, `crates/delu-doc/tests/save_writer_cost.rs`, a dev build that is optimised): the window thread's cost of `save_writer`, and the extra memory held while the job runs.

| notes | before: main thread / extra memory | after: main thread / extra memory | job (off thread), before / after |
| --- | --- | --- | --- |
| 1,174 | 1.0 ms / 3.0 MB | under 0.01 ms / about 30 KB | 23 / 17 ms |
| 15,174 | 24 ms / 39 MB | under 0.01 ms / about 16 KB | 147 / 104 ms |
| 50,174 | 91 ms / 150 MB | under 0.02 ms / about 32 KB | 746 / 389 ms |

Landing a job (`adopt_saved`) costs the window's thread 0.04 to 0.05 ms at every size.

## B7: glyph atlas and laid-out line heights (5 Dec 2026)

Environment: Apple M5 Pro, 48 GiB, macOS 27.0.1, 1280 × 800 pt, Craft theme. Release
`-p delu-pad --features devtools` builds before and after, each in one run against the same
copy of `gen_library.py --md` (a 1,000,007-character `Perf Million` note and a 5,024-byte
`Perf Five KB` note). The scripted window is parked entirely off screen; `bench` calls
`window.draw` synchronously after each wheel event, so the frame figures are in-app CPU time.
Idle/RSS were sampled twice on each build, 6 s after opening the 1M note and then over 10 s
of `idle 10000` (0 draws on both builds). Other Delupad processes were up on this machine,
so idle figures are ranges, not a verdict.

The profile above split a scroll frame into about 20 % glyph rasterisation on atlas misses,
13 % shaping and 28 % Taffy/layout, with text entering the window twice a frame. Zed's
patterns used here: `prewarm_fonts` in
[text_system.rs](../../vendor/zed/crates/gpui/src/text_system.rs) prepares system font caches
off the hot path, [line_layout.rs](../../vendor/zed/crates/gpui/src/text_system/line_layout.rs)
keeps shaped lines across frames, and `ListState::layout_items` in
[list.rs](../../vendor/zed/crates/gpui/src/elements/list.rs) re-renders a list's visible items
twice a frame (the note page's own element does it once; the lists that remain are the phone
library and the folder pages). GPUI's atlas belongs to a window and `Window::paint_glyph` in
[window.rs](../../vendor/zed/crates/gpui/src/window.rs) was its only insertion point, so patch
0101 adds a bounded `Window::warm_glyphs` that fills tiles without drawing them. On a scroll
the editor shapes at most 512 distinct characters from the next 40 items on the frame after
the pointer moved the prepared range, and warms four horizontal subpixel variants. While the
page is still nothing is scheduled. `RichTextElement::request_layout` now keeps the shaped
lines and their row heights for at most 256 blocks, keyed by text, look and width, so a
scroll does not shape unchanged paragraphs twice a frame. Both bounds are in the code.

Frame p95 / p99 in milliseconds, before → after (worst step for each note in the last row):

| Note | Wheel step | p95 before → after | p99 before → after |
|---|---|---:|---:|
| 1M | notch 60 | 3.38 → 4.01 | 4.64 → 4.87 |
| 1M | fast flick 300 | 3.93 → 4.16 | 5.40 → 6.19 |
| 1M | trackpad 14, 2 | 1.96 → 1.91 | 2.21 → 2.21 |
| 1M | back −400 | 2.16 → 2.44 | 2.44 → 2.55 |
| 1M | back −120 | 0.79 → 1.04 | 0.92 → 1.32 |
| **1M** | **worst** | **3.93 → 4.16** | **5.40 → 6.19** |
| 5 KB | notch 30 | 5.86 → 2.51 | 10.15 → 2.94 |
| 5 KB | back −30 | 1.21 → 1.30 | 1.26 → 1.40 |
| 5 KB | trackpad 14, 2 | 1.31 → 1.18 | 1.48 → 1.39 |
| 5 KB | back −14 | 1.27 → 0.90 | 1.35 → 1.04 |
| **5 KB** | **worst** | **5.86 → 2.51** | **10.15 → 2.94** |

The 5 KB note has few distinct characters, so one warm-up covers it and the rasterisation
spikes disappear. The 1M note already had a low p95; warming costs a little there and p99 is
within run-to-run noise. The mixed `Perf Scroll Note` scene went from 4.96 to 4.30 ms worst
p95 (p99 6.78 → 10.44 on one noisy step). All three scenes are now under the 6 ms budget
`latency.note_scroll_p95_ms` in `cicd/budgets.json`.

The final merge was rechecked on the same machine at load average 43–46 (other builds running):
the 5 KB note's worst wheel p95 ranged from 4.20 to 8.70 ms and the 1M note's from 4.78 to
7.42 ms in three runs, with the old build showing the same kind of spikes (12.79 ms on one
5 KB step). The table above is the calm run; the budget assumes the reference setup, an idle
M-series Mac, as the other gates in `cicd/budgets.json` do.

Idle CPU (percent of one core) and memory on the 1M note, two runs of each build:

| | before | after |
|---|---:|---:|
| idle CPU | 0.48 / 0.74 % | 0.85 / 0.70 % |
| macOS physical footprint, mean | 130.9 / 141.7 MiB | 132.8 / 134.7 MiB |
| `ps` RSS | 198 MiB | 200 MiB |

The extra cache is bounded at 256 shaped blocks and the atlas holds tiles GPUI already
evicts; neither run shows growth at rest. The per-frame hit-test map is still cleared on
every draw, and idle draws remain 0.

Harness failures from the previous batch were in the tests, not the app: `sort_stable.py`
expected the sidebar to reorder with a page sort and used a missing `anchor page-view`; it now
reads the page's cards and opens the folder page from the palette. `pins_order.py` read
`pin_order` keys that an upgraded 0.1.14 library never writes; it now reads the sidebar's
Pinned list. `manual_order.py` started on a note half the time; it now sets `start_folder`
only for the top-level case and waits for the background listing before dragging cards.
All three scripts pass end to end.

Reproduce (the same temporary library as above):

```sh
cargo build --release -p delu-pad --bin delu-pad --features devtools
FDL_BIN=target/release/delu-pad python3 tools/harness/run.py \
  tools/harness/examples/perf-scroll-million.txt /tmp/delu-perf/library /tmp/delu-perf/million
FDL_BIN=target/release/delu-pad python3 tools/harness/run.py \
  tools/harness/examples/perf-scroll-5kb.txt /tmp/delu-perf/library /tmp/delu-perf/five-kb
grep -a bench /tmp/delu-perf/million/log /tmp/delu-perf/five-kb/log
```

## Perf HUD (5 Dec 2026)

An optional overlay for the two personal dev builds (`just dev` and `just dev-release`, both through
`scripts/mac-dev.sh`). The `perf-hud` feature is off by default and is in no release, CI or web
graph. In a perf-hud build, Settings › Developer holds the "Developer mode" switch (off by default)
and names the overlay's key, ⌘⇧P (Ctrl+Shift+P on a PC, rebindable in Settings › Shortcuts).
Developer mode shows the panel; the key hides and shows it while the mode is on.

| Line | What it reports | Source |
|---|---|---|
| `PERF · 60 Hz · n frames` | the display's refresh interval and the samples in the rolling window | `Window::refresh_interval`, GPUI's frame ring |
| `fps … · frame avg … ms` | frames per second from the interval between presented frames, and the mean draw time | present intervals on each `FrameSample` |
| `min · max · p95 · p99 ms` | the draw time (root layout through paint) over the last 240 frames | `render_counts::FrameSample` |
| `present … · max … ms` | the newest frame's platform draw: the scene walk, the GPU submission and the compositor hand-off; the max catches a present that blocked on a swapchain | `FrameSample.present_ns` |
| `over budget x of n (16.7 ms)` | frames whose draw passed one refresh interval (never under 8.33 ms; 16.7 ms when the display is unknown) | the same ring and budget rule as GPUI's profiler |
| `layout · prepaint · paint ms` | the split of the newest frame | three timers in `Window::draw_roots` |
| `input→paint … ms · p95 …` | from the start of an input dispatch that caused a frame to that frame's last paint | `Window::dispatch_event` and `frame_painted` |
| `cpu … · rss … MiB · wake …/s` | process CPU (one core is 100 %), physical footprint and wake-ups | macOS `rusage_info_v4` (`proc_pid_rusage`: package-idle and interrupt wake-ups); Linux and Android `/proc/self/stat` and `/proc/self/status` (context switches are the kernel's wake-ups); the browser reads no process |
| `atlas … · lines …` | glyph-atlas and shaped-line cache hit rates since the overlay was turned on | atlas lookups in `AtlasState::get_or_insert_with` (glyph tiles only) and line-cache lookups in `layout_line` and `layout_wrapped_line` |

**Present is not the app's draw.** `frame avg` is `Window::draw_roots` (layout through paint);
`present` is the platform's draw after it — the scene walk, the GPU submission and the wait for a
compositor drawable — and `fps` comes from the intervals between presents, not from the draw ring.
On a 120 Hz display the sidebar's 300 ms close read fps 73.9, present 15.3 ms (max 43) and frame
avg 1.1 ms (owner, 7 Dec 2026, a `just hot` debug build). One 120 Hz interval is 8.33 ms, so
presents landed about 1.6 intervals apart while the app's own frame used an eighth of one. The wait
is in `surface.get_current_texture()` (`vendor/zed/crates/gpui_wgpu/src/wgpu_renderer.rs`): on
macOS 14 and later a `CADisplayLink` only paces the window, and the renderer acquires a drawable and
presents at once (`vendor/zed/crates/gpui_apple/src/display_link.rs`), so a frame that arrives close
to a vsync waits for the next free drawable. That is compositor pacing, not app work: the
hot-patch build does not change it (only `delu-pad` is unoptimised; the GPU crates are
`opt-level = 3`), and a release build presents through the same path.

**Cost.** With the feature off, none of the code is compiled. With it on and a build that never
turns developer mode on, `render_counts::set_frame_recording(false)` leaves each hook as one
thread-local branch, and the HUD builds no element. While shown, the frame ring is a fixed
`[FrameSample; 240]` (24 bytes a frame, written in place), the text is rebuilt every 320 ms into a
reused buffer and a fixed `[u32; 240]` scratch array, and the process counters are read at most once
a second. Nothing schedules a timer or calls `cx.notify`: a frame that is already happening draws the
HUD, and an idle window draws none, so its numbers simply stop changing. The HUD's own text shapes at
3 Hz, and its lines hit the shaped-line cache on the frames in between.

**What GPUI does not expose.** There is no public per-frame timing, draw-phase split, input latency
or cache-statistics API (the `profiler` feature has histograms, but they are cumulative, behind
another feature, and not a rolling window the UI can read cheaply). The numbers above come from the
`render-counts` counters Delu already carries (vendor patch 0099), extended in the same patch. What
upstream could offer instead: `Window::frame_samples(ring)` returning draw and phase times and the
present intervals of the last few frames, `Window::input_to_paint` for the last input-driven frame,
`TextSystem::cache_stats` and `PlatformAtlas::hit_rate` (or a per-window stats object), and a present
callback an overlay can read without scanning the scene. A public API would make the overlay a
plain consumer instead of a vendored patch.

**Measurement.** Environment: Apple M5 Pro, 48 GiB, macOS 27.0.1. One `perf-hud` debug binary
(`cargo build -p delu-pad --bin delu-pad --features perf-hud`), a fresh scratch library of one note
per run, the window never focused, 30 s measured after 20 s of warm-up and then 20 s after 15 s in
a second pair. The probe is `tools/perf/idle_probe.py target/debug/delu-pad short`, with
`--prefs '{"developer_mode": true}'` for the overlay-on run; the probe now accepts extra preference
keys and reports `wakeups_per_s` from `rusage_info_v2`. Every overlay-on run logged
`perf-hud: overlay shown`; the overlay-off runs did not.

| | HUD off | HUD on |
|---|---:|---:|
| idle CPU, visible (30 s / 20 s) | 0.117 / 0.119 % | 0.119 / 0.119 % |
| physical footprint (30 s / 20 s) | 52.8 / 53.0 MiB | 52.7 / 52.9 MiB |
| wake-ups, visible (30 s / 20 s) | 7.13 / 7.26 per s | 7.30 / 7.17 per s |
| wake-ups, hidden (30 s / 20 s) | 7.43 / 6.97 per s | 7.09 / 7.57 per s |

The differences are inside the spread between two runs of the same build: at most +0.002 points of
CPU, −0.1 MiB of footprint, and −0.13 to +0.17 wake-ups a second, against 6.97 to 7.57 a second
across all four measurements. The overlay adds no timer and no draw of its own, so the probe's
wake-ups and CPU are the app's own; the ring and cache counters cost one switched-off branch per
hook while the overlay is hidden. (A `perf-hud` debug build also carries GPUI's `render-counts`
feature with the overlay off, so this compares the overlay against the same counters it uses.)

Re-checked after the GPUI snapshot moved to Zed `0b8d056a5f` (Taffy 0.16): the 20 s run gave HUD off
0.112 % CPU, 52.3 MiB and 7.16 wake-ups a second against HUD on 0.110 %, 52.2 MiB and 6.96 (hidden:
0.122 % / 7.28 against 0.112 % / 7.43), so the overhead is unchanged. The phase split was checked
directly by `app::render_tests::perf_hud_frame::a_drawn_frame_reports_its_phases` (feature
`perf-hud`): it draws a workspace, reads the frame ring and asserts that request layout, prepaint
and paint are each non-zero and together no longer than the frame's draw time. Taffy 0.16 still
lays out during prepaint, so the three readouts keep the meaning they had.

⌘⇧P was checked against every default binding (`shortcuts::tests::perf_hud_key_is_shift_p_alone`
and a search of the key tables: nothing else uses ⌘⇧P or Ctrl+Shift+P). In Vim mode ⌘ is passed
through untouched; off the Mac Vim sees Ctrl+Shift+P as an unknown Ctrl chord and ignores it in
Normal, Visual and Insert (`editor::vim::tests::ctrl_shift_p_is_left_to_the_window`), so the window's
binding still runs.

## Opening a note: "Linked here" off the open path (5 Dec 2026)

`latency.open_note_ms` was over its 100 ms target: 158-162 ms on the reference setup
([gpui-sync audit](../audits/gpui-sync-native-2026-12-05.md)), and 150.8 ms on this machine before
the change below. Temporary phase marks in `Workspace::render_root` (a throwaway devtools build,
removed again) showed where it went: of the opening frame's root render, `sync_sidebar_state` took
**75 to 126 ms** on the five benched opens (75.0, 87.0, 99.2, 108.5 and 126.1 ms), and the rest of
`render_root` 0.3 ms. That call ran `shell_backlinks`, which read **every Markdown file in the
library** to look for `[[the open note's name]]` with a whole-text search, on every open: 5,000 file
reads per open in the perf vault.

The listing already parses every note once and keeps its `[[…]]` links in `Parsed::files` (the
`delu-wiki:` hrefs of `file_links`). `Store::wiki_backlinks` now reads those in memory (no file is
read), `SharedStore::wiki_backlinks` takes them across the open top-level folders, and
`shell_backlinks` filters the entries by them. A save drops the note from the listing's parse until
the next list, so a note saved since then would have lost its links here: the sidebar's `Shell`
keeps the `[[…]]` targets of the last 64 notes saved with links (`markdown::wiki_links`, a walk
over its links and embeds, in the autosave's background task), each with the modified time its
save wrote, and takes one only while its entry still says that time. An outside edit, or the next
listing, puts the parse back in charge. The rule is the old one (`[[stem]]`, `[[stem|alias]]`, and
the embed `![[stem]]`); wiki syntax in a code span no longer counts, because it is not a link. No structure
grows with the library: the overlay is bounded, and an idle window still draws nothing.

### Measurement

Apple M5 Pro, 48 GiB, macOS 27.0.1, a busy machine (other agents built through the shared queue
during the runs, so treat the frame figures as data points). Window 1280 × 800 pt, Craft theme, a
fresh copy of the perf bench vault (`gen_library.py --vault 5000` plus "Perf Ten Thousand Words" and
"Perf Short") per scene, `DELU_HOME` in a temp folder. Builds: `cargo build --release --locked -p
delu-pad --bin delu-pad --features devtools`, one from the tree with the changes stashed (`e39d569b`)
and one from the tree with them. `python3 tools/perf/perf_run.py bench --binary <build>`; the open
median is the median of the five `step + frame` pairs, as the DAG computes `latency.open_note_ms`.

| Metric (DAG key) | Before | After | Budget |
|---|---:|---:|---|
| Open a note, step plus first frame, median (`latency.open_note_ms`) | 150.82 ms | **10.89 ms** | < 100 ms |
| Open, the five samples (ms) | 125.6, 137.5, 150.8, 164.3, 168.9 | 9.3, 9.8, 10.9, 12.1, 13.5 | |
| Opening step alone, p50 (ms) | 2.89 to 4.61 | 1.96 to 2.57 | |
| Typing frame p95 (`latency.typing_p95_ms`) | 5.84 ms | 4.39 ms | < 8 ms |
| Typing key step p95 (`latency.typing_step_p95_ms`) | 0.33 ms | 0.25 ms | < 8 ms |
| Note scroll, worst wheel p95 (`latency.note_scroll_p95_ms`) | 5.36 ms | 3.40 ms | ≤ 6 ms |
| Scroll p95 (`latency.scroll_p95_ms`) | 2.10 ms | 2.16 ms | ≤ 16 ms |
| Search keystroke (`latency.search_keystroke_ms`) | 4.50 ms | 3.76 ms | < 50 ms |
| Autosave, worst window-thread slice | 9.2 ms | 9.0 ms | |
| Idle draws, shell and Graph, and after typing | 0 | 0 | 0 |

Opening fell about 14x, to a tenth of the budget. Typing and scrolling are not on the changed
path; their moves (5.84 → 4.39 ms and 5.36 → 3.40 ms) are within the spread of a busy machine, and
both stay well inside their budgets. The autosave's background task now walks the saved document
once more for its `[[…]]` links, off the window's thread; the save's window-thread slices stayed at
9.0 ms. Still on the first open of a window, outside this median: building the reader's mirror over
up to 500 sibling notes (49 ms in the phase run). That is the reader's own open cost, not the
sidebar's, and is not counted by `latency.open_note_ms`, which times the step and first frame after
Enter.

Reproduce:

```sh
cargo build --release --locked -p delu-pad --bin delu-pad --features devtools
python3 tools/perf/perf_run.py bench --binary target/release/delu-pad
# read the open rows: step p50 + frame p50, median of the five
```

## The sidebar's move (motion v2 step 3, 6 Dec 2026)

The sidebar's room no longer changes on the frame of the toggle. `motion::Progress` runs a
reversible 0→1 move (Playful: a 0.70 spring over 300 ms; Gentle: 200 ms in, 140 ms out; Off:
instant); the page keeps the width it had and glides by a prepaint x offset (`motion::slide_x` over
`Window::with_element_offset`, the call `Arrive` already used); the room is laid out once, on the
frame the move lands, and a second toggle turns the move around from its current progress. T3's
bent edge is one 15 px canvas strip (`paint_bend`) drawn only while a Playful move is in flight.

**No relayout per frame.** The pane width, the margin shape and the editor's layout all read
`Progress::shown()`, which does not change until the move lands; the only per-frame value is `p`,
and it reaches the screen through a paint translate, not a layout. Two render tests pin the dev
clock and assert it: `app::render_tests::sidebar::the_sidebar_glides_the_page_without_relaying_it_out` (at
75 ms of a Playful toggle the text column's box is still 620 wide and its painted x is exactly
the closed x plus `metrics::slide()`) and
`a_second_sidebar_toggle_turns_the_room_around` (the slide keeps its value on the turn's first
frame, then falls back to 0, with one relayout when the room lands).

**Frame cost, web build.** The quick web build (`scripts/web-dev.sh`; release profile without
wasm-opt) in the Orca browser at 1440×900, Playful, the move stepped with the dev clock (freeze 0,
one ⌘\\, then 0→300 ms in 30 ms steps). `requestAnimationFrame` was wrapped to time each callback,
which is the app's draw for that frame:

| | value |
|---|---|
| Frames sampled during the move | 12 |
| Draw, median (ms) | 3.7 |
| Draw, max (ms) | 5.7 |
| Frames over 8.3 ms / 16.7 ms | 0 / 0 |
| Frames over 16.7 ms in the palette's 240 ms arrival, same probe (step 2) | 0 |

A transition frame costs the same as a quiet frame in this build (the whole window's draw is 2 to
6 ms): the extra work of a frame is one translate and, at Playful, one 8-point path. No Taffy
pass, no `shape_text` and no glyph rasterisation is added by the move. The native 120 Hz gate is
not measured here; the native app runs only through the owner's perf probes (`cicd/perf.yaml`),
and its idle gate is unchanged.

**What the web probe cannot show.** The tab is a background tab, so the browser throttles its
animation frames to about 1/s: the cadence of the move in a foreground tab is not readable there,
and neither is the idle cadence (the throttle keeps one tick a second whatever the page does). The
"no frames at rest" rule is kept in the code (`Progress::moving()` asks for a frame only in
flight; the frame that lands settles it, and the next frame asks for nothing) and covered by the
render tests and the existing native idle gate.

**Screenshots.** `docs/screenshots/motion/sidebar-mid-1440.png` is the move frozen at 50 ms (the
page glided right, the sidebar half in, its edge bowed), and
`sidebar-drawer-mid-820.png` is the tablet drawer at 60 ms of its own move, the behaviour at
that width (recorded before the drawer's flow: the drawer no longer overshoots, and its leading
edge carries the same bow).

## Web startup (6 Dec 2026)

The web build loads in phases, and each is marked in the page: the wasm fetch, the streaming compile
and the instantiate (`platforms/web/index.html`), then the Rust entry, the library restore (and, on
a first visit under an origin, the bundle's unpack and its first save), the embedded fonts, the
app's init, the window and the first render (`apps/delu-pad/src/startup.rs`). A debug-api build (the
FAST watch build) exposes them as `__delu.startup()` and logs one `startup marks ms:` line to the
console; every build, release included, marks the first render. The first render is the element
tree of the first frame; gpui_web draws it into the canvas in the same call (at the window's size
once the ResizeObserver has reported it). A page-side `frame:first` mark records the first canvas
with its real backing size (the CSS box at the device pixel ratio) for a build without Rust marks.

Measured in the Orca browser on this Mac, one tab at a time, the measured tab fronted. A fresh
origin is a new port pointing at the same build: no saved library, nothing cached. The library is
the demo (`?lib=delu-demo`, 240–259 files in the saved tree). Release: `scripts/web-build.sh`,
`wasm-opt -Oz`, 21.5 MB of wasm. FAST: `FAST=1 platforms/web/build.sh`, no `wasm-opt`, 50.4 MB.

| Metric | Before (main watch build, 8791) | After, watch (FAST) | After, release (wasm-opt) | Target |
|---|---:|---:|---:|---:|
| First render, fresh origin | 112 s (QA run; 119 s and still 1×1 on a re-check) | 0.28 s | 0.21 s | < 3 s |
| First render, warm origin | 5–10 s (QA run) | 0.15 s | 0.09 s | < 1.5 s |
| wasm fetch + compile | | 0.05 s cold, 0.04 s warm | 0.03 s cold, 0.02 s warm | |
| library restore, 240 files | | 0.01 s cold (no saved library), 0.05 s warm (browser read 0.02, seeding 0.03) | 0.02 s warm (browser read) | |
| bundle unpack, first save | | 0.05 s unpack; save 0.7 s, after the first frame | | |
| fonts and app init | | 0.01 s (fonts 0.001 s) | | |
| window to first render | | 0.03 s (app init to it 0.05 s) | | |

One earlier FAST cold run took 5.42 s, 4.07 s of it in the wasm fetch and compile against a cold
HTTP cache on a busy machine; the run above (0.28 s) is the same build with the wasm cached.

Mark series, ms from navigation (`__delu.startup()` for FAST, `delu:*` performance marks for
release):

```text
FAST cold, fresh origin (127.0.0.1:8851)
wasm:fetch 70, wasm:headers 76, wasm:compiled 115, web:main 127, restore:start 132,
wasm:ready 133, restore:loaded 170 (0 files), seed:fetch 170, seed:got 175 (75 KB),
seed:unpacked 216, web:run 216, save:start 218, app:init 231, fonts 231,
app:init-done 237, app:start 245, render:first 279, save:done 934 (196 entries)

FAST warm, saved library (127.0.0.1:8851, reload)
wasm:fetch 15, wasm:headers 17, wasm:compiled 54, web:main 57, restore:start 57,
wasm:ready 58, restore:browser 77 (260 files), restore:opfs 108 (240 files),
restore:loaded 109, web:run 112, app:init 119, fonts 119, app:init-done 121,
app:start 126, render:first 147

release cold, fresh origin (127.0.0.1:8850)
wasm:fetch 77, wasm:headers 84, wasm:compiled 103, wasm:ready 113, render:first 210

release warm, saved library (127.0.0.1:8850, reload)
wasm:fetch 16, wasm:headers 17, wasm:compiled 33, wasm:ready 37,
restore:browser 56 (259 files), render:first 92
```

What the fixes changed, cheapest first:

- **The wasm was fetched twice.** `index.html` preloaded it as `as=fetch crossorigin` while the glue
  fetched it without `crossorigin`, so the preload was never reused: two resource entries with the
  same content-hashed URL, 50,354,326 bytes each in a FAST build. The page now fetches the
  content-hashed URL itself and hands the `WebAssembly.Module` to `init`; there is one request, and
  its fetch, streaming compile and instantiate are marked (`wasm:*`).
- **The first visit waited for the whole seed to be written to browser storage.** On a fresh origin
  `storage::save_all` wrote every file of the seed (a few hundred) to OPFS before `run()`, one
  `createWritable`/close round trip per file. The first frame no longer waits for it
  (`save_all_later`, and `persist.js` writes eight at a time); the cold series above shows the save
  finishing 0.65 s after the first render, off the first-frame path.
- **The restore is read once, in parallel.** `readTree` walks the saved tree with `Promise.all` per
  folder; the Rust side seeds the in-memory tree in one pass. 240 files cost 0.05 s here. No lazy
  restore: on the demo the whole tree is cheaper than opening one note would be.
- **Fonts and the app's init are not a cost.** The 15 embedded faces are registered with the text
  system in 1 ms, and nothing waits on `document.fonts`; `init_app` finishes in 8 ms.
- `scripts/web-dev.sh` already served through `scripts/web-serve.py` (no-cache, `application/wasm`)
  in this tree; 8791's plain `python3 -m http.server` was started by hand.

A tab the browser is not compositing gets no animation frame and no ResizeObserver callback (both
run in the rendering steps), so its canvas keeps its 1x1 backing store until the tab is shown; that
is the browser's behaviour, not a wait in the app. Paint does not depend on rAF: the ResizeObserver
that learns the canvas's size calls `request_frame` synchronously
(`vendor/zed/crates/gpui_web/src/window.rs`, the closure from `create_resize_observer_closure`), so
the resized frame is drawn inside the observer callback, before the browser paints; rAF carries
only demand-driven frames afterwards. On this run the Mac's screen was locked: a tab that was not
fronted sometimes missed the rendering step and its first render came when it was fronted, which is
why each number above names a fronted tab.

Reproduce:

```sh
FAST=1 platforms/web/build.sh target/web-dev-fast && scripts/web-build.sh target/web-release
python3 scripts/web-serve.py --directory target/web-dev-fast --port 8843 --bind 127.0.0.1
# open http://127.0.0.1:8843/?lib=delu-demo in the Orca browser (front the tab), then:
#   __delu.startup()                     a debug-api build: every phase, with counts
#   performance.getEntriesByType("mark") any build: delu:frame:first, delu:render:first
```

## Android at rest: the run loop sleeps in the looper (6 Dec 2026)

The Android backend polled `ALooper_pollOnce` with a 16 ms timeout even when no window work was
due, so an idle app woke about 60 times a second and drew nothing. Vendor patch 0108 makes the loop
block with no timeout when no frame run is due. The foreground mailbox now carries the app's
`AndroidAppWaker` and wakes the looper from `send` (GPUI timers and cross-thread dispatches) and
from `signal_stop`; `PlatformWindow::frame_waker` wakes it when GPUI invalidates outside a frame;
input, lifecycle and surface events wake it from the OS. The display-interval grid from 0107 still
paces an animation (33 ms cap while the window is inactive), and an idle window still presents no
frame.

**Environment.** The `delu_phone` AVD (`sdk_gphone64_arm64`, API 36, 1080 × 2400) on an M-series
Mac; debug APKs from this tree (`scripts/android-build.sh`, installed with `adb install -r -d`).
The same note was open with the soft keyboard up and the caret focused; counters were read 20 s
after launch, with no input during the windows. The app's Rust loop is the thread named
`android_main`.

**Method.** Read the per-thread counters, not `/proc/<pid>/status`: on Android the process file
reports only the thread-group leader (it stayed at 181/283 context switches while `android_main`
took 500 more), so that figure misses the loop entirely. Voluntary context switches are the
wake-ups; CPU is user plus system ticks from `/proc/<pid>/task/<tid>/stat` (100 ticks a second).

| Metric | Before (16 ms heartbeat, 0107) | After (blocking, 0108) |
|---|---:|---:|
| `android_main` voluntary context switches | 52.5 /s (525 in 10 s; 1,579 in 30 s) | 14.6 /s (147 in 10 s; 439 in 30 s) |
| `android_main` CPU (one core = 100 %) | 1.1 % (10 ticks in 10 s; 34 in 30 s) | 0.3 % (3 ticks in 10 s; 10 in 30 s) |
| Frames presented while idle | 0 | 0 |

The heartbeat is gone: the loop is blocked in `ALooper_pollOnce(-1)` between real events. The
14.6 wake-ups a second that remain are the app's own timers, each of which the mailbox waker now
delivers: `local_files::deliver` and the editor's countdown tick (250 ms each), the theme watch
(800 ms), the 2 s app loop and folder-shape checks, and the editor's 250–800 ms housekeeping.
Those are scheduled work, not polling; the next step for idle power would be to make the two 250 ms
loops event-driven.

Reproduce (10 s window):

```sh
adb shell sh -s <<'SH'
pid=$(pidof app.delu.pad)
t=$(for x in /proc/$pid/task/*; do [ "$(cat $x/comm)" = android_main ] && basename $x; done)
a=$(awk '{print $14 + $15}' /proc/$pid/task/$t/stat)
v0=$(awk '/^voluntary_ctxt_switches/ {print $2}' /proc/$pid/task/$t/status)
sleep 10
b=$(awk '{print $14 + $15}' /proc/$pid/task/$t/stat)
v1=$(awk '/^voluntary_ctxt_switches/ {print $2}' /proc/$pid/task/$t/status)
echo "wakeups/s $(( (v1 - v0) / 10 )), ticks in 10 s $(( b - a ))"
SH
# 10 ticks = 100 ms of CPU in 10 s = 1.0 % of one core.
adb shell 'dumpsys gfxinfo app.delu.pad | grep "Total frames rendered"'
```

The emulator cannot show a 120 Hz panel; the frame-rate work and the phone check are in the
Perf HUD section (`display 120 Hz` and the measured `fps` during an animation).

## Android while scrolling: frames on the display's vsync (6 Dec 2026)

The owner's phone (Oppo Find X9 Pro, 120 Hz; personal APK `0.1.0+25d8d53`) reported 45.6 fps while
scrolling a note, with 240 frames in the ring, a frame that cost 2.9 ms on average and **none** over
the 8.3 ms budget (`0 of 240`). Process CPU was 30.1 %, RSS 313 MiB, wake-ups 9.78/s. Our work was
not the bottleneck: the frames were not reaching the display.

**What the numbers said.** Nothing in the frame was slow (2.9 ms of an 8.3 ms budget, none over),
so the missing time was outside our frame code and the frames were not coming from the display —
the loop had no vsync source and GPUI's two frame hooks were dead (both below). The atlas line
(`99.9 %`) is a *hit rate* — the share of glyph lookups answered by the atlas, not how full it is —
so it says the atlas was being reused, not evicted. `lines 28.4 %` is the two-frame shaped-line
cache's hit rate, and a scroll into new text misses by nature; both costs sit inside `paint`
(1.2 ms). The HUD's `wake` figure is `/proc/self/status`, which on Android is the process's
thread-group leader (the Java UI thread), not `android_main`, so it does not describe the loop; the
loop's own counters are the ones measured below.

**Cause 1: the platform's frame hooks were not wired.** `AndroidWindow` implements
`PlatformWindow::schedule_frame` (0107's frame demand) and `frame_waker` (0108's "wake the sleeping
loop"), but `AndroidWindowHandle` — the object GPUI actually holds, `open_window` returns it and
`App` stores it — forwarded 50 of the trait's methods and not those two. The trait's defaults (`no-op`,
`None`) swallowed both. So, in code that shipped: the 0107 interval grid never saw a demand and
never paced a frame, and an invalidation never woke the loop. The old `run` loop hid it by calling
`dispatch_request_frame` on every turn of the loop; frames therefore followed input events and the
loop's own 16 ms heartbeat, and a 120 Hz panel was only ever fed as fast as touches arrived.

**Cause 2: nothing asked the display for a frame.** Even with the hooks wired, the loop had no vsync
source. 0107's grid computed `next_due` from *after* the last frame (`max(now, due) + interval`)
and ALooper takes a whole-millisecond timeout (8.333 ms at 120 Hz becomes 9 and 8 ms alternating), so
the frame's own cost plus present time landed past the deadline often enough to cost a whole vsync.
Zed paces macOS from a `CADisplayLink` that runs while frames are needed; Android's equivalent is
`AChoreographer`, which Flutter and Skia use for the same reason.

**Fix (vendor patch 0109).** `VsyncClock` owns the frame source: a helper thread with its own
`ALooper` holds an `AChoreographer`, posts one frame callback per requested frame and wakes the app
thread from it. The loop arms it while `has_frame_demand` is set, clears the demand when the frame is
served and draws on the callback, so a frame lands on the compositor's grid at whatever rate the
panel is running. A frame that overruns loses its own slot instead of delaying the next, and an idle
window posts no callback. Input that arrives between ticks is drawn at once (once per tick), as
`gpui_macos`'s `draw_after_input` does, so a keystroke or a finger's move is not held for a whole
refresh; the present still waits for the next vsync. The helper thread exists because a source
dispatched inside `ALooper_pollOnce` comes back as `ALOOPER_POLL_CALLBACK`, which `android-activity`
logs at error level on every frame; its own `poll_events` stays the only way to pump the activity,
so the clock gets a looper of its own.

**Environment.** The `delu_phone` AVD (`sdk_gphone64_arm64`, API 36, 1080 × 2400, 60 Hz, Vulkan on
llvmpipe) on an M-series Mac; debug APKs from this tree (`scripts/android-build.sh` with
`--features perf-hud`, `adb install -r`), the long scroll note open, soft keyboard down. The emulator
cannot present at 120 Hz, so it cannot show the phone's failure directly; judge the cadence and the
lost vsyncs.

**Method.** `dumpsys SurfaceFlinger --timestats -clear`, then six 500 ms `input swipe`s (3 s of
continuous scrolling), then `--timestats -dump`: `totalFrames`, `totalP2PTime` (present-to-present)
and the `presentToPresent` histogram are SurfaceFlinger's own view of what reached the display. CPU
is `user + system` ticks of `android_main` from `/proc/<pid>/task/<tid>/stat` (100 ticks a second).
The HUD is read from a screenshot after the same burst of eight 700 ms swipes.

| Metric | Before (0107 + 0108) | After (0109) |
|---|---:|---:|
| Frames the app presented while scrolling (HUD, 240-frame ring) | 130.0 a second | 59.8 a second |
| Frames SurfaceFlinger latched, 3 s of scrolling | 188 (3008 ms, 62.5 fps) | 189 (3019 ms, 62.6 fps) |
| One 4 s drag: presents / present-to-present | 244 / 3913 ms (62.3 fps) | 245 / 3926 ms (62.4 fps) |
| `android_main` CPU, 4.93 s of scripted scrolling | 444 ticks (4.44 s, 90 % of one core) | 225 ticks (2.25 s, 46 %) |
| `android_main` voluntary switches in that scroll | 53 | 830 |
| HUD process CPU / RSS | 96.6 % / 209 MiB | 57.0 % / 209 MiB |
| HUD frame work: average / max / p99 | 0.8 / 4.3 / 1.6 ms | 1.1 / 7.2 / 2.9 ms |
| HUD input→paint: last / p95 | 4.3 / 1.1 ms | 12.8 / 10.2 ms |
| Idle: presents / `android_main` wake-ups / CPU | 0 / 16 per s / 0.3 % | 0 / 16 per s / 0.2 % |
| `ALOOPER_POLL_CALLBACK` error lines in logcat | — | 0 |

The two halves of the bug show up in that table. **The app presented 130 frames a second on a
60 Hz display**: 60 of them were shown, the rest were latched over by the next vsync, and the main
thread spent 44 ms of every 50 ms of the scroll producing them (llvmpipe renders in software on the
emulator, so the figure is the whole render, not just our frame code; the phone's 30 % is the same
shape with a real GPU). **The loop never slept** (53 switches in 4.9 s): it drew whenever input woke
it and went straight back to work. After 0109 it presents once per display frame — 59.8 a second,
SurfaceFlinger's 62.6 — on 46 % of a core, and sleeps between frames (830 switches: one per vsync
and one per input batch).

`input→paint` reads higher because it now includes the wait for the frame start: the draw happens
when the compositor begins the frame (or at once, for the first input of a period), so the 12.8 ms
is mostly waiting, and the frame it produces is the one that vsync latches. Before, the draw began
with the input and the present could still wait a whole refresh — and there were 2.2 presents per
display frame, most of them thrown away.

At 60 Hz the app was already reaching the display during a fast scripted drag, so SurfaceFlinger's
fps barely moves between the halves; what changes is where the frames come from and what a frame
costs. The phone's 45.6 fps is the same bug with half the budget: the loop presented whenever input
woke it (2.2 presents per display frame here), so at 120 Hz each of those presents was one more
chance to miss the 8.3 ms deadline, and the work of the presents the display never showed was spent
anyway. With one frame per display frame, drawn when the compositor schedules it, the same 2.9 ms of
work leaves 5.4 ms of the 8.3 ms budget unused.

**Which threads spend the CPU.** Not a driver thread and not the IME: `simpleperf record -e
cpu-clock` during a scroll put 47 of 49 samples on `android_main` (the thread that runs the loop,
GPUI's draw and, on the emulator, llvmpipe's software rasterisation), and `top -H` agrees. The
`wgpu-atlas-reclaim` thread, the IME and the mailbox threads took no measurable share. So the 30 %
the phone reported was our own loop presenting frames the display never showed, at twice the
display's rate.

RSS (209 MiB on the emulator, 313 MiB on the phone) is the debug build, not the atlas: `dumpsys
meminfo` attributes 133 MiB of RSS to code, of which the 67 MB `libdelu_pad.so` alone is mapped
straight out of the APK (the release APK is 23.5 MB for the same code); the native heap is 27 MiB
(font caches, the atlas pages and their upload scratch), `.jar` mmap 44 MiB is the Android
framework, shared with every process. Nothing there grows while scrolling.

Atlas growth is page-at-a-time and bounded, as on Zed's other backends: a packed page is 1024² (R8,
1 MiB; RGBA8, 4 MiB for subpixel and colour), a new page is allocated only when the last has no
room, a page whose tiles are all released is freed once the GPU has finished with it (the
`wgpu-atlas-reclaim` poll), and at most 16,384 tiles are packed into one page. A 2.6× phone needs
about a page for a screen of body text, and the 100 % hit rate during a scroll says the pages were
reused rather than re-rasterised.

The HUD's panel is now opaque (`Token::Raised`, no alpha): at 86 % the note's text showed through and
the figures stopped being readable over dense text.

Reproduce: the six-swipe measurement is the one above. `--timestats` needs no root on the emulator;
`input swipe` at the same coordinates and duration makes the runs comparable. The idle row's
wake-up figure was measured before the next section's idle-timer change; with it, `android_main`
wakes 0.1 times a second and the `gpui-vsync` helper none at all.
## Idle timers become OS events (6 Dec 2026)

Vendor patch 0108 made the Android run loop sleep when nothing was due, but the app still ran five
periodic timers, and the picture sweep ran every 2 s even with no picture. Each waits on a signal
now:

| Was | Now |
|---|---|
| `local_files::deliver`, a 250 ms loop | a `futures` channel sent by `push_urls` (a Finder open, a `delu://` link) |
| the editor countdown, a 250 ms loop | one wake at the countdown's own next digit change while it is drawn (`countdown_arm`), stopped when none has time left |
| `settings::watch_themes`, an 800 ms `stamp()` | the theme folder in the window's `PathWatcher`; the *system* appearance was already event-driven (`Window::observe_window_appearance`, macOS `view_did_change_effective_appearance`, web `prefers-color-scheme`, Android `ConfigChanged`) |
| the 2 s loop in `app.rs` (top-folder presence, folder shapes, the open note's metadata) | one `notify` watcher per window (`fs_watch`) over each top-level folder (recursive), its parent, `folders.json`'s folder and the theme folder; the same checks run once per debounced batch |
| `follow_folder_list`, a 2 s look at `folders.json` | the same watcher; one look at start and on a batch |
| the picture sweep, 2 s | poked by a finished decode; sleeps with no decoded picture |
| the reminder panel, a 30 s ticker | armed when the panel opens, stops when it closes |

The remaining fallback is a top-level folder missing from the disk (an unplugged disk): no watcher
can report its return, so the old 2 s look stays for as long as one is missing. A watcher that
cannot start (permissions, the platform refusing it) also keeps that cadence.

**Prior art.** The app's `delu_sync::watch::LibraryWatch` (`delu_native::VaultWatcher`, `notify`,
debounced) and `sync_start`'s `next_wait` + one mpsc wake; GPUI's appearance observers above. The
new general watcher is `delu_native::PathWatcher`, the same OS events with no vault mapping.

**Android.** The `delu_phone` AVD (`sdk_gphone64_arm64`, API 36), one note open with the keyboard
up, 20 s after launch, no input during the windows, on the tree that also has 0109's vsync clock.
The app's loop is the `android_main` thread; `/proc/<pid>/status` reports only the thread-group
leader, so its own file is read. The 0109 helper thread (`gpui-vsync`) is parked in its looper when
idle: 0 voluntary switches in both windows (no callback is posted), and every thread of the process
togethered moved 1 time in 10 s and 6 times in 30 s. `dumpsys gfxinfo` counted 1 frame, from the tap.

| `android_main`, 30 s window | Before (main + 0108) | After |
|---|---:|---:|
| Voluntary context switches | 15.7 /s (470) | 0.1 /s (0 in 10 s, 3 in 30 s) |
| CPU (one core = 100 %) | 0.33 % (10 ticks of 10 ms) | 0.0 % (0 ticks in 10 s, 2 in 30 s) |
| Frames drawn at rest (`dumpsys gfxinfo`) | 0 | 0 |

**macOS.** `python3 tools/perf/idle_probe.py <binary> short --warmup 30 --seconds 20
--hidden-seconds 10` on a debug binary, scratch library in a temporary `DELU_HOME`; before is main
(`db51023d`), after is this change.

| `short`, visible | Before | After |
|---|---:|---:|
| CPU | 0.133 % | 0.033 % |
| Wake-ups/s (`rusage` package idle + interrupt) | 7.31 | 2.29 |
| Physical footprint | 53.0 MiB | 52.6 MiB |

Hidden, the old build was 0.14 % and 7.47/s; the new one 0.084 % and 2.79/s. The macOS floor is
not zero because `notify`'s FSEvents backend re-checks its run loop every 0.5 s
(`RUNLOOP_STOP_RECHECK_SECONDS` in notify 9), so one watcher wakes about twice a second even while
the folders are calm; a sleeping process measures 0. The app now runs one such watcher of its own
(the sync's `LibraryWatch` is another when it is started). Android's inotify watchers block, which
is why it reaches 0.1/s. A future change could share one watcher between the app and the sync, or
use kqueue on macOS for the small flat folders, and remove the last 2/s.

Reproduce the Android numbers with the example from the section above (`sh -s` script reading
`voluntary_ctxt_switches` for `android_main` over 10 s and 30 s, and `dumpsys gfxinfo`); for macOS
run the probe on a debug `cargo build -p delu-pad --bin delu-pad`.

## Android: where a scrolling frame's CPU goes (6 Dec 2026)

0109 put a frame on each display vsync, but the phone still reported 88.4 fps at **80.1 %** CPU with
a 3.3 ms frame, and the emulator measured 46 % of a core for a 1.1 ms frame. A frame's cost was
therefore not in the frame. This section is the search for the rest, and the instrument that shows
it.

**The frame the HUD timed was only half the frame.** `FrameSample::draw_ns` runs from the root
layout to the end of paint; `PlatformWindow::draw` — the scene walk into GPU instances, the upload,
the submission and the compositor hand-off — happens after it, in `Window::present`, and no counter
covered it. Vendor patch 0111 times that call (`FrameSample::present_ns`) and the HUD shows it with
the maximum over its ring, which is what catches a present that blocked on the swapchain:

```
fps 59.9 · frame avg 1.2 ms
layout 0.2 · prepaint 0.2 · paint 0.3 ms
present 5.6 · max 12.3 ms
cpu 59.2% · rss 215 MiB
```

On the emulator (60 Hz, Vulkan on llvmpipe) a steady scrolling frame is **5.6 ms of present and
1.2 ms of draw**: the larger half was invisible, and the phone's 3.3 ms figure has the same blind
spot. The maximum earns its place as the tail metric: 12.3 ms in a steady scroll, and 150.8 ms for
the frames right after launch, when the surface first attaches — exactly the spikes that cost a
vsync while the average looks healthy.

**Where the rest goes: simpleperf, 8 s of scripted swipes** (`simpleperf record -p <pid> -e
cpu-clock -f 400 -g --duration 8`, then `report --sort dso`, 1,839 samples on the emulator):

| Share | Where |
|---:|---|
| 56.3 % | `goldfish_pipe.ko` `writel` — the emulator's virtio GPU pipe, i.e. the frame leaving the guest |
| 25.8 % | the rest of the kernel (`internal_get_user_pages_fast` 8.4 %, `mod_node_state` 3.9 %, folio pinning) |
| **10.2 %** | **`libdelu_pad.so`: our code, GPUI's element tree, wgpu's encode** |
| 2.5 % | `libart` (the GameActivity host) |
| 1.9 % | `libc` |
| 1.1 % | `vulkan.ranchu.so` (the emulator's Vulkan driver) |

The inclusive view says the same thing from the other end: **81.2 % of the process's sampled CPU is
under `Window::present` → `WgpuRenderer::draw`**, and most of that is `el0_svc`/`do_el0_svc` — system
time in the emulator's GPU transport, not arithmetic. Inside our 10 %, the profile is flat: the
largest single symbol is 2.1 % (`Editor::render_editor`), followed by allocation, style refinement
and scene insertion at 1–2 % each. There is no hot function to fix.

**What it is not.** A drag and a fling cost the same per frame on the emulator — 0.69 ticks of
`android_main` per frame (6.9 ms) for 163 drag frames and 85 fling frames alike — so input dispatch,
touch and gesture maths are not the cost. The HUD is not either: `just apk` has no HUD at all, and
the personal build's overlay only re-renders when its text changes (3 Hz).

**The build profiles are not the problem.** `just apk` and the personal build both use
`[profile.android]`: inherits `release`, opt-level 2, `lto = "off"`, 16 codegen units,
`strip = "symbols"`, `debug = false`. `VARIANT=release` uses `[profile.android-release]`: opt-level
`s`, fat LTO, one codegen unit, `panic = "abort"`, stripped. Our own crate is *not* built at
opt-level 0 (that override is `[profile.dev.package.delu-pad]`, which only applies to the `dev`
profile).

`debug` and the symbol table do not touch RSS: they live in sections outside every `PT_LOAD`
segment, so they are never mapped. Measured on the same tree, the same APK with
`CARGO_PROFILE_ANDROID_STRIP=none`:

| | stripped (shipped) | with symbols |
|---|---:|---:|
| `libdelu_pad.so` on disk | 63.1 MB | 103.4 MB |
| of which `.symtab`/`.strtab`/`.debug_*` | 0 | 44.7 MB |
| `PT_LOAD` `R E` segment | 0x3945190 (57.3 MiB) | 0x395a220 (57.4 MiB) |
| APK | 66.9 MB | 111.6 MB |
| RSS (`dumpsys meminfo`) | 208 MiB (212,980 kB) | 210 MiB (214,520 kB) |

So the 313 MiB on the phone is mapped code that gets touched (the 57 MiB executable segment plus
`.art`/`.jar` for the Java host) and the native heap (fonts, atlas pages, uploads), not debug info.
Stripping more would not help; the honest lever there is `opt-level = "s"` + fat LTO in the release
variant, which already makes a 45.7 MB `.so`. For profiling, build once with
`CARGO_PROFILE_ANDROID_STRIP=none just apk`; for panic addresses in a shipped build, the release
profile would need `debug = "line-tables-only"` and `split-debuginfo = "packed"` so a `.dwp` can be
kept beside the APK — `strip = "symbols"` alone leaves nothing to resolve.

**Next, on the phone's own numbers.** The `present` line is the missing figure: if it is a few
milliseconds, the frame's cost is the GPU pipeline and the way to 120 fps is fewer, cheaper
instances; if its maximum is near a refresh interval, the present blocked on the swapchain and the
image count (or a frame timeline) is the lever. At 120 Hz the callback arrives about 4 ms before the
vsync it is for, so a frame that takes longer than about 12 ms misses a vsync: the misses are a tail,
and the maximum is the number to watch.

## Android: inside the present step (6 Dec 2026)

0111 showed that a scrolling frame spends more time in `PlatformWindow::draw` than in the frame
itself. This is what that step is made of, and the per-frame allocation it wasted.

**Method.** Temporary probes (since removed) inside `WgpuRenderer::draw` and `record_frame` timed
`get_current_texture`, `write_instances`, bind-group preparation, command encoding, `queue.submit`
and `queue.present`, and logged a one-second average. Emulator-5554, 60 Hz, long scroll note,
`input swipe` in a loop, 57–60 fps, host load 20–30 (the host's other builds make absolute figures
noisy; the shape is stable):

| Step | Per frame |
|---|---:|
| `get_current_texture` (Mailbox) | 0.45–0.9 ms, occasionally 3–6 ms |
| `write_instances` (7 batches) | 1.0–1.5 ms |
| prepare texture bind groups | 6–20 µs |
| encode (60 quads, ~1,100 glyph sprites) | 15–40 µs |
| `queue.submit` | 4.3–6.7 ms |
| `queue.present` | 0.2–0.5 ms |

The scene while scrolling is 60 quads, ~1,100 subpixel glyph sprites, 9 monochrome sprites, no
paths, shadows or underlines: the text *is* the scene. `submit` is the largest line and the one the
emulator cannot speak for — llvmpipe executes the command buffer inside the submit call, which is
the software rasteriser doing what a phone's GPU does on its own. The parts that are ours on any
GPU are `write_instances` and the bind groups, and the acquire when the compositor holds every
image.

**Fix (vendor 0112): the instance bind groups are cached.** Each of the seven batches created its
own bind group every frame — a descriptor-set allocation in the driver, seven a frame. A frame
writes each batch at the same offset while the scene keeps its shape, so the group is now kept per
batch label and cleared when the instance buffer or texture is replaced. The binding runs to the
end of the instance buffer rather than to the batch's own length, because a glyph count changes
every frame while scrolling and the length must not be part of the group's identity; empty batches
take a stable offset for the same reason. Measured with a counter (since removed):
`create_bind_group` calls per frame **7 → 0**. The emulator's `write_instances` time does not move
(llvmpipe stages every `write_buffer` in software, ~200 µs a call); the descriptor-set allocations
are what an Android Vulkan driver charges per frame, so the win is the phone's to show.

**What the numbers say about 120 Hz.** The emulator is capped at its 60 Hz panel, so it cannot
demonstrate 120 fps; what it can say is how much of a frame is ours. Ours is about
`draw 1.1 + write_instances 1.3 + acquire/encode/present 0.5 ≈ 3 ms` of CPU. A phone frame must fit
about 6 ms of wall time after the Choreographer callback (~4 ms before the vsync it is for, with
SF's latch deadline ~2 ms before it). The phone's 3.3 ms draw plus whatever its driver charges for
`submit` and `present` is what has to fit; the `present` line from 0111 and a perfetto trace of the
driver's submit on the phone are what decide the next cut. At 120 Hz there is no room to redraw a
frame twice, so input is still coalesced to one frame per vsync: `input→paint` around 12 ms is one
period plus the draw, and the way to cut it is a shorter frame, not a second frame.

## Android: what the scene asks for, and what acquire waits on (6 Dec 2026)

Three questions from the round that split the present step, answered with a temporary probe (since
removed) that logged the scene's primitive counts and timed `get_current_texture` once a second.

**The sprite count is not a culling bug, but the HUD is a third of it.** A screen of the scroll note
at 2.6× is ~766 subpixel glyph sprites plus 30–35 quads, one sprite per glyph and one quad per
rule, cursor and panel — the editor paints the rows it lays out and `Scene::try_insert_primitive`
drops anything outside the clip, so nothing off-screen is drawn. The same screen **with the Perf
HUD shown** is **1,114 sprites and 60 quads**: the overlay's nine lines of monospace text are ~348
glyphs rebuilt as sprites on every frame of a scroll, because the HUD is drawn as part of the
Workspace's element tree rather than as a child view GPUI can cache. The owner's phone runs a
personal build, so a third of what its frames upload is the overlay measuring them. Making the HUD
a cached view (re-rendered 3×/s, as its `REFRESH` intends) is the next cut there; it changes no
shipped build, only the measurement one.

**write_instances cannot upload only what changed.** During a scroll every batch changes: the glyph
sprites move by the scroll delta, so all ~1,100 instances are new each frame. There is no partially
cached layer to keep, and the staging copy is wgpu's own (`Queue::write_buffer`, one per batch,
seven a frame); merging those seven into one contiguous upload is a possible next step, worth the
per-call overhead only.

**Acquire is waiting on the compositor, and a deeper swapchain does not help.** At
`desired_maximum_frame_latency = 2` (three images, Mailbox) `get_current_texture` averages 1.8–2.0 ms
per frame at 60 Hz, with spikes to 5–10 ms: the compositor still holds the images it is about to
latch. Running the same scroll at 3 (four images) moved it to 1.5–4.8 ms with spikes to 11–33 ms and
no fps gain — the wait follows the compositor's pace, not the app's depth, and the extra image only
adds latency. The lever for that wait is the frame timeline (`ASurfaceTransaction_setFrameTimeline`,
which wgpu does not expose) rather than more images.

## Zed rendering parity (6 Dec 2026)

An audit of Zed's text and UI rendering work against Delupad's own element code, at the vendored
snapshot (`vendor/zed/upstream.toml`, Zed `0b8d056a5f`) and after the shell batches. The comparison
is with Zed's editor (`crates/editor/src/element.rs` in the full clone), GPUI's text system and
lists, and `crates/workspace`/`crates/project_panel`, plus the merged optimisation PRs around the
snapshot. Each row says whether the pattern is adopted, missing, or not applicable here, and where.

| Optimisation | State | Where, or why not |
|---|---|---|
| Cached regions (`AnyView::cached`) for chrome | Adopted | Sidebar, touch sidebar, top bar, status bar, folder page, palette, reader margin, Graph page and every graph panel (`apps/delu-pad/src/shell/mod.rs:40-160`, `apps/delu-pad/src/delu_graph/ui/page.rs:134-234`, `apps/delu-pad/src/delu_reader/glue.rs:222`), the editor (`apps/delu-pad/src/app.rs:4291`) and the phone's home library (`apps/delu-pad/src/shell/region.rs:76-80`). The phone's top bar and dock stay inline: a cached bar answered at the position it had before the window changed and the page bar slid (render-test regression), because the hitboxes a cached view replays are not invalidated by the slide and layout state it sits in; they are rebuilt with the Workspace render as before. Zed's pane and dock caching is `zed:crates/workspace/src/pane_group.rs:534`, `dock.rs:1352`. Settings and Trash stay inline: they are only on screen when no note is, nothing else notifies during their interactions except the Workspace that owns the values they show, and their own hovers go through `Context<Workspace>` listeners, so a cached copy would replay only on a background notify. Not measurable; left as they are. |
| Editor lays out only the visible lines | Partial | The page is one custom element, `NotePageElement` (`apps/delu-pad/src/editor/page.rs`): it builds, measures, prepaints and positions only the rows around the viewport (+600 pt overdraw), so no `List` lays the page's items out twice a frame. Inside one tall block the row map is still shaped and built whole (cached by `CachedRows`), but paint walks only the rows under the page's content mask: `RichTextElement.window_rows` publishes the mask's row window (note page phase 2, `docs/plans/note-page-element.md` §9) and vendor patch 0130 adds `WrappedLine`'s row-windowed paint, which starts at the row's wrap boundary and stops after the last window row's underlines, strikethroughs and backgrounds. The whole map stays published, so the caret, IME, find, Vim and `apply_reveal` still answer an offset outside the window. Zed instead keeps a display map of estimated rows and builds `line_layouts` for `visible_display_row_range` only (`zed:crates/editor/src/element.rs:1170`, `:10665`); a pruned or virtual row map (or display-row shaping) is the remaining prepaint lever. Measured on `Perf Tall Blocks` at 1440 × 900, 90 frames, main and phase 2 interleaved: paint p50 0.6 → 0.3 ms at 60 px steps and 0.7 → 0.4 ms at 1 px steps; prepaint unchanged (0.5-0.7 ms); `Perf Scroll Note` and `Perf Million` within noise; the tall, scroll, phone and selection captures pixel-identical. |
| `LineLayoutCache` reuse, `shape_line` vs `shape_text`, wrapped lines, font fallback | Adopted, plus block rows | GPUI swaps previous/current frame caches in `line_layout.rs:669-790`; the app's `Prepared` cache (256 blocks) skips shaping an unchanged block entirely (`apps/delu-pad/src/editor/text.rs:327-386`), and the new `CachedRows` cache reuses a block's visual rows and per-line row tops (same file, `rows_for`/`remember_rows`) instead of walking every line per frame. Font fallback is cached by the platform text system (vendor patches 0003, 0080, 0105). |
| Glyph atlas: texture size, eviction, subpixel variants, scale | Adopted (parity) | `SUBPIXEL_VARIANTS_X = 4`, Y = 1 (`vendor/zed/crates/gpui/src/text_system.rs:53-56`), and `paint_glyph` snaps each origin to those variants before the atlas key (`window.rs:5723-5733`), exactly as Zed. The Metal atlas starts at 1024² and grows to 16384², with dedicated textures above 512 px and in-flight-frame tile removal (`vendor/zed/crates/gpui_apple/src/metal_atlas.rs:15-80`); wgpu the same. No app-specific limit is needed. |
| `uniform_list` for fixed-height lists | Adopted where the list is long | Desktop sidebar tree (`apps/delu-pad/src/delu_shell.rs:1345`), folder rows and grid, catalogue, loose notes, font list and quick pages. The palette is capped at ~70 rows (commands + 5 recent or 8 matches + 4 folders + 12 tags, `delu_palette.rs`), the Graph table at 200 (`delu_graph/ui/lists.rs:821`), menus are short, so those stay ordinary lists. The phone library is now a virtual `List` of the sidebar model's rows (below). The tablet/drawer touch sidebar stays a cached region that builds its rows from the same model when it renders; its own scroll still builds every row, and it is the same model and row builder if it needs the list next. |
| Element ids and keyed state (Zed #67222) | Adopted where state exists | Editor rows keep their place through `PageState::splice` keyed by block (`editor/render.rs:1774`); a `RichTextElement` has no element state of its own (its data lives in `LayoutCache`), so it needs no id. The web probe measured stable row ids and saw no change (`prof-mac-web`, "Cross-platform frame cost"), so none was added. |
| Paint culling: content mask, off-screen children | Adopted | Each glyph is skipped before its atlas lookup when its font box misses the content mask (`vendor/zed/crates/gpui/src/text_system/line.rs:824-846`), and the scene drops any primitive whose clipped bounds are empty (`vendor/zed/crates/gpui/src/scene.rs:225-229`). Lists paint only their visible items. Background runs are not culled per glyph, but the scene drops their quads and they are bounded by the visible block. Shadows stay the design's one plane shadow and popovers; no blur is used (CONSTITUTION Article 2). |
| Notify discipline | Adopted | `cx.notify()` only when something visible changed, observed and event edges for cached regions, `window.refresh()` removed from menu/scroll components (PERFORMANCE.md batches 2-5), the idle-after-typing watcher loop fixed, and a phone library scroll now notifies the library view, which builds only the rows in view (the root renders as its ancestor; the other regions replay). The remaining per-frame sites are user-driven or timed at the exact due time (`ReaderSession::next_wake`). |
| Text measurement: avoid max-content then wrap | Adopted for the page | `NotePageElement::request_layout` asks only for the page's own box; the rows are laid out once, at their definite width, in `prepaint` (`apps/delu-pad/src/editor/page.rs`), so the page no longer takes the List's max-content pass. The keyed measured-layout variant on its own stays unadopted: prof-mac-web's probe measured no frame change (1.8 → 1.9 ms) from it. |
| Images: decode off the thread, upload at the displayed size | Adopted | `DocImages` decodes on the background executor at the size shown and caches by display size (`apps/delu-pad/src/editor/image.rs:298-340`, `:526`), `img(..).load_visible_only()` defers a card's decode until it is painted in view (`vendor/zed/crates/gpui/src/elements/img.rs:209`), and the atlas drops tiles no window drew for 30 s or past 64 MiB. |

### The phone library is a virtual list

The phone's home screen built a row element for every note in the library on every frame it drew
(and on every scroll step, because the scrollable was built inline by the Workspace). It now uses
the sidebar's flattened model (`SidebarModel::rows`, built only when the library, folds or folder
order change) and a GPUI `List`, so a frame builds the rows in view plus the 600 pt overdraw
(Zed's project panel draws its tree the same way: `zed:crates/project_panel/src/project_panel.rs:7784`).
The page is a cached region (`shell::MobileLibrary`), so a scroll notifies the library (the root
renders as its ancestor; the other regions replay), not the uncached Workspace body. Folders, the
"Notes" label, the quick rows (Today, Inbox, Pinned, Graph) and the refused files keep their order,
sizes and handlers; the model's "Show all n" rows are drawn here too (QA 60 F1: the phone list hid
the notes a `Folder/*` line hides, with no way to reveal them). The drawer and the pinned touch
sidebar list the same model rows, so they no longer rebuild the tree per frame and get the reveal
rows as well.

Measured by render counts and the rows-built counter (deterministic; the worktree build policy runs
no release build, so frame times are the owner's gate):

| Phone library, 200 notes | Before | After |
|---|---:|---:|
| Row elements built per frame | 205 (every row) | 12 (the rows in view; the first frame also measures the overdraw) |
| Work in a scroll step | the root rebuilds every row inline | the root is composition; `MobileLibrary` builds the rows in view |

Test: `app::render_tests::navigation::the_phone_library_builds_only_the_rows_in_view` and
`app::render_tests::region_counts::a_phone_library_scroll_renders_the_library_only` (the latter needs
`--features devtools`).

### Rows are built once per block, not once per frame

`RichTextElement::prepaint` used to walk every wrapped row of every visible block on every frame,
into a fresh `Vec<Row>`, and `paint` filtered all rows again for each hard line to build its
`paint_rows` tops (twice: backgrounds and glyphs). The rows and the per-line tops are now built once,
kept in `LayoutCache` under the block's shaped lines (bounded at 256 blocks, like the shaped lines
they come from) and reused while the lines, alignment, width and placeholder state are unchanged. A
width or theme change builds them again, as does an edit (its shaped lines are a new `Rc`).

Measured by the rows-built counter, 24 wrapping paragraphs at 1280 × 800:

| | Rows built |
|---|---:|
| First frame | 166 |
| Same frame again (scroll, blink) | 166; none built that frame when the test runs alone (the test asserts blocks are reused, since a test running in parallel can change the theme or font generation the key includes) |
| After narrowing the page to 1000 px | 200, 34 more |

Test: `app::render_tests::navigation::an_unchanged_frame_reuses_the_blocks_rows`. This removes the row walk and
its allocations from the prepaint phase the web probe found dominant (1.3 ms of a 1.8 ms scroll
frame); the frame-time change is left to the owner's gate. The per-line tops also remove the
rows × lines filtering from paint.

### What is left

The one structural item from Zed's editor that Delupad does not have is a display map: one element
that shapes and lays out the visible display rows of the note rather than one element tree per
block. The web probe put the page's prepaint at 1.3 ms of a 1.8 ms scroll frame with the line cache
answering 54 % of lookups, and showed that keyed measurement and keyed row ids do not move it. Inside
one block an edit still shapes the block from end to end, so a 10,000-word paragraph is the
pathological case (a normal paragraph is a few rows); a display map would reshape only the dirty
rows. That change is large enough to need its own line of work; the visible-block list, the row
cache above and the glyph-level culling already cover the parts that fit the block model. The scope
and phases are in [note-page-element.md](../plans/note-page-element.md), which also records why
avoiding the ancestor render (a `window.refresh`-only scroll) is not the fix: GPUI renders the
window's root view every frame and a refresh disables every cached region for that frame.

## Android: asking the panel for 120 Hz (6 Dec 2026)

The phone's own HUD settled the earlier question and opened a new one. With 0109 and 0111 on it, a
scrolling frame costs 2.5 ms and **present 1.5 ms**: the GPU is not the problem, and frame plus
present is about 4 ms. Yet the app sat at **59.0 fps** on one reading and **90.4 fps** on another,
minutes apart, on the same build, with the system's *Screen refresh rate* on **Auto**. A 240-frame
ring averaging 59–90 fps with a 4 ms frame is not our pacing: the compositor was calling us back at
60 or 90 Hz, so the panel was running at 60 or 90. `display 120 Hz` in the HUD is the highest mode
the app can *read*; it says nothing about the mode in use.

**Both halves of the request now go out, and both are released at rest.** (Vendor patch 0114 and the
activity; the Java side is outside the patch, as for 0107.)

- **The surface vote.** On every surface, `ANativeWindow_setFrameRateWithChangeStrategy(hz,
  ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_AT_LEAST, ANATIVEWINDOW_CHANGE_FRAME_RATE_ALWAYS)` while
  frames are being produced, and rate `0` — which the header documents as clearing the request —
  a second after the last of them, so an LTPO panel can idle down. `AT_LEAST` is the NDK's value for
  "UIs, animations, scrolling"; `FIXED_SOURCE` is documented for video, whose content cannot be
  pulled down to another rate. `ALWAYS` accepts a non-seamless switch, because sitting at 60 Hz on a
  120 Hz panel is the bigger visible loss. API 31+ takes the strategy variant; API 30 falls back to
  `ANativeWindow_setFrameRate`. The status code is logged once per change (`frame-rate vote Max:
  status 0`), so a device that refuses the request says so in logcat.
- **The window attribute.** Several OEM layers, ColorOS among them, only switch modes for
  `WindowManager.LayoutParams.preferredDisplayModeId`, so the activity also sets it (with
  `preferredRefreshRate`) to the highest-refresh mode at the current resolution, and clears it at
  rest. The native side calls `setPreferredRefresh(boolean)` through the activity on each
  transition, not per frame.
- **The active rate in the HUD.** The activity pushes `Display.getRefreshRate()` once a second
  (`NativeBridge.setPanelRefreshRate`), the platform publishes it through
  `gpui::display_rate`, and the header reads `PERF · display 120 Hz · panel 90 Hz · 240 frames`.
  That line is the difference between what the panel can do and what it is doing, and it is what
  makes the next screenshot decisive: a 120 Hz panel and `panel 60 Hz` means the request is not
  landing, `panel 120 Hz` with a low fps means we are.

**The active rate is pulled, not pushed (vendor 0115).** 0114 had the activity push
`Display.getRefreshRate()` from a one-second `Handler` loop, which put a timer in every build,
release included, and one wake-up a second into an app that is otherwise asleep at rest (`wake
0.99/s` in the emulator HUD). The rate is only ever read by the HUD, so the platform now *pulls* it
from the run loop, at most once a second, and only while `gpui::display_rate::tracking` is on —
which the app turns on exactly while the HUD is shown. A build without the HUD never calls into
Java for it, and a resting app never wakes for it; the emulator reads `wake 0.00/s` at rest where
0114 read 0.99.

## Android: one instance upload per frame (6 Dec 2026)

Vendor patch 0116. A frame writes seven instance batches — quads, shadows, path tiles, underlines,
monochrome, subpixel and polychrome sprites — into one buffer, and each batch used to be its own
`Queue::write_buffer`: seven staging copies and seven copy commands a frame for a scene of 60
quads and ~1,100 glyph sprites. The batches are contiguous in that buffer, so the frame now stages
them into one span and uploads it once.

| | Before | After |
|---|---:|---:|
| `write_instances` per frame (emulator, 58–60 fps) | 1,056–1,514 µs | 275–434 µs |
| `Queue::write_buffer` calls per frame | 7 | 1 |

The span is reused between frames, so a steady scene does not allocate; a grow flushes the staged
bytes first, because they belong to the buffer being replaced. The texture transport (GL, where
storage buffers are unavailable) keeps its per-batch writes: it pads each record to a texel row, so
there is no contiguous span to merge.

The emulator's numbers overstate the win — llvmpipe stages every `write_buffer` in software — but
the shape is the same on a phone, where each call is a staging copy plus a copy command the driver
has to walk. The same commit's probe also confirmed the frame's shape: 60 quads, ~1,100 subpixel
glyph sprites, 9 monochrome, no paths, shadows or underlines.

## Cross-platform frame cost (macOS + web) (6 Dec 2026)

The frame before the platform's present is the same code on every platform: the element trees are
rebuilt, Taffy lays them out, text is shaped and painted into the scene, and the renderer walks the
scene into GPU instances. Android's present path is measured above. This section measures that shared
part where a profiler attaches easily — the quick web build (release profile, no wasm-opt) through
wgpu's **WebGPU** backend in the Orca browser at 1440 × 900, and the macOS release build
(`--features devtools`) through the perf harness — and records what a scrolling frame and a graph pan
actually cost.

### The probes

`window.__delu` gains two hooks with the `debug-api` feature (`src/delu_reader/debug.rs`):

- `__delu.draw()` draws and presents one frame synchronously, the same steps as the frame loop
  (`draw → advance animations → present → clear`). A tab the compositor is not driving receives
  almost no animation frames, so a scripted run cannot wait for the loop; this is the web equivalent
  of the harness's `bench` step, which calls `window.draw` after each input.
- `__delu.perf(true | false | nothing)` starts, stops or reads GPUI's frame ring
  (`vendor/zed/crates/gpui/src/render_counts.rs`): each frame's draw time and its
  layout/prepaint/paint/present split, its input-to-paint latency, its present interval, and now
  `SceneCounts` — the primitives the presented scene held, one count per GPU instance array (quads,
  shadows, paths, underlines, monochrome/subpixel/polychrome sprites, surfaces, and the replay log's
  length). The counts are recorded in `Window::present` from the scene handed to the platform, and
  the ring is a fixed 240 frames that costs nothing until recording starts.

The harness writes the app's pid to `FDL_PIDFILE` (`tools/harness/run.py`), so a profiler attaches to
exactly the app the script drives (`sample $(cat /tmp/delu-perf/pid) 8`) and nothing else.

Scenes: the 992-line `Perf Scroll Note` from [gen_library.py](../../tools/perf/gen_library.py)
(headings, paragraphs, nested lists, to-dos, code, tables, quotes, callouts, a photo every third
section), bundled as its own web library and scrolled by 90 wheel steps of 60 px after eight warm-up
frames; and the 419-node `?lib=delu-graph` library panned by 60 drag steps of 5 × 4 px. The macOS
scene is the same note through the harness's `bench wheel 640 450 60` at 1280 × 800.

### Web: a scrolling frame

Medians and p95 of 90 frames, milliseconds (one run on a quiet machine; a second run with the machine
loading gave 2.6 / 7.3 for the draw, so read these as ranges):

| draw | layout | prepaint | paint | present | step (wheel + draw) |
|---:|---:|---:|---:|---:|---:|
| 1.8 / 6.3 | 0.1 / 0.1 | 1.3 / 5.6 | 0.4 / 0.7 | 0.2 / 0.3 | 2.2 / 6.7 |

The scene it presents holds 139 quads, no paths and no shadows, 755 glyph sprites (382 monochrome,
373 subpixel), and 1,011 primitives in the replay log, per frame. WebGPU receives 5 `writeBuffer`
calls carrying 106,820 bytes, 7.5 `writeTexture` calls, 6.7 draw calls with 770 instances, and one
submit. **Present is 0.2 ms**: on this scene the scene walk, the instance upload and the submit are
not the frame's cost. The views' own `request_layout` is 0.1 ms. **Prepaint is 1.3 ms of a 1.8 ms
draw**, and its p95 carries the drops.

### Web: a graph pan

The Graph canvas, panned 60 drag steps, is much cheaper: 0.6 ms median per step (draw 0.3, paint
0.2, present 0.2) for a scene of 552 quads, 32 cached paths and 1,399 subpixel label sprites. The
canvas caches its paths per view and paints `Detail::Pan` while the drag is in flight, as its own
section above describes.

### macOS: the same note

Release devtools build, 1,200 wheel steps of 60 px, each followed by a synchronous `window.draw`
(1280 × 800, the window parked off screen):

| frame p50 | frame p95 | frame p99 | frame max | mean | over 8.3 ms |
|---:|---:|---:|---:|---:|---:|
| 0.20 ms | 0.46 ms | 3.08 ms | 7.81 ms | 0.31 ms | 0 |

The render counts over the same 1,200 steps show `Workspace` rendering once per step and the
`Editor` cached view replayed in 99 of 100 steps (`Editor` render p50 0.00 ms, Workspace root render
p50 0.04 ms). A `sample` attached to the probe pid is dominated by the bench's 10 ms idle wait
between steps, so the web build, ~10× slower at the same work, is the sharper instrument for the
split; on this machine the whole shared frame is within a sixth of a 60 Hz frame.

### Where the time goes, and why the obvious fixes do not move it

Both platforms re-render the whole window on every scroll step: GPUI marks a notifying view's
ancestors dirty, so the Editor's scroll notifies the Workspace, the margin and the touch layer, and
their element trees are rebuilt and laid out again. A 1 px wheel step — which reveals no new row —
still costs 1.2 ms of a 1.7 ms step on the web, against 3.5 ms for a 60 px step (the same probe run
on the variant build of the fixes below, whose frame time matched the pristine build's); the
difference is the rows that enter and are shaped and laid out. The line cache confirms it: over the
90 steps, 617 line lookups hit and 524 miss (54 %), while the glyph atlas answers 98.4 % of its
lookups.

Three fixes for that looked plausible and were built and measured on the web; none moved the frame
time, and none is in this tree:

- **Stable element ids per page row** (keyed by block rather than by the row's place in the list).
  Upstream GPUI keeps Taffy nodes by element-id path (`#67222`), and its own description says
  unkeyed siblings lose their cached layout when one is inserted or removed; keyed rows should keep
  their nodes while they stay on screen. Measured: no change in prepaint (1.3 → 1.4 ms) — the rows
  that stay on screen were not being laid out again anyway.
- **Keyed text measurement** (`Window::request_keyed_measured_layout`, the pattern upstream's text
  element uses, `#67223`) instead of the unkeyed `request_measured_layout` that marks the text node
  and its ancestors dirty every frame. Measured: the measure then skips unchanged rows, but the
  frame does not move (1.8 → 1.9 ms draw), because the cost is element prepaint and the row
  rebuild, not the measure.
- **Measuring a definite-width list's items at their laid-out width** in `request_layout`, so the
  list's two passes agree. Measured: line-cache lookups fall from 1,141 to 595 per 90 frames (the
  unwrapped max-content variant is gone) and nothing else changes; 6 lookups a frame are not a
  frame cost. `NotePageElement` removes the second pass outright (it is not a List).

What remains for the shared code is structural, not a micro-fix: the note page is one element
(`NotePageElement`, `docs/plans/note-page-element.md` phase 1) and phase 2 bounds a tall block's
paint to the viewport's rows, but the page still builds and lays out a child element tree per
visible item every frame and keeps a tall block's row map whole. Zed's own editor does not use `list` for this:
`EditorElement` is one custom element that shapes and lays out only the visible display rows in
`prepaint` and paints them from that (`crates/editor/src/element.rs`, `layout_lines` /
`prepaint_lines`), with `LineLayoutCache`'s previous/current frame swap behind `shape_line`. Placing
blocks as element children and pruning the row map (phases 4-5 of the plan) would remove the
per-row element trees, and would help Android where the same layout runs on the phone's core. The present path is the other lever, and it
is the android-perf line's (`0113-instance-bind-groups`); this scene asks WebGPU for only 6.7 draws
and 107 KB of writes a frame, so the phone's present cost is the platform's, as its section above
measured.

Reproduce (the web build and library are temporary; the server and browser tab are closed after):

```sh
FAST=1 platforms/web/build.sh target/web-prof
python3 platforms/web/bundle.py <a library with "Perf Scroll Note.md"> target/web-prof/libraries/perf.qmdb
python3 scripts/web-serve.py --directory target/web-prof --port 8845 --bind 127.0.0.1
# open http://127.0.0.1:8845/?lib=perf&debug in the Orca browser, open the note, then:
#   __delu.perf(true); ... __delu.draw() per step ...; JSON.parse(__delu.perf())
# macOS:
cargo build --release -p delu-pad --bin delu-pad --features devtools
FDL_BIN=target/release/delu-pad FDL_PIDFILE=/tmp/delu-perf/pid python3 tools/harness/run.py <scroll script> <lib> /tmp/delu-perf
sample "$(cat /tmp/delu-perf/pid)" 8 1 -file /tmp/delu-perf/sample.txt
```
## Phone trace (Oppo Find X9 Pro)

Two Perfetto traces the owner recorded at 11:28 on 6 Dec 2026, on build `0.1.0+25d8d53` — the
personal APK that has 0107 but predates 0109 — so they describe the phone and the system around it,
not the current code. System Tracing categories were gfx, view, input, sched, freq, idle and power.
The 87 MB trace is 45.3 MB of packets followed by 42.2 MB of zeros (the file was preallocated and
the recording was cut off), so the last, truncated packet was dropped to load it; the frame-timeline
data source was not enabled. Read with `trace_processor_shell` v49.

**1. The panel ran at 90 Hz, chosen by ColorOS, and 120 never appears.** SurfaceFlinger switched to
mode 2 (`setDisplayModePtr {id=2, resolution=1272x2772, vsyncRate=90.00 Hz}`) at 1.28 s into the
trace and re-applied it at 12.1–13.4 s. The decision is the OEM layer's: `requestRefreshRateByOti
insert [oti-hw, {fps=90, modePtr={vsyncRate=90.00 Hz, peakRefreshRate=90.00 Hz}}]` followed by
`selectBestFrameRate DirectorMapOti [oti-hw, {fps=90, …}]`, once, at 1.28 s. No 120 Hz mode appears
anywhere in the trace, and the app's own vote — 0107's `ANativeWindow_setFrameRate(120, DEFAULT)`
was in that build — did not move it: with `DEFAULT` compatibility the system is free to keep its own
rate, and ColorOS's ADFR director (`FramePolicy` and `ScrollPolicy` threads inside our process,
`oplus_adfr_set_display_id`) is the one that picks. This is what 0114 addresses with `AT_LEAST` plus
`CHANGE_FRAME_RATE_ALWAYS` and `preferredDisplayModeId`.

**2. No frame-timeline tables, so jank types cannot be read; the substitutes say the app was late.**
595 presents in 13.51 s (44 fps) with `QueuePresentKHR` intervals in two clusters: 10–12 ms (one
90 Hz vsync) and 21–29 ms (two or three). SurfaceFlinger composed 775 times in 13.76 s (56/s), so
about half the vsyncs showed the previous buffer. The main thread spent, per frame, 923 µs inside
`QueuePresentKHR` (max 6,746 µs), 2 × 655 µs in `queueBuffer` (max 6,670 µs), 288 µs in
`AcquireNextImageKHR` (max 1,616 µs) and 2 × 133 µs in `QueueSubmit`: about **2.8 ms of blocking
present-path time per frame**, on top of the draw. That build presented once per input event rather
than per vsync, which is why the intervals cluster at multiples of the period.

**3. Threads.** Over the 13.76 s window, `android_main` used 4.53 s of CPU (33 % of one core) and the
whole process about 6.5 s (47 %): `app.delu.pad` (the Java UI thread) 0.80 s, `mali-event-hand`
0.42 s, the OEM `FramePolicy` 0.17 s (431 `requestNextVsync` calls) and `ScrollPolicy` 0.06 s, GPU
completion 0.11 s, binder threads 0.42 s, `gpui-android-ti` 0.08 s, RenderThread 0.03 s. Of
`android_main`'s time, 68 % ran on cores 0–3 (0.44/0.99/0.98/0.66 s) and 32 % on cores 4–7
(0.67/0.55/0.23/0.01 s); the trace carries no frequency counters, so the cluster sizes cannot be
named. The stack samples agree: 82 % of them landed on cores 0–3.

**4. Stack samples.** 722 samples over 18.25 s (454 user, 268 kernel — 37 % in the kernel). 1,514 of
1,694 frames are in `libdelu_pad.so` and 1,510 of those are **unnamed**: the shipped `.so` is
stripped, so the phone's own samples cannot name our code. What is named is small and pointed:
`art_jni_trampoline` 30, `__memcpy_aarch64_simd` 13, `art::mirror::Class::FindClassMethod` 12,
`je_malloc` 11, `Surface::dequeueBuffer` 10, `BLASTBufferQueue::releaseBufferCallbackLocked` 9,
`NativeInputEventReceiver::consumeEvents` 8, `ViewRootImpl$ViewPostImeInputStage.processPointerEvent`
8, `Choreographer.doFrame` 7; the hottest leaves are kernel spinlocks (65), `memcpy` (17), JNI class
lookups (15) and `malloc` (9).

**What still applies to 0114–0116, and what does not.**

- Still applies: the panel's rate is ColorOS's to choose, and 0107's `DEFAULT` vote lost to the
  `oti-hw` director. 0114's `AT_LEAST`/`ALWAYS` vote plus the window's `preferredDisplayModeId` is
  the answer, and the HUD's new `panel N Hz` is how the next screenshot settles it.
- Still applies: the present call blocks (923 µs mean, 6.7 ms tail). 0109 changed the cadence to one
  present per vsync and 0113/0116 cut the per-frame descriptor sets and uploads, but the swapchain
  hand-off itself is unchanged; the `present` line's maximum is where that tail would show.
- Still applies: per-frame JNI class lookups were a real cost (`FindClassMethod` in the samples).
  0110 removed three crossings a frame on the IME path and cached `SDK_INT`; the same audit is worth
  finishing on any remaining `find_class` in a per-frame path.
- Does not apply any more: 44 fps with intervals at 2–3 vsyncs, and `queueBuffer` twice per frame —
  that was the input-driven loop 0109 replaced. The 90 Hz mode itself is not a defect of ours; it is
  what the system chose for a build that asked with `DEFAULT`.
- Still open from the samples: the shipped `.so` is stripped, so the phone cannot symbolize our own
  code. A profiling build (`CARGO_PROFILE_ANDROID_STRIP=none`) or a `.dwp` kept beside the APK is
  what makes the next trace useful.

**Next fixes this points to.** (a) Confirm 120 Hz on the phone with 0114's vote and the HUD's panel
line; if `panel 120 Hz` arrives, the 0113/0116 CPU cuts are what make it hold. (b) Watch the
`present` maximum on the phone: a tail near 11 ms means the swapchain depth is costing a vsync and
`desired_maximum_frame_latency` (or a frame timeline, which wgpu does not expose) is the next lever.
(c) Finish the JNI audit (no `find_class` on a per-frame path) and (d) ship a symbolized build for
the next phone trace.

## Android: a performance-hint session for the frame loop (6 Dec 2026)

The phone trace put 68 % of `android_main`'s time on cores 0–3 while a scroll needed a frame every
vsync: nothing had told the scheduler that thread was latency-sensitive, so it took whatever core
was free. Android's Dynamic Performance Framework is the interface for saying so — a session names
the threads that build one frame, declares how long a frame should take and reports how long each
one took — and the hint service uses that to place the threads and lift their frequency.

**Vendor patch 0120** (`gpui_android/performance_hint.rs`) opens one `APerformanceHint` session over
`android_main` (the wgpu render runs inline on it; the vsync helper only posts a callback, so there
is no second thread to name), with the display's period as the target, and reports the measured
duration of every drawn frame — from the frame's start to the end of its present. The API is
`APerformanceHint*` in `libandroid.so`, API 33 and up, so every entry point is looked up with
`dlsym`; a phone without it logs once and runs as before. The session is opened when a run of frames
starts and closed on the same one-second idle edge that releases the refresh-rate vote, so an idle
app holds no session and makes no hint calls.

Measured on emulator-5554 (API 36, the `android.os.IHintManager` service present):

- `adpf: session over 1 thread(s), target 16.67 ms` on the first scroll, and a second identical line
  after a pause — the first session was closed at rest and a new one opened, as intended.
- At rest: **0 ticks of `android_main` CPU in 10 s** and 2 voluntary wake-ups (the app's own timers),
  so the hint path costs nothing while nothing is drawn.
- The first accepted frame report is logged once per session (`adpf: first frame report accepted
  (… ns)`), which is what the next phone run should show to prove the service took it.

What the phone will show is the point: if the hint service honours the session, `android_main` should
move off the little cores during a scroll, and the trace's core histogram is the measurement. The
target follows the display's top rate, so a 120 Hz panel gets 8.33 ms and a 60 Hz one 16.67 ms.
## Android: a symbolized build for profiling (6 Dec 2026)

The phone's stack samples could not name our code: 1,510 of the 1,514 frames in `libdelu_pad.so`
were unnamed, because the shipped `.so` is stripped. A trace of the next build is only as good as
its symbols, so `scripts/android-build.sh` gained `--symbols`:

```sh
scripts/android-build.sh --personal --symbols
# target/android/delu-pad-<stamp>-personal-arm64-debug-symbols.apk
# target/android/delu-pad-personal-symbols-latest.apk
```

It exports `CARGO_PROFILE_ANDROID_STRIP=none` for the build, so the symbol table stays in the `.so`
and `simpleperf`/Perfetto/`addr2line` resolve our function names again, and it tags the artefact
`-symbols` so a profiling APK never passes for a normal one. It is debug-only: a release build with
symbols defeats the size budget and is refused. The cost is APK size alone — 66.9 MB becomes about
111.6 MB for the same code — and nothing in memory, since the symbol table and any debug sections
live outside every load segment (the measured RSS was 208 MiB either way, in the section above on
`debug = true`). Everything else about the build is unchanged: same profile, same optimisation,
same Gradle packaging.

## Phone trace 2 (High refresh, ADPF build)

Two Perfetto traces the owner recorded at 22:03 on 6 Dec 2026, on the symbolised personal APK
`0.1.0+4a30329` (main `4a30329e`: the 0109 vsync clock, 0113 bind-group cache, 0114 frame-rate
vote, 0116 one instance upload, 0119 JNI cache, 0120 ADPF session), with the phone's refresh
setting on **High**. The 120 MB system trace is 29.39 s of real time read with
`trace_processor_shell` v49; the 957 KB "stack samples" file turned out to hold no user-space
samples at all (§6). As in trace 1 there is no frame-timeline data source (one placeholder
expected/actual slice), so everything below is built from sched, the ftrace slices Android
records for us (Vulkan, BufferQueue, input), the app's own counters and the durations it reports
to ADPF.

**1. The panel ran at 120 Hz for 99 % of the trace, and the app held exactly 120 fps while
scrolling.** SurfaceFlinger's `RenderRate` counter reads 120.0 Hz in 2,727 of its 2,756 samples
(99.0 %); the other 29 are 60 or 61 Hz in the idle stretches, which is the compositor idling down
as intended. During the two long scrolls the app presented on every vsync: 6.0–9.9 s is 468
presents in 3.9 s = **120.0 fps**, present intervals p50 8.33 ms, p90 9.30, max 15.25; 15.5–17.1 s
is 119.4 fps. Across the 121 hundred-millisecond buckets with more than three draws in them, the
count is 12 frames per 100 ms at p50 *and* p90 (the display's 120 Hz), 64 % of them exactly 12,
9 at ~90 fps, 6 at 60 and 6 at 40. The whole trace is 1,355 presents at 46.3/s, the rest of the
time being idle or a caret blink.

Trace 1, the same phone on `0.1.0+25d8d53` (0107) with the panel at 90 Hz: 595 presents in 13.51 s
= 44 fps, intervals clustered at 10–12 and 21–29 ms. The 0109 clock and the 0114 vote are what
changed that, and the 120 Hz mode held this time.

| | trace 1 (11:28, `25d8d53`) | trace 2 (22:03, `4a30329`) |
|---|---|---|
| panel | 90 Hz, picked by ColorOS | 120 Hz in 99 % of samples |
| presents per second, whole trace | 44 | 46.3 |
| presents per second, scrolling | 44 | **120.0** |
| present interval, scrolling | 10–12 ms and 21–29 ms | p50 8.38, p90 10.17 |
| `QueuePresentKHR` | 923 µs mean, 6.7 ms max | 828 µs mean, 4.07 ms max |
| `queueBuffer`, 2 per frame | 655 µs each, 6.7 ms max | 589 each, 4.0 ms max |
| `AcquireNextImageKHR` | 288 µs mean, 1.6 ms max | 237, 1.73 |
| `android_main` CPU | 4.53 s in 13.51 s = 33 % | 7.20 s in 29.39 s = **24.5 %** |
| whole process | 6.5 s in 13.76 s = 47 % | 11.65 s in 29.39 s = 39.6 % |
| CPU per presented frame | 7.6 ms | 5.3 ms (4.54 ms reported to ADPF) |
| `android_main` on cores 0–3 | 68 % | 74 % |
| symbols | 1,510 of 1,514 frames unnamed | no app samples at all |

**2. The frame's critical path.** ADPF's own measurement of every drawn frame (frame start to the
end of its present) is the cleanest frame time this trace has: 1,459 reports, **p50 4.35 ms, p75
5.04, p90 6.65, p95 8.63, p99 12.44, max 24.92, mean 4.54**; 5.6 % are over the 8.33 ms the session
is given as its target, 0.2 % over 16.67. The sched side agrees. Over the 1,317 present-to-present
windows under 200 ms, `android_main` was:

| per frame | p50 | p90 | p99 | max |
|---|---|---|---|---|
| running (our work, draw and the present call) | 3.59 ms | 5.75 | 10.71 | 19.17 |
| runnable (waiting for a CPU) | 0.14 ms | 0.65 | 3.44 | 7.47 |
| sleeping (input, the next vsync) | 3.59 ms | 6.20 | 126.18 | 172.37 |
| `QueuePresentKHR` alone | 0.79 ms | 1.22 | 1.83 | 4.07 |

The present path, per frame, from the ftrace slices Android takes in our process:

| slice | per frame | what it is |
|---|---|---|
| `QueuePresentKHR` | 828 µs mean (p90 1.22 ms) | wgpu's present: `queueBuffer` 683 µs, inside it `onFrameAvailable` 371 µs and `acquireNextBufferLocked` 280 µs, plus a 62 µs GPU-completion fence wait |
| `AcquireNextImageKHR` | 237 µs | wgpu's dequeue; the app's own `dequeueBuffer` inside it is only 29 µs, the rest is the driver's WSI |
| `QueueSubmit`, twice | 105 µs each | one for the instance staging write, one for the scene |
| `IHintSession::reportActualWorkDuration2` | 117 µs | the 0120 ADPF report, one AIDL call per frame |

That is **1.36 ms of hand-off per frame, 16 % of an 8.33 ms budget**, around a draw of about 3.2 ms
(ADPF's 4.54 less the hand-off). The draw itself — collect, layout, prepaint, paint, scene build —
has no slices of its own in this trace: the app emits no TrackEvents, only the Java-side async
slices (`InputConsumer processing`, 667 of them) and those counters, so §4's stretch cannot be
attributed here.

**3. The frame hands off 4.5 ms into an 8.33 ms period, and that is most of what is left.** From
the wake after the clock's callback to the end of the frame's present is p50 4.52 ms, and a finger's
movement (its `deliverInputEvent`) reaches that present in p50 3.43 ms and p90 4.14 ms during the
scroll, so the path is about one vsync of input, 0.4 of work and one of latch. The frames
that miss the next vsync are not CPU-starved: over the active windows (a 100 ms bucket with six or
more draws in it) intervals are p50 8.38 ms and p90 10.17, and 6.4 % of frames take 14 ms or more, a
full two vsyncs. The queue is 3 deep (`QueuedBuffer` mean 2.10, max 3; `PendingRelease` max 2), so
at 120 Hz all three buffers are in flight and `queueBuffer` waits 0.28–0.37 ms inside the present
for the compositor to release one: that wait is the price of the depth, not a leak.

**4. One stretch is our own draw, and this trace cannot name it.** From 2.6 s to 3.8 s the app made
62 fps with ADPF frames at **p50 8.21, p90 11.27, max 13.80 ms** — right on and past the deadline,
so every frame lost a slot. The same signature appears at 19.7–20.7 s. The per-frame running time
there is 6.4–8.6 ms against 3.3–3.6 ms in the 120 fps stretch, while the present path is
*identical* (828 µs present, 215 µs acquire, 206 µs submit): the extra 3–5 ms is inside our draw,
on some content. Input rate, the IME (no `InsetsAsyncAnimation: ime` in that window) and the
frame-rate vote (120 Hz throughout) are all ruled out by the trace; without app-side slices or
symbols it cannot be pinned to a function (§6).

**5. After ADPF the thread still runs on the little cores.** `android_main` used 7.20 s of CPU in
29.39 s (24.5 % of one core): 74 % on cores 0–3, 24 % on 4–6, 2.5 % on core 7. During the scroll
windows the split is 68–84 % / 15–29 % / 1–5 %, the same as trace 1's 68 % before ADPF existed.
Whole-system utilisation names the clusters — cores 0–3 about 40 %, 4–6 12–18 %, core 7 6 % — so
0–3 are the four small cores on this SoC. There are no cpufreq counters in the trace, so no MHz.
The session itself is real: 1,459 `actual duration` counter samples and 1,075
`reportActualWorkDuration2` calls on `android_main` (117 µs each), and the service records every
one. Runnable time is now 1.9 % of `android_main`'s life (429 ms `R` plus 128 ms `R+`), down from a
scheduler that mattered: ADPF has not moved the thread, but it is no longer being starved.

**6. The stack-sample recording holds nothing of ours.** The 957 KB file has 259 samples and one
mapping, `/kernel`: 106 are in `_raw_spin_unlock_irqrestore`, 100 unnamed, and the busiest process
is `mali-gpuq-kthread` (128) followed by `sbe_kthread` (38); there are no samples from
`app.delu.pad` and none from user space at all. Its window is 240592.8–240615.2 s, 22.4 s that
*end* 18 s before the system trace starts, and Perfetto reports 17,689 samples skipped. So the
symbolised APK did what it promised — the `.so` can be symbolised — but the profile was taken of
the kernel's threads, before the trace, not of our process during it. A `simpleperf`/Perfetto CPU
profile needs the app's pid (`--app app.delu.pad` or `-p $(pidof app.delu.pad)`) and must run
*inside* the same window as the system trace.

**7. Threads and what wakes.** Over the 29.39 s window, per thread: `android_main` 7.20 s; the
Java UI `app.delu.pad` 1.37 s; `mali-event-hand` 682 ms in 8,390 wake-ups (285/s, 81 µs each, the
Mali driver's fence and event handling); the 0109 vsync helper `gpui-vsync` 578 ms in 3,838
wake-ups (**2.83 per drawn frame**, 150 µs each, and 415 ms of its life runnable — about 108 µs per
wake-up waiting for a CPU); binder threads 584 ms over four threads; the OEM `FramePolicy` 269 ms
and `ScrollPolicy` 44 ms; `GPU completion` 177 ms in 3,031 wake-ups (58 µs each); `InsetsAnimation`
143 ms; `gpui-android-wo` worker threads 208 ms and `gpui-android-ti` 164 ms; `notify` 16 ms; `RenderThread` 43 ms (656
`sendCpuLoadResetHint` slices — the Java renderer is not doing our frames). At rest (26.0–29.3 s,
no input) the app drew 12 frames in 3.3 s and used 219 ms of CPU, 6.6 % of a little core: the
500 ms caret blink arrives as three frames 40 ms apart, one present each, and 68 ms of
`android_main`'s 140 ms sits in eight Running slices of 2–11 ms spaced 170–200 ms apart, which is
more than the blink's ~4 ms redraws and which this trace cannot attribute either (no app slices).
Two of every three frames the blink draws are not presented; those cost 0.28 ms each, so they are
not the answer.

Memory is in line with the budgets: RSS 299 MB (182 MB of file-backed mappings, most of it the
symbolised `.so`, 94 MB anonymous, 24 MB shared, 46 MB swapped), GPU memory 171 MB, Java heap
3.6–10.5 MB.

**What is left that only the platform controls.**

- The compositor's latch deadline at 120 Hz. We hand a frame over at 4.5 ms of an 8.33 ms period
  and cannot see when SF stops waiting; `ASurfaceTransaction_setFrameTimeline` (the expected-
  presentation-time token) is the interface for that, and wgpu exposes no frame timeline. Until we
  hand off earlier, jitter alone costs the 6 % of frames that land two vsyncs later.
- The 3-deep BufferQueue's release cadence, which is the 0.3–0.4 ms inside `queueBuffer`. A fourth
  buffer removes the wait and adds a frame of latency — the wrong trade for a writing app.
- ColourOS's ADFR director (`FramePolicy`, 269 ms) still owns the mode and the DVFS. It holds 120
  Hz with the setting on High and our vote, and ADPF did not move the thread off the little cores;
  both decisions are the OEM's.
- Mali's `mali-event-hand` (285 wake-ups/s) and kbase housekeeping, and the software-rendered
  emulator's limits, are outside our code.

**What the next trace needs.** App-side slices for the draw and a CPU profile of `app.delu.pad` in
the same window. Patch 0123 adds the first (`gpui.frame`, `gpui.roots`, `gpui.prepaint`,
`gpui.paint`, `gpui.present`, and inside the renderer `wgpu.acquire`, `wgpu.scene`, `wgpu.upload`,
`wgpu.encode`, `wgpu.submit`, `wgpu.present`) and `docs/development/phone-trace.md` has the steps for
both, including the callstack sampling whose first attempt named none of our code. That is what
would name the 3–5 ms that §4 shows and §2 cannot attribute.

## Android: the frame clock wakes once per frame; ADPF names both threads (6 Dec 2026)

Two changes come out of trace 2, both about the frame's *start*, which §2–§3 of that trace show is
where the fixed cost sits: the hand-off is 1.36 ms and the frame runs on 4.5 ms of an 8.33 ms
period, so every fixed millisecond before the draw pushes the hand-off towards the compositor's
latch deadline.

**0121: a standing frame request instead of one wake per request.** The loop armed the display's
clock on every iteration it had a frame to draw — an input event, a timer, the frame it had just
drawn — and `arm` woke the helper thread on each of them. The phone trace counts the cost: 3,838
`gpui-vsync` wake-ups for 1,355 drawn frames (2.83 per frame, 150 µs of a little core each, and
415 ms of that thread's life runnable, about 108 µs per wake-up waiting for a CPU). `arm` is now a
standing request: only the first call of a run wakes the helper, which re-posts the next callback
itself as each one fires, and the loop calls `idle` when the window has nothing more to draw. The
one callback per frame that the display takes is the only wake-up left in a run, and a run that
ends pays one callback in flight, exactly as before.

**0122: the ADPF session names the frame clock too.** 0120 named only `android_main`, on the
reasoning that the vsync helper "only posts a callback". The trace says otherwise: the helper is
150 µs of CPU and about 110 µs runnable per frame, on the little cores, and no frame can start
until it has run. `VsyncClock` now reports its thread id with the ready signal and the session is
opened over both threads, which also asks the hint service to keep them on one cluster instead of
handing the frame between cores.

Measured on emulator-5554 (API 36, 1080×2400, a 60 Hz virtual panel, software rendering, so frame
*pacing* says nothing there; the number that transfers is the clock's wake-ups per present), 11.7 s
of seven drags over the same note:

| per present | before (`4778ed3-dirty`) | after (0121) |
|---|---|---|
| `gpui-vsync` wake-ups | 3.61 | **1.56** |
| its CPU | 150 µs | **111 µs** |

The wake-ups per present stay above one because a run that stops and starts again (a drag that
pauses for a frame, a caret blink) clears and re-sets the standing request, and each transition
costs one wake; during a continuous scroll the count is one per frame that the display takes.

`adb logcat` shows the session opening over both threads (`adpf: session over 2 thread(s), target
16.67 ms`), and the phone trace that confirms both is the next recording: `gpui-vsync`'s sched
slices should be one per drawn frame and its `R` time near zero, with the frame's hand-off (present
end minus frame start) below 4.5 ms.

## Android: frame-thread priority, and what ColorOS already gives it (6 Dec 2026)

Trace 2 left three candidates for the 74 % of `android_main` that ran on cores 0–3: a thread-priority
boost, an affinity mask, or a tighter ADPF target. The trace answers the first with data it already
carried: every `sched_switch` into one of our threads has `next_prio` 110 — 6,771 of them into
`android_main`, 3,857 into the display clock, 1,490 into the Java UI thread. Linux's mapping is
prio 120 = nice 0, so 110 is **nice −10**: six steps *better* than `THREAD_PRIORITY_DISPLAY` (−4),
the constant Android names for work with one display period, which is what its own `RenderThread`
runs at (`RenderThread` in this trace: 110 for 2,147 switches, 116 for 505). ColorOS boosts the
whole top app itself; SurfaceFlinger runs at prio 97 (nice −23) and the OEM's `FramePolicy` at 118
(−2). So a hard-coded −4 would have *lowered* the thread that draws every frame.

**0124** makes display priority a floor instead: it reads the thread's nice with `getpriority` and
only calls `setpriority` when the thread is above −4, logging which happened — "already at priority
-10; left as it is" on this phone and on `emulator-5554`, where both threads are also at −10.
On a ROM that leaves an app's threads at 0, the two threads the frame depends on would get −4.

**Priority cannot choose a core**, and the other two candidates do not survive the numbers:

- *Affinity to the big cores* would pin a thread whose frames meet their deadline 94 % of the time
  onto the two or three cores the governor keeps for short bursts, at a standing power cost for the
  whole session, and the OEM's own placement policy would be fighting it. Article 2 rules it out.
- *A tighter ADPF target* would make the hint service believe the frame has 4 ms to spend when the
  display gives it 8.33. The one lever that would buy is more frequency and bigger cores for every
  frame, including the 94 % that are already comfortable — a power cost for a 6 % miss rate, and a
  lie to the governor about the deadline it exists to protect. The target stays the display period.
- The hint itself is being taken: 1,459 `actual duration` counter samples and 1,075
  `IHintSession::reportActualWorkDuration2` calls on `android_main` (117 µs each) in the trace, and
  `dumpsys performance_hint` on the emulator shows the service tracking sessions with their target
  and a `PowerEfficient` flag. With a 4.35 ms frame against an 8.33 ms target the service sees 52 %
  headroom and keeps the thread on the efficient cluster, which is the policy working as designed.

The lever that is left is the work itself: the 2.6–3.8 s stretch where our draw doubles to 8.2 ms
(§4 of the trace above). Lowering that one number is what turns the 6 % of late frames into 120 fps,
and the sections and callstacks in `docs/development/phone-trace.md` are how to find it.

## G1 GPU graph settle (spike, 6 Dec 2026)

**The idea.** [gpu-ui-ideas.html](../plans/gpu-ui-ideas.html) card G1: two thousand notes, springs solved on the
GPU, one instanced sprite per note and one quad per edge, about 0.2-0.5 ms a frame during a capped settle and
~128 KB transient; appendix §6 names the hook (a `CustomQuad` primitive with a small uniform block, behind a
`custom-shaders` feature). The rule for this spike was the owner's: measure the current CPU settle first, prototype
the smallest honest GPU path, compare like for like, and only then decide.

**What the settle is today.**

- `GraphModel::request_layout` (`apps/delu-pad/src/delu_graph/model.rs:794`) runs the force layout on the
  background executor natively (`layout.run(cap)`); on wasm it slices `layout.step(WEB_TICKS = 12)` with
  `WEB_PAUSE = 8 ms` between slices, up to `MAX_TICKS = 1000` (`:66`, `:69`). `finish_layout` lands the positions.
- `Scene::settle_from` (`apps/delu-pad/src/delu_graph/ui/scene.rs:304`) remembers each note's old place (2,000 ×
  8 B = 16 KB) and `Scene::pos` (`:287`) evaluates a closed-form spring (ζ 0.60) over `NODE_SETTLE` = 520 ms
  (`apps/delu-pad/src/design/motion.rs:46`), under the `SETTLE` = 1,500 ms cap. Only at Playful: Gentle and Off
  return early and draw the layout settled.
- Every settle frame the canvas's `Key` carries the settle's progress (`canvas.rs:112`), so the `Frame` is rebuilt;
  `Key::epoch` (`:120`) keeps the settle, so the line `PathCache` is cleared (`:649`) and every line is stroked and
  re-binned each frame (`paint.rs:317`). That restroke, and the path instance data the renderer walks, are the
  per-frame work a custom shader path could remove.
- Nothing runs at rest: `an_idle_canvas_draws_no_frames` and `the_rest_picture_returns_when_a_move_settles`.

**Measured.** Two new ignored benches in `apps/delu-pad/src/delu_graph/ui/perf_tests.rs`
(`settle_cost_for_2000_notes`, `settle_cost_at_fit_below_the_hairball_guard`): a 2,000-note grid moved as a layout
landing, painted through the real `GraphCanvas` in a test window. The bundled `?lib=delu-graph` demo is 419 notes
(§"Cross-platform frame cost" above), so the 2,000-note case is the same synthetic grid as
`frame_cost_for_2000_notes`, whose counts are what the graph budget quotes. One 16 ms step per frame over the 33
frames of `NODE_SETTLE` (520 ms at 60 Hz; 63 at 120 Hz), then the rest frame. Three views: fit with the grid above the
hairball guard, fit with 2,770 visible lines (just under the guard, every line drawn), and zoom 1.0. Dev profile,
where the app crate is opt-level 0 by design (`Cargo.toml:109`) and dependencies are opt 3, so these are upper
bounds; the same canvas's pan frame measured about 1.45× faster in release in batch 5 (drag 3.2 vs 2.2 ms), and a
settle frame holds more app-side code, so its factor is larger. One run of the three views is below; the same
views in other runs moved by up to 10 % on p50 (zoom 1.0 reached 4.8 ms) and their totals by up to 40 % when the
shared machine's load landed in a frame (tails of 22-52 ms).

| | fit, above the guard | fit, 2,770 lines | zoom 1.0 |
|---|---:|---:|---:|
| drawn | 2,000 quads, 0 lines, 0 labels | 2,000 quads, 2,770 lines | 311 quads, 788 lines, 62 labels |
| canvas paint per frame, p50 | 3.42 ms | 7.98 ms | 3.80 ms |
| `scene.frame` preparation | 2.26 ms | 1.76 ms | 2.30 ms |
| line stroke + tile binning | 0 | 1.40 ms | 0.72 ms |
| path instances appended per frame | 0 | 879 KB in 24 us | 839 KB in 15 us |
| instance records a custom primitive builds | 19 us / 32 KB | 450 us / 98 KB | 247 us / 56 KB |
| total canvas paint over the settle | 112 ms | 268 ms | 125 ms |
| rest frame after it | 3.2 ms | 8.0 ms | 2.8 ms |

**What the fit view draws.** At 2,000 notes the hairball guard (`MAX_EDGES = 3000`,
`apps/delu-pad/src/delu_graph/ui/scene.rs:687`, budget at `:1017`) drops individual links above 3,000 visible ones
and keeps area links only; below it every link is drawn. Both are realistic 2,000-note libraries (about 1.4 links a
note), so both are measured: the guard-on view is a dot cloud moving, and the 2,770-line view is the heaviest
picture the design lets fit draw. The semantic-zoom stage below `HUB_ZOOM` also leaves the labels out at fit.

**What a GPU path would remove, and what it cannot.** The measured pieces a custom primitive could take are the
line stroke and bin, and the per-quad scene insertion the notes cost. The line stroke is 1.40 ms in the 2,770-line
view and 0.72 ms at zoom 1.0; a line primitive must still build its records (0.45 and 0.25 ms), so the line part
nets 0.97 and 0.49 ms. The notes are one instanced quad batch already, but at the guarded fit the whole frame beyond
preparation is those 2,000 quads: 1.16 ms of 3.42, which one instanced node sprite would mostly take. Together that
is at most about 2.1 ms of a 7.98 ms frame in the heavy view (26 %), about 1.1 ms of 3.42 at the guarded fit
(32 %), and about 0.7 ms of 3.80 at zoom 1.0 (18 %). It would also cut
the per-frame path bytes from ~0.88 MB to ~0.098 MB, a 9× reduction in what the backend walks and uploads, which is
real and does not show as paint time. It cannot touch `scene.frame` preparation (1.4-2.3 ms, 40-66 % of these
frames), the labels (text is glyph sprites), the hit-test frame, or the part of the heavy frame the probes do not
explain. Over the whole settle the saving is about 50 ms of 268 ms in dev at the heaviest view, roughly 35 ms in
release.

Two structural findings for the appendix's plan:

- **`CustomQuad` is not enough for G1.** A quad with bounds and 16 uniform floats cannot carry 2,000 positions; G1
  needs a stateful instance-buffer primitive whose vertex shader reads per-instance data, plus a WebGL2 variant on
  the instance texture (`shaders_webgl.wgsl` already reads every primitive's instances that way). That is a second
  primitive shape, not the minimal fragment hook.
- **Parity would have to be swapped, not matched.** GPUI's paths are tile-binned with winding computed per pixel
  (`path_winding.rs`, `PathTile`); a line primitive with its own antialiasing would either differ at rest or be used
  only while moving, like today's `Detail`, and the settle→rest swap would then have to hide the difference.

**Like for like.**

| | today | custom instanced primitive |
|---|---|---|
| frame requests | 33 at 60 Hz, 63 at 120 Hz (time-based motion) | same |
| main-thread CPU, whole settle (dev) | 112-268 ms across the three views | 1.1-2.1 ms less per frame depending on the view (about 50 ms of the heaviest settle) |
| memory | 16 KB settle origin + ~0.2 MB transient frame | a wash: +56-98 KB instances, −49-121 KB path tiles |
| per-frame upload | 0.84-0.88 MB of path instances | 0.056-0.098 MB of instances |
| visual at rest | tile-binned AA | the same primitive, or a swap |
| size | - | shader sources and pipeline code, tens of KB at most, shipped in every build by the owner's rule (no off-by-default feature) |
| energy at rest | 0 frames | 0 frames |

**Native release (7 Dec 2026).** The same benches under `cargo test --release -p delu-pad --bin delu-pad
settle_cost -- --ignored --nocapture`, which needs no GUI: canvas paint p50/p95 0.53/0.85 ms at the guarded fit,
1.24/1.71 ms at zoom 1.0, 3.26/4.26 ms at the unguarded fit (2,770 lines), with `scene.frame` preparation at
141-149 us and the line bin 839-854 us where lines draw. The `dist` profile (fat LTO) would be a little faster again.

**The web, the deciding number (7 Dec 2026).** The owner's estimate was that the web runs about 10x native, which
would make a 3.4-8 ms native settle a 30-80 ms web one. Measured instead with the build users get (profile `web`:
opt-level z, fat LTO, `wasm-opt -Oz`) plus only the dev instrumentation (`dev-seed` and `debug-api`; nothing else
differs), in the Orca browser at 1950 x 1339, on a generated 2,000-note vault (2,000 notes, 7,967 connections)
bundled as `perf2k`:

- Playful, pinned with `deluMotion.freeze`, so the settle never ends; one `__delu.draw()` at each 16 ms step of the
  520 ms settle (33 frames), each painting the frame the app would paint at that age.
- Each number is the whole-window draw + present in ms (`__delu.draw()` includes the present); 3 sweeps per view.
  The machine was also running other workers' builds (the shared queue), so these are upper bounds.
- The scene counts are the last frame of a sweep, as `__delu.perf()` reports them.

| view | what it draws | p50 | p95 | max |
|---|---|---:|---:|---:|
| fit (0.475), guard on, the shipped default | 2,000 notes, area links only | 3.7-3.8 | 3.9-4.2 | 4.3-15.4 |
| zoom 1.0, guard on (one sample) | 2,000 notes, area links only | 3.8 | 4.5 | 13.8 |
| fit, Show all | 7,959 lines, 10.4k quads | 3.3-3.4 | 3.7-3.8 | 10.1-15.1 |
| zoom 1.0, Show all, the heaviest | 7,959 lines, 5,909 quads, 2,074 glyphs | 9.3-13.0 | 10.0-14.7 | 10.2-17.7 |

The default view never draws the individual links at 2,000 notes: the hairball guard's budget is four lines per note
in view and this library has about four connections a note, so the guard held at fit, at 1.0 and at 1.6 in these runs
and the shipped settle is the first row. The heaviest picture the canvas can be made to draw, every line with every
note label, is the last row: p50 9.9 ms (the median of the three runs), p95 11.4, one run's p95 14.7 and one frame
17.7 while other work built. Every view is inside the 16.7 ms frame; the p50s are 20-60 % of it.

So the web does not run the settle at 10x native: it is 1.1-1.2x the native dev numbers at the same views, and about
3x the native release numbers for the heavy view (9.9 against 3.26 ms), because the settle's cost is scene
construction and text at a few thousand primitives, and `opt-level z` keeps that fast enough. The 30-80 ms estimate
does not hold.

**Decision: close G1; no GPU primitive.** The web, the only platform that could have earned it, draws the settle at
3.7-3.8 ms p50 in the shipped default view and 9.9 ms p50 in the heaviest view the UI can be made to draw, under
the 16.7 ms frame and far under the 30-80 ms the estimate suggested. A renderer primitive that could take 20-26 % of
a frame would not turn a late frame into an on-time one anywhere measured; against that it costs a new primitive
kind (per-instance positions, not the appendix's 16 uniforms), two backend pipelines, a WebGL2 texture variant and a
registry, shipped on every build by the owner's rule. The benches, the native release numbers and the web method stay
here for a future re-check: the Graph is the surface to revisit if it becomes a daily one, or if an upstream
instanced-line primitive lands (the unguarded fit case is exactly its shape).

**Reproduce (native):** `cargo test -p delu-pad --bin delu-pad settle_cost -- --ignored --nocapture` (the two
settle benches; `2000_notes` also runs the pan baseline, `frame_cost_for_2000_notes`), and the same with `--release`
for the release numbers.

**Reproduce (web):** build the shipped profile with the dev hooks (`cargo build --profile web --target
wasm32-unknown-unknown -p delu-pad --bin delu-pad --features dev-seed,debug-api`, then wasm-bindgen and `wasm-opt
-Oz` as `platforms/web/build.sh` does), bundle a 2,000-note vault with `platforms/web/bundle.py`, serve it with
`scripts/web-serve.py`, open `?lib=<name>` in the Orca browser, run `deluMotion.level('playful')` and
`deluMotion.freeze(0)`, open the Graph (cmd-shift-G), then sweep `deluMotion.freeze(t); __delu.draw()` for t = 0 to
512 ms in 16 ms steps. Toggle the hairball guard's Show all for the heavy view. The bench's own print says "dev
profile" whichever profile it runs; read the command line, not the label.
