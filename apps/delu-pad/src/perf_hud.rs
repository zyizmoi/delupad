//! The Perf HUD (feature `perf-hud`): an optional translucent overlay of frame times, input
//! latency, process cost and text-cache hit rates, for the personal dev builds.
//!
//! Private builds only. With the feature off this module is not compiled, and with it on the HUD
//! costs nothing until developer mode is turned on: GPUI's frame ring and cache counters are off
//! (`render_counts::set_frame_recording`), and the overlay asks for no frame of its own. While it
//! is shown, the numbers are kept in GPUI's fixed 240-frame ring (two seconds at 120 Hz, four at
//! 60) and this module's fixed arrays; drawing only reuses the plan and processes are sampled at
//! most once a second. The text is rebuilt about three times a second, and only while frames are already
//! happening: an idle window stays idle and keeps drawing nothing.
//!
//! GPUI's public surface has no frame, phase or cache statistics; the counters come from the
//! Delu-maintained `render-counts` patch (vendor patch 0099), which the app's `perf-hud` feature
//! turns on. What a future GPUI could offer instead: a per-window API returning the last frames'
//! timings and phases, the same for the shaped-line and atlas caches, and a present callback.

mod process;

use crate::delu_theme::{self, Token};
use crate::design::alpha;
use crate::theme;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, SharedString, Size,
    StatefulInteractiveElement as _, Styled, Window, actions, deferred, div, point, px, size,
};
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::{Duration, Instant};

actions!(workspace, [TogglePerfHud]);

/// The HUD's text is rebuilt at this interval, inside the 2–4 Hz the constitution asks for.
const REFRESH: Duration = Duration::from_millis(320);

/// The frame budget GPUI judges against when a display reports no refresh interval (60 Hz), and
/// the floor it never goes under (the fastest 120 Hz displays).
const UNKNOWN_BUDGET_NS: u128 = 16_666_667;
const BUDGET_FLOOR_NS: u128 = 8_333_333;

/// How many lines the overlay can show. The browser has no process to report, so it is one
/// line shorter there (the frame ring, phases, present, worst frame and render counts are all
/// available).
const LINES: usize = if process::SAMPLES { 11 } else { 10 };
/// The HUD's natural width and height in logical px. The window moves the HUD; it never sets its
/// size, so a clamp or a saved position can never shrink it.
const HUD_W: f32 = 344.;
const HUD_H: f32 = 8. + LINES as f32 * 14. + 8.;
/// The air the HUD keeps from the window's edges, the safe area and the phone dock.
const EDGE: f32 = 8.;

/// The phone dock's whole height at `safe_bottom`: the 8 px above its 48 px controls (as
/// `phone_bottom_bar` lays them out), the room below them covering the gesture inset, and the
/// hairline on top.
fn dock_height(safe_bottom: f32) -> f32 {
    8. + crate::delu_mobile::bottom_bar::CONTROL + (safe_bottom - 2.).max(8.) + 1.
}
/// The desktop and tablet status strip at the window's bottom edge.
const STATUS_STRIP: f32 = 28.;

/// Render tests that show, hide or drag the HUD share its process-wide switches and preferences;
/// they take this lock so one test's "off" cannot hide another's overlay (tests run on their own
/// threads, the switches do not).
#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Developer mode, from the preferences.
static DEVELOPER: AtomicBool = AtomicBool::new(false);
/// The HUD was toggled off with the key while developer mode is on.
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// The first window read the preferences.
static INITED: AtomicBool = AtomicBool::new(false);

/// Whether the HUD is drawn: developer mode is on and the key has not hidden it.
fn visible() -> bool {
    DEVELOPER.load(Ordering::Relaxed) && !HIDDEN.load(Ordering::Relaxed)
}

/// Turn GPUI's sampling on with the HUD and off with it, so a hidden HUD records nothing. The
/// same switch tells the platform whether anything reads the display's active refresh rate: nothing
/// asks for it in a build that does not show the HUD (delu 0115).
fn apply_recording(cx: &mut App) {
    let on = visible();
    gpui::render_counts::set_frame_recording(on);
    // The same switch: nothing asks the platform for the display's active rate in a build that
    // does not show the HUD (delu 0115).
    gpui::display_rate::set_tracking(on);
    // One line, in the dev build's log: a probe run can tell an overlay-on run from an overlay-off one.
    if on {
        eprintln!("perf-hud: overlay shown");
    }
    cx.refresh_windows();
}

