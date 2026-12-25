//! Block-aware three-way merge of a note.

use crate::diff3::merge_words;
use crate::frontmatter::{self, Fm, KeyConflict};
use crate::resolve::{
    CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN, check_clash_pairs, find_clashes, mark_sequence,
    open_fence, without_marks,
};
use delu_md::{Eol, NoteLayout, locate};
use std::collections::{HashMap, HashSet};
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
/// * The sides are lined up with the base by what their blocks say. A stretch one side split,
///   joined or rewrote while the other edited it becomes one pair, each version whole. Every
///   result passes [`check_clash_pairs`](crate::check_clash_pairs).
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

/// A version of a note as it goes into a new pair: without the marks of an older
/// pair, and with any code fence it leaves open closed, which would hide the
/// marks after it.
fn version(text: &str) -> String {
    let mut out = without_marks(text, true)
        .trim_end_matches(['\r', '\n'])
        .to_string();
    if let Some(fence) = open_fence(&out) {
        out.push_str(first_eol(&out).unwrap_or(Eol::Lf).as_str());
        out.push_str(&fence);
    }
    out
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
/// lines once); a line both sides changed merges by words or pairs alone, and a
/// longer stretch both changed pairs whole. Returns the merged text and its
/// clash spans.
pub(crate) fn narrow_lines(
    base: &str,
    ours: &str,
    theirs: &str,
    names: (&str, &str),
) -> (String, Vec<crate::resolve::ClashConflict>) {
    // Device-name order, as for notes, so both devices write the same bytes.
    let (ours, theirs, names) = if theirs_first(ours, theirs, names) {
        (theirs, ours, (names.1, names.0))
    } else {
        (ours, theirs, names)
    };
    let sub = |b1: &str, o1: &str, t1: &str| -> (String, Vec<SentenceClash>) {
        if let Some(merged) = merge_words_whole(b1, o1, t1, names) {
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
    let eol = first_eol(ours)
        .or_else(|| first_eol(theirs))
        .unwrap_or(Eol::Lf);
    let (text, spans) = merge_units(
        &Units::lines(base),
        &Units::lines(ours),
        &Units::lines(theirs),
        Level::Line,
        eol,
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

/// The word merge of three units, or `None` where words clash. Units that hold
/// clash marks merge by words only while all three hold the same ones, and only
/// if the pairs are still whole afterwards.
fn merge_words_whole(base: &str, ours: &str, theirs: &str, names: (&str, &str)) -> Option<String> {
    let marks = mark_sequence(base);
    if mark_sequence(ours) != marks || mark_sequence(theirs) != marks {
        return None;
    }
    merge_words(base, ours, theirs, names)
        .filter(|merged| marks.is_empty() || check_clash_pairs(merged).is_ok())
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
/// does not apply: the chunk is not a single paragraph on every side, it already
/// holds a clash mark, or a side added, removed or moved a sentence. A sentence changed on one side takes
/// that side; the same sentence changed differently on both sides becomes an
/// inline clash pair. Whitespace between sentences keeps the taken side's bytes.
fn sentence_merge(base: &str, ours: &str, theirs: &str) -> Option<(String, Vec<SentenceClash>)> {
    let (b, o, t) = (
        break_trimmed(base),
        break_trimmed(ours),
        break_trimmed(theirs),
    );
    let eligible = !b.is_empty()
        && [b, o, t]
            .iter()
            .all(|s| single_paragraph(s) && mark_sequence(s).is_empty());
    if !eligible {
        return None;
    }
    let (bs, os, ts) = (sentences(b), sentences(o), sentences(t));
    // Sentences are taken by their place, so every one must still be in its place.
    let parts = |text: &'_ str, at: &[Range<usize>]| -> Vec<String> {
        at.iter().map(|r| slice_of(text, r).to_string()).collect()
    };
    let (bp, op, tp) = (parts(b, &bs), parts(o, &os), parts(t, &ts));
    if bs.is_empty() || !in_place(&bp, &op) || !in_place(&bp, &tp) {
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
    // Postcondition (§6): the splice must still be one paragraph with whole
    // pairs, or the caller pairs it as a block. Only code can hide a mark, so
    // text without any needs no second reading.
    let may_hide = out.contains('`') || out.contains("~~~");
    let stripped = out
        .replace(CLASH_OPEN, "")
        .replace(CLASH_ALSO, "")
        .replace(CLASH_CLOSE, "");
    if !(single_paragraph(&out) || single_paragraph(&stripped))
        || may_hide
            && (check_clash_pairs(&out).is_err() || mark_sequence(&out).len() != spans.len() * 3)
    {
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

/// A text as units (blocks, list items or lines) and the gaps around them.
struct Units<'a> {
    text: &'a str,
    /// The byte range of each unit, in order, without the line breaks around it.
    ranges: Vec<Range<usize>>,
    bodies: Vec<&'a str>,
    /// What each unit says, which is what two units are compared by: the
    /// body, less a list item's number.
    keys: Vec<&'a str>,
}

impl<'a> Units<'a> {
    /// Units over `ranges`. A clash pair already in the text becomes one unit
    /// with everything it touches, so a merge takes or pairs it whole.
    fn new(text: &'a str, ranges: Vec<Range<usize>>) -> Self {
        let mut pairs = find_clashes(text).into_iter().peekable();
        let mut whole: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
        // The end of the last pair that opens before the unit at hand ends.
        let mut held_to = 0;
        for range in ranges {
            let open = whole.last().is_some_and(|last| last.end < held_to);
            while let Some(pair) = pairs.next_if(|p| p.range.start < range.end) {
                held_to = held_to.max(pair.range.end);
            }
            match whole.last_mut() {
                // Still inside the pair the unit before it opened.
                Some(last) if open && range.start < held_to => last.end = range.end,
                _ => whole.push(range),
            }
        }
        let bodies: Vec<_> = whole.iter().map(|r| slice_of(text, r)).collect();
        Self {
            text,
            ranges: whole,
            keys: bodies.clone(),
            bodies,
        }
    }

    /// The items of a list. A list is numbered by where its items stand, so an
    /// item's number is no part of what it says.
    fn items(text: &'a str, ranges: Vec<Range<usize>>) -> Self {
        let mut units = Self::new(text, ranges);
        for key in &mut units.keys {
            let rest = key.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest.len() < key.len() && rest.starts_with(['.', ')']) {
                *key = rest;
            }
        }
        units
    }

    /// The blocks of a note body cut into `segments`.
    fn blocks(body: &'a str, segments: &[&str]) -> Self {
        let mut ranges = Vec::with_capacity(segments.len());
        let mut at = 0;
        for segment in segments {
            let lead = segment.len() - segment.trim_start_matches(['\r', '\n']).len();
            if !segment.trim().is_empty() {
                ranges.push(at + lead..at + segment.trim_end_matches(['\r', '\n']).len());
            }
            at += segment.len();
        }
        Self::new(body, ranges)
    }

    /// The lines of `text`, the blank ones too.
    fn lines(text: &'a str) -> Self {
        let mut ranges = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            ranges.push(at..at + line.trim_end_matches(['\r', '\n']).len());
            at += line.len();
        }
        Self::new(text, ranges)
    }

    /// The text of the units at `r`, the gaps between them included.
    fn span(&self, r: &Range<usize>) -> &'a str {
        let ends = (
            self.ranges.get(r.start),
            self.ranges.get(r.end.wrapping_sub(1)),
        );
        match ends {
            (Some(first), Some(last)) if !r.is_empty() => {
                self.text.get(first.start..last.end).unwrap_or_default()
            }
            _ => "",
        }
    }

    /// What parts unit `i` from the one before it. The first unit has none
    /// before it: what stands there is the head of the text.
    fn gap(&self, i: usize) -> &'a str {
        let before = i.checked_sub(1).and_then(|p| self.ranges.get(p));
        match (before, self.ranges.get(i)) {
            (Some(before), Some(here)) => self.text.get(before.end..here.start).unwrap_or_default(),
            _ => "",
        }
    }

    /// What stands before the first unit.
    fn head(&self) -> &'a str {
        let end = self.ranges.first().map_or(self.text.len(), |r| r.start);
        self.text.get(..end).unwrap_or_default()
    }

    /// What follows the last unit.
    fn tail(&self) -> &'a str {
        let start = self.ranges.last().map_or(0, |r| r.end);
        self.text.get(start..).unwrap_or_default()
    }
}

/// The gap that changed: theirs where ours left the base's, else ours.
fn gap_of<'a>(base: &str, ours: &'a str, theirs: &'a str) -> &'a str {
    if ours == base { theirs } else { ours }
}

/// Whether `c` belongs to a script that puts no space between words.
fn unspaced(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}'
    )
}

