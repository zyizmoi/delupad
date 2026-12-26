//! What the editor needs to draw the reader's underlines: where each annotation sits in each
//! block's text, and where the underline was painted last frame.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use delu_annot::Kind;
use gpui::{Bounds, Pixels, Window, fill, point, px, size};

use super::kinds::{self, Underline};

/// One annotation's span inside one block's text (byte range of `RichText::text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mark {
    /// The annotation id.
    pub(crate) ann: String,
    pub(crate) range: Range<usize>,
    pub(crate) kind: Kind,
    /// Text the range must still hold; the mark is skipped if the block has changed under it.
    pub(crate) quote: String,
    /// When the note was made, ms since the epoch (the underline fades in from then).
    pub(crate) at: i64,
    /// The anchor match was doubtful: grey dashed line.
    pub(crate) uncertain: bool,
}

/// How long a new underline takes to fade in (design-notes motion: 160 ms, once).
pub(crate) const FADE_MS: i64 = crate::design::motion::SHORT_MS;

/// Opacity of an underline made at `at` when it is `now`: 0 at birth, 1 after [`FADE_MS`], on `--ease-out`.
/// An `at` in the future (a clock that moved) counts as old: no animation is started for it.
pub(crate) fn fade(now: i64, at: i64) -> f32 {
    let age = now - at;
    if !(0..FADE_MS).contains(&age) {
        return 1.;
    }
    crate::design::motion::ease_out(age as f32 / FADE_MS as f32)
}

/// How long a new underline takes to be drawn along its words (design/motion.md: 240 ms, once).
pub(crate) const DRAW_MS: i64 = crate::design::motion::MEDIUM_MS;

/// How an underline made at `at` shows when it is `now`: (opacity, the share of its length drawn).
/// Playful draws it from its first word to its last at full colour over [`DRAW_MS`]; Gentle fades it
/// in whole over [`FADE_MS`] (a short ease, no draw); Off has it there already. Either way it is
/// (1, 1) once that time has passed, and an `at` in the future counts as old.
pub(crate) fn arrival(now: i64, at: i64, level: crate::design::motion::Level) -> (f32, f32) {
    match level {
        crate::design::motion::Level::Off => (1., 1.),
        crate::design::motion::Level::Gentle => (fade(now, at), 1.),
        crate::design::motion::Level::Playful => {
            let age = now - at;
            if !(0..DRAW_MS).contains(&age) {
                return (1., 1.);
            }
            (
                1.,
                crate::design::motion::ease_out(age as f32 / DRAW_MS as f32),
            )
        }
    }
}

/// The first `drawn` share (0 to 1) of `rects`' total width, in reading order: whole lines, then
/// the part of the line the pen is on.
pub(crate) fn drawn_part(rects: &[Bounds<Pixels>], drawn: f32) -> Vec<Bounds<Pixels>> {
    let total: f32 = rects.iter().map(|r| f32::from(r.size.width)).sum();
    let mut left = total * drawn.clamp(0., 1.);
    let mut out = Vec::with_capacity(rects.len());
    for r in rects {
        if left <= 0. {
            break;
        }
        let w = f32::from(r.size.width).min(left);
        left -= w;
        out.push(Bounds::new(r.origin, size(px(w), r.size.height)));
    }
    out
}

/// [`paint_mark`] for a mark that is still arriving: only the first `drawn` share of its underline.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_mark_drawn(
    rects: &[Bounds<Pixels>],
    kind: Kind,
    uncertain: bool,
    active: bool,
    fade: f32,
    drawn: f32,
    lh: Pixels,
    font: f32,
    window: &mut Window,
) {
    if drawn >= 1. {
        return paint_mark(rects, kind, uncertain, active, fade, lh, font, window);
    }
    paint_mark(
        &drawn_part(rects, drawn),
        kind,
        uncertain,
        active,
        fade,
        lh,
        font,
        window,
    );
}

/// Painted rectangles per annotation (window coordinates, last frame), for hover and the debug API.
pub(crate) type Painted = Rc<RefCell<HashMap<String, Vec<Bounds<Pixels>>>>>;

