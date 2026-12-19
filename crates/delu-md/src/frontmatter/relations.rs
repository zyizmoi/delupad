//! Relation keys in the frontmatter: read `"[[Note]]"` lists, add or remove one link by splice.
//!
//! A confirmed relation is written as the user's own edit: the key is the relation type in
//! `snake_case` (`supports`, `expands_on`, `pulls_against`), the value a YAML list of
//! `"[[Note]]"` wikilinks, the shape Obsidian shows as linked properties. These functions
//! touch only that key and return a [`FrontmatterEdit`]: one contiguous splice that can be applied,
//! inverted and undone, so every other byte of the note stays exactly as it was.

use super::{ByteOffset, KeyLine, NoteLayout, find_key, locate, trim_eol};
use crate::MdError;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::ops::Range;

/// One contiguous splice of a note's text: `range` (in the old text) held `removed`
/// and now holds `inserted`.
///
/// ```
/// use delu_md::{frontmatter_link_add, frontmatter_get_list};
///
/// let src = "---\ntitle: Parking\n---\nBody\n";
/// let edit = frontmatter_link_add(src, "supports", "Shoup")?.expect("a new link");
/// let after = edit.apply(src)?;
/// assert_eq!(frontmatter_get_list(&after, "supports"), Some(vec!["[[Shoup]]".to_string()]));
/// assert_eq!(edit.undo(&after)?, src, "undo restores every byte");
/// # Ok::<(), delu_md::MdError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontmatterEdit {
    /// Byte range in the text the edit was made against.
    pub range: Range<usize>,
    /// The text that was at `range`.
    pub removed: String,
    /// The text that replaces it.
    pub inserted: String,
}

impl FrontmatterEdit {
    fn insertion(at: usize, text: String) -> Self {
        Self {
            range: at..at,
            removed: String::new(),
            inserted: text,
        }
    }

    /// Applies the edit to `src`, the text it was made against.
    ///
    /// # Errors
    /// [`MdError::EditMismatch`] if `src` no longer holds the removed text at the range.
    pub fn apply(&self, src: &str) -> Result<String, MdError> {
        if src.get(self.range.clone()) != Some(self.removed.as_str()) {
            return Err(MdError::EditMismatch);
        }
        let head = src.get(..self.range.start).ok_or(MdError::EditMismatch)?;
        let tail = src.get(self.range.end..).ok_or(MdError::EditMismatch)?;
        Ok(format!("{head}{}{tail}", self.inserted))
    }

    /// The edit that reverses this one, made against the text this edit produced.
    #[must_use]
    pub fn inverse(&self) -> Self {
        Self {
            range: self.range.start..self.range.start + self.inserted.len(),
            removed: self.inserted.clone(),
            inserted: self.removed.clone(),
        }
    }

    /// Undoes this edit on `after`, the text it produced (possibly edited elsewhere since).
    ///
    /// The splice is reversed in place when the text there is unchanged. If the note moved on, the
    /// inserted text is looked for inside the frontmatter and reversed when it occurs exactly once.
    ///
    /// # Errors
    /// [`MdError::EditMismatch`] if the inserted text cannot be found exactly once.
    pub fn undo(&self, after: &str) -> Result<String, MdError> {
        let inv = self.inverse();
        if let Ok(text) = inv.apply(after) {
            return Ok(text);
        }
        if self.inserted.is_empty() {
            return Err(MdError::EditMismatch);
        }
        let layout = locate(after);
        let fm = layout.front_matter_text().ok_or(MdError::EditMismatch)?;
        let base = layout
            .front_matter
            .as_ref()
            .map_or(0, |f| f.range.0.start.0);
        let mut found = fm.match_indices(self.inserted.as_str());
        match (found.next(), found.next()) {
            (Some((at, _)), None) => Self {
                range: base + at..base + at + self.inserted.len(),
                removed: self.inserted.clone(),
                inserted: self.removed.clone(),
            }
            .apply(after),
            _ => Err(MdError::EditMismatch),
        }
    }
}

fn check_key(key: &str) -> Result<(), MdError> {
    let ok = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(MdError::InvalidFrontmatterKey(key.to_owned()))
    }
}

fn check_target(target: &str) -> Result<(), MdError> {
    let bad = target.is_empty()
        || target.trim() != target
        || target
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\\' | '[' | ']' | '|' | '#' | '^'));
    if bad {
        Err(MdError::InvalidLinkTarget(target.to_owned()))
    } else {
        Ok(())
    }
}

/// Text of one line without a trailing `#` comment (quotes respected).
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev_blank = true;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                } else if c == '#' && prev_blank {
                    return line.get(..i).unwrap_or(line);
                }
            }
        }
        prev_blank = c == ' ' || c == '\t';
    }
    line
}

