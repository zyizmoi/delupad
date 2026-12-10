//! Names for areas, taken from the user's own words.
//!
//! An area is named by the title of its hub note (the note with the highest `PageRank` inside the
//! area) plus up to three keywords picked by c-TF-IDF from the area's own text. Every word of a
//! label occurs in the area's notes, because nothing else is ever offered as a candidate.

use crate::{GraphData, NodeId};
use std::collections::{BTreeMap, HashMap, HashSet};

const STOPWORDS: &[&str] = &[
    "about", "above", "after", "again", "all", "also", "and", "any", "are", "because", "been",
    "before", "being", "below", "between", "both", "but", "can", "could", "did", "does", "doing",
    "down", "during", "each", "few", "for", "from", "further", "had", "has", "have", "having",
    "her", "here", "hers", "him", "his", "how", "into", "its", "just", "more", "most", "much",
    "must", "not", "now", "off", "once", "only", "other", "our", "ours", "out", "over", "own",
    "same", "she", "should", "some", "such", "than", "that", "the", "their", "theirs", "them",
    "was", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will", "with",
    "would", "you", "your", "yours", "yourself", "one", "two", "may", "might", "per", "via", "yet",
    "still", "even", "ever", "get", "got", "like", "make", "made", "many", "say", "said", "see",
    "seen", "take", "than", "thing", "things", "use", "used", "way", "well", "either", "neither",
    "whether", "though", "although", "unless", "perhaps", "maybe", "really", "quite", "almost",
    "least", "less", "else",
];

fn is_stop(w: &str) -> bool {
    STOPWORDS.contains(&w)
}

/// Lower-cased words of at least three letters, in order, with stopwords kept as `None` so
/// that bigrams are never formed across them.
fn tokens(text: &str) -> impl Iterator<Item = Option<String>> + '_ {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(|w| {
            let w = w.trim_matches('\'').to_lowercase();
            let letters = w.chars().filter(|c| c.is_alphabetic()).count();
            (letters >= 3 && !is_stop(&w) && !w.chars().all(|c| c.is_ascii_digit())).then_some(w)
        })
}

fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Visits every unigram and bigram of `text` (bigrams are two adjacent content words).
fn for_terms(text: &str, mut visit: impl FnMut(&str, bool)) {
    let mut prev: Option<String> = None;
    for t in tokens(text) {
        match t {
            Some(w) => {
                visit(&w, false);
                if let Some(p) = &prev {
                    visit(&format!("{p} {w}"), true);
                }
                prev = Some(w);
            }
            None => prev = None,
        }
    }
}

