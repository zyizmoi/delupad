//! The typed graph tools the second reader gets, and the check that turns a model's reply into
//! a proposal.
//!
//! Everything here is plain data. The tools only read. They take note keys, relation types and
//! numbers, and return notes, edges and quotes taken from the user's own text. A proposal is
//! checked on the device (quotes found word for word, reason one line, pair not already decided)
//! before it becomes a [`RelationEvent::Proposed`]. Nothing in this module writes a note, and no
//! function that does ([`confirm_relation`]) accepts a [`Reason`].

use crate::engine::{
    CypherResult, HistoryEntry, HistoryQuery, Hop, NeighbourQuery, Path, PathQuery, SimilarHit,
    Tension, TensionQuery,
};
use crate::extract::ground;
use crate::{
    Actor, EdgeId, EdgeType, GraphEngine, GraphError, NoteKey, NoteTexts, Reason, RelationEvent,
    Status, Weight,
};
use delu_ai::{DailyBudget, MicroUsd};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Longest quote returned or accepted, in characters.
pub const MAX_QUOTE_CHARS: usize = 200;
/// Most rows a Cypher tool returns.
pub const MAX_CYPHER_ROWS: usize = 50;
/// Most tool calls one relation check may make.
pub const MAX_TOOL_CALLS_PER_CHECK: u8 = 4;

/// A read-only question the reader may ask. The tag is the tool name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ToolRequest {
    /// Notes and typed edges around a note.
    GraphNeighbours {
        /// The note.
        note: NoteKey,
        /// Relation types; empty means all.
        #[serde(default)]
        types: Vec<EdgeType>,
        /// 1 or 2.
        #[serde(default)]
        depth: Option<u8>,
        /// At most 20.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// The chain of notes between two notes.
    GraphPath {
        /// Start.
        from: NoteKey,
        /// End.
        to: NoteKey,
        /// Relation types; empty means all but tags.
        #[serde(default)]
        types: Vec<EdgeType>,
        /// At most 6.
        #[serde(default)]
        max_hops: Option<u8>,
    },
    /// Notes ranked by meaning.
    GraphSimilar {
        /// The note.
        note: NoteKey,
        /// At most 10.
        #[serde(default)]
        k: Option<usize>,
    },
    /// Pairs of passages that pull against each other.
    GraphTensions {
        /// Only tensions of this note.
        #[serde(default)]
        note: Option<NoteKey>,
        /// At most 10.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// The decisions on record, optionally as of a time.
    GraphHistory {
        /// Only this note.
        #[serde(default)]
        note: Option<NoteKey>,
        /// Only events up to this time (Unix ms).
        #[serde(default)]
        as_of: Option<i64>,
    },
    /// A read-only Cypher query, where the engine has Cypher.
    GraphCypher {
        /// The query.
        query: String,
    },
}

/// What a tool returned. Quotes are cut to [`MAX_QUOTE_CHARS`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ToolResponse {
    /// Answer to `graph_neighbours`.
    GraphNeighbours {
        /// The hops.
        hops: Vec<Hop>,
    },
    /// Answer to `graph_path`; `None` means no path.
    GraphPath {
        /// The path.
        path: Option<Path>,
    },
    /// Answer to `graph_similar`.
    GraphSimilar {
        /// The hits.
        hits: Vec<SimilarHit>,
    },
    /// Answer to `graph_tensions`.
    GraphTensions {
        /// The tensions.
        tensions: Vec<Tension>,
    },
    /// Answer to `graph_history`.
    GraphHistory {
        /// The entries.
        entries: Vec<HistoryEntry>,
    },
    /// Answer to `graph_cypher`.
    GraphCypher {
        /// The rows.
        result: CypherResult,
    },
    /// The call was refused or failed.
    Error {
        /// Why, in a few words.
        message: String,
    },
}

