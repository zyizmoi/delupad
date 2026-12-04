# Delu Pad Design System

Status: **final as of 2026-11-22** (decided by the user). It landed on the data table first and is now being rolled out to the whole app (progress in [COMPONENTS.md](COMPONENTS.md)). When this file and the code disagree, the code wins: tokens are in `src/design/mod.rs`, components are in the files of `src/design/`, and the viewer panel for all components is in `src/gallery/`.

## 1. In one sentence

**shadcn/ui Nova colors plus Vega spacing, with affectUI's feel on the edges of popups and cards.**

Three principles:

1. **Take the spacing from Vega, and the control heights from the design.** Button 28, input 34, menu item 32, popup padding 16, table header 40, cell padding 8. Do not go as loose as Maia (pill controls, menus with radius 18, header 48). Do not go as tight as affectUI (28 controls, 13px text).
2. **Keep Vega's radius steps for now.** Controls, menus and popups use 8, menu items 6, cards 14. Over the long term we want it rounder. The way to do that is to **move components up a step** (as Maia does, menu from md to xl). Do not raise the base value `R`. Changing `R` only scales everything in proportion, and the character of the style stays the same.
3. **Floating things and cards get one crisp line on the edge.** shadcn uses a 1px border plus a shadow on top. The two layers stack and the edge looks blurry. We use affectUI's way instead: a 0.5px hairline ring (drawn with a shadow) plus a soft drop shadow set away from the edge. Controls (input, select, outline button) keep Vega's solid 1px line. The edge of something you can click or type in must be clear.

Colors come from Nova's neutral grays. We do not use affectUI's black-and-white opacities: affectUI as a whole is too faint.

### How we got here

From 2026-11-21 we used Nova colors with Maia spacing. After that we built a side-by-side affectUI style for comparison (see section 6). On 2026-11-22 the user reviewed the two:

- Overall they prefer shadcn. affectUI is too tight and too faint.
- But affectUI's popups feel better, because of the edge.
- Maia's radius and whitespace are too large. Use Vega instead.

That gave the three principles above.

### Sources

- shadcn/ui: `shadcn-ui/ui` @ `bfa64ff`, MIT.
  - Colors: `apps/v4/registry/themes.ts` (Neutral), `apps/v4/registry/styles/style-nova.css`.
  - Sizes and radius: `style-vega.css`, checked by measuring on ui.shadcn.com/create (Vega / Neutral / Radius Default).
