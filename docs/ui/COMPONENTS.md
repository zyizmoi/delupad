# Component library: inventory and replacement progress

Status: started 2026-11-22. For the design system see [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md). The component code is in `src/design/`. All components appear in the component gallery panel (`src/gallery/`, opened on its own with `scripts/components.sh`). The gallery is interactive and can switch between light, dark, and a side-by-side light/dark view.

## 1. Inventory: the most frequent UI patterns outside the data table

Counted on 2026-11-22 with grep on the pre-migration code (all `.rs` files under `src/` except `src/table/`). "Count" is the number of matched calls. "Files" is the number of files they appear in. One component often has several old spellings, and the table counts them together.

| # | Component | Old spelling | Count | Files | New component |
|---|---|---|---|---|---|
| 1 | Menu shell | `ui::popover()`, `editor_ui::menu()`, `editor_ui::popover()`, plus the caller's own `.py(px(MENU_PAD_Y))` and `MENU_*` constants | 55 shells, 100 uses of `MENU_*` constants | 25 / 23 | `Popover` (`.menu()`, `.padded()`) |
| 2 | Menu item | `ui::menu_row(id, group)` + `menu_label` + `menu_glyph`, or the caller assembling `icon` + text by hand | 23 + 31 | 15 | `MenuItem` (icon, text, description, shortcut, check, submenu, destructive, disabled) |
| 3 | Clickable area with a hover background (hand-written icon buttons, tool buttons) | `.hover(\|s\| s.bg(Theme::fill_hover()))` plus `.rounded(..).cursor_default()` | 45 | 21 | `Button::ghost` (`ButtonSize::Tool / Xs`; an icon button is simply one without a `label`) |
| 4 | Button | `ui::primary_button`, `ui::secondary_button`, `settings::button`, and hand-written buttons everywhere | 41 | 11 | `Button::primary / outline / secondary / ghost / destructive` |
| 5 | Tooltip | `.tip()`, `tip_above`, `tip_md`, `tip_right` | 84 | 22 | Calls unchanged (all components implement `TipExt`). The bubble `ui::Tooltip` is restyled like shadcn (tokens `tip_r`, `tip_px`, `tip_py`) |
| 6 | Dialog | `ui::dialog`, `ui::scrim`, and `rounded(16)` + `shadow_dialog` in many places | 24 | 12 | `Dialog` (title, description, body, footer buttons), `scrim()` |
| 7 | Input | A hand-written box (radius, border, focus color) around `TextField` | 22 uses of `TextField` | 13 | `Field` (`FieldSize::Default / Sm`, `focused`, `disabled`), `Textarea`, `Label` |
| 8 | Separator | `div().h(px(1.)).bg(Theme::line_border())` and similar | 20 | 15 | `MenuSeparator` in menus, `Separator` in pages and cards |
| 9 | Header icon button, close button | `ui::header_icon`, `ui::close_button` | 13 | 9 | `Button::ghost(..).icon(..)` |
| 10 | Switch | `settings::switch`, the hand-written switch in `docmenu`, `switch` in `editor/overlays.rs` | 12 | 6 | `Switch` |
| 11 | Checkbox | `ui::checkbox` | 9 | 5 | `Checkbox` |
| 12 | Segmented control | Hand-written segments in settings and search | 10 | 3 | `Segmented` + `Segment` |
| 13 | Dropdown button | `settings::popup_button` | 5 | 1 | `Field::select` |

Two more numbers show how scattered the old system was: `Theme::fill_hover()` appears 82 times, and `theme::shadow_button/menu/panel/dialog` appears 48 times.

## 2. The component library (`src/design/`)

