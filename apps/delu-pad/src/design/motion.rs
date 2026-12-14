//! Motion (design/motion.md): the named durations, curves, springs and distances, the motion level
//! (Off, Gentle or Playful), and [`Arrive`], the one element that fades and shifts a surface into place.
//!
//! Rules this module keeps (CONSTITUTION Article 2 and 4): every animation is one shot with a fixed
//! length, so a window asks for frames only while one runs and for none at rest; state changes
//! first and motion plays on top, so nothing here delays input.

#[cfg(test)]
use std::cell::Cell;
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Point, Window, point, px,
};
use web_time::Instant;

/// A press or a hover colour (`--dur-micro`).
pub const MICRO: Duration = Duration::from_millis(90);
/// Anything leaving (`--dur-exit`).
pub const EXIT: Duration = Duration::from_millis(120);
/// A menu, a switch, the selection bar, a camera move (`--dur-short`).
pub const SHORT: Duration = Duration::from_millis(160);
/// `--dur-short` in milliseconds.
pub const SHORT_MS: i64 = 160;
/// A card opening, the palette, a sheet, the drawer, a toast, an underline being drawn (`--dur-medium`).
pub const MEDIUM: Duration = Duration::from_millis(240);
/// `--dur-medium` in milliseconds.
pub const MEDIUM_MS: i64 = 240;
/// How long `spring_pop` runs.
pub const POP: Duration = Duration::from_millis(320);
/// A whole-view change: focus mode, the theme blink, first run (`--dur-long`).
pub const LONG: Duration = Duration::from_millis(400);
/// One Delu moment: a hop, a nod, an ear flick (`--dur-beat`).
pub const BEAT: Duration = Duration::from_millis(560);
/// Delu's eyes open, glance and close (`--dur-peek`).
pub const PEEK: Duration = Duration::from_millis(1100);
/// The most a graph layout may run (`--dur-settle`).
pub const SETTLE: Duration = Duration::from_millis(1500);
/// A sheet or the drawer arriving (motion-v2 §3.2: damping ratio 0.62, 8.4 % overshoot).
pub const SHEET: Duration = Duration::from_millis(360);
/// A margin card arriving or opening (damping ratio 0.70, 4.6 % overshoot).
pub const CARD: Duration = Duration::from_millis(280);
/// The graph camera easing to a note or a zoom (0.65, 6.8 %; `ease_move` at Gentle).
pub const CAMERA: Duration = Duration::from_millis(420);
/// The graph's node settle (0.60, 9.5 %), under the [`SETTLE`] cap.
pub const NODE_SETTLE: Duration = Duration::from_millis(520);
/// The sidebar's room arriving at Gentle: 200 ms, `ease_out` (motion-v2 §3.2).
pub const SIDEBAR_IN: Duration = Duration::from_millis(200);
/// The sidebar leaving at Gentle: 140 ms, `ease_in`.
pub const SIDEBAR_OUT: Duration = Duration::from_millis(140);
/// The sidebar's room at Playful: 300 ms on `ease_out`. The page, its text column and the margin
/// cards never pass their place (owner, 6 Dec 2026: a shrink and a grow must read as one smooth
/// flow, not a bounce); T3's bent edge carries the Playful character instead.
pub const SIDEBAR_MOVE: Duration = Duration::from_millis(300);
/// The sidebar edge's bow at its peak, as the cubic's control offset (T3's page turned down): the
/// curve itself reaches about three quarters of it, so the visible edge bows about 10.5 px.
pub const BEND: f32 = 14.;
/// Rows of one list arrive this far apart (`--stagger`), for at most [`STAGGER_STEPS`] rows.
pub const STAGGER: Duration = Duration::from_millis(45);
/// Rows after this one arrive with it.
pub const STAGGER_STEPS: usize = 6;

/// W2 "A caret that lands": a jump's travel, one [`MICRO`] (90 ms). A typed
/// letter never travels.
pub const CARET_GLIDE: Duration = MICRO;
/// W3 "Paragraph fog": the paper veil's crossfade when the caret changes
/// paragraph, one [`MEDIUM`] (240 ms). Gentle switches at once.
pub const FOG_FADE: Duration = MEDIUM;
/// W3: how much paper covers the blocks outside the caret's paragraph. The card
/// caps body fog at 40 % for contrast; 34 % still reads as the same page.
pub const FOG_ALPHA: f32 = 0.34;
/// W5 "The typographer's blink": the pause after a substitution before its hint
/// may show, so it never nags mid-word.
pub const HINT_DELAY: Duration = Duration::from_millis(400);
/// W5: how long the hint stays once it shows.
pub const HINT: Duration = Duration::from_millis(700);
/// W5: at most one hint in this long, so it stays a blink and never becomes noise.
pub const HINT_GAP: Duration = Duration::from_secs(10);
/// A3 "The save pulse": one pear breath along the status hairline when a write
/// reaches disk, one [`SHORT`] (160 ms).
pub const SAVE_PULSE: Duration = SHORT;
/// A3: a burst of writes pulses at most once per this long.
pub const SAVE_PULSE_GAP: Duration = Duration::from_secs(2);
/// One breath of the pad's soft field while Delu thinks (GPU UI ideas D1): in, hold, out, once.
pub const BREATH: Duration = Duration::from_millis(900);
/// How long the pad keeps its lean after the pointer last moved in the sidebar (D2).
pub const LEAN_HOLD: Duration = Duration::from_millis(120);
/// How long the lean takes to settle back to the logo after [`LEAN_HOLD`].
pub const LEAN_RETURN: Duration = SHORT;
/// The pad's full lean (1.5 degrees), radians.
pub const LEAN_TILT: f32 = 0.026;
/// How far from the pad's centre a pointer reaches the full lean, px.
pub const LEAN_REACH: f32 = 50.;
/// How far below or above the pad's centre a pointer reaches the full vertical follow, px.
pub const LEAN_DROP: f32 = 60.;
/// The pad follows the pointer by this many px at a full lean (D2).
pub const LEAN_SHIFT: f32 = 1.4;
/// The pad follows the pointer vertically by this many px at a full lean (D2).
pub const LEAN_FOLLOW_Y: f32 = 1.2;
/// A new margin note drifts from its sentence into its card over this long (D3).
pub const DRIFT: Duration = MEDIUM;
/// New notes of one read leave this far apart (D3).
pub const DRIFT_GAP: Duration = Duration::from_millis(80);
/// At most this many notes drift in per read (D3); the rest are simply there.
pub const DRIFT_MAX: usize = 3;
/// The longest way a drifting note travels from its slot, px (D3).
pub const DRIFT_REACH: f32 = 60.;

/// A press (`--nudge`), px.
pub const NUDGE: f32 = 1.;
/// Menus, tooltips, rows (`--shift-s`), px.
pub const SHIFT_S: f32 = 4.;
/// Cards, the palette, toasts (`--shift-m`), px.
pub const SHIFT_M: f32 = 8.;
/// A view arriving (`--shift-l`), px.
pub const SHIFT_L: f32 = 16.;
/// Delu's hop (`--hop`), px.
pub const HOP: f32 = 3.;

/// `--ease-out`: `cubic-bezier(0.16, 1, 0.3, 1)`, for things that arrive.
pub fn ease_out(t: f32) -> f32 {
    bezier(0.16, 1., 0.3, 1., t)
}
/// `--ease-in`: `cubic-bezier(0.7, 0, 0.84, 0)`, for things that leave.
pub fn ease_in(t: f32) -> f32 {
    bezier(0.7, 0., 0.84, 0., t)
}
/// `--ease-move`: `cubic-bezier(0.65, 0, 0.35, 1)`, for a move in place (a camera, a thumb).
pub fn ease_move(t: f32) -> f32 {
    bezier(0.65, 0., 0.35, 1., t)
}

/// The Graph's depth planes at Playful (G5): edges sit behind the note plane and labels in front of it, so a pan or
/// zoom has a few pixels of depth. At rest every plane is at its true place.
pub const GRAPH_PLANE_EDGE: f32 = 0.92;
/// Labels, in front of the note plane (1.0) by this share.
pub const GRAPH_PLANE_LABEL: f32 = 1.06;
/// The most a depth plane slides on screen during a move, px (parallax past about 6 px reads as motion sickness).
pub const GRAPH_PARALLAX: f32 = 4.;

/// `--spring-soft`: damping ratio 0.82, 1 % overshoot. Lands what the user was dragging.
#[cfg_attr(
    not(any(test, all(target_family = "wasm", feature = "dev-seed"))),
    expect(
        dead_code,
        reason = "web-only: the browser uses the soft spring in the drag release, and only in dev-seed builds (A12-10)"
    )
)]
pub fn spring_soft(t: f32) -> f32 {
    spring(0.82, t)
}
/// `--spring-pop`: damping ratio 0.6, about 9 % overshoot. Small marks arriving, over [`POP`].
pub fn spring_pop(t: f32) -> f32 {
    spring(0.6, t)
}
/// `--spring-hop`: damping ratio 0.42, about 23 % overshoot. Delu and the pear button, over [`BEAT`].
pub fn spring_hop(t: f32) -> f32 {
    spring(0.42, t)
}
/// The graph camera's spring (damping ratio 0.65, 6.8 % overshoot), over [`CAMERA`].
pub fn spring_camera(t: f32) -> f32 {
    spring(0.65, t)
}
/// The graph node settle's spring (damping ratio 0.60, 9.5 % overshoot), over [`NODE_SETTLE`].
pub fn spring_settle(t: f32) -> f32 {
    spring(0.6, t)
}
/// How long a graph settle runs: [`NODE_SETTLE`], never past the [`SETTLE`] cap.
pub fn settle_len() -> Duration {
    NODE_SETTLE.min(SETTLE)
}

/// A damped spring's step response over a fixed time, with damping ratio `zeta` (under 1): 0 at
/// `t` 0, exactly 1 from `t` 1 on, overshooting in between. Closed form, so it ends on time; the
/// frequency is set so the envelope has decayed to 0.1 % at `t` 1.
fn spring(zeta: f32, t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let w = 6.9 / zeta;
    let root = (1. - zeta * zeta).sqrt();
    let wd = w * root;
    1. - (-zeta * w * t).exp() * ((wd * t).cos() + zeta / root * (wd * t).sin())
}

/// The CSS `cubic-bezier(x1, y1, x2, y2)` curve at progress `t` (0 to 1): the y of the curve where its x is `t`.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t == 0. || t == 1. {
        return t;
    }
    let at = |a: f32, b: f32, s: f32| {
        3. * a * (1. - s).powi(2) * s + 3. * b * (1. - s) * s * s + s.powi(3)
    };
    // x(s) rises with s, so bisection finds the s whose x is t
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.;
        if at(x1, x2, mid) < t {
            lo = mid
        } else {
            hi = mid
        }
    }
    at(y1, y2, (lo + hi) / 2.)
}

/// The dev clock: tests and the quick web builds (`dev-seed`, `devtools`) can freeze every
/// animation at one elapsed time, so a screenshot lands on an exact frame (design/motion.md, "How
/// to check"). Zed's pattern is a test clock that only the test advances (`TestClock` in
/// `vendor/zed/crates/scheduler/src/clock.rs`, `advance_clock` in `gpui/src/executor.rs`); the
/// app reads `web_time::Instant`, not the executor's clock, so the same switch lives here, behind
/// `since`. Release builds have no switch: `since` is `start.elapsed()`.
#[cfg(any(test, feature = "dev-seed", feature = "devtools"))]
mod dev_clock {
    use std::{cell::Cell, time::Duration};
    use web_time::Instant;
    thread_local! {
    #[cfg(test)]
    /// A test-held stand-in for wall time in the leg's first-paint guard.
    /// Freezing above pins an animation's age; this only decides whether a
    /// leg has had its same-frame first paint, so tests can step it without
    /// relying on how long a draw took on a loaded machine.
    static FRAME_NOW: Cell<Option<(Instant, Duration)>> = const { Cell::new(None) };
        /// The age everything that began after the first freeze is pinned at, and when that was.
        static FROZEN: Cell<Option<(Duration, Instant)>> = const { Cell::new(None) };
    }
    pub(super) fn frozen() -> Option<(Duration, Instant)> {
        FROZEN.get()
    }
    pub(super) fn set(age: Option<Duration>) {
        FROZEN.set(age.map(|a| (a, FROZEN.get().map_or_else(Instant::now, |(_, at)| at))));
    }
    #[cfg(test)]
    pub(super) fn hold_frame() {
        FRAME_NOW.set(Some((Instant::now(), Duration::ZERO)));
    }
    #[cfg(test)]
    pub(super) fn advance_frame(by: Duration) {
        if let Some((at, age)) = FRAME_NOW.get() {
            FRAME_NOW.set(Some((at, age + by)));
        }
    }
    #[cfg(test)]
    pub(super) fn release_frame() {
        FRAME_NOW.set(None);
    }
    #[cfg(test)]
    pub(super) fn frame_now() -> Instant {
        FRAME_NOW
            .get()
            .map_or_else(Instant::now, |(at, age)| at + age)
    }
}

/// How long ago `start` is on the animation clock: the real time, or the frozen age under
/// [`freeze`] (dev builds and tests) for what began after the freeze; what was already on screen
/// keeps its real age, so it stays settled. Every animation reads its age here.
pub fn since(start: Instant) -> Duration {
    #[cfg(any(test, feature = "dev-seed", feature = "devtools"))]
    if let Some((age, since_when)) = dev_clock::frozen()
        && start >= since_when
    {
        return age;
    }
    start.elapsed()
}