/// Reads developer mode from the preferences once, for the first window.
pub(crate) fn init(cx: &mut App) {
    if INITED.swap(true, Ordering::Relaxed) {
        return;
    }
    DEVELOPER.store(crate::settings::prefs().developer_mode, Ordering::Relaxed);
    apply_recording(cx);
}

/// The Developer page's switch: turning the mode on shows the HUD and lifts a key-hidden HUD;
/// turning it off hides everything.
pub(crate) fn developer_mode_changed(on: bool, cx: &mut App) {
    DEVELOPER.store(on, Ordering::Relaxed);
    HIDDEN.store(false, Ordering::Relaxed);
    apply_recording(cx);
}

/// ⌘⇧P (Ctrl+Shift+P on a PC), or ⌘⌥⇧P where a browser takes the first: hide or show the HUD.
/// Every build with this module is a dev build, so the key also turns developer mode on instead
/// of doing nothing; the Settings switch still turns it off.
pub(crate) fn toggle(cx: &mut App) {
    if !crate::settings::prefs().developer_mode {
        let mut prefs = crate::settings::prefs();
        prefs.developer_mode = true;
        let _ = crate::settings::save(&prefs);
        DEVELOPER.store(true, Ordering::Relaxed);
        HIDDEN.store(false, Ordering::Relaxed);
        apply_recording(cx);
        return;
    }
    HIDDEN.store(!HIDDEN.load(Ordering::Relaxed), Ordering::Relaxed);
    apply_recording(cx);
}