- affectUI: [flohoeller/affectui](https://github.com/flohoeller/affectui) @ `e627e5b`, the clean style (`components/*-clean.tsx`), MIT. We took only the shadows of popups and cards.
- We copy only values and style recipes from both, not code. They are listed in THIRD_PARTY.md. Components are written for GPUI, and we port a component only when it is needed.
- We do not use BoardUI as a reference (Pro license, not suitable for an open-source repo). GPUI Kit (longbridge/gpui-component, Apache-2.0) can serve as an implementation reference (how to do keyboard navigation, focus and dialogs for menus in GPUI). Do not copy whole blocks of code. If something is really adapted from it, list it in THIRD_PARTY.md.
- **From 2026-11-23, details follow shadcn exactly** (maintainer's request). The only allowed deviations are the three kinds listed in "Deviations from shadcn" below.

## 2. Tokens (`src/design/mod.rs`)

There are four groups: `color`, `chip`, `geo()`, `shadow`, plus a base radius `R`.

### Colors `color`

Semantic colors keep shadcn's names, but the values are Delu Pad's paper and ink (`design::color` reads `delu_theme::Token`, values in section 3 of design/design-notes.md). There is one light set and one dark set, chosen with `theme::dark()`. Changing the theme only swaps this table.

| token | taken from | light | dark | used for |
|---|---|---|---|---|
| `foreground` | `--ink` | #1c1712 | #eae7e2 | body text, table header |
| `muted_foreground` | `--ink-3` | #66615a | #95928b | captions, icons, line numbers, placeholders |
| `background` | `--paper` | #f9f6f1 | #15120f | note background |
| `popover` / `card` / `field` | `--raised` | #fdfcf8 | #1e1b17 | menus, popups, cards, inputs |
| `primary` | `--ink` | #1c1712 | #eae7e2 | primary button, checked checkbox, switch that is on |
| `secondary` / `muted` / `accent` | `--paper-3` | #e7e3da | #221f1a | selected row, column or cell; highlighted menu item; text button on hover and when active |
| `border` | `--rule` | #dedad2 | #282520 | table lines, dividers |
| `input` | `--rule-3` | #8c877e | #6d6861 | edge of inputs, checkboxes and switch tracks (marks a control) |
| `ring` / `focus_ring` | `--focus` | #1c1712 | #e2df50 | focus ring (2px solid, opaque) |
| `overlay` | `--scrim` | ink 28% | dark brown 50% | scrim under dialogs |
| `destructive` | n/a | #e7000b | #ff6467 | delete (oklch(0.577 0.245 27.325) / oklch(0.704 0.191 22.216)) |

Selection uses `--sel` (`Token::Sel`, light oklch(86% 0.022 85), dark oklch(35% 0.018 80)). Pear yellow is not used for it anywhere: pear yellow means "already highlighted". Links are olive oklch(42% 0.11 108) (`delu_theme::link()`, dark uses `--hl`). Pear yellow is only for the logo, Check me, the icons of callout blocks and the author's own highlights. UI states (hover, selected, checked, the border of the rename box) always use the neutral colors above. The old blue scale `theme::craft::B*` is now an ink scale (B500 is `--ink`).

The only differences from shadcn are the allowed kinds, listed below in "Deviations from shadcn".

### Deviations from shadcn

Only these three kinds. Everything else follows shadcn.

**A. Edges.** The edge of popovers, cards and dialogs is a 1px `--rule-2` ring (`shadow::ring`) plus the design's shadow (see "Shadows: levels"). This replaces shadcn's `ring-1 ring-foreground/10` plus `shadow-*`. Controls (input, outline button, checkbox) use a solid 1px line.

**B. Radius.** We use the design's steps 4 / 6 / 10 / 14 / 22 (see "Radius"), no longer derived from shadcn's R. On macOS the corners are drawn as continuous corners (GPUI patch 0047, which only changes the Metal shader). Windows and wgpu still draw plain arcs.

**C. Forced by GPUI limits.**

- **A light input gets a `--raised` fill on top of the paper color.** GPUI draws shadows under the element, so a transparent fill would show the shadow through. In the design, inputs and buttons have no shadow anyway (`xs()` is empty).
- **The block handle is 26 high, 42 / 28 wide.** We compose one button with no seam drawn in the middle (maintainer, 2026-11-24: it is one control). The editor places the handle at a fixed size, and the size does not change.
- **Letter spacing of menu shortcuts** (`tracking-widest`): GPUI has no letter-spacing, so we split the characters and put a 0.1em gap after each to imitate it.
- **Blur of the dialog scrim** (`backdrop-blur-xs`): GPUI cannot draw background blur. The design has no blur either, only the flat `--scrim` color.
- **Tooltips do not wrap automatically** (`max-w-xs`): the tooltip is positioned by measuring the line width, and the caller breaks lines with `\n`.
- **The focus ring is drawn as a hollow ring.** The design is `outline: 2px solid var(--focus); outline-offset: 2px`. GPUI has no outline, so we draw a hollow rounded box over the control (`focus::ring`, width 2, 2 away from the box, opaque). While typing, an input gets a `--focus` border plus the 2px ring. When it shows follows Radix's `:focus-visible`.
- **Icon-only xs buttons use a 16 icon.** shadcn's icon-xs is `size-3` (12). The ..., New and close × buttons on sidebar rows were all 15-16 before, and 12 looks small and thin (maintainer, 2026-11-24). An xs button with text is still 12.

### Option colors `chip`

Colors for single-select and multi-select options. shadcn has none, so we defined our own:

- Light: Tailwind 200 for the fill, 800 for the text.
- Dark: 950 at 60% for the fill, 400 or 500 for the text.
- Nine colors plus gray: blue, green, yellow, orange, red, pink, purple, cyan, sky (`chip::ALL`), plus gray (`chip::neutral()`: `secondary` fill, `muted-foreground` text).
- Colors 11-20 in old files are still the dark row from Feishu.

### Radius

All radii come from one ruler in the design (section 4 of design/design-notes.md, `design::radius`):

| step | value | used for |
|---|---|---|
| `XS` | 4 | keycaps, checkboxes, anchors |
| `SM` | 6 | buttons, inputs, selects, textareas, menu items, toolbar buttons, tooltips |
| `MD` | 10 | menus, outer frame of a segmented control, callout blocks, an open note; `design::R` equals it |
| `LG` | 14 | dialogs, cards (the outer frame of a table in a page), Toast, command palette |
| `XL` | 22 | top corners of the phone bottom sheet |
| pill | `radius::PILL` | option tags, switch |

- **To change a radius, change the step in the `design::G` table. Do not write numbers.**
- **Continuous corners (macOS).** Patch 0047 draws every corner as an Apple-style continuous corner. A corner of radius r starts 1.528 r away from the corner. It is a superellipse that meets the radius-r arc on the diagonal. When it does not fit (a pill), it falls back to an arc. The shaders for Windows (DirectX) and Linux / web (wgpu) are unchanged, so the same radius is drawn as an arc.

### Sizes `geo()`

Take every size from `geo()`. Do not write sizes inline in components.

| | value |
|---|---|
| font size | 14 (`text-sm`, line height 20); small text 12 (`text-xs`, line height 16) |
| button | default 28, Sm 28, toolbar 28, Lg 34 (used next to inputs), Xs 24 (12px text, 12 icon); left and right 10 (Xs 8), 8 on the icon side (Sm, Xs 6) |
| input, select | height 34, left and right 10; the small size in panels is 28 high |
| textarea | padding 10 |
| menu | padding 4; menu item height 32, left and right 8, gap between icon and text 8; dividers run full width |
| popup | padding 16, 16 between fields, 8 between filter and sort rows, label 8 above the control |
| option tag | height 20, left and right 8 |
| checkbox, switch | 16; switch 30×18, knob 14, 2 from the edge, slide 160ms (`--ease-out`), no shadow |
| segmented control | height 36, padding 3; each segment 29 high, left and right 8, radius 6 |
| dialog | default width 448 (AlertDialog 512), padding 24, close × 32, 16 from top and right |
| Toast | width 356, padding 16, gap 6, 13px text, radius 18. Structure follows Sonner: type icon + title + optional description (second line, `muted-foreground`) + optional action button (Xs primary) + optional close button (a 20 circle at the top left). Title and description wrap on their own, up to 3 lines, and extra text gets an ellipsis. Shown for 4 seconds, 6 seconds when it has an action (to leave time to reach the button), and fades out over the last 0.12 seconds (75% of `--dur-short`, `--ease-in`). Each window has one stack: the newest is in front, at most 3 are shown, and the two behind peek out 10 each from under the one in front, each level 9 narrower. When the pointer is over the stack it expands into one column (gap 14) and pauses all timers, and each timer resumes when the pointer leaves. When focus is on a toast (after clicking it), Esc closes the front one, and when all toasts are closed focus goes back to where it was. When focus is elsewhere, Esc goes to the editor, menu or dialog as before (same as Radix Toast and Sonner). When a toast with the same content appears again, it does not stack a new one. The existing one moves to the front and its timer restarts |
| tooltip | 10 from the trigger, appears immediately (`delayDuration = 0`) |
| table | header 40, cell left and right 8, row height 36 (low) or 44 (medium), add record 36, summary bar 40, group title 36 |

### Shadows `shadow`: two levels

The design has only two shadow levels (section 4 of design/design-notes.md). Nothing else casts a shadow. All shadows are in `design::shadow`. Dark uses the dark values from the design, with no extra factor.

| token | composition | used for |
|---|---|---|
| `note()` (`--shadow-note`) | 0 1 2 ink 7%; dark 0 1 2 black 40% | open note card (reader's and the author's own), the selected segment of a segmented control, opaque surfaces at rest (file cards, inline buttons, app icon), document cards on the folder page (`sheet()`, `rest()`, `sm()` are all this) |
| `pop()` (`--shadow-pop`) | 0 16 40 −16 ink 34%; dark 0 16 40 −16 black 70% | every temporary layer: command palette, menus, popover panels, dialogs, phone sheets, Toast, dragged blocks and cards (`popover()`, `toast()`, `dialog()` are `pop()` plus a 1px `--rule-2` edge) |
| `frame()` | 1px `--rule-2` ring + `note()` | cards: the outer frame of a table in a page, cards in the component library |
| `xs()`, `plane()` | empty | inputs, outline buttons, the edge of the note plane pressed against the sidebar: no shadow in the design |
| `sticky()` | 1 0 3 / 1 0 2 −1 to the right | right edge of the frozen column in the data table (a function, not a level) |
| `ring(c, w)` | ring of width `w` | lists embedded in a popup (0.5px `border`), the ring of an input while typing |

- How to choose: something resting on the page uses at most `note()`. Something that appears on click, is being dragged, or lasts a few seconds (a toast) uses `pop()`.
- The shadow of folder cards on the folder page (drawn by `paint_drop_shadows` in `folder_card.rs`) is part of the illustration and is not covered here.
- **GPUI limit:** the shadow is drawn under the element, and the whole block gets covered. So an element that draws its edge with a shadow must have its own opaque fill (a card needs `bg(Theme::bg_body())`). Semi-transparent things (such as a color swatch) can only use a 1px border.

### Font weights

Fonts are static instances, Latin subset, embedded in the program (`src/delu_fonts.rs`, `assets/fonts/delu/`): Bricolage Grotesque 400 / 500 / 550 / 600 / 650 / 700 / 750 / 800, Newsreader 370 / 400 / 400 italic / 600, Geist Mono 400 / 500. The design's CSS uses 550, 600, 700, 800 and 370 for dark body text. Each extra instance costs about 69 KB (5 were added, about 350 KB, about 250 KB after compression in the web wasm). In dark mode body text uses 370 (`theme::prose_weight()`). For any other requested weight we take that instance, or the nearest one if it does not exist.

## 3. Components

The component library is in `src/design/`. The list, usage rules and replacement progress are in [COMPONENTS.md](COMPONENTS.md). The table below gives the names in the data table's `src/table/style.rs` (they now all forward to the component library) and their key points.

| component | shadcn equivalent | key points |
|---|---|---|
| `primary_btn` | Button default | `primary` fill, `primary/80` on hover, 28 high, radius 6 |
| `plain_btn` | Button outline | `border` hairline plus `xs`; dark: `input` edge, `input/30` fill |
| `ghost_btn` / `icon_btn` / `tool_btn` | Button ghost | no fill, `muted` on hover and when active (dark hover `muted/50`; one step up on dark popovers); toolbar 28 high |
| `danger_btn` | Button destructive | light fill and text in `destructive` |
| `field_box` / `input_box` | Input | `input` hairline, 34 / 28 high, radius 6; while typing, a `--focus` edge plus a 2px ring |
| `area_box` | Textarea | radius 6, padding 10 |
| `select_trigger` / `select_box` / `pick_box` | SelectTrigger | looks like an input; when open it looks like an input while typing |
| `field_label` | Label | 14, `foreground`, 8 above the control |
| `checkbox` | Checkbox | 16, radius 4, checked is `primary` |
| `switch` | Switch | 32×18, on is `primary`, off is `input` |
| `segmented` / `seg_track` / `segment` | Tabs | `muted` fill, 36 high, radius 10, padding 3; the selected segment has a `--raised` fill plus a `note()` shadow (dark: `input/30` plus an `input` edge), radius 6 |
| `swatch` | n/a | color swatch; when selected, a 2pt ring drawn with a border (semi-transparent) |
| `design::Slider` | Slider | track 6pt `muted`, selected part `primary`; thumb 16pt `background` fill, `primary` edge, `note()` shadow, on hover a 4pt semi-transparent `ring` halo |
| `tag` / `link_chip` / `person` | Badge | 20 high, pill, 12px text |
| `popover` | DropdownMenuContent / PopoverContent | `popover` fill, radius 8, `shadow::popover()`, no stroke |
| `menu_row` / `menu_item` / `list_row` / `menu_title` / `menu_rule` | DropdownMenuItem / Label / Separator | 32 high, radius 6; the highlighted row has an `accent` fill and `accent-foreground` text; a disabled row is 50% for the whole row; divider is `border`, 0.5pt, pulled in 12 on each side (aligned with the icons and text in the row; decided by the maintainer 2026-11-24) |
| the editor's floating toolbar, block handle | built from Toggle, ButtonGroup and Popover (`design::toolbar`) | toolbar has a popover fill, padding 4, tools 32 high, gap 4; pressed / expanded is `muted`, no shadow; the block handle is one outline xs button with no line between the type icon and ⋮⋮ |
| `inset_list` | n/a | list embedded in a popup: looks like a menu, 0.5px ring, does not float |
| `panel_title` / `close_btn` / `kbd` / `chip_x` | n/a | panel title, close button, shortcut key, × on an option |

The data table grid itself (shadcn has only static tables):

- The header has no fill, and its text uses `foreground`.
- Selected cells and rows use `muted`.
- The selection has a 2pt `ring` frame around the outside. The current cell inside the selection has no fill and gets a 1pt thin outline (like Excel).
- When embedded in a page, the whole table is one card: radius 14, `shadow::frame()`, no border.

## 4. How to use and extend

- The UI uses only components and tokens from `src/design/` (in the data table you can also use the forwarding names in `style.rs`). Do not write hex colors. Do not write radius, border and shadow inline.
- **Pointer:** clickable controls such as buttons, menu items, rows and switches use the normal arrow (`cursor_default()`, like native macOS controls and shadcn). The hand is only for links: links in body text, @documents and footnotes (#538). The drawing board keeps Excalidraw's pointers.
- **A component is missing:**
  1. First find the matching component in the shadcn source. Look at `style-nova.css` for colors, and `style-vega.css` for sizes and radius.
  2. Use `shadow::popover()` / `shadow::frame()` for the edge of layers and cards. Do not copy shadcn's `ring-1` plus `shadow-md`.
  3. Write it as one component in `src/design/` (a `RenderOnce` struct), add it to the component library panel (`src/gallery/pages.rs`, at least one interactive instance), and list it in COMPONENTS.md.
- **A token is missing:** take it from shadcn's theme and scales, and add it to `src/design/mod.rs`. Write a new radius in the form `R ± n`.
- **Component library panel:** `scripts/components.sh` builds and opens it on its own (it is `delu-pad --components`, or `DELU_COMPONENTS=1` in UI scripts). It does not open the main window and does not touch the document library. On the left is the component list, on the right the current component: first interactive instances (clickable, switchable, typeable, menus that open and select, popups that open and close), then static comparisons of the hover state, expanded state, disabled state and so on. The top switches between light, dark and a light / dark comparison. After changing a token or component, check it here in light and dark first.

## 5. Next

1. ~~Turn the functions in `style.rs` into proper components and move them to `src/design/`~~ (done 2026-11-22).
2. Migrate the rest of the app module by module: the menus of the app shell are done, and the order of the rest is in COMPONENTS.md.
3. ~~Fonts: evaluate bundling a UI font with a medium weight, to supply shadcn's 500 weight~~ (no need to bundle: since patch 0090 the system font's 500 is Medium; whether components switch to 500 is decided separately).
4. Radius step-up: when the overall migration is done, try a rounder version using the method in section 2.

## 6. The affectUI style used for comparison (code deleted)

Before the design was final, we built a whole affectUI style side by side in the code (`design::Look::Affect`, `DELU_LOOK=affect`), to compare component by component. It was deleted on 2026-11-22 when the component library was built: tokens and components no longer branch by style, and the component display (now the component library panel) became a light / dark comparison. The comparison of the two at that time is kept in the table below.

| | final (shadcn) | affectUI (Clean) |
|---|---|---|
| body text | 14 | 13 |
| button | height 36, radius 8 | height 28, radius 6 |
| input | 36 / 32, radius 8 | 32 (form) / 28 (panel), radius 8 / 6 |
| control edge | solid 1px `input` plus shadow-xs | 0.5px ring (black 8%) plus a very light drop shadow |
| popup and card edge | same as the right column (taken from affectUI) | 0.5px ring plus drop shadow |
| color | solid neutral gray scale | black and white with opacity: text 88% / 61% / 45% / 30%, fill 3-6% |
| menu | radius 8, row height 32, radius 6 | radius 12, row height 32, radius 8, divider ends inset 6 |
| popup | padding 16, gap 16 | padding 14, gap 12 |
| option tag | Tailwind 200 fill / 800 text, pill | hue at 12% fill / text one step darker, radius 5 |
| focus, selection | gray `ring` | blue (`rgba(0,96,226,.7)`) |
| table | header 40, row height 36 / 44 | header 32, row height 32 / 40 |

In dark mode affectUI's layer is #1b1b1e, which is the same color as our page, so we raised it to #232326.
