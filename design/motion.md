# Delupad motion

Read [CONSTITUTION.md](../CONSTITUTION.md) first. Delupad is a fun, whimsical writing app, and motion is where a lot of that fun lives. The constitution asks that it be built lean: every move here is finite, starts from an event and stops by itself, so the fun costs nothing at rest.

This file is the motion system: principles, tokens, what each surface does, and Delu's own small moments. [DESIGN.md §9](../DESIGN.md) is the summary. [mockup-motion.html](mockup-motion.html) is the prototype to feel it in. Code: `crate::design::motion` (`apps/delu-pad/src/design/motion.rs`).

## 1. Principles

**The page never waits.** Typing, the caret and selection answer on the next frame. No animation sits between a key or a click and its effect: the state changes at once, and the motion plays on top of the new state. A click on something that is still arriving works.

**Motion says where a thing came from.** A card comes out of the margin, a sheet rises from the bottom edge, a menu drops from its button, an underline is drawn along the words it marks. If a move does not explain an origin or a result, it is not here.

**Dreamy, with a little bounce.** Delupad is "delulu": soft, a little in its own head, pleased with itself. Big surfaces move like paper settling: quick to start, slow to land. Small things have bounce: a pin drops and wobbles, a tick pops, a switch thumb overshoots a hair, the pear button springs back. The words you write never bounce.

**Delu is the character.** The pad with the eyes and the small round mouth reacts to what you do: it peeks at a new note, hops when you ask it to read, nods at "Fair point", looks sheepish when you dismiss it, perks up when you argue back, and naps while you focus. Its moments are short and rate-limited so they stay a delight and never become noise (§5).

**Nothing moves at rest.** There is no loop, pulse, shimmer or spinner. Every animation has an end time known when it starts. When the last one ends the app requests no frames, and idle CPU is 0 %.

**Cheap to draw.** Opacity and a short translate. No blur, no gradient, no animated shadow. The text column's width and wrap never animate per frame: the sidebar's room changes in one layout at the end of its move, and the column glides by a prepaint offset in between (§4). An animation repaints only what GPUI already repaints for the surface it is on.

**Three levels, and Off costs nothing.** Playful (the default) plays everything. Gentle plays short ease-outs and a small nudge, with no overshoot. Off is the static end state: every surface is simply there, nothing fades or travels, and no frame is asked for. The OS reduced-motion setting means Off, over any choice in Settings. At every level, things that follow a finger still follow it.

**Text drag.** The held frame is the dropped document with one small tint on
the carried run; the floating copy follows the pointer while travelling and
folds into the slot after a short rest. At Off the copy snaps and no frame is
asked for once the pointer stops.

**On by default.** Every GPU UI idea in [docs/plans/gpu-ui-ideas.html](../docs/plans/gpu-ui-ideas.html) ships on in every build — local dev, test and release alike. The default level is Playful, where W2's glide, W5's hint, A3's pulse, D1's breath, D2's lean, D3's drift, G5's depth planes and T3's bent edge play; W3's paragraph fog, the document outline and typewriter mode default on as well. A person's own switch wins over the default (a stored off stays off), and the effects still obey Settings › Motion Off and the OS's reduced-motion setting. A new idea lands on by default too, with a switch that only turns it off.

## 2. Tokens

CSS names are used in the mockups, Rust names in `design::motion`.

### Durations

| CSS | Rust | Value | Use |
|---|---|---|---|
| `--dur-micro` | `MICRO` | 90 ms | Press, hover colour |
| `--dur-exit` | `EXIT` | 120 ms | Anything leaving |
| `--dur-short` | `SHORT` | 160 ms | Menus, tooltips, switches, the selection bar, a camera move |
| `--dur-medium` | `MEDIUM` | 240 ms | A card opening, the palette, a sheet, the drawer, a toast, an underline being drawn |
| `--dur-long` | `LONG` | 400 ms | A whole-view change: focus mode, the theme blink, the first empty state |
| `--dur-beat` | `BEAT` | 560 ms | One Delu moment (hop, ear flick) |
| `--dur-peek` | `PEEK` | 1100 ms | Delu's eyes open, glance and close |
| `--dur-settle` | `SETTLE` | 1500 ms | The most a graph layout may run |
| `--stagger` | `STAGGER` | 45 ms a step, 6 steps at most | Rows of one list arriving |
| — | `BREATH` | 900 ms, once | The pad's soft-field breath while it thinks (D1); `DRIFT` is `--dur-medium`, and its `DRIFT_GAP` is 80 ms |

Nothing interactive is longer than `--dur-medium`. `--dur-long` is for changes the user asked for by name.

### Easing

| CSS | Rust | Curve | Use |
|---|---|---|---|
| `--ease-out` | `ease_out` | `cubic-bezier(0.16, 1, 0.3, 1)` | Arriving |
| `--ease-in` | `ease_in` | `cubic-bezier(0.7, 0, 0.84, 0)` | Leaving |
| `--ease-move` | `ease_move` | `cubic-bezier(0.65, 0, 0.35, 1)` | Moving in place: a switch thumb, a segmented pill, the camera |
| `--spring-soft` | `spring_soft` | damping ratio 0.82, 1 % overshoot, over 240 ms | Landing after a drag: a sheet, a card, a block, a graph node |
| `--spring-pop` | `spring_pop` | damping ratio 0.6, about 9 % overshoot, over 320 ms | Small things arriving: a pin, a tick, a toast, a switch thumb, the segmented pill |
| `--spring-hop` | `spring_hop` | damping ratio 0.42, about 23 % overshoot, over 560 ms | Delu and the pear button only |

The springs are closed-form curves over a fixed time, not a simulation: they end on time, at exactly 1.

### Distances

| CSS | Rust | Value | Use |
|---|---|---|---|
| `--nudge` | `NUDGE` | 1 px | Press |
| `--shift-s` | `SHIFT_S` | 4 px | Menus, tooltips, rows, chips |
| `--shift-m` | `SHIFT_M` | 8 px | Cards, the palette, toasts, the selection bar |
| `--shift-l` | `SHIFT_L` | 16 px | A view arriving: settings page, empty state |
| `--hop` | `HOP` | 3 px | Delu's hop |

A sheet and the drawer travel their own size. Nothing else travels further than 16 px.

### Levels

| Level | When | What plays |
|---|---|---|
| Off | The OS asks for reduced motion (`prefers-reduced-motion` on the web, Reduce Motion on macOS), over any setting; or Settings › Motion is "Off" | The static end state. No fade, no travel, no spring, no stagger, no Delu moment, no underline draw, and no frame scheduled. The graph appears settled. Finger-following stays |
| Off (Paper mode) | Paper mode (On, or Auto while the device saves power or runs hot) holds the level at Off, the same hard override as the system's reduced motion |
| Gentle | Settings › Motion is "Gentle" and the OS does not ask for less | Short ease-outs on `--ease-out`: a fade and at most an 8 px nudge, 90 to 200 ms. No spring, no stagger, no Delu moment, no underline draw (it fades instead). The graph appears settled and a released sheet eases back. Finger-following stays |
| Playful | Settings › Motion is "Playful" (the default) and the OS does not ask for less | Everything in this file: springs, stagger, Delu's moments, the graph settle |

Code asks `motion::level()` and never reads the setting itself: `motion::animating()` is Gentle or Playful, `motion::playful()` is Playful only, and `motion::Level::Off` asks for no frame.

## 3. Rules