/// The tools over one engine.
///
/// ```
/// use delu_graph::{GraphData, NoteKey, PetGraphEngine, ToolBox, ToolRequest, ToolResponse};
/// use std::collections::HashMap;
///
/// let engine = PetGraphEngine::new(GraphData::default());
/// let texts: HashMap<NoteKey, String> = HashMap::new();
/// let tools = ToolBox::new(&engine, &texts);
/// let out = tools.call(&ToolRequest::GraphCypher { query: "MATCH (n) RETURN n".into() });
/// assert!(matches!(out, ToolResponse::Error { .. }), "petgraph has no Cypher");
/// ```
#[allow(missing_debug_implementations)]
// Reason: it holds trait objects.
pub struct ToolBox<'a> {
    engine: &'a dyn GraphEngine,
    texts: &'a dyn NoteTexts,
}

impl<'a> ToolBox<'a> {
    /// Tools over `engine`; `texts` supplies passages for similar notes.
    #[must_use]
    pub fn new(engine: &'a dyn GraphEngine, texts: &'a dyn NoteTexts) -> Self {
        Self { engine, texts }
    }

    /// Runs one tool. Never panics and never writes; a bad request comes back as
    /// [`ToolResponse::Error`].
    #[must_use]
    pub fn call(&self, req: &ToolRequest) -> ToolResponse {
        match self.run(req) {
            Ok(r) => r,
            Err(e) => ToolResponse::Error {
                message: e.to_string(),
            },
        }
    }

    fn run(&self, req: &ToolRequest) -> Result<ToolResponse, GraphError> {
        Ok(match req {
            ToolRequest::GraphNeighbours {
                note,
                types,
                depth,
                limit,
            } => {
                let mut q = NeighbourQuery::new(note.clone());
                q.types.clone_from(types);
                q.depth = depth.unwrap_or(1).clamp(1, 2);
                q.limit = limit.unwrap_or(20).clamp(1, 20);
                let mut hops = self.engine.neighbours(&q)?;
                for h in &mut hops {
                    cut_edge(&mut h.edge);
                }
                ToolResponse::GraphNeighbours { hops }
            }
            ToolRequest::GraphPath {
                from,
                to,
                types,
                max_hops,
            } => {
                let mut q = PathQuery::new(from.clone(), to.clone());
                q.types.clone_from(types);
                q.max_hops = max_hops.unwrap_or(6).clamp(1, 6);
                let mut path = self.engine.path(&q)?;
                if let Some(p) = &mut path {
                    for s in &mut p.steps {
                        cut_edge(&mut s.edge);
                    }
                }
                ToolResponse::GraphPath { path }
            }
            ToolRequest::GraphSimilar { note, k } => {
                let mut hits =
                    self.engine
                        .similar(note, k.unwrap_or(5).clamp(1, 10), Some(self.texts))?;
                for q in hits.iter_mut().flat_map(|h| h.quotes.iter_mut()) {
                    q.exact = cut(&q.exact);
                }
                ToolResponse::GraphSimilar { hits }
            }
            ToolRequest::GraphTensions { note, limit } => {
                let mut tensions = self.engine.tensions(&TensionQuery {
                    note: note.clone(),
                    include_dismissed: false,
                    include_proposed: true,
                    limit: limit.unwrap_or(10).clamp(1, 10),
                })?;
                for t in &mut tensions {
                    cut_edge(&mut t.edge);
                }
                ToolResponse::GraphTensions { tensions }
            }
            ToolRequest::GraphHistory { note, as_of } => ToolResponse::GraphHistory {
                entries: self.engine.history(&HistoryQuery {
                    edge: None,
                    note: note.clone(),
                    as_of: *as_of,
                })?,
            },
            ToolRequest::GraphCypher { query } => {
                if !self.engine.capabilities().cypher {
                    return Err(GraphError::Unsupported("cypher"));
                }
                check_read_only(query)?;
                let mut result = self.engine.cypher(query)?;
                result.rows.truncate(MAX_CYPHER_ROWS);
                ToolResponse::GraphCypher { result }
            }
        })
    }
}

