# Delupad landing page: spacing (14 Dec 2026)

One scale: the Utopia tokens in `src/styles/tokens.css` (fluid from 360 to 1440 px). Three tiers, used the same way in every section:

| Tier | Token | 390 px | 1440 px | Used for |
| --- | --- | --- | --- | --- |
| Section | `--space-xl-3xl` | 53 | 120 | Top and bottom padding of every section; footer line to footer meta |
| Gap | `--space-l-2xl` | 35 | 80 | Section heading to its content; text beside or above its picture; one block to the next inside a section |
| Inside a heading | `--space-m` | 26 | 30 | Title to subhead |
| Buttons | `--space-xs` / `--space-m` | 13 / 26 | 15 / 30 | Row and column gap of a button group |

Proximity: things inside a section sit at most 80 px apart on a wide screen, while two sections are 240 px apart (two section paddings), so a section always reads as one group. On a phone the same ratio holds (35 against 106).

## Before and after

Values are the tokens' sizes at that width; "measured" is what the page shows (text line boxes add a few px).

| Where | Before (390 / 1440) | After (390 / 1440) | Why |
| --- | --- | --- | --- |
| Section padding: Meet Delu, Promise, Graph, Speed, Files | 71 / 180 | 53 / 120 | 360 px of empty band between two sections on a laptop was the "floating" the owner saw. 120 keeps a clear break without a gap. |
| Beta | 53 / 120 top, 71 / 180 bottom | 53 / 120 both | Same treatment as every other section. |
| Footer | 71 / 180 top, line to meta 71 / 180 (measured 201) | 53 / 120, line to meta 53 / 120 (measured 141) | The closing line and the links belong together. |
| Hero bottom | 71 / 180 | 35 / 80 | The product picture is gone; the hero is text and the mascot, so the big bottom gap only floated. |
| Heading to content: Meet Delu, Graph | 53 / 120 (measured 113) | 35 / 80 (measured 73) | A heading introduces what is under it; it should sit closer to it than to the section above. |
| Meet Delu to "Use your own AI" | 68 / 80 | 35 / 80 | Same tier as every other step inside a section. |
| To the app picture ("In Delupad") | 68 / 80 | 35 / 80 | Same. |
| Text and picture: Speed, Files | 51 stacked / 80 side by side | 35 / 80 | One gap for "these two go together". |
| Text and table: Beta | 34 stacked / 80 side by side | 35 / 80 | Same. |
| Promise pad, top padding inside the card | 71 / 180 | unchanged | Room under the dog-ear fold; the card's own padding, not section rhythm. |
| Footer bottom | 34 / 40 | unchanged | Last line of the page; nothing follows it. |

Checked at 360, 390, 768, 1024, 1280 and 1440 (no horizontal overflow, no gap over 150 px between two pieces of content at any width) and in WebKit (iPhone 13 profile) for the phone layout.

## Hallmark audit (spacing only)

- critical, fixed: two spacing tokens that do not exist (`--space-s-m`, `--space-xl-2xl`) were used while reworking the hero and the phone draft. A missing token makes the whole declaration invalid, so the padding silently became 0 (WebKit showed the draft text touching the card edge).
- minor, kept: the question card uses raw px inside (8, 12, 14 px). They copy the app's own card from the mockup (`.thread`, `.mn.is-active`) so the card reads as the app, not as the page.
- pass: one scale, three tiers, `gap` for siblings, outer spacing only between blocks; the hero's tighter bottom and the pad's inner top are the two deliberate exceptions, both above.

0 critical open · 0 major · 1 minor (kept on purpose)
