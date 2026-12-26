//! Locating, remapping and re-anchoring.
#![allow(
    clippy::cast_precision_loss,
    reason = "char counts are far below 2^52; scores are heuristics"
)]

use std::ops::Range;

use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices};

use crate::log::Event;
use crate::model::{Anchor, Annotation, CONTEXT_LEN, EventId, State};
use crate::text::{
    block_ranges, find_all, find_normalized, fold_char, hash_of, is_hash_of, same_block, slice,
    squash,
};

/// Default minimum similarity (0..=1) for a fuzzy match.
pub const DEFAULT_MIN_SCORE: f64 = 0.75;

/// Rank gap under which two fuzzy candidates are "too close to call".
const UNCERTAIN_MARGIN: f64 = 0.03;
/// Weight of surrounding-context similarity when ranking fuzzy candidates.
const CONTEXT_WEIGHT: f64 = 0.1;
/// Above this many DP cells the fuzzy search is limited to a region near the old position.
const MAX_FUZZY_CELLS: usize = 40_000_000;
const FUZZY_REGION: usize = 20_000;

/// Result of looking an [`Anchor`] up in a text. Ranges are char offsets.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Located {
    /// The quote was found verbatim.
    Exact {
        /// Start (inclusive).
        start: usize,
        /// End (exclusive).
        end: usize,
    },
    /// Found with differences (case, whitespace, edits). `score` is similarity in 0..=1.
    Fuzzy {
        /// Start (inclusive).
        start: usize,
        /// End (exclusive).
        end: usize,
        /// Similarity.
        score: f64,
    },
    /// Two candidates are nearly equally good (lookalike paragraphs). Show as "uncertain".
    Uncertain {
        /// Start of the best candidate.
        start: usize,
        /// End of the best candidate.
        end: usize,
        /// Similarity of the best candidate.
        score: f64,
    },
    /// Nothing close enough.
    NotFound,
}

impl Located {
    /// The char range, for every variant except `NotFound`.
    #[must_use]
    pub fn range(&self) -> Option<(usize, usize)> {
        match *self {
            Located::Exact { start, end }
            | Located::Fuzzy { start, end, .. }
            | Located::Uncertain { start, end, .. } => Some((start, end)),
            Located::NotFound => None,
        }
    }
}

/// Finds `anchor` in `text` with [`DEFAULT_MIN_SCORE`]. See [`locate_with`].
#[must_use]
pub fn locate(text: &str, anchor: &Anchor) -> Located {
    locate_with(text, anchor, DEFAULT_MIN_SCORE)
}

/// Finds `anchor` in `text`, trying in order: (a) the stored position, (b) an exact search
/// disambiguated by prefix/suffix context and closeness to the old position, (c) a search
/// ignoring case and whitespace, (d) a fuzzy best-window search needing `min_score`.
///
/// ```
/// use delu_annot::{Anchor, Located, locate_with};
/// let a = Anchor::from_range("The cat sat on the mat.", 4, 7);
/// assert!(matches!(locate_with("Now: the CAT sat.", &a, 0.75), Located::Fuzzy { .. }));
/// assert_eq!(locate_with("nothing here", &a, 0.75), Located::NotFound);
/// ```
#[must_use]
pub fn locate_with(text: &str, anchor: &Anchor, min_score: f64) -> Located {
    let hay: Vec<char> = text.chars().collect();
    locate_in(&hay, anchor, Some(min_score))
}

/// [`locate_with`] over text already split into chars. `None` for `min_score` skips the fuzzy
/// step (d), the costly one.
fn locate_in(hay: &[char], anchor: &Anchor, min_score: Option<f64>) -> Located {
    let exact: Vec<char> = anchor.exact.chars().collect();
    if exact.is_empty() {
        return Located::NotFound;
    }
    // (a) position check
    if hay.get(anchor.start..anchor.end) == Some(exact.as_slice()) {
        return Located::Exact {
            start: anchor.start,
            end: anchor.end,
        };
    }
    // (b) exact search
    let cands: Vec<(usize, usize)> = find_all(hay, &exact)
        .into_iter()
        .map(|s| (s, s + exact.len()))
        .collect();
    if let Some((start, end, tied)) = pick_best(&cands, hay, anchor) {
        return if tied {
            Located::Uncertain {
                start,
                end,
                score: 1.0,
            }
        } else {
            Located::Exact { start, end }
        };
    }
    // (c) normalised search
    let cands = find_normalized(hay, &exact);
    if let Some((start, end, tied)) = pick_best(&cands, hay, anchor) {
        return if tied {
            Located::Uncertain {
                start,
                end,
                score: 0.99,
            }
        } else {
            Located::Fuzzy {
                start,
                end,
                score: 0.99,
            }
        };
    }
    // (d) fuzzy
    match min_score {
        Some(min) => fuzzy(hay, &exact, anchor, min),
        None => Located::NotFound,
    }
}

