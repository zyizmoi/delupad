//! Block-aware three-way merge of a note.

use crate::diff3::{Chunk, merge_words, merge3};
use crate::frontmatter::{self, Fm, KeyConflict};
use crate::resolve::{CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN};
use delu_md::{Eol, NoteLayout, locate};
use std::ops::Range;

/// Where in the note a conflict is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConflictLocation {
    /// In the text below the frontmatter.
    Body,
    /// A frontmatter property both sides changed. The first device's (in
    /// device-name order) value stays in the frontmatter; the other device's raw
    /// entry lines sit in a clash pair right after the closing fence.
    Property(String),
}

/// A place where the two sides could not be merged and both versions were kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRegion {
    /// Where the conflict is.
    pub location: ConflictLocation,
    /// The text both sides started from.
    pub base: String,
    /// The first device's version (device-name order, see [`merge_markdown`]).
    pub ours: String,
    /// The other device's version.
    pub theirs: String,
    /// Byte range of the clash pair in [`MergeOutcome::text`].
    pub range: Range<usize>,
}

/// The result of [`merge_markdown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeOutcome {
    /// The merged note.
    pub text: String,
    /// Where both versions were kept; empty for a clean merge.
    pub conflicts: Vec<ConflictRegion>,
}

impl MergeOutcome {
    /// True if the merge needed no clash pair.
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }

    fn clean(text: &str) -> Self {
        Self {
            text: text.to_string(),
            conflicts: Vec::new(),
        }
    }
}
/// Whether `theirs` sorts first: by device name, or by the texts' bytes when
/// the names are equal or either is empty (fallback step 7 — an unknown name
/// must not order differently on a device that knows it).
fn theirs_first(ours: &str, theirs: &str, names: (&str, &str)) -> bool {
    if names.0.is_empty() || names.1.is_empty() {
        theirs < ours
    } else {
        names.1 < names.0 || (names.0 == names.1 && theirs < ours)
    }
}

/// Three-way merges a note: `base` is the last synced version, `ours` and `theirs` the two
/// diverged edits.
///
/// * The note is split into delu-md blocks. Blocks changed on one side only are taken from that
///   side; untouched blocks keep their exact bytes.
/// * If both sides changed the same stretch of blocks, the text is merged word by word, so two
///   edits in one paragraph that do not overlap both survive.
/// * Both versions are kept in a clash pair (see the crate docs) and listed in
///   [`MergeOutcome::conflicts`] only for truly overlapping edits: the same words
///   changed differently, or a block edited on one side and deleted on the other.
///   Different insertions at the same spot compose instead (§3.3).
/// * Frontmatter is merged key by key; list values such as `tags` are merged as sets.
/// * Every line keeps its own bytes: the opening fence, the key lines, the closing fence and
///   every body line are copied verbatim, never normalised to one line ending.
///
/// ```
/// use delu_sync::merge_markdown;
///
/// let base = "One. Two.\n";
/// let out = merge_markdown(base, "One! Two.\n", "One. Two!\n", ("laptop", "phone"));
/// assert_eq!(out.text, "One! Two!\n");
///
/// let out = merge_markdown(base, "One! Two.\n", "One? Two.\n", ("laptop", "phone"));
/// assert_eq!(out.conflicts.len(), 1);
/// assert!(out.text.starts_with("<!-- delu-clash -->"));
/// ```
pub fn merge_markdown(base: &str, ours: &str, theirs: &str, names: (&str, &str)) -> MergeOutcome {
    if ours == theirs || theirs == base {
        return MergeOutcome::clean(ours);
    }
    if ours == base {
        return MergeOutcome::clean(theirs);
    }
    // Canonical order (§3.1): device-name order, byte order of the texts when
    // the names are equal or either is empty — so both devices compute the
    // same merged file, clash spans included, whichever side each passes first.
    let swap = theirs_first(ours, theirs, names);
    if swap {
        merge_same_eol(base, theirs, ours, (names.1, names.0))
    } else {
        merge_same_eol(base, ours, theirs, names)
    }
}

/// A note split into its frontmatter and the body segments that follow it.
pub(crate) struct Parts<'a> {
    /// The one layout the whole split was built from.
    pub(crate) layout: &'a NoteLayout<'a>,
    /// A leading UTF-8 BOM, kept separate from the frontmatter range (which starts after it).
    pub(crate) bom: &'a str,
    pub(crate) fm: Option<Fm<'a>>,
    /// The body cut at block ends, so the segments concatenate to the exact body. Each segment
    /// is one block plus the gap before it; the last may be just what follows the last block.
    pub(crate) segments: Vec<&'a str>,
}

pub(crate) fn split<'a>(layout: &'a NoteLayout<'a>) -> Parts<'a> {
    let src = layout.bytes;
    let bom = layout.bom();
    let doc = delu_md::parse_with_layout(layout);
    // Without front matter the body starts after the BOM, not at byte 0; the BOM is written
    // separately, so leaving it in the segments would double it on every merge.
    let body_start = layout.body_start.0.0;
    let fm = layout.front_matter_text().and_then(|head| {
        let inner = head.get(head.find('\n')? + 1..)?;
        let raw = inner.get(..inner.rfind('\n').map_or(0, |i| i + 1))?;
        Some(Fm { head, raw })
    });
    let mut cuts = vec![body_start];
    for b in doc.blocks() {
        if cuts.last().is_some_and(|&last| b.range.end > last) && b.range.end <= src.len() {
            cuts.push(b.range.end);
        }
    }
    if cuts.last().is_some_and(|&last| last < src.len()) {
        cuts.push(src.len());
    }
    let segments = cuts
        .windows(2)
        .filter_map(|w| src.get(*w.first()?..*w.get(1)?))
        .filter(|s| !s.is_empty())
        .collect();
    Parts {
        layout,
        bom,
        fm,
        segments,
    }
}