fn cut(s: &str) -> String {
    s.chars().take(MAX_QUOTE_CHARS).collect()
}

fn cut_edge(e: &mut crate::EdgeView) {
    for q in &mut e.quotes {
        q.exact = cut(&q.exact);
    }
}

/// Refuses any Cypher that is not a plain read, before it reaches an engine.
///
/// ```
/// use delu_graph::check_read_only;
/// assert!(check_read_only("MATCH (a)-[r]->(b) RETURN a, b LIMIT 5").is_ok());
/// assert!(check_read_only("MATCH (a) DETACH DELETE a").is_err());
/// assert!(check_read_only("MATCH (a) SET a.x = 1").is_err());
/// ```
///
/// # Errors
/// [`GraphError::Query`] when the query contains a write clause or a procedure call.
pub fn check_read_only(query: &str) -> Result<(), GraphError> {
    const WRITES: [&str; 11] = [
        "create", "merge", "delete", "detach", "set", "remove", "drop", "call", "load", "foreach",
        "alter",
    ];
    let lower = query.to_lowercase();
    // Backtick identifiers and quoted strings are skipped whole, with backslash escapes
    // honored inside them, so a quote inside a backtick name (`` `a'b` ``) cannot open a
    // string that hides the write clause after it, and an escaped quote cannot close one.
    let mut in_str: Option<char> = None;
    let mut escaped = false;
    let mut word = String::new();
    let bad = |w: &str| WRITES.contains(&w);
    for c in lower.chars().chain(std::iter::once(' ')) {
        if let Some(q) = in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                in_str = None;
            }
            continue;
        }
        if c == '\'' || c == '"' || c == '`' {
            in_str = Some(c);
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            if bad(&word) {
                return Err(GraphError::Query(format!(
                    "write clause {word:?} is refused"
                )));
            }
            word.clear();
        }
    }
    Ok(())
}

#[cfg(test)]
mod read_only_tests {
    use super::check_read_only;

    #[test]
    fn a_quote_in_a_backtick_identifier_cannot_hide_a_write() {
        assert!(check_read_only("MATCH (`a'`) DETACH DELETE n WITH 1 AS x RETURN 'x").is_err());
        assert!(check_read_only("MATCH (`a\"b`) SET n.x = 1").is_err());
    }

    #[test]
    fn write_words_inside_strings_and_backticks_stay_reads() {
        assert!(check_read_only("MATCH (a) WHERE a.name = 'delete set' RETURN a").is_ok());
        assert!(check_read_only("MATCH (`delete`) RETURN `delete`").is_ok());
        assert!(check_read_only(r"MATCH (a) WHERE a.name = 'it\'s a delete' RETURN a").is_ok());
    }
}

/// What the model said about one pair, before any check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawRelation {
    /// `supports`, `expands_on`, `pulls_against`, `same_question` or `none`.
    pub relation: String,
    /// `a` or `b`: which note is the one that supports or expands on the other.
    #[serde(default)]
    pub from: Option<String>,
    /// A quote from note a.
    pub quote_a: String,
    /// A quote from note b.
    pub quote_b: String,
    /// One line, in the second reader's margin voice.
    pub reason: String,
    /// `low`, `medium` or `high`.
    pub confidence: String,
}

/// Why a proposal was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Dropped {
    /// The model said `none` or named a type that cannot be proposed.
    NoRelation,
    /// Confidence was low.
    LowConfidence,
    /// A quote is not in its note word for word, or is too long.
    QuoteNotFound,
    /// The reason is not one line within the limit, or copies a quote.
    BadReason,
    /// The pair already has this relation, or you dismissed or removed it.
    AlreadyDecided,
    /// A note is not in the graph.
    UnknownNote,
}

