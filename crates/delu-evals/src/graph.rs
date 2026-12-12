//! Relation-quality evals for the idea graph (spec §12).
//!
//! The input is plain data: a small synthetic vault, a gold file and a cassette of scripted
//! model replies. The run builds the graph with the model-free hashing embedder and scores what
//! it finds against the gold, with exact scorers and no LLM judge. Everything is deterministic.

// Reason: counts here are tiny (notes, edges, quotes), far below where f64 loses integers.
#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use delu_annot::{Anchor, Annotation, Author, Kind, NoteId, SourceQuote, quote_in_text};
use delu_embed::HashingEmbedder;
use delu_graph::{
    BuildConfig, BuildInput, CheckOutcome, Decisions, Dropped, EdgeType, GraphEngine, Layout,
    LayoutConfig, LayoutInput, LayoutProgress, NoteKey, NoteSource, PetGraphEngine, RankMode,
    RawRelation, StemResolver, TextIndex, build_graph, check_relation, words_grounded_in,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

/// One line of `gold.jsonl`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Gold {
    /// The topic a note belongs to (`none` for notes in no topic).
    Topic {
        /// The note.
        note: String,
        /// Its topic.
        topic: String,
    },
    /// A link that was held out of the vault: the two notes should find each other.
    Link {
        /// First note.
        a: String,
        /// Second note.
        b: String,
    },
    /// Two notes that ask the same question.
    SameQuestion {
        /// First note.
        a: String,
        /// Second note.
        b: String,
    },
    /// Two passages that pull against each other.
    Tension {
        /// First note.
        a: String,
        /// Second note.
        b: String,
        /// Quote in the first note.
        quote_a: String,
        /// Quote in the second note.
        quote_b: String,
    },
    /// A relation a good model finds. For directed types, `a` supports or expands on `b`.
    Relation {
        /// `supports`, `expands_on`, `pulls_against` or `same_question`.
        #[serde(rename = "type")]
        ty: String,
        /// First note.
        a: String,
        /// Second note.
        b: String,
    },
}

/// One scripted model reply for a pair of notes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CassetteRow {
    /// First note.
    pub a: String,
    /// Second note.
    pub b: String,
    /// `accept` or `drop`: what the device-side checks must do.
    pub expect: String,
    /// For `drop`: `quote_not_found`, `bad_reason`, `low_confidence`, `no_relation` or `already_related`.
    #[serde(default)]
    pub why: Option<String>,
    /// The model's reply.
    pub reply: RawRelation,
}

/// Everything the graph evals read.
#[derive(Debug, Clone, Default)]
pub struct GraphEvalInput {
    /// The notes: path and Markdown.
    pub notes: Vec<(String, String)>,
    /// The gold rows.
    pub gold: Vec<Gold>,
    /// The scripted replies.
    pub cassette: Vec<CassetteRow>,
    /// The text of the crate's public API files, for the no-write check, if available.
    pub api_source: Option<String>,
}

/// Why a graph eval could not run.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GraphEvalError {
    /// A gold or cassette line is not valid.
    #[error("{what} line {line}: {why}")]
    Parse {
        /// Which file.
        what: &'static str,
        /// 1-based line.
        line: usize,
        /// The parser's message.
        why: String,
    },
    /// A path in the input is not a note path.
    #[error("bad note path {0:?}")]
    Path(String),
    /// A gold row names a note that is not in the vault.
    #[error("gold names a note that is not in the vault: {0}")]
    UnknownNote(String),
}

/// Parses `gold.jsonl`.
///
/// # Errors
/// [`GraphEvalError::Parse`] naming the line.
pub fn parse_gold(text: &str) -> Result<Vec<Gold>, GraphEvalError> {
    parse_lines(text, "gold")
}

/// Parses `cassette.jsonl`.
///
/// # Errors
/// [`GraphEvalError::Parse`] naming the line.
pub fn parse_cassette(text: &str) -> Result<Vec<CassetteRow>, GraphEvalError> {
    parse_lines(text, "cassette")
}

fn parse_lines<T: serde::de::DeserializeOwned>(
    text: &str,
    what: &'static str,
) -> Result<Vec<T>, GraphEvalError> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l).map_err(|e| GraphEvalError::Parse {
                what,
                line: i + 1,
                why: e.to_string(),
            })
        })
        .collect()
}