/// The EOL that follows the front matter: the closing fence's, else its opening one.
fn head_eol(layout: &NoteLayout<'_>) -> Eol {
    layout.front_matter.as_ref().map_or_else(
        || layout.neighbour_eol(layout.body_start.0),
        |f| f.close_eol.unwrap_or(f.open_eol),
    )
}

/// The first line ending in `text`, if it has one.
pub(crate) fn first_eol(text: &str) -> Option<Eol> {
    text.find('\n').map(|i| {
        if i > 0 && text.as_bytes().get(i - 1) == Some(&b'\r') {
            Eol::Crlf
        } else {
            Eol::Lf
        }
    })
}

fn leading_ws(s: &str) -> &str {
    s.get(..s.len() - s.trim_start().len()).unwrap_or_default()
}

/// The block clash pair for one whole-chunk conflict, without a trailing line
/// break: version one between the open token and the divider, version two
/// between the divider and the close token, each copied as it stands apart
/// from the line breaks the pair adds around it.
fn clash_block(first: &str, second: &str, eol: &str) -> String {
    let mut out = format!("{CLASH_OPEN}{eol}");
    for (text, token) in [(first, CLASH_ALSO), (second, CLASH_CLOSE)] {
        let text = text.trim_matches(['\r', '\n']);
        if !text.is_empty() {
            out.push_str(text);
            out.push_str(eol);
        }
        out.push_str(token);
        out.push_str(eol);
    }
    out.truncate(out.trim_end_matches(['\r', '\n']).len());
    out
}

/// The inline clash pair for one sentence: the same tokens, in one line.
fn clash_inline(first: &str, second: &str) -> String {
    format!("{CLASH_OPEN}{first}{CLASH_ALSO}{second}{CLASH_CLOSE}")
}

/// The property clash pair after the frontmatter fence: the other device's raw
/// entry lines between the open and close tokens, no divider (§3.6).
fn clash_property(entry: &str, eol: &str) -> String {
    let entry = entry.trim_matches(['\r', '\n']);
    format!("{CLASH_OPEN}{eol}{entry}{eol}{CLASH_CLOSE}")
}

/// The block clash pair around two whole texts, in device-name order (byte
/// order of the texts when the names are equal): the §4 form for non-Markdown
/// text files, whose merged word pass found a clash.
pub(crate) fn clash_pair_text(ours: &str, theirs: &str, names: (&str, &str)) -> String {
    let (first, second) = if theirs_first(ours, theirs, names) {
        (theirs, ours)
    } else {
        (ours, theirs)
    };
    let eol = first_eol(first)
        .or_else(|| first_eol(second))
        .unwrap_or(Eol::Lf);
    clash_block(first, second, eol.as_str())
}

/// Line-level narrowing for non-Markdown text files (fallback spec §4/§5):
/// lines align by diff against the base (empty base = pure insertions, shared
/// lines once); an aligned line both sides changed merges by words or pairs
/// alone. Returns the merged text and its clash spans.
pub(crate) fn narrow_lines(
    base: &str,
    ours: &str,
    theirs: &str,
    names: (&str, &str),
) -> (String, Vec<crate::resolve::ClashConflict>) {
    let line_ranges = |s: &str| -> Vec<Range<usize>> {
        let mut ranges = Vec::new();
        let mut start = 0;
        for (i, c) in s.char_indices() {
            if c == '\n' {
                ranges.push(start..i + 1);
                start = i + 1;
            }
        }
        if start < s.len() {
            ranges.push(start..s.len());
        }
        ranges
    };
    let sub = |b1: &str, o1: &str, t1: &str| -> (String, Vec<SentenceClash>) {
        if let Some(merged) = merge_words(b1, o1, t1, names) {
            return (merged, Vec::new());
        }
        let text = clash_pair_text(o1, t1, names);
        let spans = crate::find_clashes(&text)
            .into_iter()
            .map(|c| SentenceClash {
                range: c.range,
                base: break_trimmed(b1).to_string(),
                first: c.first,
                second: c.second,
            })
            .collect();
        (text, spans)
    };
    let (text, spans) = align_merge(
        base,
        ours,
        theirs,
        &line_ranges(base),
        &line_ranges(ours),
        &line_ranges(theirs),
        names,
        &sub,
    );
    let clash_spans = spans
        .into_iter()
        .map(|s| crate::resolve::ClashConflict {
            first: s.first,
            second: s.second,
            range: s.range,
        })
        .collect();
    (text, clash_spans)
}

/// Byte ranges of the sentences in `text`: a sentence ends at `.`, `!`, `?` or
/// `。` followed by whitespace or the end of the text (the rule `pick` groups
/// by). Ranges exclude the whitespace between sentences.
fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?' | '。' | '！' | '？')
            && (matches!(c, '。' | '！' | '？')
                || chars.peek().is_none_or(|&(_, n)| n.is_whitespace()))
        {
            out.push(start..i + c.len_utf8());
            while chars.peek().is_some_and(|&(_, n)| n.is_whitespace()) {
                chars.next();
            }
            start = chars.peek().map_or(text.len(), |&(j, _)| j);
        }
    }
    if start < text.len() {
        out.push(start..text.len());
    }
    out
}

/// One sentence clash inside a sentence-merged chunk: its byte range in the
/// merged chunk text and the base and both side sentences.
struct SentenceClash {
    range: Range<usize>,
    base: String,
    first: String,
    second: String,
}

/// `text` without leading or trailing line breaks.
fn break_trimmed(text: &str) -> &str {
    text.trim_matches(['\r', '\n'])
}

/// The slice of `s` at `range`, or empty when it does not fit.
fn slice_of<'a>(s: &'a str, r: &Range<usize>) -> &'a str {
    s.get(r.clone()).unwrap_or_default()
}

