//! Moving a run of text by pointer: press inside a selection, pass the
//! threshold, and the selected glyphs themselves leave their place, follow
//! the pointer and sit in a gap the paragraph opens at the nearest word edge.
//! Release moves the text through
//! [`delu_doc::editor::core::Core::move_range`]; Esc, a lost window or an
//! invalid target puts everything back. The document is not edited until the
//! drop.
//!
//! The speculative paragraph layout, the exact-width gap and the per-word
//! spring live in this module; no glyph is shaped while the drag animates.

#![allow(
    dead_code,
    reason = "legacy drag geometry retained until the last slice removes it"
)]

use super::core::{Core, MoveFrame, Pos, Selection, TITLE, drop_points, word_at};
use super::drag_rows::{self, Closed, Held as Run};
use super::reflow_anim;
use super::render::{Item, block_at_path};
use super::text::{ReflowPaint, TextLayout, UnitShift};
use super::text_reflow;
use super::view::Editor;
use crate::design::motion;
use crate::model::*;
use delu_doc::editor::words::is_cj_writing;
use gpui::*;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

#[cfg(test)]
thread_local! {
    /// Page-row lookups (`row_of_block`) since the last take: a held drag resolves a row once
    /// per page row drawn, never once per block or table cell.
    static ROW_LOOKUPS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Tests: how many times the page was walked for a block's row since the last call.
#[cfg(test)]
pub(crate) fn take_row_lookups() -> u32 {
    ROW_LOOKUPS.with(|n| n.replace(0))
}

#[cfg(test)]
thread_local! {
    /// Soft-keyboard dismissals a text drag asked for since the last take. The test platform's
    /// own counter sits behind GPUI's window, unreachable from this crate, so the call site
    /// records its own, as the drawer's hide does on `MobileUi`.
    static KBD_DISMISSALS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Tests: soft-keyboard dismissals since the last call.
#[cfg(test)]
pub(crate) fn take_keyboard_dismissals() -> u32 {
    KBD_DISMISSALS.with(|n| n.replace(0))
}

/// How far the pointer moves before a press inside a selection lifts it: the drag threshold
/// (Chromium and WebKit use 3 px on macOS, 4 elsewhere). There is no hold before it: a press on a
/// selection that moves this far lifts the run at once (owner, 20 Dec 2026), and a press outside
/// any selection selects. Touch lifts on its own long press.
const ARM_PX: f32 = 3.;
/// The edge zone and speed of the page's autoscroll while dragging.
const EDGE: f32 = 20.;
const SPEED: f32 = 600.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// Pressed inside the selection; the threshold has not been passed.
    Armed,
    /// The run is lifted and following the pointer.
    Moving,
}

/// Where the held run will go. Home is not a move: the run's own place, where the drop edits
/// nothing (the held paragraph is the document's own, the run tinted where it was).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Home,
    At(Pos),
}

/// What a row's ink is while a run is held ([`Editor::held_ink`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HeldInk {
    /// Held, or lit when the run was picked up.
    Full,
    /// Every other paragraph.
    Dim,
    /// A dimmed paragraph the held words are in: these bytes of it are in full ink.
    Around(Range<usize>),
}

/// The same gesture slop the recognizer uses for its long press (8 px): a pointer this close to
/// the press is still home, for touch and mouse, at the lift and on the way back.
pub(super) fn home_slop() -> f64 {
    f64::from(f32::from(gpui::GestureTuning::default().touch_slop))
}

/// One word of the run in the shape it will have after the drop. `at` is the
/// target place relative to the run's first glyph; `leg` carries the glide from
/// the previous shape into this one, using reflow_anim's spring.
#[derive(Clone, Debug)]
struct CarryWord {
    range: Range<usize>,
    at: Point<Pixels>,
    width: Pixels,
    leg: reflow_anim::Leg,
}

/// The would-be result at one slot: one layout, read by the opening and by
/// the carried run. Built only when the slot changes.
#[derive(Clone, Debug)]
struct CarryShape {
    /// `(block, offset, plain, pinned, target origin y)`: a shape is rebuilt
    /// when the drop slot, the ungapable-target path, the inline opening, or
    /// the target block's place changes. `pinned` means the words are painted
    /// at the opening's own place, not at the pointer.
    key: (BlockId, usize, bool, bool, Pixels),
    words: Vec<CarryWord>,
    /// Block-local gaps, one per row the run will occupy.
    gap: Vec<Bounds<Pixels>>,
    gap_widths: Vec<Pixels>,
    /// Window origin of the run's first glyph in the drop.
    #[allow(dead_code, reason = "read by painted-glyph debug helpers")]
    gap_origin: Point<Pixels>,
    /// Window origin of the run's first glyph while carried.
    origin: Point<Pixels>,
    /// Target-space place of the grabbed word: the run is anchored here.
    anchor: Point<Pixels>,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    /// Units measured for this shape: the run only, never the whole paragraph.
    #[allow(dead_code, reason = "read by the deterministic shaping test probe")]
    shaped_units: usize,
}

/// Painted word divs carry fixed debug selectors so a test can read their
/// window rects frame by frame. Beyond this bound the carry falls back to one
/// plain run: no unbounded per-word table.
macro_rules! carry_selectors {
    ($($n:expr),* $(,)?) => {
        pub(crate) const CARRY_WORD_SELECTORS: &[&str] = &[
            $(concat!("text-drag-carry-word-", stringify!($n))),*
        ];
    };
}
carry_selectors!(
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49,
    50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63,
);

/// The plain-text overlay used when the carried run leaves its paragraph or
/// spans several blocks. It is not a card: body face, body size, selection
/// fill, no border or shadow. Its source glyphs and fill are hidden.
#[derive(Clone)]
struct Carried {
    text: String,
    width: Pixels,
    rows: Vec<Pixels>,
    ranges: Vec<(BlockId, Range<usize>)>,
}

/// One frame per pointer event, computed from the stable painted layout.
/// Paint, overlay, hit test, drop and tests read this, not the moving springs.
#[derive(Clone, Debug)]
#[allow(
    dead_code,
    reason = "frame geometry is read by painted-glyph debug helpers"
)]
struct DragFrame {
    pointer: Point<Pixels>,
    grab: Point<Pixels>,
    block: BlockId,
    /// The one word-edge unit slot read by the gap, the paint and the drop.
    slot: usize,
    /// The byte offset of `slot` in `block`'s text.
    byte_offset: usize,
    target: Pos,
    gap_rects: Vec<Bounds<Pixels>>,
    /// Pointer minus grab, clamped to the window: the wrapper the words hang from.
    carried_bounds: Bounds<Pixels>,
    /// The would-be drop layout: gap, words and their glide, one source of truth.
    carry: CarryShape,
}

/// The same-block held frame: one paragraph, laid out as the drop leaves it.
/// `stable` is that paragraph without the run (the slot hit test's layout, cached
/// under the block id); `text` is the drop's own text, painted by the block's
/// normal element under a synthetic cache key; `carried` is the tinted run.
#[derive(Clone, Debug)]
pub(super) struct PreviewFrame {
    pub block: BlockId,
    /// The drop target, stored verbatim and never re-hit-tested.
    pub slot: Pos,
    /// The paragraph with the run removed and the source seam normalized. Its
    /// bytes are not the document's: `run` and `seam` map them back.
    pub stable: RichText,
    /// The paragraph as the drop leaves it.
    pub text: RichText,
    /// The carried run's bytes inside `text`.
    pub carried: Range<usize>,
    /// The source run's bytes in the document.
    pub run: Range<usize>,
    /// `stable.len() - doc.len() + run.len()`: the source seam's byte shift.
    pub seam: isize,
    /// The stable index where the drop's inserted span starts (the run plus the
    /// destination seam), and its byte length: the run may add or remove a
    /// separating space, so the carried range alone cannot place later text.
    insert_at: usize,
    insert_len: isize,
    /// Built from the pre-lift layout before the stable layout existed; the
    /// next frame's slot replaces it.
    pub provisional: bool,
    /// The run is at its own place: the preview is the document's own paragraph with the run
    /// tinted where it was, and the drop makes no edit.
    pub home: bool,
    /// The blocks whose marks and find hits can land in this one; empty for this block alone.
    pub mark_sources: Vec<BlockId>,
    /// Every carried byte range painted in this block.
    pub tints: Vec<Range<usize>>,
    /// A target frame in a cross-block move: the run was inserted here, not removed.
    pub cross_target: bool,
    /// The exact frame the drop commits, saved when the slot was built.
    pub plan: Option<Rc<MoveFrame>>,
}

/// The one paragraph a text drag edited, as the reader needs it to keep the
/// author's marks on the words that moved. Both ranges are byte offsets in
/// `old`/`new`; the sidecar reattaches to `new[carried]` after the mirror sync.
#[derive(Clone, Debug)]
pub(crate) struct MovedRun {
    pub old: String,
    pub run: Range<usize>,
    pub new: String,
    pub carried: Range<usize>,
    /// Filled by the workspace, which can read the note and its sidecar.
    pub old_md: String,
    /// The committed frame: the same map the held paint used.
    pub frame: Option<MoveFrame>,
    /// The source block the quote offsets are in.
    pub block: BlockId,
    /// Annotations that sat on the run, as (id, quote, before, after) in `old`.
    pub marks: Vec<(String, String, String, String)>,
    /// Every comment the frame's map moved: (id, new quote, before, after).
    pub remapped: Vec<(String, String, String, String)>,
    /// Where each comment on the source block stood, painted or waiting on its Undo.
    pub painted: Vec<(String, Range<usize>)>,
}
/// The floating copy and the paragraphs a cross-block drag paints. At a valid
/// slot the frames are the dropped document; the copy folds into the tint.
#[derive(Clone, Debug)]
pub(super) struct CrossDrag {
    pub frames: Vec<PreviewFrame>,
    pub slot: Option<Pos>,
    pub source: BlockId,
    pub run: Range<usize>,
    pub run_text: String,
    pub fold_from: Point<Pixels>,
    pub fold_at: Instant,
    /// The same stored frame the drop commits: the held blocks are its blocks.
    pub plan: Option<Rc<MoveFrame>>,
    /// The note as that frame leaves it, which the rows are drawn from.
    view: Option<HeldView>,
}

/// The held picture: a copy of the note with the planned move made in it. Never saved.
#[derive(Clone)]
struct HeldView(Box<Core>);

impl std::fmt::Debug for HeldView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HeldView({})", self.0.generation)
    }
}

/// The stable index and byte length of the span the drop inserts at the slot.
/// The common suffix is capped at the carried run's end: without the cap it
/// can run into the run's own last letters when they match the stable text
/// before the slot ("the we are cat"), placing the insertion inside that word.
fn insertion_of(stable: &str, out: &str, carried: &Range<usize>) -> (usize, isize) {
    let (a, b) = (stable.as_bytes(), out.as_bytes());
    let mut suffix = 0;
    let most = a.len().min(b.len());
    while suffix < most && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }
    suffix = suffix.min(out.len().saturating_sub(carried.end));
    (a.len() - suffix, b.len() as isize - a.len() as isize)
}

/// The floating copy's painted max width; the size estimate is capped to it.
const FLOATING_COPY_MAX_W: f32 = 360.;

/// The floating copy's estimated size: about 0.55 em per character on one
/// body line, at least 20 px and at most the painted max width.
fn floating_copy_size(run_text: &str) -> Size<Pixels> {
    let w = run_text.chars().count() as f32 * crate::editor_theme::body_size() * 0.55;
    size(
        px(w.clamp(20., FLOATING_COPY_MAX_W)),
        px(crate::editor_theme::body_line()),
    )
}

/// The dimmed copy's rect in window coordinates: it follows the pointer, but
/// stays inside the editor's viewport. A valid slot has no copy at all; the
/// held frame already paints the run at its dropped place.
fn floating_copy_rect(
    at: Point<Pixels>,
    grab: Point<Pixels>,
    run: Size<Pixels>,
    area: Bounds<Pixels>,
) -> Bounds<Pixels> {
    // A run wider (or taller) than the area pins to its left (top) edge:
    // `f32::clamp` panics when the upper bound is below the lower one.
    let clamp = |v: Pixels, lo: Pixels, hi: Pixels| {
        let (lo, hi) = (f32::from(lo), f32::from(hi));
        px(f32::from(v).clamp(lo, hi.max(lo)))
    };
    let origin = point(
        clamp(at.x - grab.x, area.left(), area.right() - run.width),
        clamp(at.y - grab.y, area.top(), area.bottom() - run.height),
    );
    Bounds::new(origin, run)
}

#[cfg(test)]
mod floating_copy_tests {
    use super::{FLOATING_COPY_MAX_W, floating_copy_rect, floating_copy_size};
    use gpui::{Bounds, point, px, size};

    /// A carried run wider than the viewport (a long multi-block lift on a
    /// phone) must not panic and pins to the viewport's left edge (A02-05).
    #[test]
    fn floating_copy_wider_than_area_pins_left() {
        let area = Bounds::new(point(px(10.), px(20.)), size(px(390.), px(800.)));
        let run = size(px(1650.), px(24.));
        let r = floating_copy_rect(point(px(200.), px(300.)), point(px(5.), px(5.)), run, area);
        assert_eq!(r.origin.x, px(10.));
        assert_eq!(r.origin.y, px(295.));
        let tall = size(px(50.), px(2000.));
        let r = floating_copy_rect(point(px(200.), px(300.)), point(px(5.), px(5.)), tall, area);
        assert_eq!(r.origin.y, px(20.));
    }

    /// The estimate is capped at the painted `max_w`.
    #[test]
    fn floating_copy_size_is_capped() {
        let long = "x".repeat(200);
        assert!(floating_copy_size(&long).width <= px(FLOATING_COPY_MAX_W));
        assert!(floating_copy_size("").width >= px(20.));
    }
}

impl PreviewFrame {
    /// A document byte in the source block as a byte of `stable` (a byte inside
    /// the lifted run has no place there; the run's cut is used).
    fn real_to_stable(&self, real: usize) -> usize {
        let (a, b) = (self.run.start, self.run.end);
        if real <= a {
            real
        } else if real >= b {
            (real as isize - (b - a) as isize + self.seam).max(0) as usize
        } else {
            a
        }
    }

    /// Whether a stable byte edge is the run's own seam: the deletion point and the two sides
    /// of the space the source seam joined. Both sides of that space are home. A run at the end
    /// of its paragraph takes the space before it along, so its cut is the end of the text.
    fn home_edge(&self, stable: usize) -> bool {
        let seam = self
            .real_to_stable(self.run.start)
            .min(self.stable.text.len());
        let b = self.stable.text.as_bytes();
        let space = if b.get(seam) == Some(&b' ') {
            Some(seam)
        } else if seam > 0 && b.get(seam - 1) == Some(&b' ') {
            Some(seam - 1)
        } else {
            None
        };
        if let Some(k) = space
            && (stable == k || stable == k + 1)
        {
            return true;
        }
        stable == seam
    }

    /// A document byte as a byte of the preview text: the run's bytes map into
    /// `carried`; text before the insertion stays, after it shifts by the run.
    /// At the insertion itself a range's end stays before the run and its start
    /// follows it, so a word at the slot keeps its mark after the run.
    pub(super) fn map_real(&self, real: usize, is_end: bool) -> usize {
        if self.home {
            // The preview is the document's own paragraph: every byte is where it was.
            return real;
        }
        if self.cross_target {
            return if real >= self.insert_at {
                (real as isize + self.insert_len).max(0) as usize
            } else {
                real
            };
        }
        let run_len = self.run.end.saturating_sub(self.run.start);
        let carried_len = self.carried.end.saturating_sub(self.carried.start);
        // A start exactly at the run's end is after it; an end there includes
        // it. A start at the run's start is inside; an end there is before.
        let inside = if is_end {
            real > self.run.start && real <= self.run.end
        } else {
            real >= self.run.start && real < self.run.end
        };
        if inside {
            return self.carried.start + (real - self.run.start).min(carried_len);
        }
        let stable = if real < self.run.start {
            real
        } else {
            (real as isize - run_len as isize + self.seam).max(0) as usize
        };
        let shifted = (stable as isize + self.insert_len).max(0) as usize;
        if stable < self.insert_at {
            stable
        } else if stable > self.insert_at {
            shifted
        } else if is_end {
            stable
        } else {
            shifted
        }
    }

    /// Map a document byte range in this block into the preview text. `None`
    /// when the move split the range into pieces: the drop's quote no longer
    /// sits there, and the annotation or find hit is lost with it.
    pub(super) fn map_range(
        &self,
        range: Range<usize>,
        doc: &str,
        out: &str,
    ) -> Option<Range<usize>> {
        if self.home {
            return (out.get(range.clone()) == doc.get(range.clone())).then_some(range);
        }
        let a = self.map_real(range.start, false);
        let b = self.map_real(range.end, true);
        (a <= b && out.get(a..b) == doc.get(range)).then_some(a..b)
    }

    /// A reader mark or find hit that overlaps the lifted run belongs to the
    /// words that moved: map its overlapping bytes into `carried`, exactly
    /// where the drop reattaches the sidecar quote. Ranges outside the run use
    /// the ordinary map, so untouched words keep their own marks.
    pub(super) fn map_mark(
        &self,
        range: Range<usize>,
        doc: &str,
        out: &str,
    ) -> Option<Range<usize>> {
        if self.home {
            return self.map_range(range, doc, out);
        }
        // The drop reattaches the sidecar quote to the whole carried run,
        // even when the reader trimmed an edge space off the mark. Paint the
        // held underline on those same bytes, and leave untouched marks alone.
        if range.start < self.run.end && range.end > self.run.start {
            return Some(self.carried.clone());
        }
        self.map_range(range, doc, out)
    }

    /// A byte of `stable` back in the document's text.
    fn stable_to_real(&self, stable: usize) -> usize {
        if stable <= self.run.start {
            stable
        } else {
            (stable as isize + (self.run.end - self.run.start) as isize - self.seam).max(0) as usize
        }
    }
}

/// A held frame of a block that reads as it does in the note: every byte is
/// where it was.
fn unmoved_frame(block: BlockId, text: RichText) -> PreviewFrame {
    PreviewFrame {
        block,
        slot: Pos::new(block, 0),
        stable: text.clone(),
        text,
        carried: 0..0,
        run: 0..0,
        seam: 0,
        insert_at: 0,
        insert_len: 0,
        provisional: false,
        home: false,
        mark_sources: Vec::new(),
        tints: Vec::new(),
        cross_target: false,
        plan: None,
    }
}

/// The cache key a preview's painted text uses; the stable companion keeps the
/// block id, so hit tests read the paragraph without the run.
pub(super) fn preview_cache_id(id: BlockId) -> BlockId {
    BlockId(id.0 | (1 << 63))
}

impl CarryShape {
    /// No would-be shape yet: the old plain single-line carry.
    fn empty() -> Self {
        Self {
            key: (TITLE, 0, false, false, px(0.)),
            words: Vec::new(),
            gap: Vec::new(),
            gap_widths: Vec::new(),
            gap_origin: Point::default(),
            origin: Point::default(),
            anchor: Point::default(),
            font: carry_font(None),
            font_size: px(crate::editor_theme::body_size()),
            line_height: px(crate::editor_theme::body_line()),
            shaped_units: 0,
        }
    }

    /// A pointer move within the same slot translates the whole run; no leg
    /// and no word position is recomputed.
    fn at_pointer(&mut self, base: Point<Pixels>, grab: Point<Pixels>) {
        self.origin = point(
            base.x + grab.x - self.anchor.x,
            base.y + grab.y - self.anchor.y,
        );
    }

    /// The painted origin of word `i`, in window coordinates.
    fn word_at(&self, i: usize) -> Point<Pixels> {
        let w = &self.words[i];
        self.origin + w.at + w.leg.value(reflow_anim::glide())
    }

    /// Retarget from the words' painted places into `next`, carrying velocity.
    fn retarget(next: CarryShape, old: Option<&CarryShape>, over: Duration) -> CarryShape {
        let Some(old) = old.filter(|_| over > Duration::ZERO) else {
            return next;
        };
        let mut next = next;
        for (i, w) in next.words.iter_mut().enumerate() {
            if let Some(prev) = old.words.get(i) {
                let painted = old.origin + prev.at + prev.leg.value(over);
                w.leg = reflow_anim::Leg {
                    from: painted - (next.origin + w.at),
                    vel: prev.leg.velocity(over),
                    at: None,
                };
            }
        }
        next
    }

    /// Start the legs on the next frame. Off and reduced motion land at once.
    pub(super) fn frame(&mut self) -> bool {
        let over = reflow_anim::glide();
        if over.is_zero() {
            self.snap();
            return false;
        }
        let mut moving = false;
        for w in &mut self.words {
            if w.leg.at.is_none() {
                w.leg.at = Some(motion::now());
                moving = true;
            } else if !w.leg.landed(over) {
                moving = true;
            }
        }
        moving
    }

    fn settled(&self) -> bool {
        let over = reflow_anim::glide();
        over.is_zero() || self.words.iter().all(|w| w.leg.landed(over))
    }

    fn snap(&mut self) {
        for w in &mut self.words {
            w.leg = reflow_anim::Leg::default();
        }
    }
}

/// One word's identity across preview frames: a word of the paragraph without
/// the run, or a word of the carried run. The same word keeps its id while the
/// slot moves it, so a new leg starts from the place the word was painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum GlideWord {
    Stable(u32),
    Run(u32),
}

/// A paint unit's identity: a word or the spaces beside it. The word and its
/// spaces share the adjacent word's id but glide on their own legs, so the
/// kind is part of the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlideKey {
    word: GlideWord,
    space: bool,
}

/// A preview word as one prepared frame paints it. `laid` is the window place
/// the new layout gives it; `leg` carries the painted difference from the last
/// frame. The opacity is the ink fade when the word changes row.
#[derive(Clone, Debug)]
struct GlideUnit {
    id: GlideKey,
    range: Range<usize>,
    laid: Point<Pixels>,
    /// This unit's last painted offset; set every frame, 0 once landed.
    by: Point<Pixels>,
    y: f32,
    leg: reflow_anim::Leg,
    y_old: f32,
    y_new: f32,
}

/// A word the first preview starts from: the pre-lift paragraph's painted
/// units, or the cross-block carry's words when the pointer comes back.
#[derive(Clone, Debug)]
struct SourceWord {
    /// The non-space word in the source text (empty for a spaces-only unit).
    word: Range<usize>,
    place: Point<Pixels>,
    y: f32,
}

/// A previous word for a retarget: where it is painted now, the velocity it
/// carries, and the rows the ink is fading between.
#[derive(Clone, Copy, Debug)]
struct PrevWord {
    id: GlideKey,
    painted: Point<Pixels>,
    vel: Point<Pixels>,
    y_old: f32,
    y_new: f32,
}

/// The held preview's per-word glide, and the glide home after the held state
/// ends. Paint only: the slot, the hit test and the drop never read it. The
/// text element's prepaint hands it the freshly laid preview text; the render's
/// tick writes the legs into the shared [`ReflowPaint`] table; the element
/// paints the words with it. Nothing runs at rest; the table ends on the plain
/// layout.
pub(crate) struct PreviewGlide {
    paint: Rc<ReflowPaint>,
    /// The frame whose stable/run/carried mapping the table's text has.
    frame: Option<PreviewFrame>,
    /// The words of the frame the table was last prepared for.
    cur: Vec<GlideUnit>,
    /// The last held frame's words, for the glide home after the drag clears.
    landing_prev: Vec<GlideUnit>,
    /// The first preview starts from these painted words.
    source: Vec<SourceWord>,
    source_ready: bool,
    /// The block height at capture (and, for a landing, at its start): the
    /// settled shift the rows below land on is `height - base_height`.
    base_height: Pixels,
    /// A captured cross target: its document text is its stable text, so
    /// captured words classify by identity, never by the source run range.
    source_is_stable: bool,
    /// This glide captured (or was seeded) and has not snapped plain: only
    /// then does it contribute a settled shift.
    glide_active: bool,
    /// The page rows after the block: the preview's height change, painted at
    /// the old place and gliding to zero.
    shift: reflow_anim::Leg,
    height: Pixels,
    over: Duration,
    line_height: Pixels,
    landing: bool,
    /// When the glide home began, on the motion clock: a landing whose block
    /// is never painted gives up at this deadline instead of asking forever.
    landing_since: Option<Instant>,
    /// Glides started (tests: a landed glide starts none).
    #[cfg(test)]
    requests: std::cell::Cell<u32>,
}

