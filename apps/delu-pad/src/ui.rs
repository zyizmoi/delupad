//! Small shared UI pieces: icons, tooltips, popover shells.

use crate::theme::{self, Theme, craft};
use crate::time::{civil, days_from_civil};
use gpui::{prelude::FluentBuilder, *};
use std::cell::RefCell;
use std::rc::Rc;

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A toast's tone (`design::toast`).
pub use crate::design::ToastTone as ToastKind;

/// Hairline under a list header and between rows (black 4.5%).
pub fn list_line() -> Hsla {
    theme::ca(craft::N1000, 0.045)
}

/// The calm list hover: a rounded fill that hides the row's own hairline
/// at once (the one below follows `FolderPage::list_hover`, see [`row_line`]).
pub fn row_hover(s: StyleRefinement) -> StyleRefinement {
    s.bg(Theme::fill_hover())
        .border_color(transparent_black())
        .rounded(px(ROW_RADIUS))
}

/// A list hairline (the header's foot, or the line above a row), hidden
/// when a row it touches is lit (hovered, or holding its menu): a lit
/// row's rounded fill would otherwise leave the line's ends at its corners.
pub fn row_line(touches_lit: bool) -> Hsla {
    if touches_lit {
        transparent_black()
    } else {
        list_line()
    }
}

/// A busy mark for a button: three short bars rising and falling in turn,
/// for `t` seconds since it started. The caller asks for frames while it shows.
pub fn spinner(t: f32, color: Hsla) -> Div {
    let mut bars = div().h(px(14.)).flex().items_center().gap(px(3.));
    for i in 0..3 {
        let w = 0.5 + 0.5 * (std::f32::consts::TAU * (t * 1.25 - i as f32 * 0.18)).sin();
        bars = bars.child(
            div()
                .w(px(3.))
                .h(px(5. + 9. * w))
                .rounded(px(1.5))
                .bg(color.opacity(0.55 + 0.45 * w)),
        );
    }
    bars
}

/// A list row's corners under the pointer (a folder's page, 回收站).
pub const ROW_RADIUS: f32 = 6.;

/// Tooltip bubble: shadcn's tooltip (`tip_bg`) with an arrow.
pub struct Tooltip {
    /// One or more lines.
    label: SharedString,
    /// Window bounds of the trigger, when it was registered through [`TipExt::tip`].
    anchor: Option<Bounds<Pixels>>,
    /// Where GPUI anchors the tooltip root (mouse + 1 at show time).
    origin: Point<Pixels>,
    side: TipSide,
}

thread_local! {
    /// The trigger last pressed (its bounds), whose tooltip stays hidden until the pointer leaves it.
    static TIP_PRESSED: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
}

/// Preferred side: chrome shows tooltips below, document controls above,
/// menu items to the right. Flipped when there is no room.
#[derive(Clone, Copy, PartialEq)]
pub enum TipSide {
    Below,
    Above,
    Right,
}

/// Radix's offset with shadcn's 10pt arrow (`size-2.5`, sticking out 5).
const TIP_GAP: f32 = 10.;
const TIP_ARROW: f32 = 5.;
const TIP_PAD: f32 = 2. * crate::design::G.tip_py;
const TIP_LINE: f32 = 16.;
/// shadcn's tooltip: `foreground` under `background` text (inverted in the dark), `rounded-md`,
/// px-3 py-1.5, text-xs.
fn tip_bg() -> Hsla {
    crate::design::color::foreground()
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.anchor.is_some() && TIP_PRESSED.get() == self.anchor {
            return div().into_any_element();
        }
        let lines: Vec<SharedString> = self
            .label
            .split('\n')
            .map(|l| SharedString::from(l.to_string()))
            .collect();
        let g = crate::design::geo();
        let bubble = div()
            .px(px(g.tip_px))
            .py(px(g.tip_py))
            .rounded(px(g.tip_r))
            .bg(tip_bg())
            .text_color(crate::design::color::background())
            .text_size(px(g.text_xs))
            .line_height(px(TIP_LINE))
            .font_family(theme::ui_family())
            .whitespace_nowrap()
            .flex()
            .flex_col()
            .children(lines.iter().map(|l| ui_text(l.clone())));
        let Some(anchor) = self.anchor else {
            return div()
                .pl(px(8.))
                .pt(px(10.))
                .child(bubble)
                .into_any_element();
        };
        // 10px from the trigger with an arrow pointing at it, on the preferred
        // side unless it doesn't fit, and kept inside the window.
        let mut style = window.text_style();
        style.font_family = theme::ui_family().into();
        let text_w = lines
            .iter()
            .map(|l| {
                let runs = ui_text(l.clone()).runs(&style);
                window
                    .text_system()
                    .shape_line(l.clone(), px(12.), &runs, None)
                    .width
            })
            .fold(px(0.), |a, b| a.max(b));
        let w = text_w + px(2. * g.tip_px);
        let h = px(TIP_PAD + TIP_LINE * lines.len() as f32);
        let vp = crate::window_frame::content(window);
        let gap = px(TIP_GAP);
        let s = px(TIP_ARROW);
        // (bubble origin, arrow base centre, arrow direction)
        let (x, y, arrow): (Pixels, Pixels, Box<dyn Fn(&mut PathBuilder)>) = if self.side
            == TipSide::Right
            && (anchor.right() + gap + w <= vp.right() || anchor.left() - gap - w < vp.left())
        {
            let x = anchor.right() + gap;
            let cy = anchor.center().y;
            let y = (cy - h / 2.).min(vp.bottom() - h).max(vp.top());
            let tip_y = cy.max(y + px(10.)).min(y + h - px(10.));
            (
                x,
                y,
                Box::new(move |p: &mut PathBuilder| {
                    p.move_to(point(x, tip_y - s));
                    p.line_to(point(x - s * 0.88, tip_y - px(0.8)));
                    p.line_to(point(x - s * 0.88, tip_y + px(0.8)));
                    p.line_to(point(x, tip_y + s));
                }),
            )
        } else if self.side == TipSide::Right {
            let x = anchor.left() - gap - w;
            let cy = anchor.center().y;
            let y = (cy - h / 2.).min(vp.bottom() - h).max(vp.top());
            let tip_y = cy.max(y + px(10.)).min(y + h - px(10.));
            let bx = x + w;
            (
                x,
                y,
                Box::new(move |p: &mut PathBuilder| {
                    p.move_to(point(bx, tip_y - s));
                    p.line_to(point(bx + s * 0.88, tip_y - px(0.8)));
                    p.line_to(point(bx + s * 0.88, tip_y + px(0.8)));
                    p.line_to(point(bx, tip_y + s));
                }),
            )
        } else {
            let cx = anchor.center().x;
            let x = (cx - w / 2.).min(vp.right() - w).max(vp.left());
            let fits_below = anchor.bottom() + gap + h <= vp.bottom();
            let fits_above = anchor.top() - gap - h >= vp.top();
            let below = if self.side == TipSide::Above {
                !fits_above
            } else {
                fits_below
            };
            let y = if below {
                anchor.bottom() + gap
            } else {
                anchor.top() - gap - h
            };
            let tip_x = cx.max(x + px(10.)).min(x + w - px(10.));
            let (base, apex) = if below {
                (y, y - s)
            } else {
                (y + h, y + h + s)
            };
            (
                x,
                y,
                Box::new(move |p: &mut PathBuilder| {
                    p.move_to(point(tip_x - s, base));
                    p.line_to(point(tip_x - px(0.8), apex + (base - apex) * 0.12));
                    p.line_to(point(tip_x + px(0.8), apex + (base - apex) * 0.12));
                    p.line_to(point(tip_x + s, base));
                }),
            )
        };
        let o = self.origin;
        let arrow = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let mut p = PathBuilder::fill();
                arrow(&mut p);
                p.close();
                if let Ok(path) = p.build() {
                    window.paint_path(path, tip_bg());
                }
            },
        )
        .absolute()
        .size(px(1.));
        div()
            .size(px(1.))
            .child(div().absolute().left(x - o.x).top(y - o.y).child(bubble))
            .child(arrow)
            .into_any_element()
    }
}

