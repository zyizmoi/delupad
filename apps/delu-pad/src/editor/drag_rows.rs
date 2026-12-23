//! The note without the dragged run, as it is laid out. A text drag reads the pointer
//! here and never in the held picture, so a place answers to the pointer alone, however
//! it got there: the picture moving rows about changes nothing that is read.
//!
//! A run over several paragraphs goes between blocks, at the boundary nearest to where
//! its top would be: the pointer, less how far down the run it was picked up. ProseMirror's
//! `dropPoint` puts a dragged block at a block boundary in the same way. It has a place
//! anywhere in the page: over a table or a picture, at that block's nearer edge. A run inside
//! one paragraph goes in at the word edge nearest the pointer.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Bounds, Pixels, Point, TextRun, Window, point, px};

use super::core::{Core, Pos, TITLE};
use super::text::{LayoutCache, TextLayout, build_runs};
use super::view::Editor;
use crate::model::{BlockId, BlockKind, RichText};

/// One row of the note without the run.
struct Row {
    /// Where the block is, in the coordinates of the drag's first look at the page.
    area: Bounds<Pixels>,
    /// The grid column it is in: a pointer beside the column is not on it.
    column: Option<(Pixels, Pixels)>,
    /// The paragraph's lines and how far under the block's top they start; `None` for a
    /// table, a picture or a divider.
    text: Option<(Rc<TextLayout>, Pixels)>,
}

/// The rows of one drag, filled in as the page shows them.
#[derive(Default)]
pub(super) struct Closed {
    rows: HashMap<BlockId, Row>,
    /// Painted place minus stored place, as of the last paint.
    shift: Pixels,
    /// How much further down the last paint has the rows after the run.
    below: Pixels,
    /// How far under the run's own top it was picked up.
    grab: Pixels,
    /// For a run over several paragraphs: where its first line is, and the paragraph it
    /// starts inside, if it does, with that paragraph's line height.
    top: Pixels,
    start: Option<BlockId>,
    head: Option<(BlockId, Pixels)>,
    /// Where the paragraph a run is picked from ends, with the run still in it.
    bottom: Pixels,
    /// The text column and look the rows were laid out in.
    laid_out: (f32, u64),
}

/// What the drag holds, in the note as it is.
#[derive(Clone, Copy)]
pub(super) struct Held {
    pub(super) start: Pos,
    pub(super) end: Pos,
}

impl Held {
    fn over_paragraphs(self) -> bool {
        self.start.block != self.end.block
    }
}

/// The note's rows in order: every paragraph and object, and a table as one.
fn units(core: &Core) -> Vec<BlockId> {
    let mut out: Vec<BlockId> = Vec::new();
    for unit in core.units() {
        let id = unit.scope.unwrap_or(unit.id);
        if id != TITLE && out.last() != Some(&id) {
            out.push(id);
        }
    }
    out
}

/// The rows that are the run's alone, so they leave and arrive as rows: every block of a run
/// over several paragraphs but a paragraph it only starts or ends inside. Words within one
/// paragraph move inside rows.
pub(super) fn whole_rows(note: &Core, held: Held) -> Vec<BlockId> {
    if !held.over_paragraphs() {
        return Vec::new();
    }
    let order = units(note);
    let at = |id: BlockId| order.iter().position(|o| *o == id);
    let (Some(s), Some(e)) = (at(held.start.block), at(held.end.block)) else {
        return Vec::new();
    };
    let head_stays = held.start.offset > 0;
    let tail_stays = held.end.offset < note.len_of(held.end.block);
    let mut out = order.get(s..=e).unwrap_or_default().to_vec();
    out.retain(|id| {
        !(head_stays && *id == held.start.block || tail_stays && *id == held.end.block)
    });
    out
}

impl Editor {
    /// How many lines `text` takes as a paragraph like `id` in `width`.
    fn lines_of(&self, id: BlockId, text: &RichText, width: Pixels, window: &Window) -> usize {
        let Some(block) = self.core.block(id).filter(|_| !text.text.is_empty()) else {
            return 1;
        };
        let spec = self.spec_for_block(block, super::render::TOP);
        let runs: Vec<TextRun> = build_runs(text, &spec, None, None);
        window
            .text_system()
            .shape_text(
                text.text.clone().into(),
                px(spec.size),
                &runs,
                Some(width),
                None,
            )
            .map_or(1, |lines| {
                lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum()
            })
    }
}

