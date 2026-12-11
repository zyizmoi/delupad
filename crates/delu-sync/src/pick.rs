//! Picking single changes between two texts (history-scrub spec section 4).
//!
//! The writer compares a version with the note as it is now (or the two
//! sides of a sync conflict) and takes individual changes — a run of words,
//! a sentence, a paragraph, a frontmatter key — from the other side. The
//! result is a list of pieces, each a byte range copied whole from one of
//! the two texts: this module has no input that could add a byte of its
//! own, so nothing here can write the user's text for them. [`render`]
//! takes the two texts and the pieces and nothing else.
//!
//! Side B is the base (the note now, or "This device"). A hunk in the
//! take-set contributes its A range; every other byte comes from B. With
//! nothing taken [`render`] returns B byte for byte; with everything taken
//! it returns A (after the line-ending step below).
//!
//! Line endings: if the two texts differ, A is converted to B's line
//! endings (B's first one) before anything is lined up, and the converted
//! text is kept in [`Hunks::a_text`]. Ranges in every [`Hunk`] and every
//! [`Piece`] from [`compose`] index that converted text, so callers render
//! with `render(hunks.a_text(), b, &pieces)`.

use crate::Error;
use crate::frontmatter::{Entry, entries};
use crate::markdown::{Parts, first_eol, split};
use crate::words::{WordKind, word_diff};
use delu_md::{Eol, NoteLayout, locate};
use similar::{Algorithm, DiffTag, capture_diff_slices};
use std::collections::BTreeSet;
use std::ops::Range;

/// Which text a piece of the result comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// The other text (the version, or the other device).
    A,
    /// The base text (the note now, or this device).
    B,
}

/// How coarse one pickable change is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Grain {
    /// A run of adjacent changed words inside a changed block.
    Words,
    /// A whole block: added, cut, or too large for a word diff.
    Block,
    /// One frontmatter key (with its continuation lines).
    FrontmatterKey,
    /// The whole frontmatter head: present on one side only, or not
    /// key-shaped (duplicate keys, or no key lines at all).
    Frontmatter,
}

/// One pickable change: the [`HunkId`] a caller puts in the take-set, the
/// byte ranges it covers in A (converted, see the module docs) and in B,
/// and where it sits: `block` is the index of its block among all aligned
/// body blocks in reading order ([`usize::MAX`] for frontmatter), and
/// `sentence` the index of its sentence within that block, counted on B's
/// text (a change belongs to the sentence its B range starts in).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// Stable identity within one [`Hunks`]; what the take-set holds.
    pub id: HunkId,
    /// How coarse this change is.
    pub grain: Grain,
    /// Byte range in the A text ([`Hunks::a_text`]); empty for a B-only change.
    pub a: Range<usize>,
    /// Byte range in the B text; empty for an A-only change.
    pub b: Range<usize>,
    /// Reading-order index of the block this change is in.
    pub block: usize,
    /// Index of the sentence this change starts in, within its block.
    pub sentence: usize,
}

/// Identity of one [`Hunk`] within one [`Hunks`] value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HunkId(u32);

impl HunkId {
    /// The hunk's position in [`Hunks::as_slice`] order.
    #[must_use]
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// One piece of a composed result: bytes copied whole from one text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Which text the bytes come from.
    pub side: Side,
    /// Byte range in that text (the converted A text for [`Side::A`]).
    pub range: Range<usize>,
}

/// The two texts lined up: frontmatter keys, then blocks, then words
/// inside changed blocks. Owns the (possibly line-ending-converted) A
/// text every A range indexes.
///
/// ```
/// use std::collections::BTreeSet;
///
/// let (a, b) = ("Hello brave world.\n", "Hello old world.\n");
/// let hunked = delu_sync::hunks(a, b);
/// assert_eq!(hunked.len(), 1);
/// let took: BTreeSet<_> = hunked.as_slice().iter().map(|h| h.id).collect();
/// let pieces = delu_sync::compose(&hunked, &took);
/// assert_eq!(delu_sync::render(hunked.a_text(), b, &pieces).unwrap(), a);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunks {
    a: String,
    list: Vec<Hunk>,
    cols: Vec<Column>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Column {
    /// Bytes around every change, copied from B.
    Shared(Range<usize>),
    /// A pickable change, by index into `list`.
    Hunk(usize),
}