/// Similarity (0..=1) of the text around `s..e` with the anchor's stored context.
fn context_score(hay: &[char], s: usize, e: usize, anchor: &Anchor) -> f64 {
    let side = |stored: &str, actual: &[char]| {
        if stored.is_empty() {
            1.0
        } else {
            let actual: String = actual.iter().collect();
            strsim::normalized_levenshtein(stored, &actual)
        }
    };
    let pl = anchor.prefix.chars().count();
    let sl = anchor.suffix.chars().count();
    let p = side(&anchor.prefix, slice(hay, s.saturating_sub(pl), s));
    let q = side(&anchor.suffix, slice(hay, e, (e + sl).min(hay.len())));
    f64::midpoint(p, q)
}

/// Best candidate by context, then closeness to the old position. The flag is true if the
/// runner-up is equally good on both.
fn pick_best(
    cands: &[(usize, usize)],
    hay: &[char],
    anchor: &Anchor,
) -> Option<(usize, usize, bool)> {
    let mut scored: Vec<(f64, usize, usize, usize)> = cands
        .iter()
        .map(|&(s, e)| {
            (
                context_score(hay, s, e, anchor),
                s.abs_diff(anchor.start),
                s,
                e,
            )
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let best = *scored.first()?;
    let tied = scored
        .get(1)
        .is_some_and(|n| (n.0 - best.0).abs() < 1e-9 && n.1 == best.1);
    Some((best.2, best.3, tied))
}

/// Approximate substring search (Sellers). Returns `(start, end, edit_distance)` for the best
/// window ending at each text position in `lo..hi`.
fn approx_search(pat: &[char], text: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, usize)> {
    let t = slice(text, lo, hi);
    let w = t.len();
    let mut pd = vec![0usize; w + 1];
    let mut ps: Vec<usize> = (0..=w).collect();
    let mut cd = vec![0usize; w + 1];
    let mut cs = vec![0usize; w + 1];
    for (i, &pc) in pat.iter().enumerate() {
        cd[0] = i + 1;
        cs[0] = 0;
        for (j, &tc) in t.iter().enumerate() {
            let diag = pd[j] + usize::from(pc != tc);
            let up = pd[j + 1] + 1;
            let left = cd[j] + 1;
            let (d, s) = if diag <= up && diag <= left {
                (diag, ps[j])
            } else if up <= left {
                (up, ps[j + 1])
            } else {
                (left, cs[j])
            };
            cd[j + 1] = d;
            cs[j + 1] = s;
        }
        std::mem::swap(&mut pd, &mut cd);
        std::mem::swap(&mut ps, &mut cs);
    }
    (1..=w).map(|j| (lo + ps[j], lo + j, pd[j])).collect()
}

struct Cand {
    start: usize,
    end: usize,
    score: f64,
    rank: f64,
    dist: usize,
}

fn fuzzy(hay: &[char], exact: &[char], anchor: &Anchor, min_score: f64) -> Located {
    let folded: Vec<char> = hay.iter().map(|&c| fold_char(c)).collect();
    let pat: Vec<char> = exact.iter().map(|&c| fold_char(c)).collect();
    let (lo, hi) = if folded.len().saturating_mul(pat.len()) > MAX_FUZZY_CELLS {
        let lo = anchor.start.saturating_sub(FUZZY_REGION).min(folded.len());
        (
            lo,
            anchor
                .start
                .saturating_add(FUZZY_REGION)
                .saturating_add(pat.len())
                .min(folded.len()),
        )
    } else {
        (0, folded.len())
    };
    let m = pat.len() as f64;
    let mut cands: Vec<Cand> = approx_search(&pat, &folded, lo, hi)
        .into_iter()
        .filter_map(|(start, end, d)| {
            let denom = m.max((end - start) as f64);
            let score = 1.0 - d as f64 / denom;
            (score >= min_score).then(|| Cand {
                start,
                end,
                score,
                rank: score + CONTEXT_WEIGHT * context_score(hay, start, end, anchor),
                dist: start.abs_diff(anchor.start),
            })
        })
        .collect();
    cands.sort_by(|a, b| b.rank.total_cmp(&a.rank).then(a.dist.cmp(&b.dist)));
    let Some(best) = cands.first() else {
        return Located::NotFound;
    };
    let rival = cands
        .iter()
        .skip(1)
        .find(|c| c.end <= best.start || c.start >= best.end);
    let (start, end, score) = (best.start, best.end, best.score);
    if rival.is_some_and(|r| best.rank - r.rank < UNCERTAIN_MARGIN) {
        Located::Uncertain { start, end, score }
    } else {
        Located::Fuzzy { start, end, score }
    }
}

/// Maps a position in the old text to the new text through a diff.
fn map_pos(ops: &[DiffOp], p: usize, is_end: bool, new_len: usize) -> usize {
    for op in ops {
        let (tag, o, n) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                if p < o.end || (p == o.end && is_end) {
                    return n.start + p.saturating_sub(o.start);
                }
            }
            DiffTag::Insert => {
                if p == o.start {
                    return if is_end { n.start } else { n.end };
                }
            }
            DiffTag::Delete | DiffTag::Replace => {
                if (p >= o.start && p < o.end) || (is_end && p == o.end) {
                    return if is_end { n.end } else { n.start };
                }
            }
        }
    }
    new_len
}

