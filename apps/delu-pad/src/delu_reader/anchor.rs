//! Finds an annotation's quote in the editor's own text.
//!
//! The reader anchors to the Markdown text; the editor holds a different model (no syntax
//! characters, inline objects), so the quote is searched in each block's plain text and the
//! stored prefix and suffix pick between repeated matches.

use std::ops::Range;

/// Where a quote sits: the block (index into the slice given) and byte range in its text.
pub(crate) type Located = (usize, Range<usize>);

fn common_suffix(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// The best place for `exact` among `blocks`, scored by how much of `prefix` and `suffix`
/// surrounds it. The first match wins a tie. `None` when the quote is empty or absent.
pub(crate) fn locate<S: AsRef<str>>(
    blocks: &[S],
    exact: &str,
    prefix: &str,
    suffix: &str,
) -> Option<Located> {
    if exact.is_empty() {
        return None;
    }
    let mut best: Option<(usize, Located)> = None;
    for (i, b) in blocks.iter().enumerate() {
        let text = b.as_ref();
        for (at, _) in text.match_indices(exact) {
            let end = at + exact.len();
            let before = text.get(..at).unwrap_or_default();
            let after = text.get(end..).unwrap_or_default();
            let score = common_suffix(prefix, before) + common_prefix(suffix, after);
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, (i, at..end)));
            }
        }
    }
    best.map(|(_, l)| l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_quote_in_its_block() {
        let blocks = ["Nothing here.", "Everyone hates traffic. Really."];
        assert_eq!(
            locate(&blocks, "Everyone hates traffic.", "", ""),
            Some((1, 0..23))
        );
    }

    #[test]
    fn context_picks_between_repeats() {
        let blocks = ["It is so. Then it is so. End."];
        let (_, r) = locate(&blocks, "it is so.", "Then ", " End").unwrap();
        assert_eq!(r.start, 15);
        let (_, r) = locate(&blocks, "is so.", "It ", " Then").unwrap();
        assert_eq!(r.start, 3);
    }

    #[test]
    fn missing_or_empty_quote_is_none() {
        assert_eq!(locate(&["abc"], "xyz", "", ""), None);
        assert_eq!(locate(&["abc"], "", "", ""), None);
        assert_eq!(locate::<&str>(&[], "a", "", ""), None);
    }

    #[test]
    fn non_ascii_stays_on_boundaries() {
        let blocks = ["Caf\u{e9} owes \u{2014} so much."];
        let (_, r) = locate(&blocks, "owes \u{2014} so", "", "").unwrap();
        assert_eq!(&blocks[0][r], "owes \u{2014} so");
    }
}