/// Tooltip anchored on the element rather than the mouse.
pub trait TipExt: Sized {
    /// Window chrome: below, shortcut in full-width parens ("展开面板（⌘ + ⌥ + B）").
    fn tip(self, text: &str, keys: Option<&str>) -> Self {
        let text = crate::settings::label(text);
        let label = match keys {
            Some(k) => format!("{text} ({k})"),
            None => text.to_string(),
        };
        self.tip_label(label, TipSide::Below).named(&text)
    }
    /// Document controls: above, in the editor's shortcut format
    /// ("粗体 (⌘ + B)"), optionally with a "Markdown: …" second line.
    fn tip_above(self, text: &str, keys: Option<&str>) -> Self {
        self.tip_label(doc_tip(text, keys, None), TipSide::Above)
            .named(crate::settings::text(text))
    }
    fn tip_md(self, text: &str, keys: Option<&str>, md: Option<&str>) -> Self {
        self.tip_label(doc_tip(text, keys, md), TipSide::Above)
            .named(crate::settings::text(text))
    }
    /// Menu items: to the right.
    fn tip_right(self, text: &str, keys: Option<&str>) -> Self {
        self.tip_label(doc_tip(text, keys, None), TipSide::Right)
            .named(crate::settings::text(text))
    }
    fn tip_label(self, label: String, side: TipSide) -> Self;
    /// What a screen reader calls the control when it shows no text of its own: the tooltip
    /// without its shortcut.
    fn named(self, name: &str) -> Self;
}