fn remap_range(anchor: &Anchor, old: &[char], new: &[char]) -> Option<(usize, usize)> {
    let ops = capture_diff_slices(Algorithm::Myers, old, new);
    remap_with(&ops, anchor, new.len())
}

/// Maps an anchor's offsets through diff `ops` already computed for the whole note.
fn remap_with(ops: &[DiffOp], anchor: &Anchor, new_len: usize) -> Option<(usize, usize)> {
    let s = map_pos(ops, anchor.start, false, new_len);
    let e = map_pos(ops, anchor.end, true, new_len);
    (e > s).then_some((s, e))
}

/// Maps an anchor's offsets through a diff of `old_text` to `new_text` (an external edit).
///
/// The returned anchor is rebuilt from the new text (fresh quote and context), so an edit
/// inside the quote updates it. Returns `None` when the quoted region was deleted or replaced
/// by something less than half similar to the old quote. A recorded block hash is refreshed.
///
/// ```
/// use delu_annot::{Anchor, remap};
/// let old = "Alpha beta gamma.";
/// let a = Anchor::from_range(old, 6, 10);
/// let moved = remap(&a, old, "New first line. Alpha beta gamma.").unwrap();
/// assert_eq!((moved.start, moved.end, moved.exact.as_str()), (22, 26, "beta"));
/// ```
#[must_use]
pub fn remap(anchor: &Anchor, old_text: &str, new_text: &str) -> Option<Anchor> {
    let old: Vec<char> = old_text.chars().collect();
    let new: Vec<char> = new_text.chars().collect();
    let (s, e) = remap_range(anchor, &old, &new)?;
    let mut out = Anchor::from_range(new_text, s, e);
    if strsim::normalized_levenshtein(&anchor.exact, &out.exact) < 0.5 {
        return None;
    }
    if anchor.block_hash.is_some() {
        out = out.with_block_hash(new_text);
    }
    Some(out)
}

/// True when the block enclosing `old_pos` in `old_text` and the block
/// enclosing `new_pos` in `new_text` hold the same words under a different
/// wrapping: the squashed old block equals the squashed new block, a
/// concatenation of the new blocks around `new_pos` (a split), or the
/// squashed new block equals a concatenation of old blocks around `old_pos`
/// (a merge). Whitespace and block boundaries only; any changed word fails.
fn structural_rewrap(old_text: &str, old_pos: usize, new_text: &str, new_pos: usize) -> bool {
    let squash_block = |text: &str, ranges: &[std::ops::Range<usize>], idx: usize| -> String {
        let chars: Vec<char> = text.chars().collect();
        let block: String = ranges.get(idx).map_or_else(String::new, |r| {
            slice(&chars, r.start, r.end).iter().collect()
        });
        squash(&block)
    };
    let old_ranges = block_ranges(old_text);
    let new_ranges = block_ranges(new_text);
    let Some(oi) = old_ranges.iter().position(|r| r.contains(&old_pos)) else {
        return false;
    };
    let Some(ni) = new_ranges.iter().position(|r| r.contains(&new_pos)) else {
        return false;
    };
    let old_squash = squash_block(old_text, &old_ranges, oi);
    let new_squash = squash_block(new_text, &new_ranges, ni);
    if old_squash == new_squash {
        return true;
    }
    let squashes = |text: &str, ranges: &[std::ops::Range<usize>]| -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        ranges
            .iter()
            .map(|r| {
                let block: String = slice(&chars, r.start, r.end).iter().collect();
                squash(&block)
            })
            .collect()
    };
    let window_equals = |blocks: &[String], mid: usize, target: &str| -> bool {
        let mut lo = mid + 1;
        while lo > 0 {
            lo -= 1;
            let left_len: usize = blocks
                .get(lo..=mid)
                .unwrap_or_default()
                .iter()
                .map(String::len)
                .sum();
            if left_len > target.len() {
                if lo == mid {
                    return false;
                }
                continue;
            }
            let mut acc: String = blocks.get(lo..=mid).unwrap_or_default().concat();
            if acc == target {
                return true;
            }
            for hi in mid + 1..blocks.len() {
                let Some(block) = blocks.get(hi) else { break };
                acc.push_str(block);
                if acc.len() > target.len() {
                    break;
                }
                if acc == target {
                    return true;
                }
            }
        }
        false
    };
    let old_blocks = squashes(old_text, &old_ranges);
    if window_equals(&squashes(new_text, &new_ranges), ni, &old_squash) {
        return true;
    }
    window_equals(&old_blocks, oi, &new_squash)
}

