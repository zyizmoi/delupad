# Text drag, take two

A standalone HTML/CSS/JS study for moving a run of selected text with live reflow.
No frameworks, no build step. Open `../text-drag-v2.html` directly, or serve the repo
and open `/design/mockups/text-drag-v2.html`.

The selected words themselves travel in the same face, size and selection fill. The
paragraph opens a gap exactly the carried width at the closest word edge to the pointer;
the words after it FLIP to their new layout. Releasing slots the run into the gap; Escape
returns it. Touch lifts on a 480 ms long press on the selection, then follows the finger.

## Controls

- **Source while it is away:** the source seals immediately, or keeps a faint gap until drop.
- **The carried text:** exactly on the target line's baseline, or lifted with a paper backing
  and soft shadow.
- **Motion:** spring (default) or ease. The spring exposes stiffness, damping, overshoot and
  ripple; damping and overshoot are two views of the same ratio, so either slider moves the
  other. Ripple is the per-word delay by distance from the gap.
- **Reduced motion:** no spring, no ripple, no fade; the gap and the drop are instant.
  `prefers-reduced-motion` selects it on load.
- `Esc` cancels, `C` hides the panel, `?clean=1` opens without the panel and `?hud=1` shows
  layout/frame timings.

## Captures

Captured through Orca's built-in browser (Chromium) at 1950 × 1339, clean view.

1. `00-controls.png` — the note and the comparison panel.
2. `01-before.png` — the phrase selected, before the lift.
3. `02-gap-opening.png` — in motion: the source has closed, the gap is opening on the
   second paragraph, and line-changing words are fading through the wrap.
4. `03-mid-drag.png` — settled on the third paragraph; the line after the gap has reflowed.
5. `04-drop.png` — released; the run is now part of the third paragraph.
6. `05-float-faint.png` — the faint source gap and the floating carried-text variants.

The stills use the debug `demo` hook (`lift`, `moveToLine`, `snap`, `drop`) so each frame is
deterministic; the interaction itself is pointer/touch events, not the hook.

## Release and hit-test safety

A release is accepted from a window-level `pointerup` (and `document` capture), a
`pointermove` with no button held, a `mouseup` fallback, a window blur and a hidden tab; a
second release while the run is landing is ignored. The target is read from the stable
source-closed base, never from the transformed word boxes: the open gap and the carried
run are sticky, and a point past a row's last word maps to that row's end rather than its
start. `demo.sweep(line)` returns the slots across a row for checking monotonicity.

## Measurements

On this machine, in Orca's browser, with the 150-word note (620 px measure, 106 words moving
at the peak boundary change):

| Work | Time |
| --- | --- |
| Re-layout on a boundary change (move gap, read all word boxes) | 0.2–0.9 ms |
| Per-frame JS + style writes at the peak (106 words) | 0.1–0.9 ms |
| Initial layout after the web font loads | 3.5 ms |

Per frame the code only writes transforms (plus a compositor-only opacity fade for words
that change line); no layout is read or written in the animation loop. Layout happens once
when the pointer crosses a word edge, which is at most a few times per frame and normally
much less. The carried text is one composited layer; words are not promoted with
`will-change`.

A true display FPS could not be measured through Orca's offscreen tab: it throttles
`requestAnimationFrame` to 2–38 fps when it is not driving frames, and a short active run
reported 180 fps. The frame-time headroom is therefore the useful number: under 1 ms of JS
at 120 Hz leaves over 7 ms for paint. Confirm on a 120 Hz phone in the product build.

`?hud=1` shows the same layout and frame timings live.