/// The animation clock's now: a start for something that begins on this frame.
pub fn now() -> Instant {
    Instant::now()
}

/// Dev builds and tests: freezes every animation at `at` since it began (None: back to real time).
/// Only what begins after the first freeze is pinned: a surface that was already settled stays so. Not in
/// release builds.
#[cfg(any(test, feature = "dev-seed", feature = "devtools"))]
pub fn freeze(at: Option<Duration>) {
    dev_clock::set(at);
}
/// Test-only: pin the clock a leg's first-paint guard reads, then step it by
/// hand. The animation clock itself is separate (`freeze`).
#[cfg(test)]
pub fn hold_frame_clock() {
    dev_clock::hold_frame();
}

/// Advance the held first-paint clock. A no-op when it is not held.
#[cfg(test)]
pub fn advance_frame_clock(by: Duration) {
    dev_clock::advance_frame(by);
}

/// Return the first-paint guard to wall time.
#[cfg(test)]
pub fn release_frame_clock() {
    dev_clock::release_frame();
}

/// The clock a leg stamps its first paint with: wall time in the app, the
/// held test clock when a test has pinned it.
pub(crate) fn frame_now() -> Instant {
    #[cfg(test)]
    {
        dev_clock::frame_now()
    }
    #[cfg(not(test))]
    {
        web_time::Instant::now()
    }
}

/// Dev builds: the clock is frozen, so animations keep asking for frames (the page can change the
/// frozen time at any moment and must repaint). False in release builds.
pub fn frozen() -> bool {
    #[cfg(any(test, feature = "dev-seed", feature = "devtools"))]
    {
        dev_clock::frozen().is_some()
    }
    #[cfg(not(any(test, feature = "dev-seed", feature = "devtools")))]
    {
        false
    }
}

/// The ink a word gets while it changes line: full on its old or its new row, and at most 0.05
/// once it is more than a quarter row from either, so a word crossing the paragraph never shows
/// readable text over another line (glyph cascade v2 §3.3). A word that keeps its row is always
/// full: `y` equals both anchors. The same function fades a re-wrap and a text drag, and its
/// backgrounds and underlines read the value their glyphs painted with.
pub fn ink_fade(y: f32, y_old: f32, y_new: f32, row: f32) -> f32 {
    let row = row.max(1.);
    let off = (y - y_old).abs().min((y - y_new).abs());
    let gone = (4. * off / row).min(1.);
    0.05 + 0.95 * (1. - gone)
}
/// The ink a *streaming* glyph gets while it changes line (slice 1b, glyph-flow §3a):
/// full on its old or its new row, falling linearly to a 0.40 floor ¼ row from the
/// nearer row and flat beyond. The glyph travels in the leading between the rows,
/// where tight leading makes its ink box touch the rows it passes; the light floor
/// is the only ink it may carry while crossing resting text (limit L9), and it
/// returns to full as it settles into its own slot. Word-table glides keep
/// [`ink_fade`]'s 0.05 floor.
pub fn stream_ink(y: f32, y_old: f32, y_new: f32, row: f32) -> f32 {
    let row = row.max(1.);
    let off = (y - y_old).abs().min((y - y_new).abs());
    let gone = (4. * off / row).min(1.);
    0.40 + 0.60 * (1. - gone)
}
/// A word leg's progress `q` in `[0, 1]`: 1 minus the travel still remaining, projected on the
/// travel direction. One shared clock per word leg, no per-letter delay anywhere.
pub(crate) fn flow_q(remaining: (f32, f32), delta: (f32, f32)) -> f32 {
    let len2 = delta.0 * delta.0 + delta.1 * delta.1;
    if len2 < 0.25 {
        return 1.;
    }
    1. - ((remaining.0 * delta.0 + remaining.1 * delta.1) / len2).clamp(0., 1.)
}

/// Variant G ("stream through the wrap"), slice 1b corridor path (glyph-flow §3a): a
/// line-changing cluster's painted place at progress `q` (derived from the word leg's
/// `remaining` offset, shared clock — no per-letter delay). The cluster dips from its
/// old row into the leading below it at its own `x` (`dip = row / 2` toward the target
/// row), travels in the gap past the line end (`edge_from` when moving down, the column
/// start 0 when moving up), runs the corner leg in the gap, returns in the gap on the
/// target row's side, and settles vertically into its slot at `to.x`. Adjacent rows
/// share the one corridor midway between them; multi-row travel hugs each row by
/// `dip` and crosses intermediate rows at the edge `x`, past the line ends. No leg
/// runs along an ink row, so no letter passes over still-placed words at full ink.
/// Position is by arc length along that path at fraction `q`, so each glyph's speed
/// differs with its own path length and letters stream through the wrap point one
/// after another. Paint clipping at the column edges (the element bounds) keeps the
/// corner leg from spilling into the margin. At `q = 0` this is `from`, at `q = 1` it
/// is `to`.
pub fn stream_point(
    from: (f32, f32),
    to: (f32, f32),
    remaining: (f32, f32),
    edge_from: f32,
    edge_to: f32,
    row: f32,
) -> (f32, f32) {
    let delta = (from.0 - to.0, from.1 - to.1);
    let q = flow_q(remaining, delta);
    if (to.1 - from.1).abs() < 0.5 {
        return (from.0 + (to.0 - from.0) * q, from.1 + (to.1 - from.1) * q);
    }
    let row = row.max(1.);
    let dip = (row * 0.5).min((to.1 - from.1).abs() * 0.5);
    let pts = if to.1 > from.1 {
        [
            from,
            (from.0, from.1 + dip),
            (edge_from, from.1 + dip),
            (edge_to, to.1 - dip),
            (to.0, to.1 - dip),
            to,
        ]
    } else {
        [
            from,
            (from.0, from.1 - dip),
            (0., from.1 - dip),
            (0., to.1 + dip),
            (to.0, to.1 + dip),
            to,
        ]
    };
    let seg = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).abs() + (b.1 - a.1).abs();
    let lens = [
        seg(pts[0], pts[1]),
        seg(pts[1], pts[2]),
        seg(pts[2], pts[3]),
        seg(pts[3], pts[4]),
        seg(pts[4], pts[5]),
    ];
    let total: f32 = lens.iter().sum();
    if total < 0.25 {
        return (from.0 + (to.0 - from.0) * q, from.1 + (to.1 - from.1) * q);
    }
    let mut s = q * total;
    for i in 0..5 {
        if lens[i] < 0.25 {
            continue;
        }
        if s <= lens[i] {
            let t = (s / lens[i]).clamp(0., 1.);
            return (
                pts[i].0 + (pts[i + 1].0 - pts[i].0) * t,
                pts[i].1 + (pts[i + 1].1 - pts[i].1) * t,
            );
        }
        s -= lens[i];
    }
    to
}

/// How much motion plays (design/motion.md, "Levels").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The static end state: no fade, no travel, no spring, no stagger, no Delu moment, and no
    /// frame asked for. The OS reduced-motion setting maps here, over any setting.
    Off,
    /// Short ease-outs: a fade and at most an 8 px nudge, no overshoot, no stagger, no Delu moment,
    /// and the graph drawn settled.
    Gentle,
    /// Everything: springs with a little overshoot, staggered entrances, Delu's moments, the
    /// graph settle.
    Playful,
}

const OFF_CODE: u8 = 0;
const GENTLE_CODE: u8 = 1;
const PLAYFUL_CODE: u8 = 2;

impl Level {
    fn code(self) -> u8 {
        match self {
            Self::Off => OFF_CODE,
            Self::Gentle => GENTLE_CODE,
            Self::Playful => PLAYFUL_CODE,
        }
    }
    fn from_code(code: u8) -> Self {
        match code {
            OFF_CODE => Self::Off,
            GENTLE_CODE => Self::Gentle,
            _ => Self::Playful,
        }
    }
}

/// Settings › Motion (design/motion.md, "Levels"); Playful is the default.
#[cfg(not(test))]
static PREF: AtomicU8 = AtomicU8::new(PLAYFUL_CODE);
/// The system asks for reduced motion (`prefers-reduced-motion` on the web).
#[cfg(not(test))]
static OS_REDUCED: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    // A test's own Motion setting and system preference, beside `TEST_LEVEL`:
    // a test running next to it cannot change its frame timing.
    static TEST_PREF: Cell<u8> = const { Cell::new(PLAYFUL_CODE) };
    static TEST_OS_REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// Records what the system asks for; read where the platform can say (`web.rs`, `main.rs`).
pub fn set_os_reduced(on: bool) {
    #[cfg(test)]
    {
        TEST_OS_REDUCED.with(|c| c.set(on));
    }
    #[cfg(not(test))]
    {
        OS_REDUCED.store(on, Ordering::Relaxed);
    }
}

/// Android's "Remove animations" switch, as the system reports it: the animator duration
/// scale is 0 when animations are removed and 1 (or more) otherwise. Pure, so the mapping
/// is a test; the JNI read lives in `android/power.rs`.
#[cfg_attr(
    not(any(test, target_os = "android")),
    expect(
        dead_code,
        reason = "android/power.rs reads it; other targets only test it"
    )
)]
pub fn os_reduced_for_scale(scale: i32) -> bool {
    scale == 0
}
/// Records the Motion setting (`settings::apply`).
pub fn set_level(level: Level) {
    #[cfg(test)]
    {
        TEST_PREF.with(|c| c.set(level.code()));
    }
    #[cfg(not(test))]
    {
        PREF.store(level.code(), Ordering::Relaxed);
    }
}
/// The Motion setting's level: "off" is Off, "low" is Gentle, and empty (the default) or the
/// older "high" is Playful. Pure, so the default is a test.
pub fn level_of_setting(setting: &str) -> Level {
    match setting {
        "off" => Level::Off,
        "low" => Level::Gentle,
        _ => Level::Playful,
    }
}
/// What a setting and the system's own preference come to: the system wins, and Off is Off.
fn level_of(os_reduced: bool, pref: Level) -> Level {
    if os_reduced { Level::Off } else { pref }
}
#[cfg(test)]
thread_local! {
    /// A test's own level, so tests that exercise Off/Gentle/Playful do not
    /// race each other through the process-wide setting.
    static TEST_LEVEL: Cell<Option<Level>> = const { Cell::new(None) };
}

/// Test-only: set this thread's level (`None` follows the real setting).
#[cfg(test)]
pub fn set_test_level(level: Option<Level>) {
    TEST_LEVEL.with(|c| c.set(level));
}

// Test-only: whether the animated re-wrap runs on this thread. Off by default: the many tests
// that read painted glyph positions assume a still layout between their frames; the re-wrap's
// own frame walks turn it on.
#[cfg(test)]
thread_local! {
    static TEST_REFLOW: Cell<bool> = const { Cell::new(false) };
}

/// Test-only: turn the animated re-wrap on or off for this thread.
#[cfg(test)]
pub fn set_reflow_for_test(on: bool) {
    TEST_REFLOW.with(|c| c.set(on));
}

/// Whether a width change glides its words. Always true in the app; in tests only when the test
/// asks (see [`set_reflow_for_test`]).
pub fn reflow_animates() -> bool {
    #[cfg(test)]
    {
        TEST_REFLOW.with(Cell::get)
    }
    #[cfg(not(test))]
    {
        true
    }
}

/// The level now: Off when the system asks for reduced motion (the hard override) or Paper
/// mode holds still (Auto saving power, or On), else the setting.
pub fn level() -> Level {
    let base = {
        #[cfg(test)]
        {
            match TEST_LEVEL.with(Cell::get) {
                Some(level) => level,
                None => level_of(
                    TEST_OS_REDUCED.with(Cell::get),
                    Level::from_code(TEST_PREF.with(Cell::get)),
                ),
            }
        }
        #[cfg(not(test))]
        {
            level_of(
                OS_REDUCED.load(Ordering::Relaxed),
                Level::from_code(PREF.load(Ordering::Relaxed)),
            )
        }
    };
    if super::paper::still() {
        Level::Off
    } else {
        base
    }
}
/// What the system asks for, where the platform can say; false elsewhere.
pub fn os_reduced() -> bool {
    #[cfg(target_family = "wasm")]
    {
        use wasm_bindgen::JsCast;
        // window.matchMedia("(prefers-reduced-motion: reduce)").matches, by name: no extra web-sys features
        let Some(win) = web_sys::window() else {
            return false;
        };
        let ask = || {
            let f = js_sys::Reflect::get(&win, &"matchMedia".into())
                .ok()?
                .dyn_into::<js_sys::Function>()
                .ok()?;
            let list = f
                .call1(&win, &"(prefers-reduced-motion: reduce)".into())
                .ok()?;
            js_sys::Reflect::get(&list, &"matches".into())
                .ok()?
                .as_bool()
        };
        ask().unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        crate::settings::mac_reduce_motion()
    }
    #[cfg(not(any(target_family = "wasm", target_os = "macos")))]
    {
        false
    }
}
/// Whether anything plays at all: Gentle or Playful. Off draws every surface at its end state.
pub fn animating() -> bool {
    level() != Level::Off
}
/// Whether the expressive layer plays: springs, stagger, Delu's moments, the graph settle. Playful only.
pub fn playful() -> bool {
    level() == Level::Playful
}

/// How far the travel of an [`Arrive`] starts from where it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Travel {
    /// No travel: a fade.
    None,
    /// From this many px away (x, y); negative is left or above.
    By(f32, f32),
    /// From its own height below (a sheet rising from the bottom edge).
    OwnHeight,
}

