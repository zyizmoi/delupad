//! Decisions about relations: an append-only JSONL log, folded into the current state.
//!
//! `.delu/graph/relations.jsonl` holds one event per line: the reader proposed a relation,
//! you confirmed it, dismissed it or took the decision back. The state of an edge is the fold of
//! its events, so two devices can append independently and [`merge_logs`] unions their lines.
//! Contradictions are not copied here; they are read from the annotation sidecars.

use crate::{
    Edge, EdgeId, EdgeType, Evidence, GraphData, GraphError, IdeaId, IdeaRef, NoteKey, Origin,
    Reason, Status, Weight,
};
use delu_ports::{PortError, Vault, VaultPath};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Where the decision log lives, relative to the vault.
pub const RELATIONS_PATH: &str = ".delu/graph/relations.jsonl";

/// Who made a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Actor {
    /// You.
    User,
    /// The model, through the second reader.
    Ai,
    /// A change made in the file by hand or by another app (the key was deleted).
    File,
}

/// What Confirm wrote: the note, the frontmatter key, and the link target. The reason is
/// not here: the note gets the key and the wikilink only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrote {
    /// The note whose frontmatter was edited.
    pub note: NoteKey,
    /// The key, one of the four relation keys.
    pub key: String,
    /// The link target as written inside `[[…]]`.
    pub target: String,
}

/// One line of the decision log. Every event has a unique `eid` (to merge logs) and a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
#[non_exhaustive]
pub enum RelationEvent {
    /// The reader proposed a relation, with the quotes that show it.
    Proposed {
        /// Unique event id.
        eid: String,
        /// The edge it is about.
        edge: EdgeId,
        /// The relation.
        #[serde(rename = "type")]
        ty: EdgeType,
        /// First note (the source, for directed relations).
        a: NoteKey,
        /// Second note.
        b: NoteKey,
        /// The idea in `a` this event is about, when it is about one (log only; the note
        /// keys and the frontmatter write stay note-level).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a_idea: Option<IdeaRef>,
        /// The idea in `b` this event is about, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b_idea: Option<IdeaRef>,
        /// Two verbatim quotes, one from each note.
        evidence: Vec<Evidence>,
        /// Who proposed it.
        by: Actor,
        /// The model.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// The one-line reason shown beside it. Never written into a note.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
        /// How sure the model was.
        confidence: Weight,
        /// Hash of the text the proposal was made from.
        basis: String,
        /// Unix ms.
        at: i64,
    },
    /// You confirmed a relation; it was written to a note's frontmatter under `key`.
    Confirmed {
        /// Unique event id.
        eid: String,
        /// The edge.
        edge: EdgeId,
        /// The relation.
        #[serde(rename = "type")]
        ty: EdgeType,
        /// First note.
        a: NoteKey,
        /// Second note.
        b: NoteKey,
        /// The idea in `b` this event is about, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b_idea: Option<IdeaRef>,
        /// The idea in `a` this event is about, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a_idea: Option<IdeaRef>,
        /// What was written to which note.
        wrote: Wrote,
        /// Who decided.
        by: Actor,
        /// Unix ms.
        at: i64,
    },
    /// You said the two notes are not related. It stays dismissed until you take it back.
    Dismissed {
        /// Unique event id.
        eid: String,
        /// The edge.
        edge: EdgeId,
        /// The relation.
        #[serde(rename = "type")]
        ty: EdgeType,
        /// First note.
        a: NoteKey,
        /// Second note.
        b: NoteKey,
        /// The idea in `b` this event is about, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b_idea: Option<IdeaRef>,
        /// The idea in `a` this event is about, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a_idea: Option<IdeaRef>,
        /// Hash of the text the edge was derived from.
        basis: String,
        /// Who decided.
        by: Actor,
        /// Unix ms.
        at: i64,
    },
    /// A decision was taken back. With `undo` (the toast, Cmd+Z) the relation is proposed again;
    /// without it ("Remove relation", or the key deleted in the file) it is Removed and is not
    /// proposed again until a passage changes.
    Removed {
        /// Unique event id.
        eid: String,
        /// The edge.
        edge: EdgeId,
        /// The relation.
        #[serde(rename = "type")]
        ty: EdgeType,
        /// First note.
        a: NoteKey,
        /// Second note.
        b: NoteKey,
        /// The idea in `b` this event is about, when it is about one (log only; the note
        /// keys and the frontmatter write stay note-level).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b_idea: Option<IdeaRef>,
        /// The idea in `a` this event is about, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a_idea: Option<IdeaRef>,
        /// Who took it back.
        by: Actor,
        /// True for an undo of a confirmation.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undo: bool,
        /// Unix ms.
        at: i64,
    },
}

impl RelationEvent {
    /// The unique event id.
    #[must_use]
    pub fn eid(&self) -> &str {
        match self {
            Self::Proposed { eid, .. }
            | Self::Confirmed { eid, .. }
            | Self::Dismissed { eid, .. }
            | Self::Removed { eid, .. } => eid,
        }
    }

    /// When it happened, Unix ms.
    #[must_use]
    pub fn at(&self) -> i64 {
        match self {
            Self::Proposed { at, .. }
            | Self::Confirmed { at, .. }
            | Self::Dismissed { at, .. }
            | Self::Removed { at, .. } => *at,
        }
    }

    /// The edge it is about.
    #[must_use]
    pub fn edge(&self) -> &EdgeId {
        match self {
            Self::Proposed { edge, .. }
            | Self::Confirmed { edge, .. }
            | Self::Dismissed { edge, .. }
            | Self::Removed { edge, .. } => edge,
        }
    }