/// The words of `text`. Where a script puts no space between words, every two
/// characters that stand together count as one, or a whole clause would.
fn words_of(text: &str) -> Vec<&str> {
    let mut tokens = crate::diff3::tokens(text);
    tokens.retain(|t| t.chars().any(char::is_alphanumeric));
    if text.is_ascii() || !text.chars().any(unspaced) {
        return tokens;
    }
    let mut words = Vec::with_capacity(tokens.len());
    for token in tokens {
        if !token.chars().any(unspaced) {
            words.push(token);
            continue;
        }
        // Where the spaced run that is being read began, and the unspaced
        // character before this one.
        let (mut spaced, mut before) = (None, None);
        let mut alone = false;
        for (at, c) in token.char_indices() {
            if !unspaced(c) {
                if alone {
                    words.extend(before.and_then(|b| token.get(b..at)));
                }
                (before, alone) = (None, false);
                spaced.get_or_insert(at);
                continue;
            }
            words.extend(spaced.take().and_then(|s| token.get(s..at)));
            match before {
                Some(b) => {
                    words.extend(token.get(b..at + c.len_utf8()));
                    alone = false;
                }
                None => alone = true,
            }
            before = Some(at);
        }
        words.extend(spaced.and_then(|s| token.get(s..)));
        if alone {
            words.extend(before.and_then(|b| token.get(b..)));
        }
    }
    words
}

/// The distinct words of `text`, sorted.
fn word_set(text: &str) -> Vec<&str> {
    let mut words = words_of(text);
    words.sort_unstable();
    words.dedup();
    words
}

/// How many words two sorted sets share.
fn shared(a: &[&str], b: &[&str]) -> usize {
    a.iter().filter(|w| b.binary_search(w).is_ok()).count()
}

/// The most units whose words are compared, in a stretch or a note; past it a
/// stretch is paired as it stands, and no move is looked for.
const MAX_LINKED: usize = 4_096;

/// A word in more units than this says nothing about which two belong together.
const COMMON: usize = 8;

/// The words of a run of units, and where each uncommon word stands.
struct Index<'a> {
    words: Vec<Vec<&'a str>>,
    units: HashMap<&'a str, Vec<usize>>,
}

impl<'a> Index<'a> {
    fn new(bodies: &[&'a str]) -> Self {
        let words: Vec<_> = bodies.iter().map(|u| word_set(u)).collect();
        let mut units: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, set) in words.iter().enumerate() {
            for &word in set {
                let at = units.entry(word).or_default();
                if at.len() <= COMMON {
                    at.push(i);
                }
            }
        }
        Self { words, units }
    }

