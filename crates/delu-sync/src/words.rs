//! Word-level diff: two texts lined up token by token.
//!
//! Tokens are the merge's own ([`crate::diff3::tokens`]: words, whitespace
//! runs, single punctuation characters), so a stretch the word diff calls
//! changed is a stretch the block merge would also see. [`word_diff`] runs
//! per paragraph pair, never on a whole note: past [`MAX_TOKENS`] on either
//! side it returns `None` and the caller falls back to a whole-block
//! treatment. No clock, no randomness; the bound is the size cap.

use similar::{Algorithm, DiffTag, capture_diff_slices};
use std::ops::Range;

use crate::diff3::tokens;

/// Most tokens on one side [`word_diff`] will line up. A paragraph at the
/// glyph-flow cap (480 words) is about 1,000 tokens and its worst case
/// (nothing in common) is 2.2 ms measured; the cost grows with the square,
/// so 2,000 keeps the worst case near 9 ms.
pub const MAX_TOKENS: usize = 2000;

/// How one stretch of a word diff relates the two texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WordKind {
    /// The same tokens on both sides.
    Same,
    /// Only in the older text (`b` is empty).
    Cut,
    /// Only in the newer text (`a` is empty).
    Added,
    /// Tokens on both sides, different.
    Replaced,
}

/// One stretch of a word diff. Ranges are byte ranges into the two inputs:
/// joining every `a` range in order gives the first text, every `b` range
/// the second, on character boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordOp {
    /// How this stretch relates the two texts.
    pub kind: WordKind,
    /// Byte range into the older text.
    pub a: Range<usize>,
    /// Byte range into the newer text.
    pub b: Range<usize>,
}

/// Byte ranges of one text's diff tokens, tiling the text end to end.
///
/// ```
/// use delu_sync::word_token_ranges;
/// assert_eq!(word_token_ranges("hi, there"), vec![0..2, 2..3, 3..4, 4..9]);
/// ```
pub fn word_token_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for tok in tokens(text) {
        out.push(start..start + tok.len());
        start += tok.len();
    }
    out
}

