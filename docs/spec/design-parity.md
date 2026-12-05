# Design parity: web build vs design/mockup.html

Checked in the Orca browser at 1438x1098 (the mockup frame), scale 1, same content (demo library in `platforms/web/delu-library/`).
Pairs (mockup left, web right): `docs/screenshots/web-match-desktop-main.png`, `web-match-dark.png`. Before: `web-parity-note-before.png`; after: `web-parity-note-after.png`.

## Table

Pairs (mockup left, web right): `web-match-desktop-main.png`, `web-match-dark.png`, `web-match-settings-sidebar.png`. `web-match-desktop-main-real-diff.png` marks in red what is left of the light screen after the antialiasing filter below.

How the diff is made (same viewport, mockup.html rendered in the same Orca browser): both images are blurred (Gaussian 2.2 px) and a pixel only counts when no shift of the other image by up to 2 px makes it match, so antialiasing and 1-2 px glyph offsets drop out. Raw pixels over threshold are about 11% (mostly text edges); after the filter:

| Screen | Raw diff px >24 | Real diff (filtered) |
|---|---|---|
| Light, desktop main (1438 x 1098) | 179,588 (11.4%) | 5,648 (0.36%) |
| Dark (design/dark.png state) | 167,682 (10.6%) | 5,345 (0.34%) |
| Settings, Delu (1180 x 820) | 96,898 | 44,856 (4.6%), all in the page body owned by the settings screen (extra providers, key state), not the sidebar |

What the 0.38% is (light): the status bar path text and the sidebar footer (web-only, below), the "Check me" key cap glyphs, a few word-spacing shifts in the paragraph text (Newsreader hinting) and the last lines of the contradiction card (its text wraps one word earlier).

| Screen | Element | Status |
|---|---|---|
| Writing | Sidebar structure, order, counts (Essays 7, Reading notes 38, Life admin 12, Journal 214, Inbox 3), Linked here | fixed (`src/delu_shell.rs`, `.delu/folder-order`) |
| Writing | Top bar, cadence dropdown, note header, status bar rows | fixed |
| Writing | Body, headings (gaps 30/17), callout, to-dos, title letter-spacing | fixed |
| Writing | Block hover + and grip, Alt+Up / Alt+Down | fixed |
| Writing | Margin cards: selected card, "2 of 4", "You" note, contradiction quote with "Flat hunt — shortlist · 14 Mar" | fixed |
| Dark | Colours, cards, chips | fixed (0.34% real) |
| Settings | Sidebar: dots, "Settings" label, 28 px rows, active row, Delu mark icon | fixed |
| Settings | Page body (providers, key row) | owned by the settings screen, see its section below |

## Remaining differences and reasons

- Footer: the mockup says `~/Notes · 412 files`. The browser has no folder path, so the web build shows the library's name (`Field Notes · 412 files`). This is the one intended web-only difference of the shell. The same goes for the status bar path (`/Field Notes/Essays/...`, and the file name as stored: `Stop making cities build parking.md` against the mockup's slug).
- Window dots show only on web, since native has real traffic lights. The settings frame has no rounded window border for the same reason.
- Check me key cap: the glyphs inside the key cap differ slightly from the mockup's.

## Choices
- Folder order and default expansion: `.delu/folder-order` in the library (a " +" suffix opens a folder by default; `Folder/*` shows only the children listed by name, and a folder that hides any ends with "Show all n", which reveals them for the session; `- Name` hides a folder from the tree, its notes still count).
- Demo data: `platforms/web/demo_filler.py` adds sample notes on a staged copy at build time (never in the repo): Essays 7, Reading notes 38, Life admin 12, Journal 214, Inbox 3 (the notes outside any folder), plus 138 in an `Archive` folder the tree hides, so the footer reads 412 files. The mockup's own folder counts add to 274, so the other 138 have to live somewhere. Bundle size 2.8 KB to 7.1 KB packed; first load measured 3 runs each with and without the filler (median 2.8 s both, runs vary 2.3-6.3 s), no measurable cost.
- The contradiction card sits 9 px higher than its paragraph, as in the mockup (`--y:-6px`).
- Today = notes modified today. Pinned = frontmatter `pinned: true`. Inbox = notes in a folder named Inbox or with no folder.
- "N open points" counts Pinned AI notes; "2 of 4" ignores your own notes.
- Linked here scans note text for `[[title]]`.
- Home opens the latest note; the demo library names it in `.web/home`.

