//! The Graph zoom card's text (graph-zoom slice 3, `docs/plans/graph-zoom-into-note.md`
//! sections 1.2 and 5): the target note's first screen, shaped once at the four raster
//! steps and painted transformed through the zoom, inert (no caret, no selection).
//! Tables, code, math and images are `--well` boxes of their size until landing
//! (slice 4); they scale with the card. The cache holds note text read on this device
//! only, keyed by library-relative path like the excerpt cache; shaping is redone
//! when the target changes and dropped when the zoom falls under `PAGE_ZOOM`.

use std::collections::{HashMap, VecDeque};

use gpui::*;

use super::atoms::c;
/// The four raster steps (fractions of body size), as the gate spike measured
/// them (`card_spike`, dev-seed/test only): drawn scaled down from the next step
/// up, never scaled up.
const STEPS: [f32; 4] = [0.35, 0.5, 0.71, 1.0];

/// The raster step drawn at display `scale`: the smallest step at or above it.
fn step_at(scale: f32) -> usize {
    STEPS
        .iter()
        .position(|&s| scale <= s)
        .unwrap_or(STEPS.len() - 1)
}

/// The device-pixel matrix for the card: scale `draw` about the card's text
/// origin (device px). At `draw == 1` this is the unit matrix.
fn card_matrix(anchor: Point<Pixels>, scale_factor: f32, draw: f32) -> TransformationMatrix {
    let a = anchor.scale(scale_factor);
    TransformationMatrix::unit()
        .translate(a)
        .scale(size(draw, draw))
        .translate(point(-a.x, -a.y))
}
use crate::delu_theme::Token;
use crate::theme;

/// How much of a note the card reads: a first screen never needs more, and a huge
/// note must not be read whole for it.
pub(crate) const CARD_HEAD_BYTES: usize = 64 * 1024;
/// Cached note texts (unshaped). Shaped text lives only for the current target.
const MAX_CACHED: usize = 16;
/// Full-size height the shaping stops past: one screen of the page, plus a margin
/// so a card taller than the canvas still fills its bottom edge.
const MAX_FULL_H: f32 = 1600.;

/// One note's card-text state.
#[derive(Debug, Clone)]
pub(crate) enum Entry {
    /// A read is in flight.
    Asked,
    /// The note's Markdown head, ready to shape.
    Ready(String),
    /// No text (unreadable, over the size cap): the card shows its surface only.
    None,
}
/// Note texts for cards, keyed by library-relative path. Bounded like the excerpt
/// cache. Arrivals notify the canvas, which repaints (the frame itself does not
/// depend on the text, so no version joins its key).
#[derive(Default)]
pub(crate) struct CardTexts {
    map: HashMap<String, Entry>,
    order: VecDeque<String>,
}

impl CardTexts {
    /// Asks for `key` once. True when this call inserted the ask.
    pub(crate) fn ask(&mut self, key: &str) -> bool {
        if self.map.contains_key(key) {
            return false;
        }
        self.map.insert(key.to_owned(), Entry::Asked);
        self.order.push_back(key.to_owned());
        self.evict();
        true
    }