/// Whether `text` parses as exactly one paragraph block. The sentence step
/// takes only these: every other block kind (heading, fence, quote, table,
/// list, HTML) keeps a block pair, so a clash mark can never split or wrap a
/// block construct (review H2).
fn single_paragraph(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.contains("\n\n") || t.contains("\r\n\r\n") {
        return false;
    }
    if !t.contains('\n') {
        // One line: a paragraph unless it starts a block construct. The parse
        // below stays authoritative for multi-line text.
        let first = t.as_bytes().first().copied().unwrap_or(b' ');
        if matches!(
            first,
            b'#' | b'>'
                | b'-'
                | b'+'
                | b'*'
                | b'|'
                | b'`'
                | b'~'
                | b'<'
                | b'='
                | b'['
                | b'!'
                | b'_'
        ) {
            return false;
        }
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && matches!(t.as_bytes().get(digits), Some(b'.' | b')')) {
            return false;
        }
        return true;
    }
    let doc = delu_md::parse(text);
    doc.blocks().len() == 1
        && matches!(
            doc.blocks().first().map(|b| &b.kind),
            Some(delu_md::BlockKind::Paragraph)
        )
}

/// Sentence-merged chunk text (§3.2 step 2), or `None` when the sentence step
/// does not apply: the chunk is not a single paragraph on every side, or the
/// sides have different sentence counts. A sentence changed on one side takes
/// that side; the same sentence changed differently on both sides becomes an
/// inline clash pair. Whitespace between sentences keeps the taken side's bytes.
fn sentence_merge(base: &str, ours: &str, theirs: &str) -> Option<(String, Vec<SentenceClash>)> {
    let (b, o, t) = (
        break_trimmed(base),
        break_trimmed(ours),
        break_trimmed(theirs),
    );
    let eligible = !b.is_empty() && [b, o, t].iter().all(|s| single_paragraph(s));
    if !eligible {
        return None;
    }
    let (bs, os, ts) = (sentences(b), sentences(o), sentences(t));
    if bs.is_empty() || os.len() != bs.len() || ts.len() != bs.len() {
        return None;
    }
    let mut out = String::new();
    if let Some(first) = bs.first() {
        out.push_str(b.get(..first.start).unwrap_or_default());
    }
    let mut spans = Vec::new();
    let mut prev_src: Option<(&str, &[Range<usize>])> = None;
    for i in 0..bs.len() {
        let range = &bs[i];
        let (bb, oo, tt) = (slice_of(b, range), slice_of(o, &os[i]), slice_of(t, &ts[i]));
        // The whitespace before this sentence keeps the previous sentence's
        // taken side's bytes (L1): a side that changed the separator after its
        // sentence keeps it.
        if i > 0 {
            let (src, ranges) = prev_src.unwrap_or((o, &os));
            out.push_str(
                src.get(ranges[i - 1].end..ranges[i].start)
                    .unwrap_or_default(),
            );
        }
        if oo == tt {
            out.push_str(oo);
            prev_src = Some((o, &os));
        } else if oo == bb {
            out.push_str(tt);
            prev_src = Some((t, &ts));
        } else if tt == bb {
            out.push_str(oo);
            prev_src = Some((o, &os));
        } else {
            let start = out.len();
            out.push_str(&clash_inline(oo, tt));
            spans.push(SentenceClash {
                range: start..out.len(),
                base: bb.to_string(),
                first: oo.to_string(),
                second: tt.to_string(),
            });
            prev_src = Some((o, &os));
        }
    }
    if let Some((src, ranges)) = prev_src
        && let Some(last) = ranges.last()
    {
        out.push_str(src.get(last.end..).unwrap_or_default());
    }
    // Postcondition (§6): the splice must still be one paragraph, or the
    // caller pairs the span as a block instead of inventing structure.
    // Token-carrying text parses as a paragraph when its structure is one;
    // the stripped check only runs when that already fails.
    if !single_paragraph(&out) {
        let stripped = out
            .replace(CLASH_OPEN, "")
            .replace(CLASH_ALSO, "")
            .replace(CLASH_CLOSE, "");
        if !single_paragraph(&stripped) {
            return None;
        }
    }
    Some((out, spans))
}

/// The common list marker prefix (through the first space) of three items, if all share it.
fn common_marker<'a>(base: &'a str, ours: &'a str, theirs: &'a str) -> Option<&'a str> {
    let marker = |s: &'a str| s.get(..s.find(' ')? + 1);
    let (mb, mo, mt) = (marker(base)?, marker(ours)?, marker(theirs)?);
    (mb == mo && mo == mt).then_some(mb)
}

/// The side slice for aligned unit indices (empty when the side deleted it):
/// from the first unit's start to the last unit's end, gaps included.
fn aligned_slice<'x>(text: &'x str, ranges: &[Range<usize>], idxs: &Range<usize>) -> &'x str {
    if idxs.start == usize::MAX || idxs.start >= idxs.end {
        return "";
    }
    let (Some(fr), Some(lr)) = (ranges.get(idxs.start), ranges.get(idxs.end - 1)) else {
        return "";
    };
    text.get(fr.start..lr.end).unwrap_or_default()
}

/// Precomputed boundaries around inserted units: for each side unit, the end
/// of the previous mapped-or-inserted unit and the start of the next one, so
/// an inserted slice costs O(1) instead of scanning the alignment (R4-H1).
struct SideIndex {
    prev_end: Vec<usize>,
    next_start: Vec<usize>,
}

fn side_index(al: &crate::diff3::Alignment, ranges: &[Range<usize>], text_len: usize) -> SideIndex {
    let n = ranges.len();
    let mut marked = vec![false; n];
    for r in al.map.iter().chain(al.inserts.iter()) {
        for x in r.clone() {
            if let Some(m) = marked.get_mut(x) {
                *m = true;
            }
        }
    }
    let mut prev_end = vec![0; n];
    let mut last_end = 0;
    for i in 0..n {
        prev_end[i] = last_end;
        if marked[i] {
            last_end = ranges.get(i).map_or(last_end, |r| r.end);
        }
    }
    let mut next_start = vec![text_len; n];
    let mut next = text_len;
    for i in (0..n).rev() {
        next_start[i] = next;
        if marked[i] {
            next = ranges.get(i).map_or(next, |r| r.start);
        }
    }
    SideIndex {
        prev_end,
        next_start,
    }
}