/// The non-space chunks of `text` (a word, with no surrounding spaces).
fn word_spans(text: &str) -> Vec<Range<usize>> {
    text_reflow::ranges(text, 0..0)
        .into_iter()
        .filter(|r| {
            text.get(r.clone())
                .is_some_and(|s| s.chars().any(|c| !c.is_whitespace()))
        })
        .collect()
}

/// `r` with the whitespace at both ends removed.
fn trim_ws(text: &str, mut r: Range<usize>) -> Range<usize> {
    while r.start < r.end {
        let Some(c) = text.get(r.clone()).and_then(|s| s.chars().next()) else {
            break;
        };
        if !c.is_whitespace() {
            break;
        }
        r.start += c.len_utf8();
    }
    while r.start < r.end {
        let Some(c) = text.get(r.clone()).and_then(|s| s.chars().next_back()) else {
            break;
        };
        if !c.is_whitespace() {
            break;
        }
        r.end -= c.len_utf8();
    }
    r
}

/// The word containing `byte`, or the nearest word to it: the index in `words`.
fn word_index_at(words: &[Range<usize>], byte: usize) -> Option<usize> {
    if words.is_empty() {
        return None;
    }
    if let Some(i) = words.iter().position(|w| w.start <= byte && byte < w.end) {
        return Some(i);
    }
    let (mut best, mut best_d) = (0usize, usize::MAX);
    for (i, w) in words.iter().enumerate() {
        let d = if byte < w.start {
            w.start - byte
        } else {
            byte.saturating_sub(w.end)
        };
        if d < best_d {
            best = i;
            best_d = d;
        }
    }
    Some(best)
}

/// A byte of the preview text as a byte of the stable text: the insertion at
/// `insert_at` is the run plus its seam space.
fn preview_to_stable(frame: &PreviewFrame, p: usize) -> usize {
    let ins = frame.insert_at;
    let len = frame.insert_len;
    if p < ins {
        p
    } else if (p as isize) >= ins as isize + len {
        (p as isize - len).max(0) as usize
    } else {
        ins
    }
}

impl PreviewGlide {
    fn new(block: BlockId) -> Self {
        preview_glide_new(block)
    }

    /// The preview this glide paints for.
    pub(super) fn set_frame(&mut self, frame: PreviewFrame) {
        self.frame = Some(frame);
    }

    /// The table the preview element paints its words with; `None` once the
    /// legs land, so the element paints the plain layout.
    pub(super) fn paint(&self) -> Option<Rc<ReflowPaint>> {
        let units = self.paint.units.borrow();
        (!units.is_empty()).then(|| self.paint.clone())
    }

    /// The words the first preview starts from, and the block height the rows
    /// after it were laid at before the lift. `source_is_stable` marks a
    /// cross target capture (document text == stable text).
    fn capture_source(&mut self, words: Vec<SourceWord>, height: Pixels, source_is_stable: bool) {
        self.source = words;
        self.height = height;
        self.base_height = height;
        self.source_is_stable = source_is_stable;
        self.glide_active = true;
        self.source_ready = true;
        self.landing = false;
    }

    /// The settled row shift (height now minus height at capture) this
    /// block's rows below land on; 0 for a snapped or uncaptured glide.
    pub(super) fn settled_shift(&self) -> f32 {
        if self.glide_active {
            f32::from(self.height) - f32::from(self.base_height)
        } else {
            0.
        }
    }

    /// Start the glide home from the last held frame's painted places to the
    /// drop's (or the source's) text.
    pub(super) fn begin_landing(&mut self, frame: PreviewFrame) {
        let mut prev = std::mem::take(&mut self.cur);
        // Freeze the painted place at the current clock: the first landing
        // frame continues from exactly what the preview showed.
        let over = self.over;
        for u in &mut prev {
            u.laid += u.leg.value(over);
            u.leg = reflow_anim::Leg::default();
        }
        self.landing_prev = prev;
        self.source.clear();
        self.source_ready = false;
        self.landing = true;
        // The landing's settled shift is measured from the held height: the
        // committed (or restored) layout differs from it by the remainder.
        self.base_height = self.height;
        self.landing_since = Some(motion::now());
        self.frame = Some(frame);
        self.cur.clear();
    }

    /// Whether the glide still moves (or waits for its first prepared frame).
    pub(super) fn moving(&self) -> bool {
        let over = self.over;
        if over.is_zero() {
            return false;
        }
        if self.landing && self.cur.is_empty() {
            return !self.landing_prev.is_empty() && !self.landing_overdue();
        }
        self.cur
            .iter()
            .any(|u| u.leg.carries() && !u.leg.landed(over))
            || (self.shift.carries() && !self.shift.landed(over))
    }

    /// A glide home whose first prepared frame never came (the block is not
    /// painted, folded, gone or its text changed) ends on the motion clock.
    fn landing_overdue(&self) -> bool {
        self.landing_since
            .is_some_and(|at| motion::since(at) >= self.landing_deadline())
    }

    fn landing_deadline(&self) -> Duration {
        self.over.max(Duration::from_millis(32))
    }

    /// Whether the frame's text is still the block's: a glide whose block was
    /// edited or removed must paint plainly at once, never its old ranges.
    pub(super) fn frame_text_matches(&self, text: &str) -> bool {
        self.frame.as_ref().is_some_and(|f| f.text.text == text)
    }

    /// Drop every table now and paint the plain layout. The prepared words are
    /// kept for the next retarget only when the text still maps.
    fn clear_plain(&mut self) {
        self.paint.units.borrow_mut().clear();
        self.paint.glyphs.borrow_mut().clear();
        self.cur.clear();
        self.landing_prev.clear();
        self.shift = reflow_anim::Leg::default();
        self.glide_active = false;
    }

    /// The painted row offset of the page rows after this block this frame.
    pub(super) fn shift_value(&self) -> f32 {
        f32::from(self.shift.value(self.over).y)
    }

