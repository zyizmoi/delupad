//! The desktop top bar region.

use gpui::{AnyElement, Context, Window};

use crate::app::Workspace;
use crate::delu_mobile::Layout;

/// Its height: 28 on the desktop, 44 on touch layouts (`delu_top_bar`'s `bh`).
pub(super) fn height(layout: Layout) -> f32 {
    if layout == Layout::Wide { 28. } else { 44. }
}

pub(super) fn build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    w.desk_top_bar(crate::delu_mobile::metrics::current(), window, cx)
}