/// The side slice for one inserted unit: from the previous unit's end
/// through this unit's end, plus its trailing gap only when `trailing`
/// (the caller decides who separates the next piece, R4-M2).
fn inserted_slice<'x>(
    text: &'x str,
    ranges: &[Range<usize>],
    index: &SideIndex,
    side_idx: usize,
    trailing: bool,
) -> &'x str {
    let start = index.prev_end.get(side_idx).copied().unwrap_or(0);
    let end = if trailing {
        index
            .next_start
            .get(side_idx)
            .copied()
            .unwrap_or(text.len())
    } else {
        ranges.get(side_idx).map_or(start, |r| r.end)
    };
    text.get(start..end).unwrap_or_default()
}

/// One aligned triple's merge: merged piece plus its clash spans (ranges
/// relative to the piece).
type Submerge<'a> = &'a dyn Fn(&str, &str, &str) -> (String, Vec<SentenceClash>);

/// Which side an aligned piece came from, for gap sourcing.
#[derive(Clone, Copy)]
enum Src {
    Ours,
    Theirs,
    Base,
}

// Reason: one assembly loop over positions with insertion pairing and gap rules; splitting it would scatter the seam logic.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
/// Aligned merge over unit ranges (fallback spec §4 step 5): units align by
/// the two pairwise diffs against the base, never by counting. Insertions at
/// a position pair by index through the word merge (both kept, §3.3); each
/// aligned triple goes through `sub`. Gaps between units keep the previous
/// piece's side breaks, and a piece's own gap follows its insertions.
fn align_merge(
    b: &str,
    o: &str,
    t: &str,
    branges: &[Range<usize>],
    orngs: &[Range<usize>],
    trngs: &[Range<usize>],
    names: (&str, &str),
    sub: Submerge<'_>,
) -> (String, Vec<SentenceClash>) {
    let bt: Vec<&str> = branges.iter().map(|r| slice_of(b, r)).collect();
    let ot: Vec<&str> = orngs.iter().map(|r| slice_of(o, r)).collect();
    let tt: Vec<&str> = trngs.iter().map(|r| slice_of(t, r)).collect();
    let ao = crate::diff3::align(&bt, &ot);
    let at = crate::diff3::align(&bt, &tt);
    let (o_ix, t_ix) = (
        side_index(&ao, orngs, o.len()),
        side_index(&at, trngs, t.len()),
    );
    let mut out = String::new();
    let mut spans = Vec::new();
    let mut inserted_since_piece = false;
    let mut prev_unit: Option<(Src, usize)> = None;
    for pos in 0..=branges.len() {
        #[allow(clippy::enum_glob_use)]
        use Src::*;
        let (piece, subs, src): (String, Vec<SentenceClash>, Src) = if pos < branges.len() {
            let b1 = slice_of(b, &branges[pos]);
            let o1 = aligned_slice(o, orngs, &ao.map[pos]);
            let t1 = aligned_slice(t, trngs, &at.map[pos]);
            if o1 == t1 {
                (o1.to_string(), Vec::new(), Ours)
            } else if o1 == b1 {
                (t1.to_string(), Vec::new(), Theirs)
            } else if t1 == b1 {
                (o1.to_string(), Vec::new(), Ours)
            } else {
                let (piece, subs) = sub(b1, o1, t1);
                (piece, subs, Ours)
            }
        } else {
            (String::new(), Vec::new(), Base)
        };
        let base_gap: &str = if pos < branges.len() {
            let gap_start = if pos == 0 {
                0
            } else {
                branges.get(pos - 1).map_or(0, |r| r.end)
            };
            b.get(gap_start..branges.get(pos).map_or(b.len(), |r| r.start))
                .unwrap_or_default()
        } else {
            ""
        };
        let piece_gap: &str = if pos == 0 {
            base_gap
        } else {
            match src {
                Ours => {
                    let f = ao.map[pos].start;
                    if f == usize::MAX {
                        base_gap
                    } else {
                        let st = o_ix.prev_end.get(f).copied().unwrap_or(0);
                        let ust = orngs.get(f).map_or(st, |r| r.start);
                        o.get(st..ust).unwrap_or(base_gap)
                    }
                }
                Theirs => {
                    let f = at.map[pos].start;
                    if f == usize::MAX {
                        base_gap
                    } else {
                        let st = t_ix.prev_end.get(f).copied().unwrap_or(0);
                        let ust = trngs.get(f).map_or(st, |r| r.start);
                        t.get(st..ust).unwrap_or(base_gap)
                    }
                }
                Base => base_gap,
            }
        };
        let follow_gap = !piece_gap.is_empty();
        let o_ins = ao
            .inserts
            .get(pos)
            .cloned()
            .unwrap_or(usize::MAX..usize::MAX);
        let t_ins = at
            .inserts
            .get(pos)
            .cloned()
            .unwrap_or(usize::MAX..usize::MAX);
        let insertions_exist = !o_ins.is_empty() || !t_ins.is_empty();
        // The gap after the previous piece keeps that piece's side's breaks
        // (R5-M1): emitted before insertions from that side (their slices then
        // shed their leading gap), or alone when nothing inserts here.
        let prev_gap: &str = match prev_unit {
            Some((Ours, u)) => {
                let end = orngs.get(u).map_or(0, |r| r.end);
                let nxt = o_ix.next_start.get(u).copied().unwrap_or(o.len());
                o.get(end..nxt).unwrap_or_default()
            }
            Some((Theirs, u)) => {
                let end = trngs.get(u).map_or(0, |r| r.end);
                let nxt = t_ix.next_start.get(u).copied().unwrap_or(t.len());
                t.get(end..nxt).unwrap_or_default()
            }
            _ => "",
        };
        let ins_from_prev = match prev_unit {
            Some((Ours, _)) => !o_ins.is_empty(),
            Some((Theirs, _)) => !t_ins.is_empty(),
            _ => false,
        };
        let emit_prev_gap = pos > 0
            && !inserted_since_piece
            && (ins_from_prev || (!piece.is_empty() && !insertions_exist));
        if emit_prev_gap {
            out.push_str(prev_gap);
        }
        for j in 0..o_ins.len().max(t_ins.len()) {
            let start = out.len();
            let o_trail = !follow_gap && j + 1 >= o_ins.len();
            let t_trail = !follow_gap && j + 1 >= t_ins.len();
            let oi = if j < o_ins.len() {
                Some(o_ins.start + j)
            } else {
                None
            };
            let ti = if j < t_ins.len() {
                Some(t_ins.start + j)
            } else {
                None
            };
            let strip_o = emit_prev_gap && matches!(prev_unit, Some((Ours, _)));
            let strip_t = emit_prev_gap && matches!(prev_unit, Some((Theirs, _)));
            let piece = match (oi, ti) {
                (Some(oi), Some(ti)) => {
                    let os_raw = inserted_slice(o, orngs, &o_ix, oi, o_trail);
                    let ts_raw = inserted_slice(t, trngs, &t_ix, ti, t_trail);
                    let os = if strip_o {
                        os_raw.trim_start_matches(['\r', '\n'])
                    } else {
                        os_raw
                    };
                    let ts = if strip_t {
                        ts_raw.trim_start_matches(['\r', '\n'])
                    } else {
                        ts_raw
                    };
                    // Both sides replaced the base unit here: pair, never word-merge
                    // unrelated texts into a composed paragraph (R5-H1) — unless
                    // both inserts are clear revisions of the base unit (most of
                    // their words preserved), where composing is the revision merge.
                    let both_replaced = pos < branges.len()
                        && aligned_slice(o, orngs, &ao.map[pos]).is_empty()
                        && aligned_slice(t, trngs, &at.map[pos]).is_empty();
                    let counterparts = both_replaced && {
                        let base_words: std::collections::HashSet<&str> =
                            slice_of(b, &branges[pos]).split_whitespace().collect();
                        let overlap = |s: &str| {
                            let words: std::collections::HashSet<&str> =
                                s.split_whitespace().collect();
                            let shared = words.iter().filter(|w| base_words.contains(*w)).count();
                            shared * 5 >= words.len() * 3
                        };
                        overlap(os) && overlap(ts)
                    };
                    if both_replaced && !counterparts {
                        clash_pair_text(os, ts, names)
                    } else if both_replaced {
                        match merge_words(slice_of(b, &branges[pos]), os, ts, names) {
                            Some(merged) => merged,
                            None => clash_pair_text(os, ts, names),
                        }
                    } else {
                        match merge_words("", os, ts, names) {
                            Some(merged) => {
                                // Both-kept concatenation must not fuse the two
                                // inserts into one line when neither slice carries
                                // a gap at the seam (chunk-start inserts, R5-M1).
                                let seam = !os.ends_with(|c: char| c.is_whitespace())
                                    && !ts.starts_with(|c: char| c.is_whitespace());
                                if seam && merged.starts_with(os) && merged.len() > os.len() {
                                    let mut m = String::with_capacity(merged.len() + 1);
                                    m.push_str(os);
                                    m.push('\n');
                                    m.push_str(&merged[os.len()..]);
                                    m
                                } else {
                                    merged
                                }
                            }
                            None => clash_pair_text(os, ts, names),
                        }
                    }
                }
                (Some(oi), None) => {
                    let s = inserted_slice(o, orngs, &o_ix, oi, o_trail);
                    if strip_o {
                        s.trim_start_matches(['\r', '\n']).to_string()
                    } else {
                        s.to_string()
                    }
                }
                (None, Some(ti)) => {
                    let s = inserted_slice(t, trngs, &t_ix, ti, t_trail);
                    if strip_t {
                        s.trim_start_matches(['\r', '\n']).to_string()
                    } else {
                        s.to_string()
                    }
                }
                (None, None) => String::new(),
            };
            out.push_str(&piece);
            if !piece.is_empty() {
                inserted_since_piece = true;
            }
            if piece.contains(CLASH_OPEN) {
                for s in crate::find_clashes(&piece) {
                    spans.push(SentenceClash {
                        range: start + s.range.start..start + s.range.end,
                        base: String::new(),
                        first: s.first,
                        second: s.second,
                    });
                }
            }
        }
        if pos < branges.len() && !piece.is_empty() {
            // Gap before the piece follows its own side; with no insertions it
            // was already emitted as the previous piece's trailing gap.
            if insertions_exist || inserted_since_piece {
                out.push_str(piece_gap);
            }
            let start = out.len();
            out.push_str(&piece);
            for s in subs {
                spans.push(SentenceClash {
                    range: start + s.range.start..start + s.range.end,
                    base: s.base,
                    first: s.first,
                    second: s.second,
                });
            }
            match src {
                Ours => {
                    let m = &ao.map[pos];
                    if m.start != usize::MAX {
                        prev_unit = Some((Ours, m.end - 1));
                    }
                }
                Theirs => {
                    let m = &at.map[pos];
                    if m.start != usize::MAX {
                        prev_unit = Some((Theirs, m.end - 1));
                    }
                }
                Base => {}
            }
            inserted_since_piece = false;
        }
    }
    if let Some(last) = branges.last() {
        out.push_str(b.get(last.end..).unwrap_or_default());
    }
    (out, spans)
}