1. **Finite.** Every animation is one shot with a fixed length. No `repeat`. A timed thing (the 8 s undo, the end of Delu's sleepy check) is one scheduled callback, never a countdown that repaints.
2. **Triggered.** A user action or an app event starts it: a key, a click, a note arriving, a file event. A clock never does.
3. **Input first.** Change state, then animate. Hit areas are at their final place from the first frame. A second action during an animation retargets from the current position; nothing queues.
4. **Enter is slower than exit.** Arrive in `--dur-short` or `--dur-medium` on `--ease-out`, leave in `--dur-exit` on `--ease-in`.
5. **Opacity plus one axis.** A surface fades and moves along the axis it came from. No scale on surfaces, no rotation. One exception: the title of a note opened from a row (section 4) moves on both axes and scales as text, never as a surface. A second exception: in the Graph, the target note's card follows the zoom. The hand drives it; nothing plays by itself. Leaving a note entered by zooming in plays that growth in reverse on Back, Esc and the Back swipe (§4, "Graph"); at Off it cuts at once. The text column's width and wrap never animate per frame: when the sidebar's room opens or closes, the page glides by a prepaint x offset and the room is laid out once, when the move lands (motion v2 §2.3). An opening card still pushes neighbours at once.
6. **Bounce is for small things.** `--spring-soft` lands things the user was dragging. `--spring-pop` is for marks no bigger than a button. `--spring-hop` belongs to Delu and the pear button. Panels, pages and text never overshoot.
7. **Focus rings are instant, and so is the caret under a key.** At Playful only, a caret moved by a pointer or a named jump (the palette, a margin note, the outline) glides when the move is more than about a line (§4, "Typing and the caret"); it never lags a typed key.
8. **One at a time.** At most one decorative animation per surface. A new one replaces the old one.
9. **Budget.** An animation adds no layout pass over the note and no work that grows with the library. Frame time during any animation stays inside the Article 4 budgets (8 ms native, 16 ms web).
10. **Haptics.** One light tick on block lift and swipe commit where the platform has it. Never required.

## 4. Choreography by surface

The last column is what Gentle plays; Off draws every surface at its end state at once, with no frames. At Gentle a spring becomes a short ease-out, a travel shrinks to at most 8 px, and a stagger does not wait.

### Shell

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Sidebar hide and show (⌘\\) | The sidebar's room opens or closes in one layout at the end; until then the page keeps the width it had, so nothing re-wraps during the slide; when the room lands, the new wrap is laid out once and every word glides to its new place (see "Text re-wraps", below): its paper runs under the panel for the whole move, so the room the panel frees is paper on every frame (never the window's grey), and its content glides by a prepaint offset (half the room's delta when it is centred, the whole delta when it is anchored to the pane's left edge). The bar's leading cluster (the pair, the breadcrumb, the title) glides by the bar's own delta, from its place with the sidebar to its place without it, so it lands with no step and never enters the macOS traffic lights; the toggle stands at their inset, handed over between the sidebar's header and the bar at the same pixel. Nothing passes its place: the room never overshoots (owner, 6 Dec 2026). Reopening mid-move turns it around from where it is. Playful glides it over 300 ms and bends the sidebar's 1 px edge into the page (T3's page turned down, up to 14 px, straight by 70 %); Gentle eases it (200 ms in, 140 ms out) with a straight edge; Off is instant | `SIDEBAR_MOVE` 300 ms / `SIDEBAR_IN` 200, `SIDEBAR_OUT` 140, `BEND` 14 px | The room lands at once, no glide or bend |
| Drawer (medium) | Scrim and drawer move as one flow: the drawer follows a finger 1:1, and a tap settles it in from the left edge by its own width on a critically damped curve (360 ms in, 240 out; 200/140 at Gentle), so it never bounces past its place (owner, 6 Dec 2026). Its leading edge bows into the page while it moves (T3, up to 14 px) and is straight at rest; a drag's speed carries into the settle. Closing by tap, Esc or a swipe: the same flow out | `SHEET` 360 in / `MEDIUM` 240 out, `BEND` 14 px | Off: instant, straight edge. A finger still moves it |
| Folder open and close | Children fade in 4 px down, staggered; the chevron swaps. Closing is instant | `--dur-short`, `--shift-s`, `--stagger` | Instant |
| Row hover | Background colour | `--dur-micro` | Same |
| Press, any button | 1 px down | `--dur-micro`, `--nudge` | Colour only |
| Top-bar status text | Text swaps at once. No count-up, no ellipsis animation | | Same |

### Note open and switch

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Open a note | The new note is drawn at once and typable. Its title, chips and body fade from 0 over the first frames; no slide | `--dur-short`, `--ease-out` | Instant |
| Open a note from a row | The page is drawn at once and typable. A copy of the title travels from the row to the title's place and grows to the title size. The body and chips fade as in Open a note | `--dur-medium`, `ease_move` | Off and Gentle: as Open a note |
| Switch from the sidebar | Selected row fill moves at once; the page fades as above | | Instant |
| Back and forward | Same fade. No sideways slide: notes are not pages in a stack on desktop. The rest is under Navigation, below | | Instant |
| Phone: library to note | The note screen rises 16 px and fades in; back reverses it | `--dur-medium`, `--shift-l` | Fade |

### Navigation

Back and Forward, the history list and the exits of Settings, the Graph and Trash ([navigation.md](../docs/spec/specs/navigation.md) §11.2, [DESIGN.md](../DESIGN.md) §10b). The "Try it" window in [mockup-navigation.html](mockup-navigation.html) plays these, with a Reduced switch. Going back is the quietest thing the app does: you already know the place, so nothing travels and nothing is announced.

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Back or Forward to a note | The same as "Open a note": drawn at once at the restored place, typable on that frame; title and body fade from 0. No slide and no direction cue: pages never travel (§3 rule 5). The exception is Back from a note entered by zooming in the Graph, which plays that growth in reverse (see "Leaving a note entered by zoom" under "Graph"); at Off it cuts at once | `--dur-short`, `--ease-out` | Instant |
| The restored scroll and caret | Applied on the first frame. Never an animated scroll, and no flash on the caret's line | | Same |
| Landing on a block from a link, search or a backlink | The block landing that move already has. Back does not replay it: you are returning, not arriving | | |
| Arrow press | 1 px down. The step itself happens on release | `--dur-micro`, `--nudge` | Colour only |
| An arrow becomes enabled or disabled | Its ink blends between `--ink-2` and `--ink-4`. Nothing else in the bar moves, because both arrows are always there | `--dur-micro` | Same |
| Arrow hover | Fill fades in. The tooltip appears after 500 ms with no travel, and is gone at once on a press | `--dur-micro` | Same |
| History list opens | Menu motion: from its arrow, 4 px down, the nearest row already selected. Rows do not stagger | `--dur-short`, `--shift-s` | Fade |
| History list closes, or a row is chosen | Fades out; the place is drawn at once underneath | `--dur-exit`, `--ease-in` | Instant |
| Open Settings | Unchanged: the page fades in 16 px up. The settings column, with its exit row, replaces the library on the same frame | `--dur-medium`, `--shift-l` | Fade |
| Leave Settings (the exit row, Esc, ⌘W, Back) | Settings fades out with no travel; the place you came from is drawn at once underneath, at its scroll | `--dur-exit`, `--ease-in` | Instant |
| Exit row hover and press | Fill fades in; 1 px down on press | `--dur-micro`, `--nudge` | Colour only |
| The name on the exit row or the phone chevron changes | Swaps at once. A label is never cross-faded or slid | | Same |
| Tablet: the settings section drawer | The drawer motion of the Shell table | `--dur-medium` | Fade |
| Phone back | The same as Back to a note. The screen does not slide away, and the chevron's label swaps at once | `--dur-short` | Instant |
| Leave the Graph or Trash | The view fades out; no camera move in the Graph | `--dur-exit` | Instant |
| "That note isn't in this library." | The toast motion of the Toasts table, once | | Fade |

No Delu moment for navigation: it answers nothing the writer did to Delu.

### Typing and the caret

Nothing here animates. A typed letter appears on its frame. The caret moves at once and its blink is the only periodic repaint in the app; it restarts solid on every key and stops when the window is inactive or after a few idle seconds. Selection paints at once. No letter fade, no typing "pop".

One exception, from [docs/plans/gpu-ui-ideas.html](../docs/plans/gpu-ui-ideas.html) W2 "A caret that lands": at the **Playful** level a caret moved by a pointer or a named jump (the palette, a margin note, the outline) travels to the new line over `--dur-micro` (90 ms, `ease_out`) when the move is more than about one line, with three faint trail carets. A move caused by a typed key is instant, and **Gentle** and **Off** jump. The caret is hidden while it glides; nothing is shaped or laid out per frame.

### Writing surface effects (W2, W3, W5, A3)

These are the owner-picked ideas from [docs/plans/gpu-ui-ideas.html](../docs/plans/gpu-ui-ideas.html). Each is a state change or one shot, triggered by what the writer did; none is a loop, and each asks for frames only while it runs.

| Effect | What moves | Playful | Gentle | Off |
|---|---|---|---|---|
| W2 A caret that lands | The caret (quad + 3 trail quads) over `--dur-micro`, jumps of a line or more from a pointer or a named jump | Travels; typed keys and moves within a line are instant | Jumps | Jumps |
| W3 Paragraph fog | A paper veil (`--paper`, 34 %) over the blocks outside the caret's paragraph, inside the content mask; annotations stay above it | Crossfades over `--dur-medium` when the paragraph changes | Jumps to the new state | No fog |
| W5 The typographer's blink | `--` → —, `...` → …, `"` and `'` curl; one mono hint (`— em dash`) beside the glyph after a 400 ms pause, for 700 ms | The hint fades in and out | The hint swaps in and out, no frames between | Substitutions are silent |
| A3 The save pulse | A 2 px pear (`--hl`) line along the status hairline, one `--dur-short` breath per write that reaches disk, at most one per 2 s | One breath | Text only | Text only |

**Off** here is the OS's reduced-motion setting, which maps to Off for these effects as for everything else. W3 also has a switch (Appearance › Paragraph fog, or ⌘⇧F); W5 is always on as text, with only its hint governed by the level. Cost: W2 four quads for 90 ms; W3 one quad per visible block outside the paragraph, static after the 240 ms fade; W5 one text run and one quad for 700 ms after a 400 ms wake-up; A3 one quad for 160 ms. No layout pass, no shaping, and no frame at rest.

### Re-wraps (a width change)

Whenever the text column's width or place changes — the sidebar's room landing, a window or panel
resize, focus mode, the margin appearing, a breakpoint — the layout changes at once and the paint
follows it: every word is drawn where it was, then glides to its new place, so a re-wrap never
snaps. Rows after a paragraph whose height changed are painted moved by that change, and the
margin cards read the same offsets, so they follow their paragraph. A further width change
mid-glide (a drag of the window's edge) retargets from the painted place, never from the layout.
Paint only: one layout, no second pass, no shaping (`editor/reflow_anim.rs`; the offsets are
`text_reflow`'s, the table is the text drag's `ReflowPaint`).

- Only visible paragraphs, and only the words that moved; a paragraph over 480 units snaps with
  the rest (about a screen of prose), and at most 240 rows glide at once.
- The glide is a critically damped spring: 160 ms at Playful, 110 ms at Gentle, no overshoot
  either way; the last frame is the rest layout exactly. Off (and reduced motion) lays the wrap
  out and paints it at once, and drops a glide already in flight when the level changes.
- The change's first frame paints the old wrap, never a pile at the paragraph's origin; the
  margin cards follow the same offsets frame by frame, so they land with the text.
- **A word that changes line fades by position, not by progress.** Its ink is full on its old row
  and on its new one, and at most 0.05 once it is more than a quarter row from both; a word that
  keeps its row is full for the whole glide (`motion::ink_fade`, one function for a re-wrap and a
  text drag). Its backgrounds (a note-link chip, inline code, a highlight, a find hit, a run
  background), its underline, its strikethrough and the selection painted over it read the same
  place and the same ink as its glyphs, so nothing is left behind on the old wrap. The caret and
  the selection stay visible for as long as they are drawn. A retarget keeps the rows the word is
  leaving and arriving on, so the ink carries on from the painted value instead of flashing.
- Nothing runs at rest: the editor asks for a frame only while a glide moves.
- Cost: the first width change after a load is a full shaped-layout and row-cache miss plus the
  platform's forced resize frame (`gpui_web`'s ResizeObserver asks for `force_render` so the
  canvas is never presented stretched). The re-wrap capture is not its driver: at Off, with no
  capture, the same frame measured as heavy or heavier (35.8 ms against 19.9 ms in one pair),
  and the frames after it were 2–5 ms with the caches warm. A viewport change asks for one
  follow-up frame, at every level, so a frame that laid out from the pre-resize width is
  followed by the right one.

### History scrub (dragging the version track)

Dragging the History track blends the two neighbouring versions in the page, driven by the
hand: the pointer is the clock, a frame is drawn only for a pointer move or the settle, and
releasing settles on the nearest tick over at most `--dur-short` (160 ms). Cut words fade out
over the first third while stayed words hold still, then stayed words slide (both axes, as in
Re-wraps) and added words fade in over the second half, so no two overlapping glyphs are ever
both above 0.45 opacity. The first visible block is the anchor: block heights lerp through
layout and the page scrolls by the summed change above the anchor, so the text under the eye
does not jump. Nothing moves at rest, and closing History drops the blend tables.

| Block pair | Playful | Gentle | Off |
|---|---|---|---|
| Same in both | Still | Still | Still |
| Changed, under half its words | Stayed words slide, cut words fade out, added words fade in; the block's height follows | Crossfade the block | Switch at the midpoint (the nearer version) |
| Changed, half its words or more | Crossfade | Crossfade | Switch at the midpoint |
| Only in one version | Opens or closes: the block's height follows and the rows below slide | Fades in or out | Switch at the midpoint |
| Right-to-left, past the glyph-flow caps (480 units, 2,400 clusters), or with an inline object | Crossfade (blocks with inline objects do not blend: they switch) | Crossfade | Switch |
| Table, image, code block, math | Whole: still when equal, crossfade when not (code only; the rest switch) | Crossfade | Switch |

With Motion Off the scrubber still works and steps between versions; named versions are rings,
unreadable ones dimmed ticks, and the end labels and hover label are the track's, in
`design/mockup-history-scrub.html`.

### Text drag (a carried run)

The held frame is the drop's document substituted into the page, with one small
tint on the carried run. A dimmed copy of the run follows the pointer while it
travels with no valid slot; after the pointer rests on a slot for half a pixel
of stillness the copy folds into the tinted run over `--dur-short`, and a move
cancels the fold and resumes travel from the last painted place. The page paints
the held blocks through the normal item path with their real ids, so held and
dropped glyphs, marks and margin cards agree by construction. One plan per slot
change shapes the affected blocks; a pointer move inside a slot only translates
the copy. Off snaps the copy and asks for no frame at rest. On a slot change the
words glide from their painted places on the same critically damped spring as a
re-wrap (160 ms Playful, 110 ms Gentle); a word that changes row takes the
shared line-change fade (`motion::ink_fade`). A refused slot keeps the last
valid shape. No shaping per frame, no work at rest, one bounded frame per drag.

### Highlights and underlines

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Your highlight | The pear fill wipes along the selection from its first character, like a marker pass. The selection clears at once | `--dur-short`, `--ease-out` | Appears at once |
| Delu's underline arrives | The line is drawn from left to right along the words, at full colour. Wavy, dotted, dashed and double keep their style while drawn | `--dur-medium`, `--ease-out`, once | Fades in, 160 ms |
| Several notes from one read | Underlines start 80 ms apart in document order, at most three | | All fade together |
| Anchor tint on hover or open | Tint fades in | `--dur-micro` | Same |
| Underline removed (dismissed) | Fades out | `--dur-exit` | Same |

### Margin cards

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| A note arrives | Playful, the first three of a read: the closed note leaves the sentence's line, at the text column's right edge (never over prose), and drifts along a short quadratic into its slot; its 2 px trail fades as it lands. The card is laid out in its slot from the first frame, so nothing re-measures. Later notes of the read are simply there. Silent: no badge, sound or toast | `--dur-medium` drift, `--shift-s`; at most 60 px of travel | Gentle: fades in 4 px from the margin's edge, 80 ms after the underline. Off: it is simply there |
| Open | Neighbours give way at once. The card surface and border fade in, the body springs 4 px into place (ζ 0.70, 280 ms), and the leader is drawn from the text to the card | springs 280 ms; leader `--dur-short` | Fade, 200 ms |
| Close | Card surface fades; the note is plain text again | `--dur-exit` | Same |
| Next and previous (⌥] ⌥[) | The old card closes and the new one opens together; nothing slides between them | as above | Fades |
| Fair point | The tick pops into the kind row, the card closes to its row. Delu nods (§5) | `--spring-pop` | Tick appears |
| Dismiss | The card closes and drops to 55 % as "Dismissed · Undo". Delu looks sheepish (§5). After 8 s (one callback) it fades out and the notes below move up at once | `--dur-exit` | Same |
| Undo | The note fades back to full | `--dur-short` | Same |
| Pin | The pin drops 3 px into the kind row and wobbles. Delu flicks its ear (§5) | `--spring-pop` | Appears |
| Card in the flow (medium) | Appears at full height at once; its content fades in. No height animation | `--dur-short` | Instant |

### Phone bottom sheet

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Open | The sheet springs up from the bottom edge by its own height (ζ 0.62, 360 ms): one small overshoot, never into the text. The page scrolls so the sentence stays visible, at once | `--spring` 360 ms | Fades in, 200 ms, 8 px |
| Drag | Follows the finger 1:1. Above full height it resists (a third of the travel) | | Same |
| Release | Settles to a detent, or closes, from where the finger left it | `--spring-soft` | Same curve; it follows a finger |
| Close by button or back | Slides down | `--dur-exit`, `--ease-in` | Fades out |
| Next note (glyph tabs) | Content cross-fades in place; the sheet changes height at once | `--dur-micro` | Same |
| Swipe on a card | Card follows the finger; past 96 px or 35 % it commits and leaves that way; otherwise it comes back | `--spring-soft` | Same |

### Argue back

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Open the reply field | The field fades in under the body and takes the caret on the same frame. On the phone the sheet goes to full height first. Delu perks up (§5) | `--dur-short` | Instant |
| Send | Your line appears at once, in serif. The field clears at once | | Same |
| Delu answers | Its line fades in 4 px up. While it reads, the kind row says "reading" as text | `--dur-medium`, `--shift-s` | Fade |

### Check me

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Press | The pear button goes down 1 px and comes back with the hop spring. Delu hops once (§5). The read starts on the same frame | `--dur-micro` down, `--spring-hop` back | Colour only |
| Reading | The button dims to 60 %. No spinner. The status text names the real phase and changes at most once a second: "Reading the whole note…", then "Turning it over · 23 s" while the model thinks, then "Writing in the margin · 2 so far" as notes arrive. No percentage: how long it thinks is unknown. The button, pressed again (or ⌘↵), stops the read; notes already shown stay. Delu looks up and aside while the model thinks (Ponder, §5) and takes one breath of a soft field behind the pad (900 ms), then holds still | `--dur-micro` for the dim; `--dur-breath` for the field, once | Gentle: the pose, no field. Off: the still pad and the status text |
| Notes arrive | One at a time, each as above, after its quote is checked; the first one makes Delu peek (§5) | | Same |
| Done | Status text changes. Notes arrive as above. "Nothing to add" shows nothing | | Same |

### Gates and status changes

A gate is the reader holding back: on battery, low power, window not focused, a cap reached.

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Status text changes | The new text replaces the old at once. The 6 px dot keeps its colour | | Same |
| Going on battery, or a cap reached | The status text changes. Delu dozes off (§5) | | Text only |
| Banner appears | Slides down its own height (36 px) from under the top bar; content below moves at once | `--dur-short` | Fade |
| Banner dismissed | Fades | `--dur-exit` | Same |

### Palette and search

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Open (⌘K) | Scrim fades in. The panel springs in 8 px into place (ζ 0.72, 240 ms). The input has focus on the first frame and keys typed during the fade land | spring 240 ms, `--shift-m` | Fade, 200 ms, 4 px |
| First results | Rows fade in 45 ms apart, six steps at most, once per opening | `--dur-short`, `--stagger` | At once |
| Typing | Rows replace at once. The panel changes height at once. Nothing staggers again | | Same |
| Move selection | The selected fill jumps. Held arrow keys must never lag | | Same |
| Close | Panel and scrim fade | `--dur-exit` | Same |
| Phone | Full screen: springs up 16 px (ζ 0.72, 240 ms) and fades | spring 240 ms, `--shift-l` | Fade, 200 ms |

### Slash menu and menus

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Open | Springs in 4 px away from its anchor (down when it hangs below, up when above), ζ 0.72 over 240 ms. The first row is selected on the first frame | spring 240 ms, `--shift-s` | Fade, 200 ms, 4 px |
| Filter by typing | Rows replace at once | | Same |
| Submenu | Springs in 4 px sideways, ζ 0.72 over 240 ms | spring 240 ms | Fade, 200 ms |
| Choose | Menu disappears at once; the block changes on the same frame | | Same |
| Close without choosing | Fades | `--dur-exit` | Same |
| Tooltip | Fades in after the usual delay; no move | `--dur-micro` | Same |

### Toasts

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Arrive | Fades in and pops up 8 px into place | `--spring-pop`, `--shift-m` | Fade |
| A second toast | The first slips behind at once | | Same |
| Undo pressed | The toast leaves at once; the undone thing fades back | `--dur-short` | Same |
| Time out | Fades over its last 160 ms. One scheduled callback starts it | `--dur-short`, `--ease-in` | Same |

### Settings

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Open settings | The page fades in 16 px up | `--dur-medium`, `--shift-l` | Fade |
| Change page | New page content fades in; the selected row fill jumps | `--dur-short` | Instant |
| Switch | The thumb pops across, the track colour blends | `--spring-pop` | Colour, 90 ms |
| Segmented control | The raised pill slides to the new segment and settles | `--spring-pop` | Jumps |
| Key test result | Text changes at once; the check icon is drawn | `--dur-short` | Appears |
| Stepper | Number swaps at once | | Same |

### Graph

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| First open, or after a large change | Nodes start at their stored places, or near their area's centre, and spring into place (ζ 0.60, 520 ms) under the `--dur-settle` cap. Then it stops for good | spring 520 ms, `--dur-settle` cap | Drawn settled |
| Open again | Stored positions, no layout, no animation | | Same |
| Hover a node | Its label and edges go to full ink; the rest fades to 35 % | `--dur-micro` | Same |
| Select a node | The camera eases to it on a spring (ζ 0.65, 420 ms); the side panel content fades in | spring 420 ms | Jump |
| Path reveal | The path is drawn from the start note to the end note, one edge after another, 60 ms each, 600 ms in all at most | `--ease-out` | All edges at once |
| Drag a node | Follows the pointer 1:1; neighbours do not chase it. On release it stays | | Same |
| Confirm a proposal | The dashed outline becomes solid, drawn along the edge. The toast arrives. Delu wiggles (§5) | `--dur-medium` | Swap |
| Undo | The edge goes back to dashed at once; the toast leaves | `--dur-exit` | Same |
| Zoom buttons, Focus, Tidy | The camera eases: a spring (ζ 0.65, 420 ms) at Playful, `--ease-move` 160 ms at Gentle. Tidy runs the layout once, capped at 3 s on battery. A wheel, pinch or pan stays direct and cancels the move | spring 420 ms / `--ease-move` | Jump |
| Pan and pinch | Follow the fingers. Momentum is the platform's | | Same |
| Excerpts at close zoom | Fade with the zoom over the stage band; a late one fades over `--dur-short` | `--dur-short` | Off: no fade (appear and go at the threshold) |
| Zoom into a note: the card | The second exception to rule 5 (owner decision, 12 Dec 2026). Past zoom 4.0 the target note, the one nearest the zoom point, becomes a card and follows the zoom: the hand drives it and nothing plays by itself. From 6.0 on it is the note's first screen, inert (no caret, no selection), at zoom ÷ 12 of its size, its centre moving from the note's dot to the page's place. Only one note is a card at a time | none, it follows the zoom | Same at Gentle; at Off the same stages, with the label and excerpts cutting instead of fading |
| Landing | At zoom 12.0, or when the card covers 85 % of the canvas, the editor takes the card's place on one frame, typable, on the normal note page: the same top bar and sidebar as opening the note any other way, and no special expanded-card chrome. The Graph is the previous place in history. Colour glyphs, which cannot follow the zoom, crossfade | one frame; `--dur-short` for colour glyphs | Off: no crossfade |
| Leaving a note entered by zoom | Back, Esc and the Back swipe play the growth in reverse, always: the page shrinks into its card and the Graph zooms out to the camera it had before the zoom, with that note selected. A pinch inside a note does not leave it; pinch stays the Graph's | spring (ζ 0.65, 420 ms) at Playful, `--ease-move` 160 ms at Gentle | Off: cuts at once to the Graph at the pre-zoom camera |

### Focus mode

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Enter (⌘.) | Delu nods off first (a "z" drifts up, once), then the sidebar, the margin and the bars fade out; the text column is already where it will be, or moves there at once. Underlines fade except pinned ones. The footer says "Delu is napping while you focus" | `--dur-long`, `--ease-out` | Fade, 160 ms |
| Leave | They fade back, and Delu wakes with a small hop | `--dur-medium` | Fade, 160 ms |
| Top strip on pointer approach | Fades in; fades out after the pointer leaves | `--dur-short`, `--dur-exit` | Same |

### Onboarding and empty states

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| First run | Delu's tile fades in, wiggles hello, peeks at you and shuts its eyes again. The heading and the one button fade in 16 px up, 60 ms apart | `--dur-long`, `--shift-l`, `--dur-peek` | Fade |
| An empty state appears | The block fades in and its icon tile pops in | `--dur-medium`, `--spring-pop` | Fade |
| Small empties ("Nothing here yet") | Appear with their list | | Same |

### Theme switch

The colours change on one frame; a slow cross-fade of every token would repaint the window for nothing. One flat veil in the old `--paper` covers the window and fades out, like a blink. Delu's eyes do the same blink if the sidebar is showing.

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Light to dark and back | Veil from 70 % to 0 | `--dur-medium`, `--ease-out` | Instant |

### Drag

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Lift a block or a row | The item gets the pop shadow and follows the pointer 1:1. A 2 px line shows the slot. Neighbours do not shuffle while dragging | `--dur-micro` for the shadow | Same |
| Drop | The item lands in its slot | `--spring-soft` | Jumps |
| Cancel (Esc) | It goes back where it was | `--spring-soft` | Jumps |
| Edge scroll | Steps from the drag handler only while the pointer is in the 64 px zone | | Same |

### Voice capture

Spec: [voice-capture.md §16.2](../docs/spec/specs/voice-capture.md), moments M1 to M9. Drawn in [mockup-voice.html](mockup-voice.html); its "Try it" figure plays them at both levels. While the microphone is open the app is not at rest: the writer is speaking, and two readouts follow that input, the level strokes and the clock. Both stop on the frame listening stops, and the app is back to requesting no frames.

| Moment | What moves | Tokens | Reduced |
|---|---|---|---|
| Press Speak (M1) | The mic button goes 1 px down, then turns to ink with the time beside it. Listening starts on the same frame | `--dur-micro`, `--nudge` | Colour only |
| Listening surface, desktop and tablet (M1) | The popover fades and drops 4 px from the mic button, like a menu. Delu perks up in its header (§5) | `--dur-short`, `--shift-s` | Fade, 90 ms |
| Listening surface, phone (M1) | The sheet rises from the bottom edge by its own height. Delu perks up in its header (§5) | `--dur-medium`, `--ease-out` | Fades in, 160 ms |
| Level strokes (M2) | Strokes turn from `--rule-2` to ink from the left, as far as the voice is loud. A colour change per stroke; nothing travels. At most 12 updates a second, and none while the sound is under the floor: in a quiet room the row is flat and asks for no frames | None: it follows the voice, as the caret follows a key | One dot that turns to ink while speech is heard |
| The clock | The text changes once a second, one scheduled callback at a time | | Same |
| Live words (M3) | A new word appears at once in `--ink-3` and turns to ink when the engine settles it. No typewriter effect, no fade per letter. The words scroll at once | `--dur-micro` for the colour | Same |
| Pause and resume | Label and icon swap at once and the strokes go flat. Delu shuts its eyes, and opens them on resume: a pose, not a moment (§5) | | Same |
| Stop (M3) | The title changes to "Finishing…" at once and the last grey words turn to ink. No spinner | | Same |
| The card arrives (M4) | Desktop and tablet: the listening popover leaves and the card fades in 8 px up, in the same place. Phone: the sheet stays up, its content cross-fades and it changes height at once | `--dur-medium`, `--shift-m`; phone `--dur-micro` | Fade |
| Choose a row (Likely, Unsure) | The selected fill jumps and the preview text swaps at once | | Same |
| Use it (M9) | The dashed outline of the suggested title turns solid as the words land in the field. Nothing travels | `--dur-micro` | Same |
| Somewhere else | The picker fades and drops 4 px from its button; first rows staggered, once | `--dur-short`, `--shift-s`, `--stagger` | Fade, 90 ms |
| Placement preview | The page scrolls to the place at once. The text has already made room; the proposed block fades in | `--dur-short` | Instant |
| Move the proposed block | Lift, follow and land as in Drag | `--spring-soft` | Jumps |
| Split here (M6) | A hairline is drawn between the two parts and they stand 4 px apart | `--dur-short`, `--shift-s` | Appears |
| Put it here (M5) | The block is ordinary text on the same frame. Its dashed outline turns solid and fades away: the tuck. The card leaves. The toast pops in, and Delu hops in it (§5) | Outline `--dur-short`; card `--dur-exit`; toast `--spring-pop`, `--shift-m` | Outline goes at once; the toast fades |
| Later, Delete | The card leaves and the toast arrives with a plain icon. No Delu: nothing was filed | `--dur-exit`, `--spring-pop` | Fade |
| Undo | The toast leaves at once. The paragraph fades out and the text closes up at once | `--dur-exit` | Same |
| Hold to talk (M7) | The lock rail and the cancel hint follow the thumb 1:1. Released short of a commit, they land back | `--spring-soft` | Same curve; it follows a finger |
| The Unfiled row appears | Fades in 4 px down with its count, like a folder's child | `--dur-short`, `--shift-s` | Instant |
| Delu's note on the spoken paragraph | As any note (Highlights and underlines, Margin cards). Nothing extra | | Fade |
| An error | The surface's content changes to one sentence at once | | Same |
| Haptics (M8) | One light tick on start, stop, lock and Put it here, where the platform has it. Never required | | Same |

### Getting started

The first-run pop-up (`getting_started.rs`, spec `docs/spec/specs/getting-started.md` §6 and §12). No new durations, curves or springs: every move is one the app already plays elsewhere. State changes first; buttons work mid-animation.

| Moment | What moves | Tokens | Reduced (Gentle / Off) |
|---|---|---|---|
| Arrive, desktop | The card fades and rises over a flat scrim fade; first run may use the long token | `--dur-long` (first run) or `--dur-medium`, `--shift-m`, `--ease-out` | Gentle: short ease-out. Off: there at once, no frame |
| Arrive, phone | The sheet rises from the bottom edge by its own height, as other sheets | `--dur-medium`, `--ease-out` | Gentle: short ease-out. Off: there at once |
| Between screens | One flight (spec §12): the outgoing screen leaves under the incoming one on the exit token, travelling `--shift-m` against the direction of travel; the incoming starts 40 ms later and settles in over `--dur-medium` in total from `--shift-m` along it (forward in from the right, Back in from the left); the card or sheet height morphs between the two screens' measured heights; the footer does not move | `--dur-exit` out (`--ease-in`), `--dur-medium` in (`--ease-out`), `--shift-m`, height `--ease-move` | Gentle: opacity only, `--dur-short` in total, height on `--ease-out`. Off: the new screen at once, no frame |
| Progress dots | The active dot's colour crossfades to ink, the previous dot's back (no pop, no travel) | `--dur-short`, `--ease-out` | Off: the fill swaps at once |
| Screen 2 chips | `#` re-draws the sample with the heading appearing as in the editor; `/` opens the block menu with rows staggered as the slash menu does | `--dur-short`, `--stagger` | Gentle: no stagger. Off: at once |
| Screen 3 question | The card opens out of the margin; its dashed underline is drawn along the words. "Fair point" ticks with the pop spring and the card closes as a margin card does. Delu nods | `--dur-medium` draw, `--spring-pop` tick | Gentle: fades, Delu still. Off: at once |
| Screen 6 appearance | Look, page theme, text size and the fog switch use the app's own moves: the theme blink, the switch pop, the fog crossfade | theme `--dur-medium`, fog `--dur-medium` | Gentle: fog jumps. Off: no veil, no frame |
| Delu on screen 1 | Delu peeks once, rate-limited as always | `--dur-peek` | Gentle/Off: still |
| Leave (close, Skip or Start writing on the last screen, Esc, Back) | Card and scrim fade; the sheet slides down | `--dur-exit`, `--ease-in` | Off: gone at once |

Nothing loops and nothing moves at rest: when the last move ends the app requests no frames, and idle after arrival asks for none. Tested at Motion Off (`getting_started_no_frames_at_motion_off` in the render tests).

## 5. Delu

Delu is the pad in the sidebar's library row (and in the phone's library header). It is a little delulu: happily off in its own head until something you do gets its attention. At rest it is the logo exactly: eyes shut over a small round mouth, corner turned down, perfectly still. Each moment below is one finite animation that ends back at rest.