/// The best keywords of each class of text by c-TF-IDF (each class is all the text of one area).
/// Terms are unigrams and bigrams; the result for each class has at most `top` terms, best
/// first, with no term inside another chosen term.
///
/// ```
/// use delu_graph::c_tf_idf;
/// let classes = vec![
///     "parking parking mandates rents parking mandates".to_owned(),
///     "tomato soil compost tomato garden".to_owned(),
/// ];
/// let keywords = c_tf_idf(&classes, 2);
/// assert_eq!(keywords[0][0], "parking");
/// assert_eq!(keywords[1][0], "tomato");
/// ```
#[must_use]
pub fn c_tf_idf(classes: &[String], top: usize) -> Vec<Vec<String>> {
    let mut counts: Vec<HashMap<u64, u32>> = Vec::with_capacity(classes.len());
    let mut totals: HashMap<u64, u64> = HashMap::new();
    let mut words: Vec<u64> = Vec::with_capacity(classes.len());
    for text in classes {
        let mut m: HashMap<u64, u32> = HashMap::new();
        let mut n = 0_u64;
        for_terms(text, |t, bigram| {
            *m.entry(hash(t)).or_insert(0) += 1;
            if !bigram {
                n += 1;
            }
        });
        for (h, c) in &m {
            *totals.entry(*h).or_insert(0) += u64::from(*c);
        }
        counts.push(m);
        words.push(n.max(1));
    }
    #[allow(clippy::cast_precision_loss)]
    // Reason: counts are far below 2^52, so the conversion is exact.
    let avg = words.iter().sum::<u64>() as f64 / classes.len().max(1) as f64;
    let mut picked: Vec<Vec<(u64, f64)>> = Vec::with_capacity(classes.len());
    for (m, n) in counts.iter().zip(&words) {
        let mut scored: Vec<(u64, f64)> = m
            .iter()
            .filter(|(h, c)| {
                **c >= 2 || m.len() < 40 || totals.get(h).copied() == Some(u64::from(**c))
            })
            .map(|(h, c)| {
                #[allow(clippy::cast_precision_loss)]
                // Reason: counts are far below 2^52.
                let tf = f64::from(*c) / *n as f64;
                #[allow(clippy::cast_precision_loss)]
                // Reason: counts are far below 2^52.
                let f = totals.get(h).copied().unwrap_or(1) as f64;
                (*h, tf * (1.0 + avg / f).ln())
            })
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        scored.truncate(top * 6);
        picked.push(scored);
    }
    // Second pass: find the words behind the hashes we kept.
    let mut out = Vec::with_capacity(classes.len());
    for (text, scored) in classes.iter().zip(&picked) {
        let want: HashSet<u64> = scored.iter().map(|(h, _)| *h).collect();
        let mut names: HashMap<u64, String> = HashMap::new();
        for_terms(text, |t, _| {
            let h = hash(t);
            if want.contains(&h) && !names.contains_key(&h) {
                names.insert(h, t.to_owned());
            }
        });
        let mut chosen: Vec<String> = Vec::new();
        for (h, _) in scored {
            let Some(name) = names.get(h) else { continue };
            let overlaps = chosen
                .iter()
                .any(|c| c.contains(name.as_str()) || name.contains(c.as_str()));
            if !overlaps {
                chosen.push(name.clone());
            }
            if chosen.len() >= top {
                break;
            }
        }
        out.push(chosen);
    }
    out
}

/// Up to `limit` words that both quotes use, most distinctive first. These are the words two
/// tensions "disagree on", taken from the passages, never generated.
///
/// ```
/// use delu_graph::shared_keywords;
/// let k = shared_keywords("I would happily rent a flat without parking", "No off-street parking is a dealbreaker for a flat", 3);
/// assert_eq!(k, ["flat", "parking"]);
/// ```
#[must_use]
pub fn shared_keywords(a: &str, b: &str, limit: usize) -> Vec<String> {
    let set_b: HashSet<String> = tokens(b).flatten().collect();
    let mut seen = HashSet::new();
    let mut shared: Vec<String> = tokens(a)
        .flatten()
        .filter(|w| set_b.contains(w) && seen.insert(w.clone()))
        .collect();
    // Rarer words are more telling: rank by length (a cheap stand-in for IDF on two short quotes).
    shared.sort_by(|x, y| y.chars().count().cmp(&x.chars().count()).then(x.cmp(y)));
    shared.truncate(limit);
    shared.sort();
    shared
}

/// `PageRank` on an undirected weighted graph, by power iteration over arrays (damping 0.85, at most
/// 30 rounds, stopping early when the change is below 1e-7). petgraph's `page_rank` does the same
/// sum but was about ten times slower here (about 1 s for 167 areas at 20,000 notes).
fn weighted_page_rank(n: usize, edges: &[(usize, usize, f64)], degree: &[f64]) -> Vec<f64> {
    let base = 1.0 / n as f64;
    let mut rank = vec![base; n];
    let mut next = vec![0.0_f64; n];
    for _ in 0..30 {
        next.fill(0.15 * base);
        let mut dangling = 0.0;
        for (i, d) in degree.iter().enumerate() {
            if *d <= 0.0 {
                dangling += rank.get(i).copied().unwrap_or(0.0);
            }
        }
        for &(a, b, w) in edges {
            let (Some(da), Some(db)) = (degree.get(a), degree.get(b)) else {
                continue;
            };
            if a >= n || b >= n || *da <= 0.0 || *db <= 0.0 {
                continue;
            }
            let (ra, rb) = (
                rank.get(a).copied().unwrap_or(0.0),
                rank.get(b).copied().unwrap_or(0.0),
            );
            if let Some(x) = next.get_mut(b) {
                *x += 0.85 * ra * w / da;
            }
            if let Some(x) = next.get_mut(a) {
                *x += 0.85 * rb * w / db;
            }
        }
        let share = 0.85 * dangling * base;
        let mut change = 0.0;
        for (r, x) in rank.iter_mut().zip(next.iter()) {
            let v = x + share;
            change += (v - *r).abs();
            *r = v;
        }
        if change < 1e-7 {
            break;
        }
    }
    rank
}

