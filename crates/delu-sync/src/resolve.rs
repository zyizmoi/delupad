//! Finding and resolving the `> [!conflict]` callouts a merge leaves in a note.
//!
//! The app's merge view shows both versions of each callout and lets the person keep one or
//! both. Nothing here touches a file: text in, text out.

use std::ops::Range;

use crate::frontmatter::is_key_line;

/// What the person keeps from one conflict callout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Keep {
    /// This device's version.
    ThisDevice,
    /// The other device's version.
    OtherDevice,
    /// Both, this device's first, as two paragraphs.
    Both,
}

/// One conflict callout found in a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalloutConflict {
    /// The callout's title ("Edited on two devices").
    pub title: String,
    /// This device's version (empty if it was deleted there).
    pub ours: String,
    /// The other device's version (empty if it was deleted there).
    pub theirs: String,
    /// Byte range of the callout in the note, from its first `>` to the end of its last line
    /// (without the line break).
    pub range: Range<usize>,
}

impl CalloutConflict {
    /// The frontmatter property this callout is about, if it is a property conflict.
    ///
    /// ```
    /// let text = "> [!conflict] Property `mood` changed on two devices\n> x\n>\n> **This device**\n>\n> a\n>\n> **Other device**\n>\n> b";
    /// let found = delu_sync::find_conflicts(text);
    /// assert_eq!(found[0].property(), Some("mood"));
    /// ```
    pub fn property(&self) -> Option<&str> {
        let rest = self.title.strip_prefix("Property `")?;
        rest.split_once('`').map(|(key, _)| key)
    }
}

const HEADER: &str = "> [!conflict]";

/// The open token of a clash pair (sync-no-conflicts §3.4).
pub const CLASH_OPEN: &str = "<!-- delu-clash -->";
/// The divider token between a clash pair's two versions.
pub const CLASH_ALSO: &str = "<!-- delu-clash-also -->";
/// The close token of a clash pair.
pub const CLASH_CLOSE: &str = "<!-- /delu-clash -->";

/// One clash pair in a note (§3.4): both versions of one unmergeable stretch,
/// kept between the fixed HTML-comment tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClashConflict {
    /// The version between the open token and the divider. For a frontmatter
    /// property clash this is the other device's entry lines.
    pub first: String,
    /// The version between the divider and the close token. Empty for a
    /// property clash, which has no divider.
    pub second: String,
    /// Byte range of the whole pair in the note, from the open token to the
    /// end of the close token.
    pub range: Range<usize>,
}

/// What to do with one clash pair from its label menu (mockup-sync-clash:
/// Keep mine / Use this one / Keep both; Review opens the pick view instead).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClashAction {
    /// This device's version stays; the other version and the tokens go.
    KeepMine,
    /// The other device's shown version stays; this device's version and the
    /// tokens go. For a property pair, the other entry is spliced into the
    /// frontmatter head in place of this device's entry.
    UseOther,
    /// Only the tokens go; both versions stay, this device's first.
    KeepBoth,
}

/// The byte end of the frontmatter closing fence in `text` (just past its
/// line), when `text` opens with a frontmatter block.
fn frontmatter_close_end(text: &str) -> Option<usize> {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end_matches(['\r', '\n']).trim_end() != "---" {
        return None;
    }
    let mut at = first.len();
    for line in lines {
        let body = line.trim_end_matches(['\r', '\n']).trim_end();
        if body == "---" || body == "..." {
            return Some(at + line.len());
        }
        at += line.len();
    }
    None
}

/// Whether `pair` (found in `text`) is a frontmatter property pair (§3.6): shaped as one
/// ([`is_property_shaped`]) and directly after the frontmatter closing fence (only blank lines and
/// other property pairs between). Anything else is words wherever it stands, or a clash of the
/// body's.
pub fn is_property_pair(text: &str, pair: &ClashConflict) -> bool {
    is_property_shaped(text, pair) && in_property_place(text, pair.range.start)
}

/// Whether `pair` (found in `text`) has the shape the merge gives a property's: both marks, no
/// divider, and right under the open mark a property's line (`key:`) or a comment of the front
/// matter's. Where it stands is [`is_property_pair`]'s to say; a reader of a note's body alone
/// knows that for itself. A pair whose divider was taken out by hand is words unless its first
/// line reads as a property.
///
/// ```
/// use delu_sync::{find_clashes, is_property_shaped};
///
/// let shaped = |text: &str| is_property_shaped(text, &find_clashes(text)[0]);
/// assert!(shaped("<!-- delu-clash -->\nmood: calm\n<!-- /delu-clash -->"));
/// assert!(!shaped("<!-- delu-clash -->\nLeft alone.\n<!-- /delu-clash -->"));
/// assert!(!shaped("<!-- delu-clash -->\n\nmood: calm\n\n<!-- /delu-clash -->"));
/// ```
pub fn is_property_shaped(text: &str, pair: &ClashConflict) -> bool {
    text.get(pair.range.clone())
        .and_then(|marked| marked.strip_prefix(CLASH_OPEN))
        .and_then(|inner| inner.strip_suffix(CLASH_CLOSE))
        .is_some_and(is_property_entry)
}

/// Whether `inner`, all that stands between a pair's marks, is one version of a property.
fn is_property_entry(inner: &str) -> bool {
    !inner.contains(CLASH_ALSO)
        && inner
            .strip_prefix("\r\n")
            .or_else(|| inner.strip_prefix('\n'))
            .and_then(|entry| entry.lines().next())
            .is_some_and(|line| line.starts_with('#') || is_key_line(line))
}

/// The head entry line for `key` inside `head` (the frontmatter block before
/// its closing fence), as a byte range excluding the line terminator.
fn head_entry_range(head: &str, key: &str) -> Option<Range<usize>> {
    let mut at = 0;
    for line in head.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let found = body
            .split_once(':')
            .is_some_and(|(k, _)| k.trim_end() == key);
        if found {
            return Some(at..at + body.len());
        }
        at += line.len();
    }
    None
}