    /// Stores a read's outcome. A re-read with the same text changes nothing.
    pub(crate) fn insert_read(&mut self, key: &str, text: Option<String>) {
        let next = text.map_or(Entry::None, Entry::Ready);
        if matches!((self.map.get(key), &next), (Some(Entry::Ready(a)), Entry::Ready(b)) if a == b)
            || matches!((self.map.get(key), &next), (Some(Entry::None), Entry::None))
        {
            return;
        }
        if !self.map.contains_key(key) {
            self.order.push_back(key.to_owned());
        }
        self.map.insert(key.to_owned(), next);
        self.evict();
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Entry> {
        self.map.get(key)
    }

    /// Drops the oldest settled entries past the cap; in-flight asks stay.
    fn evict(&mut self) {
        while self.order.len() > MAX_CACHED {
            let Some(front) = self.order.front().cloned() else {
                break;
            };
            if matches!(self.map.get(&front), Some(Entry::Asked)) {
                break;
            }
            self.order.pop_front();
            self.map.remove(&front);
        }
    }
}

/// One shaped line of the card: straight text, a `--well` box (code, table, math,
/// image), or a vertical gap. Heights are full-size px; painting advances in
/// raster px and lets the matrix carry them to the display scale.
pub(crate) enum CardLine {
    /// A wrapped line and its full-size line height.
    Text(WrappedLine, f32),
    /// A box of this full-size height and the column's width.
    Well(f32),
    /// Empty full-size height.
    Gap(f32),
}

/// One note's first screen shaped at the four raster steps.
pub(crate) struct CardText {
    /// Lines per step, in `card_spike::STEPS` order.
    pub(crate) steps: Vec<Vec<CardLine>>,
    /// The column the text was laid out at, full-size px.
    pub(crate) col_w: f32,
}

#[derive(Debug, Clone, Copy)]
struct Style {
    family: &'static str,
    weight: f32,
    size: f32,
    lh: f32,
    italic: bool,
    /// Full-size gap left under this block.
    gap_after: f32,
}

#[derive(Debug, Clone)]
enum Logical {
    Text(String, Style),
    Well(f32),
    Gap(f32),
}

fn styles(body: f32, title_px: f32, h2_px: f32) -> (Style, Style, Style, Style, Style) {
    let title = Style {
        family: theme::UI_FONT,
        weight: 750.,
        size: title_px,
        lh: title_px * 1.08,
        italic: false,
        gap_after: 18.,
    };
    let h2 = Style {
        family: theme::UI_FONT,
        weight: 700.,
        size: h2_px,
        lh: h2_px * 1.21,
        italic: false,
        gap_after: 12.,
    };
    let body_s = Style {
        family: theme::PROSE_FONT,
        weight: 400.,
        size: body,
        lh: body * 1.55,
        italic: false,
        gap_after: 14.,
    };
    let list = Style {
        gap_after: 4.,
        size: body * 0.95,
        lh: body * 0.95 * 1.5,
        ..body_s
    };
    let quote = Style {
        italic: true,
        gap_after: 14.,
        ..body_s
    };
    (title, h2, body_s, list, quote)
}

struct Lines {
    out: Vec<Logical>,
    height: f32,
    pending_gap: f32,
    col_w: f32,
}

impl Lines {
    fn gap(&mut self) {
        if self.pending_gap > 0. {
            self.out.push(Logical::Gap(self.pending_gap));
            self.height += self.pending_gap;
            self.pending_gap = 0.;
        }
    }

    fn text(&mut self, text: String, style: Style) {
        if text.trim().is_empty() {
            return;
        }
        let cpl = (self.col_w / (style.size * 0.48)).max(4.);
        let est = (text.chars().count() as f32 / cpl).ceil() * style.lh;
        if self.height + est > MAX_FULL_H {
            return;
        }
        self.gap();
        self.height += est;
        self.pending_gap = style.gap_after;
        self.out.push(Logical::Text(text, style));
    }

