# Delupad landing page: spacing

One scale: the Utopia tokens in `src/styles/tokens.css` (fluid from 360 to 1440 px). Three tiers, used the same way in every section:

| Tier | Token | 390 px | 1440 px | Used for |
| --- | --- | --- | --- | --- |
| Section | `--space-xl-3xl` | 53 | 120 | Top and bottom padding of every section; footer line to footer meta |
| Gap | `--space-l-2xl` | 35 | 80 | Section heading to its content; text beside or above its picture; one block to the next inside a section |
| Inside a heading | `--space-m` | 26 | 30 | Title to subhead |
| Buttons | `--space-xs` / `--space-m` | 13 / 26 | 15 / 30 | Row and column gap of a button group |

Proximity: things inside a section sit at most 80 px apart on a wide screen, while two sections are 240 px apart (two section paddings), so a section always reads as one group. On a phone the same ratio holds (35 against 106).

Exceptions, each measured on the current page:

- **Hero bottom** uses `--space-l-2xl` (35 / 80), not a full section padding: the hero is text and the mascot, so the big bottom gap only floated.
- **Does it write for me?** has no top padding of its own: the Meet Delu section above ends in its padding and both sit on the same paper, so the pair reads as one group with its own internal rhythm.
- **Will it keep up?** uses `--space-2xl-4xl` top and bottom (70 / 180): it is the one night chapter between two light ones, and the taller band sets it apart.
- **Try it** heading to bench uses `--space-l` instead of the gap tier: the bench is the section's content, not a separate block under a heading.
- **Footer bottom** keeps its small token: the last line of the page; nothing follows it.
- **Inside the app recreations** (question card, bench rows, thread) raw px are used where they copy the app's own card (8, 12, 14 px), so the recreations read as the app, not as the page.

Checked at 320, 360, 390, 768, 1024, 1280x600 and 1440: no horizontal overflow and no gap over 150 px between two pieces of content at any width.