impl Closed {
    /// Takes in what the page shows now. `shown` is the painted picture: the note, or a
    /// held one with the run already at its new place (`carried`).
    pub(super) fn record(
        &mut self,
        note: &Editor,
        shown: &Core,
        carried: &[BlockId],
        held: Held,
        window: &Window,
    ) {
        let laid_out = (note.layout.content, crate::themes::generation());
        if laid_out != self.laid_out {
            self.rows.clear();
            self.below = px(0.);
            self.laid_out = laid_out;
        }
        let bounds = note.block_bounds.borrow();
        let cache = note.cache.borrow();
        let order = units(shown);
        let at = |id: BlockId| order.iter().position(|o| *o == id);
        let multi = held.over_paragraphs();
        let in_note = carried.is_empty();
        let head_stays = multi && held.start.offset > 0;
        let tail_stays = multi && held.end.offset < note.core.len_of(held.end.block);
        // The rows that are only the run's, and the last row before the run's painted place.
        let (mut own, mut cut) = (Vec::new(), None);
        if !in_note && multi {
            own = carried.to_vec();
            cut = carried.iter().filter_map(|id| at(*id)).max();
        } else if !in_note {
            cut = carried.first().and_then(|id| at(*id));
        } else if at(held.start.block).is_some()
            && let Some(e) = at(held.end.block)
        {
            cut = Some(e);
            own = whole_rows(&note.core, held);
        }
        let after = |i: usize| cut.is_some_and(|c| i > c);
        let painted: Vec<(usize, BlockId, Bounds<Pixels>)> = order
            .iter()
            .enumerate()
            .filter(|(_, id)| !own.contains(id))
            .filter_map(|(i, id)| Some((i, *id, *bounds.get(id)?)))
            .collect();
        let moved = |side: bool| {
            painted.iter().find_map(|(i, id, b)| {
                // The tail of the run's last paragraph is kept where it will be, not where it is.
                let tail = in_note && multi && *id == held.end.block;
                (!tail && after(*i) == side).then_some(b.top() - self.rows.get(id)?.area.top())
            })
        };
        let (mut before, mut behind) = (moved(false), moved(true));
        if self.rows.is_empty() {
            before = Some(px(0.));
        }
        let shift = before.unwrap_or_else(|| behind.map_or(self.shift, |b| b - self.below));
        let text_of = |id: BlockId, block: Bounds<Pixels>| {
            cache
                .get(&id)
                .map(|l| (Rc::new(l.clone()), l.bounds.top() - block.top()))
        };
        if in_note {
            self.record_ends(note, held, &bounds, &cache, shift, window);
            if behind.is_none() {
                let kept = |id: BlockId| self.rows.get(&id).map(|r| r.area.bottom());
                let end = if tail_stays {
                    kept(held.end.block)
                } else if head_stays || !multi {
                    kept(held.start.block)
                } else {
                    None
                };
                let last = if multi {
                    held.end.block
                } else {
                    held.start.block
                };
                behind = match end {
                    Some(end) => bounds.get(&last).map(|b| b.bottom() - end),
                    // The whole run leaves: what follows it closes up to where it started.
                    None => painted
                        .iter()
                        .find(|(i, ..)| after(*i))
                        .zip(bounds.get(&held.start.block))
                        .map(|((.., next), start)| shift + next.top() - start.top()),
                };
            }
        } else if behind.is_none() {
            let first = carried
                .iter()
                .filter_map(|id| bounds.get(id))
                .map(|b| b.top())
                .min();
            let next = painted
                .iter()
                .find(|(i, ..)| after(*i))
                .map(|(.., b)| b.top());
            behind = first.zip(next).map(|(first, next)| shift + next - first);
        }
        // With no row painted above the run, the run's own top stands where the rows after it
        // start without it.
        let at_top = || {
            let run = if in_note {
                bounds.get(&held.start.block).map(|b| b.top())
            } else {
                carried
                    .iter()
                    .filter_map(|id| bounds.get(id))
                    .map(|b| b.top())
                    .min()
            };
            let next = order
                .iter()
                .enumerate()
                .filter(|(i, id)| after(*i) && !own.contains(id))
                .find_map(|(_, id)| self.rows.get(id))?;
            Some(run? - next.area.top())
        };
        self.shift = if before.is_some() {
            shift
        } else {
            at_top().or(behind).unwrap_or(self.shift)
        };
        if let Some(behind) = behind {
            self.below = behind - self.shift;
        }
        let (shift, below) = (self.shift, self.below);
        let columns: Vec<Bounds<Pixels>> = bounds
            .iter()
            .filter(|(id, _)| matches!(note.core.kind_of(**id), Some(BlockKind::Column { .. })))
            .map(|(_, b)| *b)
            .collect();
        for (i, id, b) in painted {
            // A block the run is in, or has landed in, is read as the note has it.
            if in_note && (id == held.start.block || multi && id == held.end.block) {
                continue;
            }
            if !in_note && !multi && carried.contains(&id) {
                continue;
            }
            self.rows.entry(id).or_insert_with(|| {
                let mut area = b;
                area.origin.y -= if after(i) { shift + below } else { shift };
                let column = columns
                    .iter()
                    .find(|c| c.contains(&b.center()))
                    .map(|c| (c.left(), c.right()));
                Row {
                    area,
                    column,
                    text: text_of(id, b),
                }
            });
        }
    }

