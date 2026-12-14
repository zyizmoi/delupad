# Delupad landing page: design direction

Written before the build, following the Hallmark skill (v1.1.0) step by step. Where the task brief and Hallmark pull in different directions, the brief wins and the departure is listed at the end.

## Pre-flight

- `site/` was empty: no framework, tokens or motion library to keep.
- The product has a locked visual system in the repo (`DESIGN.md`, `design/design-notes.md`, `design/logo/`): warm paper, ink, one pear highlighter, Bricolage Grotesque, Newsreader, Geist Mono. The page takes its colours and faces from there and nothing else.
- Hallmark will introduce: page structure, a fluid type and space scale, motion, and the slop-test gates.

## Design context (inferred from the brief)

The coordinator's brief already answers Hallmark's three questions, so they are taken from it, not asked again.

- **Audience:** people who think by writing (essayists, researchers, students, engineers with a notes habit) who have never heard of Delupad or Delu.
- **Use case:** understand in one scroll what makes it different (the AI asks, it never writes), then take the beta step.
- **Tone:** playful, on a sparse and confident frame. Apple's product pages for the pacing; the sleeping pad for the whimsy.

## Picks

- **Route:** custom, bespoke depth. The brief names a structure (an Apple-style product page, one idea per moment, scroll-led) and a brand palette, so no catalog theme or macrostructure is used. Every universal slop-test gate still applies.
- **Structure:** eight moments, each with one idea and one picture. Background changes mark the chapters: paper, the pear pad, night, paper.
- **The central idea:** *the page is read the way Delupad reads you.* The app's three type rules are kept on the page: sans is the app speaking, serif is a person's draft, mono is a file. The pear highlighter marks the page's own headlines, and in the Delu scene the five underline styles are drawn under a real draft as you scroll, each with its question.
- **Nav:** N9 edge-aligned minimal. The mark on the left, one beta button on the right, nothing between.
- **Footer:** Ft5 statement. One closing line, then small print.
- **Enrichment:** real 2x captures of the app as plain figures (rounded, one soft shadow, no drawn window or phone frame), plus two moments rebuilt in HTML where motion explains them better: Delu's questions and the command panel.

**Hallmark · v1.1.0**

- **Macrostructure** · bespoke: eight single-idea moments, scroll-led
- **Theme** · custom (vibe: "paper pad, one highlighter, asleep and dreaming" · paper oklch(97.5% 0.008 85) · accent oklch(91% 0.17 108) pear · Bricolage Grotesque + Newsreader, Geist Mono for files)
- **Enrichment** · real app captures as figures; two HTML recreations
- **Sections** · Hero · Meet Delu (ends with the Add AI card) · It never writes · Graph · Speed · Your files · Beta · Footer
- **Motion** · scrubbed scene · rise-in · drawn line
- **Slop test** · all gates pass after the build, with the listed departures (see the end of this file)
- **Diversification** · first Hallmark run in `site/`

## Sections

1. **Hero.** "You write. It asks." in very large type, left-biased, the sleeping pad beside it. One sentence introduces the product. Below, the app itself: the editor with one question open and its three answers showing. Phones get the phone layout with the same question in a sheet.
2. **Meet Delu.** Introduces Delu by name. A draft paragraph in the writer's serif stays in place while you scroll; five underlines are drawn under five claims, one at a time, and each brings its question. On phones and with reduced motion the same content is a still, finished page.
3. **It never writes.** The pear pad at full size, with its turned corner and sleeping face. The buttons other tools have are struck out. Nothing else: the hero picture already shows the three answers.
4. **Graph.** Night background. The whole library as dots and lines, then the same view with only the tensions left.
5. **Speed.** One claim and a command panel that finds a note as fast as the letters land. No facts list, no benchmark table.
6. **Your files.** A folder listing in mono. No account, no telemetry.
7. **Beta.** "Where it runs." and a table: platform mark, name, status (Internal beta or Coming soon). No beta notes page. A download button appears only when `betaUrl` is set.

## Type

| Role | Face | On the page |
| --- | --- | --- |
| The app speaking | Bricolage Grotesque (variable), 400 and 760 | headlines, body copy, buttons, Delu's questions |
| A person's draft | Newsreader (variable), 400 | the sample essay, quoted earlier notes |
| A file | Geist Mono 400 | paths, file names, key caps |