/// List-item merge for one list block (§3.2 list rule, review M6): items align
/// by diff against the base; an item both sides changed merges inside the item
/// (word, then sentence, else a pair for that item alone) while untouched
/// items stay once.
fn list_item_merge(
    base: &str,
    ours: &str,
    theirs: &str,
    names: (&str, &str),
) -> Option<(String, Vec<SentenceClash>)> {
    let (b, o, t) = (
        break_trimmed(base),
        break_trimmed(ours),
        break_trimmed(theirs),
    );
    let list_ranges = |text: &str| -> Option<Vec<Range<usize>>> {
        let doc = delu_md::parse(text);
        let block = doc.blocks().first()?;
        if doc.blocks().len() != 1 {
            return None;
        }
        match &block.kind {
            delu_md::BlockKind::List { items, .. } => {
                let tops: Vec<Range<usize>> = items
                    .iter()
                    .filter(|i| i.depth == 0)
                    .map(|i| i.range.clone())
                    .collect();
                (!tops.is_empty()).then_some(tops)
            }
            _ => None,
        }
    };
    let (bi, oi, ti) = (list_ranges(b)?, list_ranges(o)?, list_ranges(t)?);
    if bi.is_empty() {
        return None;
    }
    let eol = first_eol(b)
        .or_else(|| first_eol(o))
        .or_else(|| first_eol(t))
        .unwrap_or(Eol::Lf);
    Some(align_merge(b, o, t, &bi, &oi, &ti, names, &|b1, o1, t1| {
        submerge_item(b1, o1, t1, names, eol)
    }))
}

