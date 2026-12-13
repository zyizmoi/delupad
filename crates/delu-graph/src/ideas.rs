//! Idea extraction: one note's prose split into ideas, deterministically, from its Markdown
//! structure (`docs/plans/graph-idea-nodes.md` 1.2, 2). No model call, no tokens, no clock:
//! the same note text always yields the same drafts, on every device. A draft is a byte range
//! whose plain text (markup stripped, never rewritten) makes one point.
//!
//! The label of an idea is derived from its own range only ([`idea_label`]): its first
//! sentence, else its first 80 characters. Every word of a label occurs in the range.

use crate::content_hash;
use delu_md::{BlockKind, Document};
use std::collections::HashMap;
use std::ops::Range;

/// Words a sentence group reaches before it closes.
const GROUP_WORDS: usize = 55;
/// CJK characters a sentence group reaches before it closes.
const GROUP_CJK: usize = 220;
/// Mixed group: this many words plus this many CJK characters also closes a group.
const GROUP_MIXED_WORDS: usize = 30;
/// See [`GROUP_MIXED_WORDS`].
const GROUP_MIXED_CJK: usize = 80;
/// A final group smaller than this merges into the group before it.
const TAIL_WORDS: usize = 10;
/// See [`TAIL_WORDS`].
const TAIL_CJK: usize = 40;
/// A list item counts on its own at this many words.
const ITEM_WORDS: usize = 4;
/// A list item counts on its own at this many CJK characters.
const ITEM_CJK: usize = 15;
/// A label cut happens at the first sentence end at or after this many characters.
const LABEL_MIN_CHARS: usize = 12;
/// A label with no sentence end is cut at this many characters.
const LABEL_MAX_CHARS: usize = 80;

/// One idea as extracted, before it becomes a node: where it is, what its text hashes to,
/// and which heading block it sits under. The durable id is derived from these by the caller
/// ([`crate::IdeaId::derive`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdeaDraft {
    /// Index of the block the idea came from.
    pub block: u32,
    /// Byte range of the idea in the note source (BOM included when present).
    pub bytes: Range<usize>,
    /// The range's plain text (markup stripped), filled by [`finish_drafts`]; empty before.
    pub text: String,
    /// Hash of the normalised plain text of the range.
    pub hash: u64,
    /// Block index of the heading above the idea, or `u32::MAX`.
    pub heading_block: u32,
    /// True when the idea came from a list item.
    pub list_item: bool,
    /// Which idea with this hash the draft is, in reading order (0 for the first).
    pub occurrence: u32,
}

/// Extracts the ideas of one note from its parsed document. `doc` must be
/// `delu_md::parse(text)` on the same unstripped source, so draft ranges are byte offsets
/// in `text` itself (a leading BOM counts). Pure text work: heading blocks give context and
/// make no ideas; code, tables, math, HTML, breaks and footnotes make none either; a
/// callout's title line is excluded and a sync-conflict callout is skipped whole.
#[must_use]
pub fn extract_ideas(text: &str, doc: &Document) -> Vec<IdeaDraft> {
    let bom = 0;
    let src: &str = text;
    let mut out: Vec<IdeaDraft> = Vec::new();
    let mut heading_block = u32::MAX;
    for block in doc.blocks() {
        let index = u32::try_from(block.index).unwrap_or(u32::MAX);
        match &block.kind {
            BlockKind::Heading { .. } => {
                heading_block = index;
                continue;
            }
            BlockKind::Paragraph | BlockKind::Quote | BlockKind::Callout { .. } => {}
            BlockKind::List { items, .. } => {
                let drafts = list_ideas(src, block.range.clone(), items, bom);
                push_drafts(&mut out, drafts, index, heading_block, true);
                continue;
            }
            _ => continue,
        }
        if block.is_id_line {
            continue;
        }
        if let BlockKind::Callout { kind, .. } = &block.kind
            && kind == "conflict"
        {
            continue;
        }
        let Some(slice) = block.slice(src) else {
            continue;
        };
        let body_start = if matches!(block.kind, BlockKind::Callout { .. }) {
            // The title line is not part of any idea; the body starts after it.
            slice.find('\n').map_or(slice.len(), |n| n + 1)
        } else {
            0
        };
        let Some(body) = slice.get(body_start..) else {
            continue;
        };
        if matches!(block.kind, BlockKind::Paragraph) && image_only(body) {
            continue;
        }
        if plain_text(body).trim().is_empty() {
            continue;
        }
        let groups = group_block(body);
        let drafts = groups
            .into_iter()
            .map(|(s, e)| IdeaDraft {
                block: index,
                bytes: (bom + block.range.start + body_start + s)
                    ..(bom + block.range.start + body_start + e),
                hash: 0,
                heading_block,
                list_item: false,
                occurrence: 0,
                text: String::new(),
            })
            .collect::<Vec<_>>();
        push_drafts(&mut out, drafts, index, heading_block, false);
    }
    out
}

fn push_drafts(
    out: &mut Vec<IdeaDraft>,
    mut drafts: Vec<IdeaDraft>,
    block: u32,
    heading_block: u32,
    list_item: bool,
) {
    for d in &mut drafts {
        d.block = block;
        d.heading_block = heading_block;
        d.list_item = list_item;
    }
    out.extend(drafts);
}

