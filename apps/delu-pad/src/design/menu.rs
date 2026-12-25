//! Menus and popovers (shadcn's `DropdownMenu` / `Popover`): the floating surface, its rows, labels
//! and separators.
//!
//! ```ignore
//! Popover::new("row-menu").menu().min_w(px(180.))
//!     .child(MenuItem::new("rename").icon("pen-line").label("重命名").on_click(…))
//!     .child(MenuSeparator::new())
//!     .child(MenuItem::new("delete").icon("bin").label("删除").destructive(true))
//! ```
//!
//! A menu's rows sit `PAD` in from every side; code that places a submenu beside a row adds up
//! `PAD`, `row_h()` and `SEP_H` rather than measuring.

use super::base::{element, icon, label, under};
use super::{G, color, geo, shadow};
use crate::delu_mobile::insets;
use crate::design::focus::HoldsFocus as _;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A menu's padding (p-1), all round.
/// shadcn's `sideOffset`: a button's menu hangs this far below the button.
pub const SIDE_OFFSET: f32 = 4.;
/// The window margin a menu keeps (`snap_to_window_with_margin`), GPUI Kit's `WINDOW_MARGIN`.
pub const EDGE: f32 = 8.;

/// How a button's menu lines up with it: its left edge on the button's, or its right edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Start,
    End,
}

/// Where the menu of the button measured at `b` goes, as GPUI Kit's `Popup` and shadcn's DropdownMenu
/// place it: `SIDE_OFFSET` under the button, lined up by `align`; the point, and the corner of the menu
/// `anchored` puts on it. Only the button's bounds count, never the pointer, so a click anywhere on the
/// button opens the menu in one place and the menu never covers it. Below unless it doesn't fit there:
/// a menu `menu_h` tall goes above when it fits there, else to the side with more room; without its
/// height, above only when below is short (under 160) and above is longer. Whichever side, `room` caps
/// the menu to what is there and `Popover::fit` scrolls the rest.
pub fn hang(b: Bounds<Pixels>, align: Align, menu_h: Option<f32>) -> (Point<Pixels>, Anchor) {
    let vh = viewport();
    let x = if align == Align::Start {
        b.left()
    } else {
        b.right()
    };
    let edges = insets::margin(EDGE);
    let below = f32::from(vh - b.bottom() - edges.bottom) - SIDE_OFFSET;
    let above = f32::from(b.top() - viewport_top() - edges.top) - SIDE_OFFSET;
    let up = match menu_h {
        Some(h) => h > below && (h <= above || above > below),
        None => below < 160. && above > below,
    };
    let corner = match (up, align) {
        (false, Align::Start) => Anchor::TopLeft,
        (false, Align::End) => Anchor::TopRight,
        (true, Align::Start) => Anchor::BottomLeft,
        (true, Align::End) => Anchor::BottomRight,
    };
    (
        point(
            x,
            if up {
                b.top() - px(SIDE_OFFSET)
            } else {
                b.bottom() + px(SIDE_OFFSET)
            },
        ),
        corner,
    )
}

/// Where a row's submenu goes (Radix's `DropdownMenuSubContent`: side right, align start, and its
/// collision handling): its top-left `gap` off the top-right of `menu`, the menu's span across with
/// the submenu's top as its top (height 0); when it overflows the window there and fits better on
/// the other side, `gap` off the menu's left edge instead (`left` starts on the left, flipping
/// right). Up and down, and across when neither side fits, it is kept `EDGE` inside the window.
/// The caller sets the position mode and the child (`beside_in` does both for a submenu drawn in
/// its menu's parent).
pub fn beside(menu: Bounds<Pixels>, gap: f32, left: bool) -> Anchored {
    let (corner, anchor, dx) = if left {
        (Anchor::TopLeft, Anchor::TopRight, -gap)
    } else {
        (Anchor::TopRight, Anchor::TopLeft, gap)
    };
    anchored()
        .attach(menu, corner)
        .anchor(anchor)
        .offset(point(px(dx), px(0.)))
        .snap_to_window_with_margin(insets::margin(EDGE))
}

/// `beside` for a submenu `el` drawn in its menu's `relative()` parent, the menu `menu_w` wide at the
/// parent's left: the submenu's top `top` below the parent's, on the right unless that overflows.
pub fn beside_in(menu_w: f32, top: f32, gap: f32, el: impl IntoElement) -> AnyElement {
    // `anchored` moves by whole points: a top between them (a 0.5pt rule above the row) is padded
    let (whole, part) = (top.floor(), top - top.floor());
    let menu = Bounds::new(point(px(0.), px(whole)), size(px(menu_w), px(0.)));
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(
            beside(menu, gap, false)
                .position_mode(AnchoredPositionMode::Local)
                .child(div().pt(px(part)).child(el)),
        )
        .into_any_element()
}

/// The most a menu `anchored` at `pos` by `corner` may be tall in the window, `EDGE` short of
/// the window's edge (for `Popover::fit`).
pub fn room(pos: Point<Pixels>, corner: Anchor) -> f32 {
    let vh = viewport();
    let edges = insets::margin(EDGE);
    match corner {
        Anchor::BottomLeft | Anchor::BottomRight | Anchor::BottomCenter => {
            f32::from(pos.y - viewport_top() - edges.top)
        }
        _ => f32::from(vh - pos.y - edges.bottom),
    }
    .max(ROW_H_MIN)
}
/// The most any menu may be tall in the window: all of it, `EDGE` short of its edges.
fn window_room() -> f32 {
    let edges = insets::margin(EDGE);
    f32::from(viewport() - viewport_top() - edges.top - edges.bottom).max(ROW_H_MIN)
}
thread_local! {
    static VIEWPORT_W: Cell<f32> = const { Cell::new(f32::MAX) };
    /// The window's height, as last laid out (`set_viewport`): `hang` and `room` are asked where no
    /// window is at hand (a click handler, a state change).
    static VIEWPORT: Cell<f32> = const { Cell::new(f32::MAX) };
    /// Where the content starts: below the app's own frame, where it draws one.
    static VIEWPORT_TOP: Cell<f32> = const { Cell::new(0.) };
}
/// Notes the window's size for `hang`, `room` and `room_w`: the window's root calls it as it renders.
pub fn set_viewport(window: &Window) {
    // where the content ends (a menu's room is measured to it), and how wide it is
    let content = crate::window_frame::content(window);
    VIEWPORT.with(|v| v.set(f32::from(content.bottom())));
    VIEWPORT_TOP.with(|v| v.set(f32::from(content.top())));
    VIEWPORT_W.with(|v| v.set(f32::from(content.size.width)));
}
/// The widest a menu may be: the window's width less `EDGE` on each side.
pub fn room_w() -> f32 {
    let edges = insets::margin(EDGE);
    VIEWPORT_W.with(|v| v.get()) - f32::from(edges.left + edges.right)
}
fn viewport() -> Pixels {
    px(VIEWPORT.with(|v| v.get()))
}
fn viewport_top() -> Pixels {
    px(VIEWPORT_TOP.with(|v| v.get()))
}
/// A capped menu still shows a row or two.
const ROW_H_MIN: f32 = 64.;

pub const PAD: f32 = G.menu_pad;
/// A row's height: 32, and 44 under a finger (DESIGN.md 10b, "rows 32 high (44 on touch)").
/// Every row and every sum of rows asks here.
pub fn row_h() -> f32 {
    if crate::delu_mobile::touch_density() {
        TOUCH_ROW_H
    } else {
        G.menu_row_h
    }
}
const TOUCH_ROW_H: f32 = 44.;
/// A separator with its margin (my-1).
pub const SEP_H: f32 = SEP_W + 2. * SEP_MY;
const SEP_MY: f32 = 4.;
/// The rule's thickness: a 0.5pt hairline (maintainer 2026-11-24; shadcn's is 1px).
const SEP_W: f32 = 0.5;
/// A label row's height (py-1.5 over text-xs).
pub const LABEL_H: f32 = 28.;
/// A menu's least width (`min-w-32`).
pub const MIN_W: f32 = 128.;

/// The floating surface: `popover` on affectUI's edge (`shadow::popover`), `rounded-md`, 14pt text.
/// It has an opaque ground, which the shadow-drawn edge needs. `menu()` makes it a column of rows
/// (`DropdownMenuContent`: p-1, at least 128 wide).
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    base: Stateful<Div>,
    menu: bool,
    padded: bool,
    fit: Option<f32>,
    handle: Option<ScrollHandle>,
    inset: Option<f32>,
    sub: bool,
    /// How it was opened: the pointer passing over, or a press or the keyboard (`opened`).
    opened: Opened,
    keys: Option<Close>,
    /// Only the keys: no surface of its own, the child draws it (`bare`).
    bare: bool,
    /// Keys the content walks itself (a grid, a list with its own cursor, a filter).
    handles: Option<Handles>,
    /// The field a picker is typed in: the keys go there instead of to the menu.
    entry: Option<FocusHandle>,
    /// The first row is lit when it opens, whatever opened it (a list whose nearest entry Enter takes).
    first_row: bool,
    /// The caller's state says closed but it draws the menu for its exit (`motion::presence`);
    /// the menu's own presence decides how far along it is.
    leaving: Option<f32>,
    /// Tests: a name `debug_bounds` can find the menu by.
    debug: Option<&'static str>,
}
element!(Popover, parent);