/// One item both sides changed differently: word merge inside the item, then
/// sentence merge, else a pair for this item alone (the shared marker stays
/// outside the inner tries).
fn submerge_item(
    base: &str,
    ours: &str,
    theirs: &str,
    names: (&str, &str),
    eol: Eol,
) -> (String, Vec<SentenceClash>) {
    let prefix = common_marker(base, ours, theirs);
    let (bp, op, tp) = match prefix {
        Some(p) => (
            base.get(p.len()..).unwrap_or_default(),
            ours.get(p.len()..).unwrap_or_default(),
            theirs.get(p.len()..).unwrap_or_default(),
        ),
        None => (base, ours, theirs),
    };
    let with_prefix = |body: String| match prefix {
        Some(p) => format!("{p}{body}"),
        None => body,
    };
    if crate::diff3::word_overlap(bp, op)
        && crate::diff3::word_overlap(bp, tp)
        && let Some(merged) = merge_words(bp, op, tp, names)
        && single_paragraph(&merged)
    {
        return (with_prefix(merged), Vec::new());
    }
    if let Some((merged, subs)) = sentence_merge(bp, op, tp) {
        let off = prefix.map_or(0, str::len);
        let spans = subs
            .into_iter()
            .map(|s| SentenceClash {
                range: off + s.range.start..off + s.range.end,
                base: s.base,
                first: s.first,
                second: s.second,
            })
            .collect();
        return (with_prefix(merged), spans);
    }
    let text = clash_block(ours, theirs, eol.as_str());
    let span = SentenceClash {
        range: 0..text.len(),
        base: break_trimmed(base).to_string(),
        first: break_trimmed(ours).to_string(),
        second: break_trimmed(theirs).to_string(),
    };
    (text, vec![span])
}

/// One aligned block triple: word merge, then sentence, then list items, else
/// a block pair for this block alone. An empty base block both sides filled
/// always pairs (never concatenates unmarked).
fn submerge_block(
    base: &str,
    ours: &str,
    theirs: &str,
    names: (&str, &str),
    eol: Eol,
) -> (String, Vec<SentenceClash>) {
    if !break_trimmed(base).is_empty() {
        if crate::diff3::word_overlap(base, ours)
            && crate::diff3::word_overlap(base, theirs)
            && let Some(merged) = merge_words(base, ours, theirs, names)
        {
            return (merged, Vec::new());
        }
        if let Some(done) = sentence_merge(base, ours, theirs) {
            return done;
        }
        if let Some(done) = list_item_merge(base, ours, theirs, names) {
            return done;
        }
    }
    let text = clash_block(ours, theirs, eol.as_str());
    let span = SentenceClash {
        range: 0..text.len(),
        base: break_trimmed(base).to_string(),
        first: break_trimmed(ours).to_string(),
        second: break_trimmed(theirs).to_string(),
    };
    (text, vec![span])
}

/// Per-block re-merge of one conflict group (fallback spec §4): paragraph
/// segments align by the pairwise diffs against the base, never by counting,
/// and each aligned triple merges on its own. `None` only when every side is
/// empty; an empty base aligns as pure insertions. Segments come from the
/// caller's split (no reparsing — R4-M3 memory).
fn block_pair_merge(
    base: &[&str],
    ours: &[&str],
    theirs: &[&str],
    names: (&str, &str),
) -> Option<(String, Vec<SentenceClash>)> {
    let (b_all, o_all, t_all) = (base.concat(), ours.concat(), theirs.concat());
    let unit_ranges = |segs: &[&str]| -> Vec<Range<usize>> {
        let mut ranges = Vec::new();
        let mut off = 0;
        for s in segs {
            let lead = s
                .chars()
                .take_while(|c| matches!(c, '\n' | '\r'))
                .map(char::len_utf8)
                .sum::<usize>();
            if !break_trimmed(s).is_empty() {
                ranges.push(off + lead..off + s.len());
            }
            off += s.len();
        }
        ranges
    };
    let (br, orr, trr) = (unit_ranges(base), unit_ranges(ours), unit_ranges(theirs));
    if br.is_empty() && orr.is_empty() && trr.is_empty() {
        return None;
    }
    // Trim leading breaks (the caller already emitted them): ranges shift to match.
    let lead = |s: &str| {
        s.chars()
            .take_while(|c| matches!(c, '\n' | '\r'))
            .map(char::len_utf8)
            .sum::<usize>()
    };
    let (lb, lo, lt) = (lead(&b_all), lead(&o_all), lead(&t_all));
    let shift = |ranges: Vec<Range<usize>>, by: usize| {
        ranges
            .into_iter()
            .map(|r| r.start.saturating_sub(by)..r.end.saturating_sub(by))
            .collect::<Vec<_>>()
    };
    let (b, o, t) = (
        break_trimmed(b_all.get(lb..).unwrap_or_default()),
        break_trimmed(o_all.get(lo..).unwrap_or_default()),
        break_trimmed(t_all.get(lt..).unwrap_or_default()),
    );
    let (br, orr, trr) = (shift(br, lb), shift(orr, lo), shift(trr, lt));
    if br.is_empty() && orr.is_empty() && trr.is_empty() {
        return None;
    }
    let eol = first_eol(b)
        .or_else(|| first_eol(o))
        .or_else(|| first_eol(t))
        .unwrap_or(Eol::Lf);
    Some(align_merge(
        b,
        o,
        t,
        &br,
        &orr,
        &trr,
        names,
        &|b1, o1, t1| submerge_block(b1, o1, t1, names, eol),
    ))
}