---

# Focus mode and contradiction card (reader agent)

Pairs in docs/screenshots: `web-match-focus.png` (web build, 1120 x 700, dark) beside `web-match-focus-mockup.png` (design/focus.png). No ImageMagick on the machine, so no diff image was made; the comparison is by eye.

## Focus mode (design/focus.png)

Matched: dark paper, only the pinned note's underline (double plum) and its 20 px glyph tile in a gutter 28 px right of the text column, other paragraphs at 40 % with the caret's paragraph at full strength, top right "pinned glyph + N pinned", "Focus" and a key chip, footer "reader is quiet in focus" and the word count in mono 11 px, sidebar and margin gone, no path or "saved" in the footer.

Remaining differences:

| Difference | Reason / status |
|---|---|
| The mockup's essay ("Stop making cities build parking", Flat hunt contradiction) is not in this library; the web screenshot shows the seed essay "Cities and cars" with its own pinned contradiction against "Parking, March notes". | Content. The demo library with the mockup's text is being added by the design agent. The mock heuristic cannot flag the mockup's pair ("No off-street parking is a dealbreaker" against "I would happily rent a flat without one"), which shares no key words; with the real model it would. |
| The title is visible (dimmed); the mockup crops it by scrolling. | State of the demo, not a style difference. |
| Key chip reads the web shortcut (Ctrl, Shift, Enter) instead of Cmd+. | Quiet's web shortcut for focus mode is Ctrl+Shift+Enter; the Cmd+. binding exists on macOS only. The chip shows the platform's own key. |
| No traffic-light dots in the top-left. | The browser has no window controls. |

## Contradiction card (design/desktop-main.png)

Matched: kind row (plum tile, "Contradicts an earlier note", pin at the right), the earlier claim in a tinted block (well colour, prose 15.5), title and date in mono 11 px under it, then the question in the card's text colour. Differences: the quoted text and note title are the seed's ("Parking, March notes", 14 Mar), and the body is the mock reader's generic question.

## Command palette (design/desktop-palette.png), Slash menu and block drag (design/desktop-blocks.png), Delu settings (design/settings.png)

Pairs: `web-match-palette.png`, `web-match-blocks.png`, `web-match-settings.png` (mockup left, web build right; the web build is 1440 x 1100 for the palette and 1180 x 820 for settings; mockup pixels were scaled down to match).

| Difference | Reason / status |
|---|---|
| Palette notes group lists one note, the mockup three ("Checklist before publishing", "Cheap talk...", "Flat hunt"). | Content: the demo library does not hold those notes yet. The rows, highlights, times and footer are the same. |
| Palette sits over a dimmed home grid, not the mockup's essay with sidebar and margin. | Shell and demo content, owned by other screens. |
| Slash menu: the mockup's "/" sits in a chip with the menu under it in a two-pane frame; the web build shows the menu under the caret in the live page. | The mockup frame is a static composition. The menu itself matches in size (311 x 440), rows (32 px), tiles (24 px), group labels, grey Markdown hints and footer. |
| Slash menu: the To-do tile shows a small glyph rendered from the font; the mockup draws a hollow square. | Tile glyph is text; a drawn square needs an icon. |
| Block drag: the lifted card has no tilt (-0.6 deg in the mockup). | GPUI cannot rotate elements (only SVG paths). Source dimming (32 %), the 2 px drop line with ring and the "nest under ..." label match. |
| Settings: provider list has extra rows (OpenCode Go opt-in, Vercel AI Gateway, OpenRouter, Google); ChatGPT subscription is hidden on web (desktop and Android only). | Owner requirement. The capability list is `Provider::caps()` in `apps/delu-pad/src/delu_settings.rs`, to be swapped for `delu-ai` once it lands. |
| Settings: after Test key the line reads "Key works (mock check: no network call was made)." and the privacy note says the key is held in memory for this session. | Honest wording: this build calls a mock and never writes keys to disk. |
| Palette: "open beside" is not in the footer. | No split view in v1; the brief does not spec it. The `#` tag prefix works. |
| Palette folder sub-label, row text weight and fonts (Bricolage 400/500/550/600/650/700/750/800, Newsreader 370/400/600, Geist Mono 400/500) now match; remaining diffs are antialiasing and the demo notes ordering ("min ago" times vs "3 days ago"). | Demo library timestamps are load-time. |
| Settings: window chrome (traffic lights, rounded frame) is absent. | The browser has no window controls. |