/// Shuts a menu (`Popover::keyboard`).
type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// How what opened a menu opened it: the pointer passing over it, or a press (or the keyboard).
/// What the pointer merely passed over takes no keys, whatever was pressed before; what a press
/// or the keyboard opened does (Zed's `SubmenuOpenTrigger`, ui/src/components/context_menu.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Opened {
    /// The pointer passed over it.
    Hover,
    /// A press, or the keyboard.
    #[default]
    Press,
}
/// A menu's own key handling (`Popover::handles`): true when the key was taken.
type Handles = Rc<dyn Fn(&Keystroke, &mut Window, &mut App) -> bool>;

thread_local! {
    /// A drawer or sheet is open: a menu over it is modal, and a press outside it only shuts it.
    static MODAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Notes whether a drawer or sheet is open this frame, before the menus over it are built (`Popover::dismiss`).
pub fn set_modal(on: bool) {
    MODAL.set(on);
}

thread_local! {
    /// While a closed menu is drawn for its exit, how far along it is; every [`Popover`] built then leaves.
    static EXITING: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Runs `build` with every [`Popover`] it makes drawn on its way out, `progress` of the way (0 to 1),
/// so a menu that closed can be built once more from the state it had and fade (`motion::presence`).
pub fn while_leaving<R>(progress: Option<f32>, build: impl FnOnce() -> R) -> R {
    let before = EXITING.replace(progress);
    let out = build();
    EXITING.set(before);
    out
}

/// A menu's data while it is open or on its way out: the live one, else the copy kept from its
/// last open frame, for [`motion::presence`](super::motion::presence)'s exit. `None` once the
/// exit is over, and the copy dropped. GPUI drops an element on the frame its state says it is
/// gone, so a menu asks here every frame and draws what it gets; the caller passes the returned
/// progress to [`while_leaving`] (its menu draws its own exit). Off returns the live data on the
/// frame it closes and nothing after, as before.
pub fn show_while_leaving<T: Clone>(
    last: &std::cell::RefCell<Option<T>>,
    live: Option<&T>,
    kind: &'static str,
    window: &Window,
) -> (Option<T>, Option<f32>) {
    let pres = super::motion::presence(kind, 0, live.is_some(), window);
    if let Some(live) = live {
        last.replace(Some(live.clone()));
    }
    if !pres.shown() {
        last.take();
        return (None, None);
    }
    (
        live.cloned().or_else(|| last.borrow().clone()),
        pres.leaving(),
    )
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Popover {
            base: div().id(id.clone()),
            id,
            menu: false,
            padded: false,
            fit: None,
            handle: None,
            inset: None,
            sub: false,
            opened: Opened::default(),
            keys: None,
            bare: false,
            handles: None,
            entry: None,
            first_row: false,
            leaving: EXITING.get(),
            debug: None,
        }
    }
    /// The caller's state says closed but it draws the menu for its exit (`motion::presence`): it
    /// fades out and moves back 4 px, over `--dur-exit`. The number only says it is leaving; the
    /// menu's own presence ([`motion::MenuShow`](super::motion::MenuShow)) carries how far, so a
    /// close mid-open or an open mid-close turns around from where it is.
    pub fn leaving(mut self, progress: Option<f32>) -> Self {
        self.leaving = progress;
        self
    }
    /// Tests: draw with this [`debug_bounds`](gpui::VisualTestContext) name.
    pub fn debug_selector(mut self, name: &'static str) -> Self {
        self.debug = Some(name);
        self
    }
    /// A column of menu rows, `PAD` above and below them (rows keep `PAD` from the sides), `min-w-32`.
    pub fn menu(mut self) -> Self {
        self.menu = true;
        self
    }
    /// No surface, motion or styles of its own: for a menu drawn by its caller, which only has
    /// to own the keys (`keyboard`).
    pub(crate) fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
    /// A popover holding a form: padded 16 (p-4), a column with 16 between its fields (gap-4).
    pub fn padded(mut self) -> Self {
        self.padded = true;
        self
    }
    /// At most `max_h` tall (`room`), the rest scrolling under the shared scrollbar (`scroll::ScrollBar`).
    pub fn fit(mut self, max_h: f32) -> Self {
        self.fit = Some(max_h);
        self
    }
    /// `fit` with the caller's handle, for a caller that needs how far it scrolled (a submenu levelled
    /// with its row).
    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
    /// The open submenu of a row (`DropdownMenuSubContent`): where it is is the far end of the
    /// pointer's grace area (`submenu_area`).
    pub fn submenu(mut self) -> Self {
        self.sub = true;
        self
    }
    /// How it was opened, from the state that opened it: `Hover` takes no keys when it opens, as a
    /// submenu opened by hover does; `Press` (a press or the keyboard) does. A press on what opened
    /// a hovered panel keeps it open and gives it the keys; the next press shuts it.
    pub fn opened(mut self, by: Opened) -> Self {
        self.opened = by;
        self
    }
    /// An open menu owns the keyboard (Zed's `ContextMenu` and `right_click_menu`,
    /// crates/ui/src/components/): however it was opened it takes the focus and remembers who had
    /// it. From the keyboard its first row is lit; ↑ ↓ Home End move through the rows that aren't
    /// disabled, a letter to the next row starting with it, ↩ and space click the row, → opens a
    /// row's submenu (`MenuItem::opens`) with the focus on its first row, ← and Esc on a submenu
    /// shut it (`close`) back to its row, Esc on a menu runs `close`; Tab, F6 and every bound
    /// chord stop here. Closing gives the keys back (`focus::give_back`); losing them, or the
    /// window going behind, closes it. A submenu takes them only when the keyboard opened it.
    pub fn keyboard(mut self, close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.keys = Some(Rc::new(close));
        self
    }
    /// Keys the menu's content walks itself (a grid, a list with its own cursor, a filter), asked
    /// before the rows'; true when taken. For a menu that has `keyboard`.
    pub fn handles(
        mut self,
        f: impl Fn(&Keystroke, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.handles = Some(Rc::new(f));
        self
    }
    /// A picker typed in: the keys go to `field`, inside it, and only Esc is the menu's. For a
    /// menu that has `keyboard`.
    pub fn entry(mut self, field: FocusHandle) -> Self {
        self.entry = Some(field);
        self
    }
    /// A press outside the menu dismisses it (`close`), except one on its `trigger` (the button that
    /// opened it, as measured last frame): the trigger's own click toggles, so a second press closes the
    /// menu once, and the same click cannot reopen it (Zed's `PopoverMenu`, ui/src/components/popover_menu.rs,
    /// toggles on the trigger's press and clicks outside only dismiss). Every menu from a button goes through here.
    ///
    /// `inside` are the regions that count as the menu's though they are drawn elsewhere: the trigger,
    /// and a submenu drawn apart from it.
    pub fn dismiss(
        self,
        inside: &[Option<Bounds<Pixels>>],
        close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        let inside: Vec<Bounds<Pixels>> = inside.iter().flatten().copied().collect();
        // over a drawer or sheet the menu is modal (Radix's DropdownMenu): the press that shuts it is spent,
        // so it never opens the row or closes the scrim under it. On the page it passes (a caret placed).
        let modal = MODAL.get();
        self.on_mouse_down_out(move |ev, window, cx| {
            if dismisses(&inside, ev.position) {
                close(window, cx);
                if modal {
                    cx.stop_propagation();
                }
            }
        })
    }
    /// Opened from the pointer too, its first row is lit and has the focus (the history list: the
    /// nearest place is the one Enter takes).
    pub fn first_row(mut self) -> Self {
        self.first_row = true;
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (g, menu, padded) = (geo(), self.menu, self.padded);
        // drawn for its exit: closed, paint only, and it must not keep the keys
        let leaving = self.leaving.is_some();
        set_viewport(window);
        // Rows a finger high can outgrow a phone, more so over its keyboard: a menu given no
        // cap of its own takes the window's and scrolls.
        let cap = self
            .fit
            .or_else(|| (menu && crate::delu_mobile::touch_density()).then(window_room));
        let fit = cap.map(|h| {
            let id = self.id.clone();
            let st = window.use_keyed_state((self.id.clone(), "fit"), cx, move |_, _| {
                (
                    ScrollHandle::new(),
                    Rc::new(super::scroll::ScrollBar::rounded(g.menu_r).remembered(&id)),
                )
            });
            let (own, bar) = st.read(cx).clone();
            (h, (self.handle.clone().unwrap_or(own), bar))
        });
        let inset = self
            .inset
            .unwrap_or(if padded { g.popover_pad } else { PAD });
        let scroll = fit.as_ref().map(|(_, (h, _))| h.clone());
        let (keys, rows) = match self.keys.clone() {
            Some(close) => {
                let k = window
                    .use_keyed_state((self.id.clone(), "keys"), cx, |window, cx| {
                        Keys::new(window, cx)
                    })
                    .clone();
                let (first, by_changed, handle, rows) = k.update(cx, |k, _| {
                    (k.close, k.handles, k.entry) =
                        (Some(close), self.handles.clone(), self.entry.clone());
                    // a menu opened again while it fades takes the keys again
                    let first = !leaving && !std::mem::replace(&mut k.opened, true);
                    k.opened &= !leaving;
                    // a panel the pointer opened, now pressed: it keeps open and takes the keys
                    // (a press turning back into a hover changes nothing)
                    let by_changed = !first
                        && !leaving
                        && k.by == Some(Opened::Hover)
                        && self.opened == Opened::Press;
                    k.by = (!leaving).then_some(self.opened);
                    (first, by_changed, k.handle.clone(), k.rows.clone())
                });
                rows.borrow_mut().keys = true;
                rows.borrow_mut().scroll = scroll.clone();
                // → on its row asked for it: the submenu takes the focus, though it was open already
                let asked =
                    self.sub && FOCUS_SUB.with(|f| f.get()) && !handle.contains_focused(window, cx);
                if first || asked || by_changed {
                    open_keys(&k, self.sub, self.opened, self.first_row, window, cx);
                }
                // The menu is closed: the keys go back on the frame it closes, not when its last
                // frame disappears (a fading menu must not hold the caret or answer a key).
                if leaving {
                    let back = k.read(cx).back.clone();
                    super::focus::give_back(&handle, back.as_ref(), window, cx);
                }
                ((!leaving).then_some(handle), Some(rows))
            }
            None => (None, None),
        };
        // the scrollbar's lane goes on the outside: a width the caller set grows by it, the content keeps its own
        let room = fit.as_ref().map_or(0., |(_, (_, bar))| bar.room(inset));
        let mut base = self.base;
        let own_right = super::scroll::widen(base.style(), room);
        let bare = self.bare;
        let d = under(base, |d| {
            if bare {
                return d;
            }
            d.occlude()
                .bg(color::popover())
                .rounded(px(g.menu_r))
                .shadow(shadow::popover())
                .font_family(crate::theme::ui_family())
                .text_size(px(super::text::MENU))
                .line_height(px(super::text::MENU_LINE))
                .text_color(color::foreground())
                // never wider than the window, whatever width its caller asks for
                .max_w(px(room_w()))
                // without a role, a menu held open was told as an unnamed dialog
                .when(menu, |d| {
                    d.role(Role::Menu)
                        .min_w(px(MIN_W))
                        .py(px(PAD))
                        .flex()
                        .flex_col()
                })
                .when(padded, |d| {
                    d.p(px(g.popover_pad))
                        .flex()
                        .flex_col()
                        .gap(px(g.popover_gap))
                })
                .when(own_right, |d| {
                    d.pr(px(if padded { g.popover_pad } else { 0. } + room))
                })
                .when_some(fit, |d, (h, (handle, bar))| {
                    d.max_h(px(h))
                        .overflow_y_scroll()
                        .track_scroll(&handle)
                        .child(bar.render(&handle))
                })
                .when(self.sub, |d| d.child(submenu_area()))
        });
        let d = match keys {
            Some(handle) => d
                // A menu that was pressed open, and its submenu, are all a screen reader reaches
                // until it shuts. One the pointer merely passed over leaves the page in reach.
                .when(self.sub || self.opened == Opened::Press, |d| d.a11y_modal())
                .holds(&handle)
                .key_context("Menu")
                // ↩ and space click the focused row on their release (GPUI); they go no further
                .on_key_down(|ev, _, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                    }
                }),
            None => d,
        };
        // tests: the fit check finds a menu's parts by this (render_tests/fit.rs)
        #[cfg(test)]
        let d = match self.debug {
            Some(_) => d,
            None => {
                let id = self.id.clone();
                d.debug_selector(move || format!("popover:{id}"))
            }
        };
        if bare {
            return MenuScope {
                id: self.id,
                child: d.into_any_element(),
                rows,
            };
        }
        // Its own presence, keyed by the menu: it drops 4 px into place on the menu spring and
        // leaves back through them, turning around from wherever it is, so a close mid-open or an
        // open mid-close never jumps (design/motion.md, "Slash menu and menus"). Off is the end
        // state and asks for no frame.
        let show = window
            .use_keyed_state((self.id.clone(), "show"), cx, |_, _| {
                super::motion::MenuShow::new(false)
            })
            .clone();
        let mut moving = false;
        let (opacity, dy) = show.update(cx, |s, _| {
            s.step(self.leaving.is_none());
            moving = s.moving();
            s.frame()
        });
        if moving {
            window.request_animation_frame();
        }
        let d = d.when_some(self.debug, |d, name| {
            d.debug_selector(move || name.to_owned())
        });
        // on its way out it is paint only: the press that closed it, and any press while it
        // fades, belong to what is under it (a fading row must not answer for its old place)
        let mut child = super::motion::fade_shift(dy, opacity, d);
        if self.leaving.is_some() {
            child = child.muted();
        }
        MenuScope {
            id: self.id,
            child: child.into_any_element(),
            rows,
        }
    }
}

