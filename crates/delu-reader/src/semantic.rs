//! Related blocks from other notes by meaning: nearest neighbours over local embeddings.

use std::collections::BTreeMap;
use std::sync::Arc;

use delu_ai::BlockText;
use delu_core::Workspace;
use delu_embed::{DEDUPE_THRESHOLD, Embedder, FlatIndex, cosine};
use delu_ports::{Clock, IdGen, Vault, VaultPath};

use crate::retrieve::{BlockSpot, Earlier, candidates, clip, quote_spots, text_hash};

/// Cosine similarity needed before a block counts as related.
///
/// Measured on `potion-base-8M`: sentences on one topic score 0.5 to 0.7, unrelated ones
/// below 0.15.
pub(crate) const MIN_SIMILARITY: f32 = 0.4;

/// Where an indexed block is; its text is read from the note when it is quoted, not kept here.
#[derive(Debug)]
struct Entry {
    path: VaultPath,
    spot: BlockSpot,
}

/// Remembers the meaning of each quote and says whether a new one repeats an old one.
///
/// "Repeats" means cosine similarity above [`DEDUPE_THRESHOLD`] (BRIEF §5.4). The first quote
/// ever shown to it is never a repeat.
pub(crate) struct QuoteMemory<'a> {
    embedder: &'a dyn Embedder,
    seen: Vec<Vec<f32>>,
}

impl<'a> QuoteMemory<'a> {
    pub(crate) fn new(embedder: &'a dyn Embedder) -> Self {
        Self {
            embedder,
            seen: Vec::new(),
        }
    }

    /// Stores `quote` and returns true if an earlier one means the same.
    pub(crate) fn is_repeat(&mut self, quote: &str) -> bool {
        let v = self.embedder.embed(quote);
        let repeat = self.seen.iter().any(|s| cosine(s, &v) > DEDUPE_THRESHOLD);
        self.seen.push(v);
        repeat
    }
}

/// Every prose block of every note as a vector, kept in step with the workspace.
///
/// Notes are re-embedded only when their text changed since the last search, so a run costs the
/// edited notes plus one scan.
pub(crate) struct SemanticIndex {
    embedder: Arc<dyn Embedder>,
    index: FlatIndex<Entry>,
    /// A hash of each indexed note's text, to spot changes.
    seen: BTreeMap<VaultPath, u64>,
}

impl SemanticIndex {
    pub(crate) fn new(embedder: Arc<dyn Embedder>) -> Self {
        let dim = embedder.dim();
        Self {
            embedder,
            index: FlatIndex::new(dim),
            seen: BTreeMap::new(),
        }
    }

    /// Brings the index in line with the notes in `ws`.
    fn sync<V: Vault, C: Clock, I: IdGen>(&mut self, ws: &Workspace<V, C, I>) {
        let gone: Vec<VaultPath> = self
            .seen
            .keys()
            .filter(|p| ws.note(p).is_none())
            .cloned()
            .collect();
        for p in &gone {
            self.seen.remove(p);
        }
        let mut stale: Vec<&VaultPath> = gone.iter().collect();
        let mut fresh = Vec::new();
        for meta in ws.notes() {
            let Some(text) = ws.text(&meta.path) else {
                continue;
            };
            let h = text_hash(text);
            if self.seen.get(&meta.path) != Some(&h) {
                stale.push(&meta.path);
                fresh.push((meta, text, h));
            }
        }
        if stale.is_empty() {
            return;
        }
        self.index.retain(|e| !stale.contains(&&e.path));
        for (meta, text, h) in fresh {
            let doc = delu_md::parse(text);
            for c in candidates(meta, &doc) {
                let v = self.embedder.embed(&clip(c.full));
                self.index.add(
                    Entry {
                        path: meta.path.clone(),
                        spot: c.spot,
                    },
                    &v,
                );
            }
            self.seen.insert(meta.path.clone(), h);
        }
    }

    /// The cosine similarity of the closest block to `text` among the notes `out` does not leave
    /// out; 0 when there is none.
    pub(crate) fn strongest<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        out: &dyn Fn(&VaultPath) -> bool,
        text: &str,
    ) -> f32 {
        self.sync(ws);
        let q = self.embedder.embed(text);
        self.index
            .search_by(&q, 1, |e| !out(&e.path))
            .first()
            .map_or(0.0, |h| h.score)
    }

    /// The best `limit` blocks closest in meaning to any block of `review`, from the notes `out`
    /// does not leave out.
    ///
    /// Best score first; ties break by note id then block id, so the result is deterministic.
    pub(crate) fn retrieve<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        out: &dyn Fn(&VaultPath) -> bool,
        review: &[BlockText],
        limit: usize,
    ) -> Vec<Earlier> {
        if limit == 0 || review.is_empty() {
            return Vec::new();
        }
        self.sync(ws);
        let mut best: BTreeMap<(&str, &str), (f32, &Entry)> = BTreeMap::new();
        for b in review {
            let q = self.embedder.embed(&b.text);
            for hit in self.index.search_by(&q, limit, |e| !out(&e.path)) {
                if hit.score < MIN_SIMILARITY {
                    break;
                }
                let e = &hit.key;
                let key = (e.spot.note_id.as_str(), e.spot.block_id.as_str());
                let slot = best.entry(key).or_insert((hit.score, e));
                if hit.score > slot.0 {
                    *slot = (hit.score, e);
                }
            }
        }
        let mut ranked: Vec<(f32, &Entry)> = best.into_values().collect();
        // The map is ordered by (note id, block id), and the sort is stable.
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let top = ranked
            .into_iter()
            .take(limit)
            .map(|(_, e)| (e.path.clone(), e.spot.clone()))
            .collect();
        quote_spots(ws, top)
    }
}

#[cfg(test)]
mod tests {
    use delu_embed::HashingEmbedder;

    use super::*;

    #[test]
    fn the_same_meaning_is_a_repeat_and_a_new_one_is_not() {
        let e = HashingEmbedder::new(128);
        let mut m = QuoteMemory::new(&e);
        assert!(!m.is_repeat("Minimum parking mandates raise housing costs"));
        assert!(m.is_repeat("minimum parking mandates raise housing costs!"));
        assert!(!m.is_repeat("Tomato seedlings need six hours of sun"));
        assert!(m.is_repeat("tomato seedlings need six hours of sun."));
    }

    #[test]
    fn a_text_with_nothing_to_embed_is_never_a_repeat() {
        let e = HashingEmbedder::new(16);
        let mut m = QuoteMemory::new(&e);
        assert!(!m.is_repeat("?! ."));
        assert!(!m.is_repeat("?! ."));
    }
}
