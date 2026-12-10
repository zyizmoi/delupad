//! delu: per-view render counters for the perf harness and the app's Perf HUD (feature
//! `render-counts`, reached through the app's `devtools` or `perf-hud` feature).
//!
//! Counts, per view type, how many times a view rendered and how many times a cached view was
//! reused instead of rendered, plus how many times a window drew. The harness (`devtools bench`,
//! `devtools idle`) takes a snapshot before and after a step and reports the difference.
//!
//! The second half, turned on only while the app shows its Perf HUD ([`set_frame_recording`]),
//! keeps a fixed ring of per-frame costs (draw, its layout/prepaint/paint split and the
//! input-to-paint latency) and counts shaped-line and glyph-atlas cache lookups. It allocates
//! nothing per frame: the ring is a fixed thread-local array. Everything runs on the main thread,
//! so the counters are thread-local and take no lock.

use crate::EntityId;
use gpui_scheduler::Instant;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    time::Duration,
};

/// What the counters hold at one moment. Subtract an earlier snapshot with [`RenderCounts::since`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderCounts {
    /// Renders per view type name (`std::any::type_name` of the entity's state).
    pub renders: BTreeMap<&'static str, u64>,
    /// Cache hits per view type name: a cached view replayed last frame instead of rendering.
    pub reused: BTreeMap<&'static str, u64>,
    /// Calls of `Window::draw`.
    pub draws: u64,
}

impl RenderCounts {
    /// The counts accumulated since `earlier`, which must be an earlier snapshot.
    pub fn since(&self, earlier: &RenderCounts) -> RenderCounts {
        fn diff(
            now: &BTreeMap<&'static str, u64>,
            before: &BTreeMap<&'static str, u64>,
        ) -> BTreeMap<&'static str, u64> {
            now.iter()
                .filter_map(|(k, v)| {
                    let d = v.saturating_sub(before.get(k).copied().unwrap_or(0));
                    (d > 0).then_some((*k, d))
                })
                .collect()
        }
        RenderCounts {
            renders: diff(&self.renders, &earlier.renders),
            reused: diff(&self.reused, &earlier.reused),
            draws: self.draws.saturating_sub(earlier.draws),
        }
    }
}

/// Entity ids kept to name a reused view; cleared when it grows past this many (dev builds only).
const MAX_NAMES: usize = 8192;

#[derive(Default)]
struct State {
    counts: RenderCounts,
    names: std::collections::HashMap<EntityId, &'static str>,
}

thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

/// A view of type `name` rendered.
pub(crate) fn render(name: &'static str, id: EntityId) {
    STATE.with_borrow_mut(|s| {
        *s.counts.renders.entry(name).or_default() += 1;
        if s.names.len() >= MAX_NAMES {
            s.names.clear();
        }
        s.names.insert(id, name);
    });
}

/// A cached view was replayed instead of rendered.
pub(crate) fn reuse(id: EntityId) {
    STATE.with_borrow_mut(|s| {
        let name = s.names.get(&id).copied().unwrap_or("(unrendered)");
        *s.counts.reused.entry(name).or_default() += 1;
    });
}

/// A window drew.
pub(crate) fn draw() {
    STATE.with_borrow_mut(|s| s.counts.draws += 1);
}

/// The counters now.
pub fn snapshot() -> RenderCounts {
    STATE.with_borrow(|s| s.counts.clone())
}

// ---- per-frame and cache sampling for the Perf HUD

/// How many frames the [`FrameSample`] ring keeps: four seconds at 60 Hz.
pub const FRAME_SAMPLES: usize = 240;

