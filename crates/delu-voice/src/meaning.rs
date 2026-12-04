//! Local candidates: which notes does this voice note sound like? (voice-capture §7.1)
//!
//! Needs no network and no key. Meaning comes from a [`delu_embed::Embedder`] when the host has
//! one, and from keyword overlap otherwise (the web build until it has embeddings). Cost grows
//! with the text searched, not with the vault: a first pass over note text finds the closest
//! [`DEEP_NOTES`] notes, and only those are split into blocks and embedded.

use std::collections::HashMap;

use delu_embed::{Embedder, cosine};
use delu_md::{BlockKind, parse};
use serde::{Deserialize, Serialize};

use crate::words::{content_stems, cut_at_word, flat, stem, words};

/// How many notes get a block-level look.
pub const DEEP_NOTES: usize = 24;
/// The longest passage kept as a reason, in characters.
pub const PASSAGE_CHARS: usize = 160;

/// A note's path in the library, the identity of a routing target.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NoteKey(String);

impl NoteKey {
    /// A key from a library path such as `Essays/Parking.md`.
    pub fn new(path: &str) -> Self {
        Self(path.to_owned())
    }

    /// The path.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What routing needs to know about one note. The host builds these from its library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteText {
    /// The note's path.
    pub key: NoteKey,
    /// Its title.
    pub title: String,
    /// Its aliases.
    pub aliases: Vec<String>,
    /// Its tags, without the `#`.
    pub tags: Vec<String>,
    /// Its folder, empty at the root.
    pub folder: String,
    /// When it was last edited, milliseconds since the epoch.
    pub modified_ms: i64,
    /// True for a daily note or a note in the journal folder.
    pub is_journal: bool,
    /// The Markdown source.
    pub body: String,
}

/// The closest passage of a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    /// Index of the block in the note's top-level blocks.
    pub block: usize,
    /// The block's first 160 characters, as written, on one line.
    pub text: String,
    /// How close it is, 0 to 1.
    pub score: f32,
}

/// One note's meaning score against a voice note.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Index into the notes given.
    pub note: usize,
    /// 0 to 1: 0.7 x the best block + 0.3 x the mean of the top three.
    pub meaning: f32,
    /// The best passage.
    pub passage: Option<Passage>,
}

struct Query {
    stems: Vec<String>,
}

/// The query's stems, for scanning text without building a set per note.
struct QueryIndex<'a> {
    stems: &'a [String],
    first_chars: Vec<char>,
}

impl<'a> QueryIndex<'a> {
    fn new(stems: &'a [String]) -> Self {
        let mut first_chars: Vec<char> = stems.iter().filter_map(|s| s.chars().next()).collect();
        first_chars.sort_unstable();
        first_chars.dedup();
        Self { stems, first_chars }
    }

    /// A bitmask of the query stems that `text` holds.
    fn scan(&self, text: &str) -> u64 {
        let mut mask = 0;
        for word in text.split(|c: char| !(c.is_alphanumeric() || c == '\'')) {
            let Some(c) = word.chars().next() else {
                continue;
            };
            // A word that starts with none of the query's letters cannot match: skip the stem.
            if !c.to_lowercase().any(|l| self.first_chars.contains(&l)) {
                continue;
            }
            let lower = word.to_lowercase();
            let s = stem(lower.trim_matches('\''));
            if let Some(bit) = self.stems.iter().position(|q| *q == s) {
                mask |= 1 << bit;
            }
        }
        mask
    }
}

fn doc_stems(text: &str) -> std::collections::HashSet<String> {
    content_stems(text).into_iter().collect()
}

