//! Related blocks from other notes: plain keyword overlap over the workspace. The meaning-based
//! version, used when embeddings are on, is in [`crate::semantic`].

use std::collections::{BTreeMap, BTreeSet};

use delu_ai::{BlockText, EarlierBlock};
use delu_core::{NoteMeta, Workspace};
use delu_md::BlockKind;
use delu_ports::{Clock, IdGen, Vault, VaultPath};

/// Earlier blocks sent with each run.
pub(crate) const MAX_EARLIER: usize = 5;
/// Shared keywords needed before a block counts as related.
const MIN_OVERLAP: usize = 2;
/// A related block needs at least this many words to be worth quoting.
pub(crate) const MIN_WORDS: usize = 5;
/// Longest earlier block sent, in chars.
const MAX_CHARS: usize = 800;

const STOP: [&str; 24] = [
    "that", "this", "with", "have", "from", "they", "will", "would", "there", "their", "about",
    "which", "been", "were", "what", "when", "than", "then", "them", "these", "those", "some",
    "also", "into",
];

/// An earlier block and the title of the note it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Earlier {
    pub(crate) block: EarlierBlock,
    pub(crate) title: String,
}

fn keywords(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_lowercase)
        .filter(|w| !STOP.contains(&w.as_str()))
        .collect()
}

pub(crate) fn clip(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

/// A cheap hash of a note's text (FNV-1a), to tell whether it changed since it was indexed.
pub(crate) fn text_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Where an earlier block is: enough to quote it later without keeping a copy of its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockSpot {
    pub(crate) note_id: String,
    pub(crate) block_id: String,
    /// The block's index in a parse of the note's text.
    pub(crate) index: usize,
}

/// An earlier block that is worth quoting, before any ranking.
pub(crate) struct Candidate<'t> {
    pub(crate) spot: BlockSpot,
    /// The block's whole text, borrowed from the parse (used for keywords or embeddings).
    pub(crate) full: &'t str,
}

/// The note id an earlier block of `meta` is cited under.
fn note_id_of(meta: &NoteMeta) -> String {
    meta.id
        .as_ref()
        .map_or_else(|| meta.path.to_string(), |id| id.as_str().to_owned())
}

/// The prose blocks of one parsed note that could be quoted as an earlier note: long enough,
/// and not an id line, code or table.
pub(crate) fn candidates<'t>(meta: &NoteMeta, doc: &'t delu_md::Document) -> Vec<Candidate<'t>> {
    let note_id = note_id_of(meta);
    let mut out = Vec::new();
    for b in doc.blocks() {
        let prose = matches!(
            b.kind,
            BlockKind::Paragraph
                | BlockKind::List { .. }
                | BlockKind::Quote
                | BlockKind::Callout { .. }
                | BlockKind::Heading { .. }
        );
        if !prose || b.is_id_line || b.text.split_whitespace().count() < MIN_WORDS {
            continue;
        }
        let block_id =
            b.id.as_ref()
                .map_or_else(|| format!("p{}", b.index), |id| format!("^{id}"));
        out.push(Candidate {
            spot: BlockSpot {
                note_id: note_id.clone(),
                block_id,
                index: b.index,
            },
            full: &b.text,
        });
    }
    out
}

/// Turns ranked spots into earlier blocks, reading each one's text from the note as it is now
/// (one parse per note named). A spot whose block is gone is skipped.
pub(crate) fn quote_spots<V: Vault, C: Clock, I: IdGen>(
    ws: &Workspace<V, C, I>,
    spots: Vec<(VaultPath, BlockSpot)>,
) -> Vec<Earlier> {
    let mut parsed: BTreeMap<VaultPath, delu_md::Document> = BTreeMap::new();
    let mut out = Vec::new();
    for (path, spot) in spots {
        let (Some(meta), Some(text)) = (ws.note(&path), ws.text(&path)) else {
            continue;
        };
        let doc = parsed
            .entry(path.clone())
            .or_insert_with(|| delu_md::parse(text));
        let Some(b) = doc.block(spot.index) else {
            continue;
        };
        out.push(Earlier {
            block: EarlierBlock::new(spot.note_id, spot.block_id, clip(&b.text)),
            title: meta.title.clone(),
        });
    }
    out
}