/// The two notes and what the check found.
#[derive(Debug, Clone, PartialEq)]
pub enum CheckOutcome {
    /// It passed every check; append the event to the log.
    Proposed(Box<RelationEvent>),
    /// It was dropped, and why.
    Dropped(Dropped),
}

/// Checks the model's reply for a pair on the device, and builds the log event if it passes:
/// the reply matches the schema, both quotes are found word for word, the reason is one line of
/// at most 140 characters and is not a copy of a quote, and the pair is not already related by
/// that type, dismissed or removed.
///
/// ```
/// use delu_graph::{CheckOutcome, Dropped, GraphData, NoteKey, PetGraphEngine, RawRelation, check_relation};
/// use std::collections::HashMap;
///
/// let (a, b) = (NoteKey::new("a.md")?, NoteKey::new("b.md")?);
/// let texts = HashMap::from([(a.clone(), "A rule is a tax.".to_owned()), (b.clone(), "Lots are the same trick.".to_owned())]);
/// let mut data = GraphData::default();
/// data.add_note(a.clone(), "A", 4, 1, false);
/// data.add_note(b.clone(), "B", 4, 2, false);
/// let engine = PetGraphEngine::new(data);
/// let raw = RawRelation { relation: "supports".into(), from: Some("a".into()),
///     quote_a: "A rule is a tax.".into(), quote_b: "not in the note".into(),
///     reason: "Is this the evidence?".into(), confidence: "high".into() };
/// let out = check_relation(&engine, &texts, &a, &b, &raw, "mock", "e1", 1);
/// assert_eq!(out, CheckOutcome::Dropped(Dropped::QuoteNotFound));
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[must_use]
#[allow(clippy::too_many_arguments)]
// Reason: a check needs the engine, the texts, the pair, the reply, the model, an event id and a time.
pub fn check_relation(
    engine: &dyn GraphEngine,
    texts: &dyn NoteTexts,
    a: &NoteKey,
    b: &NoteKey,
    raw: &RawRelation,
    model: &str,
    eid: &str,
    now: i64,
) -> CheckOutcome {
    use CheckOutcome::Dropped as Drop;
    let ty = match raw.relation.as_str() {
        "supports" => EdgeType::Supports,
        "expands_on" => EdgeType::ExpandsOn,
        "pulls_against" => EdgeType::PullsAgainst,
        "same_question" => EdgeType::SameQuestion,
        _ => return Drop(Dropped::NoRelation),
    };
    let weight = match raw.confidence.as_str() {
        "high" => 0.9,
        "medium" => 0.6,
        "low" => return Drop(Dropped::LowConfidence),
        _ => return Drop(Dropped::NoRelation),
    };
    // For directed relations the first note is the one that backs up or expands on the other.
    let (first, second) = if ty.is_directed() && raw.from.as_deref() == Some("b") {
        (b, a)
    } else {
        (a, b)
    };
    let (Some(ta), Some(tb)) = (texts.text(a), texts.text(b)) else {
        return Drop(Dropped::UnknownNote);
    };
    if engine.note(a).is_none() || engine.note(b).is_none() {
        return Drop(Dropped::UnknownNote);
    }
    let too_long = |q: &str| q.chars().count() > MAX_QUOTE_CHARS;
    if too_long(&raw.quote_a) || too_long(&raw.quote_b) {
        return Drop(Dropped::QuoteNotFound);
    }
    let (da, db) = (delu_md::parse(ta), delu_md::parse(tb));
    let (Some((block_a, anchor_a)), Some((block_b, anchor_b))) =
        (ground(ta, &da, &raw.quote_a), ground(tb, &db, &raw.quote_b))
    else {
        return Drop(Dropped::QuoteNotFound);
    };
    let Ok(reason) = Reason::new(&raw.reason) else {
        return Drop(Dropped::BadReason);
    };
    // A reason still using the prompt's internal passage names ("make b's
    // claim...") loses the line, not the card (owner, 15 Dec 2026): the grounded
    // quotes and the relation stand on their own.
    let reason = (!reason_has_internal_name(reason.as_str())).then_some(reason);
    // Idea-scoped checks (slice 5): when a note has ideas, each quote must fall inside
    // one idea's range; the containing ideas ride on the event as refs.
    let check_a = engine.idea_range_check(a, anchor_a.start, anchor_a.end, ta);
    let check_b = engine.idea_range_check(b, anchor_b.start, anchor_b.end, tb);
    if matches!(check_a, crate::IdeaCheck::Outside) || matches!(check_b, crate::IdeaCheck::Outside)
    {
        return Drop(Dropped::QuoteNotFound);
    }
    let ref_a = match check_a {
        crate::IdeaCheck::Inside(r) => Some(r),
        _ => None,
    };
    let ref_b = match check_b {
        crate::IdeaCheck::Inside(r) => Some(r),
        _ => None,
    };
    let (ref_first, ref_second) = if first.as_str() == a.as_str() {
        (&ref_a, &ref_b)
    } else {
        (&ref_b, &ref_a)
    };
    let scoped_basis = match (ref_first, ref_second) {
        (Some(rf), Some(rs)) => Some(format!("p:{:016x}{:016x}", rf.hash, rs.hash)),
        _ => None,
    };
    if let Some(r) = &reason {
        let low = r.as_str().to_lowercase();
        if [&raw.quote_a, &raw.quote_b]
            .iter()
            .any(|q| low.contains(&q.trim().to_lowercase()) && q.trim().chars().count() > 12)
        {
            return Drop(Dropped::BadReason);
        }
    }
    let id = EdgeId::derive(ty, first.as_str(), second.as_str(), "");
    // Scoped pairs are decided by their own record: a dismissal made from the same
    // basis blocks a re-proposal, from a changed basis it has lapsed (spec 3.4/4.4).
    let scoped_pair = (
        ref_first.as_ref().map(|r| r.id.clone()),
        ref_second.as_ref().map(|r| r.id.clone()),
    );
    let decided = if scoped_pair.0.is_some() || scoped_pair.1.is_some() {
        match engine.idea_decision(&id, scoped_pair.0.as_ref(), scoped_pair.1.as_ref()) {
            Some(d) if d.status == Status::Dismissed => {
                scoped_basis.as_deref().is_some_and(|b| d.basis == b)
                    || d.basis == basis_of(ta, tb)
                    || d.basis == basis_of(tb, ta)
            }
            Some(d) if d.status == Status::Proposed => {
                scoped_basis.as_deref().is_some_and(|b| d.basis == b)
                    || d.basis == basis_of(ta, tb)
                    || d.basis == basis_of(tb, ta)
                    || d.basis.is_empty()
            }
            Some(d) => matches!(d.status, Status::Removed | Status::Confirmed),
            None => false,
        }
    } else {
        engine
            .history(&HistoryQuery {
                edge: Some(id.clone()),
                note: None,
                as_of: None,
            })
            .is_ok_and(|h| {
                h.last().is_some_and(|e| {
                    matches!(
                        e.status_after,
                        Status::Dismissed | Status::Removed | Status::Confirmed | Status::Proposed
                    )
                })
            })
    };
    let related = engine
        .edge(&id)
        .is_some_and(|e| !matches!(e.status, Status::Stale | Status::Dismissed));
    if decided || related {
        return Drop(Dropped::AlreadyDecided);
    }
    let evidence = vec![
        crate::Evidence {
            note: a.clone(),
            block: block_a,
            anchor: anchor_a,
            cut: false,
        },
        crate::Evidence {
            note: b.clone(),
            block: block_b,
            anchor: anchor_b,
            cut: false,
        },
    ];
    CheckOutcome::Proposed(Box::new(RelationEvent::Proposed {
        eid: eid.to_owned(),
        edge: id,
        ty,
        a: first.clone(),
        b: second.clone(),
        a_idea: (*ref_first).clone(),
        b_idea: (*ref_second).clone(),
        evidence,
        by: Actor::Ai,
        model: Some(model.to_owned()),
        reason,
        confidence: Weight::new(weight),
        basis: scoped_basis.unwrap_or_else(|| basis_of(ta, tb)),
        at: now,
    }))
}