/// Ranks `notes` by how close they are to `transcript`, best first, at most `limit`.
pub fn rank(
    transcript: &str,
    notes: &[&NoteText],
    embedder: Option<&dyn Embedder>,
    limit: usize,
) -> Vec<Hit> {
    let q = Query {
        stems: {
            let mut s = content_stems(transcript);
            s.sort();
            s.dedup();
            s
        },
    };
    if q.stems.is_empty() || notes.is_empty() {
        return Vec::new();
    }
    // Pass 1: note-level overlap, weighted by how rare each word is across the library. Each
    // note is scanned once into a bitmask of the query words it holds: no per-note sets.
    let mut stems = q.stems.clone();
    stems.truncate(64);
    let index = QueryIndex::new(&stems);
    let masks: Vec<u64> = notes
        .iter()
        .map(|n| {
            index.scan(&n.title)
                | index.scan(&n.body)
                | n.aliases.iter().fold(0, |m, a| m | index.scan(a))
        })
        .collect();
    let mut df = vec![0usize; stems.len()];
    for m in &masks {
        for (bit, d) in df.iter_mut().enumerate() {
            *d += usize::from(m >> bit & 1 == 1);
        }
    }
    let idfs: Vec<f32> = df
        .iter()
        .map(|d| (1.0 + (notes.len() as f32 + 1.0) / (*d as f32 + 1.0)).ln())
        .collect();
    let total: f32 = idfs.iter().sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let idf_of: HashMap<&str, f32> = stems
        .iter()
        .map(String::as_str)
        .zip(idfs.iter().copied())
        .collect();
    let idf = |w: &str| -> f32 { idf_of.get(w).copied().unwrap_or(0.0) };
    let mut first: Vec<(usize, f32)> = masks
        .iter()
        .enumerate()
        .map(|(i, m)| {
            (
                i,
                idfs.iter()
                    .enumerate()
                    .filter(|(b, _)| m >> b & 1 == 1)
                    .map(|(_, v)| v)
                    .sum::<f32>()
                    / total,
            )
        })
        .collect();
    first.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    first.truncate(DEEP_NOTES);

    // Pass 2: blocks of the closest notes.
    let query_vec = embedder.map(|e| e.embed(transcript));
    let mut hits: Vec<Hit> = first
        .into_iter()
        .filter(|(_, s)| *s > 0.0 || embedder.is_some())
        .map(|(i, _)| deep(i, notes[i], &q, &idf, total, embedder, query_vec.as_deref()))
        .collect();
    hits.sort_by(|a, b| b.meaning.total_cmp(&a.meaning).then(a.note.cmp(&b.note)));
    hits.truncate(limit);
    hits
}

// Reason: i, n, q, e read best as the short names the formulas use.
#[allow(clippy::many_single_char_names)]
fn deep(
    i: usize,
    n: &NoteText,
    q: &Query,
    idf: &dyn Fn(&str) -> f32,
    total: f32,
    embedder: Option<&dyn Embedder>,
    qv: Option<&[f32]>,
) -> Hit {
    let doc = parse(&n.body);
    let mut scored: Vec<(usize, f32)> = Vec::new();
    for b in doc.blocks() {
        if b.is_id_line
            || matches!(b.kind, BlockKind::ThematicBreak | BlockKind::Html)
            || b.text.trim().is_empty()
        {
            continue;
        }
        let set = doc_stems(&b.text);
        let matched: Vec<&String> = q.stems.iter().filter(|w| set.contains(*w)).collect();
        // One shared word is a coincidence, not meaning (unless that is all that was said).
        let kw = if matched.len() < q.stems.len().min(2) {
            0.0
        } else {
            matched.iter().map(|w| idf(w)).sum::<f32>() / total
        };
        let kw = (kw * 1.6).min(1.0);
        let score = match (embedder, qv) {
            (Some(e), Some(qv)) => {
                let c = cosine(qv, &e.embed(&b.text));
                let sem = ((c - 0.15) / 0.55).clamp(0.0, 1.0);
                0.6 * sem + 0.4 * kw
            }
            _ => kw,
        };
        scored.push((b.index, score));
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let best = scored.first().copied();
    let top3: f32 =
        scored.iter().take(3).map(|s| s.1).sum::<f32>() / scored.len().clamp(1, 3) as f32;
    let meaning = best.map_or(0.0, |(_, b)| 0.7 * b + 0.3 * top3);
    let passage = best.and_then(|(bi, score)| {
        let block = doc.block(bi)?;
        let raw = block.slice(&n.body)?;
        let one_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Passage {
            block: bi,
            text: cut_at_word(&one_line, PASSAGE_CHARS).to_owned(),
            score,
        })
    });
    Hit {
        note: i,
        meaning,
        passage,
    }
}