Not wired: the saved Delu choices (provider, model, cadence, kinds) are stored in preferences but do not yet drive the reader session.

## Design discrepancy pass (DESIGN.md section 14)

Same method as above: both images Gaussian-blurred 2.2 px, a pixel counts only if no shift of up to 2 px of the other image is within 24 per channel. Web build 1438 x 1098 against the mockup frame cropped at 24,24, with the "Unstated assumption" note open as in the mockup.

| Screen | Before | After |
|---|---|---|
| Desktop light | 0.256 % (3,886 px) | 0.248 % (3,769 px) |
| Desktop dark | 0.706 % (10,725 px) | 0.396 % (6,014 px) |
| Command palette | 4.998 % | 4.998 % (content differs: the demo library has other notes) |
| Settings | 5.993 % | 5.993 % (provider list and content differ) |
| Focus mode (dark) | 19.205 % | 18.647 % (different essay) |

Light desktop with no note selected measures 0.875 % before and 0.877 % after, because the mockup has a note open.

## Mobile (phone 390x844, tablet 820x1180 and 1180x820)

Numbers are from `scripts/design-diff.py` (blur 2.2 plus 2 px shift; status bar, home indicator and the web status strip masked), page at `?input=touch&safe=...`. Parity libraries (dev builds only, `platforms/web/parity_variant.py`): `?lib=delu-phone` (abridged essay, no home note) and `?lib=delu-tablet`; both carry the mockup's Argue-back thread, three essays, "Essays" open, and last-changed times via `.web/times` ("2 min ago", "yesterday", the date). `?scroll=<px>` fixes the document's scroll position. The browser keeps a library in its own storage, so use a fresh library name (copy the .qmdb) or clear site data between runs. Pairs are design | web | diff.

| Frame | Real diff | Pair | What is left |
|---|---|---|---|
| phone-library | 1.9% | web-match-mobile-phone-library.png | The "1 open point" subtitle, the open note highlighted (a fresh load has none), count "7" vs 3, footer path |
| phone-writing | 4.1% | web-match-mobile-phone-writing.png | Caret, a few px of title offset, gutter glyph colours |
| tablet-portrait-writing | 1.7% | web-match-mobile-tablet-portrait-writing.png | Wrap of one line, caret, top-bar crumb |
| tablet-landscape-writing | 1.8% | web-match-mobile-tablet-landscape-writing.png | Same |
| phone card sheet | 9.8% | web-match-mobile-phone-card-sheet.png | Sheet metrics: the design's text is a little larger and the sheet 13 px shorter; the quote's selected fill |
| tablet-portrait-card | 19.5% | web-match-mobile-tablet-portrait-card.png | Scroll position is not reproducible yet (the document grows when the card opens and the glyph moves); card layout and content match |

Tablet drawer and pinned library (earlier build, demo content): 2.7% and 2.8%.