| File | Components | shadcn counterpart |
|---|---|---|
| `mod.rs` | Tokens: `color`, `chip`, `geo()` (`G`), `shadow`, `R`, `text`, `radius` | Theme variables, Vega sizes |
| `base.rs` | `under()` (the component's styles go under the caller's styles), the `element!` macro, `icon()` | n/a |
| `button.rs` | `Button` + `ButtonVariant` (Primary / Outline / Secondary / Ghost / Destructive / Link) + `ButtonSize` (Lg 40 / Default 36 / Sm 32 / Tool 28 / Xs 24); `icon`, `icon_end`, `label`, `selected`, `disabled`, `variant` | Button |
| `card.rs` | `Card`, `Item`, `Separator` | Card, Item, Separator |
| `toast.rs` | `Toast` + `ToastTone`, `toast::{show, toaster, dismiss_front, dismiss_where}` | Sonner (Radix Toast structure) |
| `menu.rs` | `Popover` (`.menu()`, `.padded()`), `MenuItem`, `MenuLabel`, `MenuSeparator`; constants `menu::PAD`, `ROW_H`, `SEP_H`, `LABEL_H` for computing submenu positions; `MenuItem::switch(on)` (a row with a switch: a click only toggles it, the menu stays open, and only Esc or a click outside closes it); `hang` (a button menu hangs 4 below the measured button, `Align::Start / End`, flips upward when it does not fit), `room` + `Popover::fit` (limits height and scrolls when it does not fit); `Popover::keyboard(close)` + `MenuItem::opens(f)` (keyboard menus) | DropdownMenu, Popover |
| `scroll.rs` | `ScrollBar` (`render(&handle)`; `rounded(r)` / `corners(top, bottom)`: leaves a full corner radius plus 1 at the top and bottom, `ends_for`, use `WINDOW_R` for bars at the window corner; `make_room(el, inset)` / `room(inset)`: when the box overflows, leaves a scrollbar lane on the right; `inset` is how far the content already sits from the right edge, and a fixed-width box is widened), `scroll::bar(key, &handle, r)` / `bar_corners` (attach to any `overflow_y_scroll` box, as its last child) and `scroll::make_room(el, key, inset)` (the same box, placed last in its styles), `Fade`, `THUMB` / `PAD` / `thumb_color` (pages and wide tables use these for their own scrollbars too). `Popover::fit` does all of this itself. When the content is not menu rows, state the offset with `.inset(x)` | ScrollArea, ScrollBar |
| `field.rs` | `Field` (`Field::select`, `Field::select_value`, `FieldSize`), `Textarea`, `Label` | Input, SelectTrigger, Textarea, Label |
| `control.rs` | `Checkbox` (including the half-selected state), `Radio`, `Switch` (`.keyed(id)`: slides when toggled), `Segmented` + `Segment` (can carry an icon) | Checkbox, RadioGroupItem, Switch, Tabs |
| `badge.rs` | `Badge` (`new` / `primary` / `outline` / `destructive`, `chip(i)`, `colored`, `closable`), `Kbd`, `KbdGroup` | Badge, Kbd, KbdGroup |
| `dialog.rs` | `Dialog` (`title`, `description`, `footer`, `closable`, `keys`; `Dialog::alert`), `DialogFocus` (that is, `focus::Scope`), `scrim()` | Dialog, AlertDialog |
| `focus.rs` | Keyboard focus: `root` (window root: Tab / Shift+Tab, when the focus ring shows), `control` (puts a control in the Tab order, focus ring, a mouse click does not steal focus), `ring`, `Scope` (takes focus when opened, returns it when closed), `trap` (Tab cannot leave the box), `autofocus`, `on_button`, `keyboard_click`, `restore`, `focusable` (gives focus to switches, checkboxes and radios that only draw), `Roving` (one stop per group, arrow keys move within the group), `member`, `eat_key_up`; the trigger box of `Field::select` has focus built in | Radix FocusScope, RovingFocusGroup, `:focus-visible` |
| `toolbar.rs` | `Toggle` (`ToggleSize`), `ButtonGroup`, `ButtonGroupSeparator`, `Toolbar`, `block_handle()`; constants `TOOLBAR_H`, `TOOLBAR_PAD`, `TOOLBAR_GAP`, `toolbar::w::*` and `toolbar_layout()` for computing dropdown positions | Toggle, ToggleGroup, ButtonGroup (Toolbar is assembled from these) |

### Public API

Everything is a plain builder. The caller passes in the state (selected, checked, expanded, focused). Components hold no state and do not read the main app's `App` / `Workspace`, so they can be built in any window. For interaction, the caller attaches handlers such as `.on_click()`, changes its own state, and redraws.