/// One window's overlay state: the copied frame ring, sorting scratch and the current text.
pub(crate) struct Hud {
    frames: [gpui::render_counts::FrameSample; gpui::render_counts::FRAME_SAMPLES],
    /// Scratch for sorting values while computing percentiles; one array serves both passes.
    scratch: [u32; gpui::render_counts::FRAME_SAMPLES],
    lines: Vec<SharedString>,
    last: Option<Instant>,
    process: process::Sampler,
    /// Its top-left corner in window coordinates; `None` is the default corner until a drag or a
    /// stored position sets it.
    pos: Option<gpui::Point<gpui::Pixels>>,
    /// The pointer's offset from the HUD's top-left while it is being dragged.
    grab: Option<gpui::Point<gpui::Pixels>>,
    /// Where the HUD was last painted, for the drag's grab offset. `pos` alone is the user's
    /// stored position; the painted one also includes the default corner and the clamp.
    shown: Option<Point<Pixels>>,
    /// The stored position was read from the preferences.
    loaded: bool,
    /// The last frame reported to stderr, so one spike is not repeated every refresh.
    warned: Option<(u32, &'static str)>,
}

impl Default for Hud {
    fn default() -> Self {
        Self {
            frames: [Default::default(); gpui::render_counts::FRAME_SAMPLES],
            scratch: [0; gpui::render_counts::FRAME_SAMPLES],
            lines: Vec::with_capacity(LINES),
            last: None,
            process: process::Sampler::default(),
            pos: None,
            grab: None,
            shown: None,
            loaded: false,
            warned: None,
        }
    }
}

/// The frame-time figures the lines are made from.
#[derive(Default)]
struct Figures {
    frames: usize,
    fps: Option<f64>,
    min_ns: u32,
    max_ns: u32,
    avg_ns: f64,
    p95_ns: u32,
    p99_ns: u32,
    over: usize,
    request_layout_ns: u32,
    prepaint_ns: u32,
    paint_ns: u32,
    present_ns: u32,
    present_max_ns: u32,
    input_max_ns: Option<u32>,
    input_p95_ns: Option<u32>,
}

impl Figures {
    /// The frame figures for `samples` (oldest first), judging a frame over `budget_ns`.
    /// A frame is the whole frame including present (owner, 10 Dec 2026): `draw + present`,
    /// like Perfetto's `gpui.frame`, not `draw` alone.
    fn of(
        samples: &[gpui::render_counts::FrameSample],
        scratch: &mut [u32],
        budget_ns: u32,
    ) -> Self {
        let mut figures = Figures {
            frames: samples.len(),
            ..Default::default()
        };
        if samples.is_empty() {
            return figures;
        }
        let mut cpu_ns = 0u64;
        for sample in samples {
            let whole = sample.draw_ns.saturating_add(sample.present_ns);
            cpu_ns += u64::from(whole);
            figures.present_max_ns = figures.present_max_ns.max(sample.present_ns);
            if whole > budget_ns {
                figures.over += 1;
            }
        }
        figures.avg_ns = cpu_ns as f64 / samples.len() as f64;
        let mut interval_ns = 0u64;
        let mut intervals = 0u32;
        for sample in samples {
            if sample.present_interval_ns > 0 {
                interval_ns += u64::from(sample.present_interval_ns);
                intervals += 1;
            }
        }
        if intervals > 0 {
            figures.fps = Some(1e9 / (interval_ns as f64 / f64::from(intervals)));
        }

        let n = samples.len();
        for (slot, sample) in scratch[..n].iter_mut().zip(samples) {
            *slot = sample.draw_ns.saturating_add(sample.present_ns);
        }
        scratch[..n].sort_unstable();
        figures.min_ns = scratch[0];
        figures.max_ns = scratch[n - 1];
        figures.p95_ns = scratch[(n - 1) * 95 / 100];
        figures.p99_ns = scratch[(n - 1) * 99 / 100];

        if let Some(last) = samples.last() {
            figures.request_layout_ns = last.request_layout_ns;
            figures.prepaint_ns = last.prepaint_ns;
            figures.paint_ns = last.paint_ns;
            figures.present_ns = last.present_ns;
        }

        let mut inputs = 0usize;
        for sample in samples {
            if sample.input_to_paint_ns > 0 {
                scratch[inputs] = sample.input_to_paint_ns;
                inputs += 1;
            }
        }
        if inputs > 0 {
            scratch[..inputs].sort_unstable();
            figures.input_max_ns = Some(scratch[inputs - 1]);
            figures.input_p95_ns = Some(scratch[(inputs - 1) * 95 / 100]);
        }
        figures
    }
}

/// The rectangle a dragged or stored HUD stays inside: the window minus the safe-area insets
/// and, on the phone, the dock (which itself covers the gesture inset).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

/// The HUD's natural size, trimmed only when the window itself is narrower than the panel
/// (a 320 px phone). This never reads back what was painted: a clamp cannot feed into the size.
fn panel_size(vp: Size<Pixels>) -> Size<Pixels> {
    let room = (f32::from(vp.width) - 2. * EDGE).max(1.);
    size(px(room.min(HUD_W)), px(HUD_H))
}

/// The HUD's limit in `window`.
fn safe_area(vp: Size<Pixels>, env: crate::delu_mobile::Env) -> Area {
    let w = f32::from(vp.width);
    let h = f32::from(vp.height);
    // The phone's dock owns the bottom edge and covers the gesture inset; a HUD above it clears
    // both. Wider layouts keep the status strip's room, as the corner always has.
    let dock = if env.layout.phone() {
        dock_height(env.safe.bottom)
    } else {
        STATUS_STRIP
    };
    Area {
        left: env.safe.left + EDGE,
        top: env.safe.top + EDGE,
        right: w - env.safe.right - EDGE,
        bottom: (h - dock).min(h - env.safe.bottom) - EDGE,
    }
}

/// Move the box to `pos`, inside `area`. A window too small for it leaves it at the area's
/// top-left corner; the size still stays natural.
fn clamp(pos: Point<Pixels>, area: Area, size: Size<Pixels>) -> Point<Pixels> {
    let x = f32::from(pos.x).clamp(
        area.left,
        (area.right - f32::from(size.width)).max(area.left),
    );
    let y = f32::from(pos.y).clamp(
        area.top,
        (area.bottom - f32::from(size.height)).max(area.top),
    );
    point(px(x), px(y))
}

/// The default corner: bottom-left, above the dock or the status-bar allowance, inside the safe
/// area. Recomputed every frame, so a window resize moves it back instead of pinning it.
fn default_pos(area: Area, size: Size<Pixels>) -> Point<Pixels> {
    let y = area.bottom - f32::from(size.height) - 12.;
    clamp(point(px(area.left + 4.), px(y)), area, size)
}

/// The first line: the display's top rate (the frame budget's source) and how many frames the
/// ring holds. The measured rate is the line below it.
/// The first line: the display's top rate (the frame budget's source), the rate the panel is
/// actually running at when the platform reports one (a 120 Hz phone can sit at 60), and how many
/// frames the ring holds. The measured rate is the line below it.
fn header(interval: Option<Duration>, panel: Option<f32>, frames: usize) -> String {
    let display = interval.map_or_else(
        || "60 Hz assumed".to_string(),
        |interval| format!("display {:.0} Hz", 1. / interval.as_secs_f64()),
    );
    // With the panel rate the line is at the panel's width already, and the frame count is on the
    // "over budget N of M" line below, so it is the count that goes rather than either rate.
    match panel {
        Some(hz) => format!("PERF · {display} · panel {hz:.0} Hz"),
        None => format!("PERF · {display} · {frames} frames"),
    }
}

fn ms(ns: u32) -> String {
    format!("{:.1}", f64::from(ns) / 1e6)
}

fn hit_rate(hits: u64, misses: u64) -> String {
    let total = hits.saturating_add(misses);
    if total == 0 {
        "—".into()
    } else {
        format!("{:.1}%", 100. * hits as f64 / total as f64)
    }
}

impl Hud {
    /// The overlay, when it is on; `None` costs a branch and paints nothing.
    pub(crate) fn render(
        &mut self,
        window: &Window,
        cx: &mut Context<crate::app::Workspace>,
    ) -> Option<AnyElement> {
        if !visible() {
            self.grab = None;
            return None;
        }
        if !self.loaded {
            self.loaded = true;
            self.pos = crate::settings::prefs()
                .perf_hud_pos
                .map(|(x, y)| point(px(x), px(y)));
        }
        let now = Instant::now();
        if self
            .last
            .is_none_or(|last| now.duration_since(last) >= REFRESH)
        {
            self.last = Some(now);
            self.refresh(window, cx);
        }
        // The HUD keeps its natural size on every screen. A stored or dragged position is
        // clamped into the safe area, above the phone's dock and clear of the gesture inset, and
        // re-clamped on every resize; the default corner is recomputed each frame until a drag or
        // a stored position takes over.
        let vp = window.viewport_size();
        let size = panel_size(vp);
        let area = safe_area(vp, crate::delu_mobile::env(cx));
        let pos = self
            .pos
            .map_or_else(|| default_pos(area, size), |pos| clamp(pos, area, size));
        self.shown = Some(pos);
        let panel = self.panel(pos, size, cx);
        let Some(grab) = self.grab else {
            return Some(panel);
        };
        // While dragging, one full-window layer catches every move, so the pointer may leave the
        // HUD; outside a drag the rest of the window is untouched (the HUD itself is `.occlude()`).
        Some(
            deferred(
                div()
                    .id("perf-hud-drag")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_move(cx.listener(move |w, ev: &MouseMoveEvent, window, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            let env = crate::delu_mobile::env(cx);
                            w.perf_hud.dragged(ev.position, grab, window, env);
                            cx.notify();
                        } else {
                            w.perf_hud.end_drag();
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| {
                            w.perf_hud.end_drag();
                            cx.notify();
                        }),
                    )
                    .child(panel),
            )
            .with_priority(30)
            .into_any_element(),
        )
    }

