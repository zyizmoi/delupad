# Delupad landing page: design direction

Written following the Hallmark skill (v1.1.0). Where the task brief and Hallmark pull in different directions, the brief wins and the departure is listed at the end.

## Pre-flight

- `site/` was empty when the page was first built: no framework, tokens or motion library to keep. The product has a locked visual system in the repo (`DESIGN.md`, `design/design-notes.md`, `design/logo/`): warm paper, ink, one pear highlighter, Bricolage Grotesque, Newsreader, Geist Mono. The page takes its colours and faces from there and nothing else.
- Hallmark introduced: page structure, a fluid type and space scale, motion, and the slop-test gates.

## Design context (from the brief)

- **Audience:** people who think by writing (essayists, researchers, students, engineers with a notes habit) who have never heard of Delupad or Delu.
- **Use case:** understand in one scroll what makes it different (the AI asks, it never writes), then take the beta step.
- **Tone:** playful, on a sparse and confident frame. Apple's product pages for the pacing; the sleeping pad for the whimsy.

## Picks

- **Route:** custom, bespoke depth. No catalog theme or macrostructure is used. Every universal slop-test gate still applies.
- **Structure:** nine single-idea moments, each with one idea and one picture. Background changes mark the chapters: paper, the pear pad (bench), night, paper.
- **The central idea:** *the page is read the way Delupad reads you.* The app's three type rules are kept on the page: sans is the app speaking, serif is a person's draft, mono is a file. The pear highlighter marks the page's own headlines, and in the Delu scene the underlines are drawn under a real draft as you scroll, each with its question.
- **Nav:** N9 edge-aligned minimal. The mark on the left, one beta button on the right, nothing between.
- **Footer:** Ft5 statement. One closing line, then small print.
- **Enrichment:** no app captures. Three moments are rebuilt in HTML and SVG where motion explains them better than a picture could: Delu's questions, the big Graph, and the small working Delupad (find, open, tick, write, link, tag, drag, ask). The file view under *Where do my notes live?* is that same small app's open note as Markdown. Rebuilt UI draws no window, browser or phone frame around itself.

**Hallmark · v1.1.0**

- **Macrostructure** · bespoke: single-idea moments, scroll-led
- **Theme** · custom (vibe: "paper pad, one highlighter, asleep and dreaming" · paper oklch(97.5% 0.008 85) · accent oklch(91% 0.17 108) pear · Bricolage Grotesque + Newsreader, Geist Mono for files)
- **Enrichment** · HTML/SVG recreations: question player, drawn Graph, small app; no captures
- **Sections** · Hero · Meet Delu · Does it write for me? · Graph · Try it without AI · Will it keep up? (thought cloud) · Where do my notes live? · Where does it run? · Footer
- **Motion** · scrubbed pin (Graph, wide and tall windows only) · rise-in once · drawn lines · pad peeks
- **Slop test** · all gates pass, with the listed departures (see the end of this file)
- **Diversification** · first Hallmark run in `site/`

## Sections

