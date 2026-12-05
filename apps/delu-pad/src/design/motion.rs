//! Motion (design/motion.md): the named durations, curves, springs and distances, the motion level
//! (Full or Reduced), and [`Arrive`], the one element that fades and shifts a surface into place.
//!
//! Rules this module keeps (CONSTITUTION Article 2 and 4): every animation is one shot with a fixed
//! length, so a window asks for frames only while one runs and for none at rest; state changes
//! first and motion plays on top, so nothing here delays input.

use std::sync::atomic::{AtomicBool, Ordering};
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
/// Rows of one list arrive this far apart (`--stagger`), for at most [`STAGGER_STEPS`] rows.
pub const STAGGER: Duration = Duration::from_millis(30);
/// Rows after this one arrive with it.
pub const STAGGER_STEPS: usize = 4;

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
#[cfg(test)]
pub fn ease_move(t: f32) -> f32 {
    bezier(0.65, 0., 0.35, 1., t)
}

/// `--spring-soft`: damping ratio 0.82, 1 % overshoot. Lands what the user was dragging.
#[cfg_attr(
    not(any(test, target_family = "wasm")),
    expect(
        dead_code,
        reason = "web-only: the browser uses the soft spring in the drag release"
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
        /// The age everything that began after the first freeze is pinned at, and when that was.
        static FROZEN: Cell<Option<(Duration, Instant)>> = const { Cell::new(None) };
    }
    pub(super) fn frozen() -> Option<(Duration, Instant)> {
        FROZEN.get()
    }
    pub(super) fn set(age: Option<Duration>) {
        FROZEN.set(age.map(|a| (a, FROZEN.get().map_or_else(Instant::now, |(_, at)| at))));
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

/// How much motion plays (design/motion.md, "Levels").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Everything.
    Full,
    /// Fades only: no travel, no spring, no stagger, no Delu moment. Finger-following stays.
    Reduced,
}

/// The system asks for reduced motion (`prefers-reduced-motion` on the web).
static OS_REDUCED: AtomicBool = AtomicBool::new(false);
/// Settings > Motion is "Gentle".
static PREF_GENTLE: AtomicBool = AtomicBool::new(false);