/// Splices `entry` (possibly several lines) into the frontmatter head `pre`
/// in place of the head entry for its key, or at the head's end before the
/// closing fence when the key is absent there (property `UseOther`).
fn splice_entry_into_head(pre: &str, entry: &str) -> String {
    let key = entry
        .lines()
        .next()
        .and_then(|line| line.split_once(':'))
        .map_or("", |(k, _)| k.trim_end());
    let eol = if pre.contains("\r\n") { "\r\n" } else { "\n" };
    match head_entry_range(pre, key) {
        Some(line) => format!(
            "{}{}{}",
            pre.get(..line.start).unwrap_or_default(),
            entry,
            pre.get(line.end..).unwrap_or_default()
        ),
        None => match pre.rfind("\n---") {
            Some(fence) => format!(
                "{}{}{}{}",
                pre.get(..fence + 1).unwrap_or_default(),
                entry,
                eol,
                pre.get(fence + 1..).unwrap_or_default()
            ),
            None => format!("{pre}{entry}{eol}"),
        },
    }
}

/// Joins `pre` and `post` around an empty middle, collapsing the seam to at
/// most one blank line so removing a pair leaves the paragraph rhythm the
/// neighbours had (round-1 review L4).
fn seam_join(pre: &str, post: &str, eol: &str) -> String {
    let count_suffix = |s: &str| -> usize {
        let mut n = 0;
        let mut rest = s;
        while let Some(stripped) = rest.strip_suffix(eol) {
            n += 1;
            rest = stripped;
        }
        n
    };
    let count_prefix = |s: &str| -> usize {
        let mut n = 0;
        let mut rest = s;
        while let Some(stripped) = rest.strip_prefix(eol) {
            n += 1;
            rest = stripped;
        }
        n
    };
    let mut excess = (count_suffix(pre) + count_prefix(post)).saturating_sub(2);
    let mut post = post;
    while excess > 0 {
        match post.strip_prefix(eol) {
            Some(rest) => {
                post = rest;
                excess -= 1;
            }
            None => break,
        }
    }
    format!("{pre}{post}")
}

/// Whether `prefix` (the line text before a pair on its line) is a list
/// marker (`- `, `* `, `1. `, `2) `…).
fn is_list_marker_prefix(prefix: &str) -> bool {
    let t = prefix.trim_end();
    if matches!(t, "-" | "*" | "+") {
        return true;
    }
    let Some(body) = t.strip_suffix('.').or_else(|| t.strip_suffix(')')) else {
        return false;
    };
    !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit())
}

/// How many divider tokens sit at the pair's own nesting level inside its
/// range text (code excluded, like `find_clashes`): 1 is well-formed, 0 is
/// a deleted divider and 2+ is a lone divider that joined the pair.
fn own_level_also_count(range_text: &str) -> usize {
    let mut depth = 0usize;
    let mut count = 0usize;
    for (_, token) in marks(range_text) {
        if token == CLASH_OPEN {
            depth += 1;
        } else if token == CLASH_ALSO {
            count += usize::from(depth == 1);
        } else {
            depth = depth.saturating_sub(1);
        }
    }
    count
}

/// Whether `pair` of `text` holds two versions round one divider of its own. One whose divider was
/// taken out, or doubled, by hand has not: no choice can settle it.
///
/// ```
/// use delu_sync::{find_clashes, has_one_divider};
///
/// let text = "<!-- delu-clash -->Left alone.<!-- /delu-clash -->";
/// assert!(!has_one_divider(text, &find_clashes(text)[0]));
/// ```
pub fn has_one_divider(text: &str, pair: &ClashConflict) -> bool {
    text.get(pair.range.clone())
        .is_some_and(|range| own_level_also_count(range) == 1)
}

/// The pairs of a note that a choice can settle, in order: what a page shows as clashes and the
/// choices number. The other marks are words.
///
/// ```
/// use delu_sync::find_whole_clashes;
///
/// let text = "<!-- delu-clash -->Left alone.<!-- /delu-clash -->\n\n\
///     <!-- delu-clash -->Ours.<!-- delu-clash-also -->Theirs.<!-- /delu-clash -->";
/// let found = find_whole_clashes(text);
/// assert_eq!((found.len(), found[0].first.as_str()), (1, "Ours."));
/// ```
pub fn find_whole_clashes(text: &str) -> Vec<ClashConflict> {
    find_clashes(text)
        .into_iter()
        .filter(|p| has_one_divider(text, p) || is_property_pair(text, p))
        .collect()
}

/// The two versions of `pair` (found in `text`), in the order of the file, every line break a
/// `\n`. A property's first is the front matter's line for the key, its second the pair's.
///
/// ```
/// use delu_sync::{clash_versions, find_clashes};
///
/// let text = "<!-- delu-clash -->Ours.<!-- delu-clash-also -->Theirs.<!-- /delu-clash -->";
/// let found = find_clashes(text);
/// assert_eq!(clash_versions(text, &found[0]), ("Ours.".into(), "Theirs.".into()));
/// ```
pub fn clash_versions(text: &str, pair: &ClashConflict) -> (String, String) {
    let plain = |v: &str| v.replace("\r\n", "\n");
    if is_property_pair(text, pair) {
        let head = property_line(text, &pair.first).unwrap_or_default();
        (plain(&head), plain(&pair.first))
    } else {
        (plain(&pair.first), plain(&pair.second))
    }
}

/// The front matter's line in `text` for the property `entry` is a version of.
fn property_line(text: &str, entry: &str) -> Option<String> {
    let (key, _) = entry.lines().next()?.split_once(':')?;
    let head = text.get(..frontmatter_close_end(text)?)?;
    let line = head.get(head_entry_range(head, key.trim_end())?)?;
    Some(line.to_owned())
}

/// A pair's two versions, told apart by a device that held one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnVersion {
    /// The version this device's earlier text showed.
    pub mine: String,
    /// The other one.
    pub theirs: String,
}