    fn well(&mut self, h: f32, gap_after: f32) {
        if self.height + h > MAX_FULL_H {
            return;
        }
        self.gap();
        self.height += h;
        self.pending_gap = gap_after;
        self.out.push(Logical::Well(h));
    }
}

/// The note's first screen as logical lines: the title, then blocks in the page's
/// own sizes (the plain text `delu_md` already stripped). A first heading that
/// repeats the title is skipped, as for excerpts. Stops past [`MAX_FULL_H`].
fn logical_lines(
    md: &str,
    title: &str,
    col_w: f32,
    body: f32,
    title_px: f32,
    h2_px: f32,
) -> Vec<Logical> {
    let (title_s, h2_s, body_s, list_s, quote_s) = styles(body, title_px, h2_px);
    let src = md.strip_prefix('\u{feff}').unwrap_or(md);
    let doc = delu_md::parse(src);
    let mut lines = Lines {
        out: Vec::new(),
        height: 0.,
        pending_gap: 0.,
        col_w,
    };
    if !title.trim().is_empty() {
        lines.text(title.to_owned(), title_s);
    }
    let same_title = |a: &str| {
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        norm(a).eq_ignore_ascii_case(&norm(title))
    };
    for (ix, block) in doc.blocks().iter().enumerate() {
        if lines.height > MAX_FULL_H {
            break;
        }
        if block.is_id_line {
            continue;
        }
        let raw = block.slice(src).unwrap_or_default();
        match &block.kind {
            delu_md::BlockKind::Heading { level } => {
                if ix == 0 && *level == 1 && same_title(&block.text) {
                    continue;
                }
                lines.text(block.text.clone(), if *level <= 1 { title_s } else { h2_s });
            }
            delu_md::BlockKind::Paragraph => {
                if raw.trim_start().starts_with("![") {
                    // An image: a box of its size until landing draws the picture.
                    lines.well((col_w * 0.45).min(320.), 18.);
                } else {
                    lines.text(block.text.clone(), body_s);
                }
            }
            delu_md::BlockKind::List { ordered, items } => {
                for (n, item) in items.iter().enumerate() {
                    let prefix = match item.task {
                        Some(true) => "\u{2611} ".to_owned(),
                        Some(false) => "\u{2610} ".to_owned(),
                        None if *ordered => format!("{}. ", n + 1),
                        None => "\u{2022} ".to_owned(),
                    };
                    let indent = "  ".repeat(item.depth);
                    lines.text(format!("{indent}{prefix}{}", item.text), list_s);
                }
                lines.pending_gap = 14.;
            }
            delu_md::BlockKind::Quote | delu_md::BlockKind::Callout { .. } => {
                lines.text(block.text.clone(), quote_s);
            }
            delu_md::BlockKind::CodeBlock { .. } => {
                lines.well(
                    (raw.lines().count().max(1) as f32 * body * 1.55).max(64.),
                    14.,
                );
            }
            delu_md::BlockKind::Table => {
                lines.well(
                    (raw.lines().count().max(2) as f32 * body * 1.8).max(72.),
                    14.,
                );
            }
            delu_md::BlockKind::Math => {
                lines.well(body * 3.6, 14.);
            }
            delu_md::BlockKind::ThematicBreak => {
                lines.pending_gap = lines.pending_gap.max(12.);
            }
            delu_md::BlockKind::Html | delu_md::BlockKind::Footnote { .. } => {}
            _ => {}
        }
    }
    lines.out
}

impl CardText {
    /// The first text line at raster `scale` (test accessor, slice 7).
    #[cfg(test)]
    pub(crate) fn first_line_text(&self, scale: f32) -> Option<String> {
        let step = step_at(scale);
        self.steps[step].iter().find_map(|l| match l {
            CardLine::Text(w, _) => Some(w.text.to_string()),
            _ => None,
        })
    }