    /// The units that hold one of the uncommon words of `of`.
    fn sharing(&self, of: &[&str]) -> Vec<usize> {
        let mut found: Vec<usize> = of
            .iter()
            .filter_map(|w| self.units.get(w))
            .filter(|at| at.len() <= COMMON)
            .flatten()
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// How well a base unit and a side unit match: the words shared, the size of the
/// smaller unit, and how far apart they stand.
#[derive(Clone, Copy)]
struct Match {
    other: usize,
    shared: usize,
    of: usize,
    far: usize,
}

impl Match {
    /// Likeness as a fraction, then the count, then closeness.
    fn beats(self, best: Option<Self>) -> bool {
        best.is_none_or(|b| {
            (self.shared * b.of)
                .cmp(&(b.shared * self.of))
                .then(self.shared.cmp(&b.shared))
                .then(b.far.cmp(&self.far))
                .is_gt()
        })
    }
}

/// Whether two units hold most of each other's words: how many they share and
/// the size of the smaller, when that is at least 60%.
fn likeness(a: &[&str], b: &[&str]) -> Option<(usize, usize)> {
    let (n, of) = (shared(a, b), a.len().min(b.len()));
    (n > 0 && n * 5 >= of * 3).then_some((n, of))
}

/// Links a base unit and a side unit that hold most of each other's words: each
/// unit's best match on the other side, and a unit that took in words which left
/// a neighbour's match. Returns, per base unit, the side units it links to.
fn links(base: &[&str], side: &[&str]) -> Vec<Option<Range<usize>>> {
    let mut linked: Vec<Option<Range<usize>>> = vec![None; base.len()];
    // One unit a side is paired by place whatever its words.
    if base.is_empty() || base.len() + side.len() > MAX_LINKED || base.len().max(side.len()) == 1 {
        return linked;
    }
    let index = Index::new(base);
    let side_units = side;
    let side: Vec<_> = side.iter().map(|u| word_set(u)).collect();
    // The best side unit of each base unit, and the best base unit of each side unit.
    let mut of_base: Vec<Option<Match>> = vec![None; base.len()];
    let mut of_side: Vec<Option<Match>> = vec![None; side.len()];
    for (j, words) in side.iter().enumerate() {
        // Neighbours by place too: units made of common words have no others.
        let here = j * base.len() / side.len();
        let near = here.saturating_sub(2)..(here + 3).min(base.len());
        for i in index.sharing(words).into_iter().chain(near) {
            let Some(found) = index.words.get(i) else {
                continue;
            };
            let Some((shared, of)) = likeness(found, words) else {
                continue;
            };
            let far = i.abs_diff(j);
            let to_side = Match {
                other: j,
                shared,
                of,
                far,
            };
            if let Some(best) = of_base.get_mut(i)
                && to_side.beats(*best)
            {
                *best = Some(to_side);
            }
            let to_base = Match {
                other: i,
                ..to_side
            };
            if let Some(best) = of_side.get_mut(j)
                && to_base.beats(*best)
            {
                *best = Some(to_base);
            }
        }
    }
    let mut link = |i: usize, j: usize| {
        if let Some(slot) = linked.get_mut(i) {
            *slot = Some(match slot.take() {
                Some(r) => r.start.min(j)..r.end.max(j + 1),
                None => j..j + 1,
            });
        }
    };
    for (i, best) in of_base.iter().enumerate() {
        if let Some(best) = best {
            link(i, best.other);
        }
    }
    for (j, best) in of_side.iter().enumerate() {
        if let Some(best) = best {
            link(best.other, j);
        }
    }
    link_moved_sentences(base, side_units, &mut linked);
    linked
}

/// The sentences of `unit`; one word is no sentence to tell by.
fn telling_sentences(unit: &str) -> impl Iterator<Item = &str> {
    sentences(unit)
        .into_iter()
        .filter_map(|range| unit.get(range).map(str::trim))
        .filter(|s| s.split_whitespace().nth(1).is_some())
}

/// Links a base unit to a side unit nearby that now holds one of its sentences:
/// a sentence moved to the next paragraph keeps the two together, so a clash
/// there holds it in both versions.
fn link_moved_sentences(base: &[&str], side: &[&str], linked: &mut [Option<Range<usize>>]) {
    // With one unit a side there is nothing to keep together.
    if base.len() + side.len() <= 2 {
        return;
    }
    // The unit that holds each sentence; `None` where the base has it twice,
    // which says nothing about where one went.
    let mut was: HashMap<&str, Option<usize>> = HashMap::new();
    for (i, unit) in base.iter().enumerate() {
        for sentence in telling_sentences(unit) {
            was.entry(sentence)
                .and_modify(|at| *at = at.filter(|&k| k == i))
                .or_insert(Some(i));
        }
    }
    let mut now: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, unit) in side.iter().enumerate() {
        for sentence in telling_sentences(unit) {
            now.entry(sentence).or_default().push(j);
        }
    }
    // In the order of the base: what one sentence adds to a link says what is
    // near for the next.
    let in_order = base
        .iter()
        .enumerate()
        .flat_map(|(i, unit)| telling_sentences(unit).map(move |s| (i, s)));
    for (i, sentence) in in_order {
        let (Some(&Some(from)), Some(holders)) = (was.get(sentence), now.get(sentence)) else {
            continue;
        };
        if from != i {
            continue;
        }
        let Some(slot) = linked.get_mut(i) else {
            continue;
        };
        // Where the unit went, or else where it would stand.
        let at = slot.clone().unwrap_or_else(|| {
            let here = i * side.len() / base.len();
            here..here
        });
        if holders.iter().any(|j| at.contains(j)) {
            continue;
        }
        let near = at.start.saturating_sub(2)..at.end + 2;
        if let Some(&j) = holders.iter().find(|j| near.contains(j)) {
            *slot = Some(match slot.take() {
                Some(r) => r.start.min(j)..r.end.max(j + 1),
                None => j..j + 1,
            });
        }
    }
}

/// For each base position `0..=base.len()`, the side units that sit there: an
/// empty range where the side only passes from one base unit to the next, a
/// filled one where it added units, and `None` where one change of the side
/// runs across the position (two units joined, one split or rewritten as
/// several).
///
/// This is where it is settled which side units stand for which base units: a
/// side unit stands for every base unit whose text it holds or stands in place
/// of, and only one that does neither is new. A base unit's text is in one
/// place, so it is counted no more often than the side has it.
fn cuts<S: AsRef<str>>(base: &[S], side: &[S]) -> Vec<Option<Range<usize>>> {
    let base: Vec<&str> = base.iter().map(AsRef::as_ref).collect();
    let side: Vec<&str> = side.iter().map(AsRef::as_ref).collect();
    let mut cuts = vec![None; base.len() + 1];
    let (mut b0, mut s0) = (0, 0);
    let mut matches = crate::diff3::align(&base, &side);
    unpin_joined(&base, &side, &mut matches);
    for (i, same) in matches.into_iter().enumerate() {
        if let Some(j) = same {
            cut_changed(&base, &side, b0..i, s0..j, &mut cuts);
            (b0, s0) = (i + 1, j + 1);
        }
    }
    cut_changed(&base, &side, b0..base.len(), s0..side.len(), &mut cuts);
    cuts
}

/// Forgets the matches that stand between two base units the side has run into
/// one (lists that met when the paragraph between them moved): all of it is one
/// change, or the side's text would leave one of them while the other stayed.
fn unpin_joined(base: &[&str], side: &[&str], matches: &mut [Option<usize>]) {
    let taken: HashSet<usize> = matches.iter().flatten().copied().collect();
    let free: Vec<usize> = (0..base.len())
        .filter(|&i| matches.get(i) == Some(&None))
        .collect();
    if taken.is_empty() || free.len() < 2 || base.len() + side.len() > MAX_LINKED {
        return;
    }
    let texts: Vec<&str> = free.iter().filter_map(|&i| base.get(i).copied()).collect();
    let index = Index::new(&texts);
    for (j, unit) in side.iter().enumerate() {
        if taken.contains(&j) {
            continue;
        }
        // How often this unit has each word.
        let mut left: HashMap<&str, usize> = HashMap::new();
        for word in words_of(unit) {
            *left.entry(word).or_default() += 1;
        }
        let mut words: Vec<&str> = left.keys().copied().collect();
        words.sort_unstable();
        // The base units all but whole inside this one, each with words of its
        // own: one copy of a text holds one copy of it.
        let held: Vec<usize> = index
            .sharing(&words)
            .into_iter()
            .filter(|&k| {
                let Some(from) = index.words.get(k) else {
                    return false;
                };
                let here = |w: &&&str| left.get(**w).is_some_and(|&n| n > 0);
                let whole =
                    from.len() >= 4 && from.iter().filter(here).count() * 5 >= from.len() * 4;
                if whole {
                    for word in from {
                        if let Some(n) = left.get_mut(word) {
                            *n = n.saturating_sub(1);
                        }
                    }
                }
                whole
            })
            .filter_map(|k| free.get(k).copied())
            .collect();
        if let (Some(&first), Some(&last)) = (held.first(), held.last()) {
            for between in matches.get_mut(first..last).unwrap_or_default() {
                *between = None;
            }
        }
    }
}

/// The text of a unit of prose, without the marker of a list item of one line;
/// `None` for a heading, a table, a list and every other construct, which no
/// sentence can stand in for.
fn prose(unit: &str) -> Option<&str> {
    let text = break_trimmed(unit);
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let marked = if rest.len() < text.len() {
        rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
    } else {
        ["- ", "* ", "+ "].iter().find_map(|m| text.strip_prefix(m))
    };
    // A list reads as one paragraph once its first marker is off.
    let text = marked.filter(|_| !text.contains('\n')).unwrap_or(text);
    single_paragraph(text).then_some(text)
}

/// Whether two sentences share half the words of the shorter. Looser than
/// [`likeness`]: a sentence of two words with one changed is still there.
fn half(a: &[&str], b: &[&str]) -> bool {
    let n = shared(a, b);
    n > 0 && n * 2 >= a.len().min(b.len())
}

/// The most sentences looked for at one end of a change.
const MAX_GONE: usize = 16;

/// How many sentences in a row, from the start of `units` or from their end,
/// are in none of `among`, neither as they were nor edited. A unit that is not
/// prose ends the count. Base units among side units, that is what a side took
/// out; side units among base units, what it put in.
fn sentences_gone(units: &[&str], among: &[&str], from_end: bool) -> usize {
    let mut kept: Option<Vec<Vec<&str>>> = None;
    let mut gone = 0;
    for n in 0..units.len() {
        let unit = if from_end { units.len() - 1 - n } else { n };
        let Some(text) = units.get(unit).copied().and_then(prose) else {
            return gone;
        };
        let mut ranges = sentences(text);
        if from_end {
            ranges.reverse();
        }
        for range in ranges {
            let words = word_set(slice_of(text, &range));
            let kept = kept.get_or_insert_with(|| {
                among
                    .iter()
                    .flat_map(|unit| {
                        sentences(unit)
                            .into_iter()
                            .map(|r| word_set(slice_of(unit, &r)))
                    })
                    .collect()
            });
            if gone == MAX_GONE || kept.iter().any(|k| half(&words, k)) {
                return gone;
            }
            gone += 1;
        }
    }
    gone
}

/// How many of the units in `free`, nearest first, stand in place of `gone`
/// sentences: prose, and no more of it than went.
fn stand_ins<'a>(free: impl Iterator<Item = &'a &'a str>, gone: usize) -> usize {
    let (mut units, mut found) = (0, 0);
    for unit in free {
        if found >= gone {
            break;
        }
        let Some(text) = prose(unit) else { break };
        units += 1;
        found += sentences(text).len().max(1);
    }
    units
}

/// Base units and side units that are one change.
type Change = (Range<usize>, Range<usize>);

/// How many of the units lying beside `change`, on the one side of it that has
/// any, are part of it, and whether any sentence asks for one. Where sentences
/// of the base are gone from the change, side units beside it stand in their
/// place: they are those sentences rewritten, not new text. Where the change
/// has new sentences, base units beside it were run into it, if it holds their
/// words; otherwise they were only deleted.
fn beside(
    base: &[&str],
    side: &[&str],
    change: &Change,
    (base_free, side_free): &Change,
    after: bool,
) -> ((usize, usize), bool) {
    let own_base = base.get(change.0.clone()).unwrap_or_default();
    let own_side = side.get(change.1.clone()).unwrap_or_default();
    let taken = |units: &[&str], free: &Range<usize>, gone: usize| {
        let free = units.get(free.clone()).unwrap_or_default().iter();
        if after {
            stand_ins(free, gone)
        } else {
            stand_ins(free.rev(), gone)
        }
    };
    if !base_free.is_empty() {
        let new = sentences_gone(own_side, own_base, after);
        let n = taken(base, base_free, new);
        let free = base.get(base_free.clone()).unwrap_or_default();
        let near = if after {
            free.get(..n)
        } else {
            free.get(free.len().saturating_sub(n)..)
        };
        // Run in, not deleted: the change now holds at least half its words.
        let held = own_side.join("\n");
        let held = word_set(&held);
        let run_in = near.unwrap_or_default().iter().all(|unit| {
            let words = word_set(unit);
            shared(&words, &held) * 2 >= words.len()
        });
        ((if run_in { n } else { 0 }, 0), new > 0 && run_in)
    } else if !side_free.is_empty() {
        let gone = sentences_gone(own_base, own_side, after);
        ((0, taken(side, side_free, gone)), gone > 0)
    } else {
        ((0, 0), false)
    }
}