/// How a metric is judged against the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Bigger is better; falling by more than the tolerance is a regression.
    Higher,
    /// Smaller is better; rising by more than the tolerance is a regression.
    Lower,
    /// Must equal the target exactly, always.
    Exact,
}

/// One number in the report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// The value.
    pub value: f64,
    /// How it is judged.
    pub rule: Rule,
    /// For exact metrics, the value it must have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
}

/// The graph eval report. It has no timestamps, so a run is the same every time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphReport {
    /// Report format.
    pub version: u32,
    /// Notes in the vault.
    pub notes: usize,
    /// The metrics by name.
    pub metrics: BTreeMap<String, Metric>,
}

impl GraphReport {
    /// Records `name`; a `None` value (nothing to measure) records nothing.
    fn put(&mut self, name: &str, value: impl Into<Option<f64>>, rule: Rule, target: Option<f64>) {
        let Some(value) = value.into() else {
            return;
        };
        self.metrics.insert(
            name.to_owned(),
            Metric {
                value,
                rule,
                target,
            },
        );
    }

    /// Metrics that must hold exactly and do not.
    #[must_use]
    pub fn violations(&self) -> Vec<String> {
        self.metrics
            .iter()
            .filter_map(|(k, m)| match (m.rule, m.target) {
                (Rule::Exact, Some(t)) if (m.value - t).abs() > 1e-9 => {
                    Some(format!("{k}: {:.4}, must be {t}", m.value))
                }
                _ => None,
            })
            .collect()
    }

    /// Where this report is worse than `base` by more than `tolerance` (absolute).
    #[must_use]
    pub fn regressions(&self, base: &GraphReport, tolerance: f64) -> Vec<String> {
        let mut out = Vec::new();
        for (name, b) in &base.metrics {
            let Some(m) = self.metrics.get(name) else {
                out.push(format!("{name}: missing"));
                continue;
            };
            let bad = match b.rule {
                Rule::Higher => m.value < b.value - tolerance,
                Rule::Lower => m.value > b.value + tolerance,
                Rule::Exact => (m.value - b.value).abs() > 1e-9,
            };
            if bad {
                out.push(format!(
                    "{name}: {:.4} against baseline {:.4}",
                    m.value, b.value
                ));
            }
        }
        out
    }
}

impl fmt::Display for GraphReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Graph evals, {} notes", self.notes)?;
        writeln!(f, "{:<44} {:>9}  rule", "metric", "value")?;
        for (k, m) in &self.metrics {
            let rule = match m.rule {
                Rule::Higher => "higher is better",
                Rule::Lower => "lower is better",
                Rule::Exact => "exact",
            };
            writeln!(f, "{k:<44} {:>9.4}  {rule}", m.value)?;
        }
        Ok(())
    }
}

/// `n / d`, or `None` when there is nothing to divide by. A metric with no denominator is left
/// out of the report, so a comparison names it missing instead of reading it as perfect.
fn ratio(n: usize, d: usize) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

fn adjusted_rand(truth: &[usize], found: &[usize]) -> f64 {
    let n = truth.len().min(found.len());
    let comb = |x: f64| x * (x - 1.0) / 2.0;
    let mut cells: HashMap<(usize, usize), f64> = HashMap::new();
    let (mut rows, mut cols): (HashMap<usize, f64>, HashMap<usize, f64>) =
        (HashMap::new(), HashMap::new());
    for i in 0..n {
        let (t, c) = (
            truth.get(i).copied().unwrap_or(0),
            found.get(i).copied().unwrap_or(0),
        );
        *cells.entry((t, c)).or_insert(0.0) += 1.0;
        *rows.entry(t).or_insert(0.0) += 1.0;
        *cols.entry(c).or_insert(0.0) += 1.0;
    }
    let sum_cells: f64 = cells.values().map(|x| comb(*x)).sum();
    let sum_rows: f64 = rows.values().map(|x| comb(*x)).sum();
    let sum_cols: f64 = cols.values().map(|x| comb(*x)).sum();
    let total = comb(n as f64);
    if total == 0.0 {
        return 1.0;
    }
    let expected = sum_rows * sum_cols / total;
    let max = f64::midpoint(sum_rows, sum_cols);
    if (max - expected).abs() < 1e-12 {
        1.0
    } else {
        (sum_cells - expected) / (max - expected)
    }
}

