# Design parity: web build vs design/mockup.html

Checked in the Orca browser at 1438x1098 (the mockup frame), scale 1, same content (demo library in `app/web/delu-library/`).
Pairs (mockup left, web right): `docs/screenshots/web-match-desktop-main.png`, `web-match-dark.png`. Before: `web-parity-note-before.png`; after: `web-parity-note-after.png`.

## Table

Compared at the same viewport with `magick compare`; text antialiasing (Orca renders the mockup with the system font stack's hinting, the wasm build with its own rasteriser) is the bulk of the remaining pixel difference. Layout lines now sit within 0-2 px of the mockup.

| Screen | Element | Expected | Actual | Status |
|---|---|---|---|---|
| Writing | Sidebar structure and order | Switcher, search, Today/Inbox/Pinned, Essays and Reading notes open, Life admin/Journal closed, Linked here | `src/delu_shell.rs`; order from `.delu/folder-order` | fixed |
| Writing | Sidebar row type, icons | Bricolage 400, mockup symbols | Regular instance added; icons regenerated from the mockup | fixed |
| Writing | Top bar, cadence | Dropdown with three choices | Real dropdown | fixed |
| Writing | Body, headings, callout, to-dos | Mockup sizes, gaps, 18 px checkbox radius 5 | Matched (headings 30/17 gaps, callout 14 padding radius 10, to-do 19 px) | fixed |
| Writing | Wikilinks | Paper-3 chips | Chips | fixed |
| Writing | Block hover + and grip | Visible on hover | Plus and grip icons, plus opens Add menu | fixed |
| Writing | Alt+Up / Alt+Down | Move block | Bound | fixed |
| Writing | Margin cards | Selected bordered card with leader, "2 of 4", action row, "You" note on pear highlight, contradiction quote | Built; vertical offsets within about 2 px | fixed |
| Writing | Status bar, home | Path, saved, words; opens latest | Built | fixed |
| Dark | Colours | dark.png | Tokens match; `web-match-dark.png` is from the earlier pass and not refreshed | partly |
| Settings | Sidebar | Shell look | Not restyled in this pass | gap |

## Remaining differences and reasons

- Data, not UI: the demo library has Essays 3 (mockup 7), Reading notes 2 (38), Inbox 4 (3); footer shows /Field Notes, 235 files (mockup ~/Notes, 412); "edited just now" (mockup "2 min ago"); body text is 263 words (266). Padding notes to match would be invented content.
- The two-line sidebar title ellipsis cuts at a slightly different character (font hinting).
- Italic emphasis in margin notes uses `*x*` in the stored body; the mockup uses markup.
- Window dots show only on web, since native has real traffic lights.
- Settings sidebar and the dark pair still need a pass.

## Choices
- Folder order and default expansion: `.delu/folder-order` in the library (a " +" suffix opens a folder by default).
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
| Text column starts at x = 216, the mockup's at 275 in the same 1120 px frame. | The app centres text plus gutter as one composition; the mockup pads 186 px. Fix belongs with the page layout work, not this screen. |
| The title is visible (dimmed); the mockup crops it by scrolling. | State of the demo, not a style difference. |
| Key chip reads the web shortcut (Ctrl, Shift, Enter) instead of Cmd+. | Quiet's web shortcut for focus mode is Ctrl+Shift+Enter; the Cmd+. binding exists on macOS only. The chip shows the platform's own key. |
| No traffic-light dots in the top-left. | The browser has no window controls. |
| Key chip and glyph tile drawn by the app's own Kbd component (filled chip) rather than the mockup's outlined chip. | Shared design-system component; restyling it is outside this screen. |

## Contradiction card (design/desktop-main.png)

Matched: kind row (plum tile, "Contradicts an earlier note", pin at the right), the earlier claim in a tinted block (well colour, prose 15.5), title and date in mono 11 px under it, then the question in the card's text colour. Differences: the quoted text and note title are the seed's ("Parking, March notes", 14 Mar), and the body is the mock reader's generic question.

## Command palette (design/desktop-palette.png), Slash menu and block drag (design/desktop-blocks.png), Second reader settings (design/settings.png)

Pairs: `web-match-palette.png`, `web-match-blocks.png`, `web-match-settings.png` (mockup left, web build right; the web build is 1440 x 1100 for the palette and 1180 x 820 for settings; mockup pixels were scaled down to match).

| Difference | Reason / status |
|---|---|
| Palette notes group lists one note, the mockup three ("Checklist before publishing", "Cheap talk...", "Flat hunt"). | Content: the demo library does not hold those notes yet. The rows, highlights, times and footer are the same. |
| Palette sits over a dimmed home grid, not the mockup's essay with sidebar and margin. | Shell and demo content, owned by other screens. |
| Slash menu: the mockup's "/" sits in a chip with the menu under it in a two-pane frame; the web build shows the menu under the caret in the live page. | The mockup frame is a static composition. The menu itself matches in size (311 x 440), rows (32 px), tiles (24 px), group labels, grey Markdown hints and footer. |
| Slash menu: Toggle hint reads `> [!note]-`, the mockup `<details>`. | The file format writes a folding callout, so the hint says what lands in the file. |
| Slash menu: the To-do tile shows a small glyph rendered from the font; the mockup draws a hollow square. | Tile glyph is text; a drawn square needs an icon. |
| Block drag: the lifted card has no tilt (-0.6 deg in the mockup). | GPUI cannot rotate elements (only SVG paths). Source dimming (32 %), the 2 px drop line with ring and the "nest under ..." label match. |
| Settings: provider list has extra rows (OpenCode Go opt-in, Vercel AI Gateway, OpenRouter, Google); ChatGPT subscription is hidden on web (desktop and Android only). | Owner requirement. The capability list is `Provider::caps()` in `app/src/delu_settings.rs`, to be swapped for `delu-ai` once it lands. |
| Settings: after Test key the line reads "Key works (mock check: no network call was made)." and the privacy note says the key is held in memory for this session. | Honest wording: this build calls a mock and never writes keys to disk. |
| Slash menu: the Toggle hint is `> [!note]-`, not `<details>`. | That is the syntax the Markdown crate writes. |
| Palette: "open beside" is not in the footer. | No split view in v1; the brief does not spec it. The `#` tag prefix works. |
| Palette folder sub-label, row text weight and fonts (Bricolage 400/500/650/750, Newsreader 400/600, Geist Mono 400/500) now match; remaining diffs are antialiasing and the demo notes ordering ("min ago" times vs "3 days ago"). | Demo library timestamps are load-time. |
| Settings: window chrome (traffic lights, rounded frame) is absent. | The browser has no window controls. |

Not wired: the saved Second reader choices (provider, model, cadence, kinds) are stored in preferences but do not yet drive the reader session.