    /// The idea in `a` this event is about, when it is about one.
    #[must_use]
    pub fn a_idea(&self) -> Option<&IdeaRef> {
        match self {
            Self::Proposed { a_idea, .. }
            | Self::Confirmed { a_idea, .. }
            | Self::Dismissed { a_idea, .. }
            | Self::Removed { a_idea, .. } => a_idea.as_ref(),
        }
    }

    /// The idea in `b` this event is about, when it is about one.
    #[must_use]
    pub fn b_idea(&self) -> Option<&IdeaRef> {
        match self {
            Self::Proposed { b_idea, .. }
            | Self::Confirmed { b_idea, .. }
            | Self::Dismissed { b_idea, .. }
            | Self::Removed { b_idea, .. } => b_idea.as_ref(),
        }
    }

    /// The fold key of this event: the edge, scoped to the idea pair when it has one.
    fn key(&self) -> (EdgeId, Option<IdeaId>, Option<IdeaId>) {
        (
            self.edge().clone(),
            self.a_idea().map(|r| r.id.clone()),
            self.b_idea().map(|r| r.id.clone()),
        )
    }

    /// True for "Not related" said about one passage: a dismissal whose basis is two
    /// passage hashes (`p:`) and that names no ideas. It hides that passage where passages
    /// are listed, which reads the log itself, and answers nothing about the two notes.
    fn is_about_one_passage(&self) -> bool {
        matches!(
            self,
            Self::Dismissed { basis, a_idea: None, b_idea: None, .. } if basis.starts_with("p:")
        )
    }

    /// The status this event leaves the edge in, given whether it has a proposal.
    fn status(&self, has_proposal: bool) -> Status {
        match self {
            Self::Proposed { .. } => Status::Proposed,
            Self::Confirmed { .. } => Status::Confirmed,
            Self::Dismissed { .. } => Status::Dismissed,
            Self::Removed { undo: true, .. } if has_proposal => Status::Proposed,
            Self::Removed { undo: true, .. } => Status::Live,
            Self::Removed { .. } => Status::Removed,
        }
    }

    fn set_ends(&mut self, id: EdgeId, na: NoteKey, nb: NoteKey) {
        match self {
            Self::Proposed {
                edge,
                a,
                b,
                a_idea,
                b_idea,
                ..
            }
            | Self::Confirmed {
                edge,
                a,
                b,
                a_idea,
                b_idea,
                ..
            }
            | Self::Dismissed {
                edge,
                a,
                b,
                a_idea,
                b_idea,
                ..
            }
            | Self::Removed {
                edge,
                a,
                b,
                a_idea,
                b_idea,
                ..
            } => {
                *edge = id;
                *a = na.clone();
                *b = nb.clone();
                if let Some(r) = a_idea {
                    r.note = na;
                }
                if let Some(r) = b_idea {
                    r.note = nb;
                }
            }
        }
    }

    fn ends(&self) -> (&EdgeType, &NoteKey, &NoteKey) {
        match self {
            Self::Proposed { ty, a, b, .. }
            | Self::Confirmed { ty, a, b, .. }
            | Self::Dismissed { ty, a, b, .. }
            | Self::Removed { ty, a, b, .. } => (ty, a, b),
        }
    }
}

/// What the reader proposed, kept for display.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// The quotes.
    pub evidence: Vec<Evidence>,
    /// The model.
    pub model: Option<String>,
    /// The one-line reason.
    pub reason: Option<Reason>,
    /// How sure the model was.
    pub confidence: Weight,
    /// Hash of what it was made from.
    pub basis: String,
    /// The idea in the first note the proposal is about, when it is about one.
    pub a_idea: Option<IdeaRef>,
    /// The idea in the second note the proposal is about, when it is about one.
    pub b_idea: Option<IdeaRef>,
    /// When.
    pub at: i64,
}

/// The folded state of one edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// The edge.
    pub edge: EdgeId,
    /// The relation.
    pub ty: EdgeType,
    /// First note.
    pub a: NoteKey,
    /// Second note.
    pub b: NoteKey,
    /// The status now.
    pub status: Status,
    /// The reader's proposal, if there was one.
    pub proposal: Option<Proposal>,
    /// What Confirm wrote, if it did and has not been taken back.
    pub written: Option<Wrote>,
    /// The idea in `a` this decision is about, when it is about one.
    pub a_idea: Option<IdeaRef>,
    /// The idea in `b` this decision is about, when it is about one.
    pub b_idea: Option<IdeaRef>,
    /// Hash of the text the latest proposal or dismissal was made from (the lapse basis).
    pub basis: String,
    /// The status after each event, oldest first: (time, status).
    pub timeline: Vec<(i64, Status)>,
}

impl Decision {
    /// The status as of Unix ms `t` (`None` before the first event).
    #[must_use]
    pub fn status_as_of(&self, t: i64) -> Option<Status> {
        self.timeline
            .iter()
            .take_while(|(at, _)| *at <= t)
            .last()
            .map(|(_, s)| *s)
    }
}

/// Every decision, folded from the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decisions {
    by_edge: BTreeMap<EdgeId, Decision>,
    by_key: BTreeMap<(EdgeId, Option<IdeaId>, Option<IdeaId>), Decision>,
    events: Vec<RelationEvent>,
}

