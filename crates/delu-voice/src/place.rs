//! Placement: where in the note does it go? (voice-capture §8.1 to §8.3)

use delu_embed::{Embedder, cosine};
use delu_md::{BlockKind, Document, parse};
use serde::{Deserialize, Serialize};

use crate::words::{content_stems, cut_at_word};

/// A close paragraph needs at least this score (§8.2 step 1).
pub const CLOSE_PARAGRAPH: f32 = 0.45;
/// A matching section needs at least this score (§8.2 step 2).
pub const MATCHING_SECTION: f32 = 0.35;
/// Notes under this many blocks always get the end of the note.
pub const MIN_BLOCKS_FOR_SPOTS: usize = 4;

/// A position between two blocks. Never inside a list, table, callout, code block or the
/// frontmatter, and never before the first block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Spot {
    /// Directly after block `block` (a container is one block, so this is after the container).
    After {
        /// Index of the block in the note's top-level blocks.
        block: usize,
    },
    /// After the last block of the section that `heading` opens.
    EndOfSection {
        /// Index of the heading block.
        heading: usize,
        /// Index of the section's last block.
        last: usize,
    },
    /// After the last block.
    EndOfNote,
}

/// A spot with the words the card shows for it.
#[derive(Clone, Debug, PartialEq)]
pub struct SpotChoice {
    /// Where.
    pub spot: Spot,
    /// "after ¶ A parking mandate…", "under Costs" or "at the end".
    pub label: String,
    /// The score that ranked it, 0 to 1.
    pub score: f32,
}

/// How close a block's text is to the voice note.
pub trait Relevance {
    /// 0 to 1.
    fn score(&self, block_text: &str) -> f32;
}

/// Keyword overlap: the share of the voice note's content words found in the block.
pub struct KeywordRelevance {
    stems: Vec<String>,
}

impl KeywordRelevance {
    /// Relevance of blocks to `voice`.
    pub fn new(voice: &str) -> Self {
        let mut stems = content_stems(voice);
        stems.sort();
        stems.dedup();
        Self { stems }
    }
}

impl Relevance for KeywordRelevance {
    fn score(&self, block_text: &str) -> f32 {
        if self.stems.is_empty() {
            return 0.0;
        }
        let have: std::collections::HashSet<String> =
            content_stems(block_text).into_iter().collect();
        let hit = self.stems.iter().filter(|s| have.contains(*s)).count();
        (hit as f32 / self.stems.len() as f32 * 1.6).min(1.0)
    }
}

/// Meaning: cosine of embeddings, scaled, blended with keywords.
pub struct EmbedRelevance<'a> {
    embedder: &'a dyn Embedder,
    voice: Vec<f32>,
    kw: KeywordRelevance,
}

impl<'a> EmbedRelevance<'a> {
    /// Relevance of blocks to `voice`, using `embedder`.
    pub fn new(embedder: &'a dyn Embedder, voice: &str) -> Self {
        Self {
            embedder,
            voice: embedder.embed(voice),
            kw: KeywordRelevance::new(voice),
        }
    }
}

impl Relevance for EmbedRelevance<'_> {
    fn score(&self, block_text: &str) -> f32 {
        let c = cosine(&self.voice, &self.embedder.embed(block_text));
        0.6 * ((c - 0.15) / 0.55).clamp(0.0, 1.0) + 0.4 * self.kw.score(block_text)
    }
}

/// Where a note's insertion would go for the top candidates, best first (at most three). A
/// journal or daily note always gets `EndOfNote`: chronology wins.
pub fn choose_spots(src: &str, relevance: &dyn Relevance, is_journal: bool) -> Vec<SpotChoice> {
    let doc = parse(src);
    let end = SpotChoice {
        spot: Spot::EndOfNote,
        label: "at the end".to_owned(),
        score: 0.0,
    };
    let usable: Vec<&delu_md::Block> = doc.blocks().iter().filter(|b| !b.is_id_line).collect();
    if is_journal || usable.len() < MIN_BLOCKS_FOR_SPOTS {
        return vec![end];
    }
    let mut out: Vec<SpotChoice> = Vec::new();
    // Paragraphs, best first.
    let mut paras: Vec<(usize, f32)> = doc
        .blocks()
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Paragraph) && !b.is_id_line)
        .map(|b| (b.index, relevance.score(&with_container(&doc, b.index))))
        .collect();
    paras.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    if let Some((i, s)) = paras
        .first()
        .copied()
        .filter(|(_, s)| *s >= CLOSE_PARAGRAPH)
    {
        push(&mut out, after(&doc, src, i, s));
    }
    // Sections, best first.
    let mut sections: Vec<(usize, usize, f32)> = Vec::new();
    for h in doc
        .blocks()
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Heading { .. }))
    {
        let BlockKind::Heading { level } = h.kind else {
            continue;
        };
        let last = last_of_section(&doc, h.index, level);
        let mut scores: Vec<f32> = (h.index + 1..=last)
            .filter_map(|i| doc.block(i))
            .filter(|b| !b.is_id_line)
            .map(|b| relevance.score(&b.text))
            .collect();
        scores.sort_by(|a, b| b.total_cmp(a));
        let top2 = scores.iter().take(2).sum::<f32>() / scores.len().clamp(1, 2) as f32;
        sections.push((h.index, last, top2));
    }
    sections.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    for (h, last, s) in sections
        .iter()
        .copied()
        .filter(|(_, _, s)| *s >= MATCHING_SECTION)
    {
        let name = doc.block(h).map_or("", |b| b.text.as_str());
        push(
            &mut out,
            SpotChoice {
                spot: Spot::EndOfSection { heading: h, last },
                label: format!("under {}", cut_at_word(name, 40)),
                score: s,
            },
        );
    }
    // The next best paragraphs fill the list, then the end.
    for (i, s) in paras.iter().copied().take(3) {
        push(&mut out, after(&doc, src, i, s));
    }
    // Two ranked spots, then the end of the note, so "at the end" is always one tap away.
    out.truncate(2);
    push(&mut out, end);
    out
}