fn skewness(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    if n < 3.0 {
        return 0.0;
    }
    let mean = xs.iter().sum::<f64>() / n;
    let m2 = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let m3 = xs.iter().map(|x| (x - mean).powi(3)).sum::<f64>() / n;
    if m2 <= f64::EPSILON {
        0.0
    } else {
        m3 / m2.powf(1.5)
    }
}

fn key(path: &str) -> Result<NoteKey, GraphEvalError> {
    NoteKey::new(path).map_err(|_| GraphEvalError::Path(path.to_owned()))
}

fn pair_set(pairs: impl Iterator<Item = (String, String)>) -> BTreeSet<(String, String)> {
    pairs
        .map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
        .collect()
}

fn precision_recall(
    found: &BTreeSet<(String, String)>,
    gold: &BTreeSet<(String, String)>,
) -> (Option<f64>, Option<f64>) {
    let hit = found.intersection(gold).count();
    (ratio(hit, found.len()), ratio(hit, gold.len()))
}

/// Builds the graph from the vault and scores it against the gold. See the report for what is
/// measured.
///
/// # Errors
/// [`GraphEvalError`] if the input does not hold together.
#[allow(clippy::too_many_lines)]
// Reason: one linear script of metrics reads better than a dozen helpers sharing a dozen arguments.
pub fn run_graph(input: &GraphEvalInput) -> Result<GraphReport, GraphEvalError> {
    let sources: Vec<NoteSource> = input
        .notes
        .iter()
        .map(|(p, t)| Ok(NoteSource::new(key(p)?, t.clone())))
        .collect::<Result<_, GraphEvalError>>()?;
    let texts = TextIndex::new(&sources);
    let text_of = |p: &str| {
        input
            .notes
            .iter()
            .find(|(k, _)| k == p)
            .map(|(_, t)| t.as_str())
    };
    for g in &input.gold {
        let names: Vec<&str> = match g {
            Gold::Topic { note, .. } => vec![note],
            Gold::Link { a, b }
            | Gold::SameQuestion { a, b }
            | Gold::Tension { a, b, .. }
            | Gold::Relation { a, b, .. } => vec![a, b],
        };
        for n in names {
            if text_of(n).is_none() {
                return Err(GraphEvalError::UnknownNote(n.to_owned()));
            }
        }
    }
    let topic: BTreeMap<String, String> = input
        .gold
        .iter()
        .filter_map(|g| match g {
            Gold::Topic { note, topic } => Some((note.clone(), topic.clone())),
            _ => None,
        })
        .collect();

    // Tensions arrive the way the reader's contradiction notes do: as annotations.
    let mut annotations = Vec::new();
    for (i, g) in input.gold.iter().enumerate() {
        let Gold::Tension {
            a,
            b,
            quote_a,
            quote_b,
        } = g
        else {
            continue;
        };
        let Some(text) = text_of(a) else { continue };
        let Some((s, e)) = quote_in_text(text, quote_a) else {
            continue;
        };
        let mut an = Annotation::new(
            format!("t{i}"),
            NoteId::new(a.clone()),
            Kind::Contradiction,
            Author::Ai {
                model: "mock".into(),
            },
            Anchor::from_range(text, s, e),
            1_000 + i64::try_from(i).unwrap_or(0),
        );
        an.sources.push(SourceQuote {
            note_id: NoteId::new(b.clone()),
            block_id: "b0".into(),
            quote: quote_b.clone(),
        });
        annotations.push(an);
    }
    let resolver = StemResolver::new(sources.iter().map(|n| &n.key));
    let embedder = HashingEmbedder::new(256);
    let key_of = |id: &NoteId| NoteKey::new(id.as_str()).ok();
    let decisions = Decisions::default();
    let built = build_graph(
        &BuildInput {
            notes: &sources,
            resolver: &resolver,
            annotations: &annotations,
            key_of: &key_of,
            decisions: &decisions,
            embedder: Some(&embedder),
            now: 5_000,
        },
        &BuildConfig::default(),
    );
    let engine = built.engine;
    let data = engine.data();
    let mut report = GraphReport {
        version: 1,
        notes: sources.len(),
        metrics: BTreeMap::new(),
    };

    // Held-out links: do the two notes find each other?
    if let Some(index) = engine.similarity() {
        let links: Vec<(&String, &String)> = input
            .gold
            .iter()
            .filter_map(|g| {
                if let Gold::Link { a, b } = g {
                    Some((a, b))
                } else {
                    None
                }
            })
            .collect();
        for (mode, name) in [
            (RankMode::Raw, "raw"),
            (RankMode::Centred, "centred"),
            (RankMode::Csls, "csls"),
        ] {
            let (mut hits, mut mrr, mut n) = (0.0, 0.0, 0.0);
            let mut occurrence: HashMap<delu_graph::NodeId, f64> = HashMap::new();
            for (a, b) in &links {
                for (x, y) in [(a, b), (b, a)] {
                    let (Some(nx), Some(ny)) = (data.note_id(&key(x)?), data.note_id(&key(y)?))
                    else {
                        continue;
                    };
                    let ranked = index.rank(nx, mode, data.note_count());
                    let pos = ranked.iter().position(|(id, _)| *id == ny);
                    n += 1.0;
                    if let Some(p) = pos {
                        hits += f64::from(u8::from(p < 5));
                        mrr += 1.0 / (p as f64 + 1.0);
                    }
                }
            }
            for (id, _) in data.note_nodes() {
                for (other, _) in index.rank(id, mode, 5) {
                    *occurrence.entry(other).or_insert(0.0) += 1.0;
                }
            }
            let counts: Vec<f64> = data
                .note_nodes()
                .map(|(id, _)| occurrence.get(&id).copied().unwrap_or(0.0))
                .collect();
            report.put(
                &format!("links.hits_at_5.{name}"),
                (n > 0.0).then(|| hits / n),
                Rule::Higher,
                None,
            );
            report.put(
                &format!("links.mrr.{name}"),
                (n > 0.0).then(|| mrr / n),
                Rule::Higher,
                None,
            );
            report.put(
                &format!("hubness.skewness.{name}"),
                skewness(&counts),
                Rule::Lower,
                None,
            );
        }
    }

    // Similar by meaning: is the neighbour in the same topic?
    let (mut same, mut total) = (0, 0);
    for (_, n) in data.note_nodes() {
        let Some(t) = topic.get(n.key.as_str()).filter(|t| t.as_str() != "none") else {
            continue;
        };
        for h in engine.similar(&n.key, 5, None).unwrap_or_default() {
            total += 1;
            same += usize::from(topic.get(h.note.as_str()) == Some(t));
        }
    }
    report.put(
        "similar.precision_at_5",
        ratio(same, total),
        Rule::Higher,
        None,
    );

    // Same question.
    let found_q = pair_set(
        data.edges()
            .iter()
            .filter(|e| e.ty == EdgeType::SameQuestion && e.status.is_visible())
            .filter_map(|e| {
                Some((
                    data.note(e.from)?.key.as_str().to_owned(),
                    data.note(e.to)?.key.as_str().to_owned(),
                ))
            }),
    );
    let gold_q = pair_set(input.gold.iter().filter_map(|g| {
        if let Gold::SameQuestion { a, b } = g {
            Some((a.clone(), b.clone()))
        } else {
            None
        }
    }));
    let (p, r) = precision_recall(&found_q, &gold_q);
    report.put("same_question.precision", p, Rule::Higher, None);
    report.put("same_question.recall", r, Rule::Higher, None);

    // Tensions from the reader's contradiction notes.
    let found_t: Vec<_> = data
        .edges()
        .iter()
        .filter(|e| e.ty == EdgeType::PullsAgainst && e.status.is_visible())
        .collect();
    let found_tp = pair_set(found_t.iter().filter_map(|e| {
        Some((
            data.note(e.from)?.key.as_str().to_owned(),
            data.note(e.to)?.key.as_str().to_owned(),
        ))
    }));
    let gold_t = pair_set(input.gold.iter().filter_map(|g| {
        if let Gold::Tension { a, b, .. } = g {
            Some((a.clone(), b.clone()))
        } else {
            None
        }
    }));
    let (p, r) = precision_recall(&found_tp, &gold_t);
    report.put("tensions.precision", p, Rule::Higher, None);
    report.put("tensions.recall", r, Rule::Higher, None);

    // Every quote on every edge is in its note word for word.
    let (mut quotes, mut grounded) = (0, 0);
    for e in data.edges().iter().filter(|e| e.status.is_visible()) {
        for ev in &e.evidence {
            quotes += 1;
            grounded += usize::from(
                text_of(ev.note.as_str()).is_some_and(|t| quote_in_text(t, ev.quote()).is_some()),
            );
        }
    }
    report.put(
        "evidence.grounded",
        ratio(grounded, quotes),
        Rule::Exact,
        Some(1.0),
    );
    report.put("evidence.quotes", quotes as f64, Rule::Higher, None);

    // Areas.
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    let mut truth = Vec::new();
    let mut found = Vec::new();
    let areas = engine.areas();
    for (id, n) in data.note_nodes() {
        let t = topic
            .get(n.key.as_str())
            .cloned()
            .unwrap_or_else(|| "none".into());
        let next = classes.len();
        truth.push(*classes.entry(t).or_insert(next));
        let a = engine
            .area_of(&n.key)
            .map_or(usize::MAX - id.index(), |a| a.0 as usize);
        found.push(a);
    }
    report.put(
        "areas.ari",
        adjusted_rand(&truth, &found),
        Rule::Higher,
        None,
    );
    let topics = classes.keys().filter(|k| k.as_str() != "none").count();
    report.put(
        "areas.count_error",
        areas.len().abs_diff(topics) as f64,
        Rule::Lower,
        None,
    );
    let mut disconnected = 0;
    let (mut labels, mut labels_ok) = (0, 0);
    for area in &engine.area_set().areas {
        let members: BTreeSet<_> = area.members.iter().copied().collect();
        let mut seen: BTreeSet<_> = BTreeSet::new();
        let mut stack: Vec<_> = area.members.first().copied().into_iter().collect();
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                continue;
            }
            for e in data.edges().iter().filter(|e| e.status.is_visible()) {
                if let Some(o) = e.other(n).filter(|o| members.contains(o)) {
                    stack.push(o);
                }
            }
        }
        disconnected += usize::from(seen.len() != members.len());
        let mut text = String::new();
        for n in area.members.iter().filter_map(|m| data.note(*m)) {
            text.push_str(&n.title);
            text.push('\n');
            text.push_str(text_of(n.key.as_str()).unwrap_or(""));
            text.push('\n');
        }
        for w in
            std::iter::once(area.label.as_str()).chain(area.keywords.iter().map(String::as_str))
        {
            labels += 1;
            labels_ok += usize::from(words_grounded_in(w, &text));
        }
    }
    report.put(
        "areas.disconnected",
        disconnected as f64,
        Rule::Exact,
        Some(0.0),
    );
    report.put(
        "areas.label_grounded",
        ratio(labels_ok, labels),
        Rule::Exact,
        Some(1.0),
    );

    // Layout: adding one note moves the others very little.
    report.put(
        "layout.mean_move_after_add",
        layout_move(&engine),
        Rule::Lower,
        None,
    );

    // The second reader's relation checks, against the cassette.
    relations(input, &engine, &texts, &mut report)?;

    // No API path writes the reader's text into a note.
    if let Some(src) = &input.api_source {
        let bad = api_violations(src);
        report.put(
            "no_write.violations",
            bad.len() as f64,
            Rule::Exact,
            Some(0.0),
        );
    }
    Ok(report)
}