impl Decisions {
    /// Folds events into decisions. Events are de-duplicated by `eid` and applied in
    /// (time, `eid`) order, so the result does not depend on the input order.
    ///
    /// ```
    /// use delu_graph::{Actor, Decisions, EdgeId, EdgeType, NoteKey, RelationEvent, Status};
    /// let (a, b) = (NoteKey::new("a.md")?, NoteKey::new("b.md")?);
    /// let edge = EdgeId::derive(EdgeType::SimilarTo, "a.md", "b.md", "");
    /// let ev = RelationEvent::Dismissed { eid: "e1".into(), edge: edge.clone(), ty: EdgeType::SimilarTo,
    ///     a, b, a_idea: None, b_idea: None, basis: String::new(), by: Actor::User, at: 5 };
    /// let d = Decisions::fold(&[ev]);
    /// assert_eq!(d.get(&edge).map(|d| d.status), Some(Status::Dismissed));
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    #[must_use]
    pub fn fold(events: &[RelationEvent]) -> Self {
        let mut ordered: Vec<&RelationEvent> = events.iter().collect();
        ordered.sort_by(|x, y| (x.at(), x.eid()).cmp(&(y.at(), y.eid())));
        let mut seen = BTreeSet::new();
        ordered.retain(|e| seen.insert(e.eid().to_owned()));
        let mut by_edge: BTreeMap<EdgeId, Decision> = BTreeMap::new();
        let mut by_key: BTreeMap<(EdgeId, Option<IdeaId>, Option<IdeaId>), Decision> =
            BTreeMap::new();
        for e in ordered.iter().filter(|e| !e.is_about_one_passage()) {
            let (ty, a, b) = e.ends();
            let key = e.key();
            let d = by_key.entry(key).or_insert_with(|| Decision {
                edge: e.edge().clone(),
                ty: *ty,
                a: a.clone(),
                b: b.clone(),
                status: Status::Live,
                proposal: None,
                written: None,
                a_idea: e.a_idea().cloned(),
                b_idea: e.b_idea().cloned(),
                basis: String::new(),
                timeline: Vec::new(),
            });
            Self::apply_to(d, e);
            let projected = Self::project(by_edge.get(e.edge()), d);
            by_edge.insert(e.edge().clone(), projected);
        }
        Self {
            by_edge,
            by_key,
            events: ordered.into_iter().cloned().collect(),
        }
    }
    /// The note-level record for an edge: a confirmation wins over a later scoped
    /// proposal (or dismissal) of another idea pair, so `get(edge)` keeps `written`
    /// for take-back and panel state; the same record touched again always wins, so
    /// undoing the confirmation itself un-confirms it.
    fn project(current: Option<&Decision>, touched: &Decision) -> Decision {
        fn key_of(d: &Decision) -> (Option<IdeaId>, Option<IdeaId>) {
            (
                d.a_idea.as_ref().map(|r| r.id.clone()),
                d.b_idea.as_ref().map(|r| r.id.clone()),
            )
        }
        match current {
            Some(c)
                if c.status == Status::Confirmed
                    && touched.status != Status::Confirmed
                    && key_of(c) != key_of(touched) =>
            {
                c.clone()
            }
            _ => touched.clone(),
        }
    }

    /// Folds one event into a decision (the step `fold` applies in (time, eid) order).
    fn apply_to(d: &mut Decision, e: &RelationEvent) {
        // A dismissal lapses only when the text it was made from changes: a proposal
        // re-made from the same basis stays dismissed (spec 3.4); from a new basis it
        // is live again. Captured before this event overwrites the basis.
        let dismissed_basis = (d.status == Status::Dismissed).then(|| d.basis.clone());
        let proposed_basis = match e {
            RelationEvent::Proposed { basis, .. } => Some(basis.clone()),
            _ => None,
        };
        match e {
            RelationEvent::Proposed {
                evidence,
                model,
                reason,
                confidence,
                basis,
                a_idea,
                b_idea,
                at,
                ..
            } => {
                d.proposal = Some(Proposal {
                    evidence: evidence.clone(),
                    model: model.clone(),
                    reason: reason.clone(),
                    confidence: *confidence,
                    basis: basis.clone(),
                    a_idea: a_idea.clone(),
                    b_idea: b_idea.clone(),
                    at: *at,
                });
                d.basis.clone_from(basis);
            }
            RelationEvent::Confirmed { wrote, .. } => d.written = Some(wrote.clone()),
            RelationEvent::Removed { .. } => d.written = None,
            RelationEvent::Dismissed { basis, .. } => d.basis.clone_from(basis),
        }
        let suppressed = dismissed_basis.is_some()
            && proposed_basis.is_some()
            && dismissed_basis == proposed_basis
            && proposed_basis.as_deref().is_some_and(|b| !b.is_empty());
        if !suppressed {
            d.status = e.status(d.proposal.is_some());
        }
        d.timeline.push((e.at(), d.status));
    }