| Moment | Trigger | What Delu does | Length | At most once in |
|---|---|---|---|---|
| **Peek** | A read lands at least one note | The eyes open, glance right towards the margin, and close. The mouth closes up small while they are open: it holds its breath | `--dur-peek` | 20 s |
| **Hop** | "Check me" (button, ⌘↵, palette, dock) | The pad drops 1 px, hops 3 px and lands with a bounce. Eyes stay shut and the mouth rides along | `--dur-beat`, `--spring-hop` | 1 s |
| **Nod** | Fair point | Two small dips, the second smaller: "mm, yes" | `--dur-beat` | 4 s |
| **Sheepish** | Dismiss | The eyes open, look down and away, the turned corner droops and the mouth purses small, to the side it is not looking; then it shuts its eyes again | 880 ms | 4 s |
| **Perk up** | Argue back; a sheet, a margin card or the library drawer arrives | The eyes open wide, the mouth opens to an "oh!" and the corner stands up, then all three settle | 880 ms, `--spring-hop` on the eyes and the mouth | 4 s |
| **Ear flick** | Pin | The turned corner flips up and falls back | `--dur-beat`, `--spring-hop` | 4 s |
| **Wiggle** | Confirm a relation; hello on first run | The pad rocks left, right, left and stops | `--dur-beat` | 4 s |
| **Nap** | Focus mode on; the reader held by a gate (on battery, low power, a cap) | The eyes sink and flatten, the mouth lets out one long breath (it swells once) and one small "z" drifts up and fades. Delu then stays asleep, still, the mouth sunk with the eyes and a little smaller, for as long as the state lasts | `--dur-long`, the z `--dur-peek` | every change of state |
| **Wake** | Focus mode off; the gate lifts | The eyes come back up, the mouth stretches into one yawn and the pad gives one small hop | `--dur-beat` | every change of state |
| **Blink** | Theme switch | Eyes open and shut once, with the veil. The mouth does not move | 320 ms | 4 s |
| **Ponder** | Check me is out and the model has started to think | The eyes open and slide up and to the left and the mouth purses small to the right ("hmm"), then Delu stays that way, still, until the answer is in (a held pose like the nap, no loop) | `--dur-short` | every change of state |
| **Settle** | The read is done or stopped | The eyes close again and the mouth is round again | `--dur-short` | every change of state |
| **Worry** | Something Delu tried went wrong: a read that failed, a model it could not reach or sign in to, a note it could not use | The round mouth flattens to a line and turns into a soft wave, and the corner droops a little; it holds, then both come back. If Delu was thinking, its eyes close as the mouth turns (this takes the place of Settle) | `--dur-peek` | 4 s |

