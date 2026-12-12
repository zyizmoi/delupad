//! The morph table: how one changed block blends between two versions while
//! the History scrubber moves (docs/plans/history-scrub.md §3.3).
//!
//! A [`MorphBlock`] is built once per version pair and width; a frame only
//! reads it. [`frame`] is pure: at blend `t` (0 is the older version, 1 the
//! newer) it gives the block's current height and, per side, the ranges to
//! paint with their offset from their laid place and their opacity. Words
//! that stayed are painted once, from the newer shaped text, sliding from
//! their old place to their new one; cut words paint from the older text at
//! their old place fading out; added words paint from the newer text at
//! their place fading in. The fades are phased (see [`SLIDE_START`]): cut
//! words are gone before added words appear, and stayed words start sliding
//! only once cut ink has dropped, so overlapping glyphs are never both
//! above 0.45 opacity. Painting itself (slice 2) uses the glyph-flow
//! hooks `paint_with_offsets` / `paint_rows_with_offsets_and_fade` with
//! these tables, so no new vendor patch is needed.
//!
//! The builder never shapes: the caller measures each side at the page
//! width and passes one place per [`word_token_ranges`] token, in order.
//! Eligibility for the word blend is the caller's `words` flag —
//! `stream_glyphs_for`'s caps on both shapings, and false for whole-block
//! kinds (table, image, code, math) — plus the builder's own rules: fewer
//! than half the word tokens changed, at most [`MAX_MORPH_UNITS`] units.
//! Anything else is `Crossfade` (or `Still` when the texts are equal).

use delu_sync::{WordKind, word_diff, word_token_ranges};
use gpui::{Pixels, Point, point, px};
use std::ops::Range;

use crate::model::BlockId;

// The gallery preview element below is compiled wherever the gallery is:
// always off-web, and in the web build only under dev-seed (the quick
// build), so the release web build carries none of it.
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Style, TextAlign, TextRun, Window, relative, size,
};
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
use std::cell::RefCell;
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
use std::rc::Rc;

#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
use super::reflow_anim::stream_glyphs_for;
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
use crate::theme::Theme;

/// Most units (one per word-diff token over both sides) a morph table
/// holds: the glyph-flow cluster cap. Past it the block crossfades.
pub(crate) const MAX_MORPH_UNITS: usize = 2400;

/// How one block blends between the two versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// The same in both: paint once, at rest.
    Still,
    /// Words slide and fade inside the block.
    Words,
    /// The two shapings crossfade whole.
    Crossfade,
    /// Only in the newer version: the block opens.
    Opens,
    /// Only in the older version: the block closes.
    Closes,
}

/// One word-diff token of the blend, with its place in each shaping it
/// belongs to (paragraph coordinates). A token cut or added has `from ==
/// to` at its one place.
#[derive(Clone, Debug)]
pub(crate) struct MorphUnit {
    /// Byte range into the older text, when the token is in it.
    pub old: Option<Range<usize>>,
    /// Byte range into the newer text, when the token is in it.
    pub new: Option<Range<usize>>,
    /// The token's place in the older shaping.
    pub from: Point<Pixels>,
    /// The token's place in the newer shaping.
    pub to: Point<Pixels>,
}

/// One block of the blend. Built once per version pair and width; a frame
/// only reads it.
#[derive(Clone, Debug)]
pub(crate) struct MorphBlock {
    /// The block this table belongs to (the newer document's id; for a cut
    /// block, the older one's).
    #[allow(dead_code, reason = "the slice 2 scrub preview keys tables by block")]
    pub block: BlockId,
    /// How the block blends.
    pub how: How,
    /// The block's height in the older version (0 for `Opens`).
    pub h_old: Pixels,
    /// The block's height in the newer version (0 for `Closes`).
    pub h_new: Pixels,
    /// One unit per word-diff token; empty for `Still` and `Crossfade`.
    pub units: Vec<MorphUnit>,
}