/// Pushes the head's line ending before `piece` when a merged frontmatter head is still
/// open (its closing fence has no break yet) and `piece` does not start with one.
fn ensure_head_eol(text: &mut String, open: &mut bool, eol: &str, piece: &str) {
    if *open && !piece.is_empty() {
        if !piece.starts_with(['\n', '\r']) {
            text.push_str(eol);
        }
        *open = false;
    }
}

/// Writes one property clash pair per conflicted key after the head: the first
/// device's entry stays in the head and the other device's raw entry lines sit
/// in a pair right after the closing fence (§3.6), pairs separated by blank
/// lines. Clears `head_open`: the pairs sit on their own lines after the fence.
fn property_clashes(
    text: &mut String,
    head_open: &mut bool,
    key_conflicts: Vec<KeyConflict>,
    layout: &NoteLayout<'_>,
    body_breaks: usize,
) -> Vec<ConflictRegion> {
    let mut conflicts = Vec::new();
    if key_conflicts.is_empty() {
        return conflicts;
    }
    let eol = head_eol(layout);
    text.push_str(eol.as_str());
    *head_open = false;
    let total = key_conflicts.len();
    for (
        idx,
        KeyConflict {
            key,
            base,
            ours,
            theirs,
        },
    ) in key_conflicts.into_iter().enumerate()
    {
        let start = text.len();
        text.push_str(&clash_property(&theirs, eol.as_str()));
        conflicts.push(ConflictRegion {
            location: ConflictLocation::Property(key),
            base,
            ours,
            theirs,
            range: start..text.len(),
        });
        if idx + 1 < total {
            // A blank line separates property pairs from each other (B10 C03-07).
            text.push_str(eol.as_str());
            text.push_str(eol.as_str());
        } else {
            // One blank line before the body: top up the body's own leading
            // breaks instead of stacking more on them (L4).
            for _ in 0..2usize.saturating_sub(body_breaks.min(2)) {
                text.push_str(eol.as_str());
            }
        }
    }
    conflicts
}