/// One indexed note: its text hash and the keywords of each block worth quoting.
#[derive(Debug, Default)]
struct NoteKeywords {
    hash: u64,
    blocks: Vec<(BlockSpot, BTreeSet<String>)>,
}

/// Keywords of every quotable block of every note, re-parsed only when a note's text changes
/// (C09-03): a run hashes the notes and scores the cached keywords instead of parsing the
/// whole library again.
#[derive(Debug, Default)]
pub(crate) struct KeywordIndex {
    notes: BTreeMap<VaultPath, NoteKeywords>,
}

impl KeywordIndex {
    fn sync<V: Vault, C: Clock, I: IdGen>(&mut self, ws: &Workspace<V, C, I>) {
        self.notes.retain(|p, _| ws.note(p).is_some());
        for meta in ws.notes() {
            let Some(text) = ws.text(&meta.path) else {
                continue;
            };
            let h = text_hash(text);
            if self.notes.get(&meta.path).is_some_and(|n| n.hash == h) {
                continue;
            }
            let doc = delu_md::parse(text);
            let blocks = candidates(meta, &doc)
                .into_iter()
                .map(|c| (c.spot, keywords(c.full)))
                .collect();
            self.notes
                .insert(meta.path.clone(), NoteKeywords { hash: h, blocks });
        }
    }

    /// The best `limit` blocks of the notes `out` lets in that share keywords with `review`.
    ///
    /// Ties break by note id then block id, so the result is deterministic.
    pub(crate) fn retrieve<V: Vault, C: Clock, I: IdGen>(
        &mut self,
        ws: &Workspace<V, C, I>,
        out: &dyn Fn(&VaultPath) -> bool,
        review: &[BlockText],
        limit: usize,
    ) -> Vec<Earlier> {
        let wanted: BTreeSet<String> = review.iter().flat_map(|b| keywords(&b.text)).collect();
        if wanted.is_empty() || limit == 0 {
            return Vec::new();
        }
        self.sync(ws);
        let mut scored: Vec<(usize, &VaultPath, &BlockSpot)> = Vec::new();
        for (path, note) in self.notes.iter().filter(|(p, _)| !out(p)) {
            for (spot, kw) in &note.blocks {
                let overlap = kw.intersection(&wanted).count();
                if overlap >= MIN_OVERLAP {
                    scored.push((overlap, path, spot));
                }
            }
        }
        scored.sort_by(|(sa, _, a), (sb, _, b)| {
            sb.cmp(sa)
                .then_with(|| a.note_id.cmp(&b.note_id))
                .then_with(|| a.block_id.cmp(&b.block_id))
        });
        let top = scored
            .into_iter()
            .take(limit)
            .map(|(_, p, s)| (p.clone(), s.clone()))
            .collect();
        quote_spots(ws, top)
    }
}

/// [`KeywordIndex::retrieve`] over a fresh index.
#[cfg(test)]
pub(crate) fn retrieve<V: Vault, C: Clock, I: IdGen>(
    ws: &Workspace<V, C, I>,
    own: &VaultPath,
    review: &[BlockText],
    limit: usize,
) -> Vec<Earlier> {
    KeywordIndex::default().retrieve(ws, &|p| p == own, review, limit)
}

#[cfg(test)]
mod tests {
    use delu_ports::{FixedClock, MemoryVault, SeqUlidGen};
    use futures::executor::block_on;

    use super::*;