/// One range to paint this frame on one side: its offset from its laid
/// place in that side's shaping, and its opacity.
#[derive(Clone, Debug)]
pub(crate) struct FrameUnit {
    /// Byte range into that side's text.
    pub range: Range<usize>,
    /// Paint offset from the laid place.
    pub by: Point<Pixels>,
    /// 0..=1 (1 is the default when a range is absent from the frame).
    pub opacity: f32,
}

/// What to paint for one block at blend `t`: the current height and the
/// per-side paint units. Empty unit lists mean the caller paints the side
/// plainly (`Still`) or crossfades the two shapings whole (`Crossfade`).
#[derive(Clone, Debug)]
pub(crate) struct MorphFrame {
    /// The block's height at `t`: `lerp(h_old, h_new, t)`.
    #[allow(dead_code, reason = "the slice 2 scrub preview positions blocks by it")]
    pub height: Pixels,
    /// The block's blend kind, echoed for the caller's paint switch.
    #[allow(dead_code, reason = "the slice 2 scrub preview switches paint on it")]
    pub how: How,
    /// Ranges of the older text to paint at an offset/opacity.
    pub old: Vec<FrameUnit>,
    /// Ranges of the newer text to paint at an offset/opacity.
    pub new: Vec<FrameUnit>,
}

/// The blend runs in phases, so no two glyphs that overlap in space are ever
/// both above 0.45 opacity (the streaming-text rule: a moving or fading
/// glyph never crosses other text at full ink). Cut words fade out over the
/// first third (`1 - 3t`); stayed words hold still until `t = 0.2` and then
/// slide (`(t - 0.2) / 0.8`), by when cut ink is at most 0.4; added words
/// fade in over the second half (`2t - 1`). At `t = 0` and `t = 1` the frame
/// is exactly the older resp. newer layout.
pub(crate) const SLIDE_START: f32 = 0.2;

/// What to paint for one block at blend `t` (0 is the older version, 1 the
/// newer). Pure; `t` is clamped to 0..=1 (a non-finite `t` reads as 0).
/// Opacities and the stayed-word slide follow the phase rule above.
pub(crate) fn frame(block: &MorphBlock, t: f32) -> MorphFrame {
    let t = if t.is_finite() { t.clamp(0., 1.) } else { 0. };
    let lerp = |a: Pixels, b: Pixels, k: f32| px(f32::from(a) + (f32::from(b) - f32::from(a)) * k);
    let height = match block.how {
        How::Still => block.h_old,
        _ => lerp(block.h_old, block.h_new, t),
    };
    let slide = ((t - SLIDE_START) / (1. - SLIDE_START)).clamp(0., 1.);
    let cut_opacity = (1. - 3. * t).clamp(0., 1.);
    let added_opacity = (2. * t - 1.).clamp(0., 1.);
    let (mut old, mut new) = (Vec::new(), Vec::new());
    if matches!(block.how, How::Words | How::Opens | How::Closes) {
        for u in &block.units {
            match (&u.old, &u.new) {
                (Some(_), Some(n)) => new.push(FrameUnit {
                    range: n.clone(),
                    by: point(
                        lerp(u.from.x, u.to.x, slide) - u.to.x,
                        lerp(u.from.y, u.to.y, slide) - u.to.y,
                    ),
                    opacity: 1.,
                }),
                (Some(o), None) => old.push(FrameUnit {
                    range: o.clone(),
                    by: point(px(0.), px(0.)),
                    opacity: cut_opacity,
                }),
                (None, Some(n)) => new.push(FrameUnit {
                    range: n.clone(),
                    by: point(px(0.), px(0.)),
                    opacity: added_opacity,
                }),
                (None, None) => {}
            }
        }
    }
    MorphFrame {
        height,
        how: block.how,
        old,
        new,
    }
}

