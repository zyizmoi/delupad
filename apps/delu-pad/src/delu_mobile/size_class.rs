//! Width classes and the layout choice built on them (design-notes 11.1).
//!
//! GPUI has no media queries: the window's logical width is read in render and turned into one
//! [`Layout`] here, so everything else matches on that. [`LayoutTracker`] adds the 20 px of
//! hysteresis that keeps a window dragged across a boundary from flickering. Rotation is just a
//! resize, so the same path handles it.

/// Compact is a phone in portrait: under this width.
pub(crate) const COMPACT_MAX: f32 = 600.;
/// Expanded (two panes) starts here.
pub(crate) const EXPANDED_MIN: f32 = 1000.;
/// Three panes fit from here: 248 + 64 + 620 + 52 + 340 (design-notes 4).
pub(crate) const WIDE_MIN: f32 = 1324.;
/// A window shorter than this (a phone on its side) hides the dock and status strip.
pub(crate) const SHORT_MAX: f32 = 500.;
/// How far below a threshold the width must fall before the class steps down again.
pub(crate) const HYSTERESIS: f32 = 20.;

/// How many panes there are and where the margin goes (design-notes 11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[non_exhaustive]
pub(crate) enum SizeClass {
    /// Under 600: one pane, notes in a bottom sheet.
    Compact,
    /// 600 to 999: one pane, library as a drawer, notes in the flow.
    #[default]
    Medium,
    /// 1000 and up: the editor plus a side pane.
    Expanded,
}

/// [`SizeClass`] with the 1324 px three-pane threshold split out of Expanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[non_exhaustive]
pub(crate) enum Layout {
    /// Under 600.
    Compact,
    /// 600 to 999.
    #[default]
    Medium,
    /// 1000 to 1323.
    Expanded,
    /// 1324 and up: library, text and margin side by side.
    Wide,
}

impl Layout {
    /// The layout for a width, with no hysteresis (a fresh start).
    ///
    /// ```ignore
    /// assert_eq!(Layout::for_width(390.), Layout::Compact);
    /// assert_eq!(Layout::for_width(820.), Layout::Medium);
    /// assert_eq!(Layout::for_width(1180.), Layout::Expanded);
    /// ```
    pub(crate) fn for_width(width: f32) -> Self {
        if width >= WIDE_MIN {
            Self::Wide
        } else if width >= EXPANDED_MIN {
            Self::Expanded
        } else if width >= COMPACT_MAX {
            Self::Medium
        } else {
            Self::Compact
        }
    }

    /// The width class (Wide counts as Expanded).
    pub(crate) fn size_class(self) -> SizeClass {
        match self {
            Self::Compact => SizeClass::Compact,
            Self::Medium => SizeClass::Medium,
            Self::Expanded | Self::Wide => SizeClass::Expanded,
        }
    }

    /// Whether library, text and margin are all on screen at once.
    pub(crate) fn three_pane(self) -> bool {
        self == Self::Wide
    }

    /// The lowest width of this layout.
    fn floor(self) -> f32 {
        match self {
            Self::Compact => 0.,
            Self::Medium => COMPACT_MAX,
            Self::Expanded => EXPANDED_MIN,
            Self::Wide => WIDE_MIN,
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
    fn thresholds_are_600_1000_and_1324() {
        assert_eq!(Layout::for_width(0.), Layout::Compact);
        assert_eq!(Layout::for_width(599.9), Layout::Compact);
        assert_eq!(Layout::for_width(600.), Layout::Medium);
        assert_eq!(Layout::for_width(999.9), Layout::Medium);
        assert_eq!(Layout::for_width(1000.), Layout::Expanded);
        assert_eq!(Layout::for_width(1323.9), Layout::Expanded);
        assert_eq!(Layout::for_width(1324.), Layout::Wide);
        assert_eq!(Layout::for_width(4000.), Layout::Wide);
    }

    #[test]
    fn reference_devices() {
        assert_eq!(Layout::for_width(390.).size_class(), SizeClass::Compact);
        assert_eq!(Layout::for_width(820.).size_class(), SizeClass::Medium);
        assert_eq!(Layout::for_width(1180.).size_class(), SizeClass::Expanded);
        assert!(!Layout::for_width(1180.).three_pane());
        assert!(Layout::for_width(1440.).three_pane());
        assert_eq!(Layout::for_width(1440.).size_class(), SizeClass::Expanded);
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
        assert_eq!(t.update(600.), Layout::Medium);
        // 590 is inside the 20 px band under 600: no flicker back.
        assert_eq!(t.update(590.), Layout::Medium);
        assert_eq!(t.update(581.), Layout::Medium);
        assert_eq!(t.update(579.), Layout::Compact);
        // and back up only at the threshold itself
        assert_eq!(t.update(599.), Layout::Compact);
        assert_eq!(t.update(600.), Layout::Medium);
    }

    #[test]
    fn dragging_across_1000_does_not_flicker() {
        let mut t = LayoutTracker::default();
        t.update(900.);
        let seq: Vec<_> = [1001., 995., 1002., 990., 981., 979.]
            .iter()
            .map(|w| t.update(*w))
            .collect();
        use Layout::{Expanded, Medium};
        assert_eq!(
            seq,
            vec![Expanded, Expanded, Expanded, Expanded, Expanded, Medium]
        );
    }

    #[test]
    fn rotation_jumps_straight_to_the_new_class() {
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(820.), Layout::Medium);
        assert_eq!(t.update(1180.), Layout::Expanded);
        assert_eq!(t.update(820.), Layout::Medium);
        assert_eq!(t.update(390.), Layout::Compact);
        assert_eq!(t.layout(), Layout::Compact);
    }

    #[test]
    fn first_frame_has_no_hysteresis() {
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(590.), Layout::Compact);
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(1330.), Layout::Wide);
    }
}
