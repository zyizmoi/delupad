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
    Decision, Decisions, Edge, EdgeId, EdgeType, Evidence, GraphData, IdeaRef, NoteKey, Origin,
    Reason, Status, Weight,
};
use delu_md::RelationKey;
use std::collections::{BTreeMap, BTreeSet};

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

    /// The word for a frontmatter mark.
    #[must_use]
    pub fn of_mark(key: RelationKey) -> Option<Self> {
        match key {
            RelationKey::Supports => Some(Self::Agrees),
            RelationKey::PullsAgainst => Some(Self::Disagrees),
            RelationKey::ExpandsOn => Some(Self::ExpandsOn),
            RelationKey::SameQuestion => Some(Self::SameQuestion),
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
        /// The frontmatter key.
        key: RelationKey,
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

    /// The marks this note holds for the pair.
    #[must_use]
    pub fn marks_here(&self) -> Vec<RelationKey> {
        marks_in(&self.sources, &self.open)
    }

    /// The marks the other note holds for the pair.
    #[must_use]
    pub fn marks_there(&self) -> Vec<RelationKey> {
        marks_in(&self.sources, &self.other)
    }

    /// The menu this card offers (§5.1). A pick that this card does not offer has no row, and
    /// a row disabled by a mark in the other note cannot be chosen: the only way to carry a
    /// pick out is a [`Chosen`] from here.
    #[must_use]
    pub fn picks(&self) -> Picks {
        let here = self.marks_here();
        let there = self.marks_there();
        let enabled = there.is_empty() || !here.is_empty();
        let open_other = matches!(self.change, ChangeHere::OnlyInOtherNote(_));
        let shown_find = self
            .find()
            .and_then(|f| f.relation().frontmatter_key())
            .and_then(RelationKey::parse);
        let has_find = self
            .sources
            .iter()
            .any(|s| matches!(s, CardSource::Found(_)));
        let mut rows: Vec<PickRow> = Vec::new();
        let mut push = |pick: Pick, ticked: bool| {
            if !rows.iter().any(|r: &PickRow| r.pick == pick) {
                rows.push(PickRow {
                    pick,
                    ticked,
                    enabled,
                });
            }
        };
        if let Some(f) = self.find() {
            match f.relation() {
                EdgeType::Supports => push(Pick::Agrees, true),
                EdgeType::PullsAgainst => push(Pick::Disagrees, true),
                EdgeType::ExpandsOn | EdgeType::SameQuestion => push(Pick::KeepFind, true),
                _ => {}
            }
        }
        let ticked = |key: RelationKey| {
            if !here.is_empty() {
                here.contains(&key)
            } else if !there.is_empty() {
                there.contains(&key)
            } else {
                shown_find == Some(key)
            }
        };
        push(Pick::Agrees, ticked(RelationKey::Supports));
        push(Pick::Disagrees, ticked(RelationKey::PullsAgainst));
        let linked = self
            .sources
            .iter()
            .any(|s| matches!(s, CardSource::Link { .. }));
        let similar = self
            .sources
            .iter()
            .any(|s| matches!(s, CardSource::SimilarTopic | CardSource::SameQuestion));
        if !here.is_empty() || !there.is_empty() || (has_find && (linked || similar)) {
            push(
                if linked {
                    Pick::JustLinked
                } else {
                    Pick::JustSimilarTopic
                },
                false,
            );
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
                shown_find,
                has_find,
            },
        }
    }
}

