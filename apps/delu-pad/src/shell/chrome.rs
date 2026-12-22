//! The top bar's shared slots: the sidebar toggle, the Back and Forward pair, the title and the
//! close (design-notes 11.1, DESIGN.md 10b).
//!
//! One component owns them, as Zed's title bar does: `zed:crates/title_bar/src/title_bar.rs:499`,
//! `:514`, `:1145` (the bar observes what it shows and owns its slots), with the dock's panel
//! toggles in `zed:crates/workspace/src/dock.rs:627`, `:1352-1374`. Delu keeps its own look: the
//! 1 px rule, the opaque paper surfaces, the design's 28/44/48 targets and its 13/14.5 crumb.
//!
//! The toggle's box is the same on every screen: the sidebar's own header draws it while the
//! sidebar is open, and the page bar draws it in the same window position while it is closed
//! (both start at `design::chrome::leading_inset`). A bar beside a docked sidebar leaves the
//! toggle to the sidebar, so one is never drawn twice.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, div, px,
};

use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::ui::{TipExt as _, TitleBarExt as _, icon};

fn c(t: Token) -> gpui::Hsla {
    delu::color(t)
}

/// Which sidebar a toggle drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toggle {
    /// The library sidebar (or its drawer).
    Library,
    /// Settings' section column (or its phone/tablet list).
    SettingsSections,
}

/// The bar's height: 44 with a pointer, 56 at touch density, 48 on the phone (design-notes 11.2).
pub(crate) fn bar_h() -> f32 {
    let layout = crate::delu_mobile::metrics::current();
    if layout.phone() {
        48.
    } else if crate::delu_mobile::touch_targets() {
        56.
    } else {
        crate::app::HEADER_H
    }
}

/// The bar's left padding: the traffic lights' room at the window's left edge, 20 px beside a
/// docked sidebar. The sidebar's own header uses `leading_inset`, the same number when no
/// sidebar is beside the bar, so the toggle lands on the same pixel in either state.
pub(crate) fn lead() -> gpui::Pixels {
    crate::design::chrome::bar_lead(crate::delu_mobile::metrics::beside(), 20.)
}

/// The bar's right padding, clear of the Windows and Linux caption buttons.
pub(crate) fn bar_pr() -> gpui::Pixels {
    px(if crate::delu_mobile::touch_targets() {
        8.
    } else {
        14.
    } + crate::ui::header_right_inset())
}

/// The gap between the bar's controls.
pub(crate) fn gap() -> gpui::Pixels {
    px(if crate::delu_mobile::touch_targets() {
        6.
    } else {
        10.
    })
}

/// The gap between the leading controls and the title.
pub(crate) const TITLE_GAP: f32 = 12.;

/// A 28/44/48 target.
pub(crate) fn target() -> f32 {
    if crate::delu_mobile::metrics::current().phone() {
        48.
    } else if crate::delu_mobile::touch_targets() {
        44.
    } else {
        28.
    }
}

/// The pair's width (2 apart), for a measured plan.
pub(crate) fn arrows_w() -> f32 {
    let a = target();
    2. * a + 2.
}

/// The leading cluster's width, title gap included: what a bar's measured plan reserves.
pub(crate) fn leading_w(toggle: bool, arrows: bool) -> f32 {
    let t = target();
    let g = f32::from(gap());
    (if toggle { t + g } else { 0. }) + (if arrows { arrows_w() + g } else { 0. }) + TITLE_GAP
}