    /// The HUD's box at `pos`, with its own drag, reset and close.
    fn panel(
        &self,
        pos: Point<Pixels>,
        size: Size<Pixels>,
        cx: &mut Context<crate::app::Workspace>,
    ) -> AnyElement {
        let lines = self.lines.clone();
        let title = lines.first().cloned().unwrap_or_else(|| "PERF".into());
        let rest: Vec<SharedString> = lines.iter().skip(1).cloned().collect();
        let reset = div()
            .id("perf-hud-reset")
            .debug_selector(|| "perf-hud-reset".into())
            .flex_none()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(alpha(delu_theme::color(Token::Paper3), 0.9)))
            .child(crate::design::icon(
                "dl-refresh",
                12.,
                delu_theme::color(Token::Ink3),
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|w, _, _, cx| {
                w.perf_hud.reset();
                cx.notify();
            }));
        let close = div()
            .id("perf-hud-close")
            .debug_selector(|| "perf-hud-close".into())
            .flex_none()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(alpha(delu_theme::color(Token::Paper3), 0.9)))
            .child(crate::design::icon(
                "x",
                12.,
                delu_theme::color(Token::Ink3),
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|_w, _, _, cx| {
                toggle(cx);
                cx.notify();
            }));
        div()
            .id("perf-hud")
            .debug_selector(|| "perf-hud".into())
            .absolute()
            .left(pos.x)
            .top(pos.y)
            .w(size.width)
            .min_h(size.height)
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(alpha(delu_theme::color(Token::Rule2), 0.9))
            // Opaque, as the design's surfaces are: a translucent panel lets the note's text show
            // through and the numbers stop being readable over dense text.
            .bg(delu_theme::color(Token::Raised))
            .font_family(theme::MONO_FONT)
            .text_size(px(10.5))
            .line_height(px(14.))
            .text_color(delu_theme::color(Token::Ink))
            // While dragging, the full-window layer above is the occluder: an occluding panel
            // here would hide that layer from the hit test it needs for moves and the release.
            .when(self.grab.is_none(), |panel| panel.occlude())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count > 1 {
                        w.perf_hud.reset();
                    } else {
                        w.perf_hud.start_drag(ev.position);
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(delu_theme::color(Token::Ink3))
                    .font_weight(FontWeight(650.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(reset)
                    .child(close),
            )
            .children(rest.into_iter().map(|line| {
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(line)
            }))
            .into_any_element()
    }

    /// A press on the body: begin a drag from the pointer's offset inside the box.
    fn start_drag(&mut self, at: Point<Pixels>) {
        let origin = self.shown.unwrap_or_else(|| point(px(EDGE), px(EDGE)));
        self.grab = Some(at - origin);
    }

    /// A move while dragging: follow the pointer, clamped into the safe area.
    fn dragged(
        &mut self,
        at: Point<Pixels>,
        grab: Point<Pixels>,
        window: &Window,
        env: crate::delu_mobile::Env,
    ) {
        let vp = window.viewport_size();
        let pos = clamp(at - grab, safe_area(vp, env), panel_size(vp));
        self.pos = Some(pos);
        self.shown = Some(pos);
    }

    /// Let go: keep the position, and remember it in the dev preferences.
    fn end_drag(&mut self) {
        self.grab = None;
        self.save();
    }

    /// Double-click or the reset control: back to the default corner.
    fn reset(&mut self) {
        // ↻ is both "home" and "start a fresh measurement": the QA resets before each step,
        // which used to keep the previous 240 frames and their input latency.
        self.pos = None;
        gpui::render_counts::clear_frames();
        self.lines.clear();
        self.lines.push("PERF · collecting…".into());
        self.save();
    }

    fn save(&self) {
        let mut p = crate::settings::prefs();
        p.perf_hud_pos = self.pos.map(|p| (f32::from(p.x), f32::from(p.y)));
        let _ = crate::settings::save(&p);
    }

    /// Rebuilds the lines from GPUI's ring and the process sampler.
    fn refresh(&mut self, window: &Window, cx: &mut App) {
        let frames = gpui::render_counts::copy_frames(&mut self.frames);
        let refresh_interval = window.refresh_interval(cx);
        let budget_ns = refresh_interval.map_or(UNKNOWN_BUDGET_NS, |interval| {
            interval.as_nanos().max(BUDGET_FLOOR_NS)
        });
        let budget_ns = u32::try_from(budget_ns).unwrap_or(u32::MAX);
        let figures = Figures::of(&self.frames[..frames], &mut self.scratch, budget_ns);
        let caches = gpui::render_counts::cache_counts();

        let mut lines = std::mem::take(&mut self.lines);
        lines.clear();
        if figures.frames == 0 {
            lines.push("PERF · collecting…".into());
        } else {
            lines.push(
                header(
                    refresh_interval,
                    gpui::display_rate::panel_refresh_hz(),
                    figures.frames,
                )
                .into(),
            );
            let fps = figures
                .fps
                .map_or_else(|| "—".into(), |fps| format!("{fps:.1}"));
            let avg = format!("{:.1}", figures.avg_ns / 1e6);
            lines.push(format!("fps {fps} · frame avg {avg} ms").into());
            lines.push(
                format!(
                    "min {} · max {} · p95 {} · p99 {} ms",
                    ms(figures.min_ns),
                    ms(figures.max_ns),
                    ms(figures.p95_ns),
                    ms(figures.p99_ns),
                )
                .into(),
            );
            lines.push(
                format!(
                    "over budget {} of {} ({})",
                    figures.over,
                    figures.frames,
                    ms(budget_ns),
                )
                .into(),
            );
            lines.push(
                format!(
                    "layout {} · prepaint {} · paint {} ms",
                    ms(figures.request_layout_ns),
                    ms(figures.prepaint_ns),
                    ms(figures.paint_ns),
                )
                .into(),
            );
            // Outside `draw`: the scene walk through the GPU, the submission and the
            // compositor hand-off. On a phone this is where the frame's Vulkan time goes, and
            // the maximum over the ring catches a present that blocked on the swapchain.
            lines.push(
                format!(
                    "present {} · max {} ms",
                    ms(figures.present_ns),
                    ms(figures.present_max_ns)
                )
                .into(),
            );
            lines.push(match (figures.input_max_ns, figures.input_p95_ns) {
                (Some(max), Some(p95)) => {
                    format!("input→paint max {} ms · p95 {}", ms(max), ms(p95)).into()
                }
                _ => "input→paint —".into(),
            });
            // The budget's worst frame is the whole frame including present
            // (owner decision, 10 Dec 2026): draw + present, like Perfetto's `gpui.frame`.
            if let Some(worst) = self.frames[..frames]
                .iter()
                .max_by_key(|s| s.draw_ns.saturating_add(s.present_ns))
            {
                let trigger = if worst.trigger.is_empty() {
                    "other"
                } else {
                    worst.trigger
                };
                let total = worst.draw_ns.saturating_add(worst.present_ns);
                let head = format!(
                    "worst {} ms · {} · layout {} prepaint {} paint {}",
                    ms(total),
                    trigger,
                    ms(worst.request_layout_ns),
                    ms(worst.prepaint_ns),
                    ms(worst.paint_ns),
                );
                let tail = format!(
                    "present {} ms · shape {} atlas {}",
                    ms(worst.present_ns),
                    worst.line_misses,
                    worst.atlas_misses,
                );
                // Two lines: on a phone the panel is the window wide and one long line is
                // clipped at its edge, taking the phase split with it (spec step 0).
                lines.push(head.clone().into());
                lines.push(tail.clone().into());
                let detail = format!("{head} · {tail}");
                // A dev-only line with the same fields, once per spike: a phone run can grep
                // the log for the frame that missed twice the budget.
                if total > budget_ns.saturating_mul(2)
                    && self.warned != Some((total, worst.trigger))
                {
                    eprintln!("perf-hud: {detail}");
                    self.warned = Some((total, worst.trigger));
                }
            }
        }
        lines.extend(self.process_line());
        lines.push(
            format!(
                "atlas {} · lines {}",
                hit_rate(caches.atlas_hits, caches.atlas_misses),
                hit_rate(caches.line_hits, caches.line_misses),
            )
            .into(),
        );
        self.lines = lines;
    }

    /// CPU, resident memory and wake-ups, or none on a platform with no process to read (the
    /// browser): the HUD then leaves the line out instead of showing three dashes.
    fn process_line(&mut self) -> Option<SharedString> {
        if !process::SAMPLES {
            return None;
        }
        let usage = self.process.sample();
        let cpu = usage
            .cpu_pct
            .map_or_else(|| "—".into(), |pct| format!("{pct:.1}%"));
        let rss = usage
            .rss_mib
            .map_or_else(|| "—".into(), |mib| format!("{mib:.0} MiB"));
        let wake = usage
            .wakeups_per_s
            .map_or_else(|| "—".into(), |rate| format!("{rate:.2}/s"));
        Some(format!("cpu {cpu} · rss {rss} · wake {wake}").into())
    }

    /// Render tests read the overlay's text after a press; no production caller does.
    #[cfg(test)]
    pub(crate) fn lines_for_test(&self) -> &[SharedString] {
        &self.lines
    }
}
#[cfg(test)]
mod tests {
    use super::{Figures, header, hit_rate};
    use gpui::render_counts::{FRAME_SAMPLES, FrameSample};
    use web_time::Duration;