The "Linked here" strip now sits under the last block on tablets (mockup `.backl`). The in-flow card reserves its room under its block, so the blocks after it move down. The graph chip ("N connections") is hidden on touch layouts, where the mockup's top bar has no room for it; it needs a place in the "..." menu.

Desktop re-match (1438x1098, note open, same filter) on the merged main: light 1.34 %, dark 1.40 % (was 0.28 % and 0.32 % before main added the Graph sidebar row, the connections chip and relative times; those shift the sidebar and add pixels, mobile code is not involved at 1324 px and wider).

Not done here: block drag frames (the desktop drag exists; the touch lift, finger ring, "Drop to move" bar and phone-drag frame are not built), the scroll-reproducible card frames, "N open point" subtitles. Wasm size, FAST build (unoptimised): 55.47 MB after, about 55 MB before.

### Mobile, part 3 (palette, search, slash, settings, focus, dark)

Pairs: `docs/screenshots/web-match-mobile-*.png` (design, ours, diff), light, status bar and home indicator masked, filtered diff of `scripts/design-diff.py`.

| Frame | Real diff | Note |
|---|---|---|
| phone-palette | 2.1% | rows, chips bar and back/clear input match; diff is note order and time labels |
| tablet-portrait-palette | 1.9% (palette region) | 6.1% whole frame, document behind differs |
| phone-slash | 3.3% (panel region) | docked 226 px list, no footer |
| tablet-portrait-slash | not re-measured after the popover height clamp | 340 px popover with footer |
| phone-settings | 7.9% | single column, 2-column provider grid; content differs (extra providers, web-only rows) |
| tablet-portrait-settings | 6.1% | |
| tablet-landscape-settings | 9.8% | nav pane, samples; vertical offsets and web content differ |
| phone-writing-dark | 11.9% | writing offsets belong to the core frames; dark highlight still yellow, not olive |

Gaps: tablet focus and phone/landscape focus pill built but not measured; dark variants for slash, palette, settings not done; palette `[[` and `/` chips only insert a prefix; slash caret is not scrolled above the phone dock; phone and portrait settings reach pages through a tap on "Settings" (a hub I added); Daily limit sits below the design content; other settings pages on phone still use the desktop layout; web shows "Desktop app only" for earlier-note search and extra providers (Mock, dev proxies). wasm (FAST) before 54,557,317 B, after 55530963 B. Desktop 1438x1098 not re-checked in this pass.

Desktop re-check (1438 x 1098, built from the same tree with and without the mobile files, filtered pixel compare, each on a fresh origin): light 46 px differ (clock text, 0.003%), dark 0 px, palette 0 px, settings 0 px, slash menu: menu pixels identical (only the line being typed differs). Wasm (FAST): main 56,239,367 B, this branch 56,367,413 B (+128,046 B, +0.23%). Note: main's Connections panel was always open on the desktop (the `gx_panel` guard was missing); fixed in `delu_graph/ui/panel.rs`, without it the desktop writing frame measured 15%.

#### Mobile part 3, second pass (dark, focus, caret above the slash dock)

Fixed: the writer's highlight note leaves no line under the text on phones and tablets, and its gutter tile is the `--hl-mark` olive in dark (the mockup's `.dev .kg.k-you`); the phone slash list scrolls the caret line clear of itself once when it opens (`Editor::phone_slash_dock`); a tablet focus pill shows the x when no hardware keyboard is attached.

| Frame | Real diff | Note |
|---|---|---|
| phone-writing-dark | 3.1% (was 11.9%) | pear gutter tile and the note underline fixed; the rest is the pack's line wrap |
| phone-focus | 1.9% | scrolled to the mockup's top block, caret in "Nobody should..." |
| tablet-portrait-focus | 3.9% | keyboard sketch and pill masked; our column is 13 px lower (mockup has one more text line) |
| tablet-landscape-focus | 3.1% | our text column is wider and starts further left than the mockup's (tablet writing is the other agent's) |
| tablet-portrait-slash | 19.5% whole frame | popover size matches (340 px, footer); the document behind it and the popover position differ because the mockup scrolls the caret line to y 237 |
| tablet-portrait-writing-dark | 14.8% | tablet writing layout, other agent |
| tablet-landscape-writing-dark | 20.1% | tablet writing layout and sidebar, other agent |