Rules for every moment:

- **Earned.** Each one answers something that just happened. None starts from a timer or from idleness. Delu never fidgets.
- **Out of the way.** No moment plays while the writer typed in the last 1.5 s, except the hop (⌘↵ is a key) and nap and wake; a blocked moment is dropped, not queued. Delu never moves towards the text, never covers anything, never takes a click.
- **Rate-limited.** The per-moment gaps above, plus two global rules: a moment is dropped if another one started less than 0.6 s ago, and no more than 20 play in any 5 minutes. A dropped moment is gone; nothing is stored up. The limiter keeps at most 20 timestamps.
- **Silent.** No sound, no badge, no text beyond the status line the app already shows.
- **Not shown** when the sidebar is hidden, at the Reduced level, or when the window is inactive. Nap at the Reduced level is the still drawing only.
- **The logo keeps its rules.** The mark in files, icons and marketing never opens its eyes or changes its mouth ([logo README §6](logo/README.md)). Only the live pad in the app does, and it always ends shut (or asleep), with the logo's mouth. The worried face ("Worried", below) is a second drawing in the kit, for Delu as a character in the app only; it is never the logo.

### The breath and the lean (GPU ideas D1, D2)

Two more things the live pad does, from `docs/plans/gpu-ui-ideas.html`; both are one shot, and neither runs at rest.

