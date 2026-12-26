//! Char-level text helpers shared by anchoring code.

use std::ops::Range;

/// Safe sub-slice: empty when the range is invalid.
pub(crate) fn slice(c: &[char], a: usize, b: usize) -> &[char] {
    c.get(a..b).unwrap_or_default()
}

/// Folds one char for loose comparison: lower case, any whitespace to a space,
/// curly quotes and dashes to ASCII.
pub(crate) fn fold_char(ch: char) -> char {
    match ch {
        c if c.is_whitespace() => ' ',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        '\u{2013}' | '\u{2014}' => '-',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

/// The length of the hard line break at `c[i]`: `<br>` (`<br/>`), or a backslash at a line's end
/// with the next line's indentation and quote markers. An escaped one is words.
fn break_at(c: &[char], i: usize) -> Option<usize> {
    let escapes = slice(c, 0, i)
        .iter()
        .rev()
        .take_while(|&&x| x == '\\')
        .count();
    if escapes % 2 == 1 {
        return None;
    }
    let is = |j: usize, want: char| c.get(j).is_some_and(|x| x.eq_ignore_ascii_case(&want));
    let mut j = i + 1;
    match c.get(i)? {
        '<' if is(j, 'b') && is(j + 1, 'r') => {
            j += 2;
            while is(j, ' ') {
                j += 1;
            }
            if is(j, '/') {
                j += 1;
            }
            is(j, '>').then_some(j + 1 - i)
        }
        '\\' => {
            if is(j, '\r') {
                j += 1;
            }
            if !is(j, '\n') {
                return None;
            }
            j += 1;
            while matches!(c.get(j), Some(' ' | '\t' | '>')) {
                j += 1;
            }
            Some(j - i)
        }
        _ => None,
    }
}

/// `c` with each hard line break as one `\n`, and for each char the original `[start, end)` it
/// came from. The app anchors on a break spelled `<br>`; a file is saved with a backslash.
fn unbreak(c: &[char]) -> (Vec<char>, Vec<(usize, usize)>) {
    let mut out = Vec::with_capacity(c.len());
    let mut spans = Vec::with_capacity(c.len());
    let mut i = 0;
    while let Some(&ch) = c.get(i) {
        let (ch, len) = match break_at(c, i) {
            Some(len) => ('\n', len),
            None => (ch, 1),
        };
        out.push(ch);
        spans.push((i, i + len));
        i += len;
    }
    (out, spans)
}

/// Folds text and collapses whitespace runs, hard line breaks among them, to one space. Returns
/// the folded chars and, for each, the original `[start, end)` char span it came from.
pub(crate) fn normalize(c: &[char]) -> (Vec<char>, Vec<(usize, usize)>) {
    let (c, from) = unbreak(c);
    let mut out = Vec::with_capacity(c.len());
    let mut spans = Vec::with_capacity(c.len());
    let mut it = c.iter().copied().enumerate().peekable();
    while let Some((i, ch)) = it.next() {
        let mut end = i + 1;
        if ch.is_whitespace() {
            while let Some(&(j, n)) = it.peek() {
                if !n.is_whitespace() {
                    break;
                }
                end = j + 1;
                it.next();
            }
        }
        out.push(fold_char(ch));
        spans.push((from[i].0, from[end - 1].1));
    }
    (out, spans)
}

/// Start offsets of every (possibly overlapping) occurrence of `needle` in `hay`.
pub(crate) fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() {
        return Vec::new();
    }
    hay.windows(needle.len())
        .enumerate()
        .filter_map(|(i, w)| (w == needle).then_some(i))
        .collect()
}

/// Finds `needle` after normalising both sides; returns original char ranges.
pub(crate) fn find_normalized(hay: &[char], needle: &[char]) -> Vec<(usize, usize)> {
    let (h, spans) = normalize(hay);
    let (mut n, _) = normalize(needle);
    while n.first() == Some(&' ') {
        n.remove(0);
    }
    while n.last() == Some(&' ') {
        n.pop();
    }
    find_all(&h, &n)
        .into_iter()
        .filter_map(|i| {
            let first = spans.get(i)?;
            let last = spans.get(i + n.len() - 1)?;
            Some((first.0, last.1))
        })
        .collect()
}

/// Char ranges of every block (run of non-blank lines) in `text`, in order.
pub(crate) fn block_ranges(text: &str) -> Vec<Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut lines: Vec<(usize, usize, bool)> = Vec::new();
    let mut start = 0;
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '\n' {
            lines.push((
                start,
                i,
                slice(&chars, start, i).iter().all(|x| x.is_whitespace()),
            ));
            start = i + 1;
        }
    }
    lines.push((
        start,
        chars.len(),
        slice(&chars, start, chars.len())
            .iter()
            .all(|x| x.is_whitespace()),
    ));
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines.get(i).is_some_and(|l| l.2) {
            i += 1;
            continue;
        }
        let lo = lines.get(i).map_or(0, |l| l.0);
        let mut hi = i;
        while lines.get(hi + 1).is_some_and(|l| !l.2) {
            hi += 1;
        }
        let end = lines.get(hi).map_or(lo, |l| l.1);
        out.push(lo..end);
        i = hi + 1;
    }
    out
}