    fn sample(draw_ms: u32, interval_ms: u32, input_ms: u32) -> FrameSample {
        FrameSample {
            draw_ns: draw_ms * 1_000_000,
            request_layout_ns: 1_000_000,
            prepaint_ns: 2_000_000,
            paint_ns: 1_000_000,
            present_ns: 4_000_000,
            input_to_paint_ns: input_ms * 1_000_000,
            present_interval_ns: interval_ms * 1_000_000,
            scene: Default::default(),
            trigger: "",
            line_misses: 0,
            atlas_misses: 0,
        }
    }

    #[test]
    fn figures_are_the_ring_it_was_given() {
        let samples = [
            sample(1, 0, 0),
            sample(2, 16, 5),
            sample(30, 16, 0),
            sample(4, 16, 9),
        ];
        let mut scratch = [0; FRAME_SAMPLES];
        let f = Figures::of(&samples, &mut scratch, 16_666_667);
        assert_eq!(f.frames, 4);
        // A frame is draw + present (the budget's whole frame, owner 10 Dec 2026): the
        // samples' totals are 5, 6, 34 and 8 ms, whatever their draw-only split was.
        assert_eq!((f.min_ns, f.max_ns), (5_000_000, 34_000_000));
        assert!((f.avg_ns - 13_250_000.).abs() < 1.);
        // Zed's overlay formula: (len - 1) * p / 100.
        assert_eq!(f.p95_ns, 8_000_000);
        assert_eq!(f.p99_ns, 8_000_000);
        assert_eq!(f.over, 1);
        assert_eq!(f.input_max_ns, Some(9_000_000));
        let fps = f.fps.expect("intervals give a frame rate");
        assert!((fps - 62.5).abs() < 0.01);
    }