/// Builds the table for one block from the two shapings' token places.
/// `old`/`new` are the block's texts in each version (`None` when the block
/// is absent there); `old_places`/`new_places` hold one place per
/// [`word_token_ranges`] token of that side, in order. `words` is the
/// caller's eligibility flag (see the module doc); a places/token count
/// mismatch crossfades rather than misplacing words.
#[allow(
    clippy::too_many_arguments,
    reason = "one table per block; each input is a shaping fact"
)]
pub(crate) fn build(
    block: BlockId,
    old: Option<&str>,
    new: Option<&str>,
    old_places: &[Point<Pixels>],
    new_places: &[Point<Pixels>],
    h_old: Pixels,
    h_new: Pixels,
    words: bool,
) -> MorphBlock {
    let bare = |how: How, units: Vec<MorphUnit>| MorphBlock {
        block,
        how,
        h_old,
        h_new,
        units,
    };
    match (old, new) {
        (None, None) => bare(How::Still, Vec::new()),
        (None, Some(new)) => {
            let ranges = word_token_ranges(new);
            if !words || ranges.len() != new_places.len() || ranges.len() > MAX_MORPH_UNITS {
                return bare(How::Crossfade, Vec::new());
            }
            bare(
                How::Opens,
                ranges
                    .into_iter()
                    .zip(new_places.iter().copied())
                    .map(|(range, at)| MorphUnit {
                        old: None,
                        new: Some(range),
                        from: at,
                        to: at,
                    })
                    .collect(),
            )
        }
        (Some(old), None) => {
            let ranges = word_token_ranges(old);
            if !words || ranges.len() != old_places.len() || ranges.len() > MAX_MORPH_UNITS {
                return bare(How::Crossfade, Vec::new());
            }
            bare(
                How::Closes,
                ranges
                    .into_iter()
                    .zip(old_places.iter().copied())
                    .map(|(range, at)| MorphUnit {
                        old: Some(range),
                        new: None,
                        from: at,
                        to: at,
                    })
                    .collect(),
            )
        }
        (Some(old), Some(new)) => {
            if old == new {
                return bare(How::Still, Vec::new());
            }
            let (ro, rn) = (word_token_ranges(old), word_token_ranges(new));
            if !words
                || ro.len() != old_places.len()
                || rn.len() != new_places.len()
                || ro.len() + rn.len() > MAX_MORPH_UNITS
            {
                return bare(How::Crossfade, Vec::new());
            }
            let Some(ops) = word_diff(old, new) else {
                return bare(How::Crossfade, Vec::new());
            };
            let (mut ia, mut ib) = (0usize, 0usize);
            let mut changed = 0usize;
            let mut units = Vec::new();
            for op in &ops {
                let count = |ranges: &[Range<usize>], from: usize, end: usize| {
                    ranges[from..].iter().take_while(|r| r.start < end).count()
                };
                let (na, nb) = (count(&ro, ia, op.a.end), count(&rn, ib, op.b.end));
                if op.kind == WordKind::Same {
                    for k in 0..na.min(nb) {
                        units.push(MorphUnit {
                            old: Some(ro[ia + k].clone()),
                            new: Some(rn[ib + k].clone()),
                            from: old_places[ia + k],
                            to: new_places[ib + k],
                        });
                    }
                } else if op.kind == WordKind::Added {
                    changed += nb;
                    for k in 0..nb {
                        units.push(MorphUnit {
                            old: None,
                            new: Some(rn[ib + k].clone()),
                            from: new_places[ib + k],
                            to: new_places[ib + k],
                        });
                    }
                } else {
                    // Cut, Replaced, and any future kind (WordKind is
                    // non-exhaustive): older tokens fade where they were,
                    // newer where they are. A pure cut has nb == 0.
                    changed += na + nb;
                    for k in 0..na {
                        units.push(MorphUnit {
                            old: Some(ro[ia + k].clone()),
                            new: None,
                            from: old_places[ia + k],
                            to: old_places[ia + k],
                        });
                    }
                    for k in 0..nb {
                        units.push(MorphUnit {
                            old: None,
                            new: Some(rn[ib + k].clone()),
                            from: new_places[ib + k],
                            to: new_places[ib + k],
                        });
                    }
                }
                ia += na;
                ib += nb;
            }
            // Fewer than half the word tokens changed, or the block
            // crossfades whole: words sliding across a mostly-new block
            // reads as noise, and the design says so.
            if changed * 2 >= ro.len() + rn.len() {
                return bare(How::Crossfade, Vec::new());
            }
            bare(How::Words, units)
        }
    }
}