impl Hunks {
    /// The A text as lined up: `a` converted to B's line endings. Every A
    /// range in its hunks and in pieces from [`compose`] indexes this.
    #[must_use]
    pub fn a_text(&self) -> &str {
        &self.a
    }

    /// The pickable changes, in reading order.
    #[must_use]
    pub fn as_slice(&self) -> &[Hunk] {
        &self.list
    }

    /// How many pickable changes there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// True when the two texts line up with no differences.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

/// A builder walking both texts in reading order.
struct Walk {
    cols: Vec<Column>,
    list: Vec<Hunk>,
}

impl Walk {
    fn shared(&mut self, b: Range<usize>) {
        if !b.is_empty() {
            self.cols.push(Column::Shared(b));
        }
    }

    fn hunk(
        &mut self,
        grain: Grain,
        a: Range<usize>,
        b: Range<usize>,
        block: usize,
        sentence: usize,
    ) {
        let id = HunkId(u32::try_from(self.list.len()).unwrap_or(u32::MAX));
        self.list.push(Hunk {
            id,
            grain,
            a,
            b,
            block,
            sentence,
        });
        self.cols.push(Column::Hunk(self.list.len() - 1));
    }
}

/// Converts every line ending in `text` to `target`. A trailing lone `\r`
/// with no `\n` after it is not a line ending here and stays.
fn to_eol(text: &str, target: Eol) -> String {
    if !text.contains('\n') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if c != '\n' {
            continue;
        }
        let line = text.get(start..i).unwrap_or_default();
        out.push_str(line.strip_suffix('\r').unwrap_or(line));
        out.push_str(target.as_str());
        start = i + 1;
    }
    out.push_str(text.get(start..).unwrap_or_default());
    out
}

/// A converted to B's line endings (B's first one decides; a B with no line
/// ending at all converts nothing).
fn a_in_b_eol(a: &str, b: &str) -> String {
    match first_eol(b) {
        Some(eol) => to_eol(a, eol),
        None => a.to_string(),
    }
}

/// The sentence index in `seg` that byte offset `at` starts in: sentences
/// end at `.`, `!`, `?` or `。` followed by whitespace or the end of the
/// block. Grouping only; sentences never cut text.
fn sentence_at(seg: &str, at: usize) -> usize {
    let mut sentence = 0;
    let mut chars = seg.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if i >= at {
            break;
        }
        if matches!(c, '.' | '!' | '?' | '。') {
            let after = chars.peek().is_none_or(|&(_, n)| n.is_whitespace());
            if after && i + c.len_utf8() <= at {
                sentence += 1;
            }
        }
    }
    sentence
}

/// Byte ranges of one side's body segments within its whole text: each
/// segment is one block plus the gap before it, cut where the merge cuts
/// them (`markdown::split`), except the first cut sits after the closing
/// frontmatter fence's line ending, which the prefix columns own.
fn segment_ranges(parts: &Parts<'_>) -> Vec<Range<usize>> {
    let layout = parts.layout;
    let mut at = layout.body_start.0.0;
    let fm_end = layout.front_matter_end().0.0;
    let mut ranges = Vec::with_capacity(parts.segments.len());
    for (n, seg) in parts.segments.iter().enumerate() {
        let r = at..at + seg.len();
        at = r.end;
        let r = if n == 0 && layout.front_matter.is_some() {
            fm_end..r.end
        } else {
            r
        };
        if !r.is_empty() {
            ranges.push(r);
        }
    }
    ranges
}