/// Window chrome above the page's top line works like a native title bar: it drags the window and
/// takes the title bar's double click. Controls on it opt out with `no_drag`, so only its empty
/// parts do either.
///
/// A second press of a double click counts for the bar only if the first one was on the bar too: a
/// first press that opened a page must not zoom the window with its second.
///
/// Windows has its caption area. The Mac acts on the press, and the system's setting says what a
/// double press does. Linux follows Zed
/// (`zed:crates/platform_title_bar/src/platform_title_bar.rs`, `render`): the move starts once the
/// pointer moves with the button down, so a click stays a click (on Wayland an early move request
/// can swallow the second one), a double click maximises and a right click opens the window menu.
pub trait TitleBarExt: InteractiveElement + Sized {
    fn title_bar(self) -> Self {
        // Keep the workspace's focus handler from preventing the native caption action.
        if cfg!(target_os = "windows") {
            return self.occlude().window_control_area(WindowControlArea::Drag);
        }
        if linux_title_bar() {
            return linux_title_bar_presses(self.window_control_area(WindowControlArea::Drag));
        }
        first_press_on_bar(self).on_mouse_down(MouseButton::Left, |ev, window, _| {
            match ev.click_count {
                1 => title_bar_act(window, TitleBarAct::Move),
                2 if FIRST_PRESS_ON_BAR.get() => title_bar_act(window, TitleBarAct::DoubleClick),
                _ => {}
            }
        })
    }
    fn no_drag(self) -> Self {
        let element = if cfg!(target_os = "windows") {
            self.occlude()
        } else {
            self.no_drag_on_linux()
        };
        element.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
    /// [`Self::no_drag`] on Linux alone, for a control the other platforms' bars are left as they
    /// are under. Call it before the element's own press handlers, which then still run.
    fn no_drag_on_linux(self) -> Self {
        if !linux_title_bar() {
            return self;
        }
        self.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
    }
}

impl<E: InteractiveElement> TitleBarExt for E {}

thread_local! {
    /// Linux: the bar holds a left press that has neither moved (a window move) nor lifted (a
    /// click). One for every strip, as there is one pointer.
    static TITLE_BAR_PRESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the click sequence's first press was on a bar's own ground.
    static FIRST_PRESS_ON_BAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Records whether a click sequence starts on `bar`. Any first press clears the record on its way
/// down (the capture pass, before any handler), and only one that reaches the bar sets it: a
/// control that keeps its press leaves it cleared.
fn first_press_on_bar<E: InteractiveElement>(bar: E) -> E {
    let clear = |ev: &MouseDownEvent| {
        if ev.click_count <= 1 {
            FIRST_PRESS_ON_BAR.set(false);
        }
    };
    bar.capture_any_mouse_down(move |ev, _, _| clear(ev))
        .on_mouse_down_out(move |ev, _, _| clear(ev))
        .on_mouse_down(MouseButton::Left, |ev, _, _| {
            if ev.click_count == 1 {
                FIRST_PRESS_ON_BAR.set(true);
            }
        })
}

/// The Linux title bar's presses, as Zed's (see [`TitleBarExt`]).
fn linux_title_bar_presses<E: InteractiveElement>(bar: E) -> E {
    first_press_on_bar(bar)
        .on_mouse_down_out(|_, _, _| TITLE_BAR_PRESS.set(false))
        .on_mouse_down(MouseButton::Left, |_, _, _| TITLE_BAR_PRESS.set(true))
        .on_mouse_move(|ev, window, _| {
            // A move with the button up ends a press whose release landed elsewhere.
            if TITLE_BAR_PRESS.replace(false) && ev.dragging() {
                title_bar_act(window, TitleBarAct::Move);
            }
        })
        .on_mouse_up(MouseButton::Left, |ev, window, _| {
            if TITLE_BAR_PRESS.replace(false)
                && ev.click_count == 2
                && FIRST_PRESS_ON_BAR.get()
                && linux_maximizes(window.window_controls(), window.is_resizable())
            {
                title_bar_act(window, TitleBarAct::Maximize);
            }
        })
        .on_mouse_down(MouseButton::Right, |ev, window, cx| {
            if linux_window_menu(
                window.window_decorations(),
                window.window_controls(),
                window.is_fullscreen(),
            ) {
                title_bar_act(window, TitleBarAct::Menu(ev.position));
                // The caption strip lies over the header's strip: ask once.
                cx.stop_propagation();
            }
        })
}

/// A double click on the bar maximises where the compositor can and the window can be resized.
pub(crate) fn linux_maximizes(controls: WindowControls, resizable: bool) -> bool {
    controls.maximize && resizable
}

/// A right click on the bar opens the window menu where the compositor offers one and the app draws
/// its own frame (a compositor's frame has its own), outside full screen.
pub(crate) fn linux_window_menu(
    decorations: Decorations,
    controls: WindowControls,
    fullscreen: bool,
) -> bool {
    matches!(decorations, Decorations::Client { .. }) && controls.window_menu && !fullscreen
}

/// Whether the bar takes Linux's rules: a Linux build, or a test that asks.
fn linux_title_bar() -> bool {
    #[cfg(test)]
    if let Some(forced) = TEST_LINUX_TITLE_BAR.get() {
        return forced;
    }
    cfg!(target_os = "linux")
}

#[cfg(test)]
thread_local! {
    static TEST_LINUX_TITLE_BAR: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Tests: the bar takes Linux's rules or not, whatever the host (`None` reads the platform).
#[cfg(test)]
pub(crate) fn set_linux_title_bar_for_test(on: Option<bool>) {
    TEST_LINUX_TITLE_BAR.set(on);
}

/// What the bar asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TitleBarAct {
    /// Start the system's window move.
    Move,
    /// The Mac's title bar double click, as the system's setting has it.
    DoubleClick,
    /// Linux: maximise, or restore.
    Maximize,
    /// Linux: the system's window menu, at this point of the window.
    #[cfg_attr(target_family = "wasm", allow(dead_code, reason = "no window to ask"))]
    Menu(Point<Pixels>),
}

// The web has no window to move.
#[cfg(all(not(test), target_arch = "wasm32"))]
fn title_bar_act(_: &mut Window, _: TitleBarAct) {}

#[cfg(all(not(test), not(target_arch = "wasm32")))]
fn title_bar_act(window: &mut Window, act: TitleBarAct) {
    match act {
        TitleBarAct::Move => window.start_window_move(),
        TitleBarAct::DoubleClick => window.titlebar_double_click(),
        TitleBarAct::Maximize => window.zoom_window(),
        TitleBarAct::Menu(at) => window.show_window_menu(at),
    }
}

// The test platform cannot move a window: tests read what the strip asked for instead.
#[cfg(test)]
thread_local! {
    pub(crate) static TITLE_BAR_ACTS: std::cell::RefCell<Vec<TitleBarAct>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(test)]
fn title_bar_act(_: &mut Window, act: TitleBarAct) {
    TITLE_BAR_ACTS.with(|a| a.borrow_mut().push(act));
}

/// Which caption buttons (minimise, maximise, close) the app draws itself, on which side and in
/// what order. [`caption_buttons_for`] is the one owner of the answer; the strips, the header's
/// insets and the focus bar read it from [`caption_buttons`].
pub(crate) use gpui::WindowButtonLayout as CaptionButtons;

/// The compositor or the system draws the frame: the app draws nothing.
pub(crate) const NO_CAPTION_BUTTONS: CaptionButtons = CaptionButtons {
    left: [None; MAX_BUTTONS_PER_SIDE],
    right: [None; MAX_BUTTONS_PER_SIDE],
};
/// All three at the right: Windows' native caption areas, and Linux when the system names no layout.
pub(crate) const ALL_CAPTION_BUTTONS: CaptionButtons = CaptionButtons {
    left: [None; MAX_BUTTONS_PER_SIDE],
    right: [
        Some(WindowButton::Minimize),
        Some(WindowButton::Maximize),
        Some(WindowButton::Close),
    ],
};

/// How many buttons one side draws.
pub(crate) fn caption_count(side: &[Option<WindowButton>]) -> usize {
    side.iter().flatten().count()
}

/// The room a strip of `count` buttons takes at the header's edge: its divider and a slot per
/// button; none when no button is drawn.
pub(crate) fn caption_strip_width(count: usize) -> f32 {
    match count {
        0 => 0.,
        n => CAPTION_DIVIDER_W + CAPTION_SLOT_W * n as f32,
    }
}

/// A button's slot: the ghost button (`HEADER_ACTIONS_H`) and 7 px of margin each side.
const CAPTION_SLOT_W: f32 = crate::app::HEADER_ACTIONS_H + 14.;
/// The divider before the buttons: 12 px, the hairline, 12 px.
const CAPTION_DIVIDER_W: f32 = 25.;

/// Which buttons to draw on Linux, from what the platform reports (Zed's title bar reads the same
/// values: `crates/platform_title_bar/src/platform_title_bar.rs`, `effective_button_layout` and
/// `render`). None when the compositor draws the frame (`Decorations::Server`) or the window is full
/// screen. Else the side, set and order of the system's `button-layout` (GNOME's default is close
/// alone), less what the compositor says it cannot do (`xdg_toplevel.wm_capabilities`: minimise,
/// maximise; no capability list withholds close).
pub(crate) fn linux_caption_buttons(
    decorations: Decorations,
    controls: WindowControls,
    fullscreen: bool,
    layout: Option<CaptionButtons>,
) -> CaptionButtons {
    if matches!(decorations, Decorations::Server) || fullscreen {
        return NO_CAPTION_BUTTONS;
    }
    let layout = layout.unwrap_or(ALL_CAPTION_BUTTONS);
    let handled = |side: [Option<WindowButton>; MAX_BUTTONS_PER_SIDE]| {
        side.map(|button| {
            button.filter(|button| match button {
                WindowButton::Minimize => controls.minimize,
                WindowButton::Maximize => controls.maximize,
                WindowButton::Close => true,
            })
        })
    };
    CaptionButtons {
        left: handled(layout.left),
        right: handled(layout.right),
    }
}

/// What to ask the compositor for when a window opens. On Wayland the app asks for a
/// compositor-drawn frame through xdg-decoration and takes the compositor's answer: a tiling
/// compositor or KDE decorates (no buttons of ours), GNOME answers client-side (we draw, per
/// its capabilities), and with no xdg-decoration at all GPUI falls back to client-side. On X11
/// there is no such conversation, so the app keeps drawing its own frame, as before.
pub(crate) fn requested_decorations() -> Option<WindowDecorations> {
    #[cfg(target_os = "linux")]
    {
        Some(if gpui::guess_compositor() == "Wayland" {
            WindowDecorations::Server
        } else {
            WindowDecorations::Client
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The one decision, for this window.
fn caption_buttons_for(window: &Window, cx: &App) -> CaptionButtons {
    #[cfg(test)]
    if let Some(forced) = TEST_CAPTION_BUTTONS.with(std::cell::Cell::get) {
        return forced;
    }
    if cfg!(target_os = "windows") {
        ALL_CAPTION_BUTTONS
    } else if cfg!(target_os = "linux") {
        linux_caption_buttons(
            window.window_decorations(),
            window.window_controls(),
            window.is_fullscreen(),
            cx.button_layout(),
        )
    } else {
        NO_CAPTION_BUTTONS
    }
}

thread_local! {
    static CAPTION_BUTTONS: std::cell::Cell<CaptionButtons> = const {
        std::cell::Cell::new(if cfg!(target_os = "windows") {
            ALL_CAPTION_BUTTONS
        } else {
            NO_CAPTION_BUTTONS
        })
    };
}

#[cfg(test)]
thread_local! {
    static TEST_CAPTION_BUTTONS: std::cell::Cell<Option<CaptionButtons>> = const { std::cell::Cell::new(None) };
}

/// Tests and pictures: draw these buttons whatever the platform says (`None` reads the platform).
#[cfg(test)]
pub(crate) fn set_caption_buttons_for_test(buttons: Option<CaptionButtons>) {
    TEST_CAPTION_BUTTONS.with(|b| b.set(buttons));
}

/// Reads the platform for this window at the start of a frame, before any bar measures the room
/// it leaves. True when the answer changed (the compositor's reply to the decoration request
/// arrives after the window opens), so the caller draws again.
pub(crate) fn sync_caption_buttons(window: &Window, cx: &App) -> bool {
    let now = caption_buttons_for(window, cx);
    CAPTION_BUTTONS.with(|c| c.replace(now)) != now
}

/// The buttons this frame draws.
pub(crate) fn caption_buttons() -> CaptionButtons {
    CAPTION_BUTTONS.with(std::cell::Cell::get)
}

/// The header's right padding: clear of the caption buttons there, or the small edge gap when
/// none are drawn. (The left side's room is `design::chrome`'s.)
pub(crate) fn header_right_inset() -> f32 {
    let strip = caption_strip_width(caption_count(&caption_buttons().right));
    if strip > 0. {
        strip
    } else {
        (crate::app::HEADER_H - crate::app::HEADER_ACTIONS_H) / 2.
    }
}

/// The window's own caption strips, one for each side that draws a button.
pub(crate) fn window_controls(window: &Window) -> impl Iterator<Item = Div> + use<> {
    let CaptionButtons { left, right } = caption_buttons();
    let maximized = window.is_maximized();
    [
        caption_strip(&left, true, maximized),
        caption_strip(&right, false, maximized),
    ]
    .into_iter()
    .flatten()
}

fn caption_strip(side: &[Option<WindowButton>], left: bool, maximized: bool) -> Option<Div> {
    if caption_count(side) == 0 {
        return None;
    }
    // The header's ghost buttons' ink and fills (`ui::header_icon`), so the caption buttons match
    // the search / new / more beside them in either look.
    let (hover, pressed) = crate::design::toolbar::ghost_fills(false);
    let ink = crate::design::color::foreground();
    // Windows must receive mouse-down to arm its native caption buttons.
    let button = |id: &'static str, area: WindowControlArea, label: &'static str| {
        div()
            .id(id)
            .debug_selector(|| id.into())
            .size(px(crate::app::HEADER_ACTIONS_H))
            .mx(px(7.))
            .rounded(px(8.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_default()
            .occlude()
            .when(cfg!(target_os = "windows"), |d| d.window_control_area(area))
            // Linux, the one other platform that draws them (and any host's tests).
            .when(!cfg!(target_os = "windows"), |d| {
                d.no_drag().on_click(move |_, window, cx| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    // The window closes, whatever view it shows: not ⌘W, which leaves
                    // Settings, the Graph or Trash first.
                    WindowControlArea::Close => {
                        if let Some(Some(root)) = window.root::<crate::app::Workspace>()
                            && root.update(cx, |w, cx| w.may_close(cx))
                        {
                            window.remove_window();
                        }
                    }
                    WindowControlArea::Drag => {}
                })
            })
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .tip(label, None)
    };
    let buttons = side.iter().flatten().map(|b| match b {
        WindowButton::Minimize => button(
            "window-minimize",
            WindowControlArea::Min,
            crate::settings::tr("最小化", "Minimize"),
        )
        .child(icon("minus", 18., ink)),
        WindowButton::Maximize => button(
            "window-maximize",
            WindowControlArea::Max,
            if maximized {
                crate::settings::tr("还原", "Restore")
            } else {
                crate::settings::tr("最大化", "Maximize")
            },
        )
        .child(icon(if maximized { "copy" } else { "expand" }, 18., ink)),
        WindowButton::Close => button(
            "window-close",
            WindowControlArea::Close,
            crate::settings::tr("关闭", "Close"),
        )
        .child(icon("x", 18., ink)),
    });
    // The hairline between the buttons and the header's own, on the strip's inner side.
    let divider = || {
        div()
            .mx(px(12.))
            .w(px(1.))
            .h(px(18.))
            .bg(Theme::line_divider())
    };
    // Native hit-test areas preserve Snap Layouts and the normal WM_CLOSE save guard.
    Some(
        div()
            .debug_selector(move || {
                if left {
                    "window-controls-left".into()
                } else {
                    "window-controls".into()
                }
            })
            .absolute()
            .top_0()
            .map(|d| if left { d.left_0() } else { d.right_0() })
            .h(px(crate::app::HEADER_H))
            .flex()
            .items_center()
            .title_bar()
            .when(!left, |d| d.child(divider()))
            .children(buttons)
            .when(left, |d| d.child(divider())),
    )
}

/// "名称 (键 + 键)" plus an optional "Markdown: …" line.
pub fn doc_tip(text: &str, keys: Option<&str>, md: Option<&str>) -> String {
    let text = crate::settings::text(text);
    let mut s = match keys {
        Some(k) => format!("{text} ({k})"),
        None => text.to_string(),
    };
    if let Some(m) = md {
        s.push_str("\nMarkdown: ");
        s.push_str(crate::settings::text(m));
    }
    s
}

impl TipExt for Stateful<Div> {
    fn named(self, name: &str) -> Self {
        self.a11y_name_fallback(name.to_string())
    }
    fn tip_label(self, label: String, side: TipSide) -> Self {
        let bounds = Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>));
        let record = bounds.clone();
        let label = SharedString::from(label);
        // Radix closes a trigger's tooltip on pointerdown and keeps it closed until the pointer
        // leaves, so a menu opened by the press isn't covered by it. GPUI only drops it on the
        // press and shows it again on the next move: `TIP_PRESSED` holds it back until the pointer
        // is out. The element is rebuilt every frame, so the press is kept by the trigger's bounds.
        let press = bounds.clone();
        self.named(&label)
            .child(
                canvas(
                    move |b, window, _| {
                        record.set(Some(b));
                        if TIP_PRESSED.get() == Some(b) && !b.contains(&window.mouse_position()) {
                            TIP_PRESSED.set(None);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .capture_any_mouse_down(move |_, _, _| TIP_PRESSED.set(press.get()))
            // shadcn's TooltipProvider: `delayDuration = 0`
            .tooltip_show_delay(std::time::Duration::ZERO)
            .tooltip(move |window, cx| {
                let origin = window.mouse_position() + point(px(1.), px(1.));
                let (label, anchor) = (label.clone(), bounds.get());
                cx.new(|_| Tooltip {
                    label,
                    anchor,
                    origin,
                    side,
                })
                .into()
            })
    }
}

/// Human-friendly modification time ("今天 14:03", "昨天", "10月3日").
pub fn format_time(secs: u64) -> String {
    let now = crate::time::now();
    let (y, mo, d, h, mi) = civil(secs);
    let (ny, nmo, nd, _, _) = civil(now);
    let (yy, ymo, yd, _, _) = civil(now.saturating_sub(86_400));
    if (y, mo, d) == (ny, nmo, nd) {
        crate::localized_format!("今天 {h:02}:{mi:02}", "Today {h:02}:{mi:02}")
    } else if (y, mo, d) == (yy, ymo, yd) {
        crate::localized_format!("昨天 {h:02}:{mi:02}", "Yesterday {h:02}:{mi:02}")
    } else if y == ny {
        crate::localized_format!("{mo}月{d}日", "{mo:02}-{d:02}")
    } else {
        crate::localized_format!("{y}年{mo}月{d}日", "{y}-{mo:02}-{d:02}")
    }
}

/// Header status time ("刚刚", "5 分钟前", then like `format_time`).
pub fn format_ago(secs: u64) -> String {
    let ago = crate::time::now().saturating_sub(secs);
    if ago < 60 {
        crate::settings::text("刚刚").into()
    } else if ago < 3600 {
        crate::localized_format!("{} 分钟前", "{} min ago", ago / 60)
    } else {
        format_time(secs)
    }
}

/// Full date ("2025年12月2日"), as in 文档信息.
pub fn format_date(secs: u64) -> String {
    let (y, mo, d, _, _) = civil(secs);
    crate::localized_format!("{y}年{mo}月{d}日", "{y}-{mo:02}-{d:02}")
}

/// Relative time for 文档信息 ("几秒前", "3 分钟前", "2 小时前", then the date).
pub fn format_relative(secs: u64) -> String {
    let ago = crate::time::now().saturating_sub(secs);
    match ago {
        0..60 => crate::settings::text("几秒前").into(),
        60..3600 => crate::localized_format!("{} 分钟前", "{} min ago", ago / 60),
        3600..86_400 => crate::localized_count!(
            ago / 3600,
            "{} 小时前",
            "{} hour ago",
            "{} hours ago",
            ago / 3600
        ),
        _ => format_date(secs),
    }
}

/// The one short-date ladder for note lists, headers, the palette and phone rows
/// (DESIGN.md §2: "2 min ago", "yesterday", "3 days ago", "14 Mar", "Dec 2026").
/// No clock times and no numeric month-day strings. Both times are inputs: this
/// function never reads the clock and is deterministic for a given local offset.
pub(crate) fn when_at(now: u64, then: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    if then == 0 || then > now {
        return String::new();
    }
    let age = now - then;
    if age < 60 {
        return "just now".into();
    }
    if age < 3600 {
        return format!("{} min ago", age / 60);
    }
    let (ny, nm, nd, _, _) = civil(now);
    let (ty, tm, td, _, _) = civil(then);
    let days = days_from_civil(ny, nm, nd) - days_from_civil(ty, tm, td);
    let month = MONTHS
        .get(tm.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("");
    match days {
        0 => format!("{} h ago", age / 3600),
        1 => "yesterday".into(),
        2..=6 => format!("{days} days ago"),
        _ if ty == ny => format!("{td} {month}"),
        _ => format!("{month} {ty}"),
    }
}

/// [`when_at`] with the process's clock, for callers that only hold a timestamp.
pub(crate) fn when(then: u64) -> String {
    when_at(crate::time::now(), then)
}

/// Full-width CJK punctuation (、。〈〉《》「」『』【】〔〕（）：，… in U+3001–301B / U+FF01–FF65).
pub fn is_cjk_punct(ch: char) -> bool {
    matches!(ch, '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301B}'
        | '\u{FF01}'..='\u{FF0F}' | '\u{FF1A}'..='\u{FF20}' | '\u{FF3B}'..='\u{FF40}' | '\u{FF5B}'..='\u{FF65}')
}

/// Font for full-width punctuation, and curly quotes in Chinese text. When
/// CoreText falls back from the system UI font it squeezes these (an opening
/// paren after a CJK character loses ~5px). Browsers draw them full width
/// with PingFang SC. Each system's own Chinese sans, which has bold: a
/// missing family would draw every weight and style in one regular face
/// (`cjk_punct_font`).
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub const CJK_PUNCT_FONT: &str = "PingFang SC";
#[cfg(target_os = "windows")]
pub const CJK_PUNCT_FONT: &str = "Microsoft YaHei";
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
pub const CJK_PUNCT_FONT: &str = "Noto Sans CJK SC";

/// `CJK_PUNCT_FONT`, unless this system was found not to have it
/// (`fonts::check_cjk_punct`): then that text keeps its own family, as
/// before there was one.
pub fn cjk_punct_font() -> Option<&'static str> {
    crate::fonts::cjk_punct_installed().then_some(CJK_PUNCT_FONT)
}

/// Single-line UI text that keeps full-width punctuation at full width.
/// Inherits the parent text style; honours `text_ellipsis()` against the
/// final width (StyledText caches its first, unconstrained measurement
/// when nowrap).
pub struct UiText {
    text: SharedString,
    optical: bool,
    wrap: bool,
}

pub fn ui_text(text: impl Into<SharedString>) -> UiText {
    UiText {
        text: text.into(),
        optical: false,
        wrap: false,
    }
}

pub struct UiTextLayout {
    runs: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    ellipsis: Option<SharedString>,
    full: Rc<RefCell<Option<ShapedLine>>>,
    wrap: bool,
}

/// What `UiText` paints: its one line, or, wrapped, its lines.
pub struct UiTextPaint {
    line: Option<ShapedLine>,
    wrapped: Option<Vec<WrappedLine>>,
}

impl UiText {
    /// Between words, onto more lines, when the line does not fit its width (a title at a large
    /// text size); one line, exactly as before, when it does.
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Centred on its line by what it looks like, not by its font box: GPUI sets the baseline
    /// half the line's ascent minus descent below the box's middle, and a CJK fallback's tall
    /// ascent drops the text half a point under its neighbours (the header row, lined up on the
    /// traffic lights). Lifted so the middle of the capitals sits on the line's middle.
    pub fn optical(mut self) -> Self {
        self.optical = true;
        self
    }

    fn runs(&self, style: &TextStyle) -> Vec<TextRun> {
        ui_runs(&self.text, style, &[], style.color)
    }
}

/// Text runs that keep full-width punctuation at full width (see
/// [`CJK_PUNCT_FONT`]), with `hits` drawn in `hit_color`.
pub fn ui_runs(
    text: &str,
    style: &TextStyle,
    hits: &[std::ops::Range<usize>],
    hit_color: Hsla,
) -> Vec<TextRun> {
    // Hit ranges are clamped to char boundaries (A14-10): a range starting
    // or ending inside a character must never become a slice cut.
    let snapped: Vec<std::ops::Range<usize>> = hits
        .iter()
        .map(|r| {
            let mut s = r.start.min(text.len());
            while s > 0 && !text.is_char_boundary(s) {
                s -= 1;
            }
            let mut e = r.end.min(text.len());
            while e < text.len() && !text.is_char_boundary(e) {
                e += 1;
            }
            s..e
        })
        .collect();
    let mut cuts = vec![0, text.len()];
    for (i, ch) in text.char_indices() {
        if is_cjk_punct(ch) {
            cuts.extend([i, i + ch.len_utf8()]);
        }
    }
    for r in &snapped {
        cuts.extend([r.start, r.end]);
    }
    cuts.sort();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let mut run = style.to_run(w[1] - w[0]);
            if text[w[0]..w[1]].chars().all(is_cjk_punct)
                && !crate::fonts::own_glyphs(&run.font.family).cjk_punct
                && let Some(f) = cjk_punct_font()
            {
                run.font.family = f.into();
            }
            if snapped.iter().any(|r| r.start <= w[0] && w[1] <= r.end) {
                run.color = hit_color;
            }
            run
        })
        .collect()
}

/// Longest prefix of `line` that fits `width` together with `suffix`.
fn truncated(
    line: &ShapedLine,
    runs: &[TextRun],
    suffix: &str,
    font_size: Pixels,
    width: Pixels,
    window: &mut Window,
) -> ShapedLine {
    let text = line.text.clone();
    let mut suffix_runs: Vec<TextRun> = runs.last().cloned().into_iter().collect();
    if let Some(r) = suffix_runs.first_mut() {
        r.len = suffix.len();
        r.font.family = theme::ui_family().into();
    }
    let suffix_w = window
        .text_system()
        .shape_line(suffix.to_string().into(), font_size, &suffix_runs, None)
        .width;
    let mut cut = 0;
    for (i, ch) in text.char_indices() {
        let end = i + ch.len_utf8();
        if line.x_for_index(end) + suffix_w > width {
            break;
        }
        cut = end;
    }
    let mut out = vec![];
    let mut at = 0;
    for r in runs {
        if at >= cut {
            break;
        }
        let mut r = r.clone();
        r.len = r.len.min(cut - at);
        at += r.len;
        out.push(r);
    }
    out.extend(suffix_runs);
    let s: SharedString = format!("{}{}", &text[..cut], suffix).into();
    window.text_system().shape_line(s, font_size, &out, None)
}

thread_local! {
    /// `cap_height`'s answers, by font and size (measured once, then read every frame).
    static CAPS: RefCell<std::collections::HashMap<(FontId, u32), Pixels>> = RefCell::new(std::collections::HashMap::new());
}

/// The capitals' height from an "H" (the font's own cap height where it has none).
fn cap_height(ts: &WindowTextSystem, id: FontId, size: Pixels) -> Pixels {
    let key = (id, f32::from(size).to_bits());
    if let Some(c) = CAPS.with(|m| m.borrow().get(&key).copied()) {
        return c;
    }
    let drawn = ts
        .typographic_bounds(id, size, 'H')
        .map(|b| b.size.height.abs())
        .ok();
    let c = capitals(drawn, ts.cap_height(id, size));
    CAPS.with(|m| m.borrow_mut().insert(key, c));
    c
}

/// The capitals' height from what an "H" measures and what the font says of itself. Each can be too
/// tall and never too short: PingFang's own is its ideographs', and off the Mac a glyph's measured
/// height is its whole line's, which set every label 3 to 4 points too low.
fn capitals(drawn: Option<Pixels>, own: Pixels) -> Pixels {
    match drawn {
        Some(drawn) if own > px(0.) => drawn.min(own),
        Some(drawn) => drawn,
        None => own,
    }
}

#[cfg(test)]
mod capitals_tests {
    use super::{capitals, px};
    use core::prelude::v1::test;

    #[test]
    fn a_label_is_centred_by_its_capitals_on_every_platform() {
        // Geist at 13: an H is 9.2 tall; cosmic-text answers with the line's 17
        assert_eq!(capitals(Some(px(17.)), px(9.2)), px(9.2));
        // PingFang at 13 says 11.2 of itself, its H is 9.3
        assert_eq!(capitals(Some(px(9.3)), px(11.2)), px(9.3));
        // a font that says nothing of itself
        assert_eq!(capitals(Some(px(9.3)), px(0.)), px(9.3));
        assert_eq!(capitals(None, px(9.2)), px(9.2));
    }
}

impl Element for UiText {
    type RequestLayoutState = UiTextLayout;
    type PrepaintState = UiTextPaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, UiTextLayout) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style
            .line_height
            .to_pixels(font_size.into(), window.rem_size());
        let runs = if self.text.is_empty() {
            vec![]
        } else {
            self.runs(&style)
        };
        let ellipsis = style.text_overflow.as_ref().map(
            |(TextOverflow::Truncate(s)
             | TextOverflow::TruncateStart(s)
             | TextOverflow::TruncateMiddle(s))| s.clone(),
        );
        let full = Rc::new(RefCell::new(None));
        let (text, r, f, clip) = (
            self.text.clone(),
            runs.clone(),
            full.clone(),
            ellipsis.is_some(),
        );
        let wrap = self.wrap;
        let id =
            window.request_measured_layout(Style::default(), move |known, avail, window, _| {
                let mut slot = f.borrow_mut();
                let line = slot.get_or_insert_with(|| {
                    window
                        .text_system()
                        .shape_line(text.clone(), font_size, &r, None)
                });
                let mut w = line.width.ceil();
                if wrap
                    && let Some(room) = known.width.or(match avail.width {
                        AvailableSpace::Definite(x) => Some(x),
                        _ => None,
                    })
                    && w > room
                    && room > px(0.)
                {
                    let lines = window
                        .text_system()
                        .shape_text(text.clone(), font_size, &r, Some(room), None)
                        .map(|l| l.iter().map(|l| l.wrap_boundaries.len() + 1).sum::<usize>())
                        .unwrap_or(1);
                    return size(room, line_height * lines as f32);
                }
                if clip {
                    let limit = known.width.or(match avail.width {
                        AvailableSpace::Definite(x) => Some(x),
                        _ => None,
                    });
                    if let Some(l) = limit {
                        w = w.min(l);
                    }
                }
                size(w, line_height)
            });
        (
            id,
            UiTextLayout {
                runs,
                font_size,
                line_height,
                ellipsis,
                full,
                wrap,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut UiTextLayout,
        window: &mut Window,
        _: &mut App,
    ) -> UiTextPaint {
        window.a11y_text(&self.text, bounds);
        let Some(full) = layout.full.borrow().clone() else {
            return UiTextPaint {
                line: None,
                wrapped: None,
            };
        };
        if layout.wrap && full.width > bounds.size.width + px(0.5) && bounds.size.width > px(0.) {
            let wrapped = window
                .text_system()
                .shape_text(
                    full.text.clone(),
                    layout.font_size,
                    &layout.runs,
                    Some(bounds.size.width),
                    None,
                )
                .ok()
                .map(|l| l.into_iter().collect());
            return UiTextPaint {
                line: Some(full),
                wrapped,
            };
        }
        let line = match &layout.ellipsis {
            Some(suffix) if full.width > bounds.size.width + px(0.5) => Some(truncated(
                &full,
                &layout.runs,
                suffix,
                layout.font_size,
                bounds.size.width,
                window,
            )),
            _ => Some(full),
        };
        UiTextPaint {
            line,
            wrapped: None,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut UiTextLayout,
        painted: &mut UiTextPaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(lines) = &painted.wrapped {
            let mut at = bounds.origin;
            for l in lines {
                let _ = l.paint(at, layout.line_height, TextAlign::Left, None, window, cx);
                at.y += layout.line_height * (l.wrap_boundaries.len() + 1) as f32;
            }
            return;
        }
        if let Some(line) = &painted.line {
            let mut origin = bounds.origin;
            if self.optical
                && let Some(run) = layout.runs.first()
            {
                let ts = window.text_system().clone();
                // the capitals' height from an "H": PingFang's own cap height (0.86 em) is its ideographs',
                // and taken at its word it pushed Latin text a point down instead of centring it
                let id = ts.resolve_font(&run.font);
                let cap = cap_height(&ts, id, layout.font_size);
                // the capitals' middle sits (ascent - descent - cap) / 2 below the box's; to whole device pixels
                let sf = window.scale_factor();
                origin.y -=
                    px((f32::from(line.ascent - line.descent - cap) / 2. * sf).round() / sf);
            }
            let _ = line.paint(
                origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

/// [`UiText`] that wraps: a paragraph keeping full-width punctuation at full
/// width, in the inherited text style.
pub fn ui_para(text: impl Into<SharedString>) -> UiPara {
    UiPara {
        text: text.into(),
        inner: None,
    }
}

pub struct UiPara {
    text: SharedString,
    inner: Option<StyledText>,
}

impl Element for UiPara {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = window.text_style();
        let runs = ui_runs(&self.text, &style, &[], style.color);
        self.inner
            .insert(StyledText::new(self.text.clone()).with_runs(runs))
            .request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(t) = &mut self.inner {
            t.prepaint(id, inspector_id, bounds, layout, window, cx)
        }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(t) = &mut self.inner {
            t.paint(id, inspector_id, bounds, layout, state, window, cx)
        }
    }
}

/// CSS `corner-shape: squircle` (superellipse |x|⁴ + |y|⁴ = 1 in each `r`
/// box): the outline of `b` inset by `i`, clockwise from the top edge.
fn squircle_points(b: Bounds<Pixels>, radius: f32, i: f32) -> Vec<Point<Pixels>> {
    let (x, y) = (f32::from(b.left()) + i, f32::from(b.top()) + i);
    let (w, h) = (
        f32::from(b.size.width) - 2. * i,
        f32::from(b.size.height) - 2. * i,
    );
    let r = (radius - i).max(0.).min(w / 2.).min(h / 2.);
    const N: usize = 24;
    let mut out = Vec::with_capacity(4 * (N + 1));
    // Anchor centres with the directions to the corner's start and end edges.
    for (cx, cy, ax, ay, bx, by) in [
        (x + w - r, y + r, 0., -1., 1., 0.),
        (x + w - r, y + h - r, 1., 0., 0., 1.),
        (x + r, y + h - r, 0., 1., -1., 0.),
        (x + r, y + r, -1., 0., 0., -1.),
    ] {
        for k in 0..=N {
            let t = std::f32::consts::FRAC_PI_2 * k as f32 / N as f32;
            let (u, v) = (t.cos().max(0.).sqrt() * r, t.sin().max(0.).sqrt() * r);
            out.push(point(px(cx + u * ax + v * bx), px(cy + u * ay + v * by)));
        }
    }
    out
}

pub(crate) fn squircle_path(
    b: Bounds<Pixels>,
    radius: f32,
    i: f32,
    mut pb: PathBuilder,
) -> Option<Path> {
    // lyon panics on a collapsed outline (a box not laid out yet).
    if f32::from(b.size.width) <= 2. * i + 1.
        || f32::from(b.size.height) <= 2. * i + 1.
        || radius <= i
    {
        return None;
    }
    let pts = squircle_points(b, radius, i);
    pb.move_to(pts[0]);
    for p in &pts[1..] {
        pb.line_to(*p);
    }
    pb.close();
    pb.build().ok()
}

/// A squircle-cornered fill (see `squircle_points`).
pub fn squircle_surface(radius: f32, color: Hsla) -> Div {
    div().relative().child(
        canvas(
            |b, _, _| b,
            move |_, b, window, _| {
                if let Some(p) = squircle_path(b, radius, 0., PathBuilder::fill()) {
                    window.paint_path(p, color);
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

/// A `width` line along the inside of the squircle edge.
pub fn squircle_outline(radius: f32, width: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |b, _, _| b,
        move |_, b, window, _| {
            if let Some(p) = squircle_path(b, radius, width / 2., PathBuilder::stroke(px(width))) {
                window.paint_path(p, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// A path as people read it: the home folder as "~".
pub(crate) fn tilde(p: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(&h).ok().map(|r| r.to_path_buf())) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}

/// The breadcrumbs' size in every page header (a document's, a folder's): 13 with a pointer,
/// 14.5 at touch density, the same as `shell::chrome`'s crumb.
pub fn crumb_size() -> f32 {
    if crate::delu_mobile::touch_targets() {
        14.5
    } else {
        13.
    }
}

/// shadcn's Breadcrumb (the user's call, 2026-11-25): the crumbs before the page, their separators
/// and the "…" in `muted-foreground` (BreadcrumbLink), `foreground` under the pointer; the current
/// page in `foreground` (BreadcrumbPage), the same weight.
pub fn crumb_ink() -> Hsla {
    crate::design::color::muted_foreground()
}
pub fn crumb_page() -> Hsla {
    crate::design::color::foreground()
}

/// A page header's icon button (search, new, more): `Button::ghost`, header-tall.
pub fn header_icon(id: &'static str, name: &'static str) -> crate::design::Button {
    crate::design::Button::ghost(id)
        .icon(name)
        .size(px(crate::app::HEADER_ACTIONS_H))
        .no_drag()
}
#[cfg(test)]
mod tests {
    use super::when_at;

    /// F15: one short-date ladder for every list, header and phone row. Explicit local wall-clock
    /// times make the midnight cases stable; `civil` uses the process's local offset.
    #[test]
    fn when_at_reads_like_the_design() {
        let at = |y, m, d, h, mi| delu_doc::time::local_to_unix(y, m, d, h, mi) as u64;
        let now = at(2026, 12, 10, 10, 0);
        assert_eq!(when_at(now, now - 59), "just now");
        assert_eq!(when_at(now, now - 60), "1 min ago");
        assert_eq!(when_at(now, now - 59 * 60), "59 min ago");
        assert_eq!(when_at(now, now - 60 * 60), "1 h ago");
        assert_eq!(when_at(now, now - 23 * 3600), "yesterday");
        assert_eq!(when_at(now, now - 2 * 86_400), "2 days ago");
        assert_eq!(when_at(now, now - 6 * 86_400), "6 days ago");
        assert_eq!(when_at(now, now - 7 * 86_400), "3 Dec");
        assert_eq!(when_at(now, at(2025, 12, 3, 8, 20)), "Dec 2025");
        // A late-night clock keeps the hour on the same local day.
        let late = at(2026, 12, 10, 23, 30);
        assert_eq!(when_at(late, at(2026, 12, 10, 0, 30)), "23 h ago");
        // Age wins over the calendar day: 20 minutes across midnight is not "yesterday".
        let past_midnight = at(2026, 12, 11, 0, 10);
        assert_eq!(
            when_at(past_midnight, at(2026, 12, 10, 23, 50)),
            "20 min ago"
        );
        // 25.5 h old, but two local days back: not "yesterday".
        assert_eq!(
            when_at(at(2026, 12, 11, 0, 30), at(2026, 12, 9, 23, 0)),
            "2 days ago"
        );
        assert_eq!(when_at(now, 0), "");
    }
}

#[cfg(test)]
mod caption_button_tests {
    // No `super::*`: it brings gpui's `test` attribute, which shadows the built-in one.
    use super::{
        ALL_CAPTION_BUTTONS as ALL, CAPTION_BUTTONS, CaptionButtons, NO_CAPTION_BUTTONS as NONE,
        caption_strip, caption_strip_width, header_right_inset, linux_caption_buttons,
    };
    use gpui::{Decorations, Tiling, WindowButton, WindowControls};

    const CLIENT: Decorations = Decorations::Client {
        tiling: Tiling {
            top: false,
            left: false,
            right: false,
            bottom: false,
        },
    };
    const EVERY_CONTROL: WindowControls = WindowControls {
        fullscreen: true,
        maximize: true,
        minimize: true,
        window_menu: true,
    };
    const MIN: Option<WindowButton> = Some(WindowButton::Minimize);
    const MAX: Option<WindowButton> = Some(WindowButton::Maximize);
    const CLOSE: Option<WindowButton> = Some(WindowButton::Close);

    fn drawn(buttons: CaptionButtons) -> [Vec<WindowButton>; 2] {
        [buttons.left, buttons.right].map(|side| side.into_iter().flatten().collect())
    }

    /// A tiling or KDE-style compositor draws the frame: nothing of ours, whatever it advertises.
    #[test]
    fn a_compositor_that_decorates_gets_no_buttons() {
        for layout in [None, Some(ALL)] {
            assert_eq!(
                linux_caption_buttons(Decorations::Server, EVERY_CONTROL, false, layout),
                NONE
            );
        }
    }

    #[test]
    fn full_screen_has_no_buttons() {
        assert_eq!(
            linux_caption_buttons(CLIENT, EVERY_CONTROL, true, Some(ALL)),
            NONE
        );
    }

    /// The side, set and order of the system's button layout (GNOME's `button-layout`).
    #[test]
    fn the_buttons_follow_the_systems_layout() {
        for (left, right) in [
            // GNOME's default, `appmenu:close`.
            ([None; 3], [CLOSE, None, None]),
            // macOS-like, `close,minimize,maximize:`.
            ([CLOSE, MIN, MAX], [None; 3]),
            ([CLOSE, None, None], [MIN, MAX, None]),
            ([None; 3], [MAX, MIN, CLOSE]),
            // Asked for none, or for no close button: the system's choice.
            ([None; 3], [None; 3]),
            ([None; 3], [MIN, None, None]),
        ] {
            let layout = CaptionButtons { left, right };
            assert_eq!(
                drawn(linux_caption_buttons(
                    CLIENT,
                    EVERY_CONTROL,
                    false,
                    Some(layout)
                )),
                drawn(layout)
            );
        }
        assert_eq!(
            linux_caption_buttons(CLIENT, EVERY_CONTROL, false, None),
            ALL
        );
    }

    /// Of the layout's buttons only what the compositor says it handles (and close, which is not
    /// an advertised capability).
    #[test]
    fn a_button_the_compositor_cannot_do_is_not_drawn() {
        for minimize in [false, true] {
            for maximize in [false, true] {
                let controls = WindowControls {
                    minimize,
                    maximize,
                    fullscreen: false,
                    window_menu: false,
                };
                let layout = CaptionButtons {
                    left: [MIN, None, None],
                    right: [MAX, CLOSE, None],
                };
                let want = [
                    minimize
                        .then_some(WindowButton::Minimize)
                        .into_iter()
                        .collect(),
                    maximize
                        .then_some(WindowButton::Maximize)
                        .into_iter()
                        .chain([WindowButton::Close])
                        .collect::<Vec<_>>(),
                ];
                assert_eq!(
                    drawn(linux_caption_buttons(CLIENT, controls, false, Some(layout))),
                    want,
                    "minimize {minimize}, maximize {maximize}"
                );
            }
        }
    }

    /// The strip's room is its divider and one slot a button: three keep the old 163 px, none
    /// take nothing and the header falls back to its small edge gap.
    #[test]
    fn the_strips_room_follows_its_buttons() {
        assert_eq!(caption_strip_width(3), 163.);
        assert_eq!(caption_strip_width(1), 25. + 46.);
        assert_eq!(caption_strip_width(0), 0.);
        let before = CAPTION_BUTTONS.with(|c| c.replace(NONE));
        let gap = (crate::app::HEADER_H - crate::app::HEADER_ACTIONS_H) / 2.;
        assert_eq!(header_right_inset(), gap);
        // Buttons on the left take no room at the right.
        CAPTION_BUTTONS.with(|c| {
            c.set(CaptionButtons {
                left: ALL.right,
                right: [None; 3],
            });
        });
        assert_eq!(header_right_inset(), gap);
        CAPTION_BUTTONS.with(|c| c.set(ALL));
        assert_eq!(header_right_inset(), 163.);
        CAPTION_BUTTONS.with(|c| c.set(before));
    }

    /// No button drawn is no strip at all, not an empty one.
    #[test]
    fn no_buttons_is_no_strip() {
        assert!(caption_strip(&NONE.right, false, false).is_none());
        assert!(caption_strip(&ALL.right, false, false).is_some());
    }
}
