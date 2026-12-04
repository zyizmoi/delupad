//! The status bar region.

#[allow(
    unused_imports,
    reason = "the selector trait is used in test builds only"
)]
use gpui::InteractiveElement as _;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

use crate::app::Workspace;
use crate::delu_mobile::Layout;

/// Its height: 28 plus the home-indicator inset (`delu_status_bar`).
pub(super) fn height(safe_bottom: f32) -> f32 {
    28. + safe_bottom
}

pub(super) fn build(w: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let touch = crate::delu_mobile::metrics::current() != Layout::Wide;
    let safe = if touch {
        crate::delu_mobile::env(cx).safe.bottom
    } else {
        0.
    };
    // fills its slot (see top_bar::build)
    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(crate::editor_theme::Theme::bg_body())
        .debug_selector(|| "region-status-bar".into())
        .child(w.delu_status_bar(safe))
        .into_any_element()
}