/// Per-editor margin state.
#[derive(Debug, Clone, Default)]
pub(crate) struct EditorMargin {
    pub(crate) by_block: HashMap<u64, Vec<Mark>>,
    /// Where the deleted comments with an Undo still on offer stand, as (block, annotation,
    /// range, quote): nothing draws them, but a drop takes them along.
    pub(crate) unshown: Vec<(u64, String, Range<usize>, String)>,
    /// What a screen reader calls each mark, before its words: "Fallacy, appeal to motive".
    pub(crate) told: HashMap<String, String>,
    /// The annotation highlighted (hovered or selected).
    pub(crate) active: Option<String>,
    pub(crate) painted: Painted,
    /// Block bounds of the last complete frame: the margin renders after the editor has cleared
    /// its own map for the new frame.
    pub(crate) last_bounds: Rc<RefCell<HashMap<crate::model::BlockId, Bounds<Pixels>>>>,
    /// The annotation whose underline the pointer is over (reported to the workspace).
    pub(crate) hovered: Option<String>,
    /// Underlines hidden (focus mode shows only pinned glyphs).
    pub(crate) hidden: bool,
    /// The annotation selected in the margin (Esc in the editor deselects it).
    pub(crate) selected: Option<String>,
    /// Width the margin takes beside the text column; the editor centres the text in the rest.
    pub(crate) reserve: Rc<Cell<f32>>,
    /// Left edge and width of the text column in the pane, set by the editor each frame.
    pub(crate) column: Rc<Cell<(f32, f32)>>,
    /// Top and height (window y) of each annotation's first painted line, from the last frame.
    pub(crate) first_lines: Rc<RefCell<HashMap<String, (f32, f32)>>>,
}

impl EditorMargin {
    /// Marks of one block.
    pub(crate) fn marks(&self, block: u64) -> Vec<Mark> {
        if self.hidden {
            return vec![];
        }
        self.by_block.get(&block).cloned().unwrap_or_default()
    }

    /// The annotation whose underline is under `p`.
    pub(crate) fn hit(&self, p: gpui::Point<Pixels>) -> Option<String> {
        let painted = self.painted.borrow();
        painted
            .iter()
            .find(|(_, rs)| rs.iter().any(|r| r.contains(&p)))
            .map(|(k, _)| k.clone())
    }
}

/// Paints the author's highlights behind the glyphs: the pear marker fill (design-notes `--hl-mark`),
/// a 3 px radius, no blend mode.
///
/// A highlight that was just made is swept across its words once, like the marker it is (a fade
/// with reduced motion); the window is asked for frames only while one is arriving.
pub(crate) fn paint_highlights(
    marks: &[Mark],
    text: &str,
    rects_for: &dyn Fn(Range<usize>) -> Vec<crate::editor::text::PaintedRect>,
    lh: Pixels,
    font: f32,
    window: &mut Window,
) {
    let base = crate::delu_theme::color(crate::delu_theme::Token::HlMark);
    let now = super::clock::now_ms() as i64;
    let level = crate::design::motion::level();
    for m in marks.iter().filter(|m| m.kind == Kind::Highlight) {
        if text.get(m.range.clone()) != Some(m.quote.as_str()) {
            continue;
        }
        let (fade, drawn) = arrival(now, m.at, level);
        let segs = rects_for(m.range.clone());
        let mut fill_color = base;
        let mut rects: Vec<(Bounds<Pixels>, f32)> = if fade < 1. || drawn < 1. {
            window.request_animation_frame();
            fill_color.a *= fade;
            let bounds: Vec<Bounds<Pixels>> = segs.iter().map(|s| s.bounds).collect();
            let swept = drawn_part(&bounds, drawn);
            let mut out = Vec::with_capacity(swept.len());
            for r in swept {
                // The sweep clips a rect in reading order; the ink is the segment's own.
                let ink = segs
                    .iter()
                    .find(|s| s.bounds.left() <= r.left() && s.bounds.right() >= r.left())
                    .map_or(1., |s| s.ink);
                out.push((r, ink));
            }
            out
        } else {
            segs.iter().map(|s| (s.bounds, s.ink)).collect()
        };
        for (r, ink) in rects.drain(..) {
            let font_h = px(font * 1.18);
            let top = r.top() + (lh - font_h) / 2.;
            window.paint_quad(
                fill(
                    Bounds::new(point(r.left(), top), size(r.size.width, font_h)),
                    fill_color.opacity(ink),
                )
                .corner_radii(px(3.)),
            );
        }
    }
}