1. **Hero.** "You write. It asks." in very large type, left-biased, the sleeping pad beside it. One sentence introduces the product. Two jumps: Meet Delu, and Try it without AI.
2. **Meet Delu.** "Delu, the AI reader in Delupad, asks what a good editor would." A draft paragraph ("A home for everyone") stays in place while its four questions arrive one at a time, each argued back once. The pad peeks over the draft's corner at each new question.
3. **Does it write for me?** "Never." The buttons other tools have (Rewrite, Continue writing, Make it shorter) are struck out one by one. Below, the one provider line (gated by `localAi`) and "Nothing is sent until you say yes."
4. **Graph.** Night background. Ten opinion-piece notes drop in, links draw between them, then the two tensions (fair housing against green land; flying less against travel) pull taut. In a wide tall window heading and switch sit in a column on the left and the drawing stays large on the right (in every state, arrival included, so the pin engages with no reflow); the whole section pins while it plays and the switch seeks within the pin. Note names never render below 15 px (quotes 14 px) at any width: the label size follows the drawing's on-screen width. Phones get the tall drawing, played once, resting on Every link as in D.
5. **What can I do without AI?** A small working Delupad with eight everyday notes: find with ⌘K, open, tick to-dos, write a line, link with @, tag with #, drag notes on the map. Below it, *Asked this before? See where.* with three question chips; choosing one puts it in the open note and shows the same question, in other words, in its older note. The "No LLM required" lines always show; `localAi` governs only the local model line.
6. **Will it keep up?** "Opens before you lose the thought, and stays light on battery." plus the Rust, GPUI and Zed line. Beside the text, four thought bubbles (`SpeedSlot.astro` draws the geometry on the server, `scripts/speed.ts` plays it). The scene is a pure function of time: one `gsap.ticker` callback per frame writes `transform`, `d` and `opacity`, with no tweens and no measuring; motion is closed-form damped springs. The bubbles fill the column from near its top edge to near its bottom edge and are alive from the first frame: each bobs, sways and tilts at its own tempo, and its trail lags. Each carries one point of the sample draft ("homes on old car parks" / "close to a bus stop" / "no taller than the street" / "a share for local families"). Then the page comes in hot from below the section edge with a tilt and a stretch, hits the lowest bubble (it squashes against the page edge, bulges at the sides and is thrown up), and the knock runs up the chain, later and weaker, each bubble with its own turn and path. They never settle: every landing bumps the rest again, a bubble whose turn is near leans towards the page, and the outline wobbles like jelly (lobes out of step, damped) while the text stays readable. The words are the bubble's own text, peeled off word by word, one stream: the next thought's first words leave while the last words of the previous one are still in the air, the tempo rises, and at no moment between arrival and the last word is the air empty. Each thought takes its own round sweep down the blank column along the sheet's right edge and turns onto its writing line, never crossing a printed line; words are night ink above the page's top edge and paper ink on it. Each landing lifts the page one line springily, and the emptied bubble breaks into its own uneven lobes (the cloud's own circles) that fly off and are gone fast. The dog ear is the mirror image of the cut corner, with the same proportions as the Delupad mark's ear and the tone of the paper's back; it flaps about the crease with both ends fixed after the arrival and after each landing, and ends exactly closed. The scene ends high, filling the column to the section's bottom edge, with four real Newsreader lines evenly spread and the caret after the last. Page arrival to last word is about 1.8 s, the bubbles alone about 0.95 s. It plays once, well in view; a fast scroll past it, a resize, reduced motion or no JavaScript leave the finished page (no bubbles). Below the text on a phone, same sequence smaller, and the top bubble stays below the sentence above.
7. **Where do my notes live?** The small app's open note as a folder tree and as plain Markdown, updated live as the visitor works above. The pad is back asleep by the closing line; its z's arrive once.
8. **Where does it run?** A table: platform mark, name, status (Closed beta, by invitation, or Coming soon). Windows and iOS are Coming soon. A download button appears only when `betaUrl` is set.

## Type

| Role | Face | On the page |
| --- | --- | --- |
| The app speaking | Bricolage Grotesque (variable), 400 and 760 | headlines, body copy, buttons, Delu's questions |
| A person's draft | Newsreader (variable), 400 | the sample essay, quoted earlier notes, bench note bodies |
| A file | Geist Mono 400 | paths, file names, key caps |

Fluid scale built the Utopia way: 17 px at a 360 px viewport to 20 px at 1440 px, ratio 1.2 to 1.3, as `--step--1` to `--step-7`. Space is the matching Utopia scale (`--space-3xs` to `--space-4xl`, plus pairs such as `--space-l-2xl`). Nothing jumps at a breakpoint; breakpoints only change layout.

Headlines are roman, weight 760, tracking -0.03em, line height 0.98 to 1.05. The hero line is 19 characters, so it may use the largest step.

## Colour

All values are OKLCH tokens in `src/styles/tokens.css`, copied from `design/design-notes.md` §3, plus two night tokens the drawn Graph needed (`--plum-night` for tension lines on night, `--night-3` for tiles on night). One theme: the page is art-directed chapter by chapter (paper, pear, night), so it does not swap with the system setting.

- **Paper and ink** carry almost everything.
- **Pear** is the highlighter: headline marks, the primary button, the pad, and the bench's asked-before chapter.
- **The five annotation hues** appear only where the app uses them: an underline, a small glyph tile and a label, in the Delu scene.

## Motion

GSAP (core and ScrollTrigger, the only plugins imported) through `gsap.matchMedia()`. GSAP 3.13 made every plugin free, DrawSVG and SplitText included (https://gsap.com/blog/3-13), but the page imports only what it uses: drawn lines use `pathLength="1"` with stroke-dashoffset, and the underlines are word spans rendered by the server.

| Moment | Trigger | What moves | Reduced / no JS |
| --- | --- | --- | --- |
| Hero entrance | Load, once | Text rises into place, the mark draws, the pad tips in and its corner folds down, z's arrive one by one | Still: everything simply there |
| Rise-in | Entering the viewport, once | A block fades up 24 px; highlighter marks draw once | Still |
| Delu underlines | Draft arrives, once | Each underline draws word by word; the open one tints | Drawn, still |
| Question player | In view, then questions in turn | The card follows its underline; your reply lands, a beat, Delu answers; the pad peeks at each new question | Every kind opens finished; no peek |
| Struck buttons | Entering, once | Rewrite, Continue writing, Make it shorter struck out one by one | Struck, still |
| Graph arrival | Entering, once | Notes drop in and settle with a small uneven bounce; links draw; tag tiles pop | Drawn, still |
| Graph pin (wide, at least 52 rem tall only) | Scroll through the pin | The whole section pins and fills the window (heading and switch stay in view, spacing compacts as it engages by transform only); tensions draw and pull taut (end notes pulse once), then only the tensions are left. The switch seeks within the pin | No pin; the switch only |
| Graph on phones | Entering, once | The same beats, faster, resting on Every link with the tensions drawn, as in D | Every link, still; switch works |
| Small app | The visitor's own actions | A note settles in, a tick pops, a fresh line draws, two questions slide together and their rope draws; pointing at a map note nudges its neighbours, dragging moves it and its lines | State changes at once, no responses |
| Files | Entering, once | Tree rows tuck in one by one; the pad by the closing line goes back to sleep (z's arrive once) | Still |
| Thought bubbles (four) | Section well in view, once (one timeline) | Bubbles breathe, tilt and drift from their first frame; the page enters hot from below with a tilt and a stretch, touches the lowest bubble and shoves the chain up with a squash and a wobble each; the words peel out, dive down the page's blank right gutter, turn and slide onto the writing line left to right with a small press, each emptied bubble breaking into lobes while the page springs one line taller and carries the written lines up. Caret after the last line. Then still | The finished page alone: four lines and the caret, no bubbles |
| Footer | Entering, once | The pad in the footer logo peeks once; hovering it lifts it 2 px (CSS) | Still |

Rules kept everywhere:

- Only `transform`, `opacity`, a clip and stroke offsets move. Nothing changes layout; measured CLS 0 on load and through a full scroll at 1440 and 390.
- Nothing loops at rest, and every scene stops when its section leaves the screen or the tab hides. A visitor's own action interrupts any running response and always wins (the Graph switch seeks the pin; bench actions are instant).
- Small things may overshoot (notes dropping in, a tick, the pad's corner); panels and text never do. Three named easings (--ease-out, --ease-in, --ease-in-out), plus the small spring curves the app itself uses for ticks and drops.
- Text is never hidden longer than its entrance. Starting states exist only under a `.motion` class the gate script adds, and a timer removes it if the motion script never sets its scenes up.
- After a jump (an anchor link, the End key) everything already passed appears at once: the Graph's arrival plays out unseen above, so the drawing above is finished, never blank.
- At most one pinned scene, only in a window at least 77.5 rem wide and 52 rem tall (wide enough that the two-column drawing keeps its labels at 15 px, tall enough to hold it); none on phones. Phones get the same beats played once, not nothing. The two motion branches partition every window size exactly (the wide condition and its complement), and the 4 second guard in Base.astro stays armed until the scenes are set up, so nothing can stay hidden if motion setup fails. Verified by a width sweep (320 to 2560 in steps of 64 at five heights, resizing between sizes) asserting every text ends at full opacity.
- Reduced motion: no scenes at all. Every section is laid out complete and still, the player opens every kind finished, and the Graph switch still works. No smooth-scroll hijack either way.
- No JS: the same still page, with the static bench, pair, tree and file view rendered from `bench-data.ts`.

**The reduced-motion card fault, fixed.** With reduced motion the question card used to lose its white background for about 0.3 s at each switch: the reduced 1 ms transitions left the thread parts hidden while the player measured the card, so its surface was sized without them until the 300 ms re-measure. Now, under reduced motion, the thread is always visible and neither the card nor anything in it transitions (`transition-property: none`), so the player's first measure is final. Verified in Chromium: at each switch the surface height matches the content height within 2 px at once.

**Weight (15 Dec 2026, this build).** JavaScript 54 KB gzip in total (motion bundle 47 KB including GSAP core and ScrollTrigger, bench 5 KB, player 3 KB), against a 90 KB aim. First-load transfer on localhost: 287 KB of resources plus 45 KB of document, uncompressed (fonts, the share picture's siblings and the bundles); the whole `dist/` is 260 KB gzip. Before this build the same measures were 48 KB JS gzip and 4.24 MB total gzip, almost all of it app captures the page no longer uses. No long task over 100 ms on load or scroll in Chromium at 1440 or 390; no request to any other host.

## Departures from Hallmark, and why

| Hallmark says | This page does | Reason |
| --- | --- | --- |
| Ask the three context questions | Inferred them and stated them above | The brief answers all three; the coordinator cannot see this terminal |
| No scroll-scrubbed animation; IntersectionObserver only | One scrubbed, pinned Graph scene, wide tall windows only | The brief asks for immersive GSAP scroll motion. Kept to one scene, with a complete still layout and a switch that seeks within it |
| Accent under about 5 % of a view | Pear chapters (the bench's asked-before, the pad) | The brief asks for more pop than the app. Pear is the product's own highlighter, used in chapters, not decoration |
| One accent, two at most | Five annotation hues in one scene | They are the product: each kind of question has its own underline and hue |
| `tokens.css` at the project root | `src/styles/tokens.css` | Astro only bundles files under `src/` |
| Dark mode follows the system | One art-directed theme | Chapters are composed for one look; a second set would double the work |

| No re-drawn UI | The question player, the Graph and the small app are HTML/SVG | The brief allows rebuilding UI moments in HTML or SVG. None draws a window, browser or phone frame, and the recreations keep the app's own card shapes, colours and words |

## Slop test

Run on the finished build (Hallmark `references/slop-test.md`, 58 gates).

**Pre-emit critique:** Philosophy 5 · Hierarchy 4 · Execution 4 · Specificity 5 · Restraint 4 · Variety 5.

**Result: every gate passes, with the recorded departures above** (accent footprint on the pear chapters, the HTML recreations, the one pinned scene).

What was checked, and how (15 Dec 2026, Chromium, WebKit and Firefox):

- **Layout safety (34, 49, 50 to 57):** no horizontal scroll and no element past the edge at 320, 360, 390, 768, 1024, 1280x600 and 1440 px, measured in the browser through a full scroll down and up, plus a resize in the middle of the pinned Graph. Buttons and links never wrap. Every interactive hit area is at least 44 px (nav button, question tabs and controls, Graph switch, bench rows, chips, map notes, to-do rows).
- **Type (37, 38a, 51):** three families. No italic anywhere. Display type wraps inside long words if it must.
- **Colour (7, 22, 40, 41, 48):** every colour is an OKLCH token in `tokens.css`; no pure black or white, no zero-chroma grey. Text on pear uses the pear ink; the night chapters set their own ink. Key pairs measured AA in the browser.
- **Chrome (42 to 45):** nav is the mark and one button; footer is one line; the hero fits a 1280 by 720 window with its headline, sentence and buttons showing; the only decoration in the hero is the product's own mark.
- **Honesty (46):** no numbers anywhere. The keep-up section makes plain outcome claims and names Rust, GPUI and Zed without a single figure. Windows and iOS say Coming soon because there is no build; macOS, Linux and Android say Closed beta, by invitation.
- **Motion (10 to 15, 27):** named properties only, small overshoot only on small things, focus rings appear at once, and reduced motion or no JS gives the complete still page (checked: nothing hidden, no pins, all marks drawn, bench and file view rendered). Scrolling the whole page at normal speed and fast, up and down, produced no console errors in Chromium, WebKit or Firefox.

Fixed during the test: the bench's found-pair no longer arrives taller than its reserved space (it is server-rendered and re-rendered in place, so the page does not move); the reply thread now lands behind the card surface's growth, so no line ever shows below the card edge mid-animation; the Graph pin now needs 52 rem of height, so a short window gets the one-shot drawing instead of a clipped pin; the pin takes the whole Graph section (heading and switch in view, measured with the drawing's bottom inside the viewport) and the arrival plays scrubbed just before it, so the stage is never empty when the section arrives.