/// What one drawn frame cost. Durations are nanoseconds, clamped to `u32`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSample {
    /// From the start of the root layout to the end of paint.
    pub draw_ns: u32,
    /// `request_layout`, the root views rendered and laid out.
    pub request_layout_ns: u32,
    /// Prepaint: layout and element prepaint, deferred draws and prompts included.
    pub prepaint_ns: u32,
    /// Painting into the scene.
    pub paint_ns: u32,
    /// `PlatformWindow::draw`: walking the scene through the GPU, submitting it and presenting
    /// it. Outside `draw_ns`, and on Android the part a frame spends in the driver.
    pub present_ns: u32,
    /// Input-to-paint latency when this frame answered an input event; 0 otherwise.
    pub input_to_paint_ns: u32,
    /// Time since the previous presented frame; 0 for the first frame or after a pause.
    pub present_interval_ns: u32,
    /// What the presented scene held, by primitive kind. The GPU instance buffers are these
    /// arrays, so this is the per-frame scene-walk and upload size in instances.
    pub scene: SceneCounts,
    /// The navigation that asked for this frame, set by the app's `set_trigger`; empty for an
    /// idle or unmarked frame.
    pub trigger: &'static str,
    /// Shaped-line and glyph-atlas misses *in this frame* (the spike's own cost, not the
    /// cumulative counters'). Monochrome atlas only, like [`CacheCounts::atlas_misses`].
    pub line_misses: u32,
    pub atlas_misses: u32,
}

/// The primitives of a presented frame's scene, one count per GPU instance array. A frame's
/// instance bytes are these numbers times their stride, so the counts show what a frame asks
/// the renderer to walk and upload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneCounts {
    /// Rounded rectangles (chrome, fills, selection, carets).
    pub quads: u32,
    /// Drop shadows, each a fill in its own pass.
    pub shadows: u32,
    /// Vector paths and their tiles (borders, icons, the reader's underlines).
    pub paths: u32,
    /// Text underlines and strikethroughs, one per decorated run.
    pub underlines: u32,
    /// Monochrome glyph and icon sprites, one per glyph drawn.
    pub monochrome: u32,
    /// Subpixel (dual-source) glyph sprites.
    pub subpixel: u32,
    /// Colour emoji and picture sprites.
    pub polychrome: u32,
    /// Platform surfaces (native views painted by the platform).
    pub surfaces: u32,
    /// Primitives recorded for cached-view replay (every painted primitive, once).
    pub paint_operations: u32,
}