/// Link targets of every `[[…]]` in `text`, comments skipped.
fn scan_links(text: &str, out: &mut Vec<String>) {
    for line in text.lines() {
        let mut rest = strip_comment(line);
        while let Some(open) = rest.find("[[") {
            let after = rest.get(open + 2..).unwrap_or("");
            let Some(close) = after.find("]]") else { break };
            let inner = after.get(..close).unwrap_or("");
            if !inner.contains('[') {
                let end = inner.find(['|', '#', '^']).unwrap_or(inner.len());
                let target = inner.get(..end).unwrap_or("").trim();
                if !target.is_empty() {
                    out.push(target.to_owned());
                }
            }
            rest = after.get(close + 2..).unwrap_or("");
        }
    }
}

/// Where the inside of every `[[…]]` of the front matter of `src` is, as byte ranges of `src` (the
/// target, heading, block id and alias, without the brackets), in source order. Comments are skipped,
/// as in [`frontmatter_links`]; a note without front matter has none. It is how a rename finds the
/// links to rewrite there, and nothing else of the block is touched.
///
/// ```
/// let src = "---\nrelated: \"[[Plan#Goals|goals]]\" # [[Old]]\n---\nSee [[Plan]].\n";
/// let spans = delu_md::frontmatter_link_spans(src);
/// assert_eq!(spans.len(), 1);
/// assert_eq!(&src[spans[0].clone()], "Plan#Goals|goals");
/// ```
#[must_use]
pub fn frontmatter_link_spans(src: &str) -> Vec<Range<usize>> {
    let layout = locate(src);
    let Some(front) = layout.front_matter.as_ref() else {
        return Vec::new();
    };
    let (start, end) = (front.range.0.start.0, front.range.0.end.0);
    let Some(block) = src.get(start..end) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut at = start;
    for line in block.split_inclusive('\n') {
        let mut rest = strip_comment(line);
        let mut base = at;
        while let Some(open) = rest.find("[[") {
            let after = rest.get(open + 2..).unwrap_or("");
            let Some(close) = after.find("]]") else { break };
            let inner = after.get(..close).unwrap_or("");
            if !inner.contains('[') && !inner.trim().is_empty() {
                let from = base + open + 2;
                out.push(from..from + close);
            }
            let used = open + 2 + close + 2;
            base += used;
            rest = rest.get(used..).unwrap_or("");
        }
        at += line.len();
    }
    out
}

/// The whole inside of every `[[…]]` in `text` (target, heading, block id and alias), comments
/// skipped, so a rewrite can keep each link exactly as it was written.
fn scan_link_inners(text: &str, out: &mut Vec<String>) {
    for line in text.lines() {
        let mut rest = strip_comment(line);
        while let Some(open) = rest.find("[[") {
            let after = rest.get(open + 2..).unwrap_or("");
            let Some(close) = after.find("]]") else { break };
            let inner = after.get(..close).unwrap_or("");
            if !inner.contains('[') && !inner.trim().is_empty() {
                out.push(inner.trim().to_owned());
            }
            rest = after.get(close + 2..).unwrap_or("");
        }
    }
}

fn key_text<'a>(src: &'a str, k: &KeyLine) -> &'a str {
    src.get(k.value.start..k.cont_end).unwrap_or("")
}

/// The wikilink targets listed under `key` in the frontmatter, in order, without
/// aliases, headings or block ids. Quoted, bare, flow, block and single-value forms are all read.
///
/// ```
/// use delu_md::frontmatter_links;
///
/// let src = "---\nsupports:\n  - \"[[Shoup]]\"\n  - \"[[Parking|parking essay]]\"\npulls_against: [[Flat hunt]]\n---\n";
/// assert_eq!(frontmatter_links(src, "supports"), ["Shoup", "Parking"]);
/// assert_eq!(frontmatter_links(src, "pulls_against"), ["Flat hunt"]);
/// assert!(frontmatter_links(src, "missing").is_empty());
/// ```
#[must_use]
pub fn frontmatter_links(src: &str, key: &str) -> Vec<String> {
    let layout = locate(src);
    let mut out = Vec::new();
    if let Some(k) = find_key(src, &layout, key) {
        scan_links(key_text(src, &k), &mut out);
    }
    let mut seen = Vec::new();
    out.retain(|t| {
        let fresh = !seen.contains(t);
        if fresh {
            seen.push(t.clone());
        }
        fresh
    });
    out
}

fn is_item(line: &str) -> bool {
    let t = trim_eol(line).trim_start();
    t == "-" || t.starts_with("- ") || t.starts_with("-\t")
}

fn is_blank_or_comment(line: &str) -> bool {
    let t = trim_eol(line).trim();
    t.is_empty() || t.starts_with('#')
}

fn unsupported(key: &str) -> MdError {
    MdError::UnsupportedFrontmatterValue(key.to_owned())
}