    /// Takes one more event into account without cloning and refolding the whole log:
    /// the event is inserted in (time, eid) order (a duplicate eid is ignored, as in
    /// `fold`), and only its edge's decision is folded again from that edge's events.
    pub fn apply_event(&mut self, event: RelationEvent) {
        if self.events.iter().any(|e| e.eid() == event.eid()) {
            return;
        }
        let edge = event.edge().clone();
        let key = (event.at(), event.eid());
        let pos = self
            .events
            .binary_search_by(|e| (e.at(), e.eid()).cmp(&key))
            .unwrap_or_else(|p| p);
        self.events.insert(pos, event);
        // Rebuild every scoped record of this edge from its events, then project the
        // latest event's record as the edge's current decision (as `fold` does).
        let mut records: BTreeMap<(EdgeId, Option<IdeaId>, Option<IdeaId>), Decision> =
            BTreeMap::new();
        let mut last_key: Option<(EdgeId, Option<IdeaId>, Option<IdeaId>)> = None;
        let mut last_confirmed_key: Option<(EdgeId, Option<IdeaId>, Option<IdeaId>)> = None;
        for e in self
            .events
            .iter()
            .filter(|e| e.edge() == &edge && !e.is_about_one_passage())
        {
            let (ty, a, b) = e.ends();
            let k = e.key();
            let d = records.entry(k.clone()).or_insert_with(|| Decision {
                edge: edge.clone(),
                ty: *ty,
                a: a.clone(),
                b: b.clone(),
                status: Status::Live,
                proposal: None,
                written: None,
                a_idea: e.a_idea().cloned(),
                b_idea: e.b_idea().cloned(),
                basis: String::new(),
                timeline: Vec::new(),
            });
            Self::apply_to(d, e);
            last_key = Some(k);
        }
        for e in self
            .events
            .iter()
            .filter(|e| e.edge() == &edge && !e.is_about_one_passage())
        {
            let k = e.key();
            if records
                .get(&k)
                .is_some_and(|d| d.status == Status::Confirmed)
            {
                last_confirmed_key = Some(k);
            }
        }
        for (k, d) in &records {
            self.by_key.insert(k.clone(), d.clone());
        }
        // The projection `fold` computes: a confirmation wins over other records.
        let pick = last_confirmed_key.or(last_key);
        if let Some(k) = pick
            && let Some(d) = self.by_key.get(&k)
        {
            self.by_edge.insert(edge, d.clone());
        }
    }
    /// The same decisions with every note that moved named where it is now (see [`Places`]): a
    /// rename or a move carries what was decided about the note, confirmed, dismissed or proposed.
    /// The log is not touched. An edge id made from the old paths is made again from the new ones.
    ///
    /// ```
    /// use delu_graph::{Actor, Decisions, EdgeId, EdgeType, NoteKey, PlaceNote, Places, RelationEvent, Status};
    /// let edge = EdgeId::derive(EdgeType::SimilarTo, "a.md", "b.md", "");
    /// let ev = RelationEvent::Dismissed { eid: "e1".into(), edge, ty: EdgeType::SimilarTo,
    ///     a: NoteKey::new("a.md")?, b: NoteKey::new("b.md")?, a_idea: None, b_idea: None, basis: String::new(), by: Actor::User, at: 5 };
    /// let places = Places::default().reconcile(&[PlaceNote { path: "a.md", id: Some("x"), hash: 1 }], ["a.md"]);
    /// let places = places.reconcile(&[PlaceNote { path: "Essays/a.md", id: Some("x"), hash: 1 }], []);
    /// let moved = Decisions::fold(&[ev]).follow(&places);
    /// let now = EdgeId::derive(EdgeType::SimilarTo, "Essays/a.md", "b.md", "");
    /// assert_eq!(moved.get(&now).map(|d| d.status), Some(Status::Dismissed));
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    #[must_use]
    pub fn follow(self, places: &crate::Places) -> Self {
        if places.is_empty() {
            return self;
        }
        let moved =
            |k: &NoteKey| NoteKey::new(places.resolve(k.as_str())).unwrap_or_else(|_| k.clone());
        let touched = |e: &RelationEvent| {
            let (_, a, b) = e.ends();
            moved(a) != *a
                || moved(b) != *b
                || e.a_idea().is_some_and(|r| moved(&r.note) != r.note)
                || e.b_idea().is_some_and(|r| moved(&r.note) != r.note)
                || matches!(e, RelationEvent::Confirmed { wrote, .. } if moved(&wrote.note) != wrote.note)
        };
        if !self.events.iter().any(touched) {
            return self;
        }
        let events: Vec<RelationEvent> = self
            .events
            .iter()
            .map(|e| {
                let mut e = e.clone();
                let old = {
                    let (ty, a, b) = e.ends();
                    // Only an id derived from the two paths alone can be made again.
                    (EdgeId::derive(*ty, a.as_str(), b.as_str(), "") == *e.edge()).then_some(*ty)
                };
                let (na, nb) = {
                    let (_, a, b) = e.ends();
                    (moved(a), moved(b))
                };
                if let Some(ty) = old {
                    let id = EdgeId::derive(ty, na.as_str(), nb.as_str(), "");
                    e.set_ends(id, na, nb);
                } else {
                    let id = e.edge().clone();
                    e.set_ends(id, na, nb);
                }
                if let RelationEvent::Confirmed { wrote, .. } = &mut e {
                    wrote.note = moved(&wrote.note);
                }
                e
            })
            .collect();
        Self::fold(&events)
    }

    /// The decision about an edge.
    #[must_use]
    pub fn get(&self, edge: &EdgeId) -> Option<&Decision> {
        self.by_edge.get(edge)
    }

    /// The decision about one idea pair of an edge, when the log scoped one to it.
    #[must_use]
    pub fn get_idea(&self, edge: &EdgeId, a: &IdeaId, b: &IdeaId) -> Option<&Decision> {
        self.by_key
            .get(&(edge.clone(), Some(a.clone()), Some(b.clone())))
    }

    /// The decision scoped to exactly this pair of idea slots (either side may be
    /// note-level: a half-scoped pair, from a quote inside an idea of one note
    /// paired with a note that has none), when the log scoped one to it.
    #[must_use]
    pub fn get_scoped(
        &self,
        edge: &EdgeId,
        a: Option<&IdeaId>,
        b: Option<&IdeaId>,
    ) -> Option<&Decision> {
        self.by_key.get(&(edge.clone(), a.cloned(), b.cloned()))
    }

