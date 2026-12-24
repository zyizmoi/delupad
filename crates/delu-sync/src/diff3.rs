//! Generic three-way merge over sequences of string pieces (blocks or words).

use similar::algorithms::{self, Capture, Replace};
use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices};
use std::collections::HashSet;
use std::ops::Range;

/// A stretch of merged output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chunk<'a> {
    /// Merged without conflict.
    Clean(Vec<&'a str>),
    /// Both sides changed the same stretch of the base differently.
    Conflict {
        base: Vec<&'a str>,
        ours: Vec<&'a str>,
        theirs: Vec<&'a str>,
    },
}

/// One side's change: a base range replaced by a range of the new sequence.
pub(crate) struct Hunk {
    base: Range<usize>,
    new: Range<usize>,
}

/// The most slice-diff cells `hunks` will walk on a trimmed middle. Past this
/// the middle is one replace hunk: the merge then falls back to anchoring or
/// per-unit pairs instead of a quadratic Myers run (review H4, §9 budgets).
/// The bound is checked after trimming the common prefix/suffix, so a huge
/// sequence with one small edit diffs only its tiny middle (fallback spec §4).
const MAX_DIFF_CELLS: usize = 4_000_000;

/// The trimmed ends of `side` against `base`: `(common prefix, common suffix)`
/// lengths both sides share with the base.
fn trimmed_ends(base: &[&str], side: &[&str]) -> (usize, usize) {
    let prefix = base
        .iter()
        .zip(side.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = base
        .iter()
        .rev()
        .zip(side.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(base.len() - prefix)
        .min(side.len() - prefix);
    (prefix, suffix)
}

/// For each base unit, the side unit that is the same, from the pairwise diff
/// (fallback spec §4 step 5): never by counting. Past the cell bound the
/// trimmed middle is anchored on unique units (patience style) and narrowed
/// between anchors; a middle with too few anchors matches nothing, so its units
/// are never treated as edits of each other (review R3-H1, R5-H1).
pub(crate) fn align(base: &[&str], side: &[&str]) -> Vec<Option<usize>> {
    let mut map = vec![None; base.len()];
    let mut same = |b: usize, s: usize| {
        if let Some(m) = map.get_mut(b) {
            *m = Some(s);
        }
    };
    let mut stack = vec![(0, base.len(), 0, side.len())];
    while let Some((b0, b1, s0, s1)) = stack.pop() {
        let (mb, ms) = (
            base.get(b0..b1).unwrap_or_default(),
            side.get(s0..s1).unwrap_or_default(),
        );
        let (pre, suf) = trimmed_ends(mb, ms);
        for k in 0..pre {
            same(b0 + k, s0 + k);
        }
        let (mb0, mb1, ms0, ms1) = (b0 + pre, b1 - suf, s0 + pre, s1 - suf);
        for k in 0..suf {
            same(mb1 + k, ms1 + k);
        }
        if mb0 >= mb1 || ms0 >= ms1 {
            continue;
        }
        let (base_part, side_part) = (
            base.get(mb0..mb1).unwrap_or_default(),
            side.get(ms0..ms1).unwrap_or_default(),
        );
        // With no unit on both sides there is nothing to match, and the diff
        // would walk every cell to find that out.
        let have: HashSet<&str> = base_part.iter().copied().collect();
        if !side_part.iter().any(|unit| have.contains(unit)) {
            continue;
        }
        if base_part.len().saturating_mul(side_part.len()) <= MAX_DIFF_CELLS {
            let (mut b, mut s) = (0, 0);
            for h in hunks(base_part, side_part) {
                for k in 0..h.base.start - b {
                    same(mb0 + b + k, ms0 + s + k);
                }
                (b, s) = (h.base.end, h.new.end);
            }
            for k in 0..base_part.len() - b {
                same(mb0 + b + k, ms0 + s + k);
            }
            continue;
        }
        let anchors = anchor_pairs(base_part, side_part);
        if anchors.is_empty() || anchors.len() * 20 < base_part.len() {
            continue;
        }
        let (mut pb, mut ps) = (mb0, ms0);
        for (ab, as_) in anchors {
            let (ab, as_) = (mb0 + ab, ms0 + as_);
            same(ab, as_);
            stack.push((pb, ab, ps, as_));
            pb = ab + 1;
            ps = as_ + 1;
        }
        stack.push((pb, mb1, ps, ms1));
    }
    map
}

/// Alphanumeric merge tokens: the units the word merge itself sees (CJK text
/// segments between punctuation, Latin words, numbers), so overlap evidence
/// matches what composing would produce (R6-M1).
fn alnum_tokens(s: &str) -> Vec<&str> {
    tokens(s)
        .into_iter()
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .collect()
}

/// Whether `side` reads as a revision of `base`: at least 60% of the smaller
/// distinct alphanumeric token set is shared, or the first tokens match
/// (case-insensitively) with at least one shared token. Units failing this
/// are replacements, not edits.
pub(crate) fn word_overlap(base: &str, side: &str) -> bool {
    let (mut bw, mut sw) = (alnum_tokens(base), alnum_tokens(side));
    if bw.is_empty() || sw.is_empty() {
        return false;
    }
    let first_match = bw
        .first()
        .zip(sw.first())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    bw.sort_unstable();
    bw.dedup();
    sw.sort_unstable();
    sw.dedup();
    let need = bw.len().min(sw.len()).saturating_mul(3).div_ceil(5);
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < bw.len() && j < sw.len() {
        match bw[i].cmp(sw[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                if shared >= need || (first_match && shared >= 1) {
                    return true;
                }
                i += 1;
                j += 1;
            }
        }
        if !first_match && shared + (bw.len() - i).min(sw.len() - j) < need {
            return false;
        }
    }
    if shared * 5 >= bw.len().min(sw.len()) * 3 || (first_match && shared >= 1) {
        return true;
    }
    // A whole shared line (e.g. an unchanged list item inside a changed list
    // block) also evidences correspondence. Bounded work for huge blocks.
    let (bl, sl): (Vec<&str>, Vec<&str>) = (base.lines().collect(), side.lines().collect());
    bl.len() <= 64 && sl.len() <= 64 && bl.iter().any(|l| !l.trim().is_empty() && sl.contains(l))
}

/// Anchor pairs for patience-style narrowing: occurrence-rank matches (the
/// k-th occurrence of a unit in the base with the k-th in the side — unique
/// units are rank 0), joined by a longest increasing run over side positions.
pub(crate) fn anchor_pairs(base: &[&str], side: &[&str]) -> Vec<(usize, usize)> {
    use std::collections::HashMap;
    let mut side_pos: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, x) in side.iter().enumerate() {
        side_pos.entry(*x).or_default().push(j);
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut cand: Vec<(usize, usize)> = Vec::new();
    for (i, &x) in base.iter().enumerate() {
        let rank = seen.entry(x).or_insert(0);
        if let Some(&sj) = side_pos.get(x).and_then(|v| v.get(*rank)) {
            cand.push((i, sj));
        }
        *rank += 1;
    }
    let mut piles: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; cand.len()];
    for (idx, &(_, sj)) in cand.iter().enumerate() {
        let pile = piles.partition_point(|&pi| cand[pi].1 < sj);
        prev[idx] = if pile > 0 {
            piles.get(pile - 1).copied()
        } else {
            None
        };
        if pile == piles.len() {
            piles.push(idx);
        } else {
            piles[pile] = idx;
        }
    }
    let mut out = Vec::new();
    let mut cur = piles.last().copied();
    while let Some(ci) = cur {
        out.push(cand[ci]);
        cur = prev[ci];
    }
    out.reverse();
    out
}

pub(crate) fn hunks(base: &[&str], new: &[&str]) -> Vec<Hunk> {
    let (prefix, suffix) = trimmed_ends(base, new);
    let (bend, nend) = (base.len() - suffix, new.len() - suffix);
    let (mid_b, mid_n) = (
        base.get(prefix..bend).unwrap_or_default(),
        new.get(prefix..nend).unwrap_or_default(),
    );
    if mid_b.is_empty() && mid_n.is_empty() {
        return Vec::new();
    }
    if mid_b.len().saturating_mul(mid_n.len()) > MAX_DIFF_CELLS {
        return vec![Hunk {
            base: prefix..bend,
            new: prefix..nend,
        }];
    }
    let whole = |out: Vec<Hunk>| consistent(base, new, &out).then_some(out);
    whole(joined(
        capture_diff_slices(Algorithm::Myers, mid_b, mid_n),
        prefix,
    ))
    // `similar`'s tidying pass can shift one change over another where
    // items repeat (blank lines, spaces): take Myers as it comes then.
    .or_else(|| {
        let mut ops = Replace::new(Capture::new());
        let (b, n) = (0..mid_b.len(), 0..mid_n.len());
        let done = algorithms::diff(Algorithm::Myers, &mut ops, mid_b, b, mid_n, n);
        done.ok()
            .and_then(|()| whole(joined(ops.into_inner().into_ops(), prefix)))
    })
    .unwrap_or_else(|| {
        vec![Hunk {
            base: prefix..bend,
            new: prefix..nend,
        }]
    })
}

/// The changes among `ops`, neighbours joined, moved along by `offset`.
fn joined(ops: Vec<DiffOp>, offset: usize) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    for op in ops {
        if op.tag() == DiffTag::Equal {
            continue;
        }
        let (b, n) = (
            op.old_range().start + offset..op.old_range().end + offset,
            op.new_range().start + offset..op.new_range().end + offset,
        );
        match out.last_mut() {
            Some(last) if last.base.end == b.start => {
                last.base.end = b.end;
                last.new.end = n.end;
            }
            _ => out.push(Hunk { base: b, new: n }),
        }
    }
    out
}