/// Index just past the `]` closing the flow list that opens at `text[0]`, quotes respected.
fn flow_close(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut quote: Option<char> = None;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match quote {
            Some(q) if c == '\\' && q == '"' => {
                chars.next();
            }
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '[' => depth += 1,
                ']' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            },
        }
    }
    None
}

/// Adds `[[target]]` to the list under `key`, creating the key (and the frontmatter) when absent.
///
/// The new item is written as `"[[target]]"` on its own line, the way Obsidian writes a list
/// property. An existing block list gets one more line, a flow list gets one more item, and a
/// single value is turned into a list; comments and every other key stay as they are.
/// Returns `Ok(None)` when the link is already listed.
///
/// # Errors
/// [`MdError::InvalidFrontmatterKey`] or [`MdError::InvalidLinkTarget`] for a key or target that
/// cannot be written safely; [`MdError::UnsupportedFrontmatterValue`] when the key holds a block
/// scalar, a mapping or a flow list with comments in it, which are left alone.
pub fn frontmatter_link_add(
    src: &str,
    key: &str,
    target: &str,
) -> Result<Option<FrontmatterEdit>, MdError> {
    let layout = locate(src);
    add_inner(src, &layout, key, target)
}

fn add_inner(
    src: &str,
    layout: &NoteLayout<'_>,
    key: &str,
    target: &str,
) -> Result<Option<FrontmatterEdit>, MdError> {
    check_key(key)?;
    check_target(target)?;
    let item = format!("\"[[{target}]]\"");
    if layout.front_matter.is_none() {
        let eol = layout.neighbour_eol(ByteOffset(layout.bom_len));
        let text = format!(
            "---{eol}{key}:{eol}  - {item}{eol}---{eol}",
            eol = eol.as_str()
        );
        return Ok(Some(FrontmatterEdit::insertion(layout.bom_len, text)));
    }
    let Some(k) = find_key(src, layout, key) else {
        let eol = layout.neighbour_eol(ByteOffset(layout.close_start()));
        let text = format!("{key}:{eol}  - {item}{eol}", eol = eol.as_str());
        return Ok(Some(FrontmatterEdit::insertion(layout.close_start(), text)));
    };
    let mut existing = Vec::new();
    scan_links(key_text(src, &k), &mut existing);
    if existing.iter().any(|t| t == target) {
        return Ok(None);
    }
    let raw = src.get(k.value.clone()).unwrap_or("");
    if raw.is_empty() {
        block_append(src, &k, key, &item, layout).map(Some)
    } else if raw.starts_with("[[") {
        let mut whole = Vec::new();
        scan_link_inners(key_text(src, &k), &mut whole);
        Ok(Some(relist(src, &k, &whole, &item, layout)))
    } else if raw.starts_with('[') {
        flow_append(src, &k, key, &item).map(Some)
    } else if raw.starts_with(['|', '>', '{', '&', '*', '!']) {
        Err(unsupported(key))
    } else {
        Ok(Some(scalar_to_list(src, &k, raw, &item, layout)))
    }
}

fn block_append(
    src: &str,
    k: &KeyLine,
    key: &str,
    item: &str,
    layout: &NoteLayout<'_>,
) -> Result<FrontmatterEdit, MdError> {
    let mut pos = k.next_line;
    let mut last: Option<(usize, String)> = None;
    for line in src
        .get(k.next_line..k.cont_end)
        .unwrap_or("")
        .split_inclusive('\n')
    {
        pos += line.len();
        if is_item(line) {
            let indent: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            last = Some((pos, indent));
        } else if !is_blank_or_comment(line) {
            return Err(unsupported(key));
        }
    }
    let (at, indent) = last.unwrap_or_else(|| (k.next_line, "  ".to_owned()));
    let eol = layout.neighbour_eol(ByteOffset(at));
    let mut text = String::new();
    if at > 0 && src.get(at - 1..at) != Some("\n") {
        text.push_str(eol.as_str());
    }
    let _ = write!(text, "{indent}- {item}{}", eol.as_str());
    Ok(FrontmatterEdit::insertion(at, text))
}

fn flow_append(src: &str, k: &KeyLine, key: &str, item: &str) -> Result<FrontmatterEdit, MdError> {
    let region = key_text(src, k);
    let close = flow_close(region).ok_or_else(|| unsupported(key))?;
    let inner = region.get(1..close).unwrap_or("");
    if inner.lines().any(|l| strip_comment(l).len() != l.len()) {
        return Err(unsupported(key));
    }
    let before = region.get(..close).unwrap_or("").trim_end();
    let at = k.value.start + before.len();
    let text = if before.ends_with('[') {
        item.to_owned()
    } else if before.ends_with(',') {
        format!(" {item}")
    } else {
        format!(", {item}")
    };
    Ok(FrontmatterEdit::insertion(at, text))
}