    /// Every scoped decision about an edge (note-level first, then by idea pair).
    #[must_use]
    pub fn for_edge(&self, edge: &EdgeId) -> Vec<&Decision> {
        self.by_key
            .iter()
            .filter(|((e, _, _), _)| e == edge)
            .map(|(_, d)| d)
            .collect()
    }

    /// Every decision, by edge id.
    pub fn iter(&self) -> impl Iterator<Item = &Decision> {
        self.by_edge.values()
    }

    /// Every folded record, one per edge and idea pair (the note-level record of an edge
    /// included). Unlike [`Decisions::iter`], nothing is projected away: this is what
    /// reading the log back as finds needs.
    pub fn records(&self) -> impl Iterator<Item = &Decision> {
        self.by_key.values()
    }

    /// The events about an edge, oldest first, up to and including Unix ms `as_of` (or all).
    pub fn history<'a>(
        &'a self,
        edge: &'a EdgeId,
        as_of: Option<i64>,
    ) -> impl Iterator<Item = &'a RelationEvent> {
        self.events
            .iter()
            .filter(move |e| e.edge() == edge && as_of.is_none_or(|t| e.at() <= t))
    }

    /// Every event, oldest first.
    #[must_use]
    pub fn events(&self) -> &[RelationEvent] {
        &self.events
    }

    /// Writes the decisions into the graph: sets the status of known edges and adds the edges the
    /// log knows about that the notes do not show (a reader proposal, a dismissal). A
    /// confirmation adds none: what it wrote is in a note, and the note is read. Edges whose
    /// notes are gone are skipped.
    pub fn apply(&self, data: &mut GraphData) {
        for d in self.by_edge.values() {
            if let Some(e) = data.edge_mut(&d.edge) {
                // A line in a note's header is the person's own: nothing the log once said
                // of that relation hides it while the note says it.
                let written = e.origin == Origin::Authored && e.mark_note.is_some();
                if (d.status != Status::Live
                    || matches!(e.status, Status::Dismissed | Status::Confirmed))
                    && (d.status.is_visible() || !written)
                {
                    e.status = d.status;
                }
                if let Some(p) = &d.proposal {
                    if e.reason.is_none() {
                        e.reason.clone_from(&p.reason);
                    }
                    // The edge may already exist from the frontmatter Confirm wrote
                    // (authored, evidence-free): the proposal's quotes are the only
                    // record of the passages, and losing them here left confirmed
                    // cards with labels over nothing (owner, 15 Dec 2026).
                    if e.evidence.is_empty() && !p.evidence.is_empty() {
                        e.evidence.clone_from(&p.evidence);
                        e.model.clone_from(&p.model);
                        e.basis.clone_from(&p.basis);
                        if e.weight == Weight::ZERO {
                            e.weight = p.confidence;
                        }
                    }
                }
                continue;
            }
            // A confirmation is an older build's record of a line it wrote in a note. The
            // note is read for it: a line that is gone is not brought back from the log.
            if d.status == Status::Confirmed {
                continue;
            }
            let (Some(from), Some(to)) = (data.note_id(&d.a), data.note_id(&d.b)) else {
                continue;
            };
            let from_reader = d.proposal.is_some();
            let mut e = Edge::new(
                d.ty,
                from,
                to,
                if from_reader {
                    Origin::Reader
                } else {
                    Origin::Authored
                },
                d.edge.clone(),
            );
            e.status = d.status;
            if let Some(p) = &d.proposal {
                e.evidence.clone_from(&p.evidence);
                e.model.clone_from(&p.model);
                e.reason.clone_from(&p.reason);
                e.weight = p.confidence;
                e.basis.clone_from(&p.basis);
                e.at = p.at;
            }
            e.key = d.written.as_ref().map(|w| w.key.clone());
            data.add_edge(e);
        }
    }
}

/// The result of reading a log: the events, and the lines that were skipped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedLog {
    /// Events that parsed.
    pub events: Vec<RelationEvent>,
    /// 1-based numbers of lines that did not parse (blank lines are not counted).
    pub skipped: Vec<usize>,
}

/// Parses JSONL, skipping blank and malformed lines.
#[must_use]
pub fn parse_log(text: &str) -> ParsedLog {
    let mut out = ParsedLog::default();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<RelationEvent>(line) {
            Ok(e) => out.events.push(e),
            Err(_) => out.skipped.push(i + 1),
        }
    }
    out
}

/// Writes events as JSONL, one per line.
///
/// # Errors
/// [`GraphError::Serialize`] if an event cannot be encoded.
pub fn to_log(events: &[RelationEvent]) -> Result<String, GraphError> {
    let mut out = String::new();
    for e in events {
        out.push_str(&serde_json::to_string(e)?);
        out.push('\n');
    }
    Ok(out)
}

/// Merges two logs for a sync conflict: the union of their lines by `eid`, ordered by
/// (time, `eid`). It is commutative and idempotent. If two lines share an `eid` but differ, the
/// smaller line wins, the same on every device.
///
/// The merge is lossless: it copies raw lines, so event types and fields a newer Delu wrote, and
/// lines it cannot read at all, are kept byte for byte (see [`delu_annot::merge_jsonl`]).
///
/// ```
/// use delu_graph::merge_logs;
/// let a = r#"{"ev":"removed","eid":"e2","edge":"x","type":"supports","a":"a.md","b":"b.md","by":"user","undo":true,"at":2}"#;
/// let b = r#"{"ev":"removed","eid":"e1","edge":"x","type":"supports","a":"a.md","b":"b.md","by":"user","at":1}"#;
/// let merged = merge_logs(a, b)?;
/// assert_eq!(merged, merge_logs(b, a)?);
/// assert_eq!(merged.lines().count(), 2);
/// assert_eq!(merge_logs(&merged, &merged)?, merged);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
///
/// # Errors
/// Never fails today; the `Result` keeps the signature stable.
pub fn merge_logs(a: &str, b: &str) -> Result<String, GraphError> {
    Ok(delu_annot::merge_jsonl(a, b, delu_annot::IdField::Eid))
}

