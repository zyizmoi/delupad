//! 查找和替换's matching: hits of a query (plain, case-insensitive; or a regular
//! expression) in a line's text, and what replaces them. The app's find box and
//! `delu replace-text` both go through here.

use crate::editor::core::{Core, EditKind, TITLE};
use crate::model::*;
use regex::Regex;
use std::ops::Range;

/// Hits beyond this are not collected, so a one-letter pattern over a book stays responsive.
pub const MAX_HITS: usize = 10_000;

/// The query as a case-insensitive regular expression where `^` and `$`
/// also match at line breaks; None for an empty query.
pub fn compile(q: &str) -> Result<Option<Regex>, regex::Error> {
    if q.is_empty() {
        return Ok(None);
    }
    regex::RegexBuilder::new(q)
        .case_insensitive(true)
        .multi_line(true)
        .size_limit(1 << 22)
        .build()
        .map(Some)
}

/// Non-empty, non-overlapping hits of `re` within one line's text that keep
/// clear of inline objects, at most `limit`. Empty matches (`^`, `a*`) are skipped.
pub fn find_re(text: &RichText, re: &Regex, limit: usize) -> Vec<Range<usize>> {
    let raw: Vec<Range<usize>> = text
        .spans()
        .filter(|(_, m)| m.inline.is_some())
        .map(|(r, _)| r)
        .collect();
    re.find_iter(&text.text)
        .map(|m| m.range())
        .filter(|r| {
            !r.is_empty()
                && !raw.iter().any(|o| o.start < r.end && r.start < o.end)
                && whole_graphemes(&text.text, r)
        })
        .take(limit)
        .collect()
}

/// The replacement for each hit in `hits` (sorted, as `find_re` gave them):
/// `with` with `$1` / `${name}` filled from the hit's groups.
pub fn expand_all(text: &str, re: &Regex, hits: &[Range<usize>], with: &str) -> Vec<String> {
    let mut caps = re.captures_iter(text).peekable();
    hits.iter()
        .map(|r| {
            while caps
                .peek()
                .is_some_and(|c| c.get(0).is_some_and(|m| m.start() < r.start))
            {
                caps.next();
            }
            let mut out = String::new();
            match caps.peek() {
                Some(c) if c.get(0).map(|m| m.range()) == Some(r.clone()) => {
                    c.expand(with, &mut out)
                }
                _ => out.push_str(with),
            }
            out
        })
        .collect()
}

/// Replace `r` with plain `with` in the style of the replaced text's first run.
pub fn replace_in(t: &mut RichText, r: Range<usize>, with: &str, plain: bool) {
    let mut marks = t
        .slice(r.clone())
        .runs
        .first()
        .map(|run| run.marks.clone())
        .unwrap_or_default();
    marks.inline = None;
    if plain {
        marks = Marks::default();
    }
    let mut ins = RichText::default();
    ins.push(with, marks);
    t.replace(r, &ins);
}

/// True when `r` starts and ends between characters as the reader sees them: a hit on the `e`
/// of a decomposed `e` + U+0301 would leave the accent behind when replaced (A04-02).
fn whole_graphemes(text: &str, r: &Range<usize>) -> bool {
    use unicode_segmentation::GraphemeCursor;
    let at = |k: usize| {
        GraphemeCursor::new(k, text.len(), true)
            .is_boundary(text, 0)
            .unwrap_or(true)
    };
    text.is_ascii() || (at(r.start) && at(r.end))
}

/// Case-insensitive, non-overlapping hits of `q` in `text`, skipping inline objects and hits
/// that would split a character made of several code points.
pub fn find_in(text: &RichText, q: &str) -> Vec<Range<usize>> {
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let q: Vec<char> = q.chars().map(fold).collect();
    if q.is_empty() {
        return vec![];
    }
    let chars: Vec<(usize, char)> = text.text.char_indices().collect();
    let raw: Vec<Range<usize>> = text
        .spans()
        .filter(|(_, m)| m.inline.is_some())
        .map(|(r, _)| r)
        .collect();
    let mut out = vec![];
    let mut i = 0;
    while i + q.len() <= chars.len() {
        if chars[i..i + q.len()]
            .iter()
            .zip(&q)
            .all(|((_, c), k)| fold(*c) == *k)
        {
            let start = chars[i].0;
            let end = chars.get(i + q.len()).map_or(text.len(), |(o, _)| *o);
            if !raw.iter().any(|r| r.start < end && start < r.end)
                && whole_graphemes(&text.text, &(start..end))
            {
                out.push(start..end);
                i += q.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Every hit of `q` (a regular expression with `regex`) in `core`'s text lines, title
/// included, replaced with `with` (`$1` / `${name}` filled in regex mode) as 全部替换
/// does: one undo step. How many were replaced; Err for a query that does not compile.
pub fn replace_all(
    core: &mut Core,
    q: &str,
    with: &str,
    regex: bool,
) -> Result<usize, regex::Error> {
    let re = if regex { compile(q)? } else { None };
    if q.is_empty() {
        return Ok(0);
    }
    let mut edits = vec![];
    for u in core.units().iter().filter(|u| u.text) {
        if edits.len() > MAX_HITS {
            break;
        }
        if core.in_clash_pair_block(u.id) && core.inline_pair_ranges(u.id).is_empty() {
            continue;
        }
        let Some(t) = core.text_of(u.id) else {
            continue;
        };
        let hits = match &re {
            Some(re) => find_re(t, re, MAX_HITS + 1 - edits.len()),
            None => find_in(t, q),
        };
        let hits: Vec<Range<usize>> = hits
            .into_iter()
            .filter(|r| {
                !core
                    .inline_pair_ranges(u.id)
                    .iter()
                    .any(|pr| pr.start < r.end && r.start < pr.end)
            })
            .collect();
        let texts = match &re {
            Some(re) => expand_all(&t.text, re, &hits, with),
            None => hits.iter().map(|_| with.to_string()).collect(),
        };
        edits.extend(hits.into_iter().zip(texts).map(|(r, s)| (u.id, r, s)));
    }
    edits.truncate(MAX_HITS);
    if edits.is_empty() {
        return Ok(0);
    }
    core.checkpoint(EditKind::Other);
    let n = edits.len();
    for (id, r, s) in edits.into_iter().rev() {
        if let Some(t) = core.text_mut(id) {
            replace_in(t, r, &s, id == TITLE);
        }
    }
    // The selection's offsets may now be past the shortened text.
    core.fix_selection();
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_never_split_a_character() {
        // `cafe` + U+0301: the `e` is half of one character.
        let t = RichText::plain("cafe\u{301} cafe");
        assert_eq!(find_in(&t, "cafe"), vec![7..11]);
        let re = compile("cafe").unwrap().unwrap();
        assert_eq!(find_re(&t, &re, MAX_HITS), vec![7..11]);
        // A hit ending before the accented letter is whole.
        assert_eq!(find_in(&t, "caf"), vec![0..3, 7..10]);
        // An emoji sequence is one character too.
        let t = RichText::plain("👨‍👩‍👧 👨");
        assert_eq!(find_in(&t, "👨"), vec![19..23]);
    }
}
