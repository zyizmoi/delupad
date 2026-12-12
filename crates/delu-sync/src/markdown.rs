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
    // the names are equal — so both devices compute the same merged file,
    // clash spans included, whichever side each one passes first.
    let swap = names.1 < names.0 || (names.0 == names.1 && theirs < ours);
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
    let (first, second) = if names.1 < names.0 || (names.0 == names.1 && theirs < ours) {
        (theirs, ours)
    } else {
        (ours, theirs)
    };
    let eol = first_eol(first)
        .or_else(|| first_eol(second))
        .unwrap_or(Eol::Lf);
    clash_block(first, second, eol.as_str())
}

/// Byte ranges of the sentences in `text`: a sentence ends at `.`, `!`, `?` or
/// `。` followed by whitespace or the end of the text (the rule `pick` groups
/// by). Ranges exclude the whitespace between sentences.
fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?' | '。')
            && chars.peek().is_none_or(|&(_, n)| n.is_whitespace())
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
    // Postcondition (§6): with the clash tokens removed, the splice must still
    // be one paragraph, or the caller pairs the span as a block instead of
    // inventing structure neither side wrote.
    let stripped = out
        .replace(CLASH_OPEN, "")
        .replace(CLASH_ALSO, "")
        .replace(CLASH_CLOSE, "");
    if !single_paragraph(&stripped) {
        return None;
    }
    Some((out, spans))
}

/// The common list marker prefix (through the first space) of three items, if all share it.
fn common_marker<'a>(base: &'a str, ours: &'a str, theirs: &'a str) -> Option<&'a str> {
    let marker = |s: &'a str| s.get(..s.find(' ')? + 1);
    let (mb, mo, mt) = (marker(base)?, marker(ours)?, marker(theirs)?);
    (mb == mo && mo == mt).then_some(mb)
}

