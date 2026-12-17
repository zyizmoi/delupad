//! The rules behind the Connections list after "Connections and Graph join Delu AI"
//! (ai-connections §3, §5.1, §5.2, §5.5): one card per pair of notes, the marks a person can
//! make, the pairs worth a check, the last line of the list, and old proposals read back as
//! finds.
//!
//! Everything here is plain data in, plain data out: no clock, no ids minted, no files, no
//! threads and no randomness, so it builds for `wasm32-unknown-unknown` like the rest of the
//! crate. The app decides what to draw from these values and carries out the note edits they
//! name; the functions here never write a note or a log.

use crate::{
    Decision, Decisions, Edge, EdgeId, EdgeType, Evidence, GraphData, GraphError, IdeaRef, NoteKey,
    Origin, Reason, Status, Weight,
};
use delu_md::{FrontmatterEdit, RelationKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use thiserror::Error;

/// The word above a card's title: how the two notes are related (§5.1, §5.5).
///
/// The same word is used whichever of the two notes is open. Two are neutral (`Linked`,
/// `SimilarTopic`); the rest say how.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum CardWord {
    /// A link the person made, in either direction, or an embed.
    Linked,
    /// The device found the same subject or the same question (§5.5).
    SimilarTopic,
    /// The two notes agree.
    Agrees,
    /// The two notes disagree: a tension comes first (§3).
    Disagrees,
    /// One note expands on the other.
    ExpandsOn,
    /// The two notes ask the same question (a find's own word, §5.1).
    SameQuestion,
}

impl CardWord {
    /// Every word, tension first, in the order a card list reads.
    pub const ALL: [CardWord; 6] = [
        Self::Disagrees,
        Self::Agrees,
        Self::ExpandsOn,
        Self::SameQuestion,
        Self::Linked,
        Self::SimilarTopic,
    ];

    /// The word for a relation an AI found or a person marked.
    #[must_use]
    pub fn of_relation(ty: EdgeType) -> Option<Self> {
        match ty {
            EdgeType::Supports => Some(Self::Agrees),
            EdgeType::PullsAgainst => Some(Self::Disagrees),
            EdgeType::ExpandsOn => Some(Self::ExpandsOn),
            EdgeType::SameQuestion => Some(Self::SameQuestion),
            _ => None,
        }
    }

    /// How strongly the word claims the card when two sources of the same authority
    /// disagree: a tension first, then an agreement, then the other two, then the
    /// neutral words.
    #[must_use]
    fn rank(self) -> u8 {
        match self {
            Self::Disagrees => 5,
            Self::Agrees => 4,
            Self::ExpandsOn => 3,
            Self::SameQuestion => 2,
            Self::Linked => 1,
            Self::SimilarTopic => 0,
        }
    }
}

/// The frontmatter key one mark was read from, exactly as it is written: one of the four
/// keys Delu writes today, or an older one (`contradicts`, `elaborates`) that is read and
/// never written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct MarkKey {
    raw: String,
    ty: EdgeType,
}

impl MarkKey {
    /// A key as read, with the relation it stood for.
    #[must_use]
    pub fn new(raw: &str, ty: EdgeType) -> Self {
        Self {
            raw: raw.to_owned(),
            ty,
        }
    }

    /// The key as written in the note.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// The relation the key stood for.
    #[must_use]
    pub fn ty(&self) -> EdgeType {
        self.ty
    }

    /// The relation as one of the four keys Delu writes, when it is one.
    #[must_use]
    pub fn relation(&self) -> Option<RelationKey> {
        RelationKey::parse(&self.raw)
    }

    /// The card word this mark says.
    #[must_use]
    pub fn word(&self) -> Option<CardWord> {
        CardWord::of_relation(self.ty)
    }
}

/// Which note a link came from, and whether it was a link or an embed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum LinkKind {
    /// `[[name]]`.
    Link,
    /// `![[name]]`.
    Embed,
}

/// One thing that puts a card in the list.
#[allow(clippy::large_enum_variant)]
// Reason: a find is the card's own data (its passages and question), kept whole and unboxed
// so building a card allocates nothing beyond the vector it goes in.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CardSource {
    /// A link or embed the person made, written in `from`.
    Link {
        /// The note that holds the link.
        from: NoteKey,
        /// Link or embed.
        kind: LinkKind,
    },
    /// The device found the same subject.
    SimilarTopic,
    /// The device found the same question.
    SameQuestion,
    /// Delu found a relation, with what it rests on.
    Found(Find),
    /// The person marked the relation in `note`.
    Marked {
        /// The note that holds the mark.
        note: NoteKey,
        /// The frontmatter key, exactly as written.
        key: MarkKey,
    },
}

/// Who can change a card's relation from the open note (§5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChangeHere {
    /// This note can be marked (or its mark changed).
    Yes,
    /// Only the other note holds a mark, and a mark can only be changed where it is.
    OnlyInOtherNote(NoteKey),
    /// The card's own note is not the open one, so no note is written from it. The key is
    /// the note to open: the one that holds the mark, else the other one.
    NotOpen(NoteKey),
    /// This note cannot be written: the words stay, the menu does not (§5.1).
    CannotChange,
}

/// One relation as the list shows it: one card per pair of notes (§5.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    open: NoteKey,
    other: NoteKey,
    word: CardWord,
    sources: Vec<CardSource>,
    change: ChangeHere,
    question: Option<Reason>,
    find: Option<Find>,
}

impl Card {
    /// The note the list is for.
    #[must_use]
    pub fn open(&self) -> &NoteKey {
        &self.open
    }

    /// The note on the other end.
    #[must_use]
    pub fn other(&self) -> &NoteKey {
        &self.other
    }

    /// The word above the title.
    #[must_use]
    pub fn word(&self) -> CardWord {
        self.word
    }

    /// Everything that puts the card here.
    #[must_use]
    pub fn sources(&self) -> &[CardSource] {
        &self.sources
    }

    /// Who can change the relation from this note.
    #[must_use]
    pub fn change(&self) -> &ChangeHere {
        &self.change
    }

    /// Delu's question, while the relation it asks about stands (§5.1).
    #[must_use]
    pub fn question(&self) -> Option<&Reason> {
        self.question.as_ref()
    }

    /// The find the menu ticks: the one that says the card's word, when one does.
    #[must_use]
    pub fn find(&self) -> Option<&Find> {
        self.find.as_ref()
    }

    /// The same card where its own note is not the open one, as on a line of the Graph:
    /// only picks that write no note stay on, and only while neither note holds a mark.
    #[must_use]
    pub fn not_open(mut self) -> Self {
        if self.change != ChangeHere::CannotChange {
            let holds = |note: &NoteKey| !marks_in(&self.sources, note).is_empty();
            let to = if holds(&self.open) && !holds(&self.other) {
                &self.open
            } else {
                &self.other
            };
            self.change = ChangeHere::NotOpen(to.clone());
        }
        self
    }

    /// The marks this note holds for the pair.
    #[must_use]
    pub fn marks_here(&self) -> Vec<MarkKey> {
        marks_in(&self.sources, &self.open)
    }

    /// The marks the other note holds for the pair.
    #[must_use]
    pub fn marks_there(&self) -> Vec<MarkKey> {
        marks_in(&self.sources, &self.other)
    }

