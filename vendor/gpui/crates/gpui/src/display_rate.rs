//! delu: the refresh rate the display is *actually* running at.
//!
//! A platform knows both numbers and they are not the same one: a 120 Hz phone can sit at 60,
//! because the system picked the mode, the panel's LTPO governor idled down, or an OEM layer
//! ignored the app's vote. The app's frame budget and its animations want the top rate (that is
//! `PlatformDisplay::refresh_interval`); the diagnosis wants the active one, so the Perf HUD can
//! show both. The platform publishes it, nothing else writes it.
//!
//! Stored as millihertz in one atomic, `0` for "not reported yet".

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static PANEL_MHZ: AtomicU32 = AtomicU32::new(0);

/// Whether anything is reading [`panel_refresh_hz`]. An app that shows it (the Perf HUD) turns
/// this on; a platform then asks its display for the active rate while it iterates, and asks
/// nothing at all — and so wakes nothing — in a build that does not show it.
static TRACKING: AtomicBool = AtomicBool::new(false);

/// Turns sampling of the active rate on, for a build that shows it.
pub fn set_tracking(on: bool) {
    TRACKING.store(on, Ordering::Relaxed);
}

/// Whether an app is reading the active rate.
pub fn tracking() -> bool {
    TRACKING.load(Ordering::Relaxed)
}

/// Publishes the display's active rate (`None` when the platform cannot tell).
pub fn set_panel_refresh_hz(hz: Option<f32>) {
    let millihertz = hz
        .filter(|hz| hz.is_finite() && (1.0..=1000.0).contains(hz))
        .map_or(0, |hz| (hz * 1000.0) as u32);
    PANEL_MHZ.store(millihertz, Ordering::Relaxed);
}

/// The display's active rate, once a platform has published one.
pub fn panel_refresh_hz() -> Option<f32> {
    let millihertz = PANEL_MHZ.load(Ordering::Relaxed);
    (millihertz > 0).then(|| millihertz as f32 / 1000.0)
}