    /// Shapes the note's first screen at the four raster steps (body sizes are
    /// full-size px; each step shapes at `size * step`, drawn scaled down from
    /// the next step up, never up).
    pub(crate) fn shape(
        window: &mut Window,
        md: &str,
        title: &str,
        col_w: f32,
        body: f32,
        title_px: f32,
        h2_px: f32,
    ) -> CardText {
        let logical = logical_lines(md, title, col_w, body, title_px, h2_px);
        let mut steps = Vec::with_capacity(STEPS.len());
        for &raster in &STEPS {
            let mut lines = Vec::new();
            for line in &logical {
                match line {
                    Logical::Text(text, style) => {
                        let mut font = gpui::font(style.family);
                        font.weight = FontWeight(style.weight);
                        if style.italic {
                            font.style = FontStyle::Italic;
                        }
                        let run = TextRun {
                            len: text.len(),
                            font,
                            color: c(Token::Ink),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window
                            .text_system()
                            .shape_text(
                                text.clone().into(),
                                px(style.size * raster),
                                &[run],
                                Some(px(col_w * raster)),
                                None,
                            )
                            .map(|v| v.into_iter().collect::<Vec<WrappedLine>>())
                            .unwrap_or_default();
                        if shaped.is_empty() {
                            lines.push(CardLine::Gap(style.lh));
                        } else {
                            lines.extend(shaped.into_iter().map(|w| CardLine::Text(w, style.lh)));
                        }
                    }
                    Logical::Well(h) => lines.push(CardLine::Well(*h)),
                    Logical::Gap(h) => lines.push(CardLine::Gap(*h)),
                }
            }
            steps.push(lines);
        }
        CardText { steps, col_w }
    }
}

/// Paints the card text at `origin` (window px) and display `scale`, clipped to
/// `bounds` (the card's rect, window px). Colour glyphs, which have no matrix,
/// are skipped by the transformed paint, as the spike measured.
pub(crate) fn paint_card_text(
    text: &CardText,
    origin: Point<Pixels>,
    scale: f32,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let step = step_at(scale);
    let raster = STEPS[step];
    let draw = (scale / raster).clamp(0., 1.);
    let matrix = card_matrix(origin, window.scale_factor(), draw);
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let mut y = origin.y;
        for line in &text.steps[step] {
            match line {
                CardLine::Text(wrapped, lh) => {
                    let rows = wrapped.wrap_boundaries().len() + 1;
                    let at = point(origin.x, y);
                    let _ = wrapped.paint_transformed(
                        at,
                        px(lh * raster),
                        TextAlign::Left,
                        Some(Bounds::new(
                            at,
                            size(px(text.col_w * raster), px(lh * raster)),
                        )),
                        matrix,
                        window,
                        cx,
                    );
                    y += px(lh * raster * rows as f32);
                }
                CardLine::Well(h) => {
                    let sy = origin.y + (y - origin.y) * draw;
                    let b = Bounds::new(
                        point(origin.x, sy),
                        size(px(text.col_w * scale), px(h * scale)),
                    );
                    window.paint_quad(quad(
                        b,
                        px((6. * scale).max(1.)),
                        c(Token::Well),
                        px(1.),
                        c(Token::Rule2),
                        BorderStyle::Solid,
                    ));
                    y += px(h * raster);
                }
                CardLine::Gap(h) => {
                    y += px(h * raster);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Logical, STEPS, logical_lines};
    use std::collections::HashSet;

    #[test]
    fn a_first_heading_repeating_the_title_is_skipped() {
        let lines = logical_lines(
            "# Parking\n\nCars are parked.\n",
            "Parking",
            620.,
            20.,
            38.,
            24.,
        );
        let texts: Vec<&str> = lines
            .iter()
            .filter_map(|l| match l {
                Logical::Text(t, _) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts.first(),
            Some(&"Parking"),
            "the note title stands once"
        );
        assert_eq!(
            texts.iter().filter(|t| **t == "Cars are parked.").count(),
            1,
            "{texts:?}"
        );
    }

    #[test]
    fn code_tables_and_math_become_wells() {
        let md = "Words.\n\n```\nlet x = 1;\nlet y = 2;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n$$\nx+1\n$$\n\n![pic](p.png)\n";
        let lines = logical_lines(md, "Note", 620., 20., 38., 24.);
        let wells = lines
            .iter()
            .filter(|l| matches!(l, Logical::Well(_)))
            .count();
        assert_eq!(wells, 4, "{lines:?}");
    }
    /// Gate row 2 for the real card sizes: the four steps' atlas growth over one
    /// step, worst-case subpixel tiles in two fonts as the spike bounded it,
    /// scaled to Retina 2x, stays under the gate (8 MiB Latin, 16 MiB CJK).
    #[test]
    fn atlas_growth_stays_inside_the_gate() {
        let distinct = |s: &str| {
            s.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<HashSet<_>>()
                .len()
        };
        let growth = |chars: usize, size: f32| {
            let stepped: f32 = STEPS.iter().map(|s| (size * s).powi(2)).sum();
            chars as f32 * (stepped - size * size) * 4. * 2. * 4.
        };
        for (md, title, limit) in [
            (super::super::card_spike::LATIN, "Harbour", 8. * 1048576.),
            (super::super::card_spike::CJK, "港湾", 16. * 1048576.),
        ] {
            // The parse strips marks, so its distinct count is the shaped one.
            let total = growth(distinct(md), 20.) + growth(distinct(title), 38.);
            assert!(
                total * 4. < limit,
                "growth {total:.0} B x4 Retina must stay under {limit:.0} B"
            );
        }
    }
}