/// Shaped-line and glyph-atlas cache lookups since the last [`set_frame_recording`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheCounts {
    /// A shaped line found in the current or previous frame's line layout cache.
    pub line_hits: u64,
    /// A line the text system had to shape.
    pub line_misses: u64,
    /// A glyph found in the sprite atlas.
    pub atlas_hits: u64,
    /// A glyph the atlas had to rasterise.
    pub atlas_misses: u64,
}
// delu: misses since the last painted frame, taken at frame end so a spike line can
// attribute shaping and rasterisation to the frame that paid for them.
thread_local! {
    static PENDING: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

fn note_line_miss() {
    PENDING.with(|p| {
        let (l, a) = p.get();
        p.set((l.saturating_add(1), a));
    });
}

fn note_atlas_miss() {
    PENDING.with(|p| {
        let (l, a) = p.get();
        p.set((l, a.saturating_add(1)));
    });
}

/// A gap longer than this between presents is an idle pause, not a frame interval.
const PAUSE: Duration = Duration::from_millis(250);

struct FrameRecording {
    frames: [FrameSample; FRAME_SAMPLES],
    /// Where the next frame goes.
    next: usize,
    /// Frames recorded in total; the ring holds the last `min(written, FRAME_SAMPLES)`.
    written: u64,
    /// An input event that caused a frame, waiting for it to paint.
    input_at: Option<Instant>,
    /// The tap instant `input_caused_frame` last anchored: animation frames re-stamp it
    /// while a settle runs, so its frames carry input→paint samples.
    settle_anchor: Option<Instant>,
    /// The last present, for the interval to the next.
    last_present: Option<Instant>,
    /// Whether the newest frame has been presented (an animation-only present must not
    /// overwrite its interval).
    awaiting_present: bool,
    caches: CacheCounts,
    /// The last navigation the app marked; copied into each frame that follows it.
    trigger: &'static str,
}

impl Default for FrameRecording {
    fn default() -> Self {
        Self {
            frames: [FrameSample::default(); FRAME_SAMPLES],
            next: 0,
            written: 0,
            input_at: None,
            settle_anchor: None,
            last_present: None,
            awaiting_present: false,
            caches: CacheCounts::default(),
            trigger: "",
        }
    }
}

thread_local! {
    static FRAMES: RefCell<FrameRecording> = RefCell::new(FrameRecording::default());
    static RECORDING: Cell<bool> = const { Cell::new(false) };
}

fn recording() -> bool {
    RECORDING.with(Cell::get)
}

fn nanos(duration: Duration) -> u32 {
    u32::try_from(duration.as_nanos()).unwrap_or(u32::MAX)
}

/// Turns the frame and cache sampling on or off and starts a fresh ring. The render and draw
/// counters above stay as they are (the perf harness reads them even when the HUD is hidden);
/// when this is off, nothing below is recorded and the hooks are one branch.
pub fn set_frame_recording(on: bool) {
    RECORDING.with(|c| c.set(on));
    FRAMES.with_borrow_mut(|f| *f = FrameRecording::default());
}

/// Clears the frame window without turning recording off: a HUD reset must start a fresh
/// measurement, not keep the last 240 frames and their input latency.
pub fn clear_frames() {
    FRAMES.with_borrow_mut(|f| {
        f.next = 0;
        f.written = 0;
        f.input_at = None;
        f.settle_anchor = None;
        f.last_present = None;
        f.awaiting_present = false;
        f.caches = CacheCounts::default();
        f.trigger = "";
    });
}

/// Marks the navigation the next painted frame belongs to. The first mark after a painted
/// frame wins: a render-time mark must not relabel a user action another handler already
/// marked (the switch's `note:open` would become `drawer:close`). The mark is consumed by
/// the next painted frame only, so settle frames after it are unmarked.
pub fn set_trigger(trigger: &'static str) {
    FRAMES.with_borrow_mut(|f| {
        if f.trigger.is_empty() {
            f.trigger = trigger;
        }
    });
}

/// The start of a draw, when sampling is on.
pub(crate) fn frame_begin() -> Option<Instant> {
    recording().then(Instant::now)
}

/// Records a painted frame from the start returned by [`frame_begin`].
pub(crate) fn frame_painted(
    start: Instant,
    request_layout: Duration,
    prepaint: Duration,
    paint: Duration,
) {
    if !recording() {
        return;
    }
    let now = Instant::now();
    let take = PENDING.with(|p| {
        let v = p.get();
        p.set((0, 0));
        v
    });
    FRAMES.with_borrow_mut(|f| {
        let input = f
            .input_at
            .take()
            .filter(|at| now.saturating_duration_since(*at) <= Duration::from_secs(1));
        let sample = FrameSample {
            draw_ns: nanos(now.saturating_duration_since(start)),
            request_layout_ns: nanos(request_layout),
            prepaint_ns: nanos(prepaint),
            paint_ns: nanos(paint),
            present_ns: 0,
            input_to_paint_ns: input.map_or(0, |at| nanos(now.saturating_duration_since(at))),
            present_interval_ns: 0,
            scene: SceneCounts::default(),
            trigger: std::mem::take(&mut f.trigger),
            line_misses: take.0,
            atlas_misses: take.1,
        };
        f.frames[f.next] = sample;
        f.next = (f.next + 1) % FRAME_SAMPLES;
        f.written = f.written.saturating_add(1);
        f.awaiting_present = true;
    });
}

/// Records a present: the interval since the previous one, the time `present` took and the
/// scene it presented go on the frame just drawn. `present` is the platform's draw, from the
/// scene walk through the GPU to the compositor hand-off: the frame's cost outside `draw_ns`,
/// which is where a phone spends its Vulkan time.
pub(crate) fn frame_presented(present: Duration, scene: SceneCounts) {
    if !recording() {
        return;
    }
    let now = Instant::now();
    FRAMES.with_borrow_mut(|f| {
        let interval = f
            .last_present
            .map(|at| now.saturating_duration_since(at))
            .filter(|gap| *gap <= PAUSE);
        f.last_present = Some(now);
        if !f.awaiting_present {
            return;
        }
        f.awaiting_present = false;
        let newest = (f.next + FRAME_SAMPLES - 1) % FRAME_SAMPLES;
        f.frames[newest].present_interval_ns = interval.map_or(0, nanos);
        f.frames[newest].present_ns = nanos(present);
        f.frames[newest].scene = scene;
    });
}

/// An input event began, when sampling is on: the start of its latency measurement.
pub(crate) fn input_began() -> Option<Instant> {
    recording().then(Instant::now)
}

/// The input at `start` caused a frame: that frame's paint end is its latency.
pub(crate) fn input_caused_frame(start: Instant) {
    if !recording() {
        return;
    }
    FRAMES.with_borrow_mut(|f| {
        f.input_at = Some(start);
        f.settle_anchor = Some(start);
    });
}
/// Marks an animation frame as answering the settle a tap began, so a settle's
/// input→paint figures rest on its frames, not one sample (spec §2.5: the drawer close p95
/// was inconclusive). The frame's own latency is measured from the previous present, not
/// from the tap: tap-anchored, every settle frame would report the settle's whole elapsed
/// time and the p95 would read the animation's duration (240-360 ms), not frame latency.
/// The first frame keeps the tap's real sample (`input_at` is still set then); later queued
/// frames re-stamp from `last_present`, and the filter in `frame_painted` drops a stale
/// stamp older than a second.
#[cfg(feature = "render-counts")]
pub(crate) fn animation_frame_input() {
    if !recording() {
        return;
    }
    FRAMES.with_borrow_mut(|f| {
        if f.input_at.is_none() && f.settle_anchor.is_some() {
            f.input_at = f.last_present.or(f.settle_anchor);
        }
    });
}

/// Copies the ring oldest first, up to `out.len()` samples, and returns how many samples were
/// copied. Allocates nothing.
pub fn copy_frames(out: &mut [FrameSample]) -> usize {
    FRAMES.with_borrow(|f| {
        let held = f.written.min(FRAME_SAMPLES as u64) as usize;
        let n = held.min(out.len());
        let first = (f.next + FRAME_SAMPLES - n) % FRAME_SAMPLES;
        for (i, slot) in out[..n].iter_mut().enumerate() {
            *slot = f.frames[(first + i) % FRAME_SAMPLES];
        }
        n
    })
}

/// The shaped-line and glyph-atlas lookups since sampling was turned on.
pub fn cache_counts() -> CacheCounts {
    FRAMES.with_borrow(|f| f.caches)
}

/// A shaped line was found (`hit`) or shaped (`miss`).
pub(crate) fn line_lookup(hit: bool) {
    if !recording() {
        return;
    }
    if !hit {
        note_line_miss();
    }
    FRAMES.with_borrow_mut(|f| {
        if hit {
            f.caches.line_hits += 1;
        } else {
            f.caches.line_misses += 1;
        }
    });
}

/// A glyph-atlas lookup: `glyph` is false for images and SVGs, which share the atlas.
pub(crate) fn atlas_lookup(glyph: bool, hit: bool) {
    if !glyph || !recording() {
        return;
    }
    if !hit {
        note_atlas_miss();
    }
    FRAMES.with_borrow_mut(|f| {
        if hit {
            f.caches.atlas_hits += 1;
        } else {
            f.caches.atlas_misses += 1;
        }
    });
}