/// The hub of `n` nodes joined by weighted undirected edges (indices into the group): the node with
/// the highest `PageRank`. Ties go to the lower weighted degree last, then to the smaller `tiebreak` string.
#[must_use]
pub fn hub_of(
    n: usize,
    edges: &[(usize, usize, f64)],
    tiebreak: &dyn Fn(usize) -> String,
) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let mut degree = vec![0.0_f64; n];
    for &(a, b, w) in edges {
        if a < n && b < n {
            for i in [a, b] {
                if let Some(d) = degree.get_mut(i) {
                    *d += w;
                }
            }
        }
    }
    let rank = if degree.iter().any(|d| *d > 0.0) {
        weighted_page_rank(n, edges, &degree)
    } else {
        degree.clone()
    };
    (0..n).max_by(|i, j| {
        let r = |x: &usize| rank.get(*x).copied().unwrap_or(0.0);
        let d = |x: &usize| degree.get(*x).copied().unwrap_or(0.0);
        r(i).total_cmp(&r(j))
            .then(d(i).total_cmp(&d(j)))
            .then(tiebreak(*j).cmp(&tiebreak(*i)))
    })
}

/// The hub of a group of notes in a graph: the one with the highest `PageRank` over the visible
/// edges among them. `None` for an empty group.
///
/// ```
/// use delu_graph::{Edge, EdgeId, EdgeType, GraphData, NoteKey, Origin, hub_note};
/// let mut g = GraphData::default();
/// let ids: Vec<_> = ["a", "b", "c", "d"].iter()
///     .map(|n| g.add_note(NoteKey::new(format!("{n}.md")).unwrap(), *n, 1, 1, false)).collect();
/// for (x, y) in [(0, 1), (0, 2), (0, 3)] {
///     let id = EdgeId::derive(EdgeType::LinksTo, &x.to_string(), &y.to_string(), "");
///     g.add_edge(Edge::new(EdgeType::LinksTo, ids[x], ids[y], Origin::Authored, id));
/// }
/// assert_eq!(hub_note(&g, &ids), Some(ids[0]));
/// ```
#[must_use]
pub fn hub_note(data: &GraphData, members: &[NodeId]) -> Option<NodeId> {
    let pos: HashMap<NodeId, usize> = members.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let edges: Vec<(usize, usize, f64)> = data
        .edges()
        .iter()
        .filter(|e| e.status.is_visible())
        .filter_map(|e| {
            Some((
                *pos.get(&e.from)?,
                *pos.get(&e.to)?,
                f64::from(e.weight.get()),
            ))
        })
        .collect();
    let key = |i: usize| {
        members
            .get(i)
            .and_then(|n| data.note(*n))
            .map_or_else(String::new, |n| n.key.as_str().to_owned())
    };
    hub_of(members.len(), &edges, &key).and_then(|i| members.get(i).copied())
}

/// Counts of how often each term is used, for a quick look in tests and tools.
#[must_use]
pub fn term_counts(text: &str) -> BTreeMap<String, u32> {
    let mut m = BTreeMap::new();
    for_terms(text, |t, _| *m.entry(t.to_owned()).or_insert(0) += 1);
    m
}

/// True if every word of `label` occurs in `text` (case-insensitive). Used to check that a
/// label only uses the user's words.
#[must_use]
pub fn words_grounded_in(label: &str, text: &str) -> bool {
    let lower = text.to_lowercase();
    label
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .all(|w| lower.contains(&w.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::shared_keywords;

    #[test]
    fn shared_keywords_skips_function_words() {
        let words = shared_keywords(
            "Either good parking or good rents, whether we like it or not",
            "Either good parking or good rents, perhaps less well designed",
            4,
        );
        assert_eq!(words, ["good", "parking", "rents"]);
    }
}