    /// The menu this card offers (§5.1). A pick that this card does not offer has no row, and
    /// a row disabled by a mark in the other note cannot be chosen: the only way to carry a
    /// pick out is a [`Chosen`] from here.
    #[must_use]
    pub fn picks(&self) -> Picks {
        let here = self.marks_here();
        let there = self.marks_there();
        if matches!(self.change, ChangeHere::CannotChange) {
            return Picks {
                rows: Vec::new(),
                open_other: false,
                context: PickContext {
                    open: self.open.clone(),
                    other: self.other.clone(),
                    marks_here: here,
                    has_find: false,
                },
            };
        }
        let enabled = there.is_empty() || !here.is_empty();
        let not_open = matches!(self.change, ChangeHere::NotOpen(_));
        let unmarked = there.is_empty() && here.is_empty();
        let open_other = not_open || matches!(self.change, ChangeHere::OnlyInOtherNote(_));
        let shown_find = self.find().map(Find::relation);
        let has_find = self
            .sources
            .iter()
            .any(|s| matches!(s, CardSource::Found(_)));
        let linked = self
            .sources
            .iter()
            .any(|s| matches!(s, CardSource::Link { .. }));
        let similar = self
            .sources
            .iter()
            .any(|s| matches!(s, CardSource::SimilarTopic | CardSource::SameQuestion));
        let mut rows: Vec<PickRow> = Vec::new();
        let mut push = |pick: Pick, ticked: bool| {
            if !rows.iter().any(|r: &PickRow| r.pick == pick) {
                // These leave only an event in `.delu/` when no note holds a mark.
                let no_note = matches!(
                    pick,
                    Pick::JustSimilarTopic | Pick::JustLinked | Pick::TakeBack | Pick::NotRelated
                );
                rows.push(PickRow {
                    pick,
                    ticked,
                    enabled: if not_open {
                        unmarked && no_note
                    } else {
                        enabled
                    },
                });
            }
        };
        let holds = |marks: &[MarkKey], ty: EdgeType| marks.iter().any(|m| m.ty() == ty);
        let ticked = |ty: EdgeType| {
            if !here.is_empty() {
                holds(&here, ty)
            } else if !there.is_empty() {
                holds(&there, ty)
            } else {
                shown_find == Some(ty)
            }
        };
        // A find of Expands on or Same question has its row at the top (§5.1); Agrees and
        // Disagrees keep their places, whatever Delu found.
        if let Some(ty @ (EdgeType::ExpandsOn | EdgeType::SameQuestion)) = shown_find {
            let key = if ty == EdgeType::ExpandsOn {
                RelationKey::ExpandsOn
            } else {
                RelationKey::SameQuestion
            };
            push(Pick::KeepRelation(key), ticked(ty));
        }
        push(Pick::Agrees, ticked(EdgeType::Supports));
        push(Pick::Disagrees, ticked(EdgeType::PullsAgainst));
        // A mark of Expands on or Same question is a row of its own (L2).
        for (ty, key) in [
            (EdgeType::ExpandsOn, RelationKey::ExpandsOn),
            (EdgeType::SameQuestion, RelationKey::SameQuestion),
        ] {
            if holds(&here, ty) || holds(&there, ty) || shown_find == Some(ty) {
                push(Pick::KeepRelation(key), ticked(ty));
            }
        }
        // The last row names what remains after the choice (L1).
        if !here.is_empty() || !there.is_empty() || (has_find && (linked || similar)) {
            let remains = if !there.is_empty() {
                Pick::RemovedFromThisNote
            } else if linked {
                Pick::JustLinked
            } else if similar {
                Pick::JustSimilarTopic
            } else {
                Pick::TakeBack
            };
            push(remains, false);
        }
        if has_find && here.is_empty() && there.is_empty() {
            push(Pick::NotRelated, false);
        }
        Picks {
            rows,
            open_other,
            context: PickContext {
                open: self.open.clone(),
                other: self.other.clone(),
                marks_here: here,
                has_find,
            },
        }
    }
}

fn marks_in(sources: &[CardSource], note: &NoteKey) -> Vec<MarkKey> {
    let mut keys: Vec<MarkKey> = sources
        .iter()
        .filter_map(|s| match s {
            CardSource::Marked { note: at, key } if at == note => Some(key.clone()),
            _ => None,
        })
        .collect();
    keys.sort_by(|x, y| x.as_str().cmp(y.as_str()));
    keys.dedup();
    keys
}

/// How sure Delu was. Only medium and high stand as a relation: a low answer may stay a
/// margin note but is never a card, a count or a line (§3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum FindConfidence {
    /// Below half.
    Low,
    /// From half, below 0.8.
    Medium,
    /// From 0.8.
    High,
}

impl FindConfidence {
    /// Reads a stored weight.
    #[must_use]
    pub fn from_weight(weight: Weight) -> Self {
        if weight.get() < 0.5 {
            Self::Low
        } else if weight.get() < 0.8 {
            Self::Medium
        } else {
            Self::High
        }
    }

    /// The lowest weight of this band: the one [`Self::from_weight`] reads back as it.
    #[must_use]
    pub fn weight(self) -> Weight {
        match self {
            Self::Low => Weight::ZERO,
            Self::Medium => Weight::new(0.5),
            Self::High => Weight::new(0.8),
        }
    }

    /// True for medium and high: a low answer is never a relation.
    #[must_use]
    pub fn is_relation(self) -> bool {
        !matches!(self, Self::Low)
    }
}

/// A relation Delu found, with its confidence and the passages it rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Find {
    edge: EdgeId,
    relation: EdgeType,
    a: NoteKey,
    b: NoteKey,
    confidence: FindConfidence,
    passages: Vec<Evidence>,
    reason: Option<Reason>,
    model: Option<String>,
    basis: String,
    at: i64,
    a_idea: Option<IdeaRef>,
    b_idea: Option<IdeaRef>,
}

impl Find {
    /// The edge or decision it came from.
    #[must_use]
    pub fn edge(&self) -> &EdgeId {
        &self.edge
    }

    /// The relation Delu claimed (one of `supports`, `expands_on`, `pulls_against`,
    /// `same_question`).
    #[must_use]
    pub fn relation(&self) -> EdgeType {
        self.relation
    }

    /// The two notes, in the log's order: for a directed relation the first one is the one
    /// that backs up or expands on the other.
    #[must_use]
    pub fn notes(&self) -> (&NoteKey, &NoteKey) {
        (&self.a, &self.b)
    }

    /// How sure Delu was.
    #[must_use]
    pub fn confidence(&self) -> FindConfidence {
        self.confidence
    }

    /// True when it stands as a relation (medium or high, §3).
    #[must_use]
    pub fn is_relation(&self) -> bool {
        self.confidence.is_relation()
    }

    /// The verbatim passages, one from each note.
    #[must_use]
    pub fn passages(&self) -> &[Evidence] {
        &self.passages
    }

    /// Delu's one-line question or observation.
    #[must_use]
    pub fn reason(&self) -> Option<&Reason> {
        self.reason.as_ref()
    }

    /// The model that found it.
    #[must_use]
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// Hash of the text it was made from.
    #[must_use]
    pub fn basis(&self) -> &str {
        &self.basis
    }

    /// When it was found, Unix ms.
    #[must_use]
    pub fn at(&self) -> i64 {
        self.at
    }

    /// True while the passages it was made from are unchanged. A find whose passage
    /// changed is dropped (§5.1, slice 4): the log keeps it, the list does not show it.
    /// An empty basis (an old line) or one in an unknown format is kept.
    #[must_use]
    pub fn is_current(&self, data: &GraphData) -> bool {
        basis_is_current(
            &self.basis,
            &self.a,
            &self.b,
            self.a_idea.as_ref(),
            self.b_idea.as_ref(),
            data,
        )
    }

    fn from_edge(edge: &Edge, data: &GraphData) -> Option<Self> {
        CardWord::of_relation(edge.ty)?;
        Some(Self {
            edge: edge.id.clone(),
            relation: edge.ty,
            a: note_of(data, edge.from)?.clone(),
            b: note_of(data, edge.to)?.clone(),
            confidence: FindConfidence::from_weight(edge.weight),
            passages: edge.evidence.clone(),
            reason: edge.reason.clone(),
            model: edge.model.clone(),
            basis: edge.basis.clone(),
            at: edge.at,
            a_idea: None,
            b_idea: None,
        })
    }

