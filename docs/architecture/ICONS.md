# Icon inventory

Where every interface icon comes from, for the licence summary in [THIRD_PARTY.md](../../THIRD_PARTY.md). Each SVG also names its source in a comment on its first line. `cargo xtask guard no-nucleo` fails if any shipped asset again names or derives from the retired commercial icon set Delupad does not hold a licence for (swapped out December 2026; proposal and coverage recount in `design/mockup-icons-replace.html`).

## Drawing rules: Lucide pinned, at 0.83 scale

Interface icons are Lucide (ISC), pinned at `lucide-static` 0.544.0, vendored file by file (`LICENSE-lucide` beside each folder; re-probe the pin before copying — current Lucide main has since removed/renamed `bold`, `trash-2`, `circle-help`), drawn at <b>0.83 geometry scale</b>:

- A 24 × 24 `viewBox`, `fill="none"`, `stroke="currentColor"`, `stroke-width="2"`, `stroke-linecap="round"`, `stroke-linejoin="round"`, with the Lucide drawing wrapped in `<g transform="translate(12 12) scale(0.83) translate(-12 -12)">`. Lucide spans ~83% of its box; at 0.83 the span is ~69% (the retired set's optical size) while the stroke stays 2/24 — span and weight both match what the app drew at 18 px before.
- Coordinates stay on Lucide's paths — no hand-tuning of vendored geometry. Filled states Lucide does not ship (`pin-filled`, `tree-triangle`, editor `pause-filled`) are project-drawn fills on the same Lucide geometry (fill + stroke `currentColor`, MIT), the pin tilted 45° everywhere (one shape, outline and filled).
- Project-drawn icons that sit beside them (the shell, the block handle, the slash and 转换为 menus, graph and palette faces) are redrawn to the same 24 box under the same 0.83 scale, so effective stroke matches Lucide exactly (1.66): former 18-grid drawings at scale 1.107 with stroke 1.5 (catalogue pair 1.4), former 16-grid drawings at scale 1.245 with stroke 1.333 (`dl-check-bold` 1.778, keeping its 4:3 extra weight). The group transform re-grids the original paths (x24/src-box, then x0.83). A redrawn file's opening comment says so.
- Size-fitted editor drawings keep their fitted grids (12/14/16/48: code folds, editor eye, equation-error, todo-check, reminders, triangles, file-type glyphs) — they are drawn for one in-place size, not as interface glyphs. The Delu brand marks (`delu-mark`, `delu-mark-error`) are cut by `scripts/brand-assets.sh`; do not edit by hand.
- Check a new icon at 12 px (block handle), 16 px (menus, toolbar) and 20 px (touch), in light and dark.

Each project-drawn file opens with a comment beginning Delupad project artwork (or 本项目绘制 on older files) that says what it shows.

## `assets/icons/`: 130 icons

Lucide pinned at `lucide-static` 0.544.0 (ISC), drawn at 0.83 geometry scale, swapped in December 2026 from the retired commercial icon set (74 distinct meanings; 69 files then, several names sharing one drawing). Project artwork (MIT) redrawn to the same rules. Checked 2026-12-13 against the pinned package by file name and shape. Three former files with no call site (`circle-filled`, `info-mark`, `search-clear`) were deleted rather than replaced.

| File | Source |
|---|---|
| `arrow-down.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `arrow-left.svg` | Lucide `arrow-left` (ISC, pinned 0.544.0), 0.83 scale |
| `arrow-redo.svg` | Lucide `redo-2` (ISC, pinned 0.544.0), 0.83 scale |
| `arrow-right.svg` | Lucide `arrow-right` (ISC, pinned 0.544.0), 0.83 scale |
| `arrow-undo.svg` | Lucide `undo-2` (ISC, pinned 0.544.0), 0.83 scale |
| `arrow-up.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `batch.svg` | Lucide `list-checks` (ISC, pinned 0.544.0), 0.83 scale |
| `bin.svg` | Lucide `trash-2` (ISC, pinned 0.544.0), 0.83 scale |
| `bold.svg` | Lucide `bold` (ISC, pinned 0.544.0), 0.83 scale |
| `braces.svg` | Lucide `code` (ISC, pinned 0.544.0), 0.83 scale |
| `check.svg` | Lucide `check` (ISC, pinned 0.544.0), 0.83 scale |
| `chevron-down.svg` | Lucide `chevron-down` (ISC, pinned 0.544.0), 0.83 scale |
| `chevron-left.svg` | Lucide `chevron-left` (ISC, pinned 0.544.0), 0.83 scale |
| `chevron-right.svg` | Lucide `chevron-right` (ISC, pinned 0.544.0), 0.83 scale |
| `circle-question.svg` | Lucide `circle-help` (ISC, pinned 0.544.0), 0.83 scale |
| `clipboard.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `code.svg` | Lucide `code` (ISC, pinned 0.544.0), 0.83 scale |
| `copy.svg` | Lucide `copy` (ISC, pinned 0.544.0), 0.83 scale |
| `delu-grip.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `delu-key.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `delu-mark-error.svg` | Project artwork (MIT), brand mark — see below |
| `delu-mark.svg` | Project artwork (MIT), brand mark — see below |
| `delu-tri.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `diamond.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `disclosure.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `divider.svg` | Lucide `minus` (ISC, pinned 0.544.0), 0.83 scale |
| `dl-arrow-l.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-arrow-r.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-beside.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-check-bold.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-check.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-chev-d.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-chev-r.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-filter.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-fit.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-folder-plus.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-graph.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-list.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-lock.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-mic.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-minus.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-ne.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-pause.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-play.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-plus.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-refresh.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-reply.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-route.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-search.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-sort.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-table.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-target.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `dl-x.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `doc-blocks.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `doc-md.svg` | Lucide `file-text` + project MD lettering (MIT), 0.83 scale |
| `doc.svg` | Lucide `file-text` (ISC, pinned 0.544.0), 0.83 scale |
| `dots.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ellipsis.svg` | Lucide `ellipsis` (ISC, pinned 0.544.0), 0.83 scale |
| `expand.svg` | Lucide `expand` (ISC, pinned 0.544.0), 0.83 scale |
| `export.svg` | Lucide `file-output` (ISC, pinned 0.544.0), 0.83 scale |
| `eye-open.svg` | Lucide `eye` (ISC, pinned 0.544.0), 0.83 scale |
| `eye.svg` | Lucide `eye` (ISC, pinned 0.544.0), 0.83 scale |
| `file-text.svg` | Lucide `file-text` (ISC, pinned 0.544.0), 0.83 scale |
| `folder-input.svg` | Lucide `folder-down` (ISC, pinned 0.544.0), 0.83 scale |
| `folder-open.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `folder-plus.svg` | Lucide `folder-plus` (ISC, pinned 0.544.0), 0.83 scale |
| `folder.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-check.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-date.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-link.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-lock.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-multi.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-number.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-select.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `ft-text.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `globe.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `grip.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `heading-1.svg` | Lucide `heading-1` (ISC, pinned 0.544.0), 0.83 scale |
| `heading-2.svg` | Lucide `heading-2` (ISC, pinned 0.544.0), 0.83 scale |
| `heading-3.svg` | Lucide `heading-3` (ISC, pinned 0.544.0), 0.83 scale |
| `image-broken.svg` | Lucide `image` (ISC, pinned 0.544.0), 0.83 scale |
| `import.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `inbox.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `indent-decrease.svg` | Lucide `list-indent-decrease` (ISC, pinned 0.544.0), 0.83 scale |
| `indent-increase.svg` | Lucide `list-indent-increase` (ISC, pinned 0.544.0), 0.83 scale |
| `info.svg` | Lucide `info` (ISC, pinned 0.544.0), 0.83 scale |
| `italic.svg` | Lucide `italic` (ISC, pinned 0.544.0), 0.83 scale |
| `keyboard.svg` | Lucide `keyboard` (ISC, pinned 0.544.0), 0.83 scale |
| `kind-assumption.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `kind-contradiction.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `kind-counterpoint.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `kind-fallacy.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `layer-front.svg` | Lucide `layers-2` (ISC, pinned 0.544.0), 0.83 scale |
| `link-chain.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `list-ordered.svg` | Lucide `list-ordered` (ISC, pinned 0.544.0), 0.83 scale |
| `list-todo.svg` | Lucide `list-todo` (ISC, pinned 0.544.0), 0.83 scale |
| `list.svg` | Lucide `list` (ISC, pinned 0.544.0), 0.83 scale |
| `lock.svg` | Lucide `lock` (ISC, pinned 0.544.0), 0.83 scale |
| `marker.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `minus.svg` | Lucide `minus` (ISC, pinned 0.544.0), 0.83 scale |
| `note-bubble.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `page-width.svg` | Lucide `move-horizontal` (ISC, pinned 0.544.0), 0.83 scale |
| `palette.svg` | Lucide `palette` (ISC, pinned 0.544.0), 0.83 scale |
| `panel-left.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `pen-line.svg` | Lucide `pen-line` (ISC, pinned 0.544.0), 0.83 scale |
| `pin-filled.svg` | Lucide `pin` tilted, filled variant (project fill, MIT), 0.83 scale |
| `pin-off.svg` | Lucide `pin-off` (ISC, pinned 0.544.0), 0.83 scale |
| `pin-tack.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `pin.svg` | Lucide `pin` tilted 45° (ISC, pinned), 0.83 scale |
| `plus.svg` | Lucide `plus` (ISC, pinned 0.544.0), 0.83 scale |
| `printer.svg` | Lucide `printer` (ISC, pinned 0.544.0), 0.83 scale |
| `quote.svg` | Lucide `quote` (ISC, pinned 0.544.0), 0.83 scale |
| `restore.svg` | Lucide `rotate-ccw` (ISC, pinned 0.544.0), 0.83 scale |
| `search.svg` | Lucide `search` (ISC, pinned 0.544.0), 0.83 scale |
| `settings-gear.svg` | Lucide `settings` (ISC, pinned 0.544.0), 0.83 scale |
| `sidebar.svg` | Lucide `panel-left` (ISC, pinned 0.544.0), 0.83 scale |
| `sigma.svg` | Lucide `sigma` (ISC, pinned 0.544.0), 0.83 scale |
| `sliders.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `sort-down.svg` | Lucide `arrow-down-1-0` (ISC, pinned 0.544.0), 0.83 scale |
| `star.svg` | Lucide `star` (ISC, pinned 0.544.0), 0.83 scale |
| `strikethrough.svg` | Lucide `strikethrough` (ISC, pinned 0.544.0), 0.83 scale |
| `text-search.svg` | Project A + sparkle (MIT), Lucide rules, 0.83 scale |
| `today.svg` | Project artwork (MIT), redrawn to Lucide 24/2 rules |
| `todo-check.svg` | Lucide `check` (ISC, pinned 0.544.0), 0.83 scale |
| `tree-triangle.svg` | Lucide `play` filled variant (project fill, MIT), 0.83 scale |
| `underline.svg` | Lucide `underline` (ISC, pinned 0.544.0), 0.83 scale |
| `view-grid.svg` | Lucide `layout-grid` (ISC, pinned 0.544.0), 0.83 scale |
| `view-list.svg` | Lucide `list` (ISC, pinned 0.544.0), 0.83 scale |
| `view-settings.svg` | Lucide `sliders-horizontal` (ISC, pinned 0.544.0), 0.83 scale |
| `x.svg` | Lucide `x` (ISC, pinned 0.544.0), 0.83 scale |

## `assets/editor-icons/`: 164 icons

The block types (block handle, slash menu, 转换为), the colour pickers' `palette`, and 55 further Lucide files are Lucide (ISC, pinned at `lucide-static` 0.544.0, drawn at 0.83 geometry scale — see the rules above); `pin`/`pin-filled` are the tilted Lucide pin (outline and project-filled variant). The 24 block-type files swapped in December 2026 from the retired commercial icon set:

| File | Lucide icon (pinned) |
|---|---|
| `alarm-clock.svg` | Lucide `alarm-clock` |
| `braces.svg` | Lucide `braces` |
| `button.svg` | Lucide `square-mouse-pointer` |
| `columns-2.svg` | Lucide `columns-2` |
| `file-text.svg` | Lucide `file-text` |
| `heading-1.svg` | Lucide `heading-1` |
| `heading-2.svg` | Lucide `heading-2` |
| `heading-3.svg` | Lucide `heading-3` |
| `heading-4.svg` | Lucide `heading-4` |
| `heading-5.svg` | Lucide `heading-5` |
| `heading-6.svg` | Lucide `heading-6` |
| `image.svg` | Lucide `image` |
| `link.svg` | Lucide `link` |
| `list.svg` | Lucide `list` |
| `list-ordered.svg` | Lucide `list-ordered` |
| `list-tree.svg` | Lucide `list-tree` |
| `palette.svg` | Lucide `palette` |
| `paperclip.svg` | Lucide `paperclip` |
| `quote.svg` | Lucide `quote` |
| `sigma.svg` | Lucide `sigma` |
| `table.svg` | Lucide `table` |
| `timer.svg` | Lucide `timer` |
| `todo.svg` | Lucide `square-check-big` |
| `type.svg` | Lucide `type` |

24 files. With them go the project-drawn filled variants on Lucide geometry (`pause-filled`; `pin-filled` above). Three editor files with no call site (`circle-filled`, `info-mark`, `search-clear`) were deleted rather than replaced, as in `assets/icons/`. The other Lucide files, re-pinned to 0.544.0 geometry and scaled alike (exceptions: `emoji-objects` keeps its project-added filament and `smile` keeps its vendored drawing — only the 0.83 wrap was applied):

| File | Lucide icon |
|---|---|
| `baseline.svg` | baseline |
| `calendar.svg` | calendar |
| `check.svg` | check |
| `chevron-down.svg` | chevron-down |
| `chevron-left.svg` | chevron-left |
| `chevron-right.svg` | chevron-right |
| `circle-check.svg` | circle-check |
| `circle-help.svg` | circle-help |
| `circle-play.svg` | circle-play (an earlier circle-play) |
| `crop.svg` | crop |
| `download.svg` | download |
| `ellipsis.svg` | ellipsis |
| `emoji-foods.svg` | apple (an earlier apple) |
| `emoji-frequent.svg` | clock-9 |
| `emoji-objects.svg` | lightbulb (lightbulb with a filament added) |
| `export.svg` | log-out |
| `eye-open.svg` | eye |
| `fit-page.svg` | maximize |
| `folder-input.svg` | folder-input |
| `globe.svg` | globe |
| `history.svg` | history |
| `image-reset.svg` | rotate-ccw |
| `import.svg` | import |
| `indent-decrease.svg` | list-indent-decrease |
| `indent-increase.svg` | list-indent-increase |
| `info.svg` | info |
| `layout-grid.svg` | layout-grid |
| `list-todo.svg` | list-todo |
| `maximize.svg` | maximize |
| `minus.svg` | minus |
| `move.svg` | move |
| `octagon-x.svg` | octagon-x |
| `pause-filled.svg` | pause |
| `pen-line.svg` | pen-line |
| `pin.svg` | pin |
| `pin-filled.svg` | pin |
| `pin-off.svg` | pin-off |
| `printer.svg` | printer |
| `redo.svg` | redo-2 |
| `restore.svg` | undo-2 |
| `rotate-ccw-square.svg` | rotate-ccw-square |
| `search.svg` | search |
| `shuffle.svg` | shuffle |
| `smile.svg` | face-slightly-smiling |
| `smile-plus.svg` | smile-plus |
| `square-plus.svg` | square-plus (an earlier square-plus) |
| `star.svg` | star |
| `text-search.svg` | text-search |
| `trash-2.svg` | trash-2 |
| `undo.svg` | undo-2 |
| `unlink.svg` | unlink |
| `upload.svg` | upload |
| `user.svg` | user |
| `wrap-text.svg` | text-wrap |
| `x.svg` | x |
| `zoom-in.svg` | zoom-in (an earlier zoom-in) |
| `zoom-out.svg` | zoom-out (an earlier zoom-out) |

The sidebar library tile is `assets/branding/delu-pad-symbol-small.svg`, the Delupad logo symbol (project artwork, MIT), not an interface icon. All logo files are listed in `design/logo/INVENTORY.md`.

Drawn by the project, phone toolbar and selection bar, in `assets/icons/` (5, MIT, redrawn to the unified rules above): `marker`, `note-bubble`, `arrow-up`, `arrow-down`, `clipboard`.

The Delu mark `delu-mark` (project artwork, MIT) is the kit's one-colour small symbol (`design/logo/svg/delu-pad-symbol-small-black.svg`: the dreaming pad with shut eyes, a round mouth and the turned corner), filled with `currentColor` and given 8 units of air so it sits with the 16 px set. `scripts/brand-assets.sh` cuts it from the kit; do not edit it by hand. It stands for Delu as an agent or character in the settings nav, the reader status, the palette, margin card headers, the graph panels and the touch layouts, tinted with the ink of the text beside it; it replaced the glasses icon. The live face in the voice surfaces, the filed toast and the first-run page is the same drawing in layers, also one colour (`delu_face::Coat::Mono`). Only the sidebar's library tile (and the phone's library header) keeps the live coloured face: that is the app's logo.

`delu-mark-error` is the same mark with the kit's worried mouth, a soft wave (`design/logo/svg/delu-pad-symbol-small-worried-black.svg`, also cut by `scripts/brand-assets.sh`). Code never names either file: `delu_face::mark(troubled)` picks one, and `troubled` is true while the line beside the mark says that something Delu tried went wrong (`delu_reader::state::State::troubled`). It is ink like the other one, never red. design/motion.md §5, "Worried", lists what counts.

Drawn by the project (83; three unused files deleted in the swap — `circle-filled`, `info-mark`, `search-clear` — and `callout`/`divider`/`catalogue-collapse`/`catalogue-list` redrawn to the unified rules; the 24-grid drawings are drawn at 0.83 scale like the Lucide ones, size-fitted ones kept fitted): `align-center`, `align-left`, `align-right`, `batch`, `bin`, `bold`, `button-link`, `callout`, `caption`, `caret-down`, `caret-up`, `catalogue-collapse`, `catalogue-list`, `code`, `code-fold-down`, `code-fold-right`, `column-add`, `copy`, `distribute-cols`, `divider`, `doc`, `doc-blue`, `doc-blue-lines`, `doc-info`, `emoji-activity`, `emoji-nature`, `emoji-people`, `emoji-places`, `emoji-symbols`, `equation-error`, `eye`, `file-fold`, `file-g-audio`, `file-g-code`, `file-g-excel`, `file-g-image`, `file-g-pdf`, `file-g-ppt`, `file-g-text`, `file-g-video`, `file-g-word`, `file-g-zip`, `file-page`, `grip-vertical`, `header-col`, `header-row`, `home`, `home-filled`, `image-broken`, `indent-align`, `italic`, `keyboard`, `merge-cells`, `one-to-one`, `page-width`, `play-filled`, `plus`, `reminder`, `reminder-filled`, `replace`, `row-add`, `scissors`, `sort-down`, `spinner`, `split-cells`, `strikethrough`, `swatch-none`, `todo-check`, `tree-triangle`, `triangle-down`, `triangle-right`, `underline`, `valign-bottom`, `valign-middle`, `valign-top`, `view-card`, `view-grid`, `view-list`, `view-preview`, `view-settings`, `view-text`, `volume-2`, `volume-x`.