/// Lines the two texts up token by token. `None` when either side is over
/// [`MAX_TOKENS`]. The ops cover both inputs end to end, in order, and
/// adjacent changed stretches are one op: `Cut` and `Added` side by side
/// (in either order) become `Replaced`.
///
/// ```
/// use delu_sync::{WordKind, word_diff};
/// let a = "the cat sat";
/// let b = "the dog sat";
/// let ops = word_diff(a, b).expect("a small text");
/// let kinds: Vec<WordKind> = ops.iter().map(|op| op.kind).collect();
/// assert_eq!(kinds, vec![WordKind::Same, WordKind::Replaced, WordKind::Same]);
/// let joined: String = ops.iter().map(|op| &a[op.a.clone()]).collect();
/// assert_eq!(joined, a);
/// ```
pub fn word_diff(a: &str, b: &str) -> Option<Vec<WordOp>> {
    let (ta, tb) = (tokens(a), tokens(b));
    if ta.len() > MAX_TOKENS || tb.len() > MAX_TOKENS {
        return None;
    }
    // Byte offset where each token starts, plus the end sentinel.
    let starts = |toks: &[&str], len: usize| -> Vec<usize> {
        let mut v = Vec::with_capacity(toks.len() + 1);
        let mut at = 0;
        for t in toks {
            v.push(at);
            at += t.len();
        }
        v.push(len);
        v
    };
    let (sa, sb) = (starts(&ta, a.len()), starts(&tb, b.len()));
    let byte = |s: &[usize], r: Range<usize>| s[r.start]..s[r.end];

    let mut out: Vec<WordOp> = Vec::new();
    // Token-index cursors. similar's empty-side ranges on Delete/Insert ops
    // are anchored at the other side's index, not the running one, so an
    // empty range takes its byte place from the cursor, never from the op.
    let (mut ia, mut ib) = (0usize, 0usize);
    for op in capture_diff_slices(Algorithm::Myers, &ta, &tb) {
        let (oa, ob) = (op.old_range(), op.new_range());
        let (kind, ar, br) = match op.tag() {
            DiffTag::Equal => (WordKind::Same, byte(&sa, ia..oa.end), byte(&sb, ib..ob.end)),
            DiffTag::Delete => (WordKind::Cut, byte(&sa, ia..oa.end), byte(&sb, ib..ib)),
            DiffTag::Insert => (WordKind::Added, byte(&sa, ia..ia), byte(&sb, ib..ob.end)),
            DiffTag::Replace => (
                WordKind::Replaced,
                byte(&sa, ia..oa.end),
                byte(&sb, ib..ob.end),
            ),
        };
        if op.tag() != DiffTag::Insert {
            ia = oa.end;
        }
        if op.tag() != DiffTag::Delete {
            ib = ob.end;
        }
        match out.last_mut() {
            // One run of equal tokens; Myers already groups these, kept so
            // the tiling invariant does not depend on that grouping.
            Some(last) if last.kind == WordKind::Same && kind == WordKind::Same => {
                last.a.end = ar.end;
                last.b.end = br.end;
            }
            // A changed run: deletes and inserts with no equal token between
            // them are one replacement (or a pure cut/add when one side of
            // the run is empty).
            Some(last) if last.kind != WordKind::Same && kind != WordKind::Same => {
                last.a.end = ar.end;
                last.b.end = br.end;
                last.kind = if last.a.is_empty() {
                    WordKind::Added
                } else if last.b.is_empty() {
                    WordKind::Cut
                } else {
                    WordKind::Replaced
                };
            }
            _ => out.push(WordOp { kind, a: ar, b: br }),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ops tile both inputs end to end, on char boundaries, and no two
    /// neighbours are the same kind.
    fn assert_tiles(a: &str, b: &str) {
        let ops = word_diff(a, b).expect("within the cap");
        let (mut ia, mut ib) = (0..0, 0..0);
        let mut joined_a = String::new();
        let mut joined_b = String::new();
        for (n, op) in ops.iter().enumerate() {
            assert_eq!(op.a.start, ia.end, "a gap before op {n} in {a:?} -> {b:?}");
            assert_eq!(op.b.start, ib.end, "b gap before op {n} in {a:?} -> {b:?}");
            assert!(a.is_char_boundary(op.a.start) && a.is_char_boundary(op.a.end));
            assert!(b.is_char_boundary(op.b.start) && b.is_char_boundary(op.b.end));
            match op.kind {
                WordKind::Same => {
                    assert_eq!(op.a.len(), op.b.len(), "same op {n} differs in length");
                    assert_eq!(&a[op.a.clone()], &b[op.b.clone()]);
                }
                WordKind::Cut => assert!(op.b.is_empty()),
                WordKind::Added => assert!(op.a.is_empty()),
                WordKind::Replaced => {
                    assert!(!op.a.is_empty() && !op.b.is_empty());
                }
            }
            if n > 0 {
                assert_ne!(ops[n - 1].kind, op.kind, "unmerged neighbours at {n}");
            }
            ia = op.a.clone();
            ib = op.b.clone();
            joined_a.push_str(&a[op.a.clone()]);
            joined_b.push_str(&b[op.b.clone()]);
        }
        assert_eq!(ia.end, a.len(), "a not covered to the end");
        assert_eq!(ib.end, b.len(), "b not covered to the end");
        assert_eq!(joined_a, a);
        assert_eq!(joined_b, b);
        let _ = (ia, ib);
    }

    #[test]
    fn fixed_cases_tile() {
        let cases: &[(&str, &str)] = &[
            ("", ""),
            ("same text", "same text"),
            ("the cat sat", "the dog sat"),
            ("one two three", "one three"),
            ("one three", "one two three"),
            ("", "filled"),
            ("filled", ""),
            ("a  b\n\nc,d.", "a b\nc, d!"),
            ("word", "words"),
            ("**bold** move", "bold move"),
        ];
        for &(a, b) in cases {
            assert_tiles(a, b);
        }
    }

    #[test]
    fn kinds_for_a_replacement() {
        let ops = word_diff("the cat sat", "the dog sat").unwrap();
        let kinds: Vec<WordKind> = ops.iter().map(|o| o.kind).collect();
        assert_eq!(
            kinds,
            vec![WordKind::Same, WordKind::Replaced, WordKind::Same]
        );
        assert_eq!(ops[1].a, 4..7);
        assert_eq!(ops[1].b, 4..7);
    }

    #[test]
    fn unicode_cjk_and_emoji_tile() {
        assert_tiles("你好世界，今天怎么样", "你好吗，今天很好。");
        assert_tiles("a ✅ b 🎉 c", "a ✅ x 🎉🎉 c");
        assert_tiles("café — naïve…", "über — naïve…!");
        assert_tiles("日本語のテキストです", "日本語の文章です");
    }

    #[test]
    fn token_ranges_tile_and_match_the_merge_tokens() {
        for s in ["", "a", "hi,  there\n…", "你好 ✅ x9_"] {
            let ranges = word_token_ranges(s);
            let joined: String = ranges.iter().map(|r| &s[r.clone()]).collect();
            assert_eq!(joined, s);
            assert_eq!(ranges.len(), tokens(s).len());
        }
        assert_eq!(word_token_ranges("hi, there"), vec![0..2, 2..3, 3..4, 4..9]);
    }

    #[test]
    fn none_past_the_cap() {
        // "a " is two tokens; 1001 repeats are past MAX_TOKENS.
        let big = "a ".repeat(MAX_TOKENS / 2 + 1);
        assert_eq!(word_diff(&big, "x"), None);
        assert_eq!(word_diff("x", &big), None);
        // Exactly at the cap still diffs.
        let at = "a ".repeat(MAX_TOKENS / 2);
        assert!(word_diff(&at, &at).is_some());
    }

    /// Tiny deterministic PRNG (splitmix64 one-liner): the crate takes no
    /// randomness outside tests, and a seeded generator keeps failures
    /// reproducible.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(0xBF58_476D_1CE4_E5B9);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n.max(1) as u64).unwrap_or(0)
        }
    }

    #[test]
    fn seeded_random_edits_tile() {
        const PIECES: &[&str] = &[
            "alpha", " ", "beta", ",", "gamma", "  ", "delta", "。", "x9", "\n", "✅", "! ",
        ];
        let mut rng = Lcg(0x5EED_2026);
        for round in 0..2000 {
            let mut toks: Vec<&str> = (0..rng.below(40))
                .map(|_| PIECES[rng.below(PIECES.len())])
                .collect();
            let a: String = toks.concat();
            // A few random edits make b.
            for _ in 0..rng.below(5) {
                if toks.is_empty() {
                    break;
                }
                match rng.below(3) {
                    0 => {
                        let at = rng.below(toks.len());
                        toks.remove(at);
                    }
                    1 => {
                        let at = rng.below(toks.len() + 1);
                        toks.insert(at, PIECES[rng.below(PIECES.len())]);
                    }
                    _ => {
                        let at = rng.below(toks.len());
                        toks[at] = PIECES[rng.below(PIECES.len())];
                    }
                }
            }
            let b: String = toks.concat();
            assert_tiles(&a, &b);
            let _ = round;
        }
    }

    /// A paragraph at the glyph-flow cap: 480 words. `rewritten` of them
    /// (spread out) differ on side b.
    fn cap_paragraph(rewritten: usize, disjoint: bool) -> (String, String) {
        let word = |side: u8, i: usize| {
            let differs = disjoint || (rewritten > 0 && i.is_multiple_of(480 / rewritten.max(1)));
            if differs {
                format!("s{side}w{i}")
            } else {
                format!("w{i}")
            }
        };
        let join = |side: u8| -> String {
            (0..480)
                .map(|i| word(side, i))
                .collect::<Vec<_>>()
                .join(" ")
        };
        (join(0), join(1))
    }

    /// The §5 budget: at most 2.5 ms for a paragraph pair at the glyph-flow
    /// cap. Timed in release (`--release --ignored`); debug timings are not
    /// a verdict.
    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "ignored perf test times the diff; test-only code, never in the wasm build"
    )]
    #[ignore = "perf: run in release"]
    fn word_diff_at_the_cap_within_budget() {
        use std::time::Instant;
        for (rewritten, disjoint) in [(48usize, false), (240, false), (0, true)] {
            let (a, b) = cap_paragraph(rewritten, disjoint);
            let run = || word_diff(&a, &b).expect("at the cap");
            run();
            let mut best = std::time::Duration::MAX;
            for _ in 0..20 {
                let t = Instant::now();
                run();
                best = best.min(t.elapsed());
            }
            assert!(
                best <= std::time::Duration::from_micros(2500),
                "{rewritten} rewritten, disjoint={disjoint}: {best:?} over 2.5 ms"
            );
        }
    }
}
