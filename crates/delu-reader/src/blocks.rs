//! Stable in-memory block ids.
//!
//! delu-md blocks have only an index (and an optional `^id`). The engine needs ids that stay
//! put while the author types, so the tracker matches each parse against the previous one:
//! by `^id`, then by position hint, then by identical text, then by text similarity.
//! Nothing is written to the note.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use delu_ai::{BlockId, BlockSpan, BlockUpdate};
use delu_md::{Block, BlockKind};
use similar::{Algorithm, DiffTag, capture_diff_slices};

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

/// What a sync changed: new/reused blocks whose text differs, with the
/// lineage of their chars in the old parse, plus blocks that no longer exist.
/// Unchanged blocks (including pure moves by identical text) produce no update.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SyncReport {
    pub(crate) updates: Vec<BlockUpdate>,
    pub(crate) removed: Vec<BlockId>,
}

/// Above this many whitespace-stripped chars in the changed window, lineage
/// falls back to per-block whole spans instead of a Myers diff (a replace-all
/// stays linear; structural guessing is only for ordinary edit windows).
const MAX_LINEAGE_CHARS: usize = 65_536;

/// Whitespace-stripped chars of `s` (the stream the lineage diff runs on).
fn stripped_chars(s: &str) -> Vec<char> {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// One new block's pending lineage while a sync's updates are built.
struct PendingNew {
    spans: Vec<BlockSpan>,
    edited: bool,
}

/// Per-block whole-span updates (the aligned window and the oversized-window
/// fallback): an assigned block keeps its old text whole as its span, a fresh
/// block has none; `edited` is a whitespace-stripped text difference.
#[allow(
    clippy::too_many_arguments,
    reason = "one sync's fixed inputs, passed once"
)]
fn per_block_updates(
    window_old: &[(BlockId, String)],
    new_win: &[usize],
    assigned: &[Option<usize>],
    identical: &[bool],
    blocks: &[Block],
    entries: &[Option<Tracked>],
) -> Vec<BlockUpdate> {
    let mut out = Vec::new();
    for pos in 0..new_win.len() {
        let Some(&bi) = new_win.get(pos) else {
            continue;
        };
        if identical.get(bi).copied().unwrap_or(false) {
            continue;
        }
        let Some(entry) = entries.get(bi).and_then(|e| e.as_ref()) else {
            continue;
        };
        let Some(new_text) = blocks.get(bi).map(|blk| blk.text.as_str()) else {
            continue;
        };
        let (from, edited) = match assigned.get(pos).copied().flatten() {
            Some(w) => {
                let old_text = window_old.get(w).map_or("", |(_, t)| t.as_str());
                (
                    vec![BlockSpan {
                        block_id: window_old
                            .get(w)
                            .map_or_else(BlockId::default, |(id, _)| id.clone()),
                        start: 0,
                        end: old_text.chars().count(),
                        new_start: 0,
                        new_end: new_text.chars().count(),
                    }],
                    stripped_chars(old_text) != stripped_chars(new_text),
                )
            }
            None => (Vec::new(), true),
        };
        out.push(BlockUpdate {
            block_id: entry.id.clone(),
            text: new_text.to_owned(),
            from,
            edited,
        });
    }
    out
}

/// The changed window between the old trackable blocks and `new_list` (new
/// block indices): leading/trailing pairs with the same assigned id and
/// identical text are trimmed from both ends.
fn change_window(
    old_len: usize,
    new_list: &[usize],
    identical: &[bool],
    assign: &[Option<usize>],
) -> (Vec<usize>, Vec<usize>) {
    let mut lead = 0;
    while lead < old_len && lead < new_list.len() {
        let Some(&i) = new_list.get(lead) else { break };
        if identical.get(i).copied().unwrap_or(false)
            && assign.get(i).copied().flatten() == Some(lead)
        {
            lead += 1;
        } else {
            break;
        }
    }
    let mut trail = 0;
    while trail < old_len - lead && trail < new_list.len() - lead {
        let oj = old_len - 1 - trail;
        let Some(&i) = new_list.get(new_list.len() - 1 - trail) else {
            break;
        };
        if identical.get(i).copied().unwrap_or(false)
            && assign.get(i).copied().flatten() == Some(oj)
        {
            trail += 1;
        } else {
            break;
        }
    }
    let old_win: Vec<usize> = (lead..old_len - trail).collect();
    let new_win: Vec<usize> = (lead..new_list.len() - trail)
        .filter_map(|k| new_list.get(k).copied())
        .collect();
    (old_win, new_win)
}