/// Which curve the travel follows (the spec's table in `docs/plans/motion-v2.md` §3.2). The fade is
/// always `ease_out`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Curve {
    /// `ease_out`: panels, pages, cards, and every Gentle arrival.
    Out,
    /// `ease_in`: a Gentle move that leaves.
    In,
    /// A spring with this damping ratio over the spec's duration: 0.6 is `spring_pop`, 0.62 a sheet
    /// (8.4 % overshoot), 0.70 a card, 0.72 a menu, 0.65 the graph camera, 0.42 Delu's hop. Gentle
    /// ignores it and eases out.
    Spring(f32),
}

impl Curve {
    /// How far through its travel the curve is at `t` (0 to 1); a spring passes 1 on the way.
    fn at(self, t: f32) -> f32 {
        match self {
            Curve::Out => ease_out(t),
            Curve::In => ease_in(t),
            Curve::Spring(zeta) => spring(zeta, t),
        }
    }
}

/// What an [`Arrive`] does: for how long, after what delay, from where, on which curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    dur: Duration,
    delay: Duration,
    travel: Travel,
    curve: Curve,
    /// The opacity it starts from (0 unless something of it was already on screen).
    seen: f32,
}

/// The longest a Gentle move runs: at most 200 ms, however long its Playful spec is.
const GENTLE_MAX: Duration = Duration::from_millis(200);
/// The most a Gentle move travels, px: enough to say where the thing came from, never a slide.
const GENTLE_SHIFT: f32 = 8.;

/// What one level makes of a spec: how long, after what delay, from where, on which curve.
#[derive(Debug, Clone, Copy)]
struct Run {
    dur: Duration,
    delay: Duration,
    travel: Travel,
    curve: Curve,
}

impl Spec {
    /// The spec as `level` plays it: Off is the end state, Gentle shortens, drops the delay and the
    /// spring, and nudges at most [`GENTLE_SHIFT`] px, Playful plays the spec as written.
    fn run(self, level: Level) -> Run {
        match level {
            Level::Off => Run {
                dur: Duration::ZERO,
                delay: Duration::ZERO,
                travel: Travel::None,
                curve: Curve::Out,
            },
            Level::Gentle => Run {
                dur: self.dur.min(GENTLE_MAX),
                delay: Duration::ZERO,
                travel: small(self.travel),
                curve: Curve::Out,
            },
            Level::Playful => Run {
                dur: self.dur,
                delay: self.delay,
                travel: self.travel,
                curve: self.curve,
            },
        }
    }
}

/// The Gentle version of `travel`: the same way, at most [`GENTLE_SHIFT`] px.
fn small(travel: Travel) -> Travel {
    fn at_most(v: f32) -> f32 {
        v.signum() * v.abs().min(GENTLE_SHIFT)
    }
    match travel {
        Travel::None => Travel::None,
        Travel::By(dx, dy) => Travel::By(at_most(dx), at_most(dy)),
        Travel::OwnHeight => Travel::By(0., GENTLE_SHIFT),
    }
}

/// One frame of an arrival: the opacity, how much of the travel is left (1 at the start, 0 at
/// rest, below 0 while a spring overshoots), and whether another frame is needed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// 0 to 1.
    pub opacity: f32,
    /// The share of the travel still to go.
    pub left: f32,
    /// Not at rest yet.
    pub moving: bool,
}

impl Frame {
    /// The end state: fully there, in place, asking for no frame.
    const REST: Frame = Frame {
        opacity: 1.,
        left: 0.,
        moving: false,
    };
}

/// The frame of `spec` at `elapsed` since it first drew, at the given level. Pure, so the rule
/// "every arrival ends" is a test.
pub fn frame(spec: Spec, elapsed: Duration, level: Level) -> Frame {
    if level == Level::Off {
        return Frame::REST;
    }
    let Run {
        dur,
        delay,
        travel,
        curve,
    } = spec.run(level);
    let Some(run) = elapsed.checked_sub(delay) else {
        return Frame {
            opacity: spec.seen,
            left: if travel == Travel::None { 0. } else { 1. },
            moving: true,
        };
    };
    if dur.is_zero() || run >= dur {
        return Frame::REST;
    }
    let t = run.as_secs_f32() / dur.as_secs_f32();
    Frame {
        opacity: spec.seen + (1. - spec.seen) * ease_out(t),
        left: if travel == Travel::None {
            0.
        } else {
            1. - curve.at(t)
        },
        moving: true,
    }
}

/// Whether a frame at `now` still needs another: an arrival in flight, or a dev clock that can turn
/// under a settled one. Off never asks.
fn needs_frame(now: Frame, level: Level) -> bool {
    level != Level::Off && (now.moving || frozen())
}

/// The frame of a surface leaving, `progress` of the way: the arrival backwards, on `ease_in`.
fn leave_frame(spec: Spec, progress: f32, level: Level) -> Frame {
    if level == Level::Off {
        return Frame {
            opacity: 0.,
            left: 0.,
            moving: false,
        };
    }
    let e = ease_in(progress);
    Frame {
        opacity: 1. - e,
        left: if spec.run(level).travel == Travel::None {
            0.
        } else {
            e
        },
        moving: progress < 1.,
    }
}

/// Where a surface that can leave stands (see [`presence`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Presence {
    /// Open: draw it as usual.
    Open,
    /// Its state says closed but it is still on its way out, this far along (0 to 1): keep drawing
    /// it, pass the progress to [`Arrive::leave`].
    Leaving(f32),
    /// Gone: draw nothing.
    Closed,
}

impl Presence {
    /// Draw it (open or leaving).
    pub fn shown(self) -> bool {
        self != Self::Closed
    }
    /// How far along its exit is, if it is leaving.
    pub fn leaving(self) -> Option<f32> {
        match self {
            Self::Leaving(p) => Some(p),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Open,
    Leaving(Instant),
}

/// One step of a surface's presence: what it is now, given what it was and whether its state says open.
fn step(
    slot: &mut Option<Slot>,
    open: bool,
    level: Level,
    age: impl FnOnce(Instant) -> Duration,
    now: Instant,
) -> Presence {
    if open {
        *slot = Some(Slot::Open);
        return Presence::Open;
    }
    // Off has no exit to show: the surface is gone on the frame its state says so.
    if level == Level::Off {
        *slot = None;
        return Presence::Closed;
    }
    match *slot {
        None => Presence::Closed,
        Some(Slot::Open) => {
            *slot = Some(Slot::Leaving(now));
            Presence::Leaving(0.)
        }
        Some(Slot::Leaving(at)) => {
            let t = age(at).as_secs_f32() / EXIT.as_secs_f32();
            if t >= 1. {
                *slot = None;
                Presence::Closed
            } else {
                Presence::Leaving(t)
            }
        }
    }
}

thread_local! {
    /// Surfaces that were open on their last frame (or are leaving). Bounded by [`MAX_SLOTS`].
    static SLOTS: std::cell::RefCell<std::collections::HashMap<(&'static str, u64), Slot>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}
/// More surfaces than this cannot be open at once; the table is cleared past it so it never grows.
const MAX_SLOTS: usize = 64;

/// Keeps a surface alive for its exit. GPUI drops an element the frame its state says it is gone, so
/// the owner asks here each frame it renders, with its state (`open`) and a key (`kind`, plus a number
/// for one of many). It gets `Open`, then `Leaving(p)` for [`EXIT`] after the state flips (draw it
/// still and pass `p` to [`Arrive::leave`]), then `Closed`. The window asks for frames while it leaves.
/// Nothing is stored for a surface that is closed.
pub fn presence(kind: &'static str, n: u64, open: bool, window: &Window) -> Presence {
    let level = level();
    let p = SLOTS.with_borrow_mut(|m| {
        if m.len() >= MAX_SLOTS {
            m.clear();
        }
        let mut slot = m.get(&(kind, n)).copied();
        let now = Instant::now();
        let p = step(&mut slot, open, level, since, now);
        match slot {
            Some(s) => m.insert((kind, n), s),
            None => m.remove(&(kind, n)),
        };
        p
    });
    if matches!(p, Presence::Leaving(_))
        || (level != Level::Off && frozen() && SLOTS.with_borrow(|m| m.contains_key(&(kind, n))))
    {
        window.request_animation_frame();
    }
    p
}

/// The release spring: how far from rest a thing let go at `from` px is, `elapsed` after the finger
/// lifted. Playful lands it on `spring_soft` over [`MEDIUM`]; Gentle eases it back over [`SHORT`];
/// Off lets it go at once. None once it is at rest. At every level the thing still follows a finger;
/// only the settle differs.
#[cfg_attr(
    not(any(test, all(target_family = "wasm", feature = "dev-seed"))),
    expect(
        dead_code,
        reason = "web-only: the browser springs a released sheet back to rest, and only in dev-seed builds (A12-10)"
    )
)]
pub fn release(from: f32, elapsed: Duration) -> Option<f32> {
    release_at(level(), from, elapsed)
}

/// [`release`] at an explicit level, so the three settles are a test.
#[cfg_attr(
    all(target_family = "wasm", not(feature = "dev-seed"), not(test)),
    expect(
        dead_code,
        reason = "only called by release, which the dev-seed web build alone uses (A12-10)"
    )
)]
fn release_at(level: Level, from: f32, elapsed: Duration) -> Option<f32> {
    if from == 0. {
        return None;
    }
    match level {
        Level::Off => None,
        Level::Gentle => (elapsed < SHORT)
            .then(|| from * (1. - ease_out(elapsed.as_secs_f32() / SHORT.as_secs_f32()))),
        Level::Playful => (elapsed < MEDIUM)
            .then(|| from * (1. - spring_soft(elapsed.as_secs_f32() / MEDIUM.as_secs_f32()))),
    }
}

/// The phone drawer's flow: how far it is (0 closed, 1 open) `elapsed` after it was let go at
/// `from` with `v0` (drawer widths a second, positive opening). A critically damped settle: it
/// may turn once but never passes `to`, so a tapped or released drawer flows into place instead
/// of bouncing (owner, 6 Dec 2026); None once it has landed. `v0` is clamped so the release speed
/// cannot carry it past the target, and to [`FLOW_MAX_SPEED`] either way.
pub fn drawer_flow(from: f32, to: f32, v0: f32, elapsed: Duration, over: Duration) -> Option<f32> {
    let (from, to) = (from.clamp(0., 1.), to.clamp(0., 1.));
    if over.is_zero() {
        return None;
    }
    if (from - to).abs() < 1e-4 && v0.abs() < 1e-3 && elapsed.as_secs_f32() > 0. {
        return None;
    }
    if elapsed >= over {
        return None;
    }
    let t = elapsed.as_secs_f32();
    // eight time constants: at `over` the envelope is under 0.04 % of the distance
    let w = 8. / over.as_secs_f32();
    let a = from - to;
    let v0 = v0.clamp(-FLOW_MAX_SPEED, FLOW_MAX_SPEED);
    let v0 = if to > from {
        v0.min(w * (to - from))
    } else if to < from {
        v0.max(-w * (from - to))
    } else {
        v0
    };
    let b = v0 + w * a;
    let x = to + (a + b * t) * (-w * t).exp();
    Some(x.clamp(0., 1.))
}

/// The fastest the drawer is let to be thrown by a finger, in widths a second (a flick over its
/// own width in a quarter second). The settle turns rather than passes its target beyond this.
pub const FLOW_MAX_SPEED: f32 = 4.;
/// The finger's speed (drawer widths a second) at which the dragged edge bows all of [`BEND`].
pub const DRAG_BEND_FULL: f32 = 2.5;

/// How far the drawer's leading edge bows into the page while a finger drags it at `v` widths a
/// second: nothing while the finger is still, [`BEND`] at [`DRAG_BEND_FULL`] and beyond. The edge
/// settles flat as the speed goes (T3's page turned down, following the hand).
pub fn drag_bend(v: f32) -> f32 {
    (v.abs() / DRAG_BEND_FULL).clamp(0., 1.) * BEND
}

/// Wraps a surface so that it arrives: it fades in and, at the Full level, travels into place.
/// The animation runs once, from the first frame the element (by its id) is drawn, and starts
/// again only after a frame without it. The child is laid out at its final place from the first
/// frame and takes focus and clicks at once; while it runs the window asks for frames, and stops
/// when it ends.
pub struct Arrive {
    id: ElementId,
    child: Option<AnyElement>,
    spec: Spec,
    now: Frame,
    /// Where the level moves it from: [`Travel`] as this level plays it (Gentle's nudge is smaller).
    moved: Travel,
    /// Set by [`Arrive::leave`]: the surface is on its way out, this far along (0 to 1).
    leaving: Option<f32>,
    /// An explicit start that outlives the element's state (see [`note_arrive`]).
    started: Option<Instant>,
    /// Tests: play at this level without touching the process-wide setting.
    #[cfg(test)]
    forced: Option<Level>,
}

/// A note opening: it fades up from a third seen over [`SHORT`], from an explicit start the
/// caller keeps (the workspace, not the element state, which a cached editor's replay sweeps).
pub fn note_arrive(id: impl Into<ElementId>, start: Instant, child: impl IntoElement) -> Arrive {
    arrive(id, child).over(SHORT).seen(NOTE_SEEN).started(start)
}