/// Does a reason line still name the passages by the prompt's internal letters?
/// `b` is never an English article, so it (or its possessive) after a verb or
/// `passage`/`note` is internal. `a` is internal after `passage`/`note`/`from`,
/// as a possessive after such a word, in "Does a <verb> b here?", and in
/// "a or b". A plain article stays the person's own English: "a bus depot",
/// "vitamin a's evidence", "plan b's second step" keep their reason
/// (review Low, 15 Dec 2026).
pub(crate) fn reason_has_internal_name(s: &str) -> bool {
    const AFTER: [&str; 17] = [
        "passage", "note", "from", "does", "did", "is", "has", "make", "makes", "support",
        "supports", "prove", "proves", "show", "shows", "back", "backs",
    ];
    const VERBS: [&str; 11] = [
        "support",
        "supports",
        "prove",
        "proves",
        "show",
        "shows",
        "make",
        "makes",
        "back",
        "backs",
        "undermines",
    ];
    let low = s.to_lowercase();
    let toks: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|t| !t.is_empty())
        .collect();
    toks.iter().enumerate().any(|(i, t)| {
        let prev = if i == 0 {
            None
        } else {
            toks.get(i - 1).copied()
        };
        let next = toks.get(i + 1).copied();
        let after = prev.is_some_and(|p| AFTER.contains(&p));
        let either_or = (*t == "a" && next == Some("or") && toks.get(i + 2).copied() == Some("b"))
            || (*t == "b" && prev == Some("or") && i >= 2 && toks.get(i - 2).copied() == Some("a"));
        either_or
            || ((*t == "a's" || *t == "b's") && after)
            || (*t == "b" && after)
            || (*t == "a"
                && (next == Some("s")
                    || matches!(prev, Some("passage" | "note" | "from"))
                    || (matches!(prev, Some("does" | "did" | "is" | "has"))
                        && next.is_some_and(|n| VERBS.contains(&n)))))
    })
}