/// The changes of the stretch `b`, `s`, each taking in the units beside it that
/// are part of it; two that then meet are one.
fn reach(
    base: &[&str],
    side: &[&str],
    held: Vec<Change>,
    b: &Range<usize>,
    s: &Range<usize>,
) -> Vec<Change> {
    let mut whole: Vec<Change> = Vec::with_capacity(held.len());
    for mut change in held {
        let (base_from, side_from) = whole
            .last()
            .map_or((b.start, s.start), |(b, s)| (b.end, s.end));
        let mut free = (base_from..change.0.start, side_from..change.1.start);
        let mut grew = false;
        if let Some(last) = whole.last_mut() {
            let ((nb, ns), _) = beside(base, side, last, &free, true);
            last.0.end += nb;
            last.1.end += ns;
            free.0.start += nb;
            free.1.start += ns;
            grew = nb + ns > 0;
        }
        let ((nb, ns), asked) = beside(base, side, &change, &free, false);
        change.0.start -= nb;
        change.1.start -= ns;
        // Nothing left between them and text gone on both sides of it.
        if grew
            && asked
            && let Some(last) = whole.last_mut()
            && (last.0.end == change.0.start && last.1.end == change.1.start)
        {
            last.0.end = change.0.end;
            last.1.end = change.1.end;
            continue;
        }
        whole.push(change);
    }
    if let Some(last) = whole.last_mut() {
        let free = (last.0.end..b.end, last.1.end..s.end);
        let ((nb, ns), _) = beside(base, side, last, &free, true);
        last.0.end += nb;
        last.1.end += ns;
    }
    whole
}

/// The cuts of a stretch with no unit the same on both sides: units that hold
/// each other's words stay together, and a unit that stands where their words
/// went belongs to them.
fn cut_changed(
    base: &[&str],
    side: &[&str],
    b: Range<usize>,
    s: Range<usize>,
    cuts: &mut [Option<Range<usize>>],
) {
    let (base, side) = (
        base.get(..b.end).unwrap_or_default(),
        side.get(..s.end).unwrap_or_default(),
    );
    let linked = links(
        base.get(b.start..).unwrap_or_default(),
        side.get(s.start..).unwrap_or_default(),
    );
    // The first side unit linked from base unit `i` or any after it.
    let mut first_from = vec![s.len(); linked.len() + 1];
    for i in (0..linked.len()).rev() {
        first_from[i] = linked[i]
            .as_ref()
            .map_or(first_from[i + 1], |r| r.start.min(first_from[i + 1]));
    }
    // The changes that hold each other's words.
    let mut held: Vec<Change> = Vec::new();
    let mut i = 0;
    while i < linked.len() {
        let Some(mut end) = linked[i].as_ref().map(|r| r.end) else {
            i += 1;
            continue;
        };
        let first = first_from[i];
        let mut j = i + 1;
        while j < linked.len() && first_from[j] < end {
            end = linked[j].as_ref().map_or(end, |r| end.max(r.end));
            j += 1;
        }
        held.push((b.start + i..b.start + j, s.start + first..s.start + end));
        i = j;
    }
    let whole = reach(base, side, held, &b, &s);
    let (mut free_b, mut free_s) = (b.start, s.start);
    for (base_at, side_at) in whole {
        cut_unlinked(free_b..base_at.start, free_s..side_at.start, cuts);
        (free_b, free_s) = (base_at.end, side_at.end);
    }
    cut_unlinked(free_b..b.end, free_s..s.end, cuts);
}

/// The cuts of units that share no words: added or removed ones stand alone,
/// an equal count pairs by place, and anything else stays one change.
fn cut_unlinked(b: Range<usize>, s: Range<usize>, cuts: &mut [Option<Range<usize>>]) {
    let mut set = |at: usize, side: Range<usize>| {
        if let Some(cut) = cuts.get_mut(at) {
            *cut = Some(side);
        }
    };
    if b.is_empty() {
        set(b.start, s);
    } else if s.is_empty() || s.len() == b.len() {
        for (n, at) in (b.start..=b.end).enumerate() {
            let here = s.start + n.min(s.len());
            set(at, here..here);
        }
    } else {
        set(b.start, s.start..s.start);
        set(b.end, s.end..s.end);
    }
}

/// Whether `side` has every unit of `base` in its place, edited or not: between
/// two units that stayed, it has as many as the base had.
fn in_place(base: &[String], side: &[String]) -> bool {
    let base: Vec<&str> = base.iter().map(String::as_str).collect();
    let side: Vec<&str> = side.iter().map(String::as_str).collect();
    // The next unit after the last one that stayed, on each side.
    let (mut b0, mut s0) = (0, 0);
    base.len() == side.len()
        && (base.len() < 2
            || crate::diff3::align(&base, &side)
                .into_iter()
                .enumerate()
                .all(|(i, same)| {
                    same.is_none_or(|j| {
                        let level = i - b0 == j - s0;
                        (b0, s0) = (i + 1, j + 1);
                        level
                    })
                }))
}

/// What the units are, which sets the room around a pair.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Block,
    Item,
    Line,
}

impl Level {
    /// The line breaks between two units that no side had next to each other.
    fn breaks(self) -> usize {
        match self {
            Self::Block => 2,
            Self::Item | Self::Line => 1,
        }
    }
}

/// What two additions at one place have alike.
enum Alike {
    /// The whole of the second stands in the first.
    InFirst,
    /// The whole of the first stands in the second.
    InSecond,
    /// So many units at the start and at the end.
    Ends(usize, usize),
}

/// The rule for two additions to a note at one place: what they have alike is
/// written once where one stands whole in the other, and at the start and end. Else a line
/// both have stays in both, or two sections would be run together. A heading, a
/// rule or code belongs to what stands around it, so the start and end stop
/// there.
fn alike(first: &[&str], second: &[&str]) -> Alike {
    if stands_in(second, first) {
        Alike::InFirst
    } else if stands_in(first, second) {
        Alike::InSecond
    } else {
        let (before, after) = same_ends(first, second, |unit| !belongs_to_its_section(unit));
        Alike::Ends(before, after)
    }
}

/// How many units both start with, and then how many both end with, up to one
/// that is not `shared`.
fn same_ends(first: &[&str], second: &[&str], shared: impl Fn(&str) -> bool) -> (usize, usize) {
    let same = |(x, y): &(&&str, &&str)| x == y && shared(x);
    let before = first.iter().zip(second).take_while(same).count();
    let after = first
        .iter()
        .rev()
        .zip(second.iter().rev())
        .take_while(same)
        .count()
        .min(first.len() - before)
        .min(second.len() - before);
    (before, after)
}

/// Whether all of `part` stands in `whole` as one unbroken stretch. A part
/// with no letter or digit (a rule, an empty checkbox) says nothing about where
/// it came from.
fn stands_in(part: &[&str], whole: &[&str]) -> bool {
    part.iter().any(|unit| unit.contains(char::is_alphanumeric))
        && whole.windows(part.len()).any(|stretch| stretch == part)
}

/// Whether a unit is a heading, a rule or code.
fn belongs_to_its_section(unit: &str) -> bool {
    // Behind a line break, or a rule could open frontmatter.
    let text = format!("\n{unit}");
    delu_md::parse(&text).blocks().first().is_some_and(|block| {
        matches!(
            block.kind,
            delu_md::BlockKind::Heading { .. }
                | delu_md::BlockKind::ThematicBreak
                | delu_md::BlockKind::CodeBlock { .. }
        )
    })
}