/// Hashes each draft's normalised plain text and numbers duplicates in reading order. Called
/// once per note by [`extract_ideas`] callers that need ids; `extract_ideas` itself leaves
/// `hash` at 0, so ingest finishes the drafts here.
pub fn finish_drafts(text: &str, drafts: &mut [IdeaDraft]) {
    let mut seen: HashMap<u64, u32> = HashMap::new();
    for d in drafts.iter_mut() {
        let plain = text
            .get(d.bytes.clone())
            .map_or_else(String::new, plain_text);
        d.text.clone_from(&plain);
        d.hash = text_hash(&plain);
        let occ = seen.get(&d.hash).copied().unwrap_or(0);
        d.occurrence = occ;
        seen.insert(d.hash, occ + 1);
    }
}

/// The hash of an idea's normalised plain text: whitespace runs collapsed to one space, ends
/// trimmed, then the note content hash. Markup-only edits keep it.
#[must_use]
pub fn text_hash(plain: &str) -> u64 {
    content_hash(&normalize_ws(plain))
}

/// Whitespace runs become one space; the ends are trimmed.
fn normalize_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for ch in s.chars() {
        if ch == '\u{feff}' {
            continue;
        }
        if ch.is_whitespace() {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(ch);
            space = false;
        }
    }
    out.trim_end().to_owned()
}

/// The draft ranges of one prose block: sentence groups over the block's source slice, so
/// offsets stay in source bytes even where the block holds `**bold**` or links.
fn group_block(body: &str) -> Vec<(usize, usize)> {
    fn reaches(cap: &(usize, usize, usize, usize)) -> bool {
        cap.2 >= GROUP_WORDS
            || cap.3 >= GROUP_CJK
            || (cap.2 >= GROUP_MIXED_WORDS && cap.3 >= GROUP_MIXED_CJK)
    }
    let mut groups: Vec<(usize, usize, usize, usize)> = Vec::new(); // start, end, words, cjk
    for r in sentence_ranges(body) {
        let slice = body.get(r.clone()).unwrap_or("");
        let words = slice.split_whitespace().count();
        let cjk = slice.chars().filter(|c| is_cjk(*c)).count();
        match groups.last_mut() {
            Some(g) if !reaches(g) => {
                g.1 = r.end;
                g.2 += words;
                g.3 += cjk;
            }
            _ => groups.push((r.start, r.end, words, cjk)),
        }
    }
    // A final group under the tail size merges into the group before it.
    if groups.len() > 1
        && let Some(last) = groups.last()
        && last.2 < TAIL_WORDS
        && last.3 < TAIL_CJK
    {
        let tail = groups.pop().unwrap_or((0, 0, 0, 0));
        if let Some(prev) = groups.last_mut() {
            prev.1 = tail.1;
        }
    }
    groups.into_iter().map(|g| (g.0, g.1)).collect()
}

/// Sentence ranges of a source slice: split after `. ! ? …` and `。！？` when what follows is
/// a space, a closing mark or the end. Sentence starts skip whitespace and quote markers.
fn sentence_ranges(s: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = trim_start(s, 0);
    let mut i = start;
    let bytes = s.as_bytes();
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap_or('\0');
        i += ch.len_utf8();
        if !matches!(ch, '.' | '!' | '?' | '…' | '。' | '！' | '？') {
            continue;
        }
        let mut end = i;
        while end < s.len() {
            let c = s[end..].chars().next().unwrap_or('\0');
            if matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '}') {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        let _ = bytes;
        if end >= s.len()
            || matches!(ch, '。' | '！' | '？')
            || s[end..].chars().next().is_some_and(char::is_whitespace)
        {
            if start < end {
                ranges.push(start..end);
            }
            start = trim_start(s, end);
            i = start;
        }
    }
    if start < s.len() && !s[start..].trim().trim_matches('>').trim().is_empty() {
        ranges.push(start..s.len());
    }
    ranges
}

fn trim_start(s: &str, mut i: usize) -> usize {
    while i < s.len() {
        let c = s[i..].chars().next().unwrap_or('\0');
        if c.is_whitespace() || c == '>' {
            i += c.len_utf8();
        } else {
            break;
        }
    }
    i
}

/// End offsets of sentences in plain text (closing marks included), by the same rule as
/// [`sentence_ranges`].
fn sentence_ends(s: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap_or('\0');
        i += ch.len_utf8();
        if !matches!(ch, '.' | '!' | '?' | '…' | '。' | '！' | '？') {
            continue;
        }
        let mut end = i;
        while end < s.len() {
            let c = s[end..].chars().next().unwrap_or('\0');
            if matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '}') {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        if end >= s.len()
            || matches!(ch, '。' | '！' | '？')
            || s[end..].chars().next().is_some_and(char::is_whitespace)
        {
            ends.push(end);
        }
    }
    ends
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{3040}'..='\u{30ff}'
        | '\u{31f0}'..='\u{31ff}'
        | '\u{ac00}'..='\u{d7af}'
        | '\u{1100}'..='\u{11ff}'
        | '\u{a960}'..='\u{a97f}'
        | '\u{d7b0}'..='\u{d7ff}')
}

