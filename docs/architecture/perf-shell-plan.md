# Shell performance plan: cached views, notify boundaries and Zed patterns

Status: plan, 4 Dec 2026. Batches 1 and 2 are in (see PERFORMANCE.md, "Shell frame (batch 2)"). Owner of the numbers: the perf DAG (`cicd/perf.yaml`).

This plan refactors the app shell (`apps/delu-pad`) so that a frame redraws only the part of the window that changed, as Zed's workspace does. It serves CONSTITUTION Article 4 (latency and smoothness) and Article 2 (power: no work at rest, less work per frame). Every batch below measures before and after with `tools/perf/perf_run.py bench`.

Upstream references are to zed-industries/zed at commit `fb729041c3c245389e60482d67f5340388aea396` (main, 4 Dec 2026), written `zed:<path>:<line>`. References into our pinned GPUI are `vendor/gpui/crates/gpui/...`.

## 1. How GPUI decides what to render

Four facts from our vendored GPUI drive the whole plan.

1. **A notify dirties the view and all its ancestors.** `cx.notify()` puts the entity in `dirty_views`; at the start of the next draw `invalidate_entities` walks each one up the dispatch tree with `mark_view_dirty` (`vendor/gpui/crates/gpui/src/window.rs:2528`, `:4009`). The root view is always an ancestor, so **the Workspace renders on every frame of every interaction**, whatever we do. The goal is not to stop that, it is to make that render cheap.
2. **Only a cached view skips its render.** A child embedded with `Entity::cached(style)` or `AnyView::cached(style)` (`vendor/gpui/crates/gpui/src/view.rs:46`, `:258`) replays last frame's prepaint and paint when its bounds, content mask, text style and opacity are unchanged and it is not dirty (`view.rs:545-551`). An entity embedded as a plain child (`.child(entity)`) renders whenever its parent does.
3. **A cached view does not re-render when an entity it reads changes.** The cache check looks at the view's own id only. A view that reads another entity in its render must observe it: `cx.observe(&model, |_, _, cx| cx.notify())`. This is what Zed's dock and title bar do (`zed:crates/workspace/src/dock.rs:627`, `:1373`; `zed:crates/title_bar/src/title_bar.rs:499`).
4. **Three things notify the view that rendered an element, not the entity you name:** `window.request_animation_frame()` (`window.rs:3067`), hover and group-hover style changes (`vendor/gpui/crates/gpui/src/elements/div.rs:2961-2993`), and our `design::motion` arrive and presence helpers, which call `request_animation_frame`. Today every one of them, outside the editor, the margin and the graph canvas, notifies the Workspace. And `window.refresh()` (`window.rs:2703`) turns caching off for the whole next frame (`view.rs:550`, `!window.refreshing`).

## 2. Where we are: audit of apps/delu-pad

The app has 13 `impl Render` types. Only five are real views inside the main window: `Workspace` (`app.rs:3576`), `Editor` (`editor/render.rs:2776`), `MarginView` (`delu_reader/margin.rs:70`), `GraphCanvas` (`delu_graph/ui/canvas.rs:352`) and `TextField` (`input.rs:882`). None is embedded with `.cached()`. Everything else is a method on `Workspace` that builds elements inline.

### 2.1 Inline-rendered on every frame

`Workspace::render_root` (`app.rs:3584`, about 550 lines) calls more than 40 region builders on every draw. On a pan frame, a caret blink, a sidebar hover or a keystroke, all of these run:

| Region | Builder | Per-frame cost found |
|---|---|---|
| Sidebar | `render_delu_sidebar` (`delu_shell.rs:521`) | `sync_sidebar_state`; `shell_counts` builds two `HashMap`s over all entries; three filters over all entries for Today, Inbox and Pinned with a `String` clone per row; a count of all notes; `Tree::new(&entries).rows(..)` plus `reorder` (`:756`); one element per visible tree row, **not virtualised** |
| Top bar | `desk_top_bar` (`app.rs:771`) | rebuilt with its ghost during focus fades |
| Status bar | `delu_status_bar` (`delu_shell.rs:1427`) | a linear `find` over entries, `format!` of the path, and `e.body.split_whitespace().count()` (`:1443`): **a word count of the whole open note on every frame**, including every pan and every blink |
| Editor | `.children(self.editor.clone()...)` | the Editor renders on every Workspace render (plain child) |
| Margin | `render_margin` (`delu_reader/glue.rs:151`) | plain child; `MarginView` clones the cards, undo list and heights out of the Workspace on each render |
| Graph page | `gx_view` (`delu_graph/ui/graph_view.rs:1485`) | top bar, filter chips, overlays, peek card, side panel, and `Input` handed to the canvas on every draw |
| Palette | `render_search` to `render_palette` (`delu_palette.rs:536`) | `palette_rows` on every render (`:553`), and with an empty query `search_rows("")` collects and sorts all entries by recency |
| Folder, Trash, Settings | `render_folder`, `render_trash`, `render_settings` | inline; the folder page already uses `uniform_list` |
| About 20 overlays | menus, dialogs, toasts, history, drag overlays | mostly `None` when closed, but each is called |

Work the root render also does every frame: `sync_note_rows` (cheap: guarded by `entries.generation()`), `undo_menu_names` plus a deferred `menus_follow` while the window is active, `sync_focus`, `native_sidebar.sync`, `editor::image::frame_drawn`, and the loading layer.

What this means today, per interaction (by reading the code; batch 1 turns these into counts):

| Interaction | Notified view | Renders per frame |
|---|---|---|
| Graph pan or zoom | `GraphCanvas` | Workspace, the whole `gx_view`, sidebar, status bar (with the word count), and the Editor if a note was open beside the graph |
| Caret blink, every 500 ms for 10 s after a key | `Editor` | Workspace and everything above. The Workspace also observes the editor (`glue.rs:788` for the margin, `:822` for the caret) |
| Typing a character | `Editor` | same as blink, plus the reader's caret check |
| Hover onto a sidebar row | Workspace (hover notifies the view that rendered the row) | everything |
| Edge hover on the graph | `GraphCanvas`, then `Out::Peek` notifies the Workspace (`graph_view.rs:698`) | everything |
| A keystroke in the palette | `TextField` | everything, plus the palette rows recomputed |

### 2.2 Notifies that are too broad

- `cx.notify()` on the Workspace: 49 sites in `app.rs`, 23 in `sidebar.rs`, 29 in `graph_view.rs`, 17 in `delu_reader/glue.rs`. State that only one region shows (`shell.quick` toggles, `gx.peek`, `reader.hover`, `search_sel`, `nav_ink`) lives on the Workspace, so changing it notifies everything.
- `cx.observe(&ed, |_, _, cx| cx.notify())` inside `MarginView::new` (`glue.rs:788`) is right in kind (the margin follows the editor) but, while the margin is uncached, adds nothing; once cached it is the needed edge.
- `window.refresh()` in shared components disables every cache for a frame: `design/menu.rs` (6 sites), `design/toast.rs:421`, `design/scroll.rs:186`, `design/focus.rs:50`, `delu_mobile/swipe.rs` and `layer.rs`. Harmless today, costly once regions are cached.

### 2.3 Lists that are not virtualised

| List | Where | Rows at 5k notes |
|---|---|---|
| Sidebar Notes tree and Linked here | `delu_shell.rs:756` | every row of every unfolded folder |
| Phone and tablet library | `delu_mobile/shell.rs:95` | same |
| Graph Table mode | `delu_graph/ui/lists.rs:720` (`for e in &scene.edges`) | one row per relation, 1,000+ on the 500-note bench vault |
| Trash, version history, shortcuts | `trash.rs`, `history.rs`, `shortcuts.rs` | bounded in practice; leave as they are |

Already virtualised: the editor (`ListState`, `editor/view.rs:590`), folder page rows and grid (`folder_page.rs:1890`, `:2098`), the font list (`settings.rs:2200`), the catalogue (`editor/catalogue.rs:528`) and loose notes (`delu_graph/ui/loose.rs:225`).

