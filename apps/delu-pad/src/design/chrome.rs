//! Window chrome, after Zed: the one place that knows where the system draws the window controls (macOS's
//! traffic lights) and how much room a surface at the window's top-left leaves for them.
//!
//! Zed's pattern, ported (zed-industries/zed, `crates/ui/src/utils/constants.rs`
//! `TRAFFIC_LIGHT_PADDING` and `platform_title_bar_height`; `crates/platform_title_bar/src/platform_title_bar.rs`
//! `SidebarWindowControls` and the left-padding `map` in `PlatformTitleBar::render`; `crates/sidebar/src/sidebar.rs`
//! `render_sidebar_header`): one padding constant, one title-bar height that the sidebar header and
//! the page's title bar share, and one value saying whether the traffic lights are at a row's left
//! ([`WindowControls`]); full screen has none and a row falls back to the page margin. Zed's
//! numbers are 71/78 pt; ours are the design's 92. The web build is not a Mac window: the mockups
//! draw one, but the page draws no dots of its own (the browser tab is the window), so web, Windows,
//! Linux and Android all take the page margin.
//!
//! Every surface that can sit at the window's top-left (a sidebar, a drawer, a library screen, a
//! header row or top bar with no sidebar beside it) takes its room from here and never hard-codes
//! 44 or 92: [`top_clear`] / [`titlebar_row`] for a pane that starts at the window's top, and
//! [`bar_lead`] / [`bar_clear`] for the left end of a row. Native macOS outside full screen
//! reserves the lights; full screen, the web, Windows, Linux and Android reserve nothing, except Linux
//! when the system's button layout puts the app's own caption buttons at the left
//! (`ui::linux_caption_buttons`), which take the lights' place. `design/chrome_tests.rs` walks every
//! surface in every size class and fails when one lets content under them, and fails when a
//! file outside this one reads the lights' size again.

use gpui::{Div, Pixels, Point, Styled as _, px};

use crate::app::HEADER_H;
use crate::ui::TitleBarExt;

/// Height of the window-controls row: the desktop header (`HEADER_H`), whose middle the lights sit on.
pub const TITLE_BAR_HEIGHT: f32 = HEADER_H;
/// The standard window buttons' diameter (AppKit's regular size).
pub const LIGHT_D: f32 = 14.;
/// The gap between two window buttons.
pub const LIGHT_GAP: f32 = 6.;
/// How far in the first light sits.
pub const LIGHTS_X: f32 = 20.;
/// Width the three lights and the room after them take at the top left.
pub const TRAFFIC_LIGHT_PADDING: f32 = 92.;
/// The page margin a header keeps at its left when nothing is drawn there.
pub const MARGIN: f32 = 12.;