fn layout_move(engine: &PetGraphEngine) -> f64 {
    let data = engine.data();
    let n = data.node_count();
    let edges: Vec<(u32, u32, f32)> = data
        .edges()
        .iter()
        .filter(|e| {
            e.status.is_visible() && data.note(e.from).is_some() && data.note(e.to).is_some()
        })
        .map(|e| {
            (
                u32::try_from(e.from.index()).unwrap_or(0),
                u32::try_from(e.to.index()).unwrap_or(0),
                e.weight.get(),
            )
        })
        .collect();
    let area_of: Vec<Option<u32>> = (0..n)
        .map(|i| {
            data.nodes()
                .get(i)
                .and_then(|x| x.note())
                .and_then(|x| engine.area_of(&x.key))
                .map(|a| a.0)
        })
        .collect();
    let mut first = Layout::start(
        &LayoutInput {
            n,
            edges: &edges,
            area_of: &area_of,
            saved: &[],
            seed: 7,
        },
        LayoutConfig::default(),
    );
    while first.step(16) != LayoutProgress::Settled {}
    let before = first.positions().to_vec();
    let mut saved: Vec<Option<[f32; 2]>> = before.iter().map(|p| Some(*p)).collect();
    saved.push(None);
    let mut edges2 = edges;
    edges2.push((u32::try_from(n).unwrap_or(0), 1, 1.0));
    let mut area2 = area_of;
    area2.push(None);
    let mut second = Layout::start(
        &LayoutInput {
            n: n + 1,
            edges: &edges2,
            area_of: &area2,
            saved: &saved,
            seed: 7,
        },
        LayoutConfig::default(),
    );
    while second.step(16) != LayoutProgress::Settled {}
    let extent = before
        .iter()
        .map(|p| p[0].abs().max(p[1].abs()))
        .fold(1.0_f32, f32::max);
    let moved: f32 = before
        .iter()
        .zip(second.positions())
        .map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt())
        .sum::<f32>()
        / n.max(1) as f32;
    f64::from(moved / extent)
}