/// Both sides created the body (empty base): one clash pair around both whole
/// texts (§5) instead of concatenating them unmarked. Writes it into `text`
/// and returns true when it handled the body.
fn empty_base_clash(
    text: &mut String,
    conflicts: &mut Vec<ConflictRegion>,
    po: &Parts<'_>,
    pt: &Parts<'_>,
    head_open: &mut bool,
    after_head_eol: &str,
    body_eol: Eol,
) -> bool {
    if po.segments.is_empty() || pt.segments.is_empty() {
        return false;
    }
    let (o_body, t_body): (String, String) = (po.segments.concat(), pt.segments.concat());
    let breaks: String = leading_ws(&o_body)
        .chars()
        .filter(|c| matches!(c, '\n' | '\r'))
        .collect();
    if *head_open {
        if breaks.is_empty() {
            text.push_str(after_head_eol);
        }
        *head_open = false;
    }
    text.push_str(&breaks);
    let eol = Eol::before(text, text.len())
        .or_else(|| first_eol(&o_body).or_else(|| first_eol(&t_body)))
        .unwrap_or(body_eol);
    // Trim common segments (§3 empty base): shared prefix/suffix segments occur
    // once; only the differing middle pairs (or takes clean when one-sided).
    // Segment-based: no reparsing of either body (R4-M3 memory).
    let (ob, tb): (Vec<&str>, Vec<&str>) = (
        po.segments.iter().map(|s| break_trimmed(s)).collect(),
        pt.segments.iter().map(|s| break_trimmed(s)).collect(),
    );
    let pre = ob.iter().zip(tb.iter()).take_while(|(x, y)| x == y).count();
    let suf = ob
        .iter()
        .rev()
        .zip(tb.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
        .min(ob.len() - pre)
        .min(tb.len() - pre);
    let cat = |segs: &[&str]| segs.concat();
    text.push_str(break_trimmed(&cat(po
        .segments
        .get(..pre)
        .unwrap_or_default())));
    let (o_mid_owned, t_mid_owned) = (
        cat(po.segments.get(pre..ob.len() - suf).unwrap_or_default()),
        cat(pt.segments.get(pre..tb.len() - suf).unwrap_or_default()),
    );
    let (o_mid, t_mid) = (&o_mid_owned, &t_mid_owned);
    let (o_trim, t_trim) = (break_trimmed(o_mid), break_trimmed(t_mid));
    if o_trim.is_empty() && t_trim.is_empty() {
        // Identical bodies: the prefix already carries everything.
    } else if o_trim.is_empty() {
        text.push_str(t_mid);
    } else if t_trim.is_empty() {
        text.push_str(o_mid);
    } else {
        let gap: String = leading_ws(o_mid)
            .chars()
            .filter(|c| matches!(c, '\n' | '\r'))
            .collect();
        text.push_str(&gap);
        let start = text.len();
        text.push_str(&clash_block(o_mid, t_mid, eol.as_str()));
        conflicts.push(ConflictRegion {
            location: ConflictLocation::Body,
            base: String::new(),
            ours: o_trim.to_string(),
            theirs: t_trim.to_string(),
            range: start..text.len(),
        });
    }
    text.push_str(&cat(po.segments.get(ob.len() - suf..).unwrap_or_default()));
    if suf == 0 {
        let trail_len = o_body.len() - o_body.trim_end_matches(['\r', '\n']).len();
        text.push_str(&o_body[o_body.len() - trail_len..]);
    }
    true
}

/// A blank line must follow a clash pair or the next block would join it:
/// top up the next clean piece's leading breaks to two.
fn blank_after_clash(text: &mut String, chunks: &[Chunk<'_>], n: usize, eol: Eol) {
    let next = chunks.get(n + 1).and_then(|c| match c {
        Chunk::Clean(v) => v.iter().find(|s| !s.is_empty()).copied(),
        Chunk::Conflict { .. } => None,
    });
    if let Some(next) = next
        && !next.trim().is_empty()
    {
        let breaks = leading_ws(next).matches('\n').count();
        for _ in breaks..2 {
            text.push_str(eol.as_str());
        }
    }
}

// Reason: one loop over clean/conflict chunks with per-chunk text building; splitting it would scatter the merge table.
#[allow(clippy::too_many_lines)]
fn merge_same_eol(base: &str, ours: &str, theirs: &str, names: (&str, &str)) -> MergeOutcome {
    let (lb, lo, lt) = (locate(base), locate(ours), locate(theirs));
    let (pb, po, pt) = (split(&lb), split(&lo), split(&lt));
    let (head, key_conflicts) =
        frontmatter::merge(pb.fm, pb.layout, po.fm, po.layout, pt.fm, pt.layout);
    // The BOM is not part of the frontmatter range or the rebuilt head; follow ours.
    let mut text = po.bom.to_string();
    // The merged head ends at its closing fence with no line break. A side without
    // frontmatter carries no break at the start of its body, so the first body piece
    // would glue onto the fence (`---# Title`); `head_open` inserts the head's own
    // line ending before that piece instead (B10 C03-01).
    let mut head_open = false;
    if let Some(head) = &head {
        text.push_str(head);
        head_open = true;
    }
    let after_head_eol = if pt.fm.is_some_and(|f| Some(f.head) == head.as_deref()) {
        head_eol(pt.layout)
    } else {
        head_eol(po.layout)
    }
    .as_str()
    .to_string();
    let body_breaks = po
        .segments
        .first()
        .map_or(0, |s| leading_ws(s).matches('\n').count());
    let mut conflicts = property_clashes(
        &mut text,
        &mut head_open,
        key_conflicts,
        po.layout,
        body_breaks,
    );
    let body_eol = po.layout.neighbour_eol(po.layout.body_start.0);
    if pb.segments.is_empty()
        && empty_base_clash(
            &mut text,
            &mut conflicts,
            &po,
            &pt,
            &mut head_open,
            &after_head_eol,
            body_eol,
        )
    {
        return MergeOutcome { text, conflicts };
    }
    // Sides are already in device-name order (canonicalised in merge_markdown).
    let chunks = merge3(&pb.segments, &po.segments, &pt.segments, true);
    for (n, chunk) in chunks.iter().enumerate() {
        match chunk {
            Chunk::Clean(v) => {
                for s in v {
                    ensure_head_eol(&mut text, &mut head_open, &after_head_eol, s);
                    text.push_str(s);
                }
            }
            Chunk::Conflict { base, ours, theirs } => {
                let (b, o, t) = (base.concat(), ours.concat(), theirs.concat());
                // Only the line breaks of the block's leading whitespace stay before
                // the clash pair: its indentation would nest the open token inside
                // the block instead of giving it a block of its own (B10 C03-03).
                let breaks: String = {
                    let from_o: String = leading_ws(&o)
                        .chars()
                        .filter(|c| matches!(c, '\n' | '\r'))
                        .collect();
                    if from_o.is_empty() {
                        leading_ws(&b)
                            .chars()
                            .filter(|c| matches!(c, '\n' | '\r'))
                            .collect()
                    } else {
                        from_o
                    }
                };
                if head_open {
                    if breaks.is_empty() {
                        text.push_str(&after_head_eol);
                    }
                    head_open = false;
                }
                text.push_str(&breaks);
                // Per-block re-merge first (its per-block tries include word and
                // sentence steps on aligned triples); the chunk sentence step is
                // the fallback for shapes alignment declines.
                if let Some((merged, spans)) =
                    block_pair_merge(base.as_slice(), ours.as_slice(), theirs.as_slice(), names)
                        .or_else(|| sentence_merge(&b, &o, &t))
                {
                    let chunk_start = text.len();
                    text.push_str(&merged);
                    let trail_src = if o.ends_with(['\n', '\r']) { &o } else { &b };
                    let trail_len =
                        trail_src.len() - trail_src.trim_end_matches(['\r', '\n']).len();
                    text.push_str(&trail_src[trail_src.len() - trail_len..]);
                    for span in spans {
                        conflicts.push(ConflictRegion {
                            location: ConflictLocation::Body,
                            base: span.base,
                            ours: span.first,
                            theirs: span.second,
                            range: chunk_start + span.range.start..chunk_start + span.range.end,
                        });
                    }
                    continue;
                }
                let eol = Eol::before(&text, text.len())
                    .or_else(|| first_eol(&b).or_else(|| first_eol(&t)))
                    .unwrap_or(body_eol);
                let start = text.len();
                text.push_str(&clash_block(&o, &t, eol.as_str()));
                let range = start..text.len();
                blank_after_clash(&mut text, &chunks, n, eol);
                conflicts.push(ConflictRegion {
                    location: ConflictLocation::Body,
                    base: b.trim_matches(['\r', '\n']).to_string(),
                    ours: o.trim_matches(['\r', '\n']).to_string(),
                    theirs: t.trim_matches(['\r', '\n']).to_string(),
                    range,
                });
            }
        }
    }
    MergeOutcome { text, conflicts }
}
