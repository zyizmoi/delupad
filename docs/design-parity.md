# Design parity: web build vs design/mockup.html

Checked in the Orca browser at 1438x1098 (the mockup frame), scale 1, same content (demo library in `app/web/delu-library/`).
Pairs (mockup left, web right): `docs/screenshots/web-match-desktop-main.png`, `web-match-dark.png`. Before: `web-parity-note-before.png`; after: `web-parity-note-after.png`.

## Table

| Screen | Element | Expected | Actual | Status |
|---|---|---|---|---|
| Writing | Sidebar structure | Library switcher with d tile, search with key cap, Today/Inbox/Pinned, Notes tree with counts, Linked here, footer | Built in `src/delu_shell.rs` | fixed |
| Writing | Sidebar fonts | Bricolage 400 for rows | Added Regular instance (`BricolageGrotesque-Regular.ttf`) | fixed |
| Writing | Window dots, panel toggle | Grey dots, panel-left icon | Dots on web only, new icon | fixed |
| Writing | Top bar | Breadcrumb, reader status, cadence, Check me with key cap, more | Built | fixed |
| Writing | Note header | 38px title, mono chips, "edited N min ago" | Built | fixed |
| Writing | Body text, headings, callout, to-dos, wikilink chips | Mockup sizes and measure | Sizes match; wikilink chips are plain links, not chips | gap |
| Writing | Status bar | Path, saved, reader state, words, Markdown | Built | fixed |
| Writing | Margin notes | Cards with kind labels, selected card expanded, "You" highlight note | Seeded 4 sidecar notes; cards show collapsed, no selected-card style, no user highlight note | gap |
| Writing | Block hover + and grip | Visible on hover | Not done | gap |
| Writing | Home | Opens most recent note | Opens `.web/home` hint, else latest | fixed |
| Dark | Colours | dark.png | Tokens match; margin and selected card as above | partly |

## Remaining differences and reasons

These are not web-platform limits; they were not finished in this pass.
- Sidebar folder order and expansion: Essays, Reading notes, Life admin, Journal in the mockup; web sorts by modified time and shows Life admin first. Needs a top_order setting.
- Sidebar row typography is a little larger than the mockup; Bricolage static weights are 400/500/650/750, mockup 700 is approximated.
- Margin cards use the reader agent's layout (`delu_reader/`), left alone on request.
- The sidebar and window dots show only on web, since native has real traffic lights.

## Choices
- Today = notes modified today. Pinned = frontmatter `pinned: true`. Inbox = notes in a folder named Inbox or with no folder (these are hidden from the Notes tree).
- Cadence is a button that cycles After each paragraph / Every 5 min / Manual, not a dropdown.
- Home opens the latest note; the demo library names it in `.web/home`.