// ---- the keyboard in a menu ----
//
// Radix's DropdownMenu moves the DOM focus through the rows: the focused row is the lit one. Here a
// keyboard menu's rows (`Popover::keyboard`) each hold a focus handle, out of the tab order; the
// menu's own handle has the focus when no row does (opened by the pointer). The rows' order, their
// handles and what → does come from the last frame's check-in (`Rows::now`).

thread_local! {
    /// → asked a row for its submenu: the next submenu drawn takes the focus.
    static FOCUS_SUB: Cell<bool> = const { Cell::new(false) };
    /// What was typed for a row's first letters, and when (Radix's typeahead, reset after 1 s).
    static TYPED: RefCell<(String, Option<web_time::Instant>)> = const { RefCell::new((String::new(), None)) };
}

/// Whether a press at `at`, outside a menu, dismisses it: not when it is on the menu's trigger.
pub(crate) fn dismisses(inside: &[Bounds<Pixels>], at: Point<Pixels>) -> bool {
    !inside.iter().any(|b| b.contains(&at))
}

/// A keyboard menu's state, kept while it is drawn.
struct Keys {
    handle: FocusHandle,
    rows: Shared,
    opened: bool,
    /// How it was last opened, to take the keys when a hover turns into a press.
    by: Option<Opened>,
    sub: bool,
    back: Option<FocusHandle>,
    close: Option<Close>,
    handles: Option<Handles>,
    entry: Option<FocusHandle>,
    _subs: [Subscription; 2],
}

impl Keys {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let handle = cx.focus_handle();
        // ahead of every binding and element: the keys of an open menu are nobody else's
        let (own, keys) = (window.window_handle(), cx.entity().downgrade());
        let strokes = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == own
                && let Some(keys) = keys.upgrade()
            {
                menu_stroke(&keys, event, window, cx);
            }
        });
        // the keys went elsewhere, or the window went behind: the menu is shut
        let lost = cx.on_focus_out(&handle, window, |k, _, window, cx| {
            if (!window.is_window_active() || !menu_has_focus(window))
                && let Some(close) = k.close.clone()
            {
                window.defer(cx, move |window, cx| close(window, cx));
            }
        });
        Keys {
            handle,
            rows: Shared::default(),
            opened: false,
            by: None,
            sub: false,
            back: None,
            close: None,
            handles: None,
            entry: None,
            _subs: [strokes, lost],
        }
    }
}