/// Replaces a value that is not a list by a block list of its links plus the new one. `links`
/// are the whole insides of the existing links, so headings, block ids and aliases survive.
fn relist(
    src: &str,
    k: &KeyLine,
    links: &[String],
    item: &str,
    layout: &NoteLayout<'_>,
) -> FrontmatterEdit {
    let eol = layout.neighbour_eol(ByteOffset(k.next_line)).as_str();
    let end = k.cont_end;
    let line_end = src
        .get(k.line_start..k.next_line)
        .map_or(0, |l| trim_eol(l).len())
        + k.line_start;
    let comment = src.get(k.value.end..line_end).unwrap_or("");
    let mut text = String::from(comment);
    text.push_str(eol);
    for t in links {
        // Inside a double-quoted YAML scalar, a backslash and a double quote must be escaped.
        let t = t.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = write!(text, "  - \"[[{t}]]\"{eol}");
    }
    let _ = write!(text, "  - {item}{eol}");
    FrontmatterEdit {
        range: k.value.start..end,
        removed: src.get(k.value.start..end).unwrap_or("").to_owned(),
        inserted: text,
    }
}

fn scalar_to_list(
    src: &str,
    k: &KeyLine,
    raw: &str,
    item: &str,
    layout: &NoteLayout<'_>,
) -> FrontmatterEdit {
    let eol = layout.neighbour_eol(ByteOffset(k.next_line)).as_str();
    let line_end = src
        .get(k.line_start..k.next_line)
        .map_or(0, |l| trim_eol(l).len())
        + k.line_start;
    let comment = src.get(k.value.end..line_end).unwrap_or("");
    let end = k.cont_end;
    let text = format!("{comment}{eol}  - {raw}{eol}  - {item}{eol}");
    FrontmatterEdit {
        range: k.value.start..end,
        removed: src.get(k.value.start..end).unwrap_or("").to_owned(),
        inserted: text,
    }
}

/// Removes `[[target]]` from the list under `key`, dropping the key too when it was the only item.
///
/// This is the inverse of [`frontmatter_link_add`] for a key that was created or extended by it.
/// Returns `Ok(None)` when the link is not listed.
///
/// # Errors
/// [`MdError::InvalidFrontmatterKey`] or [`MdError::InvalidLinkTarget`] for a bad key or
/// target; [`MdError::UnsupportedFrontmatterValue`] when the link shares a value with other text.
///
/// ```
/// use delu_md::{frontmatter_link_add, frontmatter_link_remove};
///
/// let src = "---\nsupports:\n  - \"[[A]]\"\n---\n";
/// let after = frontmatter_link_add(src, "supports", "B")?.expect("added").apply(src)?;
/// let back = frontmatter_link_remove(&after, "supports", "B")?.expect("removed").apply(&after)?;
/// assert_eq!(back, src);
/// # Ok::<(), delu_md::MdError>(())
/// ```
pub fn frontmatter_link_remove(
    src: &str,
    key: &str,
    target: &str,
) -> Result<Option<FrontmatterEdit>, MdError> {
    let layout = locate(src);
    remove_inner(src, &layout, key, target)
}

fn remove_inner(
    src: &str,
    layout: &NoteLayout<'_>,
    key: &str,
    target: &str,
) -> Result<Option<FrontmatterEdit>, MdError> {
    check_key(key)?;
    check_target(target)?;
    if layout.front_matter.is_none() {
        return Ok(None);
    }
    let Some(k) = find_key(src, layout, key) else {
        return Ok(None);
    };
    let mut existing = Vec::new();
    scan_links(key_text(src, &k), &mut existing);
    if !existing.iter().any(|t| t == target) {
        return Ok(None);
    }
    let raw = src.get(k.value.clone()).unwrap_or("");
    if raw.is_empty() {
        block_remove(src, &k, key, target).map(Some)
    } else if raw.starts_with('[') && !raw.starts_with("[[") {
        flow_remove(src, &k, key, target).map(Some)
    } else if existing.len() == 1 && !raw.starts_with(['|', '>', '{', '&', '*', '!']) {
        Ok(Some(drop_key(src, &k)))
    } else {
        Err(unsupported(key))
    }
}

fn drop_key(src: &str, k: &KeyLine) -> FrontmatterEdit {
    FrontmatterEdit {
        range: k.line_start..k.cont_end,
        removed: src.get(k.line_start..k.cont_end).unwrap_or("").to_owned(),
        inserted: String::new(),
    }
}

