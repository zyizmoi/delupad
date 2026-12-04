//! A deterministic synthetic vault, for benches, tests and evals. It uses no randomness source:
//! the seed is an argument.
//!
//! Notes fall into topics (about one per 40 notes). Each note has a five-word title, two
//! paragraphs of 30 words drawn from its topic's vocabulary with a Zipf-like skew (plus common
//! words), three links (mostly inside its topic), one or two tags, sometimes a question that a
//! partner note repeats, and sometimes a contradiction annotation against a note of another topic.

use crate::rng::Rng;
use crate::{NoteKey, NoteSource};
use delu_annot::{Anchor, Annotation, Author, Kind, NoteId, SourceQuote};
use std::fmt::Write as _;

/// A generated vault.
#[derive(Debug, Clone)]
pub struct SyntheticVault {
    /// The notes, in order.
    pub notes: Vec<NoteSource>,
    /// Contradiction annotations (about one note in twenty).
    pub annotations: Vec<Annotation>,
    /// The topic of each note.
    pub topic_of: Vec<u32>,
    /// Number of topics.
    pub topics: usize,
    /// Pairs of note indexes that ask the same question.
    pub question_pairs: Vec<(usize, usize)>,
}

fn pseudo_word(mut id: u64) -> String {
    const C: &[u8] = b"bdfgklmnprstvz";
    const V: &[u8] = b"aeiou";
    id = id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut w = String::new();
    for _ in 0..3 {
        let c = C[(id % C.len() as u64) as usize];
        id /= C.len() as u64 + 1;
        let v = V[(id % V.len() as u64) as usize];
        id /= V.len() as u64 + 1;
        w.push(char::from(c));
        w.push(char::from(v));
    }
    w
}

/// The note id the generator gives to note `i`.
#[must_use]
pub fn synthetic_note_id(i: usize) -> NoteId {
    NoteId::new(format!("n{i}"))
}

/// The path the generator gives to note `i`, which is what its note id maps to.
///
/// # Errors
/// Never fails for the paths the generator builds; the result type keeps the function total.
pub fn synthetic_key(i: usize, topic: u32) -> Result<NoteKey, crate::GraphError> {
    NoteKey::new(format!("topic{topic}/note{i}.md"))
}