/// Of each pair `after` brought to a note that read `before`, which version was this device's
/// (sync-clash-and-caret §2.4). A pair is left out where that is not known: `before` shows both
/// versions or neither.
///
/// A version that says nothing is a deletion, which no text shows. It is this device's only where
/// the other is not in `before` and `never_a_third` says the library has had no third device.
///
/// ```
/// use delu_sync::own_versions;
///
/// let after = "<!-- delu-clash -->Dawn.<!-- delu-clash-also -->Dusk.<!-- /delu-clash -->";
/// let own = own_versions("Dusk.", after, true);
/// assert_eq!((own[0].mine.as_str(), own[0].theirs.as_str()), ("Dusk.", "Dawn."));
/// ```
pub fn own_versions(before: &str, after: &str, never_a_third: bool) -> Vec<OwnVersion> {
    let (before, after) = (before.replace("\r\n", "\n"), after.replace("\r\n", "\n"));
    let held: Vec<(String, String)> = find_whole_clashes(&before)
        .iter()
        .map(|pair| clash_versions(&before, pair))
        .collect();
    let (old, new) = (outside_pairs(&before), outside_pairs(&after));
    let mut own = Vec::new();
    for pair in find_whole_clashes(&after) {
        let (a, b) = clash_versions(&after, &pair);
        if a == b || held.iter().any(|(x, y)| *x == a && *y == b) {
            continue;
        }
        let (has_a, has_b) = if is_property_pair(&after, &pair) {
            let had = property_line(&before, &b).unwrap_or_default();
            (had == a, had == b)
        } else {
            // Words that stand elsewhere in the note stand there on both sides of the merge:
            // a version was here where the earlier text holds it oftener.
            let was_here =
                |v: &str, other: &str| occurrences(&old, v, other) > occurrences(&new, v, other);
            match (a.trim().is_empty(), b.trim().is_empty()) {
                (true, false) => {
                    let words = was_here(&b, "");
                    (!words && never_a_third && !before.trim().is_empty(), words)
                }
                (false, true) => {
                    let words = was_here(&a, "");
                    (words, !words && never_a_third && !before.trim().is_empty())
                }
                _ => (was_here(&a, &b), was_here(&b, &a)),
            }
        };
        if has_a != has_b {
            let (mine, theirs) = if has_a { (a, b) } else { (b, a) };
            own.push(OwnVersion { mine, theirs });
        }
    }
    own
}

/// `text` with every clash pair, marks and versions, taken out.
fn outside_pairs(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for pair in find_clashes(text) {
        if pair.range.start >= at {
            out.push_str(text.get(at..pair.range.start).unwrap_or_default());
            out.push('\u{0}');
            at = pair.range.end;
        }
    }
    out.push_str(text.get(at..).unwrap_or_default());
    out
}

/// How often `version` stands in `text`, not counting where it is only part of `other`.
fn occurrences(text: &str, version: &str, other: &str) -> usize {
    if version.is_empty() {
        return 0;
    }
    if other.len() > version.len() && other.contains(version) {
        text.replace(other, "\u{0}").matches(version).count()
    } else {
        text.matches(version).count()
    }
}

/// Applies one label-menu choice to `pair` in `text`, returning the new note
/// text byte-exactly (the caller snapshots to History before writing).
/// `mine_first` says whether `pair.first` is this device's version (the
/// canonical order puts the first-named device first; the caller orients
/// from the sync sidecar, round-1 review B1). A pair whose range does not
/// fit `text` returns `text` unchanged. A malformed pair (no divider, not
/// fence-adjacent) is never rewritten destructively: only `KeepBoth`
/// (drop the tokens) applies to it (round-1 review H1).
pub fn apply_clash_action(
    text: &str,
    pair: &ClashConflict,
    action: ClashAction,
    mine_first: bool,
) -> String {
    let Some(range_text) = text.get(pair.range.clone()) else {
        return text.to_string();
    };
    let (pre, post) = (
        text.get(..pair.range.start).unwrap_or_default(),
        text.get(pair.range.end..).unwrap_or_default(),
    );
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if is_property_pair(text, pair) {
        // The head holds the first-named device's entry; the pair holds the
        // second-named device's. Mine is the head entry iff mine_first.
        let remove_pair = |action: ClashAction| match action {
            ClashAction::KeepMine => mine_first,
            ClashAction::UseOther => !mine_first,
            ClashAction::KeepBoth => false,
        };
        return match action {
            ClashAction::KeepBoth => format!("{pre}{}{post}", pair.first),
            _ if remove_pair(action) => seam_join(pre, post, eol),
            _ => seam_join(&splice_entry_into_head(pre, &pair.first), post, eol),
        };
    }
    // Malformed when the pair has no divider at its own level, or more than
    // one (a lone divider typed/pasted inside a real pair joins it at its
    // own level): never rewritten destructively; KeepBoth drops only the
    // outer tokens, keeping every word (round-1 H1, round-2 R2-H3).
    let own_also = own_level_also_count(range_text);
    if own_also != 1 {
        return match action {
            ClashAction::KeepBoth => {
                let inner = range_text.strip_prefix(CLASH_OPEN).unwrap_or(range_text);
                let inner = inner.strip_suffix(CLASH_CLOSE).unwrap_or(inner);
                let middle = inner.trim_matches(['\r', '\n']);
                seam_join(pre, &format!("{middle}{post}"), eol)
            }
            _ => text.to_string(),
        };
    }
    let (mine, other) = if mine_first {
        (&pair.first, &pair.second)
    } else {
        (&pair.second, &pair.first)
    };
    let middle: String = match action {
        ClashAction::KeepMine => mine.clone(),
        ClashAction::UseOther => other.clone(),
        ClashAction::KeepBoth => {
            if mine.is_empty() || other.is_empty() {
                format!("{mine}{other}")
            } else {
                let line_start = text[..pair.range.start].rfind('\n').map_or(0, |i| i + 1);
                let prefix = &text[line_start..pair.range.start];
                let line_end = text[pair.range.end..]
                    .find('\n')
                    .map_or(text.len(), |i| pair.range.end + i);
                let suffix = &text[pair.range.end..line_end];
                if is_list_marker_prefix(prefix) {
                    format!("{mine}{eol}{prefix}{other}")
                } else if (prefix.trim().is_empty() && suffix.trim().is_empty())
                    || range_text.contains('\n')
                {
                    format!("{mine}{eol}{eol}{other}")
                } else {
                    format!("{mine} {other}")
                }
            }
        }
    };
    if middle.is_empty() {
        seam_join(pre, post, eol)
    } else {
        format!("{pre}{middle}{post}")
    }
}

