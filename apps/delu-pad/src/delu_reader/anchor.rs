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

/// [`locate`] across blocks: a quote may span a split (its middle now sits at
/// a block boundary), so the block texts are also searched joined with one
/// space, and finally whitespace-squashed (a split inside a word). Returns
/// the first block index and a `(block index, byte range)` segment per block
/// the quote touches.
pub(crate) fn locate_multi<S: AsRef<str>>(
    blocks: &[S],
    exact: &str,
    prefix: &str,
    suffix: &str,
) -> Option<(usize, Vec<(usize, Range<usize>)>)> {
    if exact.is_empty() {
        return None;
    }
    if let Some((i, r)) = locate(blocks, exact, prefix, suffix) {
        return Some((i, vec![(i, r)]));
    }
    let mut joined = String::new();
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        let start = joined.len();
        joined.push_str(b.as_ref());
        spans.push((i, start, joined.len()));
    }
    let segments = |s: usize, e: usize| -> Option<(usize, Vec<(usize, Range<usize>)>)> {
        let mut out: Vec<(usize, Range<usize>)> = Vec::new();
        for &(bi, bs, be) in &spans {
            let lo = s.max(bs);
            let hi = e.min(be);
            if lo < hi {
                out.push((bi, lo - bs..hi - bs));
            }
        }
        let first = out.first().map(|(i, _)| *i)?;
        Some((first, out))
    };
    let mut best: Option<(usize, usize, usize)> = None;
    for (at, _) in joined.match_indices(exact) {
        let end = at + exact.len();
        let before = joined.get(..at).unwrap_or_default();
        let after = joined.get(end..).unwrap_or_default();
        let score = common_suffix(prefix, before) + common_prefix(suffix, after);
        if best.as_ref().is_none_or(|(s, _, _)| score > *s) {
            best = Some((score, at, end));
        }
    }
    if let Some((_, s, e)) = best {
        return segments(s, e);
    }
    // Whitespace-squashed fallback (a split inside a word joins with a space
    // in `joined` that the quote does not have).
    let mut squashed = String::new();
    let mut map: Vec<(usize, usize)> = Vec::new();
    for (b, c) in joined.char_indices() {
        if !c.is_whitespace() {
            squashed.push(c);
            map.push((b, b + c.len_utf8()));
        }
    }
    let sq_exact: String = exact.chars().filter(|c| !c.is_whitespace()).collect();
    if sq_exact.is_empty() {
        return None;
    }
    let sq_prefix: String = prefix.chars().filter(|c| !c.is_whitespace()).collect();
    let sq_suffix: String = suffix.chars().filter(|c| !c.is_whitespace()).collect();
    let mut best: Option<(usize, usize, usize)> = None;
    for (at, _) in squashed.match_indices(&sq_exact) {
        let end = at + sq_exact.len();
        let char_start = squashed[..at].chars().count();
        let char_end = char_start + sq_exact.chars().count();
        let (Some(&(js, _)), Some(&(_, je))) = (map.get(char_start), map.get(char_end - 1)) else {
            continue;
        };
        let score = common_suffix(&sq_prefix, &squashed[..at])
            + common_prefix(&sq_suffix, squashed.get(end..).unwrap_or_default());
        if best.as_ref().is_none_or(|(s, _, _)| score > *s) {
            best = Some((score, js, je));
        }
    }
    if let Some((_, s, e)) = best {
        return segments(s, e);
    }
    // Fuzzy fallback: the quote was edited inside its span (a split quote
    // typed in after the split), so neither the verbatim nor the squashed
    // search matches. The store's own fuzzy locate over the joined text
    // finds the span; without it the card drops to the detached list even
    // though the store still holds it (review r1 finding 5).
    let anchor = delu_annot::Anchor {
        exact: exact.to_owned(),
        prefix: prefix.to_owned(),
        suffix: suffix.to_owned(),
        start: 0,
        end: 0,
        block_hash: None,
    };
    let (cs, ce) = match delu_annot::locate_with(&joined, &anchor, 0.75) {
        delu_annot::Located::Exact { start, end }
        | delu_annot::Located::Fuzzy { start, end, .. }
        | delu_annot::Located::Uncertain { start, end, .. } => (start, end),
        delu_annot::Located::NotFound => return None,
        _ => return None,
    };
    let byte_at = |ci: usize| {
        joined
            .char_indices()
            .nth(ci)
            .map(|(b, _)| b)
            .unwrap_or(joined.len())
    };
    segments(byte_at(cs), byte_at(ce))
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
    fn finds_a_quote_spanning_a_split() {
        let blocks = ["The rent carries", "the bill for all."];
        let got = locate_multi(&blocks, "rent carries the bill", "", "").unwrap();
        assert_eq!(got.0, 0);
        assert_eq!(got.1.len(), 2);
        assert_eq!(&blocks[0][got.1[0].1.clone()], "rent carries");
        assert_eq!(&blocks[1][got.1[1].1.clone()], "the bill");
        // A split inside a word: squashed fallback maps both halves.
        let blocks = ["Everyone hates parking man", "dates in this town."];
        let got = locate_multi(&blocks, "parking mandates in", "", "").unwrap();
        assert_eq!(got.1.len(), 2);
        assert_eq!(&blocks[0][got.1[0].1.clone()], "parking man");
        assert_eq!(&blocks[1][got.1[1].1.clone()], "dates in");
        // Single-block quotes keep the single segment form.
        let blocks = ["Nothing here.", "Everyone hates traffic. Really."];
        assert_eq!(
            locate_multi(&blocks, "Everyone hates traffic.", "", ""),
            Some((1, vec![(1, 0..23)]))
        );
        assert_eq!(locate_multi(&blocks, "not present at all", "", ""), None);
    }

    #[test]
    fn finds_a_split_quote_edited_in_its_second_half() {
        // Review r1 finding 5: the store keeps the readable quote (Stale)
        // after typing in the second half; the glue must still locate the
        // span or the card drops to the detached list.
        let blocks = [
            "Put a bench outside every",
            "zthird doorway and the street would look after itself.",
        ];
        let quote =
            "Put a bench outside every third doorway and the street would look after itself.";
        let got = locate_multi(&blocks, quote, "", "").expect("fuzzy span");
        assert_eq!(got.1.len(), 2);
        assert_eq!(&blocks[0][got.1[0].1.clone()], "Put a bench outside every");
        assert_eq!(
            &blocks[1][got.1[1].1.clone()],
            "zthird doorway and the street would look after itself."
        );
    }

    #[test]
    fn non_ascii_stays_on_boundaries() {
        let blocks = ["Caf\u{e9} owes \u{2014} so much."];
        let (_, r) = locate(&blocks, "owes \u{2014} so", "", "").unwrap();
        assert_eq!(&blocks[0][r], "owes \u{2014} so");
    }
}
