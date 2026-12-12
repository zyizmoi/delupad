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

/// Sentence-merged chunk text (§3.2 step 2), or `None` when the sentence step
/// does not apply: the chunk is not one paragraph-sized piece (blank lines,
/// list items, tables and code fences keep the block clash), or the sides
/// have different sentence counts. A sentence changed on one side takes that
/// side; the same sentence changed differently on both sides becomes an
/// inline clash pair. Whitespace between sentences keeps the base bytes.
fn sentence_merge(base: &str, ours: &str, theirs: &str) -> Option<(String, Vec<SentenceClash>)> {
    let (b, o, t) = (
        break_trimmed(base),
        break_trimmed(ours),
        break_trimmed(theirs),
    );
    let list_line =
        |line: &str| line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ");
    let eligible = !b.is_empty()
        && [b, o, t].iter().all(|s| {
            !s.contains("\n\n")
                && !s.contains("\r\n\r\n")
                && !s.starts_with('|')
                && !s.starts_with("```")
                && !list_line(s.lines().next().unwrap_or_default())
                && !s.lines().skip(1).any(list_line)
        });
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
    for i in 0..bs.len() {
        if i > 0 {
            out.push_str(b.get(bs[i - 1].end..bs[i].start).unwrap_or_default());
        }
        let range = &bs[i];
        let (bb, oo, tt) = (slice_of(b, range), slice_of(o, &os[i]), slice_of(t, &ts[i]));
        if oo == tt {
            out.push_str(oo);
        } else if oo == bb {
            out.push_str(tt);
        } else if tt == bb {
            out.push_str(oo);
        } else {
            let start = out.len();
            out.push_str(&clash_inline(oo, tt));
            spans.push(SentenceClash {
                range: start..out.len(),
                base: bb.to_string(),
                first: oo.to_string(),
                second: tt.to_string(),
            });
        }
    }
    if let Some(last) = bs.last() {
        out.push_str(b.get(last.end..).unwrap_or_default());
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
) -> Vec<ConflictRegion> {
    let mut conflicts = Vec::new();
    if key_conflicts.is_empty() {
        return conflicts;
    }
    let eol = head_eol(layout);
    text.push_str(eol.as_str());
    *head_open = false;
    for KeyConflict {
        key,
        base,
        ours,
        theirs,
    } in key_conflicts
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
        text.push_str(eol.as_str());
        // A blank line separates property pairs from each other and from the
        // body (B10 C03-07).
        text.push_str(eol.as_str());
    }
    conflicts
}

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
    let mut conflicts = property_clashes(&mut text, &mut head_open, key_conflicts, po.layout);
    let body_eol = po.layout.neighbour_eol(po.layout.body_start.0);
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
                // Sentence step (§3.2 step 2): neighbours in different sentences
                // compose, and a sentence both sides changed becomes an inline pair.
                if let Some((merged, spans)) = sentence_merge(&b, &o, &t) {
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
                // A clash pair must be followed by a blank line or the next block would join it.
                let next = chunks.get(n + 1).and_then(|c| match c {
                    Chunk::Clean(v) => v.iter().find(|s| !s.is_empty()).copied(),
                    Chunk::Conflict { .. } => None,
                });
                match next {
                    Some(next) if !next.trim().is_empty() => {
                        let breaks = leading_ws(next).matches('\n').count();
                        for _ in breaks..2 {
                            text.push_str(eol.as_str());
                        }
                    }
                    _ => {}
                }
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