/// The menu just opened: it takes the focus (a submenu only for the keyboard) and remembers whose
/// it was.
fn open_keys(
    k: &Entity<Keys>,
    sub: bool,
    opened: Opened,
    first_row: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let keyboard = FOCUS_SUB.with(|f| f.get());
    if !sub {
        FOCUS_SUB.with(|f| f.set(false));
        SUB.with(|s| s.set(None));
    }
    k.update(cx, |k, _| (k.sub, k.back) = (sub, None));
    // the opener says how it was opened: a submenu only from the keyboard, a menu from a press
    // or the keyboard, never from the pointer merely passing over it
    let takes = if sub {
        keyboard
    } else {
        first_row || opened == Opened::Press
    };
    if !takes {
        return;
    }
    let (handle, rows, entry, walks) = {
        let k = k.read(cx);
        (
            k.handle.clone(),
            k.rows.clone(),
            k.entry.clone(),
            k.handles.is_some(),
        )
    };
    let back = super::focus::borrow(&handle, sub, window, cx);
    k.update(cx, |k, _| k.back = back);
    if sub {
        FOCUS_SUB.with(|f| f.set(false));
    }
    // A second question, with its own answer: whether a row is lit once the menu has the keys.
    // Only the keyboard lights one (the ring flag is true after a key, false after a press);
    // opened by a press, the menu itself keeps the focus, so ↓ goes to the first row, ↑ to the
    // last and ↩ runs nothing.
    // A tap is not the keys, though the last key typed still marks the ring's flag: the press
    // that clears it may not reach the window's root (a touch, or a press from a sheet).
    let keyed = super::focus::visible() && !window.last_input_was_touch();
    let lit = first_row || keyboard || keyed;
    if let Some(field) = entry {
        window.focus(&field, cx);
    } else if !walks && lit {
        // content that walks itself keeps its own cursor: no row is lit for it
        focus_first_later(&rows, &handle, window);
    }
}

/// Whether a menu with the keys (`Popover::keyboard`) has the focus.
pub fn menu_has_focus(window: &Window) -> bool {
    window.context_stack().iter().any(|c| c.contains("Menu"))
}

/// Once the menu is drawn (its rows checked in), the focus goes to its first row that isn't disabled.
fn focus_first_later(rows: &Shared, handle: &FocusHandle, window: &mut Window) {
    let (rows, handle) = (rows.clone(), handle.clone());
    window.on_next_frame(move |window, cx| {
        if !handle.contains_focused(window, cx) {
            return;
        }
        let first = rows
            .borrow()
            .now
            .iter()
            .find_map(|r| r.focus.clone().filter(|_| !r.off));
        if let Some(f) = first {
            window.focus(&f, cx);
            window.refresh();
        }
    });
}

/// The row a key moves to from `at` among the rows `on` says may take the focus: with `step` 1 the
/// next, with -1 the previous (round the end), with `i32::MIN` the first, with `i32::MAX` the last;
/// from nowhere ↓ goes to the first and ↑ to the last.
pub(crate) fn next_row(on: &[bool], at: Option<usize>, step: i32) -> Option<usize> {
    let ok: Vec<usize> = on
        .iter()
        .enumerate()
        .filter(|x| *x.1)
        .map(|x| x.0)
        .collect();
    if ok.is_empty() {
        return None;
    }
    let pos = at.and_then(|a| ok.iter().position(|&i| i == a));
    Some(match (step, pos) {
        (i32::MIN, _) | (1, None) => ok[0],
        (i32::MAX, _) => ok[ok.len() - 1],
        (_, None) => ok[ok.len() - 1],
        (1, Some(p)) => ok[(p + 1) % ok.len()],
        (_, Some(p)) => ok[(p + ok.len() - 1) % ok.len()],
    })
}

/// The next row after `at` whose label starts with `typed` (any case), round the end; a repeated
/// single letter cycles through the rows starting with it.
pub(crate) fn typed_row(labels: &[Option<&str>], at: Option<usize>, typed: &str) -> Option<usize> {
    let n = labels.len();
    if n == 0 || typed.is_empty() {
        return None;
    }
    let t = typed.to_lowercase();
    // one letter pressed again: the next one; a longer prefix may stay where it is
    let start = at.map_or(0, |a| if t.chars().count() == 1 { a + 1 } else { a });
    (0..n)
        .map(|k| (start + k) % n)
        .find(|&i| labels[i].is_some_and(|l| l.to_lowercase().starts_with(&t)))
}

/// A keystroke while the menu of `keys` has the focus (its own, a row's or its field's): the
/// menu takes it, and nothing else hears of it.
fn menu_stroke(keys: &Entity<Keys>, event: &KeystrokeEvent, window: &mut Window, cx: &mut App) {
    let k = keys.read(cx);
    let typed_in = k.entry.as_ref().is_some_and(|f| f.is_focused(window));
    let row = k
        .rows
        .borrow()
        .now
        .iter()
        .any(|x| x.focus.as_ref().is_some_and(|f| f.is_focused(window)));
    let own = k.handle.is_focused(window);
    if !(own || row || typed_in) {
        return;
    }
    let (rows, handle, sub, back, handles) = (
        k.rows.clone(),
        k.handle.clone(),
        k.sub,
        k.back.clone(),
        k.handles.clone(),
    );
    let Some(close) = k.close.clone() else { return };
    let stroke = &event.keystroke;
    let (key, m) = (stroke.key.as_str(), &stroke.modifiers);
    let chord = m.platform || m.control || m.alt;
    // held, the arrows keep moving; ↩, space and Esc act once
    if event.is_held && matches!(key, "enter" | "space" | "escape") {
        return cx.stop_propagation();
    }
    let shut = |window: &mut Window, cx: &mut App| {
        // the focus goes back to where the menu took it from (the note's caret), at once
        super::focus::give_back(&handle, back.as_ref(), window, cx);
        close(window, cx);
    };
    if typed_in {
        // the field types with its own keys; Tab, F6 and a window's command do not reach past
        // the menu
        if key == "escape" && !chord {
            shut(window, cx);
            cx.stop_propagation();
        } else if matches!(key, "tab" | "f6")
            || chord && bound(stroke, &event.context_stack, cx) == Some(false)
        {
            cx.stop_propagation();
        }
        return;
    }
    if chord {
        if bound(stroke, &event.context_stack, cx).is_some() {
            cx.stop_propagation();
        }
        return;
    }
    if handles.is_some_and(|f| f(stroke, window, cx)) {
        // its release clicks nothing, though the menu may be gone by then
        if matches!(key, "enter" | "space") {
            super::focus::eat_key_up();
        }
        return cx.stop_propagation();
    }
    if matches!(key, "enter" | "space") {
        // ↩ and space click the focused row on their release (GPUI), unless it opens a submenu:
        // then they do what → does, and the release must not click the row too.
        if menu_key(stroke, &rows, sub, &shut, window, cx) {
            super::focus::eat_key_up();
            cx.stop_propagation();
        }
        return;
    }
    menu_key(stroke, &rows, sub, &shut, window, cx);
    cx.stop_propagation();
}

/// Whether anything is bound to `stroke` here, and if so whether a text field's own.
fn bound(stroke: &Keystroke, stack: &[KeyContext], cx: &App) -> Option<bool> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let (bindings, pending) = keymap.bindings_for_input(std::slice::from_ref(stroke), stack);
    if bindings.is_empty() && !pending {
        return None;
    }
    let field = [KeyContext::parse("TextField").unwrap_or_default()];
    Some(
        bindings
            .iter()
            .any(|b| b.predicate().is_some_and(|p| p.eval(&field))),
    )
}