fn relations(
    input: &GraphEvalInput,
    engine: &PetGraphEngine,
    texts: &TextIndex<'_>,
    report: &mut GraphReport,
) -> Result<(), GraphEvalError> {
    let gold: Vec<(&str, &str, &str)> = input
        .gold
        .iter()
        .filter_map(|g| {
            if let Gold::Relation { ty, a, b } = g {
                Some((ty.as_str(), a.as_str(), b.as_str()))
            } else {
                None
            }
        })
        .collect();
    let directed = |t: &str| matches!(t, "supports" | "expands_on");
    let norm = |t: &str, a: &str, b: &str| {
        if directed(t) || a <= b {
            (t.to_owned(), a.to_owned(), b.to_owned())
        } else {
            (t.to_owned(), b.to_owned(), a.to_owned())
        }
    };
    let gold_set: BTreeSet<_> = gold.iter().map(|(t, a, b)| norm(t, a, b)).collect();
    let mut accepted: BTreeSet<(String, String, String)> = BTreeSet::new();
    let (mut drops, mut drops_ok, mut accepts, mut accepts_ok) = (0, 0, 0, 0);
    for (i, row) in input.cassette.iter().enumerate() {
        let (a, b) = (key(&row.a)?, key(&row.b)?);
        let out = check_relation(
            engine,
            texts,
            &a,
            &b,
            &row.reply,
            "mock",
            &format!("c{i}"),
            9_000,
        );
        match (&out, row.expect.as_str()) {
            (CheckOutcome::Proposed(ev), "accept") => {
                accepts += 1;
                accepts_ok += 1;
                if let delu_graph::RelationEvent::Proposed { ty, a, b, .. } = ev.as_ref() {
                    accepted.insert(norm(ty.as_str(), a.as_str(), b.as_str()));
                }
            }
            (CheckOutcome::Dropped(_), "accept") => accepts += 1,
            (CheckOutcome::Dropped(why), "drop") => {
                drops += 1;
                let want = match row.why.as_deref() {
                    Some("quote_not_found") => Some(Dropped::QuoteNotFound),
                    Some("bad_reason") => Some(Dropped::BadReason),
                    Some("low_confidence") => Some(Dropped::LowConfidence),
                    Some("no_relation") => Some(Dropped::NoRelation),
                    Some("already_related") => Some(Dropped::AlreadyDecided),
                    _ => None,
                };
                drops_ok += usize::from(want.is_none_or(|w| w == *why));
            }
            (CheckOutcome::Proposed(_), "drop") => drops += 1,
            _ => {}
        }
    }
    // same_question is scored above from the detector's edges and gold pairs, not here: its cassette
    // replies are drop cases (already_related) and there are no gold relation pairs of this type, so
    // relations.same_question would have no denominator on either side.
    for ty in ["supports", "expands_on", "pulls_against"] {
        let g: BTreeSet<_> = gold_set
            .iter()
            .filter(|(t, _, _)| t == ty)
            .cloned()
            .collect();
        let f: BTreeSet<_> = accepted
            .iter()
            .filter(|(t, _, _)| t == ty)
            .cloned()
            .collect();
        let hit = f.intersection(&g).count();
        report.put(
            &format!("relations.{ty}.precision"),
            ratio(hit, f.len()),
            Rule::Higher,
            None,
        );
        report.put(
            &format!("relations.{ty}.recall"),
            ratio(hit, g.len()),
            Rule::Higher,
            None,
        );
    }
    report.put(
        "relations.good_replies_accepted",
        ratio(accepts_ok, accepts),
        Rule::Exact,
        Some(1.0),
    );
    report.put(
        "relations.bad_replies_dropped",
        ratio(drops_ok, drops),
        Rule::Exact,
        Some(1.0),
    );
    Ok(())
}