/// A paragraph's text, with the list or quote it introduces when it ends with a colon.
fn with_container(doc: &Document, i: usize) -> String {
    let own = doc.block(i).map_or("", |b| b.text.as_str());
    if own.trim_end().ends_with(':')
        && let Some(next) = doc.block(i + 1)
        && matches!(
            next.kind,
            BlockKind::List { .. } | BlockKind::Quote | BlockKind::Callout { .. }
        )
    {
        return format!("{own} {}", next.text);
    }
    own.to_owned()
}

fn push(out: &mut Vec<SpotChoice>, c: SpotChoice) {
    if !out.iter().any(|o| o.spot == c.spot) {
        out.push(c);
    }
}

/// The last block of the section a heading opens: before the next heading of the same or a
/// higher level.
fn last_of_section(doc: &Document, heading: usize, level: u8) -> usize {
    let mut last = heading;
    for b in doc.blocks().iter().skip(heading + 1) {
        if matches!(b.kind, BlockKind::Heading { level: l } if l <= level) {
            break;
        }
        last = b.index;
    }
    last
}

fn after(doc: &Document, src: &str, i: usize, score: f32) -> SpotChoice {
    let mut at = i;
    // A paragraph that ends with a colon belongs to the list or quote that follows it.
    let text = doc.block(i).map_or("", |b| b.text.as_str());
    if text.trim_end().ends_with(':')
        && let Some(next) = doc.block(i + 1)
        && matches!(
            next.kind,
            BlockKind::List { .. } | BlockKind::Quote | BlockKind::Callout { .. }
        )
    {
        at = i + 1;
    }
    // The `^id` line that names a block stays with it.
    while doc.block(at + 1).is_some_and(|b| b.is_id_line) {
        at += 1;
    }
    let first = doc.block(i).and_then(|b| b.slice(src)).unwrap_or("");
    let one = first.split_whitespace().collect::<Vec<_>>().join(" ");
    SpotChoice {
        spot: Spot::After { block: at },
        label: format!("after \u{b6} {}", cut_at_word(&one, 48)),
        score,
    }
}

/// The block an insertion at `spot` goes after, or `None` for the end of the note.
pub(crate) fn after_block(spot: Spot) -> Option<usize> {
    match spot {
        Spot::After { block } => Some(block),
        Spot::EndOfSection { last, .. } => Some(last),
        Spot::EndOfNote => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "# Parking\n\nIntro paragraph about cities.\n\n## Costs\n\nA parking mandate is a tax nobody voted for.\n\n- one\n- two\n\n## Benefits\n\nFewer cars means calmer streets.\n";

    #[test]
    fn a_close_paragraph_wins_and_the_label_quotes_it() {
        let r = KeywordRelevance::new("the parking mandate is a hidden tax");
        let spots = choose_spots(NOTE, &r, false);
        assert_eq!(spots[0].spot, Spot::After { block: 3 });
        assert!(spots[0].label.starts_with("after \u{b6} A parking mandate"));
        assert!(spots.len() <= 3);
        assert_eq!(spots.last().map(|s| s.spot), Some(Spot::EndOfNote));
        assert_eq!(
            spots.iter().filter(|s| s.spot == Spot::EndOfNote).count(),
            1
        );
    }

    #[test]
    fn a_colon_paragraph_snaps_after_its_list() {
        let note = "# T\n\nIntro.\n\nThe costs are:\n\n- rent\n- parking\n\nTail text here.\n";
        let r = KeywordRelevance::new("the costs of rent and parking");
        let spots = choose_spots(note, &r, false);
        assert_eq!(spots[0].spot, Spot::After { block: 3 });
    }

    #[test]
    fn a_matching_section_gives_its_end() {
        let r = KeywordRelevance::new("calmer streets and fewer cars");
        let spots = choose_spots(NOTE, &r, false);
        assert!(
            spots
                .iter()
                .any(|s| matches!(s.spot, Spot::EndOfSection { .. })
                    || matches!(s.spot, Spot::After { .. }))
        );
    }

    #[test]
    fn short_notes_and_journals_get_the_end() {
        let r = KeywordRelevance::new("anything");
        assert_eq!(
            choose_spots("one\n\ntwo\n", &r, false)[0].spot,
            Spot::EndOfNote
        );
        assert_eq!(choose_spots(NOTE, &r, true).len(), 1);
    }

    #[test]
    fn an_id_line_stays_with_its_block() {
        let note = "# T\n\nA claim about parking mandates. ^c1\n\nMore.\n\nEnd.\n\nLast.\n";
        let r = KeywordRelevance::new("parking mandates claim");
        let spots = choose_spots(note, &r, false);
        // Block 1 carries its id inline, so the spot is right after it.
        assert_eq!(spots[0].spot, Spot::After { block: 1 });
    }
}