/// Paints one mark's underline (and, when `active`, its tint) under each line rect.
/// `lh` is the line height, `font` the font size.
pub(crate) fn paint_mark(
    rects: &[Bounds<Pixels>],
    kind: Kind,
    uncertain: bool,
    active: bool,
    fade: f32,
    lh: Pixels,
    font: f32,
    window: &mut Window,
) {
    if kind == Kind::Highlight && !uncertain {
        // Paper mode: the grey fill alone reads as a selection, so the writer's highlight
        // gains a 1 px ink underline (spec section 4). Outside Paper mode highlights are
        // plain text for the pointer and paint no line.
        if crate::design::paper::ink() && !crate::theme::dark() {
            let mut line = crate::delu_theme::color(crate::delu_theme::Token::Ink);
            line.a *= fade;
            for r in rects {
                let font_h = px(font * 1.18);
                let y = r.top() + (lh - font_h) / 2. + font_h - px(1.5);
                window.paint_quad(fill(
                    Bounds::new(point(r.left(), y), size(r.size.width, px(1.))),
                    line,
                ));
            }
        }
        return;
    }
    // phones and tablets: the writer's own note leaves no line under the text, only the gutter tile
    if kind == Kind::Comment && crate::delu_mobile::touch_targets() {
        return;
    }
    let st = kinds::style(kind);
    let mut hue = st.hue();
    if kind == Kind::Comment {
        // The author's own margin note: a pear-edge line, the author's colour, not an annotation hue.
        hue.line = crate::delu_theme::color(crate::delu_theme::Token::HlEdge);
    }
    if uncertain {
        // Doubtful anchor (BRIEF §4.3): grey dashed line in place of the kind's hue.
        hue.line = crate::delu_theme::color(crate::delu_theme::Token::Ink4);
    }
    hue.line.a *= fade;
    for r in rects {
        let font_h = px(font * 1.18);
        let box_top = r.top() + (lh - font_h) / 2.;
        if active && !uncertain {
            let mut tint = hue.line;
            tint.a = 0.16 * fade;
            window.paint_quad(
                fill(
                    Bounds::new(point(r.left(), box_top), size(r.size.width, font_h)),
                    tint,
                )
                .corner_radii(px(3.)),
            );
        }
        let y = f32::from(box_top + font_h) - 1.5;
        let (x0, x1) = (f32::from(r.left()), f32::from(r.right()));
        let mut seg = |x: f32, w: f32, yy: f32, h: f32| {
            window.paint_quad(fill(
                Bounds::new(point(px(x), px(yy)), size(px(w.min(x1 - x).max(0.)), px(h))),
                hue.line,
            ));
        };
        let t = st.thickness;
        match if uncertain {
            Underline::Dashed
        } else {
            st.underline
        } {
            Underline::Solid => seg(x0, x1 - x0, y - t / 2., t),
            Underline::Double => {
                seg(x0, x1 - x0, y - 2.5, t);
                seg(x0, x1 - x0, y + 0.5, t);
            }
            Underline::Dotted => {
                let mut x = x0;
                while x < x1 {
                    seg(x, t, y - t / 2., t);
                    x += t * 2.;
                }
            }
            Underline::Dashed => {
                let mut x = x0;
                while x < x1 {
                    seg(x, 5., y - t / 2., t);
                    x += 8.;
                }
            }
            Underline::Wavy => {
                let mut x = x0;
                while x < x1 {
                    let dy = ((x - x0) * std::f32::consts::TAU / 6.).sin() * 1.4;
                    seg(x, 1.6, y - 0.8 + dy, t);
                    x += 1.6;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_underlines_are_drawn_along_their_words_over_240_ms_once() {
        use crate::design::motion::Level;
        assert_eq!(arrival(1_000, 1_000, Level::Playful), (1., 0.));
        let (opacity, drawn) = arrival(1_100, 1_000, Level::Playful);
        assert!(opacity == 1. && drawn > 0.5 && drawn < 1.);
        assert_eq!(arrival(1_240, 1_000, Level::Playful), (1., 1.));
        assert_eq!(arrival(9_999, 1_000, Level::Playful), (1., 1.));
        // a clock that moved back: old, nothing starts
        assert_eq!(arrival(1_000, 5_000, Level::Playful), (1., 1.));
        // Gentle: the whole line fades in instead, over 160 ms, with no draw
        assert_eq!(arrival(1_000, 1_000, Level::Gentle), (0., 1.));
        assert_eq!(arrival(1_160, 1_000, Level::Gentle), (1., 1.));
        // Off: it is simply there
        assert_eq!(arrival(1_000, 1_000, Level::Off), (1., 1.));
    }

    #[test]
    fn a_drawn_part_fills_whole_lines_then_part_of_the_next() {
        let line = |y: f32, w: f32| Bounds::new(point(px(10.), px(y)), size(px(w), px(20.)));
        let rects = [line(0., 100.), line(20., 60.), line(40., 40.)];
        assert!(drawn_part(&rects, 0.).is_empty());
        let half = drawn_part(&rects, 0.6);
        // 120 of 200: the first line whole, 20 of the second, none of the third
        assert_eq!(half.len(), 2);
        assert_eq!(half[0].size.width, px(100.));
        assert!((f32::from(half[1].size.width) - 20.).abs() < 0.01);
        assert_eq!(half[1].origin, rects[1].origin);
        assert_eq!(drawn_part(&rects, 1.).len(), 3);
        assert_eq!(drawn_part(&rects, 7.).len(), 3);
    }

    #[test]
    fn new_underlines_fade_in_over_160_ms_once() {
        assert_eq!(fade(1_000, 1_000), 0.);
        assert!(fade(1_080, 1_000) > 0.5 && fade(1_080, 1_000) < 1.);
        assert_eq!(fade(1_160, 1_000), 1.);
        assert_eq!(fade(9_999, 1_000), 1.);
    }

    #[test]
    fn a_note_from_the_future_does_not_animate() {
        assert_eq!(fade(1_000, 5_000), 1.);
    }
}