/// Lines of the public API that could let the model's words reach a note:
///
/// - a public function whose name speaks of replacement, suggestion or rewriting and whose
///   signature carries text (`str`, `String` or a `Splice`);
/// - a known note writer (`confirm_relation`, `take_back_relation`, `add_relation`,
///   `remove_relation`) that takes a reason;
/// - any public function, under any name, that returns a text edit (`Splice`) and takes a reason,
///   a rationale or an explanation.
///
/// ```
/// use delu_evals::api_violations;
/// assert!(api_violations("pub fn confirm_relation(a: &Req) -> X {").is_empty());
/// assert!(api_violations("pub fn suggest_fewer(&self, kind: Kind) -> bool {").is_empty());
/// assert_eq!(api_violations("pub fn suggest_text(n: &Note) -> String {").len(), 1);
/// assert_eq!(api_violations("pub async fn confirm_relation(r: &Reason) {").len(), 1);
/// assert_eq!(api_violations("pub fn link_up(src: &str,\n why: &str) -> Option<Splice> {").len(), 1);
/// ```
#[must_use]
pub fn api_violations(source: &str) -> Vec<String> {
    const NAMES: [&str; 5] = [
        "replacement",
        "suggest",
        "rewrite",
        "autocomplete",
        "ghost_text",
    ];
    const WRITERS: [&str; 4] = [
        "confirm_relation",
        "take_back_relation",
        "add_relation",
        "remove_relation",
    ];
    const REASONS: [&str; 4] = ["reason", "rationale", "explanation", "why"];
    let mut out = Vec::new();
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        let t = line.trim_start();
        let Some(rest) = t
            .strip_prefix("pub fn ")
            .or_else(|| t.strip_prefix("pub async fn "))
        else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        // The whole signature, up to the body or the end of the declaration.
        let mut sig = t.to_owned();
        while !sig.contains('{') && !sig.contains(';') {
            match lines.next() {
                Some(l) => {
                    sig.push(' ');
                    sig.push_str(l.trim());
                }
                None => break,
            }
        }
        let params = sig
            .split_once('(')
            .map_or("", |(_, p)| p.rsplit_once(')').map_or(p, |(p, _)| p))
            .to_lowercase();
        let carries_text = ["str", "String", "Splice"].iter().any(|w| sig.contains(w));
        let takes_reason = REASONS.iter().any(|r| params.contains(r));
        if NAMES.iter().any(|n| name.contains(n)) && carries_text {
            out.push(format!(
                "{name}: a public function that returns or takes text for a note"
            ));
        } else if WRITERS.contains(&name.as_str()) && takes_reason {
            out.push(format!("{name}: takes a reason"));
        } else if sig.contains("Splice") && takes_reason {
            out.push(format!("{name}: writes note text and takes a reason"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_metric_with_nothing_to_measure_is_missing_not_perfect() {
        let mut base = GraphReport {
            version: 1,
            notes: 0,
            metrics: BTreeMap::new(),
        };
        base.put("links.recall", 0.8, Rule::Higher, None);
        let mut now = base.clone();
        now.metrics.clear();
        now.put("links.recall", ratio(0, 0), Rule::Higher, None);
        assert!(!now.metrics.contains_key("links.recall"));
        assert_eq!(now.regressions(&base, 0.02), ["links.recall: missing"]);
    }
}