/// Strips the quote marker from one callout line.
fn unquote(line: &str) -> &str {
    let line = line.trim_end_matches('\r');
    line.strip_prefix("> ")
        .or_else(|| line.strip_prefix('>'))
        .unwrap_or(line)
}

/// Every conflict callout in `text`, in order.
///
/// ```
/// use delu_sync::find_conflicts;
///
/// let text = "> [!conflict] Edited on two devices\n> x\n>\n> **This device**\n>\n> Ours.\n>\n> **Other device**\n>\n> Theirs.\n";
/// let found = find_conflicts(text);
/// assert_eq!(found.len(), 1);
/// assert_eq!((found[0].ours.as_str(), found[0].theirs.as_str()), ("Ours.", "Theirs."));
/// ```
pub fn find_conflicts(text: &str) -> Vec<CalloutConflict> {
    let mut found = Vec::new();
    let mut offset = 0;
    let mut open: Option<(usize, usize, Vec<&str>)> = None; // start, end, lines
    let flush = |open: &mut Option<(usize, usize, Vec<&str>)>, found: &mut Vec<CalloutConflict>| {
        if let Some((start, end, lines)) = open.take() {
            found.push(parse(&lines, start..end));
        }
    };
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let end = offset + line.len();
        if line.starts_with(HEADER) {
            flush(&mut open, &mut found);
            open = Some((offset, end, vec![line]));
        } else if line.starts_with('>') && open.is_some() {
            if let Some((_, e, lines)) = open.as_mut() {
                *e = end;
                lines.push(line);
            }
        } else {
            flush(&mut open, &mut found);
        }
        offset += raw.len();
    }
    flush(&mut open, &mut found);
    found
}

fn parse(lines: &[&str], range: Range<usize>) -> CalloutConflict {
    let title = lines
        .first()
        .and_then(|l| l.strip_prefix(HEADER))
        .unwrap_or_default()
        .trim()
        .to_owned();
    let mut sections: [Vec<&str>; 2] = [Vec::new(), Vec::new()];
    let mut at: Option<usize> = None;
    for line in lines.iter().skip(1) {
        match unquote(line).trim() {
            "**This device**" => at = Some(0),
            "**Other device**" => at = Some(1),
            _ => {
                if let Some(section) = at.and_then(|i| sections.get_mut(i)) {
                    section.push(unquote(line));
                }
            }
        }
    }
    let [ours, theirs] = sections.map(|s| {
        let joined = s.join("\n");
        let t = joined.trim_matches(['\r', '\n']);
        if t.starts_with("_Deleted on ") && t.ends_with("device._") {
            String::new()
        } else {
            t.to_owned()
        }
    });
    CalloutConflict {
        title,
        ours,
        theirs,
        range,
    }
}

