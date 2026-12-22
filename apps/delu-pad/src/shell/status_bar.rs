//! The status bar region.

use crate::window_frame::RoundWindow as _;
#[allow(
    unused_imports,
    reason = "the selector trait is used in test builds only"
)]
use gpui::InteractiveElement as _;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

use crate::app::Workspace;
use std::time::Duration;

/// Its height: 28 plus the home-indicator inset (`delu_status_bar`).
pub(super) fn height(safe_bottom: f32) -> f32 {
    28. + safe_bottom
}

/// A3 "The save pulse": the pear line's share of the bar's width and its
/// alpha, `elapsed` after a write reached disk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pulse {
    /// Of the bar's width: the mockup's 38 % breath.
    pub(crate) width: f32,
    pub(crate) alpha: f32,
}

/// The pulse at `elapsed`: it sweeps out over the first two thirds of
/// [`motion::SAVE_PULSE`] and fades over the rest, then is None. Pure, so the
/// start, middle and end are tests.
pub(crate) fn pulse(elapsed: Duration) -> Option<Pulse> {
    if elapsed >= crate::design::motion::SAVE_PULSE {
        return None;
    }
    let p = elapsed.as_secs_f32() / crate::design::motion::SAVE_PULSE.as_secs_f32();
    let sweep = crate::design::motion::ease_out((p / 0.67).min(1.));
    let alpha = if p > 0.67 { 1. - (p - 0.67) / 0.33 } else { 1. };
    Some(Pulse {
        width: 0.38 * sweep,
        alpha,
    })
}

pub(super) fn build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let touch = crate::delu_mobile::touch_targets();
    let safe = if touch {
        crate::delu_mobile::insets::under_page()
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
        .round_page_bottom()
        .debug_selector(|| "region-status-bar".into())
        .child(w.delu_status_bar(safe, window, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::motion;

    #[test]
    fn the_save_pulse_sweeps_then_fades() {
        let start = pulse(Duration::ZERO).expect("the pulse begins");
        assert_eq!(start.width, 0.);
        let mid = pulse(motion::SAVE_PULSE / 2).expect("the middle is visible");
        assert!((mid.width - 0.38).abs() < 0.02, "{mid:?}");
        assert_eq!(mid.alpha, 1.);
        let out = pulse(motion::SAVE_PULSE - Duration::from_millis(20)).expect("still fading");
        assert!(out.alpha < 0.5 && out.width > 0.37, "{out:?}");
        assert_eq!(pulse(motion::SAVE_PULSE), None);
    }
}