fn basis_of(a: &str, b: &str) -> String {
    format!(
        "{:016x}{:016x}",
        crate::content_hash(a),
        crate::content_hash(b)
    )
}

/// Why a relation check may not run now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Denied {
    /// The hourly cap for relation checks is used up.
    HourlyCap,
    /// The daily dollar cap, shared with the second reader, is reached.
    DailyBudget,
}

/// Default pairs compared per hour.
pub const DEFAULT_HOURLY_CAP: u32 = 6;

/// The hourly cap on pairs compared. It counts pairs, not calls (one call carries several). It is
/// separate from the reader's own hourly cap; the daily dollar cap is the one [`DailyBudget`]
/// both share.
///
/// ```
/// use delu_ai::{DailyBudget, MicroUsd};
/// use delu_graph::{Denied, RelationGate};
///
/// let mut gate = RelationGate::new(6);
/// let budget = DailyBudget::new(MicroUsd(1_000_000));
/// assert!(gate.try_start(0, 5, 0, &budget, MicroUsd(100)).is_ok());
/// assert_eq!(gate.try_start(1_000, 2, 0, &budget, MicroUsd(100)), Err(Denied::HourlyCap));
/// assert!(gate.try_start(2_000, 1, 0, &budget, MicroUsd(100)).is_ok());
/// assert!(gate.try_start(3_600_001, 5, 0, &budget, MicroUsd(100)).is_ok(), "the hour rolls");
/// assert_eq!(gate.used(3_600_001), 6);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationGate {
    cap: u32,
    /// When each call of the last hour was sent, and the pairs it carried.
    starts: VecDeque<(i64, u32)>,
}