/// True when any key repeats: aligned by key, a repeat has no partner.
fn has_duplicate_keys(es: &[Entry<'_>]) -> bool {
    let mut seen = BTreeSet::new();
    es.iter().any(|e| !seen.insert(e.key))
}

/// The raw frontmatter interior of one side and where it starts in the
/// whole text: opening fence line first, then the raw interior, then the
/// closing fence line (owned with the closing line ending by the prefix).
fn raw_start(layout: &NoteLayout<'_>) -> Option<usize> {
    let fm = layout.front_matter.as_ref()?;
    let start = fm.range.0.start.0;
    let head = layout.bytes.get(start..fm.range.0.end.0)?;
    let open_len = head.find('\n')? + 1;
    Some(start + open_len)
}

/// Frontmatter columns: shared fences around per-key columns when both
/// sides have key-shaped frontmatter, else one whole-prefix change. The
/// prefix runs from byte 0 (BOM included) to just after the closing
/// fence's line ending, or to just after the BOM when there is none.
fn prefix_columns(
    la: &NoteLayout<'_>,
    lb: &NoteLayout<'_>,
    pa: &Parts<'_>,
    pb: &Parts<'_>,
    walk: &mut Walk,
) {
    let end = |l: &NoteLayout<'_>| l.front_matter_end().0.0;
    let (ea, eb) = (end(la), end(lb));
    let text_a = la.bytes.get(..ea).unwrap_or_default();
    let text_b = lb.bytes.get(..eb).unwrap_or_default();
    if text_a == text_b {
        walk.shared(0..eb);
        return;
    }
    let per_key =
        la.front_matter.is_some() && lb.front_matter.is_some() && la.bom_len == lb.bom_len;
    if per_key
        && let (Some(fa), Some(fb)) = (pa.fm, pb.fm)
        && let (Some(sa), Some(sb)) = (raw_start(la), raw_start(lb))
    {
        let (xa, xb) = (
            entries(
                fa.raw,
                la.front_matter.as_ref().map_or(Eol::Lf, |f| f.open_eol),
            ),
            entries(
                fb.raw,
                lb.front_matter.as_ref().map_or(Eol::Lf, |f| f.open_eol),
            ),
        );
        let shaped = |es: &[Entry<'_>]| {
            !has_duplicate_keys(es) && (es.is_empty() || es.iter().any(|e| !e.key.is_empty()))
        };
        if shaped(&xa) && shaped(&xb) {
            key_columns(&xa, &xb, sa, sb, walk);
            // Closing fence line and its ending, from B.
            walk.shared(sb + fb.raw.len()..eb);
            return;
        }
    }
    walk.hunk(Grain::Frontmatter, 0..ea, 0..eb, usize::MAX, 0);
}

/// Per-key frontmatter columns between the shared fences: entries lined up
/// by key; a changed, added or cut key is one [`Grain::FrontmatterKey`].
fn key_columns(xa: &[Entry<'_>], xb: &[Entry<'_>], sa: usize, sb: usize, walk: &mut Walk) {
    walk.shared(0..sb);
    let ranges = |es: &[Entry<'_>], start: usize| -> Vec<Range<usize>> {
        let mut out = Vec::with_capacity(es.len());
        let mut at = start;
        for e in es {
            out.push(at..at + e.text.len());
            at += e.text.len();
        }
        out
    };
    let (ra, rb) = (ranges(xa, sa), ranges(xb, sb));
    let end_a = ra.last().map_or(sa, |r| r.end);
    let end_b = rb.last().map_or(sb, |r| r.end);
    let at_a = |i: usize| ra.get(i).map_or(end_a, |r| r.start);
    let at_b = |i: usize| rb.get(i).map_or(end_b, |r| r.start);
    let ka: Vec<&str> = xa.iter().map(|e| e.key).collect();
    let kb: Vec<&str> = xb.iter().map(|e| e.key).collect();
    for op in capture_diff_slices(Algorithm::Myers, &ka, &kb) {
        let (oa, ob) = (op.old_range(), op.new_range());
        let paired = (oa.end - oa.start).min(ob.end - ob.start);
        for k in 0..paired {
            let (Some(ga), Some(gb)) = (ra.get(oa.start + k), rb.get(ob.start + k)) else {
                continue;
            };
            let same = xa
                .get(oa.start + k)
                .is_some_and(|e| xb.get(ob.start + k).is_some_and(|f| e.text == f.text));
            if same {
                walk.shared(gb.clone());
            } else {
                walk.hunk(Grain::FrontmatterKey, ga.clone(), gb.clone(), usize::MAX, 0);
            }
        }
        for i in oa.start + paired..oa.end {
            if let Some(ga) = ra.get(i).cloned() {
                let at = at_b(ob.start + paired);
                walk.hunk(Grain::FrontmatterKey, ga, at..at, usize::MAX, 0);
            }
        }
        for j in ob.start + paired..ob.end {
            if let Some(gb) = rb.get(j).cloned() {
                let at = at_a(oa.start + paired);
                walk.hunk(Grain::FrontmatterKey, at..at, gb, usize::MAX, 0);
            }
        }
    }
}

/// One changed block pair: word hunks inside it, or one block hunk when the
/// pair is past [`MAX_TOKENS`](crate::MAX_TOKENS).
fn changed_pair(
    a: &str,
    b: &str,
    ra: &Range<usize>,
    rb: &Range<usize>,
    block: usize,
    walk: &mut Walk,
) {
    let (ta, tb) = (
        a.get(ra.clone()).unwrap_or_default(),
        b.get(rb.clone()).unwrap_or_default(),
    );
    let Some(ops) = word_diff(ta, tb) else {
        walk.hunk(Grain::Block, ra.clone(), rb.clone(), block, 0);
        return;
    };
    let mut i = 0;
    while let Some(op) = ops.get(i) {
        if op.kind == WordKind::Same {
            walk.shared(rb.start + op.b.start..rb.start + op.b.end);
            i += 1;
            continue;
        }
        let (mut ga, mut gb) = (op.a.clone(), op.b.clone());
        let sentence = sentence_at(tb, op.b.start);
        i += 1;
        while let Some(next) = ops.get(i) {
            if next.kind == WordKind::Same {
                break;
            }
            ga.end = next.a.end;
            gb.end = next.b.end;
            i += 1;
        }
        walk.hunk(
            Grain::Words,
            ra.start + ga.start..ra.start + ga.end,
            rb.start + gb.start..rb.start + gb.end,
            block,
            sentence,
        );
    }
}

/// Flushes one changed region between shared neighbours: index-paired
/// blocks as changed pairs, any excess on either side as whole blocks.
#[allow(
    clippy::too_many_arguments,
    reason = "one alignment step over both texts, both segment lists and the walk"
)]
fn flush_region(
    region: Range<usize>,
    region_b: Range<usize>,
    a: &str,
    b: &str,
    segs_a: &[Range<usize>],
    segs_b: &[Range<usize>],
    block: &mut usize,
    walk: &mut Walk,
) {
    let paired = (region.end - region.start).min(region_b.end - region_b.start);
    for k in 0..paired {
        if let (Some(ra), Some(rb)) = (segs_a.get(region.start + k), segs_b.get(region_b.start + k))
        {
            changed_pair(a, b, ra, rb, *block, walk);
        }
        *block += 1;
    }
    let ins_b = segs_b.get(region_b.end).map_or(b.len(), |r| r.start);
    for i in region.start + paired..region.end {
        if let Some(ra) = segs_a.get(i) {
            walk.hunk(Grain::Block, ra.clone(), ins_b..ins_b, *block, 0);
        }
        *block += 1;
    }
    let ins_a = segs_a.get(region.end).map_or(a.len(), |r| r.start);
    for j in region_b.start + paired..region_b.end {
        if let Some(rb) = segs_b.get(j) {
            walk.hunk(Grain::Block, ins_a..ins_a, rb.clone(), *block, 0);
        }
        *block += 1;
    }
}