fn menu_key(
    stroke: &Keystroke,
    rows: &Shared,
    sub: bool,
    shut: &dyn Fn(&mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let key = stroke.key.as_str();
    let (on, at, opens, labels): (
        Vec<bool>,
        Option<usize>,
        Option<Rc<dyn Fn(&mut Window, &mut App)>>,
        Vec<Option<SharedString>>,
    ) = {
        let r = rows.borrow();
        let focused = r
            .now
            .iter()
            .position(|x| x.focus.as_ref().is_some_and(|f| f.is_focused(window)));
        // the lit row (the pointer's, or the keyboard's), else the focused one
        let at = r
            .lit
            .as_ref()
            .and_then(|l| r.now.iter().position(|x| &x.id == l))
            .or(focused);
        (
            r.now.iter().map(|x| x.focus.is_some() && !x.off).collect(),
            at,
            at.and_then(|i| r.now[i].opens.clone()),
            r.now.iter().map(|x| x.label.clone()).collect(),
        )
    };
    let go = |i: Option<usize>, window: &mut Window, cx: &mut App| {
        let f = i.and_then(|i| rows.borrow().now.get(i).and_then(|r| r.focus.clone()));
        if let Some(f) = f {
            rows.borrow_mut().pointer = false;
            window.focus(&f, cx);
            if let Some(i) = i {
                rows.borrow().scroll_to(i);
            }
            window.refresh();
        }
    };
    let mut took = false;
    match key {
        // Arrows stepping the menu are a repeatable command: holding one
        // keeps stepping (the press record in app.rs).
        "down" => {
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
            go(next_row(&on, at, 1), window, cx)
        }
        "up" => {
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
            go(next_row(&on, at, -1), window, cx)
        }
        "home" | "pageup" => {
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
            go(next_row(&on, at, i32::MIN), window, cx)
        }
        "end" | "pagedown" => {
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
            go(next_row(&on, at, i32::MAX), window, cx)
        }
        // → opens the row's submenu; ↩ and space do the same (Zed's `confirm`), and on any
        // other row they are its click on release, which the menu leaves to it.
        "right" | "enter" | "space" => {
            if matches!(key, "enter" | "space") && opens.is_none() {
                return false;
            }
            if let Some(f) = opens {
                crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
                if let Some(i) = at {
                    go(Some(i), window, cx);
                }
                FOCUS_SUB.with(|s| s.set(true));
                f(window, cx);
                window.refresh();
                took = true;
            }
        }
        "left" if sub => {
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
            shut(window, cx);
        }
        "escape" => shut(window, cx),
        _ => {
            let Some(ch) = stroke
                .key_char
                .as_deref()
                .or(Some(key))
                .filter(|c| c.chars().count() == 1 && !c.trim().is_empty())
            else {
                return false;
            };
            let typed = TYPED.with(|t| {
                let mut t = t.borrow_mut();
                if t.1
                    .is_none_or(|at| crate::clock::since(at).as_millis() > 1000)
                {
                    t.0.clear();
                }
                t.0.push_str(ch);
                t.1 = Some(crate::clock::now());
                t.0.clone()
            });
            let labels: Vec<Option<&str>> = labels
                .iter()
                .zip(&on)
                .map(|(l, ok)| l.as_deref().filter(|_| *ok))
                .collect();
            if let Some(i) = typed_row(&labels, at, &typed) {
                go(Some(i), window, cx)
            }
        }
    }
    took
}

// ---- one lit row per menu ----
//
// Radix's rule: a menu highlights at most one row, the pointer's or the keyboard's, whichever moved
// last; when the pointer leaves the rows, none (the keyboard's row comes back only when the keyboard
// moves). A row whose submenu is open (`MenuItem::open`, shadcn's `data-open:bg-accent`) is lit
// whatever the pointer does; Radix closes the submenu when the pointer reaches a sibling, and the
// callers do too. A popover is one menu (`MenuScope`): its rows (those not inside a nearer popover)
// check in while it prepaints, it picks the lit one before it paints, and each row paints its fill
// only if it is that one. A lit row's text is `accent-foreground`: the rows read the last pick while
// they lay out, and a changed pick draws one more frame. A submenu is a popover of its own. A row
// outside any popover (a list in a dialog) keeps the plain `hover` fill.

/// A menu's rows this frame and what was lit, kept across frames under the popover's id.
#[derive(Default)]
struct Rows {
    /// Each row, in order.
    now: Vec<Row>,
    /// A keyboard menu (`Popover::keyboard`): its rows take the focus.
    keys: bool,
    /// The menu's scroll view, when it fits inside a cap (`Popover::fit`).
    scroll: Option<ScrollHandle>,
    lit: Option<ElementId>,
    /// The pointer has the say (else the keyboard: the `selected` row).
    pointer: bool,
    /// The pick has changed since the rows laid out (their text colour is a frame behind).
    stale: bool,
    /// The pointer moved over a row while the keyboard had the say.
    moved: bool,
    last_hover: Option<ElementId>,
    last_sel: Option<ElementId>,
}
impl Rows {
    /// Scrolls the row `i` into the menu's view, the least it takes: a row above goes to the top,
    /// one below to the bottom. Only the keyboard moves the light through `go`, so hovering a row
    /// never scrolls.
    fn scroll_to(&self, i: usize) {
        let (Some(scroll), Some(row)) = (self.scroll.as_ref(), self.now.get(i)) else {
            return;
        };
        let at = scroll_offset(
            scroll.bounds(),
            row.hit.bounds,
            scroll.offset(),
            scroll.max_offset(),
        );
        scroll.set_offset(at);
    }
}
type Shared = Rc<RefCell<Rows>>;

/// The offset that brings `row` (painted at `at`) inside `view`, clamped to the scroll's range
/// (`max`, positive; the offset runs from 0 down to `-max`).
fn scroll_offset(
    view: Bounds<Pixels>,
    row: Bounds<Pixels>,
    at: Point<Pixels>,
    max: Point<Pixels>,
) -> Point<Pixels> {
    let mut y = at.y;
    if row.top() < view.top() {
        y += view.top() - row.top();
    } else if row.bottom() > view.bottom() {
        y -= row.bottom() - view.bottom();
    }
    point(at.x, y.clamp(-max.y, px(0.)))
}

/// One row as it checked in: its hitbox, whether it is `selected` (or focused), and for a keyboard
/// menu its focus, what → does on it and its label (for a letter typed).
struct Row {
    id: ElementId,
    hit: Hitbox,
    selected: bool,
    off: bool,
    focus: Option<FocusHandle>,
    opens: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    label: Option<SharedString>,
}

thread_local! {
    /// Popovers being laid out around the current element (rows inside one leave `hover` to it).
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    /// The menu whose rows are prepainting or painting.
    static SCOPE: RefCell<Option<Shared>> = const { RefCell::new(None) };
    /// The menu whose rows are laying out.
    static LAYOUT: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

fn in_scope<R>(rows: Shared, f: impl FnOnce() -> R) -> R {
    let prev = SCOPE.with(|s| s.replace(Some(rows)));
    let r = f();
    SCOPE.with(|s| *s.borrow_mut() = prev);
    r
}
fn scope() -> Option<Shared> {
    SCOPE.with(|s| s.borrow().clone())
}

struct MenuScope {
    id: ElementId,
    child: AnyElement,
    rows: Option<Shared>,
}
impl MenuScope {
    /// The rows: a keyboard menu's own (its key handler reads them too), else kept under its id.
    fn rows(&self, id: Option<&GlobalElementId>, window: &mut Window) -> Shared {
        if let Some(r) = &self.rows {
            return r.clone();
        }
        window.with_element_state(id.unwrap(), |s: Option<Shared>, _| {
            let s = s.unwrap_or_default();
            (s.clone(), s)
        })
    }
}
impl Element for MenuScope {
    type RequestLayoutState = ();
    type PrepaintState = bool;
    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let rows = self.rows(id, window);
        rows.borrow_mut().stale = false;
        DEPTH.with(|d| d.set(d.get() + 1));
        let prev = LAYOUT.with(|s| s.replace(Some(rows)));
        let l = super::base::in_raised(|| self.child.request_layout(window, cx));
        LAYOUT.with(|s| *s.borrow_mut() = prev);
        DEPTH.with(|d| d.set(d.get() - 1));
        (l, ())
    }
    /// Whether a scrollbar inside found its room a frame behind (`scroll::unsettled`): this frame isn't painted.
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let rows = self.rows(id, window);
        rows.borrow_mut().now.clear();
        super::scroll::unsettled(|| {
            in_scope(rows, || self.child.prepaint(window, cx));
        })
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        unsettled: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *unsettled {
            return;
        }
        let rows = self.rows(id, window);
        {
            let r = &mut *rows.borrow_mut();
            // on the way to an open submenu the rows it crosses don't light (Radix's pointer grace)
            let hover = if holding() {
                None
            } else {
                r.now
                    .iter()
                    .find(|x| x.hit.is_hovered(window))
                    .map(|x| x.id.clone())
            };
            let sel = r.now.iter().find(|x| x.selected).map(|x| x.id.clone());
            // the pointer took a row, left them all, or moved on one: it has the say
            if hover != r.last_hover || r.moved {
                r.pointer = true;
            }
            // the keyboard moved the selection: it has
            if sel != r.last_sel && sel.is_some() {
                r.pointer = false;
            }
            let lit = if r.pointer {
                hover.clone()
            } else {
                sel.clone()
            };
            // the rows' text took the old pick: once more
            if lit != r.lit && !r.stale {
                r.stale = true;
                window.request_animation_frame();
            }
            r.lit = lit;
            (r.last_hover, r.last_sel, r.moved) = (hover, sel, false);
        }
        in_scope(rows, || self.child.paint(window, cx));
    }
}

// ---- the pointer's grace on the way to a submenu ----
//
// Radix's `DropdownMenu.Sub` (@radix-ui/react-menu: `MenuSubTrigger`'s `onPointerLeave`,
// `isPointerMovingToSubmenu`, `isPointerInGraceArea`): when the pointer leaves the row of an open
// submenu, the point it left by (5 back towards the row) and the submenu's four corners make a
// polygon. While the pointer moves inside it, heading towards the submenu's side, the rows it
// crosses neither light nor take over: the submenu stays. Leaving the polygon, turning back, or
// `GRACE_MS` after it last moved towards the submenu, the row it is on has its way (Radix counts
// from leaving the row, which a slower hand on its way to a big submenu, the 表格 grid, outlasts). A click or a key ends it at once,
// so the keyboard never waits. The rows' handlers that open or shut a submenu go through
// `sub_hover` / `sub_move`; the submenu marks where it is with `Popover::submenu` (or
// `submenu_area`); `MenuItem`'s `submenu` and `open` mark its row.

/// Radix's `pointerGraceTimer`.
pub const GRACE_MS: u64 = 300;
/// How far back towards the row the polygon's tip sits (Radix's bleed).
const BLEED: f32 = 5.;