Fluid scale built the Utopia way: 17 px at a 360 px viewport to 20 px at 1440 px, ratio 1.2 to 1.3, as `--step--1` to `--step-7`. Space is the matching Utopia scale (`--space-3xs` to `--space-4xl`, plus pairs such as `--space-l-2xl`). Nothing jumps at a breakpoint; breakpoints only change layout.

Headlines are roman, weight 760, tracking -0.03em, line height 0.98 to 1.05. The hero line is 19 characters, so it may use the largest step.

## Colour

All values are OKLCH tokens in `src/styles/tokens.css`, copied from `design/design-notes.md` §3. One theme: the page is art-directed chapter by chapter (paper, pear, night), so it does not swap with the system setting.

- **Paper and ink** carry almost everything.
- **Pear** is the highlighter: headline marks, the primary button, and one whole chapter (the pad).
- **The five annotation hues** appear only where the app uses them: an underline, a small glyph tile and a label, in the Delu scene.

## Motion

GSAP with ScrollTrigger, set up through `gsap.matchMedia()`.

- **Scrubbed scenes** (60 rem and wider, motion allowed): the hero picture settles into place; the Delu scene is pinned while the five questions arrive; the Graph crossfades to tensions.
- **Rise-in:** a block fades up 24 px once, when it first enters. Never again.
- **Drawn line:** highlighter marks, underlines and strike-throughs draw left to right. Each is driven by one custom property (`--d`, 0 to 1) that feeds a `scaleX` or a `clip-path`.
- Nothing that changes layout is animated: only `transform`, `opacity`, a clip and one tint. Three easings, named as tokens. No loops, no parallax, no cursor effects.
- **After a jump** (an anchor link, the End key) everything already behind the reader appears at once, so no one lands on an empty screen.
- **Short windows:** pinned scenes also need 35 rem of height; below that the page uses the one-shot layout.
- **Reduced motion:** no GSAP scenes at all. Every section is laid out complete and still; the Delu scene shows all five questions in a list.
- **No JS:** the same still page. Hidden-before-reveal states exist only under a `.motion` class that the script adds, and a timer removes it if the script fails.
- **Phones:** no pinning or scrubbing below 60 rem; one-shot rise-ins and drawn lines only.

## Departures from Hallmark, and why

| Hallmark says | This page does | Reason |
| --- | --- | --- |
| Ask the three context questions | Inferred them and stated them above | The brief answers all three; the coordinator cannot see this terminal |
| No scroll-scrubbed animation; IntersectionObserver only | Three scrubbed scenes with ScrollTrigger | The brief asks for immersive GSAP scroll motion. Kept to wide screens, with a complete still layout |
| Accent under about 5 % of a view | One chapter is the pear pad | The brief asks for more pop than the app. The pad is the logo at full size, used once |
| One accent, two at most | Five annotation hues in one scene | They are the product: each kind of question has its own underline and hue |
| `tokens.css` at the project root | `src/styles/tokens.css` | Astro only bundles files under `src/` |
| Dark mode follows the system | One art-directed theme | Captures and chapters are composed for one look; a second set would double the pictures |

| No re-drawn UI | The command panel and Delu's question cards are HTML | The brief allows rebuilding UI moments in HTML or SVG. Neither draws a window, browser or phone frame |
| The outlined wordmark from `design/logo` | The symbol's paths, with the name set as text in Bricolage Grotesque 700 | The outlined lockup still spells the name as two words; the product is "Delupad" |

## Slop test

Run on the finished build (Hallmark `references/slop-test.md`, 58 gates).

**Pre-emit critique:** Philosophy 5 · Hierarchy 4 · Execution 4 · Specificity 5 · Restraint 4 · Variety 5.

**Result: every gate passes, with two recorded departures** (gate 23, accent footprint on the pad chapter; gate 47, read strictly, for the HTML command panel). Both are in the table above.

What was checked, and how:

- **Layout safety (34, 49, 50 to 57):** no horizontal scroll and no element past the edge at 320, 360, 375, 390, 414, 768, 1024, 1280, 1440 and 1920 px, measured in the browser. Buttons and links never wrap. Every link and button is at least 40 px tall.
- **Type (37, 38a, 51):** three families. No italic anywhere. Display type wraps inside long words if it must.
- **Colour (7, 22, 40, 41, 48):** every colour is an OKLCH token in `tokens.css`; no pure black or white, no zero-chroma grey. Text on pear uses the pear ink. The night chapters set their own ink.
- **Chrome (42 to 45):** nav is the mark and one button; footer is one line; the hero fits a 1280 by 720 window with its headline, sentence and button showing; the only decoration in the hero is the product's own mark.
- **Honesty (46):** no numbers that the product has not earned. The speed section makes three plain claims and shows no benchmark.
- **Motion (10 to 15, 27):** named properties only, no overshoot, focus rings appear at once, and reduced motion or no JS gives the complete still page (checked: nothing hidden, no pins, all marks drawn).