/// Body columns: segments lined up by exact text; shared segments are
/// copied from B, changed regions go through [`flush_region`].
fn body_columns(
    a: &str,
    b: &str,
    segs_a: &[Range<usize>],
    segs_b: &[Range<usize>],
    walk: &mut Walk,
) {
    let ta: Vec<&str> = segs_a
        .iter()
        .map(|r| a.get(r.clone()).unwrap_or_default())
        .collect();
    let tb: Vec<&str> = segs_b
        .iter()
        .map(|r| b.get(r.clone()).unwrap_or_default())
        .collect();
    let mut block = 0;
    let mut region: Option<(Range<usize>, Range<usize>)> = None;
    for op in capture_diff_slices(Algorithm::Myers, &ta, &tb) {
        let (oa, ob) = (op.old_range(), op.new_range());
        if op.tag() == DiffTag::Equal {
            if let Some((ra, rb)) = region.take() {
                flush_region(ra, rb, a, b, segs_a, segs_b, &mut block, walk);
            }
            for j in ob {
                if let Some(rb) = segs_b.get(j) {
                    walk.shared(rb.clone());
                }
                block += 1;
            }
            continue;
        }
        match &mut region {
            Some((ra, rb)) => {
                ra.end = oa.end;
                rb.end = ob.end;
            }
            None => region = Some((oa, ob)),
        }
    }
    if let Some((ra, rb)) = region.take() {
        flush_region(ra, rb, a, b, segs_a, segs_b, &mut block, walk);
    }
}

