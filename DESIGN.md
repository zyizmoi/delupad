# Delu Pad design language

Read [CONSTITUTION.md](CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

This is the design language of Delu Pad as designed and built so far. Read it before you draw or code a new screen. It tells you what the rules are and where the exact values live.

Sources, in the order to trust them for detail:

1. Code: `app/src/delu_theme.rs`, `app/src/design/`, `app/src/theme.rs`, `app/src/delu_shell.rs`, `app/src/delu_reader/`, `app/src/delu_mobile/`. Per [app/CLAUDE.md](app/CLAUDE.md), the code wins when sources disagree.
2. [design/design-notes.md](design/design-notes.md): rationale and token tables. §11 is responsive and touch, §12 is the graph.
3. Mockups: [design/mockup.html](design/mockup.html), [design/mockup-mobile.html](design/mockup-mobile.html), [design/mockup-ideas.html](design/mockup-ideas.html), with PNGs in [design/](design/), [design/mobile/](design/mobile/) and [design/ideas/](design/ideas/).
4. [docs/BRIEF.md](docs/BRIEF.md): product principles. [docs/design-parity.md](docs/design-parity.md): what the web build matches today.
5. [app/docs/design/DESIGN_SYSTEM.md](app/docs/design/DESIGN_SYSTEM.md) and [COMPONENTS.md](app/docs/design/COMPONENTS.md): the component library inherited from the Quiet fork. Its geometry is live. Its colour table is out of date (see [Known discrepancies](#14-known-discrepancies)).

<a href="design/desktop-main.png"><img src="design/desktop-main.png" width="560" alt="Desktop writing view: sidebar, page, margin notes"></a>

---

## 1. Principles

**Calm.** Paper and ink do the work. Nothing pulses, loops, counts up or asks for attention. Reader notes arrive closed and silent: no badge, sound or toast. "Nothing to add" is a normal result and shows nothing. There are no scores, streaks or "issues found" totals. The bars state facts.

**The page is the user's.** The text column is the product. The measure (620 px) never shrinks to make room for chrome. Notes are plain `.md` files in a folder the user owns. Annotations live in sidecar files and never touch the Markdown. Serif belongs to the writer and to nothing else.

**The AI is a reader in the margin, never an author.** The second reader underlines, asks and objects. It has no write path: the annotation schema has no field for replacement text ([BRIEF §2, §5](docs/BRIEF.md)). Accepting a note inserts nothing. One action does edit a note on the reader's prompting, and it is the writer's: confirming a proposed relation writes a frontmatter key (the relation type and a wikilink), never a word the reader wrote (§11). There is no chat panel, because a chat panel invites the AI to write. Every AI word is set in the sans face so it cannot be mistaken for prose, even in a screenshot.

**Earns its pixels.** Every element must be cheap to draw and worth its space. Surfaces are opaque. No blur, translucency, gradients or glows. Shadows only on transient layers. Idle frames are flat quads and text, and idle CPU is 0 %. If a mark does not carry meaning, remove it.

Three rules carry the visual system ([design-notes §1](design/design-notes.md)):

1. **Typeface tells you who is speaking.** Serif is the writer. Sans is the app and the AI. Mono is the file.
2. **Fill is yours, underline is the reader's.** The writer highlights with a filled pear marker. The AI may only underline.
3. **Colour is a signal.** Warm neutrals everywhere, one brand colour, and five annotation hues that appear only as an underline, a glyph tile and a label.

---

## 2. Voice and copy

**Tone.** Plain, short and factual. Soft on the surface, exact underneath. The app sounds like a well-made tool, not a coach. The fun comes from stationery words (*Fair point*, *Argue back*, *Check me*), not from exclamation marks.

**Rules for UI strings**

- British spelling: *defence*, *colour*, *kerb*, *generalisation*, *metres*, *licence* (noun).
- Sentence case everywhere: "Bring your own key", "When it reads", "Strongest opposing view". No title case, no all caps.
- No full stop on labels, buttons and row titles. Full stops on sentences in help text.
- State facts, not feelings: "read to ¶5 · 4 notes · 1 open point", "saved", "266 words".
- Status is lower case and set in mono: "reader idle · reads again when you finish a paragraph", "edited 2 min ago".
- Separate facts with a middle dot and spaces (" · ").
- Say where data is and where it goes, by platform: "Your key lives in the macOS Keychain, never in your notes folder." On Android it says "Android Keystore". On the web it says the key is kept for this session.
- Be honest about mocks and limits: "Key works (mock check: no network call was made)." "Battery status is not available here, so it counts as plugged in."
- Never use git terms, model jargon or blame in user-facing text.
- Dates are short: "2 min ago", "yesterday", "3 days ago", "14 Mar", "Dec 2026".
- Keys use symbols on macOS (⌘K, ⌘↵, ⌥↑) and the platform's own names elsewhere.

**How the second reader phrases things**

- It quotes the writer's words exactly, and it quotes earlier notes with title and date: *"No off-street parking is a dealbreaker. Not doing the permit lottery again." Flat hunt — shortlist · 14 Mar*.
- It asks questions and raises objections. It never proposes wording. A title is at most 8 words and a body at most 60 ([BRIEF §5.3](docs/BRIEF.md)).
- It does not give verdicts. A steelman is labelled "not a verdict".
- It names a fallacy only when the quoted words contain it, in lower case after the kind: "Fallacy · appeal to motive".
- In a thread the writer types in serif and the reader answers in sans, with questions.

Real examples from the mockups:

| Kind | The reader says |
|---|---|
| Counterpoint | Many quotas trace back to the ITE *Parking Generation* surveys. The samples are small and suburban, but they are data. "Folklore" hands a critic an easy rebuttal. |
| Unstated assumption | This holds only if the developer carries the whole cost of building too little. […] Are you also arguing that kerb parking should be priced? |
| Fallacy · appeal to motive | Their motive does not make the spillover worry false. Answer the claim first. |
| Contradicts an earlier note | Both can be true if your point is choice. Which do you mean? |
| Thread reply | That is a claim about incentives, and a fair one. The sentence as written is about character. Which one do you want to defend? |

**Fixed vocabulary.** Use these words and no synonyms.

| Thing | Word |
|---|---|
| The AI | Second reader (lower-case "reader" in status text) |
| Ask for a read now | Check me |
| Accept, dismiss, reply, pin | Fair point, Dismiss, Argue back, pin icon |
| Cadence options | After each paragraph, Every 5 minutes, Only when I ask |
| Accepted notes | open points |
| The writer in the margin | You, "on your highlight", "on your note" |
| Notes that lost their text | Detached |
| Graph relations | Links, Similar, Same question, Cites, Tags, Backs up, Expands on, Pulls against |
| Graph views | Connections, Graph, Tensions, Proposed. The whole-library view is "Graph" everywhere (sidebar row "Graph ⇧⌘G"); never "Map" |
| On a proposed relation | Confirm, Not related, Open |
| On-device work | "On this device, no network" |

Other copy to reuse as a pattern: "Search or jump to…", "Nothing here yet", "Nothing matches. Try fewer letters.", "Nothing to draw yet", "Added `supports` to this note's frontmatter · Undo", "The grey text is what lands in the file. Type it instead and skip the menu.", "Swipe right for fair point, left to dismiss. Undo for 8 seconds.", "You dismissed two fallacy notes. Fewer like this?"

Don't: say "AI" where "second reader" fits, write "Oops" or "Great job", use "issues" or "errors" for reader notes, or let the reader produce a sentence the writer could paste.

---

## 3. Colour

Tokens are authored in OKLCH with anchor hue 85 (warm). There is no pure black or white. Hue stays fixed between themes. Only lightness and chroma move.

### 3.1 Core tokens

CSS names are used in the mockups. `Token::*` is the enum in [app/src/delu_theme.rs](app/src/delu_theme.rs): call `delu_theme::color(Token::Paper)`. Components reach the same values through the shadcn-style aliases in `design::color` ([app/src/design/mod.rs](app/src/design/mod.rs)).

| CSS token | `Token` | `design::color` alias | Role | Light | Dark |
|---|---|---|---|---|---|
| `--paper` | `Paper` | `background`, `primary_foreground` | Editor surface | `oklch(97.5% 0.008 85)` `#f9f6f1` | `oklch(18.5% 0.008 80)` `#15120f` |
| `--paper-2` | `Paper2` | (`Theme::window()`) | Sidebar, status strips, footers | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(15.5% 0.008 80)` `#0e0c08` |
| `--paper-3` | `Paper3` | `muted`, `accent`, `secondary` | Hover, selected row, wikilink chip | `oklch(91.6% 0.013 85)` `#e7e3da` | `oklch(24% 0.010 80)` `#221f1a` |
| `--well` | `Well` | (`Theme::callout_fill()`) | Callout, quoted earlier note, code | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(22.5% 0.010 80)` `#1e1b17` |
| `--raised` | `Raised` | `popover`, `card`, `field` | Popovers, open note, inputs | `oklch(99% 0.005 85)` `#fdfcf8` | `oklch(22.5% 0.010 80)` `#1e1b17` |
| `--rule` | `Rule` | `border` | Hairline dividers | `oklch(89% 0.012 85)` `#dedad2` | `oklch(26.5% 0.010 80)` `#282520` |
| `--rule-2` | `Rule2` | (`Theme::button_border()`) | Borders of buttons and popovers | `oklch(80% 0.014 85)` `#c2bdb4` | `oklch(36% 0.012 80)` `#403d36` |
| `--rule-3` | `Rule3` | `input` | Borders that identify a control | `oklch(62.5% 0.014 82)` `#8c877e` | `oklch(52% 0.012 80)` `#6d6861` |
| `--ink` | `Ink` | `foreground`, `primary` | Text, primary button fill | `oklch(21% 0.012 70)` `#1c1712` | `oklch(93% 0.008 85)` `#eae7e2` |
| `--ink-2` | `Ink2` | | Secondary text, margin-note body | `oklch(37% 0.012 70)` `#443f39` | `oklch(80% 0.008 85)` `#c0bdb8` |
| `--ink-3` | `Ink3` | `muted_foreground` | Meta text, icons, placeholders | `oklch(49.5% 0.012 75)` `#66615a` | `oklch(66% 0.010 85)` `#95928b` |
| `--ink-4` | `Ink4` | | Disabled and decorative only | `oklch(68% 0.012 80)` `#9c9890` | `oklch(48% 0.010 85)` `#605d57` |
| `--hl` | `Hl` | | Pear: logo, Check me, callout glyph | `oklch(91% 0.17 108)` `#ede94e` | `oklch(88% 0.16 108)` `#e2df50` |
| `--hl-edge` | `HlEdge` | | Pear border and hover | `oklch(80% 0.17 108)` `#c9c510` | `oklch(88% 0.16 108)` `#e2df50` |
| `--hl-mark` | `HlMark` | | The writer's highlight fill | `oklch(92.5% 0.14 106)` `#f3ec76` | `oklch(44% 0.095 108)` `#585600` |
| `--hl-ink` | `HlInk` | | Text on pear | `oklch(27% 0.05 108)` `#292807` | `oklch(24% 0.05 108)` `#222101` |
| `--caret` | `Caret` | | Text caret, selection handles | same as `--ink` | same as `--hl` |
| `--focus` | `Focus` | `ring` | Focus ring | same as `--ink` | same as `--hl` |
| `--sel` | `delu_mobile::selection_fill()` | | Text selection (neutral) | `oklch(86% 0.022 85)` | `oklch(35% 0.018 80)` |
| `--scrim` | `delu_palette::scrim_color()` | | Flat tint under palette, drawer | `oklch(21% 0.012 70 / 0.28)` | `oklch(8% 0.008 80 / 0.5)` |

A unit test in `delu_theme.rs` checks every OKLCH value against its hex.

### 3.2 The two accents

**Pear** (`--hl`, hue 108) is the one brand colour. It means "yours, here". It may appear only as:

- the writer's highlight fill and the "You" tile in the margin,
- the logo tile and the *Check me* button,
- the callout glyph tile,
- the note you are in on the graph,
- the Highlight key on the selection bar and keyboard toolbar,
- match highlights in the palette (`--hl-mark` behind the matched letters),
- the caret and focus ring in dark mode.

Never use pear for selection, hover, success, links in chrome, or anything the AI says.

**Plum** (hue 330) is the contradiction hue. It is the only annotation hue that leaves the margin: it also marks tensions on the Graph and in the Tensions view. It appears as a double line, the "≠" glyph on a plum tint tile, and a label. Never as a fill behind prose and never as a button colour.

### 3.3 Annotation hues

Each kind has three steps: **line** (underline, leader), **tint** (glyph tile, active anchor background) and **ink** (label text, glyph). Values are in the mockup CSS as `--k-*` and in code as hex in [app/src/delu_reader/kinds.rs](app/src/delu_reader/kinds.rs).

| Kind | CSS | Hue | Light line | Light line / tint / ink | Dark line / tint / ink |
|---|---|---|---|---|---|
| Counterpoint | `--k-counter` | 240 azure | `oklch(56% 0.14 240)` | `#007cbd` / `#ddf0fe` / `#004776` | `#5cb4ef` / `#0f293a` / `#9ed5fd` |
| Strongest opposing view | `--k-steel` | 158 green | `oklch(56% 0.13 158)` | `#048b56` / `#dbf4e4` / `#004b2a` | `#61c28e` / `#142c1f` / `#9be0b7` |
| Fallacy | `--k-fallacy` | 30 vermilion | `oklch(60% 0.19 30)` | `#da4433` / `#ffe6e2` / `#8d1c11` | `#f87966` / `#3b1c17` / `#febbaf` |
| Unstated assumption | `--k-assume` | 62 amber | `oklch(66% 0.15 62)` | `#d27908` / `#fee9d0` / `#713a00` | `#eea753` / `#37240e` / `#f9cb92` |
| Contradiction | `--k-contra` | 330 plum | `oklch(54% 0.18 330)` | `#a53d9f` / `#f9e6f7` / `#6b1f68` | `#dc82d4` / `#351c33` / `#f0bfea` |

Colour is never the only signal. Every kind also differs by underline style, glyph and written label.

### 3.4 Semantic colours

There is no separate success, warning or info palette. Use ink, rules and words.

- **Neutral state**: a 6 px dot in `--ink-4` plus text ("reader idle").
- **Connected / OK**: ink text with the check icon ("Connected", "Key works"). Neutral, not green (owner decision, 4 Dec 2026). A local or idle state that is not a confirmation ("3 models") uses the neutral dot above. No kind hue is used outside annotations.
- **Destructive**: `design::color::destructive()`, `#e7000b` light and `#ff6467` dark. This comes from the inherited component library and has no token in the design notes. Use it only on delete actions.
- **Links in prose**: `delu_theme::link()`, an olive on the pear hue (`oklch(42% 0.11 108)`) in light, pear in dark. Wikilinks are a `--paper-3` chip in ink, not coloured text.

### 3.5 Dark mode

Same hues, lifted lightness, lower chroma. Elevation is a lighter surface, never a glow: `--raised` and `--well` are one step above `--paper`, and `--paper-2` is one step below. The caret and focus ring switch from ink to pear. The highlight fill becomes a dark olive (`--hl-mark` `#585600`) so text on it stays light. The graph is not a black canvas with lit nodes: notes are mid grey on the same paper.

Code picks the value with `theme::dark()`. Old code that still passes a light hex goes through `theme::adapt`, which maps each light token to its exact dark value (`delu_theme::dark_of`).

<a href="design/dark.png"><img src="design/dark.png" width="420" alt="Dark theme"></a>

---

## 4. Typography

| Role | Face | Used for | Code |
|---|---|---|---|
| The page | **Newsreader** 400, 400 italic, 600 | Body text, to-dos, callouts, quoted notes, the writer's replies. Italic for the writer's own margin notes. | `theme::PROSE_FONT` |
| The UI | **Bricolage Grotesque** 400, 500, 650, 750 | Titles, headings, chrome, menus, every AI word | `theme::UI_FONT` |
| Meta | **Geist Mono** 400, 500 | Paths, key caps, Markdown hints, model ids, frontmatter chips, counts, dates | `theme::MONO_FONT` |

All three are SIL OFL and bundled as static Latin instances ([app/src/delu_fonts.rs](app/src/delu_fonts.rs)). Other scripts fall back to system fonts. The editor face is a user setting, but the rule "the AI never uses the prose face" must survive that choice.

**Scale (desktop px)**

| Step | Size / line height | Weight | Tracking | Face | Used for |
|---|---|---|---|---|---|
| Title | 38 / 1.08 | 750 | -0.03 em | Sans | Note title |
| Page heading | 28 / 1.1 | 750 | -0.025 em | Sans | Settings and Tensions page heading |
| H2 | 24 / 1.2 | 700 | -0.02 em | Sans | Headings in a note |
| Prose | 20 / 1.55 (31 px) | 400 | 0 | Serif | Body. Old-style figures. |
| To-do, callout | 19, 18.5 / 1.5 | 400 | 0 | Serif | |
| Palette input | 18 | 500 | 0 | Sans | |
| Own margin note | 16 / 1.35 italic | 400 | 0 | Serif | "You" notes |
| Quoted earlier note | 15.5 / 1.38 | 400 | 0 | Serif | Contradiction quote |
| Margin note | 13.5 / 1.42 | 400 | 0 | Sans | Reader's words |
| UI | 13 / 1.4 | 400 to 650 | 0 | Sans | Sidebar, top bar, menus |
| Kind label, button | 12.5 | 600 to 650 | 0 | Sans | |
| Section label | 12 | 600 | 0 | Sans | "Notes", "Linked here", "Commands" |
| Chip | 11.5 | 400 | 0 | Mono | Frontmatter chips, Markdown hints |
| Micro | 11 | 400 to 500 | 0 | Mono | Status bar, counts, citations |
| Key cap | 10.5 / 1 | 500 | 0 | Mono | |

Rules:

- Headings are roman. Negative tracking only on sizes of 24 and up. Never track body, UI or mono text.
- Weights: 400 for running text, 500 for secondary controls, 600 to 650 for labels, selected rows and buttons, 700 to 750 for headings and titles. Nothing lighter than 400 in the UI.
- Prose uses old-style figures. Mono columns use tabular figures.
- The measure is 620 px, about 70 characters.
- Section labels are sentence case in `--ink-3`. No uppercase, no letter-spacing.
- Smallest text is 11 px on desktop and 11.5 px on touch.

Phone and tablet sizes are in §10. The page type itself is set by the "Delu" document theme (`app/src/themes.rs`; the editable copies are in [app/assets/themes/](app/assets/themes/)).

---

## 5. Space, layout and grid

**Spacing.** A 4 pt scale: 4, 8, 12, 16, 24, 32, 48, 72 (`--s1` to `--s8`). Odd values (6, 10, 14) appear inside small controls only.

**Window anatomy at 1440 wide**

| Part | Size | Surface | Notes |
|---|---|---|---|
| Sidebar | 248 wide (`theme::SIDEBAR_WIDTH`) | `--paper-2`, right hairline `--rule` | Library name, search field, Today / Inbox / Pinned, Notes tree, Linked here, footer in mono 11. Rows 28 high, radius 6, 1 px apart. |
| Top bar | 44 high (`app::HEADER_H`) | `--paper`, bottom hairline | Left: folder › title. Right: reader status, cadence, *Check me*, more. |
| Block handle gutter | 64 | `--paper` | "+" and grip show on hover or on the caret's block. |
| Page measure | 620 | `--paper` | Never shrinks for chrome. |
| Gap | 52 (`COLUMN_GAP`) | | The leader crosses it. |
| Margin column | 340 (`MARGIN_W`) | `--paper` | Marginalia. No panel background, no divider. |
| Status bar | 28 high | `--paper`, top hairline | Mono 11, `--ink-3`. Left: path, saved. Right: reader state, words, format. |

248 + 64 + 620 + 52 + 340 = 1324. Below that width one side pane gives way (§10). In focus mode the sidebar goes and the margin collapses to a 40 px glyph gutter 28 px from the text.

**Radii**

| Radius | Used for |
|---|---|
| 3 | Highlight and active-anchor fills behind text |
| 4 | Key caps, wikilink chips, inner segments |
| 6 | Buttons, rows, glyph tiles, inputs, quote wells |
| 10 | Callouts, menus, the open note, in-flow cards, touch buttons |
| 14 | Palette, selection bar |
| 22 | Top corners of a phone sheet |
| pill | Frontmatter chips, relation chips, switches, phone dock controls |

Window corners follow the OS. Inner radius = outer radius − padding between them.

**Borders.** Three strengths, all 1 px and opaque.

- `--rule`: dividers between regions and between rows.
- `--rule-2`: the edge of something you can press or that floats (buttons, popovers, the open note).
- `--rule-3`: the edge of something you type in or toggle (inputs, search, switch track, to-do box, stepper).

**Shadows and elevation.** Two levels in the design.

| Level | Recipe | Used for |
|---|---|---|
| Flat | none | Everything at rest: sidebar, page, bars, closed notes, wells |
| Note | 1 px `--rule-2` border + `0 1px 2px` ink at 7 % (dark 40 %) | The one open note, in-flow card, selected segment |
| Pop | 1 px `--rule-2` border + `0 16px 40px -16px` ink at 34 % (dark 70 %) | Palette, menus, sheet, drawer, selection bar, lifted block, peek card |

Only transient layers cast the pop shadow. The scrim is a flat tint. The inherited component library has a five-step ladder (`design::shadow`); see the discrepancies.

---

## 6. Iconography

- **Set.** Nucleo UI Outline 18 first. If it has no fitting icon, draw one and mark it as project artwork in a comment on the first line of the SVG ([app/CLAUDE.md](app/CLAUDE.md), [app/docs/ICONS.md](app/docs/ICONS.md)). Update `THIRD_PARTY.md` when adding or removing icons. The Nucleo licence caps the project at 100 icons, so reuse before adding.
- **Stroke.** 1.5, round caps and joins, no fill, `stroke="currentColor"`. Monochrome. Icons take the text colour, normally `--ink-3` and `--ink-2` when they lead a label.
- **Grid.** Nucleo icons use an 18 × 18 viewBox. Keep edges on .75 or .25 so strokes land on whole pixels. Rules for matching drawings are in [ICONS.md](app/docs/ICONS.md).
- **Sizes.** 16 in chrome and menus. 14 inside a 20 px glyph tile. 18 for the block handle and palette search. 12 in the smallest tiles. On touch: 18 to 20, and 16 inside a 26 px tile.
- **Project-drawn icons** (in `app/assets/icons/`):
  - Kind glyphs: `kind-counterpoint` (opposing arrows), `diamond` (steelman), `kind-fallacy` (wave), `kind-assumption` (dashed circle), `kind-contradiction` (not-equal). `circle-question` serves questions, evidence gaps and ambiguity.
  - Shell: `glasses` (the second reader), `pin-tack`, `today`, `inbox`, `dl-search`, `dl-chev-d`, `dl-chev-r`, `dl-plus`, `dl-check`, `dl-reply`, `delu-grip`, `delu-key`, `marker`, `note-bubble`, `link-chain`, `sliders`, `panel-left`, `dots`.
- The spectacles are the reader's only mark. Do not use sparkles, wands, robots or chat bubbles for the AI.
- Slash-menu tiles show letters and symbols ("T", "H1", "•", "!", "{ }") in sans 11/700 inside a 24 × 22 bordered tile, not icons.
- An icon never stands alone as the only way to reach an action. Give it a tooltip with its shortcut, and a palette entry.

---

## 7. Components

Build with `crate::design` components (`Button`, `Popover`, `MenuItem`, `Field`, `Switch`, `Dialog`, `Toast`, `Kbd` …). Express state with `selected`, `disabled`, `destructive`. Do not restyle hover by hand. The API is in [COMPONENTS.md](app/docs/design/COMPONENTS.md). The values below are the Delu look from the mockups; where the library differs, see the discrepancies.

General states, for every control:

| State | Treatment |
|---|---|
| Hover | Background to `--paper-3` (rows: `--paper-3` at 60 %). 90 ms. Pointer input only. |
| Pressed | Moves down 1 px. 90 ms. |
| Selected / on | `--paper-3` fill, `--ink` text, weight 650 |
| Focus (keyboard) | Ring in `--focus`, shown at once. Never on mouse click. |
| Disabled | `--ink-4` text on `--paper-2`. No hover. |

### Buttons

Anatomy: optional 16 px icon, label 12.5/600, optional key cap. Height 28, padding 0 10, gap 6, radius 6, 1 px border.

| Variant | Look | Use |
|---|---|---|
| Default (`Button::outline`) | `--raised` fill, `--rule-2` border, ink text | Most actions: Dismiss, Argue back, Paste, Test key |
| Primary (`Button::primary`) | `--ink` fill, `--paper` text; hover `--ink-2` | The one main action on a surface: Fair point |
| Pear | `--hl` fill, `--hl-edge` border, `--hl-ink` text 650; hover `--hl-edge` | *Check me* only |
| Ghost (`Button::ghost`) | No fill or border, `--ink-2` text 500 | Top-bar dropdowns, "Keep as is" |
| Icon | 28 square | Pin, more, sidebar toggle |
| Link (`Button::link`) | Text only | "Undo" beside "Dismissed" |

Sizes: 28 in bars, 26 in note actions, 24 in dense strips, 44 on touch (48 in the dock and sheet).

- Do: one primary per surface. Show the key cap when a hardware keyboard is present.
- Don't: make a second pear button. Don't use colour fills for emphasis. Don't use a destructive red button where "Dismiss" with undo would do.

### Key caps

Anatomy: mono 500 10.5/1, padding 3 5, radius 4, 1 px `--rule-2` border, `--ink-3` text on `--paper`. On a primary button: transparent fill, `--ink-3` border, `--paper-3` text. On the pear button: `--hl-ink` border and text.

- Do: put one on every palette command and every note action.
- Don't: show them on touch until a physical key is pressed (§10).

### Chips

| Chip | Anatomy | States |
|---|---|---|
| Frontmatter ("draft", "#cities") | Mono 11.5, `--ink-2`, pill, 1 px `--rule`, padding 2 7 | Static |
| Wikilink | In the prose face and size, `--paper-3` fill, radius 4, padding 1 5 | Hover as a link; long press on touch |
| Relation filter (graph) | 24 high pill, `--paper-3`, 12/550, carries a sample of its line | Off: `--paper` with `--rule-2` outline, `--ink-3`, sample faded. Unavailable: `--rule` outline, `--ink-4`. |
| Count pill (phone) | 36 high pill, `--paper-3`, spectacles + number, 14/650 | Text changes to "reading ¶6" while working |
| Focus chip | 36 high pill, 1 px `--rule-2`, "Focus ×" | Exit by tap |

Don't: colour chips by category. The option-colour `Badge` in the component library (Tailwind hues) belongs to the fork's tables and is not part of the Delu language.

### Margin cards, by kind

One anatomy for every kind:

1. **Kind row** (20 high): glyph tile (20 × 20, radius 6, kind tint, 14 px glyph in kind ink), kind label 12.5/650 in kind ink, optional sub-label 12.5/500 in `--ink-3` (the fallacy name, lower case). Right end: "2 of 4" when open, reply count with a reply icon when closed, a tick when accepted, a pin when pinned.
2. **Body**: 13.5/1.42 sans, indented 28. `--ink-2` closed, `--ink` open. One to four lines. *Emphasis* in italics.
3. **Quote well** (contradictions): `--well`, radius 6, padding 8 10. The earlier sentence in serif 15.5, then title · date in mono 11. Clicking opens that note.
4. **Question**: 13.5/500 ink, when there is one.
5. **Meta** (open): "read 2 min ago · model-id" in mono 11, `--ink-3`.
6. **Actions** (open): Fair point (primary, A), Dismiss (D), Argue back (R), pin icon (P). 26 high, gap 6.

| Kind | Label | Glyph | Hue | Body convention |
|---|---|---|---|---|
| Counterpoint | Counterpoint | opposing arrows | azure | States the opposing fact, then why it matters |
| Steelman | Strongest opposing view | diamond | green | The best case against, labelled "not a verdict" |
| Fallacy | Fallacy + name | wave | vermilion | Names it, then says what to answer instead |
| Assumption | Unstated assumption | dashed circle | amber | "This holds only if…", then a question |
| Contradiction | Contradicts an earlier note | not-equal | plum | Quote well first, then one question |
| Question, Evidence gap, Ambiguity | Question / Evidence gap / Ambiguity | circled question mark | azure | A single question |
| Your note | You · "on your highlight" | plain pear tile, no glyph | pear | Your words in serif italic 16, `--ink-2` |

States:

| State | Look |
|---|---|
| Closed | Plain text in the margin. No box, border or background. |
| Hover | Its anchor in the text gets the kind tint. |
| Open (one at a time) | `--raised` card, 1 px `--rule-2`, radius 10, note shadow, padding 12 14 12 12. It overhangs the column by 13 left and 28 right. A 2 px leader in the kind line colour joins it to the text. The anchor gets the tint. |
| Replying | Thread under the body. The writer in serif italic 15, the reader in sans 13.5. Input bordered `--rule-3` on `--raised`, in the prose face. |
| Accepted | Closes to the kind row with a tick. Counts as an open point. |
| Dismissed | "Dismissed · Undo" at 55 % opacity for 8 s, then gone. |
| Pinned | Pin icon in the kind row. Survives focus mode as a glyph. |
| Stale / detached | Grey, labelled "text changed". Listed under "Detached (n)" with "Re-attach to selection" and "Delete". Never silently deleted. |

- Do: keep the reader's words in sans and quotes in serif. Keep one note per paragraph and three per read.
- Don't: box closed notes. Don't add an "Apply" or "Rewrite" action. Don't add counts, badges or severity colours. Don't open more than one card.

<a href="design/mobile/tablet-portrait-contra.png"><img src="design/mobile/tablet-portrait-contra.png" width="300" alt="Contradiction card in the flow on a tablet"></a>

### Highlights and own notes

- **Highlight**: `--hl-mark` fill behind the text, radius 3, about 1.18 × the font size tall. No blend mode. Text keeps its colour.
- **Own note**: pear tile, "You" in ink 650, "on your highlight" in `--ink-3`, then the words in serif italic. Open: "you · 2 min ago" in mono, with Edit (E) and Delete (D). Editing shows "Enter saves · Esc cancels". An empty note is discarded and the highlight stays.
- **Selection**: neutral `--sel`. Never pear, because pear means "already highlighted".
- Do: let the highlight key toggle. Don't: let the AI create a fill, ever.

### Palette

Anatomy: 680 wide (640 on tablet portrait), 132 from the top on desktop (72 on tablets), `--raised`, 1 px `--rule-2`, radius 14, pop shadow, over the flat scrim.

- Input row: 54 high, search icon 18, text 18/500, placeholder `--ink-4`.
- Section label: 12/600 `--ink-3` ("Commands", "Notes").
- Row: min 40 high, radius 6, icon 24 column, title, sub-label 12.5 `--ink-3`, right-aligned key caps or date. Matched letters are 750 on `--hl-mark`. Body snippets are serif 15.5.
- Footer: `--paper-2`, 12 `--ink-3`: "↑ ↓ move", "↵ run", "> commands", "# tags", "esc close".
- States: selected row `--paper-3`. Empty: "Nothing matches. Try fewer letters."
- Do: show the shortcut on every command. Don't: add tabs, avatars or a preview pane.

<a href="design/desktop-palette.png"><img src="design/desktop-palette.png" width="420" alt="Command palette"></a>

### Slash menu

Anatomy: 312 wide, `--raised`, 1 px `--rule-2`, radius 10, pop shadow, padding 6. Section labels "Basic", "Rich". Rows 32 high, radius 6: letter tile (24 × 22, 1 px `--rule`, radius 4), name 13.5, and on the right the Markdown it writes in mono 11.5 `--ink-3` (`#`, `- [ ]`, `> [!note]`). Footer on `--paper-2`: "The grey text is what lands in the file. Type it instead and skip the menu."

- States: selected `--paper-3`. Typing filters. Three shapes on touch (§10).
- Do: show the real file syntax. Don't: hide what a block saves as.

### Settings rows

- Page: sidebar becomes a 216 wide section list with 28 px rows. Page heading 28/750. Intro 14.5 `--ink-2`, max 64 characters. Two columns (300 + rest, gap 48).
- Section label: 12.5/650 `--ink-3`, 8 below.
- Option row: min 30 high (48 on touch). Label 13 ink. Hint 12 `--ink-3` beside it (below it on touch). Control at the right. Rows in a group are separated by a `--rule` hairline.
- Provider row: 28 tile with a letter, name 13.5/650, status 12 `--ink-3`, state on the right ("Connected" is a 13 px check icon and ink text; "Add key" is `--ink-3`). Selected: `--paper-3` row and an ink tile.
- Input: 34 high, `--rule-3` border, `--raised`, mono 12.5 for keys and paths. Help line 12.5 `--ink-3` under it.
- Segmented control: `--paper-2` track, 1 px `--rule-2`, radius 6, padding 2. Segments 30 high, 12.5/550. Selected: `--raised`, 650, note shadow.
- Stepper: bordered `--rule-3`, mono 12.5, 28 × 26 keys.
- Kind rows show a sample: the label, then "underlined like this" in serif with that kind's underline.
- A privacy line with a lock icon sits under the provider list and names where the key lives.
- Do: put cost-related settings beside the key. Don't: hide a setting behind "Advanced".

<a href="design/settings.png"><img src="design/settings.png" width="420" alt="Second reader settings"></a>

### Switches

Anatomy: pill track 30 × 18 with a 14 px thumb (44 × 26 with a 22 px thumb on touch).

| State | Track | Thumb |
|---|---|---|
| Off | `--rule-3` | `--raised` |
| On | `--ink` | `--paper` |
| Locked on | `--ink-3`, with "always on" beside it | `--paper` |

Do: use for a setting that applies at once. Don't: use pear or green for "on".

### Sheets (compact)

Anatomy: `--raised`, top border `--rule-2`, top radius 22, pop shadow, padding 8 18, bottom safe-area inset added. Grab handle 36 × 5 in `--rule-2`. Glyph tabs (40 × 36, radius 10; inactive ones outlined) with "3 of 4" in mono. Then heading 15.5/700 in kind ink, body 15.5, thread, reply field (pill, `--rule-3`), and a four-column action row 48 high. A hint line closes it.

States: content height (at most 60 % of the viewport), full height (when replying; the anchored sentence is pinned as the first line). Swipe down closes; from full height it first drops to content height.

Do: keep the sentence visible above the sheet. Don't: use a sheet on tablets; it hides the paragraph it is about.

<a href="design/mobile/phone-card.png"><img src="design/mobile/phone-card.png" width="220" alt="Phone: a note open in a sheet"></a>

### Banners

A banner is a single strip at the top of the surface it concerns, not a floating box. Anatomy (Graph notice): 36 high, `--paper-2`, bottom hairline, 12.5 `--ink-2` text, one 24 px button, a close "×" at the right. Example: "Similar notes and same questions need earlier-note search (30 MB, on this device). [Turn on]".

- States: shown once, dismissible, never returns after dismissal unless the state changes.
- Use for: a missing capability, a sync conflict ("Notes to look at"), layout paused on battery.
- Don't: stack banners. Don't colour them. Don't use them for reader notes.

### Toasts

Toasts are for the result of the user's own action, and mostly for undo: "Moved · Undo", "Dismissed · Undo" (8 s). The `design::Toast` component (356 wide, icon + title + optional description and action) is available.

The Confirm toast is the reference: `--raised`, 1 px `--rule-2`, radius 10, pop shadow, 44 high, bottom centre of the editor (above the dock on phones). Check icon, "Added `supports` to this note's frontmatter", an "Undo" button with its key cap. 8 seconds.

- Do: one line, one action, plain words.
- Don't: toast when the reader finishes, when a note arrives, or on save. The status bar already says "saved".

### Empty states

Anatomy: centred block 360 wide at about 44 % height. A 44 px `--paper-3` tile (radius 10) with a 22 px icon, heading 19/700 with -0.02 em, body 14/1.5 `--ink-2`, at most one default button. Example: "Nothing to draw yet. Write a few notes and link them with [[ ]]. The graph fills in as you go."

Small empties are a single line in 12 `--ink-3`: "Nothing here yet".

- Do: say what is true and what to do next.
- Don't: show sample content. None of it would be the user's. No illustrations, no mascots.

### Other inherited components

Dialogs, fields, checkboxes, radios, sliders, tooltips and menus come from `crate::design` and are documented in [COMPONENTS.md](app/docs/design/COMPONENTS.md). They already draw in Delu colours. Add any new component to the gallery panel (`app/src/gallery/`, `scripts/components.sh`).

---

## 8. Margin and annotation language

**The underline is the constant.** It is in the text at every size, so the reader's presence never depends on a panel being open.

**Underline styles** (code: `delu_reader::kinds` and the paint pass in [marks.rs](app/src/delu_reader/marks.rs))

| Kind | Style | Thickness | Colour |
|---|---|---|---|
| Counterpoint | solid | 2 | azure line |
| Strongest opposing view | dotted | 2.5 | green line |
| Fallacy | wavy ("spellcheck for logic") | 1.5 | vermilion line |
| Unstated assumption | dashed | 2 | amber line |
| Contradiction | double | 1.5 each | plum line |
| Question, evidence gap, ambiguity | solid | 1.5 | azure line |
| IME composition | solid | 1 | ink (cannot be mistaken for a reader mark) |

- Offset is about 5 px under the baseline. Underlines do not skip descenders.
- The active anchor (hovered or open) gets a tint fill behind it, radius 3. Code draws this as the line colour at 16 %.
- New underlines fade in over 160 ms, once.
- In focus mode all underlines hide except pinned ones.

**The glyph gutter.** Where there is no room for words, each note is one glyph tile at the top of its block.

| Where | Gutter width | Tile | Hit area |
|---|---|---|---|
| Focus mode (desktop) | 40, 28 from the text | 20 | pointer |
| Tablet, and expanded with the library pinned | 44 | 26, radius 8 | 48 |
| Phone | 32 | 26, radius 8 | 48 |

The selected tile gets a 1.5 px outline in its line colour. Your own notes show the plain pear tile. Several notes on one block stack 6 px apart.

**Card placement and stacking** (code: [margin.rs](app/src/delu_reader/margin.rs), [layout.rs](app/src/delu_reader/layout.rs))

- A note sits level with the top of the block that holds its anchor. The middle of the kind row lines up with the first text line.
- Notes never overlap. When two collide, the later one is pushed down, keeping 19 px between them. A far note is never pulled up to fill a gap.
- The open note stays level with its paragraph. Notes above it give way upward, notes below move down. Neighbours move at once, with no animation.
- A contradiction sits 9 px higher than other kinds, as in the mockup.
- The leader is a 2 px horizontal line in the kind's line colour, from the text column to the open card. For your own notes it is `--hl-edge`.
- In the flow (medium), the card is a row under the block, across text and gutter, with a vertical 2 px leader from the glyph.
- Detached notes sit in a `--well` box at the foot of the margin.
- Anchors are stored as block id plus a text-quote selector, so notes survive edits elsewhere.

---

## 9. Motion

Motion is rare, short and never loops.

| What moves | Duration | Easing |
|---|---|---|
| Press, hover colour | 90 ms | ease-out |
| Palette, menus, note open, sheet, drawer, selection bar entering | 160 ms | ease-out `cubic-bezier(0.16, 1, 0.3, 1)` |
| The same leaving | about 120 ms (75 %) | ease-in `cubic-bezier(0.7, 0, 0.84, 0)` |
| New underline fading in | 160 ms, once | ease-out |
| Dragged sheet, card or block | follows the finger 1:1, settles in 160 ms | ease-out, no overshoot |
| Graph camera move | 160 ms | ease-out |
| Graph layout settling | at most 1.5 s, only on first open after a large change | then stops for good |

Rules:

- Only opacity and a translate of 4 to 8 px. No springs, no overshoot, no scale-in.
- No layout animation. An opening note pushes neighbours instantly. The in-flow card appears at full height.
- Focus rings appear instantly.
- **No idle animation.** In GPUI every running animation requests frames, so a loop keeps the GPU awake and drains the battery. No spinners, shimmer, pulses or progress bars. Working state is a text change: "reading paragraph 6", "Reading notes for meaning · 140 of 412" (updated at most once a second). The only periodic repaint allowed is the caret blink, and it stops after a few seconds idle and when the window is inactive.
- Timed things (the 8 s undo) are one scheduled callback, not a countdown that repaints.
- **Reduced motion**: everything is instant, except finger-following. The Graph appears settled.
- Haptics: one light tick on block lift and swipe commit where the platform offers it. Never required.

---

## 10. Responsive and touch

Two independent things decide the layout ([design-notes §11](design/design-notes.md)):

- **Width class** decides panes and where the margin goes. Code: `delu_mobile::Layout` in [size_class.rs](app/src/delu_mobile/size_class.rs), with 20 px of hysteresis.
- **Input mode** (touch, pointer, hardware keyboard) decides target sizes, hover and shortcut hints. Code: `delu_mobile::InputMode`. A landscape tablet is wide and touch at once, so touch metrics never follow width.

| Class | Width | Panes | Library | Margin | A note opens as |
|---|---|---|---|---|---|
| Compact | under 600 | 1 | Its own screen | 32 px glyph gutter | Bottom sheet |
| Medium | 600 to 999 | 1 | 320 px drawer over a flat scrim | 44 px glyph gutter | Card in the flow |
| Expanded | 1000 to 1323 | Editor + one side pane | Pinned 280, or closed | 280 to 340 column when the library is closed; gutter when pinned | Margin card or in-flow card |
| Wide | 1324 and up | 3 | Pinned 248 | 340 column | Margin card |

A window shorter than 500 px keeps its width class but hides the dock and status strip.

**What changes at each size**

| | Phone 390 | Tablet portrait 820 | Tablet landscape 1180 |
|---|---|---|---|
| Columns | handle 32, text 326, glyphs 32 | text 620 centred, glyphs 44 | text 620, gap 44, margin 340 |
| Top bar | 48: back, folder, reader pill, more | 56: sidebar, title, reader status, cadence, Check me, more | Same, plus folder crumb |
| Bottom | Dock: search, notes pill, Check me (48 controls) | Status strip 28 | Status strip 28 |
| Prose | 17.5 / 1.52 | 19 / 1.55 | 19 / 1.55 |
| H2, title | 21, 29 | 23, 34 | 23, 34 |
| UI text | 15 to 15.5 | 14.5 | 14.5 |
| Note text | 15.5 in the sheet | 15.5 in the card | 14 in the margin |
| Palette | Full screen | Centred, 640 | Centred, 680, with key hints |
| Settings | Pushed screens, providers as a 2-column grid | Two columns | Section list + two columns |

The full mapping of every desktop element is in [design-notes §11.3](design/design-notes.md). Nothing is removed on small screens. Features only move.

<a href="design/mobile/phone-writing.png"><img src="design/mobile/phone-writing.png" width="190" alt="Phone, writing"></a>
<a href="design/mobile/tablet-portrait-card.png"><img src="design/mobile/tablet-portrait-card.png" width="290" alt="Tablet portrait, note in the flow"></a>

**Touch metrics**

- Hit area at least 48 × 48, with 8 between neighbours. Drawn size is usually 44.
- Small marks keep their size and get a large hit area: gutter glyph 26 drawn / 48 hit; to-do box 22 / 44 × 48; selection handle 14 px knob on a 2 px stem / 44; block handle 20 px icon / 44 high.
- Rows: 48 on the phone, 44 on tablets, 52 to 60 with two lines. Switches 44 × 26. Stepper keys 44.
- Touch density applies whenever the primary pointer is coarse, at every width.
- Hover is never the only way in.

**Gestures.** Every gesture has a visible control that does the same thing. No edge swipes. Swipe right on an open note is Fair point, left is Dismiss with undo; it commits past 96 px or 35 % of the width. Long press is 500 ms with 8 px slop. Pinch is used only on the Graph canvas and the local graph. Full table: [design-notes §11.6](design/design-notes.md).

**Selection by touch.** The app draws its own selection (neutral `--sel`), two handles in the caret colour, and a selection bar (48 high, radius 14, pop shadow) 22 px above the selection. Order: **Highlight**, **Note**, Copy, then the rest.

**Safe areas.** The app draws edge to edge. `--paper` (or `--paper-2` in the library) runs under the system bars. Controls and text stay inside the insets. Bottom bars add the bottom inset below their content (34 on a phone with a home indicator, 20 on a tablet). In landscape, side insets are added to the page padding. Rotation is a resize: the caret block, open note and scroll position are kept.

**Keyboard toolbar.** A 48 px toolbar sits on the on-screen keyboard while the caret is in the note. `--paper-2`, top hairline. It scrolls sideways; the right-hand group is fixed.

| Group | Keys |
|---|---|
| Block | Add block, turn into |
| Inline | Bold, italic, highlight (pear tile), wikilink, to-do |
| Structure | Un-nest, nest, move up, move down |
| History | Undo, redo |
| Fixed, right | Check me, hide keyboard |

- In a reply or your own note it drops to bold, italic, link, undo, redo, Done.
- In the palette it becomes prefix chips: `>` commands, `#` tags, `[[` links, `/` blocks.
- With a hardware keyboard there is no toolbar. The first physical key press turns key-cap hints on.
- The caret stays at least 72 px above the toolbar. The dock and status strip hide while the keyboard is up.
- The slash menu takes the shape the space allows: popover at the caret (320 px free), list docked on the toolbar (226 high, 44 px rows), or one row of tiles (56 high).

---

## 11. Graph and idea visualisation

Source: [design-notes §12](design/design-notes.md), [docs/specs/idea-visualisation.md](docs/specs/idea-visualisation.md), frames in [design/ideas/](design/ideas/). This is designed and mocked up; it is not built yet. The whole-library view is the **Graph**. The small one around a note is the local graph, or compass.

**No new colour.** The `--g-*` names are aliases of existing tokens. Notes are `--ink-3` dots on `--paper`. Pear marks the note you are in. Plum marks tensions. Everything else is ink on paper. The Graph must read in greyscale.

**Relation line styles.** A relation is told apart by shape first.

| Relation | Line | Mark | Token |
|---|---|---|---|
| Links | 1 px solid; 1.5 in focus | arrowhead at the target, in focus only | `--rule-2` / `--ink-3` |
| Similar | 1 px, dash 2 3 | none | `--rule-3` |
| Same question | 1 px solid | "?" tile at the midpoint | `--ink-3` |
| Cites | 1 px solid | quote tile near the cited note | `--ink-4` |
| Tags | 1 px, round dots 1 4 | "#" tile | `--rule-3` |
| Backs up | 1.5 px solid | filled arrowhead | `--ink-2` |
| Expands on | 1.5 px, dash 4 3 | filled arrowhead | `--ink-3` |
| Pulls against | two parallel 1.5 px lines, 3.5 apart | "≠" on a plum tint tile | `--k-contra` |
| Proposed, not confirmed | the relation's line in `--ink-4` | its tile with a dashed outline; a dashed "+" tile where the relation has none | `--ink-4` |
| Path | 2 px solid | arrowhead per step | `--ink` |
| Between collapsed areas | 1 to 3 px by count | none | `--rule-2` |

Tiles are 16 px squares, radius 5, filled with the canvas colour so the line seems to pass behind. Two notes with several relations share one line in the strongest style, tension first, with a count pill. The relation chips above the Graph carry a sample of each line, so the filter row is also the legend.

**Notes and labels.** Note radius 3 to 9 px by connection count. The current note is 12 px, pear with a 1.5 px ring. Loose notes are rings with no fill, and they sit in a "Loose notes n" list, not on the canvas. Labels are sans 12/500 `--ink-2` with a 4 px canvas-coloured stroke, so a line never runs through a letter.

**The compass.** The small graph around one note is placed, not simulated. It never moves on its own.

| Direction | Label | Holds |
|---|---|---|
| West | agrees | Backs up, Expands on |
| East | pulls against | Tensions |
| North | asks | Same question |
| South | context | Links, Similar, Cites |

Ring 1 is 72 px from the centre (108 on the phone). South folds into a "+n" disc after five notes, the other sectors after seven. Tension east is settled. Sector names are mono 10 in `--ink-4` and show only where there is room. "For" and "against" face each other across the note.

<a href="design/ideas/desktop-connections-graph.png"><img src="design/ideas/desktop-connections-graph.png" width="460" alt="Connections panel with the compass"></a>

**Areas.** Notes are grouped into areas. A collapsed area is a `--paper-3` disc with a `--rule-2` ring, radius 3.3 × √notes (minimum 15), with the count inside in mono 11. An opened area is a 1 px `--rule` circle around its notes. An area is named after its most connected note (sans 13/650) with up to three keywords from its notes (mono 11). Neither is generated text.

**Tension marks.** Always the double plum line with the "≠" tile (20 high, radius 6, plum tint). Between areas the double line stays and gains a count. Tension cards reuse the margin card's wells: two passages in serif, the plum "≠" between them, the second reader's question in sans beneath. "Only tensions" dims everything else in place and the strip says what is hidden ("7 types hidden · Show all types").

<a href="design/ideas/desktop-tensions.png"><img src="design/ideas/desktop-tensions.png" width="420" alt="Tensions view"></a>

**Level of detail**

| Zoom | Draws |
|---|---|
| Far (areas under 160 px wide) | Area discs, area labels, aggregated links, tension lines between areas |
| Mid | Note dots; labels for large or well-connected notes, one per 120 × 32 px cell; the focused neighbourhood always labelled |
| Near | All labels that fit, edge tiles, arrowheads |

At most 80 labels a frame. If drawn edges would exceed 4 × the drawn notes, or 3,000, the Graph shows area links only and the status strip says so: "Showing area links only · Show all". Similar lines are drawn only around a focused note.

**Chrome.** Top bar 44 (scope, find, the layout switch "Links · Meaning · Table", then "Proposed n" and "Tensions n") plus a 36 px chip row. Side panel 340. Zoom control: three stacked 32 px buttons (48 on touch). The Table layout shows the same graph as rows; it is the keyboard and screen-reader path. Pinch zooms the Graph and the local graph, and nothing else in the app.

**Proposed relations.** With relation checks on, the second reader may propose a relation. Everything proposed wears one mark, a dashed `--ink-4` outline: the line's tile, the card, the chip glyph. The **proposal card** reads top to bottom: the relation label ("This note backs up"), the other note's title, two quotes in serif, a mono check line ("both passages found word for word"), then one line from the reader in sans with the spectacles icon (a question or an observation, at most 140 characters, "second reader · shown here only"), then Confirm (A), Not related (D), Open, and in mono what Confirm will write.

- Do: keep the reader's line in sans and in the app. It has no insert or copy-to-note action.
- Do: say what Confirm will do before it does it ("Confirm adds `supports:` to this note's frontmatter").
- Don't: draw a proposed relation in plum or in full ink. Plum arrives when a tension is confirmed.
- Don't: announce proposals. They arrive as a count ("2 proposed").

**Confirm.** Confirming writes the relation to the note's frontmatter as the writer's own edit: the key is the relation type in snake_case, the value a list of `"[[Note]]"` wikilinks, and only that key changes. The Confirm toast (§7, Toasts) offers Undo for 8 seconds. In source view the added lines sit on `--paper-3` with a 2 px `--ink-3` bar, not pear. The Proposed queue reuses the Tensions layout, with the two spending caps in the status strip.

<a href="design/ideas/desktop-connections-proposed.png"><img src="design/ideas/desktop-connections-proposed.png" width="460" alt="A proposed relation in the Connections panel"></a>
<a href="design/ideas/desktop-connections-confirmed.png"><img src="design/ideas/desktop-connections-confirmed.png" width="460" alt="After Confirm: the frontmatter and the undo toast"></a>

**Calm.** The layout settles once and stays put. The Graph requests frames only during a drag, pan, zoom or a 160 ms camera move. At rest it uses no CPU. On battery there is no re-layout until the user presses Tidy.

---

## 12. Accessibility

**Contrast targets** (measured, [design-notes §3](design/design-notes.md))

| Pair | Light | Dark | Target |
|---|---|---|---|
| `--ink` on `--paper` | 16.5:1 | 15.2:1 | 7:1 body |
| `--ink-2` on `--paper` | 9.7:1 | 10.0:1 | 7:1 |
| `--ink-3` on `--paper` | 5.7:1 | 6.0:1 | 4.5:1 small text |
| `--ink-3` on `--paper-3` | 4.8:1 | 5.3:1 | 4.5:1 |
| `--hl-ink` on `--hl` | 11.7:1 | | 4.5:1 |
| `--rule-3` on `--paper` | 3.3:1 | 3.4:1 | 3:1 control edge |
| Weakest underline (amber) on `--paper` | 3.0:1 | 9.1:1 | 3:1 graphic |
| Kind label text | at least 8.5:1 | | 4.5:1 |

- `--ink-4` is for disabled and decorative marks only. Never set readable text in it.
- Colour is never the only signal. Kinds differ by underline, glyph and label. Graph relations differ by line shape.

**Focus**

- Every control is reachable by keyboard and shows a visible ring in `--focus` (ink in light, pear in dark).
- The ring shows only when the last input was a key, and it appears instantly. A mouse click on a button does not steal focus from the text.
- Popovers and dialogs take focus when opened and give it back when closed. Tab stays inside a dialog. Rules: [app/docs/design/FOCUS.md](app/docs/design/FOCUS.md).
- Keyboard focus on graph nodes, list rows and tension cards is a 2 px `--focus` outline.

**Keyboard paths.** Everything is reachable without a pointer, and every palette row shows its shortcut. The full table is in [design-notes §7](design/design-notes.md).

| Keys | Action |
|---|---|
| ⌘K | Palette (`>` commands, `#` tags) |
| ⌘↵ | Check me |
| ⌥] / ⌥[ | Next / previous margin note; the caret stays put |
| A, D, R, P | Fair point, Dismiss, Argue back, pin (while a note is open) |
| E, D | Edit, delete your own note |
| Esc | Close the top layer, then return to the caret. System back does the same. |
| ⌘. , ⌘\ , ⌘, | Focus mode, sidebar, settings |
| ⌥↑ / ⌥↓, ⇥ / ⇧⇥ | Move block, nest and un-nest |

**Screen reader equivalents**

- State these in words, because the visuals are custom-painted: an underline is "Fallacy, appeal to motive: *quoted text*"; a glyph tile is its kind label; a highlight is "highlighted"; the count pill is "4 notes".
- The reader status and "reading ¶6" are text, so they can be announced as text. Do not announce each arriving note; that would break "silent".
- The graph's Table layout is the screen-reader path. Every relation is a row with From, Relation, Source, Strength and Evidence.
- Known limit: the web build is one canvas, so screen readers see nothing there, and there is no browser spellcheck ([BRIEF §3.3](docs/BRIEF.md)). Native screen-reader support is recorded in the spike tests, not yet verified. Do not claim more than this.

**Motion and touch.** Respect the OS reduced-motion setting (§9). Touch targets are 48 (§10). Text size is a setting; pinch does not zoom text.

---

## 13. Making a new screen: checklist

Voice and principle

- [ ] Does the screen keep the page as the main thing? The measure stays 620 px.
- [ ] Can the AI write user text anywhere on it? If yes, redesign. Reader words go in the margin, in sans, as questions or objections, quoting the writer.
- [ ] Is every string sentence case, British spelling, plain, and from the fixed vocabulary?
- [ ] Does it state facts and avoid scores, streaks and totals?

Type and colour

- [ ] Serif only for the writer's words. Sans for chrome and the reader. Mono for paths, keys, counts, dates and syntax.
- [ ] Only tokens from §3. No hex in components, no new greys, no pure black or white.
- [ ] Pear only where §3.2 allows. Kind hues only as underline, glyph tile and label.
- [ ] Checked in dark. Elevation is a lighter surface.
- [ ] Text contrast at least 4.5:1; nothing readable in `--ink-4`.

Layout and components

- [ ] Spacing on the 4 pt scale. Radii from the §5 table. Hairlines: `--rule` to divide, `--rule-2` to press, `--rule-3` to type.
- [ ] Surfaces opaque. No blur, gradient or glow. A shadow only if the layer is transient.
- [ ] Built from `crate::design` components, with state through `selected` / `disabled` / `destructive`. New components added to the gallery.
- [ ] Icons from Nucleo UI Outline 18, or drawn to match and marked as project artwork.
- [ ] Empty, loading and error states designed. Loading is a text change. Empty shows no sample content.

Behaviour

- [ ] Nothing animates at rest. Motion is 90 or 160 ms, opacity and a small translate. Reduced motion is instant.
- [ ] Every action has a key, a palette entry and a visible control. Hover is never the only way in.
- [ ] Laid out for Compact, Medium, Expanded and Wide. Nothing removed on small screens, only moved.
- [ ] Touch targets 48 with 8 between. Safe-area insets respected. Works with the keyboard up.
- [ ] Focus ring visible on every control. Esc and system back close the top layer.
- [ ] No timers, no polling, no AI call without a trigger.

Proof

- [ ] Compared against the nearest mockup frame in the web build through the Orca browser, light and dark. Differences recorded in [docs/design-parity.md](docs/design-parity.md).
- [ ] If you had to break a rule here, add it to §14 instead of leaving it silent.

---

## 14. Known discrepancies

Where mockups, design notes and code disagree. "Wins" is what is true in the product today. Per [app/CLAUDE.md](app/CLAUDE.md), code wins for details until someone changes it on purpose.

| # | Topic | Mockups and design notes | Code | Wins |
|---|---|---|---|---|
| 1 | Component library colours | Paper-and-ink tokens | `design::color` is filled with Delu tokens, but [DESIGN_SYSTEM.md](app/docs/design/DESIGN_SYSTEM.md) still documents shadcn Neutral greys (`#0a0a0a`, `#f5f5f5` …) | Code. The doc's colour table is stale. |
| 2 | Radii | 4 / 6 / 10 / 14 / 22 | Library hangs off `R = 12`: rows 8, buttons, fields and menus 10, dialogs and cards 16, toasts 20. Hand-drawn Delu parts (shell rows, margin card, wells) use 6 and 10. | Code. Two radius systems coexist. |
| 3 | Control heights | Buttons 28, inputs 34 | `Button` default 36, small 32, tool 28, xs 24; fields 36 / 32. Margin actions force 26. | Code |
| 4 | Switch | 30 × 18, 14 px thumb | `design::Switch` 32 × 18.4, 16 px thumb, slides in 150 ms | Code |
| 5 | Shadows | Two levels, one pop recipe (`0 16 40 -16`) | Five-level ladder in `design::shadow` with a 0.5 px ring. The palette uses the mockup recipe (`delu_palette::pop_shadow`). The reader's open card uses the mockup note shadow; the writer's own open card uses `shadow::frame()`. | Code. Inconsistent between surfaces. |
| 6 | Focus ring | 2 px solid `--focus`, 2 px offset | 3 pt hollow ring in `--focus` at 50 % (`design::focus::ring`) | Code |
| 7 | Scrim | `--scrim`: ink at 28 %, dark 50 % | Palette uses `delu_palette::scrim_color()`; `Dialog` uses `color::overlay()`, black at 10 % | Code. Two scrims. |
| 8 | Key caps | Outlined, mono 10.5 | Shell and margin draw outlined caps. `design::Kbd` is a filled `--paper-3` chip, 20 high, 12 px. Check me glyphs differ slightly. | Code (noted in design-parity) |
| 9 | Icon grid | Notes §9: "one monochrome 16 px set at 1.5 px stroke" | app/CLAUDE.md: Nucleo UI Outline 18 first. Delu shell icons are drawn on a 16 grid, kind glyphs on an 18 grid. | Code: Nucleo 18 is the rule; both grids ship. |
| 10 | Text selection colour | §11.7: neutral `--sel`, never pear | `Theme::selection()` is `--hl-mark` (pear) with a pointer, `--sel` only in touch mode. `--sel` is not in the §3 table or the `Token` enum. | Code |
| 11 | Pear in chrome states | Pear only for logo, Check me, callout glyph, highlights | `theme::craft::B*` (the fork's old blue accent) is now pear, so block hover / selected tints, `menu_highlight`, sidebar rename field edge and some table states are pear | Code. Likely unintended. |
| 12 | Question, evidence gap, ambiguity | BRIEF §5.3: no underline, shown as a question | 1.5 px solid azure underline and a circled question mark | Code |
| 13 | Font weights | Mockup CSS uses 550, 600, 700, 800; notes §9 ship Bricolage 500 / 650 / 750 | Bundled: Bricolage 400 / 500 / 650 / 750. Code asks for 600 and 700 in places and gets the nearest instance. Library labels mostly draw at 400. | Code |
| 14 | Dark prose weight | Newsreader 370 in dark | Only the 400 instance is bundled; no 370 | Code |
| 15 | Base type in `theme.rs` | Prose 20 / 1.55, H2 24 | `theme::BODY_SIZE` is 15 and `heading_metrics` are the fork's (H2 19). The "Delu" document theme overrides the page to 20 / 31 and 620 wide. | Code via the theme; the constants mislead. |
| 16 | Easing and durations | 90 / 160 ms with named cubic-beziers | Underline fade is 160 ms with a quadratic ease-out. Switch 150 ms. Toast fade 300 ms. | Code |
| 17 | Toasts | Notes arrive with no toast; undo is 8 s | `design::Toast` follows Sonner: 4 s (6 s with an action), stacks of three. Dismiss undo is an inline "Dismissed · Undo" strip, not a toast. | Code |
| 18 | Margin stacking | Note at the top of its block; later ones pushed down | The open card stays level and earlier notes move up (`stack_around`). Gap is 19. | Code |
| 19 | Expanded threshold | Layout enum everywhere | The reader margin uses its own `state::WIDE = 1000` on the pane width, beside `delu_mobile::Layout` | Code |
| 20 | Focus mode column | Text padded 186 px in a 1120 frame | Text and gutter centred as one composition (text starts at 216) | Code (design-parity) |
| 21 | Lifted block | Tilted -0.6° | No tilt; GPUI cannot rotate elements | Code |
| 22 | Toggle hint in the slash menu | Desktop mockup `<details>`; mobile mockup `> [!toggle]-`; BRIEF `> [!toggle]- Title` | `> [!note]-`, which is what the Markdown crate writes | Code |
| 23 | Palette footer | "⌘↵ open beside" | Not shown; no split view in v1 | Code |
| 24 | Settings copy | "Test key", "Key works. Model list refreshed just now." | "Test connection", "Key works (mock check: no network call was made)." Extra providers listed. | Code |
| 25 | Contradiction wording | Notes §3 table: "Contradiction with an earlier note". Margin: "Contradicts an earlier note". Graph: "Pulls against", "Tensions". | Margin label is "Contradicts an earlier note" | Code for the margin. The graph wording is settled (4 Dec 2026): "Pulls against" and "Tensions" stay, and the view is "Graph". |
| 26 | Green outside annotations | Decided 4 Dec 2026: "Connected" and "Key works" are neutral, ink with a check icon. The mockups and notes now agree | `app/src/delu_settings.rs` still draws "Connected" in `steel.ink` | Mockup and notes. Code to follow. |
| 27 | Destructive and link colours | No token | `#e7000b` / `#ff6467` destructive; olive `oklch(42% 0.11 108)` link | Code. Missing from the token table. |
| 28 | Old phone frame | `mockup.html` still holds a "Mobile, writing" frame with 44 px dock controls | Superseded by `mockup-mobile.html` (48 px) and `delu_mobile` | Mobile mockup and code |
| 29 | Web-only shell differences | `~/Notes · 412 files`, real traffic lights | Library name instead of a path; three grey dots drawn by the page | Code (intended; design-parity) |
| 30 | Graph | Fully mocked up | Not implemented | Mockup and spec are the reference until code exists. |
| 31 | Pinch | §11.6: not on text or lists. §12.6: allowed on the Graph and the local graph only (decided 4 Dec 2026) | Not built | Documented exception, not a conflict. |
