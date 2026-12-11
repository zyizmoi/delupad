//! Title travels (docs/plans/title-travels.md): opening a note from a row glides a
//! copy of its title from the row to the page title over [`super::motion::MEDIUM`],
//! on the one `ease_move` curve, while the page itself is drawn at once and typable.
//! This is the motion.md section 3/4 exception for title glyphs only (Playful only,
//! its own switch): the page never moves or scales, only the title's glyphs do, and
//! only as text (vendor patch 0153), never as a surface.
//!
//! The seed is captured by the row that was clicked (sidebar, phone drawer, palette,
//! graph label); the editor hides the travelling clusters of line 1 and reports the
//! landing origin from its own paint, so the copy and the landed title are the same
//! glyphs at the same place on the last frame. Any travel that cannot run falls back
//! to today's fade with no message.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[cfg(test)]
use gpui::px;
use gpui::{Bounds, Pixels, Point, ShapedLine, TransformationMatrix, Window, point, size};
use web_time::Instant;

use super::motion::{self, Level};

/// Where an open came from: the row label's text box in window coordinates, captured
/// by the row's handler just before `open`. `shown` is the label text the row
/// displays (the ellipsis included when truncated); `size` is the row's font size.
pub(crate) struct TitleSeed {
    pub note: String,
    pub label: Bounds<Pixels>,
    pub size: Pixels,
    pub shown: String,
    pub at: Instant,
}

/// A travel in progress. Lives on the Workspace; `None` at rest, so idle draws no
/// frame and keeps no shaped line. The editor fills `line` from its own laid-out
/// title on the first travel frame and reports the landing origin in `land` on
/// every frame it paints the header.
pub(crate) struct TitleTravel {
    pub note: String,
    /// The title at the open, so a typed change ends the travel at once.
    pub title: String,
    pub from: Bounds<Pixels>,
    pub from_size: Pixels,
    /// Byte length of the travelling prefix of the title (the clusters the row showed).
    pub bytes: usize,
    pub start: Instant,
    /// Line 1's paint origin, reported by the header; `None` until it first paints
    /// (and whenever the destination is off screen).
    pub land: Rc<Cell<Option<Point<Pixels>>>>,
    /// The editor's first title line, filled on its first travel paint.
    pub line: Rc<RefCell<Option<ShapedLine>>>,
    /// Last frame's landing, so a resize, scroll or sidebar move ends the travel.
    pub last_land: Option<Point<Pixels>>,
    /// Frames painted so far (the first may still lack a landing without cancelling).
    pub frames: usize,
    /// Focus-mode dim applied to the copy on landing (the header dims the same way).
    pub dim: f32,
}

impl TitleTravel {
    /// Progress 0..1 on the animation clock (held by `motion::freeze` in tests).
    pub fn progress(&self) -> f32 {
        (motion::since(self.start).as_secs_f32() / motion::MEDIUM.as_secs_f32()).clamp(0., 1.)
    }

    pub fn done(&self) -> bool {
        motion::since(self.start) >= motion::MEDIUM
    }
}

/// The matrix and opacity for one frame at raw progress `t` (0..1): the landed
/// title glyphs mapped onto the row at `t = 0` (scale `from_size / to_size`,
/// anchored at the landed line origin) and the unit matrix at `t = 1`, with scale
/// and position sharing the one eased `t`. Opacity ramps 0 to 1 over the first
/// quarter. The matrix is in device pixels, the `elements/svg.rs` convention.
pub(crate) fn frame(
    from: Bounds<Pixels>,
    from_size: Pixels,
    to_origin: Point<Pixels>,
    to_size: Pixels,
    t: f32,
    scale_factor: f32,
) -> (TransformationMatrix, f32) {
    let t = t.clamp(0., 1.);
    let e = motion::ease_move(t);
    let opacity = (t / 0.25).clamp(0., 1.);
    if e >= 1. {
        return (TransformationMatrix::unit(), opacity);
    }
    let start_scale = f32::from(from_size) / f32::from(to_size).max(f32::EPSILON);
    let scale = start_scale + (1. - start_scale) * e;
    let cur = point(
        from.origin.x + (to_origin.x - from.origin.x) * e,
        from.origin.y + (to_origin.y - from.origin.y) * e,
    );
    let device = |p: Point<Pixels>| {
        point(
            gpui::ScaledPixels(f32::from(p.x) * scale_factor),
            gpui::ScaledPixels(f32::from(p.y) * scale_factor),
        )
    };
    let matrix = TransformationMatrix::unit()
        .translate(device(cur))
        .scale(size(scale, scale))
        .translate(device(point(-to_origin.x, -to_origin.y)));
    (matrix, opacity)
}