/// Reads and appends the decision log through the vault port.
///
/// ```
/// use delu_graph::{Actor, EdgeId, EdgeType, GraphStore, NoteKey, RelationEvent};
/// use delu_ports::MemoryVault;
/// use futures::executor::block_on;
///
/// let vault = MemoryVault::new();
/// let store = GraphStore::new(&vault);
/// let ev = RelationEvent::Removed { eid: "e1".into(),
///     edge: EdgeId::derive(EdgeType::SimilarTo, "a.md", "b.md", ""), ty: EdgeType::SimilarTo,
///     a: NoteKey::new("a.md")?, b: NoteKey::new("b.md")?, a_idea: None, b_idea: None, by: Actor::User, undo: true, at: 1 };
/// block_on(store.append(&ev))?;
/// assert_eq!(block_on(store.load())?.events, vec![ev]);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug)]
pub struct GraphStore<'v, V: Vault> {
    vault: &'v V,
}

impl<'v, V: Vault> GraphStore<'v, V> {
    /// A store over `vault`.
    #[must_use]
    pub fn new(vault: &'v V) -> Self {
        Self { vault }
    }

    fn path() -> Result<VaultPath, GraphError> {
        Ok(VaultPath::new(RELATIONS_PATH)?)
    }

    /// Reads the log. A missing file is an empty log.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn load(&self) -> Result<ParsedLog, GraphError> {
        match self.vault.read(&Self::path()?).await {
            Ok(bytes) => Ok(parse_log(&String::from_utf8_lossy(&bytes))),
            Err(PortError::NotFound(_)) => Ok(ParsedLog::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Appends one event.
    ///
    /// Each chunk is prefixed with a newline: if the file's last line was torn by a
    /// power cut (no trailing newline), the new event then lands on its own line
    /// instead of gluing onto the torn one and losing both. Blank lines are skipped
    /// by the parser, so the prefix costs nothing on a well-formed file.
    ///
    /// # Errors
    /// [`GraphError::Serialize`] or [`GraphError::Port`].
    pub async fn append(&self, event: &RelationEvent) -> Result<(), GraphError> {
        let mut line = String::from("\n");
        line.push_str(&serde_json::to_string(event)?);
        line.push('\n');
        self.vault.append(&Self::path()?, line.as_bytes()).await?;
        Ok(())
    }

    /// Reads where notes moved to. A missing or damaged file is no moves.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn places(&self) -> Result<crate::Places, GraphError> {
        match self.vault.read(&VaultPath::new(crate::PLACES_PATH)?).await {
            Ok(bytes) => Ok(crate::Places::parse(&String::from_utf8_lossy(&bytes))),
            Err(PortError::NotFound(_)) => Ok(crate::Places::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes where notes moved to.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn save_places(&self, places: &crate::Places) -> Result<(), GraphError> {
        let path = VaultPath::new(crate::PLACES_PATH)?;
        self.vault.write(&path, places.to_json().as_bytes()).await?;
        Ok(())
    }

    /// Loads and folds the log, then follows the notes that moved.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn decisions_followed(&self) -> Result<Decisions, GraphError> {
        let places = self.places().await?;
        Ok(self.decisions().await?.follow(&places))
    }

    /// Loads and folds the log.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn decisions(&self) -> Result<Decisions, GraphError> {
        Ok(Decisions::fold(&self.load().await?.events))
    }

    /// Merges a log that arrived from another device into the local one and writes the result.
    /// Returns how many events the local log gained.
    ///
    /// A local log that is not valid UTF-8 is refused rather than rewritten lossily:
    /// the bytes are left untouched for the file owner to repair. The read-then-write
    /// is not compare-and-swap (the vault port has no such operation), so a caller
    /// that merges while appends are landing must serialize the two itself.
    ///
    /// # Errors
    /// [`GraphError::Port`], [`GraphError::Serialize`], or [`GraphError::Invalid`] when
    /// the local log is not UTF-8.
    pub async fn merge_remote(&self, remote: &str) -> Result<usize, GraphError> {
        // Merge the local file as it is on disk, not its parsed events: re-encoding would drop
        // the lines (and fields) this version does not know.
        let local = match self.vault.read(&Self::path()?).await {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| GraphError::Invalid {
                what: "relations log",
                why: "not valid UTF-8; left untouched".to_owned(),
            })?,
            Err(PortError::NotFound(_)) => String::new(),
            Err(e) => return Err(e.into()),
        };
        let merged = merge_logs(&local, remote)?;
        let count = |t: &str| t.lines().filter(|l| !l.trim().is_empty()).count();
        let gained = count(&merged).saturating_sub(count(&local));
        self.vault.write(&Self::path()?, merged.as_bytes()).await?;
        Ok(gained)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::assert_is_empty)]
    use super::*;