/// Whether the changes are in order and what lies between them is the same on
/// both sides.
fn consistent(base: &[&str], new: &[&str], hunks: &[Hunk]) -> bool {
    let (mut b, mut n) = (0, 0);
    for h in hunks {
        let same = base.get(b..h.base.start);
        if same.is_none() || same != new.get(n..h.new.start) {
            return false;
        }
        (b, n) = (h.base.end, h.new.end);
    }
    base.get(b..).is_some() && base.get(b..) == new.get(n..)
}

fn slice<'a, 'b>(v: &'b [&'a str], r: Range<usize>) -> &'b [&'a str] {
    v.get(r).unwrap_or_default()
}

/// One side's version of `base[start..end]`.
fn render<'a>(
    base: &[&'a str],
    side: &[&'a str],
    hunks: &[Hunk],
    start: usize,
    end: usize,
) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = start;
    for h in hunks {
        out.extend_from_slice(slice(base, pos..h.base.start));
        out.extend_from_slice(slice(side, h.new.clone()));
        pos = h.base.end;
    }
    out.extend_from_slice(slice(base, pos..end));
    out
}

/// Three-way merge of piece sequences. Changes that touch or overlap are a conflict
/// unless both sides made the same change — with one exception (sync-no-conflicts
/// §3.3): a group where both sides only inserted at the same base anchor never
/// conflicts. When one inserted sequence is a prefix of the other the longer wins;
/// otherwise both are kept, the side first in device-name order first (`ours_first`
/// is worked out from the names by [`merge_words`]).
pub(crate) fn merge3<'a>(
    base: &[&'a str],
    ours: &[&'a str],
    theirs: &[&'a str],
    ours_first: bool,
) -> Vec<Chunk<'a>> {
    if ours == theirs || theirs == base {
        return vec![Chunk::Clean(ours.to_vec())];
    }
    if ours == base {
        return vec![Chunk::Clean(theirs.to_vec())];
    }
    let (ha, hb) = (hunks(base, ours), hunks(base, theirs));
    let (mut i, mut j, mut pos) = (0, 0, 0);
    let mut chunks = Vec::new();
    let mut clean: Vec<&'a str> = Vec::new();
    loop {
        let (start, mut end, mut ai, mut bj);
        match (ha.get(i), hb.get(j)) {
            (None, None) => break,
            (Some(a), Some(b)) if b.base.start < a.base.start => {
                (start, end, ai, bj) = (b.base.start, b.base.end, i, j + 1);
            }
            (Some(a), _) => (start, end, ai, bj) = (a.base.start, a.base.end, i + 1, j),
            (None, Some(b)) => (start, end, ai, bj) = (b.base.start, b.base.end, i, j + 1),
        }
        loop {
            let mut grew = false;
            if let Some(h) = ha.get(ai).filter(|h| h.base.start <= end) {
                end = end.max(h.base.end);
                ai += 1;
                grew = true;
            }
            if let Some(h) = hb.get(bj).filter(|h| h.base.start <= end) {
                end = end.max(h.base.end);
                bj += 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }
        clean.extend_from_slice(slice(base, pos..start));
        let (ca, cb) = (
            ha.get(i..ai).unwrap_or_default(),
            hb.get(j..bj).unwrap_or_default(),
        );
        let o = render(base, ours, ca, start, end);
        let t = render(base, theirs, cb, start, end);
        if cb.is_empty() || o == t {
            clean.extend_from_slice(&o);
        } else if ca.is_empty() {
            clean.extend_from_slice(&t);
        } else if start == end {
            // Both sides only inserted at this anchor (empty base range): never a
            // conflict (§3.3). A prefix loses to the longer sequence; otherwise both
            // are kept in device-name order.
            if o.starts_with(t.as_slice()) {
                clean.extend_from_slice(&o);
            } else if t.starts_with(o.as_slice()) {
                clean.extend_from_slice(&t);
            } else if ours_first {
                clean.extend_from_slice(&o);
                clean.extend_from_slice(&t);
            } else {
                clean.extend_from_slice(&t);
                clean.extend_from_slice(&o);
            }
        } else {
            chunks.push(Chunk::Clean(std::mem::take(&mut clean)));
            chunks.push(Chunk::Conflict {
                base: slice(base, start..end).to_vec(),
                ours: o,
                theirs: t,
            });
        }
        (i, j, pos) = (ai, bj, end);
    }
    clean.extend_from_slice(slice(base, pos..base.len()));
    chunks.push(Chunk::Clean(clean));
    chunks
}

/// Splits text into words, whitespace runs and single punctuation characters.
pub(crate) fn tokens(s: &str) -> Vec<&str> {
    #[derive(PartialEq, Clone, Copy)]
    enum Class {
        Word,
        Space,
        Other,
    }
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            Class::Word
        } else if c.is_whitespace() {
            Class::Space
        } else {
            Class::Other
        }
    };
    let mut out = Vec::with_capacity(s.len() / 4);
    let mut start = 0;
    let mut prev: Option<Class> = None;
    for (i, c) in s.char_indices() {
        let cur = class(c);
        if prev.is_some_and(|p| p != cur || cur == Class::Other) {
            out.push(s.get(start..i).unwrap_or_default());
            start = i;
        }
        prev = Some(cur);
    }
    if start < s.len() {
        out.push(s.get(start..).unwrap_or_default());
    }
    out
}

