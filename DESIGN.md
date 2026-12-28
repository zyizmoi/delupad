# Delupad design language

Read [CONSTITUTION.md](CONSTITUTION.md) first: memory footprint, power consumption, token efficiency and latency are core values, and every change must respect them.

This is the design language of Delupad as designed and built so far. Read it before you draw or code a new screen. It tells you what the rules are and where the exact values live.

Sources, in the order to trust them for detail:

1. Code: `apps/delu-pad/src/delu_theme.rs`, `apps/delu-pad/src/design/`, `apps/delu-pad/src/theme.rs`, `apps/delu-pad/src/delu_shell.rs`, `apps/delu-pad/src/delu_reader/`, `apps/delu-pad/src/delu_mobile/`. Per [apps/delu-pad/CLAUDE.md](apps/delu-pad/CLAUDE.md), the code wins when sources disagree.
2. [design/design-notes.md](design/design-notes.md): rationale and token tables. §11 is responsive and touch, §12 is the graph.
3. Mockups: [design/mockup.html](design/mockup.html), [design/mockup-mobile.html](design/mockup-mobile.html), [design/mockup-ideas.html](design/mockup-ideas.html), [design/mockup-motion.html](design/mockup-motion.html) (interactive motion prototype, with [design/motion.md](design/motion.md)), [design/mockup-voice.html](design/mockup-voice.html) (voice capture, §11b), [design/mockup-navigation.html](design/mockup-navigation.html) (back and forward, leaving full-page views, §10b), with PNGs in [design/](design/), [design/voice/](design/voice/) and [design/navigation/](design/navigation/). The phone, tablet and Graph frames are not stored as PNGs: open `mockup-mobile.html?shot=<frame id>` or `mockup-ideas.html?shot=<frame id>` (frame ids in [design-notes](design/design-notes.md)).
4. [docs/spec/BRIEF.md](docs/spec/BRIEF.md): product principles.
5. The component library in `apps/delu-pad/src/design/`, inherited from the Quiet fork and shown in the gallery panel. Its geometry is live. Its colour table is out of date (see [Known discrepancies](#14-known-discrepancies)).
6. [design/logo/README.md](design/logo/README.md): the logo, its files and its usage rules.

<a href="design/desktop-main.png"><img src="design/desktop-main.png" width="560" alt="Desktop writing view: sidebar, page, margin notes"></a>

---

## 1. Principles

**Playful, never pushy.** Delu has character: small, earned moments of whimsy in motion and copy ([design/motion.md](design/motion.md)). Paper and ink still do the work, and nothing loops at rest, counts up or asks for attention. Reader notes arrive closed and silent: no badge, sound or toast. "Nothing to add" is a normal result and shows nothing in the margin; after *Check me* the top bar says "nothing new" until the note changes. There are no scores, streaks or "issues found" totals, with one exception (owner, 25 Dec 2026): a note's card on a folder's page says how many of Delu's comments are open (§7). The bars state facts.

**The page is the user's.** The text column is the product. The measure (620 px) never shrinks to make room for chrome. Notes are plain `.md` files in a folder the user owns. Annotations live in sidecar files and never touch the Markdown. Serif belongs to the writer and to nothing else.

**The AI is a reader in the margin, never an author.** Delu underlines, asks and objects. It has no write path: the annotation schema has no field for replacement text ([BRIEF §2, §5](docs/spec/BRIEF.md)). Accepting a note inserts nothing, and what Delu finds between two notes is never written into either. Only the writer's own pick of agrees or disagrees writes a frontmatter key (the relation type and a wikilink), never a word the reader wrote (§11). There is no chat panel, because a chat panel invites the AI to write. Every AI word is set in the sans face so it cannot be mistaken for prose, even in a screenshot.

**Earns its pixels.** Every element must be cheap to draw and worth its space. Surfaces are opaque. No blur, translucency, gradients or glows. Shadows only on transient layers. Idle frames are flat quads and text, and idle CPU is 0 %. If a mark does not carry meaning, remove it.

**Let the UI do the talking.** Prefer showing over telling: previews, states, motion and layout carry the meaning, and copy stays short, saying only what the UI cannot. If a control, a preview or a state already says it, delete the words under it.

Three rules carry the visual system ([design-notes §1](design/design-notes.md)):

1. **Typeface tells you who is speaking.** Serif is the writer. Sans is the app and the AI. Mono is the file.
2. **Fill is yours, underline is the reader's.** The writer highlights with a filled pear marker. The AI may only underline.
3. **Colour is a signal.** Warm neutrals everywhere, one brand colour, and five annotation hues that appear only as an underline, a glyph tile and a label.

---

## 2. Voice and copy

**Tone.** Plain, short and factual. Soft on the surface, exact underneath. The app sounds like a well-made tool, not a coach. The fun comes from stationery words (*Fair point*, *Argue back*, *Check me*), not from exclamation marks.

**Voice in five lines.**

| Do | Don't |
|---|---|
| Let the button, switch, preview or state say it. Delete the words under it. | Write a helper line that restates the title above it. |
| One well-worded title: "Dim other paragraphs", "Ask again before sending". | A short title plus a paragraph that explains the title back to you. |
| Facts, numbers, consequences: "30 MB once · stays here", "800 characters each". | Adjectives: lightweight, powerful, seamless, "simply", "just". |
| Warm and a little playful in empty states and first run: "Nothing close yet." | Cute in errors, consent, deletion or costs. There, be clear and exact. |
| One word per thing, everywhere: Delu, Check me, note, library, Not now. | Synonyms for variety: canned/mock, Live/Similar, page/note, Later/Not now. |

**Rules for UI strings**

- With no AI there is little to say, and no more: rows say "Needs an AI.", the one action is "Set up", a note's status reads "Set up an AI and Delu can read this note." with that button, and Settings says "no AI set up". No provider pill stands beside Set up.
- British spelling: *defence*, *colour*, *kerb*, *generalisation*, *metres*, *licence* (noun).
- Sentence case everywhere: "Bring your own key", "When Delu checks", "Strongest opposing view". No title case, no all caps.
- No full stop on labels, buttons and row titles. Full stops on sentences in help text.
- State facts, not feelings: "read to ¶5 · 4 notes · 1 open point", "saved", "266 words".
- Status is lower case and set in mono: "reader idle · reads again when you finish a paragraph", "edited 2 min ago".
- Separate facts with a middle dot and spaces (" · ").
- Say where data is and where it goes, by platform: "Your key lives in the macOS Keychain, never in your notes folder." On Android it says "Android Keystore". On the web it says the key is kept for this session. A key or sign-in that goes at quit says so where it is typed ("Key kept until you quit") and on its provider's closed row (" · kept until you quit", or "Kept until you quit" on a second line on a phone; it stays whole while the model name shortens). An open row leaves it to the card.
- Be honest about mocks and limits: "Key works (mock check: no network call was made)." "Battery status is not available here, so it counts as plugged in."
- Never use git terms, model jargon or blame in user-facing text.
- Dates are short: "2 min ago", "yesterday", "3 days ago", "14 Mar", "Dec 2026".
- Keys use symbols on macOS (⌘K, ⌘↵, ⌥↑) and the platform's own names elsewhere.

**How Delu phrases things**

- It quotes the writer's words exactly, and it quotes earlier notes with title and date: *"No off-street parking is a dealbreaker. Not doing the permit lottery again." Flat hunt — shortlist · 14 Mar*.
- It asks questions and raises objections. It never proposes wording. A title is at most 8 words and a body at most 60 ([BRIEF §5.3](docs/spec/BRIEF.md)).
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
| The AI | Delu ("Delu · read to ¶5" in status text) |
| Ask for a read now | Check me |
| Accept, dismiss, reply, pin | Fair point, Dismiss, Argue back, pin icon |
| Cadence options | After each paragraph, Every 5 minutes, Only when I ask |
| Accepted notes | open points |
| The writer in the margin | You, "on your highlight", "on your note" |
| Notes that lost their text | Detached |
| Graph relations | Linked, Similar topic, Same question, Cites, Tags, Agrees, Expands on, Disagrees |
| Graph views | Connections, Graph, Tensions. The whole-library view is "Graph" everywhere (sidebar row "Graph ⇧⌘G"); never "Map" |
| On a card's line | Agrees, Disagrees, Just a similar topic, Just linked, Not related |
| On-device work | "On this device, no network" |
| A single note | note — never document, page or subdocument |
| The collection | library — except Obsidian's own "vault folder" |

Other copy to reuse as a pattern: "Search or do anything…", "Nothing here yet", "Nothing matches. Try fewer letters.", "Nothing to draw yet", "Added `supports` to this note's frontmatter · Undo", "The grey text is what lands in the file. Type it instead and skip the menu.", "You dismissed two fallacy notes. Fewer like this?"

Don't: say "AI" where "Delu" fits, write "Oops" or "Great job", use "issues" or "errors" for reader notes, or let the reader produce a sentence the writer could paste.

---

## 3. Colour

Tokens are authored in OKLCH with anchor hue 85 (warm). There is no pure black or white. Two exceptions: the paper set of Paper mode (black on white) and the black dark style. Hue stays fixed between themes. Only lightness and chroma move.

### 3.1 Core tokens

CSS names are used in the mockups. `Token::*` is the enum in [apps/delu-pad/src/delu_theme.rs](apps/delu-pad/src/delu_theme.rs): call `delu_theme::color(Token::Paper)`. Components reach the same values through the shadcn-style aliases in `design::color` ([apps/delu-pad/src/design/mod.rs](apps/delu-pad/src/design/mod.rs)).

| CSS token | `Token` | `design::color` alias | Role | Light | Dark | Black |
|---|---|---|---|---|---| --- |
| `--paper` | `Paper` | `background`, `primary_foreground` | Editor surface | `oklch(97.5% 0.008 85)` `#f9f6f1` | `oklch(18.5% 0.008 80)` `#15120f` | `#000000` |
| `--paper-2` | `Paper2` | (`Theme::window()`) | Sidebar, status strips, footers | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(15.5% 0.008 80)` `#0e0c08` | `#000000` |
| `--paper-3` | `Paper3` | `muted`, `accent`, `secondary` | Hover, selected row, wikilink chip | `oklch(91.6% 0.013 85)` `#e7e3da` | `oklch(28.5% 0.010 80)` `#2d2a25` | Dark |
| `--well` | `Well` | (`Theme::callout_fill()`) | Callout, quoted earlier note, code | `oklch(95% 0.010 85)` `#f1eee7` | `oklch(22.5% 0.010 80)` `#1e1b17` | Dark |
| `--raised` | `Raised` | `popover`, `card`, `field` | Popovers, open note, inputs | `oklch(99% 0.005 85)` `#fdfcf8` | `oklch(22.5% 0.010 80)` `#1e1b17` | Dark |
| `--rule` | `Rule` | `border` | Hairline dividers | `oklch(89% 0.012 85)` `#dedad2` | `oklch(26.5% 0.010 80)` `#282520` | Dark |
| `--rule-2` | `Rule2` | (`Theme::button_border()`) | Borders of buttons and popovers | `oklch(80% 0.014 85)` `#c2bdb4` | `oklch(36% 0.012 80)` `#403d36` | Dark |
| `--rule-3` | `Rule3` | `input` | Borders that identify a control | `oklch(62.5% 0.014 82)` `#8c877e` | `oklch(52% 0.012 80)` `#6d6861` | Dark |
| `--ink` | `Ink` | `foreground`, `primary` | Text, primary button fill | `oklch(21% 0.012 70)` `#1c1712` | `oklch(93% 0.008 85)` `#eae7e2` | Dark |
| `--ink-2` | `Ink2` | | Secondary text, margin-note body | `oklch(37% 0.012 70)` `#443f39` | `oklch(80% 0.008 85)` `#c0bdb8` | Dark |
| `--ink-3` | `Ink3` | `muted_foreground` | Meta text, icons, placeholders | `oklch(49.5% 0.012 75)` `#66615a` | `oklch(66% 0.010 85)` `#95928b` | Dark |
| `--ink-4` | `Ink4` | | Disabled and decorative only | `oklch(68% 0.012 80)` `#9c9890` | `oklch(48% 0.010 85)` `#605d57` | Dark |
| `--hl` | `Hl` | | Pear: logo, Check me, callout glyph | `oklch(91% 0.17 108)` `#ede94e` | `oklch(88% 0.16 108)` `#e2df50` | Dark |
| `--hl-edge` | `HlEdge` | | Pear border and hover | `oklch(80% 0.17 108)` `#c9c510` | `oklch(88% 0.16 108)` `#e2df50` | Dark |
| `--hl-mark` | `HlMark` | | The writer's highlight fill | `oklch(92.5% 0.14 106)` `#f3ec76` | `oklch(44% 0.095 108)` `#585600` | Dark |
| `--hl-ink` | `HlInk` | | Text on pear | `oklch(27% 0.05 108)` `#292807` | `oklch(24% 0.05 108)` `#222101` | Dark |
| `--caret` | `Caret` | | Text caret, selection handles | same as `--ink` | same as `--hl` | Dark |
| `--focus` | `Focus` | `ring` | Focus ring | same as `--ink` | same as `--hl` | Dark |
| `--sel` | `delu_mobile::selection_fill()` | | Text selection (neutral) | `oklch(86% 0.022 85)` | `oklch(35% 0.018 80)` | Dark |
| `--scrim` | `delu_palette::scrim_color()` | | Flat tint under palette, drawer | `oklch(21% 0.012 70 / 0.28)` | `oklch(8% 0.008 80 / 0.5)` | Dark |

A unit test in `delu_theme.rs` checks every OKLCH value against its hex. `--paper-3` shows on `--raised` as clearly in the dark look as in the light one (about 1.2 to 1), so the chosen row of a menu or the palette is easy to find.

Every hint is `--ink-3`: a field's placeholder, "Enter a title", "Type / to insert content", a list's column names.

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

**Plum** (hue 330) is the contradiction hue. It also marks tensions wherever relations between notes are drawn: the lines between open notes, the Graph and the Tensions view. It appears as a double line, the "≠" glyph on a plum tint tile, the highlight of the passage a line starts from, and a label. Never as a button colour.

**Relation hues.** Three relations between notes have a colour of their own: Disagrees (plum), Agrees (teal, hue 210) and Same question (indigo, hue 285). Line, underline, highlight (16 % of the line colour; 25 % when pointed at) and glyph tile use the same hue. Links, Cites, Expands on, Similar and Tags stay ink and grey. Teal and indigo mark relations only: never a comment, a status or a button. Colour is never the only sign: each kind also has its line style, its glyph and its word.

| Relation | Token | Hue | Light line / tint / ink | Dark line / tint / ink |
|---|---|---|---|---|
| Agrees | `--r-agrees` | 210 teal | `#015a66` / `#ddf1f5` / `#004046` | `#71d9eb` / `#0e2b2f` / `#9adfe7` |
| Same question | `--r-asks` | 285 indigo | `#6148d1` / `#e9e9fe` / `#3a2786` | `#8d82f8` / `#242142` / `#c4c4fd` |

### 3.3 Annotation hues

Each kind has three steps: **line** (underline, leader), **tint** (glyph tile, active anchor background) and **ink** (label text, glyph). Values are in the mockup CSS as `--k-*` and in code as hex in [apps/delu-pad/src/delu_reader/kinds.rs](apps/delu-pad/src/delu_reader/kinds.rs).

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
- **Connected / OK**: ink text with the check icon ("Connected", "Key works"). Neutral, not green (maintainer decision, 4 Dec 2026). A local or idle state that is not a confirmation ("3 models") uses the neutral dot above. No kind hue is used outside annotations, except plum for tensions (§3.2).
- **Destructive**: `design::color::destructive()`, `#e7000b` light and `#ff6467` dark. It is listed in the design notes token table. Use it only on delete actions.
- **Links in prose**: `delu_theme::link()`, an olive on the pear hue (`oklch(42% 0.11 108)`) in light, pear in dark. Wikilinks are a `--paper-3` chip in ink, not coloured text.

### 3.5 Dark mode

Same hues, lifted lightness, lower chroma. Elevation is a lighter surface, never a glow: `--raised` and `--well` are one step above `--paper`, and `--paper-2` is one step below. The caret and focus ring switch from ink to pear. The highlight fill becomes a dark olive (`--hl-mark` `#585600`) so text on it stays light. The graph is not a black canvas with lit nodes: notes are mid grey on the same paper.

Code picks the value with `theme::dark()`. Old code that still passes a light hex goes through `theme::adapt`, which maps each light token to its exact dark value (`delu_theme::dark_of`).

<a href="design/dark.png"><img src="design/dark.png" width="420" alt="Dark theme"></a>

---

## 4. Typography

| Role | Face | Used for | Code |
|---|---|---|---|
| The page | **Newsreader** 370 (dark prose), 400, 400 italic, 600, 600 italic | Body text, to-dos, callouts, quoted notes, the writer's replies. Italic for the writer's own margin notes. | `theme::PROSE_FONT` |
| The UI | **Bricolage Grotesque** 400, 500, 550, 600, 650, 700, 750, 800 | Titles, headings, chrome, menus, every AI word | `theme::UI_FONT` |
| Meta | **Geist Mono** 400, 500 | Paths, key caps, Markdown hints, model ids, frontmatter chips, counts, dates | `theme::MONO_FONT` |

All three are SIL OFL and bundled as static Latin instances ([apps/delu-pad/src/delu_fonts.rs](apps/delu-pad/src/delu_fonts.rs)). Other scripts fall back to system fonts. The editor face is a user setting, but the rule "the AI never uses the prose face" must survive that choice.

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
| Section label | 12 | 600 | 0 | Sans | "Notes", "Links", "Commands" |
| Chip | 11.5 | 400 | 0 | Mono | Frontmatter chips, Markdown hints |
| Micro | 11 | 400 to 500 | 0 | Mono | Status bar, counts, citations |
| Key cap | 10.5 / 1 | 500 | 0 | Mono | |

Rules:

- Headings are roman. Negative tracking only on sizes of 24 and up. Never track body, UI or mono text.
- Weights: 400 for running text, 500 for secondary controls, 600 to 650 for labels, selected rows and buttons, 700 to 750 for headings and titles. Nothing lighter than 400 in the UI.
- Prose uses old-style figures. Mono columns use tabular figures.
- The measure is 620 px, about 70 characters.
- A formula in a line sits on the baseline of the words around it and takes their size (headings, table cells, quotes). A block formula is 18 px at the default text size and follows the text size setting.
- Section labels are sentence case in `--ink-3`. No uppercase, no letter-spacing.
- Smallest text is 11 px on desktop and 11.5 px on touch.

Phone and tablet sizes are in §10. The page type itself is set by the "Delu" document theme (`apps/delu-pad/src/themes.rs`; the editable copies are in [apps/delu-pad/assets/themes/](apps/delu-pad/assets/themes/)).

---

## 5. Space, layout and grid

**Spacing.** A 4 pt scale: 4, 8, 12, 16, 24, 32, 48, 72 (`--s1` to `--s8`). Odd values (6, 10, 14) appear inside small controls only.

**Window anatomy at 1440 wide**

| Part | Size | Surface | Notes |
|---|---|---|---|
| Sidebar | 248 wide (`theme::SIDEBAR_WIDTH`) | `--paper-2`, right hairline `--rule` | Library name, search field, then the fixed quick rows — New note (the ⌘N action row: ink 600 with its pen, no fill at rest, never the selected fill; its tooltip names the folder ⌘N would create in), Today, Inbox with its count, Pinned, Graph — the pages opening their list in the main pane (nothing expands in the sidebar, so no row moves), Notes tree, footer in mono 11. Rows 28 high, radius 6, 1 px apart. |
| Top bar | 44 high (`app::HEADER_H`) | `--paper`, bottom hairline | Left: Back and Forward (§10b), then folder › title. Right: reader status, *Check me*, more. |
| Block handle gutter | 64 | `--paper` | "+" and grip show on hover or on the caret's block. |
| Page measure | 620 | `--paper` | Never shrinks for chrome. |
| Gap | 52 (`COLUMN_GAP`) | | The leader crosses it. |
| Margin column | 340 (`MARGIN_W`) | `--paper` | Marginalia. No panel background, no divider. |
| Status bar | 28 high | `--paper`, top hairline | Mono 11, `--ink-3`. Left: path, saved. Right: reader state, words, format. |

248 + 64 + 620 + 52 + 340 = 1324. Below that width one side pane gives way (§10). In focus mode the sidebar goes and the margin collapses to a 40 px glyph gutter 28 px from the text.

**The Notes tree.** One rule for every row: the chevron's column at 8 + 16 per level (16 wide), then 8, then the name. A note, an empty folder and "Show 7 more" leave the column empty, so everything in one folder starts at one x, one step inside its folder. The open note always has its row: "Show 7 more" never covers it. On touch the column starts at 10 and is 18 wide; the step is the same 16. A main folder is `--ink` 600, a folder inside it `--ink` 500, a note `--ink-2` 400. The open note's row and the shown folder's row are marked alike: `--paper-3`, `--ink`, 650. A folder's number counts the notes under it at any depth; an empty folder says 0 and has no chevron. The number gives way to the row's buttons whenever they show: under the pointer, with the keys on the row, or with its menu open.

A click on a name goes there: a folder's page opens and the folder unfolds, and a second click changes nothing. Only the arrow folds (→ and ← from the keyboard), a main folder like any other, and what is folded stays so the next time.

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

Where the app draws the window's frame itself (Linux under GNOME, and on X11), the frame follows Zed's: corners of radius 10, a 1 px `--rule-2` edge, and a shadow in the pop shadow's ink, even around the window, in 10 px of room that is also the strip that resizes (`window_frame.rs`). The pop shadow's own drop and blur do not fit that room. A tiled side has none of it, nor has a maximised or full-screen window.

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

The blur numbers are CSS's. GPUI reads `blur_radius` as the Gaussian itself, twice as soft, so `design::shadow` hands it half, in one place; never write a shadow's numbers anywhere else.

Only transient layers cast the pop shadow (the window's own frame on Linux takes its ink, above). The scrim is a flat tint. The inherited component library has a five-step ladder (`design::shadow`); see the discrepancies.

---

## 6. Iconography

- **Set.** Lucide, pinned at `lucide-static` 0.544.0 (ISC), drawn at 0.83 geometry scale in a 24 × 24 viewBox (see [docs/architecture/ICONS.md](docs/architecture/ICONS.md) for the pin, the scale wrap and the per-file inventory). If Lucide has no fitting icon, draw one to the same rules and mark it as project artwork in a comment on the first line of the SVG. Update `THIRD_PARTY.md` when adding or removing icons. `cargo xtask guard no-nucleo` fails if an asset again derives from the retired commercial set.
- **Stroke.** 2 on the 24 grid before the 0.83 scale (effective 1.66), round caps and joins, no fill, `stroke="currentColor"`. Monochrome. Icons take the text colour, normally `--ink-3` and `--ink-2` when they lead a label. Project drawings redrawn to the same rules keep effective stroke 1.66 (18-grid sources: stroke 1.5 at scale 1.107; 16-grid sources: 1.333 at scale 1.245).
- **Grid.** 24 × 24 viewBox with the drawing wrapped at 0.83 geometry scale (`translate(12 12) scale(0.83) translate(-12 -12)`), so span (~69%) and stroke match alongside project drawings. Rules for matching drawings are in [ICONS.md](docs/architecture/ICONS.md).
- **Sizes.** 16 in chrome and menus. 14 inside a 20 px glyph tile. 18 for the block handle and palette search. 12 in the smallest tiles. On touch: 18 to 20, and 16 inside a 26 px tile.
- **Project-drawn icons** (in `apps/delu-pad/assets/icons/`):
  - Kind glyphs: `kind-counterpoint` (opposing arrows), `diamond` (steelman), `kind-fallacy` (wave), `kind-assumption` (dashed circle), `kind-contradiction` (not-equal). `circle-question` serves questions, evidence gaps and ambiguity.
  - Shell: `delu-mark` (Delu, the one-colour dreaming pad: shut eyes, a round mouth, the turned corner), `pin-tack`, `today`, `inbox`, `dl-search`, `dl-chev-d`, `dl-chev-r`, `dl-plus`, `dl-check`, `dl-reply`, `delu-grip`, `delu-key`, `marker`, `note-bubble`, `link-chain`, `sliders`, `panel-left`, `dots`.
- The Delu mark (the kit's one-colour symbol: the dog-ear pad with shut eyes and a round mouth) is the reader's only mark. Do not use sparkles, wands, robots or chat bubbles for the AI. Wherever Delu is an agent or a character it is this one colour, tinted with the ink of the text beside it; the colour logo is for the app's identity only (app icon, About, the library tile). When something Delu tried went wrong its mouth is a soft wave (`delu-mark-error`, the kit's worried face): still ink, never red, and only for Delu's own failures (design/motion.md §5, "Worried").
- Slash-menu tiles show letters and symbols ("T", "H1", "•", "!", "{ }") in sans 11/700 inside a 24 × 22 bordered tile, not icons.
- An icon never stands alone as the only way to reach an action. Give it a tooltip with its shortcut, and a palette entry.

---

## 7. Components

Build with `crate::design` components (`Button`, `Popover`, `MenuItem`, `Field`, `Switch`, `Dialog`, `Toast`, `Kbd` …). Express state with `selected`, `disabled`, `destructive`. Do not restyle hover by hand. The components are in `apps/delu-pad/src/design/`. The values below are the Delu look from the mockups; where the library differs, see the discrepancies.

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
| Link (`Button::link`) | Text only, underlined, flush with the text around it | "Undo" beside "Dismissed" |

Sizes: 28 in bars, 26 in note actions, 24 in dense strips, 44 on touch (48 in the dock and sheet).

- Do: one primary per surface. Show the key cap when a hardware keyboard is present.
- Don't: make a second pear button. Don't use colour fills for emphasis. Don't use a destructive red button where "Dismiss" with undo would do.

### Key caps

Anatomy: mono 500 10.5/1, padding 3 5, radius 4, 1 px `--rule-2` border, `--ink-3` text on `--paper`. On a primary button: transparent fill, `--ink-3` border, `--paper-3` text. On the pear button: `--hl-ink` border and text.

Modifiers stand in the Mac's order everywhere, menus, tooltips and caps alike: ⌃ ⌥ ⇧ ⌘, then the key ("⇧⌘G"). Elsewhere Ctrl, Alt, Shift, then the key.

- Do: put one on every palette command and every note action.
- Don't: show them on touch until a physical key is pressed (§10).

### Chips

| Chip | Anatomy | States |
|---|---|---|
| Frontmatter ("draft", "#cities") | Mono 11.5, `--ink-2`, pill, 1 px `--rule`, padding 2 7 | Static |
| Wikilink | In the prose face and size, `--paper-3` fill, radius 4, padding 1 5 | Hover as a link; long press on touch |
| Relation filter (graph) | 24 high pill, `--paper-3`, 12/550, carries a sample of its line. One set with the Connections list: first the three homes, Links, Similar and Tensions, which are the list's chips; then the kinds within them, Agrees, Expands on, Same question, Cites and (only once it counts something) Tags | Off: `--paper` with `--rule-2` outline, `--ink-3`, sample faded. Unavailable: `--rule` outline, `--ink-4`. |
| Count pill (phone) | 36 high pill, `--paper-3`, Delu mark + number, 14/650 | Text changes to "reading ¶6" while working |
| Focus chip | 36 high pill, 1 px `--rule-2`, "Focus ×" | Exit by tap |

**Other main folders.** The Graph is one main folder's. A note of another that is linked directly to or from it is a dot like any note, with its title, that link and nothing else: no similar topic, question or tension. Its side panel and its cards name its folder under the title (`Work/Trips`, mono 11), and count no words, since it is not read. It is in none of this folder's folder filters, its card offers no change, and opening it switches folders as Linked here does.

**One home per connection**, the same in the list and in the Graph, so the three homes add up to everything:
1. **Tensions** if the notes disagree, linked or not.
2. else **Links** if the person linked the two notes or set the relation by hand.
3. else **Similar**, also for what Delu found, which keeps its word (Agrees, Expands on).

A kind switched off hides its lines in whichever home they are; kind counts are no part of the sum.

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
| Deleted (your comment, or a Detached entry) | The same line as Dismissed, reading "Deleted · Undo": where the card or entry was, in the margin, the phone sheet or the in-flow card. Undo brings it back whole, replies and half-typed reply included. It is final after the 8 s, on leaving the note for any page (folder, list, Graph, Settings, Trash) or on quitting. After a crash or a closed tab inside the 8 s your comment is back. Every window on the note shows the line. |
| Pinned | Pin icon in the kind row. Survives focus mode as a glyph. |
| Stale / detached | Grey, labelled "text changed". Listed under "Detached (n)" with "Re-attach to selection" and "Delete". Never silently deleted. |

- Do: keep the reader's words in sans and quotes in serif. Keep one note per paragraph and three per read.
- Don't: box closed notes. Don't add an "Apply" or "Rewrite" action. Don't add counts, badges or severity colours. Don't open more than one card.

### Highlights and own notes

- **Highlight**: `--hl-mark` fill behind the text, radius 3, about 1.18 × the font size tall. No blend mode. Text keeps its colour.
- **Own note**: pear tile, "You" in ink 650, "on your highlight" in `--ink-3`, then the words in serif italic. Open: "you · 2 min ago" in mono, with Edit (E) and Delete (D). Editing shows "Enter saves · Esc cancels". An empty note is discarded and the highlight stays.
- **Selection**: neutral `--sel`. Never pear, because pear means "already highlighted".
- Do: let the highlight key toggle. Don't: let the AI create a fill, ever.

### Palette

Anatomy: 680 wide (640 on tablet portrait), 132 from the top on desktop (72 on tablets), `--raised`, 1 px `--rule-2`, radius 14, pop shadow, over the flat scrim.

- Input row: 54 high, search icon 18, text 18/500, placeholder `--ink-3`.
- Section label: 12/600 `--ink-3` ("Commands", "Notes").
- Row: min 40 high, radius 6, icon 24 column, title, sub-label 12.5 `--ink-3`, right-aligned key caps or date. Matched letters are 750 on `--hl-mark`. Body snippets are serif 15.5.
- Footer: `--paper-2`, 12 `--ink-3`: "↑ ↓ move", "↵ run", "> commands", "# tags", "esc close". Enter on a note or a folder says "↵ open". With this foot there are no prefix chips; on a phone and a tablet with no keys the chips stand instead.
- States: selected row `--paper-3`. A command that sets a choice ticks the current one: the schedule commands ("Read after each paragraph", "Read every 5 minutes", "Read only when I ask") show the check at the right in place of the key caps. Empty: "Nothing matches. Try fewer letters.", or after ">" No command called “folder”.
- On a folder's page the commands for a note or a folder (Rename, Delete, Duplicate, Move to folder, Copy path) act on that folder.
- Do: show the shortcut on every command. Don't: add tabs, avatars or a preview pane.

<a href="design/desktop-palette.png"><img src="design/desktop-palette.png" width="420" alt="Command palette"></a>

### Slash menu

Anatomy: 312 wide, `--raised`, 1 px `--rule-2`, radius 10, pop shadow, padding 6. Section labels "Basic", "Rich". Rows 32 high, radius 6: letter tile (24 × 22, 1 px `--rule`, radius 4), name 13.5, and on the right the Markdown it writes in mono 11.5 `--ink-3` (`#`, `- [ ]`, `> [!note]`). Footer on `--paper-2`: "The grey text is what lands in the file. Type it instead and skip the menu."

- States: selected `--paper-3`. Typing filters. Three shapes on touch (§10).
- Do: show the real file syntax. Don't: hide what a block saves as.

### Settings rows

- Page: sidebar becomes a 248 wide section list, as wide as the sidebar it replaces, so the page does not move, with 28 px rows. Its first row is the way out, named after the place you came from (§10b). Page heading 28/750. Intro 14.5 `--ink-2`, max 64 characters. Two columns (300 + rest, gap 48) on the Delu AI page; the table below has the other page shapes.
- Section label: 12.5/650 `--ink-3`, 8 below.
- Option row: label 13 ink, hint 12 `--ink-3`, control at the end of the row and centred on it. A hint of a few words sits beside the label and the row is min 30 high. A hint that is a sentence sits under the label and the row is min 44 high, padding 7 0. On touch every row is at least 48 and the hint is always under. Rows in a group are separated by a `--rule` hairline.
- Provider row: 28 tile with a letter, name 13.5/650, status 12 `--ink-3`, state on the right ("Connected" is a 13 px check icon and ink text; "Add key" is `--ink-3`). Selected: `--paper-3` row and an ink tile.
- Input: 34 high, `--rule-3` border, `--raised`, mono 12.5 for keys and paths. Help line 12.5 `--ink-3` under it.
- Segmented control: `--paper-2` track, 1 px `--rule-2`, radius 6, padding 2. Segments 30 high, 12.5/550. Selected: `--raised`, 650, note shadow.
- Stepper: bordered `--rule-3`, mono 12.5, 28 × 26 keys.
- Kind rows show a sample: the label, then "underlined like this" in serif with that kind's underline.
- A privacy line with a lock icon sits under the provider list and names where the key lives.
- Do: put cost-related settings beside the key. The Delu AI page is two tiers (maintainer, ux-simplify slice 10; connect choices, easiest first — ChatGPT, OpenAI, Anthropic, Google, OpenRouter, OpenCode Zen, OpenCode Go, On this computer; the web build lists only OpenAI and Anthropic — and the "More" disclosure renamed 13 Dec 2026): connect choices, key or sign-in, model where a choice exists, when it reads, today's spend and the one privacy line first; kinds, caps and battery, the daily-cap stepper and the full privacy block behind one More disclosure, closed by default. Don't: add a second disclosure, or hide anything else behind it.

<a href="design/settings.png"><img src="design/settings.png" width="420" alt="Delu AI settings"></a>

**Every settings page is flat rows** (decided 4 Dec 2026, audit 30). No page puts a group of rows in a card or a box. The page is `--paper`, a hairline is the only divider, and every page opens with the 28/750 heading and one line of intro. Frames: [settings-general](design/settings-general.png), [settings-editor](design/settings-editor.png), [settings-appearance](design/settings-appearance.png). They show the page pane, 964 × 776; the section column and the top bar are in `settings.png`.

| Page shape | Columns | Pages |
|---|---|---|
| One list of rows | One column, 620 wide (the page measure), from the page's left padding. Not centred, so the heading stays put from page to page | General (its Editing and Vault-and-files groups included), Shortcuts, About (the section column's footer row, not a page) |
| A list and its detail | 300 + rest, gap 48 | Delu AI |
| Rows and a preview | 460 + rest, gap 48. The sample page stays in view while the rows scroll | Appearance |
| More rows than one screen holds | Two columns of rows (560 + 470, gap 56 in Connections and graph) | Connections and graph, Voice |

- Group: the section label, a hairline, then the rows. 26 between groups. A group may go without a label (the first group of Appearance); it keeps its hairline.
- Controls in a row: a switch; a segmented control as wide as its labels (segments 26 high, padding 0 10); a select, drawn as the default button with a chevron-down and as wide as its value; one or two default buttons. A full-width field is for long or mono values only: a key, a model name, a path.
- The control is 16 from the text and never further right than the column. A row does not stretch to the window's edge.
- The sample page on Appearance is the one framed surface in Settings: `--paper`, 1 px `--rule-2`, radius 10, with a mono 11 line under it naming the theme and the size. It is a picture of a page (the Getting started guide, a document in the library), not a group of rows.
- A control that does not fit beside its name (a segmented control on a phone, a shortcut's keys or the search field at large text) drops under it and starts at the name's left edge.
- Don't: draw a `--raised` card around a group, centre the column in the window, or put the intro inside a box.

<a href="design/settings-general.png"><img src="design/settings-general.png" width="420" alt="General: one column of flat rows"></a>
<a href="design/settings-appearance.png"><img src="design/settings-appearance.png" width="420" alt="Appearance: rows on the left, the sample page on the right"></a>

**Leaving Settings** (decided 4 Dec 2026, audit 35; amended 5 Dec 2026; simplified 14 Dec 2026, maintainer). One control, one step: a labelled "Back to note" ("Back" when Settings was opened from any other page) with a chevron at the top left of the settings page bar (tooltip "Back to *the note's title* (Esc)"), on every layout. There is no title-bar ✕ (it reads as closing the window) and no "Done" button. The section column's old first-row exit is gone; the header control replaces it, including on the tablet portrait pages popup, which carries no exit row of its own. On a phone the exit lives on the page-list bar; a page's "‹ Settings" chevron alone goes from a page to the page list, and Esc steps page → list → note, one layer per press (desktop Esc leaves in one press). The control leaves through the same history step as Back, ⌘W and Esc. It is designed with navigation (§10b, frames in `design/navigation/`). "esc back to writing" stays retired: the close says where it goes, not which mode it leaves.

### Switches

Anatomy: pill track 30 × 18 with a 14 px thumb (44 × 26 with a 22 px thumb on touch).

| State | Track | Thumb |
|---|---|---|
| Off | `--rule-3` | `--raised` |
| On | `--ink` | `--paper` |
| Locked on | `--ink-3`, with "always on" beside it | `--paper` |

Do: use for a setting that applies at once. Don't: use pear or green for "on".

### Sheets (compact)

Anatomy: `--raised`, top border `--rule-2`, top radius 22, pop shadow, padding 8 18, bottom safe-area inset added. Grab handle 36 × 5 in `--rule-2`. Glyph tabs (40 × 36, radius 10; inactive ones outlined) with "3 of 4" in mono. Then heading 15.5/700 in kind ink, body 15.5, thread, reply field (pill, `--rule-3`), and a four-column action row 48 high, which ends the sheet.

States: content height (at most 60 % of the viewport), full height (when replying; the anchored sentence is pinned as the first line). The close button, Back or Esc shuts it.

Do: keep the sentence visible above the sheet. Don't: use a sheet on tablets; it hides the paragraph it is about.

**Modal or not.** A sheet with a scrim is modal: what it covers is out of reach. The Connections sheet (on a phone, and in any window too narrow for its column) has no scrim and is not modal: the note above it stays in use, and a screen reader is told a dialog that is not modal and still reads the whole note.

### Banners

A banner is a single strip at the top of the surface it concerns, not a floating box. Anatomy (Graph notice): 36 high, `--paper-2`, bottom hairline, 12.5 `--ink-2` text, one 24 px button, a close "×" at the right. Example: "Similar notes and same questions need earlier-note search (30 MB, on this device). [Turn on]".

- States: shown once, dismissible, never returns after dismissal unless the state changes.
- Use for: a missing capability, a sync conflict ("Notes to look at"), layout paused on battery.
- Don't: stack banners. Don't colour them. Don't use them for reader notes.
- One banner over a note, highest first: the version history bar, "Not syncing" (phone only; a desktop says it in the status bar), a note in the old format, the permission to read, skipped folders.
- "Not syncing" departs from the rules above on purpose: it has no close button and it stays, through restarts, until syncing works again or the person turns Delu Sync off. A dismissed notice would let someone write for days with nothing synced. It never pushes the text down while the person types: it comes on opening a note, on return to the app, or after a 1.5 s pause.

### Toasts

Toasts are for the result of the user's own action, and mostly for undo: "Moved · Undo", "Dismissed · Undo" (8 s). The `design::Toast` component (356 wide, icon + title + optional description and action) is available.

The card menu's message is the reference: `--raised`, 1 px `--rule-2`, radius 10, pop shadow, 44 high, bottom centre of the editor (above the dock on phones). Check icon, "Marked as agreeing", an "Undo" button with no key name. 8 seconds.

After a move or a delete it says what went where, by name for one thing and by number for more: Moved “Untitled” to Essays, Moved “Ideas” and 59 notes to Trash. When a folder already had a note of that name it adds the new one: as “Beta (2)”. It comes once the files have moved, never before. When more than one note went to the Trash it stays 10 seconds.

A toast belongs to the page it came from. When Settings opens, or changes its page, a toast without a button goes; one with Undo stays its time. The open palette lies over toasts: they are under its dimmed layer.

- Do: one line, one action, plain words.
- Don't: toast when the reader finishes, when a note arrives, or on save. The status bar already says "saved".

### Empty states

Anatomy: centred block 360 wide at about 44 % height. A 44 px `--paper-3` tile (radius 10) with a 22 px icon, heading 19/700 with -0.02 em, body 14/1.5 `--ink-2`, at most one default button. Example: "Nothing to draw yet. Write a few notes and link them together. In a note, type @ or [[ and pick one to link to. The graph fills in as you go."

Small empties are a single line in 12 `--ink-3`: "Nothing here yet".

- Do: say what is true and what to do next.
- Don't: show sample content. None of it would be the user's. No illustrations, no mascots.

Task empties (an empty folder or library) follow this anatomy with one primary button; the Trash keeps its picture of a bin, in greys only, the one picture in the app.

### Getting started

Anatomy: a `--raised` card (1 px `--rule-2` border, pop shadow, radius 14) at most 720 wide on desktop (640 at medium widths), a bottom sheet with top radius 22 on a phone; centred over a flat scrim, clear of the top bar and status strip. Inside: a mono 11 `--ink-3` "n of 4" eyebrow, the title at 30/750, one line of 16 in `--ink-2`, the screen's live sample preview, then progress dots, Skip (ghost, advances; finishes on the last screen), Back (outline, absent on screen 1) and Begin / Continue / Start writing (primary, autofocus). Controls are 36 with a pointer, 44 on touch, 48 on a phone. Screen 4 reuses Settings' segmented controls, switch, and bundled theme thumbs; every pick writes its Settings preference at once. Motion: the Getting started row of design/motion.md (arrival over `--dur-long` on first run, `--dur-exit` leaving; reduced motion draws it at rest). Layer priority 11, under the consent sheet's 21 (over the toasts' 20); hidden under consent, never dismissed. No new primitive and no gallery page: a composition of the design buttons and controls. Code: `getting_started.rs`. Mockup: [design/mockup-getting-started.html](design/mockup-getting-started.html).

### What's new

After an update, a card at the foot of the sidebar, under the notes list and above the footer: the title "What's new", "See all", a close button, then the bold sentences of the first two entries in that version's release notes, two lines each at most. A raised card with no pear; "See all" is small enough that the title leads (24 high beside the pointer, 44 on touch). In a window under 640 high, or with system text at 150 % or more, the title row stands alone.

- It stays, over restarts, until it is opened or closed. A newer version replaces it. A first install shows none.
- It never takes the keys, is not announced, and Esc leaves it. Tab reaches "See all" then Close after the notes. A window with no sidebar, or with it hidden, has none.
- "See all" opens the sheet: the newest five versions, newest first, in a 640 × 640 dialog, a tall bottom sheet on a phone (over the drawer when opened from it, so closing returns to the drawer). Settings › About has a "What's new" row with a "Show" button, and the command panel lists it.
- One card in that place. Highest first: something about the writer's own files, an update waiting for a restart, this card.

Mockup: [design/mockup-whats-new.html](design/mockup-whats-new.html). Code: `changelog.rs`.

### The item menu

One menu for a note, a folder and a main folder, the same wherever it opens: a sidebar row, a card, a list row, a page's header, a right-click, a long press. Code: `item_menu.rs`, the one list. A place leaves out what cannot apply; it never adds, renames or moves a row.

Order, a line between the groups: (New note, New folder, only where no "+" is beside it) · Rename, Move to…, Pin, Duplicate · Connections (notes only), Open in new window · Show in Finder, Copy path · Download, Convert · Delete. A main folder ends in "Remove from sidebar", which touches no file and is not red. With Option held, "Copy path" becomes "Copy relative path".

- Delete is always last, after a line, in the delete colour, its icon too; the editor's "…" does the same.
- "…" ends a row that opens a dialog. No two rows share an icon. Sentence case.
- The menu opens under its button, and above only when there is no room below.

### Folder and note cards

A folder's card is flat: a `--paper-2` back with a tab, a `--raised` front, radius 14, and the same hairline as a note's card; no gradient, glow or resting shadow. Its newest note, on `--paper` like a note's card, peeps out behind the front with its title and first words, only as many whole lines as the front leaves clear at rest. Under the pointer the front sinks a little; the note stays, so "+" and "…" never cover its title. The name is 15/600, two lines before it is cut. The foot is mono 11 `--ink-3`: how many notes are inside at any depth (the sidebar's number; "Empty" for none) and when one last changed.

Every card is 6:5, wide rather than tall, and never lower than 196 (more with the system's larger text), so a narrow card has as many lines (owner, 25 Dec 2026; it replaces the 5:6 of 27 Nov). A phone has two across, 16 apart.

A note's card shows words that can be read, not a small picture of the page:

- The title is 14/20 bold, two lines at most, 24 clear of the "…". A heading that says the title again is left out.
- The words are the note's own typeface at 15/20 `--ink-2`, paragraphs 6 apart; links and bold are plain words. A heading is 13/20 600 `--ink` and is never the last line.
- A list keeps its 4 px dots, its numbers and its tick boxes (13, radius 4, `--rule-3`; done is filled `--ink`, its words `--ink-3`).
- The words end on a whole line, after a whole word, with "…". Right-to-left words stand at the right, with their dot or box.
- A table shows its first four columns, 11.5 with hairlines, and only where a row fits under its head.
- The note's first picture stands at the foot, 72 high across the card, radius 6, without its caption. A folder's card does not show it.
- The air at the edges is 18, and 14 on a card under 200 wide.

A note's card has when it last changed at its foot, in the same mono 11 `--ink-3`. At its right stands how many of Delu's comments on the note are open: the Delu mark (13) and the number, 12/650 `--ink`, in a `--paper-3` pill 22 high that adds no height to the foot. Your own comments, and those you answered or dismissed, do not count; at zero, or before they are counted, there is nothing. Pressing it opens the note, as the rest of the card does. A folder's card has no number. With no words it says "Empty" in `--ink-3` where they would be. The card in your hand during a drag shows its name.

Every card has its "…" at the top right, 8 from the edges on a note's card, 8 under the tab's line on a folder's. It is always drawn, `--ink-4` at rest and `--ink` under the pointer. Only the folder's "+" waits for the pointer; on touch it is not there. On touch the "…" takes 48 and long press opens the same menu.

Folder and note cards have the same corners (14) and the same width. A chosen card is filled `--paper-3` inside a 2 px `--ink` ring, its tick 12 from the top and the left. With nothing chosen the bar says "Choose notes", then "3 selected".

**As a list.** The rows of Today and Inbox: 40 high (44 on a tablet, 48 on a phone), the name in 13.5, one date in mono 11, hairlines between, 880 at most. The date is the one the page is sorted by ("Edited", "Created" or "Opened"). A chosen row is filled `--paper-3`.

**Files dragged in from outside.** One flat dashed line around the page and the tray; nothing glows or pulses.

### The Trash

A page like Today: the heading, one line ("Notes you delete wait here for 30 days. Restore one and it goes back where it was."), and three columns: Note, Was in, Goes in ("27 days"). Under the pointer a row shows Restore beside its "…". The bar has "Delete after 30 days", a menu, and "Empty Trash" (`design/navigation/desktop-trash.png`).

### A note without a title

A list calls it by its first words, in `--ink-3`. With no words either it is "Untitled" in `--ink-3`, and in the sidebar the time of its last edit stands at the right, in mono 11, where a folder has its number. On its card, over its own words, it is "Untitled". This is what is shown, never the file: its name stays.

### A new note

New note opens an empty page with the keys in its title. It has no file and no row until its first letter; left empty it is gone, with nothing in the Trash. The top bar names the folder it goes into. The page is laid out as the made note will be, with the room for the line under the title, so the first letter moves nothing. New note again on an empty page stays on that page. If the file cannot be made the words stay on the page and the app says so. A quick note is the exception: its name is written in, so its file is made at once.

### Moving

The dialog's title says what goes: Move “Untitled” to, or Move 3 notes to. Below are a search field and the main folders' trees, drawn as in the sidebar. The folder the notes are in says "now here" in mono 11 and cannot be picked. The button is "Move".

### Other inherited components

Dialogs, fields, checkboxes, radios, sliders, tooltips and menus come from `crate::design` and are defined in `apps/delu-pad/src/design/`. They already draw in Delu colours. Add any new component to the gallery panel (`apps/delu-pad/src/gallery/`, `scripts/components.sh`).

---

## 8. Margin and annotation language

**The underline is the constant.** It is in the text at every size, so the reader's presence never depends on a panel being open.

**Underline styles** (code: `delu_reader::kinds` and the paint pass in [marks.rs](apps/delu-pad/src/delu_reader/marks.rs))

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
- New underlines are drawn along their words over 240 ms, once (a 160 ms fade with reduced motion).
- In focus mode all underlines hide except pinned ones.

**The glyph gutter.** Where there is no room for words, each note is one glyph tile at the top of its block.

| Where | Gutter width | Tile | Hit area |
|---|---|---|---|
| Focus mode (desktop) | 40, 28 from the text | 20 | pointer |
| Tablet, and expanded with the library pinned | 44 | 26, radius 8 | 48 |
| Phone | 32 | 26, radius 8 | 48 |

The selected tile gets a 1.5 px outline in its line colour. Your own notes show the plain pear tile. Several notes on one block stack 6 px apart.

**Card placement and stacking** (code: [margin.rs](apps/delu-pad/src/delu_reader/margin.rs), [layout.rs](apps/delu-pad/src/delu_reader/layout.rs))

- A note sits level with the top of the block that holds its anchor. The middle of the kind row lines up with the first text line.
- Notes never overlap. When two collide, the later one is pushed down, keeping 19 px between them. A far note is never pulled up to fill a gap.
- The open note stays level with its paragraph. Notes above it give way upward, notes below move down. Neighbours move at once, with no animation.
- A contradiction sits 9 px higher than other kinds, as in the mockup.
- The leader is a 2 px horizontal line in the kind's line colour, from the text column to the open card. For your own notes it is `--hl-edge`.
- In the flow (medium), the card is a row under the block, across text and gutter, with a vertical 2 px leader from the glyph.
- Detached notes sit in a `--well` box at the foot of the margin. On a phone they are the comments sheet's last group, inside the sheet; the count pill carries their number ("4 comments · 1 detached").
- Anchors are stored as block id plus a text-quote selector, so notes survive edits elsewhere.

---

## 9. Motion

Motion is where a lot of the fun lives. It is short, it starts from something that happened, and it never loops. The full system (tokens, every surface, Delu's moments) is [design/motion.md](design/motion.md). Feel it in [design/mockup-motion.html](design/mockup-motion.html). Code: `design::motion` ([apps/delu-pad/src/design/motion.rs](apps/delu-pad/src/design/motion.rs)).

| Token | Value | Use |
|---|---|---|
| `--dur-micro` | 90 ms | Press, hover colour |
| `--dur-exit` | 120 ms | Anything leaving, on `--ease-in` `cubic-bezier(0.7, 0, 0.84, 0)` |
| `--dur-short` | 160 ms | Menus, switches, the selection bar, a graph camera move, on `--ease-out` `cubic-bezier(0.16, 1, 0.3, 1)` |
| `--dur-medium` | 240 ms | A card opening, the palette, a sheet, the drawer, a toast, an underline being drawn |
| `--dur-long` | 400 ms | Focus mode, the theme blink, first run |
| `--dur-beat`, `--dur-peek` | 560 ms, 1100 ms | One Delu moment |
| `--dur-settle` | 1.5 s at most | Graph layout, only on first open after a large change; the nodes spring 520 ms into their places, then it stops for good |
| `--stagger` | 45 ms, six steps | Rows of one list arriving (palette, slash menu) |
| `--spring-soft` | 1 % overshoot | Landing after a drag |
| `--spring-pop` | about 9 % overshoot | Small marks arriving: pin, tick, toast, switch thumb |
| `--spring-hop` | about 23 % overshoot | Delu and the pear button only |
| `--shift-s`, `-m`, `-l` | 4, 8, 16 px | How far an arriving thing travels |

Rules:

- **Input first.** State changes at once and motion plays on top. Typing, the caret, selection and focus rings never animate, and a click on something still arriving works.
- **Finite and triggered.** Every animation is one shot, started by a user action or an app event. No loops, spinners, shimmer or pulses. In GPUI a running animation requests frames, so when the last one ends the app must be asking for none: idle CPU is 0 %. The only periodic repaint is the caret blink, and it stops after a few idle seconds and when the window is inactive.
- **Opacity plus one axis.** A surface fades and moves along the axis it came from: a card out of the margin, a sheet from the bottom edge, a menu from its button. An underline is drawn along its words. One exception: in the Graph, the target note's card follows the zoom; the hand drives it and nothing plays by itself, and leaving a note entered that way — Back, Esc or the Back swipe — plays the growth in reverse to the camera before the zoom, cutting at once at Motion Off ([motion.md](design/motion.md) §4 "Graph", maintainer decision 12 Dec 2026).
- **Bounce is for small things.** Panels, pages and text never overshoot. The text column's width and wrap never animate per frame: when the sidebar's room opens or closes, the page keeps its width and glides by a prepaint x offset, and the room is laid out once, when the move lands (motion v2 §2.3). An opening note still pushes neighbours at once, and the in-flow card appears at full height.
- **Delu has character.** The pad in the sidebar peeks at a new note, hops on "Check me", nods at "Fair point", looks sheepish at "Dismiss", perks up at "Argue back" and naps in focus mode. Every moment answers something the writer did, is rate-limited, and is dropped while they type ([motion.md §5](design/motion.md)). When voice ships (§11b), it listens in the voice surfaces too: perked up while you speak, one hop when you file.
- Working state is a text change: "reading ¶6", "Indexing your notes on this device · 140/412" (updated at most once a second). Timed things (the 8 s undo) are one scheduled callback, not a countdown that repaints.
- **Three levels.** Settings › Motion is Off, Gentle or Playful, and the OS reduced-motion setting always means Off. Off is the static end state: nothing fades, travels or asks for a frame. Gentle is short ease-outs with at most an 8 px nudge, no springs, no stagger and no Delu moments. Playful plays everything: springs with a little overshoot, staggered entrances, Delu's reactions. At every level finger-following stays, and the Graph appears settled at Off and Gentle.
- **On by default.** New GPU UI ideas ship on, in every build. Playful is the default level, and paragraph fog, the document outline and typewriter mode default on. Settings › Motion Off, the OS reduced-motion setting and each idea's own switch still turn it off, and a stored choice wins over the default.
- **A note that fits.** Typewriter mode still centres the line being typed; on reopening, a note that fits on screen whole opens at its top, whatever place was remembered. A longer one opens where it was left.
- Haptics: one light tick on block lift where the platform offers it. Never required.

---

## 10. Responsive and touch

Two independent things decide the layout ([design-notes §11](design/design-notes.md)):

- **Width class** decides panes and where the margin goes. Code: `delu_mobile::Layout` in [size_class.rs](apps/delu-pad/src/delu_mobile/size_class.rs), with 20 px of hysteresis.
- **Input mode** (touch, pointer, hardware keyboard) decides target sizes, hover and shortcut hints. Code: `delu_mobile::InputMode`. A landscape tablet is wide and touch at once, so touch metrics never follow width.

| Class | Width | Panes | Library | Margin | A note opens as |
|---|---|---|---|---|---|
| Compact | under 600 | 1 | Its own screen | 32 px glyph gutter | Bottom sheet |
| Medium | 600 to 999 | 1 | 320 px drawer over a flat scrim; with a mouse or trackpad its rows drag into folders, and it stays open for the drag and after the drop (a finger gets the row's menu) | 44 px glyph gutter | Card in the flow |
| Expanded | 1000 to 1323 | Editor + one side pane | Pinned 280, or closed | 280 to 340 column when the library is closed; gutter when pinned | Margin card or in-flow card |
| Wide | 1324 and up | 3 | Pinned 248 | 340 column | Margin card |

A window shorter than 500 px keeps its width class but hides the dock and status strip.
While an on-screen keyboard is up in such a window, the title bar hides too and returns when the keyboard closes, so the whole line being typed stays in view.
The keyboard toolbar (48) gives way as well where it would leave less than two lines of text, the caret's among them (a phone on its side); the page then keeps the line above the caret in view.

**Maintainer's change (6 Dec 2026).** The code now uses two thresholds, 600 and 1000, and three
classes: the phone, a window where the sidebar overlays the page, and a window where it docks.
1324 is no longer a class: the margin is a column when the page pane measures at least 1028 px
(56 + 48 + 540 + 32 + 280 + 72), the gutter otherwise, which keeps the visual result of the
table below. Type and target sizes come from the input mode, not the width, as §11.12 of the
notes already asked: a mouse has one type at 820, 1100 and 1440, and a finger has one type at
820 and 1180. The table's tablet and desktop sizes are therefore unchanged per device; only
the width-driven jump between them is gone.
With a mouse, a Wide or Full page takes the column's room (comments fold to the gutter) unless the text beside the column would still be wider than the theme's Default.
Only settings and window width decide this, never whether a comment exists, so the text does not move when one is added.

**What changes at each size**

| | Phone 390 | Tablet portrait 820 | Tablet landscape 1180 |
|---|---|---|---|
| Columns | handle 32, text 326, glyphs 32 | text 620 centred, glyphs 44 | text 620, gap 44, margin 340 |
| Top bar | 48: library drawer button, Back chevron when history holds a place (name in its tooltip and accessible label), folder title (gives way first, ellipsis), reader count pill (36 drawn, 48 hit; only while the dock is away), Links slot (always in place), More | 56: sidebar, Back and Forward, title, reader status (its counter alone in portrait), Check me, more | Same, plus folder crumb |
| Bottom | Dock: search, notes pill, Check me (48 controls) | Status strip 28 | Status strip 28 |
| Prose | 17.5 / 1.52 | 19 / 1.55 | 19 / 1.55 |
| H2, title | 21, 29 | 23, 34 | 23, 34 |
| UI text | 15 to 15.5 | 14.5 | 14.5 |
| Note text | 15.5 in the sheet | 15.5 in the card | 14 in the margin |
| Palette | Full screen | Centred, 640 | Centred, 680, with key hints |
| Settings | Pushed screens, providers as a 2-column grid | Two columns | Section list + two columns |

The full mapping of every desktop element is in [design-notes §11.3](design/design-notes.md). Nothing is removed on small screens. Features only move.

**Touch metrics**

- Hit area at least 48 × 48, with 8 between neighbours. Drawn size is usually 44.
- Small marks keep their size and get a large hit area: gutter glyph 26 drawn / 48 hit; to-do box 22 / 44 × 48; selection handle 14 px knob on a 2 px stem / 44; block handle 20 px icon / 44 high; fold arrow 16 drawn / 44 high and gutter-wide, up to 44.
- **Folding by touch.** No pointer brings the fold arrow, so it stands beside the heading or list item that holds the cursor, while something is under it, and beside every folded one. Same drawing, same place, same press as with a mouse; its target runs from the arrow to the page's edge and never over the text.
- Rows: 48 on the phone, 44 on tablets, 52 to 60 with two lines. Switches 44 × 26. Stepper keys 44.
- Touch density applies whenever the primary pointer is coarse, at every width.
- Hover is never the only way in.

**Gestures.** Every gesture has a visible control that does the same thing. No edge swipes. Long press is 500 ms with 8 px slop. Pinch is used only on the Graph canvas and the local graph. Full table: [design-notes §11.6](design/design-notes.md).

**Selection by touch.** The app draws its own selection (neutral `--sel`), two handles in the caret colour, and a selection bar (48 high, radius 14, pop shadow) 22 px above the selection. Order: **Highlight**, **Note**, Copy, Copy all, then the rest. Copy all copies the whole note in Copy's formats, identical to Copy with everything selected (a Markdown note's `# Title` line is its first block, so it rides along there too), and leaves the selection where it was. At 360 px wide the bar holds Copy all by showing Highlight's pear tile without its word; every target stays 48.

**Safe areas.** The app draws edge to edge. `--paper` (or `--paper-2` in the library) runs under the system bars. Controls and text stay inside the insets (system bars and cutout). Whatever ends at the bottom edge (dock, drawer foot, sheet, card, menu) keeps **8 between its lowest control and the bottom inset**: its own padding, or the inset plus 8 when that is more (8 with no inset, 32 over a 24 gesture bar, 56 over a 48 button bar). Fills still run to the edge, and a list scrolls its last row clear. A sideways drag (the history timeline) also starts outside the system's back-swipe strips; a tap may sit inside them. In landscape, side insets are added to the page padding. With the keyboard up, sheets and search stand on it. Rotation is a resize: the caret block, open note and scroll position are kept.

**Keyboard toolbar.** A 48 px toolbar sits on the on-screen keyboard while the note, a reply or your own note is being typed in. `--paper-2`, top hairline. It scrolls sideways; the right-hand group is fixed.

| Group | Keys |
|---|---|
| Block | Add block, turn into |
| Inline | Bold, italic, highlight (pear tile), wikilink, to-do |
| Structure | Un-nest, nest, move up, move down |
| History | Redo |
| Fixed, right | Undo, Check me, hide keyboard |

- Undo is pinned so it never scrolls away, dimmed while there is nothing to undo. Under 380 px every key draws 40 wide, so that add block, turn into, bold, italic and link are whole at 360.
- In a reply or your own note it drops to Undo and Redo at the left, Done and hide keyboard at the right: replies are plain text, so there are no format keys. Done saves your own note; in a reply it keeps the words as a draft and sends nothing.
- In the palette it becomes prefix chips: `>` commands, `#` tags, `@` link to a note, `/` blocks.
- With a hardware keyboard there is no toolbar. The first physical key press turns key-cap hints on.
- The caret stays at least 72 px above the toolbar. The dock and status strip hide while the keyboard is up, and the top bar has the reader count pill for that time (§10b).
- The slash menu takes the shape the space allows: popover at the caret (320 px free), list docked on the toolbar (226 high, 44 px rows), or one row of tiles (56 high).

---

## 10b. Navigation

Source: the mockup [design/mockup-navigation.html](design/mockup-navigation.html) with its "Try it" window, frames in [design/navigation/](design/navigation/), motion in [design/motion.md](design/motion.md) (§4 "Navigation"). This is built (native, web and Android back; a Graph entry carries its focus, camera, view and relation chips, so Back returns to the Graph as you left it). The mockup and its frames are made by [design/mockup-navigation.build.mjs](design/mockup-navigation.build.mjs): `node design/mockup-navigation.build.mjs --shots`.

Every window remembers where you have been. Two arrows step back and forward through it, and every way out of a page says where it goes.

<a href="design/navigation/desktop-note.png"><img src="design/navigation/desktop-note.png" width="560" alt="Desktop: Back and Forward at the left of the top bar, the tooltip naming the note Back returns to"></a>

**Top bar:** this frame predates §11b's voice design. Voice capture is planned and off in every build, so no frame shows a mic: at 1440 with the sidebar open the Links button stays beside Check me. The arrow pair, crumb and close are unchanged. When voice ships, `design/voice/desktop-entry.png` shows its right-hand controls (Speak beside Check me, the Connections pill giving way).

**Three rules.**

- **Arrows are history.** The bare pair, ← and →, steps through the places you have been. It never names a level.
- **A chevron has a name.** "‹ Parking reform", "‹ Settings", "Essays › Title". A chevron always sits beside the word it leads to. That is why the pair is not drawn as chevrons: beside the crumb's › they read as one more level.
- **Close is Back.** The exit row, Esc, ⌘W, the Back arrow, the mouse's back button and the system back are one step, to one place. There is no second idea of "closing" a page.

**No new colour and no new component.** An icon button, a sidebar row, a key cap, a menu, a tooltip, a toast. The icons are Lucide `arrow-left` and `arrow-right` (pinned 0.544.0, 0.83 scale) for the pair and `chevron-left` for a named exit; all three are already in `apps/delu-pad/assets/icons/`. This is chrome. It has no pear, no badge and no Delu moment.

**The pair.** Two ghost icon buttons, 28 × 28 (radius 6), 2 px apart, with an 18 px icon. The crumb starts 12 px after them.

| State | Look |
|---|---|
| Somewhere to go | `--ink-2`, no fill: the ghost icon button, the same as More |
| Hover | `--paper-3` fill, `--ink`. After 500 ms a tooltip names the place and the key: "Back to *Parking reform* ⌘[", "Forward to *Flat hunt — shortlist* ⌘]" |
| Pressed | 1 px down |
| Keyboard focus | The 2 px focus ring, offset 2. Back, then Forward, are the first two stops in the top bar |
| Nowhere to go | `--ink-4`, no fill, no press. The tooltip still says what the button is: "Back ⌘[" |
| Its list is open | The hover fill holds |

Both arrows are always drawn. A greyed arrow is not hidden, so the bar never shifts when you take a step. A fresh window has both greyed.

| Where | Placement |
|---|---|
| Sidebar shown | First in the top bar, 16 px from the sidebar's hairline |
| Sidebar hidden | After the window controls and the sidebar button |
| The Graph, Trash | Before the title. Both keep the library sidebar |
| Settings | Before "Settings › page" |
| Medium window, pointer | The 56 bar: after the drawer button, as 44 targets. The title alone |
| Tablet, touch | After the sidebar button, as 48 targets, with no hover and no tooltip. Portrait shows the title alone and folds the reader status to its counter; landscape keeps the folder |
| Phone | No Forward. Back is a visible 48 chevron after the sidebar button, only when history holds a place. See "Phone" below |
| Focus mode | Hidden with the rest of the bar. The keys still work |

**When the bar runs out of room** the folder leaves the crumb first, then the title is cut with an ellipsis. The pair and the right side never move and never shrink. Keep 16 px between the title and the reader status. At 1440 wide with the longest status line the bar is exactly full.

**The history list.** Right-click an arrow, or press and hold for 500 ms (the touch way). It is the ordinary menu: 320 wide (372 on touch), rows 32 high (44 on touch), hanging 8 px under its arrow. A label says which way it goes, "Back" or "Forward" (12/600 `--ink-3`). Up to twelve places, the nearest first. A row is the kind's icon in `--ink-3` (note, folder, Graph, Settings, Trash, Pinned), the title (13.5, cut with an ellipsis), and for a note its folder at the right in `--ink-3`. The nearest row is selected when the list opens, so Enter is the same as a plain Back.

<a href="design/navigation/desktop-history-menu.png"><img src="design/navigation/desktop-history-menu.png" width="420" alt="The history list under the Back arrow: eight places, the nearest first"></a>

**The settings exit.** Settings replaces the library sidebar with its own column, so the way out is the first row of that column, where the eye already is. "esc back to writing" no longer sits at the top right. Since 5 Dec 2026 an always-visible close is added at the right end of the bar on every layout (see below); the exit row stays as the named, in-column way out.

<a href="design/navigation/exit-states.png"><img src="design/navigation/exit-states.png" width="560" alt="The settings exit row in every state"></a>

- Anatomy: a 28 px row (radius 6), ChevronLeft 16 in `--ink-3`, the name in 13/600 `--ink`, an `esc` key cap at the right. The "Settings" label follows 14 px below, then the pages as before.
- The name is the place you go back to. A note is named by its title. A view is named as the sidebar names it: "Graph", "Trash", "Pinned", a folder's name. With nothing before, it says "Notes" and goes to the default page.
- About 18 characters fit beside the key cap. A longer title is cut with an ellipsis, and the tooltip carries all of it: "Back to *Stop making cities build parking* esc".
- States: hover is the row fill at 60 %, pressed is `--paper-3` and 1 px down, focus is the 2 px ring. It is the first stop in the column's tab order.
- On touch the row is 44 high and the key cap waits for a hardware key (§7 Key caps).

**One rule for every full-page view.** A view that replaces the sidebar puts its exit in the first row of the column that replaced it. At the right end of every bar, on every layout, sits its close: a 28 px ghost ✕ (44 on touch), tooltip "Back to *the place you came from* (Esc)". Settings, the Graph and Trash get it, so a view that replaces the note never traps you. A folder, Today, Inbox and Pinned are places in the library, not views over it: they have the pair and no ✕. A view that keeps the sidebar (the Graph, Trash) keeps the pair too; Esc, ⌘W, the close and a click on any note all leave it. In a full-page view Back is never greyed: with nothing before, it goes to the default page, as the exit row says.

**Settings on a tablet and a phone.** Landscape has the column, so it has the row. In portrait the sidebar button and the pair stay where they are in a note; the button opens the section list as the 320 drawer, with the same exit row first. On a phone Settings is a list of pages with "‹ *place*" above it, and each page says "‹ Settings". This is the design for discrepancy 32.

**Phone.** The top-left control of a note is the sidebar icon (label "Show sidebar"), which opens the library as a drawer over the page with a scrim (maintainer, 5 Dec 2026). Right after it, when navigation history holds a Back entry, sits a 48 px Back chevron ("‹", icon only): its tooltip and accessible label name the place ("Back to *Parking reform*", "Back to Graph", a folder by its name), and the tap runs the same history step as the system Back, so leaving a note landed from the Graph plays the Graph zoom in reverse. With nothing behind it there is no control at all, not even a disabled one. The folder title gives way first (ellipsis); the controls never shrink. There is no Forward button: Forward is the palette command "Go forward" and ⌘] on a keyboard. The Graph and Trash are full screens with the same sidebar control. Settings sub-pages keep their "‹ Settings" chevron.

**Maintainer's change (12 Dec 2026), which overrides the phone frames above:** the visible Back chevron described here replaces the system-back-only phone bar. The rest of the phone bar is held stable as links come and go: the Links slot is always drawn (enabled whenever the Connections panel can render, its empty state included; inert `--ink-4` with no fill only when no panel could render), and the reader count pill keeps its 36 px look inside a 48 px hit area, like every other control in the bar.

**One button for the comments (owner, 25 Dec 2026).** On the phone it is the dock's pill. The top bar has its reader count pill only while the dock is away: the keyboard is up, or the window is too short for a dock. The two are never there together, and the count is always in one of them. The pill stands between the folder title and the Links slot, so the title alone gives it room and no button moves when it comes or goes.

**The web.** The address is the place, never its name: `#/n/<id>` for a note, `#/f/<key>` for a folder, `#/lines/<id>` for a note's Connections page, `#/today`, `#/graph`, `#/trash`, `#/settings/<page>` (there is no Sync page here: sync is never offered on the web). The tab says "Delupad" on every page, because browser history is often synced and titles are private. A link to a note that is not in this library opens the default page with one toast: "That note isn't in this library."

**Keys.** ⌘[ and ⌘] step back and forward. Esc closes the top layer first (a menu, a dialog, a sheet), then a phone page goes to the Settings list, then it leaves Settings, the Graph or Trash; on a note's Connections page it goes back. ⌘W in one of those three closes the view and goes back; a second ⌘W, or ⌘W in a note, closes the window. The palette has "Go back" and "Go forward", each with the place's name under it.

Do:

- Keep both arrows in the bar when they are greyed.
- Name the place on every exit and in the close's tooltip.
- Put Back in the same slot in every view at a given size.

Don't:

- Write "Back", "Close", "Done" or "Back to writing" on an exit. Say where it goes; a bare ✕ carries the place in its tooltip.
- Use × to close a dialog, a sheet or the palette where a chevron would do. A full-page surface that replaced the note is the one exception: one × at its bar's right end, always, is its close (maintainer, 5 Dec 2026). It never steps inside the surface.
- Draw the history pair as chevrons, or give a chevron no name.
- Slide a page on Back or Forward, or show which way it "came from". See motion.md §4.
- Put a count, a dot or the pear on the arrows, or give Delu a reaction to a step.

### Frames

All frames are in [design/navigation/](design/navigation/): desktop 1440 × 1100, tablet 820 × 1180 and 1180 × 820, phone 390 × 844, each in light, with dark where the name says so. Boards (`arrow-states`, `exit-states`, `phone-back-states`, `web-address`, `commands`) lay the small states side by side.

| Spec | Screen | Frames |
|---|---|---|
| N1 | The pair in the top bar, every state | [desktop-fresh](design/navigation/desktop-fresh.png), [arrow-states](design/navigation/arrow-states.png), [arrow-states-dark](design/navigation/arrow-states-dark.png), [desktop-note](design/navigation/desktop-note.png), [desktop-note-dark](design/navigation/desktop-note-dark.png) |
| N5 | Follow a link, come back to the exact place | [desktop-link-follow](design/navigation/desktop-link-follow.png), [desktop-note](design/navigation/desktop-note.png), [desktop-link-back](design/navigation/desktop-link-back.png) |
| N4 | The history list | [desktop-history-menu](design/navigation/desktop-history-menu.png), [desktop-history-menu-dark](design/navigation/desktop-history-menu-dark.png), [desktop-history-forward](design/navigation/desktop-history-forward.png), [tablet-portrait-history](design/navigation/tablet-portrait-history.png) |
| N2, N3 | Sidebar hidden, and narrower windows | [desktop-sidebar-hidden](design/navigation/desktop-sidebar-hidden.png), [desktop-expanded](design/navigation/desktop-expanded.png), [desktop-medium](design/navigation/desktop-medium.png) |
| N6 | Settings: the exit row | [desktop-settings](design/navigation/desktop-settings.png), [desktop-settings-dark](design/navigation/desktop-settings-dark.png), [desktop-settings-notes](design/navigation/desktop-settings-notes.png), [exit-states](design/navigation/exit-states.png), [exit-states-dark](design/navigation/exit-states-dark.png), and [settings.png](design/settings.png) |
| N7 | Settings on a tablet | [tablet-landscape-settings](design/navigation/tablet-landscape-settings.png), [tablet-portrait-settings](design/navigation/tablet-portrait-settings.png), [tablet-portrait-settings-dark](design/navigation/tablet-portrait-settings-dark.png), [tablet-portrait-settings-sections](design/navigation/tablet-portrait-settings-sections.png) |
| N8 | Settings on a phone | [phone-settings](design/navigation/phone-settings.png), [phone-settings-page](design/navigation/phone-settings-page.png) |
| N9, N13 | The Graph | [desktop-graph](design/navigation/desktop-graph.png), [desktop-graph-dark](design/navigation/desktop-graph-dark.png), [tablet-portrait-graph](design/navigation/tablet-portrait-graph.png), [phone-graph](design/navigation/phone-graph.png), [phone-graph-dark](design/navigation/phone-graph-dark.png) |
| N10 | Trash, with the library sidebar | [desktop-trash](design/navigation/desktop-trash.png), [desktop-trash-dark](design/navigation/desktop-trash-dark.png), [tablet-portrait-trash](design/navigation/tablet-portrait-trash.png), [phone-trash](design/navigation/phone-trash.png) |
| N11 | A note on a tablet | [tablet-portrait-note](design/navigation/tablet-portrait-note.png), [tablet-portrait-note-dark](design/navigation/tablet-portrait-note-dark.png), [tablet-landscape-note](design/navigation/tablet-landscape-note.png) |
| N12 | A note on a phone, and where Forward lives | [phone-note](design/navigation/phone-note.png), [phone-note-dark](design/navigation/phone-note-dark.png), [phone-note-link](design/navigation/phone-note-link.png), [phone-note-root](design/navigation/phone-note-root.png), [phone-back-states](design/navigation/phone-back-states.png), [phone-forward](design/navigation/phone-forward.png) |
| N14 | A link to a note that is not here | [desktop-toast-missing](design/navigation/desktop-toast-missing.png) |
| N15 | Focus mode: nothing remains | [desktop-focus](design/navigation/desktop-focus.png) |
| Spec §8 | The web address and the tab title | [web-address](design/navigation/web-address.png) |
| Spec §6.2 | The palette commands and the keys | [commands](design/navigation/commands.png) |

---

## 11. Graph and idea visualisation

Source: [design-notes §12](design/design-notes.md), frames in [design/mockup-ideas.html](design/mockup-ideas.html) (`?shot=<frame id>`). This is designed and mocked up; it is not built yet. The whole-library view is the **Graph**. The small one around a note is the local graph, or compass.

**Colour.** The `--g-*` names are aliases of existing tokens. Notes are `--ink-3` dots on `--paper`. Pear marks the note you are in. Disagrees, Agrees and Same question use their relation hue (§3.2). Everything else is ink on paper. The Graph must still read in greyscale: line style and glyph carry every kind.

**Relation line styles.** A relation is told apart by shape first.

| Relation | Line | Mark | Token |
|---|---|---|---|
| Linked | 1 px solid; 1.5 in focus | arrowhead at the target, in focus only | `--rule-2` / `--ink-3` |
| Similar topic | 1 px, dash 2 3 | none | `--rule-3` |
| Same question | 1.5 px solid | "?" on an indigo tint tile at the midpoint | `--r-asks` |
| Cites | 1 px solid | quote tile near the cited note | `--ink-4` |
| Tags | 1 px, round dots 1 4 | "#" tile | `--rule-3` |
| Agrees | 1.5 px solid | "=" on a teal tint tile at the midpoint, filled arrowhead on the Graph | `--r-agrees` |
| Expands on | 1.5 px, dash 4 3 | filled arrowhead | `--ink-3` |
| Disagrees | two parallel 1.5 px lines, 3.5 apart | "≠" on a plum tint tile | `--k-contra` |
| Path | 2 px solid | arrowhead per step | `--ink` |
| Between collapsed areas | 1 to 3 px by count | none | `--rule-2` |

Tiles are 16 px squares, radius 5, filled with the canvas colour so the line seems to pass behind. The three coloured kinds fill the tile with their tint instead. A sample (chip, card, menu, table) has its sign on the same tile, 14 px, and only the kinds without a sign can have an arrowhead, so Agrees never reads as the Links arrow, with or without colour. Two notes with several relations share one line in the strongest style, tension first, with a count pill. The relation chips above the Graph carry a sample of each line, so the filter row is also the legend.

**Notes and labels.** Note radius 3 to 9 px by connection count. The current note is 12 px, pear with a 1.5 px ring. Loose notes are rings with no fill, and they are listed, never drawn on the canvas (see "Loose notes" below). Labels are sans 12/500 `--ink-2` with a 4 px canvas-coloured stroke, so a line never runs through a letter.

**Loose notes.** A note with no connection is never a dot on the canvas, at any library size (decided 4 Dec 2026, audit 14: the build drew about 400 of them as a spiral). The canvas draws connected notes only, and "fit" means fit those, with 72 px margins and never past 100 %. A library where 7 notes of 412 connect reads like a 10-note library, every note labelled, and not like a knot in a field of dots.

| Library | Where its loose notes are |
|---|---|
| Has areas | The "Loose notes n" pill, bottom left |
| No areas, expanded or wide window | One row along the bottom, under a hairline and the title "Loose notes · n" in mono 11: as many of the most recently edited as fit on one line (250 px each), then "+n more" |
| No areas, compact or medium window | The pill |
| No connections at all | The empty state, and no row or pill: the sidebar is already that list. With more than one note the body reads "None of your 412 notes connect yet. Link two together — type @ or [[ in one and pick the other — and the graph starts there." |

"+n more" is a small button: 24 high, radius 6, `--raised`, 1 px `--rule-2`, 12/600 `--ink-2`; `--paper-3` and `--rule-3` while the list is open.

The pill, the row's title, "+n more" and the palette command "Loose notes" open one list, in the side panel (380 wide by default, the Connections panel's dragged width; the drawer on a portrait tablet, a sheet on a phone). Head: the ring, "Loose notes", the count, close. One line of help: "Not tied to anything yet. Link to one from another note (type @ or [[) and it joins the graph." Then the notes, newest first, grouped by when they were last edited ("This week", "November", "Earlier in 2026"): the ring, the title in sans 13/500, the folder in mono 11. Rows are 36 high (48 on touch). The first row is selected when the list opens; ↑ and ↓ move, ↵ opens the note, Esc closes the list (a second Esc leaves the Graph, §10b). Opening a note from the list is an ordinary step in history, so Back returns to the Graph. The foot reads "405 loose · newest first".

When loose notes outnumber connected ones the status strip counts both sides: "412 notes · 7 connected · 405 loose". The first-open card has a second wording, for a library of twelve notes or more that has no areas: "7 notes connect so far" and "The other 405 are loose, in a row at the bottom. Link one to another note (type @ or [[) and it joins the graph.", with "Show loose notes" and "Got it". A library with areas gets the card about areas; never both.

- Do: let a loose note stay loose. The list has one line of help and asks for nothing.
- Don't: draw loose notes as dots, a spiral or a cloud. Don't badge the count, suggest links for them, or repeat the earlier-note search notice in the list.

Frames (`mockup-ideas.html?shot=<id>`): `desktop-graph-loose`, `desktop-graph-loose-dark`, `desktop-graph-loose-first`, `desktop-graph-loose-list`.

**The compass.** The small graph around one note is placed, not simulated. It never moves on its own.

| Direction | Label | Holds |
|---|---|---|
| West | agrees | Agrees, Expands on |
| East | disagrees | Tensions |
| North | asks | Same question |
| South | context | Linked, Similar topic, Cites |

Ring 1 is 72 px from the centre (108 on the phone). South folds into a "+n" disc after five notes, the other sectors after seven. Tension east is settled. Sector names are mono 10 in `--ink-4` and show only where there is room. "For" and "against" face each other across the note.

**Areas.** Notes are grouped into areas. A collapsed area is a `--paper-3` disc with a `--rule-2` ring, radius 3.3 × √notes (minimum 15), with the count inside in mono 11. An opened area is a 1 px `--rule` circle around its notes. An area is named after the folder most of its notes sit in, else its most connected note (sans 13/650) with up to three keywords from its notes (mono 11). Neither is generated text.

**Tension marks.** Always the double plum line with the "≠" tile (20 high, radius 6, plum tint). Between areas the double line stays and gains a count. Tension cards reuse the margin card's wells: two passages in serif, the plum "≠" between them, Delu's question in sans beneath. To see only them, press Tensions: the list opens. The strip says what the chips hide in the chips' words ("Links hidden · Show all"). A tile stands in the middle of the line that is seen, between the two circles, never on one. The Connections list shares the same set and says the same words above its footer.

**Level of detail**

| Zoom | Draws |
|---|---|
| Far (areas under 160 px wide) | Area discs, area labels, aggregated links, tension lines between areas |
| Mid | Note dots; labels for large or well-connected notes, one per 120 × 32 px cell; the focused neighbourhood always labelled |
| Near | All labels that fit, edge tiles, arrowheads |
| Close (zoom over 1.6) | Near, plus the first two lines of each note that has room, at most 12 |
| Over 4.0 | The target note's dot becomes its card and grows with the zoom. At 12.0 (or at 85 % of the canvas) it lands on the normal note page: the same top bar and sidebar as opening the note any other way, no special expanded-card chrome. Back, Esc and the Back swipe reverse the growth to the camera before the zoom, with that note selected; Motion Off cuts at once. A pinch inside a note does nothing: pinch zooms only the Graph |

At most 80 labels a frame. If drawn edges would exceed 4 × the drawn notes, or 3,000, the Graph shows area links only and the status strip says so: "Showing area links only · Show all". Similar lines are drawn only around a focused note.

Excerpt lines are sans 12/400 in `--ink-3`, line height 16, under the label with the same paper halo labels carry; the label itself stays sans 12/500 `--ink-2`.

**Chrome.** Top bar 44 (scope, find, the layout switch "Links · Table" (a "Meaning" layout between them is later work and is not drawn until it works), then "Tensions n") plus a 36 px chip row. Side panel 380 by default (the Connections panel's dragged width, 300–560). Zoom control: three stacked 32 px buttons (48 on touch). The side panel is shut until a note is picked; the open note is marked on the picture and opens nothing. While the first-open card is up the picture is fitted beside it; when the card closes the picture takes the whole page, with the glide of the Fit button, unless the person has moved it. Offers ("Set up", "Turn on") stand over the Tensions list, never over the picture. While notes are being put in their places the strip says "Placing 152 notes…". The Table layout shows the same graph as rows; it is the keyboard and screen-reader path. Pinch zooms the Graph and the local graph, and nothing else in the app.

**A narrow window.** Where the bar cannot hold every part at its own width, Table shows its icon alone (named in its tooltip) and Tensions moves into the three-dot menu with its count and a check. The three dots are filled while Tensions is on.

**What Delu finds.** With comparing on, a relation Delu finds counts at once: it is drawn like any other line, stands in the list and in the counts, and is written into no note. There is no Confirm, no queue and no dashed mark. Who says it stands at the foot of the card's menu: "Found by Delu" and the two passages.

**The card's line.** One card per note. Above its title one or two words say how the two notes are related, with the Graph's line as sample: **Linked**, **Similar topic**, **Agrees**, **Disagrees**, **Expands on**, **Same question**. It is a button with a small arrow, 28 high (48 on touch), and the Graph's line card and Tensions cards carry the same one. Its menu offers Agrees, Disagrees, Just a similar topic or Just linked, and Not related for what Delu found, with a ticked row for Expands on or Same question at the top. A mark written in the other note ticks its row, disables the three choices and ends with "Open that note". Mockup: [`design/mockup-agree-yourself.html`](design/mockup-agree-yourself.html).

- Do: keep the reader's line in sans and in the app. It has no insert or copy-to-note action.
- Don't: announce finds. They arrive as counts.
- Don't: say "mark" for what the writer did, or name a key in a message.

**Picking writes.** Agrees or disagrees writes the relation to the open note's frontmatter as the writer's own edit: the key is the relation type in snake_case, the value a list of `"[[Note]]"` wikilinks, and only that key changes. The message (§7, Toasts) offers Undo for 8 seconds, and Cmd+Z does the same. The other choices write to no note.

**Still at rest.** The layout settles once and stays put. The Graph requests frames only during a drag, pan, zoom or a 160 ms camera move. At rest it uses no CPU. On battery there is no re-layout until the user presses Tidy. One addition: an excerpt whose text arrives late after a zoom fades in over 160 ms, then the Graph is at rest again. Leaving a note entered by zoom plays the growth in reverse on Back, Esc or the Back swipe (none of it at rest; Motion Off cuts at once).

---

### A note's Connections page

Holding a note's card on a folder page, or "Connections" in its "…" menu, opens the note with its connected notes beside it, and a line from the words of one to the words of the other. It is a place of its own (§10b), and it stays as it opened: what changes meanwhile shows the next time.

- **The hold.** A card held still for 320 ms opens its page; on touch it is the long press. Under the mouse the card shows that it is held: its line darkens to the held note's outline, and at Playful it rises 2 px. Moving at once drags the card as before, and a shorter press is a click.
- **Out of the cards.** Opened from the folder page's cards, the page grows out of them. Each card becomes its sheet: it goes to its place, its title goes with it word by word, and the words that were on it turn into the page's own. A note with no card there comes out of its folder's card, or from behind the held note. The other cards fade, and the lines grow last. Back is the same way round, the lines first, and also after a visit to the Graph or to a note. It turns round at any moment, and Back a second time ends it. At Gentle the page fades in over the cards (160 ms); at Off it is there at once.
- **Notes.** The held note is a card with a 1.5 px `--ink-3` outline. Up to six related notes are cards with the passage the line ends at; the rest are rows of one list ("20 more linked notes"). Paragraphs left out are a line that counts them ("4 paragraphs"). A note from another folder names it at its foot, and the main folder too only when there is more than one. The text is the note's own and is never changed here.
- **Lines.** The Graph's colours, strokes and signs, one meaning each. At rest a card has one line, its strongest; the words of the others carry a thin underline. A line runs under its words, 9 px below the middle of the text. Where there are no words, it ends at the title.
- **Pointing.** The lines of what is pointed at come forward and the rest steps back (lines to 16 %, notes to 42 %). The keyboard does the same with Tab. A press opens the note with those words selected. On touch the first tap points and the second opens.
- **Kinds.** The Graph's chips, only those the note has, with their counts. Similar starts off, unless it is all there is. With nothing left it says so in the chips' words ("Links hidden · Show all").
- **Room.** Two columns, or three when the pane is wide enough. While the page scrolls, the held note stays and its text moves so that its words are beside the others. On a phone the related notes stand inside the held note, under the words they belong to, and the lines run down its left edge.
- **Show in graph.** The button in the bar opens the Graph with this note picked and in the middle, near enough that the notes next to it stand clear of it, and the kinds as they were here. A home (§7) stays on while a note of it is on the page, so every note seen here has its line there. Back returns to the same place on the page, and so does Esc while this note is the one picked.
- **Into the Graph and back.** The page turns into the Graph on one value (a spring, about half a second), which turns round at any moment. Each note closes to its dot and travels to its place, faster closed than there; the words go first, the lines straighten into the Graph's, and the held note's title goes all the way to be its name. The rest of the Graph appears from the held note outwards, and the names when the dots have arrived. A note out of sight waits just past the edge; one in a closed area fades. The Graph gives its notes their places while the page is looked at; until they have them, one fades into the other. The note picked always has its name, beside its dot. Back from the Graph is the same way round while its note is the one picked. The history moves at once in both directions. At Gentle one fades into the other (160 ms); at Off it is a plain change.
- **Before the links are known.** They are read after a start, once the app is at rest. A page opened sooner opens at once with its note alone and says nothing of connections; the others come out from behind it when they are known, and it moves over to its place beside them.
- **Cost.** Nothing is laid out before the page opens, it draws no frames at rest, and what it held goes when it is left.

## 11b. Voice capture

Source: the mockup [design/mockup-voice.html](design/mockup-voice.html) with its "Try it" figure, frames in [design/voice/](design/voice/), motion in [design/motion.md](design/motion.md) (§4 "Voice capture", §5 "Delu while you speak"). Status (15 December 2026): planned. The capture is built in code behind the `voice` cargo feature and off in every shipped and dev build: no mic, shortcut, palette command or Voice settings page (`cargo xtask guard no-voice`). This section stays its design. The mockup and its frames are made by [design/mockup-voice.build.mjs](design/mockup-voice.build.mjs): `node design/mockup-voice.build.mjs --shots`.

You press Speak, say a thought, and Delu asks where it should go. Nothing is filed without your tap, and what lands in the note is what you said.

<a href="design/voice/desktop-card-sure.png"><img src="design/voice/desktop-card-sure.png" width="560" alt="Desktop: the filing card under the mic, over the margin column"></a>

**No new colour, no new face.** The `--vn-*` names are aliases of existing tokens. What you said is yours from the first word, so it is set in the prose serif everywhere: the live words, the card's preview, the proposed block in the note. Everything Delu says about it is sans. Engine and privacy lines are mono, lower case: "on this mac", "→ openai".

**The mic is an ordinary button.** When voice ships, it sits beside "Check me" in the top bar, in the phone dock and in the phone library header, and as the palette row "Speak a note". It is never pear: "Check me" keeps the only pear button. Open, it is filled with `--ink` and shows the time, like a switch that is on. It is never red and it never pulses.

| State | Look |
|---|---|
| Rest, hover, pressed | An ordinary button: "Speak" with the mic icon in the top bar, the icon alone on touch. 1 px down when pressed |
| Listening | `--ink` fill, a stop square and the time in mono. The square alone in the phone dock and the library header |
| Holding, locked | `--ink` fill, the mic (holding) or a lock (locked), and the time |
| Blocked (permission denied) | The mic with a stroke through it, on `--paper-3`. Pressing it says why and how to allow it |
| Unavailable (no microphone or engine) | The disabled button |

**Where the surface sits.** It never covers the line being written.

| Size | Listening | The card |
|---|---|---|
| Desktop | A 404 px popover hanging from the mic, over the margin column | The same popover |
| Tablet | The same popover | Docked at the bottom, 620 wide |
| Phone | A bottom sheet with a large Stop | The same sheet |

**Listening.** Header, level and controls stay put; only your words scroll, newest at the bottom. Words the engine has not settled are `--ink-3`. The level is a row of 3 px pencil strokes that turn from `--rule-2` to ink with the voice; in a quiet room it is flat and still. Hold to talk on the phone keeps the words at the top of the screen, clear of the hand: slide up to lock, slide to cancel.

<a href="design/voice/phone-listening.png"><img src="design/voice/phone-listening.png" width="220" alt="Phone: the listening sheet"></a> <a href="design/voice/phone-hold-lock.png"><img src="design/voice/phone-hold-lock.png" width="220" alt="Phone: hold to talk, sliding up to lock"></a>

**The card asks one question: "Where should this go?"** It shows how sure Delu is by what it offers, never by a number.

| Level | The card shows | Primary button |
|---|---|---|
| Sure | One note, the reason in its own words ("matches *…*"), and the spot | Put it here |
| Likely | Up to three notes as rows, the first chosen. Rows, not chips: three titles do not fit side by side at 390 | Put it here |
| Unsure | "Not sure where this goes." New note and Inbox first, then "or maybe" rows | None chosen for you |
| New topic | The title block below, and a folder | Create note |
| Two or three things | The voice note split into parts, each with its own row; "Keep together" | Put them there |

"Somewhere else" (the picker) and "Later" (Unfiled) are always there. A word the speech engine was unsure of is `--ink-3` with a 1 px dotted underline, in the card only. It is unlike the reader's five underlines on purpose, and it is gone once the text is filed.

<a href="design/voice/card-states.png"><img src="design/voice/card-states.png" width="520" alt="The card in its other states"></a>

**Two dashed outlines, two meanings.**

| Outline | Means | Where |
|---|---|---|
| 1 px dashed `--rule-2`, serif inside | Your words, not placed yet | The preview in the card, the proposed block in the note |
| 1 px dashed `--ink-4`, sans inside, Delu mark | Delu's suggestion, not yours yet (the mark of a proposed relation, §11) | The suggested title |

**The title Delu suggests.** A new note needs a title, and Delu may propose one. The Title field holds your own first words in sans 14/650, and that is what "Create note" writes if you do nothing. Under it sits "Delu suggests", in the AI's sans with the dashed `--ink-4` outline and the Delu mark. "Use it" (A) moves the suggestion into the field, where it is yours and can be edited; the row then says so and offers Undo. It is never applied by itself, and the body of the note is always what you said. This is the same contract as confirming a relation: Delu proposes, your tap adopts.

- Do: show the suggestion as a second row, so there is always a title that is yours.
- Do: keep the row's height while Delu is thinking, and when it has nothing to offer.
- Don't: pre-fill the field with Delu's words, or select the suggestion by default.
- Don't: suggest anything for the body. There is no rewrite, tidy-up or summary of what was said.

<a href="design/voice/title-states.png"><img src="design/voice/title-states.png" width="520" alt="The suggested title: thinking, shown, taken, none"></a>

**The spot.** "Show in note" draws the voice note in the page as a dashed block where it would land, with a floating bar "Put it here · Cancel" (44 high, as a toast). The file has not changed. The block can be dragged between paragraphs; it will not land inside a list, a table, a callout or a code block: it snaps to after it and says so.

<a href="design/voice/desktop-placement.png"><img src="design/voice/desktop-placement.png" width="460" alt="Desktop: the proposed block in the note"></a>

**Filed.** The paragraph is ordinary text on the same frame: no outline, no mark in the gutter, nothing in the Markdown. One toast (§7) reports your action and offers Undo for 8 seconds. Delu sits in it in place of the check icon and gives one hop. "Spoken 4 Dec 14.32 · on this Mac" lives in the block menu, with "Show what I said" and "Take it back out".

**Unfiled.** A sidebar row under Pinned, shown only when something waits there, and a section in the phone library. Rows show your first line in serif, then time, length and engine in mono.

**Delu listens.** Delu's face (the pad with the eyes, §9) shows in the header of the listening surface and the card, and in the filed toast. Its poses are ones it already has: perked up while it listens, eyes down on your words, sheepish when unsure, glad for the hop. It moves twice in a voice note and never while you talk ([motion.md §5](design/motion.md)). It is not on the consent sheets or the errors, except the first-time microphone sheet and "Didn't hear anything."

<a href="design/voice/phone-filed.png"><img src="design/voice/phone-filed.png" width="220" alt="Phone: filed, with the undo toast"></a> <a href="design/voice/phone-card-new.png"><img src="design/voice/phone-card-new.png" width="220" alt="Phone: a new topic with a suggested title"></a>

**Consent and errors.** A sheet that decides where audio goes is plain: a cloud icon, one sentence on where your voice is sent, and the choices as buttons of equal weight. An error is one sentence at the mic with one way forward. No "Oops", no red, no retry loop.

**Delu reads it afterwards.** Filing starts one read of the new paragraph: the same reader, the same cards, closed and silent. It never comments on how speech is worded.

- Do: keep "Put it here" as the only primary button on the card.
- Do: say what was heard, where it will go and why, before the tap.
- Don't: file automatically, at any confidence.
- Don't: show a waveform, a spinner, a percentage or a red dot.
- Don't: leave a mark on a filed paragraph. It is the writer's text like any other.

### Frames

All frames are in [design/voice/](design/voice/): desktop 1440 × 1100, phone 390 × 844, tablet 820 × 1180, each in light, with dark where the name says so. Boards (`mic-states`, `listening-states`, `title-states`, `card-states`, `toasts`, `errors`) lay the small states side by side.

| Spec | Screen | Frames |
|---|---|---|
| V1 | Speak: where it starts | [desktop-entry](design/voice/desktop-entry.png), [phone-entry-dock](design/voice/phone-entry-dock.png), [phone-entry-library](design/voice/phone-entry-library.png), [tablet-entry](design/voice/tablet-entry.png), [desktop-palette-speak](design/voice/desktop-palette-speak.png) |
| V1 | The mic control, every state | [mic-states](design/voice/mic-states.png), [mic-states-dark](design/voice/mic-states-dark.png) |
| V2 | First time: why the mic, and where your voice goes | [desktop-explainer](design/voice/desktop-explainer.png), [phone-explainer](design/voice/phone-explainer.png), [phone-no-engine](design/voice/phone-no-engine.png), [phone-consent-cloud](design/voice/phone-consent-cloud.png), [phone-consent-android](design/voice/phone-consent-android.png), [desktop-consent-cloud](design/voice/desktop-consent-cloud.png) |
| V3 | Listening | [desktop-listening](design/voice/desktop-listening.png), [desktop-listening-dark](design/voice/desktop-listening-dark.png), [phone-listening](design/voice/phone-listening.png), [phone-listening-dark](design/voice/phone-listening-dark.png), [phone-paused](design/voice/phone-paused.png), [phone-listening-cloud](design/voice/phone-listening-cloud.png), [tablet-listening](design/voice/tablet-listening.png), [listening-states](design/voice/listening-states.png) |
| V3 | Hold to talk, slide to lock or cancel | [phone-hold](design/voice/phone-hold.png), [phone-hold-lock](design/voice/phone-hold-lock.png), [phone-hold-cancel](design/voice/phone-hold-cancel.png) |
| V3 | Finishing: speech becomes text | [desktop-transcribing](design/voice/desktop-transcribing.png), [phone-transcribing](design/voice/phone-transcribing.png), [phone-waiting-network](design/voice/phone-waiting-network.png) |
| V4 | The card: Sure | [desktop-card-sure](design/voice/desktop-card-sure.png), [desktop-card-sure-dark](design/voice/desktop-card-sure-dark.png), [phone-card-sure](design/voice/phone-card-sure.png), [phone-card-sure-dark](design/voice/phone-card-sure-dark.png), [tablet-card-sure](design/voice/tablet-card-sure.png) |
| V4 | The card: Likely | [desktop-card-likely](design/voice/desktop-card-likely.png), [phone-card-likely](design/voice/phone-card-likely.png), [tablet-card-likely](design/voice/tablet-card-likely.png) |
| V4 | The card: Unsure | [desktop-card-unsure](design/voice/desktop-card-unsure.png), [phone-card-unsure](design/voice/phone-card-unsure.png) |
| V4 | The card: New topic, and the title Delu suggests | [desktop-card-new](design/voice/desktop-card-new.png), [desktop-card-new-taken](design/voice/desktop-card-new-taken.png), [phone-card-new](design/voice/phone-card-new.png), [phone-card-new-taken](design/voice/phone-card-new-taken.png), [phone-card-new-dark](design/voice/phone-card-new-dark.png), [tablet-card-new](design/voice/tablet-card-new.png), [title-states](design/voice/title-states.png) |
| V4, V14 | The card: other states, and the empty library | [card-states](design/voice/card-states.png), [desktop-card-empty](design/voice/desktop-card-empty.png), [phone-card-empty](design/voice/phone-card-empty.png) |
| V6 | Somewhere else: the picker | [desktop-picker](design/voice/desktop-picker.png), [desktop-picker-search](design/voice/desktop-picker-search.png), [phone-picker](design/voice/phone-picker.png) |
| V5 | The spot, shown in the note | [desktop-placement](design/voice/desktop-placement.png), [desktop-placement-drag](design/voice/desktop-placement-drag.png), [phone-placement](design/voice/phone-placement.png), [phone-placement-drag](design/voice/phone-placement-drag.png), [tablet-placement](design/voice/tablet-placement.png) |
| V4 | Two or three things in one voice note | [desktop-split](design/voice/desktop-split.png), [desktop-split-3](design/voice/desktop-split-3.png), [phone-split](design/voice/phone-split.png), [tablet-split](design/voice/tablet-split.png) |
| V7 | Filed, with undo | [desktop-filed](design/voice/desktop-filed.png), [phone-filed](design/voice/phone-filed.png), [phone-filed-dark](design/voice/phone-filed-dark.png), [tablet-filed](design/voice/tablet-filed.png), [toasts](design/voice/toasts.png) |
| V8 | Unfiled | [desktop-unfiled](design/voice/desktop-unfiled.png), [phone-unfiled](design/voice/phone-unfiled.png), [phone-unfiled-dark](design/voice/phone-unfiled-dark.png), [tablet-unfiled](design/voice/tablet-unfiled.png) |
| V9 | Spoken: the block menu | [desktop-provenance](design/voice/desktop-provenance.png), [phone-provenance](design/voice/phone-provenance.png) |
| Spec §9 | Delu reads what you said | [desktop-read](design/voice/desktop-read.png), [desktop-read-dark](design/voice/desktop-read-dark.png), [phone-read](design/voice/phone-read.png), [tablet-read](design/voice/tablet-read.png) |
| V11 | When it can't listen | [errors](design/voice/errors.png), [desktop-error-denied](design/voice/desktop-error-denied.png), [phone-error-denied](design/voice/phone-error-denied.png), [phone-error-nothing](design/voice/phone-error-nothing.png) |
| V10 | Settings, Voice | [desktop-settings-voice](design/voice/desktop-settings-voice.png), [phone-settings-voice](design/voice/phone-settings-voice.png), [phone-settings-voice-filing](design/voice/phone-settings-voice-filing.png), [tablet-settings-voice](design/voice/tablet-settings-voice.png) |
| V12, V13 | Outside the app (v1.1) | [phone-outside-app](design/voice/phone-outside-app.png), [phone-lock-capture](design/voice/phone-lock-capture.png), [global-panel](design/voice/global-panel.png) |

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
| Relation line on `--paper`: plum, teal, indigo | 5.2, 7.3, 5.8:1 | 7.3, 11.4, 5.9:1 | 3:1 mark |
| `--ink` on a passage pointed at (25 %): plum, teal, indigo | 11.5, 11.0, 11.4:1 | 9.8, 8.4, 10.5:1 | 7:1 body |
| Weakest underline (amber) on `--paper` | 3.0:1 | 9.1:1 | 3:1 graphic |
| Kind label text | at least 8.5:1 | | 4.5:1 |

- `--ink-4` is for disabled and decorative marks only. Never set readable text in it.
- Colour is never the only signal. Kinds differ by underline, glyph and label. Graph relations differ by line shape.

**Focus**

- Every control is reachable by keyboard and shows a visible ring in `--focus` (ink in light, pear in dark).
- The ring shows only when the last input was a key, and it appears instantly. A mouse click on a button does not steal focus from the text.
- Popovers and dialogs take focus when opened and give it back when closed. Tab stays inside a dialog.- Keyboard focus on graph nodes, list rows and tension cards is a 2 px `--focus` outline.

**Keyboard paths.** Everything is reachable without a pointer, and every palette row shows its shortcut. The full table is in [design-notes §7](design/design-notes.md).

| Keys | Action |
|---|---|
| ⌘K | Palette (`>` commands, `#` tags) |
| ⌘↵ | Check me |
| ⌥] / ⌥[ | Next / previous margin note; the caret stays put |
| A, D, R, P | Fair point, Dismiss, Argue back, pin (while a note is open and has the keys) |
| E, D | Edit, delete your own note |
| Esc | Close the top layer, then return to the caret. In Settings, the Graph or Trash with nothing open on top: go back (§10b). System back does the same. |
| ⌘[ / ⌘] | Back and Forward through the window's history |
| ⌘W | In Settings, the Graph or Trash: close the view and go back. Again, or in a note: close the window |
| ⌘. , ⌘\ , ⌘, | Focus mode, sidebar, settings |
| ⌥↑ / ⌥↓, ⇥ / ⇧⇥ | Move block, nest and un-nest |

**Card keys.** Only something drawn on screen with its key chips or its field can have the keys: an open card in the margin, a picked entry in an open Detached list (the margin's or the phone sheet's), and a comment or reply field. Everything else (a glyph, the card in the flow and the phone sheet of a narrow window, which carry buttons but no chips) leaves them in the text, and a press there does not move the caret. A press in the text, underlined and highlighted words included, keeps the keys in the text: the card opens and shows no chips. So does a card opened from the bar's button or the comments pill. A press on a margin card or a Detached entry, or ⌥] / ⌥[, gives it the keys; a press beside the cards does not. Esc, or a press into the text, gives them back. Whenever what had them is no longer drawn, for any reason (deleted, dismissed, closed by another window, a reload, the list closed, focus mode, a narrower window), the text has them. Keys that come back to the text from a card or a field leave a caret at the end of any selection, so a letter never replaces words the person is not just then replacing. A comment or reply field stays drawn while it is open: in focus mode the card being written shows (the others stay hidden), and it stays on screen when its words scroll away. ⌘⇧K on words that already carry your comment opens it there, in focus mode too. A comment deleted in another window while its field is open keeps the words typed, for Undo. Typing is never swallowed and never acts on a comment by surprise.

**Screen reader equivalents**

- State these in words, because the visuals are custom-painted: an underline is "Fallacy, appeal to motive: *quoted text*"; a glyph tile is its kind label; a highlight is "highlighted"; the count pill is "4 notes".
- The reader status and "reading ¶6" are text, so they can be announced as text. Do not announce each arriving note; that would break "silent".
- The graph's Table layout is the screen-reader path. Every relation is a row with From, Relation, Source, Strength and Evidence.
- Known limit: the web build is one canvas, so screen readers see nothing there, and there is no browser spellcheck ([BRIEF §3.3](docs/spec/BRIEF.md)). Native screen-reader support is recorded in the spike tests, not yet verified. Do not claim more than this.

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
- [ ] Pear only where §3.2 allows. Kind and relation hues only as line, underline, passage highlight, glyph tile and label.
- [ ] Checked in dark. Elevation is a lighter surface.
- [ ] Text contrast at least 4.5:1; nothing readable in `--ink-4`.

Layout and components

- [ ] Spacing on the 4 pt scale. Radii from the §5 table. Hairlines: `--rule` to divide, `--rule-2` to press, `--rule-3` to type.
- [ ] Surfaces opaque. No blur, gradient or glow. A shadow only if the layer is transient.
- [ ] Built from `crate::design` components, with state through `selected` / `disabled` / `destructive`. New components added to the gallery.
- [ ] Icons from Lucide pinned 0.544.0 at 0.83 scale (docs/architecture/ICONS.md), or project-drawn to the same rules and marked as project artwork.
- [ ] Empty, loading and error states designed. Loading is a text change. Empty shows no sample content.

Behaviour

- [ ] Nothing animates at rest. Motion uses the tokens of §9 and is listed in [design/motion.md](design/motion.md). Reduced motion keeps fades and drops travel.
- [ ] Every action has a key, a palette entry and a visible control. Hover is never the only way in.
- [ ] Laid out for Compact, Medium, Expanded and Wide. Nothing removed on small screens, only moved.
- [ ] Touch targets 48 with 8 between. Safe-area insets respected. Works with the keyboard up.
- [ ] Focus ring visible on every control. Esc and system back close the top layer.
- [ ] No timers, no polling, no AI call without a trigger.

Proof

- [ ] Compared against the nearest mockup frame in the web build in a browser, light and dark.
- [ ] If you had to break a rule here, add it to §14 instead of leaving it silent.

---

## 14. Known discrepancies

Where mockups, design notes and code disagree. "Wins" is what is true in the product today. Per [apps/delu-pad/CLAUDE.md](apps/delu-pad/CLAUDE.md), code wins for details until someone changes it on purpose.

| # | Topic | Mockups and design notes | Code | Wins |
|---|---|---|---|---|
| 9 | Icon grid | Notes §9: "one monochrome 16 px set at 1.5 px stroke" | apps/delu-pad/AGENTS.md: Lucide pinned 0.544.0 at 0.83 scale first. Delu shell icons are redrawn into the same 24 grid at the same scale. | Code: the pinned Lucide set at 0.83 scale is the rule (Dec 2026 swap); former 16/18 grids were redrawn into it. |
| 17 | Toasts | Notes arrive with no toast; undo is 8 s | `design::Toast` follows Sonner: 4 s (6 s with an action), stacks of three. Dismiss undo is an inline "Dismissed · Undo" strip, not a toast. | Code |
| 21 | Lifted block | Tilted -0.6° | No tilt; GPUI cannot rotate elements | Code |
| 23 | Palette footer | "⌘↵ open beside" | Not shown; no split view in v1 | Code |
| 24 | Settings copy | "Test key", "Key works. Model list refreshed just now." | "Test connection", "Key works (mock check: no network call was made)." Extra providers listed. | Code |
| 26 | Green outside annotations | Decided 4 Dec 2026: "Connected" and "Key works" are neutral, ink with a check icon. The mockups and notes now agree | `apps/delu-pad/src/delu_settings.rs` still draws "Connected" in `steel.ink` | Mockup and notes. Code to follow. |
| 28 | Old phone frame | `mockup.html` still holds a "Mobile, writing" frame with 44 px dock controls | Superseded by `mockup-mobile.html` (48 px) and `delu_mobile` | Mobile mockup and code |
| 29 | Web-only shell differences | `~/Notes · 412 files`, real traffic lights | Library name instead of a path; three grey dots drawn by the page | Code (intended; design-parity) |
| 30 | Graph | Fully mocked up | Not implemented | Mockup and spec are the reference until code exists. |
| 32 | Settings page switcher on phone and tablet portrait | Designed in §10b (4 Dec 2026): on a phone Settings is a list of pages and each page goes back to it; in tablet portrait the sidebar button opens the section list as the drawer; the landscape tablet has the nav pane | A tap on "Settings" in the bar opens a list of the pages (`delu_settings.rs`, `PagesOpen`) | Code, until §10b is built. The design is waiting for the maintainer's nod. |
| 33 | Voice capture | Fully mocked up (§11b, `mockup-voice.html`, `design/voice/`) | Built behind the `voice` feature; off in every build (planned) | Code returns with the feature; mockup and spec are the reference until it ships. |
| 34 | Delu's face outside the sidebar | §11b and motion.md §5 put it in the voice surfaces and the filed toast, with held poses and glad eyes | `delu_face.rs` draws it in the sidebar and the phone library header only, and every moment ends at rest | Design, when voice is built. The logo files still never change. |
| 35 | Navigation: Back and Forward, the history list, the settings exit row | Fully mocked up (§10b, `mockup-navigation.html`, `design/navigation/`). `settings.png` and the settings frames of the mobile and ideas mockups show the exit row | The top bar has no arrows; Settings shows "esc back to writing" at the top right (`delu_settings.rs`, `settings-esc`); ⌘[ and ⌘] exist | Mockup and spec are the reference until code exists. |
| 36 | Top bars drawn before navigation | Every frame outside `design/navigation/` and the settings frames was drawn before §10b and shows the top bar without the pair | | §10b: the pair is in every top bar except in focus mode. The older frames are right about everything else. |
| 31 | Pinch | §11.6: not on text or lists. §12.6: allowed on the Graph and the local graph only (decided 4 Dec 2026) | Not built | Documented exception, not a conflict. |
| 37 | Loose notes in the Graph | §11 "Loose notes": never on the canvas; a row or a pill, and one list in the side panel (`mockup-ideas.html?shot=desktop-graph-loose`, `-dark`, `-first`, `-list`) | The web build draws about 400 loose notes as dots and fits the camera to them (audit 14, 4 Dec 2026) | Design. Code to follow. |
| 38 | Settings pages | §7 "Settings rows": flat rows on every page, one 620 column for a plain page (`design/settings-general.png`, `settings-editor.png`, `settings-appearance.png`) | General, Editor and Appearance draw each group as a rounded card in a centred column (audit 30, 4 Dec 2026) | Design. Code to follow. |
| 39 | Appearance's Theme CSS row is shown with Built in, Duplicate and Edit CSS (§7, `design/settings-appearance.png`) | `THEME_CSS` is false in `apps/delu-pad/src/settings.rs`; the row and its buttons are hidden until the hand-editing flow settles. The two-column layout and the sample caption ship without it. | Code (release gate) |

### Resolved

Fixed in code and docs in the design discrepancy pass (commit 7ad6aeb4).

- 1: `apps/delu-pad/src/design/` documents the Delu tokens.
- 2: library radii are the 4 / 6 / 10 / 14 / 22 scale (`design::radius`).
- 3: buttons 28, inputs 34.
- 4: switch 30 × 18 with a 14 px thumb, 160 ms.
- 5: two shadow levels (note, pop); both open margin cards use the note shadow.
- 6: focus ring 2 px solid, 2 px offset.
- 7: `Dialog` uses the `--scrim` tint.
- 8: `Kbd` is outlined, mono 10.5.
- 10: selection is neutral `--sel` everywhere; `Token::Sel` added.
- 11: the `craft::B*` ramp is neutral ink; no pear in hover, selection or menu states.
- 12: question, evidence-gap and ambiguity notes have no underline, only the gutter glyph.
- 13, 14: Bricolage 550 / 600 / 700 / 800 and Newsreader 370 are bundled (about 355 KB of TTF); dark prose uses 370.
- 15: the `BODY_SIZE` override is commented in `theme.rs`.
- 16: `design::motion` holds 90 / 160 ms and the two named beziers.
- 18: a note sits at the top of its block; later notes are pushed down (`stack`).
- 19: one size-class source, `delu_mobile::Layout`; `WIDE` and `QUIET_W` removed.
- 20: focus mode centres the text column as the mockup does.
- 22: the Toggle hint is `> [!note]-` in the mockups and the brief too.
- 25: the notes table says "Contradicts an earlier note".
- 27: destructive and link colours are in the design notes token table.