/// The old note-wide char position of the stored quote, derived by locating
/// its text in `old_text`. Stored offsets are not trusted for this: they may
/// be note-wide (app-created), body-wide, or paragraph-relative (the demo
/// seed's `anchor_in_block` sidecars), and read note-wide they name a word
/// in some earlier paragraph. Candidates prefer a block-hash match, then
/// paragraph-relative consistency, then the stored offset itself.
fn stored_old_start(old_text: &str, ann: &Annotation) -> Option<usize> {
    let old_chars: Vec<char> = old_text.chars().collect();
    let exact_chars: Vec<char> = ann.anchor.exact.chars().collect();
    if exact_chars.is_empty() {
        return None;
    }
    let mut cands = find_all(&old_chars, &exact_chars);
    if cands.is_empty() {
        cands = find_normalized(&old_chars, &exact_chars)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
    }
    if cands.is_empty() {
        // A later sync's old text already holds the split, inside a word of
        // the quote: neither exact nor normalized search matches (the split
        // reads as a space inside the word). Locate modulo all whitespace,
        // the same squashing the structural check itself compares by.
        cands = squashed_starts(&old_chars, &exact_chars);
    }
    if let Some(hash) = &ann.anchor.block_hash
        && let Some(&c) = cands.iter().find(|&&c| same_block(hash, old_text, c))
    {
        return Some(c);
    }
    let ranges = block_ranges(old_text);
    if let Some(&c) = cands.iter().find(|&&c| {
        ranges
            .iter()
            .find(|r| r.contains(&c))
            .is_some_and(|r| c - r.start == ann.anchor.start)
    }) {
        return Some(c);
    }
    if let Some(&c) = cands.iter().find(|&&c| c == ann.anchor.start) {
        return Some(c);
    }
    cands.first().copied()
}

/// Start offsets where `needle` occurs in `hay` with all whitespace removed
/// from both (case/punctuation folding as in normalized search).
fn squashed_starts(hay: &[char], needle: &[char]) -> Vec<usize> {
    let mut sq_hay: Vec<char> = Vec::new();
    let mut map: Vec<usize> = Vec::new();
    for (i, &c) in hay.iter().enumerate() {
        if !c.is_whitespace() {
            sq_hay.push(fold_char(c));
            map.push(i);
        }
    }
    let sq_needle: Vec<char> = needle
        .iter()
        .filter(|c| !c.is_whitespace())
        .map(|&c| fold_char(c))
        .collect();
    if sq_needle.is_empty() {
        return Vec::new();
    }
    find_all(&sq_hay, &sq_needle)
        .into_iter()
        .filter_map(|i| map.get(i).copied())
        .collect()
}

/// Case-sensitive squashed index of a text: its non-whitespace chars with
/// their original char positions, built once per [`reanchor_all`] so every
/// span comparison is a window scan over it. Case and punctuation stay
/// significant (no `fold_char`): a split only inserts whitespace between
/// blocks, so the quote's content chars remain contiguous and findable even
/// where the fuzzy locator's span ends short (before a period the split put
/// in the next block).
struct Squashed {
    chars: Vec<char>,
    orig: Vec<usize>,
}

impl Squashed {
    fn new(text: &[char]) -> Squashed {
        let mut chars = Vec::new();
        let mut orig = Vec::new();
        for (i, c) in text.iter().enumerate() {
            if !c.is_whitespace() {
                chars.push(*c);
                orig.push(i);
            }
        }
        Squashed { chars, orig }
    }

    /// Whether `needle` (the stored quote's content chars) occurs in this
    /// text with its original char range overlapping `start..end`: the true
    /// squashed range may extend past a fuzzy span that dropped trailing
    /// punctuation, but a match far from the located span must not mask an
    /// edit at this location.
    fn contains_overlapping(&self, needle: &[char], start: usize, end: usize) -> bool {
        if needle.is_empty() || needle.len() > self.chars.len() {
            return false;
        }
        self.chars.windows(needle.len()).enumerate().any(|(i, w)| {
            w == needle && {
                let lo = self.orig[i];
                let hi = self.orig[i + needle.len() - 1] + 1;
                lo < end && start < hi
            }
        })
    }
}