| Effect | Trigger | What moves | Tokens | Gentle / Off |
|---|---|---|---|---|
| **One breath** (D1) | Check me or a Delu read enters Ponder, so the model is thinking | A soft field behind the 22 px pad (a circle with no offset and a wide blur — a shadow in the renderer, not a gradient or a loop) fades in and out once; the thinking pose holds still afterwards. Nothing else moves and the model can think for 20 s with no frames | 900 ms, once | Gentle: the pose, no field. Off: the still pad, status text only |
| **Delu leans** (D2) | The pointer moves in the sidebar (mouse moves only; a touch never leans it) | The whole pad turns up to 1.5° towards the pointer and shifts up to 1.4 px with it; its one shadow goes the other way. After 120 ms without a move it settles back to the logo over `--dur-short` | `LEAN_TILT` 0.026 rad, `LEAN_REACH` 50 px, `LEAN_HOLD` 120 ms | Gentle and Off: the logo, still |

The pad's centre is read from its last painted frame, so the lean is measured from the mark itself. The breath's field is drawn only while it runs; the lean's shadow exists only while the pad leans. Both ask for frames only while they are moving.

### The mouth

The logo's mouth is the small round "o" of someone fast asleep. On the live pad it has one rule: **it closes up when Delu attends to something, and opens when Delu is moved.** It is always the same round drawing, scaled about its own middle. It never smiles, frowns or talks. The one other mouth Delu has is the worried wave, for when something went wrong ("Worried", below).