struct Grace {
    area: [Point<Pixels>; 5],
    /// The submenu is on the right.
    right: bool,
    turn: u64,
    /// The grace timer task: replacing it cancels the previous timer, so a
    /// pointer crossing at 120 Hz keeps one live timer, not dozens (A15-07).
    task: Option<gpui::Task<()>>,
    /// What the row the pointer reached would have done, kept for when the grace ends.
    pending: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

thread_local! {
    static GRACE: RefCell<Option<Grace>> = const { RefCell::new(None) };
    static GEN: Cell<u64> = const { Cell::new(0) };
    /// The open submenu as last painted.
    static SUB: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    /// The pointer's last point, and whether it last moved right (Radix's `pointerDirRef`).
    static LAST: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    static DIR_RIGHT: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The polygon the pointer may cross on its way to `sub` from `exit`, where it left the row:
/// Radix's area (the tip `BLEED` back towards the row, then the submenu's near and far corners).
pub fn grace_area(exit: Point<Pixels>, sub: Bounds<Pixels>, right: bool) -> [Point<Pixels>; 5] {
    let bleed = if right { -BLEED } else { BLEED };
    let (near, far) = if right {
        (sub.left(), sub.right())
    } else {
        (sub.right(), sub.left())
    };
    [
        point(exit.x + px(bleed), exit.y),
        point(near, sub.top()),
        point(far, sub.top()),
        point(far, sub.bottom()),
        point(near, sub.bottom()),
    ]
}

/// Radix's `isPointInPolygon` (ray casting).
pub fn in_polygon(p: Point<Pixels>, poly: &[Point<Pixels>]) -> bool {
    let (x, y) = (f32::from(p.x), f32::from(p.y));
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi, xj, yj) = (
            f32::from(poly[i].x),
            f32::from(poly[i].y),
            f32::from(poly[j].x),
            f32::from(poly[j].y),
        );
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The pointer is on its way to a submenu: the rows it crosses wait.
fn holding() -> bool {
    GRACE.with(|g| g.borrow().is_some())
}

/// Ends the grace; with `run`, the row the pointer reached has its way now.
fn end_grace(run: bool, window: &mut Window, cx: &mut App) {
    let Some(g) = GRACE.with(|g| g.borrow_mut().take()) else {
        return;
    };
    if let Some(f) = g.pending.filter(|_| run) {
        f(window, cx);
    }
    window.refresh();
}

/// Marks where the open submenu is, for its row's grace area (`Popover::submenu` adds it).
pub fn submenu_area() -> impl IntoElement {
    canvas(|b, _, _| SUB.with(|s| s.set(Some(b))), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

/// Follows the pointer for the open submenu's row painted at `row`.
fn watch_grace(row: Bounds<Pixels>, window: &mut Window) {
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let (p, last) = (ev.position, LAST.with(|l| l.replace(Some(ev.position))));
        if let Some(l) = last.filter(|l| l.x != p.x) {
            DIR_RIGHT.with(|d| d.set(Some(p.x > l.x)));
        }
        let sub = SUB.with(|s| s.get());
        // back on the row, or there: no grace
        if row.contains(&p) || sub.is_some_and(|s| s.contains(&p)) {
            end_grace(false, window, cx);
            return;
        }
        let Some(sub) = sub else { return };
        let heading = |right: bool| DIR_RIGHT.with(|d| d.get()) == Some(right);
        let held = GRACE.with(|g| {
            g.borrow()
                .as_ref()
                .map(|g| in_polygon(p, &g.area) && heading(g.right))
        });
        match held {
            // still on its way: the clock starts again while it moves towards the submenu
            Some(true) => {
                if last.is_some_and(|l| l.x != p.x) {
                    GRACE.with(|g| {
                        if let Some(g) = g.borrow_mut().as_mut() {
                            let (turn, task) = grace_clock(window, cx);
                            g.turn = turn;
                            g.task = Some(task)
                        }
                    })
                }
            }
            Some(false) => end_grace(true, window, cx),
            // just off the row: a grace while it heads for the submenu
            None if last.is_some_and(|l| row.contains(&l)) => {
                let right = sub.center().x > row.center().x;
                let area = grace_area(p, sub, right);
                if !(in_polygon(p, &area) && heading(right)) {
                    return;
                }
                let (turn, task) = grace_clock(window, cx);
                GRACE.with(|g| {
                    *g.borrow_mut() = Some(Grace {
                        area,
                        right,
                        turn,
                        task: Some(task),
                        pending: None,
                    })
                });
            }
            None => {}
        }
    });
    // a click or a key: no waiting
    window.on_mouse_event(|_: &MouseDownEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            GRACE.with(|g| g.borrow_mut().take());
        }
    });
    window.on_key_event(|_: &KeyDownEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            GRACE.with(|g| g.borrow_mut().take());
        }
    });
}

/// A new turn of the grace's clock: unless the pointer moves on towards the submenu (a newer turn),
/// the grace ends `GRACE_MS` from now. The caller keeps the task and drops
/// (cancels) the previous one (A15-07).
fn grace_clock(window: &mut Window, cx: &mut App) -> (u64, gpui::Task<()>) {
    let turn = GEN.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let w = window.window_handle();
    let task = cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(GRACE_MS))
            .await;
        let _ = w.update(cx, |_, window, cx| {
            if GRACE.with(|g| g.borrow().as_ref().is_some_and(|g| g.turn == turn)) {
                end_grace(true, window, cx)
            }
        });
    });
    (turn, task)
}

/// Keeps `f` for when the grace ends if the pointer is on its way to a submenu; false if it isn't.
fn hold(f: Rc<dyn Fn(&mut Window, &mut App)>) -> bool {
    GRACE.with(|g| {
        g.borrow_mut()
            .as_mut()
            .map(|g| g.pending = Some(f))
            .is_some()
    })
}

/// An `on_hover` handler of a menu's row that opens or shuts a submenu: on the way to an open
/// submenu it waits for the grace to end (Radix's pointer grace).
pub fn sub_hover(
    f: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let f = Rc::new(f);
    move |on, window, cx| {
        let g = f.clone();
        if *on && hold(Rc::new(move |window, cx| g(&true, window, cx))) {
            return;
        }
        f(on, window, cx)
    }
}

/// `sub_hover` for an `on_mouse_move` handler.
pub fn sub_move(
    f: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
) -> impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static {
    let f = Rc::new(f);
    move |ev, window, cx| {
        let (g, e) = (f.clone(), ev.clone());
        if hold(Rc::new(move |window, cx| g(&e, window, cx))) {
            return;
        }
        f(ev, window, cx)
    }
}