    /// Prepare the paint table for a freshly laid preview text. Returns true
    /// when a new glide started (so the caller asks for the next frame). The
    /// same text at the same places leaves the moving legs alone.
    pub(super) fn prepare(
        &mut self,
        text: &str,
        line: &LineLayout,
        layout: &TextLayout,
        lh: Pixels,
    ) -> bool {
        let over = reflow_anim::glide();
        self.over = over;
        self.line_height = lh;
        let Some(frame) = self.frame.clone() else {
            return false;
        };
        if frame.text.text != text {
            // The block's text changed under the glide (typed, undone, pasted,
            // an outside edit). The table's ranges are for the old text; drop
            // it at once and paint the plain layout.
            self.clear_plain();
            return false;
        }
        let text_has_break = text.contains('\n') || text.contains('\u{fffc}');
        if over.is_zero() {
            // Off (incl. OS reduced motion): no legs, no table — the plain
            // laid places paint at once.
            self.snap_units();
            self.height = layout.bounds.size.height;
            return false;
        }
        // The unit cap is checked before placing the words: `units_painted`
        // asks the layout for a rect per word, which a 30k paragraph must not
        // pay on every held frame just to discover it is over the cap.
        // A Chinese or Japanese paragraph of two characters a word is at the cap here: a longer
        // one snaps without being cut into its words at every slot.
        let long_cj = text.len() > 6 * reflow_anim::MAX_UNITS && text.chars().any(is_cj_writing);
        let unit_count = if text_has_break || long_cj {
            usize::MAX
        } else {
            text_reflow::ranges(text, frame.carried.clone()).len()
        };
        if unit_count > reflow_anim::MAX_UNITS {
            self.snap_units();
            self.height = layout.bounds.size.height;
            return false;
        }
        let units = if text_has_break {
            Vec::new()
        } else {
            text_reflow::units_painted(text, line, layout, frame.carried.clone())
        };
        if units.is_empty() {
            self.snap_units();
            self.height = layout.bounds.size.height;
            return false;
        }
        // Paragraph coordinates: a scroll or a taller block above moves the
        // page origin, and the words must move with it without a glide. Only a
        // changed word row (or a new slot) starts legs.
        let new_laid: Vec<Point<Pixels>> = units.iter().map(|u| u.at).collect();
        let same = !self.cur.is_empty()
            && self.cur.len() == units.len()
            && self
                .cur
                .iter()
                .zip(&units)
                .zip(&new_laid)
                .all(|((c, u), at)| {
                    c.range == u.range
                        && (c.laid.x - at.x).abs() <= px(0.01)
                        && (c.laid.y - at.y).abs() <= px(0.01)
                });
        if same {
            return false;
        }
        let stable_words = word_spans(&frame.stable.text);
        let run_text = text.get(frame.carried.clone()).unwrap_or("");
        let run_words = word_spans(run_text);
        let mut ids: Vec<Option<GlideWord>> = Vec::with_capacity(units.len());
        let mut spaces: Vec<bool> = Vec::with_capacity(units.len());
        for u in &units {
            let word = trim_ws(text, u.range.clone());
            spaces.push(word.is_empty());
            let id = if word.is_empty() {
                None
            } else if word.start >= frame.carried.start && word.end <= frame.carried.end {
                let off = word.start - frame.carried.start;
                word_index_at(&run_words, off).map(|i| GlideWord::Run(i as u32))
            } else {
                let stable = if frame.home {
                    frame.real_to_stable(word.start)
                } else {
                    preview_to_stable(&frame, word.start)
                };
                word_index_at(&stable_words, stable).map(|i| GlideWord::Stable(i as u32))
            };
            ids.push(id);
        }
        let mut last = None;
        for id in &mut ids {
            if id.is_some() {
                last = *id;
            } else {
                *id = last;
            }
        }
        let mut next = None;
        for id in ids.iter_mut().rev() {
            if id.is_some() {
                next = *id;
            } else {
                *id = next;
            }
        }
        // The words the new legs start from: this frame's last prepared units,
        // the landing's snapshot, or the pre-lift source.
        let mut prev: Vec<PrevWord> = Vec::new();
        if !self.cur.is_empty() {
            // Start from what the last frame painted, not from the leg's value
            // at this clock: a retarget must continue the painted ink exactly,
            // or a word painted at full ink flashes to the fade's floor. The
            // unit carries its own last `by`, so a cleared paint table (a
            // retarget after a landing) still has the places.
            for u in &self.cur {
                prev.push(PrevWord {
                    id: u.id,
                    painted: u.laid + u.by,
                    vel: u.leg.velocity(over),
                    y_old: u.y_old,
                    y_new: u.y_new,
                });
            }
        } else if !self.landing_prev.is_empty() {
            for u in &self.landing_prev {
                prev.push(PrevWord {
                    id: u.id,
                    painted: u.laid,
                    vel: Point::default(),
                    y_old: u.y_old,
                    y_new: u.y_new,
                });
            }
        } else if self.source_ready {
            let mut src_ids: Vec<Option<GlideWord>> = Vec::with_capacity(self.source.len());
            let mut src_spaces: Vec<bool> = Vec::with_capacity(self.source.len());
            for s in &self.source {
                src_spaces.push(s.word.is_empty());
                let id = if s.word.is_empty() {
                    None
                } else if self.source_is_stable {
                    // A captured cross target: document bytes are stable
                    // bytes; the source run range means nothing here.
                    word_index_at(&stable_words, s.word.start).map(|i| GlideWord::Stable(i as u32))
                } else if s.word.start >= frame.run.start && s.word.end <= frame.run.end {
                    word_index_at(&run_words, s.word.start - frame.run.start)
                        .map(|i| GlideWord::Run(i as u32))
                } else {
                    let stable = frame.real_to_stable(s.word.start);
                    word_index_at(&stable_words, stable).map(|i| GlideWord::Stable(i as u32))
                };
                src_ids.push(id);
            }
            let mut last = None;
            for id in &mut src_ids {
                if id.is_some() {
                    last = *id;
                } else {
                    *id = last;
                }
            }
            let mut next = None;
            for id in src_ids.iter_mut().rev() {
                if id.is_some() {
                    next = *id;
                } else {
                    *id = next;
                }
            }
            for (i, (s, id)) in self.source.iter().zip(src_ids).enumerate() {
                if let Some(id) = id {
                    prev.push(PrevWord {
                        id: GlideKey {
                            word: id,
                            space: src_spaces.get(i).copied().unwrap_or(false),
                        },
                        painted: s.place,
                        vel: Point::default(),
                        y_old: s.y,
                        y_new: s.y,
                    });
                }
            }
        }
        // The previous slot's glyphs, by stable word identity: a retarget
        // re-seeds each glyph from its own painted place (spec §1.5 rule 4),
        // matched by GlideKey + ordinal inside the word — never by
        // (range, unit), whose meaning changes with every slot's text and
        // unit cuts (the owner's "either" frame). Words with no previous
        // glyph (first prepare, a new unit cut) fall back to their own
        // word's painted place below.
        let prev_glyphs = std::mem::take(&mut *self.paint.glyphs.borrow_mut());
        let prev_units: &[GlideUnit] = if !self.cur.is_empty() {
            &self.cur
        } else {
            &self.landing_prev
        };
        let mut prev_painted: std::collections::HashMap<(GlideKey, usize), Point<Pixels>> =
            std::collections::HashMap::new();
        {
            let mut ordinals: std::collections::HashMap<usize, usize> =
                std::collections::HashMap::new();
            for g in &prev_glyphs {
                let Some(u) = prev_units.get(g.unit) else {
                    continue;
                };
                let ordinal = ordinals.entry(g.unit).or_insert(0);
                prev_painted.insert((u.id, *ordinal), g.laid_at + g.by);
                *ordinal += 1;
            }
        }
        let mut table = self.paint.units.borrow_mut();
        table.clear();
        let mut cur = Vec::with_capacity(units.len());
        let mut painted_words: Vec<Point<Pixels>> = Vec::with_capacity(units.len());
        let mut started = false;
        for (i, u) in units.iter().enumerate() {
            let id = GlideKey {
                word: ids[i].unwrap_or(GlideWord::Stable(u32::MAX)),
                space: spaces.get(i).copied().unwrap_or(false),
            };
            let laid = new_laid[i];
            let y = f32::from(u.at.y);
            let best = prev
                .iter()
                .filter(|p| p.id == id)
                .min_by(|a, b| {
                    let da = (a.painted.x - laid.x).abs() + (a.painted.y - laid.y).abs();
                    let db = (b.painted.x - laid.x).abs() + (b.painted.y - laid.y).abs();
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
                .copied();
            let from_source =
                self.cur.is_empty() && self.landing_prev.is_empty() && self.source_ready;
            let (from, vel, y_old, y_new) = if over.is_zero() {
                (Point::default(), Point::default(), y, y)
            } else if let Some(p) = best {
                let from = p.painted - laid;
                let (y_old, y_new) = if from_source {
                    (p.y_old, y)
                } else {
                    reflow_anim::ink_anchors(f32::from(p.painted.y), p.y_old, p.y_new, y)
                };
                (from, reflow_anim::toward(from, p.vel), y_old, y_new)
            } else {
                (Point::default(), Point::default(), y, y)
            };
            let leg = reflow_anim::Leg {
                from,
                vel,
                at: None,
            };
            if !over.is_zero() && leg.carries() {
                started = true;
            }
            let by = leg.value(over);
            painted_words.push(laid + by);
            table.push(UnitShift {
                range: u.range.clone(),
                by,
                opacity: motion::ink_fade(y + f32::from(by.y), y_old, y_new, f32::from(lh)),
            });
            cur.push(GlideUnit {
                id,
                range: u.range.clone(),
                laid,
                by,
                y,
                leg,
                y_old,
                y_new,
            });
        }
        // Stream glyphs for this slot: seeded from each glyph's own previous
        // painted place by stable identity (above), else from its word's
        // painted place; targets are this layout's laid places. Ineligible
        // paragraphs (RTL, caps, hard breaks, Off) build nothing and the
        // word table paints. The `same` early-return above keeps a repeated
        // prepare at unchanged places from rebuilding any of this.
        {
            let width = f32::from(layout.bounds.size.width);
            let ordinals = RefCell::new(vec![0usize; units.len()]);
            let from_of = |unit: usize, dx: Pixels, _: &Range<usize>| {
                let ordinal = ordinals.borrow_mut().get_mut(unit).map_or(0, |n| {
                    let c = *n;
                    *n += 1;
                    c
                });
                let id = GlideKey {
                    word: ids
                        .get(unit)
                        .copied()
                        .flatten()
                        .unwrap_or(GlideWord::Stable(u32::MAX)),
                    space: spaces.get(unit).copied().unwrap_or(false),
                };
                if let Some(p) = prev_painted.get(&(id, ordinal)) {
                    return *p;
                }
                painted_words.get(unit).copied().unwrap_or_default() + point(dx, px(0.))
            };
            let to_of = |unit: usize, dx: Pixels, _: &Range<usize>| {
                new_laid.get(unit).copied().unwrap_or_default() + point(dx, px(0.))
            };
            let word_from_of = |unit: usize| painted_words.get(unit).copied().unwrap_or_default();
            let mut glyphs = reflow_anim::build_flow_glyphs(
                text,
                line,
                &units,
                width,
                width,
                &word_from_of,
                &from_of,
                &to_of,
            );
            reflow_anim::expand_flow(&mut glyphs, &table, f32::from(lh));
            *self.paint.glyphs.borrow_mut() = glyphs;
        }
        // A new slot or look: the rows after the block start at the place the
        // last layout's height put them, and glide to this layout's height.
        let new_height = layout.bounds.size.height;
        let current = f32::from(self.shift.value(over).y);
        // An uncaptured glide (its block was never laid out before the slot)
        // starts no height leg: there is no earlier height to glide from.
        let prev_height = if self.height == px(0.) && !self.source_ready && self.cur.is_empty() {
            new_height
        } else {
            self.height
        };
        let shift_from = current + f32::from(prev_height) - f32::from(new_height);
        if shift_from.abs() > 0.01 {
            let from = point(px(0.), px(shift_from));
            self.shift = reflow_anim::Leg {
                from,
                vel: reflow_anim::toward(from, self.shift.velocity(over)),
                at: None,
            };
        } else {
            self.shift = reflow_anim::Leg::default();
        }
        self.height = new_height;
        self.cur = cur;
        #[cfg(test)]
        if started {
            self.requests.set(self.requests.get() + 1);
        }
        started
    }

    /// Paint the plain layout: Off, a paragraph over the unit cap, or a text
    /// the glide cannot map.
    fn snap_units(&mut self) {
        self.paint.units.borrow_mut().clear();
        self.paint.glyphs.borrow_mut().clear();
        self.cur.clear();
        self.landing_prev.clear();
        self.shift = reflow_anim::Leg::default();
        self.glide_active = false;
        self.landing_since = None;
    }

    /// Step the legs and write their offsets and ink into the paint table.
    fn frame(&mut self) -> bool {
        let over = self.over;
        if over.is_zero() {
            // Nothing prepared yet (the tick runs before the first
            // prepaint): snapping here would kill a captured glide that
            // simply has not painted. Only an Off glide with live legs
            // snaps plain.
            if self.cur.is_empty() && self.landing_prev.is_empty() && !self.shift.carries() {
                return false;
            }
            self.snap_units();
            return false;
        }
        if self.landing && self.cur.is_empty() {
            if self.landing_prev.is_empty() || self.landing_overdue() {
                self.snap_units();
                self.landing = false;
                return false;
            }
            return true;
        }
        let now = crate::clock::now();
        let mut moving = false;
        {
            let mut table = self.paint.units.borrow_mut();
            for (i, u) in self.cur.iter_mut().enumerate() {
                if !u.leg.carries() {
                    continue;
                }
                if u.leg.at.is_none() {
                    u.leg.at = Some(now);
                    moving = true;
                } else if !u.leg.landed(over) {
                    moving = true;
                }
                let by = u.leg.value(over);
                if let Some(s) = table.get_mut(i) {
                    s.by = by;
                    s.opacity = motion::ink_fade(
                        u.y + f32::from(by.y),
                        u.y_old,
                        u.y_new,
                        f32::from(self.line_height),
                    );
                    // The one writer of this unit's last painted offset: the
                    // same number just written into the table.
                    u.by = by;
                }
            }
        }
        if !self.paint.glyphs.borrow().is_empty() {
            let words = self.paint.units.borrow();
            let mut glyphs = self.paint.glyphs.borrow_mut();
            reflow_anim::expand_flow(&mut glyphs, &words, f32::from(self.line_height));
        }
        if self.shift.carries() {
            if self.shift.at.is_none() {
                self.shift.at = Some(now);
                moving = true;
            } else if !self.shift.landed(over) {
                moving = true;
            }
        }
        if !moving {
            // Landed: paint the plain layout at the target, and keep the
            // prepared words only as the next retarget's start places.
            self.paint.units.borrow_mut().clear();
            self.paint.glyphs.borrow_mut().clear();
            // Landed: every word paints at its own place, so the next
            // retarget starts at `laid`, not at a stale offset.
            for u in &mut self.cur {
                u.by = Point::default();
            }
            self.shift = reflow_anim::Leg::default();
        }
        moving
    }
}

/// The glide home after a held drag ends: the same per-word table on the
/// block's normal text element. Cleared when every leg lands.
pub(super) struct TextLanding {
    pub(super) block: BlockId,
    pub(super) glide: Rc<RefCell<PreviewGlide>>,
}

fn preview_glide_new(block: BlockId) -> PreviewGlide {
    PreviewGlide {
        paint: Rc::new(ReflowPaint {
            block,
            units: Rc::new(RefCell::new(Vec::new())),
            glyphs: Rc::new(RefCell::new(Vec::new())),
        }),
        frame: None,
        cur: Vec::new(),
        landing_prev: Vec::new(),
        source: Vec::new(),
        source_ready: false,
        shift: reflow_anim::Leg::default(),
        height: px(0.),
        base_height: px(0.),
        source_is_stable: false,
        glide_active: false,
        over: Duration::ZERO,
        line_height: px(0.),
        landing: false,
        landing_since: None,
        #[cfg(test)]
        requests: std::cell::Cell::new(0),
    }
}

pub(super) struct TextDrag {
    pub source: Selection,
    /// The paragraphs the run was picked from, in full ink at the lift: they keep it
    /// while the run is held ([`Editor::held_ink`]).
    lit: Vec<BlockId>,
    /// The pinnable motion clock's start for this drag (the press): its deadline runs on that
    /// clock, not on real time.
    started: Instant,
    /// The page's text width when the run was armed. The speculative tables are valid only
    /// for that wrap; a width change drops them so stale per-unit deltas never paint the new one.
    pub(super) layout_width: f32,
    pub press: Point<Pixels>,
    /// The press in the paragraph's coordinates: the home slop compares the
    /// pointer here, so a scroll under an unmoved pointer is not home.
    pub press_para: Point<Pixels>,
    /// The page's scroll at the press: with `press`, the place in the page a
    /// pointer comes back to when the held picture is read.
    press_scroll: Pixels,
    pub at: Point<Pixels>,
    pub phase: Phase,
    /// The last valid insertion point under the pointer.
    pub target: Option<Pos>,
    /// The single frame read by paint, overlay and drop while moving.
    frame: Option<DragFrame>,
    /// The same-block preview (the drop's own paragraph). While it is set the
    /// old `frame`/`reflow` path is not painted for this block.
    pub(super) preview: Option<PreviewFrame>,
    /// Per-block held glides (paint only), keyed by block. Bounded by the
    /// held frames: at most one entry per block in `preview`/`cross.frames`,
    /// each capped by `MAX_UNITS` in `prepare` with a per-block snap past it.
    pub(super) preview_glides: Vec<(BlockId, Rc<RefCell<PreviewGlide>>)>,
    /// Pointer minus the run's top-left at the lift (window coordinates).
    pub grab: Point<Pixels>,
    /// Horizontal distance from the grabbed word's left edge to the press:
    /// the overlay keeps that point under the pointer (QA 75 N41).
    grab_in_word: Pixels,
    /// The live reflow of the run's paragraph while it is Moving or returning.
    reflow: Option<Reflow>,
    /// The gap opened in the block under the pointer when the run is not
    /// carried by its own glyphs (another block, or a multi-block run).
    gap_reflow: Option<GapReflow>,
    /// The previous target's gap, closing while the pointer moves on.
    closing_gap: Option<GapReflow>,
    /// The plain-text carried run for the cross-block / multi-block path.
    carried: Option<Carried>,
    /// Which word of the run was under the finger at the lift.
    pub grab_word: usize,
    /// Counts would-be layouts: one per slot change, never per pointer move.
    pub shape_calls: u32,
    /// The run's own glyphs carry it (same block); false uses `carried`.
    inline: bool,
    /// A target that cannot host a speculative gap uses the plain-text path.
    plain: bool,
    /// One bounded wake at the spring deadline; dropped with the drag.
    snap_task: Option<Task<()>>,
    /// The deadline (as the pinnable motion clock's remaining time) and epoch of the one
    /// settling task for this drag: a frozen clock past it snaps at once.
    snap_after: Option<Duration>,
    snap_epoch: u64,
    /// One repaint is due after the deadline snaps mid-flight springs.
    needs_frame: bool,
    /// Test-visible count of the repaints the deadline forced.
    forced_frames: u32,
    /// The look the tables and the frame were built from (`themes::generation`).
    look_generation: u64,
    /// A look changed under the held drag; rebuild after the frame that shapes
    /// the new look, so the rebuild reads the fresh line layouts.
    look_refresh_pending: bool,
    /// The stable layout and page scroll under the unmoved pointer; a change
    /// means the slot's legend moved and the preview must re-read once settled.
    look_layout: Option<(usize, u32, u32, u32)>,
    /// The text layout (its row storage) the preview's slot was last read on:
    /// a look re-read waits until the new layout has stopped replacing it.
    /// The layout key the shown slot was last read on.
    look_read: Option<(usize, u32, u32, u32)>,
    /// A width change dropped the tables inside the frame; rebuild at the start
    /// of the next frame from its fresh layout.
    layout_refresh_pending: bool,
    /// The window size the tables were built for.
    window_size: Size<Pixels>,
    /// A resize is due its post-layout frame before the rebuild.
    size_refresh_pending: bool,
    /// The cross-paragraph held frames and their floating copy.
    pub(super) cross: Option<CrossDrag>,
    /// The note without the run, as laid out: what the pointer is read in.
    rows: Closed,
    /// The soft keyboard was dismissed for this drag (once, past the home slop). Outside
    /// every glide/paint table: a per-block reset must never re-arm or lose it.
    kbd_hidden: bool,
    /// `core.generation` when the drag was armed: a drop onto a document that
    /// changed since (a key, undo or sync while the button is down) cancels
    /// instead of committing frames built from the old text (A02-01).
    doc_generation: u64,
    /// The [`drop_points`] of each paragraph the drag has aimed at, so a pointer move never
    /// cuts the same text into words again.
    points: RefCell<Vec<(RichText, Rc<[usize]>)>>,
}

impl TextDrag {
    fn new(source: Selection, press: Point<Pixels>, press_para: Point<Pixels>) -> Self {
        TextDrag {
            source,
            lit: Vec::new(),
            started: motion::now(),
            layout_width: 0.,
            press,
            press_para,
            press_scroll: px(0.),
            at: press,
            phase: Phase::Armed,
            target: None,
            grab: Point::default(),
            reflow: None,
            frame: None,
            preview: None,
            preview_glides: Vec::new(),
            gap_reflow: None,
            closing_gap: None,
            carried: None,
            grab_in_word: px(0.),
            grab_word: 0,
            shape_calls: 0,
            inline: false,
            plain: false,
            snap_task: None,
            snap_after: None,
            snap_epoch: 0,
            needs_frame: false,
            forced_frames: 0,
            look_generation: crate::themes::generation(),
            look_refresh_pending: false,
            look_layout: None,
            look_read: None,
            layout_refresh_pending: false,
            window_size: Size::default(),
            size_refresh_pending: false,
            kbd_hidden: false,
            doc_generation: 0,
            cross: None,
            rows: Closed::default(),
            points: RefCell::default(),
        }
    }

    /// Where the run can be dropped in `t`, worked out once per paragraph.
    fn drop_points(&self, t: &RichText) -> Rc<[usize]> {
        let mut seen = self.points.borrow_mut();
        if let Some((_, points)) = seen.iter().find(|(text, _)| text == t) {
            return points.clone();
        }
        let points: Rc<[usize]> = drop_points(t).into();
        seen.push((t.clone(), points.clone()));
        points
    }

    /// The held glide of `block`, when this drag paints it.
    fn glide_for(&self, block: BlockId) -> Option<&Rc<RefCell<PreviewGlide>>> {
        self.preview_glides
            .iter()
            .find(|(b, _)| *b == block)
            .map(|(_, g)| g)
    }

    /// The held glide of `block`, created uncaptured when absent.
    fn glide_entry(&mut self, block: BlockId) -> &Rc<RefCell<PreviewGlide>> {
        if let Some(i) = self.preview_glides.iter().position(|(b, _)| *b == block) {
            &self.preview_glides[i].1
        } else {
            self.preview_glides
                .push((block, Rc::new(RefCell::new(PreviewGlide::new(block)))));
            &self.preview_glides[self.preview_glides.len() - 1].1
        }
    }

    /// The held frames with their glides, for the drop/cancel landings:
    /// the same-block preview's one frame, else every cross frame's.
    pub(super) fn held_landings(&self) -> Vec<(PreviewFrame, Rc<RefCell<PreviewGlide>>)> {
        if let Some(p) = &self.preview {
            return self
                .glide_for(p.block)
                .cloned()
                .map(|g| vec![(p.clone(), g)])
                .unwrap_or_default();
        }
        self.cross.as_ref().map_or_else(Vec::new, |c| {
            c.frames
                .iter()
                .filter_map(|f| self.glide_for(f.block).cloned().map(|g| (f.clone(), g)))
                .collect()
        })
    }

    /// Hands the held glide of `old` to `new`, which takes its place on screen.
    fn rename_glide(&mut self, old: BlockId, new: BlockId) {
        if old == new || self.glide_for(new).is_some() {
            return;
        }
        if let Some((block, g)) = self.preview_glides.iter_mut().find(|(b, _)| *b == old) {
            *block = new;
            let mut g = g.borrow_mut();
            g.paint = Rc::new(ReflowPaint {
                block: new,
                units: g.paint.units.clone(),
                glyphs: g.paint.glyphs.clone(),
            });
        }
    }

    /// Forget the glides of blocks a slot change no longer holds, snapped
    /// plain first so no stale table paints on their document text.
    fn drop_glides_except(&mut self, keep: &[BlockId]) {
        let mut i = 0;
        while i < self.preview_glides.len() {
            if keep.contains(&self.preview_glides[i].0) {
                i += 1;
            } else {
                let (_, g) = self.preview_glides.remove(i);
                g.borrow_mut().clear_plain();
            }
        }
    }
}

/// The speculative layout of one paragraph during a drag: its units, the
/// source-closed base, the current target (the base plus the gap), and the
/// per-unit offsets between the old layout and the target. Layout only; the
/// document is not edited.
struct Reflow {
    block: BlockId,
    units: Vec<text_reflow::Unit>,
    base: Vec<text_reflow::Unit>,
    /// The text the slot is picked in: the run already removed.
    base_text: String,
    run: Range<usize>,
    /// The insertion index in `units` the gap is currently at.
    insert: usize,
    /// The byte offset the run came from, for a gapless return.
    source_byte: usize,
    /// The byte end of the run in the original text.
    source_end: usize,
    from: Vec<Point<Pixels>>,
    vel: Vec<Point<Pixels>>,
    to: Vec<Point<Pixels>>,
    delay: Vec<f32>,
    opacity: Vec<f32>,
    paint: Rc<ReflowPaint>,
    origin: Point<Pixels>,
    line_height: Pixels,
    width: Pixels,
    old_rows: u16,
    base_rows: u16,
    target_rows: u16,
    /// The gap's slots per row, paragraph coordinates.
    gap: Vec<Bounds<Pixels>>,
    /// The rows after the paragraph are drawn moved by this many pixels.
    shift: f32,
    shift_vel: f32,
    shift_to: f32,
    /// The pinnable motion clock's start for this slot: tests freeze it, so a step and the
    /// 450 ms deadline do not depend on how long the machine took between frames.
    started: Instant,
    /// This slot's motion age at the last step, for the frame's delta.
    age: Duration,
    settled: bool,
}

impl Reflow {
    /// Build the speculative layout from the block's last shaped line. None
    /// for a paragraph with a hard break, an inline object, another block's
    /// run, or a unit set that cannot be laid out.
    fn start(ed: &Editor, block: BlockId, source: Selection, _at: Point<Pixels>) -> Option<Self> {
        let (text, line, bounds, lh) = {
            let cache = ed.cache.borrow();
            let l = cache.get(&block)?;
            if l.lines.len() != 1 {
                return None;
            }
            (
                ed.core.text_of(block)?.text.clone(),
                l.lines[0].1.clone(),
                l.bounds,
                l.line_height,
            )
        };
        if text.contains('\n') || text.contains('\u{fffc}') {
            return None;
        }
        let (a, b) = if source.anchor.offset <= source.head.offset {
            (source.anchor.offset, source.head.offset)
        } else {
            (source.head.offset, source.anchor.offset)
        };
        let width = bounds.size.width;
        let mut units = text_reflow::units(&text, &line.unwrapped_layout, a..b);
        if units.is_empty() {
            return None;
        }
        let old_rows = text_reflow::place(&mut units, width, lh) as u16;
        let run = text_reflow::run(&units, a..b);
        if run.is_empty() {
            return None;
        }
        let mut base = units.clone();
        base.drain(run.clone());
        let base_rows = text_reflow::place(&mut base, width, lh) as u16;
        let source_byte = units[run.start].range.start;
        let hidden = text_reflow::hidden(&units, run.clone());
        let source_end = hidden.end;
        let base_text = format!("{}{}", &text[..source_byte], &text[source_end..]);
        let source_insert = text_reflow::insertion(&units, source_byte);
        let paint = Rc::new(ReflowPaint {
            block,
            units: Rc::new(RefCell::new(
                units
                    .iter()
                    .map(|u| UnitShift {
                        range: u.range.clone(),
                        by: Point::default(),
                        opacity: 1.,
                    })
                    .collect(),
            )),
            glyphs: Rc::new(RefCell::new(Vec::new())),
        });
        *paint.glyphs.borrow_mut() = reflow_anim::build_flow_glyphs(
            &text,
            &line.unwrapped_layout,
            &units,
            f32::from(width),
            f32::from(width),
            &|u| units.get(u).map_or(Point::default(), |x| x.at),
            &|u, dx, _| units.get(u).map_or(Point::default(), |x| x.at) + point(dx, px(0.)),
            &|u, dx, _| units.get(u).map_or(Point::default(), |x| x.at) + point(dx, px(0.)),
        );
        let n = units.len();
        let mut r = Reflow {
            block,
            units,
            base_text,
            base,
            run,
            insert: source_insert,
            source_byte,
            source_end,
            from: vec![Point::default(); n],
            vel: vec![Point::default(); n],
            to: vec![Point::default(); n],
            delay: vec![0.; n],
            opacity: vec![1.; n],
            paint,
            origin: bounds.origin,
            line_height: lh,
            width,
            old_rows,
            base_rows,
            target_rows: base_rows,
            gap: vec![],
            shift: 0.,
            shift_vel: 0.,
            shift_to: 0.,
            started: motion::now(),
            age: Duration::ZERO,
            settled: false,
        };
        r.retarget(None, None);
        Some(r)
    }

    fn run_unit(&self, i: usize) -> bool {
        self.run.contains(&i)
    }

    /// The one word-edge slot under the pointer, from the stable base layout.
    /// The carried run and the gap cannot feed their own positions back into it.
    fn slot_at(&self, local: Point<Pixels>) -> Option<usize> {
        text_reflow::word_edge_slot(
            &self.base,
            &self.base_text,
            self.line_height,
            local.x,
            local.y,
        )
    }

    /// A slot's byte offset in the source-closed text names a word edge in the
    /// original text. Past the removed run the offset shifts by its length;
    /// `Core::move_range` maps a past-the-run target through the deletion too.
    fn original_offset(&self, base_offset: usize) -> usize {
        if base_offset <= self.source_byte {
            base_offset
        } else {
            base_offset + self.source_end - self.source_byte
        }
    }

    /// Redirect every non-run unit from where it is now to its place in
    /// `target`, or back to the source-closed base. The lifted run is hidden;
    /// the overlay is its only anchor. One set of springs, nothing queues.
    fn retarget(&mut self, target: Option<usize>, _at: Option<Point<Pixels>>) {
        let t = if let Some(insert) = target {
            self.insert = insert.min(self.base.len());
            let mut t = text_reflow::target(&self.units, self.run.clone(), self.insert);
            self.target_rows = text_reflow::place(&mut t, self.width, self.line_height) as u16;
            self.gap = self.gap_rects(&t);
            t
        } else {
            self.insert = text_reflow::insertion(&self.units, self.source_byte);
            self.target_rows = self.base_rows;
            self.gap.clear();
            self.base.clone()
        };
        for i in 0..self.units.len() {
            let to = if self.run_unit(i) {
                Point::default()
            } else {
                t.iter()
                    .find(|u| u.range == self.units[i].range)
                    .map_or(Point::default(), |u| u.at - self.units[i].at)
            };
            self.to[i] = to;
            let dist = if self.run_unit(i) {
                0.
            } else {
                (i as f32 - self.insert as f32).abs()
            };
            self.delay[i] = (dist * 0.004).min(0.060);
            self.opacity[i] = if self.run_unit(i) { 0. } else { 1. };
        }
        flow_retarget(&self.paint, &self.units, &self.from, &self.to);
        self.shift_to =
            (f32::from(self.target_rows) - f32::from(self.old_rows)) * f32::from(self.line_height);
        self.started = motion::now();
        self.age = Duration::ZERO;
        if motion::level() == motion::Level::Off {
            self.snap();
        } else {
            self.settled = false;
        }
    }

    /// The gap slots of the run in `target`: one per row it covers.
    fn gap_rects(&self, target: &[text_reflow::Unit]) -> Vec<Bounds<Pixels>> {
        let mut rows: Vec<(u16, f32, f32)> = Vec::new();
        for u in target {
            let in_run = self.units[self.run.clone()]
                .iter()
                .any(|r| r.range == u.range);
            if !in_run {
                continue;
            }
            let x = f32::from(u.at.x);
            let w = f32::from(u.width);
            match rows.iter_mut().find(|(r, _, _)| *r == u.row) {
                Some((_, lo, hi)) => {
                    *lo = lo.min(x);
                    *hi = hi.max(x + w);
                }
                None => rows.push((u.row, x, x + w)),
            }
        }
        rows.into_iter()
            .map(|(row, lo, hi)| {
                Bounds::new(
                    point(px(lo), px(row as f32 * f32::from(self.line_height) + 2.)),
                    size(px(hi - lo), self.line_height - px(4.)),
                )
            })
            .collect()
    }

    /// Put every unit at its target now, for reduced motion and the final
    /// frame. No bounce, no fade.
    fn snap(&mut self) {
        for i in 0..self.units.len() {
            self.from[i] = self.to[i];
            self.vel[i] = Point::default();
            self.opacity[i] = if self.run_unit(i) { 0. } else { 1. };
        }
        self.shift = self.shift_to;
        self.shift_vel = 0.;
        self.settled = true;
        let mut paint = self.paint.units.borrow_mut();
        for (i, s) in paint.iter_mut().enumerate() {
            s.by = self.from[i];
            s.opacity = if self.run_unit(i) { 0. } else { 1. };
        }
        drop(paint);
        flow_expand(&self.paint, f32::from(self.line_height));
    }

    /// Step the springs and write the eased offsets into the paint table.
    fn frame(&mut self) -> bool {
        if self.settled {
            return false;
        }
        if motion::level() == motion::Level::Off {
            self.snap();
            return false;
        }
        let age = motion::since(self.started);
        if age >= Duration::from_millis(450) {
            self.snap();
            return false;
        }
        let dt = age.saturating_sub(self.age).as_secs_f32().min(0.04);
        self.age = age;
        let (
            from,
            vel,
            to,
            delay,
            opacity,
            paint,
            run,
            line_height,
            shift,
            shift_vel,
            shift_to,
            settled,
        ) = (
            &mut self.from,
            &mut self.vel,
            &self.to,
            &mut self.delay,
            &mut self.opacity,
            &self.paint,
            &self.run,
            self.line_height,
            &mut self.shift,
            &mut self.shift_vel,
            self.shift_to,
            &mut self.settled,
        );
        let mut shifts = paint.units.borrow_mut();
        let mut moving = step_springs(
            from,
            vel,
            to,
            delay,
            opacity,
            &self.units,
            &mut shifts,
            dt,
            line_height,
            Some(run),
        );
        moving |= step_shift(shift, shift_vel, shift_to, dt);
        drop(shifts);
        flow_expand(paint, f32::from(line_height));
        *settled = !moving;
        moving
    }
}

/// A target block's speculative gap: the block's own units, a synthetic
/// gap of the carried width at the pointer's slot, and per-unit springs.
/// The carried text is a separate plain-text overlay; this struct only opens
/// the hole and moves the block's words.
struct GapReflow {
    block: BlockId,
    text: String,
    units: Vec<text_reflow::Unit>,
    gap_rows: Vec<Pixels>,
    from: Vec<Point<Pixels>>,
    vel: Vec<Point<Pixels>>,
    to: Vec<Point<Pixels>>,
    delay: Vec<f32>,
    opacity: Vec<f32>,
    paint: Rc<ReflowPaint>,
    origin: Point<Pixels>,
    line_height: Pixels,
    glyph_dy: Pixels,
    width: Pixels,
    old_rows: u16,
    target_rows: u16,
    gap: Vec<Bounds<Pixels>>,
    insert: usize,
    shift: f32,
    shift_vel: f32,
    shift_to: f32,
    /// The pinnable motion clock's start for this slot: tests freeze it, so a step and the
    /// 450 ms deadline do not depend on how long the machine took between frames.
    started: Instant,
    /// This slot's motion age at the last step, for the frame's delta.
    age: Duration,
    settled: bool,
}

impl GapReflow {
    fn start(ed: &Editor, block: BlockId, gap_rows: Vec<Pixels>) -> Option<Self> {
        let (text, units, bounds, lh, glyph_dy, glyphs) = {
            let cache = ed.cache.borrow();
            let l = cache.get(&block)?;
            if l.lines.len() != 1 {
                return None;
            }
            let text = ed.core.text_of(block)?.text.clone();
            let line = &l.lines[0].1.unwrapped_layout;
            let units = text_reflow::units_painted(&text, line, l, 0..0);
            let glyphs = reflow_anim::build_flow_glyphs(
                &text,
                line,
                &units,
                f32::from(l.bounds.size.width),
                f32::from(l.bounds.size.width),
                &|u| units.get(u).map_or(Point::default(), |x| x.at),
                &|u, dx, _| units.get(u).map_or(Point::default(), |x| x.at) + point(dx, px(0.)),
                &|u, dx, _| units.get(u).map_or(Point::default(), |x| x.at) + point(dx, px(0.)),
            );
            let base = (l.line_height - line.ascent - line.descent) / 2. + line.ascent;
            (text, units, l.bounds, l.line_height, base, glyphs)
        };
        if text.contains('\n') || text.contains('\u{fffc}') {
            return None;
        }
        let width = bounds.size.width;
        if units.is_empty() {
            return None;
        }
        let old_rows = units.iter().map(|u| u.row).max().map_or(1, |r| r + 1);
        let paint = Rc::new(ReflowPaint {
            block,
            units: Rc::new(RefCell::new(
                units
                    .iter()
                    .map(|u| UnitShift {
                        range: u.range.clone(),
                        by: Point::default(),
                        opacity: 1.,
                    })
                    .collect(),
            )),
            glyphs: Rc::new(RefCell::new(Vec::new())),
        });
        *paint.glyphs.borrow_mut() = glyphs;
        let n = units.len();
        let mut g = GapReflow {
            block,
            text,
            units,
            gap_rows: if gap_rows.is_empty() {
                vec![px(48.)]
            } else {
                gap_rows
            },
            from: vec![Point::default(); n],
            vel: vec![Point::default(); n],
            to: vec![Point::default(); n],
            delay: vec![0.; n],
            opacity: vec![1.; n],
            paint,
            origin: bounds.origin,
            glyph_dy,
            line_height: lh,
            width,
            old_rows,
            target_rows: old_rows,
            gap: vec![],
            insert: 0,
            shift: 0.,
            shift_vel: 0.,
            shift_to: 0.,
            started: motion::now(),
            age: Duration::ZERO,
            settled: true,
        };
        g.retarget(0);
        Some(g)
    }

    fn slot_at(&self, local: Point<Pixels>) -> Option<usize> {
        text_reflow::word_edge_slot(&self.units, &self.text, self.line_height, local.x, local.y)
    }

    fn retarget(&mut self, insert: usize) {
        if insert == self.insert && !self.gap.is_empty() {
            return;
        }
        self.insert = insert.min(self.units.len());
        let t = text_reflow::place_gap(
            &self.units,
            self.insert,
            &self.gap_rows,
            self.width,
            self.line_height,
        );
        self.target_rows = t.iter().map(|u| u.row).max().map_or(1, |r| r + 1);
        self.gap = t
            .iter()
            .filter(|u| u.range.start == usize::MAX)
            .map(|u| {
                Bounds::new(
                    point(u.at.x, u.at.y),
                    size(u.width, (self.line_height - self.glyph_dy).max(px(1.))),
                )
            })
            .collect();
        for i in 0..self.units.len() {
            let u = &self.units[i];
            let to = t
                .iter()
                .find(|t| t.range == u.range)
                .map_or(Point::default(), |t| t.at - u.at);
            self.to[i] = to;
            let dist = (i as f32 - self.insert as f32).abs();
            self.delay[i] = (dist * 0.004).min(0.060);
            self.opacity[i] = 1.;
        }
        flow_retarget(&self.paint, &self.units, &self.from, &self.to);
        self.shift_to =
            (f32::from(self.target_rows) - f32::from(self.old_rows)) * f32::from(self.line_height);
        self.started = motion::now();
        self.age = Duration::ZERO;
        if motion::level() == motion::Level::Off {
            self.snap();
        } else {
            self.settled = false;
        }
    }

    /// Animate the gap closed while the pointer is off any text block.
    fn close(&mut self) {
        if self.gap.is_empty() && self.to.iter().all(|p| *p == Point::default()) {
            return;
        }
        self.gap.clear();
        self.insert = 0;
        self.target_rows = self.old_rows;
        for i in 0..self.units.len() {
            self.to[i] = Point::default();
        }
        flow_retarget(&self.paint, &self.units, &self.from, &self.to);
        self.shift_to = 0.;
        self.started = motion::now();
        self.age = Duration::ZERO;
        if motion::level() == motion::Level::Off {
            self.snap();
        } else {
            self.settled = false;
        }
    }

    fn snap(&mut self) {
        for i in 0..self.units.len() {
            self.from[i] = self.to[i];
            self.vel[i] = Point::default();
            self.opacity[i] = 1.;
        }
        self.shift = self.shift_to;
        self.shift_vel = 0.;
        self.settled = true;
        let mut paint = self.paint.units.borrow_mut();
        for (i, s) in paint.iter_mut().enumerate() {
            s.by = self.from[i];
            s.opacity = 1.;
        }
        drop(paint);
        flow_expand(&self.paint, f32::from(self.line_height));
    }

    fn frame(&mut self) -> bool {
        if self.settled {
            return false;
        }
        if motion::level() == motion::Level::Off {
            self.snap();
            return false;
        }
        let age = motion::since(self.started);
        if age >= Duration::from_millis(450) {
            self.snap();
            return false;
        }
        let dt = age.saturating_sub(self.age).as_secs_f32().min(0.04);
        self.age = age;
        let (
            from,
            vel,
            to,
            delay,
            opacity,
            paint,
            line_height,
            shift,
            shift_vel,
            shift_to,
            settled,
        ) = (
            &mut self.from,
            &mut self.vel,
            &self.to,
            &mut self.delay,
            &mut self.opacity,
            &self.paint,
            self.line_height,
            &mut self.shift,
            &mut self.shift_vel,
            self.shift_to,
            &mut self.settled,
        );
        let mut shifts = paint.units.borrow_mut();
        let mut moving = step_springs(
            from,
            vel,
            to,
            delay,
            opacity,
            &self.units,
            &mut shifts,
            dt,
            line_height,
            None,
        );
        moving |= step_shift(shift, shift_vel, shift_to, dt);
        drop(shifts);
        flow_expand(paint, f32::from(line_height));
        *settled = !moving;
        moving
    }
}

/// The plain-text fallback has no gap preview, but its drop still lands on a
/// word edge rather than splitting the word under the pointer.
fn nearest_word_edge(text: &str, at: usize) -> usize {
    if !text.is_char_boundary(at) {
        return at;
    }
    let before = text[..at]
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, _)| i + 1);
    let after = text[at..]
        .char_indices()
        .find(|(_, c)| c.is_whitespace())
        .map_or(text.len(), |(i, _)| at + i);
    if at - before <= after - at {
        before
    } else {
        after
    }
}

