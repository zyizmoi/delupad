//! The bottom sheet (design-notes 11.4, 11.6): drag handle, two detents, full height for threads.
//!
//! [`Detent`] and [`release`] are the pure rules: a sheet has content height (never more than
//! 60 % of the viewport) and full height; swiping down closes it, but from full height it first
//! drops to content height.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};

use crate::delu_theme::{self as delu, Token};

/// Fraction of the viewport the content-height detent may take.
pub(crate) const CONTENT_MAX: f32 = 0.6;
/// Top corner radius.
pub(crate) const RADIUS: f32 = 22.;
/// Drag further than this fraction of the sheet's height (or flung) and it moves a detent.
const DISMISS_FRACTION: f32 = 0.25;

/// The two heights a sheet rests at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub(crate) enum Detent {
    /// As tall as its content, at most 60 % of the viewport.
    #[default]
    Content,
    /// The whole viewport below the top inset; Argue back takes it with the keyboard.
    Full,
}

/// What happens when a drag ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum Release {
    /// Rest at this detent.
    Settle(Detent),
    /// Close the sheet.
    Close,
}

/// The height of a detent for a viewport of `viewport_h`, content of `content_h` and a top
/// inset of `top_inset`.
pub(crate) fn height(detent: Detent, viewport_h: f32, content_h: f32, top_inset: f32) -> f32 {
    let full = (viewport_h - top_inset).max(0.);
    match detent {
        Detent::Content => content_h.min(viewport_h * CONTENT_MAX).min(full),
        Detent::Full => full,
    }
}

/// Resolves a drag. `dy` is how far the sheet was pulled down (negative: up); `h` the height
/// it had when the drag began; `content_h` the content detent's height.
pub(crate) fn release(from: Detent, dy: f32, h: f32, content_h: f32) -> Release {
    let far = dy > h * DISMISS_FRACTION;
    match from {
        Detent::Full if far => {
            // Pulled down far enough to leave full height: first drop to content height, and
            // close only if the drag went past that too.
            if dy > (h - content_h) + content_h * DISMISS_FRACTION {
                Release::Close
            } else {
                Release::Settle(Detent::Content)
            }
        }
        Detent::Full => Release::Settle(Detent::Full),
        Detent::Content if far => Release::Close,
        // pulled up: take full height
        Detent::Content if dy < -(h * 0.15) => Release::Settle(Detent::Full),
        Detent::Content => Release::Settle(Detent::Content),
    }
}

/// Predictive Back preview (delu 0154): how far a sheet travels down at gesture
/// `progress` (0..=1) through its own `height`. Commit closes it; cancel returns
/// it (the caller drops the offset).
pub(crate) fn back_dy(progress: f32, height: f32) -> f32 {
    progress.clamp(0., 1.) * height.max(0.)
}

/// Predictive Back preview for the drawer (delu 0154): how far out it is (0 shut,
/// 1 open) at gesture `progress` — the mirror image, since Back closes it.
pub(crate) fn back_p(progress: f32) -> f32 {
    (1. - progress).clamp(0., 1.)
}

/// Which part of a drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragPhase {
    /// The sheet follows the finger.
    Move,
    /// The finger lifted.
    End,
}

