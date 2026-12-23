//! The one place safe-area insets become room (design-notes 11.10).
//!
//! Android draws the app edge to edge, and so does iOS around its home indicator, so the app keeps
//! what a finger presses clear of the system itself: clear of the system bars and the cutout for a
//! tap, and of the system gestures too for a sideways drag
//! (developer.android.com/develop/ui/views/layout/edge-to-edge). Backgrounds still run to the
//! screen's edges. A desktop has no insets and every value here is its own plain padding.

use std::cell::Cell;

use gpui::{Edges, Pixels, px};

use super::Insets;

/// The room kept between the lowest control and an inset below it: what Material 3's 64 dp bar
/// leaves around a 48 dp target, and the 8 dp between neighbouring targets (design-notes 11.5).
pub(crate) const GAP: f32 = 8.;

#[derive(Clone, Copy, Default)]
struct Recorded {
    safe: Insets,
    /// The system's sideways gestures (back), left and right.
    gestures: (f32, f32),
    keyboard: f32,
}

thread_local! {
    /// From the last [`super::sync`], for the code that draws without an `App` at hand (a dialog's
    /// scrim, a menu).
    static NOW: Cell<Recorded> = Cell::new(Recorded::default());
}

pub(super) fn record(safe: Insets, gestures: (f32, f32), keyboard: f32) {
    NOW.with(|n| {
        n.set(Recorded {
            safe,
            gestures,
            keyboard,
        })
    });
}

/// The system bars and the cutout: what a tappable control stays out of.
pub(crate) fn safe() -> Insets {
    NOW.with(Cell::get).safe
}

/// The on-screen keyboard's height from the window's bottom edge, 0 when it is away.
pub(crate) fn keyboard() -> f32 {
    NOW.with(Cell::get).keyboard
}

/// The bottom padding of something whose own padding is `own` and whose edge is `inset` deep in
/// the system's: `own`, or the inset and [`GAP`] when that is more.
pub(crate) fn room(inset: f32, own: f32) -> f32 {
    if inset > 0. {
        own.max(inset + GAP)
    } else {
        own
    }
}

/// [`room`] under something that ends at the window's bottom edge: a sheet, a drawer.
pub(crate) fn foot(own: f32) -> f32 {
    room(safe().bottom, own)
}

/// What is left of the bottom inset under the page's own flow, which the on-screen keyboard has
/// already lifted by its height.
pub(crate) fn under_page() -> f32 {
    let now = NOW.with(Cell::get);
    (now.safe.bottom - now.keyboard).max(0.)
}

/// [`room`] under something at the end of the page's flow: a bar, a scroll's last row.
pub(crate) fn page_foot(own: f32) -> f32 {
    room(under_page(), own)
}

/// How far in from the left and right edges a sideways drag starts, so the system's back swipe
/// does not take it.
pub(crate) fn drag_sides() -> (f32, f32) {
    let now = NOW.with(Cell::get);
    (
        now.safe.left.max(now.gestures.0),
        now.safe.right.max(now.gestures.1),
    )
}

/// The margin an anchored menu keeps from each window edge: `own` or clear of the inset there,
/// and at the foot clear of the on-screen keyboard too.
pub(crate) fn margin(own: f32) -> Edges<Pixels> {
    let keyboard = keyboard();
    let mut edges = margin_under_keyboard(own);
    if keyboard > 0. {
        edges.bottom = edges.bottom.max(px(keyboard + own));
    }
    edges
}

/// [`margin`] with no word of the keyboard: for something that counts the keyboard into its own
/// height (`editor::overlays::at`), which the margin must not count again.
pub(crate) fn margin_under_keyboard(own: f32) -> Edges<Pixels> {
    let s = safe();
    Edges {
        top: px(room(s.top, own)),
        right: px(room(s.right, own)),
        bottom: px(room(s.bottom, own)),
        left: px(room(s.left, own)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_the_own_padding_until_an_inset_asks_for_more() {
        assert_eq!(room(0., 8.), 8.);
        assert_eq!(room(24., 8.), 32.);
        assert_eq!(room(48., 8.), 56.);
        assert_eq!(room(24., 64.), 64.);
        assert_eq!(room(0., 0.), 0.);
    }

    #[test]
    fn the_keyboard_takes_the_bottom_inset_from_the_pages_flow() {
        record(
            Insets {
                bottom: 24.,
                ..Insets::default()
            },
            (0., 0.),
            300.,
        );
        assert_eq!(under_page(), 0.);
        assert_eq!(page_foot(8.), 8.);
        assert_eq!(foot(8.), 32.);
        record(Insets::default(), (0., 0.), 0.);
    }

    #[test]
    fn a_menu_keeps_clear_of_the_keyboard() {
        record(Insets::default(), (0., 0.), 300.);
        assert_eq!(margin(8.).bottom, px(308.));
        assert_eq!(margin(8.).top, px(8.));
        record(Insets::default(), (0., 0.), 0.);
        assert_eq!(margin(8.).bottom, px(8.));
    }

    #[test]
    fn a_drag_stays_clear_of_the_wider_of_the_cutout_and_the_back_swipe() {
        record(
            Insets {
                left: 48.,
                ..Insets::default()
            },
            (30., 30.),
            0.,
        );
        assert_eq!(drag_sides(), (48., 30.));
        record(Insets::default(), (0., 0.), 0.);
    }
}