/// How opaque a note is `start` after it opened: 1 once the one-shot fade is over, and at every
/// level Off. Read with the same spec [`note_arrive`] paints.
#[cfg(any(test, feature = "debug-api"))]
pub fn note_arrive_frame(start: Instant) -> Frame {
    frame(
        Spec {
            dur: SHORT,
            delay: Duration::ZERO,
            travel: Travel::None,
            curve: Curve::Out,
            seen: NOTE_SEEN,
        },
        since(start),
        level(),
    )
}

/// Where a note's opening fade begins (design: "a third seen").
const NOTE_SEEN: f32 = 0.35;

/// `child` arriving with a fade over [`MEDIUM`]; add travel with [`Arrive::from`].
pub fn arrive(id: impl Into<ElementId>, child: impl IntoElement) -> Arrive {
    Arrive {
        id: id.into(),
        child: Some(child.into_any_element()),
        spec: Spec {
            dur: MEDIUM,
            delay: Duration::ZERO,
            travel: Travel::None,
            curve: Curve::Out,
            seen: 0.,
        },
        now: Frame {
            opacity: 1.,
            left: 0.,
            moving: false,
        },
        moved: Travel::None,
        leaving: None,
        started: None,
        #[cfg(test)]
        forced: None,
    }
}

impl Arrive {
    /// The level this arrival plays at: the test override, else the process's.
    fn level_here(&self) -> Level {
        #[cfg(test)]
        if let Some(level) = self.forced {
            return level;
        }
        level()
    }
    /// Tests: play at `level` without touching the process-wide setting.
    #[cfg(test)]
    pub(crate) fn forced_level(mut self, level: Level) -> Self {
        self.forced = Some(level);
        self
    }
    /// [`Arrive::leave`] when `progress` is Some (the value from [`Presence::leaving`]).
    pub fn leave_if(self, progress: Option<f32>) -> Self {
        match progress {
            Some(p) => self.leave(p),
            None => self,
        }
    }
    /// Start from this instant instead of element state: a surface whose view can replay from a
    /// cache must keep its start with the caller, or a later re-render starts it again.
    pub fn started(mut self, start: Instant) -> Self {
        self.started = Some(start);
        self
    }
    /// The surface is leaving, `progress` of the way (0 to 1, from [`presence`]): it fades out on
    /// `ease_in` and, at the Full level, travels back to where it came from. Hit areas stay where they are.
    pub fn leave(mut self, progress: f32) -> Self {
        self.leaving = Some(progress.clamp(0., 1.));
        self
    }
    /// Travels from (dx, dy) px away.
    pub fn from(mut self, dx: f32, dy: f32) -> Self {
        self.spec.travel = Travel::By(dx, dy);
        self
    }
    /// Travels as [`Travel`] says.
    pub fn travel(mut self, travel: Travel) -> Self {
        self.spec.travel = travel;
        self
    }
    /// Takes this long.
    pub fn over(mut self, dur: Duration) -> Self {
        self.spec.dur = dur;
        self
    }
    /// Starts after this long (a stagger); invisible until then.
    pub fn after(mut self, delay: Duration) -> Self {
        self.spec.delay = delay;
        self
    }
    /// Row `i` of a list: starts [`STAGGER`] after the row before, up to [`STAGGER_STEPS`].
    pub fn staggered(self, i: usize) -> Self {
        // at most 6 steps, so the cast cannot truncate
        self.after(STAGGER * i.min(STAGGER_STEPS) as u32)
    }
    /// Starts at this opacity instead of 0: for a thing that was already partly on screen (a
    /// margin note opening into its card), so its words do not blink.
    pub fn seen(mut self, opacity: f32) -> Self {
        self.spec.seen = opacity.clamp(0., 1.);
        self
    }
    /// Travels on a spring over [`POP`]: for small marks. `spring_pop` (damping ratio 0.6, 9 %).
    pub fn pop(mut self) -> Self {
        self.spec.curve = Curve::Spring(0.6);
        self.spec.dur = POP;
        self
    }
    /// Travels on a spring with this damping ratio over the spec's duration (motion-v2 §3.2: 0.62 a
    /// sheet or the drawer, 0.70 a card, 0.72 a menu or the palette). Gentle ignores it and eases
    /// out; Off does not move.
    pub fn spring(mut self, zeta: f32) -> Self {
        self.spec.curve = Curve::Spring(zeta.clamp(0.05, 0.99));
        self
    }
}

/// A reversible 0→1 move for a layout transition that can be retargeted mid-flight (motion-v2 step
/// 3, design/motion.md "Shell"). `shown` is the settled layout; `p` is how far it has travelled
/// toward the other state, in either direction, so the page's offset and the sidebar's slide read
/// one number. A second target turns the move around from the current `p` (Zed's `with_animation`
/// keeps position and velocity across a retarget, `vendor/zed/crates/gpui/src/elements/animation.rs`);
/// Off lands at once, and the move asks for no frame once it has landed.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    shown: bool,
    p: f32,
    run: Option<Move>,
    /// Tests: play at this level without touching the process-wide setting.
    #[cfg(test)]
    forced: Option<Level>,
}

/// One leg of a [`Progress`]: from `from` to `to` (0 or 1) on `curve`, over `dur`.
#[derive(Debug, Clone, Copy)]
struct Move {
    from: f32,
    to: f32,
    at: Instant,
    dur: Duration,
    curve: Curve,
}

impl Default for Progress {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Progress {
    /// A progress settled at `shown`, with nothing in flight.
    pub fn new(shown: bool) -> Self {
        Self {
            shown,
            p: 0.,
            run: None,
            #[cfg(test)]
            forced: None,
        }
    }
    /// The layout the move settles from: the sidebar's room is in it, or it is not.
    pub fn shown(&self) -> bool {
        self.shown
    }
    /// How far from `shown`, 0 to 1. The room's curves never pass 1: a shrink or a grow is one
    /// flow, not a bounce (owner, 6 Dec 2026).
    pub fn p(&self) -> f32 {
        self.p
    }
    /// A leg is in flight: the window must ask for the next frame.
    pub fn moving(&self) -> bool {
        self.run.is_some()
    }
    /// Lands at `shown` with no move (a layout reason, startup, or Off).
    pub fn snap(&mut self, shown: bool) {
        self.shown = shown;
        self.p = 0.;
        self.run = None;
    }
    /// The level this move plays at: the test override, else the process's.
    fn level_here(self) -> Level {
        #[cfg(test)]
        if let Some(level) = self.forced {
            return level;
        }
        level()
    }
    /// Tests: play at `level` without touching the process-wide setting.
    #[cfg(test)]
    pub(crate) fn forced_level(mut self, level: Level) -> Self {
        self.forced = Some(level);
        self
    }
    /// Starts toward `target` (or turns an earlier move around from where it is). Off snaps.
    pub fn step(&mut self, target: bool) {
        let level = self.level_here();
        if level == Level::Off {
            self.snap(target);
            return;
        }
        let to = if target != self.shown { 1. } else { 0. };
        if self.run.as_ref().is_some_and(|r| r.to == to) {
            return self.advance();
        }
        if to == self.p {
            self.run = None;
            return;
        }
        let (dur, curve) = match level {
            Level::Gentle if target => (SIDEBAR_IN, Curve::Out),
            Level::Gentle => (SIDEBAR_OUT, Curve::In),
            // Both directions ease out: a room that shrank or grew must not overshoot its place
            // (the page, its text and the margin cards read as one sheet of paper).
            _ => (SIDEBAR_MOVE, Curve::Out),
        };
        // a retarget covers less ground than a full toggle: keep roughly the same speed
        let span = (to - self.p).abs().clamp(0.35, 1.);
        self.run = Some(Move {
            from: self.p,
            to,
            at: Instant::now(),
            dur: dur.mul_f32(span),
            curve,
        });
        self.advance();
    }
    /// Advances an in-flight move by the animation clock. Lands at the target, flipping `shown`
    /// when it reaches the far side, so the settle and the next layout happen on this frame.
    pub fn advance(&mut self) {
        let Some(run) = self.run else { return };
        let t = since(run.at).as_secs_f32() / run.dur.as_secs_f32();
        if t < 1. {
            self.p = run.from + (run.to - run.from) * run.curve.at(t);
            return;
        }
        self.p = run.to;
        self.run = None;
        if self.p >= 1. {
            self.shown = !self.shown;
            self.p = 0.;
        }
    }
}

/// A reversible presence for a page that replaces the place it was opened from (Settings): how
/// shown it is, 0 gone to 1 fully there. It arrives on `ease_out` over [`MEDIUM`] and leaves on `ease_in`
/// over [`EXIT`] (design/motion.md, "Navigation": Settings fades out while the place underneath is
/// drawn at once); Gentle keeps the fade shorter, and Off is the end state on the frame of the
/// change. A change of target turns an in-flight fade around from its current value, so a close
/// mid-open, or an open mid-close, never jumps (motion.md §3 rule 3). The caller draws
/// [`Fade::frame`]: an opacity and a paint offset, never a layout. The caller draws the place it
/// returns to at the fade's complement, so the exit is the arrival read backwards.
#[derive(Debug, Clone, Copy)]
pub struct Fade {
    p: f32,
    /// How far below its place the page is painted, px. A fresh arrival starts at the travel and
    /// settles to 0; a close from rest has none, and one that interrupts an arrival finishes the
    /// short rise it had left instead of reversing it (design/motion.md: Settings leaves with no
    /// travel). Never above the start, so no frame of a turn moves backwards.
    dy: f32,
    run: Option<Move>,
    dy_run: Option<Move>,
    /// Tests: play at this level without touching the process-wide setting.
    #[cfg(test)]
    forced: Option<Level>,
}

impl Fade {
    /// At `shown` (1) or gone (0), with nothing in flight.
    pub fn new(shown: bool) -> Self {
        Self {
            p: if shown { 1. } else { 0. },
            dy: 0.,
            run: None,
            dy_run: None,
            #[cfg(test)]
            forced: None,
        }
    }
    /// The level this fade plays at: the test override, else the process's.
    fn level_here(self) -> Level {
        #[cfg(test)]
        if let Some(level) = self.forced {
            return level;
        }
        level()
    }
    /// Tests: play at `level` without touching the process-wide setting.
    #[cfg(test)]
    pub(crate) fn forced_level(mut self, level: Level) -> Self {
        self.forced = Some(level);
        self
    }
    /// The arrival's travel at this level, px: [`SHIFT_L`], or Gentle's 8.
    fn travel(self) -> f32 {
        if self.level_here() == Level::Gentle {
            GENTLE_SHIFT
        } else {
            SHIFT_L
        }
    }
    /// How shown it is, 0 to 1.
    pub fn p(&self) -> f32 {
        self.p.clamp(0., 1.)
    }
    /// A leg is in flight: the window must ask for the next frame.
    pub fn moving(&self) -> bool {
        self.run.is_some() || self.dy_run.is_some()
    }
    /// Here now, with no move (Off, or a first frame that must not animate).
    pub fn snap(&mut self, shown: bool) {
        self.p = if shown { 1. } else { 0. };
        self.dy = 0.;
        self.run = None;
        self.dy_run = None;
    }
    /// Starts toward `shown` (or turns an earlier fade around from where it is). Off snaps.
    pub fn step(&mut self, shown: bool) {
        let level = self.level_here();
        if level == Level::Off {
            self.snap(shown);
            return;
        }
        let to = if shown { 1. } else { 0. };
        if self.run.as_ref().is_some_and(|r| r.to == to) {
            return self.advance();
        }
        // nothing to fade this frame: only the last of an interrupted arrival's rise may be left
        if to == self.p && self.run.is_none() {
            return self.advance();
        }
        let fresh = self.p == 0. && self.run.is_none();
        // a turn covers less ground than a whole arrival: keep roughly the same speed
        let span = (to - self.p).abs().clamp(0.35, 1.);
        let dur = if shown {
            let dur = if level == Level::Gentle {
                MEDIUM.min(GENTLE_MAX)
            } else {
                MEDIUM
            };
            dur.mul_f32(span)
        } else {
            EXIT.mul_f32(span)
        };
        let now = Instant::now();
        self.run = Some(Move {
            from: self.p,
            to,
            at: now,
            dur,
            curve: if shown { Curve::Out } else { Curve::In },
        });
        // the travel: a fresh arrival starts at the level's length; anything else only finishes
        // whatever rise is left, so the exit itself never moves the page
        if shown && fresh && self.dy_run.is_none() {
            self.dy = self.travel();
        }
        if self.dy > 0. {
            self.dy_run = Some(Move {
                from: self.dy,
                to: 0.,
                at: now,
                dur,
                curve: if shown { Curve::Out } else { Curve::In },
            });
        }
        self.advance();
    }
    /// Advances an in-flight fade by the animation clock. Lands on the target on its frame.
    pub fn advance(&mut self) {
        if let Some(run) = self.run {
            let t = since(run.at).as_secs_f32() / run.dur.as_secs_f32();
            if t < 1. {
                self.p = run.from + (run.to - run.from) * run.curve.at(t);
            } else {
                self.p = run.to;
                self.run = None;
            }
        }
        if let Some(run) = self.dy_run {
            let t = since(run.at).as_secs_f32() / run.dur.as_secs_f32();
            if t < 1. {
                self.dy = run.from + (run.to - run.from) * run.curve.at(t);
            } else {
                self.dy = run.to;
                self.dy_run = None;
            }
        }
    }
    /// What to draw: the opacity, and how far below its place the page is painted. Paint only.
    pub fn frame(&self) -> (f32, f32) {
        (self.p(), self.dy)
    }
}

/// A reversible presence for a popover (a menu, a dropdown, a list under a button): how shown it
/// is, 0 gone to 1 open. A fresh opening drops [`SHIFT_S`] into place on the menu spring (ζ 0.72
/// over [`MEDIUM`]); leaving goes back through the same [`SHIFT_S`] while it fades, over [`EXIT`]
/// on `ease_in` (design/motion.md, "Slash menu and menus"). Either direction turns around from
/// where it is, so a close mid-open or an open mid-close never jumps (motion.md §3 rule 3).
/// Gentle drops the spring (its 4 px sits inside the Gentle nudge); Off is the end state. Paint
/// only.
#[derive(Debug, Clone, Copy)]
pub struct MenuShow {
    p: f32,
    run: Option<Move>,
    /// Tests: play at this level without touching the process-wide setting.
    #[cfg(test)]
    forced: Option<Level>,
}

impl MenuShow {
    /// At `shown` (1) or gone (0), with nothing in flight.
    pub fn new(shown: bool) -> Self {
        Self {
            p: if shown { 1. } else { 0. },
            run: None,
            #[cfg(test)]
            forced: None,
        }
    }
    /// The level this presence plays at: the test override, else the process's.
    fn level_here(self) -> Level {
        #[cfg(test)]
        if let Some(level) = self.forced {
            return level;
        }
        level()
    }
    /// Tests: play at `level` without touching the process-wide setting.
    #[cfg(test)]
    pub(crate) fn forced_level(mut self, level: Level) -> Self {
        self.forced = Some(level);
        self
    }
    /// How shown it is, 0 to 1 (a Playful spring may be a hair past 1 in `frame`).
    pub fn p(&self) -> f32 {
        self.p.clamp(0., 1.)
    }
    /// A leg is in flight: the window must ask for the next frame.
    pub fn moving(&self) -> bool {
        self.run.is_some()
    }
    /// Here now, with no move (Off, or a first frame that must not animate).
    pub fn snap(&mut self, shown: bool) {
        self.p = if shown { 1. } else { 0. };
        self.run = None;
    }
    /// Starts toward `shown` (or turns an earlier move around from where it is). Off snaps.
    pub fn step(&mut self, shown: bool) {
        let level = self.level_here();
        if level == Level::Off {
            self.snap(shown);
            return;
        }
        let to = if shown { 1. } else { 0. };
        if self.run.as_ref().is_some_and(|r| r.to == to) {
            return self.advance();
        }
        if to == self.p && self.run.is_none() {
            return;
        }
        // a turn covers less ground than a whole opening: keep roughly the same speed
        let span = (to - self.p).abs().clamp(0.35, 1.);
        let (dur, curve) = match (shown, level) {
            (true, Level::Gentle) => (MEDIUM.min(GENTLE_MAX), Curve::Out),
            (true, _) => (MEDIUM, Curve::Spring(0.72)),
            (false, _) => (EXIT, Curve::In),
        };
        self.run = Some(Move {
            from: self.p,
            to,
            at: Instant::now(),
            dur: dur.mul_f32(span),
            curve,
        });
        self.advance();
    }
    /// Advances an in-flight move by the animation clock. Lands on the target on its frame.
    pub fn advance(&mut self) {
        let Some(run) = self.run else { return };
        let t = since(run.at).as_secs_f32() / run.dur.as_secs_f32();
        if t < 1. {
            self.p = run.from + (run.to - run.from) * run.curve.at(t);
            return;
        }
        self.p = run.to;
        self.run = None;
    }
    /// What to draw: the opacity, and how far above its place it is painted (it drops in from
    /// [`SHIFT_S`] above and leaves the same way). Paint only.
    pub fn frame(&self) -> (f32, f32) {
        (self.p(), -SHIFT_S * (1. - self.p))
    }
}

/// How far the sidebar's edge bows at progress `p` (T3, a page turned down): straight at rest, out to
/// [`BEND`] around a third of the way through, and straight again by 70 %, in either direction.
pub fn bend(p: f32) -> f32 {
    let c = (p / 0.7).clamp(0., 1.);
    (c * std::f32::consts::PI).sin() * BEND
}

/// Offsets `child` horizontally at prepaint: its layout, width and wrap stay as they are and only
/// the painted box moves. The same `window.with_element_offset` [`Arrive`] uses; transparent to
/// layout, so the child keeps its flex role (`vendor/zed/crates/gpui/src/window.rs`).
pub fn slide_x(dx: f32, child: impl IntoElement) -> PaintOffset {
    paint_shift(dx, 0., 1., child)
}

/// Fades and shifts `child` down by `dy` at prepaint, for a surface whose presence is a number of
/// its own ([`Fade`]): paint only, so nothing is laid out or re-wrapped per frame. The opacity is
/// set for prepaint too, as [`Arrive`] does, so anything the child defers is drawn with it.
pub fn fade_shift(dy: f32, opacity: f32, child: impl IntoElement) -> PaintOffset {
    paint_shift(0., dy, opacity, child)
}

/// A [`slide_x`] or [`fade_shift`] decided once per frame by the caller.
pub fn paint_shift(dx: f32, dy: f32, opacity: f32, child: impl IntoElement) -> PaintOffset {
    PaintOffset {
        child: Some(child.into_any_element()),
        dx,
        dy,
        opacity: opacity.clamp(0., 1.),
        mute: false,
    }
}

/// Draws `child` paint only: layout and paint unchanged, but it registers no hitboxes, so a
/// surface on its way out takes no clicks, hover or scroll and the place under it keeps them
/// (`Window::with_muted_hitboxes`). Used for a surface drawn for its exit (the consent sheet).
pub fn inert(child: impl IntoElement) -> PaintOffset {
    paint_shift(0., 0., 1., child).muted()
}

/// A paint-time offset and fade, decided once per frame by the caller.
pub struct PaintOffset {
    child: Option<AnyElement>,
    dx: f32,
    dy: f32,
    opacity: f32,
    /// Skip hitboxes for the child: see [`inert`].
    mute: bool,
}

impl PaintOffset {
    /// Skip hitboxes for the child this frame: a surface on its way out is paint only, and the
    /// place under it keeps the pointer (see [`inert`]).
    pub fn muted(mut self) -> Self {
        self.mute = true;
        self
    }
}

impl Element for PaintOffset {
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
            None => (window.request_layout(gpui::Style::default(), [], cx), None),
        }
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        if !self.mute && self.dx.abs() < 0.01 && self.dy.abs() < 0.01 && self.opacity >= 1. {
            child.prepaint(window, cx);
            return;
        }
        // the opacity is set for prepaint too, as `Div` does: anything the child defers is drawn with it
        let opacity = (self.opacity < 1.).then_some(self.opacity);
        let offset = point(px(self.dx), px(self.dy));
        let mut draw = |window: &mut Window| {
            window.with_element_offset(offset, |window| {
                window.with_element_opacity(opacity, |window| child.prepaint(window, cx))
            })
        };
        if self.mute {
            window.with_muted_hitboxes(draw);
        } else {
            draw(window);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        let opacity = (self.opacity < 1.).then_some(self.opacity);
        let mut draw = |window: &mut Window| {
            window.with_element_opacity(opacity, |window| child.paint(window, cx))
        };
        if self.mute {
            window.with_muted_hitboxes(draw);
        } else {
            draw(window);
        }
    }
}

