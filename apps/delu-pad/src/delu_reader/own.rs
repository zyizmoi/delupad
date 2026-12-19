//! The author's own annotations: highlights and margin notes. Pure logic, no GPUI.
//!
//! A highlight is a pear-yellow fill over a span of one block's text; a margin note is the
//! author's words anchored to a span. Both live in the sidecar (never in the Markdown), made
//! with the same quote anchors as the reader's notes, so they follow edits the same way.

use std::ops::Range;

use super::anchor;

/// A span of one editor block, as a byte range of the block's plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Portion {
    pub(crate) block: u64,
    pub(crate) range: Range<usize>,
}

/// The prefix of a card id that is no card yet: a comment being written, not yet sent. The rest of
/// the id is its [`Place`].
const DRAFT_PREFIX: &str = "new:";

/// The words a comment not yet sent is on, and the text around them (as many characters as an
/// annotation keeps for its anchor). The card draft store (`DeluReader::drafts`) keys an unsent
/// comment by this place: no annotation exists until Done, and writing on the same words again
/// finds the same draft.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Place {
    pub(crate) selected: String,
    pub(crate) before: String,
    pub(crate) after: String,
}

impl Place {
    /// The place of `selected` inside its block: `before` and `after` are the rest of the block.
    pub(crate) fn new(selected: &str, before: &str, after: &str) -> Self {
        let (before, after) = (
            before.chars().rev().take(32).collect::<Vec<_>>(),
            after.chars().take(32).collect::<String>(),
        );
        Self {
            selected: selected.to_owned(),
            before: before.into_iter().rev().collect(),
            after,
        }
    }

    /// The draft's id: its place, so no id has to be handed out for words not yet a comment.
    pub(crate) fn id(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_default();
        format!("{DRAFT_PREFIX}{json}")
    }

    /// The place a draft id names; `None` for the id of a card.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        serde_json::from_str(id.strip_prefix(DRAFT_PREFIX)?).ok()
    }
}

/// True for the id of a comment not yet sent (see [`Place`]).
pub(crate) fn is_draft_id(id: &str) -> bool {
    id.starts_with(DRAFT_PREFIX)
}

/// A highlight already in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Existing {
    pub(crate) id: String,
    pub(crate) block: u64,
    pub(crate) range: Range<usize>,
}

/// What the highlight key does with a selection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Plan {
    /// Spans to highlight.
    pub(crate) add: Vec<Portion>,
    /// Highlights to take away.
    pub(crate) remove: Vec<String>,
}

