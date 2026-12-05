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
    let name = if open { "Hide sidebar" } else { "Show sidebar" };
    let hint = crate::shortcuts::hint("workspace::ToggleSidebar", "\u{2318} + \u{2325} + B");
    let icon_name = if open { "panel-left" } else { "sidebar" };
    div()
        .id("sidebar-toggle")
        .debug_selector(|| "sidebar-toggle".into())
        .no_drag()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if size >= 44. { 10. } else { 6. }))
        .cursor_pointer()
        .hover(|s| s.bg(c(Token::Paper3)))
        .child(icon(
            icon_name,
            if size >= 44. { 20. } else { 16. },
            c(Token::Ink2),
        ))
        .tip(name, Some(hint))
        .on_click(cx.listener(move |w, _, _window, cx| {
            match target_kind {
                Toggle::SettingsSections
                    if layout == crate::delu_mobile::Layout::Overlay
                        && w.view == crate::app::View::Settings =>
                {
                    crate::delu_settings::toggle_pages_popup(cx);
                }
                _ if layout.docked() => w.set_sidebar(!w.sidebar_open, cx),
                _ => w.toggle_drawer(cx),
            }
            cx.notify();
        }))
        .into_any_element()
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

/// The bar's leading cluster: the toggle (when this bar owns it), the pair and the gap to the title.
/// `arrows` is false on the phone, which has no Forward.
pub(crate) fn leading(
    w: &Workspace,
    toggle: Option<Toggle>,
    arrows: bool,
    title_gap: bool,
    cx: &mut gpui::Context<Workspace>,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(gap())
        .when_some(toggle, |d, t| d.child(sidebar_toggle(w, t, cx)))
        .when(arrows, |d| {
            d.child(w.nav_arrows(crate::delu_mobile::touch_targets(), cx))
        })
        .when(title_gap, |d| d.child(div().flex_none().w(px(TITLE_GAP))))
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