/// A row's fill under a menu's rule: checks in while prepainting (a disabled row too: the pointer on it
/// lights none), paints `fill` if lit, and redraws
/// when the pointer comes or goes (or moves on it while the keyboard has the say).
/// What a keyboard menu's row adds to its check-in.
type RowKeys = (
    Option<FocusHandle>,
    Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    Option<SharedString>,
);
fn lit_fill(
    id: ElementId,
    selected: bool,
    open: bool,
    sub: bool,
    off: bool,
    fill: Hsla,
    r: f32,
    keys: RowKeys,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            // the open submenu's row: its submenu records itself afresh after it (`submenu_area`)
            if open && sub {
                SUB.with(|s| s.set(None));
            }
            let rows = scope()?;
            let hit = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            let (focus, opens, label) = keys;
            rows.borrow_mut().now.push(Row {
                id: id.clone(),
                hit: hit.clone(),
                selected,
                off,
                focus,
                opens,
                label,
            });
            Some((rows, hit, id))
        },
        move |bounds, state, window, _| {
            let Some((rows, hit, id)) = state else { return };
            if !off && (open || rows.borrow().lit.as_ref() == Some(&id)) {
                window.paint_quad(gpui::fill(bounds, fill).corner_radii(px(r)));
            }
            if open && sub {
                watch_grace(bounds, window);
            }
            let was = hit.is_hovered(window);
            // the view that paints this row draws it again, as Zed's animations do
            // (`vendor/gpui/crates/gpui/src/elements/animation.rs:447`): `window.refresh()` would also
            // switch off every cached region for the frame
            let view = window.current_view();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let now = hit.is_hovered(window);
                if now != was {
                    cx.notify(view);
                } else if now && !rows.borrow().pointer {
                    rows.borrow_mut().moved = true;
                    cx.notify(view);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// A menu row (`DropdownMenuItem`: px-2 py-1.5, gap-2, `rounded-sm`; lit, `accent` under
/// `accent-foreground`): an optional glyph in the text's colour, the label, then whatever the caller
/// adds, then the trailing mark (a shortcut, a check, a submenu's chevron). Disabled, the whole row
/// at 50%.
#[derive(IntoElement)]
pub struct MenuItem {
    base: Stateful<Div>,
    icon: Option<SharedString>,
    editor_icon: bool,
    leading: Option<AnyElement>,
    label: Option<SharedString>,
    description: Option<SharedString>,
    extra: Vec<AnyElement>,
    shortcut: Option<SharedString>,
    trailing: Option<SharedString>,
    checked: Option<bool>,
    switch: Option<bool>,
    submenu: bool,
    inset: bool,
    selected: bool,
    open: bool,
    destructive: bool,
    disabled: bool,
    /// The label wraps (two lines) instead of ellipsizing: a menu too
    /// narrow for its longest name (the caller capped the width).
    wrap: bool,
    opens: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}
element!(MenuItem);
impl ParentElement for MenuItem {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.extra.extend(elements)
    }
}

impl MenuItem {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id: ElementId = id.into();
        // The row's id is its debug selector, so a test can click it (tests/e2e). A selector the
        // caller sets after this wins, and a shipped build never runs the closure.
        MenuItem {
            base: div().debug_selector(|| id.to_string()).id(id),
            icon: None,
            editor_icon: false,
            leading: None,
            label: None,
            description: None,
            extra: vec![],
            shortcut: None,
            trailing: None,
            checked: None,
            switch: None,
            submenu: false,
            inset: false,
            selected: false,
            open: false,
            destructive: false,
            disabled: false,
            wrap: false,
            opens: None,
        }
    }
    /// The label wraps to two lines instead of ellipsizing (the menu's
    /// width was capped by the screen): the row grows to fit.
    pub fn wrap(mut self, on: bool) -> Self {
        self.wrap = on;
        self
    }
    pub fn label(mut self, s: impl Into<SharedString>) -> Self {
        self.label = Some(s.into());
        self
    }
    /// A 16pt glyph before the label, in the text's colour.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        let n = name.into();
        if !n.is_empty() {
            self.icon = Some(n)
        }
        self
    }
    /// The editor's glyph of that name (its set draws the same name otherwise), in the text's colour.
    pub fn editor_icon(mut self, name: impl Into<SharedString>) -> Self {
        self.editor_icon = true;
        self.icon(name)
    }
    /// Anything else before the label (an illustration, a swatch).
    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }
    /// A second, smaller line under the label (`muted-foreground`, text-xs); the row grows to fit.
    pub fn description(mut self, s: impl Into<SharedString>) -> Self {
        self.description = Some(s.into());
        self
    }
    /// A key hint at the end (`DropdownMenuShortcut`), drawn only where there are keys to press
    /// (`shortcuts::show_hints`): callers need not ask.
    pub fn shortcut(mut self, s: impl Into<SharedString>) -> Self {
        self.shortcut = Some(s.into());
        self
    }
    /// A count or a name at the end, in the key hint's place and type, on every screen.
    pub fn trailing(mut self, s: impl Into<SharedString>) -> Self {
        self.trailing = Some(s.into());
        self
    }
    /// One of a set of choices: a check at the end when on; when off, its room kept.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }
    /// A setting the row turns on and off: a `Switch` at the end, sliding when it flips. A switch row
    /// keeps its menu open (Radix's CheckboxItem with `onSelect` prevented): its click toggles and
    /// nothing else, so callers must not close the menu from it; Esc and a click outside still do.
    pub fn switch(mut self, on: bool) -> Self {
        self.switch = Some(on);
        self
    }
    /// Opens a submenu: a chevron at the end.
    pub fn submenu(mut self, on: bool) -> Self {
        self.submenu = on;
        self
    }
    /// Keeps a glyph's room before the label though there is none (`data-inset`).
    #[cfg_attr(
        all(target_family = "wasm", not(feature = "dev-seed")),
        expect(
            dead_code,
            reason = "native-only: the component gallery panel (its only caller) is not compiled in the release browser build"
        )
    )]
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }
    /// The keyboard's row: lit until the pointer moves onto the rows or leaves them.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }
    /// Its submenu is open (`DropdownMenuSubTrigger`'s `data-open`): lit whatever the pointer does.
    pub fn open(mut self, on: bool) -> Self {
        self.open = on;
        self
    }
    pub fn destructive(mut self, on: bool) -> Self {
        self.destructive = on;
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }
    /// What → does on this row in a keyboard menu (`Popover::keyboard`): opens its submenu, as the
    /// pointer resting on it does. The submenu then takes the focus.
    pub fn opens(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.opens = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for MenuItem {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let g = geo();
        let (danger, off, open) = (self.destructive, self.disabled, self.open);
        // inside a popover the menu decides which one row is lit; elsewhere the pointer and `selected`
        let scoped = DEPTH.with(|d| d.get()) > 0;
        let id = self.base.interactivity().element_id.clone();
        // a keyboard menu's row takes the focus (out of the tab order: the arrows move it); focused, it is the keyboard's row
        let keyed = scoped && LAYOUT.with(|s| s.borrow().as_ref().is_some_and(|r| r.borrow().keys));
        let focus = id.clone().filter(|_| keyed && !off).map(|id| {
            window
                .use_keyed_state((id, "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let sel = self.selected || focus.as_ref().is_some_and(|f| f.is_focused(window));
        if let Some(f) = &focus {
            // the keys come to a row by the arrows, never by a press on it
            self.base = self.base.holds(f);
        }
        let row_keys: RowKeys = (focus, self.opens.take(), self.label.clone());
        let lit = !off
            && (open
                || scoped
                    && id.as_ref().is_some_and(|id| {
                        LAYOUT.with(|s| {
                            s.borrow()
                                .as_ref()
                                .is_some_and(|r| r.borrow().lit.as_ref() == Some(id))
                        })
                    }));
        // `focus:**:text-accent-foreground`: the label, its glyph, the shortcut, the caption
        let fg = if danger {
            color::destructive()
        } else if lit {
            color::accent_foreground()
        } else {
            color::foreground()
        };
        let caption = if lit && !danger {
            fg
        } else {
            color::muted_foreground()
        };
        let fill = if danger {
            color::destructive_soft()
        } else {
            color::accent()
        };
        let two_lines = self.description.is_some() || self.wrap;
        // none on a touch screen until a hardware keyboard has been used
        let shortcut = self
            .shortcut
            .clone()
            .filter(|_| crate::shortcuts::show_hints());
        // a screen reader is told the keys beside the name, not as part of it
        let keys = shortcut.clone();
        let end = self.trailing.clone().or(shortcut);
        let MenuItem {
            base,
            icon: ic,
            editor_icon,
            leading,
            label: lab,
            description,
            extra,
            shortcut: _,
            trailing: _,
            checked,
            switch,
            submenu,
            inset,
            wrap,
            ..
        } = self;
        let key = id.clone();
        let probe = lab.clone().and_then(crate::devtools::row_probe);
        under(base, |d| {
            // what a screen reader is told (a switch row's role comes from the switch in it)
            let d = d
                .role(if checked.is_some() {
                    Role::MenuItemCheckBox
                } else {
                    Role::MenuItem
                })
                .when_some(checked, |d, on| d.aria_toggled(on.into()))
                .when(submenu, |d| {
                    d.aria_expanded(open).aria_role_description("submenu")
                })
                .when_some(keys, |d, keys| {
                    d.aria_description(keys.clone()).aria_keyshortcuts(keys)
                })
                .aria_disabled(off)
                // the row is called by its own words: not by a tooltip's sentence, and not by a
                // key hint, which would be spelled out
                .when_some(lab.clone(), |d, name| d.aria_label(name));
            d.relative()
                .children(probe)
                .flex_none()
                .min_h(px(row_h()))
                .when(two_lines, |d| d.py(px(6.)))
                .mx(px(g.menu_pad))
                .px(px(g.menu_row_px))
                .flex()
                .items_center()
                .gap(px(g.menu_gap))
                .rounded(px(g.menu_row_r))
                .text_size(px(super::text::MENU))
                .line_height(px(super::text::MENU_LINE))
                .text_color(fg)
                .when(off, |d| d.opacity(0.5))
                .when(!off, |d| d.cursor_default())
                .when_some(id.filter(|_| scoped), |d, id| {
                    d.child(lit_fill(
                        id,
                        sel,
                        open,
                        submenu,
                        off,
                        fill,
                        g.menu_row_r,
                        row_keys,
                    ))
                })
                .when(!scoped && !off, |d| {
                    d.hover(move |s| s.bg(fill))
                        .when(sel || open, |d| d.bg(fill))
                })
                .when_some(ic, |d, n| {
                    d.child(if editor_icon {
                        crate::editor_ui::icon(&n, 16., fg)
                    } else {
                        icon(&n, 16., fg)
                    })
                })
                .when_some(leading, |d, el| d.child(el))
                .when(inset, |d| d.child(div().flex_none().w(px(16.))))
                .when_some(lab, |d, s| {
                    let text = div()
                        .flex_1()
                        .min_w_0()
                        .when(!wrap, |d| {
                            d.overflow_hidden().whitespace_nowrap().text_ellipsis()
                        })
                        .child(label(s));
                    match description {
                        Some(desc) => d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(text)
                                .child(
                                    div()
                                        .debug_selector({
                                            let desc = desc.clone();
                                            move || format!("menu-desc-{desc}")
                                        })
                                        .text_size(px(g.text_xs))
                                        .line_height(px(super::text::XS_LINE))
                                        .text_color(caption)
                                        .line_clamp(2)
                                        .child(desc),
                                ),
                        ),
                        None => d.child(text),
                    }
                })
                .children(extra)
                .when_some(end, |d, s| d.child(shortcut_text(s, caption)))
                .when_some(checked, |d, on| {
                    d.child(
                        div()
                            .flex_none()
                            .w(px(16.))
                            .flex()
                            .justify_center()
                            .when(on, |d| d.child(icon("check", 16., fg))),
                    )
                })
                .when(submenu, |d| d.child(icon("chevron-right", 16., fg)))
                .when_some(switch, |d, on| {
                    d.child(match key {
                        Some(k) => super::Switch::new(on).keyed(k),
                        None => super::Switch::new(on),
                    })
                })
                // `data-disabled:pointer-events-none`: a sheet over it takes the pointer, so its click never fires
                .when(off, |d| d.child(div().absolute().inset_0().occlude()))
        })
    }
}

/// `DropdownMenuShortcut`: text-xs, `tracking-widest` (0.1em after each glyph; GPUI has no letter
/// spacing, so the glyphs sit apart by it).
fn shortcut_text(s: SharedString, c: Hsla) -> Div {
    let xs = geo().text_xs;
    let cap = s.clone();
    crate::design::badge::key_hint_style(
        div()
            .debug_selector(move || format!("menu-shortcut-{cap}"))
            .flex_none()
            .ml_auto()
            .flex()
            .gap(px(xs * 0.1))
            .pr(px(xs * 0.1))
            .text_color(c)
            .children(
                s.chars()
                    .map(|ch| div().child(SharedString::from(ch.to_string()))),
            ),
    )
}

/// A small heading over a group of rows (`DropdownMenuLabel`: px-2 py-1.5, text-xs, `muted-foreground`;
/// font-medium wants a 500 weight).
#[derive(IntoElement)]
pub struct MenuLabel {
    base: Stateful<Div>,
    text: SharedString,
}
element!(MenuLabel);
impl MenuLabel {
    pub fn new(text: impl Into<SharedString>) -> Self {
        let text = text.into();
        MenuLabel {
            base: div().id(ElementId::Name(text.clone())),
            text,
        }
    }
}
impl RenderOnce for MenuLabel {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let t = self.text;
        under(self.base, |d| {
            d.flex_none()
                .h(px(LABEL_H))
                .px(px(g.menu_pad + g.menu_row_px))
                .flex()
                .items_center()
                .text_size(px(g.text_xs))
                .text_color(color::muted_foreground())
                .whitespace_nowrap()
                .child(label(t))
        })
    }
}

/// A rule between groups of rows (`DropdownMenuSeparator`'s `border`, my-1). Maintainer's change
/// 2026-11-24: a 0.5pt hairline held in to the rows' content (their icon's and label's edge)
/// rather than shadcn's 1px edge to edge.
#[derive(IntoElement, Default)]
pub struct MenuSeparator;
impl MenuSeparator {
    pub fn new() -> Self {
        MenuSeparator
    }
}
impl RenderOnce for MenuSeparator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex_none()
            .h(px(SEP_W))
            .my(px(SEP_MY))
            .mx(px(geo().rule_inset))
            .bg(color::border())
    }
}