/// True when the highlights of `block` cover every byte of `range`.
fn covered(existing: &[Existing], p: &Portion) -> bool {
    let mut spans: Vec<&Range<usize>> = existing
        .iter()
        .filter(|e| e.block == p.block)
        .map(|e| &e.range)
        .collect();
    spans.sort_by_key(|r| r.start);
    let mut at = p.range.start;
    for r in spans {
        if r.start > at {
            break;
        }
        at = at.max(r.end);
    }
    at >= p.range.end
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Toggles the highlight: when every selected span is already highlighted the highlights it
/// touches come off; otherwise the spans not yet fully covered are highlighted.
/// A caret (an empty span) removes the highlight it sits in and adds nothing.
pub(crate) fn plan_highlight(portions: &[Portion], existing: &[Existing]) -> Plan {
    let mut plan = Plan::default();
    let spans: Vec<&Portion> = portions.iter().filter(|p| !p.range.is_empty()).collect();
    if spans.is_empty() {
        for p in portions {
            for e in existing.iter().filter(|e| {
                e.block == p.block && e.range.start <= p.range.start && p.range.start <= e.range.end
            }) {
                if !plan.remove.contains(&e.id) {
                    plan.remove.push(e.id.clone());
                }
            }
        }
        return plan;
    }
    if spans.iter().all(|p| covered(existing, p)) {
        for p in &spans {
            for e in existing
                .iter()
                .filter(|e| e.block == p.block && overlaps(&e.range, &p.range))
            {
                if !plan.remove.contains(&e.id) {
                    plan.remove.push(e.id.clone());
                }
            }
        }
    } else {
        // Only the bytes not already highlighted: adding the whole selection over a highlight
        // that overlaps it paints that part twice (QA 55: a highlight and its underline left on
        // part of a toggled selection).
        for p in &spans {
            let mut taken: Vec<&Range<usize>> = existing
                .iter()
                .filter(|e| e.block == p.block && overlaps(&e.range, &p.range))
                .map(|e| &e.range)
                .collect();
            taken.sort_by_key(|r| r.start);
            let mut at = p.range.start;
            for r in taken {
                if r.start > at {
                    plan.add.push(Portion {
                        block: p.block,
                        range: at..r.start.min(p.range.end),
                    });
                }
                at = at.max(r.end);
            }
            if at < p.range.end {
                plan.add.push(Portion {
                    block: p.block,
                    range: at..p.range.end,
                });
            }
        }
    }
    plan
}

/// Where `selected` (plain text from the editor) sits in the mirrored Markdown `md`, as char
/// offsets. The quote is found in the **plain** mirror, then mapped back to its Markdown
/// characters, so inline marks (`*`, wikilinks, links) never shift or block the anchor.
/// `before` and `after` pick between repeats.
pub(crate) fn md_range(
    md: &str,
    selected: &str,
    before: &str,
    after: &str,
) -> Option<(usize, usize)> {
    let (plain, map) = plain_with_map(md);
    let (_, r) = anchor::locate(&[plain.as_str()], selected, before, after)?;
    let from = plain.get(..r.start)?.chars().count();
    let to = plain.get(..r.end)?.chars().count();
    let start = *map.get(from)?;
    let end = if to > from {
        map.get(to - 1)? + 1
    } else {
        start
    };
    Some((start, end))
}

/// [`plain`] with the source char offset of every plain char. The mapping is what lets the
/// writer take an editor selection (plain text) and store a quote in the Markdown mirror.
pub(crate) fn plain_with_map(quote: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(quote.len());
    let mut map = Vec::with_capacity(quote.len());
    let mut base = 0;
    for (line_ix, line) in quote.split('\n').enumerate() {
        if line_ix > 0 {
            out.push('\n');
            map.push(base);
            base += 1;
        }
        plain_line_map(line, base, &mut out, &mut map);
        base += line.chars().count();
    }
    (out, map)
}

/// A quote as plain text, whatever Markdown it came in: emphasis (`*`, `_`), code, strike and
/// highlight marks gone; `[text](url)`, `[text][ref]`, `![alt](url)`, `<url>` and wikilinks
/// (`[[Note]]`, `[[Note|text]]`, `[[Note#Heading]]`, `![[Note]]`) reduced to what reads; heading,
/// quote, list and task markers at a line start dropped; backslash escapes undone
/// ("*Parking Generation*" reads "Parking Generation").
pub(crate) fn plain(quote: &str) -> String {
    plain_with_map(quote).0
}

/// A block marker at the start of a line: `#`s, `>`s, a bullet or number, a task box.
fn strip_block_marker(line: &str) -> &str {
    let mut s = line.trim_start();
    loop {
        let before = s;
        let hashes = s.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && s[hashes..].starts_with(' ') {
            s = s[hashes..].trim_start();
        }
        if let Some(r) = s.strip_prefix('>') {
            s = r.trim_start();
        }
        for m in ["- ", "* ", "+ "] {
            if let Some(r) = s.strip_prefix(m) {
                s = r.trim_start();
            }
        }
        let digits = s.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && (s[digits..].starts_with(". ") || s[digits..].starts_with(") ")) {
            s = s[digits + 2..].trim_start();
        }
        for m in ["[ ] ", "[x] ", "[X] "] {
            if let Some(r) = s.strip_prefix(m) {
                s = r.trim_start();
            }
        }
        if s == before {
            return s;
        }
    }
}

/// A wikilink's inner text as it reads: the alias after `|`, else the target with a heading as
/// "Note > Heading" and a block id (`^id`) dropped.
fn wikilink_text(inner: &str) -> String {
    if let Some((_, alias)) = inner.rsplit_once('|') {
        return alias.trim().to_owned();
    }
    let t = inner
        .split('^')
        .next()
        .unwrap_or(inner)
        .trim()
        .trim_end_matches('#');
    match t.split_once('#') {
        Some(("", head)) => head.trim().to_owned(),
        Some((note, head)) => format!("{} > {}", note.trim(), head.trim()),
        None => t.to_owned(),
    }
}

fn plain_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    plain_line_map(line, 0, &mut out, &mut Vec::new());
    out
}