    fn from_decision(d: &Decision) -> Option<Self> {
        let p = d.proposal.as_ref()?;
        CardWord::of_relation(d.ty)?;
        Some(Self {
            edge: d.edge.clone(),
            relation: d.ty,
            a: d.a.clone(),
            b: d.b.clone(),
            confidence: FindConfidence::from_weight(p.confidence),
            passages: p.evidence.clone(),
            reason: p.reason.clone(),
            model: p.model.clone(),
            basis: p.basis.clone(),
            at: p.at,
            a_idea: p.a_idea.clone(),
            b_idea: p.b_idea.clone(),
        })
    }
}

/// True when `basis` still names the notes' (or ideas') current text.
fn basis_is_current(
    basis: &str,
    a: &NoteKey,
    b: &NoteKey,
    a_idea: Option<&IdeaRef>,
    b_idea: Option<&IdeaRef>,
    data: &GraphData,
) -> bool {
    if basis.is_empty() {
        return true;
    }
    let (body, pair) = match basis.strip_prefix("p:") {
        Some(rest) => (rest, true),
        None => (basis, false),
    };
    let Some((x, y)) = two_hashes(body) else {
        return true;
    };
    if pair {
        // `p:` is a pair basis: idea hashes when the record carries both idea refs (a pair
        // check). Without them it is an unknown format, which the rule above keeps too: a
        // live-passage dismissal has this shape and never reaches a record (the fold leaves
        // it out).
        let (Some(ra), Some(rb)) = (a_idea, b_idea) else {
            return true;
        };
        let hash = |r: &IdeaRef| {
            let node = data.idea_id(&r.id)?;
            data.idea(node).map(|i| i.hash)
        };
        let (Some(hx), Some(hy)) = (hash(ra), hash(rb)) else {
            return false;
        };
        return (hx, hy) == (x, y) || (hx, hy) == (y, x);
    }
    let hash = |k: &NoteKey| {
        let id = data.note_id(k)?;
        data.note(id).map(|n| n.content_hash)
    };
    let (Some(hx), Some(hy)) = (hash(a), hash(b)) else {
        return false;
    };
    (hx, hy) == (x, y) || (hx, hy) == (y, x)
}

fn two_hashes(s: &str) -> Option<(u64, u64)> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let x = u64::from_str_radix(s.get(..16)?, 16).ok()?;
    let y = u64::from_str_radix(s.get(16..)?, 16).ok()?;
    Some((x, y))
}

fn note_of(data: &GraphData, id: crate::NodeId) -> Option<&NoteKey> {
    if let Some(n) = data.note(id) {
        return Some(&n.key);
    }
    let idea = data.idea(id)?;
    data.note(idea.note).map(|n| &n.key)
}

/// The note a mark is written in. An undirected edge (a pull against, a same question) does
/// not keep the direction it was written in, so extraction records the holder on the edge;
/// evidence naming one of the pair is the fallback, never the sorted `from`.
fn mark_holder(e: &Edge, na: &NoteKey, nb: &NoteKey, data: &GraphData) -> Option<NoteKey> {
    if let Some(id) = e.mark_note
        && let Some(note) = note_of(data, id)
    {
        return Some(note.clone());
    }
    for ev in &e.evidence {
        if ev.note == *na {
            return Some(na.clone());
        }
        if ev.note == *nb {
            return Some(nb.clone());
        }
    }
    None
}

fn mark_key(e: &Edge) -> Option<MarkKey> {
    if let Some(key) = e.key.as_deref() {
        return Some(MarkKey::new(key, e.ty));
    }
    let key = match e.ty {
        EdgeType::Supports => RelationKey::Supports,
        EdgeType::ExpandsOn => RelationKey::ExpandsOn,
        EdgeType::PullsAgainst => RelationKey::PullsAgainst,
        EdgeType::SameQuestion => RelationKey::SameQuestion,
        _ => return None,
    };
    Some(MarkKey::new(key.as_key(), e.ty))
}

/// Which authority a source has on the card, weakest first: a mark beats a find, a find
/// beats a link, a link beats what the device found (§5.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Authority {
    Device,
    Link,
    Find,
    Mark,
}

#[derive(Debug, Default)]
struct PairFacts {
    links: Vec<(NoteKey, LinkKind)>,
    similar: bool,
    same_question: bool,
    finds: Vec<Find>,
    marks: Vec<(NoteKey, MarkKey)>,
    answered: Option<Answered>,
}

/// An answer already given about a pair, the stronger last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Answered {
    /// A find of the pair was taken away (a margin note dismissed, a pick that keeps the
    /// card): no find comes back while the passages stand.
    FindGone,
    /// The person said the two are not related.
    NotRelated,
}

/// What the person's switches and the app's one-find-per-pair rule leave of the graph, for
/// [`cards_seen`].
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// Whether the open note can be written: false gives every card [`ChangeHere::CannotChange`].
    pub open_writable: bool,
    /// Whether what Delu found is shown at all (the agree row).
    pub finds: bool,
    /// Whether the finds saved from comparing notes are shown (it needs similar notes).
    pub saved_finds: bool,
    /// The edges whose status the app changed for drawing ([`hidden_edges`], and finds
    /// drawn like any line), with the status each had. Their cards go by that one.
    pub hidden: Option<&'a HashMap<EdgeId, Status>>,
}

impl Seen<'_> {
    /// Everything shown, for a note that can be written or not.
    #[must_use]
    pub fn all(open_writable: bool) -> Self {
        Self {
            open_writable,
            finds: true,
            saved_finds: true,
            hidden: None,
        }
    }

    fn status(&self, e: &Edge) -> Status {
        // Only an edge still as it was drawn: a later answer on it stands.
        if matches!(e.status, Status::Stale | Status::Live)
            && let Some(was) = self.hidden.and_then(|h| h.get(&e.id))
        {
            return *was;
        }
        e.status
    }
}

/// One card per pair of notes for `open`, from the graph's links, similar topics,
/// same questions, finds and the person's marks in either note (§5.5).
///
/// The word is the strongest source: a person's mark, then a find, then a link, then
/// what the device found. Within one rank a tension comes first, then an agreement,
/// then the other relations, then the neutral words. Cards are ordered tension first,
/// then by the other note's path, so the result is deterministic.
///
/// Notes in `skipped_folders` keep their links and the person's marks, but no similar
/// topic, same question or find is shown for or from them (§4.2). When `open_writable` is
/// false every card is [`ChangeHere::CannotChange`] with no menu.
#[must_use]
pub fn cards(
    open: &NoteKey,
    data: &GraphData,
    decisions: &Decisions,
    skipped_folders: &[String],
    open_writable: bool,
) -> Vec<Card> {
    cards_seen(
        open,
        data,
        decisions,
        skipped_folders,
        Seen::all(open_writable),
    )
}

/// [`cards`], under the switches and hidden edges of `seen`.
#[must_use]
pub fn cards_seen(
    open: &NoteKey,
    data: &GraphData,
    decisions: &Decisions,
    skipped_folders: &[String],
    seen: Seen<'_>,
) -> Vec<Card> {
    if data.note_id(open).is_none() {
        return Vec::new();
    }
    let mut out: Vec<Card> = gather(Some(open), data, decisions, skipped_folders, seen)
        .into_iter()
        .filter_map(|((_, other), p)| card(open, other, p, seen.open_writable))
        .collect();
    out.sort_by(|x, y| {
        y.word
            .rank()
            .cmp(&x.word.rank())
            .then_with(|| x.other.cmp(&y.other))
    });
    out
}

