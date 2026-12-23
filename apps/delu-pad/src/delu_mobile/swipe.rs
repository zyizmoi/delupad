//! Swipe to act on a note card (design-notes 11.6): right is Fair point, left is Dismiss with an
//! 8 s undo.
//!
//! The card follows the finger (translate only), a flat label shows behind it, and it commits
//! past 96 px or 35 % of its width, whichever is smaller. [`SwipeTracker`] is the pure part;
//! [`swipe_card`] wires it to a pan (touch or trackpad scroll) or a mouse drag.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    ScrollDelta, StatefulInteractiveElement, Styled, TouchPhase, Window, div, px,
};

use crate::delu_mobile::insets;
use crate::delu_theme::{self as delu, Token};

/// Commit distance cap in px.
pub(crate) const COMMIT_PX: f32 = 96.;
/// Commit distance as a fraction of the card width.
pub(crate) const COMMIT_FRACTION: f32 = 0.35;
/// How long a dismissal can be taken back.
#[cfg_attr(
    any(not(target_family = "wasm"), not(feature = "dev-seed")),
    expect(dead_code, reason = "the mobile demo page's own Undo strip")
)]
pub(crate) const UNDO_SECS: u64 = 8;
/// A pan counts as sideways when its horizontal part is this much larger than the vertical.
const SIDEWAYS: f32 = 1.2;

/// What a swipe does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum SwipeAction {
    /// Swipe right: Fair point.
    FairPoint,
    /// Swipe left: Dismiss, with an undo.
    Dismiss,
}

impl SwipeAction {
    /// The label shown behind the card.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::FairPoint => "Fair point",
            Self::Dismiss => "Dismiss",
        }
    }
}

/// How far a card of `width` must travel to commit.
pub(crate) fn commit_distance(width: f32) -> f32 {
    COMMIT_PX.min(width * COMMIT_FRACTION)
}

/// The action a signed offset (right positive) would commit, if any.
pub(crate) fn action_for(dx: f32, width: f32) -> Option<SwipeAction> {
    if dx.abs() < commit_distance(width) {
        None
    } else if dx > 0. {
        Some(SwipeAction::FairPoint)
    } else {
        Some(SwipeAction::Dismiss)
    }
}

/// Whether a pan starting at `x` is outside the system's back-swipe strips at the screen's
/// edges, `sides` wide (left, right).
fn clear_of_back(x: f32, width: f32, (left, right): (f32, f32)) -> bool {
    x >= left && x <= width - right
}

/// Follows one swipe. Feed it pan deltas; it claims the gesture only when it is mostly sideways,
/// so a list of cards still scrolls vertically.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct SwipeTracker {
    /// The card's horizontal offset.
    pub(crate) dx: f32,
    claimed: bool,
    /// A touch or trackpad pan is down on the card.
    touching: bool,
    /// The last pan was the card's: its coasting is nobody else's to scroll with.
    flung: bool,
    spent_x: f32,
    spent_y: f32,
    mouse_last: Option<f32>,
    /// A swipe that did not commit comes back: where the finger left the card and when
    /// (design/motion.md, "Swipe on a card": `--spring-soft`).
    released: Option<(f32, web_time::Instant)>,
}

impl SwipeTracker {
    /// A pan step. Returns true while the card owns the gesture (the caller stops propagation).
    pub(crate) fn pan(&mut self, ddx: f32, ddy: f32) -> bool {
        if !self.claimed {
            self.spent_x += ddx.abs();
            self.spent_y += ddy.abs();
            if self.spent_x < 8. || self.spent_x < self.spent_y * SIDEWAYS {
                return false;
            }
            self.claimed = true;
        }
        self.released = None;
        self.dx += ddx;
        true
    }

    /// A touch or trackpad pan began on the card.
    pub(crate) fn begin(&mut self) {
        *self = Self {
            touching: true,
            ..Self::default()
        };
    }

    /// A step of a scroll. Returns true when it is the card's: the caller stops propagation.
    /// What a fling sends after the finger lifts never moves the card.
    pub(crate) fn scroll(&mut self, ddx: f32, ddy: f32) -> bool {
        if self.touching {
            self.pan(ddx, ddy)
        } else {
            self.flung
        }
    }

    /// The system took the touch: nothing commits, and the card comes back.
    pub(crate) fn cancel(&mut self) {
        let dx = self.dx;
        *self = Self::default();
        self.released = (dx != 0.).then(|| (dx, crate::clock::now()));
    }

    /// A mouse press at `x`.
    pub(crate) fn mouse_down(&mut self, x: f32) {
        *self = Self::default();
        self.mouse_last = Some(x);
    }