#[cfg(test)]
thread_local! {
    static HANDHELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A test draws a phone or a tablet: no window buttons, whatever machine runs it.
#[cfg(test)]
pub(crate) fn set_handheld_for_test(on: bool) {
    HANDHELD.with(|c| c.set(on));
}

fn handheld() -> bool {
    #[cfg(test)]
    {
        HANDHELD.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Which chrome the window has: the two facts the room depends on, explicit so tests can try
/// every combination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Host {
    /// Native macOS (the system draws the lights).
    pub mac: bool,
    /// The window is full screen (macOS shows the lights only over its own sliding title bar).
    pub fullscreen: bool,
    /// Caption buttons the app itself draws at the window's top-left: Linux, when the system's
    /// button layout puts them there (`ui::linux_caption_buttons`, none in full screen).
    pub left_buttons: usize,
}

impl Host {
    /// This build and window, now.
    #[must_use]
    pub fn current() -> Self {
        Self {
            mac: cfg!(target_os = "macos") && !handheld(),
            fullscreen: crate::theme::fullscreen(),
            left_buttons: crate::ui::caption_count(&crate::ui::caption_buttons().left),
        }
    }

    /// Whether the system draws window controls over the app: native macOS outside full screen.
    #[must_use]
    pub fn lights_drawn(self) -> bool {
        self.mac && !self.fullscreen
    }

    /// Height a pane that starts at the window's top-left leaves above its content.
    #[must_use]
    pub fn top_clear(self) -> f32 {
        if self.lights_drawn() || self.left_buttons > 0 {
            TITLE_BAR_HEIGHT
        } else {
            0.
        }
    }

    /// Left padding for a row that always starts at the window's left edge (the sidebar's header):
    /// the app's own caption strip when it has buttons there, the lights' width on macOS, the page
    /// margin elsewhere (the web draws no dots).
    #[must_use]
    pub fn row_lead(self) -> f32 {
        if self.left_buttons > 0 {
            crate::ui::caption_strip_width(self.left_buttons)
        } else if self.mac {
            TRAFFIC_LIGHT_PADDING
        } else {
            MARGIN
        }
    }

    /// [`Self::row_lead`] for a row that is at the left only when no sidebar is: in full screen
    /// the lights are gone, so it is the page margin there.
    #[must_use]
    pub fn leading_inset(self) -> f32 {
        if self.mac && self.fullscreen {
            MARGIN
        } else {
            self.row_lead()
        }
    }

    /// The left padding of a header row: `beside_px` when a sidebar is at its left, else clear of the lights.
    #[must_use]
    pub fn bar_lead(self, beside: bool, beside_px: f32) -> f32 {
        if beside {
            beside_px
        } else {
            self.leading_inset()
        }
    }

    /// What a touch-density bar adds to its own padding to clear the lights: only a bar at the
    /// window's left edge (no sidebar beside it) needs it.
    #[must_use]
    #[cfg(test)]
    pub fn bar_clear(self, beside: bool) -> f32 {
        WindowControls::new(self, beside).left_padding(0.)
    }

    /// The box of the window controls at the top left, in window coordinates, as (x, y, width,
    /// height): the system's lights, or the app's own strip of caption buttons.
    #[must_use]
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the chrome tests check the controls' box"
        )
    )]
    pub fn controls_rect(self) -> Option<(f32, f32, f32, f32)> {
        if self.lights_drawn() {
            let at = lights_at();
            return Some((
                f32::from(at.x),
                f32::from(at.y),
                3. * LIGHT_D + 2. * LIGHT_GAP,
                LIGHT_D,
            ));
        }
        (self.left_buttons > 0).then(|| {
            (
                0.,
                0.,
                crate::ui::caption_strip_width(self.left_buttons),
                TITLE_BAR_HEIGHT,
            )
        })
    }
}

/// Which window controls a row at the window's top-left must clear (Zed's `SidebarWindowControls`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(test)]
pub struct WindowControls {
    /// The system's traffic lights sit at this row's left.
    pub traffic_lights: bool,
}

#[cfg(test)]
impl WindowControls {
    /// For a row with a sidebar `beside` it (or not), on `host`.
    #[must_use]
    pub fn new(host: Host, beside: bool) -> Self {
        Self {
            traffic_lights: host.lights_drawn() && !beside,
        }
    }

    /// Zed's left-padding rule: the traffic-light padding when they are there, else the margin.
    #[must_use]
    pub fn left_padding(self, margin: f32) -> f32 {
        if self.traffic_lights {
            TRAFFIC_LIGHT_PADDING
        } else {
            margin
        }
    }
}

/// Where the traffic lights sit: the middle of the header row (`TITLE_BAR_HEIGHT`, the title-bar row of
/// design/mockup.html's `.sb-top`), `LIGHTS_X` in. AppKit lays
/// the lights out in a bar of height `light + 2 * y`, so this `y` centres them in that row.
#[must_use]
pub fn lights_at() -> Point<Pixels> {
    gpui::point(px(LIGHTS_X), px((TITLE_BAR_HEIGHT - LIGHT_D) / 2.))
}

/// [`Host::top_clear`] for this window.
#[must_use]
pub fn top_clear() -> f32 {
    Host::current().top_clear()
}

/// [`Host::leading_inset`] for this window.
#[must_use]
pub fn leading_inset() -> f32 {
    Host::current().leading_inset()
}

/// [`Host::bar_lead`] for this window.
#[must_use]
pub fn bar_lead(beside: bool, beside_px: f32) -> Pixels {
    px(Host::current().bar_lead(beside, beside_px))
}

/// The empty, draggable title-bar row a pane at the window's top-left starts with: as tall as the
/// lights need (nothing when none are drawn).
#[must_use]
pub fn titlebar_row() -> Div {
    gpui::div().h(px(top_clear())).flex_none().title_bar()
}