/// The note with `conflict` replaced by what the person keeps.
///
/// A body conflict is replaced by the chosen text. A property conflict keeps this device's value
/// in the frontmatter already, so `ThisDevice` just removes the callout, and `OtherDevice` also
/// writes the other value into the frontmatter (a single-line value only; otherwise this
/// device's stays). The callout is always removed with its trailing blank line, so the note is
/// left as a plain note.
///
/// ```
/// use delu_sync::{find_conflicts, resolve_conflict, Keep};
///
/// let text = "# T\n\n> [!conflict] Edited on two devices\n> x\n>\n> **This device**\n>\n> Ours.\n>\n> **Other device**\n>\n> Theirs.\n";
/// let c = &find_conflicts(text)[0];
/// assert_eq!(resolve_conflict(text, c, Keep::OtherDevice), "# T\n\nTheirs.\n");
/// assert_eq!(resolve_conflict(text, c, Keep::Both), "# T\n\nOurs.\n\nTheirs.\n");
/// ```
pub fn resolve_conflict(text: &str, conflict: &CalloutConflict, keep: Keep) -> String {
    let (Some(head), Some(tail)) = (
        text.get(..conflict.range.start),
        text.get(conflict.range.end..),
    ) else {
        return text.to_owned();
    };
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let fix = |s: &str| {
        if eol == "\n" {
            s.to_owned()
        } else {
            s.replace('\n', eol)
        }
    };
    let property = conflict.property();
    let replacement = match (property, keep) {
        (Some(_), _) => String::new(),
        (None, Keep::ThisDevice) => fix(&conflict.ours),
        (None, Keep::OtherDevice) => fix(&conflict.theirs),
        (None, Keep::Both) => {
            let both: Vec<&str> = [conflict.ours.as_str(), conflict.theirs.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            fix(&both.join("\n\n"))
        }
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(head);
    out.push_str(&replacement);
    if replacement.is_empty() {
        // Drop the blank line that followed the callout too.
        let rest = tail.strip_prefix(eol).unwrap_or(tail);
        let rest = rest.strip_prefix(eol).unwrap_or(rest);
        out.push_str(rest);
    } else {
        out.push_str(tail);
    }
    if let (Some(key), Keep::OtherDevice) = (property, keep) {
        // Property conflicts carry whole entry lines (`mood: tired`); writing the
        // line as the value would store `mood: "mood: tired"` (B10 C03-02).
        let value = conflict.theirs.trim();
        let value = value
            .strip_prefix(key)
            .and_then(|rest| rest.strip_prefix(':'))
            .map_or(value, str::trim);
        if !value.is_empty() && !value.contains('\n') {
            return delu_md::frontmatter_set(&out, key, value);
        }
    }
    out
}

/// The fence character and length a line starts with, if it is a code fence.
fn fence_run(line: &str) -> Option<(u8, usize)> {
    let b = line.trim_start_matches([' ', '\t']).as_bytes();
    let first = *b.first().filter(|&&c| c == b'`' || c == b'~')?;
    let n = b.iter().take_while(|&&c| c == first).count();
    (n >= 3).then_some((first, n))
}

/// The line that would close a code fence `text` leaves open.
pub(crate) fn open_fence(text: &str) -> Option<String> {
    let mut fence: Option<(u8, usize)> = None;
    for line in text.lines() {
        match (fence, fence_run(line)) {
            (None, run) => fence = run,
            (Some((mark, len)), Some((m, l))) if m == mark && l >= len => fence = None,
            _ => {}
        }
    }
    fence.map(|(mark, len)| std::iter::repeat_n(char::from(mark), len).collect())
}

/// Byte ranges of code in `text` (fenced blocks and inline code spans):
/// clash tokens inside code are documentation, not pairs (round-1 review L5).
fn code_exclusions(text: &str) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut fence: Option<(u8, usize, usize)> = None;
    let mut at = 0usize;
    for line in text.split_inclusive('\n') {
        let run = fence_run(line.trim_end_matches(['\r', '\n']));
        match fence {
            None => {
                if let Some((m, l)) = run {
                    fence = Some((m, l, at));
                }
            }
            Some((m, l, start)) => {
                if run.is_some_and(|(fm, fl)| fm == m && fl >= l) {
                    ranges.push(start..at + line.len());
                    fence = None;
                }
            }
        }
        at += line.len();
    }
    if let Some((_, _, start)) = fence {
        ranges.push(start..text.len());
    }
    // Inline code spans in the gaps between fences.
    let mut gaps: Vec<Range<usize>> = Vec::new();
    let mut cur = 0usize;
    for r in &ranges {
        if cur < r.start {
            gaps.push(cur..r.start);
        }
        cur = cur.max(r.end);
    }
    if cur < text.len() {
        gaps.push(cur..text.len());
    }
    // A code span stays inside its block, so a lone backtick in one paragraph
    // must not pair with one further down and hide the marks between them.
    for gap in gaps.into_iter().flat_map(|g| blocks_in(text, g)) {
        let seg = text.get(gap.clone()).unwrap_or_default();
        let bytes = seg.as_bytes();
        let mut pos = 0;
        while pos < bytes.len() {
            if bytes[pos] != b'`' {
                pos += 1;
                continue;
            }
            let mut run_end = pos;
            while run_end < bytes.len() && bytes[run_end] == b'`' {
                run_end += 1;
            }
            let run_len = run_end - pos;
            let mut scan = run_end;
            let mut close = None;
            while scan < bytes.len() {
                if bytes[scan] == b'`' {
                    let mut close_end = scan;
                    while close_end < bytes.len() && bytes[close_end] == b'`' {
                        close_end += 1;
                    }
                    if close_end - scan == run_len {
                        close = Some(close_end);
                        break;
                    }
                    scan = close_end;
                } else {
                    scan += 1;
                }
            }
            match close {
                Some(close_end) => {
                    ranges.push(gap.start + pos..gap.start + close_end);
                    pos = close_end;
                }
                None => pos = run_end,
            }
        }
    }
    ranges.sort_by_key(|r| r.start);
    ranges
}

/// `range` cut where a new block must start: after a blank line, and before a
/// line that opens an HTML comment (it interrupts a paragraph).
fn blocks_in(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut at) = (range.start, range.start);
    for line in text
        .get(range.clone())
        .unwrap_or_default()
        .split_inclusive('\n')
    {
        if line.trim().is_empty() || line.trim_start().starts_with("<!--") {
            out.push(start..at);
            start = at;
        }
        at += line.len();
    }
    out.push(start..range.end);
    out
}

/// Every clash mark outside code, in order: its byte offset and which token.
fn marks(text: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    if !text.contains("delu-clash") {
        return found;
    }
    let exclusions = code_exclusions(text);
    let mut from = 0;
    while let Some(rel) = text.get(from..).and_then(|r| r.find("<!--")) {
        let at = from + rel;
        if let Some(excluded) = exclusions.iter().find(|r| at >= r.start && at < r.end) {
            from = excluded.end;
            continue;
        }
        let token = [CLASH_OPEN, CLASH_ALSO, CLASH_CLOSE]
            .into_iter()
            .find(|tok| text.get(at..).is_some_and(|r| r.starts_with(*tok)));
        if let Some(token) = token {
            found.push((at, token));
        }
        from = at + token.map_or(4, str::len);
    }
    found
}

/// The clash tokens of `text` in order, without their places.
pub(crate) fn mark_sequence(text: &str) -> Vec<&'static str> {
    marks(text).into_iter().map(|(_, token)| token).collect()
}

/// `text` with no clash mark left and every version kept, each pair as Keep
/// both would leave it. A version of a new pair goes through this, so that a
/// pair never holds another. In a note (`shared_once`) what the two versions
/// both have is written once ([`old_versions`](crate::markdown::old_versions)).
pub(crate) fn without_marks(text: &str, shared_once: bool) -> String {
    // Each pair is taken off in a piece of its own, from the line it opens on
    // to the next such line, so a note of many pairs is not read again for
    // every one of them.
    let mut cuts = vec![0];
    let mut end = 0;
    for pair in find_clashes(text) {
        let line = text
            .get(..pair.range.start)
            .and_then(|head| head.rfind('\n'))
            .map_or(0, |i| i + 1);
        if line > end {
            cuts.push(line);
        }
        end = end.max(pair.range.end);
    }
    cuts.push(text.len());
    cuts.windows(2)
        .filter_map(|w| text.get(*w.first()?..*w.get(1)?))
        .map(|piece| keep_both_in(piece, shared_once))
        .collect()
}

/// [`without_marks`] for one piece.
fn keep_both_in(text: &str, shared_once: bool) -> String {
    let mut out = text.to_string();
    while let Some(mut pair) = find_clashes(&out).into_iter().next() {
        if shared_once {
            (pair.first, pair.second) = crate::markdown::old_versions(&pair.first, &pair.second);
        }
        let next = apply_clash_action(&out, &pair, ClashAction::KeepBoth, true);
        if next.len() >= out.len() {
            break;
        }
        out = next;
    }
    // Lone marks: only the token goes.
    for (at, token) in marks(&out).into_iter().rev() {
        out.replace_range(at..at + token.len(), "");
    }
    out
}