    /// The mouse moved to `x` with the button down.
    pub(crate) fn mouse_move(&mut self, x: f32) -> bool {
        let Some(last) = self.mouse_last.replace(x) else {
            return false;
        };
        self.pan(x - last, 0.)
    }

    /// The finger lifted: what to do, and reset. A swipe that does not commit springs back from here.
    pub(crate) fn end(&mut self, width: f32) -> Option<SwipeAction> {
        let a = if self.claimed {
            action_for(self.dx, width)
        } else {
            None
        };
        let back =
            (self.claimed && a.is_none() && self.dx != 0.).then(|| (self.dx, crate::clock::now()));
        let claimed = self.claimed;
        *self = Self::default();
        self.released = back;
        self.flung = claimed;
        a
    }

    /// Where the card is drawn: the finger's offset, or, after a swipe that came back, its place on
    /// the way home.
    pub(crate) fn shown_dx(&self) -> f32 {
        match self.released {
            Some((from, at)) => {
                crate::design::motion::release(from, crate::clock::since(at)).unwrap_or(self.dx)
            }
            None => self.dx,
        }
    }

    /// The card is still springing back, so another frame is due.
    pub(crate) fn settling(&self) -> bool {
        self.released.is_some_and(|(from, at)| {
            crate::design::motion::release(from, crate::clock::since(at)).is_some()
        })
    }

    /// Whether the card has claimed the gesture.
    #[cfg(test)]
    pub(crate) fn claimed(&self) -> bool {
        self.claimed
    }
}

/// The flat label behind the card: its side and text.
fn behind(dx: f32, width: f32) -> Option<AnyElement> {
    if dx == 0. {
        return None;
    }
    let action = if dx > 0. {
        SwipeAction::FairPoint
    } else {
        SwipeAction::Dismiss
    };
    let live = dx.abs() >= commit_distance(width);
    let (bg, fg) = match action {
        SwipeAction::FairPoint => (delu::color(Token::Hl), delu::color(Token::HlInk)),
        SwipeAction::Dismiss => (delu::color(Token::Paper3), delu::color(Token::Ink)),
    };
    let mut d = div()
        .absolute()
        .inset_0()
        .rounded(px(14.))
        .bg(bg)
        .flex()
        .items_center()
        .px(px(20.))
        .font_family(crate::theme::UI_FONT)
        .text_size(px(14.5))
        .text_color(fg)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .opacity(if live { 1. } else { 0.7 });
    d = if dx > 0. {
        d.justify_start()
    } else {
        d.justify_end()
    };
    Some(d.child(action.label()).into_any_element())
}

/// Asks for frames while the card springs back; the swipe's handlers have no render to do it from.
fn pump(offset: Rc<RefCell<SwipeTracker>>, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        window.refresh();
        if offset.borrow().settling() {
            pump(offset.clone(), window);
        }
    });
}

