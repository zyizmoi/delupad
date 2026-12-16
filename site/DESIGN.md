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
- **Footer:** Ft5 statement. One closing line, then small print. No link under the closing line: the platform table is right above it.
- **Enrichment:** no app captures. Three moments are rebuilt in HTML and SVG where motion explains them better than a picture could: Delu's questions, the big Graph, and the small working Delupad (find, open, tick, write, link, tag, drag, ask). The file view under *Where do my notes live?* is that same small app's open note as Markdown. Rebuilt UI draws no window, browser or phone frame around itself.

**Hallmark · v1.1.0**

- **Macrostructure** · bespoke: single-idea moments, scroll-led
- **Theme** · custom (vibe: "paper pad, one highlighter, asleep and dreaming" · paper oklch(97.5% 0.008 85) · accent oklch(91% 0.17 108) pear · Bricolage Grotesque + Newsreader, Geist Mono for files)
- **Enrichment** · HTML/SVG recreations: question player, drawn Graph, small app; no captures
- **Sections** · Hero · Meet Delu · Does it write for me? · Graph · Try it without AI · Will it keep up? (thought cloud) · Where do my notes live? · Where does it run? · Footer
- **Motion** · rise-in once · drawn lines · scenes that play once when seen (Graph, thoughts) · pad peeks · nothing pinned or scrubbed
- **Slop test** · all gates pass, with the listed departures (see the end of this file)
- **Diversification** · first Hallmark run in `site/`

## Sections