/// The edges that are not drawn or counted, so two notes have one line, one entry and
/// one in every count (§3): under a person's mark, after an answer, a find whose passage
/// changed or that was not sure enough, every mark of a pair but the one that says its
/// card's word, and every find of a pair but the one its card shows
/// (tension first, then the surest). With `finds` off, every find is left out. `data`
/// holds each edge's own status.
#[must_use]
pub fn hidden_edges(
    data: &GraphData,
    decisions: &Decisions,
    skipped_folders: &[String],
    finds: bool,
) -> Vec<EdgeId> {
    let pairs = gather(None, data, decisions, skipped_folders, Seen::all(true));
    let not_related = |a: &NoteKey, b: &NoteKey| {
        pairs
            .get(&ordered(a, b))
            .is_some_and(|p| p.answered == Some(Answered::NotRelated))
    };
    let mut shown: HashSet<&EdgeId> = HashSet::new();
    for p in pairs.values() {
        if !finds || p.answered.is_some() || !p.marks.is_empty() {
            continue;
        }
        let best = p.finds.iter().filter(|f| f.is_relation()).max_by(|x, y| {
            let rank = |f: &Find| CardWord::of_relation(f.relation).map(CardWord::rank);
            rank(x)
                .cmp(&rank(y))
                .then_with(|| x.confidence.cmp(&y.confidence))
                .then_with(|| y.edge.as_str().cmp(x.edge.as_str()))
        });
        shown.extend(best.map(|f| &f.edge));
    }
    // Two marks of a pair are one line too: the one that says the card's word, the first
    // by id.
    let ends = |e: &Edge| {
        let (a, b) = (note_of(data, e.from)?, note_of(data, e.to)?);
        Some(if a <= b { (a, b) } else { (b, a) })
    };
    let is_mark = |e: &Edge| e.origin == Origin::Authored && CardWord::of_relation(e.ty).is_some();
    let rank = |e: &Edge| CardWord::of_relation(e.ty).map(CardWord::rank);
    let mut mark_line: HashMap<(&NoteKey, &NoteKey), &Edge> = HashMap::new();
    for e in data.edges().iter().filter(|e| is_mark(e)) {
        let Some(pair) = ends(e) else {
            continue;
        };
        let kept = mark_line.entry(pair).or_insert(e);
        if (rank(e), kept.id.as_str()) > (rank(kept), e.id.as_str()) {
            *kept = e;
        }
    }
    data.edges()
        .iter()
        .filter(|e| {
            let find = is_find_edge(e, e.status) && !shown.contains(&e.id);
            let mark = is_mark(e)
                && ends(e)
                    .and_then(|pair| mark_line.get(&pair))
                    .is_some_and(|kept| kept.id != e.id);
            // Not related also takes the line the device drew.
            let device = e.origin == Origin::Computed
                && matches!(e.ty, EdgeType::SimilarTo | EdgeType::SameQuestion)
                && e.status == Status::Live
                && ends(e).is_some_and(|(a, b)| not_related(a, b));
            find || mark || device
        })
        .map(|e| e.id.clone())
        .collect()
}

/// A standing find drawn in the graph.
fn is_find_edge(e: &Edge, status: Status) -> bool {
    e.origin == Origin::Reader
        && matches!(
            e.ty,
            EdgeType::Supports
                | EdgeType::ExpandsOn
                | EdgeType::PullsAgainst
                | EdgeType::SameQuestion
        )
        && matches!(status, Status::Live | Status::Proposed | Status::Confirmed)
}

/// Every pair of notes whose card says Disagrees, one card for each, seen from the smaller
/// path: the one rule for a tension in every list and count (§3, §5.5). `seen` is read as
/// by [`cards_seen`].
#[must_use]
pub fn tension_cards(
    data: &GraphData,
    decisions: &Decisions,
    skipped_folders: &[String],
    seen: Seen<'_>,
) -> Vec<Card> {
    let there = |k: &NoteKey| data.note_id(k).is_some();
    gather(None, data, decisions, skipped_folders, seen)
        .into_iter()
        .filter(|((a, b), _)| there(a) && there(b))
        .filter_map(|((a, b), p)| card(&a, b, p, true))
        .filter(|c| c.word == CardWord::Disagrees)
        .collect()
}

/// What is known about each pair: for `open`'s pairs as (open, other), else by both paths.
fn gather(
    open: Option<&NoteKey>,
    data: &GraphData,
    decisions: &Decisions,
    skipped_folders: &[String],
    seen: Seen<'_>,
) -> BTreeMap<(NoteKey, NoteKey), PairFacts> {
    let mut pairs: BTreeMap<(NoteKey, NoteKey), PairFacts> = BTreeMap::new();
    let pair_of = |a: &NoteKey, b: &NoteKey| match open {
        Some(open) if a == open => Some((a.clone(), b.clone())),
        Some(open) if b == open => Some((b.clone(), a.clone())),
        Some(_) => None,
        None => Some(if a <= b {
            (a.clone(), b.clone())
        } else {
            (b.clone(), a.clone())
        }),
    };
    for e in data.edges() {
        let (Some(na), Some(nb)) = (note_of(data, e.from), note_of(data, e.to)) else {
            continue;
        };
        if na == nb {
            continue;
        }
        let Some(key) = pair_of(na, nb) else {
            continue;
        };
        let p = pairs.entry(key).or_default();
        let status = seen.status(e);
        let skipped = is_skipped(na, skipped_folders) || is_skipped(nb, skipped_folders);
        match (e.ty, e.origin) {
            (EdgeType::LinksTo | EdgeType::Embeds | EdgeType::RelatesTo, _) => {
                // `related:` and `up:` are links the person wrote (§5.5, L8).
                let kind = if e.ty == EdgeType::Embeds {
                    LinkKind::Embed
                } else {
                    LinkKind::Link
                };
                p.links.push((na.clone(), kind));
            }
            (EdgeType::SimilarTo, _) if !skipped && status == Status::Live => p.similar = true,
            (EdgeType::SameQuestion, Origin::Computed) if !skipped && status == Status::Live => {
                p.same_question = true;
            }
            (
                EdgeType::Supports
                | EdgeType::ExpandsOn
                | EdgeType::PullsAgainst
                | EdgeType::SameQuestion,
                Origin::Authored,
            ) => {
                if let Some(key) = mark_key(e)
                    && let Some(note) = mark_holder(e, na, nb, data)
                {
                    p.marks.push((note, key));
                }
            }
            (
                EdgeType::Supports
                | EdgeType::ExpandsOn
                | EdgeType::PullsAgainst
                | EdgeType::SameQuestion,
                Origin::Reader,
            ) => match status {
                Status::Live | Status::Proposed | Status::Confirmed => {
                    if seen.finds
                        && (status != Status::Proposed || seen.saved_finds)
                        && !skipped
                        && let Some(f) = Find::from_edge(e, data)
                        && f.is_current(data)
                    {
                        p.finds.push(f);
                    }
                }
                // A margin note dismissed, or a find taken away: the find is answered. Only
                // the person's "Not related", which is logged, also ends the similar topic.
                Status::Dismissed | Status::Removed
                    if basis_is_current(&e.basis, na, nb, None, None, data) =>
                {
                    p.answered = p.answered.max(Some(Answered::FindGone));
                }
                _ => {}
            },
            _ => {}
        }
    }
    for d in decisions.records() {
        let Some(key) = pair_of(&d.a, &d.b) else {
            continue;
        };
        let p = pairs.entry(key).or_default();
        // An older build's Confirm wrote a line into a note and logged it. The line is the
        // person's mark, read above like any other, so the record alone marks nothing; once
        // the note no longer says it, the relation counts as taken back.
        let line_gone =
            d.status == Status::Confirmed && !p.marks.iter().any(|(_, k)| k.ty() == d.ty);
        if (matches!(d.status, Status::Dismissed | Status::Removed) || line_gone)
            && basis_is_current(
                &d.basis,
                &d.a,
                &d.b,
                d.a_idea.as_ref(),
                d.b_idea.as_ref(),
                data,
            )
        {
            if d.status == Status::Dismissed {
                p.answered = Some(Answered::NotRelated);
            } else {
                p.answered = p.answered.max(Some(Answered::FindGone));
            }
        }
        if seen.finds
            && seen.saved_finds
            && let Some(f) = Find::from_decision(d)
            && !matches!(
                d.status,
                Status::Dismissed | Status::Removed | Status::Stale
            )
            && !is_skipped(&d.a, skipped_folders)
            && !is_skipped(&d.b, skipped_folders)
            && f.is_current(data)
        {
            p.finds.push(f);
        }
    }
    pairs
}

