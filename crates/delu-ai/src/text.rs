//! Small text helpers shared by the modules.

use std::collections::BTreeMap;

pub(crate) fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        c => c,
    }
}

/// Characters with whitespace runs collapsed to one space, plus byte spans.
fn norm_chars(s: &str) -> Vec<(char, usize, usize)> {
    let mut out: Vec<(char, usize, usize)> = Vec::new();
    let mut pending: Option<(usize, usize)> = None;
    for (i, c) in s.char_indices() {
        let e = i + c.len_utf8();
        if c.is_whitespace() {
            pending = Some(match pending {
                Some((a, _)) => (a, e),
                None => (i, e),
            });
        } else {
            if let Some((a, b)) = pending.take()
                && !out.is_empty()
            {
                out.push((' ', a, b));
            }
            out.push((fold(c), i, e));
        }
    }
    out
}

/// Finds `needle` in `hay`: exact first, then whitespace and quote normalised.
/// Returns the byte range of the match in `hay`.
pub(crate) fn find_quote(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    if let Some(i) = hay.find(needle) {
        return Some((i, i + needle.len()));
    }
    let n: Vec<char> = norm_chars(needle).into_iter().map(|t| t.0).collect();
    let h = norm_chars(hay);
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    h.windows(n.len())
        .find(|w| w.iter().zip(&n).all(|(a, b)| a.0 == *b))
        .and_then(|w| Some((w.first()?.1, w.last()?.2)))
}

/// Lowercased, whitespace-collapsed, quote-folded text used in fingerprints.
pub(crate) fn normalise_key(s: &str) -> String {
    norm_chars(s)
        .into_iter()
        .flat_map(|t| t.0.to_lowercase())
        .collect()
}

/// 64-bit FNV-1a over parts separated by a unit separator, as hex.
pub(crate) fn fingerprint(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain(std::iter::once(0x1f)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

// Reason: lengths are far below 2^52, so the usize->f64 casts are exact.
#[allow(clippy::cast_precision_loss)]
/// Levenshtein distance over chars divided by the longer length (0.0..=1.0).
pub(crate) fn char_change_ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let max = a.len().max(b.len());
    if max == 0 {
        return 0.0;
    }
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (
        a.get(pre..).unwrap_or_default(),
        b.get(pre..).unwrap_or_default(),
    );
    let suf = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (
        a.get(..a.len() - suf).unwrap_or_default(),
        b.get(..b.len() - suf).unwrap_or_default(),
    );
    if a.is_empty() || b.is_empty() {
        return a.len().max(b.len()) as f64 / max as f64;
    }
    if a.len() * b.len() > 16_000_000 {
        return a.len().max(b.len()) as f64 / max as f64;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(x != y);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()] as f64 / max as f64
}

/// Words of `cur` that have no counterpart in `prev` (multiset difference).
pub(crate) fn new_word_count(prev: &str, cur: &str) -> usize {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for w in prev.split_whitespace() {
        *counts.entry(w.to_lowercase()).or_default() += 1;
    }
    let mut new = 0;
    for w in cur.split_whitespace() {
        let c = counts.entry(w.to_lowercase()).or_default();
        if *c > 0 {
            *c -= 1;
        } else {
            new += 1;
        }
    }
    new
}

/// Trimmed sentence byte ranges. Splits after `. ! ?` followed by whitespace or end, and on newlines.
pub(crate) fn sentences(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for (k, &(i, c)) in chars.iter().enumerate() {
        let next_is_break = chars.get(k + 1).is_none_or(|&(_, n)| n.is_whitespace());
        let end = match c {
            '\n' => Some(i),
            '.' | '!' | '?' if next_is_break => Some(i + c.len_utf8()),
            _ => None,
        };
        if let Some(e) = end {
            push_trimmed(s, start, e, &mut out);
            start = i + c.len_utf8();
        }
    }
    push_trimmed(s, start, s.len(), &mut out);
    out
}

fn push_trimmed(s: &str, a: usize, b: usize, out: &mut Vec<(usize, usize)>) {
    let Some(seg) = s.get(a..b) else { return };
    let t = seg.trim();
    if !t.is_empty() {
        let off = a + (seg.len() - seg.trim_start().len());
        out.push((off, off + t.len()));
    }
}

/// First `n` whitespace-separated words, rejoined with single spaces.
pub(crate) fn truncate_words(s: &str, n: usize) -> String {
    s.split_whitespace().take(n).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_exact_and_normalised() {
        let h = "Hello   there,\n\"world\" is it\u{2019}s fine.";
        let (a, b) = find_quote(h, "Hello there, \"world\"").unwrap();
        assert_eq!(&h[a..b], "Hello   there,\n\"world\"");
        let (a, b) = find_quote(h, "it's fine.").unwrap();
        assert_eq!(&h[a..b], "it\u{2019}s fine.");
        assert!(find_quote(h, "absent").is_none());
        assert!(find_quote(h, "   ").is_none());
    }

    #[test]
    fn change_ratio() {
        assert_eq!(char_change_ratio("abc", "abc"), 0.0);
        assert_eq!(char_change_ratio("", "abc"), 1.0);
        let r = char_change_ratio("the cat sat", "the dog sat");
        assert!((r - 3.0 / 11.0).abs() < 1e-9, "{r}");
    }

    #[test]
    fn new_words() {
        assert_eq!(new_word_count("a b c", "a b c d e"), 2);
        assert_eq!(new_word_count("a a", "a a a"), 1);
    }

    #[test]
    fn splits_sentences() {
        let s = "One two. Three 3.5 four!\nFive";
        let v: Vec<&str> = sentences(s).into_iter().map(|(a, b)| &s[a..b]).collect();
        assert_eq!(v, ["One two.", "Three 3.5 four!", "Five"]);
    }

    #[test]
    fn fingerprint_is_stable_and_separated() {
        assert_eq!(fingerprint(&["a", "b"]), fingerprint(&["a", "b"]));
        assert_ne!(fingerprint(&["ab", ""]), fingerprint(&["a", "b"]));
    }
}