/// Reads a version of a pair as the units of a note. They hold every byte but
/// the line breaks between them, so what a Markdown reader makes no block of (a
/// link definition) is in one. `text` must open with a line break: two rules at
/// its start would read as frontmatter.
fn with_units<T>(text: &str, read: impl FnOnce(&Units<'_>) -> T) -> T {
    let layout = locate(text);
    read(&Units::blocks(text, &split(&layout).segments))
}

/// The two versions of an old pair as they stand one after the other in a new
/// version. They are two readings of one stretch, not two sections, so what
/// both have is in the middle as often as at the ends: a unit the first has is
/// cut out of the second wherever it stands, each as often as it is there, or
/// every later merge would stack it again. A heading, a rule or code stays with
/// what stands around it, and no other byte is touched.
pub(crate) fn old_versions(first: &str, second: &str) -> (String, String) {
    let (one, two) = (format!("\n{first}"), format!("\n{second}"));
    with_units(&one, |a| {
        with_units(&two, |b| {
            if stands_in(&b.bodies, &a.bodies) {
                return (first.to_string(), String::new());
            }
            if stands_in(&a.bodies, &b.bodies) {
                return (second.to_string(), String::new());
            }
            let mut left: HashMap<&str, usize> = HashMap::new();
            for unit in &a.bodies {
                *left.entry(unit).or_default() += 1;
            }
            let mut cut = Vec::new();
            for (unit, range) in b.bodies.iter().zip(&b.ranges) {
                if let Some(n) = left.get_mut(unit).filter(|n| **n > 0)
                    && unit.contains(char::is_alphanumeric)
                    && !belongs_to_its_section(unit)
                {
                    *n -= 1;
                    cut.push(range.clone());
                }
            }
            if cut.is_empty() {
                return (first.to_string(), second.to_string());
            }
            let mut rest = two.clone();
            for range in cut.into_iter().rev() {
                rest.replace_range(range, "");
            }
            // The line breaks around it are the pair's to write.
            let rest = rest.trim_matches(['\r', '\n']).to_string();
            (first.to_string(), rest)
        })
    })
}

/// The merged text being written, unit by unit.
struct Out {
    text: String,
    spans: Vec<SentenceClash>,
    level: Level,
    eol: Eol,
    /// The line breaks the next piece needs before it.
    room: usize,
    started: bool,
    /// The line that closes a code fence the last piece left open.
    fence: Option<String>,
}

impl Out {
    fn push(&mut self, gap: &str, piece: &str, spans: Vec<SentenceClash>) {
        if piece.is_empty() && self.level != Level::Line {
            return;
        }
        // A block pair, here or from inside one unit, has room around it.
        let pair = piece
            .strip_prefix(CLASH_OPEN)
            .is_some_and(|rest| rest.starts_with(['\r', '\n']));
        let room = if pair { self.level.breaks() } else { self.room };
        if let Some(fence) = self.fence.take() {
            self.text.push_str(self.eol.as_str());
            self.text.push_str(&fence);
        }
        if self.started {
            // A gap with no line break is one from the start of a side: it says
            // nothing about these two neighbours.
            let need = if gap.contains('\n') {
                room
            } else {
                room.max(self.level.breaks())
            };
            self.text.push_str(gap);
            let tail = &self.text[self.text.trim_end().len()..];
            for _ in tail.matches('\n').count()..need {
                self.text.push_str(self.eol.as_str());
            }
        }
        let start = self.text.len();
        self.text.push_str(piece);
        self.spans.extend(spans.into_iter().map(|mut s| {
            s.range = start + s.range.start..start + s.range.end;
            s
        }));
        self.room = if pair { self.level.breaks() } else { 1 };
        // Only a whole block can be a fence left open.
        self.fence = open_fence(piece).filter(|_| self.level == Level::Block);
        self.started = true;
    }
}

/// One aligned triple's merge: merged piece plus its clash spans (ranges
/// relative to the piece).
type Submerge<'a> = &'a dyn Fn(&str, &str, &str) -> (String, Vec<SentenceClash>);

/// The three texts of one merge and what is written of it.
struct Merge<'a, 'b> {
    base: &'b Units<'a>,
    ours: &'b Units<'a>,
    theirs: &'b Units<'a>,
    /// The words of the base units, read when a clash first needs them.
    base_words: std::cell::OnceCell<Index<'a>>,
    out: Out,
}

impl Merge<'_, '_> {
    /// Writes one side's units at `r`, after `gap`.
    fn take(&mut self, side: &Units<'_>, gap: &str, r: &Range<usize>) {
        if !r.is_empty() {
            self.out.push(gap, side.span(r), Vec::new());
        }
    }

    /// One side holds here a pair the base did not (another merge wrote it)
    /// and the other changed the text it was made from: the change goes into
    /// that version, as typing there would. Both versions written out again
    /// beside the change would say everything twice. False, and nothing
    /// written, where that is not what happened.
    fn fold_into_version(
        &mut self,
        gap: &str,
        b: &Range<usize>,
        o: &Range<usize>,
        t: &Range<usize>,
        sub: Submerge<'_>,
    ) -> bool {
        let was = break_trimmed(self.base.span(b));
        let (ours, theirs) = (self.ours.span(o), self.theirs.span(t));
        if !mark_sequence(was).is_empty() {
            return false;
        }
        for (pair, other) in [(ours, theirs), (theirs, ours)] {
            let pair = break_trimmed(pair);
            if !pair.starts_with(CLASH_OPEN) || !mark_sequence(other).is_empty() {
                continue;
            }
            let mut found = find_clashes(pair);
            let (Some(clash), true) = (found.pop(), found.is_empty()) else {
                continue;
            };
            if clash.range != (0..pair.len()) || clash.second.is_empty() {
                continue;
            }
            // The version the base's text became: the one that holds most of it.
            let words = word_set(was);
            let held = |v: &str| shared(&words, &word_set(v));
            let second = held(&clash.second) > held(&clash.first);
            let version = if second { &clash.second } else { &clash.first };
            if held(version) * 5 < words.len() * 3 {
                continue;
            }
            let other = break_trimmed(other);
            let (merged, clashes) = if break_trimmed(version) == was {
                (other.to_string(), Vec::new())
            } else {
                sub(was, version, other)
            };
            if !clashes.is_empty() || !mark_sequence(&merged).is_empty() {
                continue;
            }
            let (first, second) = if second {
                (clash.first.as_str(), merged.as_str())
            } else {
                (merged.as_str(), clash.second.as_str())
            };
            self.pair(gap, was, first, second);
            return true;
        }
        false
    }

    /// Both versions, each whole, in one pair.
    fn pair(&mut self, gap: &str, was: &str, first: &str, second: &str) {
        // A text file is not Markdown: nothing is added to its versions.
        let whole = |text: &str| {
            if self.out.level == Level::Line {
                without_marks(text, false)
            } else {
                version(text)
            }
        };
        let (first, second) = (whole(first), whole(second));
        let text = clash_block(&first, &second, self.out.eol.as_str());
        let span = SentenceClash {
            range: 0..text.len(),
            base: break_trimmed(was).to_string(),
            first: break_trimmed(&first).to_string(),
            second: break_trimmed(&second).to_string(),
        };
        self.out.push(gap, &text, vec![span]);
    }

    /// The units of `r` a side moved here from a base unit outside `b`: most of
    /// that unit is in it, which no unit of `b` is, and the side no longer has
    /// the unit as it was. A move is no version of this clash: inside one,
    /// keeping the other version would lose text that neither side removed.
    fn moved_in(&self, side: &Units<'_>, b: &Range<usize>, r: &Range<usize>) -> Vec<usize> {
        // With every base unit in this stretch there is nowhere to come from.
        if b.len() == self.base.bodies.len() || self.base.bodies.len() > MAX_LINKED {
            return Vec::new();
        }
        let base = self
            .base_words
            .get_or_init(|| Index::new(&self.base.bodies));
        r.clone()
            .filter(|&j| {
                let words = side.bodies.get(j).map_or_default(|u| word_set(u));
                // Much the same, or all but whole inside a unit that grew.
                let same = |i: usize| {
                    base.words.get(i).is_some_and(|from| {
                        let n = shared(from, &words);
                        // Much the same, all but whole inside a unit that
                        // grew, or a piece of a unit that was split.
                        n > 0
                            && (n * 5 >= from.len().max(words.len()) * 3
                                || (n >= 4
                                    && (n * 5 >= from.len() * 3 || n * 5 >= words.len() * 4)))
                    })
                };
                let gone = |i: usize| {
                    let was = self.base.bodies.get(i);
                    !side
                        .bodies
                        .iter()
                        .enumerate()
                        .any(|(k, u)| k != j && Some(u) == was)
                };
                let found = base.sharing(&words);
                !found.iter().any(|&i| b.contains(&i) && same(i))
                    && found.iter().any(|&i| !b.contains(&i) && same(i) && gone(i))
            })
            .collect()
    }

    /// A stretch both changed, with units moved into it: what is left of each
    /// side pairs, and the moved units follow, outside the pair.
    fn pair_around(
        &mut self,
        gap: &str,
        b: &Range<usize>,
        (o, om): (&Range<usize>, &[usize]),
        (t, tm): (&Range<usize>, &[usize]),
    ) {
        let (ours, theirs) = (self.ours, self.theirs);
        let left = |side: &Units<'_>, r: &Range<usize>, moved: &[usize]| {
            let kept: Vec<_> = r.clone().filter(|j| !moved.contains(j)).collect();
            let mut text = String::new();
            for (n, &j) in kept.iter().enumerate() {
                if n > 0 {
                    text.push_str(side.gap(j));
                }
                text.push_str(side.span(&(j..j + 1)));
            }
            text
        };
        let (first, second) = (left(ours, o, om), left(theirs, t, tm));
        if first == second {
            self.out.push(gap, &first, Vec::new());
        } else {
            let base = self.base;
            self.pair(gap, base.span(b), &first, &second);
        }
        for &j in om {
            self.take(ours, ours.gap(j), &(j..j + 1));
        }
        for &j in tm {
            self.take(theirs, theirs.gap(j), &(j..j + 1));
        }
    }

    /// What both sides added at one place: what [`alike`] finds in both once,
    /// then the rest of each, ours first. Blocks added where there was no base
    /// text pair instead (§5).
    /// Text is shared only if it came from one place: what one side moved here
    /// and the other copied or wrote are two texts, and both stay.
    fn added(&mut self, b: &Range<usize>, o: Range<usize>, t: Range<usize>) {
        let (ours, theirs) = (self.ours, self.theirs);
        let moved = |side, r| !self.moved_in(side, b, r).is_empty();
        // What only one side added has nothing to be shared with.
        let one_place = o.is_empty() || t.is_empty() || moved(ours, &o) == moved(theirs, &t);
        let (ok, tk) = (&ours.keys[o.clone()], &theirs.keys[t.clone()]);
        let (before, after) = if !one_place {
            (0, 0)
        } else if self.out.level == Level::Line || self.base.bodies.is_empty() {
            // A text file, or two whole notes: a title both have is one title.
            same_ends(ok, tk, |_| true)
        } else {
            match alike(ok, tk) {
                Alike::InFirst => return self.take(ours, ours.gap(o.start), &o),
                Alike::InSecond => return self.take(theirs, theirs.gap(t.start), &t),
                Alike::Ends(before, after) => (before, after),
            }
        };
        let om = o.start + before..o.end - after;
        let tm = t.start + before..t.end - after;
        self.take(ours, ours.gap(o.start), &(o.start..om.start));
        let (ot, tt) = (
            crate::diff3::tokens(ours.span(&om)),
            crate::diff3::tokens(theirs.span(&tm)),
        );
        let unlike = !om.is_empty() && !tm.is_empty();
        let in_a_pair = unlike
            && (self.in_new_pair(ours, &om, theirs, &tm)
                || self.in_new_pair(theirs, &tm, ours, &om));
        if unlike && self.out.level == Level::Block && self.base.bodies.is_empty() || in_a_pair {
            self.pair(ours.gap(om.start), "", ours.span(&om), theirs.span(&tm));
        } else if one_place && !om.is_empty() && !ot.is_empty() && tt.starts_with(&ot) {
            self.take(theirs, theirs.gap(tm.start), &tm);
        } else if one_place && !tm.is_empty() && !tt.is_empty() && ot.starts_with(&tt) {
            self.take(ours, ours.gap(om.start), &om);
        } else {
            self.take(ours, ours.gap(om.start), &om);
            if unlike {
                self.out.room = self.out.level.breaks();
            }
            self.take(theirs, theirs.gap(tm.start), &tm);
        }
        self.take(ours, ours.gap(om.end), &(om.end..o.end));
    }

    /// A stretch of units that stayed together, with as many on every side:
    /// merged unit by unit if that leaves no clash. False, and nothing written,
    /// if it does not.
    fn take_each(
        &mut self,
        b: &Range<usize>,
        o: &Range<usize>,
        t: &Range<usize>,
        sub: Submerge<'_>,
    ) -> bool {
        let (base, ours, theirs) = (self.base, self.ours, self.theirs);
        if o.len() != b.len() || t.len() != b.len() {
            return false;
        }
        let mut pieces = Vec::with_capacity(b.len());
        for ((i, j), k) in b.clone().zip(o.clone()).zip(t.clone()) {
            let (Some(&b1), Some(&o1), Some(&t1)) =
                (base.keys.get(i), ours.keys.get(j), theirs.keys.get(k))
            else {
                return false;
            };
            let (i1, j1, k1) = (i..i + 1, j..j + 1, k..k + 1);
            let piece = if o1 == t1 || t1 == b1 || o1 == b1 {
                let from_theirs = if o1 == t1 {
                    ours.span(&j1) == base.span(&i1)
                } else {
                    o1 == b1
                };
                if from_theirs {
                    theirs.span(&k1).to_string()
                } else {
                    ours.span(&j1).to_string()
                }
            } else {
                match sub(base.span(&i1), ours.span(&j1), theirs.span(&k1)) {
                    (piece, subs) if subs.is_empty() => piece,
                    _ => return false,
                }
            };
            pieces.push((gap_of(base.gap(i), ours.gap(j), theirs.gap(k)), piece));
        }
        for (gap, piece) in pieces {
            self.out.push(gap, &piece, Vec::new());
        }
        true
    }

    /// A stretch both changed that does not merge unit by unit. What both wrote
    /// the same at either end of it is no part of the clash, and takes its text
    /// out of the base with it: that cuts the base where both sides cut it.
    fn clash(
        &mut self,
        gap: &str,
        b: &Range<usize>,
        o: Range<usize>,
        t: Range<usize>,
        sub: Submerge<'_>,
    ) {
        let (base, ours, theirs) = (self.base, self.ours, self.theirs);
        let mut was = break_trimmed(base.span(b));
        let same = |j: usize, k: usize| ours.keys.get(j) == theirs.keys.get(k);
        // Each side keeps a unit of its own.
        let (mut o1, mut t1) = (o.clone(), t.clone());
        while o1.len() > 1 && t1.len() > 1 && same(o1.start, t1.start) {
            let unit = break_trimmed(ours.span(&(o1.start..o1.start + 1)));
            was = was.strip_prefix(unit).map_or(was, str::trim_start);
            (o1.start, t1.start) = (o1.start + 1, t1.start + 1);
        }
        while o1.len() > 1 && t1.len() > 1 && same(o1.end - 1, t1.end - 1) {
            let unit = ours.span(&(o1.end - 1..o1.end));
            let unit = prose(unit).unwrap_or_else(|| break_trimmed(unit));
            was = was.strip_suffix(unit).map_or(was, str::trim_end);
            (o1.end, t1.end) = (o1.end - 1, t1.end - 1);
        }
        self.take(ours, gap, &(o.start..o1.start));
        let gap = if o1.start > o.start {
            ours.gap(o1.start)
        } else {
            gap
        };
        let (first, second) = (ours.span(&o1), theirs.span(&t1));
        if first == was {
            self.take(theirs, gap, &t1);
        } else if second == was {
            self.take(ours, gap, &o1);
        } else if o1.len() == 1 && t1.len() == 1 {
            let (piece, subs) = sub(was, first, second);
            self.out.push(gap, &piece, subs);
        } else {
            self.pair(gap, was, first, second);
        }
        self.take(ours, ours.gap(o1.end), &(o1.end..o.end));
    }

    /// One stretch: what the base had at `b` and what each side has there now.
    fn region(&mut self, (b, o, t): Region, sub: Submerge<'_>) {
        let (base, ours, theirs) = (self.base, self.ours, self.theirs);
        let (bb, ob, tb) = (
            &base.keys[b.clone()],
            &ours.keys[o.clone()],
            &theirs.keys[t.clone()],
        );
        let gap = gap_of(base.gap(b.start), ours.gap(o.start), theirs.gap(t.start));
        if b.is_empty() {
            self.added(&b, o, t);
        } else if ob == tb || tb == bb || ob == bb {
            // The side that says something new; where both say the same, the
            // one whose bytes changed (a list item renumbered).
            let from_theirs = if ob == tb {
                ours.span(&o) == base.span(&b)
            } else {
                ob == bb
            };
            let (side, r) = if from_theirs {
                (theirs, &t)
            } else {
                (ours, &o)
            };
            self.take(side, gap, r);
        } else if !self.fold_into_version(gap, &b, &o, &t, sub) {
            let om = self.moved_in(ours, &b, &o);
            let tm = self.moved_in(theirs, &b, &t);
            if !om.is_empty() || !tm.is_empty() {
                self.pair_around(gap, &b, (&o, &om), (&t, &tm));
            } else if bb.len() == 1 && ob.len() == 1 && tb.len() == 1 {
                let (piece, subs) = sub(base.span(&b), ours.span(&o), theirs.span(&t));
                self.out.push(gap, &piece, subs);
            } else if !self.take_each(&b, &o, &t, sub) {
                self.clash(gap, &b, o, t, sub);
            }
        }
    }

    /// Whether all that `side` added at `r` stands unbroken in one version of a
    /// pair the `other` side wrote at `at`. A pair the base has too says
    /// nothing new, and a text file's versions are not read as blocks.
    fn in_new_pair(
        &self,
        side: &Units<'_>,
        r: &Range<usize>,
        other: &Units<'_>,
        at: &Range<usize>,
    ) -> bool {
        let added = side.bodies.get(r.clone()).unwrap_or_default();
        if added.is_empty() || self.out.level == Level::Line {
            return false;
        }
        other
            .bodies
            .get(at.clone())
            .unwrap_or_default()
            .iter()
            .filter(|body| body.contains(CLASH_OPEN) && !self.base.bodies.contains(*body))
            .flat_map(|body| find_clashes(body))
            .any(|pair| {
                [pair.first, pair.second].iter().any(|version| {
                    with_units(&format!("\n{version}"), |units| {
                        stands_in(added, &units.bodies)
                    })
                })
            })
    }

    /// What one side added right beside a stretch where the other side wrote a
    /// pair that holds it too (both had merged the same change before) is one
    /// stretch with it: it would stand in the pair and beside it.
    fn taken_in(&self, regions: Vec<Region>) -> Vec<Region> {
        let beside = |(b, o, t): &Region, (_, po, pt): &Region| {
            b.is_empty()
                && (self.in_new_pair(self.ours, o, self.theirs, pt)
                    || self.in_new_pair(self.theirs, t, self.ours, po))
        };
        let mut out: Vec<Region> = Vec::with_capacity(regions.len());
        for region in regions {
            match out.last_mut() {
                Some(last) if beside(&region, last) || beside(last, &region) => {
                    (last.0.end, last.1.end, last.2.end) =
                        (region.0.end, region.1.end, region.2.end);
                }
                _ => out.push(region),
            }
        }
        out
    }

    /// Where one side deleted a unit the other kept, and beside it edited a unit
    /// the other deleted, taking words of the first into it, the two were run
    /// into one: a version is not empty where its side kept text of them.
    fn widened(&self, regions: Vec<Region>) -> Vec<Region> {
        let (base, ours, theirs) = (self.base, self.ours, self.theirs);
        // Whether ours is the version with nothing in it, where the other side
        // edited the stretch.
        let emptied = |(b, o, t): &Region| {
            if b.is_empty() || o.is_empty() == t.is_empty() {
                return None;
            }
            let (side, r) = if o.is_empty() { (theirs, t) } else { (ours, o) };
            (side.keys[r.clone()] != base.keys[b.clone()]).then_some(o.is_empty())
        };
        // Whether that side kept what stands at `n`, and the other deleted it
        // there and has words of it in the edit of `clash`.
        let reaches = |n: &Region, clash: &Region, ours_empty: bool| {
            let (b, o, t) = n;
            let (side, kept, deleted) = if ours_empty {
                (ours, o, t)
            } else {
                (theirs, t, o)
            };
            if b.is_empty()
                || !deleted.is_empty()
                || side.keys[kept.clone()] != base.keys[b.clone()]
            {
                return false;
            }
            let folded = |text: &str| -> HashSet<String> {
                words_of(text).into_iter().map(str::to_lowercase).collect()
            };
            let edit = if ours_empty {
                theirs.span(&clash.2)
            } else {
                ours.span(&clash.1)
            };
            let (lent, own) = (folded(base.span(b)), folded(base.span(&clash.0)));
            folded(edit)
                .iter()
                .any(|w| lent.contains(w) && !own.contains(w))
        };
        let to = |(b0, o0, t0): Region, (b1, o1, t1): Region| {
            (b0.start..b1.end, o0.start..o1.end, t0.start..t1.end)
        };
        let mut out: Vec<Region> = Vec::with_capacity(regions.len());
        let mut rest = regions.into_iter().peekable();
        while let Some(mut region) = rest.next() {
            if let Some(side) = emptied(&region) {
                while let Some(before) = out.pop_if(|r| reaches(r, &region, side)) {
                    region = to(before, region);
                }
                while let Some(after) = rest.next_if(|r| reaches(r, &region, side)) {
                    region = to(region, after);
                }
            }
            out.push(region);
        }
        out
    }
}