fn card(open: &NoteKey, other: NoteKey, p: PairFacts, open_writable: bool) -> Option<Card> {
    let not_related = p.answered == Some(Answered::NotRelated);
    let mut finds = p.finds;
    finds.sort_by(|x, y| x.edge.as_str().cmp(y.edge.as_str()));
    finds.dedup_by(|x, y| x.edge == y.edge && x.a_idea == y.a_idea && x.b_idea == y.b_idea);
    // A low answer is never a relation, so it is no source of a card (§3). It stays in the
    // log and can stay a margin note; it is simply not shown here.
    finds.retain(Find::is_relation);
    if p.answered.is_some() {
        // Not related takes the find and the device's card and line too: only a link or a
        // mark the person wrote stays (§5.1, B2).
        finds.clear();
    }
    let similar = p.similar && !not_related;
    let same_question = p.same_question && !not_related;
    let mut marks = p.marks;
    marks.sort_by(|x, y| {
        (x.0 != *open)
            .cmp(&(y.0 != *open))
            .then_with(|| x.0.cmp(&y.0))
            .then_with(|| x.1.as_str().cmp(y.1.as_str()))
    });
    marks.dedup();
    let mut links = p.links;
    links.sort_by(|x, y| (x.0 != *open).cmp(&(y.0 != *open)).then_with(|| x.cmp(y)));
    links.dedup();

    let mut best: Option<(Authority, CardWord)> = None;
    let mut consider = |authority: Authority, word: CardWord| {
        if best.is_none_or(|(a, w)| (authority, word.rank()) > (a, w.rank())) {
            best = Some((authority, word));
        }
    };
    for (_, key) in &marks {
        if let Some(w) = key.word() {
            consider(Authority::Mark, w);
        }
    }
    for f in &finds {
        if f.is_relation()
            && let Some(w) = CardWord::of_relation(f.relation)
        {
            consider(Authority::Find, w);
        }
    }
    if !links.is_empty() {
        consider(Authority::Link, CardWord::Linked);
    }
    if similar || same_question {
        consider(Authority::Device, CardWord::SimilarTopic);
    }
    let (_, word) = best?;

    let marks_open = marks.iter().filter(|(n, _)| n == open).count();
    let marks_other = marks.len() - marks_open;
    let change = if !open_writable {
        ChangeHere::CannotChange
    } else if marks_other > 0 && marks_open == 0 {
        ChangeHere::OnlyInOtherNote(other.clone())
    } else {
        ChangeHere::Yes
    };
    let find = shown_find(&finds, word).cloned();
    let question = find.as_ref().and_then(|f| f.reason.clone());

    let mut sources: Vec<CardSource> = links
        .into_iter()
        .map(|(from, kind)| CardSource::Link { from, kind })
        .collect();
    if similar {
        sources.push(CardSource::SimilarTopic);
    }
    if same_question {
        sources.push(CardSource::SameQuestion);
    }
    sources.extend(finds.into_iter().map(CardSource::Found));
    sources.extend(
        marks
            .into_iter()
            .map(|(note, key)| CardSource::Marked { note, key }),
    );
    Some(Card {
        open: open.clone(),
        other,
        word,
        sources,
        change,
        question,
        find,
    })
}

/// True when `note` is in one of the folders Delu skips (§4.2). An empty name is no folder.
fn is_skipped(note: &NoteKey, folders: &[String]) -> bool {
    folders
        .iter()
        .any(|f| !f.is_empty() && note.path().is_within(f))
}

/// The find the card's menu ticks: the one that says the card's word, the surest first,
/// then by edge id so the pick is stable. `None` when a mark (or a link) is the card's word.
fn shown_find(finds: &[Find], word: CardWord) -> Option<&Find> {
    finds
        .iter()
        .filter(|f| f.is_relation() && CardWord::of_relation(f.relation) == Some(word))
        .max_by(|x, y| {
            y.confidence
                .cmp(&x.confidence)
                .then_with(|| y.edge.as_str().cmp(x.edge.as_str()))
        })
}

/// A pick in the menu of a card (§5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Pick {
    /// Mark the notes as agreeing: `supports`.
    Agrees,
    /// Mark the notes as disagreeing: `pulls_against`.
    Disagrees,
    /// Keep a relation of the card's find or of the person's own mark.
    KeepRelation(RelationKey),
    /// Take the mark back: a similar topic remains.
    JustSimilarTopic,
    /// Take the mark back: a link remains.
    JustLinked,
    /// Take the mark back: only the other note's mark remains.
    RemovedFromThisNote,
    /// Take the mark back: nothing remains, and the card goes.
    TakeBack,
    /// The notes are not related: the find leaves, a link stays.
    NotRelated,
}

/// One frontmatter change of one note, as the app carries it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteOp {
    /// Add `target` under `key`.
    Add {
        /// The frontmatter key, one of the four Delu writes.
        key: RelationKey,
        /// The note linked under it.
        target: NoteKey,
    },
    /// Remove `target` from `key`, the key exactly as it was read.
    Remove {
        /// The frontmatter key.
        key: MarkKey,
        /// The note linked under it.
        target: NoteKey,
    },
}

impl NoteOp {
    /// The key written or removed.
    #[must_use]
    pub fn key(&self) -> MarkKey {
        match self {
            Self::Add { key, .. } => MarkKey::new(key.as_key(), ty_of(*key)),
            Self::Remove { key, .. } => key.clone(),
        }
    }

    /// The note the key points at.
    #[must_use]
    pub fn target(&self) -> &NoteKey {
        match self {
            Self::Add { target, .. } | Self::Remove { target, .. } => target,
        }
    }

    /// True when this op writes a key (rather than removing one).
    #[must_use]
    pub fn is_write(&self) -> bool {
        matches!(self, Self::Add { .. })
    }
}

/// The note edits one pick means, for one note (§5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteChange {
    note: NoteKey,
    ops: Vec<NoteOp>,
}

impl NoteChange {
    fn new(note: NoteKey, ops: Vec<NoteOp>) -> Option<Self> {
        (!ops.is_empty()).then_some(Self { note, ops })
    }

    /// The note to edit.
    #[must_use]
    pub fn note(&self) -> &NoteKey {
        &self.note
    }

    /// The operations, in the order the app should do them.
    #[must_use]
    pub fn ops(&self) -> &[NoteOp] {
        &self.ops
    }

