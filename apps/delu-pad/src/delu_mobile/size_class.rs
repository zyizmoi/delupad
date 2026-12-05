//! The app's one set of width breakpoints (design-notes 11.1, narrowed by the owner on
//! 6 Dec 2026 to the fewest the design supports).
//!
//! Two thresholds decide the layout and nothing else does: under [`PHONE_MAX`] the app is a
//! phone, from [`DOCK_MIN`] the sidebar docks beside the page, and between them the sidebar
//! overlays it. Type sizes and target sizes do **not** come from here: they come from the input
//! mode (`delu_mobile::touch_density` and `touch_targets`, design-notes 11.12: "Sizes come from
//! a `Density` value chosen by input mode, not from `Layout`"). A window at 1100 with a mouse
//! and one at 1440 therefore have the same type; so do two touch tablets at 820 and 1180.
//!
//! GPUI has no media queries: the window's logical width is read in render and turned into one
//! [`Layout`] here, so everything else matches on that. [`LayoutTracker`] adds the 20 px of
//! hysteresis that keeps a window dragged across a boundary from flickering. Rotation is just a
//! resize, so the same path handles it.

/// Under this width the app is a phone: one screen, the library as the home screen, notes as a
/// sheet or a card.
pub(crate) const PHONE_MAX: f32 = 600.;
/// From this width the sidebar docks beside the page; under it the library is a drawer.
pub(crate) const DOCK_MIN: f32 = 1000.;
/// A window shorter than this (a phone on its side) hides the dock and status strip.
pub(crate) const SHORT_MAX: f32 = 500.;
/// How far below a threshold the width must fall before the layout steps down again.
pub(crate) const HYSTERESIS: f32 = 20.;
/// A folder page's batch bar stacks under this content width. Not a screen class: it is the
/// room the bar needs for its two halves, measured in the page pane.
pub(crate) const BATCH_BAR_MIN: f32 = 640.;
/// The page pane the Graph's full desktop bar needs (find, layout, scope and the tabs). Below
/// it the bar uses its compact set instead: the controls, not a screen class, decide.
pub(crate) const GRAPH_BAR_MIN: f32 = 1060.;

/// The layout of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[non_exhaustive]
pub(crate) enum Layout {
    /// Under [`PHONE_MAX`]: one screen; the library is the home screen.
    Compact,
    /// [`PHONE_MAX`] to [`DOCK_MIN`]: one screen; the library is a drawer over it.
    Overlay,
    /// [`DOCK_MIN`] and up: the sidebar sits beside the page.
    #[default]
    Docked,
}

impl Layout {
    /// The layout for a width, with no hysteresis (a fresh start).
    ///
    /// ```ignore
    /// assert_eq!(Layout::for_width(390.), Layout::Compact);
    /// assert_eq!(Layout::for_width(820.), Layout::Overlay);
    /// assert_eq!(Layout::for_width(1000.), Layout::Docked);
    /// ```
    pub(crate) fn for_width(width: f32) -> Self {
        if width >= DOCK_MIN {
            Self::Docked
        } else if width >= PHONE_MAX {
            Self::Overlay
        } else {
            Self::Compact
        }
    }

    /// The phone: one screen, no sidebar beside the page.
    pub(crate) fn phone(self) -> bool {
        self == Self::Compact
    }

    /// The sidebar docks beside the page.
    pub(crate) fn docked(self) -> bool {
        self == Self::Docked
    }

    /// The lowest width of this layout.
    fn floor(self) -> f32 {
        match self {
            Self::Compact => 0.,
            Self::Overlay => PHONE_MAX,
            Self::Docked => DOCK_MIN,
        }
    }
}

/// Remembers the layout between frames so a boundary has hysteresis: the layout steps up as
/// soon as the width reaches a threshold, and steps down only 20 px below it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct LayoutTracker {
    current: Layout,
    started: bool,
}

impl LayoutTracker {
    /// The layout for `width`; also what [`Self::layout`] returns afterwards.
    pub(crate) fn update(&mut self, width: f32) -> Layout {
        let raw = Layout::for_width(width);
        if !self.started {
            self.started = true;
            self.current = raw;
        } else if raw > self.current {
            self.current = raw;
        } else if raw < self.current {
            // Step down only once the width is clear of the current layout's own floor.
            if width < self.current.floor() - HYSTERESIS {
                self.current = raw;
            } else {
                // Still inside the dead band: keep the current layout.
            }
        }
        self.current
    }

    /// The layout chosen by the last [`Self::update`].
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the size-class tests assert the tracked layout"
        )
    )]
    pub(crate) fn layout(&self) -> Layout {
        self.current
    }
}

/// A window this short (a phone on its side) hides the dock and the status strip.
pub(crate) fn is_short(height: f32) -> bool {
    height < SHORT_MAX
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_are_600_and_1000() {
        assert_eq!(Layout::for_width(0.), Layout::Compact);
        assert_eq!(Layout::for_width(599.9), Layout::Compact);
        assert_eq!(Layout::for_width(600.), Layout::Overlay);
        assert_eq!(Layout::for_width(999.9), Layout::Overlay);
        assert_eq!(Layout::for_width(1000.), Layout::Docked);
        assert_eq!(Layout::for_width(4000.), Layout::Docked);
    }

    #[test]
    fn reference_devices() {
        assert!(Layout::for_width(390.).phone());
        assert_eq!(Layout::for_width(820.), Layout::Overlay);
        assert!(Layout::for_width(1180.).docked());
        assert!(Layout::for_width(1440.).docked());
        // 1324 is no longer a class: the three-pane margin comes from the measured pane.
        assert_eq!(Layout::for_width(1324.), Layout::Docked);
    }

    #[test]
    fn short_windows() {
        assert!(is_short(390.));
        assert!(!is_short(500.));
        assert!(!is_short(844.));
    }

    #[test]
    fn steps_up_at_once_and_down_after_the_dead_band() {
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(500.), Layout::Compact);
        assert_eq!(t.update(600.), Layout::Overlay);
        // 590 is inside the 20 px band under 600: no flicker back.
        assert_eq!(t.update(590.), Layout::Overlay);
        assert_eq!(t.update(581.), Layout::Overlay);
        assert_eq!(t.update(579.), Layout::Compact);
        // and back up only at the threshold itself
        assert_eq!(t.update(599.), Layout::Compact);
        assert_eq!(t.update(600.), Layout::Overlay);
    }

    #[test]
    fn dragging_across_1000_does_not_flicker() {
        let mut t = LayoutTracker::default();
        t.update(900.);
        let seq: Vec<_> = [1001., 995., 1002., 990., 981., 979.]
            .iter()
            .map(|w| t.update(*w))
            .collect();
        use Layout::{Docked, Overlay};
        assert_eq!(seq, vec![Docked, Docked, Docked, Docked, Docked, Overlay]);
    }

    #[test]
    fn rotation_jumps_straight_to_the_new_class() {
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(820.), Layout::Overlay);
        assert_eq!(t.update(1180.), Layout::Docked);
        assert_eq!(t.update(820.), Layout::Overlay);
        assert_eq!(t.update(390.), Layout::Compact);
        assert_eq!(t.layout(), Layout::Compact);
    }

    #[test]
    fn first_frame_has_no_hysteresis() {
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(590.), Layout::Compact);
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(1330.), Layout::Docked);
    }
}