| Delu is | The mouth | Where |
|---|---|---|
| At rest | The logo's "o", as drawn, still | Everywhere |
| Looking at something | Closes to about two thirds: it holds its breath | Peek; Finishing and the card in a voice surface (reading your words) |
| Listening | Shut smallest (0.6), and still for as long as you talk | Listening in a voice surface |
| Nothing to hear | Lets the breath go: back to the logo's size | Listening, nothing to hear |
| Thinking | Small (0.65) and pursed to the right, away from where the eyes look: "hmm" | Ponder, held |
| Sheepish, unsure | Small (0.6) and pursed to the side it is not looking | Sheepish; the Unsure card |
| Surprised | Opens to "oh!" (1.3), on the hop spring with the eyes | Perk up |
| Glad | An open "o" (1.2) under the glad eyes | The filed toast |
| Falling asleep | One long breath out: it swells once (1.25) while the "z" leaves | Nap |
| Asleep | Sunk with the eyes and a little smaller (0.8), still | Nap, held |
| Waking | One yawn: it stretches tall (1.5 high, 1.15 wide), then is round again | Wake |
| Worried | The "o" turns into the kit's soft wave, and back when the trouble is over | Worry; the status mark, the voice surface and the toast while they say something went wrong |
| Moving as a whole | Nothing: it rides along | Hop, Nod, Ear flick, Wiggle, Blink |
| Speaking | Never. Delu's words are text. The mouth does not mime speech, follow loudness or move while a reply streams: that would be a loop | |

- **Small.** The mouth stays between 0.55 and 1.55 of its drawn size, so it never vanishes and never gapes. At 22 px it is a dot of 1.5 to 3.5 px.
- **Same clock.** The mouth has no moment of its own. It moves only inside a moment or a pose change that already plays, for the same length, and ends as the logo's mouth (or asleep).
- **Reduced:** the held sizes swap with their pose and nothing moves.
- **No new drawing.** One circle from the kit, scaled; the worried wave is the kit's too. The don'ts of the logo ([logo README §6](logo/README.md)) hold for every file; only the live pad poses it.

### Worried

When something Delu tried goes wrong, Delu looks worried: the logo's shut eyes over **one soft wave** in place of the "o". It is face E ("Wave") of the round-4 study, kept in the kit as the worried symbol ([logo README §7](logo/README.md)). Nothing else on the face changes, so it reads as the same Delu, a little troubled, and never as an alarm: no red, no shake, no exclamation mark.

| Where | What shows | How it changes |
|---|---|---|
| The still mark beside a status line (the reader status in the top bar, the note count and the dock pill on the phone) | `delu-mark-error` in place of `delu-mark`, for as long as the line says what went wrong | A swap on the frame the line changes, like the text. No animation |
| The pad in the sidebar (the colour logo) | The **Worry** moment, once | The "o" flattens to a line and the wave grows out of it (the first 165 ms), holds, and turns back (the last 220 ms). The corner droops to 0.85 with it. It ends as the logo |
| A voice surface that could not listen or could not file | The worried face, held, 28 px, one colour | The mouth turns once on entering (`--dur-medium`, `--ease-out`), then stays |
| A toast in Delu's voice for something it could not do ("… so I left it.") | The worried face, 22 px, in place of the error mark | The mouth turns once, 120 ms after the toast starts (`--dur-medium`) |

- **Only for a failure.** A read that failed or stopped with an error, "Delu couldn't sign in to the model", a model that cannot run because its key is missing ("Add your … key in Settings"), a network or provider error, a note Delu could not use, a voice note it could not hear or file. Not for "not now" (already reading, nothing to read yet, a gate), not for a hint ("Select the words…"), not when the writer pressed Stop, and not for errors that are not Delu's (a file that would not save, an import): those keep their plain mark.
- **The turn.** One morph, both ways: the "o" widens and flattens to a short dash (to 2 wide, 0.3 high), and the wave starts as the same dash (0.7 wide, 0.2 high) and grows to its drawing. The two swap where they look alike, so there is no cross-fade and no second sprite on screen.
- **It ends.** The moment ends on the "o". A held face leaves with its surface. The still mark goes back to `delu-mark` when the line beside it says something else: the next read, a note opened, a hint.
- **Same limiter.** Worry is an ordinary moment: 4 s between two, dropped while the writer types and inside the 0.6 s gap. A dropped worry still ends the thinking pose (as Settle would), and the still mark still changes, so the failure is never hidden; only the animation is skipped.
- **Reduced:** the still mark and the held faces swap; nothing moves.