/// What is wrong with a note's clash marks, and the byte offset of the mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ClashFault {
    /// A divider or close mark with no open mark before it, or a second divider.
    #[error("clash mark out of order at byte {0}")]
    OutOfOrder(usize),
    /// A pair opened inside another.
    #[error("clash pair inside a clash pair at byte {0}")]
    Nested(usize),
    /// A pair with no close mark.
    #[error("clash pair left open at byte {0}")]
    Unclosed(usize),
    /// A body pair with no divider.
    #[error("clash pair without a divider at byte {0}")]
    NoDivider(usize),
    /// A block pair with a mark that shares its line, or a pair inside a
    /// paragraph that runs past it.
    #[error("clash mark in the wrong place at byte {0}")]
    Placement(usize),
}

/// Whether `token` at `at` is all there is on its line.
fn alone_on_line(text: &str, at: usize, token: &str) -> bool {
    let before = text.get(..at).unwrap_or_default();
    let after = text.get(at + token.len()..).unwrap_or_default();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    before
        .get(line_start..)
        .is_some_and(|s| s.trim().is_empty())
        && after.lines().next().is_none_or(|s| s.trim().is_empty())
}

/// Checks that every clash mark in `text` belongs to a whole pair, as the sync
/// protocol (section 3) defines it:
///
/// * outside code, the marks come as open, divider, close, pair after pair, and
///   no pair starts before the one before it has closed;
/// * a block pair has each of its three marks on a line of its own;
/// * a pair inside a paragraph has no mark on a line of its own and no blank
///   line between open and close;
/// * only a frontmatter property pair, straight after the closing fence, has no
///   divider.
///
/// # Errors
///
/// The first [`ClashFault`] in the text.
///
/// ```
/// use delu_sync::{ClashFault, check_clash_pairs, merge_markdown};
///
/// let out = merge_markdown("One.\n", "Two!\n", "Three?\n", ("laptop", "phone"));
/// assert_eq!(check_clash_pairs(&out.text), Ok(()));
/// let lone = "<!-- /delu-clash -->\n";
/// assert_eq!(check_clash_pairs(lone), Err(ClashFault::OutOfOrder(0)));
/// ```
pub fn check_clash_pairs(text: &str) -> Result<(), ClashFault> {
    let mut open: Option<(usize, bool, bool)> = None; // at, block form, divider seen
    for (at, token) in marks(text) {
        let alone = alone_on_line(text, at, token);
        open = match (open, token) {
            (None, CLASH_OPEN) => Some((at, alone, false)),
            (Some(_), CLASH_OPEN) => return Err(ClashFault::Nested(at)),
            (Some((start, block, false)), CLASH_ALSO) if alone == block => {
                Some((start, block, true))
            }
            (Some((start, block, divided)), CLASH_CLOSE) if alone == block => {
                let pair = text.get(start..at).unwrap_or_default();
                if !block && pair.lines().any(|line| line.trim().is_empty()) {
                    return Err(ClashFault::Placement(at));
                }
                if !divided && !in_property_place(text, start) {
                    return Err(ClashFault::NoDivider(start));
                }
                None
            }
            (Some((_, _, false)), CLASH_ALSO) | (Some(_), CLASH_CLOSE) => {
                return Err(ClashFault::Placement(at));
            }
            _ => return Err(ClashFault::OutOfOrder(at)),
        };
    }
    match open {
        Some((at, ..)) => Err(ClashFault::Unclosed(at)),
        None => Ok(()),
    }
}

/// Whether only blank lines and other property pairs stand between the
/// frontmatter's closing fence and `start`.
fn in_property_place(text: &str, start: usize) -> bool {
    frontmatter_close_end(text)
        .and_then(|end| text.get(end..start))
        .is_some_and(|between| property_run(between).1.is_empty())
}

/// The property pairs a note's body opens with, blank lines between them: the byte just past each
/// one's open mark. Under front matter these are read as properties' clashes, not as words.
///
/// ```
/// let body = "\n<!-- delu-clash -->\nmood: calm\n<!-- /delu-clash -->\n\nWords.\n";
/// assert_eq!(delu_sync::leading_property_pairs(body), [20]);
/// ```
pub fn leading_property_pairs(text: &str) -> Vec<usize> {
    property_run(text).0
}

/// [`leading_property_pairs`], and what follows them.
fn property_run(text: &str) -> (Vec<usize>, &str) {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    while let Some((inner, after)) = rest
        .strip_prefix(CLASH_OPEN)
        .and_then(|pair| pair.split_once(CLASH_CLOSE))
        && is_property_entry(inner)
    {
        found.push(text.len() - rest.len() + CLASH_OPEN.len());
        rest = after.trim_start();
    }
    (found, rest)
}

