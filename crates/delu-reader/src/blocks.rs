//! Stable in-memory block ids.
//!
//! delu-md blocks have only an index (and an optional `^id`). The engine needs ids that stay
//! put while the author types, so the tracker matches each parse against the previous one:
//! by `^id`, then by position hint, then by identical text, then by text similarity.
//! Nothing is written to the note.

use std::collections::{BTreeMap, BTreeSet};

use delu_ai::BlockId;
use delu_md::{Block, BlockKind};

/// Minimum normalised Levenshtein similarity for a rewritten block to keep its id.
const MIN_SIMILARITY: f64 = 0.6;
/// Unmatched (new, old) pairs compared by similarity in full. Past this (a replace-all, an
/// external rewrite) a new block is compared only with old blocks within [`SIMILAR_WINDOW`]
/// positions, so one sync stays linear in the note instead of quadratic (C09-04).
const MAX_SIMILAR_PAIRS: usize = 1_024;
/// How far, in positions, a rewritten block is looked for once the pairs are past the cap.
const SIMILAR_WINDOW: usize = 4;

/// Names a block of an open note.
///
/// ```
/// use delu_reader::BlockRef;
/// assert_eq!(BlockRef::from(3), BlockRef::Index(3));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockRef {
    /// Position among the blocks of the latest parse of the note.
    Index(usize),
    /// A session block id, as returned by [`ReaderSession::block_id`](crate::ReaderSession::block_id).
    Id(BlockId),
}

impl From<usize> for BlockRef {
    fn from(i: usize) -> Self {
        Self::Index(i)
    }
}

impl From<BlockId> for BlockRef {
    fn from(id: BlockId) -> Self {
        Self::Id(id)
    }
}

#[derive(Debug, Clone)]
struct Tracked {
    id: BlockId,
    md_id: Option<String>,
    text: String,
}

/// What a sync changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SyncReport {
    /// New blocks and blocks whose text differs from the previous sync.
    pub(crate) changed: Vec<BlockId>,
    /// Blocks that no longer exist.
    pub(crate) removed: Vec<BlockId>,
    /// Pure splits (beta.2 QA F1): an old block divided into the two adjacent new blocks
    /// `(a, a_text, b, b_text, parent_text)` with no other text change. The session tells
    /// the engine, which suppresses reads for already-read parents.
    pub(crate) splits: Vec<(BlockId, String, BlockId, String, String)>,
}

/// Whether `parent` divided into the adjacent new texts `a` and `b` with nothing else
/// changed: the halves concatenated, with the one space a split at a word boundary
/// leaves between them (block texts are trimmed at their edges).
fn is_split_of(parent: &str, a: &str, b: &str) -> bool {
    parent == format!("{a}{b}") || parent == format!("{a} {b}")
}

/// Pure splits in one sync: each pair of adjacent new blocks whose texts together
/// are one old block's text, at least one of them fresh. Either half may carry the
/// old block's id (the similarity match favours the longer half), or neither (a
/// mid-paragraph split matches nothing). Returns
/// `(parent_text, first_index, second_index)` per split.
fn pure_splits(
    old: &[(usize, Tracked)],
    assign: &[Option<usize>],
    blocks: &[Block],
) -> Vec<(String, usize, usize)> {
    // Index the old texts by a streaming hash (FNV-1a over the bytes; collisions are
    // settled by the exact `is_split_of` check on the rare hash hit). One pass over
    // the old texts and one over the new pairs: linear in total text, where the
    // pairwise scan allocated a formatted string per comparison on every sync.
    let mut by_hash: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (j, (_, t)) in old.iter().enumerate() {
        by_hash.entry(text_hash(&t.text)).or_default().push(j);
    }
    // Each old block's assigned new index, if any (the parent must sit in the pair).
    let mut at: Vec<Option<usize>> = vec![None; old.len()];
    for (i, a) in assign.iter().enumerate() {
        if let Some(j) = a
            && let Some(slot) = at.get_mut(*j)
        {
            *slot = Some(i);
        }
    }
    let mut out = Vec::new();
    let mut used_old = vec![false; old.len()];
    for i in 0..blocks.len().saturating_sub(1) {
        let (a, b) = (&blocks[i], &blocks[i + 1]);
        if !trackable(a) || !trackable(b) {
            continue;
        }
        let a_old = assign.get(i).copied().flatten();
        let b_old = assign.get(i + 1).copied().flatten();
        if a_old.is_some() && b_old.is_some() {
            continue;
        }
        let found = [false, true].iter().find_map(|space| {
            let candidates = by_hash.get(&concat_hash(&a.text, &b.text, *space))?;
            candidates.iter().find_map(|j| {
                if used_old.get(*j).copied().unwrap_or(true) {
                    return None;
                }
                let parent = &old[*j].1.text;
                if !is_split_of(parent, &a.text, &b.text) {
                    return None;
                }
                match at.get(*j).copied().flatten() {
                    None => Some((*j, parent.clone())),
                    Some(p) if p == i || p == i + 1 => Some((*j, parent.clone())),
                    _ => None,
                }
            })
        });
        if let Some((j, parent)) = found
            && let Some(slot) = used_old.get_mut(j)
        {
            *slot = true;
            out.push((parent, i, i + 1));
        }
    }
    out
}

