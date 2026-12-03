//! Finding a quote in a text, and comparing two spans of it.

/// A byte range of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl Span {
    /// Intersection over union of two spans, 0 when they do not touch.
    pub(crate) fn iou(self, other: Self) -> f64 {
        let inter = self
            .end
            .min(other.end)
            .saturating_sub(self.start.max(other.start));
        let union = self
            .end
            .max(other.end)
            .saturating_sub(self.start.min(other.start));
        ratio(inter, union).unwrap_or(0.0)
    }
}

/// `num / den`, or `None` when `den` is zero. Counts here are far below `u32::MAX`.
pub(crate) fn ratio(num: usize, den: usize) -> Option<f64> {
    if den == 0 {
        return None;
    }
    let f = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    Some(f(num) / f(den))
}

/// Where `quote` sits in `text`: an exact match, or one that only differs in whitespace.
///
/// Returns `None` for an empty quote or no match.
pub(crate) fn find_span(text: &str, quote: &str) -> Option<Span> {
    let quote = quote.trim();
    if quote.is_empty() {
        return None;
    }
    if let Some(start) = text.find(quote) {
        return Some(Span {
            start,
            end: start + quote.len(),
        });
    }
    let wanted = quote.split_whitespace().collect::<Vec<_>>().join(" ");
    // Text with runs of whitespace collapsed to one space; each byte of it remembers the
    // byte range of the original character or run it came from.
    let mut norm = String::with_capacity(text.len());
    let mut origin: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    let mut run_start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            run_start.get_or_insert(i);
            continue;
        }
        if let Some(s) = run_start.take() {
            norm.push(' ');
            origin.push((s, i));
        }
        norm.push(c);
        origin.extend(std::iter::repeat_n((i, i + c.len_utf8()), c.len_utf8()));
    }
    let at = norm.find(&wanted)?;
    let first = origin.get(at)?;
    let last = origin.get(at + wanted.len() - 1)?;
    Some(Span {
        start: first.0,
        end: last.1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_gives_byte_offsets() {
        let t = "abc def ghi";
        assert_eq!(find_span(t, "def"), Some(Span { start: 4, end: 7 }));
        assert_eq!(find_span(t, "  def "), Some(Span { start: 4, end: 7 }));
    }

    #[test]
    fn whitespace_differences_are_forgiven() {
        let t = "one  two\n three";
        let s = find_span(t, "two three").unwrap();
        assert_eq!(&t[s.start..s.end], "two\n three");
        let s = find_span(t, "one two").unwrap();
        assert_eq!(&t[s.start..s.end], "one  two");
    }

    #[test]
    fn missing_or_empty_quotes_are_not_found() {
        assert_eq!(find_span("abc", "xyz"), None);
        assert_eq!(find_span("abc", "  "), None);
        assert_eq!(find_span("abc", "ABC"), None);
        assert_eq!(find_span("", "a"), None);
    }

    #[test]
    fn unicode_is_kept_whole() {
        let t = "caf\u{e9}  na\u{ef}ve \u{4e2d}\u{6587} text";
        let s = find_span(t, "na\u{ef}ve \u{4e2d}\u{6587}").unwrap();
        assert_eq!(&t[s.start..s.end], "na\u{ef}ve \u{4e2d}\u{6587}");
        let s = find_span(t, "caf\u{e9} na\u{ef}ve").unwrap();
        assert_eq!(&t[s.start..s.end], "caf\u{e9}  na\u{ef}ve");
    }

    #[test]
    fn iou_cases() {
        let a = Span { start: 0, end: 10 };
        assert_eq!(a.iou(a), 1.0);
        assert_eq!(a.iou(Span { start: 10, end: 20 }), 0.0);
        assert_eq!(a.iou(Span { start: 5, end: 15 }), 5.0 / 15.0);
        assert_eq!(a.iou(Span { start: 2, end: 4 }), 0.2);
        assert_eq!(
            Span { start: 3, end: 3 }.iou(Span { start: 3, end: 3 }),
            0.0
        );
    }

    #[test]
    fn ratio_handles_zero() {
        assert_eq!(ratio(1, 0), None);
        assert_eq!(ratio(1, 4), Some(0.25));
    }
}