/// Rebuilds a found anchor on the new text, applying the block-hash rule: a
/// changed block hash is Stale unless the change is only a structural
/// rewrap (split/merge), in which case the anchor stays live with a fresh
/// hash and its readable old quote. Returns `(anchor, stale)`.
fn rebuild_found(
    ann: &Annotation,
    old_text: &str,
    new_text: &str,
    start: usize,
    end: usize,
    squashed_new: &Squashed,
) -> (Anchor, bool) {
    let mut found = Anchor::from_range(new_text, start, end);
    let mut stale = false;
    // A structural rewrap (split/merge) keeps the readable stored quote even
    // for hash-less seeded/imported anchors, whose slice of the new text
    // would bake the new blank line into the quote. The hash only gates the
    // Stale decision below.
    // The rewrap check compares the block the quote starts in, so a split
    // quote edited in a later half still looks structural there. The stored
    // quote's content chars must still occur contiguously (whitespace aside)
    // overlapping this span, or the edit inside the quote is real and the
    // note goes Stale below. The fuzzy span's own end is not trusted: it can
    // drop a period the split moved into the next block.
    let needle: Vec<char> = ann
        .anchor
        .exact
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let span_matches = squashed_new.contains_overlapping(&needle, start, end);
    let rewrap = stored_old_start(old_text, ann)
        .is_some_and(|old_pos| structural_rewrap(old_text, old_pos, new_text, start));
    let structural = rewrap && span_matches;
    // A rewrap whose span no longer matches was edited in a later half: keep
    // the readable stored quote (so restoring the text can reopen it) and
    // force Stale below, since the first block's hash cannot see the edit.
    let edited_after_split = rewrap && !span_matches;
    if structural || edited_after_split {
        found.exact.clone_from(&ann.anchor.exact);
    }
    if let Some(old_hash) = &ann.anchor.block_hash {
        found = found.with_block_hash(new_text);
        stale = !same_block(old_hash, new_text, found.start);
        if stale {
            if structural {
                stale = false;
            } else {
                // Keep the original hash: the note stays Stale until the block
                // matches again (or the user resolves it).
                found.block_hash = Some(old_hash.clone());
            }
        }
    }
    if edited_after_split {
        stale = true;
    }
    (found, stale)
}

/// The state `ann` has on `text`, where its anchor already points: for one whose state was set
/// aside (hidden while an Undo was on offer) and is given back. The same rules as
/// [`reanchor_all`]: [`State::Stale`] when its block changed meanwhile, [`State::Uncertain`] when
/// two places read alike, [`State::Detached`] when the quote is gone, else [`State::Open`].
/// Accepted, Dismissed and Pinned are returned as they are.
///
/// ```
/// use delu_annot::{Anchor, Annotation, Author, Kind, State, state_on};
/// let anchor = Anchor::from_range("Keep this.", 0, 4).with_block_hash("Keep this.");
/// let a = Annotation::new("a", "n", Kind::Highlight, Author::User, anchor, 0);
/// assert_eq!(state_on(&a, "Keep this."), State::Open);
/// assert_eq!(state_on(&a, "Keep that."), State::Stale);
/// assert_eq!(state_on(&a, "Gone."), State::Detached);
/// ```
#[must_use]
pub fn state_on(ann: &Annotation, text: &str) -> State {
    if !follows_the_text(ann.state) {
        return ann.state;
    }
    let hay: Vec<char> = text.chars().collect();
    let min_score = (ann.state != State::Detached).then_some(DEFAULT_MIN_SCORE);
    match locate_in(&hay, &ann.anchor, min_score) {
        Located::Exact { start, end } | Located::Fuzzy { start, end, .. } => {
            let now = Anchor::from_range(text, start, end);
            match &ann.anchor.block_hash {
                Some(then) if !same_block(then, text, now.start) => State::Stale,
                _ => State::Open,
            }
        }
        Located::Uncertain { .. } => State::Uncertain,
        Located::NotFound => State::Detached,
    }
}

/// Re-anchors every annotation after the note changed from `old_text` to `new_text`.
///
/// Never deletes: the output has the same annotations in the same order. For each one the
/// old position is mapped through a diff, then [`locate`] looks for the quote:
/// - found: the anchor is rebuilt; state becomes [`State::Stale`] if a block hash was
///   recorded and the block's hash changed, otherwise a Stale/Uncertain/Detached note returns to Open;
/// - doubtful ([`Located::Uncertain`]): anchor moves to the best candidate, state [`State::Uncertain`];
/// - not found: state [`State::Detached`], anchor kept.
///
/// Only Open, Stale, Uncertain and Detached notes change state; Accepted, Dismissed and Pinned keep theirs
/// (their anchors still move when found).
///
/// The note is diffed once for all annotations, and one whose paragraph the change did not touch
/// moves with its stretch of the text, without a search. An annotation that is already Detached is
/// looked for by exact and normalised search only, not the costly fuzzy search, so a sync does
/// not rerun it for every lost quote; it comes back when its quote does (or by reattaching).
///
/// ```
/// use delu_annot::{Anchor, Annotation, Author, Kind, State, reanchor_all};
/// let old = "Keep this. Lose that.";
/// let a = Annotation::new("a", "n", Kind::Highlight, Author::User, Anchor::from_range(old, 11, 20), 0);
/// let out = reanchor_all(&[a], old, "Keep this.");
/// assert_eq!(out[0].state, State::Detached);
/// ```
#[must_use]
pub fn reanchor_all(annotations: &[Annotation], old_text: &str, new_text: &str) -> Vec<Annotation> {
    if old_text == new_text {
        return annotations.to_vec();
    }
    let change = Change::new(old_text, new_text);
    annotations
        .iter()
        .map(|ann| change.shifted(ann).unwrap_or_else(|| change.searched(ann)))
        .collect()
}