const SPRING_K: f32 = 260.;

/// Point the speculative tables' stream glyphs at a spring retarget: each
/// cluster starts where its word's spring currently paints it and ends where
/// the spring is heading, laid at its word's base place. Static data only;
/// `flow_expand` rewrites the offsets after every spring write. An empty
/// table (ineligible at build) stays empty: the word table paints.
fn flow_retarget(
    paint: &ReflowPaint,
    units: &[text_reflow::Unit],
    from: &[Point<Pixels>],
    to: &[Point<Pixels>],
) {
    let mut glyphs = paint.glyphs.borrow_mut();
    for g in glyphs.iter_mut() {
        if let (Some(u), Some(f), Some(t)) = (units.get(g.unit), from.get(g.unit), to.get(g.unit)) {
            g.from_at = u.at + *f + point(g.dx, px(0.));
            g.from_word = u.at + *f;
            g.to_at = u.at + *t + point(g.dx, px(0.));
            g.laid_at = u.at + point(g.dx, px(0.));
            g.by = g.from_at - g.laid_at;
        }
    }
}

/// Expand the speculative tables' stream glyphs from the word table just
/// written. Hidden run units hide their glyphs through the word ink.
fn flow_expand(paint: &ReflowPaint, lh: f32) {
    if paint.glyphs.borrow().is_empty() {
        return;
    }
    let words = paint.units.borrow();
    let mut glyphs = paint.glyphs.borrow_mut();
    reflow_anim::expand_flow(&mut glyphs, &words, lh);
}

/// One spring step shared by the source-closed layout and the target gap.
/// The paint table is output only: nothing here feeds a hit test.
#[allow(clippy::too_many_arguments)]
fn step_springs(
    from: &mut [Point<Pixels>],
    vel: &mut [Point<Pixels>],
    to: &[Point<Pixels>],
    delay: &mut [f32],
    opacity: &mut [f32],
    base: &[text_reflow::Unit],
    shifts: &mut [UnitShift],
    dt: f32,
    lh: Pixels,
    hidden_run: Option<&Range<usize>>,
) -> bool {
    let damping = 2. * 0.70 * SPRING_K.sqrt();
    let mut moving = false;
    for i in 0..from.len() {
        if delay[i] > 0. {
            delay[i] -= dt;
            moving = true;
        } else {
            let ax = -SPRING_K * (f32::from(from[i].x) - f32::from(to[i].x))
                - damping * f32::from(vel[i].x);
            let ay = -SPRING_K * (f32::from(from[i].y) - f32::from(to[i].y))
                - damping * f32::from(vel[i].y);
            vel[i].x += px(ax * dt);
            vel[i].y += px(ay * dt);
            from[i].x += vel[i].x * dt;
            from[i].y += vel[i].y * dt;
            let near = (f32::from(from[i].x) - f32::from(to[i].x)).abs() < 0.06
                && (f32::from(from[i].y) - f32::from(to[i].y)).abs() < 0.06
                && f32::from(vel[i].x).abs() < 0.08
                && f32::from(vel[i].y).abs() < 0.08;
            if near {
                from[i] = to[i];
                vel[i] = Point::default();
            } else {
                moving = true;
            }
        }
        opacity[i] = if hidden_run.is_some_and(|r| r.contains(&i)) {
            0.
        } else {
            // The same fade as a re-wrap: full on the word's old or new row, at most 0.05 away
            // from both. A word that keeps its row is full for the whole glide.
            let base_y = base.get(i).map_or(px(0.), |u| u.at.y);
            let y = f32::from(base_y) + f32::from(from[i].y);
            motion::ink_fade(
                y,
                f32::from(base_y),
                f32::from(base_y + to[i].y),
                f32::from(lh),
            )
        };
        if let Some(s) = shifts.get_mut(i) {
            s.by = from[i];
            s.opacity = opacity[i];
        }
    }
    moving
}

fn step_shift(at: &mut f32, vel: &mut f32, to: f32, dt: f32) -> bool {
    let damping = 2. * 0.70 * SPRING_K.sqrt();
    let ax = -SPRING_K * (*at - to) - damping * *vel;
    *vel += ax * dt;
    *at += *vel * dt;
    if (*at - to).abs() < 0.06 && vel.abs() < 0.08 {
        *at = to;
        *vel = 0.;
        false
    } else {
        true
    }
}

/// The face a moved run takes in the target block: headings are the one case
/// that restyles body text; lists and quotes keep the body face.
fn carry_font(kind: Option<&BlockKind>) -> Font {
    let (family, weight) = match kind {
        Some(BlockKind::Heading { level, .. }) => (
            crate::editor_theme::heading_font(*level).into(),
            crate::editor_theme::heading_weight(*level),
        ),
        _ => (
            crate::editor_theme::body_font().into(),
            crate::theme::prose_weight(),
        ),
    };
    Font {
        family,
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "PingFang SC".into(),
            "Apple Color Emoji".into(),
        ])),
        weight,
        style: FontStyle::Normal,
    }
}

/// Page rows of the drag's height-changing blocks, resolved once per frame:
/// the legacy three plus every held/landing glide's block row. A row's
/// shift is the sum over the blocks above it (§2.5 piecewise cumulative).
#[derive(Clone, Default)]
pub(crate) struct GapRows {
    reflow_row: usize,
    gap_row: usize,
    closing_row: usize,
    glides: Vec<(usize, Rc<RefCell<PreviewGlide>>)>,
}

impl GapRows {
    pub(super) fn new() -> Self {
        Self {
            reflow_row: usize::MAX,
            gap_row: usize::MAX,
            closing_row: usize::MAX,
            glides: Vec::new(),
        }
    }
}
impl Editor {
    /// The glide table of the block the drag currently paints as a held
    /// frame: the same-block preview or one cross frame.
    pub(super) fn text_drag_preview_glide(&self, id: BlockId) -> Option<Rc<RefCell<PreviewGlide>>> {
        let d = self.text_drag.as_ref()?;
        self.text_drag_preview(id)?;
        d.glide_for(id).cloned()
    }
    /// Test-only: the held cross glide's paint table for `id` (range, and
    /// whether ink is being faded), so tests read glides from the table.
    #[cfg(test)]
    pub(crate) fn text_drag_cross_glide_units_debug(
        &self,
        id: BlockId,
    ) -> Option<Vec<(std::ops::Range<usize>, f32)>> {
        let d = self.text_drag.as_ref()?;
        d.cross.as_ref()?.frames.iter().find(|p| p.block == id)?;
        let g = d.glide_for(id)?.borrow();
        let table = g.paint.units.borrow();
        Some(table.iter().map(|u| (u.range.clone(), u.opacity)).collect())
    }
    /// Test-only: the held (or landing) preview glide's glyph-stream table for
    /// `id` (empty when no glide paints it or the word table paints).
    #[cfg(test)]
    pub(crate) fn text_drag_flow_glyphs_debug(
        &self,
        id: BlockId,
    ) -> Vec<crate::editor::text::GlyphPaint> {
        let g = self
            .text_drag_preview_glide(id)
            .or_else(|| self.text_landing_glide(id));
        let Some(g) = g else { return Vec::new() };
        g.borrow().paint.glyphs.borrow().clone()
    }

    /// Test-only: the held (or landing) preview glide's word table as painted:
    /// (range, offset, ink, row left, row arrived on, row height, laid y) —
    /// the same shape the re-wrap's `debug_units` gives, so stream assertions
    /// read both writers alike. Empty when no glide paints the block.
    #[cfg(test)]
    pub(crate) fn text_drag_preview_units_debug(
        &self,
        id: BlockId,
    ) -> Vec<(Range<usize>, Point<Pixels>, f32, f32, f32, f32, f32)> {
        let g = self
            .text_drag_preview_glide(id)
            .or_else(|| self.text_landing_glide(id));
        let Some(g) = g else { return Vec::new() };
        let g = g.borrow();
        let table = g.paint.units.borrow();
        if g.cur.is_empty() {
            return table
                .iter()
                .map(|u| {
                    (
                        u.range.clone(),
                        u.by,
                        u.opacity,
                        0.,
                        0.,
                        f32::from(g.line_height),
                        0.,
                    )
                })
                .collect();
        }
        g.cur
            .iter()
            .zip(table.iter())
            .map(|(u, s)| {
                (
                    s.range.clone(),
                    s.by,
                    s.opacity,
                    u.y_old,
                    u.y_new,
                    f32::from(g.line_height),
                    f32::from(u.laid.y),
                )
            })
            .collect()
    }

    /// Test-only: the speculative reflow/gap paint table's glyph entries for
    /// `id` (the source `Reflow`, the target `GapReflow` or its closing gap).
    #[cfg(test)]
    pub(crate) fn text_drag_reflow_glyphs_debug(
        &self,
        id: BlockId,
    ) -> Vec<crate::editor::text::GlyphPaint> {
        self.text_reflow_paint(id)
            .map_or_else(Vec::new, |p| p.glyphs.borrow().clone())
    }

    /// Test-only: open a target gap in `id` at the unit holding byte `at`,
    /// through the real `GapReflow` constructor and retarget.
    #[cfg(test)]
    pub(crate) fn text_drag_gap_for_test(&mut self, id: BlockId, at: usize) -> bool {
        let Some(mut g) = GapReflow::start(self, id, vec![px(48.)]) else {
            return false;
        };
        let insert = g.units.partition_point(|u| u.range.end <= at);
        g.retarget(insert);
        let d = self.text_drag.get_or_insert_with(|| {
            TextDrag::new(
                Selection::caret(Pos::new(id, 0)),
                Point::default(),
                Point::default(),
            )
        });
        d.gap_reflow = Some(g);
        d.layout_width = self.layout.content;
        d.window_size = self.page.viewport_bounds().size;
        true
    }

    /// Test-only: close the test gap, moving it to the closing slot through
    /// the real `close` path.
    #[cfg(test)]
    pub(crate) fn text_drag_gap_close_for_test(&mut self, id: BlockId) -> bool {
        let Some(d) = self.text_drag.as_mut() else {
            return false;
        };
        let Some(mut g) = d.gap_reflow.take() else {
            return false;
        };
        if g.block != id {
            d.gap_reflow = Some(g);
            return false;
        }
        g.close();
        d.closing_gap = Some(g);
        true
    }

    /// Test-only: start the source-block speculative reflow for `run` and
    /// retarget it to the base slot holding byte `at`, through the real
    /// `Reflow` constructor and retarget.
    #[cfg(test)]
    pub(crate) fn text_drag_reflow_for_test(
        &mut self,
        id: BlockId,
        run: Range<usize>,
        at: usize,
    ) -> bool {
        let source = Selection {
            anchor: Pos::new(id, run.start),
            head: Pos::new(id, run.end),
        };
        let Some(mut r) = Reflow::start(self, id, source, Point::default()) else {
            return false;
        };
        let insert = r.base.partition_point(|u| u.range.end <= at);
        r.retarget(Some(insert), None);
        let d = self
            .text_drag
            .get_or_insert_with(|| TextDrag::new(source, Point::default(), Point::default()));
        d.reflow = Some(r);
        d.layout_width = self.layout.content;
        d.window_size = self.page.viewport_bounds().size;
        true
    }

    /// Test-only: the landing glide's paint table for `id` (range, ink).
    #[cfg(test)]
    pub(crate) fn text_landing_units_debug(
        &self,
        id: BlockId,
    ) -> Option<Vec<(std::ops::Range<usize>, f32)>> {
        let l = self.text_landings.iter().find(|l| l.block == id)?;
        let g = l.glide.borrow();
        let table = g.paint.units.borrow();
        Some(table.iter().map(|u| (u.range.clone(), u.opacity)).collect())
    }

    /// Test-only: the held cross frame's laid height for `id`.
    #[cfg(test)]
    pub(crate) fn text_drag_cross_height_debug(&self, id: BlockId) -> Option<Pixels> {
        self.cache.borrow().get(&id).map(|l| l.bounds.size.height)
    }

    /// Test-only: the block's laid height under its own cache key.
    #[cfg(test)]
    pub(crate) fn block_height_debug(&self, id: BlockId) -> Option<Pixels> {
        self.cache.borrow().get(&id).map(|l| l.bounds.size.height)
    }

    /// The glide home of the block a finished drag is still landing on.
    pub(super) fn text_landing_glide(&self, id: BlockId) -> Option<Rc<RefCell<PreviewGlide>>> {
        self.text_landings
            .iter()
            .find(|l| l.block == id)
            .map(|l| l.glide.clone())
    }

    fn reflow_of(&self, id: BlockId) -> Option<&Reflow> {
        self.text_drag
            .as_ref()?
            .reflow
            .as_ref()
            .filter(|r| r.block == id)
    }

    /// Test-only: the largest painted offset in the preview's table.
    #[cfg(test)]
    pub(crate) fn text_drag_preview_by_debug(&self) -> Option<f32> {
        let d = self.text_drag.as_ref()?;
        let g = d
            .preview
            .as_ref()
            .and_then(|p| d.glide_for(p.block))
            .or_else(|| d.preview_glides.first().map(|(_, g)| g))?;
        let g = g.borrow();
        let table = g.paint.units.borrow();
        Some(
            table
                .iter()
                .map(|u| f32::from(u.by.x).abs() + f32::from(u.by.y).abs())
                .fold(0f32, f32::max),
        )
    }

    /// Test-only: the preview's painted word units and their ink. An empty
    /// table is the plain layout; `None` is no same-block preview.
    #[cfg(test)]
    pub(crate) fn text_drag_preview_ink_debug(&self) -> Option<Vec<(Range<usize>, f32)>> {
        let d = self.text_drag.as_ref()?;
        let p = d.preview.as_ref()?;
        let g = d.glide_for(p.block)?.borrow();
        let table = g.paint.units.borrow();
        Some(table.iter().map(|u| (u.range.clone(), u.opacity)).collect())
    }

    /// Test-only: the glide home is present and still owns the block's paint.
    #[cfg(test)]
    pub(crate) fn text_landing_present(&self) -> bool {
        !self.text_landings.is_empty()
    }

    /// Test-only: the glide home's painted units and ink.
    #[cfg(test)]
    pub(crate) fn text_landing_ink_debug(&self) -> Option<Vec<(Range<usize>, f32)>> {
        let l = self.text_landings.first()?;
        let g = l.glide.borrow();
        let table = g.paint.units.borrow();
        Some(table.iter().map(|u| (u.range.clone(), u.opacity)).collect())
    }

    /// Test-only: the held preview element's laid height.
    #[cfg(test)]
    pub(crate) fn text_drag_preview_height_debug(&self) -> Option<Pixels> {
        let d = self.text_drag.as_ref()?;
        let p = d.preview.as_ref()?;
        self.cache
            .borrow()
            .get(&preview_cache_id(p.block))
            .map(|l| l.bounds.size.height)
    }

    /// Test-only: how many glides this table started (a landed one starts none).
    #[cfg(test)]
    pub(crate) fn text_drag_glide_requests(&self) -> Option<u32> {
        let d = self.text_drag.as_ref()?;
        let g = d
            .preview
            .as_ref()
            .and_then(|p| d.glide_for(p.block))
            .or_else(|| d.preview_glides.first().map(|(_, g)| g))?;
        Some(g.borrow().requests.get())
    }

    /// Test-only: the drag's word table for a block, as the paint uses it: (range, painted
    /// offset from the laid place, ink, the source row's y, the target row's y, line height).
    #[cfg(test)]
    pub(crate) fn text_drag_units_debug(
        &self,
        id: BlockId,
    ) -> Vec<(Range<usize>, Point<Pixels>, f32, f32, f32, f32)> {
        let Some(d) = self.text_drag.as_ref() else {
            return vec![];
        };
        let paint = self.text_reflow_paint(id);
        let Some(paint) = paint else {
            return vec![];
        };
        let units = paint.units.borrow();
        units
            .iter()
            .enumerate()
            .map(|(i, u)| {
                let (base, to, lh) = if d.reflow.as_ref().is_some_and(|r| r.block == id)
                    && (d.inline || d.gap_reflow.as_ref().is_none_or(|g| g.block != id))
                {
                    d.reflow.as_ref().filter(|r| r.block == id).map_or(
                        (px(0.), px(0.), px(0.)),
                        |r| {
                            (
                                r.units.get(i).map_or(px(0.), |s| s.at.y),
                                r.to.get(i).map_or(px(0.), |t| t.y),
                                r.line_height,
                            )
                        },
                    )
                } else if let Some(g) = d
                    .gap_reflow
                    .as_ref()
                    .filter(|g| g.block == id)
                    .or_else(|| d.closing_gap.as_ref().filter(|g| g.block == id))
                {
                    (
                        g.units.get(i).map_or(px(0.), |s| s.at.y),
                        g.to.get(i).map_or(px(0.), |t| t.y),
                        g.line_height,
                    )
                } else {
                    (px(0.), px(0.), px(0.))
                };
                (
                    u.range.clone(),
                    u.by,
                    u.opacity,
                    f32::from(base),
                    f32::from(base + to),
                    f32::from(lh),
                )
            })
            .collect()
    }

    /// The live reflow of `id` for this frame, when the drag moves its words.
    pub(super) fn text_reflow_paint(&self, id: BlockId) -> Option<Rc<ReflowPaint>> {
        let d = self.text_drag.as_ref()?;
        if !d.inline {
            // Close the source block when the target is another block; a
            // same-block carried run keeps the block still (one paint table
            // cannot hold both the close and the gap).
            let same = d.gap_reflow.as_ref().is_some_and(|g| g.block == id);
            if !same && let Some(r) = d.reflow.as_ref().filter(|r| r.block == id) {
                return Some(r.paint.clone());
            }
        }
        if let Some(g) = d.gap_reflow.as_ref().filter(|g| g.block == id) {
            return Some(g.paint.clone());
        }
        if let Some(g) = d.closing_gap.as_ref().filter(|g| g.block == id) {
            return Some(g.paint.clone());
        }
        if d.inline {
            self.reflow_of(id).map(|r| r.paint.clone())
        } else {
            None
        }
    }

    /// The lifted run is hidden at its source in every path: the same overlay
    /// draws it under the pointer, whether or not the target is its block.
    pub(super) fn text_reflow_hidden(&self, id: BlockId) -> Option<Range<usize>> {
        let d = self.text_drag.as_ref()?;
        d.carried
            .as_ref()?
            .ranges
            .iter()
            .find(|(b, _)| *b == id)
            .map(|(_, r)| r.clone())
    }

    /// The page row of a block, including a container whose children are drawn inside it.
    pub(crate) fn row_of_block(&self, id: BlockId) -> usize {
        #[cfg(test)]
        ROW_LOOKUPS.with(|n| n.set(n.get() + 1));
        self.items
            .iter()
            .position(|item| match item {
                Item::Block { path, .. } => {
                    let mut list = self.core.doc.blocks.as_slice();
                    let mut found = TITLE;
                    for &i in path {
                        let Some(b) = list.get(i) else {
                            return false;
                        };
                        found = b.id;
                        list = &b.children;
                    }
                    found == id
                }
                _ => false,
            })
            .unwrap_or(usize::MAX)
    }

    /// Page rows of the drag's re-flow and glide blocks, resolved once per frame in one walk
    /// of the page: a table draws dozens of cells in one row.
    pub(crate) fn gap_rows(&self) -> GapRows {
        let mut rows = GapRows::new();
        let d = self.text_drag.as_ref();
        let glides: Vec<(BlockId, &Rc<RefCell<PreviewGlide>>)> = d
            .into_iter()
            .flat_map(|d| d.preview_glides.iter().map(|(b, g)| (*b, g)))
            .chain(self.text_landings.iter().map(|l| (l.block, &l.glide)))
            .collect();
        let gaps = [
            d.and_then(|d| d.reflow.as_ref()).map(|r| r.block),
            d.and_then(|d| d.gap_reflow.as_ref()).map(|g| g.block),
            d.and_then(|d| d.closing_gap.as_ref()).map(|g| g.block),
        ];
        let mut at: FxHashMap<BlockId, usize> = gaps
            .into_iter()
            .flatten()
            .chain(glides.iter().map(|(b, _)| *b))
            .map(|b| (b, usize::MAX))
            .collect();
        if at.is_empty() {
            return rows;
        }
        #[cfg(test)]
        ROW_LOOKUPS.with(|n| n.set(n.get() + 1));
        for (ix, item) in self.items.iter().enumerate() {
            if let Item::Block { path, .. } = item
                && let Some(row) =
                    block_at_path(&self.core.doc, path).and_then(|id| at.get_mut(&id))
            {
                *row = ix.min(*row);
            }
        }
        let row = |id: Option<BlockId>| id.and_then(|id| at.get(&id)).map_or(usize::MAX, |r| *r);
        [rows.reflow_row, rows.gap_row, rows.closing_row] = gaps.map(row);
        rows.glides = glides
            .into_iter()
            .map(|(b, g)| (row(Some(b)), g.clone()))
            .collect();
        rows
    }

    /// How far a page row after the held gap is drawn moved, on the same spring as the words.
    /// Positional, not per-block-id: `core.units()` skips containers, so a Callout and its
    /// children would otherwise stay behind while the rows around them move (web QA 77 N2).
    pub(super) fn text_reflow_shift(&self, ix: usize) -> Option<((f32, f32), f32)> {
        self.text_reflow_shift_at(ix, &self.gap_rows())
    }

    /// [`Self::text_reflow_shift`] with the gap rows the frame already resolved: one read per
    /// page row for the whole paint, never one per block or table cell.
    pub(super) fn text_reflow_shift_at(
        &self,
        ix: usize,
        rows: &GapRows,
    ) -> Option<((f32, f32), f32)> {
        let mut shift = 0.;
        if let Some(d) = self.text_drag.as_ref() {
            if let Some(r) = &d.reflow
                && ix > rows.reflow_row
            {
                shift += r.shift;
            }
            if let Some(g) = &d.gap_reflow
                && ix > rows.gap_row
            {
                shift += g.shift;
            }
            if let Some(g) = &d.closing_gap
                && ix > rows.closing_row
            {
                shift += g.shift;
            }
        }
        // Piecewise cumulative (§2.5): a row carries the shift legs of every
        // glide block above it — between two movers, only the upper one's.
        for (row, g) in &rows.glides {
            if ix > *row {
                shift += g.borrow().shift_value();
            }
        }
        (shift.abs() > 0.5).then_some(((0., shift), 0.))
    }

    /// The settled shift a row will have once the springs land. A hit test reads this, never
    /// the spring's current value: a frame-starved tab can leave the spring at zero while the
    /// layout has already changed.
    pub(super) fn text_reflow_shift_to(&self, ix: usize) -> Pixels {
        let Some(d) = self.text_drag.as_ref() else {
            return px(0.);
        };
        let mut shift = 0.;
        for (block, at) in [
            d.reflow.as_ref().map(|r| (r.block, r.shift_to)),
            d.gap_reflow.as_ref().map(|g| (g.block, g.shift_to)),
            d.closing_gap.as_ref().map(|g| (g.block, g.shift_to)),
        ]
        .into_iter()
        .flatten()
        {
            if ix > self.row_of_block(block) {
                shift += at;
            }
        }
        // Held glides settle on their height delta (new minus capture), the
        // same cumulative value the paint lands on, so hit tests agree.
        for (block, g) in &d.preview_glides {
            if ix > self.row_of_block(*block) {
                shift += g.borrow().settled_shift();
            }
        }
        px(shift)
    }

    /// A hit test follows the painted words once the spring has landed, and
    /// the settled target when frames stop mid-flight (QA 71 N13).
    pub(super) fn text_reflow_shift_for_hit(&self, id: BlockId) -> Pixels {
        let ix = self.row_of_block(id);
        let animated = self.text_reflow_shift(ix).map_or(0., |((_, dy), _)| dy);
        let settled = f32::from(self.text_reflow_shift_to(ix));
        if (animated - settled).abs() <= 1. {
            px(animated)
        } else {
            px(settled)
        }
    }

