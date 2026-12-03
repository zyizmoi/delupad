# Design parity: remaining differences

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
| Text is heavier than the mockup in all three screens. | The embedded fonts have 500, 650 and 750 weights only; the mockup uses 400 for body text. A 400 cut needs fontTools, which is not installed here. Not a web limit; open. |
| Palette: Cmd+Enter "open beside" and the `#` tag prefix show in the footer but do nothing. | Not built yet (split view and tag index missing). |
| Slash menu: the mockup's "/" sits in a chip with the menu under it in a two-pane frame; the web build shows the menu under the caret in the live page. | The mockup frame is a static composition. The menu itself matches in size (311 x 440), rows (32 px), tiles (24 px), group labels, grey Markdown hints and footer. |
| Slash menu: Toggle hint reads `> [!note]-`, the mockup `<details>`. | The file format writes a folding callout, so the hint says what lands in the file. |
| Slash menu: the To-do tile shows a small glyph rendered from the font; the mockup draws a hollow square. | Tile glyph is text; a drawn square needs an icon. |
| Block drag: the dragged block is not left as a 32 % ghost; Quiet's slot model opens a gap with the 2 px ink drop line and ring in it. The lifted card has the pop shadow but no tilt, and "nest under to-do" has no label. | Quiet's drag model is kept to keep merges small; GPUI has no element rotation here. Open. |
| Settings: window chrome (traffic lights, rounded frame) is absent. | The browser has no window controls. |
| Settings: the key field holds a seeded sample key, so "Connected" shows on first load. | Keys live in an in-memory store only; real keys are never stored. Test key and Connect call the mock and say so. |

Not wired: the saved Second reader choices (provider, model, cadence, kinds) are stored in preferences but do not yet drive the reader session.