    #[test]
    fn a_high_rate_ring_measures_the_panel_rate() {
        // Eight milliseconds between presents is 125 fps; the HUD reads the ring, not a 60 Hz
        // constant, so a 120 Hz phone shows its real cadence.
        let samples = [sample(1, 8, 0), sample(2, 8, 0), sample(2, 8, 0)];
        let mut scratch = [0; FRAME_SAMPLES];
        let f = Figures::of(&samples, &mut scratch, 8_333_333);
        let fps = f.fps.expect("intervals give a frame rate");
        assert!((fps - 125.0).abs() < 0.01, "{fps}");
    }

    #[test]
    fn the_header_names_the_display_rate() {
        assert_eq!(
            header(Some(Duration::from_nanos(8_333_333)), None, 240),
            "PERF · display 120 Hz · 240 frames"
        );
        assert_eq!(
            header(Some(Duration::from_nanos(16_666_667)), None, 120),
            "PERF · display 60 Hz · 120 frames"
        );
        assert_eq!(header(None, None, 1), "PERF · 60 Hz assumed · 1 frames");
    }

    /// A 120 Hz panel can be running at 60: the header tells the two apart, which is what a
    /// smoothness report has to start with.
    #[test]
    fn the_header_names_the_rate_the_panel_is_running_at() {
        assert_eq!(
            header(Some(Duration::from_nanos(8_333_333)), Some(60.0), 240),
            "PERF · display 120 Hz · panel 60 Hz"
        );
        assert_eq!(
            header(Some(Duration::from_nanos(8_333_333)), Some(119.9), 240),
            "PERF · display 120 Hz · panel 120 Hz"
        );
    }

    #[test]
    fn no_frames_is_no_figures() {
        let mut scratch = [0; FRAME_SAMPLES];
        let f = Figures::of(&[], &mut scratch, 16_666_667);
        assert_eq!(f.frames, 0);
        assert_eq!(f.fps, None);
        assert_eq!(hit_rate(0, 0), "—");
        assert_eq!(hit_rate(3, 1), "75.0%");
    }
}