    /// The note edit as one atomic write: every op is staged in memory, so either all of
    /// them apply or the note is left alone. The app writes [`AppliedNoteChange::text`] once.
    ///
    /// # Errors
    /// [`GraphError::Frontmatter`] when one op cannot be applied. No text is produced
    /// then, so the note cannot be left half written.
    pub fn apply(&self, src: &str) -> Result<AppliedNoteChange, GraphError> {
        let mut text = src.to_owned();
        let mut edits = Vec::with_capacity(self.ops.len());
        for op in &self.ops {
            let edit = match op {
                NoteOp::Add { key, target } => {
                    let target = link_target(target);
                    delu_md::frontmatter_link_add(&text, key.as_key(), &target)?
                }
                NoteOp::Remove { key, target } => {
                    match written_target(&text, key.as_str(), target) {
                        Some(target) => {
                            delu_md::frontmatter_link_remove(&text, key.as_str(), &target)?
                        }
                        None => None,
                    }
                }
            };
            if let Some(edit) = edit {
                text = edit.apply(&text)?;
                edits.push(edit);
            }
        }
        Ok(AppliedNoteChange {
            note: self.note.clone(),
            before: src.to_owned(),
            edits,
            text,
        })
    }
}

/// The link a pick writes for `target`: its vault path without `.md`, which resolves from
/// any note.
fn link_target(target: &NoteKey) -> String {
    target
        .as_str()
        .strip_suffix(".md")
        .unwrap_or(target.as_str())
        .to_owned()
}

/// The link under `key` that names `target`, as written (without alias or heading): the
/// path first, then the bare file stem.
fn written_target(src: &str, key: &str, target: &NoteKey) -> Option<String> {
    let links = delu_md::frontmatter_links(src, key);
    let path = link_target(target);
    links
        .iter()
        .find(|l| **l == path)
        .or_else(|| links.iter().find(|l| l.as_str() == target.title_hint()))
        .or_else(|| links.iter().find(|l| l.as_str() == target.as_str()))
        .cloned()
}

/// One pick applied to a note's text: every splice it made, kept so the undo can reverse
/// exactly them, and the text to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedNoteChange {
    note: NoteKey,
    before: String,
    edits: Vec<FrontmatterEdit>,
    text: String,
}

impl AppliedNoteChange {
    /// The note that was edited.
    #[must_use]
    pub fn note(&self) -> &NoteKey {
        &self.note
    }

    /// The whole note after the pick. The app writes it once.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The note with this pick reversed on `after`, the text as it is now (the person may
    /// have typed elsewhere since).
    ///
    /// Each splice is reversed with [`FrontmatterEdit::undo`], last first, on a copy: when
    /// one cannot be reversed, nothing is returned and the note is left as it is.
    ///
    /// # Errors
    /// [`UndoRefused::LinesChanged`] when the lines the pick changed are not there as it
    /// left them.
    pub fn undo(&self, after: &str) -> Result<String, UndoRefused> {
        // The text each splice was made against, to find it again if the note moved on.
        let mut stages: Vec<String> = Vec::with_capacity(self.edits.len() + 1);
        stages.push(self.before.clone());
        for edit in &self.edits {
            let Some(last) = stages.last() else {
                return Err(UndoRefused::LinesChanged);
            };
            let next = edit.apply(last).map_err(|_| UndoRefused::LinesChanged)?;
            stages.push(next);
        }
        let mut text = after.to_owned();
        for (i, edit) in self.edits.iter().enumerate().rev() {
            let before = stages.get(i).ok_or(UndoRefused::LinesChanged)?;
            text = undo_one(edit, before, &text)?;
        }
        Ok(text)
    }
}

/// How much text on each side of a removed splice is used to find it again.
const UNDO_CONTEXT: usize = 64;

/// The shortest one-sided anchor trusted to place a splice.
const UNDO_ANCHOR: usize = 8;

/// Reverses one splice on `current`, a text that may have moved on since.
fn undo_one(edit: &FrontmatterEdit, before: &str, current: &str) -> Result<String, UndoRefused> {
    if !edit.inserted.is_empty() {
        // FrontmatterEdit::undo reverses it in place, or finds the inserted text once.
        return edit.undo(current).map_err(|_| UndoRefused::LinesChanged);
    }
    // A pure removal. FrontmatterEdit::undo would insert at the old offset even after
    // text before it moved, so find the place first.
    let (start, end) = (edit.range.start, edit.range.end);
    let head = context_before(before, start, UNDO_CONTEXT);
    let tail = context_after(before, end, UNDO_CONTEXT);
    let where_it_was = current.get(start.saturating_sub(head.len())..start) == Some(head)
        && current.get(start..start + tail.len()) == Some(tail);
    if where_it_was {
        return edit.undo(current).map_err(|_| UndoRefused::LinesChanged);
    }
    let needle = format!("{head}{tail}");
    let mut at = current.match_indices(&needle);
    if let (Some((i, _)), None) = (at.next(), at.next()) {
        let mut out = current.to_owned();
        out.insert_str(i + head.len(), &edit.removed);
        return Ok(out);
    }
    for (anchor, shift) in [(tail, 0), (head, head.len())] {
        if anchor.len() < UNDO_ANCHOR {
            continue;
        }
        let mut at = current.match_indices(anchor);
        if let (Some((i, _)), None) = (at.next(), at.next()) {
            let mut out = current.to_owned();
            out.insert_str(i + shift, &edit.removed);
            return Ok(out);
        }
    }
    // The removed key was the last one in the frontmatter: put it back there.
    if tail.starts_with("---") || tail.starts_with("...") {
        let layout = delu_md::locate(current);
        if let Some(fm) = layout.front_matter.as_ref() {
            let close = fm.range.0.end.0.saturating_sub(3);
            let at = current
                .get(..close)
                .and_then(|s| s.rfind('\n'))
                .map_or(0, |i| i + 1);
            let mut out = current.to_owned();
            out.insert_str(at, &edit.removed);
            return Ok(out);
        }
    }
    Err(UndoRefused::LinesChanged)
}

fn context_before(s: &str, at: usize, n: usize) -> &str {
    let from = at.saturating_sub(n);
    let from = (from..=at).find(|&i| s.is_char_boundary(i)).unwrap_or(at);
    s.get(from..at).unwrap_or("")
}

fn context_after(s: &str, at: usize, n: usize) -> &str {
    let to = at.saturating_add(n).min(s.len());
    let to = (at..=to)
        .rev()
        .find(|&i| s.is_char_boundary(i))
        .unwrap_or(at);
    s.get(at..to).unwrap_or("")
}

/// Why an undo changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum UndoRefused {
    /// The lines the pick changed are no longer there as it left them.
    #[error("the note changed where the pick did; nothing was undone")]
    LinesChanged,
}

/// The event a pick leaves in `.delu/`, and the word its message says (§5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LogPick {
    /// The relation leaves; the card stays as a similar topic.
    JustSimilarTopic,
    /// The relation leaves; the card stays linked.
    JustLinked,
    /// The relation leaves; the other note's mark keeps the card.
    RemovedFromThisNote,
    /// The relation leaves and so does the card.
    TakeBack,
    /// The notes are not related: the note leaves the list and the Graph, a link stays.
    NotRelated,
}

/// Why a pick changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NothingWhy {
    /// The note already holds that mark.
    AlreadyMarked(RelationKey),
}

/// What one pick means, as a value the app carries out.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PickEffect {
    /// Edit the open note's frontmatter. `pick` is what the message says it is now.
    Note {
        /// The note edit.
        change: NoteChange,
        /// The row the person pressed.
        pick: Pick,
    },
    /// Edit the note, and settle the find it stood on with one logged event, so the pair
    /// does not come back unless a passage changes.
    NoteAndSettle {
        /// The note edit.
        change: NoteChange,
        /// The event to log, and the word its message says.
        log: LogPick,
    },
    /// Write one event to `.delu/` instead of touching a note.
    Log(LogPick),
    /// Nothing changes, and why.
    Nothing(NothingWhy),
}

/// What the one Undo after a pick restores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Undo {
    /// Reverse the applied note edit with [`AppliedNoteChange::undo`].
    Note,
    /// Reverse the applied note edit; the settled find comes back.
    NoteAndRestore,
    /// The app appends the inverse event: the relation comes back.
    RestoreRelation,
}