### One colour where Delu is a character

The colour logo is the app's identity: the app icon, the About box, the README and the library tile in the sidebar (and the phone's library header), where the live pad plays its moments. Everywhere else Delu appears as an agent or a character it is **one colour**, the ink of the text beside it, with the eyes and the mouth showing the surface through, as in the kit's one-colour symbol:

- the still mark (`delu-mark`, 14 to 20 px): the reader status in the top bar, "Check me" in the palette and the phone toolbars, the Delu page in settings, the reason lines of the graph panels, the note count on the phone. Beside a status line that says something went wrong it is `delu-mark-error`, the worried one;
- the live face in a voice surface and in the filed toast (below), and Delu's hello on the first-run page.

It poses and moves exactly as the colour pad does. A pear pad next to body text reads as a highlight; one colour reads as someone speaking in the margin.

Cost: the pad is four small vector layers (pad, corner, eyes, mouth), each one flat colour, cut from the kit by `scripts/brand-assets.sh`. A moment repaints the sidebar's library row for its length and then stops. Nothing is allocated per frame. The mouth added one layer: one more cached sprite per size the pad is drawn at (44 px square at 2x for the 22 px tile, about 2 KB) and 0.3 KB of SVG in the bundle; no timer, no frame request and no state of its own. The one-colour face uses the same layers with a second pad layer (0.3 KB) and paints the eyes and the mouth in the surface's colour. The worried mouth is a fifth layer that replaces the round one while it shows (never both): 1 KB of SVG, one more cached sprite at the sizes a worried face is drawn (22 and 28 px), and one more 16 px icon (`delu-mark-error.svg`, 1.5 KB). The still mark's swap costs nothing per frame; the Worry moment asks for frames for `--dur-peek` and stops.

### Delu while you speak

A voice surface (the listening popover or sheet, the routing card, the filed toast) carries Delu's face in its header: 28 px, 22 px in the toast. It is the same four layers as the pad in the sidebar, in one colour (the ink of the title beside it; see "One colour where Delu is a character"), and every pose is one from the table above, held for as long as the state lasts, the way Nap is held. Spec: [voice-capture.md §16.2](../docs/spec/specs/voice-capture.md). Drawn in [mockup-voice.html](mockup-voice.html) and [voice/](voice/).

| State | Pose | Moment on entering |
|---|---|---|
| Listening | Perk up, held: eyes open wide, the corner standing, the mouth shut small (all ears) | **Listen.** The eyes open (`--dur-short`), the mouth closes up and the corner stands up (`--dur-beat`, `--spring-hop` on the corner), then all stay. Once per voice note |
| Listening, nothing to hear | Corner still up, eyes at their plain size, the mouth back to the logo's size | None |
| Paused | At rest: eyes shut, corner down, the logo's mouth | None |
| Finishing, and the card | Eyes open and down, on your words, lips together. Corner down | None |
| The card, Unsure | Sheepish, held: eyes down and away, corner drooped, the mouth pursed to the other side | None |
| Filed (the toast) | Glad: the shut eyes turned the other way up over an open "o" | **Got it.** The Hop, once (`--dur-beat`, `--spring-hop`, `--hop`), 120 ms after the toast starts |
| It could not listen, or could not file ("Didn't hear anything.", "Couldn't write to the note.") | Worried: the logo's shut eyes over the wave, corner as drawn | **Worried.** The mouth turns once (`--dur-medium`); see "Worried" |

Rules, on top of the ones above:

- **Two moments a voice note, at most:** Listen and Got it (and the worried mouth turning, if it fails). Every other change is a pose that swaps on the frame the state changes, like the status text. Delu never moves while you talk: not to loudness, not to words, not to silence.
- **One live face.** While a voice surface is open, the pad in the sidebar stays at rest and plays no moment (rule 8).
- **Same limiter.** Listen counts as Perk up (4 s) and Got it as Hop (1 s). The typing rule does not hold them back: Speak and Put it here are the writer's own key or tap, like ⌘↵. "Later" and "Delete" get no Delu and no hop; "Inbox" is a filing and gets both.
- **It goes with its surface.** The face shows wherever the voice surface does, phone included, and leaves with it. The toast is on screen for 8 s at most. Nothing of it stays behind, so Delu still ends shut.
- **Reduced:** the poses swap and nothing moves. No Listen, no Got it, no turning mouth.
- **Not on a decision.** The consent sheets have no face, and neither do the errors that are the system's to fix (no microphone, permission denied, the device full): they show the thing to fix. The exceptions are the first-time microphone sheet and the failures Delu owns ("Didn't hear anything.", a voice note it could not file), which show Delu worried.
- **No new drawing.** Glad eyes are the shut-eyes path mirrored about the eye line. Wide eyes and the standing corner are the scales Perk up already uses (1.18 and 1.25); sheepish is its shift and droop. The mouth's sizes are the ones in "The mouth". The looks down (Finishing, Unsure) stop short of the mouth, which sits under the eyes.
- **Never while you talk.** The mouth is shut for as long as Listening lasts. Delu has no speaking pose anywhere: its answers are text.

## 6. What changed from the old motion rules

DESIGN.md §9 said "no springs, no overshoot" and allowed 90 and 160 ms only. The owner then asked for a fun, whimsical app. This system keeps panels, pages and text free of overshoot and adds, on purpose:

- three durations (`--dur-exit`, `--dur-medium`, `--dur-long`) and the `--ease-move` curve;
- `--spring-soft`, only for things landing after a drag (1 % overshoot);
- `--spring-pop` for small marks and `--spring-hop` for Delu and the pear button;
- underlines that are drawn instead of faded;
- Delu's ten moments, and its poses in the voice surfaces (§5, "Delu while you speak");
- three levels. **Playful** (the default) plays everything; **Gentle** is short ease-outs and an 8 px nudge, with no springs, no stagger and no Delu moments; **Off** — which the OS reduced-motion setting selects on its own — is a static end state that schedules no frames.

Still true: no loops, no idle animation, no blur or gradients, no layout animation of the text, focus rings instant, working state is text.

## 7. How to check

- Idle: after any animation ends the window requests no frames. `cicd/perf.yaml` (`idle` step) must still read 0 % at 2,000 notes.
- Frame time: the harness (`app/tools/harness`) during a sheet open and the graph settle, inside 8 ms native and 16 ms web. The sidebar's move is measured in [PERFORMANCE.md](../docs/architecture/PERFORMANCE.md), "The sidebar's move": a transition frame's draw is 3.7 ms median, 5.7 ms max in the web build, with no per-frame layout.
- The move: `docs/screenshots/motion/sidebar-mid-1440.png` freezes it at 50 ms (the page glided right, the sidebar half in, its edge bowed) and `sidebar-drawer-mid-820.png` is the tablet drawer at 60 ms of its own spring.
- Static frames: `scripts/design-diff.py` at 1438×1098 compares settled frames, so motion must end on the designed frame exactly.
- Levels: set Motion to Off, Gentle and Playful in turn (and turn on the OS Reduce Motion, which must select Off) and walk the surfaces. Off draws every end state at once and schedules no frame; Gentle never overshoots; Playful plays the table above.
- Presets, side by side: `docs/screenshots/motion/palette-mid-1440.png` and `palette-mid-390.png` freeze the palette's arrival at 60 ms in both presets (Playful has one staggered row on screen, Gentle has every row and no wait), and `palette-off-1440.png` is the OS reduced-motion setting: the palette is fully there on the first frame.
- Unit tests in `design::motion`: curves start at 0 and end at 1, overshoot is bounded, every token is finite, the rate limiter drops what it should.

## 8. What is built in the app

The tokens and the two levels live in `apps/delu-pad/src/design/motion.rs`; Delu's face and moments in `apps/delu-pad/src/delu_face.rs`.