Dark palette, slash and settings have no frame in design/mobile (the mockup draws dark only for writing, card and focus), so they are checked by eye: `web-mobile-dark-palette-settings-slash.png` (the third panel is a loading frame; the slash dock in dark was checked separately). Other settings pages (General, Editor...) still use the desktop rows on a phone: the "On launch" row is squashed. wasm (FAST): 56365585 B (main 56,239,367 B).


## Responsive pass (every width from 320 px)

Matrix: phones 320x568, 360x740, 375x667, 390x844, 414x896, 430x932; tablets 600x960, 768x1024, 820x1180, 1024x768; small desktop 1180x820, 1280x800 (and 1438x1098). Each with and without `?input=touch`, loaded wide and resized down, dark and light. Screenshots: `docs/screenshots/responsive-before-*.png` (the build before the fixes) and `responsive-after-*.png`. Size classes already came from the viewport width (`Layout::for_width`); input type only changes touch-target sizes and hover. The clipping in the owner's 375x667 screenshot (header chevron, search field and "New note" pill past the right edge) did not reproduce in the web build at any width: every library row, field and the footer fill the width with truncation from 320 px up. What did break:

| Where | Before | After | Root cause |
|---|---|---|---|
| Phone bottom bar, 320 to 360 px | the last kind tiles run under "Check me" | tiles that fit, label truncates | every tile was drawn whatever the pill's room |
| Selection bar, 320 px | 323 px wide, 3 px past the screen | tightens (Highlight shows its glyph) | fixed item widths |
| Tablet top bar, 600 px | title shrinks to "." | status words go under 700 px, title keeps room | status text never yielded; the pane width ignored the pinned 280 px sidebar |
| Margin cards, 1000 to 1100 px with the library closed | cards 340 px in a 280 px column, text clipped at the right edge | cards fill the column the editor laid out | `MARGIN_W` fixed at 340 |
| Palette, 600 to 640 px | fixed 640 px dialog past the edge | clamps to the window | fixed width |
| Reader model menu, under 396 px | fixed 380 px | clamps to the window | fixed width |
| Settings (Delu page), 600 to 759 px | two columns with 200 px for the fields | one column like the phone | fixed 292 px provider list |
| macOS native, window under 1324 px | traffic lights over the touch sidebar, drawer, library screen and top bars | the 44 pt row and 92 pt inset are reserved there | no window-controls row outside the Wide sidebar |

Checks after: phone library 3.40% to 3.30% (390x844, `design-diff.py` with my masks; the 1.9% in the table above uses the earlier masks), tablet-portrait-writing 2.27% unchanged, desktop 1438x1098 light 0 px different. The width matrix test (`delu_mobile/responsive_tests.rs`) runs every width from 320 to 2000.

### desktop-main after the Graph entry points (decision)

design/mockup-ideas.html (the sidebar of every desktop frame) draws the Graph row with its mono "⇧⌘G" hint and a "Show all connections n" row at the foot of Linked here, and the top bar draws the connections chip. The 1.3 to 1.9 % difference of desktop-main is therefore the code following the newer design; design/desktop-main.png predates those rows. Decision: the code is right, desktop-main.png is stale and should be regenerated rather than the code trimmed. Done: design/mockup.html (which draws desktop-main, desktop-palette and dark) now carries the Graph row, the "Show all connections" row and the connections chip, and those three PNGs were re-rendered from it with the command in design-notes.md §12.7 (desktop-blocks, settings and focus came out byte-identical). The chip is now also drawn on a note with no connections yet ("Connections"), so a new library can find the panel.