fn marks_in(sources: &[CardSource], note: &NoteKey) -> Vec<RelationKey> {
    let mut keys: Vec<RelationKey> = sources
        .iter()
        .filter_map(|s| match s {
            CardSource::Marked { note: at, key } if at == note => Some(*key),
            _ => None,
        })
        .collect();
    keys.sort_by_key(|k| RelationKey::ALL.iter().position(|x| x == k).unwrap_or(0));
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

    /// The weight this band starts at.
    #[must_use]
    pub fn weight(self) -> Weight {
        match self {
            Self::Low => Weight::ZERO,
            Self::Medium => Weight::new(0.6),
            Self::High => Weight::new(0.9),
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
    let (body, ideas) = match basis.strip_prefix("p:") {
        Some(rest) => (rest, true),
        None => (basis, false),
    };
    let Some((x, y)) = two_hashes(body) else {
        return true;
    };
    if ideas {
        let hash = |r: Option<&IdeaRef>| {
            let id = r?.id.clone();
            let node = data.idea_id(&id)?;
            data.idea(node).map(|i| i.hash)
        };
        let (Some(hx), Some(hy)) = (hash(a_idea), hash(b_idea)) else {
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
/// not keep the direction it was written in, so the link's own evidence says which note holds
/// it; without one the edge's source note stands in.
fn mark_holder(e: &Edge, na: &NoteKey, nb: &NoteKey) -> NoteKey {
    for ev in &e.evidence {
        if ev.note == *na {
            return na.clone();
        }
        if ev.note == *nb {
            return nb.clone();
        }
    }
    na.clone()
}

fn mark_key(e: &Edge) -> Option<RelationKey> {
    if let Some(key) = e.key.as_deref().and_then(RelationKey::parse) {
        return Some(key);
    }
    match e.ty {
        EdgeType::Supports => Some(RelationKey::Supports),
        EdgeType::ExpandsOn => Some(RelationKey::ExpandsOn),
        EdgeType::PullsAgainst => Some(RelationKey::PullsAgainst),
        EdgeType::SameQuestion => Some(RelationKey::SameQuestion),
        _ => None,
    }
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
    marks: Vec<(NoteKey, RelationKey)>,
    not_related: bool,
}

/// One card per pair of notes for `open`, from the graph's links, similar topics,
/// same questions, finds and the person's marks in either note (§5.5).
///
/// The word is the strongest source: a person's mark, then a find, then a link, then
/// what the device found. Within one rank a tension comes first, then an agreement,
/// then the other relations, then the neutral words. Cards are ordered tension first,
/// then by the other note's path, so the result is deterministic.
#[must_use]
pub fn cards(open: &NoteKey, data: &GraphData, decisions: &Decisions) -> Vec<Card> {
    if data.note_id(open).is_none() {
        return Vec::new();
    }
    let mut pairs: BTreeMap<NoteKey, PairFacts> = BTreeMap::new();
    for e in data.edges() {
        let (Some(na), Some(nb)) = (note_of(data, e.from), note_of(data, e.to)) else {
            continue;
        };
        if na == nb {
            continue;
        }
        let other = if na == open {
            nb.clone()
        } else if nb == open {
            na.clone()
        } else {
            continue;
        };
        let p = pairs.entry(other).or_default();
        match (e.ty, e.origin) {
            (EdgeType::LinksTo | EdgeType::Embeds, _) => {
                let kind = if e.ty == EdgeType::Embeds {
                    LinkKind::Embed
                } else {
                    LinkKind::Link
                };
                p.links.push((na.clone(), kind));
            }
            (EdgeType::SimilarTo, _) if e.status == Status::Live => p.similar = true,
            (EdgeType::SameQuestion, Origin::Computed) if e.status == Status::Live => {
                p.same_question = true;
            }
            (
                EdgeType::Supports
                | EdgeType::ExpandsOn
                | EdgeType::PullsAgainst
                | EdgeType::SameQuestion,
                Origin::Authored,
            ) => {
                if let Some(key) = mark_key(e) {
                    p.marks.push((mark_holder(e, na, nb), key));
                }
            }
            (
                EdgeType::Supports
                | EdgeType::ExpandsOn
                | EdgeType::PullsAgainst
                | EdgeType::SameQuestion,
                Origin::Reader,
            ) => match e.status {
                Status::Live | Status::Proposed | Status::Confirmed => {
                    if let Some(f) = Find::from_edge(e, data) {
                        p.finds.push(f);
                    }
                }
                Status::Dismissed | Status::Removed
                    if basis_is_current(&e.basis, na, nb, None, None, data) =>
                {
                    p.not_related = true;
                }
                _ => {}
            },
            _ => {}
        }
    }
    for d in decisions.records() {
        let other = if d.a == *open {
            d.b.clone()
        } else if d.b == *open {
            d.a.clone()
        } else {
            continue;
        };
        let p = pairs.entry(other).or_default();
        if matches!(d.status, Status::Dismissed | Status::Removed)
            && basis_is_current(
                &d.basis,
                &d.a,
                &d.b,
                d.a_idea.as_ref(),
                d.b_idea.as_ref(),
                data,
            )
        {
            p.not_related = true;
        }
        if d.status == Status::Confirmed
            && let Some(w) = &d.written
            && let Some(key) = RelationKey::parse(&w.key)
        {
            p.marks.push((w.note.clone(), key));
        }
        if let Some(f) = Find::from_decision(d)
            && !matches!(
                d.status,
                Status::Dismissed | Status::Removed | Status::Stale
            )
            && f.is_current(data)
        {
            p.finds.push(f);
        }
    }
    let mut out: Vec<Card> = pairs
        .into_iter()
        .filter_map(|(other, p)| card(open, other, p))
        .collect();
    out.sort_by(|x, y| {
        y.word
            .rank()
            .cmp(&x.word.rank())
            .then_with(|| x.other.cmp(&y.other))
    });
    out
}

fn card(open: &NoteKey, other: NoteKey, p: PairFacts) -> Option<Card> {
    let mut finds = p.finds;
    finds.sort_by(|x, y| x.edge.as_str().cmp(y.edge.as_str()));
    finds.dedup_by(|x, y| x.edge == y.edge && x.a_idea == y.a_idea && x.b_idea == y.b_idea);
    // A low answer is never a relation, so it is no source of a card (§3). It stays in the
    // log and can stay a margin note; it is simply not shown here.
    finds.retain(Find::is_relation);
    if p.not_related {
        finds.clear();
    }
    let key_order = |k: RelationKey| RelationKey::ALL.iter().position(|x| *x == k);
    let mut marks = p.marks;
    marks.sort_by(|x, y| {
        (x.0 != *open)
            .cmp(&(y.0 != *open))
            .then_with(|| x.0.cmp(&y.0))
            .then_with(|| key_order(x.1).cmp(&key_order(y.1)))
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
        if let Some(w) = CardWord::of_mark(*key) {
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
    if p.similar || p.same_question {
        consider(Authority::Device, CardWord::SimilarTopic);
    }
    let (_, word) = best?;

    let marks_open = marks.iter().filter(|(n, _)| n == open).count();
    let marks_other = marks.len() - marks_open;
    let change = if marks_other > 0 && marks_open == 0 {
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
    if p.similar {
        sources.push(CardSource::SimilarTopic);
    }
    if p.same_question {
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
    /// Keep the relation Delu found as the person's own.
    KeepFind,
    /// Take the mark back: the card is neutral again.
    JustSimilarTopic,
    /// Take the mark back: the card is linked again.
    JustLinked,
    /// The notes are not related: the find leaves, a link stays.
    NotRelated,
}

/// One frontmatter change of one note, as the app carries it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteOp {
    /// Add `target` under `key`.
    Add {
        /// The frontmatter key.
        key: RelationKey,
        /// The note linked under it.
        target: NoteKey,
    },
    /// Remove `target` from `key`.
    Remove {
        /// The frontmatter key.
        key: RelationKey,
        /// The note linked under it.
        target: NoteKey,
    },
}

impl NoteOp {
    /// The key written or removed.
    #[must_use]
    pub fn key(&self) -> RelationKey {
        match self {
            Self::Add { key, .. } | Self::Remove { key, .. } => *key,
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

    fn undo(&self) -> Self {
        match self {
            Self::Add { key, target } => Self::Remove {
                key: *key,
                target: target.clone(),
            },
            Self::Remove { key, target } => Self::Add {
                key: *key,
                target: target.clone(),
            },
        }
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

    /// The change that puts the note back exactly: the operations undone, last first.
    #[must_use]
    pub fn undo(&self) -> Self {
        Self {
            note: self.note.clone(),
            ops: self.ops.iter().rev().map(NoteOp::undo).collect(),
        }
    }
}

/// The event a pick that writes no note leaves in `.delu/` (§5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LogPick {
    /// The relation leaves; the card stays as a similar topic.
    JustSimilarTopic,
    /// The relation leaves; the card stays linked.
    JustLinked,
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
    /// Edit the open note's frontmatter.
    Note(NoteChange),
    /// Edit the note, and settle the find it stood on with one logged event, so the pair
    /// does not come back unless a passage changes.
    NoteAndSettle {
        /// The note edit.
        change: NoteChange,
        /// The event to log.
        log: LogPick,
    },
    /// Write one event to `.delu/` instead of touching a note.
    Log(LogPick),
    /// Nothing changes, and why.
    Nothing(NothingWhy),
}

/// What the one Undo after a pick restores.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Undo {
    /// The inverse note edit.
    Note(NoteChange),
    /// The inverse note edit, and the settled find comes back.
    NoteAndRestore(NoteChange),
    /// The app appends the inverse event: the relation comes back.
    RestoreRelation,
}

impl PickEffect {
    /// What the app does for the one Undo after this pick, if anything.
    #[must_use]
    pub fn undo(&self) -> Option<Undo> {
        match self {
            Self::Note(change) => Some(Undo::Note(change.undo())),
            Self::NoteAndSettle { change, .. } => Some(Undo::NoteAndRestore(change.undo())),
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
    marks_here: Vec<RelationKey>,
    shown_find: Option<RelationKey>,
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
            Pick::Agrees => mark(&c.open, &c.other, &c.marks_here, RelationKey::Supports),
            Pick::Disagrees => mark(&c.open, &c.other, &c.marks_here, RelationKey::PullsAgainst),
            // The row exists only when the shown find has a key Delu can write.
            Pick::KeepFind => mark(&c.open, &c.other, &c.marks_here, c.shown_find?),
            Pick::JustSimilarTopic | Pick::JustLinked => {
                let neutral = if pick == Pick::JustLinked {
                    LogPick::JustLinked
                } else {
                    LogPick::JustSimilarTopic
                };
                if c.marks_here.is_empty() {
                    PickEffect::Log(neutral)
                } else {
                    let change = take_back(&c.open, &c.other, &c.marks_here);
                    if c.has_find {
                        PickEffect::NoteAndSettle {
                            change,
                            log: neutral,
                        }
                    } else {
                        PickEffect::Note(change)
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

fn take_back(open: &NoteKey, other: &NoteKey, here: &[RelationKey]) -> NoteChange {
    let ops = RelationKey::ALL
        .into_iter()
        .filter(|k| here.contains(k))
        .map(|key| NoteOp::Remove {
            key,
            target: other.clone(),
        })
        .collect();
    NoteChange {
        note: open.clone(),
        ops,
    }
}

fn mark(open: &NoteKey, other: &NoteKey, here: &[RelationKey], wanted: RelationKey) -> PickEffect {
    let mut ops: Vec<NoteOp> = Vec::new();
    for key in RelationKey::ALL {
        if key != wanted && here.contains(&key) {
            ops.push(NoteOp::Remove {
                key,
                target: other.clone(),
            });
        }
    }
    if !here.contains(&wanted) {
        ops.push(NoteOp::Add {
            key: wanted,
            target: other.clone(),
        });
    }
    NoteChange::new(open.clone(), ops).map_or(
        PickEffect::Nothing(NothingWhy::AlreadyMarked(wanted)),
        PickEffect::Note,
    )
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
                if current && FindConfidence::from_weight(e.weight).is_relation() {
                    answered.insert(key);
                }
            }
            _ => {}
        }
    }
    for d in decisions.records() {
        let key = ordered(&d.a, &d.b);
        if d.written.is_some() && d.status == Status::Confirmed {
            marked.insert(key.clone());
        }
        if matches!(
            d.status,
            Status::Dismissed | Status::Removed | Status::Proposed
        ) && basis_is_current(
            &d.basis,
            &d.a,
            &d.b,
            d.a_idea.as_ref(),
            d.b_idea.as_ref(),
            data,
        ) {
            answered.insert(key);
        }
    }
    let mut out: Vec<Candidate> = pairs
        .into_iter()
        .filter(|((a, b), _)| {
            !skipped_folders
                .iter()
                .any(|f| a.path().is_within(f) || b.path().is_within(f))
        })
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
pub fn saved_finds(decisions: &Decisions) -> Vec<SavedFind> {
    let mut out: Vec<SavedFind> = decisions
        .records()
        .filter_map(|d| {
            let find = Find::from_decision(d)?;
            let answer = match d.status {
                Status::Confirmed => FindAnswer::Kept,
                Status::Dismissed => FindAnswer::NotRelated,
                Status::Removed => FindAnswer::TakenBack,
                Status::Stale => FindAnswer::Outdated,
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