fn block_remove(
    src: &str,
    k: &KeyLine,
    key: &str,
    target: &str,
) -> Result<FrontmatterEdit, MdError> {
    let mut pos = k.next_line;
    let mut items = 0_usize;
    let mut hit: Option<Range<usize>> = None;
    for line in src
        .get(k.next_line..k.cont_end)
        .unwrap_or("")
        .split_inclusive('\n')
    {
        let range = pos..pos + line.len();
        pos += line.len();
        if is_item(line) {
            items += 1;
            let mut links = Vec::new();
            scan_links(line, &mut links);
            if hit.is_none() && links.iter().any(|t| t == target) {
                if links.len() != 1 {
                    return Err(unsupported(key));
                }
                hit = Some(range);
            }
        } else if !is_blank_or_comment(line) {
            return Err(unsupported(key));
        }
    }
    let range = hit.ok_or_else(|| unsupported(key))?;
    let line_end = src
        .get(k.line_start..k.next_line)
        .map_or(0, |l| trim_eol(l).len())
        + k.line_start;
    let bare_key_line = src
        .get(k.value.end..line_end)
        .is_some_and(|c| c.trim().is_empty());
    if items == 1 && bare_key_line {
        return Ok(drop_key(src, k));
    }
    Ok(FrontmatterEdit {
        removed: src.get(range.clone()).unwrap_or("").to_owned(),
        range,
        inserted: String::new(),
    })
}

fn flow_remove(
    src: &str,
    k: &KeyLine,
    key: &str,
    target: &str,
) -> Result<FrontmatterEdit, MdError> {
    let region = key_text(src, k);
    let needle = format!("[[{target}]]");
    let mut start = region.find(&needle).ok_or_else(|| unsupported(key))?;
    let mut end = start + needle.len();
    for q in ['"', '\''] {
        if region.get(..start).is_some_and(|h| h.ends_with(q))
            && region.get(end..).is_some_and(|t| t.starts_with(q))
        {
            start -= 1;
            end += 1;
            break;
        }
    }
    let after = region.get(end..).unwrap_or("");
    let trimmed = after.trim_start();
    if trimmed.starts_with(',') {
        let skipped = after.len() - trimmed.len() + 1;
        let tail = after.get(skipped..).unwrap_or("");
        let gap = tail.len() - tail.trim_start_matches([' ', '\t']).len();
        end += skipped + gap;
    } else {
        let head = region.get(..start).unwrap_or("");
        let kept = head.trim_end();
        if kept.ends_with(',') {
            start = kept.len() - 1;
        }
    }
    let range = k.value.start + start..k.value.start + end;
    Ok(FrontmatterEdit {
        removed: src.get(range.clone()).unwrap_or("").to_owned(),
        range,
        inserted: String::new(),
    })
}

/// A relation type that Confirm can write into a note's frontmatter. The key is the type in
/// `snake_case`. These four are the only keys Delu ever writes.
///
/// ```
/// use delu_md::RelationKey;
/// assert_eq!(RelationKey::ExpandsOn.as_key(), "expands_on");
/// assert_eq!(RelationKey::parse("pulls_against"), Some(RelationKey::PullsAgainst));
/// assert_eq!(RelationKey::parse("contradicts"), None, "legacy keys are read, never written");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RelationKey {
    /// `supports`
    Supports,
    /// `expands_on`
    ExpandsOn,
    /// `pulls_against`
    PullsAgainst,
    /// `same_question`
    SameQuestion,
}

impl RelationKey {
    /// All four, in display order.
    pub const ALL: [RelationKey; 4] = [
        Self::Supports,
        Self::ExpandsOn,
        Self::PullsAgainst,
        Self::SameQuestion,
    ];

    /// The frontmatter key: the type in `snake_case`.
    #[must_use]
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Supports => "supports",
            Self::ExpandsOn => "expands_on",
            Self::PullsAgainst => "pulls_against",
            Self::SameQuestion => "same_question",
        }
    }

    /// Parses one of the four written keys.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_key() == key)
    }
}

/// A splice of a note's text; see [`FrontmatterEdit`].
pub type Splice = FrontmatterEdit;

/// Adds `target` (a note name, as written inside `[[…]]`) under the relation's key. Pure: no I/O.
/// `Ok(None)` means it is already listed. See [`frontmatter_link_add`] for the cases.
///
/// # Errors
/// As [`frontmatter_link_add`].
pub fn add_relation(src: &str, key: RelationKey, target: &str) -> Result<Option<Splice>, MdError> {
    frontmatter_link_add(src, key.as_key(), target)
}

