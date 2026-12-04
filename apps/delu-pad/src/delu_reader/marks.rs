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

/// Painted rectangles per annotation (window coordinates, last frame), for hover and the debug API.
pub(crate) type Painted = Rc<RefCell<HashMap<String, Vec<Bounds<Pixels>>>>>;

/// Per-editor margin state.
#[derive(Debug, Clone, Default)]
pub(crate) struct EditorMargin {
    pub(crate) by_block: HashMap<u64, Vec<Mark>>,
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
pub(crate) fn paint_highlights(
    marks: &[Mark],
    text: &str,
    rects_for: &dyn Fn(Range<usize>) -> Vec<Bounds<Pixels>>,
    lh: Pixels,
    font: f32,
    window: &mut Window,
) {
    let fill_color = crate::delu_theme::color(crate::delu_theme::Token::HlMark);
    for m in marks.iter().filter(|m| m.kind == Kind::Highlight) {
        if text.get(m.range.clone()) != Some(m.quote.as_str()) {
            continue;
        }
        for r in rects_for(m.range.clone()) {
            let font_h = px(font * 1.18);
            let top = r.top() + (lh - font_h) / 2.;
            window.paint_quad(
                fill(
                    Bounds::new(point(r.left(), top), size(r.size.width, font_h)),
                    fill_color,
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
    active: bool,
    fade: f32,
    lh: Pixels,
    font: f32,
    window: &mut Window,
) {
    if kind == Kind::Highlight {
        return;
    }
    // phones and tablets: the writer's own note leaves no line under the text, only the gutter tile
    if kind == Kind::Comment
        && crate::delu_mobile::metrics::current() != crate::delu_mobile::Layout::Wide
    {
        return;
    }
    let st = kinds::style(kind);
    let mut hue = st.hue();
    if kind == Kind::Comment {
        // The author's own margin note: a pear-edge line, the author's colour, not an annotation hue.
        hue.line = crate::delu_theme::color(crate::delu_theme::Token::HlEdge);
    }
    hue.line.a *= fade;
    for r in rects {
        let font_h = px(font * 1.18);
        let box_top = r.top() + (lh - font_h) / 2.;
        if active {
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
        match st.underline {
            Underline::None => {}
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