/// `s` with every whitespace character removed.
pub(crate) fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Char range of the block (run of non-blank lines) containing `pos`.
fn block_range(c: &[char], pos: usize) -> (usize, usize) {
    let pos = pos.min(c.len());
    // (start, end, blank) per line; `end` excludes the newline.
    let mut lines: Vec<(usize, usize, bool)> = Vec::new();
    let mut start = 0;
    for (i, &ch) in c.iter().enumerate() {
        if ch == '\n' {
            lines.push((
                start,
                i,
                slice(c, start, i).iter().all(|x| x.is_whitespace()),
            ));
            start = i + 1;
        }
    }
    lines.push((
        start,
        c.len(),
        slice(c, start, c.len()).iter().all(|x| x.is_whitespace()),
    ));
    let Some(idx) = lines.iter().position(|l| pos <= l.1) else {
        return (pos, pos);
    };
    if lines.get(idx).is_none_or(|l| l.2) {
        return (pos, pos);
    }
    let mut lo = idx;
    while lo > 0 && lines.get(lo - 1).is_some_and(|l| !l.2) {
        lo -= 1;
    }
    let mut hi = idx;
    while lines.get(hi + 1).is_some_and(|l| !l.2) {
        hi += 1;
    }
    (
        lines.get(lo).map_or(pos, |l| l.0),
        lines.get(hi).map_or(pos, |l| l.1),
    )
}

/// Hash of the block (paragraph) containing char offset `pos`, as `"fnv1a:<16 hex>"`.
///
/// A block is a run of non-blank lines. Surrounding whitespace is ignored, and a hard line
/// break counts the same written as a backslash or as `<br>`. The hash is deterministic across
/// platforms. A `pos` on a blank line hashes the empty string.
///
/// ```
/// use delu_annot::block_hash;
/// let a = block_hash("One.\n\nTwo here.", 8);
/// assert_eq!(a, block_hash("Zero.\n\nTwo here.", 9));
/// assert_ne!(a, block_hash("One.\n\nTwo there.", 8));
/// assert_eq!(block_hash("One<br>two", 0), block_hash("One\\\ntwo", 0));
/// ```
#[must_use]
pub fn block_hash(text: &str, pos: usize) -> String {
    hash_of(&block_at(text, pos))
}

/// [`block_hash`] of a block already cut out of its note, as [`block_ranges`] cuts it.
pub(crate) fn hash_of(block: &str) -> String {
    fnv(&br_spelled(block.trim()))
}

/// [`same_block`] for a block already cut out of its note.
pub(crate) fn is_hash_of(stored: &str, block: &str) -> bool {
    hash_of(block) == stored || fnv(block.trim()) == stored
}

/// Whether the block at `pos` is the one `stored` was taken from. (Earlier builds hashed a
/// backslash at a line's end as written, which a code block may hold.)
///
/// ```
/// use delu_annot::{block_hash, same_block};
/// assert!(same_block(&block_hash("Two here.", 0), "Two here.", 0));
/// assert!(!same_block(&block_hash("Two here.", 0), "Two there.", 0));
/// ```
#[must_use]
pub fn same_block(stored: &str, text: &str, pos: usize) -> bool {
    is_hash_of(stored, &block_at(text, pos))
}

fn block_at(text: &str, pos: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (s, e) = block_range(&chars, pos);
    let block: String = slice(&chars, s, e).iter().collect();
    block.trim().to_string()
}

/// `block` with each backslash line break as `<br>`, the next line's indentation and quote
/// markers gone with it.
fn br_spelled(block: &str) -> String {
    let mut out = String::with_capacity(block.len());
    let mut lines = block.split('\n').peekable();
    let mut joined = false;
    while let Some(line) = lines.next() {
        let line = if joined {
            line.trim_start_matches([' ', '\t', '>'])
        } else {
            line
        };
        let bare = line.strip_suffix('\r').unwrap_or(line);
        let slashes = bare.len() - bare.trim_end_matches('\\').len();
        joined = slashes % 2 == 1 && lines.peek().is_some();
        if joined {
            out.push_str(&bare[..bare.len() - 1]);
            out.push_str("<br>");
        } else {
            out.push_str(line);
            if lines.peek().is_some() {
                out.push('\n');
            }
        }
    }
    out
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("fnv1a:{h:016x}")
}