/// Removes `target` from the relation's key. The inverse of [`add_relation`] when the text
/// has changed elsewhere since.
///
/// # Errors
/// As [`frontmatter_link_remove`].
pub fn remove_relation(
    src: &str,
    key: RelationKey,
    target: &str,
) -> Result<Option<Splice>, MdError> {
    frontmatter_link_remove(src, key.as_key(), target)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::{frontmatter_get, frontmatter_get_list};

    fn add(src: &str, key: &str, target: &str) -> String {
        frontmatter_link_add(src, key, target)
            .unwrap()
            .map_or_else(|| src.to_owned(), |e| e.apply(src).unwrap())
    }

    fn spans(src: &str) -> Vec<&str> {
        frontmatter_link_spans(src)
            .into_iter()
            .map(|r| &src[r])
            .collect()
    }

    #[test]
    fn link_spans_are_the_insides_of_the_front_matter_links_only() {
        let src = "---\r\nrelated: \"[[A#h|x]]\" [[B]] # [[Gone]]\r\nlist:\r\n  - '![[C]]'\r\nnested: [[a[[b]]]]\r\nempty: [[ ]]\r\n---\r\nBody [[Body]]\r\n";
        assert_eq!(spans(src), ["A#h|x", "B", "C"]);
        let bom = format!("\u{feff}{src}");
        assert_eq!(spans(&bom), ["A#h|x", "B", "C"]);
        assert_eq!(spans("Body [[A]]\n"), Vec::<&str>::new());
        assert_eq!(spans("---\nnever closed: [[A]]\n"), Vec::<&str>::new());
    }

    #[test]
    fn relisting_keeps_headings_block_ids_and_aliases() {
        let out = add(
            "---\nsupports: [[A#Goals|goals]] [[C^b1]]\n---\nBody\n",
            "supports",
            "B",
        );
        assert_eq!(
            out,
            "---\nsupports: \n  - \"[[A#Goals|goals]]\"\n  - \"[[C^b1]]\"\n  - \"[[B]]\"\n---\nBody\n"
        );
    }

    #[test]
    fn creates_the_frontmatter_the_key_and_the_item() {
        assert_eq!(
            add("Body\n", "supports", "A"),
            "---\nsupports:\n  - \"[[A]]\"\n---\nBody\n"
        );
        assert_eq!(
            add("---\ntitle: T\n---\nBody\n", "expands_on", "A"),
            "---\ntitle: T\nexpands_on:\n  - \"[[A]]\"\n---\nBody\n"
        );
        assert_eq!(
            add("---\r\ntitle: T\r\n---\r\nBody\r\n", "supports", "A"),
            "---\r\ntitle: T\r\nsupports:\r\n  - \"[[A]]\"\r\n---\r\nBody\r\n"
        );
    }

    #[test]
    fn extends_each_list_form_in_place() {
        let block = "---\nsupports:\n    - \"[[A]]\"  # first\n    - \"[[B]]\"\ntitle: T\n---\n";
        assert_eq!(
            add(block, "supports", "C"),
            "---\nsupports:\n    - \"[[A]]\"  # first\n    - \"[[B]]\"\n    - \"[[C]]\"\ntitle: T\n---\n"
        );
        let flow = "---\nsupports: [\"[[A]]\", 'B']  # c\n---\n";
        assert_eq!(
            add(flow, "supports", "C"),
            "---\nsupports: [\"[[A]]\", 'B', \"[[C]]\"]  # c\n---\n"
        );
        assert_eq!(
            add("---\nsupports: []\n---\n", "supports", "C"),
            "---\nsupports: [\"[[C]]\"]\n---\n"
        );
        assert_eq!(
            add("---\nsupports:\n---\n", "supports", "C"),
            "---\nsupports:\n  - \"[[C]]\"\n---\n"
        );
        assert_eq!(
            add("---\nsupports: \"[[A]]\" # c\n---\n", "supports", "C"),
            "---\nsupports:  # c\n  - \"[[A]]\"\n  - \"[[C]]\"\n---\n"
        );
    }

    #[test]
    fn bare_wikilinks_are_quoted_when_the_key_becomes_a_list() {
        let after = add("---\nup: [[A]]\n---\n", "up", "B");
        assert_eq!(frontmatter_links(&after, "up"), ["A", "B"]);
        assert_eq!(
            frontmatter_get_list(&after, "up"),
            Some(vec!["[[A]]".to_owned(), "[[B]]".to_owned()])
        );
    }

    #[test]
    fn a_byte_order_mark_is_kept_and_the_frontmatter_is_found_after_it() {
        let src = "\u{feff}---\ntitle: T\n---\nBody\n";
        let edit = frontmatter_link_add(src, "supports", "A").unwrap().unwrap();
        let after = edit.apply(src).unwrap();
        assert_eq!(
            after,
            "\u{feff}---\ntitle: T\nsupports:\n  - \"[[A]]\"\n---\nBody\n"
        );
        assert_eq!(edit.undo(&after).unwrap(), src);
        assert_eq!(frontmatter_links(&after, "supports"), ["A"]);
    }

    #[test]
    fn adding_twice_changes_nothing() {
        let once = add("---\ntitle: T\n---\n", "supports", "A");
        assert_eq!(frontmatter_link_add(&once, "supports", "A").unwrap(), None);
    }

    #[test]
    fn refuses_what_it_cannot_write_safely() {
        for bad in ["", "a]", "a|b", "a\"b", "a\nb", " a", "a#b", "a^b"] {
            assert!(
                matches!(
                    frontmatter_link_add("", "k", bad),
                    Err(MdError::InvalidLinkTarget(_))
                ),
                "{bad:?}"
            );
        }
        assert!(matches!(
            frontmatter_link_add("", "bad key", "A"),
            Err(MdError::InvalidFrontmatterKey(_))
        ));
        for src in [
            "---\nk: |\n  text\n---\n",
            "---\nk:\n  a: 1\n---\n",
            "---\nk: {a: 1}\n---\n",
            "---\nk: [a, # c\n  b]\n---\n",
        ] {
            assert!(
                matches!(
                    frontmatter_link_add(src, "k", "A"),
                    Err(MdError::UnsupportedFrontmatterValue(_))
                ),
                "{src:?}"
            );
        }
    }

    #[test]
    fn reads_every_form_and_skips_comments() {
        let src = "---\na: [[X]]\nb: \"[[Y|alias]]\"\nc: [\"[[P#h]]\", \"[[Q]]\"] # [[Z]]\nd:\n  - \"[[R^blk]]\"\n  # - \"[[S]]\"\n---\n";
        assert_eq!(frontmatter_links(src, "a"), ["X"]);
        assert_eq!(frontmatter_links(src, "b"), ["Y"]);
        assert_eq!(frontmatter_links(src, "c"), ["P", "Q"]);
        assert_eq!(frontmatter_links(src, "d"), ["R"]);
    }

    #[test]
    fn remove_reverses_add_exactly_for_created_and_extended_keys() {
        for src in [
            "---\ntitle: T\n---\n",
            "---\nsupports:\n  - \"[[A]]\"\n---\n",
            "---\nsupports: [\"[[A]]\"]\n---\n",
            "---\nsupports: [\"[[A]]\", \"[[B]]\"]\n---\n",
        ] {
            let after = add(src, "supports", "Z");
            let back = frontmatter_link_remove(&after, "supports", "Z")
                .unwrap()
                .unwrap()
                .apply(&after)
                .unwrap();
            assert_eq!(back, src);
        }
        assert_eq!(
            frontmatter_link_remove("---\na: 1\n---\n", "a", "Z").unwrap(),
            None
        );
    }

    #[test]
    fn undo_survives_edits_elsewhere_in_the_note() {
        let src = "---\ntitle: T\n---\nBody\n";
        let edit = frontmatter_link_add(src, "supports", "A").unwrap().unwrap();
        let after = edit.apply(src).unwrap();
        let later = after.replace("title: T", "title: A longer title");
        let undone = edit.undo(&later).unwrap();
        assert_eq!(undone, "---\ntitle: A longer title\n---\nBody\n");
        assert_eq!(edit.undo("no frontmatter"), Err(MdError::EditMismatch));
    }

    #[test]
    fn leaves_scalar_keys_readable() {
        let after = add("---\ntitle: T\nsupports:\n---\n", "supports", "A");
        assert_eq!(frontmatter_get(&after, "title").as_deref(), Some("T"));
    }

    // ---- fuzz: random frontmatter, deterministic seed ----

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n as u64).unwrap()
        }
        fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
            items[self.below(items.len())]
        }
    }

    const OTHER: [&str; 12] = [
        "title: A title: with colon",
        "tags: [a, b/c, \"d e\"]",
        "aliases:\n  - X\n  - \"Y: z\"",
        "date: 2026-01-02 # when",
        "\"quoted key\": 'it''s'",
        "url: http://x.y/z#frag",
        "desc: |\n  multi\n  line",
        "empty:",
        "nested:\n  a: 1\n  b: [1, 2]",
        "ünï: côdé ✓",
        "list: [[[x]], y]",
        "folded: >\n  one\n  two",
    ];
    const RELATION: [&str; 11] = [
        "supports:",
        "supports: []",
        "supports: [\"[[A]]\", \"[[B]]\"]",
        "supports:\n  - \"[[A]]\"\n  - \"[[B]]\"",
        "supports:\n    - \"[[A]]\" # c\n\n    - '[[B]]'",
        "supports: \"[[A]]\"",
        "supports: [[A]]",
        "supports: \"[[A]]\" # note",
        "supports: # c\n  - \"[[A]]\"",
        "supports: [\"[[A]]\",\n  \"[[B]]\"]",
        "supports: plain",
    ];

    fn gen_doc(rng: &mut Rng) -> String {
        let eol = if rng.below(4) == 0 { "\r\n" } else { "\n" };
        let mut units: Vec<&str> = (0..rng.below(5)).map(|_| rng.pick(&OTHER)).collect();
        if rng.below(5) != 0 {
            let at = rng.below(units.len() + 1);
            units.insert(at, rng.pick(&RELATION));
        }
        let bom = if rng.below(6) == 0 { "\u{feff}" } else { "" };
        let body = rng.pick(&["", "\n# Title\n\nText [[X]] #tag\n", "text without newline"]);
        let mut out = String::from(bom);
        if rng.below(8) != 0 {
            let _ = write!(out, "---{eol}");
            for u in units {
                out.push_str(&u.replace('\n', eol));
                out.push_str(eol);
            }
            let _ = write!(out, "---{eol}");
        }
        out.push_str(&body.replace('\n', eol));
        out
    }

    /// The text with the lines of key `supports` (and its indented continuation) removed.
    fn without_key(text: &str) -> String {
        let mut out = String::new();
        let mut in_key = false;
        for line in text.split_inclusive('\n') {
            let t = line.trim_end_matches(['\r', '\n']);
            if t.starts_with("supports:") {
                in_key = true;
            } else if !(in_key && (t.starts_with([' ', '\t']) || t.starts_with("- "))) {
                in_key = false;
                out.push_str(line);
            }
        }
        out
    }

    #[test]
    fn fuzz_add_touches_only_the_key_and_undo_is_exact() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut changed = 0;
        for round in 0..4000 {
            let src = gen_doc(&mut rng);
            let target = rng.pick(&["Shoup", "Flat hunt", "Ünïcode ✓", "A", "a/b/c"]);
            let res = frontmatter_link_add(&src, "supports", target);
            let Ok(Some(edit)) = res else {
                // Refused or already present: the text is untouched by construction.
                continue;
            };
            changed += 1;
            let after = edit
                .apply(&src)
                .unwrap_or_else(|e| panic!("{round}: {e}: {src:?}"));
            // 1. Only the relation key changed.
            let (src_nb, after_nb) = (
                src.trim_start_matches('\u{feff}').to_owned(),
                after.trim_start_matches('\u{feff}').to_owned(),
            );
            assert_eq!(
                src.len() - src_nb.len(),
                after.len() - after_nb.len(),
                "BOM kept"
            );
            let (a, b) = (without_key(&src_nb), without_key(&after_nb));
            if src_nb.starts_with("---") {
                assert_eq!(
                    a, b,
                    "round {round}: other bytes changed\n{src:?}\n{after:?}"
                );
            } else {
                assert!(
                    after_nb.ends_with(&src_nb),
                    "round {round}: body changed {after:?}"
                );
            }
            // 2. The link is now listed, and the old ones are still there, in order.
            let old = frontmatter_links(&src, "supports");
            let new = frontmatter_links(&after, "supports");
            assert!(new.iter().any(|t| t == target), "round {round}: {after:?}");
            assert_eq!(
                new[..old.len().min(new.len())],
                old[..],
                "round {round}: {after:?}"
            );
            // 3. Other keys read the same.
            for key in ["title", "date", "url", "empty", "ünï"] {
                assert_eq!(
                    frontmatter_get(&src, key),
                    frontmatter_get(&after, key),
                    "round {round} {key}"
                );
            }
            assert_eq!(
                frontmatter_get_list(&src, "tags"),
                frontmatter_get_list(&after, "tags"),
                "round {round}"
            );
            // 4. Undo gives back every byte; a second add is a no-op.
            assert_eq!(edit.undo(&after).unwrap(), src, "round {round}");
            assert_eq!(
                frontmatter_link_add(&after, "supports", target).unwrap(),
                None,
                "round {round}"
            );
        }
        assert!(
            changed > 2500,
            "the generator should mostly produce edits: {changed}"
        );
    }

    #[test]
    fn fuzz_garbage_never_panics() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        let alphabet = [
            "-",
            "-",
            "-",
            ":",
            " ",
            "\n",
            "\r\n",
            "[",
            "]",
            "[[",
            "]]",
            "#",
            "\"",
            "'",
            "\\",
            "|",
            ">",
            "supports",
            "supports:",
            "é",
            "✓",
            "\t",
            ",",
            "{",
            "}",
            "&",
            "*",
            "!",
            "A",
        ];
        for _ in 0..6000 {
            let mut s = String::new();
            if rng.below(2) == 0 {
                s.push_str("---\n");
            }
            for _ in 0..rng.below(40) {
                s.push_str(rng.pick(&alphabet));
            }
            let target = rng.pick(&["A", "é", "x y"]);
            if let Ok(Some(e)) = frontmatter_link_add(&s, "supports", target) {
                let after = e.apply(&s).unwrap();
                assert_eq!(e.undo(&after).unwrap(), s);
            }
            let _ = frontmatter_link_remove(&s, "supports", target);
            let _ = frontmatter_links(&s, "supports");
        }
    }
}