const HOUR_MS: i64 = 3_600_000;

impl RelationGate {
    /// A gate allowing `cap` pairs an hour (clamped to 1..=12).
    #[must_use]
    pub fn new(cap: u32) -> Self {
        Self {
            cap: cap.clamp(1, 12),
            starts: VecDeque::new(),
        }
    }

    /// Pairs sent in the hour before `now` (Unix ms).
    #[must_use]
    pub fn used(&self, now: i64) -> u32 {
        self.starts
            .iter()
            .filter(|(t, _)| now.saturating_sub(*t) < HOUR_MS)
            .fold(0, |sum, (_, pairs)| sum.saturating_add(*pairs))
    }

    /// The cap.
    #[must_use]
    pub fn cap(&self) -> u32 {
        self.cap
    }

    /// Changes the hourly cap, keeping the pairs already counted, so stepping the cap up and
    /// down cannot reopen a spent hour.
    pub fn set_cap(&mut self, cap: u32) {
        self.cap = cap.clamp(1, 12);
    }

    /// Counts a call a saved log says was sent at `at`, so a restart does not open a fresh
    /// hour. A call already counted, one over an hour old or one dated after `now` (the clock
    /// was moved back) is left out.
    pub fn restore(&mut self, now: i64, at: i64, pairs: u32) {
        let known = self.starts.iter().any(|(t, _)| *t == at);
        if !known && at <= now && now.saturating_sub(at) < HOUR_MS {
            self.starts.push_back((at, pairs));
        }
    }

    /// Takes back a call started at `at` that was never sent.
    pub fn release(&mut self, at: i64) {
        self.starts.retain(|(t, _)| *t != at);
    }

    /// Starts a call carrying `pairs` pairs if both caps allow it, and counts them. `day` is the
    /// day number the shared [`DailyBudget`] uses; `estimate` is the call's expected cost.
    ///
    /// # Errors
    /// [`Denied`] with the cap that stopped it.
    pub fn try_start(
        &mut self,
        now: i64,
        pairs: u32,
        day: u64,
        budget: &DailyBudget,
        estimate: MicroUsd,
    ) -> Result<(), Denied> {
        self.starts
            .retain(|(t, _)| now.saturating_sub(*t) < HOUR_MS);
        if self.used(now).saturating_add(pairs) > self.cap {
            return Err(Denied::HourlyCap);
        }
        if !budget.allows(day, estimate) {
            return Err(Denied::DailyBudget);
        }
        self.starts.push_back((now, pairs));
        Ok(())
    }
}

/// A scripted relation checker for tests and evals: replies from a cassette, keyed by the pair,
/// with no network and no key.
///
/// ```
/// use delu_graph::{MockRelationChecker, NoteKey};
/// let (a, b) = (NoteKey::new("a.md")?, NoteKey::new("b.md")?);
/// let mock = MockRelationChecker::new("mock");
/// assert!(mock.reply(&a, &b).is_none(), "an empty cassette has no replies");
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct MockRelationChecker {
    model: String,
    replies: std::collections::BTreeMap<(NoteKey, NoteKey), RawRelation>,
}

impl MockRelationChecker {
    /// An empty cassette for a model called `model`.
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            replies: std::collections::BTreeMap::new(),
        }
    }

    /// Scripts the reply for a pair.
    pub fn script(&mut self, a: NoteKey, b: NoteKey, reply: RawRelation) {
        self.replies.insert((a, b), reply);
    }

    /// The model name it reports.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The scripted reply for a pair, if any.
    #[must_use]
    pub fn reply(&self, a: &NoteKey, b: &NoteKey) -> Option<&RawRelation> {
        self.replies.get(&(a.clone(), b.clone()))
    }
}