/// Lines the two texts up: frontmatter keys, then blocks, then words
/// inside changed blocks. A is first converted to B's line endings (see
/// the module docs); every range in the result indexes
/// [`Hunks::a_text`] and `b`.
///
/// ```
/// let hunked = delu_sync::hunks("One.\n\nTwo.\n", "One.\n\n2.\n");
/// assert_eq!(hunked.len(), 1);
/// assert_eq!(hunked.as_slice()[0].grain, delu_sync::Grain::Words);
/// ```
#[must_use]
pub fn hunks(a: &str, b: &str) -> Hunks {
    let a_text = a_in_b_eol(a, b);
    let (la, lb) = (locate(&a_text), locate(b));
    let (pa, pb) = (split(&la), split(&lb));
    let mut walk = Walk {
        cols: Vec::new(),
        list: Vec::new(),
    };
    prefix_columns(&la, &lb, &pa, &pb, &mut walk);
    let (segs_a, segs_b) = (segment_ranges(&pa), segment_ranges(&pb));
    body_columns(&a_text, b, &segs_a, &segs_b, &mut walk);
    Hunks {
        a: a_text,
        list: walk.list,
        cols: walk.cols,
    }
}

/// The result as pieces of the converted A text and of B: a hunk in
/// `take_a` contributes its A range, everything else comes from B.
/// Adjacent pieces from the same side are coalesced. Ids in `take_a`
/// that the hunks do not know are ignored.
///
/// ```
/// use std::collections::BTreeSet;
///
/// let (a, b) = ("New words.\n", "Old words.\n");
/// let hunked = delu_sync::hunks(a, b);
/// let none = delu_sync::compose(&hunked, &BTreeSet::new());
/// assert_eq!(delu_sync::render(a, b, &none).unwrap(), b);
/// ```
#[must_use]
pub fn compose(hunked: &Hunks, take_a: &BTreeSet<HunkId>) -> Vec<Piece> {
    fn push(out: &mut Vec<Piece>, side: Side, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.side == side && last.range.end == range.start => {
                last.range.end = range.end;
            }
            _ => out.push(Piece { side, range }),
        }
    }
    let mut out = Vec::new();
    for col in &hunked.cols {
        match col {
            Column::Shared(b) => push(&mut out, Side::B, b.clone()),
            Column::Hunk(i) => {
                if let Some(h) = hunked.list.get(*i) {
                    if take_a.contains(&h.id) {
                        push(&mut out, Side::A, h.a.clone());
                    } else {
                        push(&mut out, Side::B, h.b.clone());
                    }
                }
            }
        }
    }
    out
}