/// Accepted, Dismissed and Pinned are the author's decisions; only the others follow the text.
fn follows_the_text(state: State) -> bool {
    matches!(
        state,
        State::Open | State::Stale | State::Uncertain | State::Detached
    )
}

/// The unchanged chars a paragraph must have on each side for its annotations to move unsearched:
/// a whole stored context, and the line break before or after it.
const UNCHANGED_MARGIN: usize = CONTEXT_LEN + 1;

/// One change of a note, worked out once for all its annotations.
struct Change<'a> {
    old_text: &'a str,
    new_text: &'a str,
    old: Vec<char>,
    new: Vec<char>,
    old_blocks: Vec<Range<usize>>,
    new_blocks: Vec<Range<usize>>,
    squashed_new: Squashed,
    ops: Vec<DiffOp>,
}

impl<'a> Change<'a> {
    fn new(old_text: &'a str, new_text: &'a str) -> Change<'a> {
        let old: Vec<char> = old_text.chars().collect();
        let new: Vec<char> = new_text.chars().collect();
        Change {
            old_blocks: block_ranges(old_text),
            new_blocks: block_ranges(new_text),
            squashed_new: Squashed::new(&new),
            ops: capture_diff_slices(Algorithm::Myers, &old, &new),
            old_text,
            new_text,
            old,
            new,
        }
    }

    /// The short way, for an annotation nothing touched: its quote stands at its stored place,
    /// and its paragraph, with [`UNCHANGED_MARGIN`] around it, lies in one unchanged stretch of the
    /// diff. It moves by that stretch's shift, as [`Change::searched`] would have it. `None` when
    /// any of this does not hold.
    fn shifted(&self, ann: &Annotation) -> Option<Annotation> {
        let anchor = &ann.anchor;
        let quote = self.old.get(anchor.start..anchor.end)?;
        if quote.iter().all(|c| c.is_whitespace())
            || !quote.iter().copied().eq(anchor.exact.chars())
        {
            return None;
        }
        let at = self.old_blocks.partition_point(|b| b.end <= anchor.start);
        let block = self
            .old_blocks
            .get(at)
            .filter(|b| b.start <= anchor.start)?;
        let (lo, hi) = (block.start, block.end.max(anchor.end));
        // The stretches are in order: the one that can hold `lo..hi` is the last to start by `lo`.
        let after = self.ops.partition_point(|op| op.old_range().start <= lo);
        let (tag, was, is) = self.ops.get(..after)?.last()?.as_tag_tuple();
        let before_kept = match lo.checked_sub(UNCHANGED_MARGIN) {
            Some(from) => was.start <= from,
            None => was.start == 0 && is.start == 0,
        };
        let after_kept = if hi + UNCHANGED_MARGIN <= self.old.len() {
            hi + UNCHANGED_MARGIN <= was.end
        } else {
            was.end == self.old.len() && is.end == self.new.len()
        };
        if tag != DiffTag::Equal || !before_kept || !after_kept {
            return None;
        }
        let shift = |p: usize| is.start + (p - was.start);
        let now = shift(block.start)..shift(block.end);
        // Still a paragraph of its own: a line far up the margin could have joined it to more.
        let i = self.new_blocks.partition_point(|b| b.start < now.start);
        if self.new_blocks.get(i) != Some(&now) {
            return None;
        }
        let text_of = |chars: &[char], r: Range<usize>| {
            slice(chars, r.start, r.end).iter().collect::<String>()
        };
        if let Some(then) = &anchor.block_hash
            && !is_hash_of(then, &text_of(&self.old, block.clone()))
        {
            return None;
        }
        let (start, end) = (shift(anchor.start), shift(anchor.end));
        let mut out = ann.clone();
        out.anchor = Anchor {
            exact: anchor.exact.clone(),
            prefix: text_of(&self.new, start.saturating_sub(CONTEXT_LEN)..start),
            suffix: text_of(&self.new, end..(end + CONTEXT_LEN).min(self.new.len())),
            start,
            end,
            block_hash: anchor
                .block_hash
                .as_ref()
                .map(|_| hash_of(&text_of(&self.new, now))),
        };
        if follows_the_text(out.state) {
            out.state = State::Open;
        }
        Some(out)
    }

    /// The long way: maps the old place through the diff, then looks for the quote.
    fn searched(&self, ann: &Annotation) -> Annotation {
        let (old_text, new_text, new) = (self.old_text, self.new_text, &self.new);
        let squashed_new = &self.squashed_new;
        let mut out = ann.clone();
        let mut hint = ann.anchor.clone();
        if let Some((s, e)) = remap_with(&self.ops, &ann.anchor, new.len()) {
            hint.start = s;
            hint.end = e;
        }
        let movable = follows_the_text(ann.state);
        let mut set_state = |st: State| {
            if movable {
                out.state = st;
            }
        };
        let min_score = (ann.state != State::Detached).then_some(DEFAULT_MIN_SCORE);
        match locate_in(new, &hint, min_score) {
            Located::Exact { start, end } | Located::Fuzzy { start, end, .. } => {
                let (found, stale) =
                    rebuild_found(ann, old_text, new_text, start, end, squashed_new);
                set_state(if stale { State::Stale } else { State::Open });
                out.anchor = found;
            }
            Located::Uncertain { start, end, .. } => {
                let (found, _) = rebuild_found(ann, old_text, new_text, start, end, squashed_new);
                out.anchor = found;
                set_state(State::Uncertain);
            }
            Located::NotFound => set_state(State::Detached),
        }
        out
    }
}