/// Builds the updates for the changed window: `window_old` is `(id, text)` of
/// the old blocks in the window, `new_win` their new block indices in `blocks`
/// (and `entries`), `old_to_win` maps a global old index to its window index.
#[allow(
    clippy::too_many_arguments,
    reason = "one sync's fixed inputs, passed once"
)]
#[allow(
    clippy::too_many_lines,
    reason = "the general diff pipeline (streams, ops, deletion attribution) reads in one place"
)]
fn build_updates(
    window_old: &[(BlockId, String)],
    new_win: &[usize],
    assign: &[Option<usize>],
    old_to_win: &BTreeMap<usize, usize>,
    identical: &[bool],
    blocks: &[Block],
    entries: &[Option<Tracked>],
) -> Vec<BlockUpdate> {
    if new_win.is_empty() {
        return Vec::new();
    }
    let assigned: Vec<Option<usize>> = new_win
        .iter()
        .map(|&i| {
            assign
                .get(i)
                .copied()
                .flatten()
                .and_then(|j| old_to_win.get(&j).copied())
        })
        .collect();
    let whole = |pos: usize, from: Vec<BlockSpan>, edited: bool| -> Option<BlockUpdate> {
        let bi = *new_win.get(pos)?;
        let entry = entries.get(bi)?.as_ref()?;
        Some(BlockUpdate {
            block_id: entry.id.clone(),
            text: blocks[bi].text.clone(),
            from,
            edited,
        })
    };
    // Aligned window (same count, each new block assigned its counterpart):
    // per-block whole spans, no diff needed.
    let aligned = window_old.len() == new_win.len()
        && assigned.iter().enumerate().all(|(pos, w)| *w == Some(pos));
    if aligned {
        return per_block_updates(window_old, new_win, &assigned, identical, blocks, entries);
    }
    // Bound the diff: a huge changed window falls back to per-block spans.
    let window_chars: usize = window_old
        .iter()
        .map(|(_, t)| stripped_chars(t).len())
        .sum::<usize>()
        + new_win
            .iter()
            .filter(|&&bi| !identical.get(bi).copied().unwrap_or(false))
            .map(|&bi| stripped_chars(&blocks[bi].text).len())
            .sum::<usize>();
    if window_chars > MAX_LINEAGE_CHARS {
        return per_block_updates(window_old, new_win, &assigned, identical, blocks, entries);
    }
    // General path: diff the whitespace-stripped streams of the window's
    // non-identical blocks, with provenance back to original char offsets.
    let identical_old: BTreeSet<usize> = assigned
        .iter()
        .enumerate()
        .filter(|(pos, _)| {
            new_win
                .get(*pos)
                .is_some_and(|&bi| identical.get(bi).copied().unwrap_or(false))
        })
        .filter_map(|(_, w)| *w)
        .collect();
    let mut old_chars: Vec<char> = Vec::new();
    let mut old_prov: Vec<(usize, usize)> = Vec::new();
    for (w, (_, text)) in window_old.iter().enumerate() {
        if identical_old.contains(&w) {
            continue;
        }
        for (ci, c) in text.chars().enumerate() {
            if !c.is_whitespace() {
                old_chars.push(c);
                old_prov.push((w, ci));
            }
        }
    }
    let mut new_chars: Vec<char> = Vec::new();
    let mut new_prov: Vec<(usize, usize)> = Vec::new();
    for (pos, &bi) in new_win.iter().enumerate() {
        if identical.get(bi).copied().unwrap_or(false) {
            continue;
        }
        let Some(blk) = blocks.get(bi) else { continue };
        for (ci, c) in blk.text.chars().enumerate() {
            if !c.is_whitespace() {
                new_chars.push(c);
                new_prov.push((pos, ci));
            }
        }
    }
    let mut pend: Vec<PendingNew> = new_win
        .iter()
        .map(|_| PendingNew {
            spans: Vec::new(),
            edited: false,
        })
        .collect();
    let mut old_has_mapped = vec![false; window_old.len()];
    let mut deleted: Vec<(usize, usize, usize)> = Vec::new();
    let ops = capture_diff_slices(Algorithm::Myers, &old_chars, &new_chars);
    for op in &ops {
        let (tag, a, b) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                for k in 0..a.len() {
                    let Some(&(ow, oci)) = old_prov.get(a.start + k) else {
                        continue;
                    };
                    let Some(&(nw, nci)) = new_prov.get(b.start + k) else {
                        continue;
                    };
                    if let Some(slot) = old_has_mapped.get_mut(ow) {
                        *slot = true;
                    }
                    let Some(oid) = window_old.get(ow).map(|(id, _)| id.clone()) else {
                        continue;
                    };
                    let Some(pending) = pend.get_mut(nw) else {
                        continue;
                    };
                    let spans = &mut pending.spans;
                    match spans.last_mut() {
                        Some(last) if last.block_id == oid => {
                            last.end = oci + 1;
                            last.new_end = nci + 1;
                        }
                        _ => spans.push(BlockSpan {
                            block_id: oid,
                            start: oci,
                            end: oci + 1,
                            new_start: nci,
                            new_end: nci + 1,
                        }),
                    }
                }
            }
            DiffTag::Insert => {
                for k in b.clone() {
                    if let Some(&(nw, _)) = new_prov.get(k)
                        && let Some(p) = pend.get_mut(nw)
                    {
                        p.edited = true;
                    }
                }
            }
            DiffTag::Delete => {
                if let (Some(&(ow, s)), Some(&(_, e))) =
                    (old_prov.get(a.start), old_prov.get(a.end.saturating_sub(1)))
                    && !a.is_empty()
                {
                    deleted.push((ow, s, e + 1));
                }
            }
            DiffTag::Replace => {
                for k in b.clone() {
                    if let Some(&(nw, _)) = new_prov.get(k)
                        && let Some(p) = pend.get_mut(nw)
                    {
                        p.edited = true;
                    }
                }
                if let (Some(&(ow, s)), Some(&(_, e))) =
                    (old_prov.get(a.start), old_prov.get(a.end.saturating_sub(1)))
                    && !a.is_empty()
                {
                    deleted.push((ow, s, e + 1));
                }
            }
        }
    }
    // Deleted old chars join the span of the new block holding that old text,
    // so the baseline comparison counts the deletion. The target is chosen by
    // proximity of the deleted range to each candidate span (containing span
    // first, then nearest preceding/following); the similarity-assigned block
    // only breaks ties (review finding 1: split+delete credited the deletion
    // to the id-carrying half instead of the half that lost the words).
    let assigned_new: BTreeMap<usize, usize> = assigned
        .iter()
        .enumerate()
        .filter_map(|(pos, w)| w.map(|w| (w, pos)))
        .collect();
    let mut spans_of: BTreeMap<usize, Vec<(usize, usize, usize)>> = BTreeMap::new();
    for (nw, p) in pend.iter().enumerate() {
        for span in &p.spans {
            if let Some(w) = window_old.iter().position(|(id, _)| id == &span.block_id) {
                spans_of
                    .entry(w)
                    .or_default()
                    .push((nw, span.start, span.end));
            }
        }
    }
    for (ow, ds, de) in deleted {
        if !old_has_mapped.get(ow).copied().unwrap_or(false) {
            continue;
        }
        let Some(cands) = spans_of.get(&ow) else {
            continue;
        };
        let assigned = assigned_new.get(&ow).copied();
        let mut best: Option<(usize, usize, usize, usize)> = None;
        for &(nw, s, e) in cands {
            let (rank, dist) = if s <= ds && de <= e {
                (0, 0)
            } else if s < de && ds < e {
                (1, 0)
            } else if e <= ds {
                (2, ds - e)
            } else {
                (2, s - de)
            };
            let pref = usize::from(Some(nw) != assigned);
            let key = (rank, dist, pref, nw);
            if best.is_none_or(|b| key < b) {
                best = Some(key);
            }
        }
        let Some((_, _, _, target)) = best else {
            continue;
        };
        let Some(oid) = window_old.get(ow).map(|(id, _)| id.clone()) else {
            continue;
        };
        let Some(p) = pend.get_mut(target) else {
            continue;
        };
        p.edited = true;
        let nearest = p
            .spans
            .iter()
            .enumerate()
            .filter(|(_, s)| s.block_id == oid)
            .min_by_key(|(_, s)| {
                if s.start <= ds && de <= s.end {
                    0
                } else if s.end <= ds {
                    ds - s.end
                } else {
                    s.start - de
                }
            })
            .map(|(i, _)| i);
        match nearest.and_then(|i| p.spans.get_mut(i)) {
            Some(span) => {
                span.start = span.start.min(ds);
                span.end = span.end.max(de);
            }
            None => p.spans.push(BlockSpan {
                block_id: oid,
                start: ds,
                end: de,
                new_start: 0,
                new_end: 0,
            }),
        }
    }
    let mut out = Vec::new();
    for (pos, p) in pend.into_iter().enumerate() {
        let Some(&bi) = new_win.get(pos) else {
            continue;
        };
        if identical.get(bi).copied().unwrap_or(false) {
            continue;
        }
        let mut spans = p.spans;
        spans.sort_by_key(|s| (s.new_start, s.start));
        let edited = p.edited || spans.is_empty();
        if let Some(u) = whole(pos, spans, edited) {
            out.push(u);
        }
    }
    out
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