    /// The gap starts at the caret of the word-edge byte offset in the last
    /// painted layout, not at a unit boundary a greedy re-wrap happened to
    /// cut. `row_end` is the same-block rule (a wrap boundary is the row's end;
    /// `position_for` would move it to the next row's start); the cross-block
    /// preview keeps the caret `position_for` it has always used. Later rows of
    /// a multi-row run start at the column's left edge. Block-local rects:
    /// `set_drag_frame` adds the block origin once.
    fn painted_gap_rects(
        &self,
        block: BlockId,
        offset: usize,
        widths: &[Pixels],
        row_end: bool,
    ) -> Vec<Bounds<Pixels>> {
        let cache = self.cache.borrow();
        let Some(l) = cache.get(&block) else {
            return Vec::new();
        };
        let caret = if row_end {
            l.position_at_row_end(offset)
        } else {
            l.position_for(offset)
        } - l.bounds.origin;
        let (row_top, _) = l
            .rows
            .iter()
            .map(|r| (r.y, r.y + r.base_dy))
            .min_by(|(_, a), (_, b)| {
                f32::from(*a - caret.y)
                    .abs()
                    .total_cmp(&f32::from(*b - caret.y).abs())
            })
            .unwrap_or((caret.y, caret.y));
        let lh = l.line_height;
        widths
            .iter()
            .enumerate()
            .map(|(i, w)| {
                Bounds::new(
                    point(
                        if i == 0 { caret.x } else { px(0.) },
                        row_top + px(i as f32 * f32::from(lh)),
                    ),
                    size(*w, lh - px(4.)),
                )
            })
            .collect()
    }

    /// Step the reflow once a frame. True while another frame is due.
    pub(super) fn tick_text_reflow(&mut self) -> bool {
        let mut moving = false;
        if let Some(d) = self.text_drag.as_mut() {
            let forced = std::mem::take(&mut d.needs_frame);
            if let Some(f) = d.frame.as_mut() {
                moving |= f.carry.frame();
            }
            if d.inline {
                if let Some(r) = d.reflow.as_mut() {
                    moving |= r.frame();
                }
            } else {
                let same = d
                    .gap_reflow
                    .as_ref()
                    .zip(d.reflow.as_ref())
                    .is_some_and(|(g, r)| g.block == r.block);
                if !same && let Some(r) = d.reflow.as_mut() {
                    moving |= r.frame();
                }
                if let Some(g) = d.gap_reflow.as_mut() {
                    moving |= g.frame();
                }
            }
            let mut closing_settled = false;
            if let Some(g) = d.closing_gap.as_mut() {
                moving |= g.frame();
                closing_settled = g.settled;
            }
            if closing_settled {
                d.closing_gap = None;
            }
            for (_, g) in d.preview_glides.iter() {
                moving |= g.borrow_mut().frame();
            }
            moving |= forced;
        }
        let mut landing_moving = false;
        let mut keep = Vec::new();
        for l in std::mem::take(&mut self.text_landings) {
            // A glide home whose block text changed (typed, undo, paste, an
            // outside edit) or whose block left the note must paint plainly at
            // once; its old ranges no longer describe the text. Per entry: a
            // stale block snaps while the others continue.
            let stale = self
                .core
                .text_of(l.block)
                .is_none_or(|t| !l.glide.borrow().frame_text_matches(&t.text));
            let m = {
                let mut g = l.glide.borrow_mut();
                if stale {
                    g.snap_units();
                    g.landing = false;
                    false
                } else {
                    g.frame()
                }
            };
            let still = l.glide.borrow().moving();
            landing_moving |= m;
            if !stale && (m || still) {
                keep.push(l);
            }
        }
        self.text_landings = keep;
        // Cancel and drop clear the state themselves; a settling spring never
        // keeps a finished drag alive.
        moving || landing_moving
    }

    /// Whether a press at `pos` can take the run under it: a non-empty text
    /// selection, plain pointer, and a block that can move text. The title,
    /// code, tables, atomic blocks and an open composition keep their old
    /// click behaviour.
    pub(super) fn can_arm_text_drag(&self, pos: Pos) -> bool {
        !self.read_only
            && self.text_drag.is_none()
            && self.marked.is_none()
            && !self.core.sel.is_collapsed()
            && self.core.block_sel.is_none()
            && self.core.cell_sel.is_none()
            && self.core.selection_holds(pos)
            && pos.block != TITLE
            && self.core.text_of(pos.block).is_some()
            && !self.core.is_code(pos.block)
            && !self.core.is_in_table(pos.block)
            && self.core.sel.anchor.block != TITLE
            && self.core.sel.head.block != TITLE
    }

    /// Where the press sat in the run *as painted at the press*. A later frame
    /// can shift that layout (a reveal glide, a spring nudge, a speculative
    /// opening); the grab must still be the finger's original place in it.
    fn press_geometry(
        &self,
        source: Selection,
        press: Point<Pixels>,
    ) -> (Point<Pixels>, usize, Pixels) {
        let grab = self
            .selection_bounds()
            .map_or(Point::default(), |b| press - b.origin);
        let text = self.core.selected_text().replace('\n', " ");
        let (grab_word, grab_in_word) = self
            .pos_at_drag(press)
            .map(|(p, _)| {
                let start = source.anchor.offset.min(source.head.offset).min(p.offset);
                let byte = p.offset.saturating_sub(start);
                let at = text.floor_char_boundary(byte.min(text.len()));
                let word = if text.is_empty() {
                    0
                } else {
                    text[..at].bytes().filter(|b| *b == b' ').count()
                };
                // The press need not be on the word's left edge: keep its
                // horizontal place in the run while it follows the pointer.
                let in_word = self
                    .core
                    .text_of(p.block)
                    .and_then(|t| {
                        let text = t.text.as_str();
                        let begin = word_at(text, p.offset.min(text.len())).start;
                        self.cache.borrow().get(&p.block).map(|l| {
                            (press.x - l.position_for(begin).x).clamp(px(0.), l.bounds.size.width)
                        })
                    })
                    .unwrap_or(px(0.));
                (word, in_word)
            })
            .unwrap_or((0, px(0.)));
        (grab, grab_word, grab_in_word)
    }
    /// A press inside the selection arms a move. A release without moving
    /// collapses to the press, as a click does.
    pub(super) fn arm_text_drag(
        &mut self,
        _pos: Pos,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.core.clear_block_sel();
        self.goal_x = None;
        self.selecting = None;
        // The run is lifting: a handle drag that was armed on this press hands over to the
        // text drag's own autoscroll.
        self.sel_drag = None;
        self.marquee = None;
        self.gap_press = None;
        let sel = self.core.sel;
        let (grab, grab_word, grab_in_word) = self.press_geometry(sel, at);
        let origin = self
            .cache
            .borrow()
            .get(&sel.anchor.block)
            .map_or(Point::default(), |l| l.bounds.origin);
        let mut drag = TextDrag::new(sel, at, at - origin);
        drag.press_scroll = self.page.scroll_top_px();
        drag.grab = grab;
        drag.grab_word = grab_word;
        drag.grab_in_word = grab_in_word;
        drag.layout_width = self.layout.content;
        drag.window_size = window.bounds().size;
        drag.doc_generation = self.core.generation;
        self.text_drag = Some(drag);
        self.record_drag_rows(window);
        let held = self.drag_run(sel);
        if let Some(mut rows) = self.text_drag.as_mut().map(|d| std::mem::take(&mut d.rows)) {
            rows.set_grab(self, held, at);
            if let Some(d) = self.text_drag.as_mut() {
                d.rows = rows;
            }
        }
        self.restart_blink(window, cx);
    }

    /// The cursor_style a text drag asks for: `DragCopy` while the run is moving (Zed's
    /// affordance), the ordinary text cursor while it is only armed.
    pub(super) fn text_drag_cursor(&self) -> Option<CursorStyle> {
        let d = self.text_drag.as_ref()?;
        (d.phase == Phase::Moving).then_some(CursorStyle::DragCopy)
    }

    pub(crate) fn text_drag_active(&self) -> bool {
        self.text_drag.is_some()
    }

    /// The paragraph a just-dropped run edited, for the reader to keep the
    /// author's marks with their words after the mirror sync.
    pub(crate) fn take_pending_move(&mut self) -> Option<MovedRun> {
        self.pending_move.take()
    }

    /// The same-block held frame for `id`, when one is painted: its preview
    /// text and stable layout replace the document's text for that block.
    /// The block whose preview paints an annotation while a cross-block drag is held.
    /// Margin cards read this so their first-line offset is measured against the
    /// block the underline is painted in, not the source block the quote came from.
    pub(crate) fn mark_painted_block(&self, ann: &str) -> Option<BlockId> {
        let c = self.text_drag.as_ref()?.cross.as_ref()?;
        let (source, range) = self.margin.by_block.iter().find_map(|(id, marks)| {
            marks
                .iter()
                .find(|m| m.ann == ann)
                .map(|m| (*id, m.range.clone()))
        })?;
        if source == c.source.0 && range.start < c.run.end && range.end > c.run.start {
            c.slot.map(|s| s.block)
        } else {
            Some(BlockId(source))
        }
    }

    /// Whether `id` is the paragraph of a same-block preview.
    pub(super) fn text_drag_same_block(&self, id: BlockId) -> bool {
        self.text_drag
            .as_ref()
            .and_then(|d| d.preview.as_ref())
            .is_some_and(|p| p.block == id)
    }

    pub(super) fn text_drag_preview(&self, id: BlockId) -> Option<&PreviewFrame> {
        let d = self.text_drag.as_ref()?;
        d.preview
            .as_ref()
            .filter(|p| p.block == id)
            .or_else(|| d.cross.as_ref()?.frames.iter().find(|p| p.block == id))
    }

    /// The run is lifted and following the pointer: the selection handles and
    /// bars are no longer drawn; the tinted carried range is the selection.
    pub(crate) fn text_drag_is_moving(&self) -> bool {
        self.text_drag
            .as_ref()
            .is_some_and(|d| d.phase == Phase::Moving)
    }

    /// The ink of row `id` while a run is held; `None` when none is. The held words are in
    /// full ink and every other paragraph keeps the ink it had at the lift. Read by block,
    /// never by row number: the held picture puts other paragraphs at the same numbers.
    pub(super) fn held_ink(&self, id: BlockId) -> Option<HeldInk> {
        let d = self
            .text_drag
            .as_ref()
            .filter(|d| d.phase == Phase::Moving)?;
        if d.lit.contains(&id) {
            return Some(HeldInk::Full);
        }
        let words = d
            .cross
            .as_ref()
            .and_then(|c| c.frames.iter().find(|f| f.block == id))
            .map(|f| (f.carried.clone(), f.text.len()))
            .filter(|(carried, _)| !carried.is_empty());
        Some(match words {
            Some((carried, len)) if carried.start == 0 && carried.end >= len => HeldInk::Full,
            Some((carried, _)) => HeldInk::Around(carried),
            None => HeldInk::Dim,
        })
    }

    /// The carried run keeps its selection fill in its own paragraph; the
    /// per-word offsets move that fill with the glyphs.
    pub(super) fn text_drag_covers(&self, id: BlockId) -> bool {
        self.text_drag.as_ref().is_some_and(|d| {
            d.preview.as_ref().is_some_and(|p| p.block == id)
                || d.cross
                    .as_ref()
                    .is_some_and(|c| c.frames.iter().any(|p| p.block == id))
        })
    }

    /// The source run's painted window bounds before the lift.
    fn selection_bounds(&self) -> Option<Bounds<Pixels>> {
        let us = self.core.units();
        let (a, b) = self.core.ordered_in(&us);
        let ia = us.iter().position(|u| u.id == a.block)?;
        let ib = us.iter().position(|u| u.id == b.block)?;
        let mut out: Option<Bounds<Pixels>> = None;
        for u in &us[ia.min(ib)..=ia.max(ib)] {
            if !u.text {
                continue;
            }
            let Some(r) = self.core.range_in(u.id, &us) else {
                continue;
            };
            if let Some(l) = self.cache.borrow().get(&u.id) {
                for rect in l.rects_for(r) {
                    out = Some(match out {
                        Some(o) => Bounds::from_corners(
                            point(o.left().min(rect.left()), o.top().min(rect.top())),
                            point(o.right().max(rect.right()), o.bottom().max(rect.bottom())),
                        ),
                        None => rect,
                    });
                }
            }
        }
        out
    }

    /// The run as plain text, its source ranges and the widest row it covers.
    /// Used when the run leaves its paragraph or spans several blocks.
    fn selection_carried(&self) -> Option<Carried> {
        let text = self.core.selected_text().replace('\n', " ");
        if text.trim().is_empty() {
            return None;
        }
        let us = self.core.units();
        let (a, b) = self.core.ordered_in(&us);
        let ia = us.iter().position(|u| u.id == a.block)?;
        let ib = us.iter().position(|u| u.id == b.block)?;
        let mut ranges = vec![];
        let mut rows = vec![];
        let mut width = px(0.);
        for u in &us[ia.min(ib)..=ia.max(ib)] {
            if !u.text {
                continue;
            }
            let Some(r) = self.core.range_in(u.id, &us) else {
                continue;
            };
            if let Some(l) = self.cache.borrow().get(&u.id) {
                for b in l.rects_for(r.clone()) {
                    width = width.max(b.size.width);
                    rows.push(b.size.width);
                }
            }
            ranges.push((u.id, r));
        }
        if ranges.is_empty() {
            return None;
        }
        Some(Carried {
            text,
            width: width.max(px(48.)),
            rows,
            ranges,
        })
    }

    /// A pointer event moves the deadline; the one task wakes, sees a new
    /// epoch and waits again. After settling it exits and the next input arms
    /// a fresh task, so nothing wakes while the pointer rests.
    fn arm_snap(&mut self, cx: &mut Context<Self>) {
        if motion::level() == motion::Level::Off {
            return;
        }
        if let Some(d) = self.text_drag.as_mut() {
            // A frozen clock past the hold's deadline (a test's 520 ms) snaps at once; real
            // time waits the 470 ms on the frame loop's own clock.
            let wait = if motion::frozen() {
                Duration::from_millis(470).saturating_sub(motion::since(d.started))
            } else {
                Duration::from_millis(470)
            };
            d.snap_after = Some(wait);
            d.snap_epoch += 1;
        }
        self.schedule_snap(cx);
    }

    fn schedule_snap(&mut self, cx: &mut Context<Self>) {
        if motion::level() == motion::Level::Off
            || self
                .text_drag
                .as_ref()
                .is_some_and(|d| d.snap_task.is_some())
        {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            while let Some((wait, epoch)) = this
                .update(cx, |e, _| {
                    let d = e.text_drag.as_ref()?;
                    Some((
                        d.snap_after.unwrap_or(Duration::from_millis(470)),
                        d.snap_epoch,
                    ))
                })
                .ok()
                .flatten()
            {
                if wait > Duration::ZERO {
                    cx.background_executor().timer(wait).await;
                }
                let done = this
                    .update(cx, |e, cx| {
                        let Some(d) = e.text_drag.as_mut() else {
                            return true;
                        };
                        if d.snap_epoch != epoch {
                            return false;
                        }
                        d.snap_task = None;
                        d.snap_after = None;
                        let mut changed = false;
                        if let Some(r) = d.reflow.as_mut()
                            && !r.settled
                        {
                            r.snap();
                            changed = true;
                        }
                        if let Some(g) = d.gap_reflow.as_mut()
                            && !g.settled
                        {
                            g.snap();
                            changed = true;
                        }
                        if let Some(g) = d.closing_gap.as_mut()
                            && !g.settled
                        {
                            g.snap();
                            changed = true;
                        }
                        if let Some(f) = d.frame.as_mut()
                            && !f.carry.settled()
                        {
                            f.carry.snap();
                            changed = true;
                        }
                        d.closing_gap = None;
                        if changed {
                            d.needs_frame = true;
                            d.forced_frames += 1;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        });
        if let Some(d) = self.text_drag.as_mut() {
            d.snap_task = Some(task);
        }
    }

    /// Lift an armed run now: the pointer threshold (or a touch long press)
    /// has been passed. Starts the speculative reflow; the run's own glyphs
    /// close the source and follow the pointer, so no card is created.
    pub(crate) fn lift_text_drag(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .text_drag
            .as_ref()
            .is_none_or(|d| d.phase != Phase::Armed)
        {
            return;
        }
        let Some(source) = self.text_drag.as_ref().map(|d| d.source) else {
            return;
        };
        // The press became a move: it must not open the card it started in
        // when the pointer comes back near the press and releases.
        self.margin_press = None;
        let run = self.drag_run(source);
        let lit = self
            .core
            .units()
            .into_iter()
            .skip_while(|u| u.id != run.start.block)
            .scan(false, |past, u| {
                (!std::mem::replace(past, u.id == run.end.block)).then_some(u.id)
            })
            .collect();
        if let Some(d) = self.text_drag.as_mut() {
            d.lit = lit;
        }
        if source.anchor.block == source.head.block && self.start_preview(at, window, cx) {
            self.update_text_drag_target(at, window, cx);
            return;
        }
        self.start_cross_preview(at, window, cx);
        self.menu = None;
        self.slash = None;
        self.toolbar_hidden = true;
    }

    /// The one target rule: the same-block preview on the source, the cross-block
    /// frames and floating copy everywhere else. No second gap, no second hit test.
    pub(super) fn update_text_drag_target(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.phase == Phase::Moving)
        {
            self.update_preview_target(at, window, cx);
        }
    }

    pub(crate) fn text_drag_move(
        &mut self,
        at: Point<Pixels>,
        pressed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((press, phase)) = self.text_drag.as_ref().map(|d| (d.press, d.phase)) else {
            return;
        };
        let last_at = self.text_drag.as_ref().map(|d| d.at);
        if let Some(d) = self.text_drag.as_mut() {
            d.at = at;
        }
        self.drag_at = Some(at);
        if !pressed {
            return self.drop_text_drag(Some(at), window, cx);
        }
        if phase == Phase::Moving {
            self.hide_keyboard_for_drag(at, window, cx);
        }
        // A nudge below half a pixel is not a new slot: re-arming the springs
        // on it kept held words mid-flight forever (QA 71 F4).
        if phase == Phase::Moving
            && last_at.is_some_and(|p| f32::from(at.x - p.x).hypot(f32::from(at.y - p.y)) < 0.5)
        {
            return;
        }
        if phase == Phase::Armed {
            let delta = at - press;
            if f32::from(delta.x).hypot(f32::from(delta.y)) < ARM_PX {
                return;
            }
            self.lift_text_drag(at, window, cx);
            self.hide_keyboard_for_drag(at, window, cx);
            return;
        }
        self.update_text_drag_target(at, window, cx);
        cx.notify();
    }

    /// Hide the soft keyboard once per drag, at the first move past the home slop, so more
    /// of the page shows under the held run. Dismissal only: focus is kept (no blur), the
    /// held text, glide and drop are untouched, and the keyboard stays down after the drop
    /// until the next tap in the text. Gated on the inset truth: with no soft keyboard up
    /// there is no call. The paragraph position is read against the source block's current
    /// layout, the same comparison `preview_slot_at` makes for home.
    fn hide_keyboard_for_drag(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let past = {
            let Some(d) = self.text_drag.as_ref() else {
                return;
            };
            if d.kbd_hidden || d.phase != Phase::Moving {
                return;
            }
            let origin = self
                .cache
                .borrow()
                .get(&d.source.anchor.block)
                .map_or(Point::default(), |l| l.bounds.origin);
            ((at - origin) - d.press_para).magnitude() > home_slop()
        };
        if !past {
            return;
        }
        if let Some(d) = self.text_drag.as_mut() {
            d.kbd_hidden = true;
        }
        if crate::delu_mobile::env(cx).input.soft_keyboard() {
            window.dismiss_virtual_keyboard();
            #[cfg(test)]
            KBD_DISMISSALS.with(|n| n.set(n.get() + 1));
        }
    }

    /// Shape the paragraph as the drop will leave it, once for this slot. The
    /// advances come from GPUI's cached shaper; only the byte seam and the
    /// greedy row breaks are built here. No shaping on a pointer move.
    fn shape_carry(
        &self,
        at: Point<Pixels>,
        win: Bounds<Pixels>,
        block: BlockId,
        offset: usize,
    ) -> Option<CarryShape> {
        let d = self.text_drag.as_ref()?;
        let carried = d.carried.as_ref()?;
        if carried.text.trim().is_empty() {
            return None;
        }
        let (font_size, width, line_height, kind, origin) = {
            let cache = self.cache.borrow();
            let l = cache.get(&block)?;
            (
                l.lines
                    .first()
                    .map_or(px(crate::editor_theme::body_size()), |(_, line)| {
                        line.unwrapped_layout.font_size
                    }),
                l.bounds.size.width,
                l.line_height,
                self.core.kind_of(block).cloned(),
                l.bounds.origin,
            )
        };
        let source_line = {
            let cache = self.cache.borrow();
            let l = cache.get(&d.source.anchor.block)?;
            l.lines.first()?.1.unwrapped_layout.clone()
        };
        let source_font_size = source_line.font_size;
        let font = carry_font(kind.as_ref());
        // Advances come from the run's already-shaped line. Shaping the whole
        // would-be paragraph on each slot change cost hundreds of milliseconds
        // on a long note; a heading target only scales the face metrics.
        let mut run_units: Vec<text_reflow::Unit> =
            text_reflow::units(&carried.text, &source_line, 0..carried.text.len());
        if run_units.is_empty() {
            return None;
        }
        if source_font_size != font_size {
            let scale = f32::from(font_size) / f32::from(source_font_size);
            for u in &mut run_units {
                u.width = px(f32::from(u.width) * scale);
            }
        }
        let (slot_x, slot_row, row_width, inside) = {
            let cache = self.cache.borrow();
            let l = cache.get(&block)?;
            // Same-block: a slot at the end of a wrapped row is painted after
            // that row's last glyph, not at the next row's start; the drop
            // (`place`) keeps the run on the slot's row. Cross-block keeps the
            // caret it has always used (the phone touch contract).
            let caret = if d.inline {
                l.position_at_row_end(offset)
            } else {
                l.position_for(offset)
            } - l.bounds.origin;
            let (row, painted) = l
                .rows
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    f32::from(a.y + a.base_dy - caret.y)
                        .abs()
                        .total_cmp(&f32::from(b.y + b.base_dy - caret.y).abs())
                })
                .map_or((0, None), |(i, r)| (i as u16, Some(r)));
            let row_width = painted
                .filter(|r| r.x1 > r.x0)
                .map_or(width - px(1.), |r| r.x1 - r.x0 - px(1.));
            let inside = at.x >= l.bounds.left() && at.x <= l.bounds.right();
            (caret.x, row, row_width, inside)
        };
        // A same-block drop wraps the paragraph at the column, so the run
        // wraps there too. The cross-block preview keeps the caret row's
        // width: its drop is the editor's own wrapper, not `place`.
        let wrap_width = if d.inline { width } else { row_width };
        text_reflow::place_run(&mut run_units, wrap_width, line_height, slot_x, slot_row);
        let first = run_units.first()?.at;
        let mut rows: Vec<(u16, f32, f32)> = Vec::new();
        for u in &run_units {
            let x = f32::from(u.at.x);
            let hi = x + f32::from(u.width);
            match rows.iter_mut().find(|(r, _, _)| *r == u.row) {
                Some((_, lo, h)) => {
                    *lo = lo.min(x);
                    *h = h.max(hi);
                }
                None => rows.push((u.row, x, hi)),
            }
        }
        rows.sort_by_key(|(r, _, _)| *r);
        let gap = rows
            .iter()
            .map(|(row, lo, hi)| {
                Bounds::new(
                    point(px(*lo), px(f32::from(*row) * f32::from(line_height))),
                    size(px(*hi - *lo), line_height - px(4.)),
                )
            })
            .collect();
        let gap_widths = rows.iter().map(|(_, lo, hi)| px(*hi - *lo)).collect();
        let gap_origin = origin + first;
        // Spaces at a source wrap have no measured advance. Reuse a real
        // space's width so the carry keeps the word gaps the drop will have.
        let space_width = run_units
            .iter()
            .filter(|u| {
                carried.text[u.range.clone()]
                    .chars()
                    .all(char::is_whitespace)
                    && u.width > px(0.)
            })
            .map(|u| u.width)
            .max()
            .unwrap_or(px(5.));
        let mut words: Vec<CarryWord> = Vec::new();
        let mut i = 0;
        while i < run_units.len() {
            let u = &run_units[i];
            let is_space = carried.text[u.range.clone()]
                .chars()
                .all(char::is_whitespace);
            i += 1;
            if is_space {
                continue;
            }
            let mut range = u.range.clone();
            let mut word_width = u.width;
            while i < run_units.len()
                && carried.text[run_units[i].range.clone()]
                    .chars()
                    .all(char::is_whitespace)
            {
                range.end = run_units[i].range.end;
                word_width += px(f32::from(run_units[i].width).max(f32::from(space_width)));
                i += 1;
            }
            if words.len() >= CARRY_WORD_SELECTORS.len() {
                return None;
            }
            words.push(CarryWord {
                at: point(u.at.x - first.x, u.at.y - first.y),
                width: word_width,
                range,
                leg: reflow_anim::Leg::default(),
            });
        }
        if words.is_empty() {
            return None;
        }
        let grab_word = d.grab_word.min(words.len().saturating_sub(1));
        let base = self.carried_bounds_for(at, win).origin;
        let anchor = words.get(grab_word).map_or(Point::default(), |w| w.at);
        // `base` is pointer minus the whole run's press offset; the grabbed
        // word then starts `in_word` left of the pointer.
        let carry_grab = point(d.grab.x - d.grab_in_word, d.grab.y);
        // Outside the column the run follows the pointer (QA 69 F2/X4); inside
        // it, a same-block run sits in the opening.
        let pinned = d.inline && !d.plain && inside;
        let carry = CarryShape {
            key: (block, offset, d.plain, pinned, origin.y),
            words,
            gap,
            gap_widths,
            gap_origin,
            origin: if pinned {
                // Same block: the words *are* the opening. A pointer anchor
                // puts the box a row below the slot whenever the pointer is
                // not on the grabbed word's drop place, and the paragraph's
                // tail (laid out by `place`) then cannot follow the painted
                // last line.
                gap_origin
            } else {
                point(
                    base.x + carry_grab.x - anchor.x,
                    base.y + carry_grab.y - anchor.y,
                )
            },
            anchor,
            font,
            font_size,
            line_height,
            shaped_units: run_units.len(),
        };
        let old = d.frame.as_ref().map(|f| &f.carry);
        Some(CarryShape::retarget(carry, old, reflow_anim::glide()))
    }