Fixed during the test: the small glyph tiles now use each hue's ink for contrast; the quoted earlier note lost its tinted box (a card inside a card); the pinned draft scales with window height so it never runs past the fold.

## Final pass (14 Dec 2026)

The owner picked this page and asked for less copy: show, don't tell. What changed:

- Body copy cut from Meet Delu, It never writes, Graph and Speed; the scene, the struck buttons, the crossfade and the typing panel carry them. Every line kept is listed in COPY.md with the reason.
- The four feature cards are gone, and so is the Focus section that briefly replaced them (a still of Focus mode reads as a broken, greyed-out page). The beta notes page and the long beta paragraph became a six-row table.
- The Speed facts list is cut; the typing panel carries the section.
- Every capture was retaken from main 54108318e on a cleared origin, so the hero shows its whole frame again, meta line included.
- Hero: one composed moment instead of the whole window. A short draft in the writer's serif, the claim underlined in the Counterpoint blue word by word, then the question card slides up with two of its actions (Fair point, Argue back). Built from the same parts as the Meet Delu scene, so it matches the app's card, kind label and buttons; with reduced motion or no script it is the finished frame. The real full screenshot moved into Meet Delu, under the scene, captioned "In Delupad"; the phone version stops above the swipe hint so no line is cut.
- Footer: "Made by Delupad contributors" (example.com, same tab) in the links row, and one small line under it: "This site counts anonymous clicks. The app sends nothing."
- Speed: the heading, one outcome line ("Never stutters, even on an old laptop. Your battery barely notices.") and a small footnote naming GPUI and Zed. No facts list.
- Graph on phones: the shrunken desktop capture is gone. Phones get one real tension drawn in SVG at phone size, with a two-chip switch (Every link / Only tensions, 44 px targets). The plum line draws in when Only tensions is chosen; until the first tap the view moves between the two by itself while on screen. With reduced motion it starts on Only tensions and does not move by itself; with no script the switch is hidden and Only tensions shows.
- Meet Delu ends with the app's Add AI rows rebuilt in HTML (five providers, all "Not connected") beside one line: "Use your own AI, or none. Nothing is sent until you say yes." It sits on the scene's paper, after the pinned draft, so it reads as part of meeting Delu rather than as a section of its own; on phones the line sits above the card and the status column drops below 384 px.
- `.pad__title` is capped at 12vw so "everything." no longer breaks at 360 px.

## Phones: questions carousel, app collage, underline links (14 Dec 2026)

- **Questions carousel** (below 60em): the five question cards are one native scroll-snap row (`scroll-snap-type: x mandatory`), each card `min(84%, 24rem)` wide so the next one peeks. Dots under the row follow the swipe. Cards are focusable (`n of 5: kind`), and the arrow keys move between them, inside a labelled region. GSAP only staggers the cards in (x 64 px → 0, 0.12 s apart, once). With reduced motion or no script there is no entrance and the row still scrolls; with no script the dots stay hidden.
- **App collage** (below 40em): the real Delupad screenshot is too tall for a phone, so it becomes two 3x crops: the underlined paragraph, then the Counterpoint question with its buttons, offset to the right with a deeper shadow. They arrive one after the other (0.35 s apart). Each is under a third of a 390×844 screen, and no crop cuts a word or a control. Desktop keeps the full window.
- **Underlines link to their questions**: each underline in the Meet Delu draft is a link to its card (`#q-n`). The hit area grows to about 44 px with padding, so the text does not move. A click scrolls smoothly to the card (instantly with reduced motion): on desktop to the point in the pinned scene where that card is showing, on phones to the carousel, snapped to that card. The card then pulses once in its kind's tint and takes focus. With no script the plain anchor still jumps.
- **Image quality**: UI captures are encoded at AVIF 78 and WebP 90 (were 55 and 78), so text edges stay crisp at 3x. The srcset widths run to 2880 px. Lighthouse after the change: mobile 99/100/100/100 (LCP 1.1 s), desktop 100 on all four.

## Question cards match the app (14 Dec 2026)

