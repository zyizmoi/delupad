//! The Perf HUD (feature `perf-hud`): an optional translucent overlay of frame times, input
//! latency, process cost and text-cache hit rates, for the personal dev builds.
//!
//! Private builds only. With the feature off this module is not compiled, and with it on the HUD
//! costs nothing until developer mode is turned on: GPUI's frame ring and cache counters are off
//! (`render_counts::set_frame_recording`), and the overlay asks for no frame of its own. While it
//! is shown, the numbers are kept in GPUI's fixed 240-frame ring (about four seconds at 60 Hz) and
//! this module's fixed arrays; drawing only reuses the plan and processes are sampled at most once
//! a second. The text is rebuilt about three times a second, and only while frames are already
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
use gpui::{
    AnyElement, App, Bounds, Context, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, actions, canvas, deferred, div, point, px,
    size,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::{Duration, Instant};

actions!(workspace, [TogglePerfHud]);

/// The HUD's text is rebuilt at this interval, inside the 2–4 Hz the constitution asks for.
const REFRESH: Duration = Duration::from_millis(320);

/// The frame budget GPUI judges against when a display reports no refresh interval (60 Hz), and
/// the floor it never goes under (the fastest 120 Hz displays).
const UNKNOWN_BUDGET_NS: u128 = 16_666_667;
const BUDGET_FLOOR_NS: u128 = 8_333_333;

/// How many lines the overlay can show.
const LINES: usize = 8;
/// The HUD's fixed width, and its height before the first frame measures it.
const HUD_W: f32 = 344.;
const HUD_H: f32 = 8. + LINES as f32 * 14. + 8.;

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

/// Turn GPUI's sampling on with the HUD and off with it, so a hidden HUD records nothing.
fn apply_recording(cx: &mut App) {
    let on = visible();
    gpui::render_counts::set_frame_recording(on);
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

/// ⌘⇧P (Ctrl+Shift+P on a PC): hide or show the HUD, only while developer mode is on.
pub(crate) fn toggle(cx: &mut App) {
    if !crate::settings::prefs().developer_mode {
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
    /// The HUD's box as last painted, for the drag's offset and the clamp.
    bounds: Rc<Cell<Option<Bounds<gpui::Pixels>>>>,
    /// The stored position was read from the preferences.
    loaded: bool,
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
            bounds: Rc::new(Cell::new(None)),
            loaded: false,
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
    input_last_ns: Option<u32>,
    input_p95_ns: Option<u32>,
}

impl Figures {
    /// The frame figures for `samples` (oldest first), judging a frame over `budget_ns`.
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
            cpu_ns += u64::from(sample.draw_ns);
            if sample.draw_ns > budget_ns {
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
            *slot = sample.draw_ns;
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
            figures.input_last_ns = Some(scratch[inputs - 1]);
            figures.input_p95_ns = Some(scratch[(inputs - 1) * 95 / 100]);
        }
        figures
    }
}

/// Keep a box of `size` inside a window of `extent`, with 8 px of air.
fn clamp_axis(value: gpui::Pixels, extent: gpui::Pixels, size: gpui::Pixels) -> gpui::Pixels {
    let max = (f32::from(extent) - f32::from(size) - 8.).max(8.);
    value.clamp(px(8.), px(max))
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
        // The default corner is bottom-left, above the status bar; a stored or dragged position is
        // clamped inside the window, and re-clamped on every resize.
        let vp = window.viewport_size();
        let box_ = self
            .bounds
            .get()
            .map_or_else(|| size(px(HUD_W), px(HUD_H)), |b| b.size);
        let default = point(
            px(12.),
            px((f32::from(vp.height) - 28. - f32::from(box_.height) - 12.).max(8.)),
        );
        let mut pos = self.pos.unwrap_or(default);
        pos.x = clamp_axis(pos.x, vp.width, box_.width);
        pos.y = clamp_axis(pos.y, vp.height, box_.height);
        self.pos = Some(pos);
        let panel = self.panel(pos, box_, cx);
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
                            w.perf_hud.dragged(ev.position, grab, window);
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
        pos: gpui::Point<gpui::Pixels>,
        box_: gpui::Size<gpui::Pixels>,
        cx: &mut Context<crate::app::Workspace>,
    ) -> AnyElement {
        let lines = self.lines.clone();
        let bounds = self.bounds.clone();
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
            .w(box_.width)
            .min_h(box_.height)
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(alpha(delu_theme::color(Token::Rule2), 0.9))
            .bg(alpha(delu_theme::color(Token::Raised), 0.86))
            .font_family(theme::MONO_FONT)
            .text_size(px(10.5))
            .line_height(px(14.))
            .text_color(delu_theme::color(Token::Ink))
            .occlude()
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
                canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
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
    fn start_drag(&mut self, at: gpui::Point<gpui::Pixels>) {
        let origin = self
            .bounds
            .get()
            .map_or(point(px(10.), px(10.)), |b| b.origin);
        self.grab = Some(at - origin);
    }

    /// A move while dragging: follow the pointer, clamped inside the window.
    fn dragged(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        grab: gpui::Point<gpui::Pixels>,
        window: &Window,
    ) {
        let vp = window.viewport_size();
        let box_ = self
            .bounds
            .get()
            .map_or_else(|| size(px(HUD_W), px(HUD_H)), |b| b.size);
        let mut pos = at - grab;
        pos.x = clamp_axis(pos.x, vp.width, box_.width);
        pos.y = clamp_axis(pos.y, vp.height, box_.height);
        self.pos = Some(pos);
    }

    /// Let go: keep the position, and remember it in the dev preferences.
    fn end_drag(&mut self) {
        self.grab = None;
        self.save();
    }

    /// Double-click or the reset control: back to the default corner.
    fn reset(&mut self) {
        self.pos = None;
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
        let usage = self.process.sample();
        let caches = gpui::render_counts::cache_counts();

        let mut lines = std::mem::take(&mut self.lines);
        lines.clear();
        if figures.frames == 0 {
            lines.push("PERF · collecting…".into());
        } else {
            let hz = refresh_interval.map_or_else(
                || "60 Hz assumed".to_string(),
                |interval| format!("{:.0} Hz", 1. / interval.as_secs_f64()),
            );
            lines.push(format!("PERF · {hz} · {} frames", figures.frames).into());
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
            lines.push(match (figures.input_last_ns, figures.input_p95_ns) {
                (Some(last), Some(p95)) => {
                    format!("input→paint {} ms · p95 {}", ms(last), ms(p95)).into()
                }
                _ => "input→paint —".into(),
            });
        }
        let cpu = usage
            .cpu_pct
            .map_or_else(|| "—".into(), |pct| format!("{pct:.1}%"));
        let rss = usage
            .rss_mib
            .map_or_else(|| "—".into(), |mib| format!("{mib:.0} MiB"));
        let wake = usage
            .wakeups_per_s
            .map_or_else(|| "—".into(), |rate| format!("{rate:.2}/s"));
        lines.push(format!("cpu {cpu} · rss {rss} · wake {wake}").into());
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
}

#[cfg(test)]
mod tests {
    use super::{Figures, hit_rate};
    use gpui::render_counts::{FRAME_SAMPLES, FrameSample};

    fn sample(draw_ms: u32, interval_ms: u32, input_ms: u32) -> FrameSample {
        FrameSample {
            draw_ns: draw_ms * 1_000_000,
            request_layout_ns: 1_000_000,
            prepaint_ns: 2_000_000,
            paint_ns: 1_000_000,
            input_to_paint_ns: input_ms * 1_000_000,
            present_interval_ns: interval_ms * 1_000_000,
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
        assert_eq!((f.min_ns, f.max_ns), (1_000_000, 30_000_000));
        assert!((f.avg_ns - 9_250_000.).abs() < 1.);
        // Zed's overlay formula: (len - 1) * p / 100.
        assert_eq!(f.p95_ns, 4_000_000);
        assert_eq!(f.p99_ns, 4_000_000);
        assert_eq!(f.over, 1);
        assert_eq!(f.input_last_ns, Some(9_000_000));
        let fps = f.fps.expect("intervals give a frame rate");
        assert!((fps - 62.5).abs() < 0.01);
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