    /// The carry sits at pointer - grab, clamped only to the window. A text
    /// column is a paint boundary, not a place to pin a run the user moved
    /// past it (QA 69 F2/X4).
    fn carried_bounds_for(&self, at: Point<Pixels>, win: Bounds<Pixels>) -> Bounds<Pixels> {
        let Some(d) = self.text_drag.as_ref() else {
            return Bounds::default();
        };
        let Some(c) = d.carried.as_ref() else {
            return Bounds::default();
        };
        let w = c.width.min(win.size.width).max(px(1.));
        let rows = c.rows.len().max(1) as f32;
        let h = px(crate::editor_theme::body_line() * rows);
        let x = (at.x - d.grab.x)
            .max(win.left())
            .min((win.right() - w).max(win.left()));
        let y = (at.y - d.grab.y)
            .max(win.top())
            .min((win.bottom() - h).max(win.top()));
        Bounds::new(point(x, y), size(w, h))
    }

    /// Store one frame for every consumer: pointer, grab, block, byte target,
    /// gap rects and the painted carry bounds are all read from here.
    fn set_drag_frame(
        &mut self,
        at: Point<Pixels>,
        win: Bounds<Pixels>,
        slot: usize,
        byte_offset: usize,
        shape: Option<CarryShape>,
    ) {
        let Some(d) = self.text_drag.as_ref() else {
            return;
        };
        if d.phase != Phase::Moving {
            return;
        }
        let Some(target) = d.target else {
            if let Some(d) = self.text_drag.as_mut() {
                d.frame = None;
            }
            return;
        };
        let (block, origin) = if d.plain {
            (target.block, Point::default())
        } else if d.inline {
            let Some(r) = d.reflow.as_ref() else {
                if let Some(d) = self.text_drag.as_mut() {
                    d.frame = None;
                }
                return;
            };
            (r.block, r.origin)
        } else {
            let Some(g) = d.gap_reflow.as_ref() else {
                if let Some(d) = self.text_drag.as_mut() {
                    d.frame = None;
                }
                return;
            };
            (g.block, g.origin)
        };
        let mut carry = shape.unwrap_or_else(|| {
            self.text_drag
                .as_ref()
                .and_then(|d| d.frame.as_ref())
                .map(|f| f.carry.clone())
                .unwrap_or_else(CarryShape::empty)
        });
        let fallback = if d.inline {
            d.reflow
                .as_ref()
                .filter(|r| r.block == block)
                .map(|r| &r.gap)
        } else {
            d.gap_reflow
                .as_ref()
                .filter(|g| g.block == block)
                .map(|g| &g.gap)
        };
        let gap_source = if carry.gap.is_empty() {
            fallback.cloned().unwrap_or_default()
        } else {
            carry.gap.clone()
        };
        let gap_rects = if d.plain {
            vec![]
        } else {
            gap_source
                .iter()
                .map(|b| Bounds::new(b.origin + origin, b.size))
                .collect()
        };
        // The opening is this frame's, not a snapshot from the slot's shape:
        // a scroll or a reflow between the two would otherwise leave the
        // carry's origin and the drag frame on different rows (QA 73's one
        // origin). The pinned words move with it; a cross-block carry still
        // follows the pointer, only its opening origin is rebased.
        if let Some(gap) = gap_rects.first() {
            carry.gap_origin = gap.origin;
            if carry.key.3 {
                carry.origin = gap.origin;
            }
        }
        // A pinned same-block carry paints in the opening; its layer is the
        // words' own bounds, not pointer - grab.
        let carried_bounds = if carry.key.3 && !carry.words.is_empty() {
            let mut b: Option<Bounds<Pixels>> = None;
            for i in 0..carry.words.len() {
                let p = carry.word_at(i);
                let r = Bounds::new(p, size(carry.words[i].width, carry.line_height));
                b = Some(b.map_or(r, |b| {
                    Bounds::from_corners(
                        point(b.left().min(r.left()), b.top().min(r.top())),
                        point(b.right().max(r.right()), b.bottom().max(r.bottom())),
                    )
                }));
            }
            b.unwrap_or_else(|| self.carried_bounds_for(at, win))
        } else {
            self.carried_bounds_for(at, win)
        };
        debug_assert!(
            self.pos_at_drag(at).is_none_or(|(p, _)| p.block == block),
            "the slot's block and the hit test must agree"
        );
        // The caret is exact on the rows the last frame built; the gap was just re-targeted for
        // this pointer, so on the frame after a move the two are one frame apart by design (the
        // slot wraps to a new row, a scroll lands, phase 2b's window skips overdraw rows). Check
        // the shared origin only once a frame has drawn for this very pointer: a fresh move is
        // the one-frame skew, not a bug.
        let settled_pointer = self
            .text_drag
            .as_ref()
            .and_then(|d| d.frame.as_ref())
            .is_some_and(|f| f.pointer == at);
        if settled_pointer {
            let cache = self.cache.borrow();
            if let (Some(l), Some(gap)) = (cache.get(&target.block), gap_rects.first()) {
                let ri = l.row_index_for_caret(byte_offset, true);
                if l.window_range().contains(&ri) {
                    let caret = l.position_at_row_end(byte_offset);
                    let dy = gap.top() - caret.y;
                    let at_caret = (gap.left() - caret.x).abs() <= px(0.5);
                    let at_column = (gap.left() - l.bounds.left()).abs() <= px(0.5);
                    debug_assert!(
                        (at_caret || at_column)
                            && (dy.abs() <= px(2.5) || (dy - l.line_height).abs() <= px(2.5)),
                        "the gap and the caret must share one origin: gap {gap:?} caret {caret:?}"
                    );
                }
            }
        }
        if let Some(d) = self.text_drag.as_mut() {
            d.frame = Some(DragFrame {
                pointer: at,
                grab: d.grab,
                block,
                slot,
                byte_offset,
                target,
                gap_rects,
                carried_bounds,
                carry,
            });
            d.window_size = win.size;
        }
    }

    /// The run's bytes in the source block, ordered.
    fn ordered_run(source: Selection) -> Range<usize> {
        let a = source.anchor.offset.min(source.head.offset);
        let b = source.anchor.offset.max(source.head.offset);
        a..b
    }

    /// The same-block held frame for `slot`: apply the real move to a copy and
    /// shape both its result and the source-closed paragraph. `None` when the
    /// move is refused (the caller keeps the last frame).
    fn preview_frame_at(
        &self,
        source: Selection,
        slot: Pos,
        provisional: bool,
    ) -> Option<PreviewFrame> {
        let plan = self
            .core
            .plan_move_frame((source.anchor, source.head), slot)?;
        let id = source.anchor.block;
        let text = plan.blocks.iter().find(|b| b.id == id)?.text.clone();
        let carried = plan.carried.iter().find(|(b, _)| *b == id)?.1.clone();
        if carried.is_empty() {
            return None;
        }
        let stable = plan.stable.iter().find(|(b, _)| *b == id)?.1.clone();
        let raw = Self::ordered_run(source);
        let len = self.core.len_of(id);
        let run = raw.start.min(len)..raw.end.min(len);
        let seam = stable.len() as isize - len as isize + (run.end - run.start) as isize;
        let (insert_at, insert_len) = insertion_of(&stable.text, &text.text, &carried);
        Some(PreviewFrame {
            home: false,
            block: id,
            slot,
            stable,
            text,
            carried: carried.clone(),
            run,
            seam,
            insert_at,
            insert_len,
            provisional,
            mark_sources: Vec::new(),
            tints: vec![carried.clone()],
            cross_target: false,
            plan: Some(Rc::new(plan)),
        })
    }

    /// The post-move blocks from one plan: one frame per block, in document
    /// order. There is no separate source/target pair and no `\n` splice, so
    /// the held list is the value the drop commits.
    fn cross_frames(
        &self,
        source: Selection,
        slot: Pos,
        moved: &Rc<MoveFrame>,
    ) -> Vec<PreviewFrame> {
        let src = source.anchor.block;
        let run = Self::ordered_run(source);
        let src_doc = self.core.text_of(src).cloned().unwrap_or_default();
        let src_stable = moved
            .stable
            .iter()
            .find(|(id, _)| *id == src)
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        let src_run = run.start.min(src_doc.text.len())..run.end.min(src_doc.text.len());
        let src_seam = src_stable.len() as isize - src_doc.text.len() as isize
            + (src_run.end - src_run.start) as isize;
        moved
            .blocks
            .iter()
            .map(|block| {
                let (stable, is_target) = if block.id == src {
                    (src_stable.clone(), false)
                } else if block.id == slot.block {
                    (
                        self.core.text_of(slot.block).cloned().unwrap_or_default(),
                        true,
                    )
                } else {
                    (block.text.clone(), true)
                };
                let carried = moved
                    .carried
                    .iter()
                    .find(|(id, _)| *id == block.id)
                    .map(|(_, range)| range.clone())
                    .unwrap_or(0..0);
                // Marks come from wherever this block's words can have stood.
                let mut mark_sources: Vec<BlockId> = Vec::new();
                // The carried ones first, the order the drop leaves them in.
                for id in [src, source.head.block, slot.block, block.id] {
                    if self.core.text_of(id).is_some() && !mark_sources.contains(&id) {
                        mark_sources.push(id);
                    }
                }
                // A paragraph moved whole is still this block: it reads as it
                // stands, tinted, where the drop puts it.
                if !carried.is_empty() && moved.stable.iter().all(|(id, _)| *id != block.id) {
                    return PreviewFrame {
                        slot,
                        tints: vec![carried],
                        mark_sources,
                        plan: Some(moved.clone()),
                        ..unmoved_frame(block.id, block.text.clone())
                    };
                }
                let (insert_at, insert_len) = if is_target && block.id != src {
                    insertion_of(&stable.text, &block.text.text, &carried)
                } else {
                    (0, 0)
                };
                PreviewFrame {
                    block: block.id,
                    slot,
                    stable,
                    text: block.text.clone(),
                    carried: carried.clone(),
                    run: run.clone(),
                    seam: if block.id == src { src_seam } else { 0 },
                    insert_at,
                    insert_len,
                    provisional: false,
                    home: false,
                    mark_sources,
                    tints: if carried.is_empty() {
                        Vec::new()
                    } else {
                        vec![carried]
                    },
                    cross_target: is_target,
                    plan: Some(moved.clone()),
                }
            })
            .collect()
    }

    /// The generation of the held picture, or 0 when the rows show the note.
    pub(super) fn held_generation(&self) -> u64 {
        self.text_drag
            .as_ref()
            .and_then(|d| d.cross.as_ref())
            .filter(|c| {
                c.plan
                    .as_ref()
                    .is_some_and(|p| p.generation == self.core.generation)
            })
            .and_then(|c| c.view.as_ref())
            .map_or(0, |v| v.0.generation)
    }