/// Turns the difference between annotations before and after [`reanchor_all`] into log events
/// (`Reanchored`, `StateChanged`). `new_id` supplies event IDs; `at` is the time in ms.
#[must_use]
pub fn reanchor_events(
    before: &[Annotation],
    after: &[Annotation],
    at: i64,
    mut new_id: impl FnMut() -> EventId,
) -> Vec<Event> {
    let mut events = Vec::new();
    for (b, a) in before.iter().zip(after) {
        if b.id != a.id {
            continue;
        }
        if b.anchor != a.anchor {
            events.push(Event::Reanchored {
                event_id: new_id(),
                at,
                id: a.id.clone(),
                anchor: a.anchor.clone(),
            });
        }
        if b.state != a.state {
            events.push(Event::StateChanged {
                event_id: new_id(),
                at,
                id: a.id.clone(),
                state: a.state,
            });
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Author, Kind};

    #[test]
    fn a_huge_stored_offset_does_not_overflow_the_fuzzy_window() {
        // Text x pattern is over the fuzzy cell limit, so the window is taken around the stored
        // start, which a sidecar can hold at any value.
        let text = "a".repeat(400_001);
        let mut anchor = Anchor::from_range("bbbbbbbbbb", 0, 10);
        anchor.exact = "b".repeat(101);
        anchor.start = usize::MAX;
        anchor.end = usize::MAX;
        assert_eq!(locate(&text, &anchor), Located::NotFound);
    }

    fn detached(text: &str, s: usize, e: usize) -> Annotation {
        let mut a = Annotation::new(
            "a",
            "n",
            Kind::Highlight,
            Author::User,
            Anchor::from_range(text, s, e),
            0,
        );
        a.state = State::Detached;
        a
    }

    /// A small deterministic generator: the tests take no randomness from outside.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % n as u64).unwrap()
        }

        fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
            of[self.below(of.len())]
        }

        fn paragraph(&mut self) -> String {
            const WORDS: [&str; 14] = [
                "the",
                "rent",
                "the",
                "price",
                "of",
                "homes",
                "Cities",
                "ended",
                "it.",
                "“so”",
                "房租",
                "很高。",
                "naïve",
                "😀",
            ];
            let mut out = String::new();
            for i in 0..=1 + self.below(17) {
                if i > 0 {
                    out.push_str(match self.below(16) {
                        0 => "\n",
                        1 => "\\\n",
                        2 => "<br>",
                        3 => "  ",
                        _ => " ",
                    });
                }
                out.push_str(self.pick(&WORDS));
            }
            out
        }

        fn gap(&mut self) -> &'static str {
            self.pick(&["\n\n", "\n\n", "\n\n", "\n\n\n", "\n   \n", "\r\n\r\n"])
        }

        /// Up to three edits: words typed, cut, pasted elsewhere, a line broken or joined.
        fn edited(&mut self, text: &str) -> String {
            let mut chars: Vec<char> = text.chars().collect();
            for _ in 0..=self.below(2) {
                let at = self.below(chars.len() + 1);
                let to = (at + self.below(30)).min(chars.len());
                match self.below(5) {
                    0 => {
                        chars.splice(at..at, self.paragraph().chars());
                    }
                    1 => {
                        chars.drain(at..to);
                    }
                    2 => {
                        let cut: Vec<char> = chars.drain(at..to).collect();
                        let into = self.below(chars.len() + 1);
                        chars.splice(into..into, cut);
                    }
                    3 => {
                        let piece = self.pick(&["\n", "\n\n", " ", "\\\n", "x", "。"]);
                        chars.splice(at..at, piece.chars());
                    }
                    _ => {
                        let n = usize::from(at < chars.len());
                        chars.splice(at..at + n, self.pick(&["", "Q", " "]).chars());
                    }
                }
            }
            chars.into_iter().collect()
        }

        /// A comment on `text`, now and then with a place or a hash that is wrong.
        fn comment(&mut self, id: usize, text: &str) -> Annotation {
            let len = text.chars().count();
            let start = self.below(len.max(1));
            let end = (start + 1 + self.below(24)).min(len);
            let mut anchor = Anchor::from_range(text, start, end);
            if self.below(4) != 0 {
                anchor = anchor.with_block_hash(text);
            }
            match self.below(20) {
                0 => {
                    anchor.start += 1 + self.below(8);
                    anchor.end += 8;
                }
                1 => anchor.block_hash = Some("fnv1a:0000000000000000".into()),
                2 => anchor.exact = "never written".into(),
                3 => anchor.exact = anchor.exact.to_uppercase(),
                _ => {}
            }
            let mut ann = Annotation::new(
                format!("a{id}"),
                "n",
                Kind::Comment,
                Author::User,
                anchor,
                0,
            );
            ann.state = [
                State::Open,
                State::Open,
                State::Stale,
                State::Uncertain,
                State::Detached,
                State::Accepted,
                State::Dismissed,
                State::Pinned,
            ][self.below(8)];
            ann
        }
    }

    /// Whatever moved the short way has the anchor and state the long way gives it, and that way
    /// is taken often enough for this to say something.
    #[test]
    fn the_short_way_agrees_with_the_search() {
        let mut dice = Dice(0x2545_f491_4f6c_dd1d);
        let (mut short, mut all) = (0_usize, 0_usize);
        for round in 0..1_500 {
            let mut old = String::new();
            for _ in 0..6 + dice.below(12) {
                old.push_str(&dice.paragraph());
                old.push_str(dice.gap());
            }
            let new = dice.edited(&old);
            if old == new {
                continue;
            }
            let comments: Vec<Annotation> = (0..12).map(|i| dice.comment(i, &old)).collect();
            let change = Change::new(&old, &new);
            for ann in &comments {
                all += 1;
                if let Some(moved) = change.shifted(ann) {
                    short += 1;
                    assert_eq!(
                        moved,
                        change.searched(ann),
                        "round {round}\n{old:?}\n{new:?}\n{ann:?}"
                    );
                }
            }
        }
        assert!(short * 3 >= all, "{short} of {all} took the short way");
    }

    /// Words dragged far down a note with 100 comments: only those in the two paragraphs the
    /// change touched are searched for.
    #[test]
    fn a_far_move_searches_only_the_touched_comments() {
        let paragraph = |i: usize| {
            format!(
                "Paragraph {i} opens with these words, keeps a claim number {i} in the middle, \
                 and closes on a tail long enough to stand apart from the next one."
            )
        };
        let paragraphs: Vec<String> = (0..100).map(paragraph).collect();
        let old = paragraphs.join("\n\n");
        let mut moved = paragraphs;
        moved[5] = moved[5].replace("keeps a claim ", "");
        moved[90] = moved[90].replace("in the middle, ", "in the middle, keeps a claim ");
        let new = moved.join("\n\n");
        let comments: Vec<Annotation> = (0..100)
            .map(|i| {
                let quote = format!("number {i} in");
                let at = old[..old.find(&quote).unwrap()].chars().count();
                let anchor =
                    Anchor::from_range(&old, at, at + quote.chars().count()).with_block_hash(&old);
                Annotation::new(format!("a{i}"), "n", Kind::Comment, Author::User, anchor, 0)
            })
            .collect();
        let change = Change::new(&old, &new);
        let searched: Vec<usize> = (0..100)
            .filter(|&i| change.shifted(&comments[i]).is_none())
            .collect();
        assert_eq!(searched, [5, 90]);
        let out = reanchor_all(&comments, &old, &new);
        for (i, ann) in out.iter().enumerate() {
            let at: String = new
                .chars()
                .skip(ann.anchor.start)
                .take(ann.anchor.end - ann.anchor.start)
                .collect();
            assert_eq!(at, format!("number {i} in"));
        }
    }

    #[test]
    fn a_detached_note_comes_back_when_its_quote_does() {
        let old = "Intro. The quoted sentence here. End.";
        let a = detached(old, 7, 32);
        let out = reanchor_all(&[a], "Intro. End.", "Intro. The quoted sentence here. End.");
        assert_eq!(out[0].state, State::Open);
        assert_eq!(out[0].anchor.exact, "The quoted sentence here.");
    }

    #[test]
    fn a_detached_note_is_not_fuzzy_matched_again() {
        let old = "Intro. The quoted sentence here. End.";
        let a = detached(old, 7, 32);
        // Close enough for the fuzzy step, but the note stays detached until it is reattached.
        let out = reanchor_all(&[a], "Intro. End.", "Intro. The quoted sentense here. End.");
        assert_eq!(out[0].state, State::Detached);
    }
}
