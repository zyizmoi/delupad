//! The status bar region.

use gpui::{AnyElement, Context, IntoElement, Window};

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
    w.delu_status_bar(safe).into_any_element()
}