    /// Runs `f` with the held picture in the note's place, so that the rows and
    /// the hit test read one document. The note is put back before this returns.
    pub(super) fn with_held<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.held_generation() == 0 {
            return f(self);
        }
        let Some(mut view) = self
            .text_drag
            .as_mut()
            .and_then(|d| d.cross.as_mut())
            .and_then(|c| c.view.take())
        else {
            return f(self);
        };
        std::mem::swap(&mut self.core, &mut view.0);
        let out = f(self);
        std::mem::swap(&mut self.core, &mut view.0);
        if let Some(c) = self.text_drag.as_mut().and_then(|d| d.cross.as_mut()) {
            c.view = Some(view);
        }
        out
    }

    /// The run `source` covers, start first.
    fn drag_run(&self, source: Selection) -> Run {
        let (start, end) = self.core.order(source.anchor, source.head);
        Run { start, end }
    }

    /// The run's own blocks ([`drag_rows::whole_rows`]): those of the held picture, or of
    /// the note.
    pub(super) fn run_blocks(&self, held: bool) -> Vec<BlockId> {
        let Some(d) = self.text_drag.as_ref() else {
            return Vec::new();
        };
        if d.source.anchor.block == d.source.head.block {
            return Vec::new();
        }
        match d.cross.as_ref().and_then(|c| c.plan.as_ref()) {
            Some(plan) if held => plan.carried.iter().map(|(id, _)| *id).collect(),
            _ if held => Vec::new(),
            _ => drag_rows::whole_rows(&self.core, self.drag_run(d.source)),
        }
    }

    /// Takes in the rows the page has just painted, for [`Self::cross_slot_at`].
    pub(super) fn record_drag_rows(&mut self, window: &Window) {
        let generation = self.core.generation;
        let Some((source, mut rows)) = self
            .text_drag
            .as_mut()
            .filter(|d| d.doc_generation == generation)
            .map(|d| (d.source, std::mem::take(&mut d.rows)))
        else {
            return;
        };
        let held = self.drag_run(source);
        let painted = self.held_generation() != 0;
        let cross = self.text_drag.as_ref().and_then(|d| d.cross.as_ref());
        let (shown, carried) = match cross.and_then(|c| Some((c.view.as_ref()?, c.plan.as_ref()?)))
        {
            Some((view, plan)) if painted => (
                &*view.0,
                plan.carried.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            ),
            _ => (&self.core, Vec::new()),
        };
        rows.record(self, shown, &carried, held, window);
        if let Some(d) = self.text_drag.as_mut() {
            d.rows = rows;
        }
    }

    /// The place in the note under the pointer, read in the note without the run: between
    /// paragraphs for a run over several, else the word edge nearest the pointer on its line.
    /// A pointer back at its press is home.
    fn cross_slot_at(&self, at: Point<Pixels>) -> Option<Pos> {
        let d = self.text_drag.as_ref()?;
        let back = at - d.press + point(px(0.), self.page.scroll_top_px() - d.press_scroll);
        if back.magnitude() <= home_slop() {
            return None;
        }
        if d.source.anchor.block != d.source.head.block {
            return d.rows.between(self, at);
        }
        let (id, layout, within) = d.rows.line(self, at)?;
        let offset = self.edge_near(&layout, self.core.text_of(id)?, within, None)?;
        Some(Pos::new(id, offset))
    }

    fn start_cross_preview(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((source, grab, old)) = self
            .text_drag
            .as_ref()
            .map(|d| (d.source, d.grab, d.cross.as_ref().and_then(|c| c.slot)))
        else {
            return false;
        };
        let run = Self::ordered_run(source);
        let slot = self.cross_slot_at(at);
        // The rows already show this slot: only the copy under the pointer moves, so a
        // move inside it plans nothing and copies nothing.
        let shown = self.held_generation() != 0;
        if let Some(d) = self.text_drag.as_mut()
            && let Some(c) = d.cross.as_mut()
            && c.slot == slot
            && (slot.is_none() || shown)
        {
            (c.fold_from, c.fold_at) = (at - grab, motion::now());
            d.at = at;
            cx.notify();
            return slot.is_some();
        }
        let plan = slot
            .and_then(|s| self.core.plan_move_frame((source.anchor, source.head), s))
            .map(Rc::new);
        let view = plan
            .as_ref()
            .and_then(|p| self.core.after_move(p))
            .map(|mut held| {
                // A generation of its own, so what is cached for the note is not read
                // for the picture, nor the other way.
                self.held_seq += 1;
                held.generation = (1 << 63) | self.held_seq;
                HeldView(Box::new(held))
            });
        // A refused place puts everything back.
        let slot = slot.filter(|_| plan.is_some());
        let run_text = plan
            .as_ref()
            .map(|m| {
                m.carried
                    .iter()
                    .filter_map(|(id, range)| {
                        m.blocks
                            .iter()
                            .find(|b| b.id == *id)
                            .and_then(|b| b.text.text.get(range.clone()))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_else(|| {
                // No slot: the copy under the pointer holds the selected words,
                // every paragraph of them.
                if source.anchor.block != source.head.block {
                    return self.core.selected_text();
                }
                self.core
                    .text_of(source.anchor.block)
                    .map(|t| t.slice(run.clone()).plain_text())
                    .unwrap_or_default()
            });
        let frames = plan
            .as_ref()
            .zip(slot)
            .map(|(m, s)| self.cross_frames(source, s, m))
            .unwrap_or_default();
        // Capture each held block's pre-cross words once — source rules for
        // the source block, untouched-document rules for targets — before
        // the state swap below. Slot changes retarget from the last painted
        // places; nothing re-snapshots on a retarget.
        self.capture_preview_glide(source, source.anchor.block);
        for f in &frames {
            if f.block != source.anchor.block && self.core.text_of(f.block).is_some() {
                self.capture_target_glide(f.block);
            }
        }
        let inserted: Vec<BlockId> = frames
            .iter()
            .filter(|f| self.core.text_of(f.block).is_none())
            .map(|f| f.block)
            .collect();
        let changed = old != slot;
        let (fold_from, fold_at) = (at - grab, motion::now());
        // A block the move makes is new in every plan. It takes over the glide of
        // the one it replaces, so the rows below do not start again from nothing.
        let made = |frames: &[PreviewFrame]| -> Vec<BlockId> {
            frames
                .iter()
                .map(|f| f.block)
                .filter(|id| self.core.text_of(*id).is_none())
                .collect()
        };
        let before = self
            .text_drag
            .as_ref()
            .and_then(|d| d.cross.as_ref())
            .map(|c| made(&c.frames))
            .unwrap_or_default();
        let after = made(&frames);
        let Some(d) = self.text_drag.as_mut() else {
            return false;
        };
        for (old, new) in before.into_iter().zip(after) {
            d.rename_glide(old, new);
        }
        d.cross = Some(CrossDrag {
            view,
            frames: frames.clone(),
            slot,
            source: source.anchor.block,
            run,
            run_text,
            fold_from,
            fold_at,
            plan,
        });
        d.at = at;
        d.phase = Phase::Moving;
        d.target = slot;
        d.preview = None;
        let keep: Vec<BlockId> = frames.iter().map(|f| f.block).collect();
        d.drop_glides_except(&keep);
        for f in &frames {
            let g = d.glide_entry(f.block).clone();
            let mut gb = g.borrow_mut();
            if inserted.contains(&f.block) && !gb.source_ready {
                // A split-inserted block has no document row to capture:
                // no word legs, only its height leg from zero.
                gb.capture_source(Vec::new(), px(0.), false);
            }
            gb.set_frame(f.clone());
        }
        d.reflow = None;
        d.frame = None;
        d.gap_reflow = None;
        d.closing_gap = None;
        d.carried = None;
        d.inline = false;
        d.shape_calls += u32::from(changed && !frames.is_empty());
        self.menu = None;
        self.slash = None;
        self.toolbar_hidden = true;
        let _ = window;
        cx.notify();
        !frames.is_empty()
    }

    /// Whether a run from one paragraph is still over it: that keeps the preview inside it.
    fn pointer_on_source(&self, at: Point<Pixels>) -> bool {
        self.text_drag.as_ref().is_some_and(|d| {
            d.source.anchor.block == d.source.head.block
                && d.rows.over_paragraph(d.source.anchor.block, at)
        })
    }

    /// The nearest word edge to `at` on the pointer's row of `l`, in the
    /// bytes of `text`. Past a row's end it is that row's end; below the last
    /// row it is the last row's (owner decision 4). `old` keeps the slot until
    /// the pointer is more than a pixel closer to another edge.
    /// Window pointer -> the stable layout's paragraph coordinates. One space
    /// for the slop and the edge lookup; a deferred re-read makes the layout
    /// fresh, so the pointer needs nothing else (no second scroll rebase).
    fn slot_para(&self, at: Point<Pixels>, l: &TextLayout) -> Point<Pixels> {
        at - l.bounds.origin
    }

    fn edge_near(
        &self,
        l: &TextLayout,
        text: &RichText,
        p: Point<Pixels>,
        old: Option<usize>,
    ) -> Option<usize> {
        let height = l.bounds.size.height;
        let y = p.y.clamp(px(0.), height - px(0.5));
        let row = l.row_at_y(y);
        let range = l.row_range(row)?;
        let points = self.text_drag.as_ref()?.drop_points(text);
        let from = points.partition_point(|&o| o < range.start);
        let to = points.partition_point(|&o| o <= range.end);
        let edges = points.get(from..to).filter(|e| !e.is_empty())?;
        let origin_x = l.bounds.origin.x;
        let x_of = |o: usize| {
            if o == range.end {
                l.position_at_row_end(o).x - origin_x
            } else {
                l.position_for(o).x - origin_x
            }
        };
        let mut best = edges[0];
        let mut best_d = (x_of(best) - p.x).abs();
        for &o in &edges[1..] {
            let d = (x_of(o) - p.x).abs();
            if d < best_d {
                best = o;
                best_d = d;
            }
        }
        if let Some(old) = old
            && edges.contains(&old)
            && (x_of(old) - p.x).abs() <= best_d + px(1.)
        {
            return Some(old);
        }
        Some(best)
    }

    /// The drop slot for the held same-block preview: home inside the gesture slop, else the
    /// stable layout's word edge under the pointer. The run's own seam is home, and a slot the
    /// move refuses is home too — never the neighbouring edge a fallback would pick.
    fn preview_slot_at(&self, at: Point<Pixels>, keep_old: bool) -> Option<Slot> {
        let d = self.text_drag.as_ref()?;
        let p = d.preview.as_ref()?;
        let cache = self.cache.borrow();
        let l = cache.get(&p.block)?;
        let pp = self.slot_para(at, l);
        if (pp - d.press_para).magnitude() <= home_slop() {
            return Some(Slot::Home);
        }
        let pp = point(pp.x, pp.y - d.rows.grab());
        let old = keep_old.then(|| p.real_to_stable(p.slot.offset));
        let stable = self.edge_near(l, &p.stable, pp, old)?;
        let real = p.stable_to_real(stable);
        if p.home_edge(stable) || (real >= p.run.start && real <= p.run.end) {
            return Some(Slot::Home);
        }
        let pos = Pos::new(p.block, real);
        if self
            .core
            .can_move_range((d.source.anchor, d.source.head), pos)
        {
            Some(Slot::At(pos))
        } else {
            Some(Slot::Home)
        }
    }

    /// A first slot for the lift, from the pre-lift layout: home inside the gesture slop or on
    /// the run's own seam (the edges the move refuses), else the pointer's word edge when the
    /// move accepts it. The next frame replaces it with the stable layout's slot.
    fn preview_provisional_slot(&self, at: Point<Pixels>) -> Option<Slot> {
        let d = self.text_drag.as_ref()?;
        let source = d.source;
        let block = source.anchor.block;
        if block != source.head.block {
            return None;
        }
        let cache = self.cache.borrow();
        let l = cache.get(&block)?;
        let pp = self.slot_para(at, l);
        if (pp - d.press_para).magnitude() <= home_slop() {
            return Some(Slot::Home);
        }
        let pp = point(pp.x, pp.y - d.rows.grab());
        let rich = self.core.text_of(block)?;
        let text = rich.text.as_str();
        let len = text.len();
        let s = source.anchor.offset.min(source.head.offset).min(len);
        let e = source.anchor.offset.max(source.head.offset).min(len);
        if let Some(o) = self.edge_near(l, rich, pp, None) {
            // The run's own place, and the spaces the source seam joins to its neighbours,
            // are home: no move, not the nearest accepted neighbour.
            let at_run = o >= s && o <= e;
            let space_before = o < s
                && text
                    .get(o..s)
                    .is_some_and(|w| w.chars().all(char::is_whitespace));
            let space_after = o > e
                && text
                    .get(e..o)
                    .is_some_and(|w| w.chars().all(char::is_whitespace));
            let pos = Pos::new(block, o);
            if !(at_run || space_before || space_after)
                && self.core.can_move_range((source.anchor, source.head), pos)
            {
                return Some(Slot::At(pos));
            }
            return Some(Slot::Home);
        }
        Some(Slot::Home)
    }

    /// Any accepted destination: only its source side is read (the stable paragraph the slot
    /// hit test uses), so any accepted slot serves home's. None when the run is the whole block.
    fn far_slot(&self, source: Selection) -> Option<Pos> {
        let id = source.anchor.block;
        let len = self.core.len_of(id);
        [Pos::new(id, len), Pos::new(id, 0)]
            .into_iter()
            .find(|to| self.core.can_move_range((source.anchor, source.head), *to))
    }

    /// The home frame: the document's own paragraph with the run tinted where it was, and the
    /// paragraph without the run as the stable companion the slot hit test reads.
    fn home_preview_frame(&self, source: Selection, provisional: bool) -> Option<PreviewFrame> {
        let id = source.anchor.block;
        if id != source.head.block {
            return None;
        }
        let text = self.core.block(id)?.text.clone();
        let len = self.core.len_of(id);
        let raw = Self::ordered_run(source);
        let run = raw.start.min(len)..raw.end.min(len);
        let stable = self
            .far_slot(source)
            .and_then(|far| self.core.plan_move_frame((source.anchor, source.head), far))
            .and_then(|p| {
                p.stable
                    .iter()
                    .find(|(b, _)| *b == id)
                    .map(|(_, t)| t.clone())
            })
            // The run is the whole block: no move exists, so every edge is home anyway.
            .unwrap_or_else(|| text.clone());
        let seam = stable.len() as isize - len as isize + (run.end - run.start) as isize;
        Some(PreviewFrame {
            block: id,
            slot: Pos::new(id, run.start),
            stable,
            text,
            carried: run.clone(),
            run: run.clone(),
            seam,
            insert_at: 0,
            insert_len: 0,
            provisional,
            home: true,
            mark_sources: Vec::new(),
            tints: vec![run.clone()],
            cross_target: false,
            plan: None,
        })
    }

    /// The frame for a slot: home's own paragraph, or the drop's paragraph at an aimed edge.
    fn frame_for_slot(
        &self,
        source: Selection,
        slot: Slot,
        provisional: bool,
    ) -> Option<PreviewFrame> {
        match slot {
            Slot::Home => self.home_preview_frame(source, provisional),
            Slot::At(pos) => self.preview_frame_at(source, pos, provisional),
        }
    }

    /// The words the preview's glide starts from: the pre-lift paragraph's
    /// painted units, or, when the pointer comes back from the cross-block
    /// carry, the carry's own words at the pointer.
    fn capture_preview_glide(&mut self, source: Selection, block: BlockId) {
        if self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.glide_for(block).is_some())
        {
            return;
        }
        let run = if source.anchor.offset <= source.head.offset {
            source.anchor.offset..source.head.offset
        } else {
            source.head.offset..source.anchor.offset
        };
        let (height, words) = {
            let Some(d) = self.text_drag.as_ref() else {
                return;
            };
            let cache = self.cache.borrow();
            let Some(l) = cache.get(&block) else {
                return;
            };
            let Some(rich) = self.core.text_of(block) else {
                return;
            };
            let text = rich.text.as_str();
            if l.lines.len() != 1 || text.contains('\n') || text.contains('\u{fffc}') {
                return;
            }
            let line = &l.lines[0].1.unwrapped_layout;
            let units = text_reflow::units_painted(text, line, l, run.clone());
            let mut words = Vec::with_capacity(units.len());
            let carry = d
                .carried
                .as_ref()
                .zip(d.frame.as_ref())
                .filter(|_| d.phase == Phase::Moving && d.preview.is_none());
            if let Some((_carried, fr)) = carry {
                // The source paragraph paints the stable words; the carried
                // words are the run's glyphs under the pointer, not the hidden
                // source place. Start each word where its glyph is painted.
                for u in units {
                    if u.range.start >= run.start && u.range.end <= run.end {
                        continue;
                    }
                    let word = trim_ws(text, u.range.clone());
                    words.push(SourceWord {
                        word,
                        place: u.at,
                        y: f32::from(u.at.y),
                    });
                }
                let origin = l.bounds.origin;
                for (i, w) in fr.carry.words.iter().enumerate() {
                    let place = fr.carry.word_at(i) - origin;
                    let range = run.start + w.range.start..run.start + w.range.end;
                    words.push(SourceWord {
                        word: range,
                        place,
                        y: f32::from(place.y),
                    });
                }
            } else {
                for u in units {
                    let word = trim_ws(text, u.range.clone());
                    words.push(SourceWord {
                        word,
                        place: u.at,
                        y: f32::from(u.at.y),
                    });
                }
            }
            (l.bounds.size.height, words)
        };
        if let Some(d) = self.text_drag.as_mut() {
            let g = d.glide_entry(block).clone();
            g.borrow_mut().capture_source(words, height, false);
        }
    }

    /// A cross target's glide starts from its untouched painted words: no
    /// run words exist there yet, and `prepare` classifies its stable words
    /// by identity through the frame's insertion point.
    fn capture_target_glide(&mut self, block: BlockId) {
        if self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.glide_for(block).is_some())
        {
            return;
        }
        let (height, words) = {
            let cache = self.cache.borrow();
            let Some(l) = cache.get(&block) else {
                return;
            };
            let Some(rich) = self.core.text_of(block) else {
                return;
            };
            let text = rich.text.as_str();
            if l.lines.len() != 1 || text.contains('\n') || text.contains('\u{fffc}') {
                return;
            }
            let line = &l.lines[0].1.unwrapped_layout;
            let units = text_reflow::units_painted(text, line, l, 0..0);
            let words = units
                .iter()
                .map(|u| SourceWord {
                    word: trim_ws(text, u.range.clone()),
                    place: u.at,
                    y: f32::from(u.at.y),
                })
                .collect();
            (l.bounds.size.height, words)
        };
        if let Some(d) = self.text_drag.as_mut() {
            let g = d.glide_entry(block).clone();
            g.borrow_mut().capture_source(words, height, true);
        }
    }

    /// Begin (or return to) the same-block preview at `at`; true when it is
    /// painted. The first frame uses the pre-lift slot, then the stable cache's.
    fn start_preview(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((source, slot)) = self.text_drag.as_ref().and_then(|d| {
            (d.phase == Phase::Moving || d.phase == Phase::Armed)
                .then_some(d.source)
                .and_then(|s| {
                    if s.anchor.block != s.head.block {
                        return None;
                    }
                    d.preview
                        .as_ref()
                        .map(|p| if p.home { Slot::Home } else { Slot::At(p.slot) })
                        .or_else(|| self.preview_provisional_slot(at))
                        .map(|slot| (s, slot))
                })
        }) else {
            return false;
        };
        self.capture_preview_glide(source, source.anchor.block);
        let Some(frame) = self.frame_for_slot(source, slot, true) else {
            return false;
        };
        let look_key = self.look_key(frame.block);
        let Some(d) = self.text_drag.as_mut() else {
            return false;
        };
        d.cross = None;
        d.drop_glides_except(&[frame.block]);
        let g = d.glide_entry(frame.block).clone();
        g.borrow_mut().set_frame(frame.clone());
        d.at = at;
        d.phase = Phase::Moving;
        d.target = match slot {
            Slot::At(pos) => Some(pos),
            Slot::Home => None,
        };
        d.preview = Some(frame);
        d.look_read = look_key;
        d.reflow = None;
        d.gap_reflow = None;
        d.closing_gap = None;
        d.carried = None;
        d.frame = None;
        d.inline = false;
        d.shape_calls += 1;
        self.menu = None;
        self.slash = None;
        self.toolbar_hidden = true;
        self.schedule_preview_refresh(window, cx);
        cx.notify();
        true
    }

    /// One frame after the preview element cached the stable layout, replace
    /// the provisional slot with the stable layout's. One shape per change.
    fn refresh_preview_slot(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, source, provisional)) = self
            .text_drag
            .as_ref()
            .and_then(|d| d.preview.as_ref().map(|p| (d.at, d.source, p.provisional)))
        else {
            return;
        };
        if !self.pointer_on_source(at) {
            return;
        }
        let Some(slot) = self.preview_slot_at(at, false) else {
            return;
        };
        let now = self.text_drag.as_ref().and_then(|d| {
            d.preview
                .as_ref()
                .map(|p| if p.home { Slot::Home } else { Slot::At(p.slot) })
        });
        if !provisional && now == Some(slot) {
            return;
        }
        let Some(frame) = self.frame_for_slot(source, slot, false) else {
            return;
        };
        let look_key = self.look_key(frame.block);
        if let Some(d) = self.text_drag.as_mut() {
            let g = d.glide_entry(frame.block).clone();
            g.borrow_mut().set_frame(frame.clone());
            d.preview = Some(frame);
            d.target = match slot {
                Slot::At(pos) => Some(pos),
                Slot::Home => None,
            };
            d.shape_calls += 1;
            d.look_read = look_key;
        }
        cx.notify();
    }

    /// The preview element's stable layout is cached one frame after the frame
    /// that starts it; this callback reads it then.
    fn schedule_preview_refresh(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ed = cx.entity();
        window.on_next_frame(move |window, cx| {
            ed.update(cx, |e, cx| e.refresh_preview_slot(window, cx));
        });
    }

    /// Leave the preview for main's cross-block carry when the pointer moves
    /// off the paragraph. The preview paints the source closed; the old
    /// overlay carries the run. Returning re-enters `start_preview`.
    fn start_legacy_carry(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((source, press)) = self.text_drag.as_ref().map(|d| (d.source, d.press)) else {
            return false;
        };
        let reflow = (source.anchor.block == source.head.block)
            .then(|| Reflow::start(self, source.anchor.block, source, press))
            .flatten();
        let carried = self.selection_carried();
        let Some(d) = self.text_drag.as_mut() else {
            return false;
        };
        d.preview = None;
        for (_, g) in d.preview_glides.drain(..) {
            g.borrow_mut().clear_plain();
        }
        d.target = None;
        d.frame = None;
        d.gap_reflow = None;
        d.closing_gap = None;
        d.reflow = reflow;
        d.carried = carried;
        d.inline = false;
        let _ = (window, cx);
        true
    }

    /// While the pointer is on the source paragraph: update the preview's one
    /// slot (shaping only on a slot change) and return true; off it, switch to
    /// the old cross-block carry and return false so the old path runs.
    fn update_preview_target(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((source, active)) = self
            .text_drag
            .as_ref()
            .map(|d| (d.source, d.preview.is_some()))
        else {
            return false;
        };
        let cross_active = self.text_drag.as_ref().is_some_and(|d| d.cross.is_some());
        let on_source = self.pointer_on_source(at);
        if source.anchor.block != source.head.block || cross_active || !on_source {
            if on_source {
                self.start_preview(at, window, cx);
            } else {
                self.start_cross_preview(at, window, cx);
            }
            return true;
        }
        if !active {
            return self.start_preview(at, window, cx);
        }
        let Some(slot) = self.preview_slot_at(at, false) else {
            return true;
        };
        let changed = self.text_drag.as_ref().and_then(|d| {
            d.preview.as_ref().map(|p| {
                p.provisional
                    || if p.home {
                        slot != Slot::Home
                    } else {
                        slot != Slot::At(p.slot)
                    }
            })
        });
        if changed == Some(true)
            && let Some(frame) = self.frame_for_slot(source, slot, false)
            && let Some(d) = self.text_drag.as_mut()
        {
            let g = d.glide_entry(frame.block).clone();
            g.borrow_mut().set_frame(frame.clone());
            d.preview = Some(frame);
            d.target = match slot {
                Slot::At(pos) => Some(pos),
                Slot::Home => None,
            };
            d.shape_calls += 1;
            cx.notify();
        }
        true
    }

    /// A key before a possible drag has moved finishes the press as a click:
    /// the caret lands at the press point and no run stays armed. This is what
    /// a mouse up does on a platform that delivered it late.
    pub(super) fn settle_armed_text_drag(&mut self, cx: &mut Context<Self>) {
        if !self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.phase == Phase::Armed)
        {
            return;
        }
        let Some(d) = self.text_drag.take() else {
            return;
        };
        if let Some((p, row_end)) = self.pos_at(d.press) {
            self.set_caret_at(p, row_end, false);
        }
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        self.selecting = None;
        cx.notify();
    }

    /// A new press or selection during a glide home: the landing ends at once
    /// and the next frame paints the settled layout. Hit tests already read the
    /// settled cache; this removes the painted table.
    pub(super) fn end_text_landing(&mut self) {
        for l in self.text_landings.drain(..) {
            let mut g = l.glide.borrow_mut();
            g.snap_units();
            g.landing = false;
        }
    }

    /// The block's text with the run back at its source seam: the glide home's
    /// target frame after a cancel.
    fn source_preview_frame(&self, p: &PreviewFrame) -> Option<PreviewFrame> {
        let text = self.core.text_of(p.block)?.clone();
        let run = p.run.clone();
        let carried = run.clone();
        let stable = p.stable.clone();
        let (insert_at, insert_len) = insertion_of(&stable.text, &text.text, &carried);
        let seam =
            stable.text.len() as isize - text.text.len() as isize + (run.end - run.start) as isize;
        Some(PreviewFrame {
            home: false,
            block: p.block,
            slot: Pos::new(p.block, run.start),
            stable,
            text,
            carried: carried.clone(),
            run: run.clone(),
            seam,
            insert_at,
            insert_len,
            provisional: false,
            mark_sources: Vec::new(),
            tints: vec![run.clone()],
            cross_target: false,
            plan: None,
        })
    }

    /// The frame a cancelled block glides home to: the source block gets the
    /// run back at its seam; every other held block returns to its document
    /// text (the run's words there simply leave with the fold).
    fn cancel_frame_for(&self, p: &PreviewFrame, source: BlockId) -> Option<PreviewFrame> {
        if p.block == source && !p.cross_target {
            return self.source_preview_frame(p);
        }
        let text = self.core.text_of(p.block)?.clone();
        Some(unmoved_frame(p.block, text))
    }

    /// Continue one held frame's painted words to the drop's text (`home`
    /// false) or back to the document (`home` true), per held block. The
    /// drag state is already gone; each landing owns its table snapshot.
    fn start_drag_landing(
        &mut self,
        preview: &PreviewFrame,
        glide: &Rc<RefCell<PreviewGlide>>,
        home: bool,
        source: BlockId,
    ) {
        let target = if home {
            self.cancel_frame_for(preview, source)
        } else {
            Some(preview.clone())
        };
        let Some(frame) = target else {
            return;
        };
        glide.borrow_mut().begin_landing(frame);
        self.text_landings.retain(|l| l.block != preview.block);
        self.text_landings.push(TextLanding {
            block: preview.block,
            glide: glide.clone(),
        });
    }

    /// Pointer up (or a cancel with `None`). A valid target is one edit; an
    /// armed press that never moved collapses to a caret. The target is the
    /// same stable slot the gap showed, not a second hit test on the moved
    /// words.
    pub(crate) fn drop_text_drag(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.phase == Phase::Moving && d.doc_generation != self.core.generation)
        {
            return self.cancel_text_drag_now(window, cx);
        }
        let phase = self.text_drag.as_ref().map(|d| d.phase);
        let target = match phase {
            Some(Phase::Moving) => {
                let Some(d) = self.text_drag.as_ref() else {
                    return;
                };
                // The same-block preview's one slot, verbatim: never a second
                // hit test on the moved words. Otherwise main's cross-block gap.
                if let Some(p) = d.preview.as_ref() {
                    if p.home {
                        // Home is not a move: the release edits nothing at all.
                        None
                    } else {
                        Some(p.slot)
                    }
                } else if let Some(c) = d.cross.as_ref() {
                    c.slot
                } else {
                    d.frame.as_ref().map(|f| f.target)
                }
            }
            _ => None,
        };
        let Some(d) = self.text_drag.take() else {
            return;
        };
        let landings = d.held_landings();
        let landing_source = d.source.anchor.block;
        self.touch_lift = false;
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        if let Some(at) = at {
            if d.phase == Phase::Armed {
                if let Some((p, row_end)) = self.pos_at(at) {
                    self.set_caret_at(p, row_end, false);
                }
            } else if let Some(target) = target {
                let source = (d.source.anchor, d.source.head);
                if !self.core.can_move_range(source, target) {
                    // The gap stays at the word edge the pointer showed; a
                    // refused drop cancels instead of jumping to another slot.
                    for (frame, glide) in &landings {
                        self.start_drag_landing(frame, glide, true, landing_source);
                    }
                    cx.notify();
                } else {
                    let stored = d
                        .preview
                        .as_ref()
                        .and_then(|p| p.plan.clone())
                        .or_else(|| d.cross.as_ref().and_then(|c| c.plan.clone()));
                    let move_info = stored.as_ref().and_then(|frame| {
                        let src = d.source.anchor.block;
                        let old = self.core.text_of(src)?.text.clone();
                        let carried = if src == d.source.head.block {
                            frame
                                .carried
                                .iter()
                                .find(|(id, _)| *id == src)
                                .or_else(|| frame.carried.first())
                        } else {
                            frame
                                .carried
                                .iter()
                                .find(|(id, _)| *id != src)
                                .or_else(|| frame.carried.first())
                        }?;
                        let new = frame
                            .blocks
                            .iter()
                            .find(|b| b.id == carried.0)?
                            .text
                            .plain_text();
                        Some(MovedRun {
                            old,
                            run: Self::ordered_run(d.source),
                            new,
                            carried: carried.1.clone(),
                            old_md: String::new(),
                            frame: Some(MoveFrame::clone(frame)),
                            block: src,
                            marks: Vec::new(),
                            remapped: Vec::new(),
                            painted: Vec::new(),
                        })
                    });
                    let mut move_info = move_info;
                    if let (Some(info), Some(frame)) = (move_info.as_mut(), stored.as_ref()) {
                        let drawn = self.margin.by_block.iter().flat_map(|(block, marks)| {
                            marks
                                .iter()
                                .map(move |m| (*block, &m.ann, &m.range, &m.quote))
                        });
                        let unshown = self.margin.unshown.iter();
                        let unshown = unshown.map(|(block, a, r, q)| (*block, a, r, q));
                        for (block, ann, was, words) in drawn.chain(unshown) {
                            let block = delu_doc::model::BlockId(block);
                            // As painting has it: a range that typing has pushed off its words
                            // says nothing about where they are.
                            let text = self.core.text_of(block);
                            if text.and_then(|t| t.text.get(was.clone())) != Some(words.as_str()) {
                                continue;
                            }
                            if block == info.block {
                                info.painted.push((ann.clone(), was.clone()));
                            }
                            let mapped = frame.map.mark_range(block, was.clone());
                            if let Some((new_block, range)) = mapped
                                && let Some(text) = frame.blocks.iter().find(|b| b.id == new_block)
                                && let Some(quote) = text.text.text.get(range.clone())
                            {
                                info.remapped.push((
                                    ann.clone(),
                                    quote.to_owned(),
                                    text.text.text[..range.start].to_owned(),
                                    text.text.text[range.end..].to_owned(),
                                ));
                            }
                        }
                    }
                    let moved = match stored {
                        Some(frame) => self.core.commit_move_frame(&frame),
                        None if d.source.anchor.block != d.source.head.block => {
                            self.core.move_range_inline(source, target)
                        }
                        None => self.core.move_range(source, target),
                    };
                    if moved.is_some() {
                        self.pending_move = move_info;
                        self.changed_preserving_viewport(window, cx);
                        self.moved_toast(cx);
                        // The edit replaces the rows the press put focus in.
                        // Restore it to the editor as Zed does after a drop
                        // (vendor/gpui/crates/gpui/src/window.rs:3012, focus):
                        // the very next cmd-Z belongs to this note (QA 75 N35).
                        window.focus(&self.focus, cx);
                        for (frame, glide) in &landings {
                            self.start_drag_landing(frame, glide, false, landing_source);
                        }
                    } else {
                        for (frame, glide) in &landings {
                            self.start_drag_landing(frame, glide, true, landing_source);
                        }
                        cx.notify();
                    }
                }
            } else {
                // The run goes back where it was; the selection never changed.
                for (frame, glide) in &landings {
                    self.start_drag_landing(frame, glide, true, landing_source);
                }
                cx.notify();
            }
        }
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// The painted carry bounds stored in the frame, in window coordinates.
    #[allow(dead_code, reason = "read by the overlay debug helper")]
    fn carried_window_bounds(&self, _win: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.text_drag
            .as_ref()?
            .frame
            .as_ref()
            .map(|f| f.carried_bounds)
    }

    /// The held run's copy under the pointer, when one is drawn: the words of one paragraph
    /// with no place, and a run of paragraphs only outside the page. In the page a run of
    /// paragraphs is always in its place, its own one included.
    fn floating_copy<'a>(&self, d: &'a TextDrag) -> Option<&'a CrossDrag> {
        let c = d.cross.as_ref()?;
        let placed = c.slot.is_some() && !c.frames.is_empty();
        let paragraphs = d.source.anchor.block != d.source.head.block;
        let in_page = paragraphs && self.page.viewport_bounds().contains(&d.at);
        (!placed && !in_page).then_some(c)
    }

    /// The carried run: body face (or the target block's face when the drop
    /// restyles it), selection fill, no border or shadow. Each word is painted
    /// at the place the drop will give it, translated by pointer minus grab.
    pub(super) fn text_drag_overlay(&self, _window: &Window) -> Option<AnyElement> {
        let d = self.text_drag.as_ref()?;
        let c = self.floating_copy(d)?;
        let run = floating_copy_size(&c.run_text);
        let o = self.content_origin.get();
        let rect = floating_copy_rect(d.at, d.grab, run, self.page.viewport_bounds());
        let copy = div()
            .absolute()
            .left(rect.origin.x - o.x)
            .top(rect.origin.y - o.y)
            .max_w(px(FLOATING_COPY_MAX_W))
            .font_family(crate::editor_theme::body_font())
            .text_size(px(crate::editor_theme::body_size()))
            .line_height(px(crate::editor_theme::body_line()))
            .whitespace_normal()
            .text_color(crate::feishu_theme::Theme::text())
            .bg(crate::feishu_theme::Theme::selection().opacity(0.38))
            .child(SharedString::from(c.run_text.clone()))
            .id(ElementId::named_usize(
                "text-drag-carry",
                (f32::from(d.at.x).to_bits() as usize)
                    ^ (f32::from(d.at.y).to_bits() as usize).rotate_left(16),
            ))
            .debug_selector(|| "text-drag-carry".into());
        Some(copy.into_any_element())
    }

    /// A window that lost focus cannot animate; drop the drag state at once.
    pub(crate) fn abandon_text_drag(&mut self, cx: &mut Context<Self>) {
        if self.text_drag.take().is_none() {
            return;
        }
        self.touch_lift = false;
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// Esc, a lost window or a pointer cancel: no edit, the selection is the
    /// one from before the lift. The state change is deferred: an action
    /// handler runs inside the window's input update, and starting the
    /// return frame from there re-enters the same update (QA 61 F1).
    pub(crate) fn cancel_text_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |e, window, cx| e.cancel_text_drag_now(window, cx));
    }

    /// Esc, Back or a pointer cancel: no edit, the selection is the one from
    /// before the lift, and the run is at once at its source again. Runs after
    /// the input dispatch (starting a frame from an action handler re-enters
    /// the window's update, QA 61 F1); the glide home returns in a later slice.
    fn cancel_text_drag_now(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.text_drag.take() else {
            return;
        };
        let landings = d.held_landings();
        let landing_source = d.source.anchor.block;
        for (frame, glide) in &landings {
            self.start_drag_landing(frame, glide, true, landing_source);
        }
        self.touch_lift = false;
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// The page scrolls while the pointer rests near the top or bottom edge.
    /// Unlike a selection drag, the selection does not follow: only the target
    /// under the pointer changes.
    pub(super) fn text_drag_autoscroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((phase, at, started)) =
            self.text_drag.as_ref().map(|d| (d.phase, d.at, d.started))
        else {
            return;
        };
        if phase != Phase::Moving {
            return;
        }
        let active = window.is_window_active();
        if *self.drag_active.get_or_insert(active) && !active {
            self.abandon_text_drag(cx);
            return;
        }
        let v = self.page.viewport_bounds();
        let dir = if at.y < v.top() + px(EDGE) {
            -1.
        } else if at.y > v.bottom() - px(EDGE) {
            1.
        } else {
            self.drag_scrolled = None;
            return;
        };
        let age = motion::since(started);
        let dt = self
            .drag_scrolled
            .map_or(0., |was| age.saturating_sub(was).as_secs_f32().min(0.05));
        self.drag_scrolled = Some(age);
        self.page.scroll_by(px(dir * SPEED * dt));
        self.update_text_drag_target(at, window, cx);
        window.request_animation_frame();
    }
    /// The stable layout's identity under the held pointer: its row storage,
    /// width, painted top and the page scroll. A change means the slot's
    /// legend moved; the preview re-reads once this holds still for a frame.
    fn look_key(&self, block: BlockId) -> Option<(usize, u32, u32, u32)> {
        let cache = self.cache.borrow();
        let l = cache.get(&block)?;
        Some((
            Rc::as_ptr(&l.rows) as usize,
            f32::from(l.width).to_bits(),
            f32::from(l.bounds.top()).to_bits(),
            f32::from(self.page.scroll_top_px()).to_bits(),
        ))
    }

    /// A look change (zoom, theme, font) reshapes every line. The drag's tables
    /// and frame were built from the old lines, so on the frame that sees the
    /// new generation: ask for one more frame, then rebuild from that frame's
    /// fresh cache (the current one still holds the old look). `at` is the
    /// pointer the user has not moved; the shown slot may change with the look.
    pub(super) fn refresh_text_drag_after_look_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The same-block preview's element and its stable companion are laid
        // out afresh with the new look; re-run the slot hit test against that
        // legend on the frame after the look lands, so the shown slot follows
        // the pointer and the drop keeps the frame it showed.
        if let Some(d) = self.text_drag.as_ref().filter(|d| d.preview.is_some()) {
            let generation = crate::themes::generation();
            let size_now = window.bounds().size;
            let (look_changed, look_pending, at, size_moved) = (
                d.look_generation != generation,
                d.look_refresh_pending,
                d.at,
                d.window_size != size_now,
            );
            let layout_key = self.look_key(d.source.anchor.block);
            let layout_moved = d.look_layout != layout_key;
            if (look_changed || size_moved || layout_moved) && !look_pending {
                // Every layout change gets one frame to settle: a scroll's
                // fresh layout (the new bounds origin) and a re-wrap must both
                // be the layout the hit test reads, never the previous one.
                if let Some(d) = self.text_drag.as_mut() {
                    d.look_refresh_pending = true;
                }
                window.request_animation_frame();
                return;
            }
            if look_changed || look_pending || size_moved || layout_moved {
                let source = d.source;
                if let Some(d) = self.text_drag.as_mut() {
                    d.look_generation = generation;
                    d.look_refresh_pending = false;
                    d.window_size = size_now;
                    d.look_layout = layout_key;
                }
                // The pointer has not moved. If the reflow still puts it on the
                // source paragraph, re-read the one slot on the fresh legend;
                // otherwise keep the shown frame and its stored drop: a look
                // change must never hand the run to the cross-block carry.
                if source.anchor.block == source.head.block
                    && self.pointer_on_source(at)
                    && let Some(slot) = self.preview_slot_at(at, true)
                {
                    let changed = self.text_drag.as_ref().and_then(|d| {
                        d.preview.as_ref().map(|p| {
                            p.provisional
                                || if p.home {
                                    slot != Slot::Home
                                } else {
                                    slot != Slot::At(p.slot)
                                }
                        })
                    });
                    if changed == Some(true)
                        && let Some(frame) = self.frame_for_slot(source, slot, false)
                        && let Some(d) = self.text_drag.as_mut()
                    {
                        let g = d.glide_entry(frame.block).clone();
                        g.borrow_mut().set_frame(frame.clone());
                        d.preview = Some(frame);
                        d.target = match slot {
                            Slot::At(pos) => Some(pos),
                            Slot::Home => None,
                        };
                        d.shape_calls += 1;
                        cx.notify();
                    }
                }
            }
            return;
        }
        let generation = crate::themes::generation();
        let (look_changed, look_pending, layout_pending, at, inline, block, source) = {
            let Some(d) = self.text_drag.as_ref() else {
                return;
            };
            (
                d.look_generation != generation,
                d.look_refresh_pending,
                d.layout_refresh_pending,
                d.at,
                d.inline,
                d.reflow.as_ref().map_or(d.source.anchor.block, |r| r.block),
                d.source,
            )
        };
        let size_now = window.bounds().size;
        let size_moved = self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.window_size != size_now);
        if look_changed && !look_pending {
            if let Some(d) = self.text_drag.as_mut() {
                d.look_refresh_pending = true;
                if size_moved || layout_pending {
                    d.layout_refresh_pending = true;
                }
            }
            window.request_animation_frame();
            return;
        }
        if !look_changed && !layout_pending && !size_moved {
            return;
        }
        let size_pending = self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.size_refresh_pending);
        if size_moved && !look_changed && !size_pending {
            if let Some(d) = self.text_drag.as_mut() {
                d.size_refresh_pending = true;
            }
            window.request_animation_frame();
            return;
        }
        // A look change reshapes every line: rebuild from this frame's fresh
        // cache. A width or window change on a cross-block drag keeps the
        // NF1 rule: keep the held slot and the plain carried run, and let the
        // next pointer move rebuild the gap; a same-block run carries its own
        // glyphs, so its reflow is rebuilt here.
        if !look_changed && !inline {
            if let Some(d) = self.text_drag.as_mut() {
                d.layout_refresh_pending = false;
                d.size_refresh_pending = false;
                d.window_size = size_now;
                d.look_generation = generation;
            }
            return;
        }
        if let Some(d) = self.text_drag.as_mut() {
            d.look_refresh_pending = false;
            d.look_generation = generation;
            d.layout_refresh_pending = false;
            d.size_refresh_pending = false;
            d.frame = None;
            d.gap_reflow = None;
            d.closing_gap = None;
        }
        if inline {
            let reflow = Reflow::start(self, block, source, at);
            if let Some(d) = self.text_drag.as_mut() {
                d.reflow = reflow;
            }
        }
        self.update_text_drag_target(at, window, cx);
    }

    /// A speculative paint table is valid only for the width it was built at. Re-placing its
    /// words at a new width with the greedy wrap still misaligns them with the editor's painted
    /// rows (the 1280 wrap broke at different words, leaving P1 72 px left), so drop the tables
    /// and use the plain carried run until the next pointer move rebuilds the gap from the
    /// editor's fresh layout. The drop byte slot and the carried ghost are untouched.
    pub(super) fn drop_stale_text_drag_tables(&mut self, width: f32) {
        let Some(d) = self.text_drag.as_mut() else {
            return;
        };
        d.layout_width = width;
        d.reflow = None;
        d.gap_reflow = None;
        d.closing_gap = None;
        d.layout_refresh_pending = true;
    }
}