/// One line as it reads, with the source char offset of each emitted char. Multi-character
/// constructs (wikilinks, links, autolinks) map their whole text to the construct's first char.
fn plain_line_map(line: &str, base: usize, out: &mut String, map: &mut Vec<usize>) {
    let stripped = strip_block_marker(line);
    let skipped = line.chars().count() - stripped.chars().count();
    let cs: Vec<char> = stripped.chars().collect();
    let at = |i: usize| base + skipped + i;
    let push = |c: char, at: usize, out: &mut String, map: &mut Vec<usize>| {
        out.push(c);
        map.push(at);
    };
    let mut i = 0;
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
    while i < cs.len() {
        match cs[i] {
            '*' | '`' | '~' => {}
            '=' if cs.get(i + 1) == Some(&'=') => i += 1,
            '_' if !(word(i.checked_sub(1).and_then(|p| cs.get(p))) && word(cs.get(i + 1))) => {}
            '\\' => {
                i += 1;
                if let Some(&c) = cs.get(i) {
                    push(c, at(i), out, map);
                }
            }
            '<' => {
                // an autolink <https://x.y>: the address, no brackets
                let end = cs[i + 1..].iter().position(|&x| x == '>');
                match end {
                    Some(e) if cs[i + 1..i + 1 + e].iter().all(|c| !c.is_whitespace()) && e > 0 => {
                        for (j, &c) in cs[i + 1..i + 1 + e].iter().enumerate() {
                            push(c, at(i + 1 + j), out, map);
                        }
                        i += e + 1;
                    }
                    _ => push('<', at(i), out, map),
                }
            }
            '!' if cs.get(i + 1) == Some(&'[') => {}
            '[' => {
                let rest = &cs[i..];
                if rest.get(1) == Some(&'[') {
                    // a wikilink: its text
                    if let Some(e) = rest.windows(2).position(|w| w == [']', ']']) {
                        let inner: String = rest[2..e].iter().collect();
                        for c in wikilink_text(&inner).chars() {
                            push(c, at(i), out, map);
                        }
                        i += e + 2;
                        continue;
                    }
                    push('[', at(i), out, map);
                } else if let Some(c) = rest.iter().position(|&x| x == ']')
                    && matches!(rest.get(c + 1), Some('(' | '['))
                {
                    // a link or image: keep its text, drop the target or reference
                    let close = if rest[c + 1] == '(' { ')' } else { ']' };
                    if let Some(e) = rest[c + 1..].iter().position(|&x| x == close) {
                        for ch in plain_line(&rest[1..c].iter().collect::<String>()).chars() {
                            push(ch, at(i + 1), out, map);
                        }
                        i += c + 1 + e + 1;
                        continue;
                    }
                    push('[', at(i), out, map);
                } else {
                    push('[', at(i), out, map);
                }
            }
            c => push(c, at(i), out, map),
        }
        i += 1;
    }
}

