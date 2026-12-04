//! Related blocks from other notes: plain keyword overlap over the workspace. The meaning-based
//! version, used when embeddings are on, is in [`crate::semantic`].

use std::collections::BTreeSet;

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

fn clip(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

/// An earlier block that is worth quoting, before any ranking.
pub(crate) struct Candidate {
    pub(crate) earlier: Earlier,
    /// The block's whole text (`earlier.block.text` is clipped).
    pub(crate) full: String,
}

/// The prose blocks of one note that could be quoted as an earlier note: long enough, and
/// not an id line, code or table.
pub(crate) fn candidates(meta: &NoteMeta, text: &str) -> Vec<Candidate> {
    let note_id = meta
        .id
        .as_ref()
        .map_or_else(|| meta.path.to_string(), |id| id.as_str().to_owned());
    let doc = delu_md::parse(text);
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
            earlier: Earlier {
                block: EarlierBlock::new(note_id.clone(), block_id, clip(&b.text)),
                title: meta.title.clone(),
            },
            full: b.text.clone(),
        });
    }
    out
}

/// The best `limit` blocks of other notes that share keywords with `review`.
///
/// Ties break by path then position, so the result is deterministic. This parses every other
/// note on each run; [`SemanticIndex`](crate::semantic::SemanticIndex) replaces it when
/// embeddings are on.
pub(crate) fn retrieve<V: Vault, C: Clock, I: IdGen>(
    ws: &Workspace<V, C, I>,
    own: &VaultPath,
    review: &[BlockText],
    limit: usize,
) -> Vec<Earlier> {
    let wanted: BTreeSet<String> = review.iter().flat_map(|b| keywords(&b.text)).collect();
    if wanted.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut scored: Vec<(usize, Earlier)> = Vec::new();
    for meta in ws.notes().filter(|m| &m.path != own) {
        let Some(text) = ws.text(&meta.path) else {
            continue;
        };
        for c in candidates(meta, text) {
            let overlap = keywords(&c.full).intersection(&wanted).count();
            if overlap >= MIN_OVERLAP {
                scored.push((overlap, c.earlier));
            }
        }
    }
    scored.sort_by(|(sa, a), (sb, b)| {
        sb.cmp(sa)
            .then_with(|| a.block.note_id.cmp(&b.block.note_id))
            .then_with(|| a.block.block_id.cmp(&b.block.block_id))
    });
    scored.into_iter().take(limit).map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use delu_ports::{FixedClock, MemoryVault, SeqIdGen};
    use futures::executor::block_on;

    use super::*;

    fn ws(files: &[(&str, &str)]) -> Workspace<MemoryVault, FixedClock, SeqIdGen> {
        let vault = MemoryVault::new();
        for (p, t) in files {
            vault.put(p, t).unwrap();
        }
        block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqIdGen::new("i"),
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

    #[test]
    fn long_blocks_are_clipped() {
        let long = format!("Parking mandates housing {}", "word ".repeat(400));
        let w = ws(&[("a.md", long.as_str())]);
        let own = VaultPath::new("zz.md").unwrap();
        let got = retrieve(&w, &own, &review("parking mandates housing"), 5);
        assert_eq!(got[0].block.text.chars().count(), MAX_CHARS);
    }
}