    fn ws(files: &[(&str, &str)]) -> Workspace<MemoryVault, FixedClock, SeqUlidGen> {
        let vault = MemoryVault::new();
        for (p, t) in files {
            vault.put(p, t).unwrap();
        }
        block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqUlidGen::new(),
        ))
        .unwrap()
    }

    fn review(text: &str) -> Vec<BlockText> {
        vec![BlockText::new("b1", text)]
    }

    #[test]
    fn ranks_by_overlap_and_skips_own_note() {
        let w = ws(&[
            ("me.md", "Parking mandates raise housing costs for renters."),
            (
                "a.md",
                "Parking mandates raise housing costs for renters everywhere.",
            ),
            (
                "b.md",
                "Bike lanes and parking reform are discussed here at length.",
            ),
            (
                "c.md",
                "Completely unrelated gardening advice about tomatoes.",
            ),
        ]);
        let own = VaultPath::new("me.md").unwrap();
        let got = retrieve(
            &w,
            &own,
            &review("Parking mandates raise housing costs."),
            5,
        );
        let notes: Vec<_> = got.iter().map(|e| e.block.note_id.as_str()).collect();
        assert_eq!(notes, ["a.md"], "b.md shares only one keyword");
        assert_eq!(got.first().map(|e| e.title.as_str()), Some("a"));
    }

    #[test]
    fn limit_ordering_and_block_ids() {
        let mut files = Vec::new();
        for i in 0..8 {
            files.push((
                format!("n{i}.md"),
                format!("# T{i}\n\nParking mandates raise housing costs again {i}. ^id{i}\n"),
            ));
        }
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let w = ws(&refs);
        let own = VaultPath::new("zz.md").unwrap();
        let got = retrieve(
            &w,
            &own,
            &review("parking mandates and housing costs"),
            MAX_EARLIER,
        );
        assert_eq!(got.len(), 5);
        assert_eq!(got[0].block.note_id.as_str(), "n0.md");
        assert_eq!(got[0].block.block_id.as_str(), "^id0");
    }

    #[test]
    fn nothing_to_match_gives_nothing() {
        let w = ws(&[("a.md", "Parking mandates raise housing costs for renters.")]);
        let own = VaultPath::new("zz.md").unwrap();
        assert!(retrieve(&w, &own, &review("a an the"), 5).is_empty());
        assert!(retrieve(&w, &own, &review("parking mandates housing"), 0).is_empty());
        assert!(retrieve(&w, &own, &[], 5).is_empty());
    }

    /// C09-03: a note is parsed again only when its text changed.
    #[test]
    fn the_index_follows_edits_without_reparsing_unchanged_notes() {
        let mut w = ws(&[("a.md", "Parking mandates raise housing costs for renters.")]);
        let own = VaultPath::new("zz.md").unwrap();
        let mut idx = KeywordIndex::default();
        let q = review("parking mandates housing");
        assert_eq!(idx.retrieve(&w, &|p| *p == own, &q, 5).len(), 1);
        let a = VaultPath::new("a.md").unwrap();
        let h = idx.notes[&a].hash;
        assert_eq!(idx.retrieve(&w, &|p| *p == own, &q, 5).len(), 1);
        assert_eq!(idx.notes[&a].hash, h);
        block_on(w.apply_block_edit(&a, 0, "Tomatoes need sun and water every summer day."))
            .unwrap();
        assert!(
            idx.retrieve(&w, &|p| *p == own, &q, 5).is_empty(),
            "the edit is seen"
        );
        assert_ne!(idx.notes[&a].hash, h);
    }

    #[test]
    fn long_blocks_are_clipped() {
        let long = format!("Parking mandates housing {}", "word ".repeat(400));
        let w = ws(&[("a.md", long.as_str())]);
        let own = VaultPath::new("zz.md").unwrap();
        let got = retrieve(&w, &own, &review("parking mandates housing"), 5);
        assert_eq!(got[0].block.text.chars().count(), MAX_CHARS);
    }
}
