//! A bounded ring of the last drawn frames' re-wrap state, for the browser's `__delu.rewrap()`
//! probe (`debug-api` builds only; never in a release graph).
//!
//! QA asserts on the frame that lands, not on wall-clock seconds: a tab the compositor is not
//! driving draws only when something forces it (a screenshot, `__delu.draw()`), so "one frame
//! later" is a state to read, not a duration to wait (web QA 74). Each row is one drawn frame:
//! what triggered it, the window and the pane it laid out for, the text column's painted place
//! and width (the previous frame's, read during the next frame's render), the re-wrap's change
//! and its legs, the note's arrival and fade, the motion level, and whether a follow-up frame was
//! asked for and ran.
//!
//! Nothing runs at rest: a row is written by a frame, and a frame is drawn only when something
//! asked for it. The ring is 64 rows, about one second of frames, and never grows.

#![cfg_attr(
    not(target_family = "wasm"),
    allow(dead_code, reason = "the browser's __delu.rewrap() is the only reader")
)]

use std::cell::RefCell;
use std::collections::VecDeque;

/// Rows kept: about a second at 60 Hz, enough to walk a resize and its glide.
const FRAMES: usize = 64;

/// One drawn frame's re-wrap state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    pub trigger: &'static str,
    pub viewport_changed: bool,
    pub shape_changed: bool,
    pub window_w: f32,
    pub pane_w: f32,
    /// The reported width the editor's layout read this frame (the measured wrapper's, or none).
    pub reported_w: Option<f32>,
    /// The text column's painted place last frame (`page-text`), and its width. None: not painted yet.
    pub column_x: Option<f32>,
    pub column_w: Option<f32>,
    /// The width change in flight (before, after).
    pub change: Option<(f32, f32)>,
    /// The editor's text column width at its last layout.
    pub reflow_width: f32,
    /// The painted column offset and the card column's offset this frame.
    pub column_offset: f32,
    pub cards_x: f32,
    pub blocks: u32,
    pub units: u32,
    pub at_none: u32,
    pub frames_called: u32,
    pub frames_moving: u32,
    pub active: bool,
    /// Both legs have a start: the frame painted them.
    pub column_at: bool,
    pub width_at: bool,
    pub over_ms: f32,
    pub streaming: bool,
    pub since_last_ms: f32,
    /// The note's opening fade: whether it has a start, its age, and its opacity this frame.
    pub note_arrival: bool,
    pub note_age_ms: f32,
    pub fade: f32,
    pub level: &'static str,
    /// A follow-up frame was asked for on this frame.
    pub followup_requested: bool,
    /// This frame is the follow-up a request asked for, and the time since the request.
    pub followup_ran: bool,
    pub since_followup_ms: Option<f32>,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            trigger: "other_frame",
            viewport_changed: false,
            shape_changed: false,
            window_w: 0.,
            pane_w: 0.,
            reported_w: None,
            column_x: None,
            column_w: None,
            change: None,
            reflow_width: 0.,
            column_offset: 0.,
            cards_x: 0.,
            blocks: 0,
            units: 0,
            at_none: 0,
            frames_called: 0,
            frames_moving: 0,
            active: false,
            column_at: false,
            width_at: false,
            over_ms: 0.,
            streaming: false,
            since_last_ms: -1.,
            note_arrival: false,
            note_age_ms: -1.,
            fade: 1.,
            level: "Playful",
            followup_requested: false,
            followup_ran: false,
            since_followup_ms: None,
        }
    }
}

#[derive(Default)]
struct Ring {
    frames: VecDeque<Row>,
    /// Page time (ms) the frame after this one was asked for, and when it actually ran.
    requested_at: Option<f64>,
    ran_at: Option<f64>,
}

thread_local! {
    static RING: RefCell<Ring> = RefCell::new(Ring::default());
}

/// Page time in ms; only differences matter (the web's `performance.now` clock).
pub(crate) fn now_ms() -> f64 {
    static START: std::sync::LazyLock<web_time::Instant> =
        std::sync::LazyLock::new(web_time::Instant::now);
    START.elapsed().as_secs_f64() * 1000.
}

/// The follow-up a request asked for runs now (its notify delivered by the frame loop).
pub(crate) fn followup_ran() {
    RING.with(|r| r.borrow_mut().ran_at = Some(now_ms()));
}

/// Records one drawn frame. `row` holds what this frame's render knows; the ring fills the
/// follow-up's timing and trims itself to [`FRAMES`].
pub(crate) fn push(mut row: Row) {
    RING.with(|r| {
        let mut ring = r.borrow_mut();
        if let Some(ran) = ring.ran_at.take() {
            row.followup_ran = true;
            if row.trigger == "other_frame" {
                row.trigger = "followup_frame";
            }
            row.since_followup_ms = Some((ran - ring.requested_at.unwrap_or(ran)) as f32);
        }
        if ring.frames.len() == FRAMES {
            ring.frames.pop_front();
        }
        ring.frames.push_back(row);
    });
}

/// The frame just recorded asked for a follow-up: its row says so, and the run is timed from here.
pub(crate) fn note_requested() {
    RING.with(|r| {
        let mut ring = r.borrow_mut();
        ring.requested_at = Some(now_ms());
        if let Some(last) = ring.frames.back_mut() {
            last.followup_requested = true;
        }
    });
}

/// The ring as JSON, oldest first.
pub(crate) fn json() -> String {
    RING.with(|r| {
        let ring = r.borrow();
        let frames: Vec<serde_json::Value> = ring.frames.iter().map(row_json).collect();
        serde_json::json!({
            "frames": frames,
            "level": ring.frames.back().map(|f| f.level).unwrap_or("Playful"),
            "frozen": crate::design::motion::frozen(),
        })
        .to_string()
    })
}

/// Empties the ring (a probe's next step reads only its own frames).
pub(crate) fn clear() {
    RING.with(|r| {
        let mut ring = r.borrow_mut();
        ring.frames.clear();
        ring.requested_at = None;
        ring.ran_at = None;
    });
}

fn opt(v: Option<f32>) -> serde_json::Value {
    v.map_or(serde_json::Value::Null, |v| serde_json::json!(v))
}

fn row_json(f: &Row) -> serde_json::Value {
    serde_json::json!({
        "trigger": f.trigger,
        "viewport_changed": f.viewport_changed,
        "shape_changed": f.shape_changed,
        "window_w": f.window_w,
        "pane_w": f.pane_w,
        "reported_w": opt(f.reported_w),
        "cached_column_x": opt(f.column_x),
        "cached_column_w": opt(f.column_w),
        "reflow": {
            "active": f.active,
            "blocks": f.blocks,
            "units": f.units,
            "at_none": f.at_none,
            "frames_called": f.frames_called,
            "frames_moving": f.frames_moving,
            "change": f.change.map(|(a, b)| [a, b]),
            "width": f.reflow_width,
            "column_x": f.column_offset,
            "cards_x": f.cards_x,
            "column_at": f.column_at,
            "width_at": f.width_at,
            "over_ms": f.over_ms,
            "streaming": f.streaming,
            "since_last_ms": f.since_last_ms,
        },
        "note_arrival": f.note_arrival,
        "note_age_ms": f.note_age_ms,
        "fade_opacity": f.fade,
        "level": f.level,
        "followup_requested": f.followup_requested,
        "followup_ran": f.followup_ran,
        "since_followup_ms": opt(f.since_followup_ms),
    })
}
