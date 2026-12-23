//! Keyboard focus, as Radix has it: a control shows its ring only when the keyboard put the focus
//! there (`:focus-visible`), Tab and ⇧Tab walk the window's controls in order, a dialog or a menu
//! keeps them inside itself while it is open (`FocusScope`'s trap) and hands the focus back to
//! whoever had it when it closes. See the retired design notes.
//!
//! ```ignore
//! // the window's root: Tab / ⇧Tab, and when rings show
//! focus::root(div().id("workspace").holds(&self.focus))
//! // a layer that holds the keyboard while open, kept in the view
//! self.layer.sync(open, window, cx);
//! Dialog::new("x").keys(&self.layer, …)
//! ```
//!
//! A pointer click doesn't move the focus onto a button (macOS, and Safari): the caret stays in the
//! document while the header's buttons are used; the keyboard reaches them with Tab.

use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};

thread_local! {
    /// The last key or click was a key: a focused control shows its ring. GPUI's own modality
    /// (`last_input_was_keyboard`) turns with every mouse move; a browser's `:focus-visible` keeps
    /// the ring until the pointer clicks.
    static VISIBLE: Cell<bool> = const { Cell::new(false) };
    /// Controls asking to be focused when the layer around them opens (`autofocus`), this frame.
    static AUTOFOCUS: RefCell<Vec<WeakFocusHandle>> = const { RefCell::new(Vec::new()) };
    /// Menus that have the keys on loan (one may just stop being drawn), each with whom it took
    /// them from, latest last.
    static RETURN: RefCell<Vec<(WeakFocusHandle, WeakFocusHandle)>> = const { RefCell::new(Vec::new()) };
    /// A key-down taken by a handler that isn't the focused control's: the release of the same
    /// ↩ / space doesn't click that control too (`eat_key_up`).
    static EAT_UP: Cell<bool> = const { Cell::new(false) };
    /// The roving group (`Roving`) being laid out: its members check in (`member`).
    static GROUP: RefCell<Option<Group>> = const { RefCell::new(None) };
    /// Painted bounds of controls that asked to report them (`control`/`member` with
    /// `report`), by focus handle: a scroll container reads its focused control's box
    /// here to scroll it into view. Entries for handles no longer drawn in the window
    /// painting are dropped on each report, so the table holds at most one frame's
    /// reporters.
    static HANDLE_BOUNDS: RefCell<Vec<(FocusHandle, Bounds<Pixels>)>> =
        const { RefCell::new(Vec::new()) };
    /// Where the ring was last painted and whose it is, and the control [`follow`] last showed.
    static RINGED: RefCell<Option<(FocusHandle, Bounds<Pixels>)>> = const { RefCell::new(None) };
    static FOLLOWED: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };
}

thread_local! {
    /// Where the focused text field was last painted (there is one focus, so one box).
    static FIELD_BOUNDS: RefCell<Option<(FocusHandle, Bounds<Pixels>)>> =
        const { RefCell::new(None) };
}

/// A focused text field saying where it is, for [`field_bounds_of`].
pub fn report_field(handle: &FocusHandle, bounds: Bounds<Pixels>) {
    FIELD_BOUNDS.with(|m| *m.borrow_mut() = Some((handle.clone(), bounds)));
}

/// The painted bounds of the text field `handle` focuses, if it was the last one painted.
pub fn field_bounds_of(handle: &FocusHandle) -> Option<Bounds<Pixels>> {
    FIELD_BOUNDS.with(|m| {
        m.borrow()
            .as_ref()
            .filter(|(h, _)| h == handle)
            .map(|(_, b)| *b)
    })
}

/// The last painted bounds a reporting control (`control`/`member` with `report`)
/// left under its handle, if it is still drawn.
pub fn bounds_of(handle: &FocusHandle) -> Option<Bounds<Pixels>> {
    HANDLE_BOUNDS.with(|m| {
        m.borrow()
            .iter()
            .find(|(h, _)| h == handle)
            .map(|(_, b)| *b)
    })
}