    /// The paragraphs the run starts and ends in, as the note without it has them: the head
    /// that stays, and the tail that stays after it.
    fn record_ends(
        &mut self,
        note: &Editor,
        held: Held,
        bounds: &HashMap<BlockId, Bounds<Pixels>>,
        cache: &LayoutCache,
        shift: Pixels,
        window: &Window,
    ) {
        let multi = held.over_paragraphs();
        let (start, end) = (held.start.block, held.end.block);
        let painted = |id: BlockId| {
            let (layout, block) = (cache.get(&id)?, *bounds.get(&id)?);
            let mut area = block;
            area.origin.y -= shift;
            // What the block has around its lines.
            let around = block.size.height - layout.bounds.size.height;
            let text = (Rc::new(layout.clone()), layout.bounds.top() - block.top());
            Some((layout, block, area, around, text))
        };
        if (!multi || held.start.offset > 0)
            && !self.rows.contains_key(&start)
            && let Some((l, block, mut area, around, text)) = painted(start)
            && let Some(words) = note.core.text_of(start)
        {
            area.size.height = if multi {
                let cut = words
                    .text
                    .get(..held.start.offset)
                    .map_or(0, |h| h.trim_end().len());
                l.position_for(cut).y + l.line_height - block.top()
                    + (block.bottom() - l.bounds.bottom())
            } else {
                let mut rest = words.slice(0..held.start.offset);
                rest.append(&words.slice(held.end.offset..words.len()));
                l.line_height * note.lines_of(start, &rest, l.width, window) as f32 + around
            };
            self.rows.insert(
                start,
                Row {
                    area,
                    column: None,
                    text: Some(text),
                },
            );
        }
        if multi
            && held.end.offset < note.core.len_of(end)
            && !self.rows.contains_key(&end)
            && let Some((l, block, mut area, around, text)) = painted(end)
            && let Some(words) = note.core.text_of(end)
        {
            let tail = words.slice(held.end.offset..words.len());
            let blank = tail.text.len() - tail.text.trim_start().len();
            let tail = tail.slice(blank..tail.len());
            area.size.height =
                l.line_height * note.lines_of(end, &tail, l.width, window) as f32 + around;
            // The tail follows the head, with the gap that stood above it.
            if let Some(head) = self.rows.get(&start) {
                let order = units(&note.core);
                let gap = order
                    .iter()
                    .position(|id| *id == end)
                    .and_then(|e| bounds.get(order.get(e.checked_sub(1)?)?))
                    .map_or(px(0.), |above| (block.top() - above.bottom()).max(px(0.)));
                area.origin.y = head.area.bottom() + gap;
            } else if let Some(first) = bounds.get(&start) {
                area.origin.y = first.top() - shift;
            }
            self.rows.insert(
                end,
                Row {
                    area,
                    column: None,
                    text: Some(text),
                },
            );
        }
    }