1. **Hero.** "You write. It asks." in very large type, left-biased, the sleeping pad beside it. One sentence introduces the product. Two jumps: Meet Delu, and Try it without AI.
2. **Meet Delu.** "Delu, the AI reader in Delupad, asks what a good editor would." A draft paragraph ("A home for everyone") stays in place while its four questions arrive one at a time, each argued back once. The pad peeks over the draft's corner at each new question. In one column the draft and the question card keep the height of the tallest question, so the tabs, Pause and Next never move under the finger; in two columns the card still slides level with its underline.
3. **Does it write for me?** "Never." The buttons other tools have (Rewrite, Continue writing, Make it shorter) are struck out one by one. Below, the one provider line (gated by `localAi`) and "Nothing is sent until you say yes."
4. **Graph.** Night background, the section at its natural height. Ten opinion-piece notes and their links, with two tensions (fair housing against green land; flying less against travel). When the drawing comes into view the notes drop in, the links draw and the two tension lines are drawn once, each with its "≠" mark landing. It rests on Every link; "Only tensions" is the visitor's choice and scrolling never changes it. From 60 rem the heading stands at the top left in two lines ("What if my / notes disagree?", at the same step as the other headlines), the sentence and switch beside it, and the wide drawing under both, at most 68.5 rem wide; below that they stack over the tall drawing, at most 26 rem wide. The drawing's arrival stops if the section leaves the screen: it is finished at once. Note names never render below 15 px (quotes 14 px) at any width: the label size follows the drawing's on-screen width. No label touches another label, a mark or the window's edge.
5. **What can I do without AI?** A small working Delupad with eight everyday notes: find with ⌘K, open, tick to-dos, write a line, link with @, tag with #, drag notes on the map with the mouse (a finger on a note scrolls the page). In one column the note is as tall as its words. Below it, *Asked this before? See where.* with three question chips; choosing one puts it in the open note and shows the same question, in other words, in its older note. The two cards are the same height and carry no button. **Every control shows its effect where the visitor is, or goes somewhere.** Opening a note moves nothing: the note keeps the height of the longest one, the browser's scroll anchoring is off inside it, and a question chip stays under the pointer while its question goes into the note. The "No LLM required" lines always show; `localAi` governs only the local model line.
6. **Will it keep up?** "Opens before you lose the thought, and stays light on battery." plus the Rust, GPUI and Zed line. Beside the text (below it in one column), four thought bubbles and a page that is a small Delupad editor (`SpeedSlot.astro` draws the geometry on the server, `scripts/speed.ts` plays it). **Order: the thoughts appear, the page shoots up, the thoughts flow onto the page.** Nothing of the scene is painted before it starts: no bubble and no word. It starts once, when about 60 % of the drawing is on screen at any window height (scrolled to fast, as soon as that much is visible). The four thoughts pop in one after the other, 65 ms apart, from nothing to full size with a lively overshoot, all there after about 0.35 s; each bobs, sways and tilts and carries one point of the sample draft ("homes on old car parks" / "close to a bus stop" / "rents people can afford" / "a garden to share"). After a beat of about 0.35 s **the page bursts in and throws the thoughts**. It is an impact, not a push:

   - **The page** goes from below the edge to its place in about 0.1 s at one speed that nothing takes from it, drawn out 7 % upward, shoots about 6 % over, is flattened for a moment, snaps back and stands still 0.22 s after the first touch.
   - **Hit stop:** at the first touch everything holds for two frames (35 ms) with the lowest thought squeezed flat on the page. Then it lets go, and the blow runs up: the second thought is struck within 25 ms, the third within 55, the top one within 90.
   - **Thrown:** the thoughts leave at about 3.5 times the speed of a gentle push and lose it fast (half about every 0.1 s), then drift and bounce on what is left, off each other, the edges and the ceiling with a restitution of 0.75.
   - **Shape:** a hit squeezes an outline 42 % flat at once, speed draws it out up to 28 % along its way, and it wobbles two or three times. It turns up to 27° and back. Words may be hard to read for these 150 ms, and are readable again before they leave.
   - **The room:** the drawing (never the text beside it or the page's scroll) jolts 6 px up and is still after 0.16 s. No flash, sparks or lines.

   **Then 0.4 s from the first touch in which nothing is absorbed**: no word leaves and no thought shrinks. The thoughts are soft bodies with weight (`scripts/thoughts-sim.ts`, a small solver of our own, no physics library) whose collision outline is the drawn one, squeeze and stretch included. The flight is worked out once at a fixed step and played back by time, so it is the same on every run and at any frame rate, and only transforms are written.

   **Absorbed while moving.** From 0.4 s the words leave, the lowest thought first, the next following 0.24 s later, without a gap. A thought gets smaller and lighter with every word (the others push it about more easily) and keeps its speed. A word first slips out over the top (upper line) or underneath (lower line), then keeps the thought's speed into the gutter on the page's right, down it and onto the writing line; once clear of its thought it passes under all of them, so no word lies on another's text. Each landing lifts the page one line. What is left of an empty thought is drawn down into the page's top edge and swallowed, and the edge gives a little. The last word is down by about 1.6 s after the hit.

   A word is night ink wherever it is not over the page: the page-ink copy is clipped to the page's real edge from the first painted frame, and everything night-side ends at that edge. The scene ends with four list lines and the caret, which blinks three times and rests; then nothing moves. Scrolled off screen mid-scene, a resize that swaps the drawing, reduced motion or no JavaScript leave the finished page. In one column the thoughts are staggered in two columns with their trail dots pointing outward: before the page arrives no cloud touches another, every word lies inside its own outline (with a gentler pop), and cloud text at rest is at least 13 px from 320 wide. The small dots are drawn under every thought.
   - **One column from 37.5 rem:** the editor stops at 35 rem, centred like the Graph's tall drawing, with its bar at the desktop size; the thoughts use the room beside it.
   - **The note's spacing is the app's** (`design/mockup.html`): clear room between bar and title and between tag and first line. The bar's chevron is the app's.
   - **The page is a simplified editor, drawn, never a window:** a slim bar ("Essays › A home for everyone", the small mark at the right, a hairline under it), the note's title in Bricolage bold, one tag "#housing", the four thoughts as a Newsreader list with round bullets, the caret. No traffic lights, frame, sidebar, buttons or dog ear, and no Delu comment. Bar text is at least 13 px on screen. The bar, title and tag arrive with the page; a bullet comes with the first word of its line. It is one image to a screen reader, with one description.
   - **The bottom edge follows the layout switch (60 rem):** in two columns the page runs off the section's bottom edge, at rest too, with free space under the caret. In one column the editor ends inside the night section, one line under the caret, with rounded bottom corners and as much night below it as at its sides; while it rises it is clipped by the section edge. Its height is reserved from the start.
   - **Phones (under 37.5 rem), the finished page (owner, 16 Dec):** one empty line of the list's line height under the last item, the caret staying behind the last word, and more air spread on the 4 px scale (at 390: bar 48 px, 36 px lines, more room above and below the title and under the tag; type sizes unchanged). It rests 60 to 67 px under the text. The thoughts' flight is the one-column one, unchanged; the page is spaced as at 600 px while the words land, so none lands below the section's edge; once the last thought is swallowed it rises the rest of the way and opens out (0.3 s, `extra` and `data-dy` in `speed.ts`). At 768 and wider nothing differs.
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

GSAP core (no plugin imported) through `gsap.matchMedia()`; "once it comes into view" is IntersectionObserver (`scripts/seen.ts`), so a still page asks for no frame, and with reduced motion none at all. GSAP 3.13 made every plugin free, DrawSVG and SplitText included (https://gsap.com/blog/3-13), but the page imports only what it uses: drawn lines use `pathLength="1"` with stroke-dashoffset, and the underlines are word spans rendered by the server.

| Moment | Trigger | What moves | Reduced / no JS |
| --- | --- | --- | --- |
| Hero entrance | Load, once | Text rises into place, the mark draws, the pad tips in and its corner folds down, z's arrive one by one | Still: everything simply there |
| Rise-in | Entering the viewport, once | A block fades up 24 px; highlighter marks draw once | Still |
| Delu underlines | Draft arrives, once | Each underline draws word by word; the open one tints | Drawn, still |
| Question player | In view, then questions in turn | The card follows its underline; your reply lands, a beat, Delu answers; the pad peeks at each new question | Every kind opens finished; no peek |
| Struck buttons | Entering, once | Rewrite, Continue writing, Make it shorter struck out one by one | Struck, still |
| Graph | Drawing comes into view, once | Notes drop in and settle with a small uneven bounce; links draw; tag tiles pop; the two tension lines are drawn once, each "≠" mark landing (end notes pulse once). The switch changes only when the visitor uses it | Drawn, still; switch works |
| Small app | The visitor's own actions | A note settles in, a tick pops, a fresh line draws, two questions slide together and their rope draws; pointing at a map note nudges its neighbours, dragging moves it and its lines | State changes at once, no responses |
| Files | Entering, once | Tree rows tuck in one by one; the pad by the closing line goes back to sleep (z's arrive once) | Still |
| Thought bubbles (four) | About 60 % of the drawing on screen, once | Bubbles pop in one by one with an overshoot, a beat to read, the editor shoots up and throws them into one another, they bounce for a moment, then the words stream onto its list while what is left of each is drawn into the page. The caret blinks three times after the last line. Then still | The finished editor alone, no bubbles |
| Footer | Entering, once | The pad in the footer logo peeks once; hovering it lifts it 2 px (CSS) | Still |

Rules kept everywhere:

- Only `transform`, `opacity` (stroke opacity included), a clip and stroke offsets move; the thought bubbles move by transforms like everything else. Nothing changes layout; measured CLS 0 on load and through a full scroll at 1440 and 390.
- Nothing loops at rest, and every scene stops when its section leaves the screen or the tab hides. A visitor's own action interrupts any running response and always wins (the Graph switch and bench actions are instant).
- Small things may overshoot (notes dropping in, a tick, the pad's corner, the thought bubbles popping in); panels and page text never do. Two named easings (--ease-out, --ease-in), plus the small spring curves the app itself uses for ticks and drops.
- Text is never hidden longer than its entrance. Starting states exist only under a `.motion` class the gate script adds, and a timer removes it if the motion script never sets its scenes up.
- After a jump (an anchor link, the End key) everything already passed appears at once: the Graph's arrival plays out unseen above, so the drawing above is finished, never blank.
- No pinned or scroll-scrubbed scene: every section has its natural height and nothing holds the visitor. The two motion branches (60 rem and up, and below) partition every window size exactly, and the 4 second guard in Base.astro stays armed until the scenes are set up, so nothing can stay hidden if motion setup fails. The Graph and the thought scene are built when within a screen and a half, not at load.
- Arriving without scrolling there (a reload, back or forward, a link): a thought drawing partly in view plays at once, one already passed shows finished. Never an empty space.
- Sizes are all read before any is written, once per load (the player's card and its place). Checked by real wheel scrolling, slow, fast, up again and stopping half-way, at 1352 x 1370, 1440 x 900, 1920 x 1080, 1024 x 1366 and 390 x 844, and by a width sweep asserting every text ends at full opacity.
- Reduced motion: no scenes at all. Every section is laid out complete and still, the player opens every kind finished, and the Graph switch still works. No smooth-scroll hijack either way.
- No JS: the same still page, with the static bench, pair, tree and file view rendered from `bench-data.ts`.

**The reduced-motion card fault, fixed.** With reduced motion the question card used to lose its white background for about 0.3 s at each switch: the reduced 1 ms transitions left the thread parts hidden while the player measured the card, so its surface was sized without them until the 300 ms re-measure. Now, under reduced motion, the thread is always visible and neither the card nor anything in it transitions (`transition-property: none`), so the player's first measure is final. Verified in Chromium: at each switch the surface height matches the content height within 2 px at once.

**Weight (16 Dec 2026, this build).** JavaScript 45 KB gzip in total (motion bundle 37 KB including GSAP core and the thought scene, bench 5 KB, player 3 KB), against a 90 KB aim. A first load of HTML, CSS, JavaScript and fonts is 335 KB raw, 181 KB gzip. Under a four times slower processor the longest task at load was 67 ms at 390 (five runs). No request to any other host.

**Safety headers.** The build writes `dist/_headers` (`src/headers.ts`): a Content-Security-Policy that allows one other host (Cloudflare's visitor statistics) and hashes the inline scripts, Referrer-Policy, X-Content-Type-Options and Permissions-Policy.

## Departures from Hallmark, and why

| Hallmark says | This page does | Reason |
| --- | --- | --- |
| Ask the three context questions | Inferred them and stated them above | The brief answers all three; the coordinator cannot see this terminal |
| Accent under about 5 % of a view | Pear chapters (the bench's asked-before, the pad) | The brief asks for more pop than the app. Pear is the product's own highlighter, used in chapters, not decoration |
| One accent, two at most | Five annotation hues in one scene | They are the product: each kind of question has its own underline and hue |
| `tokens.css` at the project root | `src/styles/tokens.css` | Astro only bundles files under `src/` |
| Dark mode follows the system | One art-directed theme | Chapters are composed for one look; a second set would double the work |

| No re-drawn UI | The question player, the Graph and the small app are HTML/SVG | The brief allows rebuilding UI moments in HTML or SVG. None draws a window, browser or phone frame, and the recreations keep the app's own card shapes, colours and words |

## Slop test

Run on the finished build (Hallmark `references/slop-test.md`, 58 gates).

**Pre-emit critique:** Philosophy 5 · Hierarchy 4 · Execution 4 · Specificity 5 · Restraint 4 · Variety 5.

**Result: every gate passes, with the recorded departures above** (accent footprint on the pear chapters and the HTML recreations).

What was checked, and how (15 Dec 2026, Chromium, WebKit and Firefox):

- **Layout safety (34, 49, 50 to 57):** no horizontal scroll and no element past the edge at 320, 360, 390, 768, 1024, 1280x600 1352x1370 and 1440 px, measured in the browser through a full scroll down and up. Buttons and links never wrap. Every interactive hit area is at least 44 px (nav button, question tabs and controls, Graph switch, bench rows, chips, map notes, to-do rows).
- **Type (37, 38a, 51):** three families. No italic anywhere. Display type wraps inside long words if it must.
- **Colour (7, 22, 40, 41, 48):** every colour is an OKLCH token in `tokens.css`; no pure black or white, no zero-chroma grey. Text on pear uses the pear ink; the night chapters set their own ink. Key pairs measured AA in the browser.
- **Chrome (42 to 45):** nav is the mark and one button; footer is one line; the hero fits a 1280 by 720 window with its headline, sentence and buttons showing; the only decoration in the hero is the product's own mark.
- **Honesty (46):** no numbers anywhere. The keep-up section makes plain outcome claims and names Rust, GPUI and Zed without a single figure. Windows and iOS say Coming soon because there is no build; macOS, Linux and Android say Closed beta, by invitation.
- **Motion (10 to 15, 27):** named properties only, small overshoot only on small things, focus rings appear at once, and reduced motion or no JS gives the complete still page (checked: nothing hidden, no pins, all marks drawn, bench and file view rendered). Scrolling the whole page at normal speed and fast, up and down, produced no console errors in Chromium, WebKit or Firefox.

Fixed during the test: the bench's found-pair no longer arrives taller than its reserved space (it is server-rendered and re-rendered in place, so the page does not move); the reply thread now lands behind the card surface's growth, so no line ever shows below the card edge mid-animation.