- Every question card (hero, carousel, pinned scene) uses the app's open-note card: `--raised`, a 1 px `--rule-2` border, radius 10, the note whisper shadow (`--shadow-note`, 0 1px 2px), and padding 12 14 12 12 (design-notes §2, mockup `.mn.is-active`). The pinned desktop scene keeps its larger padding and type and adds the soft shot shadow.
- Head row: glyph (20 px, 26 in the pinned scene), title, and "n of 4" in muted mono on the right, on the title's first baseline. A fallacy's name sits under the title.
- One left edge: title, body, quote and thread all start at the glyph width plus 8 px, as in the app (28 px).
- `text-wrap: pretty` on titles, questions and the thread, so no line ends on one word.
- Carousel: each card is `100% + gutter − gap − 32px` wide, so the next card peeks 32 px (its border and glyph, never part of a word) at every phone width. Cards in the row share the tallest card's height (flex stretch).
- Argue back: inside the Strongest opposing view card, as in the app. The writer's line is serif, Delu's answer sans, each with a small mono label (YOU, DELU).

## Meet Delu: one question at a time (14 Dec 2026, owner)

- **One card, never ghosts, nothing moves.** All four cards share one grid cell and the reply and answer only change visibility, so the card's box always holds the tallest kind; the inactive ones are invisible. What the reader sees as the card is a pseudo-element surface whose height follows what is on it (`--card-h`, set by the player) and glides over 280 ms; on phones pause and Next ride with it on a transform (`--card-lift`). No layout changes after first paint: the page sets a `js` class on `<html>` in the head, so CSS lays out the player's first frame (first paragraph and first card marked in the HTML) before any script runs. Measured: CLS 0 at 390 and 1440 through load, the entrance, the first play and the first kind switch.
- **Wide screens:** the draft on the left, the question column on the right. The column header is "n of 4" with pause and Next (44 px pills), then four kind chips with a thin progress bar under each (tinted chip for the open kind). The card moves to sit level with its underline, clamped inside the essay's height; the active underline gets its tint, which connects the two.
- **Phones:** the old hero picture. The essay card shows only the paragraph with the open underline, top-aligned at a constant padding. The card's visible surface fits that paragraph and glides (280 ms) when the paragraph changes; the question card rides up under it on a translate. The boxes underneath keep the tallest paragraph and kind, so nothing below the section ever moves. The question card overlaps the essay card's bottom edge with the hero's offset and shadow. The card holds everything: "n of 4" and thin segment tabs in its header, the title and question, the argue-back, then pause and Next as 44 px icon buttons at its bottom right. Swipe changes kind.
- **Argue-back** as in the app mockup (`.thread`): a rule above, speaker names in small sans (650, ink-3), your reply in the draft serif on a light tint, Delu's answer in sans. One left edge for title, question and thread on phones; "Fallacy · appeal to motive" on one line at every size.
- **Entrance:** the draft and the question block rise with the page's GSAP entrance (0.8 s, the page ease, 0.08 s stagger); the player starts only once it lands. Reduced motion: no entrance.
- **Hero:** the product picture is gone; the headline, lede, buttons and the mascot carry it, with a tighter bottom padding.
- **Start state:** the player always opens at kind 1 and starts the first time the card is at least 60% in view after the entrance; no clock runs before that, and the frame loop stops itself whenever nothing can move. Off screen it pauses and resumes where it was. Underline taps no longer write `#q-n` into the URL (a reload used to open on that kind), and a page restored from the back/forward cache starts over at kind 1.
- **No script:** `html:not(.js)` shows the whole essay and the first kind, finished; the player controls are hidden.
- **Entrance and start (owner, 14 Dec 2026):** the question card has its own entrance trigger (its top at 85% of the screen), so on phones it does not arrive off screen. The player starts the moment that entrance lands, if at least half of the visible card is on screen (not half of its box, which also holds room for longer kinds). The entrance keeps its final transform: clearing it handed the cards back to the stylesheet's start state, and both dropped 24 px when the entrance ended.
- **Fonts:** local fallback faces carry size-adjust and ascent/descent overrides measured from the web fonts (Newsreader against Times New Roman, Bricolage Grotesque against Arial), and the essay serif is preloaded, so a late font does not reflow the essay.
- **Hero text:** visible from the first frame; it only rises into place. It is the page's largest paint, and waiting for the motion script to reveal it cost about 2 s of LCP on a throttled phone.