    /// Sets how far under the run's top it was picked up, from the page at the press.
    pub(super) fn set_grab(&mut self, note: &Editor, held: Held, press: Point<Pixels>) {
        let cache = note.cache.borrow();
        let start = held.start.block;
        self.start = Some(start);
        self.bottom = note
            .block_bounds
            .borrow()
            .get(&start)
            .map_or(px(0.), |b| b.bottom());
        // The line of the run's first character: at a wrap, its own offset reads as the end of
        // the line above.
        let first_line = cache.get(&start).map(|l| {
            let next = note.core.text_of(start).map_or(0, |t| {
                let rest = t.text.get(held.start.offset..).unwrap_or_default();
                rest.chars().next().map_or(0, char::len_utf8)
            });
            (l, l.position_for(held.start.offset + next).y)
        });
        if held.over_paragraphs() {
            // As painted at the press: a run at the note's end has no row after it to go by.
            let whole = note.block_bounds.borrow().get(&start).map(|b| b.top());
            self.head = first_line
                .filter(|_| held.start.offset > 0)
                .map(|(l, _)| (start, l.line_height));
            self.top = match (self.head, first_line) {
                (Some(_), Some((_, y))) => y,
                _ => whole.unwrap_or(press.y),
            };
            self.grab = press.y - self.top;
        } else {
            self.grab = first_line.map_or(px(0.), |(l, y)| {
                let row = |y: Pixels| l.row_at_y((y - l.bounds.top()).max(px(0.)));
                // `y` is a line's top: asked about its middle, which no rounding takes a line up.
                l.line_height * row(press.y).saturating_sub(row(y + l.line_height / 2.)) as f32
            });
        }
    }

    /// The pointer in the rows.
    fn pointer(&self, at: Point<Pixels>) -> Point<Pixels> {
        point(at.x, at.y - self.shift)
    }

    /// How far `x` is beside a row's grid column.
    fn beside(row: &Row, x: Pixels) -> Pixels {
        row.column.map_or(px(0.), |(left, right)| {
            (left - x).max(x - right).max(px(0.))
        })
    }

    /// The pointer is left of the text column, or above the note's first row: on the title.
    fn off_text(&self, note: &Editor, p: Point<Pixels>) -> bool {
        let left = self.rows.values().map(|r| r.area.left()).min();
        let first = units(&note.core)
            .first()
            .and_then(|id| Some(self.rows.get(id)?.area.top()));
        left.is_some_and(|left| p.x < left) || first.is_some_and(|top| p.y < top)
    }

    /// The pointer is on a table or a code block: words of a paragraph don't go there.
    fn on_other(&self, note: &Editor, p: Point<Pixels>) -> bool {
        self.rows
            .iter()
            .filter(|(_, r)| Self::beside(r, p.x) == px(0.))
            .filter(|(_, r)| r.area.top() <= p.y && p.y < r.area.bottom())
            // The innermost row is the one that starts lowest.
            .max_by(|a, b| {
                a.1.area
                    .top()
                    .partial_cmp(&b.1.area.top())
                    .unwrap_or(Ordering::Equal)
            })
            .is_some_and(|(id, _)| {
                matches!(
                    note.core.kind_of(*id),
                    Some(BlockKind::Code { .. } | BlockKind::Table(_))
                )
            })
    }

    fn takes_words(note: &Editor, id: BlockId) -> bool {
        note.core.takes_words(id)
    }

    /// The place before or after the row `id`: the start or end of a paragraph, or an
    /// edge of a block that takes no words.
    fn edge_of(note: &Editor, id: BlockId, after: bool) -> Pos {
        let end = if Self::takes_words(note, id) {
            note.core.len_of(id)
        } else {
            1
        };
        Pos::new(id, if after { end } else { 0 })
    }