/// Every place `quote` stands in `text` as written; if none, every place it stands with a hard
/// line break read the same as `<br>` or as a backslash. Char ranges in `text`, in order and
/// without overlaps.
///
/// ```
/// use delu_annot::quote_spans;
/// assert_eq!(quote_spans("one\\\ntwo", "one<br>two"), [(0, 8)]);
/// assert!(quote_spans("one two", "one<br>two").is_empty());
/// ```
#[must_use]
pub fn quote_spans(text: &str, quote: &str) -> Vec<(usize, usize)> {
    // (only a quote with a break in it can stand where its own bytes do not)
    if quote.is_empty() || (!quote.contains(['<', '\\']) && !text.contains(quote)) {
        return Vec::new();
    }
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    let (hay, needle) = (chars(text), chars(quote));
    let apart = |spans: Vec<(usize, usize)>| {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for span in spans {
            if out.last().is_none_or(|&(_, end)| end <= span.0) {
                out.push(span);
            }
        }
        out
    };
    let verbatim = find_all(&hay, &needle);
    if !verbatim.is_empty() {
        return apart(
            verbatim
                .into_iter()
                .map(|i| (i, i + needle.len()))
                .collect(),
        );
    }
    let (hay, from) = unbreak(&hay);
    let (needle, _) = unbreak(&needle);
    let spans = find_all(&hay, &needle)
        .into_iter()
        .filter_map(|i| Some((from.get(i)?.0, from.get(i + needle.len() - 1)?.1)))
        .collect();
    apart(spans)
}

/// Finds an AI-supplied `quote` in `text`: exact match first, then a match ignoring case,
/// whitespace differences and curly quotes/dashes. Returns the char range of the first match.
///
/// ```
/// use delu_annot::quote_in_text;
/// let text = "The  “quick” brown fox";
/// assert_eq!(quote_in_text(text, "brown fox"), Some((13, 22)));
/// assert_eq!(quote_in_text(text, "the \"quick\" brown"), Some((0, 18)));
/// assert_eq!(quote_in_text(text, "missing"), None);
/// ```
#[must_use]
pub fn quote_in_text(text: &str, quote: &str) -> Option<(usize, usize)> {
    let q = quote.trim();
    if q.is_empty() {
        return None;
    }
    if let Some(b) = text.find(q) {
        let start = text.get(..b)?.chars().count();
        return Some((start, start + q.chars().count()));
    }
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = q.chars().collect();
    find_normalized(&hay, &needle).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_exact_and_normalised() {
        assert_eq!(quote_in_text("héllo wörld", "wörld"), Some((6, 11)));
        assert_eq!(quote_in_text("a  b\nc", "A B C"), Some((0, 6)));
        assert_eq!(quote_in_text("it\u{2019}s fine", "it's fine"), Some((0, 9)));
        assert_eq!(quote_in_text("x", ""), None);
        assert_eq!(quote_in_text("x", "   "), None);
        assert_eq!(quote_in_text("", "x"), None);
    }

    #[test]
    fn a_break_reads_the_same_in_every_spelling() {
        for text in [
            "one\\\ntwo",
            "one\\\r\ntwo",
            "- one\\\n  two",
            "> one\\\n> two",
            "one<br>two",
            "one<BR />two",
        ] {
            for quote in ["one<br>two", "one\\\ntwo"] {
                let at = text.chars().position(|c| c == 'o').unwrap_or(0);
                let end = text.trim_end().chars().count();
                assert_eq!(quote_spans(text, quote), [(at, end)], "{quote:?} {text:?}");
                assert_eq!(
                    quote_in_text(text, quote),
                    Some((at, end)),
                    "{quote:?} {text:?}"
                );
            }
        }
        // An escaped `<br>` or backslash is words, and no break.
        for text in ["one\\<br>two", "one\\\\\ntwo", "one two"] {
            assert_eq!(quote_spans(text, "one<br>two"), [], "{text:?}");
        }
        assert_eq!(quote_spans("ls \\\n-l", "ls \\"), [(0, 4)]);
    }

    #[test]
    fn quote_with_emoji_counts_chars() {
        assert_eq!(quote_in_text("😀😀 go", "go"), Some((3, 5)));
    }

    #[test]
    fn block_hash_ignores_other_blocks() {
        let a = block_hash("A\n\nB b b\nline2\n\nC", 4);
        let b = block_hash("zzz\n\nB b b\nline2\n\nC!", 6);
        assert_eq!(a, b);
        assert!(a.starts_with("fnv1a:"));
        assert_eq!(block_hash("A\n\n\nB", 2), block_hash("", 0));
    }

    #[test]
    fn block_hash_out_of_range_is_safe() {
        // past the end is the end
        assert_eq!(block_hash("abc", 99), block_hash("abc", 3));
        assert_eq!(block_hash("", 5), block_hash("", 0));
    }
}