### 2.4 Text shaped, allocations and timers

- Text shaping in render: GPUI keeps last frame's line layouts and reuses a line with the same text, font and size (`zed:crates/gpui/src/text_system/line_layout.rs:669-770`, `LineLayoutCache`, `reuse_layouts`), so an unchanged label costs a hash lookup, not a shape. A cached view goes further: `reuse_layouts` copies its lines without even the lookup. The ad-hoc `shape_line` calls in `ui.rs` (`truncated`, the tooltip), `thumb_text.rs` and `design/toast.rs` are therefore fine once their region is cached. Graph labels are already cached by text in `delu_graph/ui/paint.rs`.
- Allocations per frame: the sidebar's `HashMap<String, usize>` of counts, `Vec<(String, String)>` of quick rows, the tree row `Vec`; `format!` ids such as `SharedString::from(format!("vr-{label}"))` in `lists.rs`; the status bar path `format!`; `MarginView` cloning `cards`, `undo` and `heights`; `palette_rows`.
- Timers. On an event: caret blink (stops after 10 blinks or on blur, like Zed's `BlinkManager`, `zed:crates/editor/src/blink_manager.rs:6`), toast, menu grace. Recurring while idle (already listed in CONSTITUTION Article 2 as known): the app loop every 2 s (`app.rs:1094`: folder check, open-file stat, folder shape), the reminders check every 15 s (`app.rs:1167`), `local_folders.rs:689` every 2 s, and the sync watcher. The reminders loop can become one wake-up at the next due time, as `ReaderSession::next_wake` does. The file loops belong to the watcher work in `docs/architecture/APP.md` ("Watcher") and are out of scope here.

## 3. How Zed keeps frames cheap

| Pattern | Zed source | What it does |
|---|---|---|
| Workspace as a thin composer | `zed:crates/workspace/src/workspace.rs:10113` (`impl Render for Workspace`), `:10188` (title bar item), `:10617-10620` (status bar, toast layer) | The root render lays out docks, center, status bar, title bar and layers, each an entity. It holds almost no per-frame logic |
| Panes and panels cached | `zed:crates/workspace/src/pane_group.rs:534-536` (`AnyView::from(pane).cached(StyleRefinement::default().v_flex().size_full())`), `zed:crates/workspace/src/dock.rs:1352-1356` (`panel.to_any().cached(..)`) | A notify in one pane or panel never re-renders the others |
| Observe what you show | `dock.rs:627` (dock observes its panels), `:1373-1374` (button bar observes the dock and settings), `title_bar.rs:499`, `:514`, `:1145` | Cached views stay correct by subscribing to exactly the models they read |
| Status items as views | `zed:crates/workspace/src/status_bar.rs:42` (`StatusItemView`), `:100`, `:202` | Each item notifies itself; a cursor-position change redraws one item |
| Modal layer | `zed:crates/workspace/src/modal_layer.rs:95-143` (`ActiveModal`, `ModalLayer`, `toggle_modal`), `:224` (`hide_modal`) | One entity owns the open modal (palette, file finder), its focus and its dismissal |
| Virtualised lists with a flattened model | `zed:crates/project_panel/src/project_panel.rs:7784` (`uniform_list("entries", item_count, cx.processor(..))`), `:4628` (`update_visible_entries`), `:170-176` (`update_visible_entries_task`, a background task) | The tree is flattened when it changes, off the main thread for big trees; render only builds the rows in view |
| Pickers | `zed:crates/picker/src/picker.rs:460` (`Picker::uniform_list`), `:575` (`Picker::list`), `:1222` (`update_matches`), `:1264` (`matches_updated`) | Matching runs when the query changes, not in render; rows are a virtual list |
| uniform_list measures one row | `zed:crates/gpui/src/elements/uniform_list.rs:654` (`measure_item`) | Fixed-height rows: one measure, then arithmetic |
| Editor lays out only what is visible | `zed:crates/editor/src/element.rs:1170` (`visible_display_row_range`), `zed:crates/editor/src/display_map.rs:9-13`, `:209` (layered maps synced by edits) | Derived data is updated by edits; a frame touches visible rows only |
| Caret blink with an epoch | `zed:crates/editor/src/blink_manager.rs:6-65` | Blinks stop when unfocused; a stale timer is ignored by epoch. We already copy this (`editor/view.rs:730`) |

## 4. Target entity tree

```
Workspace (root, uncached; renders every frame, must stay under 0.3 ms)
├── TopBar            .cached(size_full)   observes Workspace (key-filtered), Editor title
├── Sidebar           .cached(size_full)   owns SidebarModel; observes Library (entries) and current note
│   └── uniform_list  "dl-tree"            rows from SidebarModel.rows (flattened on change)
├── Page (one of)
│   ├── DocPage       .cached(size_full)
│   │   ├── Editor    .cached(size_full)   notifies itself (keys, blink, scroll)
│   │   └── Margin    .cached(size_full)   observes Editor and ReaderState
│   ├── FolderPage    .cached(size_full)   existing uniform_list inside
│   ├── GraphPage     .cached(size_full)   chips, side panel; observes GraphUi state
│   │   ├── GraphCanvas .cached(size_full) pan, zoom, hover, edge peek, zoom %; Input set on change
│   │   └── GraphSide   .cached(..)        side panel, loose list, table (uniform_list)
│   ├── TrashPage, SettingsPage            cached; rarely on screen during heavy interaction
├── StatusBar         .cached(h 24px)      word count memoised by note revision
├── ModalLayer        entity               palette (PaletteView), search, dialogs
└── Overlays          deferred()           menus, toasts, drag ghosts (unchanged)
```

Rules for every cached region:

- Embed with `.cached(StyleRefinement::default().size_full())` or a definite height; caching needs a definite size, it does not measure content.
- Read only the models it observes. A region that still reads Workspace fields observes the Workspace through a cheap key: it stores the last key (for example `(entries.generation(), current, view, sidebar_width)`) and notifies itself only when it changes. This keeps the migration safe: correctness first, then narrow the key as state moves out.
- Keep hover, animation and scroll state on the region, so `request_animation_frame` and hover notify the region, not the Workspace.
- Do not clear shared bounds maps per frame. A reused prepaint does not re-run `canvas` closures, so `more_bounds`, `theme_anchor`, `pref_anchors` and the devtools row probes must keep last frame's values (today `sync_sidebar_state` clears `more_bounds` on every sidebar render).

## 5. Notify boundaries

| State | Owner after the refactor | Who is notified |
|---|---|---|
| Camera, drag, hover node, hover edge, peek card, zoom % | `GraphCanvas` | canvas only (and the uncached ancestors: Workspace, GraphPage render, both kept cheap) |
| Selected node, mode, filters, depth | `GraphUi` model | GraphPage and canvas (`Input` pushed with a notify only when it differs) |
| Caret, selection, blink, scroll, typed text | `Editor` | Editor; Margin through its observe; StatusBar through a `Changed` event, debounced to the note revision |
| Margin cards, hover, reply field | `ReaderState` model | Margin only |
| Sidebar folds, quick sections, sidebar scroll, row hover | `Sidebar` | Sidebar only |
| Library entries | Workspace `entries` (generation counter) | Sidebar, FolderPage and Palette through the generation key |
| Palette query, selection, rows | `PaletteView` | Palette only; rows recomputed on query change |
| View switch, sidebar open, window size, theme | Workspace | everything (rare, user-driven) |

Rules: `cx.notify()` only when something visible changed (compare first, as `sync_note_rows` does); prefer typed events (`cx.emit` plus `subscribe`) to blanket `observe` when the listener needs only some changes; replace `window.refresh()` with a notify on the owning entity, except for theme, font and hot-patch changes, which really are global (`cx.refresh_windows()`).

## 6. Other Zed optimisations to adopt

Gains are expected effects per frame of the named interaction, to be confirmed by the batch that ships each one. Cost is implementation effort. Risk is the chance of a visible regression.

| # | Optimisation | Expected gain | Cost | Risk |
|---|---|---|---|---|
| 1 | Cached regions (section 4), Zed's pane and panel caching | Pan, blink, typing, hover: render work drops to the notified region plus a thin root. Largest single win | Medium: `app.rs` composition, one view type per region | Medium: stale regions if an observe is missing; bounds maps cleared per frame (section 4) |
| 2 | Observe and event edges instead of Workspace notifies (dock.rs, title_bar.rs) | Fewer full frames on clicks and hovers | Medium, spread across feature files | Low to medium: forgotten edges show as stale UI, caught by render tests |
| 3 | Flattened sidebar model plus `uniform_list` (project_panel.rs) | Sidebar render from O(notes) to O(rows on screen); at 5k notes, hundreds of row elements to about 30 | Medium | Medium: drag and drop, rename field, keyboard navigation and the devtools row probe live in those rows |
| 4 | Build the flattened model off the main thread for big libraries (project_panel.rs:170) | Library change at 15k to 50k notes stops blocking a frame | Low once 3 exists | Low: show the previous rows until the task lands |
| 5 | ModalLayer and PaletteView (modal_layer.rs, picker.rs) | Palette keystroke renders the palette only; rows computed once per query; empty-query recency list memoised by generation | Medium | Low: focus restore on dismiss must match today |
| 6 | Status items as small views (status_bar.rs) | Word count leaves the per-frame path (today a full-note `split_whitespace` per frame) | Low | Low |
| 7 | Remove `window.refresh()` from shared components | Keeps caches valid during menus, toasts, scrollbar fades | Low | Low to medium: a component that relied on a global redraw shows stale |
| 8 | Graph Table as `uniform_list` | Table mode on 1,000+ relations: rows in view only | Low | Low |
| 9 | Edge peek card and zoom badge drawn by the canvas | Edge hover no longer notifies the Workspace | Low | Low |
| 10 | Reminders loop as one scheduled wake-up at the next due time (Zed's timers are per event; our `ReaderSession::next_wake`) | One fewer recurring wake-up at idle (CONSTITUTION Article 2 list) | Low | Low: a due time added while asleep must reschedule |
| 11 | Caret as its own tiny view over the editor (beyond Zed: Zed re-renders the editor element on blink) | Blink frames render only the caret; matters on battery during the 10 s blink window | Medium | Medium: IME, selection and caret position must stay in sync. Do last, only if blink still shows in the counts after batch 2 |
| 12 | Text in custom elements shaped in prepaint for visible items only (editor element.rs) | Little today: `LineLayoutCache` already reuses lines; cached regions reuse them without lookup | none now | none |

Not adopted: Zed's split panes and dock zoom (no product need), a spatial index for graph hit tests (measured 41 us without one, commit `b4556eae`), and `ztracing` (our devtools counters below are enough).

## 7. Measurement method

Everything is measured with the existing harness, on the reference M-series Mac, release build with `--features devtools`, through the perf DAG or by hand:

```sh
cargo build --release -p delu-pad --bin delu-pad --features devtools    # on main, by the owner
python3 tools/perf/perf_run.py bench --binary target/release/delu-pad  # typing_scroll, open, search, graph_canvas, shell
python3 tools/perf/perf_run.py report
```

- **Scenes.** `typing_scroll` (1,000,000-character document), `open` and `search` (5,000-note vault), `graph_canvas` (`tools/harness/examples/perf-graph.txt`: 500-note vault, wheel, pinch, 12 drag steps), and a new `shell` scene (`perf-shell.txt`, batch 1): hover sweep over 20 sidebar rows, sidebar scroll, folder toggle, palette open and four keystrokes, caret blink window, sidebar toggle.
- **Frame time.** The bench line already gives step and frame p50, p95, max and drops over 16.7 and 8.3 ms (`devtools.rs:476-510`).
- **Render counts per interaction.** Batch 1 adds a per-view counter: how many times each view type rendered, and how many times a cached view was reused instead, per bench step. It goes into the bench line as `renders {Workspace: n, Sidebar: n, ...} reused {...}`, and `perf_run.py` records them under `bench.json`. Counts are deterministic, so they are the acceptance numbers; times are the confirmation.
- **Root render time.** `devtools::frame_begin` already starts a timer in the root render; batch 1 records the root's own render time (the Workspace's share) next to the editor's `RENDER_NS`.
- **Idle 0 fps.** A new devtools step `idle <ms>` counts window draws over the period. The shell scene ends with the note open and focused, waits out the blink window (10 blinks of 500 ms), then `idle 5000` must log 0 draws; the graph scene does the same after the layout settles. `perf_run.py idle` (`idle_probe.py`) keeps judging idle CPU and footprint against `cicd/budgets.json`.
- **Unit tests.** Each batch adds `#[gpui::test]` render-count tests in the style of `delu_graph/ui/perf_tests.rs` (`a_pan_draws_the_canvas_and_moves_the_cached_lines`): drive the interaction with `VisualTestContext`, assert the counts. They run in `cargo test -p delu-pad` and catch a missing cache or a too-broad notify without a release build.
- **Memory.** Caching keeps last frame's prepaint and paint ranges per cached view, which GPUI holds anyway for the current frame; expect no measurable change. `perf_run.py idle` footprint at 2k and 15k notes must stay within 2 % of the baseline.

## 8. Build plan

Five Sonnet batches. Batches 1 and 2 run alone and in order; batches 3, 4 and 5 run in parallel after batch 2 has merged. No two batches share a file. Each batch records before and after numbers from the same machine in its commit, and runs the scoped checks plus `cargo check -p delu-pad --target wasm32-unknown-unknown --bin delu-pad`. Numbers marked "baseline" are taken by batch 1 on main and written into `docs/architecture/PERFORMANCE.md`; later targets are relative to them where an absolute number would be a guess.

### Batch 1: measure (alone, first)

Files: `vendor/gpui/crates/gpui/src/view.rs` and `vendor/gpui/crates/gpui/Cargo.toml` (a `render-counts` feature: one counter call in `View for Entity<T>::render` and one in the cache-hit branch of `prepaint_view`, keyed by `type_name::<T>()`; recorded with `cargo xtask vendor save render-counts`), `apps/delu-pad/Cargo.toml` (`devtools` turns on `gpui/render-counts`), `apps/delu-pad/src/devtools.rs`, `tools/perf/perf_run.py`, `tools/harness/examples/perf-shell.txt` (new), `cicd/budgets.json`, `docs/architecture/PERFORMANCE.md`.

Work:
- The counters, the `renders` and `reused` fields in the bench line, root render time, and the `idle <ms>` step.
- `row`, `anchor` and `hoverrow` lookups draw one refreshed frame (`window.refresh()`) before reading the probes, so the harness keeps working once regions are cached.
- The `shell` scene in `perf_run.py bench`; `report` prints per-scene render counts.
- Proposed budgets (status "proposed"): `shell.idle_draws` = 0, `graph.pan_frame_p95_ms` and `shell.hover_frame_p95_ms` at the 8.3 ms 120 Hz line.

Acceptance: `render-counts` is reachable only through `devtools`, which `cargo xtask guard no-hotpatch` already keeps out of release graphs; the baseline table in `PERFORMANCE.md` lists, for each scene, frame p50 and p95 and the render count of each view per step; `idle 5000` logs 0 draws on main (if not, that is a finding to fix first).

### Batch 2: shell frame and cached regions (alone, after 1)

Files: `apps/delu-pad/src/app.rs`, `apps/delu-pad/src/app/render_tests.rs`, new `apps/delu-pad/src/shell/` (`mod.rs`, `region.rs`, `modal_layer.rs`, `top_bar.rs`, `status_bar.rs`), `apps/delu-pad/src/main.rs` (the `mod shell` line). The regions call today's builders by name; batches 3 to 5 keep those method signatures (`render_delu_sidebar`, `gx_view`, `render_search`, `render_margin`, `delu_status_bar`), so they change only their own files.

Work:
- `render_root` becomes a composer: sidebar, top bar, page, status bar, editor and margin slots are entities embedded with `.cached(..)`. At first, the regions are thin views that call today's builders (`render_delu_sidebar`, `gx_view`, `render_folder`, ...) through a `WeakEntity<Workspace>`, as `MarginView` already does, and observe the Workspace through a key (section 4). Behaviour does not change; child-originated notifies stop re-rendering siblings.
- The Editor is embedded `.cached(size_full)`. The editor's blink keeps notifying only the editor; the Workspace's `observe(&ed)` for the caret (`glue.rs:822`) stays, since it does not notify.
- `ModalLayer` entity (Zed's `modal_layer.rs`) with `toggle` and `hide`, holding an `Option<AnyView>`; nothing uses it yet besides tests.
- `StatusBar` and `TopBar` as views; the status bar's word count is computed once per note revision (the entries generation and the editor's `Changed` event), not per frame.
- No O(N) work left in the root render: anything that is not composition moves to the event that changes it, or is guarded by a generation key. Audit the 49 `cx.notify()` sites in `app.rs` for compare-before-notify.
- The reminders loop becomes one wake-up at the next due time (`app.rs:1167`).

Acceptance (shell and graph scenes, against the batch 1 baseline):
- Graph pan, per drag step: Editor, Sidebar, TopBar and StatusBar renders 0; Workspace root render time p95 at most 0.3 ms.
- Caret blink: per blink, renders Workspace 1, Editor 1, everything else 0.
- Typing (`typing_scroll`): frame p95 no worse than baseline, stays under the 8 ms budget (`latency.typing_p95_ms`, measured 5.78).
- Idle: `idle 5000` 0 draws; `perf_run.py idle` CPU at 2k notes still within the 0.3 % gate; footprint within 2 %.
- Render tests: a sidebar hover, a blink and a pan, each asserting the counts above.

### Batch 3: sidebar (parallel with 4 and 5)

Files: `apps/delu-pad/src/delu_shell.rs`, `apps/delu-pad/src/tree.rs`, `apps/delu-pad/src/sidebar.rs`, `apps/delu-pad/src/delu_mobile/shell.rs`, new `apps/delu-pad/src/sidebar_model.rs`.

Work:
- `SidebarModel`: counts, Today, Inbox, Pinned, the flattened tree rows (with depth and order) and Linked here, rebuilt only when its key changes (`entries.generation()`, the set of unfolded folders, the current note, the folder order). Over 5,000 notes, built with `background_spawn` while the previous rows stay on screen (project_panel.rs:170).
- Notes and Linked here rows in one `uniform_list` with a scroll handle; the row keeps its `row_probe`, drag and drop, rename field and keyboard navigation.
- Sidebar-only state (`shell.quick` toggles, list scroll, row hover) notifies the sidebar region, not the Workspace; `more_bounds` is no longer cleared per render.
- The phone and tablet library reuse the same model.

Acceptance (shell scene, 5,000-note vault):
- Hover sweep over 20 rows: per step, renders Sidebar 1, Editor 0, TopBar 0, StatusBar 0; frame p95 at most half the baseline and under 8.3 ms.
- Sidebar render with the tree unfolded: rows built at most rows on screen plus 2 (count logged by the model), whatever the library size.
- Folder toggle: one model rebuild, frame p95 under 16.7 ms at 15,000 notes.
- `row` harness scripts (`sort_stable.py`, `pins_order.py`, `manual_order.py`) pass unchanged.

### Batch 4: graph page (parallel with 3 and 5)

Files: `apps/delu-pad/src/delu_graph/ui/graph_view.rs`, `canvas.rs`, `lists.rs`, `loose.rs`, `panel.rs`, `mod.rs`, `perf_tests.rs`, `paint.rs`.

Work:
- `GraphCanvas` embedded `.cached(size_full)`; the Workspace sets `Input` only when it differs, and notifies the canvas then, instead of handing it over on every draw.
- The peek card and edge hover move into the canvas (`Out::Peek` no longer notifies the Workspace); camera-dependent overlays draw in the canvas paint.
- The side panel and the loose list as a cached `GraphSide` view; Table mode as a `uniform_list`.
- `perf_tests.rs`: the host test asserts that a sibling view embedded beside the canvas renders 0 times during a pan.

Acceptance (graph_canvas scene, 500-note vault):
- Per drag step: `GraphCanvas` renders 1 (restated after batch 2: the counter does not miss it. `pointer_move` notifies the canvas and it is a plain child, so a real drag step renders it once. In batch 2's runs of `perf-graph.txt` no `GraphCanvas` or `GraphModel` notify happened at all and only the Workspace rendered, so the scene did not show the Graph page: the palette's Enter opened something else. Fix the scene first, and make it fail when `GraphCanvas` is absent from the counts), GraphSide 0, Sidebar 0, Editor 0; Workspace and GraphPage render time together at most 0.5 ms.
- Drag frame p95 at most 8.3 ms, and no worse than the baseline.
- Edge hover: Workspace renders only as the canvas's ancestor; Sidebar and GraphSide 0.
- Table mode on the bench vault: rows built at most rows on screen plus 2.
- Idle after the layout settles: 0 draws in `idle 5000` (the existing `an_idle_canvas_draws_no_frames` test still passes).

### Batch 5: palette, margin and shared components (parallel with 3 and 4)

Files: `apps/delu-pad/src/delu_palette.rs`, `apps/delu-pad/src/search.rs`, `apps/delu-pad/src/delu_reader/glue.rs`, `apps/delu-pad/src/delu_reader/margin.rs`, `apps/delu-pad/src/delu_reader/state.rs`, `apps/delu-pad/src/design/menu.rs`, `design/toast.rs`, `design/scroll.rs`, `design/focus.rs`, `apps/delu-pad/src/delu_mobile/swipe.rs`, `delu_mobile/layer.rs`.

Work:
- `PaletteView` in the `ModalLayer` (Zed's picker pattern): rows recomputed on query change and on library generation change, not per render; the empty-query recency list memoised by generation; selection and stagger state on the view.
- `ReaderState` as a model that the margin observes; `MarginView` reads from it without cloning the card list per render, and is embedded cached by `render_margin`.
- `window.refresh()` in shared components replaced by a notify on the owning view.

Acceptance:
- `search` scene: per keystroke, renders Palette 1, Sidebar 0, Editor 0; `latency.search_keystroke_ms` under its 50 ms budget and no worse than baseline.
- Opening a menu, a toast arriving and a scrollbar fade: cached regions still reused (reused count above 0 on those frames).
- Margin: a blink renders the margin 0 times; a new card renders the margin once and the editor at most once.
- `toast_stack.py`, `toast_pause.py`, `submenu_grace.py` pass unchanged.

## 9. Risks and how to catch them

- **Stale regions.** A region that reads something it does not observe shows old data. Each region documents what it observes next to its `new`; render tests change each input and assert one render.
- **Bounds recorded in prepaint.** A reused prepaint does not re-run `canvas` closures. Never clear an anchor map per frame; let entries be overwritten.
- **Opacity in the cache key.** A region inside a fading parent (`motion::arrive`, `chrome_fade`) re-renders on each fade frame. That is correct and short (160 ms), but keep fades on the region itself rather than an ancestor where possible.
- **Element state ids change** when a subtree moves into a new view: scroll offsets and motion slots reset once on upgrade. Acceptable.
- **Web build.** `.cached()` is plain GPUI and works on `gpui_web`; the QA agent checks the web build on main after each batch.
- **Hot patching** (`hotpatch` feature): a patch must call `cx.refresh_windows()` so cached regions pick up new code (dev only).