    /// Where a run over several paragraphs goes: between two rows, over any block. `None`
    /// only for a pointer outside the page, left of the text or above the note.
    pub(super) fn between(&self, note: &Editor, at: Point<Pixels>) -> Option<Pos> {
        let p = self.pointer(at);
        if !note.page.viewport_bounds().contains(&at) && self.off_text(note, p) {
            return None;
        }
        let rows: Vec<(BlockId, &Row)> = units(&note.core)
            .into_iter()
            .filter_map(|id| Some((id, self.rows.get(&id)?)))
            .collect();
        let &(last, last_row) = rows.last()?;
        if p.y > last_row.area.bottom() {
            return Some(Self::edge_of(note, last, true));
        }
        let aim = p.y - self.grab;
        // Where the run is now: before the first row that follows it in the note. A run that
        // starts inside a paragraph is there from its first line down to that boundary, and
        // going above its own first paragraph takes a line more.
        let head = self.head.map(|(id, _)| id);
        let home = units(&note.core)
            .into_iter()
            .skip_while(|id| Some(*id) != self.start)
            .find(|id| Some(*id) != head && self.rows.contains_key(id));
        let stands = |id: BlockId, y: Pixels| {
            if Some(id) == home && self.head.is_some() {
                aim.max(self.top.min(y)).min(y)
            } else {
                y - self
                    .head
                    .filter(|(h, _)| *h == id)
                    .map_or(px(0.), |(_, line)| line)
            }
        };
        // Every boundary: above each row, and under the last one.
        let above = rows.iter().map(|&(id, row)| {
            (
                Self::edge_of(note, id, false),
                row,
                stands(id, row.area.top()),
            )
        });
        let under = (
            Self::edge_of(note, last, true),
            last_row,
            last_row.area.bottom(),
        );
        above
            .chain([under])
            .min_by(|a, b| {
                let near = |c: &(Pos, &Row, Pixels)| (Self::beside(c.1, p.x), (c.2 - aim).abs());
                near(a).partial_cmp(&near(b)).unwrap_or(Ordering::Equal)
            })
            .map(|(pos, ..)| pos)
    }

    /// The paragraph nearest a point of the rows.
    fn nearest(&self, note: &Editor, p: Point<Pixels>) -> Option<(BlockId, &Row)> {
        let near = |r: &Row| {
            let off = (r.area.top() - p.y).max(p.y - r.area.bottom()).max(px(0.));
            (Self::beside(r, p.x), off, (r.area.center().y - p.y).abs())
        };
        self.rows
            .iter()
            .filter(|(id, _)| Self::takes_words(note, **id))
            .min_by(|a, b| near(a.1).partial_cmp(&near(b.1)).unwrap_or(Ordering::Equal))
            .map(|(id, row)| (*id, row))
    }

    /// The pointer less how far down the run it was picked up, in the rows.
    fn aim(&self, at: Point<Pixels>) -> Point<Pixels> {
        let p = self.pointer(at);
        point(p.x, p.y - self.grab)
    }

    /// The line a run inside one paragraph is over: its block, its lines and the pointer in
    /// them.
    pub(super) fn line(
        &self,
        note: &Editor,
        at: Point<Pixels>,
    ) -> Option<(BlockId, Rc<TextLayout>, Point<Pixels>)> {
        let aim = self.aim(at);
        if self.off_text(note, self.pointer(at)) || self.on_other(note, aim) {
            return None;
        }
        let (id, row) = self.nearest(note, aim)?;
        let (layout, inset) = row.text.clone()?;
        let within = point(aim.x - layout.bounds.left(), aim.y - row.area.top() - inset);
        Some((id, layout, within))
    }

    /// Whether a run from paragraph `id` is still over it. The margin beside it counts, and
    /// so do the lines the paragraph had with the run in it: the run may be put back on them.
    pub(super) fn over_paragraph(&self, id: BlockId, at: Point<Pixels>) -> bool {
        let aim = self.aim(at);
        self.rows.get(&id).is_some_and(|r| {
            Self::beside(r, aim.x) == px(0.)
                && r.area.top() <= aim.y
                && aim.y <= r.area.bottom().max(self.bottom)
        })
    }

    /// How far under the run's top it was picked up.
    pub(super) fn grab(&self) -> Pixels {
        self.grab
    }
}