/// Word runs in `side`'s char-trimmed middle against `base`: a lower bound on
/// its token middle (every word run holds at least one token).
fn middle_word_runs(base: &str, side: &str) -> usize {
    let mut pre_bytes = 0;
    for ((_, bc), (si, sc)) in base.char_indices().zip(side.char_indices()) {
        if bc != sc {
            break;
        }
        pre_bytes = si + sc.len_utf8();
    }
    let mut suf_bytes = 0;
    for ((_, bc), (_, sc)) in base.char_indices().rev().zip(side.char_indices().rev()) {
        if bc != sc {
            break;
        }
        suf_bytes += sc.len_utf8();
    }
    let suf_bytes = suf_bytes.min(side.len().saturating_sub(pre_bytes));
    side.get(pre_bytes..side.len() - suf_bytes)
        .unwrap_or_default()
        .split_whitespace()
        .count()
}

/// Merges three texts word by word. `names` are the two device names travelling with
/// `ours` and `theirs`: insertions both sides made at the same anchor are kept in
/// device-name order (see [`merge3`]), so swapping the sides and their names together
/// gives the same bytes (sync-no-conflicts §3.1, word level).
///
/// Returns `None` if a replacing change overlaps, or if any side's trimmed
/// middle (against the base) is past [`crate::MAX_TOKENS`] tokens, where the
/// quadratic word diff would run over the middle — the caller then falls back
/// to a finer narrowing (B10 C03-06, fallback spec §4).
///
/// ```
/// use delu_sync::merge_words;
///
/// assert_eq!(
///     merge_words(
///         "One two. Three four.\n",
///         "One 2. Three four.\n",
///         "One two. Three 4.\n",
///         ("laptop", "phone"),
///     ),
///     Some("One 2. Three 4.\n".to_string())
/// );
/// // Same-anchor inserts: a prefix loses to the longer sequence...
/// assert_eq!(
///     merge_words("One.\n", "One ours.\n", "One ours more.\n", ("laptop", "phone")),
///     Some("One ours more.\n".to_string())
/// );
/// // ...and unrelated inserts are both kept, in device-name order either way round.
/// let a = merge_words("One.\n", "One ours.\n", "One theirs.\n", ("laptop", "phone"));
/// let b = merge_words("One.\n", "One theirs.\n", "One ours.\n", ("phone", "laptop"));
/// assert_eq!(a, b);
/// assert_eq!(a, Some("One ours theirs.\n".to_string()));
/// ```
#[must_use]
pub fn merge_words(base: &str, ours: &str, theirs: &str, names: (&str, &str)) -> Option<String> {
    // Early cap skip (R4-M3): refuse without tokenizing megabytes first when
    // a word-run lower bound already exceeds the token cap.
    if middle_word_runs(base, ours) > crate::MAX_TOKENS
        || middle_word_runs(base, theirs) > crate::MAX_TOKENS
    {
        return None;
    }
    let (bt, ot, tt) = (tokens(base), tokens(ours), tokens(theirs));
    let middle_len = |side: &[&str]| {
        let (prefix, suffix) = trimmed_ends(&bt, side);
        side.len() - prefix - suffix
    };
    if middle_len(&ot) > crate::MAX_TOKENS || middle_len(&tt) > crate::MAX_TOKENS {
        return None;
    }
    let chunks = merge3(&bt, &ot, &tt, names.0 <= names.1);
    let mut out = String::new();
    for c in chunks {
        match c {
            Chunk::Clean(v) => v.into_iter().for_each(|t| out.push_str(t)),
            Chunk::Conflict { .. } => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean<'a>(c: &[Chunk<'a>]) -> Option<Vec<&'a str>> {
        match c {
            [Chunk::Clean(v)] => Some(v.clone()),
            _ => None,
        }
    }

    #[test]
    fn tokens_roundtrip() {
        for s in [
            "",
            "a b",
            "Hello, world!  \n\nx_y z9",
            "héllo wörld — ok",
            "  lead",
        ] {
            assert_eq!(tokens(s).concat(), s);
        }
        assert_eq!(tokens("a, b"), ["a", ",", " ", "b"]);
    }

    /// With repeated items `similar` returns a deletion and an insertion inside
    /// it; the changes must come out in order all the same.
    #[test]
    fn changes_stay_in_order_where_items_repeat() {
        let base = ["a", "b", "", "c", "d"];
        let new = ["", "", "c"];
        assert!(consistent(&base, &new, &hunks(&base, &new)));
        assert_eq!(align(&base, &new).len(), base.len());
    }

    #[test]
    fn disjoint_edits_merge() {
        let c = merge3(
            &["a", "b", "c", "d"],
            &["A", "b", "c", "d"],
            &["a", "b", "c", "D"],
            true,
        );
        assert_eq!(clean(&c), Some(vec!["A", "b", "c", "D"]));
    }

    #[test]
    fn same_edit_is_not_a_conflict() {
        let c = merge3(&["a", "b"], &["a", "X"], &["a", "X"], true);
        assert_eq!(clean(&c), Some(vec!["a", "X"]));
        let c = merge3(
            &["a", "b", "c"],
            &["a", "X", "c"],
            &["a", "X", "c", "d"],
            true,
        );
        assert_eq!(clean(&c), Some(vec!["a", "X", "c", "d"]));
        let c = merge3(&["a", "b"], &["a", "X"], &["a", "X", "d"], true);
        assert!(clean(&c).is_none());
    }

    #[test]
    fn overlapping_edits_conflict() {
        let c = merge3(&["a", "b", "c"], &["a", "X", "c"], &["a", "Y", "c"], true);
        assert_eq!(
            c,
            vec![
                Chunk::Clean(vec!["a"]),
                Chunk::Conflict {
                    base: vec!["b"],
                    ours: vec!["X"],
                    theirs: vec!["Y"]
                },
                Chunk::Clean(vec!["c"]),
            ]
        );
    }

    #[test]
    fn insertions_at_same_spot_never_conflict() {
        // §3.3: unrelated inserts at one anchor are both kept, in the order given.
        let c = merge3(&["a", "b"], &["a", "X", "b"], &["a", "Y", "b"], true);
        assert_eq!(clean(&c), Some(vec!["a", "X", "Y", "b"]));
        let c = merge3(&["a", "b"], &["a", "X", "b"], &["a", "Y", "b"], false);
        assert_eq!(clean(&c), Some(vec!["a", "Y", "X", "b"]));
        // A prefix loses to the longer sequence, either way round.
        let c = merge3(&["a", "b"], &["a", "X", "b"], &["a", "X", "Z", "b"], true);
        assert_eq!(clean(&c), Some(vec!["a", "X", "Z", "b"]));
        let c = merge3(&["a", "b"], &["a", "X", "Z", "b"], &["a", "X", "b"], false);
        assert_eq!(clean(&c), Some(vec!["a", "X", "Z", "b"]));
        // Equal inserts stay single.
        let c = merge3(&["a", "b"], &["a", "X", "b"], &["a", "X", "b"], true);
        assert_eq!(clean(&c), Some(vec!["a", "X", "b"]));
    }

    #[test]
    fn delete_versus_edit_conflicts() {
        let c = merge3(&["a", "b", "c"], &["a", "c"], &["a", "B", "c"], true);
        assert!(clean(&c).is_none());
    }

    #[test]
    fn word_merge_past_the_token_cap_on_middles_falls_back() {
        // Fallback spec §4 step 1: the cap counts trimmed middles, so a huge
        // unchanged text with tiny edits merges, while genuinely huge middles
        // still refuse the quadratic diff.
        let big = "a ".repeat(crate::MAX_TOKENS);
        let ours = big.replacen('a', "b", 1);
        let theirs = format!("{}c ", "a ".repeat(crate::MAX_TOKENS - 1));
        assert!(
            merge_words(&big, &ours, &theirs, ("laptop", "phone")).is_some(),
            "tiny middles past the whole-text cap merge"
        );
        let base = "a b\n";
        let ours = format!("{}a b\n", "x ".repeat(crate::MAX_TOKENS / 2 + 1));
        let theirs = format!("{}a b\n", "y ".repeat(crate::MAX_TOKENS / 2 + 1));
        assert_eq!(merge_words(base, &ours, &theirs, ("laptop", "phone")), None);
    }

    #[test]
    fn words() {
        assert_eq!(
            merge_words(
                "One two. Three four.",
                "One 2. Three four.",
                "One two. Three 4.",
                ("laptop", "phone"),
            ),
            Some("One 2. Three 4.".to_string())
        );
        assert_eq!(merge_words("a b", "a x", "a y", ("laptop", "phone")), None);
        assert_eq!(
            merge_words(
                "One.\n",
                "One ours.\n",
                "One theirs.\n",
                ("laptop", "phone")
            ),
            Some("One ours theirs.\n".to_string())
        );
        assert_eq!(
            merge_words(
                "One.\n",
                "One theirs.\n",
                "One ours.\n",
                ("phone", "laptop")
            ),
            Some("One ours theirs.\n".to_string())
        );
        assert_eq!(
            merge_words(
                "One.\n",
                "One ours.\n",
                "One ours more.\n",
                ("phone", "laptop"),
            ),
            Some("One ours more.\n".to_string())
        );
    }
}