| Component | Construction | Variants / sizes | State and slots | Handlers you can attach |
|---|---|---|---|---|
| `Button` | `Button::new(id, ButtonVariant)`, or `primary / outline / secondary / ghost / destructive / link(id)` | `ButtonVariant::{Primary, Outline, Secondary, Ghost, Destructive, Link}`; `.sized(ButtonSize::{Lg 40, Default 36, Sm 32, Tool 28, Xs 24})` (`ghost` defaults to `Tool`; Xs uses a 12 font size and a 12 icon); `.variant(v)` swaps the variant of a button built elsewhere | `.label(s)`, `.icon(name)` (with only an icon it is a square button; icon and text share one color), `.editor_icon(name)` (the same-named icon from the editor icon set), `.icon_end(name)` (with an icon, no text, and a trailing arrow it is a menu trigger, not a square), `.selected(bool)` (in use: shadcn's `aria-expanded` / Toggle pressed, on a `muted` background; ghost hover is also `muted`, `muted/50` in dark; on dark popovers, dialogs and cards it goes one step up: hover is 6% white, in use is `accent`), `.disabled(bool)` (whole button at 50%); moves down 1pt when pressed; `.child()` is added before the icon and text (for icons that need a custom color, or a canvas that records its position) | `Styled`, `InteractiveElement`, `StatefulInteractiveElement` (`.on_click`), `TipExt` (`.tip`), `ParentElement` |
| `Popover` | `Popover::new(id)` | `.menu()` (a column of menu items, `PAD` top and bottom), `.padded()` (form popover: padding 16, gap 16) | Any children (`ParentElement`) | Same as above, plus `.on_mouse_down_out` and others |
| `MenuItem` | `MenuItem::new(id)` | n/a | `.label(s)`, `.icon(name)`, `.leading(el)`, `.description(s)` (two lines), `.shortcut(s)`, `.checked(bool)` (single-choice mark, keeps its space when off), `.submenu(bool)`, `.inset()`, `.editor_icon(name)` (the same-named icon from the editor icon set), `.selected(bool)` (the current keyboard row), `.open(bool)` (submenu is open: stays lit), `.destructive(bool)`, `.disabled(bool)` (whole row at 50%); a lit row has text, icon and shortcut all in `accent-foreground`, see "Menu highlight" below; `.child()` is added after the text | Same as `Button` |
| `MenuLabel` | `MenuLabel::new(s)` | n/a | n/a | `Styled` |
| `MenuSeparator` | `MenuSeparator::new()` | n/a | n/a | n/a |
| `Field` | `Field::new(id)`; `Field::select(id)` (with an arrow); `Field::select_value(id, s)` (small, shows one value) | `.sized(FieldSize::{Default 36, Sm 32})` | `.focused(bool)` (being typed in), `.open(bool)` (select box expanded; the look does not change, as in shadcn), `.invalid(bool)` (error: `destructive` border and glow), `.disabled(bool)` (whole field at 50%); `.child()` holds the input control (a `crate::input::TextField` entity) or text | Same as `Button` |
| `Textarea` | `Textarea::new(id)` | n/a | `.focused(bool)`, `.invalid(bool)`, `.disabled(bool)`; `.child()` | Same as `Button` |
| `Label` | `Label::new(s)` | `.muted()` (help text, shadcn's FieldDescription: 14 font size, muted) | `.disabled(bool)` | n/a |
| `Checkbox` | `Checkbox::new(checked)` | n/a | `.partial(bool)` (partly selected: solid fill with a dash), `.disabled(bool)` | `Styled` (the click is handled by the clickable element around it) |
| `Radio` | `Radio::new(picked)` | n/a | `.disabled(bool)` | `Styled` (same) |
| `Switch` | `Switch::new(on)` | n/a | `.disabled(bool)` | `Styled` (same) |
| `Swatch` | `Swatch::new(id, fill)` | `.sized(f32)` (default 22) | `.selected(bool)` (selected: a 2pt `ring` drawn with a border; otherwise a 1pt `border`); `.child()` is layered on the color (shortcut corner mark, the checkerboard for "no color") | Same as `Button` |
| `Slider` | `Slider::new(id, value)` (0 to 1) | n/a | `.mixed(bool)` (multiple selection with different values: shows only the track and thumb), `.disabled(bool)`, `.keys(step, f)` (keyboard: arrow keys, PgUp/PgDn, Home/End, see FOCUS.md); a 6pt `muted` track, a `primary` filled part, a 16pt white thumb with a `primary` border, and a 4pt focus glow on hover (shadcn's Slider); dragging is handled by the outer element, and `design::control::SLIDER_THUMB` is the thumb diameter | `Styled` |
| `Segmented` / `Segment` | `Segmented::new().child(Segment::new(id, label).selected(bool))`; `Segmented::of(id, &[..], picked)` | n/a | `Segment::selected(bool)`, `Segment::disabled(bool)`, `Segment::icon(name)` (when the text is empty it is an icon segment, such as a grid / list switch) | `Segment`: same as `Button` |
| `Badge` | `Badge::new(s)` (secondary), `Badge::primary / outline / destructive(s)`, `Badge::chip(s, i)` (option color number i, 9 is gray), `Badge::colored(s, (background, text))` | n/a | `.closable()` (a trailing ×) | `Styled` |
| `Kbd` | `Kbd::new(s)` | n/a | n/a | n/a |
| `KbdGroup` | `KbdGroup::new(strokes)` (each keystroke is a group of key names, such as `shortcuts::strokes(key)`) | n/a | n/a | n/a |
| `Dialog` | `Dialog::new(id)`; `Dialog::alert(id)` (AlertDialog: for confirmation questions, no ×, default width 512, 18 title size) | n/a | `.title(s)`, `.description(s)`, `.footer(el)`; `.child()` is the body; `.closable(on_close)` (top-right ×: ghost 32, 16 from the top and right; shadcn's Dialog has it by default); `.keys(&DialogFocus, esc, enter)` (takes over the keyboard: Esc cancels, Enter runs the default button) | Same as `Button` |
| `DialogFocus` | `DialogFocus::new(cx)`, stored in the view that holds the dialog state | n/a | Call `.sync(open, window, cx)` on every paint: when opened it moves focus from where it was (usually the editor) into the dialog, and when closed it gives focus back | n/a |
| `scrim()` | A function that returns a centered backdrop `Div` filling its parent | n/a | n/a | n/a |
| `Card` | `Card::new(id)` | n/a | `.child()` (one column by default) | Same as `Button`, plus `ParentElement` |
| `Item` | `Item::new(title)` | n/a | `.description(Option<s>)`; `.child()` is the control on the right | `Styled`, `ParentElement` |
| `Separator` | `Separator::new()` | `.vertical()` | n/a | `Styled` |
| `Toast` | `Toast::new(ToastTone::{Success, Error, Info}, title)`, with optional `.description(s)`, `.action(name, callback)`, `.close_button()`; `toast::show(window, toast, cx)` puts it in that window's stack (Sonner: width 356, radius 18, 13 font size, Lucide line icons; title and description wrap on their own, up to 3 lines, then an ellipsis) | n/a | n/a | Placed directly (the gallery's sample) |
| `Toggle` | `Toggle::new(id)` (default sm) | `.sized(ToggleSize::{Default 36, Sm 32, Lg 40})`, `.outline()` | `.icon(name)` / `.editor_icon(name)`, `.label(s)`, `.pressed(bool)` (`aria-pressed`: `muted` background, one step up on dark popovers), `.disabled(bool)` | Same as `Button` |
| `ButtonGroup` | `ButtonGroup::new().child(button)…` | n/a | Children sit flush; inner corners become square and the inner left border is removed; `.separator(ButtonGroupSeparator::new())` | `Styled` |
| `ButtonGroupSeparator` | `ButtonGroupSeparator::new()` | n/a | A 1px `input` vertical line, as tall as the row, inset by 1 at the top and bottom | `Styled` |
| `Toolbar` | `Toolbar::new(id)` | n/a | `.child()` is a row of tools (Toggle, ghost `Button`, `ButtonGroup`, separators); `.overlay(el)` / `.overlays(..)` attach dropdowns (absolutely positioned, measured from the top-left of the toolbar) | `Styled`, `InteractiveElement`, `StatefulInteractiveElement`, `ParentElement` |
| `block_handle(key, glyph, w, open)` | A function: the editor's block handle | 42 wide (type icon + ⋮⋮); with no glyph it is a 28-wide + | `open`: the menu is open | Returns `Stateful<Div>`; the caller attaches the press handler |
| `icon(name, size, color)` | Picks one icon from either of two icon sets: a name missing from the shell icon set is looked up in the editor icon set automatically, and the same applies to icons in components such as `MenuItem::icon` | n/a | n/a | n/a |

Constants for menu position calculation: `design::menu::{PAD, ROW_H, SEP_H, LABEL_H}`.

### Toolbar

shadcn has no Toolbar. Here it is assembled from shadcn's existing parts (2026-11-23, at the maintainer's request to bring the editor toolbar and block handle into the library):

- **Shell**: `Toolbar` uses the `Popover` background and edge (`shadow::popover()`). Padding is 4 (Popover's p-1). The gap between tools is 4 (shadcn's text-format example `ToggleGroup spacing={1}`). Height is 40 (all tools are sm 32).
- **Tools**: on / off tools (bold, italic, align, crop, view) use `Toggle`, 36 x 32. One-shot actions (other than link: download, merge, delete, add description) use a ghost `Button` sm, square 32. Tools with a dropdown use a ghost `Button` sm plus `icon_end("chevron-down")`, 48 wide, and are `selected` (`aria-expanded`) while the dropdown is open. A split button (A▾) uses a `ButtonGroup` around two 32 square ghost buttons. Groups are divided by `ButtonGroupSeparator`. A link button is never "open", but it also uses `Toggle` so that it is as wide as the marks beside it.
- **No shadow, no pill**: pressed, expanded and selected all use a `muted` background (`accent` on dark popovers). The radius follows buttons (8).
- **Positioning**: a dropdown sits under its button. Compute the button's start with `toolbar_layout(&widths)` (build `widths` from `toolbar::w::{TOGGLE, BUTTON, DROPDOWN, SPLIT, SEPARATOR}`), which also returns the full toolbar width. Put the dropdown at `top = TOOLBAR_H + 4`. `toolbar_widths()` and `table_toolbar_widths()` in the editor are ready-made examples.
- **Block handle**: `block_handle()` is shadcn's `ButtonGroup` with two `Button variant="outline" size="icon-xs"`: a 1px border, `background` fill, shadow-xs. When the pointer is over it, both halves take the outline hover color together. While the menu is open they are `muted`. The type icon keeps each type's color, ⋮⋮ uses `muted-foreground`, and icons are 12. The size stays 26 high and 42 / 28 wide (deviation C).
- Where it is used: the selected-text toolbar, the table selection toolbar (`overlays.rs`), the highlight block hover bar (`callout_bar`), the image toolbar (`image.rs`), the attachment toolbar and the hover card of inline attachments (`file.rs`), and the block handle (`handle` in `overlays.rs`).

### Name changes in `table::style`

Compared with the old `style.rs` in bitable, these names changed. Code that uses `table::style` should be updated to match.

| Old | Now |
|---|---|
| `popover()` (returns `Div`) | Removed. Use `design::Popover::new(id)` (`.menu()` / `.padded()`) |
| `input_box()`, `field_box()` | They now take an id: `input_box(id)`, `field_box(id)`, and return `design::Field` |
| `field_focused()` | Removed. Use `Field::new(id).focused(true)` |
| `select_trigger(id, open)` | Removed. Use `Field::select(id).open(open)`; when no arrow is needed use `Field::new(id).focused(open)` |
| `area_box()` | Removed. Use `design::Textarea::new(id)` |
| `segmented(id, opts, picked)` | Removed. Use `design::Segmented::of(id, opts, picked)` |
| `menu_item_hovered(..)` | Removed. Use `menu_item(..).selected(true)` |
| `chip_x(id, label)` | Removed. Use `design::Badge::new(label).closable()` |
| `kbd(s)` | Removed. Use `design::Kbd::new(s)` |
| `danger_btn`, `icon_btn` | Removed. Use `Button::destructive(id).label(..)`, `Button::ghost(id).icon(..)` |
| Forms like `icon_btn(..).size(px(24.))` | Change to `.sized(ButtonSize::Xs)`: `.size()` is GPUI's method for setting width and height |
| The rest (`primary_btn`, `plain_btn`, `ghost_btn`, `tool_btn`, `close_btn`, `menu_item`, `menu_row`, `list_row`, `menu_rule`, `menu_title`, `checkbox`, `switch`, `seg_track`, `segment`, `pick_box`, `select_box`, `field_label`, `panel_title`, `tag`, `link_chip`) | Names and parameters are unchanged. The return value changes from `Div` / `Stateful<Div>` to the matching design component. Existing chained calls still work |
| `design::Look`, `with_look`, `set_look`, `affect()`, `color::text()` / `strong()` / `surface()` / `border_strong()` / `check_edge()`, `shadow::card()` | Removed together with the affectUI style. Use `color::foreground()` in place of `text` and `strong` |

### Menu highlight

This follows Radix: at any time, at most one row in a menu is lit.

- A `Popover` is a menu. The `MenuItem`s in it (not those in a nested `Popover`) register their position and `selected` during prepaint. Before paint, the `Popover` decides which row is lit. A row draws an `accent` background only when it is chosen. The state is stored by the `Popover` id in GPUI's element state and dropped when the menu closes.
- Hover and `selected` (the current keyboard row): whichever changed last decides. If the pointer moves onto a row, moves within a row, or leaves all rows, the pointer decides. If `selected` moves to another row, the keyboard decides. **When the pointer leaves all rows, no row is lit** (Radix's rule; the keyboard row lights up again on the next key press).
- A lit row has text, icon, shortcut and description all in `accent-foreground`. Layout reads the lit row decided in the previous frame. When the decided row changes, one more frame is drawn.
- The row whose submenu is open uses `.open(true)`: it stays lit wherever the pointer is (shadcn's `data-open:bg-accent`). As in Radix, when the pointer moves to a sibling row in the same menu, the caller closes the submenu.
- When the pointer moves diagonally toward a submenu there is a buffer (Radix's pointer grace). When the pointer leaves the row that has an open submenu (`.submenu(true).open(true)`), the exit point and the two near corners of the submenu form a region. While the pointer moves inside it toward the submenu, sibling rows it passes over are not lit and do not take over. When the pointer leaves the region, turns back, or 300ms (`menu::GRACE_MS`) have passed since it left the row, the row under the pointer takes over as usual. A click or key press ends the buffer at once, and the keyboard is not affected. It works on both left and right sides. The caller does two things: wrap the hover handler that opens or closes the submenu in `design::sub_hover` (`on_hover`) or `sub_move` (`on_mouse_move`); and mark the submenu's position with `Popover::submenu()`, or for a child panel that is not a `Popover` add a `design::submenu_area()`.
- When the pointer is over a disabled row, no row is lit. A `MenuItem` that is not inside any `Popover` (a list embedded in a dialog) works as before: it is lit on hover, `selected` or `open`.
- Since 2026-11-23, the call sites that mean "submenu is open" changed from `.selected` to `.open`: `menu_item` in `docmenu.rs`, "Download" in `sidebar.rs`, `row` in `editor/overlays.rs` (the block menu's indent, color, and add-below) and the slash menu rows that have a child panel (`.open(sub && n == selected)`), and the submenu demo in the gallery.

### Dialog keyboard

When the editor has focus, GPUI dispatches the editor's own Esc and Enter bindings first, so key handlers on the window never get them. So when a dialog is open, `DialogFocus` moves focus onto the dialog (key context `Dialog`), and the editor behind it receives no keys (shadcn's focus trap). When the dialog closes, focus goes back to where it was (unless something else took focus in the meantime, in which case it is not returned).

### Usage conventions

- Components are GPUI `RenderOnce` structs. Callers chain `.w()`, `.on_click()`, `.tip()`, `.when()` as usual. At render time a component puts its own styles underneath, so the caller's sizes and colors win.
- The component decides the hover style. To express state use `selected`, `disabled`, `destructive`, `checked`. Do not write your own `.hover()`.
- Method names avoid GPUI's `Styled`: size steps use `.sized(ButtonSize::Sm)`, not `.size(..)` (that is GPUI's method for setting width and height).
- The caller localizes text first (`crate::settings::label` / `tr`). Components do not translate it again.
- Menu position calculation uses the constants in `design::menu`. The new shell has no 1px border (the edge is a 0.5px ring drawn by the shadow), so the `1.` and `2.` that old code added for the border must be removed.
- Take numeric values only from `design` tokens. Do not write hex colors.

### Differences from the design system document

- The affectUI style kept for comparison (`Look::Affect`, `DELU_LOOK`) was removed: tokens and components no longer branch by style. The gallery's side-by-side light/dark view uses `theme::with_dark` to draw the same page in light and dark next to each other.
- On 2026-11-23 each item was restored to match shadcn: ghost button hover and in-use went back to `muted` (one step up on dark popovers); button icon and text share one color; a `Link` variant and an `Lg` size were added; Xs became a 12 font size with a 12 icon; a lit menu item's text becomes `accent-foreground`, a disabled row is 50%, and `.open()` was added; the Dialog × became 32 and 16 from the edge, and `Dialog::alert` was added; segmented controls are 36 high; Toast follows Sonner; Item follows shadcn's spacing; the tooltip bubble appears at once; the backdrop is 10% black in dark too; the slash menu no longer reserves a permanent scrollbar gap.
- 2026-11-23 polish: added the token `color::accent_hover` (ghost button hover, 6% white in dark); `Dialog::closable`, `Dialog::keys`, `DialogFocus`; the gallery's own shell (left navigation, the top light / dark / side-by-side switch, click hints) now uses `Button::ghost`, `Segmented`, `Toast`.
- New tokens: `button_sm_h`, `dialog_r` (R+4), `dialog_pad` / `dialog_gap` (24, Vega's `p-6 gap-6`), `shadow::sm()` (the selected segment), `shadow::dialog()`, `color::secondary_hover`, `destructive_hover`, `disabled`, `overlay`, `background`. The app-wide replacement on 2026-11-22 added `card_r` (R+4), `toast_r` / `toast_px` / `toast_py` (Sonner: `rounded-lg`, p-4 left and right, 12 top and bottom), and `tip_r` / `tip_px` / `tip_py` (tooltip: `rounded-md`, px-3 py-1.5).
- `MenuItem` text always uses `foreground` and icons use `muted-foreground`. A destructive item has both text and icon in `destructive`, with `destructive/10` on hover.

## 3. Replacement progress

| Class | Status | Scope |
|---|---|---|
| Data table | ✅ | `table::style` now forwards to the component library (`menu_item`, `primary_btn`, `input_box` and others keep their names and return the new components). Table-specific parts (grid sizes, option colors `tag_colors`, selection, `swatch` (forwards to `design::Swatch` since 2026-11-27), `person`, `inset_list`) stay in `style.rs`. Every `popover()` was replaced with `Popover` |
| 1. Menus (app shell) | ✅ | The "…" document menu and its submenus (`docmenu.rs`), the sidebar context menu and batch menu, the download submenu (`sidebar.rs`), the new menu and folder context menu (`folders.rs`), the local file / mounted folder context menus (`local_files.rs`, `local_folders.rs`), the import and "…" location menus (`transfer.rs`), home sorting (`home.rs`), the trash context menu (`trash.rs`), edit / read mode (`modes.rs`), onboarding language (`onboarding.rs`), and the theme / preferences / font / language dropdowns in settings (`settings.rs`). Removed `ui::menu_label`, `ui::menu_glyph`, `theme::shadow_s4_down` |
| 2. Whole app (2026-11-22, branch `claude/swap-all-components-da81f8`) | ✅ | **Editor menus**: slash, block, convert, toolbar dropdowns, link, @ mention, numbering (`overlays.rs`, `link.rs`, `links.rs`, `numbering.rs`); position calculation now uses `menu::{PAD, ROW_H, SEP_H, LABEL_H}`. **Buttons**: header icon buttons (`ui::header_icon` now returns `Button::ghost`), tool buttons in the sidebar and home, the batch toolbar, floating buttons on folder cards, and hand-written hover icon buttons everywhere. **Dialogs**: confirm, move to, export Markdown, document info, search, forced update, countdown, table record detail (`Dialog` + `scrim()`). **Switch / checkbox / segmented / radio**: settings, document menu, batch selection (including half-selected), home tags and grid / list switch, export scope, countdown. **Inputs**: move to, find and replace, link, emoji, cover, button block settings, reminder, countdown, shortcut recording in settings (`Field` + `KbdGroup`). **Cards**: settings groups, onboarding, changelog (`Card` + `Item` + `Separator`). **Floating shells**: version history, find bar, image / attachment toolbars, cover and emoji panels, the board main menu and context menu (`Popover`). **Tooltips and toasts**: `ui::Tooltip` restyled like shadcn, toasts use `Toast`. Removed `ui::popover`, `ui::menu_row`, `ui::MENU_*`, `ui::primary_button`, `ui::secondary_button`, `ui::close_button`, `ui::dialog`, `ui::scrim`, `ui::checkbox`, `ui::pill`, `ui::continuous_surface`, and the menu forwarders in `editor_ui` |
| 3. Board shell (2026-11-27, branch `feat/board-chrome-refresh`) | ✅ | `board/chrome/`: the top toolbar is `Toolbar` + `Toggle` (pressed = current tool, the number badge is kept) + `ButtonGroupSeparator`, and the "more tools" dropdown is a `Popover` menu. The top-left main menu button is a ghost `Button` inside a one-button `Toolbar`. Bottom-left zoom / undo-redo and bottom-right help each get one `Toolbar` + ghost sm `Button`. The properties panel is a `Popover` (padded 16, width 200). Options are outline `Toggle`s inside a `ButtonGroup`, actions / layers / align are outline `Button`s, and opacity uses the new `Slider`. The color picker uses the new `Swatch`, `Popover` and `Field`. The arrow-end and font pickers use `Popover` + `Toggle` / `MenuItem` + `MenuLabel` + `Badge`. Help is a `Dialog` (closable, 960 wide) + `Card` + `Separator` + `Kbd`. Clear canvas is a `Dialog::alert`. The font download hint is a `Toolbar` + link `Button`. Tool and corner buttons switched to Nucleo icons (15 new ones, the diamond is drawn by hand). Removed `chrome::island`, `outline_button`, `filled_button`, and the Excalidraw UI colors and shadows in `style`. The tooltip now uses `ui::Tooltip` |

### Not yet replaced

- **Option graphics in the board properties panel** (`assets/icons/excalidraw/`): fill, stroke width / style, line style, corners, arrows, fonts, align, layers. The buttons show what the thing looks like on the canvas, and still use Excalidraw's graphics. The buttons themselves are already `Toggle` / `Button`. The Nucleo license allows at most 100 icons, so they cannot be swapped, and there is no matching graphic.
- **Onboarding buttons over the video background** (skip, back, select all): dark, translucent, white text. The component hover background is hard to see over the grass scene. When the background is flat they already use design buttons.
- **The dark control bar of the large image viewer**: white icons over a black backdrop. Ghost's `muted` cannot be seen on it.
- **Language / copy / wrap on a code block header** (`render.rs`): inside the block and follows the document theme (document font, theme colors). It is not a floating toolbar.
- **Settings / color buttons of the countdown block** (`countdown.rs`) and **the icon cells of the slash menu and block menu** (`tool` in `overlays.rs`): inside a menu or block, not a toolbar.
- **Row / column selection bars of the table** (`table.rs`): thin bars along the table edge, with insert points. They are not buttons.
- **The "Update" pill in the sidebar**: it has a wave fill that shows download progress.
- **Things with no matching component, one or two uses each**: the small calendar in reminders and countdown, the emoji grid, the underlined tabs at the top of the cover panel and find box, the tabs of the reference list, color swatches, the size picker grid, the two option cards of the countdown.
- **List rows** (sidebar tree, home list, trash, search results, settings navigation, version history rows): by convention they keep the look of a list row, and only the colors change to tokens.
- **Dialog keyboard**: export Markdown and document info already use `DialogFocus` (Esc and Enter no longer fall through to the editor). The confirm box uses its own `confirm_focus` (key context `Confirm`, actions `ConfirmOk` / `ConfirmCancel`). Not covered: move to (focus is already in its search box when opened, and the search box handles Esc), search (also has its own input), forced update (the window swallows all keys in the capture phase), countdown (in the editor, already has its own `CountdownDialog` focus), table record detail (has its own header and close logic, left alone).