// ---- The gallery preview element ----
//
// `PreviewText`'s shape, for one paragraph pair: shape both texts at the
// element's width, measure token places from the wrapped lines, build the
// table, and paint through the same fade hook the editor uses. The layout
// height is the union height (the taller shaping); slice 2's preview does
// the lerped height and the anchor.

/// One shaped side of a morph block: its wrapped lines, each row's top, and
/// the byte base of its first line. Shared by the gallery preview and the
/// editor's scrub paint.
pub(crate) struct PreparedLine {
    pub(crate) line: gpui::WrappedLine,
    pub(crate) tops: Vec<Pixels>,
    pub(crate) base: usize,
}

#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
pub(crate) struct Prepared {
    old_lines: Vec<PreparedLine>,
    new_lines: Vec<PreparedLine>,
    block: MorphBlock,
    width: Pixels,
    height: Pixels,
    lh: Pixels,
}

/// The two gallery texts at blend `t`, painted through [`frame`].
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
pub(crate) struct MorphPreview {
    /// The older text.
    pub old: &'static str,
    /// The newer text.
    pub new: &'static str,
    /// The blend (0 older, 1 newer).
    pub t: f32,
}

pub(crate) fn prepare_side(
    text: &str,
    lines: Vec<gpui::WrappedLine>,
    lh: Pixels,
) -> (Vec<PreparedLine>, Vec<Point<Pixels>>, Pixels, usize) {
    let mut prepared: Vec<PreparedLine> = Vec::new();
    let mut cuts_per_line: Vec<Vec<(usize, Pixels)>> = Vec::new();
    let (mut y, mut base, mut glyphs) = (px(0.), 0usize, 0usize);
    for line in lines {
        glyphs += line
            .unwrapped_layout
            .runs
            .iter()
            .map(|r| r.glyphs.len())
            .sum::<usize>();
        let len = line.len();
        let mut cuts = vec![(0usize, px(0.))];
        for b in line.wrap_boundaries() {
            let g = &line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
            cuts.push((g.index, g.position.x));
        }
        let tops: Vec<Pixels> = (0..cuts.len()).map(|r| y + lh * r as f32).collect();
        y += lh * cuts.len() as f32;
        cuts_per_line.push(cuts);
        prepared.push(PreparedLine { line, tops, base });
        base += len + 1;
    }
    let places = word_token_ranges(text)
        .iter()
        .map(|range| {
            let byte = range.start;
            let li = prepared
                .partition_point(|p| p.base <= byte)
                .saturating_sub(1);
            let Some(pl) = prepared.get(li) else {
                return point(px(0.), px(0.));
            };
            let local = byte - pl.base;
            let cuts = &cuts_per_line[li];
            let row = cuts.partition_point(|c| c.0 <= local).saturating_sub(1);
            let row_x = cuts.get(row).map_or(px(0.), |c| c.1);
            let top = pl.tops.get(row).copied().unwrap_or(px(0.));
            point(
                pl.line
                    .unwrapped_layout
                    .x_for_index(local.min(pl.line.len()))
                    - row_x,
                top,
            )
        })
        .collect();
    (prepared, places, y, glyphs)
}