/// A card that follows a sideways swipe. `offset` is its live tracker (owned by the caller so it
/// survives re-renders); `on_commit` runs when the swipe passes the commit distance.
pub(crate) fn swipe_card(
    id: impl Into<ElementId>,
    offset: Rc<RefCell<SwipeTracker>>,
    width: f32,
    content: impl IntoElement,
    on_commit: impl Fn(SwipeAction, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_commit = Rc::new(on_commit);
    let dx = offset.borrow().shown_dx();
    let (o1, o2, o3, o4) = (
        offset.clone(),
        offset.clone(),
        offset.clone(),
        offset.clone(),
    );
    let (c1, c2) = (on_commit.clone(), on_commit);
    div()
        .id(id)
        .relative()
        .w_full()
        // touch pans and trackpad scrolls arrive as scroll events
        .on_scroll(move |ev, window, cx| {
            let d = match ev.delta {
                ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                ScrollDelta::Lines(l) => (l.x * 16., l.y * 16.),
            };
            let mut t = o1.borrow_mut();
            if ev.touch_phase == TouchPhase::Started {
                let width = f32::from(window.viewport_size().width);
                if clear_of_back(f32::from(ev.position.x), width, insets::drag_sides()) {
                    t.begin();
                } else {
                    *t = SwipeTracker::default();
                }
            }
            if matches!(ev.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                let a = if ev.touch_phase == TouchPhase::Ended {
                    t.end(width)
                } else {
                    t.cancel();
                    None
                };
                let settling = t.settling();
                drop(t);
                if let Some(a) = a {
                    c1(a, window, cx);
                }
                if settling {
                    pump(o1.clone(), window);
                }
                window.refresh();
                return;
            }
            if t.scroll(d.0, d.1) {
                cx.stop_propagation();
                window.refresh();
            }
        })
        // mouse drag, for pointer devices
        .on_mouse_down(MouseButton::Left, move |ev, _, _| {
            o2.borrow_mut().mouse_down(f32::from(ev.position.x))
        })
        .on_mouse_move(move |ev, window, cx| {
            if ev.dragging() && o3.borrow_mut().mouse_move(f32::from(ev.position.x)) {
                cx.stop_propagation();
                window.refresh();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, window, cx| {
            let a = o4.borrow_mut().end(width);
            if let Some(a) = a {
                c2(a, window, cx);
            }
            if o4.borrow().settling() {
                pump(o4.clone(), window);
            }
            window.refresh();
        })
        .children(behind(dx, width))
        .child(div().relative().left(px(dx)).child(content))
}

/// The strip a dismissed card turns into for [`UNDO_SECS`] seconds.
#[cfg_attr(
    any(not(target_family = "wasm"), not(feature = "dev-seed")),
    expect(dead_code, reason = "the mobile demo page's own Undo strip")
)]
pub(crate) fn undo_strip(on_undo: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    div()
        .id("undo-strip")
        .w_full()
        .h(px(48.))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_between()
        .rounded(px(14.))
        .bg(delu::color(Token::Well))
        .font_family(crate::theme::UI_FONT)
        .text_size(px(14.5))
        .text_color(delu::color(Token::Ink2))
        .child("Dismissed")
        .child(
            div()
                .id("undo-btn")
                .h(px(48.))
                .px(px(12.))
                .flex()
                .items_center()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(delu::color(Token::Ink))
                .cursor_pointer()
                .on_click(move |_, window, cx| on_undo(window, cx))
                .child("Undo"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_distance_is_the_smaller_of_96_and_35_percent() {
        assert_eq!(commit_distance(326.), 96.);
        assert!((commit_distance(200.) - 70.).abs() < 0.01);
        assert!((commit_distance(100.) - 35.).abs() < 0.01);
    }

    #[test]
    fn right_is_fair_point_left_is_dismiss_short_returns() {
        assert_eq!(action_for(100., 326.), Some(SwipeAction::FairPoint));
        assert_eq!(action_for(-100., 326.), Some(SwipeAction::Dismiss));
        assert_eq!(action_for(95., 326.), None);
        assert_eq!(action_for(-20., 326.), None);
    }

    #[test]
    fn a_vertical_pan_is_not_claimed() {
        let mut t = SwipeTracker::default();
        assert!(!t.pan(2., 14.));
        assert!(!t.pan(3., 14.));
        assert!(!t.claimed());
        assert_eq!(t.end(326.), None);
    }

    #[test]
    fn a_sideways_pan_is_claimed_after_the_slop_and_commits() {
        let mut t = SwipeTracker::default();
        assert!(!t.pan(5., 1.), "under the 8 px slop");
        assert!(t.pan(40., 2.));
        assert!(t.pan(60., 0.));
        assert_eq!(t.end(326.), Some(SwipeAction::FairPoint));
        assert_eq!((t.shown_dx(), t.claimed()), (0., false), "reset");
    }

    #[test]
    fn short_swipe_returns() {
        let mut t = SwipeTracker::default();
        t.pan(-50., 0.);
        assert_eq!(t.end(326.), None);
    }

    #[test]
    fn a_fling_after_the_finger_lifts_moves_no_card() {
        let mut t = SwipeTracker::default();
        t.begin();
        assert!(t.scroll(50., 0.));
        assert_eq!(t.end(326.), None);
        assert!(
            t.scroll(200., 0.),
            "the coasting is still the card's to eat"
        );
        assert_eq!(t.end(326.), None, "but it commits nothing");
    }

    #[test]
    fn a_cancelled_touch_commits_nothing() {
        let mut t = SwipeTracker::default();
        t.begin();
        t.scroll(200., 0.);
        t.cancel();
        assert_eq!(t.end(326.), None);
    }

    #[test]
    fn a_swipe_from_the_screen_edge_is_the_systems() {
        assert!(!clear_of_back(10., 411., (30., 30.)));
        assert!(!clear_of_back(400., 411., (30., 30.)));
        assert!(clear_of_back(200., 411., (30., 30.)));
        assert!(clear_of_back(0., 411., (0., 0.)));
    }

    #[test]
    fn left_commits_dismiss() {
        let mut t = SwipeTracker::default();
        t.pan(-60., 0.);
        t.pan(-60., 3.);
        assert_eq!(t.end(326.), Some(SwipeAction::Dismiss));
    }
}