impl Element for Arrive {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let spec = self.spec;
        let level = self.level_here();
        if let Some(p) = self.leaving {
            self.now = leave_frame(spec, p, level);
        } else if let Some(start) = self.started {
            self.now = frame(spec, since(start), level);
        } else if let Some(gid) = global_id {
            self.now = window.with_element_state(gid, |start: Option<Instant>, _| {
                let start = start.unwrap_or_else(Instant::now);
                (frame(spec, since(start), level), start)
            });
        }
        self.moved = spec.run(level).travel;
        if needs_frame(self.now, level) {
            window.request_animation_frame();
        }
        match self.child.take() {
            Some(mut child) => (child.request_layout(window, cx), Some(child)),
            None => (window.request_layout(gpui::Style::default(), [], cx), None),
        }
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        let left = self.now.left;
        let offset: Point<Pixels> = match self.moved {
            Travel::None => point(px(0.), px(0.)),
            Travel::By(dx, dy) => point(px(dx * left), px(dy * left)),
            Travel::OwnHeight => point(px(0.), bounds.size.height * left),
        };
        // the opacity is set for prepaint too, as `Div` does: anything the child defers is drawn with it
        let opacity = (self.now.opacity < 1.).then_some(self.now.opacity);
        // On its way out it is paint only: hitboxes muted, so presses belong to the
        // place under it (a leaving palette's scrim ate every press on the page
        // under it for the whole exit fade, window drags included).
        let mut draw = |window: &mut Window| {
            window.with_element_offset(offset, |window| {
                window.with_element_opacity(opacity, |window| child.prepaint(window, cx))
            })
        };
        if self.leaving.is_some() {
            window.with_muted_hitboxes(draw);
        } else {
            draw(window);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        let opacity = (self.now.opacity < 1.).then_some(self.now.opacity);
        let mut draw = |window: &mut Window| {
            window.with_element_opacity(opacity, |window| child.paint(window, cx))
        };
        if self.leaving.is_some() {
            window.with_muted_hitboxes(draw);
        } else {
            draw(window);
        }
    }
}

thread_local! {
    /// The theme blink: the old paper colour and when the theme changed.
    static VEIL: std::cell::Cell<Option<(gpui::Hsla, Instant)>> = const { std::cell::Cell::new(None) };
}

/// How opaque the theme blink's veil starts.
const VEIL_FROM: f32 = 0.7;

/// The theme changed on this frame: a flat veil in the old paper colour fades out (design/motion.md,
/// "Theme switch"). [`GENTLE_MAX`] at Gentle, [`MEDIUM`] at Playful, nothing at Off.
pub fn theme_blink(old_paper: gpui::Hsla) {
    if animating() {
        VEIL.set(Some((old_paper, Instant::now())));
    }
}

/// How long the veil takes at `level`; None at Off.
fn veil_dur(level: Level) -> Option<Duration> {
    match level {
        Level::Off => None,
        Level::Gentle => Some(GENTLE_MAX),
        Level::Playful => Some(MEDIUM),
    }
}

/// The veil's opacity `elapsed` after a theme change; None once it is over.
fn veil_opacity(elapsed: Duration, level: Level) -> Option<f32> {
    let dur = veil_dur(level)?;
    (elapsed < dur).then(|| VEIL_FROM * (1. - ease_out(elapsed.as_secs_f32() / dur.as_secs_f32())))
}