#[cfg(test)]
mod tests {
    use super::{grace_area, in_polygon, next_row, scroll_offset, typed_row};

    #[test]
    fn arrows_skip_disabled_rows_and_wrap() {
        let on = [true, false, true, true];
        assert_eq!(
            next_row(&on, None, 1),
            Some(0),
            "↓ from the menu itself: the first row"
        );
        assert_eq!(
            next_row(&on, None, -1),
            Some(3),
            "↑ from the menu itself: the last row"
        );
        assert_eq!(next_row(&on, Some(0), 1), Some(2), "past the disabled one");
        assert_eq!(next_row(&on, Some(3), 1), Some(0), "round the end");
        assert_eq!(next_row(&on, Some(0), -1), Some(3));
        assert_eq!(
            next_row(&on, Some(1), 1),
            Some(0),
            "from a disabled row the pointer lit: as from nowhere"
        );
        assert_eq!(next_row(&on, Some(2), i32::MIN), Some(0));
        assert_eq!(next_row(&on, Some(0), i32::MAX), Some(3));
        assert_eq!(next_row(&[false, false], None, 1), None);
    }

    #[test]
    fn letters_find_rows() {
        let l = [
            Some("Rename"),
            Some("Copy"),
            Some("Refresh"),
            None,
            Some("Delete"),
        ];
        assert_eq!(typed_row(&l, None, "r"), Some(0));
        assert_eq!(
            typed_row(&l, Some(0), "r"),
            Some(2),
            "the same letter again: the next"
        );
        assert_eq!(typed_row(&l, Some(2), "r"), Some(0), "round the end");
        assert_eq!(typed_row(&l, Some(0), "ref"), Some(2), "a longer prefix");
        assert_eq!(typed_row(&l, Some(2), "d"), Some(4));
        assert_eq!(typed_row(&l, None, "x"), None);
    }
    use gpui::{Bounds, Pixels, point, px, size};

    fn b(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }
    fn inside(exit: (f32, f32), sub: Bounds<Pixels>, right: bool, p: (f32, f32)) -> bool {
        in_polygon(
            point(px(p.0), px(p.1)),
            &grace_area(point(px(exit.0), px(exit.1)), sub, right),
        )
    }

    #[test]
    fn a_row_scrolls_the_least_into_the_view() {
        // a 300x200 view at y 100..300, scrolled nowhere, with 500 more below it
        let view = b(0., 100., 300., 200.);
        let none = point(px(0.), px(0.));
        let max = point(px(0.), px(500.));
        assert_eq!(
            scroll_offset(view, b(0., 350., 300., 28.), none, max),
            point(px(0.), px(-78.)),
            "a row below the view: its bottom to the view's"
        );
        assert_eq!(
            scroll_offset(view, b(0., 40., 300., 28.), point(px(0.), px(-100.)), max),
            point(px(0.), px(-40.)),
            "a row above: its top to the view's top"
        );
        assert_eq!(
            scroll_offset(view, b(0., 150., 300., 28.), none, max),
            none,
            "a row in sight: no move"
        );
        assert_eq!(
            scroll_offset(view, b(0., 900., 300., 28.), none, max),
            point(px(0.), px(-500.)),
            "never past the end"
        );
        assert_eq!(
            scroll_offset(view, b(0., 40., 300., 28.), none, max),
            none,
            "nor above the start"
        );
    }

    #[test]
    fn grace_area_on_the_right() {
        // a row 200..400 wide at y 100..132, left by its right edge at y 116; the submenu at 404..604, 96..296
        let sub = b(404., 96., 200., 200.);
        assert!(inside((400., 116.), sub, true, (402., 116.)));
        assert!(inside((400., 116.), sub, true, (402., 130.)));
        assert!(
            inside((400., 116.), sub, true, (403., 270.)),
            "down towards the submenu's bottom corner"
        );
        assert!(
            inside((400., 116.), sub, true, (396., 116.)),
            "the bleed behind the exit"
        );
        assert!(
            !inside((400., 116.), sub, true, (390., 116.)),
            "back over the row"
        );
        assert!(
            !inside((400., 116.), sub, true, (380., 160.)),
            "back under the row"
        );
        assert!(
            !inside((400., 116.), sub, true, (402., 60.)),
            "above the submenu"
        );
    }

    #[test]
    fn grace_area_on_the_left() {
        // the 页宽 case: a row 600..800 at y 50..82, left by its top-left going up-left; the submenu at 396..596, 46..170
        let sub = b(396., 46., 200., 124.);
        assert!(inside((610., 52.), sub, false, (598., 50.)));
        assert!(
            inside((610., 52.), sub, false, (600., 80.)),
            "down-left towards the submenu's bottom corner"
        );
        assert!(
            inside((610., 52.), sub, false, (613., 52.)),
            "the bleed behind the exit"
        );
        assert!(
            !inside((610., 52.), sub, false, (620., 52.)),
            "back over the row"
        );
        assert!(
            !inside((700., 82.), sub, false, (700., 110.)),
            "straight down to 阅读模式"
        );
        assert!(
            !inside((610., 52.), sub, false, (598., 20.)),
            "above the submenu"
        );
        assert!(
            !inside((610., 52.), sub, false, (598., 180.)),
            "below the submenu"
        );
    }
}