    fn ev(kind: &str, eid: &str, at: i64) -> RelationEvent {
        let edge = EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "");
        let (ty, a, b) = (
            EdgeType::Supports,
            NoteKey::new("a.md").unwrap(),
            NoteKey::new("b.md").unwrap(),
        );
        match kind {
            "p" => RelationEvent::Proposed {
                eid: eid.into(),
                edge,
                ty,
                a,
                b,
                evidence: vec![],
                a_idea: None,
                b_idea: None,
                by: Actor::Ai,
                model: Some("mock".into()),
                reason: Reason::new("Does the second note rest on the first?").ok(),
                confidence: Weight::new(0.8),
                basis: "s:1".into(),
                at,
            },
            "c" => RelationEvent::Confirmed {
                eid: eid.into(),
                edge,
                ty,
                a: a.clone(),
                b,
                wrote: Wrote {
                    note: a,
                    key: "supports".into(),
                    target: "B".into(),
                },
                a_idea: None,
                b_idea: None,
                by: Actor::User,
                at,
            },
            "d" => RelationEvent::Dismissed {
                eid: eid.into(),
                edge,
                ty,
                a,
                b,
                a_idea: None,
                b_idea: None,
                basis: String::new(),
                by: Actor::User,
                at,
            },
            _ => RelationEvent::Removed {
                eid: eid.into(),
                edge,
                ty,
                a,
                b,
                a_idea: None,
                b_idea: None,
                by: Actor::User,
                undo: true,
                at,
            },
        }
    }

    #[test]
    fn fold_follows_the_events_whatever_order_they_arrive_in() {
        let events = [
            ev("p", "e1", 10),
            ev("c", "e2", 20),
            ev("r", "e3", 30),
            ev("d", "e4", 40),
        ];
        let mut shuffled = events.clone();
        shuffled.reverse();
        let (a, b) = (Decisions::fold(&events), Decisions::fold(&shuffled));
        assert_eq!(a, b);
        let edge = events[0].edge();
        let d = a.get(edge).unwrap();
        assert_eq!(d.status, Status::Dismissed);
        assert_eq!(d.status_as_of(15), Some(Status::Proposed));
        assert_eq!(d.status_as_of(25), Some(Status::Confirmed));
        assert_eq!(
            d.status_as_of(35),
            Some(Status::Proposed),
            "restored goes back to proposed"
        );
        assert_eq!(d.status_as_of(5), None);
        assert_eq!(a.history(edge, Some(25)).count(), 2);
        assert_eq!(a.history(edge, None).count(), 4);
    }

    #[test]
    fn restore_without_a_proposal_goes_back_to_live() {
        let d = Decisions::fold(&[ev("d", "e1", 1), ev("r", "e2", 2)]);
        assert_eq!(d.iter().next().unwrap().status, Status::Live);
    }

    #[test]
    fn duplicate_event_ids_count_once() {
        let d = Decisions::fold(&[ev("d", "e1", 1), ev("d", "e1", 1)]);
        assert_eq!(d.events().len(), 1);
    }

    #[test]
    fn merge_is_commutative_idempotent_and_keeps_every_line() {
        let a = to_log(&[ev("p", "e1", 10), ev("c", "e2", 20)]).unwrap() + "not json\n";
        let b = to_log(&[ev("c", "e2", 20), ev("d", "e3", 5)]).unwrap();
        let ab = merge_logs(&a, &b).unwrap();
        assert_eq!(ab, merge_logs(&b, &a).unwrap());
        assert_eq!(merge_logs(&ab, &ab).unwrap(), ab);
        let ids: Vec<_> = parse_log(&ab)
            .events
            .iter()
            .map(|e| e.eid().to_owned())
            .collect();
        assert_eq!(ids, ["e3", "e1", "e2"]);
        assert_eq!(parse_log(&a).skipped, vec![3]);
        assert!(
            ab.contains("not json\n"),
            "an unreadable line is kept, not dropped"
        );
    }

    const FUTURE: &str =
        r#"{"ev":"pinned","eid":"e9","at":9,"edge":"x","colour":{"h":1},"tags":["a"]}"#;

    #[test]
    fn an_older_device_keeps_the_newer_devices_unknown_events() {
        let newer = format!("{}{FUTURE}\n", to_log(&[ev("p", "e1", 10)]).unwrap());
        let older = to_log(&[ev("p", "e1", 10), ev("c", "e2", 20)]).unwrap();
        let m = merge_logs(&older, &newer).unwrap();
        assert!(m.lines().any(|l| l == FUTURE));
        assert_eq!(m, merge_logs(&newer, &older).unwrap());
        assert_eq!(merge_logs(&m, &older).unwrap(), m);
    }

    #[test]
    fn merge_remote_does_not_erase_unknown_lines_already_in_the_local_file() {
        use delu_ports::MemoryVault;
        use futures::executor::block_on;
        let vault = MemoryVault::new();
        block_on(vault.write(
            &VaultPath::new(RELATIONS_PATH).unwrap(),
            format!("{}{FUTURE}\n", to_log(&[ev("p", "e1", 1)]).unwrap()).as_bytes(),
        ))
        .unwrap();
        let store = GraphStore::new(&vault);
        let remote = to_log(&[ev("c", "e2", 2)]).unwrap();
        assert_eq!(block_on(store.merge_remote(&remote)).unwrap(), 1);
        let text = block_on(vault.read(&VaultPath::new(RELATIONS_PATH).unwrap())).unwrap();
        assert!(
            String::from_utf8(text)
                .unwrap()
                .lines()
                .any(|l| l == FUTURE)
        );
    }

    #[test]
    fn same_eid_with_different_content_picks_one_line_everywhere() {
        let a = to_log(&[ev("d", "e1", 7)]).unwrap();
        let b = to_log(&[ev("c", "e1", 7)]).unwrap();
        assert_eq!(merge_logs(&a, &b).unwrap(), merge_logs(&b, &a).unwrap());
    }

    #[test]
    fn apply_adds_a_proposal_as_a_reader_edge_and_sets_status_on_known_edges() {
        let mut g = GraphData::default();
        let a = g.add_note(NoteKey::new("a.md").unwrap(), "A", 1, 1, false);
        let b = g.add_note(NoteKey::new("b.md").unwrap(), "B", 1, 1, false);
        Decisions::fold(&[ev("p", "e1", 1)]).apply(&mut g);
        let id = EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "");
        let e = g.edge(&id).unwrap();
        assert_eq!(
            (e.origin, e.status, e.from, e.to),
            (Origin::Reader, Status::Proposed, a, b)
        );
        assert!(e.reason.is_some());
        Decisions::fold(&[ev("p", "e1", 1), ev("d", "e2", 2)]).apply(&mut g);
        assert_eq!(g.edge(&id).unwrap().status, Status::Dismissed);
    }

    #[test]
    fn apply_keeps_the_proposals_quotes_on_a_confirmed_edge_that_already_exists() {
        // The Confirm flow writes frontmatter first, so the next build extracts an
        // authored, evidence-free edge with the same id; applying the decisions
        // must still carry the proposal's quotes onto it (owner, 15 Dec 2026: the
        // quotes vanished on Confirm, labels left over nothing).
        let mut g = GraphData::default();
        let a = g.add_note(NoteKey::new("a.md").unwrap(), "A", 1, 1, false);
        let b = g.add_note(NoteKey::new("b.md").unwrap(), "B", 1, 1, false);
        let id = EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "");
        g.add_edge(Edge::new(
            EdgeType::Supports,
            a,
            b,
            Origin::Authored,
            id.clone(),
        ));
        let quote = |note: &str, exact: &str| Evidence {
            note: NoteKey::new(note).unwrap(),
            block: 0,
            anchor: delu_annot::Anchor {
                exact: exact.into(),
                prefix: String::new(),
                suffix: String::new(),
                start: 0,
                end: exact.chars().count(),
                block_hash: None,
            },
            cut: false,
        };
        let mut proposed = ev("p", "e1", 1);
        if let RelationEvent::Proposed { evidence, .. } = &mut proposed {
            *evidence = vec![
                quote("a.md", "The kerb must be paid for by drivers"),
                quote("b.md", "Parking is a public good"),
            ];
        }
        Decisions::fold(&[proposed, ev("c", "e2", 2)]).apply(&mut g);
        let e = g.edge(&id).unwrap();
        assert_eq!(e.status, Status::Confirmed);
        assert_eq!(e.evidence.len(), 2);
        assert_eq!(
            e.evidence[0].anchor.exact,
            "The kerb must be paid for by drivers"
        );
        assert_eq!(e.evidence[1].anchor.exact, "Parking is a public good");
    }

    #[test]
    fn a_log_round_trips_through_the_vault() {
        use delu_ports::MemoryVault;
        use futures::executor::block_on;
        let vault = MemoryVault::new();
        let store = GraphStore::new(&vault);
        assert!(block_on(store.load()).unwrap().events.is_empty());
        block_on(store.append(&ev("p", "e1", 1))).unwrap();
        block_on(store.append(&ev("c", "e2", 2))).unwrap();
        let remote = to_log(&[ev("d", "e3", 3), ev("c", "e2", 2)]).unwrap();
        assert_eq!(block_on(store.merge_remote(&remote)).unwrap(), 1);
        let d = block_on(store.decisions()).unwrap();
        assert_eq!(d.events().len(), 3);
        assert_eq!(d.iter().next().unwrap().status, Status::Dismissed);
    }

    #[test]
    fn an_append_after_an_unterminated_tail_keeps_the_new_event() {
        use delu_ports::MemoryVault;
        use futures::executor::block_on;
        let vault = MemoryVault::new();
        // A torn last line: a power cut mid-append left no trailing newline.
        block_on(vault.write(
            &VaultPath::new(RELATIONS_PATH).unwrap(),
            b"{\"ev\":\"dismissed\",\"eid\":\"torn\"".as_slice(),
        ))
        .unwrap();
        let store = GraphStore::new(&vault);
        block_on(store.append(&ev("d", "e2", 2))).unwrap();
        let loaded = block_on(store.load()).unwrap();
        assert_eq!(
            loaded.events.len(),
            1,
            "the new event stands on its own line"
        );
        assert_eq!(loaded.events[0].eid(), "e2");
        assert_eq!(loaded.skipped, vec![1], "only the torn line is skipped");
    }

    #[test]
    fn merge_remote_refuses_a_non_utf8_local_log_without_touching_it() {
        use delu_ports::MemoryVault;
        use futures::executor::block_on;
        let vault = MemoryVault::new();
        let path = VaultPath::new(RELATIONS_PATH).unwrap();
        block_on(vault.write(&path, &[0xff, 0xfe, b'\n'])).unwrap();
        let store = GraphStore::new(&vault);
        assert!(block_on(store.merge_remote("{}")).is_err());
        assert_eq!(
            block_on(vault.read(&path)).unwrap(),
            vec![0xff, 0xfe, b'\n'],
            "the bytes are left exactly as they were"
        );
    }

    #[test]
    fn apply_event_keeps_the_folded_state_even_out_of_order() {
        let mut d = Decisions::fold(&[ev("p", "e1", 10)]);
        d.apply_event(ev("d", "e2", 30));
        d.apply_event(ev("c", "e3", 20));
        d.apply_event(ev("d", "e2", 30));
        let folded = Decisions::fold(&[ev("p", "e1", 10), ev("c", "e3", 20), ev("d", "e2", 30)]);
        assert_eq!(d, folded);
    }
}