/// Every clash pair in `text`, in order: block form, inline (sentence) form and
/// the frontmatter-property form without a divider. Matching is nesting-aware:
/// a merge that edits inside an existing pair wraps it in a new pair, and each
/// open is paired with its own divider and close (the result is ordered by open
/// position, outermost first). An unpaired token is an ordinary HTML comment
/// and never an error; a divider seen while its frame already has one is
/// content.
///
/// ```
/// use delu_sync::{find_clashes, merge_markdown};
///
/// let out = merge_markdown("One two.\n", "One ours!\n", "One theirs?\n", ("laptop", "phone"));
/// let found = find_clashes(&out.text);
/// assert_eq!(found.len(), 1);
/// assert_eq!(
///     (found[0].first.as_str(), found[0].second.as_str()),
///     ("One ours!", "One theirs?")
/// );
/// ```
pub fn find_clashes(text: &str) -> Vec<ClashConflict> {
    struct Frame {
        open_at: usize,
        after_open: usize,
        also_at: Option<usize>,
    }
    let trimmed = |range: Range<usize>| {
        text.get(range)
            .unwrap_or_default()
            .trim_matches(['\r', '\n'])
            .to_string()
    };
    let mut found: Vec<ClashConflict> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    for (at, token) in marks(text) {
        if token == CLASH_OPEN {
            stack.push(Frame {
                open_at: at,
                after_open: at + token.len(),
                also_at: None,
            });
        } else if token == CLASH_ALSO {
            if let Some(frame) = stack.last_mut().filter(|f| f.also_at.is_none()) {
                frame.also_at = Some(at);
            }
        } else if let Some(frame) = stack.pop() {
            let (first, second) = match frame.also_at {
                Some(also) => (
                    trimmed(frame.after_open..also),
                    trimmed(also + CLASH_ALSO.len()..at),
                ),
                None => (trimmed(frame.after_open..at), String::new()),
            };
            found.push(ClashConflict {
                first,
                second,
                range: frame.open_at..at + token.len(),
            });
        }
    }
    found.sort_by_key(|c| c.range.start);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A legacy callout block as older merges wrote it. New merges write clash
    /// pairs (covered by the `find_clashes` tests); these keep the legacy
    /// reader and resolver honest (§6).
    fn legacy_callout(ours: &str, theirs: &str) -> String {
        format!(
            "> [!conflict] Edited on two devices\n> Keep the version you want, then delete the other one and this callout.\n>\n> **This device**\n>\n> {ours}\n>\n> **Other device**\n>\n> {theirs}"
        )
    }

    #[test]
    fn finds_nothing_in_a_plain_note() {
        assert_eq!(find_conflicts("# A\n\n> quote\n").len(), 0);
    }

    #[test]
    fn two_callouts_are_found_in_order_with_their_ranges() {
        let text = format!(
            "# T\n\n{}\n\nMid.\n\n{}\n",
            legacy_callout("A1.", "B1."),
            legacy_callout("A2.", "B2.")
        );
        let found = find_conflicts(&text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].ours, "A1.");
        assert_eq!(found[1].theirs, "B2.");
        for f in &found {
            assert!(text[f.range.clone()].starts_with("> [!conflict]"));
        }
    }

    #[test]
    fn resolving_both_callouts_gives_a_plain_note() {
        let mut text = format!(
            "# T\n\n{}\n\nMid.\n\n{}\n",
            legacy_callout("A1.", "B1."),
            legacy_callout("A2.", "B2.")
        );
        let mut keeps = [Keep::ThisDevice, Keep::OtherDevice].into_iter();
        while let Some(c) = find_conflicts(&text).into_iter().next() {
            text = resolve_conflict(&text, &c, keeps.next().unwrap_or(Keep::Both));
        }
        assert_eq!(text, "# T\n\nA1.\n\nMid.\n\nB2.\n");
    }

    #[test]
    fn a_deleted_side_reads_as_empty_and_both_skips_it() {
        let text = format!(
            "# T\n\n{}\n\nKeep.\n",
            legacy_callout("_Deleted on this device._", "Edited.")
        );
        let c = &find_conflicts(&text)[0];
        assert_eq!(c.ours, "");
        assert_eq!(
            resolve_conflict(&text, c, Keep::Both),
            "# T\n\nEdited.\n\nKeep.\n"
        );
        assert_eq!(
            resolve_conflict(&text, c, Keep::ThisDevice),
            "# T\n\nKeep.\n"
        );
    }

    #[test]
    fn a_property_conflict_is_resolved_in_the_frontmatter() {
        let text = "---\nmood: happy\n---\n> [!conflict] Property `mood` changed on two devices\n> Keep the version you want, then delete the other one and this callout.\n>\n> **This device**\n>\n> mood: happy\n>\n> **Other device**\n>\n> mood: tired\n\nBody.\n";
        let c = &find_conflicts(text)[0];
        assert_eq!(c.property(), Some("mood"));
        let mine = resolve_conflict(text, c, Keep::ThisDevice);
        assert!(
            mine.contains("mood: happy") && !mine.contains("[!conflict]"),
            "{mine}"
        );
        let theirs = resolve_conflict(text, c, Keep::OtherDevice);
        assert_eq!(
            delu_md::frontmatter_get(&theirs, "mood").as_deref(),
            Some("tired"),
            "{theirs}"
        );
        assert!(!theirs.contains("\"mood:"), "{theirs}");
        assert_eq!(
            delu_md::frontmatter_get(&mine, "mood").as_deref(),
            Some("happy"),
            "{mine}"
        );
    }

    #[test]
    fn crlf_notes_keep_their_line_endings() {
        let text = "> [!conflict] Edited on two devices\r\n> x\r\n>\r\n> **This device**\r\n>\r\n> Ours.\r\n>\r\n> **Other device**\r\n>\r\n> Theirs.\r\n";
        let c = &find_conflicts(text)[0];
        assert_eq!(
            resolve_conflict(text, c, Keep::Both),
            "Ours.\r\n\r\nTheirs.\r\n"
        );
    }

    #[test]
    fn a_range_that_does_not_fit_leaves_the_text_alone() {
        let c = CalloutConflict {
            title: String::new(),
            ours: String::new(),
            theirs: String::new(),
            range: 5..99,
        };
        assert_eq!(resolve_conflict("abc", &c, Keep::Both), "abc");
    }
    #[test]
    fn clash_actions_on_a_block_pair_are_byte_exact() {
        let text = "# T\n\n<!-- delu-clash -->\n\nLocal words here.\n\n<!-- delu-clash-also -->\n\nOther words here.\n\n<!-- /delu-clash -->\n\nTail.\n";
        let pair = &find_clashes(text)[0];
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepMine, true),
            "# T\n\nLocal words here.\n\nTail.\n"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::UseOther, true),
            "# T\n\nOther words here.\n\nTail.\n"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepBoth, true),
            "# T\n\nLocal words here.\n\nOther words here.\n\nTail.\n"
        );
    }

    #[test]
    fn clash_actions_on_an_inline_pair_are_byte_exact() {
        let text = "One stays. <!-- delu-clash -->Mine sentence.<!-- delu-clash-also -->Other sentence.<!-- /delu-clash --> Three stays.\n";
        let pair = &find_clashes(text)[0];
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepMine, true),
            "One stays. Mine sentence. Three stays.\n"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::UseOther, true),
            "One stays. Other sentence. Three stays.\n"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepBoth, true),
            "One stays. Mine sentence. Other sentence. Three stays.\n"
        );
    }

    #[test]
    fn clash_actions_on_a_property_pair_are_byte_exact() {
        let text = "---\nmood: calm\n---\n<!-- delu-clash -->\nmood: bright\n<!-- /delu-clash -->\n\nBody.\n";
        let pair = &find_clashes(text)[0];
        assert!(is_property_pair(text, pair));
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepMine, true),
            "---\nmood: calm\n---\n\nBody.\n"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::UseOther, true),
            "---\nmood: bright\n---\n\nBody.\n"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepBoth, true),
            "---\nmood: calm\n---\nmood: bright\n\nBody.\n"
        );
    }

    #[test]
    fn a_clash_range_that_does_not_fit_leaves_the_text_alone() {
        let pair = ClashConflict {
            first: "mine".into(),
            second: "other".into(),
            range: 5..99,
        };
        assert_eq!(
            apply_clash_action("abc", &pair, ClashAction::KeepBoth, true),
            "abc"
        );
    }
    #[test]
    fn a_pair_with_its_divider_deleted_is_never_rewritten_destructively() {
        // Round-1 review H1: no divider + not fence-adjacent is malformed;
        // Keep mine must not delete both versions, Use this one must not
        // splice into a body rule above the pair.
        let broken = "Intro.\n\n<!-- delu-clash -->\nMine words.\n\nOther words.\n<!-- /delu-clash -->\n\nEnd.\n";
        let pair = &find_clashes(broken)[0];
        assert!(
            !is_property_pair(broken, pair),
            "no fence, not a property pair"
        );
        assert_eq!(
            apply_clash_action(broken, pair, ClashAction::KeepMine, true),
            broken,
            "malformed pairs are left alone"
        );
        assert_eq!(
            apply_clash_action(broken, pair, ClashAction::UseOther, true),
            broken,
            "malformed pairs are left alone"
        );
        assert_eq!(
            apply_clash_action(broken, pair, ClashAction::KeepBoth, true),
            "Intro.\n\nMine words.\n\nOther words.\n\nEnd.\n",
            "only the tokens go (the broken-pair end state)"
        );
        let with_rule = "---\ntitle: x\n---\n\nAbove.\n\n---\n\nIntro.\n\n<!-- delu-clash -->\nMine words.\n<!-- /delu-clash -->\n\nEnd.\n";
        let pair = &find_clashes(with_rule)[0];
        assert!(
            !is_property_pair(with_rule, pair),
            "a body pair is not a property"
        );
        assert_eq!(
            apply_clash_action(with_rule, pair, ClashAction::UseOther, true),
            with_rule,
            "no frontmatter splice for a body pair"
        );
    }

    #[test]
    fn keep_both_on_a_whole_paragraph_pair_makes_two_paragraphs() {
        // Round-1 review M7: a one-sentence paragraph clash is written
        // inline, but Keep both keeps both paragraphs.
        let text = "# T\n\n<!-- delu-clash -->Mine sentence.<!-- delu-clash-also -->Other sentence.<!-- /delu-clash -->\n\nTail.\n";
        let pair = &find_clashes(text)[0];
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepBoth, true),
            "# T\n\nMine sentence.\n\nOther sentence.\n\nTail.\n"
        );
        let list = "- a\n- <!-- delu-clash -->mine item<!-- delu-clash-also -->other thing<!-- /delu-clash -->\n- c\n";
        let pair = &find_clashes(list)[0];
        assert_eq!(
            apply_clash_action(list, pair, ClashAction::KeepBoth, true),
            "- a\n- mine item\n- other thing\n- c\n"
        );
        let crlf = "Intro.\r\n\r\n<!-- delu-clash -->\r\nMine words.\r\n\r\n<!-- delu-clash-also -->\r\nOther words.\r\n\r\n<!-- /delu-clash -->\r\n\r\nEnd.\r\n";
        let pair = &find_clashes(crlf)[0];
        assert_eq!(
            apply_clash_action(crlf, pair, ClashAction::KeepBoth, true),
            "Intro.\r\n\r\nMine words.\r\n\r\nOther words.\r\n\r\nEnd.\r\n",
            "CRLF notes join with CRLF"
        );
    }

    #[test]
    fn keep_mine_with_an_empty_first_side_leaves_no_extra_blank_line() {
        // Round-1 review L4: edit-against-delete with an empty first side.
        let text = "Intro.\n\n<!-- delu-clash -->\n\n<!-- delu-clash-also -->\nOther words.\n<!-- /delu-clash -->\n\nEnd.\n";
        let pair = &find_clashes(text)[0];
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepMine, true),
            "Intro.\n\nEnd.\n"
        );
    }

    #[test]
    fn tokens_in_code_are_not_pairs() {
        // Round-1 review L5: documenting the format must not create a pair.
        let fenced = "Intro.\n\n```\n<!-- delu-clash -->a<!-- delu-clash-also -->b<!-- /delu-clash -->\n```\n";
        assert_eq!(find_clashes(fenced).len(), 0, "fenced code holds no pair");
        let inline_code = "`<!-- delu-clash -->x` and <!-- delu-clash -->a<!-- delu-clash-also -->b<!-- /delu-clash -->\n";
        let found = find_clashes(inline_code);
        assert_eq!(found.len(), 1, "only the real pair counts: {found:?}");
        assert_eq!(found[0].first, "a");
    }
    #[test]
    fn a_pair_with_two_dividers_at_its_level_is_malformed() {
        // Round-2 review R2-H3 (probe E): a lone divider pasted/typed inside
        // a real pair must never make Keep mine delete the writer's words.
        let text = "Intro.\n\n<!-- delu-clash -->\nMine one. <!-- delu-clash-also --> Mine two.\n<!-- delu-clash-also -->\nOther para.\n<!-- /delu-clash -->\n\nEnd.\n";
        let pair = &find_clashes(text)[0];
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepMine, true),
            text,
            "malformed: Keep mine is a no-op"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::UseOther, true),
            text,
            "malformed: Use this one is a no-op"
        );
        assert_eq!(
            apply_clash_action(text, pair, ClashAction::KeepBoth, true),
            "Intro.\n\nMine one. <!-- delu-clash-also --> Mine two.\n<!-- delu-clash-also -->\nOther para.\n\nEnd.\n",
            "Keep both drops only the outer tokens, keeping every word"
        );
    }
}