/// An invisible strip that reports vertical drags that start inside it, from a finger (a touch
/// drag claimed at touch start) or a mouse. `start` remembers where the drag began. `on_drag`
/// gets the phase and how far down the pointer is from where it began.
pub(crate) fn drag_strip(
    start: Rc<Cell<Option<f32>>>,
    on_drag: Rc<dyn Fn(DragPhase, f32, &mut Window, &mut App)>,
) -> impl IntoElement {
    use gpui::{
        Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, TouchDragEvent,
        TouchPhase, canvas,
    };
    canvas(
        |bounds: Bounds<Pixels>, _, _| bounds,
        move |_, bounds, window, _| {
            let (s, f) = (start.clone(), on_drag.clone());
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                match e.phase {
                    TouchPhase::Started if bounds.contains(&e.start_position) => {
                        s.set(Some(f32::from(e.start_position.y)));
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    TouchPhase::Moved if s.get().is_some() => {
                        f(
                            DragPhase::Move,
                            f32::from(e.position.y - e.start_position.y),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled if s.get().is_some() => {
                        f(
                            DragPhase::End,
                            f32::from(e.position.y - e.start_position.y),
                            window,
                            cx,
                        );
                        s.set(None);
                    }
                    _ => {}
                }
            });
            let s = start.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if phase.bubble() && e.button == MouseButton::Left && bounds.contains(&e.position) {
                    s.set(Some(f32::from(e.position.y)));
                    cx.stop_propagation();
                }
            });
            let (s, f) = (start.clone(), on_drag.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if let (true, Some(y0), true) = (phase.bubble(), s.get(), e.dragging()) {
                    f(DragPhase::Move, f32::from(e.position.y) - y0, window, cx);
                    cx.stop_propagation();
                }
            });
            let (s, f) = (start, on_drag);
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if let (true, Some(y0)) = (phase.bubble(), s.get()) {
                    f(DragPhase::End, f32::from(e.position.y) - y0, window, cx);
                    s.set(None);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// The sheet's chrome: surface, drag handle, rounded top and the popover shadow. The caller
/// positions it (bottom of its container) and supplies the content.
#[derive(IntoElement)]
pub(crate) struct BottomSheet {
    children: Vec<AnyElement>,
    height: Option<f32>,
    drag: f32,
    safe_bottom: f32,
    handle: Option<AnyElement>,
}

impl BottomSheet {
    /// An empty sheet that is as tall as its content.
    pub(crate) fn new() -> Self {
        Self {
            children: Vec::new(),
            height: None,
            drag: 0.,
            safe_bottom: 0.,
            handle: None,
        }
    }

    /// A fixed height (a detent from [`height`]).
    pub(crate) fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    /// How far it is pulled down right now, following the finger one to one.
    pub(crate) fn drag(mut self, dy: f32) -> Self {
        self.drag = dy;
        self
    }

    /// The bottom safe-area inset, added below the content (34 on a phone, 20 on a tablet).
    pub(crate) fn safe_bottom(mut self, px: f32) -> Self {
        self.safe_bottom = px;
        self
    }

    /// Replaces the drag handle (to attach drag listeners to it).
    pub(crate) fn handle(mut self, h: impl IntoElement) -> Self {
        self.handle = Some(h.into_any_element());
        self
    }
}

impl ParentElement for BottomSheet {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// The 36 x 5 grab handle, in a 24 px tall hit strip.
pub(crate) fn grab_handle() -> gpui::Div {
    div()
        .w_full()
        .h(px(24.))
        .flex()
        .justify_center()
        .items_start()
        .pt(px(8.))
        .child(
            div()
                .w(px(36.))
                .h(px(5.))
                .rounded(px(3.))
                .bg(delu::color(Token::Rule2)),
        )
}

impl RenderOnce for BottomSheet {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        crate::design::focus::mark_dialog_layer(window);
        let mut d = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .bg(delu::color(Token::Raised))
            .border_t_1()
            .border_color(delu::color(Token::Rule2))
            .rounded_t(px(RADIUS))
            .shadow(crate::design::shadow::popover())
            .overflow_hidden()
            .pb(px(self.safe_bottom + 6.))
            .px(px(18.))
            .font_family(crate::theme::UI_FONT)
            .text_size(px(15.))
            .text_color(delu::color(Token::Ink))
            .mt(px(self.drag.max(0.)));
        if let Some(h) = self.height {
            d = d.h(px((h - self.drag.max(0.)).max(0.)));
        }
        d.child(
            self.handle
                .unwrap_or_else(|| grab_handle().into_any_element()),
        )
        .children(self.children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_detent_is_capped_at_sixty_percent() {
        assert_eq!(height(Detent::Content, 844., 300., 47.), 300.);
        assert!((height(Detent::Content, 844., 700., 47.) - 506.4).abs() < 0.01);
        assert_eq!(height(Detent::Full, 844., 300., 47.), 797.);
    }

    #[test]
    fn swipe_down_from_content_closes() {
        assert_eq!(release(Detent::Content, 120., 400., 400.), Release::Close);
        assert_eq!(
            release(Detent::Content, 30., 400., 400.),
            Release::Settle(Detent::Content)
        );
    }

    #[test]
    fn from_full_height_first_drop_to_content_height() {
        // full 797, content 400: a medium pull lands on content height, not closed
        assert_eq!(
            release(Detent::Full, 300., 797., 400.),
            Release::Settle(Detent::Content)
        );
        assert_eq!(
            release(Detent::Full, 40., 797., 400.),
            Release::Settle(Detent::Full)
        );
        // a long pull past content height closes
        assert_eq!(release(Detent::Full, 600., 797., 400.), Release::Close);
    }

    #[test]
    fn pulling_up_takes_full_height() {
        assert_eq!(
            release(Detent::Content, -120., 400., 400.),
            Release::Settle(Detent::Full)
        );
        assert_eq!(
            release(Detent::Content, -10., 400., 400.),
            Release::Settle(Detent::Content)
        );
    }

    #[test]
    fn predictive_preview_maps_progress_through_the_surface() {
        // Sheets travel their own height; the drawer mirrors between shut and open.
        assert_eq!(back_dy(0., 300.), 0.);
        assert_eq!(back_dy(0.5, 300.), 150.);
        assert_eq!(back_dy(1., 300.), 300.);
        assert_eq!(back_p(0.), 1.);
        assert_eq!(back_p(1.), 0.);
        assert_eq!(back_p(0.25), 0.75);
    }

    #[test]
    fn predictive_preview_clamps_out_of_range_progress() {
        assert_eq!(back_dy(1.5, 300.), 300.);
        assert_eq!(back_dy(-0.5, 300.), 0.);
        assert_eq!(back_dy(0.5, -10.), 0.);
        assert_eq!(back_p(2.), 0.);
        assert_eq!(back_p(-1.), 1.);
    }
}