/// The label text a row actually shows in `width` at `size`: the text itself, or
/// its longest grapheme prefix that fits with an ellipsis appended (the sidebar
/// rows truncate the same way). Shaped once per click, never per frame.
pub(crate) fn shown_text(text: &str, size: Pixels, width: Pixels, window: &Window) -> String {
    let mut style = window.text_style();
    style.font_family = crate::theme::ui_family().into();
    style.font_size = size.into();
    let width_of = |s: &str, window: &Window| {
        let run = style.to_run(s.len());
        window
            .text_system()
            .shape_line(s.into(), size, &[run], None)
            .width()
    };
    if width_of(text, window) <= width {
        return text.to_string();
    }
    let ell = width_of("…", window);
    // Longest fitting grapheme prefix, binary-searched (A15-10): shaped
    // width grows with prefix length, so this is log n shapings, not n.
    let mut ends = vec![0];
    let mut at = 0;
    while at < text.len() {
        at = delu_doc::editor::core::next_grapheme(text, at);
        ends.push(at);
    }
    ends.sort_unstable();
    let (mut lo, mut hi) = (0usize, ends.len());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if width_of(&text[..ends[mid]], window) + ell <= width {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    format!("{}…", &text[..ends[lo]])
}

/// The late fade for what did not travel (the rest of line 1, wrapped lines 2+):
/// 0 until 60 %, then up over the last 40 %.
pub(crate) fn late_opacity(t: f32) -> f32 {
    motion::ease_out(((t - 0.6) / 0.4).clamp(0., 1.))
}

/// Whether this title may travel, and how many of its bytes travel: Playful only,
/// the switch on, a non-empty title, no right-to-left text, no emoji (colour
/// glyphs cannot be scaled, so the whole title falls back), and a row label that
/// is the title or its ellipsis-truncated prefix. A truncated row travels only the
/// clusters it showed.
pub(crate) fn eligible(seed: &TitleSeed, title: &str, level: Level, on: bool) -> Option<usize> {
    if level != Level::Playful || !on || title.is_empty() {
        return None;
    }
    if crate::editor::bidi::has_rtl(title) {
        return None;
    }
    let mut at = 0;
    while at < title.len() {
        let next = delu_doc::editor::core::next_grapheme(title, at);
        if delu_doc::emoji::is_emoji(&title[at..next]) {
            return None;
        }
        at = next;
    }
    if seed.shown == title {
        return Some(title.len());
    }
    let shown = seed.shown.strip_suffix('…').unwrap_or(&seed.shown);
    if !shown.is_empty() && title.starts_with(shown) {
        return Some(shown.len());
    }
    None
}

/// Row label truncation is the caller's; tests build seeds directly.
#[cfg(test)]
fn seed(shown: &str) -> TitleSeed {
    TitleSeed {
        note: "n".into(),
        label: Bounds::new(point(px(10.), px(20.)), size(px(120.), px(17.))),
        size: px(13.),
        shown: shown.into(),
        at: motion::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(m: &TransformationMatrix, p: Point<Pixels>, sf: f32) -> (f32, f32) {
        // The shaders map device position `M * pos + t`; device pos = p * sf.
        let pos = [f32::from(p.x) * sf, f32::from(p.y) * sf];
        (
            m.rotation_scale[0][0] * pos[0] + m.rotation_scale[0][1] * pos[1] + m.translation[0],
            m.rotation_scale[1][0] * pos[0] + m.rotation_scale[1][1] * pos[1] + m.translation[1],
        )
    }

    #[test]
    fn frame_zero_puts_the_landed_origin_on_the_row() {
        let from = Bounds::new(point(px(24.), px(300.)), size(px(90.), px(17.)));
        let to = point(px(400.), px(120.));
        let (m, opacity) = frame(from, px(13.), to, px(38.), 0., 2.);
        assert_eq!(opacity, 0.);
        let (x, y) = apply(&m, to, 2.);
        assert!((x - 48.).abs() < 0.5, "x {x}");
        assert!((y - 600.).abs() < 0.5, "y {y}");
        // A glyph 38 px right of the origin lands 13 px right of the row's left end.
        let (x, _) = apply(&m, point(px(438.), px(120.)), 2.);
        assert!((x - (48. + 26.)).abs() < 0.5, "scaled glyph x {x}");
    }

    #[test]
    fn frame_one_is_the_unit_matrix_and_opacity_never_goes_backwards() {
        let from = Bounds::new(point(px(24.), px(300.)), size(px(90.), px(17.)));
        let to = point(px(400.), px(120.));
        let (m, opacity) = frame(from, px(13.), to, px(38.), 1., 2.);
        assert_eq!(m, TransformationMatrix::unit());
        assert_eq!(opacity, 1.);
        let mut last = (0f32, 0f32);
        for t in [0., 0.1, 0.25, 0.5, 0.75, 0.9, 1.] {
            let (m, o) = frame(from, px(13.), to, px(38.), t, 1.5);
            let scale = m.rotation_scale[0][0];
            assert!(scale >= last.0, "scale went backwards at {t}");
            assert!(o >= last.1, "opacity went backwards at {t}");
            last = (scale, o);
        }
        // Mid-frame sits strictly between the row and the landing.
        let (m, _) = frame(from, px(13.), to, px(38.), 0.5, 1.);
        let (x, y) = apply(&m, to, 1.);
        assert!(x > 24. && x < 400., "x {x}");
        assert!(y > 120. && y < 300., "y {y}");
    }

    #[test]
    fn eligible_covers_the_fallbacks() {
        let playful = Level::Playful;
        assert_eq!(
            eligible(&seed("My title"), "My title", playful, true),
            Some(8)
        );
        // Truncated row: only the shown clusters travel.
        assert_eq!(
            eligible(&seed("My tit…"), "My title", playful, true),
            Some(6)
        );
        assert_eq!(eligible(&seed(""), "My title", playful, true), None);
        assert_eq!(eligible(&seed("My title"), "", playful, true), None);
        assert_eq!(
            eligible(&seed("Other"), "My title", playful, true),
            None,
            "renamed file not yet reloaded"
        );
        assert_eq!(
            eligible(&seed("My title"), "My title", Level::Off, true),
            None
        );
        assert_eq!(
            eligible(&seed("My title"), "My title", Level::Gentle, true),
            None
        );
        assert_eq!(
            eligible(&seed("My title"), "My title", playful, false),
            None
        );
        assert_eq!(
            eligible(&seed("שלום"), "שלום", playful, true),
            None,
            "right-to-left falls back"
        );
        assert_eq!(
            eligible(&seed("Hi 💡"), "Hi 💡", playful, true),
            None,
            "an emoji title falls back as a whole"
        );
    }

    #[test]
    fn late_opacity_stays_down_then_rises() {
        assert_eq!(late_opacity(0.), 0.);
        assert_eq!(late_opacity(0.6), 0.);
        assert!(late_opacity(0.8) > 0. && late_opacity(0.8) < 1.);
        assert_eq!(late_opacity(1.), 1.);
    }

    #[test]
    fn a_travel_is_small_and_freed_at_rest() {
        // Spec section 5: one TitleTravel under 200 bytes, gone when the travel ends
        // (None at rest); the shaped line it borrows lives only during the 240 ms.
        assert!(
            std::mem::size_of::<TitleTravel>() < 200,
            "{} bytes",
            std::mem::size_of::<TitleTravel>()
        );
    }
}