/// The own range of list item `i` within its block: from the item's start to the start of the
/// next item at the same or shallower depth, capped where its first counting nested item
/// begins, so idea ranges never overlap.
fn own_range(
    items: &[delu_md::ListItem],
    block_end: usize,
    i: usize,
    counting: &[bool],
) -> Range<usize> {
    let item = &items[i];
    let mut end = block_end;
    for (j, other) in items.iter().enumerate().skip(i + 1) {
        if other.depth <= item.depth {
            end = other.range.start;
            break;
        }
        if counting[j] {
            end = other.range.start;
            break;
        }
    }
    item.range.start..end.max(item.range.start)
}

fn counts(item: &delu_md::ListItem) -> bool {
    let words = item.text.split_whitespace().count();
    let cjk = item.text.chars().filter(|c| is_cjk(*c)).count();
    words >= ITEM_WORDS || cjk >= ITEM_CJK
}

fn list_ideas(
    src: &str,
    block_range: Range<usize>,
    items: &[delu_md::ListItem],
    bom: usize,
) -> Vec<IdeaDraft> {
    if items.is_empty() {
        return Vec::new();
    }
    let counting: Vec<bool> = items.iter().map(counts).collect();
    let any_counting = counting.iter().any(|c| *c);
    if !any_counting {
        if src
            .get(block_range.clone())
            .is_some_and(|s| !plain_text(s).trim().is_empty())
        {
            return vec![IdeaDraft {
                block: 0,
                bytes: (bom + block_range.start)..(bom + block_range.end),
                hash: 0,
                heading_block: u32::MAX,
                list_item: true,
                occurrence: 0,
                text: String::new(),
            }];
        }
        return Vec::new();
    }
    let mut drafts: Vec<IdeaDraft> = Vec::new();
    let mut pending_start: Option<usize> = None;
    for (i, item) in items.iter().enumerate() {
        let own = own_range(items, block_range.end, i, &counting);
        if counting[i] {
            let start = pending_start.take().unwrap_or(item.range.start);
            drafts.push(IdeaDraft {
                block: 0,
                bytes: (bom + start)..(bom + own.end),
                hash: 0,
                heading_block: u32::MAX,
                list_item: true,
                occurrence: 0,
                text: String::new(),
            });
        } else if let Some(last) = drafts.last_mut() {
            // A short item merges into the previous idea; its range extends to include it.
            last.bytes = last.bytes.start..(bom + own.end);
        } else {
            pending_start.get_or_insert(item.range.start);
        }
    }
    drafts
}

/// True when a paragraph slice is nothing but an image (Markdown, wikilink embed or `<img>`),
/// so its alt text never becomes an idea.
fn image_only(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return true;
    }
    if t.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("<img")) {
        return true;
    }
    (t.starts_with("![") && t.ends_with(')')) || (t.starts_with("![[") && t.ends_with("]]"))
}

/// The plain text of a source slice: Markdown marks removed the way the excerpt path removes
/// them, never adding, swapping or reordering a word. Link text is kept, link targets are
/// not; emphasis and code marks go; list, quote and heading markers go.
#[must_use]
pub fn plain_text(slice: &str) -> String {
    let mut out = String::with_capacity(slice.len());
    for (n, line) in slice.lines().enumerate() {
        if n > 0 {
            out.push(' ');
        }
        let mut l = line;
        // Quote and heading markers at the line start, in either order.
        loop {
            let t = l.trim_start();
            if let Some(r) = t.strip_prefix('>') {
                l = r;
            } else if t.starts_with('#')
                && t.trim_start_matches('#').starts_with(char::is_whitespace)
            {
                l = t.trim_start_matches('#');
            } else {
                l = t;
                break;
            }
        }
        // List marker: `- `, `* `, `+ `, `1. `, with an optional task box.
        let t = l;
        let after_marker = strip_list_marker(t);
        out.push_str(&strip_inline(after_marker));
    }
    normalize_ws(&out)
}

fn strip_list_marker(s: &str) -> &str {
    let t = s.trim_start();
    for m in ["- ", "* ", "+ "] {
        if let Some(r) = t.strip_prefix(m) {
            return strip_task(r);
        }
    }
    let digits: usize = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0
        && let Some(r) = t
            .get(digits..)
            .and_then(|r| r.strip_prefix(". ").or_else(|| r.strip_prefix(") ")))
    {
        return strip_task(r);
    }
    s
}

fn strip_task(s: &str) -> &str {
    for m in ["[ ] ", "[x] ", "[X] "] {
        if let Some(r) = s.strip_prefix(m) {
            return r;
        }
    }
    s
}