/// A short label for a quote: the first words, cut at `max` chars with an ellipsis.
pub(crate) fn snippet(quote: &str, max: usize) -> String {
    let flat: String = quote.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_is_named_by_its_place() {
        let place = Place::new(
            "the words",
            &"x".repeat(40),
            "after the words, and more after",
        );
        assert_eq!(place.before, "x".repeat(32));
        assert_eq!(place.after, "after the words, and more after");
        let id = place.id();
        assert!(is_draft_id(&id));
        assert_eq!(Place::from_id(&id), Some(place));
        assert!(!is_draft_id("0a1b2c"));
        assert_eq!(Place::from_id("0a1b2c"), None);
        assert_eq!(Place::from_id("new:not json"), None);
    }

    #[test]
    fn a_quote_reads_as_text_not_markdown() {
        assert_eq!(plain("*Parking Generation*"), "Parking Generation");
        assert_eq!(
            plain("a **bold** and `code` ~~gone~~"),
            "a bold and code gone"
        );
        assert_eq!(plain("see [Shoup](https://x.y/z) now"), "see Shoup now");
        assert_eq!(plain("2 \\* 3 [open"), "2 * 3 [open");
    }

    #[test]
    fn every_markdown_form_reads_as_text() {
        assert_eq!(
            plain("see [[Parking Minimums]] now"),
            "see Parking Minimums now"
        );
        assert_eq!(plain("[[Parking|the quota]] rule"), "the quota rule");
        assert_eq!(plain("[[Parking#Costs]]"), "Parking > Costs");
        assert_eq!(plain("[[Parking#^abc]] x"), "Parking x");
        assert_eq!(plain("![[Chart.png]]"), "Chart.png");
        assert_eq!(plain("![a chart](c.png) here"), "a chart here");
        assert_eq!(
            plain("[text][ref] and <https://x.y>"),
            "text and https://x.y"
        );
        assert_eq!(
            plain("_soft_ and snake_case and ==marked=="),
            "soft and snake_case and marked"
        );
        assert_eq!(plain("## Heading"), "Heading");
        assert_eq!(plain("> - [ ] a task"), "a task");
        assert_eq!(plain("1. first\n- second"), "first\nsecond");
        assert_eq!(plain("a [[open"), "a [[open");
    }

    fn p(block: u64, r: Range<usize>) -> Portion {
        Portion { block, range: r }
    }
    fn e(id: &str, block: u64, r: Range<usize>) -> Existing {
        Existing {
            id: id.into(),
            block,
            range: r,
        }
    }

    #[test]
    fn an_unhighlighted_selection_is_highlighted() {
        let plan = plan_highlight(&[p(1, 4..9)], &[]);
        assert_eq!(
            plan,
            Plan {
                add: vec![p(1, 4..9)],
                remove: vec![]
            }
        );
    }

    #[test]
    fn a_selection_inside_a_highlight_takes_it_off() {
        let plan = plan_highlight(&[p(1, 5..8)], &[e("h", 1, 2..12)]);
        assert_eq!(
            plan,
            Plan {
                add: vec![],
                remove: vec!["h".into()]
            }
        );
    }

    #[test]
    fn a_selection_that_sticks_out_adds_only_its_uncovered_part() {
        let plan = plan_highlight(&[p(1, 5..20)], &[e("h", 1, 2..12)]);
        assert_eq!(plan.add, vec![p(1, 12..20)]);
        assert!(plan.remove.is_empty());
    }

    /// QA 55: a selection over a highlight that sits inside it adds only the gaps, so no byte is
    /// painted twice.
    #[test]
    fn a_selection_over_highlights_adds_the_gaps_between_them() {
        let plan = plan_highlight(&[p(1, 0..15)], &[e("a", 1, 2..5), e("b", 1, 8..12)]);
        assert_eq!(plan.add, vec![p(1, 0..2), p(1, 5..8), p(1, 12..15)]);
        assert!(plan.remove.is_empty());
    }

    #[test]
    fn two_neighbouring_highlights_together_cover_a_selection() {
        let plan = plan_highlight(&[p(1, 3..14)], &[e("a", 1, 0..8), e("b", 1, 8..20)]);
        assert_eq!(plan.remove, vec!["a".to_owned(), "b".to_owned()]);
        assert!(plan.add.is_empty());
    }

    #[test]
    fn a_highlight_in_another_block_does_not_count() {
        let plan = plan_highlight(&[p(2, 0..5)], &[e("h", 1, 0..5)]);
        assert_eq!(plan.add, vec![p(2, 0..5)]);
    }

    #[test]
    fn a_selection_over_blocks_adds_only_what_is_missing() {
        let plan = plan_highlight(&[p(1, 4..10), p(2, 0..6)], &[e("h", 1, 0..10)]);
        assert_eq!(plan.add, vec![p(2, 0..6)]);
        assert!(plan.remove.is_empty());
    }

    #[test]
    fn a_caret_removes_the_highlight_it_sits_in_and_adds_none() {
        assert_eq!(
            plan_highlight(&[p(1, 6..6)], &[e("h", 1, 2..12)]).remove,
            vec!["h".to_owned()]
        );
        assert_eq!(
            plan_highlight(&[p(1, 30..30)], &[e("h", 1, 2..12)]),
            Plan::default()
        );
        assert_eq!(plan_highlight(&[], &[]), Plan::default());
    }

    #[test]
    fn the_mirror_range_is_in_chars_and_follows_the_context() {
        let md = "---\nid: x\n---\nIt is so. Then it is so. End. \u{e9}t\u{e9}: it is so.";
        let (s, e) = md_range(md, "it is so.", "Then ", " End").unwrap();
        assert_eq!(
            md.chars().skip(s).take(e - s).collect::<String>(),
            "it is so."
        );
        assert_eq!(
            md.chars()
                .skip(s.saturating_sub(5))
                .take(5)
                .collect::<String>(),
            "Then "
        );
        // a quote after multi-byte text still counts chars
        let (s2, e2) = md_range(md, "\u{e9}t\u{e9}", "", "").unwrap();
        assert_eq!(
            md.chars().skip(s2).take(e2 - s2).collect::<String>(),
            "\u{e9}t\u{e9}"
        );
    }

    #[test]
    fn text_with_inline_marks_maps_back_to_the_markdown() {
        // "a bold word" reads across `**`, and the writer gets offsets into the raw Markdown.
        assert_eq!(
            md_range("a **bold** word", "a bold word", "", ""),
            Some((0, 15))
        );
        assert_eq!(md_range("abc", "", "", ""), None);
        assert_eq!(plain_with_map("a **bold** word").0, "a bold word");
    }

    #[test]
    fn snippets_are_flat_and_short() {
        assert_eq!(snippet("a  b\nc", 20), "a b c");
        assert_eq!(snippet("abcdefghij", 5), "abcd\u{2026}");
    }
}