/// The theme blink's veil over the whole window while it fades; None at rest. It takes no clicks.
pub fn veil(window: &mut Window) -> Option<gpui::Div> {
    use gpui::Styled;
    let (color, at) = VEIL.get()?;
    let Some(opacity) = veil_opacity(since(at), level()) else {
        VEIL.set(None);
        return None;
    };
    window.request_animation_frame();
    Some(
        gpui::div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(color.opacity(opacity)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Styled;

    #[test]
    fn the_theme_veil_fades_and_ends_at_each_level() {
        assert!(
            (veil_opacity(Duration::ZERO, Level::Playful).unwrap_or(0.) - VEIL_FROM).abs() < 1e-3
        );
        assert!(veil_opacity(Duration::from_millis(120), Level::Playful).is_some_and(|o| o < 0.2));
        assert_eq!(veil_opacity(MEDIUM, Level::Playful), None);
        // Gentle is shorter, and Off has no veil at all
        assert!(veil_opacity(Duration::from_millis(100), Level::Gentle).is_some());
        assert_eq!(veil_opacity(GENTLE_MAX, Level::Gentle), None);
        assert_eq!(veil_opacity(Duration::ZERO, Level::Off), None);
    }

    #[test]
    fn paper_still_holds_the_level_off_whatever_the_setting() {
        use crate::design::paper::{PaperPref, PowerSignals};
        set_test_level(Some(Level::Playful));
        assert_eq!(level(), Level::Playful);
        // On: still, so Off even over a forced Playful.
        assert!(crate::design::paper::set(PaperPref::On, PowerSignals::NONE));
        assert_eq!(level(), Level::Off);
        // Auto waiting: the setting's level again.
        assert!(crate::design::paper::set(
            PaperPref::Auto,
            PowerSignals::NONE
        ));
        assert_eq!(level(), Level::Playful);
        // Auto saving power: Off.
        assert!(crate::design::paper::set_signals(PowerSignals {
            low_power: Some(true),
            hot: None,
        }));
        assert_eq!(level(), Level::Off);
        set_test_level(None);
        crate::design::paper::set(PaperPref::Auto, PowerSignals::NONE);
    }

    #[test]
    fn the_android_duration_scale_maps_only_zero_to_reduced() {
        assert!(os_reduced_for_scale(0));
        assert!(!os_reduced_for_scale(1));
        assert!(!os_reduced_for_scale(2));
        assert!(!os_reduced_for_scale(-1));
    }

    const CURVES: [fn(f32) -> f32; 6] = [
        ease_out,
        ease_in,
        ease_move,
        spring_soft,
        spring_pop,
        spring_hop,
    ];

    #[test]
    fn curves_start_at_0_and_end_at_1() {
        for f in CURVES {
            assert!(f(0.).abs() < 1e-3);
            assert!((f(1.) - 1.).abs() < 1e-3);
            // and stay there: an animation read late is at rest
            assert!((f(7.) - 1.).abs() < 1e-3);
        }
    }

    #[test]
    fn ease_out_is_quick_first_and_ease_in_slow_first() {
        assert!(ease_out(0.2) > 0.5);
        assert!(ease_in(0.2) < 0.1);
        assert!(ease_out(0.5) > ease_in(0.5));
        assert!((ease_move(0.5) - 0.5).abs() < 0.01);
    }

    #[test]
    fn beziers_never_overshoot() {
        for i in 0..=20 {
            let t = i as f32 / 20.;
            for f in [ease_out, ease_in, ease_move] {
                assert!((0. ..=1.001).contains(&f(t)), "{t}");
            }
        }
    }

    fn peak(f: impl Fn(f32) -> f32) -> f32 {
        (0..=1000).map(|i| f(i as f32 / 1000.)).fold(0., f32::max)
    }

    #[test]
    fn springs_overshoot_by_their_named_share_and_no_more() {
        assert!(
            (1.005..1.02).contains(&peak(spring_soft)),
            "{}",
            peak(spring_soft)
        );
        assert!(
            (1.07..1.11).contains(&peak(spring_pop)),
            "{}",
            peak(spring_pop)
        );
        assert!(
            (1.20..1.26).contains(&peak(spring_hop)),
            "{}",
            peak(spring_hop)
        );
    }

    #[test]
    fn the_tables_springs_overshoot_by_their_named_share() {
        // motion-v2.md §3.2: a sheet 8.4 %, a card 4.6 %, a menu 3.8 %, the camera 6.8 %
        for (zeta, low, high) in [
            (0.62, 1.07, 1.10),
            (0.70, 1.03, 1.06),
            (0.72, 1.03, 1.05),
            (0.65, 1.05, 1.08),
        ] {
            let p = peak(|t| spring(zeta, t));
            assert!((low..high).contains(&p), "zeta {zeta}: {p}");
        }
        // the graph's two, as the surfaces call them
        assert!((1.05..1.08).contains(&peak(spring_camera)));
        assert!((1.07..1.11).contains(&peak(spring_settle)));
    }

    #[test]
    fn the_stagger_is_45_ms_by_six() {
        assert_eq!(STAGGER, Duration::from_millis(45));
        assert_eq!(STAGGER_STEPS, 6);
        // row i waits i steps, and row 6 and every later one share the sixth
        let delay = |i| arrive("row", gpui::div()).staggered(i).spec.delay;
        assert_eq!(delay(0), Duration::ZERO);
        assert_eq!(delay(2), STAGGER * 2);
        assert_eq!(delay(6), STAGGER * 6);
        assert_eq!(delay(9), STAGGER * 6);
    }

    #[test]
    fn springs_have_settled_when_their_time_is_up() {
        for f in [spring_soft, spring_pop, spring_hop] {
            // no visible snap at the end: within half a percent just before 1
            assert!((f(0.999) - 1.).abs() < 0.005);
        }
    }

    #[test]
    fn tokens_are_finite_and_ordered() {
        assert!(
            MICRO < EXIT
                && EXIT < SHORT
                && SHORT < MEDIUM
                && MEDIUM < POP
                && POP < LONG
                && LONG < BEAT
                && BEAT < PEEK
                && PEEK < SETTLE
        );
        assert!(SETTLE <= Duration::from_millis(1500));
        const { assert!(NUDGE < HOP && HOP < SHIFT_S && SHIFT_S < SHIFT_M && SHIFT_M < SHIFT_L) };
    }

    fn spec(travel: Travel, curve: Curve, dur: Duration, delay: Duration) -> Spec {
        Spec {
            dur,
            delay,
            travel,
            curve,
            seen: 0.,
        }
    }

    #[test]
    fn an_arrival_starts_unseen_and_away_and_ends_at_rest() {
        let s = spec(Travel::By(0., 8.), Curve::Out, MEDIUM, Duration::ZERO);
        let first = frame(s, Duration::ZERO, Level::Playful);
        assert_eq!((first.opacity, first.left, first.moving), (0., 1., true));
        let mid = frame(s, Duration::from_millis(100), Level::Playful);
        assert!(mid.opacity > 0.5 && mid.left < 0.5 && mid.left > 0. && mid.moving);
        assert_eq!(
            frame(s, MEDIUM, Level::Playful),
            Frame {
                opacity: 1.,
                left: 0.,
                moving: false
            }
        );
        // every arrival ends: long after, no frame is asked for
        assert!(!frame(s, Duration::from_secs(3600), Level::Playful).moving);
    }

    #[test]
    fn off_is_the_end_state_at_every_elapsed_value_and_asks_for_no_frame() {
        let s = spec(Travel::OwnHeight, Curve::Spring(0.62), MEDIUM, STAGGER * 2);
        for ms in [0, 1, 40, 120, 240, 400, 3600] {
            let f = frame(s, Duration::from_millis(ms), Level::Off);
            assert_eq!(f, Frame::REST, "{ms}");
            assert!(!needs_frame(f, Level::Off), "{ms}");
        }
        // an exit is over before it starts, and no surface is kept for it
        assert_eq!(leave_frame(s, 0., Level::Off).opacity, 0.);
        // the OS reduced-motion setting maps to Off over any setting
        assert_eq!(level_of(true, Level::Playful), Level::Off);
        assert_eq!(level_of(true, Level::Gentle), Level::Off);
        assert_eq!(level_of(true, Level::Off), Level::Off);
        assert_eq!(level_of(false, Level::Gentle), Level::Gentle);
        assert_eq!(level_of(false, Level::Playful), Level::Playful);
    }

    #[test]
    fn gentle_fades_with_a_small_nudge_and_lands_without_overshoot() {
        let s = spec(Travel::By(0., 16.), Curve::Spring(0.6), LONG, STAGGER * 2);
        let first = frame(s, Duration::ZERO, Level::Gentle);
        assert_eq!((first.opacity, first.left, first.moving), (0., 1., true));
        // a stagger is a Playful thing: Gentle starts at once
        let early = frame(s, STAGGER, Level::Gentle);
        assert!(early.opacity > 0., "the delay is ignored at Gentle");
        let mid = frame(s, GENTLE_MAX / 2, Level::Gentle);
        assert!(mid.opacity > 0.5 && mid.moving);
        assert_eq!(frame(s, GENTLE_MAX, Level::Gentle), Frame::REST);
        // the whole run is an ease-out: never a spring's underside or overshoot
        let lefts: Vec<f32> = (0..=200)
            .map(|ms| frame(s, Duration::from_millis(ms), Level::Gentle).left)
            .collect();
        assert!(lefts.iter().all(|l| (0. ..=1.).contains(l)), "{lefts:?}");
        assert!(lefts.windows(2).all(|w| w[0] >= w[1] - 1e-6), "{lefts:?}");
        // and the travel it draws from is clamped to 8 px, in the same direction
        assert_eq!(small(Travel::By(0., 16.)), Travel::By(0., 8.));
        assert_eq!(small(Travel::By(-16., 0.)), Travel::By(-8., 0.));
        assert_eq!(small(Travel::OwnHeight), Travel::By(0., 8.));
        assert_eq!(small(Travel::None), Travel::None);
    }

    #[test]
    fn a_pop_overshoots_its_place_and_comes_back() {
        let s = spec(Travel::By(0., 8.), Curve::Spring(0.6), POP, Duration::ZERO);
        let lows = (0..320)
            .map(|ms| frame(s, Duration::from_millis(ms), Level::Playful).left)
            .fold(1., f32::min);
        assert!(lows < -0.05 && lows > -0.12, "{lows}");
        assert_eq!(frame(s, POP, Level::Playful).left, 0.);
        // Gentle plays the same mark as an ease-out, with no underside
        let gentle_lows = (0..=200)
            .map(|ms| frame(s, Duration::from_millis(ms), Level::Gentle).left)
            .fold(1., f32::min);
        assert_eq!(gentle_lows, 0.);
    }

    #[test]
    fn playful_honours_the_whole_duration_of_a_pure_fade() {
        let page = spec(Travel::None, Curve::Out, LONG, Duration::ZERO);
        let late = frame(page, SHORT, Level::Playful);
        assert!(late.moving && late.opacity < 1.);
        assert_eq!(frame(page, LONG, Level::Playful), Frame::REST);
        // Gentle shortens it to its own ceiling
        assert_eq!(frame(page, GENTLE_MAX, Level::Gentle), Frame::REST);
        // a zero-length arrival is at rest on the first frame
        let instant = spec(
            Travel::By(0., 8.),
            Curve::Out,
            Duration::ZERO,
            Duration::ZERO,
        );
        assert_eq!(frame(instant, Duration::ZERO, Level::Playful), Frame::REST);
    }

    #[test]
    fn a_staggered_row_waits_unseen_then_arrives_only_at_playful() {
        let s = spec(Travel::By(0., 4.), Curve::Out, SHORT, STAGGER * 3);
        let waiting = frame(s, Duration::from_millis(60), Level::Playful);
        assert_eq!((waiting.opacity, waiting.moving), (0., true));
        // Gentle has no stagger: the row is on its way on the first frame
        assert!(frame(s, Duration::from_millis(60), Level::Gentle).opacity > 0.);
        assert!(!frame(s, STAGGER * 3 + SHORT, Level::Playful).moving);
    }

    #[test]
    fn a_surface_stays_alive_for_its_exit_then_is_gone() {
        let t0 = Instant::now();
        let go = |slot: &mut Option<Slot>, open, level, now: Instant| {
            step(
                slot,
                open,
                level,
                |at| now.saturating_duration_since(at),
                now,
            )
        };
        let mut slot = None;
        assert_eq!(go(&mut slot, false, Level::Playful, t0), Presence::Closed);
        assert_eq!(go(&mut slot, true, Level::Playful, t0), Presence::Open);
        // the state flips: it starts leaving on this frame
        assert_eq!(
            go(&mut slot, false, Level::Playful, t0),
            Presence::Leaving(0.)
        );
        assert!(matches!(
            go(&mut slot, false, Level::Playful, t0 + EXIT / 2),
            Presence::Leaving(p) if (p - 0.5).abs() < 1e-3
        ));
        assert_eq!(
            go(&mut slot, false, Level::Playful, t0 + EXIT),
            Presence::Closed
        );
        // and nothing is kept for it
        assert!(slot.is_none());
        // opened again while leaving: it is simply open
        assert_eq!(go(&mut slot, true, Level::Playful, t0), Presence::Open);
        go(&mut slot, false, Level::Playful, t0);
        assert_eq!(
            go(&mut slot, true, Level::Playful, t0 + EXIT / 4),
            Presence::Open
        );
        // Gentle still shows the exit; Off drops the surface on the frame its state says gone
        assert_eq!(
            go(&mut slot, false, Level::Gentle, t0),
            Presence::Leaving(0.)
        );
        assert_eq!(
            go(&mut slot, false, Level::Off, t0 + Duration::from_millis(1)),
            Presence::Closed
        );
        assert!(slot.is_none());
    }

    #[test]
    fn leaving_fades_out_travels_back_and_ends() {
        let s = spec(Travel::OwnHeight, Curve::Out, MEDIUM, Duration::ZERO);
        let start = leave_frame(s, 0., Level::Playful);
        assert_eq!((start.opacity, start.left), (1., 0.));
        let end = leave_frame(s, 1., Level::Playful);
        assert_eq!((end.opacity, end.left, end.moving), (0., 1., false));
        // Gentle keeps a small nudge backwards; Off is gone at once
        assert_eq!(leave_frame(s, 0.7, Level::Gentle).left, ease_in(0.7));
        let gone = leave_frame(s, 0.7, Level::Off);
        assert_eq!((gone.opacity, gone.moving), (0., false));
        // slow first, like every exit
        assert!(leave_frame(s, 0.2, Level::Playful).opacity > 0.9);
    }

    #[test]
    fn a_release_springs_at_playful_eases_at_gentle_and_rests_at_off() {
        assert_eq!(release_at(Level::Playful, 80., Duration::ZERO), Some(80.));
        let mid = release_at(Level::Playful, 80., Duration::from_millis(60)).unwrap_or(0.);
        assert!(mid < 40. && mid > -10., "{mid}");
        assert_eq!(release_at(Level::Playful, 80., MEDIUM), None);
        assert_eq!(release_at(Level::Off, 80., Duration::ZERO), None);
        let gentle = release_at(Level::Gentle, 80., Duration::from_millis(80)).unwrap_or(0.);
        assert!(gentle > 0. && gentle < 80., "{gentle}");
        assert_eq!(release_at(Level::Gentle, 80., SHORT), None);
        assert_eq!(release_at(Level::Playful, 0., Duration::ZERO), None);
    }

    /// The mockup's own curves (design/mockup-motion.html: `cubic-bezier` and `spring(z)`), sampled at
    /// 10, 25, 50, 75 and 90 % with the same formulas in JS. The app must draw the curves the design shows.
    #[test]
    fn the_curves_match_the_mockup_at_five_points() {
        const AT: [f32; 5] = [0.1, 0.25, 0.5, 0.75, 0.9];
        let golden: [(fn(f32) -> f32, [f32; 5]); 6] = [
            (ease_out, [0.4944, 0.8256, 0.9718, 0.9977, 0.9999]),
            (ease_in, [0.0001, 0.0023, 0.0282, 0.1744, 0.5056]),
            (ease_move, [0.0089, 0.0708, 0.5000, 0.9292, 0.9911]),
            (spring_soft, [0.2226, 0.6978, 0.9931, 1.0087, 1.0034]),
            (spring_pop, [0.3968, 1.0191, 1.0272, 0.9929, 0.9995]),
            (spring_hop, [0.7286, 1.1941, 0.9741, 1.0015, 0.9980]),
        ];
        for (f, want) in golden {
            for (t, w) in AT.iter().zip(want) {
                assert!((f(*t) - w).abs() < 0.004, "{t}: {} vs {w}", f(*t));
            }
        }
    }

    #[test]
    fn a_frozen_clock_pins_every_age_and_thaws() {
        let before = Instant::now();
        freeze(Some(Duration::from_millis(80)));
        // began after the freeze
        let start = Instant::now();
        assert!(frozen());
        assert_eq!(since(start), Duration::from_millis(80));
        // already on screen: keeps its real age
        assert!(since(before) < Duration::from_millis(80));
        // a later freeze keeps the same start line
        freeze(Some(Duration::from_millis(120)));
        assert_eq!(since(start), Duration::from_millis(120));
        // an animation frozen mid-way is at its mid-way frame
        let s = spec(Travel::By(0., 8.), Curve::Out, MEDIUM, Duration::ZERO);
        let f = frame(s, since(start), Level::Playful);
        assert!(f.moving && f.opacity > 0. && f.opacity < 1.);
        freeze(None);
        assert!(!frozen());
        assert!(since(start) < Duration::from_millis(80));
    }

    /// A bare view whose only content is one arrival, to watch the frames it asks for. Zed's
    /// `AnimationElement` test drives `simulate_next_frame` the same way
    /// (`vendor/zed/crates/gpui/src/elements/animation.rs`, `test_paused_spring_resumes_with_its_velocity`).
    struct Probe {
        over: Duration,
        level: Level,
    }

    impl gpui::Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            arrive("frame-probe", gpui::div().size(px(8.)))
                .from(0., SHIFT_M)
                .over(self.over)
                .forced_level(self.level)
        }
    }

    #[gpui::test]
    fn an_arrival_at_rest_asks_for_no_frames(cx: &mut gpui::TestAppContext) {
        let next = |cx: &mut gpui::TestAppContext, window: &gpui::WindowHandle<Probe>| {
            window
                .update(cx, |_, window, cx| window.simulate_next_frame(cx))
                .unwrap()
        };
        // a surface already at its end state (a zero-length arrival) asks for none: idle draws stay at 0
        let idle = cx.open_window(gpui::size(px(40.), px(40.)), |_, _| Probe {
            over: Duration::ZERO,
            level: Level::Playful,
        });
        cx.run_until_parked();
        assert_eq!(next(cx, &idle), 0);
        // one in flight asks for the next frame, once per frame, while it moves (the clock is pinned
        // at its start so a slow machine cannot outlast the 400 ms fade)
        freeze(Some(Duration::ZERO));
        let moving = cx.open_window(gpui::size(px(40.), px(40.)), |_, _| Probe {
            over: LONG,
            level: Level::Playful,
        });
        cx.run_until_parked();
        assert!(next(cx, &moving) > 0);
        // Off is the end state on the first frame, even for an arrival that would still be moving:
        // nothing is asked for, at any frozen age
        for froze_at in [0, 120, 400] {
            freeze(Some(Duration::from_millis(froze_at)));
            let off = cx.open_window(gpui::size(px(40.), px(40.)), |_, _| Probe {
                over: LONG,
                level: Level::Off,
            });
            cx.run_until_parked();
            assert_eq!(next(cx, &off), 0, "Off at {froze_at} ms");
        }
        freeze(None);
    }

    #[test]
    fn the_sidebar_move_lands_or_slides_by_level() {
        // Off: the room is simply there, on the frame of the toggle
        let mut off = Progress::new(false).forced_level(Level::Off);
        off.step(true);
        assert_eq!((off.shown(), off.p(), off.moving()), (true, 0., false));
        off.step(false);
        assert_eq!((off.shown(), off.p(), off.moving()), (false, 0., false));

        // Gentle: 200 ms arriving on ease-out, 140 ms leaving on ease-in
        freeze(Some(Duration::ZERO));
        let mut gentle = Progress::new(false).forced_level(Level::Gentle);
        gentle.step(true);
        assert!((gentle.p(), gentle.moving()) == (0., true));
        freeze(Some(Duration::from_millis(100)));
        gentle.advance();
        assert!(gentle.p() > 0.5 && gentle.p() < 1., "{}", gentle.p());
        freeze(Some(Duration::from_millis(200)));
        gentle.advance();
        assert_eq!(
            (gentle.shown(), gentle.p(), gentle.moving()),
            (true, 0., false)
        );
        freeze(None);
    }

    #[test]
    fn the_playful_room_never_passes_its_place_and_lands() {
        // The page, its text column and the margin must never overshoot: a shrink or a grow is
        // one smooth flow, in either direction (owner, 6 Dec 2026).
        freeze(Some(Duration::ZERO));
        let mut p = Progress::new(false).forced_level(Level::Playful);
        p.step(true);
        assert_eq!((p.p(), p.moving()), (0., true));
        let mut last = 0.;
        for ms in [25, 75, 150, 225, 299] {
            freeze(Some(Duration::from_millis(ms)));
            p.advance();
            assert!(p.p() >= last, "the room went back at {ms} ms: {}", p.p());
            assert!(p.p() <= 1., "past its place at {ms} ms: {}", p.p());
            last = p.p();
        }
        freeze(Some(Duration::from_millis(300)));
        p.advance();
        assert_eq!((p.shown(), p.p(), p.moving()), (true, 0., false));
        // and out again, the same way
        p.step(false);
        let mut last = 0.;
        for ms in [25, 75, 150, 225, 299] {
            freeze(Some(Duration::from_millis(ms)));
            p.advance();
            assert!(p.p() >= last && p.p() <= 1., "out at {ms} ms: {}", p.p());
            last = p.p();
        }
        freeze(Some(Duration::from_millis(300)));
        p.advance();
        assert_eq!((p.shown(), p.p(), p.moving()), (false, 0., false));
        freeze(None);
    }

    #[test]
    fn the_drawer_flow_settles_without_passing_its_place() {
        let over = Duration::from_millis(360);
        let at = |from: f32, to: f32, v0: f32, ms: u64| {
            drawer_flow(from, to, v0, Duration::from_millis(ms), over)
        };
        for (from, to) in [(0., 1.), (1., 0.)] {
            // no release speed, a moderate and a hard flick toward the target, and two away
            for v0 in [0., 2., 12., -2., -12.] {
                let mut last = from;
                for ms in [0, 10, 30, 60, 120, 240, 300, 359] {
                    let x = at(from, to, v0, ms).expect("still moving");
                    let (lo, hi) = (from.min(to) - 1e-4, from.max(to) + 1e-4);
                    assert!(
                        (lo..=hi).contains(&x),
                        "{from}->{to} at {ms} ms v0 {v0}: {x}"
                    );
                    if v0 * (to - from) >= 0. {
                        let behind = (x - last) * (to - from) < -1e-6;
                        assert!(!behind, "{from}->{to} went back at {ms} ms: {last} -> {x}");
                    }
                    last = x;
                }
                assert_eq!(at(from, to, v0, 360), None, "it lands on time");
                let late = at(from, to, v0, 359).expect("just before the end");
                assert!((late - to).abs() < 0.02, "{from}->{to} v0 {v0}: {late}");
            }
        }
        // the finger's speed carries into the settle: a flick toward the target is further along
        let still = at(0., 1., 0., 40).expect("moving");
        let flick = at(0., 1., 3., 40).expect("moving");
        assert!(flick > still, "{still} vs {flick}");
        // and it can never throw the drawer past its end
        let hard = at(0., 1., 40., 40).expect("moving");
        assert!(hard <= 1., "{hard}");
        // a settle at its target is not a move at all
        assert_eq!(at(1., 1., 0., 10), None);
    }

    #[test]
    fn the_dragged_edge_bows_with_the_finger_and_settles_flat() {
        assert_eq!(drag_bend(0.), 0.);
        assert!((drag_bend(DRAG_BEND_FULL) - BEND).abs() < 1e-4);
        assert_eq!(drag_bend(DRAG_BEND_FULL * 4.), BEND);
        assert!((drag_bend(DRAG_BEND_FULL / 2.) - BEND / 2.).abs() < 1e-4);
        // the bow follows the speed either way: dragging the drawer out or pushing it back
        assert_eq!(drag_bend(-DRAG_BEND_FULL), BEND);
    }

    #[test]
    fn a_second_toggle_turns_the_sidebar_around_from_where_it_is() {
        freeze(Some(Duration::ZERO));
        let mut p = Progress::new(false).forced_level(Level::Playful);
        p.step(true);
        freeze(Some(Duration::from_millis(120)));
        p.advance();
        let before = p.p();
        assert!(before > 0.5, "{before}");
        // ⌘\\ again mid-move: it turns around from the current progress, it does not restart
        freeze(Some(Duration::ZERO));
        p.step(false);
        assert_eq!(p.p(), before, "the turn keeps where it was");
        assert!(p.moving() && !p.shown());
        freeze(Some(Duration::from_millis(60)));
        p.advance();
        assert!(p.p() < before && p.p() > 0., "{}", p.p());
        freeze(Some(Duration::from_millis(400)));
        p.advance();
        assert_eq!((p.shown(), p.p(), p.moving()), (false, 0., false));
        freeze(None);
    }

    /// Settings' presence (motion.md, "Navigation"): the page fades in over `--dur-medium` on
    /// `ease_out`, rising its last 16 px, and out over `--dur-exit` on `ease_in` with no travel of
    /// its own; Off is the end state at once.
    #[test]
    fn the_settings_fade_arrives_over_the_medium_and_leaves_over_the_exit() {
        freeze(Some(Duration::ZERO));
        let mut f = Fade::new(false).forced_level(Level::Playful);
        assert_eq!((f.p(), f.frame(), f.moving()), (0., (0., 0.), false));
        f.step(true);
        assert_eq!(f.p(), 0., "the first frame is the start, not a jump");
        assert_eq!(
            f.frame().1,
            SHIFT_L,
            "a fresh arrival starts below its place"
        );
        assert!(f.moving());
        // half way in: past 90 % of the fade, but still a few px below its place
        freeze(Some(MEDIUM / 2));
        f.advance();
        let (opacity, dy) = f.frame();
        assert!(opacity > 0.9 && opacity < 1., "{opacity}");
        assert!(dy > 0. && dy < 1., "{dy}");
        freeze(Some(MEDIUM));
        f.advance();
        assert_eq!((f.p(), f.frame(), f.moving()), (1., (1., 0.), false));
        // leaving: slow to start, like every exit, and the page stays where it is (no travel)
        freeze(Some(Duration::ZERO));
        f.step(false);
        assert_eq!(
            f.p(),
            1.,
            "the first frame of the close is still fully there"
        );
        freeze(Some(EXIT / 2));
        f.advance();
        let (opacity, dy) = f.frame();
        assert!(opacity > 0.85 && opacity < 1., "{opacity}");
        assert_eq!(dy, 0., "a close from rest does not move the page");
        freeze(Some(EXIT));
        f.advance();
        assert_eq!((f.p(), f.frame(), f.moving()), (0., (0., 0.), false));
        freeze(None);
    }

    /// A close mid-open and an open mid-close both turn around from the value on screen; neither
    /// restarts from an end (motion.md §3 rule 3). The short rise an interrupted arrival had left
    /// finishes on the way out instead of reversing under the fade.
    #[test]
    fn the_settings_fade_turns_around_without_a_jump() {
        freeze(Some(Duration::ZERO));
        let mut f = Fade::new(false).forced_level(Level::Playful);
        f.step(true);
        freeze(Some(Duration::from_millis(120)));
        f.advance();
        let (opening, rise) = f.frame();
        assert!(opening > 0.9, "{opening}");
        assert!(rise > 0. && rise < 1., "{rise}");
        // closed mid-open: it starts where it is, not from 1 and not from its place
        freeze(Some(Duration::ZERO));
        f.step(false);
        assert_eq!(f.frame(), (opening, rise), "the turn keeps where it was");
        assert!(f.moving());
        freeze(Some(Duration::from_millis(60)));
        f.advance();
        let (closing, rising) = f.frame();
        assert!(closing < opening && closing > 0., "{closing}");
        assert!(
            rising < rise,
            "the rise finishes, it does not reverse: {rising}"
        );
        // opened mid-close: the other way, from the same place
        freeze(Some(Duration::ZERO));
        f.step(true);
        assert_eq!(f.frame(), (closing, rising));
        freeze(Some(Duration::from_millis(30)));
        f.advance();
        let (turning, dy) = f.frame();
        assert!(turning > closing && turning <= 1., "{turning}");
        assert!(dy < rising, "{dy}");
        freeze(Some(MEDIUM));
        f.advance();
        assert_eq!((f.p(), f.frame(), f.moving()), (1., (1., 0.), false));
        freeze(None);
    }

    /// Off draws the end state on the frame of the change and asks for no frame; Gentle fades in over
    /// its own ceiling, rising at most 8 px.
    #[test]
    fn the_settings_fade_is_instant_at_off_and_short_at_gentle() {
        let mut off = Fade::new(false).forced_level(Level::Off);
        off.step(true);
        assert_eq!((off.p(), off.frame(), off.moving()), (1., (1., 0.), false));
        off.step(false);
        assert_eq!((off.p(), off.frame(), off.moving()), (0., (0., 0.), false));

        freeze(Some(Duration::ZERO));
        let mut gentle = Fade::new(false).forced_level(Level::Gentle);
        gentle.step(true);
        assert_eq!(gentle.frame().1, GENTLE_SHIFT, "the nudge is capped");
        freeze(Some(GENTLE_MAX));
        gentle.advance();
        assert_eq!(
            (gentle.p(), gentle.frame(), gentle.moving()),
            (1., (1., 0.), false)
        );
        freeze(None);
    }

    /// A menu (design/motion.md, "Slash menu and menus"): it drops 4 px into place on the menu
    /// spring and leaves back through the same 4 px over `--dur-exit`; Gentle has no spring, and
    /// Off is the end state at once.
    #[test]
    fn the_menu_show_drops_in_on_the_spring_and_leaves_back() {
        freeze(Some(Duration::ZERO));
        let mut m = MenuShow::new(false).forced_level(Level::Playful);
        assert_eq!(
            m.frame(),
            (0., -SHIFT_S),
            "a fresh menu starts above its place"
        );
        m.step(true);
        assert_eq!(m.p(), 0., "the first frame is the start, not a jump");
        assert!(m.moving());
        // half way in: fully there, with the menu spring's hair of overshoot just below its place
        freeze(Some(MEDIUM / 2));
        m.advance();
        assert_eq!(m.p(), 1.);
        let overshoot = m.frame().1;
        assert!(overshoot > 0. && overshoot < 0.5, "{overshoot}");
        freeze(Some(MEDIUM));
        m.advance();
        assert_eq!((m.p(), m.frame(), m.moving()), (1., (1., 0.), false));
        // leaving: still where it is on the first frame, then back up through its 4 px as it fades
        freeze(Some(Duration::ZERO));
        m.step(false);
        assert_eq!(m.frame(), (1., 0.));
        freeze(Some(EXIT / 2));
        m.advance();
        assert!(m.p() > 0.85 && m.p() < 1., "{}", m.p());
        assert!(
            m.frame().1 < 0. && m.frame().1 > -SHIFT_S,
            "{:?}",
            m.frame()
        );
        freeze(Some(EXIT));
        m.advance();
        assert_eq!((m.p(), m.frame(), m.moving()), (0., (0., -SHIFT_S), false));
        freeze(None);
    }

    /// Closing mid-open and opening mid-close both turn around from the value on screen; neither
    /// starts from an end (motion.md §3 rule 3).
    #[test]
    fn the_menu_show_turns_around_without_a_jump() {
        freeze(Some(Duration::ZERO));
        let mut m = MenuShow::new(false).forced_level(Level::Playful);
        m.step(true);
        freeze(Some(Duration::from_millis(120)));
        m.advance();
        let opening = m.frame();
        // the turn checks the unclamped value: a Playful opening is a hair past 1, where the
        // clamped opacity no longer tells two frames apart
        let opening_p = m.p;
        // closed mid-open: it starts the exit where it is, not from full
        freeze(Some(Duration::ZERO));
        m.step(false);
        assert_eq!(m.frame(), opening, "the turn keeps where it was");
        assert_eq!(m.p, opening_p);
        freeze(Some(Duration::from_millis(100)));
        m.advance();
        // past the opening's Playful overshoot and back inside 0..1, still on its way out
        assert!(m.p < opening_p && m.p > 0. && m.p < 1., "{}", m.p);
        let closing = m.frame();
        let closing_p = m.p;
        // opened mid-close: the other way, from the same place
        freeze(Some(Duration::ZERO));
        m.step(true);
        assert_eq!(m.frame(), closing);
        assert_eq!(m.p, closing_p);
        freeze(Some(Duration::from_millis(30)));
        m.advance();
        assert!(m.p > closing_p, "{}", m.p);
        freeze(Some(MEDIUM));
        m.advance();
        assert_eq!((m.p(), m.moving()), (1., false));
        freeze(None);
    }

    /// Off draws the end state on the frame of the change; Gentle fades in without the spring.
    #[test]
    fn the_menu_show_is_instant_at_off_and_eases_at_gentle() {
        let mut off = MenuShow::new(false).forced_level(Level::Off);
        off.step(true);
        assert_eq!((off.p(), off.frame(), off.moving()), (1., (1., 0.), false));
        off.step(false);
        assert_eq!(
            (off.p(), off.frame(), off.moving()),
            (0., (0., -SHIFT_S), false)
        );

        freeze(Some(Duration::ZERO));
        let mut gentle = MenuShow::new(false).forced_level(Level::Gentle);
        gentle.step(true);
        let first = gentle.frame();
        assert_eq!(first, (0., -SHIFT_S));
        freeze(Some(GENTLE_MAX));
        gentle.advance();
        assert_eq!(
            (gentle.p(), gentle.frame(), gentle.moving()),
            (1., (1., 0.), false)
        );
        freeze(None);
    }

    #[test]
    fn the_bend_is_a_single_arc_and_straight_at_rest() {
        assert_eq!(bend(0.), 0.);
        assert!((bend(0.35) - BEND).abs() < 0.01, "{}", bend(0.35));
        assert!(bend(0.7).abs() < 1e-3);
        assert!(bend(1.).abs() < 1e-3);
        // one arc: the bow goes out once, peaks at BEND and comes back, no second ripple
        let peak = (0..=100).map(|i| bend(i as f32 / 100.)).fold(0., f32::max);
        assert!((peak - BEND).abs() < 0.1, "{peak}");
        assert!(bend(0.2) < peak && bend(0.5) < peak && bend(0.6) > 0.);
    }

    /// G ("stream through the wrap", slice 1b corridor): a down-moving glyph dips into
    /// the leading below its line at its own `x`, travels in the gap past the line end,
    /// returns in the gap, and settles into its slot; an up-moving glyph rises into the
    /// corridor and travels to the column start. Endpoints exact, the path visits the
    /// corridor corners, no leg runs along an ink row, positions stay inside the
    /// column, and glyphs with different path lengths stream through the wrap at
    /// different times under one shared clock (no start delay: progress is the leg's q
    /// for every glyph). `stream_ink` is full on the rows and 0.40 in the corridor.
    #[test]
    fn a_stream_path_goes_around_the_edge_and_lands() {
        let right = 600.;
        let row = 31.;
        let dip = row / 2.;
        let from = (520., 0.);
        let to = (40., 31.);
        let delta = (from.0 - to.0, from.1 - to.1);
        let at = |q: f32| {
            stream_point(
                from,
                to,
                (delta.0 * (1. - q), delta.1 * (1. - q)),
                right,
                right,
                row,
            )
        };
        assert_eq!(at(0.), from);
        assert_eq!(at(1.), to);
        // Legs: dip 15.5, corridor-out 80, corner 0, return 560, settle 15.5 (total 671).
        let pdip = at(dip / 671.);
        assert!(
            (pdip.0 - from.0).abs() < 1. && (pdip.1 - dip).abs() < 1.,
            "dipped at its own x: {pdip:?}"
        );
        let edge_q = (dip + 80.) / 671.;
        let p = at(edge_q);
        assert!(
            (p.0 - right).abs() < 1. && (p.1 - dip).abs() < 1.,
            "past the line end in the gap: {p:?}"
        );
        let psettle = at((671. - dip) / 671.);
        assert!(
            (psettle.0 - to.0).abs() < 1. && (psettle.1 - (31. - dip)).abs() < 1.,
            "above its slot before settling: {psettle:?}"
        );
        for step in 0..=40 {
            let p = at(step as f32 / 40.);
            assert!(
                p.0 >= -0.01 && p.0 <= right + 0.01,
                "inside the column: {p:?}"
            );
            assert!(p.1 >= -0.01 && p.1 <= 31.01, "between the rows: {p:?}");
            // No along-row leg: near either ink row the glyph is at its own slot's x
            // (the vertical dip/settle), never travelling along the row.
            if p.1 < dip - 1. {
                assert!((p.0 - from.0).abs() < 1., "on the old row off-slot: {p:?}");
            }
            if p.1 > 31. - dip + 1. {
                assert!((p.0 - to.0).abs() < 1., "on the new row off-slot: {p:?}");
            }
        }
        let from2 = (560., 0.);
        let to2 = (80., 31.);
        let d2 = (from2.0 - to2.0, from2.1 - to2.1);
        let at2 = |q: f32| {
            stream_point(
                from2,
                to2,
                (d2.0 * (1. - q), d2.1 * (1. - q)),
                right,
                right,
                row,
            )
        };
        let e1 = (dip + 80.) / 671.;
        let e2 = (dip + 40.) / (dip + 40. + (right - 80.) + dip);
        assert!(e2 < e1, "later glyph wraps first: {e2} < {e1}");
        assert!((at(e1).0 - right).abs() < 1.);
        assert!((at2(e2).0 - right).abs() < 1.);
        let from3 = (80., 31.);
        let to3 = (520., 0.);
        let d3 = (from3.0 - to3.0, from3.1 - to3.1);
        for step in 0..=40 {
            let q = step as f32 / 40.;
            let p = stream_point(
                from3,
                to3,
                (d3.0 * (1. - q), d3.1 * (1. - q)),
                right,
                right,
                row,
            );
            assert!(
                p.0 >= -0.01 && p.0 <= right + 0.01,
                "up inside column: {p:?}"
            );
            assert!(p.1 >= -0.01 && p.1 <= 31.01, "up between rows: {p:?}");
            if p.1 > 31. - dip + 1. {
                assert!(
                    (p.0 - from3.0).abs() < 1.,
                    "up on the old row off-slot: {p:?}"
                );
            }
            if p.1 < dip - 1. {
                assert!(
                    (p.0 - to3.0).abs() < 1.,
                    "up on the new row off-slot: {p:?}"
                );
            }
        }
        assert_eq!(stream_point(from3, to3, d3, right, right, row), from3);
        assert_eq!(stream_point(from3, to3, (0., 0.), right, right, row), to3);
        let p = stream_point((100., 0.), (300., 0.), (-100., 0.), right, right, row);
        assert!(
            (p.0 - 200.).abs() < 1e-3 && p.1.abs() < 1e-3,
            "same row mid: {p:?}"
        );
        let wide = 900.;
        let narrow = 500.;
        for step in 0..=40 {
            let q = step as f32 / 40.;
            let p = stream_point(
                from,
                (40., 31.),
                (delta.0 * (1. - q), delta.1 * (1. - q)),
                wide,
                narrow,
                row,
            );
            assert!(p.0 >= -0.01 && p.0 <= wide + 0.01, "shrink bounds: {p:?}");
            assert!(p.1 >= -0.01 && p.1 <= 31.01, "shrink rows: {p:?}");
        }
        // Leg lengths with distinct edges: dip 15.5, corridor-out 380, corner 400,
        // return 460, settle 15.5.
        let total = dip + (wide - 520.) + (wide - narrow) + (narrow - 40.) + dip;
        let atq = |frac: f32| {
            stream_point(
                from,
                (40., 31.),
                (delta.0 * (1. - frac), delta.1 * (1. - frac)),
                wide,
                narrow,
                row,
            )
        };
        let pe = atq((dip + (wide - 520.)) / total);
        assert!(
            (pe.0 - wide).abs() < 1. && (pe.1 - dip).abs() < 1.,
            "shrink past the line end in the gap: {pe:?}"
        );
        let pe2 = atq((dip + (wide - 520.) + (wide - narrow)) / total);
        assert!(
            (pe2.0 - narrow).abs() < 1. && (pe2.1 - (31. - dip)).abs() < 1.,
            "re-enter in the gap: {pe2:?}"
        );
        assert_eq!(atq(1.), (40., 31.));
        let mfrom = (520., 0.);
        let mto = (40., 93.);
        let md = (mfrom.0 - mto.0, mfrom.1 - mto.1);
        for step in 0..=40 {
            let q = step as f32 / 40.;
            let p = stream_point(
                mfrom,
                mto,
                (md.0 * (1. - q), md.1 * (1. - q)),
                right,
                right,
                row,
            );
            assert!(p.1 >= -0.01 && p.1 <= 93.01, "multi-row bounds: {p:?}");
            assert!(
                p.0 >= -0.01 && p.0 <= right + 0.01,
                "multi-row column: {p:?}"
            );
        }
        assert_eq!(stream_point(mfrom, mto, md, right, right, row), mfrom);
        assert_eq!(stream_point(mfrom, mto, (0., 0.), right, right, row), mto);
        assert_eq!(flow_q(delta, delta), 0.);
        assert_eq!(flow_q((0., 0.), delta), 1.);
        let q = flow_q((delta.0 * 0.5, delta.1 * 0.5 + 40.), delta);
        assert!((0. ..=1.).contains(&q), "projected q {q}");
        let pr = stream_point(
            from,
            to,
            (delta.0 * 0.5, delta.1 * 0.5 + 40.),
            right,
            right,
            row,
        );
        assert!(
            pr.0 >= -0.01 && pr.0 <= right + 0.01,
            "retarget bounds: {pr:?}"
        );
        assert_eq!(stream_point(from, to, delta, right, right, row), from);
        // Stream ink: full on either row, the 0.40 floor in the corridor.
        assert_eq!(stream_ink(0., 0., 31., row), 1., "full on the old row");
        assert_eq!(stream_ink(31., 0., 31., row), 1., "full on the new row");
        assert_eq!(stream_ink(dip, 0., 31., row), 0.40, "corridor floor");
        assert_eq!(stream_ink(8., 0., 31., row), 0.40, "floor from ¼ row");
        let near = stream_ink(4., 0., 31., row);
        assert!((0.40..1.).contains(&near), "falling near the row: {near}");
    }
}