/// Inline markup removal over one line slice, keeping only the writer's words.
fn strip_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '!' if chars.get(i + 1) == Some(&'[') => {
                // Image: keep the alt text, drop the target.
                if let Some((text, next)) = link_text(&chars, i + 1) {
                    out.push_str(&text);
                    i = next;
                    continue;
                }
                i += 1;
            }
            '[' => {
                if let Some((text, next)) = link_text(&chars, i) {
                    out.push_str(&text);
                    i = next;
                    continue;
                }
                out.push(c);
                i += 1;
            }
            '<' => {
                // HTML tag or autolink: keep an autolink's words, drop tags.
                if let Some(off) = chars[i + 1..].iter().position(|c| *c == '>') {
                    let inner: String = chars[i + 1..i + 1 + off].iter().collect();
                    if inner.contains("://") || inner.contains('@') {
                        out.push_str(inner.trim());
                    }
                    i = i + 1 + off + 1;
                } else {
                    out.push(c);
                    i += 1;
                }
            }
            '*' | '`' | '~' => {
                i += 1;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// `[text](target)` / `[[target|alias]]` / `![alt](target)` starting at the `[` at `start`:
/// returns the visible text and the index just past the link.
fn link_text(chars: &[char], start: usize) -> Option<(String, usize)> {
    // Wikilink [[...]]
    if chars.get(start + 1) == Some(&'[') {
        let mut j = start + 2;
        let mut inner = String::new();
        while j + 1 < chars.len() && !(chars[j] == ']' && chars[j + 1] == ']') {
            inner.push(chars[j]);
            j += 1;
        }
        if j + 1 >= chars.len() {
            return None;
        }
        let text = match inner.rsplit_once('|') {
            Some((_, alias)) => alias.trim().to_owned(),
            None => inner.split('#').next().unwrap_or("").trim().to_owned(),
        };
        return Some((text, j + 2));
    }
    // [text](target) or [text][ref]: keep text up to the matching ].
    let mut depth = 0usize;
    let mut text = String::new();
    let mut j = start;
    let mut closed = false;
    while j < chars.len() {
        match chars[j] {
            '[' => {
                depth += 1;
                if depth > 1 {
                    text.push('[');
                }
            }
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    closed = true;
                    break;
                }
                text.push(']');
            }
            c => text.push(c),
        }
        j += 1;
    }
    if !closed {
        return None;
    }
    let mut next = j + 1;
    if chars.get(next) == Some(&'(') {
        while next < chars.len() && chars[next] != ')' {
            next += 1;
        }
        if next < chars.len() {
            next += 1;
        }
    } else if chars.get(next) == Some(&'[') {
        while next < chars.len() && chars[next] != ']' {
            next += 1;
        }
        if next < chars.len() {
            next += 1;
        }
    }
    Some((text, next))
}

/// The label of the idea at `bytes` in `text`: derived only from that range, never stored,
/// dropped (not guessed) when the range no longer matches. The first sentence at or after 12
/// characters, else the first 80 characters; an ellipsis only when text was cut off.
#[must_use]
pub fn idea_label(text: &str, bytes: Range<usize>) -> Option<String> {
    let slice = text.get(bytes)?;
    let plain = plain_text(slice);
    if plain.trim().is_empty() {
        return None;
    }
    for end in sentence_ends(&plain) {
        if plain[..end].chars().count() >= LABEL_MIN_CHARS {
            let label = plain[..end].trim_end();
            let cut = !plain[end..].trim().is_empty();
            return Some(if cut {
                format!("{label}…")
            } else {
                label.to_owned()
            });
        }
    }
    let mut cut_at = plain.len();
    for (n, (idx, ch)) in plain.char_indices().enumerate() {
        if n == LABEL_MAX_CHARS {
            cut_at = idx;
            break;
        }
        let _ = ch;
    }
    let truncated = cut_at < plain.len();
    let label = plain[..cut_at].trim_end();
    Some(if truncated {
        format!("{label}…")
    } else {
        label.to_owned()
    })
}

/// Converts a byte range to `u32` offsets for storage; ideas in a note over `u32::MAX` bytes
/// are skipped by the caller.
#[must_use]
pub fn u32_range(range: &Range<usize>) -> Option<Range<u32>> {
    Some(u32::try_from(range.start).ok()?..u32::try_from(range.end).ok()?)
}

/// What matching old idea refs against a new extraction did, per old idea.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdeaMatchReport {
    /// Old ideas whose id a new draft kept (same text, or located by anchor).
    pub kept: usize,
    /// Old ideas that split across two new drafts; both children mint new ids.
    pub split: usize,
    /// Old ideas that merged into one new draft; the draft mints a new id.
    pub merged: usize,
    /// Old ideas not found (or only unsurely found); they leave the graph, log events stay.
    pub detached: usize,
}

/// Char range of a byte range in `text` (drafts are few and notes are small; the count is
/// linear per draft boundary).
fn char_range(text: &str, bytes: &Range<usize>) -> (usize, usize) {
    let start = text.get(..bytes.start).map_or(0, |s| s.chars().count());
    let len = text.get(bytes.clone()).map_or(0, |s| s.chars().count());
    (start, start + len)
}