/// One stretch of a merge: its units in the base, in ours and in theirs.
type Region = (Range<usize>, Range<usize>, Range<usize>);

/// Three-way merge over units. Both sides are cut where they line up with the
/// base: a stretch one side changed is taken from it, one unit both changed goes
/// through `sub`, and a longer stretch both changed (their counts need not
/// agree) goes into one pair, each version whole.
fn merge_units(
    base: &Units<'_>,
    ours: &Units<'_>,
    theirs: &Units<'_>,
    level: Level,
    eol: Eol,
    sub: Submerge<'_>,
) -> (String, Vec<SentenceClash>) {
    let (co, ct) = (cuts(&base.keys, &ours.keys), cuts(&base.keys, &theirs.keys));
    let mut merge = Merge {
        base,
        ours,
        theirs,
        base_words: std::cell::OnceCell::new(),
        out: Out {
            text: gap_of(base.head(), ours.head(), theirs.head()).to_string(),
            spans: Vec::new(),
            level,
            eol,
            room: 1,
            started: false,
            fence: None,
        },
    };
    let mut regions: Vec<Region> = Vec::new();
    let (mut at, mut o_at, mut t_at) = (0, 0, 0);
    for (p, both) in co.into_iter().zip(ct).enumerate() {
        let (Some(o), Some(t)) = both else {
            continue;
        };
        if p > at {
            regions.push((at..p, o_at..o.start, t_at..t.start));
        }
        (at, o_at, t_at) = (p, o.end, t.end);
        if !o.is_empty() || !t.is_empty() {
            regions.push((p..p, o, t));
        }
    }
    for region in merge.taken_in(merge.widened(regions)) {
        merge.region(region, sub);
    }
    let mut out = merge.out;
    let after = gap_of(base.tail(), ours.tail(), theirs.tail());
    // With nothing written, what follows the last unit is all there is.
    if !out.started {
        out.text.clear();
    }
    out.text.push_str(after);
    (out.text, out.spans)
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
                // Only what the items hold is merged. A link definition is no
                // block: it stands beside the items, and one side's edit of it
                // would be lost. The word merge reads the whole text.
                let ends = std::iter::once(0).chain(tops.iter().map(|r| r.end));
                let starts = tops.iter().map(|r| r.start).chain([text.len()]);
                let only_items = ends.zip(starts).all(|(from, to)| {
                    text.get(from..to)
                        .is_some_and(|beside| beside.trim().is_empty())
                });
                (!tops.is_empty() && only_items).then_some(tops)
            }
            _ => None,
        }
    };
    let (bi, oi, ti) = (list_ranges(b)?, list_ranges(o)?, list_ranges(t)?);
    let eol = first_eol(b)
        .or_else(|| first_eol(o))
        .or_else(|| first_eol(t))
        .unwrap_or(Eol::Lf);
    let items = |text: &str, at: Vec<Range<usize>>| -> Vec<Range<usize>> {
        at.into_iter()
            .map(|r| r.start..r.start + slice_of(text, &r).trim_end_matches(['\r', '\n']).len())
            .collect()
    };
    let (bi, oi, ti) = (items(b, bi), items(o, oi), items(t, ti));
    Some(merge_units(
        &Units::items(b, bi),
        &Units::items(o, oi),
        &Units::items(t, ti),
        Level::Item,
        eol,
        &|b1, o1, t1| submerge_item(b1, o1, t1, names, eol),
    ))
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
        && let Some(merged) = merge_words_whole(bp, op, tp, names)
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
    let (ours, theirs) = (version(ours), version(theirs));
    let text = clash_block(&ours, &theirs, eol.as_str());
    let span = SentenceClash {
        range: 0..text.len(),
        base: break_trimmed(base).to_string(),
        first: break_trimmed(&ours).to_string(),
        second: break_trimmed(&theirs).to_string(),
    };
    (text, vec![span])
}