/// List-item merge for one list block (§3.2 list rule, review M6): items align
/// by index (equal counts only); an item both sides changed merges inside the
/// item (word, then sentence, else a pair for that item alone) while untouched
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
    if bi.is_empty() || oi.len() != bi.len() || ti.len() != bi.len() {
        return None;
    }
    let eol = first_eol(b)
        .or_else(|| first_eol(o))
        .or_else(|| first_eol(t))
        .unwrap_or(Eol::Lf);
    let mut out = String::new();
    if let Some(first) = bi.first() {
        out.push_str(b.get(..first.start).unwrap_or_default());
    }
    let mut spans = Vec::new();
    for i in 0..bi.len() {
        if i > 0 {
            out.push_str(b.get(bi[i - 1].end..bi[i].start).unwrap_or_default());
        }
        let (b1, o1, t1) = (
            slice_of(b, &bi[i]),
            slice_of(o, &oi[i]),
            slice_of(t, &ti[i]),
        );
        let start = out.len();
        if o1 == t1 {
            out.push_str(o1);
            continue;
        }
        if o1 == b1 {
            out.push_str(t1);
            continue;
        }
        if t1 == b1 {
            out.push_str(o1);
            continue;
        }
        let (piece, subs) = submerge_item(b1, o1, t1, names, eol);
        out.push_str(&piece);
        for s in subs {
            spans.push(SentenceClash {
                range: start + s.range.start..start + s.range.end,
                base: s.base,
                first: s.first,
                second: s.second,
            });
        }
    }
    if let Some(last) = bi.last() {
        out.push_str(b.get(last.end..).unwrap_or_default());
    }
    Some((out, spans))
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
    if let Some(merged) = merge_words(bp, op, tp, names)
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
        if let Some(merged) = merge_words(base, ours, theirs, names) {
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

/// Per-block re-merge of one conflict group (review H3): when the group aligns
/// block-for-block, each block triple merges on its own instead of one
/// whole-span clash duplicating the run. `None` when block counts differ.
fn block_pair_merge(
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
    let (bd, od, td) = (delu_md::parse(b), delu_md::parse(o), delu_md::parse(t));
    let (bb, ob, tb) = (bd.blocks(), od.blocks(), td.blocks());
    if bb.is_empty() || ob.len() != bb.len() || tb.len() != bb.len() {
        return None;
    }
    // Index alignment is honest only when no block shifted: if a side's block
    // at i is some other base block, a delete+insert moved the pairing and
    // index pairs would be unrelated (R2-L2) — fall back to the whole clash.
    let texts = |blocks: &[delu_md::Block], src: &str| -> Vec<String> {
        blocks
            .iter()
            .map(|blk| slice_of(src, &blk.range).to_string())
            .collect()
    };
    let (bt, ot, tt) = (texts(bb, b), texts(ob, o), texts(tb, t));
    let shifted = bt.iter().enumerate().any(|(i, base_text)| {
        let hit = |side: &Vec<String>| {
            side.get(i).is_some_and(|v| {
                v != base_text && bt.iter().enumerate().any(|(j, w)| j != i && w == v)
            })
        };
        hit(&ot) || hit(&tt)
    });
    if shifted {
        return None;
    }
    let eol = first_eol(b)
        .or_else(|| first_eol(o))
        .or_else(|| first_eol(t))
        .unwrap_or(Eol::Lf);
    let mut out = String::new();
    out.push_str(b.get(..bb.first()?.range.start).unwrap_or_default());
    let mut spans = Vec::new();
    for i in 0..bb.len() {
        if i > 0 {
            out.push_str(
                b.get(bb.get(i - 1)?.range.end..bb.get(i)?.range.start)
                    .unwrap_or_default(),
            );
        }
        let (b1, o1, t1) = (
            slice_of(b, &bb.get(i)?.range),
            slice_of(o, &ob.get(i)?.range),
            slice_of(t, &tb.get(i)?.range),
        );
        let start = out.len();
        if o1 == t1 {
            out.push_str(o1);
            continue;
        }
        if o1 == b1 {
            out.push_str(t1);
            continue;
        }
        if t1 == b1 {
            out.push_str(o1);
            continue;
        }
        let (piece, subs) = submerge_block(b1, o1, t1, names, eol);
        out.push_str(&piece);
        for s in subs {
            spans.push(SentenceClash {
                range: start + s.range.start..start + s.range.end,
                base: s.base,
                first: s.first,
                second: s.second,
            });
        }
    }
    if let Some(last) = bb.last() {
        out.push_str(b.get(last.range.end..).unwrap_or_default());
    }
    Some((out, spans))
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
    let start = text.len();
    text.push_str(&clash_block(&o_body, &t_body, eol.as_str()));
    conflicts.push(ConflictRegion {
        location: ConflictLocation::Body,
        base: String::new(),
        ours: break_trimmed(&o_body).to_string(),
        theirs: break_trimmed(&t_body).to_string(),
        range: start..text.len(),
    });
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
                if let Some(merged) = merge_words(&b, &o, &t, names) {
                    ensure_head_eol(&mut text, &mut head_open, &after_head_eol, &merged);
                    text.push_str(&merged);
                    continue;
                }
                // Only the line breaks of the block's leading whitespace stay before
                // the clash pair: its indentation would nest the open token inside
                // the block instead of giving it a block of its own (B10 C03-03).
                let breaks: String = leading_ws(&b)
                    .chars()
                    .filter(|c| matches!(c, '\n' | '\r'))
                    .collect();
                if head_open {
                    if breaks.is_empty() {
                        text.push_str(&after_head_eol);
                    }
                    head_open = false;
                }
                text.push_str(&breaks);
                // Sentence step (§3.2 step 2), then per-block re-merge (H3): neighbours
                // in different sentences or blocks compose, and a sentence both sides
                // changed becomes an inline pair.
                if let Some((merged, spans)) =
                    sentence_merge(&b, &o, &t).or_else(|| block_pair_merge(&b, &o, &t, names))
                {
                    let chunk_start = text.len();
                    text.push_str(&merged);
                    let trail_len = b.len() - b.trim_end_matches(['\r', '\n']).len();
                    text.push_str(&b[b.len() - trail_len..]);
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