impl PickEffect {
    /// What the app does for the one Undo after this pick, if anything. A note edit is
    /// reversed with [`AppliedNoteChange::undo`], never by applying the ops backwards.
    #[must_use]
    pub fn undo(&self) -> Option<Undo> {
        match self {
            Self::Note { .. } => Some(Undo::Note),
            Self::NoteAndSettle { .. } => Some(Undo::NoteAndRestore),
            Self::Log(_) => Some(Undo::RestoreRelation),
            Self::Nothing(_) => None,
        }
    }
}

/// One row of a card's menu (§5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PickRow {
    pick: Pick,
    ticked: bool,
    enabled: bool,
}

impl PickRow {
    /// The pick this row is.
    #[must_use]
    pub fn pick(self) -> Pick {
        self.pick
    }

    /// True when the row shows the current word.
    #[must_use]
    pub fn is_ticked(self) -> bool {
        self.ticked
    }

    /// False when the mark is in the other note: the row is shown but cannot be pressed.
    #[must_use]
    pub fn is_enabled(self) -> bool {
        self.enabled
    }
}

/// A pick chosen from a card's own menu. Made only by [`Picks::choose`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pick: Pick,
    effect: PickEffect,
}

impl Chosen {
    /// The row the person pressed.
    #[must_use]
    pub fn pick(&self) -> Pick {
        self.pick
    }
}

/// The menu of one card (§5.1), made by [`Card::picks`]. A row is either pressable here or
/// shown disabled because the mark is in the other note; there is no other pick to ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picks {
    rows: Vec<PickRow>,
    open_other: bool,
    context: PickContext,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PickContext {
    open: NoteKey,
    other: NoteKey,
    marks_here: Vec<MarkKey>,
    has_find: bool,
}

impl Picks {
    /// The rows, in menu order.
    #[must_use]
    pub fn rows(&self) -> &[PickRow] {
        &self.rows
    }

    /// True when the mark is in the other note: the menu offers Open that note.
    #[must_use]
    pub fn open_other(&self) -> bool {
        self.open_other
    }

    /// The row as a chosen pick, or `None` when this card does not offer it or it is disabled.
    #[must_use]
    pub fn choose(&self, pick: Pick) -> Option<Chosen> {
        let row = self.rows.iter().find(|r| r.pick == pick)?;
        if !row.enabled {
            return None;
        }
        let c = &self.context;
        let effect = match pick {
            Pick::Agrees => mark(
                &c.open,
                &c.other,
                &c.marks_here,
                RelationKey::Supports,
                pick,
            ),
            Pick::Disagrees => mark(
                &c.open,
                &c.other,
                &c.marks_here,
                RelationKey::PullsAgainst,
                pick,
            ),
            Pick::KeepRelation(key) => mark(&c.open, &c.other, &c.marks_here, key, pick),
            Pick::JustSimilarTopic
            | Pick::JustLinked
            | Pick::RemovedFromThisNote
            | Pick::TakeBack => {
                let log = match pick {
                    Pick::JustSimilarTopic => LogPick::JustSimilarTopic,
                    Pick::JustLinked => LogPick::JustLinked,
                    Pick::RemovedFromThisNote => LogPick::RemovedFromThisNote,
                    _ => LogPick::TakeBack,
                };
                if c.marks_here.is_empty() {
                    PickEffect::Log(log)
                } else {
                    let change = take_back(&c.open, &c.other, &c.marks_here);
                    if c.has_find {
                        PickEffect::NoteAndSettle { change, log }
                    } else {
                        PickEffect::Note { change, pick }
                    }
                }
            }
            Pick::NotRelated => PickEffect::Log(LogPick::NotRelated),
        };
        Some(Chosen { pick, effect })
    }
}

/// What the chosen pick means: which key of which note is written or removed, which event is
/// logged, or why nothing changes (§5.1).
#[must_use]
pub fn pick_effect(chosen: Chosen) -> PickEffect {
    chosen.effect
}

fn take_back(open: &NoteKey, other: &NoteKey, here: &[MarkKey]) -> NoteChange {
    let ops = here
        .iter()
        .map(|key| NoteOp::Remove {
            key: key.clone(),
            target: other.clone(),
        })
        .collect();
    NoteChange {
        note: open.clone(),
        ops,
    }
}

fn mark(
    open: &NoteKey,
    other: &NoteKey,
    here: &[MarkKey],
    wanted: RelationKey,
    pick: Pick,
) -> PickEffect {
    let wanted_ty = ty_of(wanted);
    let mut ops: Vec<NoteOp> = Vec::new();
    for key in here {
        if key.ty() != wanted_ty {
            ops.push(NoteOp::Remove {
                key: key.clone(),
                target: other.clone(),
            });
        }
    }
    if !here.iter().any(|key| key.ty() == wanted_ty) {
        ops.push(NoteOp::Add {
            key: wanted,
            target: other.clone(),
        });
    }
    NoteChange::new(open.clone(), ops).map_or(
        PickEffect::Nothing(NothingWhy::AlreadyMarked(wanted)),
        |change| PickEffect::Note { change, pick },
    )
}

/// The relation a key Delu writes stands for.
fn ty_of(key: RelationKey) -> EdgeType {
    match key {
        RelationKey::PullsAgainst => EdgeType::PullsAgainst,
        RelationKey::ExpandsOn => EdgeType::ExpandsOn,
        RelationKey::SameQuestion => EdgeType::SameQuestion,
        // Supports, and any key a later version adds, is an agreement.
        _ => EdgeType::Supports,
    }
}

/// One pair worth a relation check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// First note (the smaller path).
    pub a: NoteKey,
    /// Second note.
    pub b: NoteKey,
    /// The best similar or same-question score between them.
    pub score: Weight,
}

/// The pairs worth a check (§3, §4.2, §5.1): similar-topic and same-question pairs, from
/// either note, that are not marked, not in a skipped folder, and not already answered from
/// the same passages. A find whose passage changed no longer answers its pair, so the pair
/// is offered again. Best score first.
#[must_use]
pub fn check_candidates(
    data: &GraphData,
    decisions: &Decisions,
    skipped_folders: &[String],
) -> Vec<Candidate> {
    let mut pairs: BTreeMap<(NoteKey, NoteKey), Weight> = BTreeMap::new();
    for e in data.edges() {
        if !matches!(e.ty, EdgeType::SimilarTo | EdgeType::SameQuestion) || e.status != Status::Live
        {
            continue;
        }
        let (Some(na), Some(nb)) = (note_of(data, e.from), note_of(data, e.to)) else {
            continue;
        };
        if na == nb {
            continue;
        }
        let key = if na <= nb {
            (na.clone(), nb.clone())
        } else {
            (nb.clone(), na.clone())
        };
        let slot = pairs.entry(key).or_insert(Weight::ZERO);
        if e.weight > *slot {
            *slot = e.weight;
        }
    }
    let mut marked: BTreeSet<(NoteKey, NoteKey)> = BTreeSet::new();
    let mut answered: BTreeSet<(NoteKey, NoteKey)> = BTreeSet::new();
    for e in data.edges() {
        if !matches!(
            e.ty,
            EdgeType::Supports
                | EdgeType::ExpandsOn
                | EdgeType::PullsAgainst
                | EdgeType::SameQuestion
        ) {
            continue;
        }
        let (Some(na), Some(nb)) = (note_of(data, e.from), note_of(data, e.to)) else {
            continue;
        };
        let key = ordered(na, nb);
        match e.origin {
            Origin::Authored => {
                marked.insert(key);
            }
            Origin::Reader if e.status != Status::Stale => {
                let current = basis_is_current(&e.basis, na, nb, None, None, data);
                // An explicit answer counts whatever its confidence; only a standing find
                // is gated on being a relation (§3, H3).
                let counts = match e.status {
                    Status::Dismissed | Status::Removed => true,
                    _ => FindConfidence::from_weight(e.weight).is_relation(),
                };
                if current && counts {
                    answered.insert(key);
                }
            }
            _ => {}
        }
    }
    for d in decisions.records() {
        let key = ordered(&d.a, &d.b);
        // An older build's Confirm is answered too: its note's line, if it still stands,
        // already marks the pair above.
        let counts = match d.status {
            Status::Dismissed | Status::Removed | Status::Confirmed => true,
            Status::Proposed => d
                .proposal
                .as_ref()
                .is_some_and(|p| FindConfidence::from_weight(p.confidence).is_relation()),
            _ => false,
        };
        if counts
            && basis_is_current(
                &d.basis,
                &d.a,
                &d.b,
                d.a_idea.as_ref(),
                d.b_idea.as_ref(),
                data,
            )
        {
            answered.insert(key);
        }
    }
    let mut out: Vec<Candidate> = pairs
        .into_iter()
        .filter(|((a, b), _)| !is_skipped(a, skipped_folders) && !is_skipped(b, skipped_folders))
        .filter(|(pair, _)| !marked.contains(pair) && !answered.contains(pair))
        .map(|((a, b), score)| Candidate { a, b, score })
        .collect();
    out.sort_by(|x, y| {
        y.score
            .cmp(&x.score)
            .then_with(|| x.a.cmp(&y.a))
            .then_with(|| x.b.cmp(&y.b))
    });
    out
}