/// One block both sides changed: word merge, then sentence, then list items,
/// else a block pair for this block alone.
fn submerge_block(
    base: &str,
    ours: &str,
    theirs: &str,
    names: (&str, &str),
    eol: Eol,
) -> (String, Vec<SentenceClash>) {
    let marked = [base, ours, theirs]
        .iter()
        .any(|s| !mark_sequence(s).is_empty());
    // Item by item first: the word merge does not see an item both sides added.
    let items = if marked {
        None
    } else {
        list_item_merge(base, ours, theirs, names)
    };
    if let Some((merged, clashes)) = &items
        && clashes.is_empty()
    {
        return (merged.clone(), Vec::new());
    }
    let alike = marked
        || (crate::diff3::word_overlap(base, ours) && crate::diff3::word_overlap(base, theirs));
    if alike && let Some(merged) = merge_words_whole(base, ours, theirs, names) {
        return (merged, Vec::new());
    }
    if let Some(done) = sentence_merge(base, ours, theirs) {
        return done;
    }
    if let Some(done) = items {
        return done;
    }
    let (ours, theirs) = (version(ours), version(theirs));
    let text = clash_block(&ours, &theirs, eol.as_str());
    let span = SentenceClash {
        range: 0..text.len(),
        base: break_trimmed(base).to_string(),
        first: break_trimmed(&ours).to_string(),
        second: break_trimmed(&theirs).to_string(),
    };
    (text, vec![span])
}

