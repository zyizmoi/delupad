//! Small text helpers shared by the modules.

use std::borrow::Cow;

/// True when the text holds at least one letter or number: the only content
/// floor for a read. Empty and symbol-only blocks are never sent.
pub(crate) fn has_alphanumeric(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// True when the words changed: letters and numbers compared in order,
/// everything else ignored. Whitespace presence therefore never counts
/// (scripts written without spaces: inserting one is spacing only), and
/// punctuation-only edits never count either.
pub(crate) fn words_changed(prev: &str, cur: &str) -> bool {
    word_key(prev) != word_key(cur)
}

/// Letters and numbers only, lowercased and quote-folded.
fn word_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| fold(c).to_lowercase())
        .collect()
}

/// True when the text carries a script written without word spaces
/// (CJK, Hangul, Thai): a `/` inside such prose is punctuation, not a path.
pub(crate) fn has_spaceless_script(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c, '\u{0e00}'..='\u{0e7f}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
    })
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        // Dashes of every spelling read as the plain hyphen a model quote uses.
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
        | '\u{2212}' => '-',
        c => c,
    }
}

/// Characters Markdown adds around text; a plain-text quote does not carry them,
/// so the tolerant pass skips them on both sides.
const MARKUP: [char; 5] = ['*', '_', '~', '`', '\\'];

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

/// The tolerant-pass stream for `find_quote`: whitespace collapsed, quotes
/// and dashes folded, markup characters skipped, an ellipsis expanded to
/// the three dots a quote may spell it as. Spans are byte ranges in `s`.
fn quote_stream(s: &str) -> Vec<(char, usize, usize)> {
    let mut out: Vec<(char, usize, usize)> = Vec::new();
    let mut pending: Option<(usize, usize)> = None;
    for (i, c) in s.char_indices() {
        let e = i + c.len_utf8();
        if MARKUP.contains(&c) {
            continue;
        }
        if c.is_whitespace() {
            pending = Some(match pending {
                Some((a, _)) => (a, e),
                None => (i, e),
            });
            continue;
        }
        if let Some((a, b)) = pending.take()
            && !out.is_empty()
        {
            out.push((' ', a, b));
        }
        if c == '\u{2026}' {
            for _ in 0..3 {
                out.push(('.', i, e));
            }
        } else {
            out.push((fold(c), i, e));
        }
    }
    out
}

/// How often `needle` stands in `hay` under the tolerant matching of
/// [`find_quote`] (markup skipped, quotes/dashes folded): the exact count
/// when higher, else the tolerant window count.
pub(crate) fn quote_occurrences(hay: &str, needle: &str) -> usize {
    let needle = needle.trim();
    if needle.is_empty() {
        return 0;
    }
    let exact = hay.match_indices(needle).count();
    let n: Vec<char> = quote_stream(needle).into_iter().map(|t| t.0).collect();
    let h = quote_stream(hay);
    if n.is_empty() || n.len() > h.len() {
        return exact;
    }
    let tolerant = h
        .windows(n.len())
        .filter(|w| w.iter().zip(&n).all(|(a, b)| a.0 == *b))
        .count();
    exact.max(tolerant)
}

/// A quote too short to tell its occurrences apart: under about twelve
/// characters or three words. Repeated short quotes never mark a place.
pub(crate) fn short_quote(needle: &str) -> bool {
    needle.trim().chars().count() < 12 || needle.split_whitespace().count() < 3
}

/// Finds `needle` in `hay`: exact first, then whitespace, quote and dash
/// normalised with markup skipped. Returns the byte range of the match in `hay`.
/// A short quote standing more than once does not match at all (it would
/// mark the wrong copy, starting with a lone "the"); a long repeated quote
/// takes its first place.
pub(crate) fn find_quote(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let mut exact = hay.match_indices(needle);
    if let Some((i, _)) = exact.next() {
        if exact.next().is_some() && short_quote(needle) {
            return None;
        }
        return Some((i, i + needle.len()));
    }
    let n: Vec<char> = quote_stream(needle).into_iter().map(|t| t.0).collect();
    let h = quote_stream(hay);
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    let mut hits = h
        .windows(n.len())
        .filter(|w| w.iter().zip(&n).all(|(a, b)| a.0 == *b))
        .map(|w| (w.first().map_or(0, |t| t.1), w.last().map_or(0, |t| t.2)));
    let first = hits.next()?;
    if hits.next().is_some() && short_quote(needle) {
        return None;
    }
    Some(first)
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

#[cfg(feature = "mock")]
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
#[cfg(feature = "mock")]
fn push_trimmed(s: &str, a: usize, b: usize, out: &mut Vec<(usize, usize)>) {
    let Some(seg) = s.get(a..b) else { return };
    let t = seg.trim();
    if !t.is_empty() {
        let off = a + (seg.len() - seg.trim_start().len());
        out.push((off, off + t.len()));
    }
}

/// Truncates to at most `n` words, keeping paragraph breaks. When the
/// limit cuts a paragraph, the cut lands at the end of its last whole
/// sentence (never mid-sentence) when one fits; with no sentence end in
/// reach it cuts at the word limit.
pub(crate) fn truncate_words(s: &str, n: usize) -> String {
    let mut budget = n;
    let mut out = String::new();
    let mut breaks = 0usize;
    for para in s.split('\n') {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            breaks += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if breaks >= 1 { "\n\n" } else { "\n" });
        }
        breaks = 0;
        if words.len() <= budget {
            budget -= words.len();
            out.push_str(&words.join(" "));
        } else {
            out.push_str(&sentence_cut(&words[..budget].join(" ")));
            break;
        }
        if budget == 0 {
            break;
        }
    }
    out
}

