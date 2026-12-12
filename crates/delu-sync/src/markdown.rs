//! Block-aware three-way merge of a note.

use crate::diff3::{Chunk, merge_words, merge3};
use crate::frontmatter::{self, Fm, KeyConflict};
use delu_md::{Eol, NoteLayout, locate};
use std::fmt::Write as _;
use std::ops::Range;

/// Where in the note a conflict is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConflictLocation {
    /// In the text below the frontmatter.
    Body,
    /// A frontmatter property both sides changed. This device's value stays in the
    /// frontmatter; both values are also written in a callout at the top of the note.
    Property(String),
}

/// A place where the two sides could not be merged and both versions were kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRegion {
    /// Where the conflict is.
    pub location: ConflictLocation,
    /// The text both sides started from.
    pub base: String,
    /// This device's version.
    pub ours: String,
    /// The other device's version.
    pub theirs: String,
    /// Byte range of the `> [!conflict]` callout in [`MergeOutcome::text`].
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
    /// True if the merge needed no conflict callouts.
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
/// * Only truly overlapping edits (the same words, a block deleted on one side and edited on the
///   other, different insertions at the same spot) become a conflict: both versions are kept in
///   a `> [!conflict]` callout (see the crate docs) and listed in [`MergeOutcome::conflicts`].
/// * Frontmatter is merged key by key; list values such as `tags` are merged as sets.
/// * Every line keeps its own bytes: the opening fence, the key lines, the closing fence and
///   every body line are copied verbatim, never normalised to one line ending.
///
/// ```
/// use delu_sync::merge_markdown;
///
/// let base = "One. Two.\n";
/// let out = merge_markdown(base, "One! Two.\n", "One. Two!\n");
/// assert_eq!(out.text, "One! Two!\n");
///
/// let out = merge_markdown(base, "One! Two.\n", "One? Two.\n");
/// assert_eq!(out.conflicts.len(), 1);
/// assert!(out.text.starts_with("> [!conflict]"));
/// ```
pub fn merge_markdown(base: &str, ours: &str, theirs: &str) -> MergeOutcome {
    if ours == theirs || theirs == base {
        return MergeOutcome::clean(ours);
    }
    if ours == base {
        return MergeOutcome::clean(theirs);
    }
    merge_same_eol(base, ours, theirs)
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

fn quoted(text: &str, out: &mut String, eol: &str) {
    for line in text.lines() {
        if line.is_empty() {
            out.push('>');
        } else {
            out.push_str("> ");
            out.push_str(line);
        }
        out.push_str(eol);
    }
}

/// The callout for one conflict, without a trailing line break.
fn callout(title: &str, ours: &str, theirs: &str, eol: &str) -> String {
    let mut out = format!("> [!conflict] {title}{eol}");
    let _ = write!(
        out,
        "> Keep the version you want, then delete the other one and this callout.{eol}>{eol}"
    );
    for (label, text, deleted) in [
        ("This device", ours, "_Deleted on this device._"),
        ("Other device", theirs, "_Deleted on the other device._"),
    ] {
        let _ = write!(out, "> **{label}**{eol}>{eol}");
        let text = text.trim_matches(['\r', '\n']);
        quoted(if text.is_empty() { deleted } else { text }, &mut out, eol);
        if label == "This device" {
            let _ = write!(out, ">{eol}");
        }
    }
    out.truncate(out.trim_end_matches(['\r', '\n']).len());
    out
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

/// Writes one property-conflict callout per entry in `key_conflicts` after the head,
/// separated by blank lines, and returns their regions. Clears `head_open`: the
/// callouts sit on their own lines after the fence.
fn property_callouts(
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
        let title = format!("Property `{key}` changed on two devices");
        let start = text.len();
        text.push_str(&callout(&title, &ours, &theirs, eol.as_str()));
        conflicts.push(ConflictRegion {
            location: ConflictLocation::Property(key),
            base,
            ours,
            theirs,
            range: start..text.len(),
        });
        text.push_str(eol.as_str());
        // A blank line separates property callouts from each other and from the
        // body, or they render as one blockquote (B10 C03-07).
        text.push_str(eol.as_str());
    }
    conflicts
}

fn merge_same_eol(base: &str, ours: &str, theirs: &str) -> MergeOutcome {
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
    let mut conflicts = property_callouts(&mut text, &mut head_open, key_conflicts, po.layout);
    let body_eol = po.layout.neighbour_eol(po.layout.body_start.0);
    // Block inserts at one anchor keep ours first until device names reach
    // merge_markdown with the clash mark (sync-no-conflicts slice 2).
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
                // No device names at this level yet (see above): equal names keep ours first.
                if let Some(merged) = merge_words(&b, &o, &t, ("", "")) {
                    ensure_head_eol(&mut text, &mut head_open, &after_head_eol, &merged);
                    text.push_str(&merged);
                    continue;
                }
                // Only the line breaks of the block's leading whitespace stay before
                // the callout: its indentation would put the header off column 0,
                // where find_conflicts cannot see it (B10 C03-03).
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
                let eol = Eol::before(&text, text.len())
                    .or_else(|| first_eol(&b).or_else(|| first_eol(&t)))
                    .unwrap_or(body_eol);
                let start = text.len();
                text.push_str(&callout("Edited on two devices", &o, &t, eol.as_str()));
                let range = start..text.len();
                // A callout must be followed by a blank line or the next block would join it.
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