/// Records what the system asks for; read where the platform can say (`web.rs`, `main.rs`).
pub fn set_os_reduced(on: bool) {
    OS_REDUCED.store(on, Ordering::Relaxed);
}
/// Records the Motion setting (`settings::apply`).
pub fn set_gentle(on: bool) {
    PREF_GENTLE.store(on, Ordering::Relaxed);
}
/// The system's reduced-motion preference as last recorded, without asking the platform again:
/// for code that runs every frame (the web's live query is a JS call).
pub fn still() -> bool {
    OS_REDUCED.load(Ordering::Relaxed)
}
/// The level now: Reduced when the setting or the system asks for it.
pub fn level() -> Level {
    if OS_REDUCED.load(Ordering::Relaxed) || PREF_GENTLE.load(Ordering::Relaxed) {
        Level::Reduced
    } else {
        Level::Full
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
/// Whether travel, springs and Delu's moments play.
pub fn full() -> bool {
    level() == Level::Full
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
    /// From its own width to the left (a drawer sliding in).
    OwnWidthLeft,
}

/// Which curve the travel follows. The fade is always `ease_out`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    /// `ease_out`: panels, pages, cards.
    Out,
    /// `spring_pop`: small marks.
    Pop,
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

/// The frame of `spec` at `elapsed` since it first drew, at the given level. Pure, so the rule
/// "every arrival ends" is a test.
pub fn frame(spec: Spec, elapsed: Duration, level: Level) -> Frame {
    // Reduced: no stagger, everything fades together
    let delay = if level == Level::Full {
        spec.delay
    } else {
        Duration::ZERO
    };
    let Some(run) = elapsed.checked_sub(delay) else {
        return Frame {
            opacity: spec.seen,
            left: if level == Level::Full { 1. } else { 0. },
            moving: true,
        };
    };
    let fade = spec.dur.min(SHORT);
    // Reduced: the fade alone, with no travel
    let total = if level == Level::Full && spec.travel != Travel::None {
        spec.dur
    } else {
        fade
    };
    if run >= total {
        return Frame {
            opacity: 1.,
            left: 0.,
            moving: false,
        };
    }
    let opacity =
        spec.seen + (1. - spec.seen) * ease_out((run.as_secs_f32() / fade.as_secs_f32()).min(1.));
    let left = if level == Level::Full && spec.travel != Travel::None {
        let t = run.as_secs_f32() / spec.dur.as_secs_f32();
        1. - match spec.curve {
            Curve::Out => ease_out(t),
            Curve::Pop => spring_pop(t),
        }
    } else {
        0.
    };
    Frame {
        opacity,
        left,
        moving: true,
    }
}

/// The frame of a surface leaving, `progress` of the way: the arrival backwards, on `ease_in`.
fn leave_frame(spec: Spec, progress: f32, level: Level) -> Frame {
    let e = ease_in(progress);
    Frame {
        opacity: 1. - e,
        left: if level == Level::Full && spec.travel != Travel::None {
            e
        } else {
            0.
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
    age: impl FnOnce(Instant) -> Duration,
    now: Instant,
) -> Presence {
    if open {
        *slot = Some(Slot::Open);
        return Presence::Open;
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
    let p = SLOTS.with_borrow_mut(|m| {
        if m.len() >= MAX_SLOTS {
            m.clear();
        }
        let mut slot = m.get(&(kind, n)).copied();
        let now = Instant::now();
        let p = step(&mut slot, open, since, now);
        match slot {
            Some(s) => m.insert((kind, n), s),
            None => m.remove(&(kind, n)),
        };
        p
    });
    if matches!(p, Presence::Leaving(_))
        || frozen() && SLOTS.with_borrow(|m| m.contains_key(&(kind, n)))
    {
        window.request_animation_frame();
    }
    p
}

/// The release spring: how far from rest a thing let go at `from` px is, `elapsed` after the finger
/// lifted ([`spring_soft`] over [`MEDIUM`]). None once it is at rest. At the Reduced level it is at
/// rest at once: the thing still follows a finger, but it does not spring.
#[cfg_attr(
    not(any(test, target_family = "wasm")),
    expect(
        dead_code,
        reason = "web-only: the browser springs a released sheet back to rest"
    )
)]
pub fn release(from: f32, elapsed: Duration) -> Option<f32> {
    if elapsed >= MEDIUM || from == 0. || !full() {
        return None;
    }
    Some(from * (1. - spring_soft(elapsed.as_secs_f32() / MEDIUM.as_secs_f32())))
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
    /// Set by [`Arrive::leave`]: the surface is on its way out, this far along (0 to 1).
    leaving: Option<f32>,
}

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
        leaving: None,
    }
}

impl Arrive {
    /// [`Arrive::leave`] when `progress` is Some (the value from [`Presence::leaving`]).
    pub fn leave_if(self, progress: Option<f32>) -> Self {
        match progress {
            Some(p) => self.leave(p),
            None => self,
        }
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
        // at most 4 steps, so the cast cannot truncate
        self.after(STAGGER * i.min(STAGGER_STEPS) as u32)
    }
    /// Starts at this opacity instead of 0: for a thing that was already partly on screen (a
    /// margin note opening into its card), so its words do not blink.
    pub fn seen(mut self, opacity: f32) -> Self {
        self.spec.seen = opacity.clamp(0., 1.);
        self
    }
    /// Travels on `spring_pop` over [`POP`]: for small marks.
    pub fn pop(mut self) -> Self {
        self.spec.curve = Curve::Pop;
        self.spec.dur = POP;
        self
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
        if let Some(p) = self.leaving {
            self.now = leave_frame(spec, p, level());
        } else if let Some(gid) = global_id {
            self.now = window.with_element_state(gid, |start: Option<Instant>, _| {
                let start = start.unwrap_or_else(Instant::now);
                (frame(spec, since(start), level()), start)
            });
        }
        if self.now.moving || frozen() {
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
        let offset: Point<Pixels> = match self.spec.travel {
            Travel::None => point(px(0.), px(0.)),
            Travel::By(dx, dy) => point(px(dx * left), px(dy * left)),
            Travel::OwnHeight => point(px(0.), bounds.size.height * left),
            Travel::OwnWidthLeft => point(-bounds.size.width * left, px(0.)),
        };
        // the opacity is set for prepaint too, as `Div` does: anything the child defers is drawn with it
        let opacity = (self.now.opacity < 1.).then_some(self.now.opacity);
        window.with_element_offset(offset, |window| {
            window.with_element_opacity(opacity, |window| child.prepaint(window, cx))
        });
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
        window.with_element_opacity(opacity, |window| child.paint(window, cx));
    }
}

thread_local! {
    /// The theme blink: the old paper colour and when the theme changed.
    static VEIL: std::cell::Cell<Option<(gpui::Hsla, Instant)>> = const { std::cell::Cell::new(None) };
}

/// How opaque the theme blink's veil starts.
const VEIL_FROM: f32 = 0.7;

/// The theme changed on this frame: a flat veil in the old paper colour fades out over [`MEDIUM`]
/// (design/motion.md, "Theme switch"). Nothing at the Reduced level.
pub fn theme_blink(old_paper: gpui::Hsla) {
    if full() {
        VEIL.set(Some((old_paper, Instant::now())));
    }
}

/// The veil's opacity `elapsed` after a theme change; None once it is over.
fn veil_opacity(elapsed: Duration) -> Option<f32> {
    (elapsed < MEDIUM)
        .then(|| VEIL_FROM * (1. - ease_out(elapsed.as_secs_f32() / MEDIUM.as_secs_f32())))
}

/// The theme blink's veil over the whole window while it fades; None at rest. It takes no clicks.
pub fn veil(window: &mut Window) -> Option<gpui::Div> {
    use gpui::Styled;
    let (color, at) = VEIL.get()?;
    let Some(opacity) = veil_opacity(since(at)) else {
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

    #[test]
    fn the_theme_veil_fades_and_ends() {
        assert!((veil_opacity(Duration::ZERO).unwrap_or(0.) - VEIL_FROM).abs() < 1e-3);
        assert!(veil_opacity(Duration::from_millis(120)).is_some_and(|o| o < 0.2));
        assert_eq!(veil_opacity(MEDIUM), None);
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

    fn peak(f: fn(f32) -> f32) -> f32 {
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
        let first = frame(s, Duration::ZERO, Level::Full);
        assert_eq!((first.opacity, first.left, first.moving), (0., 1., true));
        let mid = frame(s, Duration::from_millis(100), Level::Full);
        assert!(mid.opacity > 0.5 && mid.left < 0.5 && mid.left > 0. && mid.moving);
        assert_eq!(
            frame(s, MEDIUM, Level::Full),
            Frame {
                opacity: 1.,
                left: 0.,
                moving: false
            }
        );
        // every arrival ends: long after, no frame is asked for
        assert!(!frame(s, Duration::from_secs(3600), Level::Full).moving);
    }

    #[test]
    fn reduced_keeps_the_fade_and_drops_the_travel() {
        let s = spec(Travel::OwnHeight, Curve::Pop, POP, Duration::ZERO);
        for ms in [0, 40, 80, 120, 159] {
            let f = frame(s, Duration::from_millis(ms), Level::Reduced);
            assert_eq!(f.left, 0., "{ms}");
            assert!(f.moving);
        }
        assert!(frame(s, Duration::from_millis(80), Level::Reduced).opacity > 0.5);
        // and it is over sooner: the fade's length, not the travel's
        assert!(!frame(s, SHORT, Level::Reduced).moving);
    }

    #[test]
    fn a_pop_overshoots_its_place_and_comes_back() {
        let s = spec(Travel::By(0., 8.), Curve::Pop, POP, Duration::ZERO);
        let lows = (0..320)
            .map(|ms| frame(s, Duration::from_millis(ms), Level::Full).left)
            .fold(1., f32::min);
        assert!(lows < -0.05 && lows > -0.12, "{lows}");
        assert_eq!(frame(s, POP, Level::Full).left, 0.);
    }

    #[test]
    fn a_staggered_row_waits_unseen_then_arrives() {
        let s = spec(Travel::By(0., 4.), Curve::Out, SHORT, STAGGER * 3);
        let waiting = frame(s, Duration::from_millis(60), Level::Full);
        assert_eq!((waiting.opacity, waiting.moving), (0., true));
        assert!(!frame(s, STAGGER * 3 + SHORT, Level::Full).moving);
    }

    #[test]
    fn a_surface_stays_alive_for_its_exit_then_is_gone() {
        let t0 = Instant::now();
        let go = |slot: &mut Option<Slot>, open, now: Instant| {
            step(slot, open, |at| now.saturating_duration_since(at), now)
        };
        let mut slot = None;
        assert_eq!(go(&mut slot, false, t0), Presence::Closed);
        assert_eq!(go(&mut slot, true, t0), Presence::Open);
        // the state flips: it starts leaving on this frame
        assert_eq!(go(&mut slot, false, t0), Presence::Leaving(0.));
        assert!(matches!(
            go(&mut slot, false, t0 + EXIT / 2),
            Presence::Leaving(p) if (p - 0.5).abs() < 1e-3
        ));
        assert_eq!(go(&mut slot, false, t0 + EXIT), Presence::Closed);
        // and nothing is kept for it
        assert!(slot.is_none());
        // opened again while leaving: it is simply open
        assert_eq!(go(&mut slot, true, t0), Presence::Open);
        go(&mut slot, false, t0);
        assert_eq!(go(&mut slot, true, t0 + EXIT / 4), Presence::Open);
    }

    #[test]
    fn leaving_fades_out_travels_back_and_ends() {
        let s = spec(Travel::OwnHeight, Curve::Out, MEDIUM, Duration::ZERO);
        let start = leave_frame(s, 0., Level::Full);
        assert_eq!((start.opacity, start.left), (1., 0.));
        let end = leave_frame(s, 1., Level::Full);
        assert_eq!((end.opacity, end.left, end.moving), (0., 1., false));
        // reduced: the fade alone
        assert_eq!(leave_frame(s, 0.7, Level::Reduced).left, 0.);
        // slow first, like every exit
        assert!(leave_frame(s, 0.2, Level::Full).opacity > 0.9);
    }

    #[test]
    fn a_release_springs_back_from_where_the_finger_left_and_rests() {
        // (the level is Full in tests)
        assert_eq!(release(80., Duration::ZERO), Some(80.));
        let mid = release(80., Duration::from_millis(60)).unwrap_or(0.);
        assert!(mid < 40. && mid > -10., "{mid}");
        assert_eq!(release(80., MEDIUM), None);
        assert_eq!(release(0., Duration::ZERO), None);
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
        let f = frame(s, since(start), Level::Full);
        assert!(f.moving && f.opacity > 0. && f.opacity < 1.);
        freeze(None);
        assert!(!frozen());
        assert!(since(start) < Duration::from_millis(80));
    }

    #[test]
    fn a_plain_fade_is_never_longer_than_short() {
        let s = spec(Travel::None, Curve::Out, LONG, Duration::ZERO);
        assert!(!frame(s, SHORT, Level::Full).moving);
    }
}