/// The sidebar toggle. One anatomy on every screen and width; `target_kind` says which sidebar
/// its click drives (the library's, or Settings' section column).
pub(crate) fn sidebar_toggle(
    w: &Workspace,
    target_kind: Toggle,
    cx: &mut gpui::Context<Workspace>,
) -> AnyElement {
    let layout = crate::delu_mobile::metrics::current();
    let size = target();
    let settings_popup = target_kind == Toggle::SettingsSections
        && layout == crate::delu_mobile::Layout::Overlay
        && w.view == crate::app::View::Settings
        && crate::delu_settings::pages_popup_open(cx);
    let drawer = !layout.docked() && w.mobile.drawer;
    let open = settings_popup
        || (if layout.docked() {
            w.sidebar_open
        } else {
            drawer
        });
    // F07: at overlay widths (a 900 px floating window) this toggle opens Settings' section
    // list, not the library sidebar — say so, and do not credit it with the sidebar key.
    let sections = target_kind == Toggle::SettingsSections
        && layout == crate::delu_mobile::Layout::Overlay
        && w.view == crate::app::View::Settings;
    let name = if sections {
        if open {
            "Hide settings sections"
        } else {
            "Show settings sections"
        }
    } else if open {
        "Hide sidebar"
    } else {
        "Show sidebar"
    };
    let hint = crate::shortcuts::hint("workspace::ToggleSidebar", "\u{2318} + \u{2325} + B");
    let icon_name = if open { "panel-left" } else { "sidebar" };
    let r = if size >= 44. { 10. } else { 6. };
    let button = div()
        .id("sidebar-toggle")
        .debug_selector(|| "sidebar-toggle".into())
        .no_drag()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(r))
        .cursor_pointer()
        .hover(|s| s.bg(c(Token::Paper3)))
        .child(icon(
            icon_name,
            if size >= 44. { 20. } else { 16. },
            c(Token::Ink2),
        ))
        .tip(name, if sections { None } else { Some(hint) })
        .on_click(cx.listener(move |w, _, window, cx| {
            match target_kind {
                Toggle::SettingsSections
                    if layout == crate::delu_mobile::Layout::Overlay
                        && w.view == crate::app::View::Settings =>
                {
                    crate::delu_settings::toggle_pages_popup(cx);
                }
                _ if layout.docked() => {
                    w.dismiss_soft_keyboard(window, cx);
                    w.set_sidebar(!w.sidebar_open, cx)
                }
                _ => w.toggle_drawer(window, cx),
            }
            cx.notify();
        }));
    crate::design::focus::focusable(button, r).into_any_element()
}

/// The crumb's row: 13 with a pointer, 14.5 at touch density, ink on paper. The last word is
/// 650; the words before it are `--ink-3` at 400.
pub(crate) fn crumb() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(px(if crate::delu_mobile::touch_targets() {
            14.5
        } else {
            13.
        }))
        .line_height(px(18.))
        .text_color(c(Token::Ink))
}

/// The crumb's folder or place word: `--ink-3`, 400, cut with an ellipsis when it is long.
pub(crate) fn crumb_word(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .text_color(c(Token::Ink3))
        .child(text.into())
}

/// The crumb's last word: 650, `--ink`, cut with an ellipsis when the room runs out.
pub(crate) fn crumb_title(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .font_weight(FontWeight(600.))
        .text_color(c(Token::Ink))
        .child(text.into())
}

/// The chevron between two crumb words.
pub(crate) fn crumb_sep() -> AnyElement {
    icon("dl-chev-r", 16., c(Token::Ink3)).into_any_element()
}

/// A title with no folder: 13 / 650, ready to sit in the bar's title slot.
pub(crate) fn title(text: impl Into<SharedString>) -> Div {
    crumb().child(crumb_title(text))
}

/// [`crumb_title`] with a debug selector, for the render tests that read the title's box.
pub(crate) fn crumb_title_named(text: impl Into<SharedString>, id: &'static str) -> Div {
    crumb_title(text).debug_selector(move || id.into())
}

/// The bar's left group (the leading cluster and the title) glides with the sidebar's room on the
/// same progress as the page content: a paint offset, so the bar's layout does not change during a
/// move (motion v2 step 3). The right-hand controls keep their place. Zero when the room is at rest.
pub(crate) fn slid(child: impl IntoElement) -> impl IntoElement {
    crate::design::motion::slide_x(crate::delu_mobile::metrics::slide(), child)
}

/// Offsets `child` by `dx` at paint, without a layout pass: [`slid`]'s mechanism for a bar that
/// glides by its own delta ([`bar_move`]) rather than by the page's.
pub(crate) fn by(dx: gpui::Pixels, child: impl IntoElement) -> impl IntoElement {
    crate::design::motion::slide_x(f32::from(dx), child)
}

/// Whether this frame's bar carries the sidebar toggle: the bar owns it when the sidebar is away,
/// and while a docked room moves it carries it too, so the toggle holds one box at the lights'
/// inset for the whole move and the sidebar's own header makes room for it. Zed's title bar keeps
/// its window controls and its leading items in one row (`crates/platform_title_bar/src/platform_title_bar.rs`,
/// `PlatformTitleBar::render`, whose left padding maps the window controls; `crates/sidebar/src/sidebar.rs`,
/// `render_sidebar_header`); `design::chrome` is this repo's port of that rule, and this is its
/// hand-over during a move (owner, 6 Dec 2026).
pub(crate) fn bar_owns_toggle() -> bool {
    !sidebar_owns_toggle() || crate::delu_mobile::metrics::sidebar_moving()
}