/// Renders pieces back into a text: the only way a picked result is built,
/// and it only ever copies bytes out of `a` and `b`. A piece whose range
/// is reversed, out of bounds, or not on char boundaries is an error;
/// nothing is rendered then.
///
/// ```
/// use delu_sync::{Piece, Side};
///
/// let pieces = [Piece { side: Side::A, range: 0..3 }];
/// assert_eq!(delu_sync::render("new", "old", &pieces).unwrap(), "new");
/// let bad = [Piece { side: Side::B, range: 0..99 }];
/// assert!(delu_sync::render("new", "old", &bad).is_err());
/// ```
///
/// # Errors
///
/// Returns [`Error::InvalidPiece`] if any piece does not slice its side.
pub fn render(a: &str, b: &str, pieces: &[Piece]) -> Result<String, Error> {
    let total: usize = pieces.iter().fold(0, |n, p| {
        n.saturating_add(p.range.end.saturating_sub(p.range.start))
    });
    let mut out = String::with_capacity(total);
    for (i, piece) in pieces.iter().enumerate() {
        let text = match piece.side {
            Side::A => a,
            Side::B => b,
        };
        let valid = piece.range.start <= piece.range.end
            && piece.range.end <= text.len()
            && text.is_char_boundary(piece.range.start)
            && text.is_char_boundary(piece.range.end);
        if !valid {
            return Err(Error::InvalidPiece(format!(
                "piece {i} is {}..{} in a {}-byte text",
                piece.range.start,
                piece.range.end,
                text.len()
            )));
        }
        match text.get(piece.range.clone()) {
            Some(s) => out.push_str(s),
            None => {
                return Err(Error::InvalidPiece(format!(
                    "piece {i} does not slice its text"
                )));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_with(a: &str, b: &str, take: &BTreeSet<HunkId>) -> String {
        let hunked = hunks(a, b);
        let pieces = compose(&hunked, take);
        render(hunked.a_text(), b, &pieces).expect("composed pieces slice both texts")
    }

    fn all(hunked: &Hunks) -> BTreeSet<HunkId> {
        hunked.as_slice().iter().map(|h| h.id).collect()
    }

    fn check_all_or_none(a: &str, b: &str) {
        let hunked = hunks(a, b);
        assert_eq!(render_with(a, b, &BTreeSet::new()), b, "none taken is B");
        assert_eq!(
            render_with(a, b, &all(&hunked)),
            hunked.a_text(),
            "all taken is converted A"
        );
    }

    #[test]
    fn nothing_is_b_and_everything_is_a() {
        for (a, b) in [
            ("", ""),
            ("", "Only in B.\n"),
            ("Only in A.\n", ""),
            ("Same.\n", "Same.\n"),
            (
                "One.\n\nTwo changed.\n\nThree.\n",
                "One.\n\nTwo.\n\nThree.\n",
            ),
            ("Para added.\n\nKept.\n", "Kept.\n"),
            ("Kept.\n", "Para added.\n\nKept.\n"),
            ("First.\n\nSecond.\n", "Second.\n\nFirst.\n"),
            ("# Head\n\n- one\n- two\n", "# Head\n\n- one\n- 2\n"),
            ("No trailing newline", "Other trailing"),
            ("你好世界。\n", "你好，世界。\n"),
        ] {
            check_all_or_none(a, b);
        }
    }

    #[test]
    fn word_hunks_group_by_sentence_and_block() {
        let a = "One stays. Two brave words here. Three stays.\n\nNext para.\n";
        let b = "One stays. Two old words here. Three stays.\n\nNext para changed.\n";
        let hunked = hunks(a, b);
        assert!(!hunked.is_empty());
        let first_block: Vec<&Hunk> = hunked.as_slice().iter().filter(|h| h.block == 0).collect();
        assert!(
            first_block
                .iter()
                .any(|h| h.sentence == 1 && h.grain == Grain::Words),
            "sentence 2 changed: {first_block:?}"
        );
        assert!(
            first_block
                .iter()
                .all(|h| h.sentence == 1 && h.grain == Grain::Words),
            "only sentence 2 changed: {first_block:?}"
        );
        assert!(
            hunked.as_slice().iter().any(|h| h.block == 1),
            "second paragraph change is block 1"
        );
        check_all_or_none(a, b);
    }

    #[test]
    fn oversized_pair_is_one_block_hunk() {
        let wide = |w: &str| format!("{}tail.\n", w.repeat(1200));
        let (a, b) = (wide("alpha "), wide("beta "));
        let hunked = hunks(&a, &b);
        assert_eq!(hunked.len(), 1);
        assert_eq!(hunked.as_slice()[0].grain, Grain::Block);
        check_all_or_none(&a, &b);
    }

    #[test]
    fn a_taken_key_moves_its_raw_lines() {
        let a = "---\nmood: bright\n  deep: yes\nnew: key\n---\nBody.\n";
        let b = "---\nmood: calm\n  deep: yes\n---\nBody.\n";
        let hunked = hunks(a, b);
        let mood = hunked
            .as_slice()
            .iter()
            .find(|h| {
                h.grain == Grain::FrontmatterKey
                    && a.get(h.a.clone()) == Some("mood: bright\n  deep: yes\n")
            })
            .expect("mood is its own hunk, continuation lines included");
        let take: BTreeSet<HunkId> = [mood.id].into_iter().collect();
        let out = render_with(a, b, &take);
        assert_eq!(out, "---\nmood: bright\n  deep: yes\n---\nBody.\n");
        check_all_or_none(a, b);
    }

    #[test]
    fn unparsable_frontmatter_is_one_hunk() {
        // Duplicate keys have no key-wise lining up.
        let a = "---\ntag: one\ntag: two\n---\nBody.\n";
        let b = "---\ntag: mine\ntag: also mine\n---\nBody.\n";
        let hunked = hunks(a, b);
        let fm: Vec<&Hunk> = hunked
            .as_slice()
            .iter()
            .filter(|h| h.grain == Grain::Frontmatter)
            .collect();
        assert_eq!(fm.len(), 1);
        check_all_or_none(a, b);
        // No key lines at all: also one row.
        let hunked = hunks(
            "---\njust words\n---\nBody.\n",
            "---\nother words\n---\nBody.\n",
        );
        assert_eq!(hunked.len(), 1);
        assert_eq!(hunked.as_slice()[0].grain, Grain::Frontmatter);
    }

    #[test]
    fn one_sided_frontmatter_and_only_frontmatter() {
        check_all_or_none("---\nk: v\n---\nBody.\n", "Body.\n");
        check_all_or_none("Body.\n", "---\nk: v\n---\nBody.\n");
        check_all_or_none("---\nk: v\n---\n", "---\nk: w\n---\n");
        check_all_or_none("---\nk: v\n---\n", "");
        check_all_or_none("", "---\nk: v\n---\n");
    }

    #[test]
    fn bom_and_crlf_survive() {
        let a = "\u{feff}New words here.\nSecond line.\n";
        let b = "\u{feff}Old words here.\r\nSecond line.\r\n";
        let hunked = hunks(a, b);
        assert_eq!(render_with(a, b, &BTreeSet::new()), b);
        assert_eq!(
            render_with(a, b, &all(&hunked)),
            "\u{feff}New words here.\r\nSecond line.\r\n",
            "all taken is A in B's line endings, BOM kept"
        );
        // BOM only on B is B's to keep.
        check_all_or_none("Words.\n", "\u{feff}Words.\n");
        check_all_or_none("\u{feff}Words.\n", "Words.\n");
    }

    #[test]
    fn render_rejects_bad_pieces() {
        let bad = [
            Piece {
                side: Side::A,
                range: 0..99,
            },
            Piece {
                side: Side::B,
                range: std::ops::Range { start: 3, end: 1 },
            },
            Piece {
                side: Side::A,
                range: 0..1,
            },
        ];
        for piece in &bad {
            assert!(
                matches!(
                    render("éé", "bb", std::slice::from_ref(piece)),
                    Err(Error::InvalidPiece(_))
                ),
                "rejected: {piece:?}"
            );
        }
        // The same ranges on boundaries render fine.
        let ok = [Piece {
            side: Side::A,
            range: 0..2,
        }];
        assert_eq!(render("éé", "bb", &ok).unwrap(), "é");
    }

    #[test]
    fn unknown_take_ids_are_ignored() {
        let hunked = hunks("New.\n", "Old.\n");
        let take: BTreeSet<HunkId> = [HunkId(999)].into_iter().collect();
        let pieces = compose(&hunked, &take);
        assert_eq!(render("New.\n", "Old.\n", &pieces).unwrap(), "Old.\n");
    }
}