/// Matches previous idea refs against new drafts of the same note (`docs/plans/
/// graph-idea-nodes.md` 3.2): same-hash pairing first, then anchor location for the rest.
/// Returns one durable id per draft, in draft order, plus the match report. Deterministic:
/// the same inputs always give the same ids, on every device.
#[must_use]
pub fn match_idea_ids(
    note: &crate::NoteKey,
    old: &[crate::IdeaRef],
    new_text: &str,
    drafts: &[IdeaDraft],
) -> (Vec<crate::IdeaId>, IdeaMatchReport) {
    use std::collections::HashMap;
    let mut report = IdeaMatchReport::default();
    let mut ids: Vec<Option<crate::IdeaId>> = vec![None; drafts.len()];
    // Step 2: same text hash pairs up, in reading order on both sides.
    let mut old_by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
    for (oi, r) in old.iter().enumerate() {
        old_by_hash.entry(r.hash).or_default().push(oi);
    }
    let mut paired_old = vec![false; old.len()];
    let mut taken: HashMap<u64, usize> = HashMap::new();
    for (di, d) in drafts.iter().enumerate() {
        let k = taken.get(&d.hash).copied().unwrap_or(0);
        taken.insert(d.hash, k + 1);
        if let Some(list) = old_by_hash.get(&d.hash)
            && let Some(&oi) = list.get(k)
        {
            ids[di] = Some(old[oi].id.clone());
            paired_old[oi] = true;
            report.kept += 1;
        }
    }
    // Steps 3-7: locate each unmatched old anchor in the new text.
    let draft_chars: Vec<(usize, usize)> = drafts
        .iter()
        .map(|d| char_range(new_text, &d.bytes))
        .collect();
    let mut located_in: HashMap<usize, Vec<usize>> = HashMap::new(); // draft -> old idxs
    for (oi, r) in old.iter().enumerate() {
        if paired_old[oi] {
            continue;
        }
        // Stricter than the annotation default: an idea kept by anchor must still be
        // recognisably the same point, not a lookalike paragraph (spec 3.2 step 3).
        let located = delu_annot::locate_with(new_text, &r.anchor, 0.85);
        let Some((ls, le)) = located.range() else {
            report.detached += 1;
            continue;
        };
        if matches!(located, delu_annot::Located::Uncertain { .. }) {
            report.detached += 1;
            continue;
        }
        // Split: the located range starts in one draft and ends in the next.
        let start_draft = draft_chars.iter().position(|&(s, e)| s <= ls && ls < e);
        let end_draft = if le > ls {
            draft_chars.iter().position(|&(s, e)| s < le && le <= e)
        } else {
            start_draft
        };
        match (start_draft, end_draft) {
            (Some(a), Some(b)) if a != b => {
                report.split += 1;
            }
            (Some(a), _) => {
                located_in.entry(a).or_default().push(oi);
            }
            _ => {
                report.detached += 1;
            }
        }
    }
    for (di, olds) in located_in {
        if ids[di].is_some() {
            // Merged into a draft that step 2 already paired: the paired id stays, these
            // old ideas retire as merged.
            report.merged += olds.len();
        } else if olds.len() == 1 {
            let oi = olds[0];
            ids[di] = Some(old[oi].id.clone());
            report.kept += 1;
        } else {
            report.merged += olds.len();
        }
    }
    // Everything still unassigned mints its id from its own text. A minted id must never
    // collide with an id a kept draft holds in this note: after an edit kept an id by
    // anchor, a pasted-back original text would derive exactly that id at occurrence 0
    // (review H1), so bump the occurrence until the id is free.
    let mut assigned: std::collections::HashSet<crate::IdeaId> =
        ids.iter().flatten().cloned().collect();
    let out = drafts
        .iter()
        .zip(ids)
        .map(|(d, id)| {
            id.unwrap_or_else(|| {
                let mut occurrence = d.occurrence;
                loop {
                    let minted = crate::IdeaId::derive(note, d.hash, occurrence);
                    if assigned.insert(minted.clone()) {
                        return minted;
                    }
                    occurrence += 1;
                }
            })
        })
        .collect();
    (out, report)
}