/// The read-only half of [`prepare_side`]: token places, total height and
/// glyph count over lines the caller keeps (the editor's cached layout).
/// Same arithmetic, so both shapings of one block agree.
pub(crate) fn side_places(
    text: &str,
    lines: &[(usize, gpui::WrappedLine)],
    lh: Pixels,
) -> (Vec<Point<Pixels>>, Pixels, usize) {
    let mut bases: Vec<usize> = Vec::with_capacity(lines.len());
    let mut cuts_per_line: Vec<Vec<(usize, Pixels)>> = Vec::with_capacity(lines.len());
    let mut tops_per_line: Vec<Vec<Pixels>> = Vec::with_capacity(lines.len());
    let (mut y, mut glyphs) = (px(0.), 0usize);
    for (lbase, line) in lines {
        glyphs += line
            .unwrapped_layout
            .runs
            .iter()
            .map(|r| r.glyphs.len())
            .sum::<usize>();
        let mut cuts = vec![(0usize, px(0.))];
        for b in line.wrap_boundaries() {
            let g = &line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
            cuts.push((g.index, g.position.x));
        }
        tops_per_line.push((0..cuts.len()).map(|r| y + lh * r as f32).collect());
        y += lh * cuts.len() as f32;
        cuts_per_line.push(cuts);
        bases.push(*lbase);
    }
    let places = word_token_ranges(text)
        .iter()
        .map(|range| {
            let byte = range.start;
            let li = bases.partition_point(|b| *b <= byte).saturating_sub(1);
            let Some((&lbase, cuts)) = bases.get(li).zip(cuts_per_line.get(li)) else {
                return point(px(0.), px(0.));
            };
            let local = byte - lbase;
            let row = cuts.partition_point(|c| c.0 <= local).saturating_sub(1);
            let row_x = cuts.get(row).map_or(px(0.), |c| c.1);
            let top = tops_per_line
                .get(li)
                .and_then(|t| t.get(row))
                .copied()
                .unwrap_or(px(0.));
            point(
                lines[li]
                    .1
                    .unwrapped_layout
                    .x_for_index(local.min(lines[li].1.len()))
                    - row_x,
                top,
            )
        })
        .collect();
    (places, y, glyphs)
}