/// What was said, prepared once so each note's title check is cheap.
pub struct Spoken {
    padded: String,
    stems: std::collections::HashSet<String>,
}

impl Spoken {
    /// Prepares `transcript` for [`Spoken::mentions`].
    pub fn new(transcript: &str) -> Self {
        Self {
            padded: format!(" {} ", words(transcript).join(" ")),
            stems: doc_stems(transcript),
        }
    }

    /// 1 when the transcript says the note's title or an alias as a phrase (at least two words or
    /// six letters), 0.8 when it says at least 80 % of a title's content words, else 0.
    pub fn mentions(&self, n: &NoteText) -> f32 {
        let mut best = 0.0f32;
        for name in std::iter::once(&n.title).chain(&n.aliases) {
            let ws = words(name);
            if ws.is_empty() || (ws.len() < 2 && flat(name).chars().count() < 6) {
                continue;
            }
            if self.padded.contains(&format!(" {} ", ws.join(" "))) {
                return 1.0;
            }
            let stems = content_stems(name);
            if stems.len() >= 2 {
                let have = stems.iter().filter(|s| self.stems.contains(*s)).count();
                if have as f32 / stems.len() as f32 >= 0.8 {
                    best = best.max(0.8);
                }
            }
        }
        best
    }
}

/// [`Spoken::mentions`] for one note.
pub fn title_mention(transcript: &str, n: &NoteText) -> f32 {
    Spoken::new(transcript).mentions(n)
}

#[cfg(test)]
mod tests {
    use delu_embed::HashingEmbedder;

    use super::*;

    fn note(path: &str, title: &str, body: &str) -> NoteText {
        NoteText {
            key: NoteKey::new(path),
            title: title.into(),
            aliases: vec![],
            tags: vec![],
            folder: String::new(),
            modified_ms: 0,
            is_journal: false,
            body: body.into(),
        }
    }

    fn library() -> Vec<NoteText> {
        vec![
            note(
                "rent.md",
                "Rent control",
                "# Rent control\n\nRent caps reduce the supply of housing over time.\n\nLandlords stop building when margins vanish.\n",
            ),
            note(
                "soil.md",
                "Garden soil",
                "# Garden soil\n\nCompost improves soil structure and water retention.\n",
            ),
            note(
                "parking.md",
                "Parking minimums",
                "Parking mandates are a tax nobody voted for.\n",
            ),
        ]
    }

    #[test]
    fn keywords_find_the_right_note_and_its_passage() {
        let lib = library();
        let refs: Vec<&NoteText> = lib.iter().collect();
        let hits = rank(
            "um I was thinking rent caps cut the supply of new housing",
            &refs,
            None,
            3,
        );
        assert_eq!(hits[0].note, 0);
        assert!(hits[0].meaning > 0.3, "{:?}", hits[0]);
        assert!(
            hits[0]
                .passage
                .as_ref()
                .unwrap()
                .text
                .starts_with("Rent caps")
        );
    }

    #[test]
    fn an_embedder_can_join_in() {
        let e = HashingEmbedder::new(128);
        let lib = library();
        let refs: Vec<&NoteText> = lib.iter().collect();
        let hits = rank("compost and soil water", &refs, Some(&e), 3);
        assert_eq!(hits[0].note, 1);
    }

    #[test]
    fn nothing_matching_gives_nothing() {
        let lib = library();
        let refs: Vec<&NoteText> = lib.iter().collect();
        assert!(rank("xylophone zebra", &refs, None, 3).is_empty());
        assert!(rank("anything", &[], None, 3).is_empty());
    }

    #[test]
    fn titles_spoken_aloud_count() {
        let n = note("p.md", "Parking minimums", "");
        assert_eq!(
            title_mention("for the parking minimums essay add this", &n),
            1.0
        );
        assert_eq!(title_mention("something about parking", &n), 0.0);
        let short = note("a.md", "AI", "");
        assert_eq!(title_mention("ai is odd", &short), 0.0);
    }
}