/// FNV-1a step: enough to bucket block texts for one sync (exact checks settle hits).
fn fnv1a(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn text_hash(s: &str) -> u64 {
    fnv1a(0xcbf2_9ce4_8422_2325, s.as_bytes())
}

fn concat_hash(a: &str, b: &str, space: bool) -> u64 {
    let h = fnv1a(0xcbf2_9ce4_8422_2325, a.as_bytes());
    let h = if space { fnv1a(h, b" ") } else { h };
    fnv1a(h, b.as_bytes())
}

/// Block ids for one note.
#[derive(Debug, Default)]
pub(crate) struct BlockTracker {
    entries: Vec<Option<Tracked>>,
    next: u64,
}

/// A block that carries text of its own.
pub(crate) fn trackable(b: &Block) -> bool {
    !b.is_id_line && !b.text.trim().is_empty()
}

/// A block the reader may review (prose, not code, tables or headings).
pub(crate) fn reviewable(b: &Block) -> bool {
    trackable(b)
        && matches!(
            b.kind,
            BlockKind::Paragraph
                | BlockKind::List { .. }
                | BlockKind::Quote
                | BlockKind::Callout { .. }
        )
}

fn distance(a: usize, b: usize) -> usize {
    a.abs_diff(b)
}

/// Best unclaimed old block for new block `i`: highest score, then nearest position.
fn pick(
    old: &[(usize, Tracked)],
    claimed: &[bool],
    i: usize,
    window: Option<usize>,
    score: impl Fn(&Tracked) -> Option<f64>,
) -> Option<usize> {
    let mut best: Option<(usize, f64, usize)> = None;
    for (j, (pos, t)) in old.iter().enumerate() {
        if claimed.get(j).copied().unwrap_or(true) {
            continue;
        }
        let d = distance(*pos, i);
        if window.is_some_and(|w| d > w) {
            continue;
        }
        let Some(s) = score(t) else { continue };
        let better =
            best.is_none_or(|(_, bs, bd)| s > bs || (s - bs).abs() < f64::EPSILON && d < bd);
        if better {
            best = Some((j, s, d));
        }
    }
    best.map(|(j, _, _)| j)
}

fn claim(assign: &mut [Option<usize>], claimed: &mut [bool], i: usize, j: Option<usize>) {
    if let (Some(j), Some(slot)) = (j, assign.get_mut(i)) {
        *slot = Some(j);
        if let Some(c) = claimed.get_mut(j) {
            *c = true;
        }
    }
}

fn similarity(a: &str, b: &str) -> Option<f64> {
    let (la, lb) = (a.chars().count(), b.chars().count());
    let (lo, hi) = (la.min(lb), la.max(lb));
    if hi == 0 {
        return None;
    }
    // Similarity cannot exceed lo / hi, so skip the quadratic work when it is hopeless.
    #[allow(clippy::cast_precision_loss)] // Reason: block lengths are far below 2^52.
    if (lo as f64) / (hi as f64) < MIN_SIMILARITY {
        return None;
    }
    let s = strsim::normalized_levenshtein(a, b);
    (s >= MIN_SIMILARITY).then_some(s)
}

impl BlockTracker {
    /// The id of the block at `index`, if that block carries text.
    pub(crate) fn id_at(&self, index: usize) -> Option<&BlockId> {
        self.entries.get(index)?.as_ref().map(|t| &t.id)
    }

    /// Where `id` sits in the latest parse.
    pub(crate) fn index_of(&self, id: &BlockId) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.as_ref().is_some_and(|t| &t.id == id))
    }

    /// Resolves a reference to an index and id.
    pub(crate) fn resolve(&self, r: &BlockRef) -> Option<(usize, &BlockId)> {
        match r {
            BlockRef::Index(i) => self.id_at(*i).map(|id| (*i, id)),
            BlockRef::Id(id) => {
                let i = self.index_of(id)?;
                self.id_at(i).map(|id| (i, id))
            }
        }
    }

    fn fresh(&mut self, b: &Block, used: &mut BTreeSet<String>) -> BlockId {
        if let Some(md) = &b.id {
            let candidate = format!("^{md}");
            if used.insert(candidate.clone()) {
                return BlockId::new(candidate);
            }
        }
        loop {
            self.next += 1;
            let candidate = format!("b{}", self.next);
            if used.insert(candidate.clone()) {
                return BlockId::new(candidate);
            }
        }
    }

    /// Matches the blocks of a new parse against the previous one. `hint` is the index of the
    /// block the editor says was edited; it keeps its id whatever the size of the edit.
    pub(crate) fn sync(&mut self, blocks: &[Block], hint: Option<usize>) -> SyncReport {
        let old: Vec<(usize, Tracked)> = std::mem::take(&mut self.entries)
            .into_iter()
            .enumerate()
            .filter_map(|(i, t)| t.map(|t| (i, t)))
            .collect();
        let mut claimed = vec![false; old.len()];
        let mut assign: Vec<Option<usize>> = vec![None; blocks.len()];

        // A: the block's own `^id`.
        for (i, b) in blocks.iter().enumerate() {
            let Some(md) = b.id.as_ref().filter(|_| trackable(b)) else {
                continue;
            };
            let j = old
                .iter()
                .enumerate()
                .find(|(j, (_, t))| {
                    !claimed.get(*j).copied().unwrap_or(true)
                        && t.md_id.as_deref() == Some(md.as_str())
                })
                .map(|(j, _)| j);
            claim(&mut assign, &mut claimed, i, j);
        }
        // B: the block the editor says it just edited keeps its place.
        if let Some(h) = hint
            && blocks.get(h).is_some_and(trackable)
            && assign.get(h).is_some_and(Option::is_none)
        {
            let j = old
                .iter()
                .enumerate()
                .find(|(j, (pos, _))| *pos == h && !claimed.get(*j).copied().unwrap_or(true))
                .map(|(j, _)| j);
            claim(&mut assign, &mut claimed, h, j);
        }
        // C: identical text, then D: similar text.
        for exact in [true, false] {
            // D is quadratic in the unmatched blocks: past the cap it looks only nearby.
            let capped = !exact && {
                let new = blocks
                    .iter()
                    .enumerate()
                    .filter(|(i, b)| trackable(b) && assign.get(*i).is_some_and(Option::is_none))
                    .count();
                let old_left = claimed.iter().filter(|c| !**c).count();
                new.saturating_mul(old_left) > MAX_SIMILAR_PAIRS
            };
            let window = capped.then_some(SIMILAR_WINDOW);
            for (i, b) in blocks.iter().enumerate() {
                if !trackable(b) || assign.get(i).is_some_and(Option::is_some) {
                    continue;
                }
                let j = pick(&old, &claimed, i, window, |t| {
                    if exact {
                        (t.text == b.text).then_some(1.0)
                    } else {
                        similarity(&t.text, &b.text)
                    }
                });
                claim(&mut assign, &mut claimed, i, j);
            }
        }

        // Pure splits (beta.2 QA F1): see `pure_splits`.
        let split_at = pure_splits(&old, &assign, blocks);

        let pool: Vec<Option<(usize, Tracked)>> = old.into_iter().map(Some).collect();
        let (entries, changed, removed) = self.materialize(pool, &assign, blocks);
        let report = SyncReport {
            changed,
            removed,
            splits: split_at
                .into_iter()
                .filter_map(|(parent, ia, ib)| {
                    let a = entries.get(ia)?.as_ref()?;
                    let b = entries.get(ib)?.as_ref()?;
                    Some((
                        a.id.clone(),
                        a.text.clone(),
                        b.id.clone(),
                        b.text.clone(),
                        parent,
                    ))
                })
                .collect(),
        };
        self.entries = entries;
        report
    }

    /// Builds the tracked entries for one sync from the assignment: reused blocks keep
    /// their id (and report a change when their text differs), fresh blocks get a new
    /// id. Returns `(entries, changed, removed)`; the pool's leftovers are the removed.
    fn materialize(
        &mut self,
        mut pool: Vec<Option<(usize, Tracked)>>,
        assign: &[Option<usize>],
        blocks: &[Block],
    ) -> (Vec<Option<Tracked>>, Vec<BlockId>, Vec<BlockId>) {
        let mut used: BTreeSet<String> = pool
            .iter()
            .flatten()
            .map(|(_, t)| t.id.as_str().to_owned())
            .collect();
        let mut changed = Vec::new();
        let mut entries = Vec::with_capacity(blocks.len());
        for (i, b) in blocks.iter().enumerate() {
            if !trackable(b) {
                entries.push(None);
                continue;
            }
            let reused = assign
                .get(i)
                .copied()
                .flatten()
                .and_then(|j| pool.get_mut(j))
                .and_then(Option::take);
            let tracked = if let Some((_, mut t)) = reused {
                if t.text != b.text {
                    changed.push(t.id.clone());
                    t.text.clone_from(&b.text);
                }
                t.md_id = b.id.as_ref().map(|m| m.as_str().to_owned());
                t
            } else {
                let id = self.fresh(b, &mut used);
                changed.push(id.clone());
                Tracked {
                    id,
                    md_id: b.id.as_ref().map(|m| m.as_str().to_owned()),
                    text: b.text.clone(),
                }
            };
            entries.push(Some(tracked));
        }
        let removed = pool.into_iter().flatten().map(|(_, t)| t.id).collect();
        (entries, changed, removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(src: &str) -> Vec<Block> {
        delu_md::parse(src).blocks().to_vec()
    }

    const A: &str = "Parking mandates raise the cost of every new apartment building in town.";
    const B: &str = "Transit riders deserve frequent service all day, not only at rush hour.";

    fn ids(t: &BlockTracker, n: usize) -> Vec<Option<String>> {
        (0..n)
            .map(|i| t.id_at(i).map(|b| b.as_str().to_owned()))
            .collect()
    }

    #[test]
    fn first_sync_assigns_fresh_ids_and_skips_empty_blocks() {
        let mut t = BlockTracker::default();
        let bl = blocks(&format!("# T\n\n{A}\n\n---\n\n{B}\n"));
        let r = t.sync(&bl, None);
        assert_eq!(r.changed.len(), 3);
        assert!(r.removed.is_empty());
        let got = ids(&t, bl.len());
        assert_eq!(got.iter().flatten().count(), 3);
        assert!(got.iter().any(Option::is_none), "thematic break has no id");
    }

    /// Beta.2 QA F1: a pure Enter split is reported as a split of the old block, with
    /// the parent text; a split plus typed words is not.
    #[test]
    fn a_pure_split_is_detected_and_a_typed_one_is_not() {
        let (a1, a2) = A.split_at(A.find("every").unwrap());
        let a2 = a2.trim_start();
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let r = t.sync(&blocks(&format!("{a1}\n\n{a2}\n\n{B}\n")), Some(0));
        assert_eq!(r.splits.len(), 1, "the pure split is reported: {r:?}");
        let (a_id, a_text, b_id, b_text, parent) = &r.splits[0];
        assert_eq!(parent, A);
        assert_eq!(a_text.trim_end(), a1.trim_end());
        assert_eq!(b_text, a2);
        assert_ne!(a_id, b_id);
        // The same split with typed words in the second half is an ordinary edit.
        let typed = format!("{a2} Extra typed words at the end.");
        let r = t.sync(&blocks(&format!("{a1}\n\n{typed}\n\n{B}\n")), Some(1));
        assert!(r.splits.is_empty(), "typed words are not a pure split");
        // Without a hint, similarity may keep the parent id on the longer second
        // half instead (the bridge syncs with no hint): still a pure split.
        let (h1, h2) = A.split_at(A.find("cost").unwrap());
        let h2 = h2.trim_start();
        let mut t2 = BlockTracker::default();
        t2.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let r = t2.sync(&blocks(&format!("{h1}\n\n{h2}\n\n{B}\n")), None);
        assert_eq!(r.splits.len(), 1, "the unhinted split is reported: {r:?}");
        assert_eq!(r.splits[0].4, A);
        assert_eq!(r.splits[0].1.trim_end(), h1.trim_end());
        assert_eq!(r.splits[0].3, h2);
    }

    /// `pure_splits` is linear: a 4,000-paragraph sync (one paragraph split in the
    /// middle) stays fast. The old pairwise scan formatted a string per comparison
    /// (n² allocations) and took far longer than this bound at this size.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a perf-bound test needs a real clock; the sync itself takes no clock"
    )]
    fn a_split_in_a_large_note_is_found_linearly() {
        let para = |i: usize| format!("Paragraph {i} has some ordinary words in it for testing.");
        let mut source = String::new();
        for i in 0..4_000 {
            source.push_str(&para(i));
            source.push_str("\n\n");
        }
        let mut t = BlockTracker::default();
        t.sync(&blocks(&source), None);
        let mid = para(2_000);
        let (h1, h2) = mid.split_at(mid.find("ordinary").unwrap());
        let mut edited = String::new();
        for i in 0..2_000 {
            edited.push_str(&para(i));
            edited.push_str("\n\n");
        }
        edited.push_str(h1.trim_end());
        edited.push_str("\n\n");
        edited.push_str(h2.trim_start());
        edited.push_str("\n\n");
        for i in 2_001..4_000 {
            edited.push_str(&para(i));
            edited.push_str("\n\n");
        }
        let parsed = blocks(&edited);
        let start = std::time::Instant::now();
        let r = t.sync(&parsed, None);
        let elapsed = start.elapsed();
        assert_eq!(r.splits.len(), 1, "the one split is found: {r:?}");
        assert_eq!(r.splits[0].4, mid);
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "a 4,000-paragraph sync stays linear, took {elapsed:?}"
        );
    }

    #[test]
    fn typo_fix_keeps_the_id() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let before = ids(&t, 2);
        let r = t.sync(
            &blocks(&format!("{}\n\n{B}\n", A.replace("raise", "raises"))),
            None,
        );
        assert_eq!(ids(&t, 2), before);
        assert_eq!(r.changed.len(), 1);
        assert!(r.removed.is_empty());
    }

    #[test]
    fn inserting_a_block_before_shifts_indices_but_not_ids() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let before = ids(&t, 2);
        let r = t.sync(
            &blocks(&format!("A brand new opening paragraph.\n\n{A}\n\n{B}\n")),
            None,
        );
        let after = ids(&t, 3);
        assert_eq!(after.get(1), before.first());
        assert_eq!(after.get(2), before.get(1));
        assert_eq!(r.changed.len(), 1, "only the new block is new");
    }

    #[test]
    fn hint_keeps_the_id_of_a_heavily_rewritten_block() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let before = ids(&t, 2);
        let rewritten = "Completely different words now fill this paragraph instead of before.";
        t.sync(&blocks(&format!("{rewritten}\n\n{B}\n")), Some(0));
        assert_eq!(ids(&t, 2), before);
        // Without the hint the rewrite is a new block and the old one is gone.
        let mut t2 = BlockTracker::default();
        t2.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let r = t2.sync(&blocks(&format!("{rewritten}\n\n{B}\n")), None);
        assert_eq!(r.removed.len(), 1);
        assert_ne!(ids(&t2, 2).first(), before.first());
    }

    /// C09-04: a rewrite of every paragraph of a long note stays cheap and still keeps the ids
    /// of blocks edited in place.
    #[test]
    fn a_large_rewrite_matches_nearby_blocks_only() {
        let paras: Vec<String> = (0..300)
            .map(|i| format!("Paragraph {i} says that {A} and also {B}"))
            .collect();
        let mut t = BlockTracker::default();
        t.sync(&blocks(&paras.join("\n\n")), None);
        let before = ids(&t, 300);
        let edited: Vec<String> = paras.iter().map(|p| format!("{p} Edited.")).collect();
        let r = t.sync(&blocks(&edited.join("\n\n")), None);
        assert_eq!(ids(&t, 300), before, "each block kept its id");
        assert_eq!(r.changed.len(), 300);
        assert!(r.removed.is_empty());
    }

    #[test]
    fn deleted_blocks_are_reported() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let gone = t.id_at(0).cloned();
        let r = t.sync(&blocks(&format!("{B}\n")), None);
        assert_eq!(r.removed.first(), gone.as_ref());
        assert_eq!(t.index_of(gone.as_ref().unwrap()), None);
    }

    #[test]
    fn explicit_ids_win_and_survive_moves() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A} ^keep\n\n{B}\n")), None);
        assert_eq!(t.id_at(0).map(BlockId::as_str), Some("^keep"));
        // Moved to the end and reworded: the ^id still names it.
        t.sync(&blocks(&format!("{B}\n\nTotally reworded. ^keep\n")), None);
        assert_eq!(t.id_at(1).map(BlockId::as_str), Some("^keep"));
    }

    #[test]
    fn gaining_an_explicit_id_keeps_the_session_id() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n")), None);
        let before = t.id_at(0).cloned();
        t.sync(&blocks(&format!("{A} ^linked\n")), None);
        assert_eq!(t.id_at(0), before.as_ref());
        // The ^id now also finds it after a rewrite.
        t.sync(
            &blocks("Reworded entirely, nothing in common. ^linked\n"),
            None,
        );
        assert_eq!(t.id_at(0), before.as_ref());
    }

    #[test]
    fn duplicate_paragraphs_keep_their_order() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{A}\n")), None);
        let before = ids(&t, 2);
        assert_ne!(before.first(), before.get(1));
        t.sync(&blocks(&format!("{A}\n\n{A}\n")), None);
        assert_eq!(ids(&t, 2), before);
    }

    #[test]
    fn resolve_by_index_and_id() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let id = t.id_at(1).cloned().unwrap();
        assert_eq!(t.resolve(&BlockRef::Index(1)).map(|r| r.0), Some(1));
        assert_eq!(t.resolve(&BlockRef::Id(id)).map(|r| r.0), Some(1));
        assert!(t.resolve(&BlockRef::Index(9)).is_none());
        assert!(t.resolve(&BlockRef::Id(BlockId::new("zz"))).is_none());
    }

    #[test]
    fn id_lines_and_code_are_not_reviewable() {
        let bl = blocks(&format!("{A}\n^abc\n\n```\ncode here\n```\n"));
        assert!(
            bl.iter()
                .any(|b| b.is_id_line || matches!(b.kind, BlockKind::CodeBlock { .. }))
        );
        assert!(bl.iter().filter(|b| reviewable(b)).count() <= 1);
        assert!(bl.iter().filter(|b| b.is_id_line).all(|b| !trackable(b)));
    }
}