/// Generates `n` notes.
///
/// ```
/// use delu_graph::synthetic_vault;
/// let v = synthetic_vault(120, 7);
/// assert_eq!(v.notes.len(), 120);
/// assert_eq!(v.topics, 3);
/// assert_eq!(v.topic_of.len(), 120);
/// assert_eq!(synthetic_vault(120, 7).notes[5], v.notes[5], "same seed, same vault");
/// ```
#[must_use]
pub fn synthetic_vault(n: usize, seed: u64) -> SyntheticVault {
    let topics = (n / 40).max(1);
    let mut rng = Rng::new(seed);
    let vocab: Vec<Vec<String>> = (0..topics)
        .map(|t| {
            (0..80)
                .map(|k| pseudo_word((t as u64) * 1000 + k))
                .collect()
        })
        .collect();
    let common: Vec<String> = (0..40).map(|k| pseudo_word(900_000 + k)).collect();
    let topic_of: Vec<u32> = (0..n)
        .map(|i| u32::try_from(i % topics).unwrap_or(0))
        .collect();
    let by_topic: Vec<Vec<usize>> = (0..topics)
        .map(|t| (0..n).filter(|i| i % topics == t).collect())
        .collect();
    let zipf = |rng: &mut Rng, len: usize| {
        let u = rng.unit();
        ((u * u) * len as f64) as usize
    };
    let mut paragraphs: Vec<[String; 2]> = Vec::with_capacity(n);
    let mut titles = Vec::with_capacity(n);
    for (i, t) in topic_of.iter().enumerate() {
        let own = &vocab[*t as usize];
        let other = &vocab[rng.below(topics)];
        let make = |rng: &mut Rng| {
            let mut s = String::new();
            for w in 0..30 {
                let word = match rng.below(10) {
                    0 | 1 => &common[zipf(rng, common.len()).min(common.len() - 1)],
                    2 => &other[zipf(rng, other.len()).min(other.len() - 1)],
                    _ => &own[zipf(rng, own.len()).min(own.len() - 1)],
                };
                if w > 0 {
                    s.push(' ');
                }
                s.push_str(word);
                if w == 14 {
                    s.push('.');
                }
            }
            s.push('.');
            if let Some(f) = s.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            s
        };
        paragraphs.push([make(&mut rng), make(&mut rng)]);
        titles.push(
            (0..5)
                .map(|_| own[zipf(&mut rng, own.len()).min(own.len() - 1)].clone())
                .collect::<Vec<_>>()
                .join(" "),
        );
        let _ = i;
    }
    let mut question_pairs = Vec::new();
    let mut questions: Vec<Option<String>> = vec![None; n];
    for i in (0..n).step_by(25) {
        let j = (i + 7 * topics + 1) % n;
        if j == i || questions[j].is_some() || questions[i].is_some() {
            continue;
        }
        let t = topic_of[i] as usize;
        let q = format!(
            "Who actually pays for the {} {} {} of {} {}?",
            vocab[t][0], vocab[t][1], vocab[t][2], vocab[t][3], vocab[t][4]
        );
        questions[i] = Some(q.clone());
        questions[j] = Some(q);
        question_pairs.push((i, j));
    }
    let mut notes = Vec::with_capacity(n);
    let mut annotations = Vec::new();
    for i in 0..n {
        let t = topic_of[i];
        let mut text = format!("---\ntags: [topic{t}]\n---\n# {}\n\n", titles[i]);
        text.push_str(&paragraphs[i][0]);
        text.push_str("\n\n");
        text.push_str(&paragraphs[i][1]);
        for k in 0..3 {
            let same = rng.below(10) < 8;
            let pool = if same {
                &by_topic[t as usize]
            } else {
                &by_topic[rng.below(topics)]
            };
            let j = pool[rng.below(pool.len())];
            if j != i {
                let _ = write!(
                    text,
                    "{}[[note{j}]]",
                    if k == 0 { "\n\nSee " } else { ", " }
                );
            }
        }
        if rng.below(2) == 0 {
            let _ = write!(text, "\n\n#x{}", rng.below(30));
        }
        if let Some(q) = &questions[i] {
            let _ = write!(text, "\n\n{q}");
        }
        text.push('\n');
        if let Ok(key) = synthetic_key(i, t) {
            notes.push(NoteSource::new(key, text));
        }
    }
    for i in (0..n).step_by(20) {
        let j = (i * 7 + 13) % n;
        if topic_of[i] == topic_of[j] || i == j {
            continue;
        }
        let first = |s: &str| s.split('.').next().unwrap_or("").trim().to_owned() + ".";
        let (qa, qb) = (first(&paragraphs[i][0]), first(&paragraphs[j][0]));
        let Some((start, _)) = crate::extract_find(&notes[i].text, &qa) else {
            continue;
        };
        let mut a = Annotation::new(
            format!("an{i}"),
            synthetic_note_id(i),
            Kind::Contradiction,
            Author::Ai {
                model: "mock".into(),
            },
            Anchor::from_range(&notes[i].text, start, start + qa.chars().count()),
            1_000 + i64::try_from(i).unwrap_or(0),
        );
        a.sources.push(SourceQuote {
            note_id: synthetic_note_id(j),
            block_id: "b0".into(),
            quote: qb,
        });
        a.question_for_author = Some("Can both of these hold at once?".to_owned());
        annotations.push(a);
    }
    SyntheticVault {
        notes,
        annotations,
        topic_of,
        topics,
        question_pairs,
    }
}

/// Maps the generator's note ids back to keys.
#[must_use]
pub fn synthetic_key_of(vault: &SyntheticVault) -> impl Fn(&NoteId) -> Option<NoteKey> + '_ {
    move |id: &NoteId| {
        let i: usize = id.as_str().strip_prefix('n')?.parse().ok()?;
        vault.notes.get(i).map(|n| n.key.clone())
    }
}