/// Gives each new block the unclaimed old block with the same text: the nearest one, the earlier
/// of two equally near. The old blocks are looked up by their text, so a sync of a long note does
/// not compare every block with every other. Returns how many old blocks were looked at.
fn claim_identical(
    old: &[(usize, Tracked)],
    claimed: &mut [bool],
    assign: &mut [Option<usize>],
    blocks: &[Block],
) -> usize {
    // For each text, where it stood: old position to index into `old`.
    let mut by_text: HashMap<&str, BTreeMap<usize, usize>> = HashMap::new();
    for (j, (pos, t)) in old.iter().enumerate() {
        if claimed.get(j) == Some(&false) {
            by_text.entry(t.text.as_str()).or_default().insert(*pos, j);
        }
    }
    let mut looks = 0;
    for (i, b) in blocks.iter().enumerate() {
        if !trackable(b) || assign.get(i).is_some_and(Option::is_some) {
            continue;
        }
        let Some(same) = by_text.get_mut(b.text.as_str()) else {
            continue;
        };
        let before = same.range(..=i).next_back().map(|(p, j)| (*p, *j));
        let after = same
            .range(i.saturating_add(1)..)
            .next()
            .map(|(p, j)| (*p, *j));
        looks += usize::from(before.is_some()) + usize::from(after.is_some());
        let nearest = match (before, after) {
            (Some(a), Some(z)) if distance(z.0, i) < distance(a.0, i) => Some(z),
            (a, z) => a.or(z),
        };
        if let Some((pos, j)) = nearest {
            same.remove(&pos);
            claim(assign, claimed, i, Some(j));
        }
    }
    looks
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

    /// The latest text tracked under `id`.
    pub(crate) fn text_of(&self, id: &BlockId) -> Option<&str> {
        self.entries
            .iter()
            .find_map(|e| e.as_ref().filter(|t| &t.id == id))
            .map(|t| t.text.as_str())
    }

    /// Every tracked id in document order.
    pub(crate) fn ids_in_order(&self) -> Vec<BlockId> {
        self.entries
            .iter()
            .flatten()
            .map(|t| t.id.clone())
            .collect()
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
        // C: identical text.
        claim_identical(&old, &mut claimed, &mut assign, blocks);
        // D: similar text, for the few left over. Quadratic in them: past the cap it looks only
        // nearby.
        let capped = {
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
            let j = pick(&old, &claimed, i, window, |t| similarity(&t.text, &b.text));
            claim(&mut assign, &mut claimed, i, j);
        }

        // Lineage window: trim leading/trailing pairs with the same id and
        // text, so a typical edit (or one split in a 4,000-paragraph note)
        // diffs only the changed middle.
        let identical: Vec<bool> = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                assign
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|j| old.get(j))
                    .is_some_and(|(_, t)| trackable(b) && t.text == b.text)
            })
            .collect();
        let new_list: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| trackable(b))
            .map(|(i, _)| i)
            .collect();
        let (old_win, new_win) = change_window(old.len(), &new_list, &identical, &assign);
        let window_old: Vec<(BlockId, String)> = old_win
            .iter()
            .filter_map(|&j| old.get(j))
            .map(|(_, t)| (t.id.clone(), t.text.clone()))
            .collect();
        let old_to_win: BTreeMap<usize, usize> =
            old_win.iter().enumerate().map(|(w, &j)| (j, w)).collect();

        let pool: Vec<Option<(usize, Tracked)>> = old.into_iter().map(Some).collect();
        let (entries, removed) = self.materialize(pool, &assign, blocks);
        let updates = build_updates(
            &window_old,
            &new_win,
            &assign,
            &old_to_win,
            &identical,
            blocks,
            &entries,
        );
        self.entries = entries;
        SyncReport { updates, removed }
    }

    /// Builds the tracked entries for one sync from the assignment: reused blocks keep
    /// their id, fresh blocks get a new id. Returns `(entries, removed)`; the
    /// pool's leftovers are the removed.
    fn materialize(
        &mut self,
        mut pool: Vec<Option<(usize, Tracked)>>,
        assign: &[Option<usize>],
        blocks: &[Block],
    ) -> (Vec<Option<Tracked>>, Vec<BlockId>) {
        let mut used: BTreeSet<String> = pool
            .iter()
            .flatten()
            .map(|(_, t)| t.id.as_str().to_owned())
            .collect();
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
                    t.text.clone_from(&b.text);
                }
                t.md_id = b.id.as_ref().map(|m| m.as_str().to_owned());
                t
            } else {
                let id = self.fresh(b, &mut used);
                Tracked {
                    id,
                    md_id: b.id.as_ref().map(|m| m.as_str().to_owned()),
                    text: b.text.clone(),
                }
            };
            entries.push(Some(tracked));
        }
        let removed = pool.into_iter().flatten().map(|(_, t)| t.id).collect();
        (entries, removed)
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
        assert_eq!(r.updates.len(), 3);
        assert!(r.updates.iter().all(|u| u.edited && u.from.is_empty()));
        assert!(r.removed.is_empty());
        let got = ids(&t, bl.len());
        assert_eq!(got.iter().flatten().count(), 3);
        assert!(got.iter().any(Option::is_none), "thematic break has no id");
    }

    fn nchars(s: &str) -> usize {
        s.chars().count()
    }

    /// Beta.2 QA F1: a pure Enter split maps both halves to the parent with
    /// `edited == false`, hinted or not.
    #[test]
    fn a_split_lineage_maps_both_halves_without_edits() {
        let (a1, a2) = A.split_at(A.find("every").unwrap());
        let a2 = a2.trim_start();
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let parent = t.id_at(0).cloned().unwrap();
        let r = t.sync(&blocks(&format!("{a1}\n\n{a2}\n\n{B}\n")), Some(0));
        assert_eq!(r.updates.len(), 2, "both halves update: {r:?}");
        assert!(r.updates.iter().all(|u| !u.edited), "no words changed");
        assert!(r.removed.is_empty());
        let (first, second) = (&r.updates[0], &r.updates[1]);
        assert_eq!(first.from.len(), 1);
        assert_eq!(second.from.len(), 1);
        assert_eq!(first.from[0].block_id, parent);
        assert_eq!(second.from[0].block_id, parent);
        assert_eq!(first.from[0].start, 0);
        assert_eq!(second.from[0].end, nchars(A));
        assert!(
            second.from[0].start == first.from[0].end
                || second.from[0].start == first.from[0].end + 1,
            "the halves meet at the split (the trimmed space)"
        );
        assert_eq!(first.from[0].new_end, nchars(&first.text));
        assert_eq!(second.from[0].new_start, 0);
        assert_eq!(second.from[0].new_end, nchars(&second.text));
        assert_ne!(first.block_id, second.block_id);
        // Without a hint, similarity may keep the parent id on the longer
        // second half instead (the bridge syncs with no hint): still pure.
        let (h1, h2) = A.split_at(A.find("cost").unwrap());
        let h2 = h2.trim_start();
        let mut t2 = BlockTracker::default();
        t2.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let parent2 = t2.id_at(0).cloned().unwrap();
        let r = t2.sync(&blocks(&format!("{h1}\n\n{h2}\n\n{B}\n")), None);
        assert_eq!(r.updates.len(), 2, "the unhinted split: {r:?}");
        assert!(r.updates.iter().all(|u| !u.edited));
        assert!(r.updates.iter().all(|u| u.from[0].block_id == parent2));
        assert_eq!(r.updates[1].from[0].end, nchars(A));
    }

    #[test]
    fn split_inside_a_word_is_not_an_edit() {
        let whole =
            "Everyone hates parking mandates and nobody has ever shown otherwise in any town.";
        let at = whole.find("mandates").unwrap() + 3;
        let (h1, h2) = whole.split_at(at);
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{whole}\n\n{B}\n")), None);
        let parent = t.id_at(0).cloned().unwrap();
        let r = t.sync(&blocks(&format!("{h1}\n\n{h2}\n\n{B}\n")), None);
        assert_eq!(r.updates.len(), 2, "{r:?}");
        assert!(r.updates.iter().all(|u| !u.edited));
        assert!(r.updates.iter().all(|u| u.from[0].block_id == parent));
        assert_eq!(
            r.updates[1].from[0].start, r.updates[0].from[0].end,
            "man + dates is the same old word"
        );
        assert_eq!(r.updates[1].from[0].end, nchars(whole));
    }

    #[test]
    fn split_then_type_marks_only_the_typed_half() {
        let (a1, a2) = A.split_at(A.find("every").unwrap());
        let a2 = a2.trim_start();
        // Split in one sync, type in the second half in the next.
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        t.sync(&blocks(&format!("{a1}\n\n{a2}\n\n{B}\n")), None);
        let typed = format!("{a2} Extra typed words at the end.");
        let r = t.sync(&blocks(&format!("{a1}\n\n{typed}\n\n{B}\n")), None);
        assert_eq!(r.updates.len(), 1, "only the typed half updates: {r:?}");
        assert!(r.updates[0].edited);
        assert!(r.updates[0].text.starts_with(a2));
        // Enter and typing before one sync: the untouched half stays clean.
        let mut t2 = BlockTracker::default();
        t2.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let parent = t2.id_at(0).cloned().unwrap();
        let r = t2.sync(&blocks(&format!("{a1}\n\n{typed}\n\n{B}\n")), None);
        assert_eq!(r.updates.len(), 2, "{r:?}");
        assert!(!r.updates[0].edited, "the untouched half");
        assert!(r.updates[1].edited, "the typed half");
        assert!(r.updates.iter().all(|u| u.from[0].block_id == parent));
    }

    /// Review finding 1: a split and a deletion in one sync credit the deletion
    /// to the half that actually lost the words, not the id-carrying half.
    #[test]
    fn split_then_delete_marks_only_the_shrunk_half() {
        let word = |i: usize| format!("w{i}");
        let para = (0..100).map(&word).collect::<Vec<_>>().join(" ");
        let first = (0..70).map(word).collect::<Vec<_>>().join(" ");
        let shrunk = (70..80).map(word).collect::<Vec<_>>().join(" ");
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{para}\n")), None);
        let parent = t.id_at(0).cloned().unwrap();
        let r = t.sync(&blocks(&format!("{first}\n\n{shrunk}\n")), None);
        assert_eq!(r.updates.len(), 2, "{r:?}");
        assert!(!r.updates[0].edited, "first half untouched");
        assert!(
            r.updates[1].edited,
            "second half lost 20 words in the same sync"
        );
        assert_eq!(r.updates[0].block_id, parent, "the longer half kept the id");
        assert_eq!(
            r.updates[1].from[0].end,
            nchars(&para),
            "the shrunk half's span covers the deleted range"
        );
    }

    #[test]
    fn merge_lineage_spans_both_parents() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let (ia, ib) = (t.id_at(0).cloned().unwrap(), t.id_at(1).cloned().unwrap());
        let merged = format!("{A} {B}");
        let r = t.sync(&blocks(&format!("{merged}\n")), None);
        assert_eq!(r.updates.len(), 1, "{r:?}");
        let u = &r.updates[0];
        assert!(!u.edited, "a merge changes no words");
        assert_eq!(u.from.len(), 2);
        assert_eq!(u.from[0].block_id, ia);
        assert_eq!(u.from[1].block_id, ib);
        assert_eq!(u.from[0].start, 0);
        assert_eq!(u.from[0].end, nchars(A));
        assert_eq!(u.from[1].start, 0);
        assert_eq!(u.from[1].end, nchars(B));
        assert_eq!(u.from[1].new_end, nchars(&u.text));
        assert!(
            u.from[1].new_start == u.from[0].new_end + 1,
            "the joining space sits between the spans"
        );
        // Backspace merge with no space is structural too.
        let mut t2 = BlockTracker::default();
        t2.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let r = t2.sync(&blocks(&format!("{A}{B}\n")), None);
        assert_eq!(r.updates.len(), 1, "{r:?}");
        assert!(!r.updates[0].edited);
        assert_eq!(r.updates[0].from.len(), 2);
    }

    #[test]
    fn merge_then_split_preserves_lineage() {
        let mut t = BlockTracker::default();
        t.sync(&blocks(&format!("{A}\n\n{B}\n")), None);
        let merged = format!("{A} {B}");
        t.sync(&blocks(&format!("{merged}\n")), None);
        let merged_id = t.id_at(0).cloned().unwrap();
        // Split at a new boundary, inside what was A.
        let at = merged.find("cost").unwrap();
        let (h1, h2) = merged.split_at(at);
        let h2 = h2.trim_start();
        let r = t.sync(&blocks(&format!("{h1}\n\n{h2}\n")), None);
        assert_eq!(r.updates.len(), 2, "{r:?}");
        assert!(r.updates.iter().all(|u| !u.edited));
        assert!(
            r.updates
                .iter()
                .all(|u| u.from.iter().all(|s| s.block_id == merged_id))
        );
        assert_eq!(r.updates[1].from[0].end, nchars(&merged));
    }

    /// Lineage is linear: a 4,000-paragraph sync (one paragraph split in the
    /// middle) stays fast. The window trim keeps the diff on the split alone.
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
        let parent_id = t.id_at(2_000).cloned().unwrap();
        let start = std::time::Instant::now();
        let r = t.sync(&parsed, None);
        let elapsed = start.elapsed();
        assert_eq!(r.updates.len(), 2, "the one split is found: {r:?}");
        assert!(r.updates.iter().all(|u| !u.edited));
        assert!(
            r.updates
                .iter()
                .all(|u| u.from.iter().all(|s| s.block_id == parent_id))
        );
        assert_eq!(r.updates[1].from[0].end, nchars(&mid));
        // Neither half is similar enough to keep the parent id, so the parent
        // is reported removed (its spans above still carry the lineage).
        assert!(
            r.removed.is_empty() || r.removed == vec![parent_id.clone()],
            "removed: {removed:?}",
            removed = r.removed
        );
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "a 4,000-paragraph sync stays linear, took {elapsed:?}"
        );
    }

    /// The identical-text pass as it was, comparing every new block with every old one: the
    /// reference for [`claim_identical`].
    fn claim_identical_by_scan(
        old: &[(usize, Tracked)],
        claimed: &mut [bool],
        assign: &mut [Option<usize>],
        blocks: &[Block],
    ) {
        for (i, b) in blocks.iter().enumerate() {
            if !trackable(b) || assign.get(i).is_some_and(Option::is_some) {
                continue;
            }
            let j = pick(old, claimed, i, None, |t| (t.text == b.text).then_some(1.0));
            claim(assign, claimed, i, j);
        }
    }

    fn tracked(src: &str) -> Vec<(usize, Tracked)> {
        let mut t = BlockTracker::default();
        t.sync(&blocks(src), None);
        t.entries
            .into_iter()
            .enumerate()
            .filter_map(|(i, e)| e.map(|e| (i, e)))
            .collect()
    }

    /// Repeated, empty and `^id` paragraphs in any order get the same old block as the old pass
    /// gave them, whatever the earlier passes had already claimed.
    #[test]
    fn identical_text_is_matched_as_a_full_scan_matches_it() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % n).unwrap()
        };
        let pool = [
            A,
            B,
            "Same.",
            "Same.",
            "",
            "---",
            "Short one.",
            "Named. ^x",
            "# Head",
        ];
        let note = |next: &mut dyn FnMut(u64) -> usize| {
            let n = next(24);
            (0..n)
                .map(|_| pool[next(pool.len() as u64)])
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        for round in 0..3_000 {
            let old = tracked(&note(&mut next));
            let new = blocks(&note(&mut next));
            let mut claimed = vec![false; old.len()];
            let mut assign = vec![None; new.len()];
            for i in 0..new.len() {
                if !old.is_empty() && next(8) == 0 {
                    let j = next(old.len() as u64);
                    if !claimed[j] {
                        claim(&mut assign, &mut claimed, i, Some(j));
                    }
                }
            }
            let (mut claimed_by_scan, mut by_scan) = (claimed.clone(), assign.clone());
            claim_identical(&old, &mut claimed, &mut assign, &new);
            claim_identical_by_scan(&old, &mut claimed_by_scan, &mut by_scan, &new);
            assert_eq!(assign, by_scan, "round {round}");
            assert_eq!(claimed, claimed_by_scan, "round {round}");
        }
    }

    #[test]
    fn a_long_note_looks_up_each_paragraph_once() {
        let paras: Vec<String> = (0..3_000).map(|i| format!("Paragraph {i}.")).collect();
        let old = tracked(&paras.join("\n\n"));
        let mut moved = paras;
        moved.swap(10, 2_900);
        let new = blocks(&moved.join("\n\n"));
        let mut claimed = vec![false; old.len()];
        let mut assign = vec![None; new.len()];
        let looks = claim_identical(&old, &mut claimed, &mut assign, &new);
        assert!(looks <= 3_100, "{looks} looks");
        assert_eq!(claimed.iter().filter(|c| **c).count(), 3_000);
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
        assert_eq!(r.updates.len(), 1);
        assert!(r.updates[0].edited);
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
        assert_eq!(r.updates.len(), 1, "only the new block is new");
        assert!(r.updates[0].edited && r.updates[0].from.is_empty());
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
        assert_eq!(r.updates.len(), 300);
        assert!(r.updates.iter().all(|u| u.edited));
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
