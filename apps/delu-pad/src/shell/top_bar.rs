//! The desktop top bar region.

use crate::window_frame::RoundWindow as _;
#[allow(
    unused_imports,
    reason = "the selector trait is used in test builds only"
)]
use gpui::InteractiveElement as _;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

use crate::app::Workspace;
use crate::delu_mobile::Layout;

/// Its height: the bar's own (`delu_top_bar`: `HEADER_H` with a pointer, 56 at touch density).
pub(super) fn height(_layout: Layout) -> f32 {
    if crate::delu_mobile::touch_targets() {
        56.
    } else {
        crate::app::HEADER_H
    }
}

pub(super) fn build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let bar = w.desk_top_bar(w.layout_seen, window, cx);
    // A cached view is laid out as a root in its slot: this frame fills the slot (the bar's width
    // is the slot's, never its content's), paints the page colour under the bar and clips to it.
    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(crate::editor_theme::Theme::bg_body())
        .round_page_top()
        .debug_selector(|| "region-top-bar".into())
        .child(bar)
        .into_any_element()
}