/// Writes one property clash pair per conflicted key after the head: the first
/// device's entry stays in the head and the other device's raw entry lines sit
/// in a pair right after the closing fence (§3.6), pairs separated by blank
/// lines. Clears `head_open`: the pairs sit on their own lines after the fence.
fn property_clashes(
    text: &mut String,
    head_open: &mut bool,
    kept: &[&str],
    key_conflicts: Vec<KeyConflict>,
    layout: &NoteLayout<'_>,
    body: &str,
) -> Vec<ConflictRegion> {
    let mut conflicts = Vec::new();
    if kept.is_empty() && key_conflicts.is_empty() {
        return conflicts;
    }
    let eol = head_eol(layout);
    text.push_str(eol.as_str());
    *head_open = false;
    // The pairs the sides came with stand first. A blank line separates property pairs from
    // each other (B10 C03-07).
    for (idx, pair) in kept.iter().enumerate() {
        if idx > 0 {
            text.push_str(eol.as_str());
            text.push_str(eol.as_str());
        }
        text.push_str(pair);
    }
    let new = key_conflicts.len();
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
        if idx > 0 || !kept.is_empty() {
            text.push_str(eol.as_str());
            text.push_str(eol.as_str());
        }
        let start = text.len();
        text.push_str(&clash_property(&theirs, eol.as_str()));
        conflicts.push(ConflictRegion {
            location: ConflictLocation::Property(key),
            base,
            ours,
            theirs,
            range: start..text.len(),
        });
    }
    // One blank line before the body: top up the body's own leading breaks instead of stacking
    // more on them (L4). With no words under them and no new pair, the last line only ends.
    let wanted = if body.trim().is_empty() && new == 0 {
        1
    } else {
        2
    };
    for _ in leading_ws(body).matches('\n').count().min(wanted)..wanted {
        text.push_str(eol.as_str());
    }
    conflicts
}

/// The pairs standing under the front matter, each a property two devices changed (§3.6), are
/// no lines of the body: no other side's lines may land above one. Takes them off the start of
/// `parts`, which leaves the line break after the last where the front matter's was.
fn take_property_pairs<'a>(parts: &mut Parts<'a>) -> Vec<&'a str> {
    let src = parts.layout.bytes;
    let text = src.get(parts.bom.len()..).unwrap_or_default();
    let found: Vec<_> = find_clashes(text)
        .into_iter()
        .filter(|pair| crate::resolve::is_property_pair(text, pair))
        .collect();
    let Some(last) = found.last() else {
        return Vec::new();
    };
    let mut taken = (parts.bom.len() + last.range.end).saturating_sub(parts.layout.body_start.0.0);
    parts.segments.retain_mut(|segment| {
        let cut = taken.min(segment.len());
        taken -= cut;
        let whole = *segment;
        *segment = whole.get(cut..).unwrap_or_default();
        !segment.is_empty()
    });
    found
        .iter()
        .filter_map(|pair| text.get(pair.range.clone()))
        .collect()
}

/// The property pairs the merged note keeps: a side that settled one has taken it out, and one
/// either side has that the base did not is new.
fn kept_pairs<'a>(base: &[&str], ours: &[&'a str], theirs: &[&'a str]) -> Vec<&'a str> {
    ours.iter()
        .filter(|pair| theirs.contains(pair) || !base.contains(pair))
        .chain(
            theirs
                .iter()
                .filter(|pair| !ours.contains(pair) && !base.contains(pair)),
        )
        .copied()
        .collect()
}

fn merge_same_eol(base: &str, ours: &str, theirs: &str, names: (&str, &str)) -> MergeOutcome {
    let (lb, lo, lt) = (locate(base), locate(ours), locate(theirs));
    let (mut pb, mut po, mut pt) = (split(&lb), split(&lo), split(&lt));
    let kept = kept_pairs(
        &take_property_pairs(&mut pb),
        &take_property_pairs(&mut po),
        &take_property_pairs(&mut pt),
    );
    let (head, key_conflicts) =
        frontmatter::merge(pb.fm, pb.layout, po.fm, po.layout, pt.fm, pt.layout);
    // The BOM is not part of the frontmatter range or the rebuilt head; follow ours.
    let mut text = po.bom.to_string();
    // The merged head ends at its closing fence with no line break. A side without
    // frontmatter carries no break at the start of its body, so the body would
    // glue onto the fence (`---# Title`); `head_open` inserts the head's own
    // line ending before it instead (B10 C03-01).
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
    .as_str();

    // Sides are already in device-name order (canonicalised in merge_markdown).
    let (b_body, o_body, t_body) = (
        pb.segments.concat(),
        po.segments.concat(),
        pt.segments.concat(),
    );
    let body_eol = first_eol(&o_body)
        .or_else(|| first_eol(&t_body))
        .unwrap_or_else(|| po.layout.neighbour_eol(po.layout.body_start.0));
    let (body, spans) = merge_units(
        &Units::blocks(&b_body, &pb.segments),
        &Units::blocks(&o_body, &po.segments),
        &Units::blocks(&t_body, &pt.segments),
        Level::Block,
        body_eol,
        &|b, o, t| submerge_block(b, o, t, names, body_eol),
    );
    let mut conflicts = property_clashes(
        &mut text,
        &mut head_open,
        &kept,
        key_conflicts,
        po.layout,
        &body,
    );
    if head_open && !body.is_empty() && !body.starts_with(['\n', '\r']) {
        text.push_str(after_head_eol);
    }
    let body_start = text.len();
    text.push_str(&body);
    conflicts.extend(spans.into_iter().map(|span| ConflictRegion {
        location: ConflictLocation::Body,
        base: span.base,
        ours: span.first,
        theirs: span.second,
        range: body_start + span.range.start..body_start + span.range.end,
    }));
    MergeOutcome { text, conflicts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_pairs_of_characters_where_a_script_has_no_spaces() {
        assert_eq!(words_of("call Anna, now"), ["call", "Anna", "now"]);
        assert_eq!(
            words_of("打电话。给Anna吧"),
            ["打电", "电话", "给", "Anna", "吧"]
        );
    }

    /// Random lines of a text file, changed on both sides: whole pairs only, no
    /// word lost, the same bytes from either device, and nothing added.
    #[test]
    fn random_line_merges_write_only_whole_pairs() {
        let mut state = 0x5eed_u64;
        let mut below = move |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from((state >> 33) % n.max(1) as u64).unwrap_or(0)
        };
        let mut fresh = 0;
        let mut line = |kind: usize| {
            fresh += 1;
            match kind {
                0 => String::new(),
                1 => "```".to_string(),
                _ => format!("w{fresh} = w{}x;", fresh % 3),
            }
        };
        for case in 0..2_000 {
            let base: Vec<String> = (0..below(7)).map(|_| line(below(8))).collect();
            let mut sides = [base.clone(), base.clone()];
            for side in &mut sides {
                for _ in 0..=below(4) {
                    let at = below(side.len() + 1);
                    match below(3) {
                        0 => side.insert(at, line(below(8))),
                        1 if at < side.len() => drop(side.remove(at)),
                        _ if at < side.len() => side[at] = line(below(8)),
                        _ => {}
                    }
                }
            }
            let text = |lines: &[String]| {
                lines.iter().fold(String::new(), |mut out, l| {
                    out.push_str(l);
                    out.push('\n');
                    out
                })
            };
            let (b, o, t) = (text(&base), text(&sides[0]), text(&sides[1]));
            let (merged, _) = narrow_lines(&b, &o, &t, ("laptop", "phone"));
            let (swapped, _) = narrow_lines(&b, &t, &o, ("phone", "laptop"));
            let show = format!("case {case}: {b:?} {o:?} {t:?} -> {merged:?}");
            assert_eq!(merged, swapped, "{show}");
            // A ``` line in a text file hides the marks after it, which only a
            // Markdown reader minds.
            if !merged.contains("```") {
                assert_eq!(check_clash_pairs(&merged), Ok(()), "{show}");
            }
            let count = |s: &str| s.matches("```").count();
            assert!(
                count(&merged) <= count(&b) + count(&o) + count(&t),
                "{show}"
            );
            for (side, other) in [(&sides[0], &sides[1]), (&sides[1], &sides[0])] {
                for l in side.iter().filter(|l| l.starts_with('w')) {
                    let word = l.split(' ').next().unwrap_or_default();
                    if other.contains(l) || !base.contains(l) {
                        assert!(merged.contains(word), "lost {word}: {show}");
                    }
                }
            }
        }
    }
}