| Surface | State |
| --- | --- |
| Tokens, curves, springs, the Off/Gentle/Playful levels and the OS reduced-motion override (web, macOS) | Built. The curves are tested against the mockup's own formulas at five points |
| Delu's moments with the rate limiter; live face in the sidebar, touch sidebar and phone library | Built, with the mouth (§5, "The mouth"): `Pose::mouth` and `mouth_dx` in `delu_face.rs` |
| The one-colour face (§5, "One colour where Delu is a character") | Built: `Coat::Mono` in `delu_face.rs`, used by the voice header, the filed toast and the first-run hello. The still mark is `assets/icons/delu-mark.svg` |
| Worried (§5, "Worried") | Built: `Moment::Worry`, `Held::Worried`, `worried_at` and `mark` in `delu_face.rs`. The reader status (top bar, phone count, phone dock pill) swaps to `delu-mark-error` while `State::troubled`; a failed read plays Worry on the sidebar pad; the failed voice surface and the "so I left it" toasts carry the worried face. Not built: errors of the graph panels and of sync carry no Delu mark, so they have no worried face |
| First-run hello (wiggle, then a peek) | Built: plays once on the first-run page, which now shows Delu's tile instead of the illustration |
| Check me press hop | Built on the desktop top bar; the phone dock button does not hop yet |
| Theme blink (veil and Delu's blink) | Built |
| Menus, submenus, dropdowns, dialogs | Built, with exits, and reversible. Every `Popover` carries its own presence (`motion::MenuShow`, keyed by the menu): it drops its 4 px on the menu spring and leaves back through them over `--dur-exit`, turning around from where it is if it is opened again mid-fade. The editor's menus (block, right-click, link, emoji, cover, button, reminder and the rest of `Menu`), the history list, the sidebar's row and library menus, 回收站's row and 自动删除 menus, the breadcrumb's menu, and 外观's theme and font lists and 通用's pickers all keep their state (or a copy of it) for the exit; a menu closed by choosing a row also fades, and the block still changes on the same frame. A fading menu registers no hitboxes (`motion::inert`), so the next press belongs to the page under it |
| Palette and its scrim | Built, with the panel's spring, the exit and the staggered first results (45 ms × 6, once per opening) |
| Toast arrival | Built (the exit is the fade that was there) |
| Phone bottom sheet rise, tablet drawer slide and scrim | The sheet: built, it springs in (ζ 0.62, 360 ms); a release after a drag settles on the web build only. The library drawer: built as one flow (`DrawerFlow`), the drawer follows a finger 1:1 and a tap or release settles it on the critically damped `motion::drawer_flow` (360 ms in, 240 out; 200/140 at Gentle) with the leading edge's bow (T3) drawn while it moves and straight at rest |
| Consent sheet | Built, with its exit: the scrim fades in and the card rises on a phone; both stay for `--dur-exit`, the scrim fading and the card sliding back down (`delu_consent.rs`) |
| Underline draw-in, highlight sweep | Built |
| Margin note arrival and card opening | Built, on the card spring (ζ 0.70, 280 ms). Dismiss fades the card out over the strip, and the strip fades out over its last `--dur-exit` before the 8 s undo window ends (one extra callback). Closing an open card fades its surface out. Pin has Delu's reaction but no card exit |
| Switch thumb pop | Built |
| Note open fade, settings page arrival | Built. The settings page's fade is reversible (`motion::Fade`): it arrives 16 px up over `--dur-medium`, and on the way out it stays drawn where it is over `--dur-exit` while the place it returns to is drawn under it |
| Title travels from a row (§4) | Built: Playful only, behind the Titles travel switch in Appearance. The copy is the editor's own first title line painted transformed (vendor patches 0153, 0155); it fades in over the first quarter while the row keeps its label, the rest of the title fades in over the last 40 %, and Back and Forward never travel |
| Desktop and tablet sidebar, every screen | Built (motion v2 step 3): the room changes in one layout at the end of the move, the page glides by a prepaint offset (Home, Note, Graph, Settings, Trash and a quick page), a second ⌘\\ turns the move around, Playful glides it (300 ms, no overshoot) with T3's bent edge, Gentle eases it straight, Off is instant. The breadcrumb, the pair and the status bar's path glide by the pane's own edge and land with the page; the toggle is handed over in place |
| Focus mode | The desktop top bar fades out as the focus strip fades in; the margin notes fade back on leaving. Not built: the margin notes fading out on entering |
| Graph empty state, node settle, camera, hover | Built. Nodes settle on their spring (ζ 0.60, 520 ms, 9.5 % overshoot) and the camera eases to a pick, Focus and the zoom buttons (ζ 0.65, 420 ms; a wheel, pinch or one-finger pan cancels it). A finger's pan arrives as GPUI's touch-recognized scroll steps and follows it 1:1 on both axes at once (the canvas opts out of the recognizer's dominant-axis lock, which lists keep), and the platform's fling carries the pan on in the same direction after the finger lifts; a tap is a click. Hovering a note also fades the lines of notes that are not its neighbours with the labels (`--dur-micro`) |
| Graph confirm | Built: the line is dashed first and drawn solid along its length over `--dur-medium`. Undo is instant, as designed |
| Graph zoom into a note (the card, landing, leaving) | Not built. Designed in [mockup-graph-zoom.html](mockup-graph-zoom.html); slices 3 to 5 of [graph-zoom-into-note.md](../docs/plans/graph-zoom-into-note.md), owner decisions 12 Dec 2026 |
| Slash menu rows stagger | Built |
| History scrub track and blend (§4) | Built: the drawer track (desktop) and the compact-banner track (phone) drive the same blend in the preview page (`editor/version_morph.rs`, painted through the editor's text element). Playful slides and fades words, Gentle crossfades blocks, Off steps at the midpoint. The handle label shows on hover and drag; end labels are the oldest date and Now |
| Drag lift | Not built |
| Navigation (§4): arrows, the history list, leaving Settings, the Graph and Trash | Arrows, the history list and leaving Settings are built: Settings — its section column and its page — stays drawn at the place it had while it fades (`--dur-exit`, `ease_in`), the place underneath drawn at once, and a close mid-open or an open mid-close turns around from where it is (`motion::Fade`). On a phone the open is the same move backwards: the screen it was opened from (the note's bar and editor, or the library) stays drawn under the sheet while the sheet fades in, paint only, so the first frame is not the bare page (QA 62). The Graph and Trash exits are not built. Back and Forward use the note open fade. Designed in [mockup-navigation.html](mockup-navigation.html) |
| Voice capture (§4) and Delu while you speak (§5) | The surface moves of §4 are not built. Delu's held poses and the glad hop are (`Held` and `glad_hop` in `delu_face.rs`, in the voice header and the filed toast), with their mouths. Designed in [mockup-voice.html](mockup-voice.html) |

Exits: GPUI drops an element the frame its state says it is gone, so an exit needs the owner to keep it alive for `--dur-exit`. `motion::presence` does that for a surface whose state is open or closed (a sheet, the consent card, a menu's data). `motion::Fade` does it for a page that replaces the place it was opened from (Settings), and `motion::MenuShow` for a popover: both carry the surface's own presence, so a second change of state turns the fade around instead of starting it again. A fading surface is paint only (`motion::inert`, `Window::with_muted_hitboxes`): it answers no press, and the page under it keeps the pointer.

### The caret

The caret blinks for 10 blinks (10 s) after a key, a click or focus, then stays on. It stops at once when the editor loses focus, and focus restarts it (the same shape as Zed's `BlinkManager`). A settled editor, an unfocused one and a page with no caret ask for no frames. Measured on the web build, idle animation frames per second: 1.4 before, 0.00 after the blink ends (8.7 s sample, rAF counter).
In Paper mode the caret does not blink and is 1 px wider.

### Checking motion deterministically (dev builds)

`motion::freeze` pins the age of every animation that begins after it, so a screenshot lands on an exact frame; whatever was already on screen keeps its real age and stays settled. It exists only in tests and in the quick web builds (`dev-seed`, `devtools`); release builds read the app clock. The app clock is `crate::clock` (`apps/delu-pad/src/clock.rs`): the system clock in a build, and in a test GPUI's test clock, which only the test advances (`TestClock` in `vendor/gpui/crates/gpui_scheduler/src/clock.rs`, `advance_clock` in `vendor/gpui/crates/gpui/src/executor.rs`), so a test moves time with `crate::clock::advance` and never sleeps. `motion::since` and `motion::now` read it, and `freeze` sits on top. In the page: `?motion_t=<ms>`, `?motion=off|gentle|playful|reduced` (`reduced` sets the OS flag), and `window.deluMotion.freeze(ms)` (negative thaws), `.play(name)` (any moment, past the limiter), `.level("off"|"gentle"|"playful"|"reduced")`. To capture a strip: `freeze(0)`, trigger the surface, then `freeze(t)` and screenshot for each `t`. Strips are in `docs/screenshots/motion/`.
