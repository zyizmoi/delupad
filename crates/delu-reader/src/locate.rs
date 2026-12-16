//! Finds a model quote inside a block of the note source.

use std::ops::Range;

/// Characters Markdown adds around text; the plain-text quote does not carry them.
const MARKUP: [char; 5] = ['*', '_', '~', '`', '\\'];

/// A quote too short to tell its occurrences apart (same rule as delu-ai's
/// `find_quote`): under about twelve characters or three words.
fn short_quote(needle: &str) -> bool {
    needle.trim().chars().count() < 12 || needle.split_whitespace().count() < 3
}

/// Byte offset of char index `n` in `s` (or the end when `n` runs past it).
fn char_to_byte(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

/// Char offsets (in the whole note) of `quote` inside the block at byte range `block`.
///
/// The quote comes from the block's plain text, so it can differ from the source by emphasis
/// markers. Exact and whitespace-tolerant matches are tried first, then a match that ignores
/// `*`, `_`, `~`, backticks and backslashes in the source.
pub(crate) fn locate_quote(note: &str, block: Range<usize>, quote: &str) -> Option<(usize, usize)> {
    let base = note.get(..block.start)?.chars().count();
    let slice = note.get(block)?;
    if let Some((s, e)) = delu_annot::quote_in_text(slice, quote) {
        // The same short-quote rule as validation: repeated more than once
        // in this block, a short quote marks nothing.
        if short_quote(quote) {
            let mut rest = &slice[char_to_byte(slice, e)..];
            let mut occ = 1;
            while let Some((s2, e2)) = delu_annot::quote_in_text(rest, quote) {
                occ += 1;
                if occ > 1 {
                    return None;
                }
                rest = &rest[char_to_byte(rest, e2)..];
                let _ = s2;
            }
        }
        return Some((base + s, base + e));
    }
    let needle: Vec<char> = quote
        .trim()
        .chars()
        .filter(|c| !MARKUP.contains(c))
        .collect();
    if needle.is_empty() {
        return None;
    }
    let skeleton: Vec<(usize, char)> = slice
        .chars()
        .enumerate()
        .filter(|(_, c)| !MARKUP.contains(c))
        .collect();
    let mut hits = skeleton
        .windows(needle.len())
        .enumerate()
        .filter_map(|(i, w)| w.iter().map(|(_, c)| c).eq(needle.iter()).then_some(i));
    let at = hits.next()?;
    if hits.next().is_some() && short_quote(quote) {
        return None;
    }
    let first = skeleton.get(at)?.0;
    let last = skeleton.get(at + needle.len() - 1)?.0;
    Some((base + first, base + last + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_at(note: &str, (s, e): (usize, usize)) -> String {
        note.chars().skip(s).take(e - s).collect()
    }

    #[test]
    fn exact_quote_with_offsets_in_whole_note() {
        let note =
            "---\nid: x\n---\n\nIntro \u{e9}\u{1f600}.\n\nSecond block says everyone agrees.\n";
        let start = note.find("Second").unwrap();
        let range = start..start + "Second block says everyone agrees.".len();
        let loc = locate_quote(note, range, "everyone agrees").unwrap();
        assert_eq!(text_at(note, loc), "everyone agrees");
    }

    #[test]
    fn whitespace_difference_is_tolerated() {
        let note = "a b  c\nd";
        assert_eq!(locate_quote(note, 0..note.len(), "b c d"), Some((2, 8)));
    }

    #[test]
    fn emphasis_markers_in_source_are_skipped() {
        let note = "Intro.\n\nThis is **really** the case _always_.";
        let start = note.find("This").unwrap();
        let loc = locate_quote(note, start..note.len(), "is really the case always").unwrap();
        assert_eq!(text_at(note, loc), "is **really** the case _always");
    }

    #[test]
    fn missing_or_empty_quotes_and_bad_ranges_give_none() {
        let note = "hello world";
        assert_eq!(locate_quote(note, 0..note.len(), "absent"), None);
        assert_eq!(locate_quote(note, 0..note.len(), "  "), None);
        assert_eq!(locate_quote(note, 0..999, "hello"), None);
        assert_eq!(
            locate_quote("h\u{e9}llo", 0..2, "h"),
            None,
            "range ends inside a char"
        );
        let backwards = std::ops::Range { start: 5, end: 3 };
        assert_eq!(locate_quote(note, backwards, "hello"), None);
    }
}
