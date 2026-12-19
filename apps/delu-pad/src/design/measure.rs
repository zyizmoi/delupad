//! Reports the width a subtree is laid out at, before its own render runs.
//!
//! The editor's page lays its text column and its margin's base out from its own width, but a
//! view's `render` cannot read the bounds GPUI gives it this frame: the editor asked its list for
//! the viewport, and a list publishes that in *prepaint*, after the page has been built. So the
//! page laid out one pane width behind whenever the sidebar's room landed: the whole page, its
//! text column and the margin sat a half-room off until a later notify relaid them out, and the
//! margin (a cached view) could keep the old base for one more frame, drawing its cards over the
//! text. This wrapper records the width GPUI gives it in prepaint, around the child's prepaint,
//! which is when a cached view renders (`vendor/gpui/crates/gpui/src/view.rs`, `prepaint_view`).
//!
//! It is transparent to layout: like [`crate::design::motion::slide_x`], it returns the child's
//! layout id, so the child keeps its flex role and its measured size; nothing is offset or
//! cached, and the cell is restored afterwards so nothing outside the subtree reads it.
//!
//! Zed's views that lay out from the window ask the window (`window.viewport_size`); a view here
//! cannot, because its pane can be narrower than the window (the sidebar, the Connections panel).

use std::cell::Cell;

use gpui::{
    AnyElement, App, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Style, Window,
};

thread_local! {
    /// The width of the subtree being laid out this frame, while its prepaint runs.
    static WIDTH: Cell<Option<f32>> = const { Cell::new(None) };
    /// The painted left edge of that subtree this frame (its bounds, so the page's own paint
    /// offsets are in it), while its prepaint runs.
    static ORIGIN_X: Cell<Option<f32>> = const { Cell::new(None) };
}

/// A frame begins: a width reported by the last frame's prepaint is not this frame's. The
/// workspace calls this before it renders anything, so a cached view that renders for a resize
/// lays out from the pane the workspace records now, never from the one before the resize
/// (web QA 74 N1).
pub(crate) fn begin_frame() {
    WIDTH.with(|c| c.set(None));
    ORIGIN_X.with(|c| c.set(None));
}

/// The width the subtree being prepared reports ([`measured`]), if it is inside one.
pub(crate) fn reported_width() -> Option<f32> {
    WIDTH.with(Cell::get)
}

/// The painted left edge of the subtree being prepared, if it is inside a [`measured`] wrapper.
pub(crate) fn reported_left() -> Option<f32> {
    ORIGIN_X.with(Cell::get)
}

/// Wraps `child` so its render can read its own laid-out width from [`reported_width`]. Draws
/// nothing itself and adds no work at rest: one `Cell` read and write per frame it is drawn.
pub(crate) fn measured(child: impl IntoElement) -> Measured {
    Measured {
        child: Some(child.into_any_element()),
    }
}

/// A [`measured`] wrapper, decided once per frame by the caller.
pub struct Measured {
    child: Option<AnyElement>,
}

impl Element for Measured {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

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
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        match self.child.take() {
            Some(mut child) => (child.request_layout(window, cx), Some(child)),
            None => (window.request_layout(Style::default(), [], cx), None),
        }
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        let width = f32::from(bounds.size.width);
        let left = f32::from(bounds.origin.x);
        let previous = WIDTH.with(|w| w.replace(Some(width)));
        let previous_left = ORIGIN_X.with(|o| o.replace(Some(left)));
        child.prepaint(window, cx);
        WIDTH.with(|w| w.set(previous));
        ORIGIN_X.with(|o| o.set(previous_left));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        child: &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = child {
            child.paint(window, cx);
        }
    }
}