/// The text up to and including its last sentence end (`.`, `?` or `!`
/// followed by a space or the end), or the whole text when there is none.
fn sentence_cut(s: &str) -> String {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut cut: Option<usize> = None;
    for (idx, (byte, c)) in chars.iter().enumerate() {
        if matches!(c, '.' | '?' | '!') {
            let next = chars.get(idx + 1).map(|(_, c)| *c);
            if next.is_none() || next == Some(' ') {
                cut = Some(byte + c.len_utf8());
            }
        }
    }
    cut.map_or_else(|| s.to_owned(), |end| s[..end].to_owned())
}

/// Turns a model's escaped line breaks (the two characters `\` + `n`) into
/// real breaks, outside code fences and inline code. A single break between
/// two word characters stays as written (a path or code fragment), as does
/// one right after a colon (a drive path); a doubled break always converts.
#[must_use]
pub(crate) fn unescape_line_breaks(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut in_fence = false;
    let mut in_code = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            let mut run = 0;
            while i + run < chars.len() && chars[i + run] == '`' {
                run += 1;
            }
            if run >= 3 {
                in_fence = !in_fence;
            } else if !in_fence {
                in_code = !in_code;
            }
            out.extend(std::iter::repeat_n('`', run));
            i += run;
            continue;
        }
        if in_fence || in_code {
            out.push(c);
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == 'n' {
            let mut pairs = 0usize;
            let mut j = i;
            while j + 1 < chars.len() && chars[j] == '\\' && chars[j + 1] == 'n' {
                pairs += 1;
                j += 2;
            }
            let prev = out.chars().last();
            let next = chars.get(j);
            let convert = pairs >= 2
                || prev.is_none()
                || prev == Some(' ')
                || matches!(prev, Some('.' | '!' | '?' | ';' | ')' | '"'))
                || next.is_none()
                || matches!(next, Some(' ' | '.' | '!' | '?' | ',' | ';' | ')'));
            if convert {
                out.extend(std::iter::repeat_n('\n', pairs.min(2)));
            } else {
                out.extend(std::iter::repeat_n('\\', 1));
                out.push('n');
                // Remaining pairs of the run stay literal too.
                for _ in 1..pairs {
                    out.push_str("\\n");
                }
            }
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Drops the `http://` or `https://` scheme from text the model wrote, so a URL in a margin
/// note is never link-shaped. The rest of the URL stays readable (`example.com/x`); the match
/// is ASCII case-insensitive. Quotes are not passed through this: they are the note's own text.
///
/// ```
/// use delu_ai::strip_url_schemes;
/// assert_eq!(&*strip_url_schemes("see https://example.com/a"), "see example.com/a");
/// assert_eq!(&*strip_url_schemes("HTTP://x and http://y"), "x and y");
/// ```
#[must_use]
pub fn strip_url_schemes(s: &str) -> Cow<'_, str> {
    if !s
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"http"))
    {
        return Cow::Borrowed(s);
    }
    // Removing a scheme can join its neighbours into a new one ("hthttp://tp://x"): strip again
    // until none is left. Every pass that strips makes the text shorter, so this ends.
    let mut cur = Cow::Borrowed(s);
    while let Some(next) = strip_once(&cur) {
        cur = Cow::Owned(next);
    }
    cur
}

/// One left-to-right pass of [`strip_url_schemes`]; `None` when there was no scheme to strip.
fn strip_once(s: &str) -> Option<String> {
    const SCHEMES: [&str; 2] = ["https://", "http://"];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut stripped = false;
    loop {
        // ASCII lowercasing keeps every byte offset, so `at` indexes `rest` too.
        let lower = rest.to_ascii_lowercase();
        let found = SCHEMES
            .iter()
            .filter_map(|sc| lower.find(sc).map(|at| (at, sc.len())))
            .min();
        let Some((at, len)) = found else {
            out.push_str(rest);
            return stripped.then_some(out);
        };
        stripped = true;
        out.push_str(rest.get(..at).unwrap_or_default());
        rest = rest.get(at + len..).unwrap_or_default();
    }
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

    #[test]
    fn strips_only_url_schemes() {
        // Mixed case, both schemes, several in one line.
        assert_eq!(
            &*strip_url_schemes("HTTPS://a.example/x http://b.example \u{b7} HtTp://c"),
            "a.example/x b.example \u{b7} c"
        );
        // The word alone, or a scheme with no `//`, is left as it is.
        assert_eq!(
            &*strip_url_schemes("httpstatus and http: notes"),
            "httpstatus and http: notes"
        );
        // C09-06: a scheme formed by removing another is stripped too.
        assert_eq!(
            &*strip_url_schemes("hthttp://tp://evil.example"),
            "evil.example"
        );
        assert_eq!(&*strip_url_schemes("hthttps://tps://hthttp://tp://x"), "x");
        // Nothing to strip keeps the same string (no copy).
        assert!(matches!(strip_url_schemes("plain words"), Cow::Borrowed(_)));
        // A multi-byte character before the scheme does not split a byte index.
        assert_eq!(
            &*strip_url_schemes("\u{2014}see https://x"),
            "\u{2014}see x"
        );
    }
}