/// Where a bar's toggle and its leading cluster paint while the sidebar's room moves: the toggle's
/// offset and the offset of the group after it (the pair, the crumb and the title), both paint
/// only. The bar lays the toggle's box out on every moving frame (`reserve`), so one layout serves
/// the whole move; the toggle stands still at the traffic lights' inset, and the group starts at
/// the place it had while the sidebar was open and lands at the place it takes when the sidebar is
/// gone (or the reverse), so no frame paints it at the window's edge and the landing is no step.
/// Paint only, and zero when the room is at rest (a bar beside the sidebar draws no toggle then).
/// Zed's pattern: the leading items start at `TRAFFIC_LIGHT_PADDING`
/// (`crates/ui/src/utils/constants.rs`) and the title bar maps its row's leading padding
/// (`crates/platform_title_bar/src/platform_title_bar.rs`); the room comes from `design::chrome`.
pub(crate) fn bar_move(reserve: bool) -> (gpui::Pixels, gpui::Pixels) {
    use crate::delu_mobile::metrics;
    let beside = metrics::beside();
    let sb_w = metrics::sidebar_w();
    let lead_now = f32::from(lead());
    let inset = crate::design::chrome::leading_inset();
    let slot = target() + f32::from(gap());
    // Where the bar sits in its page: the pane's left edge while the room is in, the window's while
    // it is out (the page keeps the width it had for the whole move).
    let origin = if beside { sb_w } else { 0. };
    let laid_out = origin + lead_now + if reserve { slot } else { 0. };
    // The group's place at each rest: beside the sidebar the toggle is not in this bar; alone it is.
    let beside_place = sb_w + 20.;
    let alone_place = inset + slot;
    let (from, to) = if beside {
        (beside_place, alone_place)
    } else {
        (alone_place, beside_place)
    };
    let p = metrics::sidebar_p();
    let group = if metrics::sidebar_moving() {
        p * (to - laid_out) + (1. - p) * (from - laid_out)
    } else {
        0.
    };
    (gpui::px(inset - (origin + lead_now)), gpui::px(group))
}

/// The bar's leading cluster: the toggle (when this bar owns it), the pair and the gap to the title.
/// `arrows` is false on the phone, which has no Forward. The toggle is pinned at the traffic
/// lights' inset while the room moves ([`bar_move`]), where the sidebar's header hands it over;
/// `group_dx` is the offset the caller paints the whole cluster by, so the toggle takes only what
/// is left of its own ([`bar_move`]'s first number).
pub(crate) fn leading(
    w: &Workspace,
    toggle: Option<Toggle>,
    arrows: bool,
    title_gap: bool,
    group_dx: gpui::Pixels,
    cx: &mut gpui::Context<Workspace>,
) -> Div {
    let (toggle_dx, _) = bar_move(toggle.is_some());
    let toggle_dx = toggle_dx - group_dx;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(gap())
        .when_some(toggle, |d, t| {
            d.child(by(toggle_dx, sidebar_toggle(w, t, cx)))
        })
        .when(arrows, |d| {
            d.child(w.nav_arrows(crate::delu_mobile::touch_targets(), cx))
        })
        .when(title_gap, |d| d.child(div().flex_none().w(px(TITLE_GAP))))
}

/// The phone bar's Back chevron (owner, 12 Dec 2026; DESIGN.md 10b): a 48 px
/// target right after the sidebar toggle, shown only when `label` names a real
/// history entry (`back_entry_label`). Icon only at phone width: the name rides
/// in the tooltip and the accessible label. The click is the system Back step
/// (`Workspace::go` with `Dir::Back`), so a note landed from the Graph plays
/// the Graph zoom in reverse on the way back.
pub(crate) fn phone_back(
    label: String,
    cx: &mut gpui::Context<Workspace>,
) -> impl gpui::IntoElement {
    let back = div()
        .id("phone-back")
        .debug_selector(|| "phone-back".into())
        .no_drag()
        .flex_none()
        .size(px(48.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .cursor_pointer()
        .hover(|s| s.bg(c(Token::Paper3)))
        .active(|s| s.top(px(1.)))
        .child(icon("chevron-left", 20., c(Token::Ink2)))
        .aria_label(label.clone())
        .tip(&label, None)
        .on_click(cx.listener(|w, _, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx);
        }));
    crate::design::focus::focusable(back, 10.)
}

/// The close at the bar's right end: one size and one component on every screen (DESIGN.md 10b).
pub(crate) fn close(
    w: &Workspace,
    id: &'static str,
    cx: &mut gpui::Context<Workspace>,
) -> AnyElement {
    w.surface_close_at(id, target(), cx)
}

/// Whether this bar is beside a docked sidebar, and so leaves the toggle to the sidebar's header.
pub(crate) fn sidebar_owns_toggle() -> bool {
    crate::delu_mobile::metrics::beside()
}