#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
impl Element for MorphPreview {
    type RequestLayoutState = Rc<RefCell<Option<Prepared>>>;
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
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = Rc::new(RefCell::new(None));
        let stored = state.clone();
        let (old, new) = (self.old, self.new);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known
                .width
                .or(match available.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                })
                .unwrap_or(px(640.))
                .max(px(1.));
            let (fs, lh) = (px(15.), px(22.));
            let run = |text: &str| TextRun {
                len: text.len(),
                font: gpui::font(crate::theme::ui_family()),
                color: Theme::text(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shape = |text: &'static str| {
                window
                    .text_system()
                    .shape_text(text.into(), fs, &[run(text)], Some(width), None)
                    .unwrap_or_default()
                    .into_iter()
                    .collect::<Vec<_>>()
            };
            let (old_lines, old_places, h_old, old_glyphs) = prepare_side(old, shape(old), lh);
            let (new_lines, new_places, h_new, new_glyphs) = prepare_side(new, shape(new), lh);
            // The gallery passes token counts as the unit counts: its
            // paragraphs are far under either cap, so the proxy only ever
            // matters for the motion and RTL checks inside.
            let words = stream_glyphs_for(old, old_places.len(), old_glyphs)
                && stream_glyphs_for(new, new_places.len(), new_glyphs);
            let block = build(
                BlockId(1),
                Some(old),
                Some(new),
                &old_places,
                &new_places,
                h_old,
                h_new,
                words,
            );
            let height = h_old.max(h_new);
            *stored.borrow_mut() = Some(Prepared {
                old_lines,
                new_lines,
                block,
                width,
                height,
                lh,
            });
            size(width, height.max(px(1.)))
        });
        (id, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let ready = state.borrow();
        let Some(ready) = ready.as_ref() else {
            return;
        };
        let f = frame(&ready.block, self.t);
        let t = if self.t.is_finite() {
            self.t.clamp(0., 1.)
        } else {
            0.
        };
        let crossfade = ready.block.how == How::Crossfade;
        let area = Bounds::new(bounds.origin, size(ready.width, ready.height));
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            // `fade_all` is the crossfade constant; `rest` is the fade for
            // bytes no unit covers. The older side paints cut words only
            // (stayed words paint once, from the newer shaping), so its
            // rest fade is 0; the newer side covers every token, rest 1.
            let mut paint_side =
                |lines: &[PreparedLine], units: &[FrameUnit], fade_all: f32, rest: f32| {
                    for pl in lines {
                        let by = |byte: usize| -> Point<Pixels> {
                            let abs = pl.base + byte;
                            let i = units.partition_point(|u| u.range.end <= abs);
                            units
                                .get(i)
                                .filter(|u| u.range.contains(&abs))
                                .map_or(point(px(0.), px(0.)), |u| u.by)
                        };
                        let fade = |byte: usize| -> f32 {
                            if crossfade {
                                return fade_all;
                            }
                            let abs = pl.base + byte;
                            let i = units.partition_point(|u| u.range.end <= abs);
                            units
                                .get(i)
                                .filter(|u| u.range.contains(&abs))
                                .map_or(rest, |u| u.opacity)
                        };
                        let _ = pl.line.paint_rows_with_offsets_and_fade(
                            bounds.origin,
                            ready.lh,
                            &pl.tops,
                            TextAlign::Left,
                            Some(area),
                            &by,
                            &fade,
                            window,
                            cx,
                        );
                    }
                };
            paint_side(&ready.old_lines, &f.old, 1. - t, 0.);
            paint_side(&ready.new_lines, &f.new, t, 1.);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(ranges: &[Range<usize>], dx: f32) -> Vec<Point<Pixels>> {
        ranges
            .iter()
            .enumerate()
            .map(|(i, _)| point(px(dx + 10. * i as f32), px(0.)))
            .collect()
    }

    fn words_block() -> (MorphBlock, Vec<Range<usize>>, Vec<Range<usize>>) {
        let old = "the cat sat on the mat";
        let new = "the dog sat on a mat";
        let (ro, rn) = (word_token_ranges(old), word_token_ranges(new));
        let block = build(
            BlockId(1),
            Some(old),
            Some(new),
            &places(&ro, 0.),
            &places(&rn, 100.),
            px(20.),
            px(40.),
            true,
        );
        (block, ro, rn)
    }

    fn opacity_of<'a>(units: &'a [FrameUnit], range: &Range<usize>) -> Option<&'a FrameUnit> {
        units.iter().find(|u| &u.range == range)
    }

    #[test]
    fn frame_zero_is_the_older_layout_and_one_the_newer() {
        let (block, ro, rn) = words_block();
        assert_eq!(block.how, How::Words);
        let at0 = frame(&block, 0.);
        assert_eq!(at0.height, px(20.));
        // A stayed word ("sat", token 4) sits at its old place: offset
        // from its new laid place is from - to = 40 - 140.
        let sat_new = opacity_of(&at0.new, &rn[4]).expect("sat painted");
        assert_eq!(sat_new.by, point(px(-100.), px(0.)));
        assert!((sat_new.opacity - 1.).abs() < 1e-6);
        // The cut word is fully inked from the older text; the added word
        // is not there yet.
        assert!((opacity_of(&at0.old, &ro[2]).expect("cat cut").opacity - 1.).abs() < 1e-6);
        assert!(
            opacity_of(&at0.new, &rn[2])
                .expect("dog added")
                .opacity
                .abs()
                < 1e-6
        );

        let at1 = frame(&block, 1.);
        assert_eq!(at1.height, px(40.));
        let sat_new = opacity_of(&at1.new, &rn[4]).expect("sat painted");
        assert_eq!(sat_new.by, point(px(0.), px(0.)));
        assert!((opacity_of(&at1.old, &ro[8]).expect("the cut").opacity).abs() < 1e-6);
        assert!((opacity_of(&at1.new, &rn[2]).expect("dog added").opacity - 1.).abs() < 1e-6);
    }

    #[test]
    fn opacities_move_one_way() {
        let (block, ro, rn) = words_block();
        let mut last_cut = f32::INFINITY;
        let mut last_added = f32::NEG_INFINITY;
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let f = frame(&block, t);
            let cut = opacity_of(&f.old, &ro[2]).expect("cat").opacity;
            let added = opacity_of(&f.new, &rn[2]).expect("dog").opacity;
            assert!(cut <= last_cut && added >= last_added, "t={t}");
            let want_cut = (1. - 3. * t).clamp(0., 1.);
            let want_added = (2. * t - 1.).clamp(0., 1.);
            assert!((cut - want_cut).abs() < 1e-6 && (added - want_added).abs() < 1e-6);
            last_cut = cut;
            last_added = added;
            // Stayed words never fade.
            let sat = opacity_of(&f.new, &rn[4]).expect("sat");
            assert!((sat.opacity - 1.).abs() < 1e-6);
        }
    }

    /// The streaming rule, geometrically: at every sampled blend, no two
    /// painted tokens whose boxes overlap in space are both above 0.45
    /// opacity. Covers a word replaced in place (cut and added share a
    /// slot) and a word deleted outright (the next stayed word slides
    /// into its slot).
    #[test]
    fn overlapping_glyphs_never_both_above_point_45() {
        // (old text, new text, old places x, new places x); a token's
        // width is the distance to the next token's place (30 for the last).
        let scenarios: &[(&str, &str, &[f32], &[f32])] = &[
            (
                "the maps we",
                "the letters we",
                &[0., 30., 40., 90., 100.],
                &[0., 30., 40., 110., 120.],
            ),
            (
                "the maps we",
                "the we",
                &[0., 30., 40., 90., 100.],
                &[0., 30., 40.],
            ),
        ];
        for &(old, new, po, pn) in scenarios {
            let (ro, rn) = (word_token_ranges(old), word_token_ranges(new));
            let at = |xs: &[f32]| -> Vec<Point<Pixels>> {
                xs.iter().map(|&x| point(px(x), px(0.))).collect()
            };
            let block = build(
                BlockId(1),
                Some(old),
                Some(new),
                &at(po),
                &at(pn),
                px(20.),
                px(20.),
                true,
            );
            assert_eq!(block.how, How::Words, "{old:?} -> {new:?}");
            let width = |xs: &[f32], i: usize| -> f32 { xs.get(i + 1).map_or(30., |n| n - xs[i]) };
            for step in 0..=20 {
                let t = step as f32 / 20.;
                let f = frame(&block, t);
                // Painted boxes: (x0, x1, opacity).
                let mut boxes: Vec<(f32, f32, f32)> = Vec::new();
                for u in &block.units {
                    // Cut tokens paint from the older side; stayed tokens
                    // paint once, from the newer (handled below). Boxes are
                    // ink only: a whitespace token crossing another box
                    // carries no glyphs to collide.
                    if let (Some(r), None) = (&u.old, &u.new)
                        && !old[r.clone()].trim().is_empty()
                        && let Some(i) = ro.iter().position(|x| x == r)
                    {
                        let fu = opacity_of(&f.old, r);
                        let op = fu.map_or(1., |fu| fu.opacity);
                        let x0 = f32::from(u.from.x);
                        boxes.push((x0, x0 + width(po, i), op));
                    }
                    if let Some(r) = &u.new
                        && !new[r.clone()].trim().is_empty()
                        && let Some(i) = rn.iter().position(|x| x == r)
                    {
                        let fu = opacity_of(&f.new, r).expect("new token painted");
                        let x0 = f32::from(u.to.x + fu.by.x);
                        boxes.push((x0, x0 + width(pn, i), fu.opacity));
                    }
                }
                for a in 0..boxes.len() {
                    for b in a + 1..boxes.len() {
                        let (x0, x1, oa) = boxes[a];
                        let (y0, y1, ob) = boxes[b];
                        if x0 < y1 && y0 < x1 {
                            assert!(
                                !(oa > 0.45 && ob > 0.45),
                                "{old:?} -> {new:?} at t={t}: boxes {a} ({oa}) and {b} ({ob}) overlap"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn half_the_words_changed_crossfades() {
        let old = "aaa bbb ccc ddd";
        let new = "xxx yyy zzz www";
        let (ro, rn) = (word_token_ranges(old), word_token_ranges(new));
        let block = build(
            BlockId(1),
            Some(old),
            Some(new),
            &places(&ro, 0.),
            &places(&rn, 0.),
            px(20.),
            px(40.),
            true,
        );
        assert_eq!(block.how, How::Crossfade);
        assert!(block.units.is_empty());
        let mid = frame(&block, 0.5);
        assert_eq!(mid.height, px(30.));
        assert!(mid.old.is_empty() && mid.new.is_empty());
    }

    #[test]
    fn equal_texts_are_still() {
        let text = "same words here";
        let ranges = word_token_ranges(text);
        let block = build(
            BlockId(1),
            Some(text),
            Some(text),
            &places(&ranges, 0.),
            &places(&ranges, 0.),
            px(42.),
            px(99.),
            true,
        );
        assert_eq!(block.how, How::Still);
        assert_eq!(frame(&block, 0.7).height, px(42.));
    }

    #[test]
    fn opens_and_closes_fade_and_resize() {
        let new = "brand new words";
        let rn = word_token_ranges(new);
        let opens = build(
            BlockId(1),
            None,
            Some(new),
            &[],
            &places(&rn, 0.),
            px(0.),
            px(40.),
            true,
        );
        assert_eq!(opens.how, How::Opens);
        let mid = frame(&opens, 0.5);
        assert_eq!(mid.height, px(20.));
        // Added words fade in over the second half only: at the midpoint
        // the opening block is still empty, its height already halfway.
        assert!(mid.new.iter().all(|u| u.opacity.abs() < 1e-6));
        assert!(
            frame(&opens, 1.)
                .new
                .iter()
                .all(|u| (u.opacity - 1.).abs() < 1e-6)
        );

        let closes = build(
            BlockId(1),
            Some(new),
            None,
            &places(&rn, 0.),
            &[],
            px(40.),
            px(0.),
            true,
        );
        assert_eq!(closes.how, How::Closes);
        let mid = frame(&closes, 0.5);
        assert_eq!(mid.height, px(20.));
        // Cut words are gone by a third of the way (see SLIDE_START).
        assert!(mid.old.iter().all(|u| u.opacity.abs() < 1e-6));
        assert!(
            frame(&closes, 0.)
                .old
                .iter()
                .all(|u| (u.opacity - 1.).abs() < 1e-6)
        );

        // Ineligible words crossfade even an opening block.
        let whole = build(
            BlockId(1),
            None,
            Some(new),
            &[],
            &places(&rn, 0.),
            px(0.),
            px(40.),
            false,
        );
        assert_eq!(whole.how, How::Crossfade);
    }

    #[test]
    fn mismatched_places_crossfade_instead_of_misplacing() {
        let old = "the cat sat";
        let new = "the dog sat";
        let ro = word_token_ranges(old);
        let block = build(
            BlockId(1),
            Some(old),
            Some(new),
            &places(&ro, 0.)[..ro.len() - 1],
            &places(&word_token_ranges(new), 0.),
            px(20.),
            px(20.),
            true,
        );
        assert_eq!(block.how, How::Crossfade);
    }

    #[test]
    fn frame_clamps_t() {
        let (block, _, _) = words_block();
        assert_eq!(frame(&block, -2.).height, frame(&block, 0.).height);
        assert_eq!(frame(&block, 3.).height, frame(&block, 1.).height);
        assert_eq!(frame(&block, f32::NAN).height, frame(&block, 0.).height);
    }

    #[test]
    fn a_unit_fits_the_glyph_flow_budget() {
        assert!(std::mem::size_of::<MorphUnit>() <= 80);
    }

    /// Table build at the glyph-flow cap (480 words, a tenth rewritten):
    /// diff and places together well inside one frame's 4 ms.
    #[test]
    #[ignore = "perf: run in release"]
    #[allow(
        clippy::disallowed_methods,
        reason = "ignored perf test times the build; test-only code"
    )]
    fn build_at_the_cap_within_budget() {
        use std::time::Instant;
        let word = |side: u8, i: usize| {
            if i.is_multiple_of(10) {
                format!("s{side}w{i}")
            } else {
                format!("w{i}")
            }
        };
        let join = |side: u8| {
            (0..480)
                .map(|i| word(side, i))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let (old, new) = (join(0), join(1));
        let (ro, rn) = (word_token_ranges(&old), word_token_ranges(&new));
        let (po, pn) = (places(&ro, 0.), places(&rn, 0.));
        let run = || {
            build(
                BlockId(1),
                Some(&old),
                Some(&new),
                &po,
                &pn,
                px(200.),
                px(200.),
                true,
            )
        };
        assert_eq!(run().how, How::Words);
        let mut best = std::time::Duration::MAX;
        for _ in 0..20 {
            let t = Instant::now();
            run();
            best = best.min(t.elapsed());
        }
        assert!(
            best <= std::time::Duration::from_millis(4),
            "build at the cap took {best:?}"
        );
    }
}