/// An overlay reporting its painted bounds under `handle`, for [`bounds_of`]. The
/// parent must be positioned (`relative` or `absolute`).
fn bounds_reporter(handle: FocusHandle) -> impl IntoElement {
    canvas(
        move |b, window, _| {
            HANDLE_BOUNDS.with(|m| {
                let mut m = m.borrow_mut();
                m.retain(|(h, _)| h.is_rendered(window));
                match m.iter_mut().find(|(h, _)| h == &handle) {
                    Some((_, bounds)) => *bounds = b,
                    None => m.push((handle.clone(), b)),
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The keyboard moved the focus last: focused controls show their ring.
pub fn visible() -> bool {
    VISIBLE.with(|v| v.get())
}

/// The keyboard just moved the focus (F6, a menu's arrows): its ring shows.
pub fn show(window: &mut Window) {
    set_visible(true, window)
}

fn set_visible(on: bool, window: &mut Window) {
    if VISIBLE.with(|v| v.replace(on)) != on {
        window.refresh();
    }
}

/// The focus ring (the mockups' `:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px }`): a
/// 2 px solid `--focus` band 2 px outside a box with corners `r`, drawn as a hollow overlay so a control without
/// a fill (ghost, link) shows a ring, not a blot (a spread shadow under a clear box fills it). Its parent must
/// be positioned (`relative` or `absolute`).
pub fn ring(r: f32) -> Div {
    let o = RING_W + RING_OFFSET;
    ring_box(r + o)
        .top(px(-o))
        .left(px(-o))
        .right(px(-o))
        .bottom(px(-o))
}
/// The ring drawn just inside a box with corners `r`: for a row of a list, where a ring outside
/// would be cut by the list's edge or lie over the next row. Its parent must be positioned.
pub fn inset_ring(r: f32) -> Div {
    ring_box(r).inset_0()
}
fn ring_box(r: f32) -> Div {
    div()
        // Debug builds can ask where the ring was drawn (`__delu.bounds`,
        // render tests): only a focused control paints one.
        .debug_selector(|| "focus-ring".into())
        .absolute()
        .rounded(px(r))
        .border(px(RING_W))
        .border_color(super::color::focus_ring())
        .child(
            canvas(
                |b, window, cx| {
                    if let Some(handle) = window.focused(cx) {
                        RINGED.with(|r| *r.borrow_mut() = Some((handle, b)));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
}

/// Keeps the focused control in sight: once, when the keyboard moves to a control inside the
/// scrolling box of `scroll`, the box scrolls the least amount that shows it whole, so it still
/// scrolls by hand afterwards. Put it among the box's children. It asks for no frame at rest.
pub fn follow(scroll: &ScrollHandle) -> impl IntoElement {
    let scroll = scroll.clone();
    canvas(
        move |_, window, cx| {
            let Some(focused) = window.focused(cx).filter(|_| visible()) else {
                FOLLOWED.with(|f| f.borrow_mut().take());
                return;
            };
            if FOLLOWED.with(|f| f.borrow().as_ref() == Some(&focused)) {
                return;
            }
            // the ring's box is this frame's only once all of it has been laid out
            let scroll = scroll.clone();
            window.on_next_frame(move |window, _| {
                let Some(b) = RINGED.with(|r| {
                    r.borrow()
                        .as_ref()
                        .filter(|(h, _)| h == &focused)
                        .map(|(_, b)| *b)
                }) else {
                    return;
                };
                let view = scroll.bounds();
                // a control beside this box belongs to another
                if b.center().x < view.left() || b.center().x > view.right() {
                    return;
                }
                FOLLOWED.with(|f| *f.borrow_mut() = Some(focused.clone()));
                scroll_into_view(&scroll, b);
                window.refresh();
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

/// Scrolls `scroll` the least amount that shows `b` (window coordinates) whole; a box taller than
/// the view shows its top.
pub fn scroll_into_view(scroll: &ScrollHandle, b: Bounds<Pixels>) {
    let vp = scroll.bounds();
    if f32::from(vp.size.height) <= 0. {
        return;
    }
    let off = scroll.offset();
    let mut y = f32::from(off.y);
    if b.size.height > vp.size.height {
        y += f32::from(vp.top() - b.top());
    } else if b.bottom() > vp.bottom() {
        y -= f32::from(b.bottom() - vp.bottom());
    } else if b.top() < vp.top() {
        y += f32::from(vp.top() - b.top());
    }
    let max = f32::from(scroll.max_offset().y).max(0.);
    y = y.clamp(-max, 0.);
    if (y - f32::from(off.y)).abs() > 0.5 {
        scroll.set_offset(point(px(0.), px(y)));
    }
}
/// The ring's width (`outline: 2px`).
pub const RING_W: f32 = 2.;
/// The gap between the box and the ring (`outline-offset: 2px`).
pub const RING_OFFSET: f32 = 2.;
/// How far the ring reaches past the box: room to leave where a clip would cut it.
pub const RING_REACH: f32 = RING_W + RING_OFFSET;

/// The focus handle of the control `id` (a tab stop), kept while it is drawn.
pub fn handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone()
}

/// The least hit area a control takes on touch input, centred on its painted bounds (Android's
/// 48dp touch target minimum; Material Design and Android accessibility guidance): the painting
/// keeps its size, an imprecise finger still lands. Applied once here, the shared control path.
pub(crate) fn touch_target<E: InteractiveElement>(e: E) -> E {
    if crate::delu_mobile::touch_density() {
        e.min_hit_area(size(px(48.), px(48.)))
    } else {
        e
    }
}

/// [`touch_target`] where neighbours stand closer than its 48 leaves room for: at least 44
/// each way, which the 8 between two 36 px controls holds without the areas meeting.
pub(crate) fn touch_target_close<E: InteractiveElement>(e: E) -> E {
    if crate::delu_mobile::touch_density() {
        e.min_hit_area(size(px(44.), px(44.)))
    } else {
        e
    }
}

/// A control's focus: in the tab order, the ring (corners `r`) while the keyboard put the focus on
/// it (`visible`), `bordered` controls with a `ring` border too, and no focus from a pointer click
/// (the click still runs; ↩ and space click it from the keyboard, GPUI's own). `autofocus` asks
/// for the focus when the layer around it opens. Needs the element's id.
pub fn control(
    mut e: Stateful<Div>,
    r: f32,
    bordered: bool,
    autofocus: bool,
    report: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let Some(id) = e.interactivity().element_id.clone() else {
        return e;
    };
    let e = touch_target(e);
    let h = handle(&id, window, cx);
    if autofocus {
        self::autofocus(&h);
    }
    let shown = visible() && h.is_focused(window);
    let mut e = e.holds(&h).key_context("Button");
    if report {
        let positioned = e.style().position.is_some();
        e = e
            .when(!positioned, |d| d.relative())
            .child(bounds_reporter(h.clone()));
    }
    if !shown {
        return e;
    }
    let positioned = e.style().position.is_some();
    // a button that shows on hover only (a row's 「…」 and "+") shows while it has the keys;
    // one that is dimmed (Check me while a read runs) stays dimmed
    let hover_only = e.style().opacity == Some(0.);
    let ring = own_ring(&mut e, r);
    e.when(!positioned, |d| d.relative())
        .when(hover_only, |d| d.opacity(1.))
        .when(bordered, |d| d.border_color(super::color::ring()))
        .child(ring)
}

/// A control's ring: outside its box, or just inside when the box clips what lies outside it (a
/// row with a long title).
fn own_ring(e: &mut Stateful<Div>, r: f32) -> Div {
    if e.style().overflow.x == Some(Overflow::Hidden) {
        inset_ring(r)
    } else {
        ring(r)
    }
}

/// Whether the control `id` (`control`) has the keys with its ring showing.
pub fn showing(id: &ElementId, window: &mut Window, cx: &mut App) -> bool {
    visible() && handle(id, window, cx).is_focused(window)
}

/// A click handler for a control that answers the pointer on press (a menu's trigger opens on mouse
/// down): it runs only for the keyboard's click (↩ or space on it), so the press isn't answered twice.
pub fn keyboard_click(
    f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |ev, window, cx| {
        if matches!(ev, ClickEvent::Keyboard(_)) {
            f(ev, window, cx)
        }
    }
}

/// The keyboard is on a button (`control`): ↩ is that button's, not the dialog's default. A dialog's
/// or a view's ↩ handler asks first and lets the key through (`cx.propagate()`), so GPUI clicks it.
pub fn on_button(window: &Window) -> bool {
    window.context_stack().iter().any(|c| c.contains("Button"))
}

/// The keyboard is in a `TextField` (the caret is there, not merely somewhere inside one's
/// container).
pub fn in_field(window: &Window) -> bool {
    window
        .context_stack()
        .last()
        .is_some_and(|c| c.contains("TextField"))
}

/// A text input has the caret (a `TextField`, or the note's editor): the page's single-key shortcuts
/// (the Graph's T, P, A, D, 1-8, /) must not fire, the keys are the input's. One rule for every page,
/// read from the key contexts as Zed scopes its bindings (`vendor/gpui/crates/gpui/src/key_dispatch.rs`).
pub fn typing(window: &Window) -> bool {
    typing_in(&window.context_stack())
}

/// `typing` for a context stack.
pub fn typing_in(stack: &[KeyContext]) -> bool {
    stack
        .iter()
        .any(|c| c.contains("TextField") || c.contains("Editor") || c.contains("EditorVim"))
}

/// Tracks `handle` on an element that only holds things or is walked to with the keyboard. A
/// press on it moves no keys, as on every Mac (a title bar never changes the first responder):
/// only what was pressed may take them. Every focus handle not typed in by the pointer is tracked
/// this way (`chrome_tests::only_what_takes_the_pointer_tracks_focus_itself`).
pub trait HoldsFocus: InteractiveElement + Sized {
    /// A button, a card, a menu and its rows, the margin, and what holds the note or the whole
    /// window: a press keeps the keys where they are, by pointer and by touch.
    fn holds(self, handle: &FocusHandle) -> Self {
        // runs after what was pressed and before this element's own focus-on-press
        self.track_focus(handle)
            .on_any_mouse_down(|_, window, _| window.prevent_default())
    }

    /// A blank container with no note in it (the sidebar, a settings or folder page, a dialog):
    /// as [`holds`](Self::holds), except that by touch a tap on it beside a field inside it takes
    /// the keys off that field, so the on-screen keyboard goes down: a phone has no other way to
    /// put it away there.
    fn holds_blank(self, handle: &FocusHandle) -> Self {
        let own = handle.clone();
        self.track_focus(handle)
            .on_any_mouse_down(move |_, window, cx| {
                if !(crate::delu_mobile::touch_selection() && own.contains_focused(window, cx)) {
                    window.prevent_default();
                }
            })
    }
}

impl<E: InteractiveElement> HoldsFocus for E {}

/// A window's root: Tab and ⇧Tab step through the tab stops when nothing inside took them (the
/// editor indents, a table moves between cells, a field with `tab_events` moves its own way), a key
/// shows the focused control's ring, a click hides it.
pub fn root<E: InteractiveElement>(e: E) -> E {
    e.capture_key_down(|_, window, _| {
        EAT_UP.with(|x| x.set(false));
        set_visible(true, window)
    })
    .capture_key_up(|ev, window, _| {
        if EAT_UP.with(|x| x.replace(false))
            && matches!(ev.keystroke.key.as_str(), "enter" | "space")
        {
            window.prevent_default()
        }
    })
    .capture_any_mouse_down(|_, window, _| set_visible(false, window))
    .on_key_down(|ev, window, cx| {
        if ev.keystroke.key != "tab"
            || ev.keystroke.modifiers.platform
            || ev.keystroke.modifiers.control
            || ev.keystroke.modifiers.alt
        {
            return;
        }
        // held, Tab walks on as far as the next text
        crate::app::press_took(cx, window, crate::app::PressTook::Walk);
        step(!ev.keystroke.modifiers.shift, None, window, cx);
        cx.stop_propagation();
    })
}

/// A handler further out took this ↩ / space (a dropdown's own keys picked a row): its release
/// mustn't click the focused control, which a key's release does (GPUI's keyboard click).
pub fn eat_key_up() {
    EAT_UP.with(|x| x.set(true))
}

/// The next (or previous) of `stops` after `at`, round the end; the first (or last) when `at` isn't
/// one of them.
pub fn pick<T: PartialEq>(stops: &[T], at: Option<&T>, forward: bool) -> Option<usize> {
    let n = stops.len();
    if n == 0 {
        return None;
    }
    Some(match at.and_then(|a| stops.iter().position(|s| s == a)) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    })
}

/// The tab stops last drawn inside `scope` (all of them without one), in tab order.
pub fn stops(scope: Option<&FocusHandle>, window: &mut Window) -> Vec<FocusHandle> {
    let all = window.tab_stops();
    match scope {
        Some(s) => all
            .into_iter()
            .filter(|h| h != s && s.contains(h, window))
            .collect(),
        None => all,
    }
}

/// Moves the focus to the next (`forward`) or previous tab stop, kept inside `scope` (a trap) if
/// given. False when there is none.
pub fn step(forward: bool, scope: Option<&FocusHandle>, window: &mut Window, cx: &mut App) -> bool {
    let stops = stops(scope, window);
    let at = window.focused(cx);
    let Some(i) = pick(&stops, at.as_ref(), forward) else {
        return false;
    };
    window.focus(&stops[i], cx);
    set_visible(true, window);
    true
}

/// Marks a control the focus goes to when the layer around it opens (Radix's `autoFocus`; the
/// primary button of a confirmation, the field of a form). Call while it renders.
pub fn autofocus(handle: &FocusHandle) {
    AUTOFOCUS.with(|a| {
        let mut a = a.borrow_mut();
        a.retain(|h| h.upgrade().is_some());
        if a.len() > 64 {
            a.clear();
        }
        a.push(handle.downgrade());
    });
}

/// The first rendered autofocus-marked control, if any. A page that lands with its one
/// action already in hand (an empty folder's "New note") is no
/// `Scope` layer, so `enter` never runs for it: the landing code asks here instead, a
/// frame on, and focuses what the render marked.
fn marked(window: &Window) -> Option<FocusHandle> {
    AUTOFOCUS.with(|a| {
        a.borrow()
            .iter()
            .filter_map(|h| h.upgrade())
            .find(|h| h.is_rendered(window))
    })
}

/// Put the keys on the first rendered autofocus-marked control; whether one was found.
pub fn focus_marked(window: &mut Window, cx: &mut App) -> bool {
    match marked(window) {
        Some(h) => {
            window.focus(&h, cx);
            true
        }
        None => false,
    }
}

/// Whether the keys sit somewhere that is neither `own` (a page's root handle) nor a
/// marked control: the user (or another surface) took the focus deliberately, so a
/// landing-focus retry must stop instead of stealing it back.
pub fn focus_elsewhere(window: &Window, cx: &App, own: &FocusHandle) -> bool {
    match window.focused(cx) {
        None => false,
        Some(f) => &f != own && marked(window).as_ref() != Some(&f),
    }
}
/// Whether an autofocus-marked control currently holds the keys (ring or not: the ring
/// follows the keyboard modality, the focus does not).
pub fn marked_focused(window: &Window) -> bool {
    marked(window).is_some_and(|h| h.is_focused(window))
}

/// Once the layer `scope` (just focused) is drawn, the focus goes to the control marked `autofocus`
/// inside it: for a layer that keeps its own handle rather than a `Scope`.
pub fn enter_later(scope: &FocusHandle, window: &mut Window) {
    let scope = scope.clone();
    window.on_next_frame(move |window, cx| {
        if scope.contains_focused(window, cx) {
            enter(&scope, false, window, cx)
        }
    });
}

/// Where the focus goes as `scope` opens: an `autofocus` control inside it, else its first tab stop
/// (`first`), else the scope itself.
fn enter(scope: &FocusHandle, first: bool, window: &mut Window, cx: &mut App) {
    let marked = AUTOFOCUS.with(|a| {
        a.borrow()
            .iter()
            .filter_map(|h| h.upgrade())
            .find(|h| h.is_rendered(window) && scope.contains(h, window))
    });
    let target = marked.or_else(|| {
        if first {
            stops(Some(scope), window).into_iter().next()
        } else {
            None
        }
    });
    if let Some(t) = target {
        window.focus(&t, cx);
    }
}

thread_local! {
    /// Open keyboard-holding layers per window (dialogs, sheets, the palette):
    /// the toaster reads it to stay clear of them.
    static OPEN_LAYERS: std::cell::RefCell<std::collections::HashMap<gpui::WindowId, usize>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// When a dialog or sheet last rendered in each window: layers without a
    /// `Scope` (the Move dialog) mark themselves here each frame they draw.
    static DIALOG_DRAWN: std::cell::RefCell<
        std::collections::HashMap<gpui::WindowId, web_time::Instant>,
    > = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Marks that a dialog or sheet is drawn in this window right now.
pub(crate) fn mark_dialog_layer(window: &Window) {
    let id = window.window_handle().window_id();
    DIALOG_DRAWN.with(|m| {
        m.borrow_mut().insert(id, crate::clock::now());
    });
}

/// True while a dialog or sheet holds this window's keyboard.
pub(crate) fn layer_open(window: &Window) -> bool {
    let id = window.window_handle().window_id();
    let scoped = OPEN_LAYERS.with(|m| m.borrow().get(&id).copied().unwrap_or(0) > 0);
    scoped
        || DIALOG_DRAWN.with(|m| {
            m.borrow()
                .get(&id)
                .is_some_and(|t| crate::clock::since(t) < std::time::Duration::from_millis(150))
        })
}

/// A layer that holds the keyboard while it is open (a dialog, a popover, a menu): `sync` it with
/// whether it is open each time the window draws. Opening, it takes the focus from whoever had it,
/// then (once drawn) gives it to the control marked `autofocus` inside, else its first control (as
/// Radix's Dialog; not with `stay`); closing, it gives the focus back, unless something else took it meanwhile (a page opened
/// by 确定). Its handle goes on the layer's container (`trap`).
pub struct Scope {
    pub handle: FocusHandle,
    prev: Option<FocusHandle>,
    open: bool,
    first: bool,
}
impl Scope {
    pub fn new(cx: &mut App) -> Self {
        Scope {
            handle: cx.focus_handle(),
            prev: None,
            open: false,
            first: true,
        }
    }
    /// Opening, the focus stays on the layer itself unless a control is marked `autofocus` (a layer
    /// whose keys are its own: ↑ ↓ through a list, typing into a search).
    pub fn stay(mut self) -> Self {
        self.first = false;
        self
    }
    pub fn sync(&mut self, open: bool, window: &mut Window, cx: &mut App) {
        if open == self.open {
            return;
        }
        self.open = open;
        OPEN_LAYERS.with(|m| {
            let mut m = m.borrow_mut();
            let entry = m.entry(window.window_handle().window_id()).or_default();
            if open {
                *entry += 1;
            } else {
                *entry = entry.saturating_sub(1);
            }
        });
        if open {
            // opened by a menu's row, it returns to what the menu borrowed the keys from
            self.prev = holder(window, cx).filter(|f| *f != self.handle);
            window.focus(&self.handle, cx);
            let (scope, first) = (self.handle.clone(), self.first);
            window.on_next_frame(move |window, cx| {
                if scope.contains_focused(window, cx) {
                    enter(&scope, first, window, cx)
                }
            });
        } else if let Some(p) = self.prev.take()
            && (self.handle.contains_focused(window, cx) || window.focused(cx).is_none())
        {
            window.focus(&p, cx);
        }
    }
}

/// A menu takes the keys and remembers whose they were: its handle is `menu`. A submenu returns
/// them to the row it came from (`from_row`); a menu, past any menu it replaces, to whoever had
/// them before. `give_back` returns them while it is still drawn, `restore` once it is gone.
pub(crate) fn borrow(
    menu: &FocusHandle,
    from_row: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<FocusHandle> {
    let back = if from_row {
        window.focused(cx)
    } else {
        holder(window, cx)
    }
    .filter(|b| b != menu);
    if let Some(back) = &back {
        took(menu, back, window);
    }
    window.focus(menu, cx);
    back
}

/// The menu closed: the keys go back to `back` if the menu still has them and `back` is still
/// drawn. Otherwise what took them keeps them (a field, a layer or a window a row opened), or the
/// focus-lost net decides.
pub(crate) fn give_back(
    menu: &FocusHandle,
    back: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    RETURN.with(|r| {
        r.borrow_mut()
            .retain(|(l, _)| l.upgrade().is_some_and(|l| &l != menu))
    });
    if let Some(back) = back
        && menu.contains_focused(window, cx)
        && back.is_rendered(window)
    {
        window.focus(back, cx);
    }
}

/// Who has the keys, looking past an open menu to whoever it borrowed them from: what a layer
/// that opens remembers, so it never returns them to a menu that has gone.
pub fn holder(window: &Window, cx: &App) -> Option<FocusHandle> {
    let mut at = window.focused(cx)?;
    RETURN.with(|r| {
        // the latest first: a submenu before the menu whose row it came from
        for (menu, back) in r.borrow().iter().rev() {
            if let (Some(menu), Some(back)) = (menu.upgrade(), back.upgrade())
                && menu.contains(&at, window)
            {
                at = back;
            }
        }
    });
    Some(at)
}

fn took(layer: &FocusHandle, back: &FocusHandle, window: &Window) {
    RETURN.with(|r| {
        let mut r = r.borrow_mut();
        // layers no longer drawn here, or whose owner is gone, have closed without needing it
        r.retain(|(l, b)| {
            b.upgrade().is_some()
                && l.upgrade().is_some_and(|l| {
                    l.is_rendered(window) || !b.upgrade().is_some_and(|b| b.is_rendered(window))
                })
        });
        r.push((layer.downgrade(), back.downgrade()));
    });
}

/// The focus fell off the window (what had it is no longer drawn: a menu closed): back to whoever
/// the latest closed layer took it from, if that is still drawn in this window. A window's root calls
/// it from `on_focus_lost`; false leaves the choice to it.
pub fn restore(window: &mut Window, cx: &mut App) -> bool {
    let back = RETURN.with(|r| {
        let mut r = r.borrow_mut();
        let i = r.iter().rposition(|(l, b)| {
            !l.upgrade().is_some_and(|l| l.is_rendered(window))
                && b.upgrade().is_some_and(|b| b.is_rendered(window))
        })?;
        let (_, b) = r.remove(i);
        b.upgrade()
    });
    match back {
        Some(b) => {
            window.focus(&b, cx);
            true
        }
        None => false,
    }
}

/// A layer's container: tracks `scope`'s handle and keeps Tab and ⇧Tab among the controls inside.
pub fn trap<E: InteractiveElement>(e: E, scope: &FocusHandle) -> E {
    let s = scope.clone();
    e.holds_blank(scope).on_key_down(move |ev, window, cx| {
        if ev.keystroke.key != "tab"
            || ev.keystroke.modifiers.platform
            || ev.keystroke.modifiers.control
            || ev.keystroke.modifiers.alt
        {
            return;
        }
        // held, Tab walks on as far as the next text
        crate::app::press_took(cx, window, crate::app::PressTook::Walk);
        step(!ev.keystroke.modifiers.shift, Some(&s), window, cx);
        cx.stop_propagation();
    })
}

/// A focusable wrapper for a clickable box that draws a control the caller's box takes the click for
/// (a `Switch`, a checkbox row): in the tab order, ↩ / space click it, the ring round it (`control`).
#[derive(IntoElement)]
pub struct Focusable {
    base: Stateful<Div>,
    r: f32,
    on: bool,
    off: bool,
    pick: Option<Pick>,
    report: bool,
}
use super::base::element;
element!(Focusable, parent);
/// `e` with the focus of a control, corners `r` for its ring.
pub fn focusable(e: Stateful<Div>, r: f32) -> Focusable {
    Focusable {
        base: e,
        r,
        on: false,
        off: false,
        pick: None,
        report: false,
    }
}
impl Focusable {
    /// Report this control's painted bounds under its focus handle for
    /// [`bounds_of`]: a scroll container scrolls the focused control into view.
    pub fn report_bounds(mut self) -> Self {
        self.report = true;
        self
    }
    /// The picked one of a `Roving` group (a radio that is on): its tab stop.
    pub fn picked(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    /// Out of the tab order and the arrows' way (its click is the caller's to leave off).
    pub fn disabled(mut self, off: bool) -> Self {
        self.off = off;
        self
    }
    /// Its click, which the arrow keys also run when they land on it in a group that picks.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let f: Pick = std::rc::Rc::new(f);
        let g = f.clone();
        self.base = self.base.on_click(move |ev, window, cx| g(ev, window, cx));
        self.pick = Some(f);
        self
    }
}
impl RenderOnce for Focusable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        member(
            self.base,
            self.r,
            self.on,
            self.off,
            self.pick,
            self.report,
            window,
            cx,
        )
    }
}

/// What a member's click does, for a group that picks as the focus moves (`Roving::picks`).
pub type Pick = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
struct Member {
    handle: FocusHandle,
    on: bool,
    off: bool,
    pick: Option<Pick>,
}
#[derive(Default)]
struct Members {
    now: Vec<Member>,
    picks: bool,
    had_on: bool,
    had_focus: bool,
}
type Group = std::rc::Rc<RefCell<Members>>;

/// A group with one tab stop that the arrow keys move through (Radix's roving focus, as in
/// `RadioGroup`, `ToggleGroup` and `Tabs`): Tab reaches its picked member (else the first), ← → ↑ ↓
/// go to the previous or next member that isn't disabled, round the end, Home and End to the first
/// and last. With `picks` the member the keys land on is picked as well (Tabs' and RadioGroup's
/// automatic activation); without, ↩ / space pick (ToggleGroup). Its members are the controls
/// inside (`member`: a `Segment`, a `Focusable`).
pub struct Roving {
    id: ElementId,
    child: AnyElement,
    picks: bool,
}
impl Roving {
    pub fn new(id: impl Into<ElementId>, child: impl IntoElement) -> Self {
        Roving {
            id: id.into(),
            child: child.into_any_element(),
            picks: false,
        }
    }
    pub fn picks(mut self) -> Self {
        self.picks = true;
        self
    }
}
impl Element for Roving {
    type RequestLayoutState = ();
    type PrepaintState = ();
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
        let g: Group = window.with_element_state(id.unwrap(), |s: Option<Group>, _| {
            let g = s.unwrap_or_default();
            (g.clone(), g)
        });
        {
            let mut m = g.borrow_mut();
            m.had_on = m.now.iter().any(|x| x.on && !x.off);
            m.had_focus = m.now.iter().any(|x| x.handle.is_focused(window));
            m.picks = self.picks;
            m.now.clear();
        }
        let prev = GROUP.with(|c| c.replace(Some(g)));
        let l = self.child.request_layout(window, cx);
        GROUP.with(|c| *c.borrow_mut() = prev);
        (l, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx)
    }
}

/// The member a key moves to from `at` (`next_row`'s rules: `step` 1, -1, `i32::MIN`, `i32::MAX`).
fn rove(key: &str) -> Option<i32> {
    Some(match key {
        "right" | "down" => 1,
        "left" | "up" => -1,
        "home" => i32::MIN,
        "end" => i32::MAX,
        _ => return None,
    })
}

/// A control's focus (`control`), or inside a `Roving` group one of its members: a tab stop only
/// when picked (`on`; else the group's first, unless another member has the keys), the arrows
/// moving on. `pick` is its click, for a group that picks as the keys move.
pub fn member(
    mut e: Stateful<Div>,
    r: f32,
    on: bool,
    off: bool,
    pick: Option<Pick>,
    report: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let Some(group) = GROUP.with(|c| c.borrow().clone()) else {
        return if off {
            e
        } else {
            control(e, r, false, false, report, window, cx)
        };
    };
    let Some(id) = e.interactivity().element_id.clone() else {
        return e;
    };
    let h = handle(&id, window, cx);
    let at = {
        let mut g = group.borrow_mut();
        g.now.push(Member {
            handle: h.clone(),
            on,
            off,
            pick,
        });
        g.now.len() - 1
    };
    // the stop: this one when picked; from the last frame's members, the first when none is (a
    // member with the keys keeps them, so Tab out and back returns to it)
    let stop = !off && {
        let g = group.borrow();
        let focused = h.is_focused(window);
        if g.had_focus {
            focused
        } else {
            on || (at == 0 && !g.had_on)
        }
    };
    let h = h.tab_stop(stop);
    // a disabled segment answers nothing, and still takes the presses that are meant for it
    let e = touch_target(e);
    if off {
        return e;
    }
    let shown = visible() && h.is_focused(window);
    let g2 = group.clone();
    let mut e =
        e.holds(&h)
            .key_context("Button")
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                if k.modifiers.modified() {
                    return;
                }
                let Some(step) = rove(k.key.as_str()) else {
                    return;
                };
                let g = g2.borrow();
                let on: Vec<bool> = g.now.iter().map(|m| !m.off).collect();
                let at = g.now.iter().position(|m| m.handle.is_focused(window));
                let Some(to) = super::menu::next_row(&on, at, step) else {
                    return;
                };
                // held, the arrows keep moving
                crate::app::press_list_key(cx, window, &k.key);
                let m = &g.now[to];
                window.focus(&m.handle, cx);
                show(window);
                if g.picks
                    && let Some(p) = &m.pick
                {
                    let ev = ClickEvent::Keyboard(KeyboardClickEvent {
                        button: KeyboardButton::Enter,
                        bounds: Bounds::default(),
                    });
                    p(&ev, window, cx);
                }
                cx.stop_propagation();
            });
    if report {
        let positioned = e.style().position.is_some();
        e = e
            .when(!positioned, |d| d.relative())
            .child(bounds_reporter(h.clone()));
    }
    if !shown {
        return e;
    }
    let positioned = e.style().position.is_some();
    let ring = own_ring(&mut e, r);
    e.when(!positioned, |d| d.relative()).child(ring)
}

#[cfg(test)]
mod tests {
    #[test]
    fn typing_is_a_field_or_the_editor() {
        use gpui::KeyContext;
        let ctx = |s: &str| KeyContext::parse(s).unwrap();
        assert!(super::typing_in(&[ctx("Workspace"), ctx("TextField")]));
        assert!(super::typing_in(&[ctx("Workspace"), ctx("Editor")]));
        assert!(super::typing_in(&[ctx("Editor vim")]));
        assert!(!super::typing_in(&[ctx("Workspace"), ctx("PageItems")]));
        assert!(!super::typing_in(&[ctx("EditorRO")]));
    }

    use super::pick;

    #[test]
    fn tab_wraps_round() {
        let s = ["a", "b", "c"];
        assert_eq!(pick(&s, Some(&"a"), true), Some(1));
        assert_eq!(
            pick(&s, Some(&"c"), true),
            Some(0),
            "past the last: the first"
        );
        assert_eq!(
            pick(&s, Some(&"a"), false),
            Some(2),
            "before the first: the last"
        );
        assert_eq!(pick(&s, Some(&"b"), false), Some(0));
    }

    #[test]
    fn from_outside_the_first_or_last() {
        let s = ["a", "b", "c"];
        assert_eq!(pick(&s, None, true), Some(0));
        assert_eq!(
            pick(&s, Some(&"z"), true),
            Some(0),
            "the trap's own container: its first control"
        );
        assert_eq!(pick(&s, Some(&"z"), false), Some(2));
        assert_eq!(pick::<&str>(&[], None, true), None);
        assert_eq!(pick(&["a"], Some(&"a"), true), Some(0), "one stop keeps it");
    }
}
