//! Finding and resolving the `> [!conflict]` callouts a merge leaves in a note.
//!
//! The app's merge view shows both versions of each callout and lets the person keep one or
//! both. Nothing here touches a file: text in, text out.

use std::ops::Range;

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
pub(crate) const CLASH_OPEN: &str = "<!-- delu-clash -->";
/// The divider token between a clash pair's two versions.
pub(crate) const CLASH_ALSO: &str = "<!-- delu-clash-also -->";
/// The close token of a clash pair.
pub(crate) const CLASH_CLOSE: &str = "<!-- /delu-clash -->";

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
    let mut from = 0;
    while from < text.len() {
        let mut best: Option<(usize, &str)> = None;
        for tok in [CLASH_OPEN, CLASH_ALSO, CLASH_CLOSE] {
            if let Some(i) = text.get(from..).and_then(|r| r.find(tok)) {
                let at = from + i;
                if best.is_none_or(|(b, _)| at < b) {
                    best = Some((at, tok));
                }
            }
        }
        let Some((at, token)) = best else {
            break;
        };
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
        from = at + token.len();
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
}