/// Builds the durable ref of one idea as the decision log stores it: the anchor's `exact` is
/// the first 200 chars of the range's plain text, `start`/`end` are char offsets in the note,
/// prefix/suffix are 32 chars of source context. The heading text is copied verbatim.
#[must_use]
pub fn idea_ref(
    note: &crate::NoteKey,
    id: crate::IdeaId,
    draft: &IdeaDraft,
    text: &str,
    heading: &str,
) -> crate::IdeaRef {
    let (start, end) = char_range(text, &draft.bytes);
    let plain = text
        .get(draft.bytes.clone())
        .map_or_else(String::new, plain_text);
    let exact: String = plain.chars().take(200).collect();
    let chars: Vec<char> = text.chars().collect();
    let collect =
        |a: usize, b: usize| -> String { chars.get(a..b).unwrap_or_default().iter().collect() };
    crate::IdeaRef {
        note: note.clone(),
        id,
        hash: draft.hash,
        anchor: delu_annot::Anchor {
            exact,
            prefix: collect(start.saturating_sub(32), start),
            suffix: collect(end, (end + 32).min(chars.len())),
            start,
            end,
            block_hash: None,
        },
        heading: heading.to_owned(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::words_grounded_in;

    fn ideas(text: &str) -> Vec<IdeaDraft> {
        let doc = delu_md::parse(text);
        let mut drafts = extract_ideas(text, &doc);
        finish_drafts(text, &mut drafts);
        drafts
    }

    fn plains(text: &str, drafts: &[IdeaDraft]) -> Vec<String> {
        drafts
            .iter()
            .map(|d| plain_text(text.get(d.bytes.clone()).unwrap_or("")))
            .collect()
    }

    fn assert_non_overlapping(drafts: &[IdeaDraft]) {
        for w in drafts.windows(2) {
            assert!(w[0].bytes.end <= w[1].bytes.start, "overlap: {w:?}");
        }
    }

    #[test]
    fn one_long_paragraph_splits_at_sentence_groups() {
        let sentence = "The fixed shape of the bill is the whole problem here today. ";
        let text = sentence.repeat(25);
        let drafts = ideas(&text);
        assert!(drafts.len() >= 3, "{}", drafts.len());
        assert_non_overlapping(&drafts);
        for p in plains(&text, &drafts) {
            assert!(p.split_whitespace().count() >= 40, "{p}");
        }
    }

    #[test]
    fn bullet_dump_one_idea_per_counting_item() {
        let mut text = String::from("# Dump\n\n");
        use std::fmt::Write as _;
        for i in 0..30 {
            let _ = writeln!(text, "- item number {i} has enough words here");
        }
        let drafts = ideas(&text);
        assert_eq!(drafts.len(), 30);
        assert!(drafts.iter().all(|d| d.list_item));
        assert_non_overlapping(&drafts);
    }

    #[test]
    fn code_heavy_only_prose_makes_ideas() {
        let text = "# Code\n\nFirst prose paragraph with several words in it.\n\n```rust\nfn main() { println!(\"hello world this is code\"); }\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nSecond prose paragraph also has enough words.\n";
        let drafts = ideas(text);
        assert_eq!(drafts.len(), 2);
        let ps = plains(text, &drafts);
        assert!(ps[0].starts_with("First prose"));
        assert!(ps[1].starts_with("Second prose"));
    }

    #[test]
    fn cjk_grouping_by_characters() {
        let sentence = "これはテストのための文章です。";
        let text = sentence.repeat(20);
        let drafts = ideas(&text);
        assert!(drafts.len() >= 2, "{}", drafts.len());
        assert_non_overlapping(&drafts);
    }

    #[test]
    fn heading_diary_ideas_remember_heading() {
        let text = "# Diary\n\n## Morning\n\nA morning paragraph with enough words to count as an idea.\n\n## Evening\n\nAn evening paragraph with enough words to count too.\n";
        let drafts = ideas(text);
        assert_eq!(drafts.len(), 2);
        assert_ne!(drafts[0].heading_block, drafts[1].heading_block);
        assert_ne!(drafts[0].heading_block, u32::MAX);
    }

    #[test]
    fn crlf_and_bom_ranges_stay_in_source() {
        let text = "\u{feff}# Title\r\n\r\nFirst paragraph has enough words to be an idea here.\r\n\r\nSecond paragraph also has enough words to count.\r\n";
        let drafts = ideas(text);
        assert_eq!(drafts.len(), 2);
        for d in &drafts {
            let slice = text.get(d.bytes.clone()).expect("range in source");
            assert!(!slice.starts_with('\u{feff}'));
        }
        assert!(plains(text, &drafts)[0].starts_with("First paragraph"));
    }

    #[test]
    fn bold_and_link_markup_across_a_split() {
        let text = "**Bold opening** sentence with [[Some Note]] inside it for the split test here. Another sentence follows with enough words to group separately now today. And a third sentence keeps the grouping honest here too. Fourth sentence closes the paragraph with words to spare.";
        let drafts = ideas(text);
        // One short block: one idea, range covering the markup verbatim.
        assert_eq!(drafts.len(), 1);
        let p = plains(text, &drafts)[0].clone();
        assert!(p.starts_with("Bold opening sentence"), "{p}");
        assert!(p.contains("Some Note"), "{p}");
    }

    #[test]
    fn duplicate_paragraphs_get_occurrences() {
        let text = "Same paragraph repeated with enough words to count.\n\nSame paragraph repeated with enough words to count.\n";
        let drafts = ideas(text);
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[0].hash, drafts[1].hash);
        assert_eq!((drafts[0].occurrence, drafts[1].occurrence), (0, 1));
    }

    #[test]
    fn callout_title_excluded_and_conflict_skipped() {
        let text = "> [!note] A title with several words in it\n> Body sentence with enough words to be an idea.\n\n> [!conflict] Property changed\n> ours version with enough words here\n>\n> **This device**\n>\n> alpha text\n>\n> **Other device**\n>\n> beta text\n";
        let drafts = ideas(text);
        assert_eq!(drafts.len(), 1, "{drafts:?}");
        let p = plains(text, &drafts)[0].clone();
        assert!(p.starts_with("Body sentence"), "{p}");
    }

    #[test]
    fn short_list_items_merge_head_middle_tail_and_all_short() {
        let head = "- tiny\n- a counting item with plenty of words\n- also tiny\n- second counting item with plenty of words\n";
        let drafts = ideas(head);
        assert_eq!(drafts.len(), 2, "{drafts:?}");
        assert_non_overlapping(&drafts);
        let p = plains(head, &drafts);
        assert!(p[0].contains("tiny"), "{p:?}");
        assert!(p[0].contains("also tiny"), "{p:?}");
        let tail = "- a counting item with plenty of words\n- tiny\n";
        assert_eq!(ideas(tail).len(), 1);
        let all_short = "- one\n- two\n- three\n";
        let drafts = ideas(all_short);
        assert_eq!(drafts.len(), 1);
        assert!(plains(all_short, &drafts)[0].contains("one"));
    }

    #[test]
    fn nested_list_ranges_do_not_overlap() {
        let text = "- parent item with enough words to count\n  - nested child with enough words too\n- second parent item with enough words here\n";
        let drafts = ideas(text);
        assert!(drafts.len() >= 2, "{drafts:?}");
        assert_non_overlapping(&drafts);
    }

    #[test]
    fn label_is_grounded_slice_of_the_range() {
        let text = "The bill arrives monthly, and it arrives whether the car moved or not. That fixed shape is the problem.";
        let drafts = ideas(text);
        let d = &drafts[0];
        let label = idea_label(text, d.bytes.clone()).expect("label");
        let slice = text.get(d.bytes.clone()).unwrap_or("");
        assert!(words_grounded_in(&label, slice), "label {label}");
        assert!(label.starts_with("The bill arrives monthly"));
    }

    #[test]
    fn label_cut_at_eighty_chars_when_no_sentence_end() {
        let text = "word ".repeat(40);
        let label = idea_label(&text, 0..text.len()).expect("label");
        assert!(label.ends_with('…'));
        assert!(label.chars().count() <= 81);
    }

    #[test]
    fn range_overflow_is_skipped_by_u32_range() {
        assert_eq!(u32_range(&(0..10)), Some(0..10));
        assert_eq!(
            u32_range(&((u32::MAX as usize + 1)..(u32::MAX as usize + 2))),
            None
        );
    }

    #[test]
    fn empty_and_table_only_notes_make_no_ideas() {
        assert_eq!(ideas("").len(), 0);
        assert_eq!(ideas("![alt](pic.png)\n").len(), 0);
        assert_eq!(ideas("| a | b |\n|---|---|\n| 1 | 2 |\n").len(), 0);
    }

    fn key() -> crate::NoteKey {
        crate::NoteKey::new("Essays/Parking.md").expect("key")
    }

    fn refs_of(text: &str) -> Vec<crate::IdeaRef> {
        let drafts = ideas(text);
        drafts
            .iter()
            .map(|d| {
                let id = crate::IdeaId::derive(&key(), d.hash, d.occurrence);
                idea_ref(&key(), id, d, text, "")
            })
            .collect()
    }

    #[test]
    fn unchanged_note_keeps_ids() {
        let text = "First idea paragraph has enough words to count here now.\n\nSecond idea paragraph also has enough words to count.\n";
        let old = refs_of(text);
        let drafts = ideas(text);
        let (ids, report) = match_idea_ids(&key(), &old, text, &drafts);
        assert_eq!(report.kept, 2);
        assert_eq!(ids[0], old[0].id);
        assert_eq!(ids[1], old[1].id);
    }

    #[test]
    fn insert_above_shifts_ranges_and_keeps_ids() {
        let old_text = "First idea paragraph has enough words to count here now.\n\nSecond idea paragraph also has enough words to count.\n";
        let old = refs_of(old_text);
        let new_text =
            format!("Inserted opening paragraph with enough words to count too.\n\n{old_text}");
        let drafts = ideas(&new_text);
        let (ids, report) = match_idea_ids(&key(), &old, &new_text, &drafts);
        assert_eq!(report.kept, 2);
        assert_eq!(ids[1], old[0].id);
        assert_eq!(ids[2], old[1].id);
        assert_ne!(ids[0], old[0].id);
    }

    #[test]
    fn word_edit_inside_idea_keeps_id_by_anchor() {
        let old_text =
            "The bill arrives monthly and it arrives whether the car moved or not at all.\n";
        let old = refs_of(old_text);
        let new_text =
            "The bill arrives monthly and it arrives whether the car travelled or not at all.\n";
        let drafts = ideas(new_text);
        assert_eq!(drafts.len(), 1);
        let (ids, report) = match_idea_ids(&key(), &old, new_text, &drafts);
        assert_eq!(report.kept, 1, "{report:?}");
        assert_eq!(ids[0], old[0].id);
    }

    #[test]
    fn tie_is_uncertain_not_guessed() {
        let old_text =
            "Alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima.\n";
        let old = refs_of(old_text);
        let copy = "Alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima!\n";
        // The old paragraph, edited one word, now appears twice identically: no safe guess
        // beyond hash pairing (hashes differ after the ! edit? plain keeps !, so hashes
        // differ from old and step 2 cannot pair; anchor candidates tie).
        let new_text = format!("{copy}\n{copy}");
        let drafts = ideas(&new_text);
        let (_ids, report) = match_idea_ids(&key(), &old, &new_text, &drafts);
        assert_eq!(report.kept, 0, "{report:?}");
        assert_eq!(report.detached, 1, "{report:?}");
    }

    #[test]
    fn split_mints_two_new_ids_and_retires_parent() {
        // Hand-built drafts: the old idea's text now spans two drafts.
        let new_text = "Sentence one is here now. Sentence two follows right after it.\n";
        let old = vec![crate::IdeaRef {
            note: key(),
            id: crate::IdeaId::derive(&key(), 111, 0),
            hash: 111,
            anchor: delu_annot::Anchor::from_range(new_text, 0, 55),
            heading: String::new(),
        }];
        let mid = new_text.find("Sentence two").unwrap_or(0);
        let mut drafts = vec![
            IdeaDraft {
                block: 0,
                bytes: 0..mid,
                hash: 222,
                heading_block: u32::MAX,
                list_item: false,
                occurrence: 0,
                text: String::new(),
            },
            IdeaDraft {
                block: 0,
                bytes: mid..new_text.len(),
                hash: 333,
                heading_block: u32::MAX,
                list_item: false,
                occurrence: 0,
                text: String::new(),
            },
        ];
        finish_drafts(new_text, &mut drafts);
        let (ids, report) = match_idea_ids(&key(), &old, new_text, &drafts);
        assert_eq!(report.split, 1, "{report:?}");
        assert_ne!(ids[0], old[0].id);
        assert_ne!(ids[1], old[0].id);
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn merge_retires_both_parents() {
        let old_text = "First paragraph has enough words to count as one idea here.\n\nSecond paragraph also has enough words to count here.\n";
        let old = refs_of(old_text);
        let new_text = "First paragraph has enough words to count as one idea here. Second paragraph also has enough words to count here.\n";
        let drafts = ideas(new_text);
        assert_eq!(drafts.len(), 1);
        let (ids, report) = match_idea_ids(&key(), &old, new_text, &drafts);
        assert_eq!(report.merged, 2, "{report:?}");
        assert_ne!(ids[0], old[0].id);
        assert_ne!(ids[0], old[1].id);
    }

    #[test]
    fn deleted_text_detaches() {
        let old_text = "First idea paragraph has enough words to count here now.\n\nSecond idea paragraph also has enough words to count.\n";
        let old = refs_of(old_text);
        let new_text = "First idea paragraph has enough words to count here now.\n";
        let drafts = ideas(new_text);
        let (_ids, report) = match_idea_ids(&key(), &old, new_text, &drafts);
        assert_eq!(report.detached, 1, "{report:?}");
        assert_eq!(report.kept, 1);
    }

    #[test]
    fn matching_is_deterministic() {
        let old_text = "First idea paragraph has enough words to count here now.\n\nSecond idea paragraph also has enough words to count.\n";
        let old = refs_of(old_text);
        let new_text = "Inserted opening paragraph with enough words to count too.\n\nFirst idea paragraph has enough words to count here now. Extra tail sentence follows.\n";
        let drafts = ideas(new_text);
        let a = match_idea_ids(&key(), &old, new_text, &drafts);
        let b = match_idea_ids(&key(), &old, new_text, &drafts);
        assert_eq!(a, b);
    }

    #[test]
    fn duplicate_occurrence_stability() {
        let p = "Same paragraph repeated with enough words to count.\n";
        let old_text = format!("{p}\n{p}");
        let old = refs_of(&old_text);
        let new_text = format!("{p}\n{p}\n{p}");
        let drafts = ideas(&new_text);
        let (ids, _report) = match_idea_ids(&key(), &old, &new_text, &drafts);
        assert_eq!(ids[0], old[0].id);
        assert_eq!(ids[1], old[1].id);
        assert_ne!(ids[2], old[0].id);
    }

    /// Review H1 probe: paragraph P edited (id kept by anchor, hash changes), then the
    /// original P pasted back. The pasted draft would derive the kept id at occurrence
    /// 0; minting must bump instead of colliding, or `add_idea` drops a node.
    #[test]
    fn minted_id_never_collides_with_a_kept_id() {
        let original =
            "The bill arrives monthly and it arrives whether the car moved or not at all.\n";
        let old = refs_of(original);
        let edited =
            "The bill arrives monthly and it arrives whether the car travelled or not at all.\n";
        // First match: the edit keeps the id by anchor (hash now the edited text's).
        let drafts1 = ideas(edited);
        let (ids1, _) = match_idea_ids(&key(), &old, edited, &drafts1);
        assert_eq!(ids1[0], old[0].id);
        let refs1 = vec![idea_ref(&key(), ids1[0].clone(), &drafts1[0], edited, "")];
        // Then the original is pasted back below the edited paragraph.
        let new_text = format!("{edited}\n{original}");
        let drafts = ideas(&new_text);
        assert_eq!(drafts.len(), 2);
        let (ids, _report) = match_idea_ids(&key(), &refs1, &new_text, &drafts);
        assert_eq!(ids[0], old[0].id, "edited draft keeps the id");
        assert_ne!(ids[1], ids[0], "pasted draft must not steal the kept id");
        let distinct: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(distinct.len(), 2);
    }
}