#[cfg(test)]
pub(crate) type DebugDragFrame = (
    Point<Pixels>,
    Point<Pixels>,
    BlockId,
    usize,
    bool,
    Vec<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
);

#[cfg(all(target_family = "wasm", feature = "debug-api"))]
impl Editor {
    /// The held frame's geometry as JSON for the browser's `__delu.drag()`.
    /// Dev-only: this module is absent from release wasm builds.
    pub(crate) fn text_drag_probe_json(&self) -> String {
        let Some(d) = self.text_drag.as_ref() else {
            return "{}".into();
        };
        if let Some(p) = d.preview.as_ref() {
            let text = self
                .core
                .text_of(p.block)
                .map(|t| t.text.as_str())
                .unwrap_or("");
            let at = p.slot.offset.min(text.len());
            let start = text[..at].rfind(' ').map_or(0, |i| i + 1);
            let end = text[at..].find(' ').map_or(text.len(), |i| at + i);
            let stable = p.real_to_stable(at);
            let caret = self
                .cache
                .borrow()
                .get(&p.block)
                .map(|l| l.position_for(stable));
            return serde_json::json!({
                "slot": p.slot.offset,
                "byteOffset": p.slot.offset,
                "word": {
                    "start": start,
                    "end": end,
                    "text": &text[start..end],
                    "prevEdge": start,
                    "nextEdge": end,
                    "isWordEdge": text_reflow::is_word_edge(text, at),
                    "offset": at,
                },
                "gapX": caret.map(|q| f32::from(q.x)),
                "gapY": caret.map(|q| f32::from(q.y)),
                "caretX": caret.map(|q| f32::from(q.x)),
                "caretY": caret.map(|q| f32::from(q.y)),
                "pointer": {"x": f32::from(d.at.x), "y": f32::from(d.at.y)},
                "target": {"block": p.block.0, "offset": p.slot.offset},
                "preview": true,
            })
            .to_string();
        }
        let Some(f) = d.frame.as_ref() else {
            return "{}".into();
        };
        let text = self
            .core
            .text_of(f.target.block)
            .map(|t| t.text.as_str())
            .unwrap_or("");
        let at = f.byte_offset.min(text.len());
        let start = text[..at].rfind(' ').map_or(0, |i| i + 1);
        let end = text[at..].find(' ').map_or(text.len(), |i| at + i);
        let caret = self
            .cache
            .borrow()
            .get(&f.target.block)
            .map(|l| l.position_at_row_end(at));
        let gap = f.gap_rects.first().map(|g| g.origin);
        let hit = self.pos_at_drag(f.pointer).map(|(p, _)| p);
        serde_json::json!({
            "slot": f.slot,
            "byteOffset": f.byte_offset,
            "word": {
                "start": start,
                "end": end,
                "text": &text[start..end],
                "prevEdge": start,
                "nextEdge": end,
                "isWordEdge": text_reflow::is_word_edge(text, at),
                "offset": at,
            },
            "gapX": gap.map(|p| f32::from(p.x)),
            "gapY": gap.map(|p| f32::from(p.y)),
            "caretX": caret.map(|p| f32::from(p.x)),
            "caretY": caret.map(|p| f32::from(p.y)),
            "pointer": {"x": f32::from(f.pointer.x), "y": f32::from(f.pointer.y)},
            "target": {"block": f.target.block.0, "offset": f.target.offset},
            "hitDrag": hit.map(|p| serde_json::json!({
                "block": p.block.0,
                "offset": p.offset,
            })),
            "targetOriginY": self.cache.borrow().get(&f.target.block).map(|l| f32::from(l.bounds.origin.y)),
            "hitOriginY": hit.and_then(|p| self.cache.borrow().get(&p.block).map(|l| f32::from(l.bounds.origin.y))),
            "targetShift": f32::from(self.text_reflow_shift_to(self.row_of_block(f.target.block))),
            "hitShift": hit.map(|p| f32::from(self.text_reflow_shift_to(self.row_of_block(p.block)))),
            "gapOriginY": f32::from(f.carry.gap_origin.y),
        })
        .to_string()
    }
}
#[cfg(test)]
impl Editor {
    pub(crate) fn text_drag_selection_bounds_debug(&self) -> Option<Bounds<Pixels>> {
        self.selection_bounds()
    }

    /// Test-only: how many would-be layouts the drag has shaped.
    pub(crate) fn text_drag_shape_calls_debug(&self) -> u32 {
        self.text_drag.as_ref().map_or(0, |d| d.shape_calls)
    }

    /// Test-only: the old cross-block overlay owns the run (not just the flag).
    pub(crate) fn text_drag_legacy_carry_debug(&self) -> bool {
        self.text_drag.as_ref().is_some_and(|d| d.carried.is_some())
    }

    /// Test-only: the held frame's slot as a byte of its stable text.
    pub(crate) fn text_drag_preview_stable_slot_debug(&self) -> Option<usize> {
        let d = self.text_drag.as_ref()?;
        let p = d.preview.as_ref()?;
        Some(p.real_to_stable(p.slot.offset))
    }

    /// Test-only: a byte of the held frame's stable text in the document's text.
    pub(crate) fn text_drag_preview_real_debug(&self, stable: usize) -> Option<usize> {
        self.text_drag
            .as_ref()?
            .preview
            .as_ref()
            .map(|p| p.stable_to_real(stable))
    }

    /// Test-only: the held frame is home (the run's own place; the drop edits nothing).
    pub(crate) fn text_drag_preview_home_debug(&self) -> Option<bool> {
        self.text_drag.as_ref()?.preview.as_ref().map(|p| p.home)
    }

    /// Test-only: a document byte as a byte of the without-run paragraph.
    pub(crate) fn text_drag_preview_stable_of_real_debug(&self, real: usize) -> Option<usize> {
        self.text_drag
            .as_ref()?
            .preview
            .as_ref()
            .map(|p| p.real_to_stable(real))
    }

    /// The same-block held frame: its block, the drop byte and the tinted run.
    pub(crate) fn text_drag_preview_debug(&self) -> Option<(BlockId, usize, Range<usize>)> {
        let d = self.text_drag.as_ref()?;
        let p = d.preview.as_ref()?;
        Some((p.block, p.slot.offset, p.carried.clone()))
    }

    /// The same-block held frame's two paragraphs: the paragraph without the
    /// run (the slot hit test's text) and the drop's own text.
    pub(crate) fn text_drag_preview_texts_debug(
        &self,
    ) -> Option<(BlockId, RichText, RichText, Range<usize>)> {
        let d = self.text_drag.as_ref()?;
        let p = d.preview.as_ref()?;
        Some((p.block, p.stable.clone(), p.text.clone(), p.carried.clone()))
    }

    /// Test-only: map a document byte range into the held preview's text.
    pub(crate) fn text_drag_preview_map(&self, range: Range<usize>) -> Option<Range<usize>> {
        let p = self.text_drag.as_ref()?.preview.as_ref()?;
        let doc = self.core.text_of(p.block)?.text.clone();
        p.map_range(range, &doc, &p.text.text)
    }

    /// Test-only: a byte of the preview text in window pixels.
    pub(crate) fn text_drag_preview_position(&self, offset: usize) -> Option<Point<Pixels>> {
        let p = self.text_drag.as_ref()?.preview.as_ref()?;
        let cache = self.cache.borrow();
        let l = cache.get(&preview_cache_id(p.block))?;
        Some(l.position_for(offset))
    }

    /// The floating copy's text, anchor, opacity and whether it is folded into a slot.
    pub(crate) fn text_drag_floating_debug(&self) -> Option<(String, Point<Pixels>, f32, bool)> {
        let c = self.text_drag.as_ref()?.cross.as_ref()?;
        let valid = c.slot.is_some() && !c.frames.is_empty();
        let t = if motion::animating() {
            (motion::since(c.fold_at).as_secs_f32() / motion::SHORT.as_secs_f32()).min(1.)
        } else {
            1.
        };
        let opacity = if valid {
            1. - motion::ease_out(t)
        } else {
            0.62
        };
        Some((c.run_text.clone(), c.fold_from, opacity, valid))
    }

    /// Whether the floating copy is folding into the slot on this frame.
    pub(crate) fn text_drag_cross_glide_debug(&self) -> bool {
        let c = self.text_drag.as_ref().and_then(|d| d.cross.as_ref());
        c.is_some_and(|c| {
            let valid = c.slot.is_some() && !c.frames.is_empty();
            valid && motion::animating() && motion::since(c.fold_at) < motion::SHORT
        })
    }

    /// The floating copy's painted bounds in window coordinates.
    pub(crate) fn text_drag_floating_bounds_debug(&self) -> Option<Bounds<Pixels>> {
        let d = self.text_drag.as_ref()?;
        let c = self.floating_copy(d)?;
        let run = floating_copy_size(&c.run_text);
        Some(floating_copy_rect(
            d.at,
            d.grab,
            run,
            self.page.viewport_bounds(),
        ))
    }

    /// Held cross-block frames, slot and floating copy text.
    pub(crate) fn text_drag_cross_debug(
        &self,
    ) -> Option<(
        Vec<(BlockId, String, Vec<Range<usize>>)>,
        Option<Pos>,
        String,
    )> {
        let c = self.text_drag.as_ref()?.cross.as_ref()?;
        Some((
            c.frames
                .iter()
                .map(|p| (p.block, p.text.text.clone(), p.tints.clone()))
                .collect(),
            c.slot,
            c.run_text.clone(),
        ))
    }

    /// A source byte range mapped into the cross-block preview.
    pub(crate) fn text_drag_cross_map(&self, range: Range<usize>) -> Option<Range<usize>> {
        let c = self.text_drag.as_ref()?.cross.as_ref()?;
        let source = self.core.text_of(c.source)?.text.clone();
        c.frames
            .iter()
            .find(|p| p.block == c.slot.map_or(c.source, |s| s.block))
            .and_then(|p| p.map_mark(range, &source, &p.text.text))
    }

    /// Test-only: find hits in one block, the current one first.
    pub(crate) fn set_find_hits_for_test(&mut self, block: BlockId, ranges: Vec<Range<usize>>) {
        self.find = Some(super::find::Find {
            replace: false,
            regex: false,
            invalid: false,
            capped: false,
            matches: ranges.into_iter().map(|r| (block, r)).collect(),
            current: Some(0),
        });
    }

    pub(crate) fn text_drag_target_debug(&self) -> Option<Pos> {
        self.text_drag.as_ref().and_then(|d| d.target)
    }
    pub(crate) fn text_drag_hit_debug(&self, at: Point<Pixels>) -> Option<BlockId> {
        self.pos_at_drag(at).map(|(p, _)| p.block)
    }

    pub(crate) fn text_drag_grab_debug(&self) -> Option<Point<Pixels>> {
        self.text_drag.as_ref().map(|d| d.grab)
    }

    pub(crate) fn text_drag_overlay_debug(&self, window: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.carried_window_bounds(window)
    }

    pub(crate) fn text_drag_frame_debug(&self, _window: Bounds<Pixels>) -> Option<DebugDragFrame> {
        let d = self.text_drag.as_ref()?;
        let f = d.frame.as_ref()?;
        Some((
            f.pointer,
            f.grab,
            f.block,
            f.slot,
            d.inline,
            f.gap_rects.clone(),
            Some(f.carried_bounds),
        ))
    }

    pub(crate) fn text_drag_glyphs_debug(&self, block: BlockId) -> Vec<Bounds<Pixels>> {
        let cache = self.cache.borrow();
        let Some(l) = cache.get(&block) else {
            return vec![];
        };
        let Some(text) = self.core.text_of(block) else {
            return vec![];
        };
        let Some((_, line)) = l.lines.first() else {
            return vec![];
        };
        let hidden = self.text_reflow_hidden(block);
        let paint = self.text_reflow_paint(block);
        let units = text_reflow::units(&text.text, &line.unwrapped_layout, 0..0);
        let mut out = vec![];
        for u in units {
            if hidden
                .as_ref()
                .is_some_and(|h| u.range.start < h.end && u.range.end > h.start)
            {
                continue;
            }
            let by = paint
                .as_ref()
                .and_then(|p| {
                    let units = p.units.borrow();
                    units.iter().find(|s| s.range == u.range).map(|s| s.by)
                })
                .unwrap_or_default();
            for r in l.rects_for(u.range) {
                out.push(Bounds::new(r.origin + by, r.size));
            }
        }
        out
    }

    pub(crate) fn text_drag_scroll_debug(&self) -> Pixels {
        self.page.scroll_top_px()
    }

    pub(crate) fn text_drag_closing_debug(&self) -> bool {
        self.text_drag
            .as_ref()
            .is_some_and(|d| d.closing_gap.is_some())
    }

    pub(crate) fn text_drag_forced_frames_debug(&self) -> u32 {
        self.text_drag.as_ref().map_or(0, |d| d.forced_frames)
    }
}

#[cfg(test)]
impl Editor {
    /// Test-only: the drag's phase and whether a touch long press lifted it.
    pub(crate) fn text_drag_phase_debug(&self) -> (Option<&'static str>, bool) {
        (
            self.text_drag.as_ref().map(|d| match d.phase {
                Phase::Armed => "armed",
                Phase::Moving => "moving",
            }),
            self.touch_lift,
        )
    }

    pub(crate) fn text_drag_carried_debug(&self) -> bool {
        self.text_drag.as_ref().is_some_and(|d| !d.inline)
    }

    pub(crate) fn text_drag_carried_rows_debug(&self) -> usize {
        self.text_drag
            .as_ref()
            .and_then(|d| d.carried.as_ref())
            .map_or(0, |c| c.rows.len())
    }

    /// Test-only: the stable insertion slot under `at`, never the animated
    /// positions and never the ordinary `pos_at` fallback.
    pub(crate) fn text_drag_gap_debug(&self) -> Option<(BlockId, Vec<Bounds<Pixels>>)> {
        let f = self.text_drag.as_ref()?.frame.as_ref()?;
        Some((f.block, f.gap_rects.clone()))
    }

    /// Test-only: the carry origin, the gap origin the drop will land at, the
    /// number of would-be layouts shaped so far and the word count.
    pub(crate) fn text_drag_carry_debug(
        &self,
    ) -> Option<(Point<Pixels>, Point<Pixels>, u32, usize)> {
        let d = self.text_drag.as_ref()?;
        let f = d.frame.as_ref()?;
        Some((
            f.carry.origin,
            f.carry.gap_origin,
            d.shape_calls,
            f.carry.words.len(),
        ))
    }

    /// Test-only: whether the carry or either reflow is still moving.
    pub(crate) fn text_drag_moving_debug(&self) -> bool {
        if motion::level() == motion::Level::Off {
            return false;
        }
        let Some(d) = self.text_drag.as_ref() else {
            return false;
        };
        let carry = d.frame.as_ref().is_some_and(|f| !f.carry.settled());
        let source = d.reflow.as_ref().is_some_and(|r| !r.settled);
        let gap = d.gap_reflow.as_ref().is_some_and(|g| !g.settled);
        let closing = d.closing_gap.as_ref().is_some_and(|g| !g.settled);
        let glide = d.preview_glides.iter().any(|(_, g)| g.borrow().moving());
        let landing = self.text_landings.iter().any(|l| l.glide.borrow().moving());
        carry || source || gap || closing || glide || landing
    }

    /// The paint-only shift a following row gets from the held drag, for the Callout test.
    pub(crate) fn text_reflow_shift_debug(&self, id: BlockId) -> f32 {
        self.text_reflow_shift(self.row_of_block(id))
            .map_or(0., |((_, dy), _)| dy)
    }
    /// The settled row shift (the value the row lands on) for `id`'s page row.
    #[cfg(test)]
    pub(crate) fn text_reflow_shift_to_debug(&self, id: BlockId) -> f32 {
        f32::from(self.text_reflow_shift_to(self.row_of_block(id)))
    }

    pub(crate) fn can_arm_debug(&self, at: gpui::Point<gpui::Pixels>) -> (bool, bool) {
        let Some((p, _)) = self.pos_at(at) else {
            return (false, false);
        };
        (self.core.selection_holds(p), self.can_arm_text_drag(p))
    }

    /// The widths and settled row shift of the drag's speculative tables. Tests use this to
    /// pin them to the column width they were built at.
    pub(crate) fn text_drag_spec_debug(&self) -> (f32, f32, f32, f32) {
        self.text_drag.as_ref().map_or((0., 0., 0., 0.), |d| {
            (
                d.reflow.as_ref().map_or(0., |r| f32::from(r.width)),
                d.gap_reflow.as_ref().map_or(0., |g| f32::from(g.width)),
                d.gap_reflow.as_ref().map_or(0., |g| g.shift_to),
                d.frame.as_ref().map_or(0., |f| f.slot as f32),
            )
        })
    }

    pub(crate) fn text_drag_debug(
        &self,
        at: gpui::Point<gpui::Pixels>,
    ) -> (Option<(BlockId, usize)>, Option<(BlockId, usize)>) {
        (
            self.pos_at(at).map(|(p, _)| (p.block, p.offset)),
            self.text_drag
                .as_ref()
                .and_then(|d| d.target)
                .map(|p| (p.block, p.offset)),
        )
    }
}
