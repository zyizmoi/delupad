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