fn ordered(a: &NoteKey, b: &NoteKey) -> (NoteKey, NoteKey) {
    if a <= b {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
    }
}

/// Whether an AI is connected, for the last line of the list (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AiFact {
    /// No AI is connected.
    None,
    /// Connected, and the agree row and compare switch are on.
    On,
    /// Connected, but the agree row or the compare switch is off (however it got off).
    Off,
}

/// Whether similar notes are available, for the last line (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SimilarFact {
    /// The row is on, or a download runs or waits (it counts as on).
    On,
    /// The row is off, or the files are missing and nobody started the download.
    Off,
}

/// Whether the 30 MB files are on the device, for the last line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FilesFact {
    /// The files are there.
    There,
    /// The files are missing.
    Missing,
}

/// What happened in this sitting, for the Set up offer that must wait (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Sitting {
    /// Nothing about similar notes changed in this sitting.
    Fresh,
    /// Similar notes were just switched on with no AI; the person has not seen the result.
    JustTurnedOn,
    /// A list was shown with the files there (or the person came back from Settings).
    SawListWithFiles,
}

/// A pair of facts the last line was dismissed in (§5.2). Files there or missing is no part
/// of it; a change in either fact brings the line back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LinePair {
    ai: AiFact,
    similar: SimilarFact,
}

impl LinePair {
    /// The pair, or `None` for the one pair that has no line to dismiss (AI on, similar notes
    /// on).
    #[must_use]
    pub fn new(ai: AiFact, similar: SimilarFact) -> Option<Self> {
        (!matches!((ai, similar), (AiFact::On, SimilarFact::On))).then_some(Self { ai, similar })
    }

    /// The AI fact.
    #[must_use]
    pub fn ai(self) -> AiFact {
        self.ai
    }

    /// The similar-notes fact.
    #[must_use]
    pub fn similar(self) -> SimilarFact {
        self.similar
    }
}

/// The facts the last line of the list is computed from (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LastLineFacts {
    /// Whether an AI is connected.
    pub ai: AiFact,
    /// Whether similar notes are available.
    pub similar: SimilarFact,
    /// Whether the 30 MB files are on the device.
    pub files: FilesFact,
    /// The pair the line was dismissed in, if any.
    pub dismissed: Option<LinePair>,
    /// What happened in this sitting.
    pub sitting: Sitting,
}

/// The one offer at the end of the list (§5.2). At most one is ever shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Offer {
    /// Switch similar notes on: no AI needed.
    TurnOnSimilar {
        /// True when the line names the 30 MB download (the files are missing).
        download: bool,
    },
    /// Open Settings › Delu AI, at the providers.
    SetUp,
    /// Switch similar notes on, and the agree row with its compare switch.
    TurnOnBoth {
        /// True when the line names the 30 MB download.
        download: bool,
    },
    /// Switch the agree row and its compare switch on.
    TurnOnAgree,
}

impl Offer {
    /// True when the offer's line names the 30 MB download.
    #[must_use]
    pub fn names_download(self) -> bool {
        matches!(
            self,
            Self::TurnOnSimilar { download: true } | Self::TurnOnBoth { download: true }
        )
    }
}

/// The one offer at the end of the list, from the facts of §5.2. `None` when there is no
/// line: both facts on, the pair dismissed, or the next offer still waiting after similar
/// notes were turned on with no AI in this sitting.
#[must_use]
pub fn last_line(f: &LastLineFacts) -> Option<Offer> {
    let pair = LinePair {
        ai: f.ai,
        similar: f.similar,
    };
    if f.dismissed == Some(pair) {
        return None;
    }
    let download = f.files == FilesFact::Missing;
    match (f.ai, f.similar) {
        (AiFact::None, SimilarFact::Off) => Some(Offer::TurnOnSimilar { download }),
        (AiFact::None, SimilarFact::On) => match f.sitting {
            Sitting::JustTurnedOn => None,
            Sitting::Fresh | Sitting::SawListWithFiles => Some(Offer::SetUp),
        },
        (AiFact::On, SimilarFact::On) => None,
        (AiFact::On | AiFact::Off, SimilarFact::Off) => Some(Offer::TurnOnBoth { download }),
        (AiFact::Off, SimilarFact::On) => Some(Offer::TurnOnAgree),
    }
}

/// The answer an old proposal carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FindAnswer {
    /// Nobody answered: it stands while its passages do.
    Open,
    /// The person kept it: their mark is in a note.
    Kept,
    /// The person said the notes are not related.
    NotRelated,
    /// The person took a decision back.
    TakenBack,
    /// A passage changed since; the log keeps it, the list does not show it.
    Outdated,
}

/// An old log record read as a find, with its answer (§7, slice 4). No call is made and no
/// record is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFind {
    find: Find,
    answer: FindAnswer,
}

impl SavedFind {
    /// The find.
    #[must_use]
    pub fn find(&self) -> &Find {
        &self.find
    }

    /// What became of it.
    #[must_use]
    pub fn answer(&self) -> FindAnswer {
        self.answer
    }
}

/// Every saved proposal, and the answer it got, read as a find: no model call and no
/// record lost (§7, slice 4). A confirmed one is `Kept`, a not-related one `NotRelated`, a
/// taken-back one `TakenBack`; one whose passages changed is `Outdated`.
#[must_use]
pub fn saved_finds(decisions: &Decisions, data: &GraphData) -> Vec<SavedFind> {
    let mut out: Vec<SavedFind> = decisions
        .records()
        .filter_map(|d| {
            let find = Find::from_decision(d)?;
            let answer = match d.status {
                Status::Confirmed => FindAnswer::Kept,
                Status::Dismissed => FindAnswer::NotRelated,
                Status::Removed => FindAnswer::TakenBack,
                Status::Stale => FindAnswer::Outdated,
                Status::Live | Status::Proposed if !find.is_current(data) => FindAnswer::Outdated,
                Status::Live | Status::Proposed => FindAnswer::Open,
            };
            Some(SavedFind { find, answer })
        })
        .collect();
    out.sort_by(|x, y| {
        x.find
            .at
            .cmp(&y.find.at)
            .then_with(|| x.find.edge.as_str().cmp(y.find.edge.as_str()))
    });
    out
}
