//! A pick from a card's menu (ai-connections §5.1): at most one write to the open note and
//! one event in `.delu/`, and what the one Undo puts back. A find never writes a note.

use delu_graph::{
    Actor, AppliedNoteChange, Card, CardSource, CardWord, EdgeId, EdgeType, Find, IdeaRef, LogPick,
    NoteChange, NoteKey, Pick, PickEffect, RelationEvent, Seen,
};
use delu_ports::Vault;

use super::{ActionError, GraphCore, basis};
use crate::delu_reader::bridge::drive;

/// What a pick did.
pub(crate) struct Picked {
    /// The line the message says.
    pub(crate) message: &'static str,
    /// What the Undo in that message puts back.
    pub(crate) undo: PickUndo,
    /// The note whose text was written.
    pub(crate) written: Option<NoteKey>,
    /// What Delu found no longer stands: a margin note about these two goes with it.
    pub(crate) ends_find: bool,
}

/// How to put one pick back exactly.
#[derive(Default, Debug)]
pub(crate) struct PickUndo {
    note: Option<AppliedNoteChange>,
    /// What was logged about, to be answered by its reverse.
    logged: Vec<Logged>,
}

/// The finds one event was about.
#[derive(Clone, Debug)]
struct Logged {
    edge: EdgeId,
    ty: EdgeType,
    a: NoteKey,
    b: NoteKey,
    a_idea: Option<IdeaRef>,
    b_idea: Option<IdeaRef>,
}

/// The words of the message a pick leaves.
fn message(pick: Pick) -> &'static str {
    match pick {
        Pick::Agrees => "Marked as agreeing",
        Pick::Disagrees => "Marked as disagreeing",
        Pick::KeepRelation(delu_graph::RelationKey::ExpandsOn) => "Marked as expanding on",
        Pick::KeepRelation(_) => "Marked as asking the same question",
        Pick::JustSimilarTopic => "Marked as just a similar topic",
        Pick::JustLinked => "Marked as just linked",
        Pick::NotRelated => "Marked as not related",
        _ => "Removed from this note",
    }
}

/// The word a pick leaves on the card, when it leaves a relation.
fn word_of(pick: Pick) -> Option<CardWord> {
    match pick {
        Pick::Agrees => Some(CardWord::Agrees),
        Pick::Disagrees => Some(CardWord::Disagrees),
        Pick::KeepRelation(delu_graph::RelationKey::ExpandsOn) => Some(CardWord::ExpandsOn),
        Pick::KeepRelation(delu_graph::RelationKey::SameQuestion) => Some(CardWord::SameQuestion),
        _ => None,
    }
}

impl GraphCore {
    /// One card per note connected to the note at `path`, under the switches as they stand.
    /// `writable` is false for a note that cannot be changed.
    pub(crate) fn cards(&self, path: &str, writable: bool) -> Vec<Card> {
        let (Some(engine), Ok(open)) = (&self.engine, NoteKey::new(path)) else {
            return Vec::new();
        };
        delu_graph::cards_seen(
            &open,
            engine.data(),
            engine.decisions(),
            self.rules.left_out(),
            self.seen(writable),
        )
    }

    /// The switches and hidden lines the cards are read under.
    pub(super) fn seen(&self, writable: bool) -> Seen<'_> {
        Seen {
            open_writable: writable,
            finds: self.rules.finds(),
            saved_finds: self.rules.similar(),
            hidden: Some(&self.hidden),
        }
    }

    /// Carries out one choice of a card's menu.
    pub(crate) fn pick(
        &mut self,
        card: &Card,
        pick: Pick,
        now: i64,
    ) -> Result<Picked, ActionError> {
        let chosen = card
            .picks()
            .choose(pick)
            .ok_or_else(|| ActionError("Could not save. Nothing changed.".into()))?;
        let finds: Vec<Find> = card
            .sources()
            .iter()
            .filter_map(|s| match s {
                CardSource::Found(f) => Some(f.clone()),
                _ => None,
            })
            .collect();
        let replaces = !finds.is_empty()
            && finds
                .iter()
                .any(|f| CardWord::of_relation(f.relation()) != word_of(pick));
        let mut done = Picked {
            message: message(pick),
            undo: PickUndo::default(),
            written: None,
            ends_find: false,
        };
        match delu_graph::pick_effect(chosen) {
            PickEffect::Note { change, .. } => {
                self.write_change(&change, &mut done)?;
                done.ends_find = replaces;
            }
            PickEffect::NoteAndSettle { change, log } => {
                self.write_change(&change, &mut done)?;
                self.log_pick(log, &finds, &mut done, now)?;
            }
            PickEffect::Log(log) => self.log_pick(log, &finds, &mut done, now)?,
            _ => {}
        }
        Ok(done)
    }

    /// Writes one note once.
    fn write_change(&mut self, change: &NoteChange, done: &mut Picked) -> Result<(), ActionError> {
        let failed = || ActionError("Could not save. Nothing changed.".into());
        let note = change.note().clone();
        let text = self.note_text_now(&note).ok_or_else(failed)?;
        let applied = change.apply(&text).map_err(|_| failed())?;
        if applied.text() != text {
            self.write_note(&note, applied.text()).ok_or_else(failed)?;
            done.written = Some(note);
            done.undo.note = Some(applied);
        }
        Ok(())
    }

    fn note_text_now(&self, note: &NoteKey) -> Option<String> {
        String::from_utf8(drive(self.vault.read(note.path()))?.ok()?).ok()
    }

    fn write_note(&self, note: &NoteKey, text: &str) -> Option<()> {
        drive(self.vault.write(note.path(), text.as_bytes()))?
            .ok()
            .map(|_| ())
    }

    /// The events a pick without a mark leaves: "Not related" answers the two notes; the
    /// others take away what Delu found between them, and nothing else.
    fn log_pick(
        &mut self,
        log: LogPick,
        finds: &[Find],
        done: &mut Picked,
        now: i64,
    ) -> Result<(), ActionError> {
        done.ends_find = true;
        let logged: Vec<&Find> = finds
            .iter()
            .filter(|f| {
                self.engine.as_ref().is_some_and(|e| {
                    e.decisions()
                        .get(f.edge())
                        .is_some_and(|d| d.proposal.is_some())
                })
            })
            .collect();
        let not_related = log == LogPick::NotRelated;
        // A margin note's find has no record of its own: dismissing the note answers it,
        // and "Not related" still has to be said about the two notes.
        let logged = if not_related && logged.is_empty() {
            finds.iter().take(1).collect()
        } else {
            logged
        };
        let about: Vec<Logged> = logged
            .into_iter()
            .map(|f| {
                let (a, b) = f.notes();
                let (a_idea, b_idea) = self.proposal_refs(f.edge());
                Logged {
                    edge: f.edge().clone(),
                    ty: f.relation(),
                    a: a.clone(),
                    b: b.clone(),
                    a_idea,
                    b_idea,
                }
            })
            .collect();
        for l in about {
            let eid = self.ids.new_id();
            let (ha, hb) = self.hashes_of(&l.a, &l.b);
            let Logged {
                edge,
                ty,
                a,
                b,
                a_idea,
                b_idea,
            } = l.clone();
            let by = Actor::User;
            self.record(if not_related {
                RelationEvent::Dismissed {
                    eid,
                    edge,
                    ty,
                    a,
                    b,
                    a_idea,
                    b_idea,
                    basis: basis(ha, hb),
                    by,
                    at: now,
                }
            } else {
                RelationEvent::Removed {
                    eid,
                    edge,
                    ty,
                    a,
                    b,
                    a_idea,
                    b_idea,
                    by,
                    undo: false,
                    at: now,
                }
            })?;
            done.undo.logged.push(l);
        }
        Ok(())
    }

    /// Puts one pick back. The note's lines are reversed on its text as it is now; returns
    /// the note written, if one was.
    pub(crate) fn undo_pick(
        &mut self,
        undo: &PickUndo,
        now: i64,
    ) -> Result<Option<NoteKey>, ActionError> {
        let failed = || ActionError("Could not undo. The note changed there since.".into());
        let mut written = None;
        if let Some(applied) = &undo.note {
            let note = applied.note().clone();
            let text = self.note_text_now(&note).ok_or_else(failed)?;
            let back = applied.undo(&text).map_err(|_| failed())?;
            self.write_note(&note, &back).ok_or_else(failed)?;
            written = Some(note);
        }
        for l in undo.logged.clone() {
            let eid = self.ids.new_id();
            self.record(RelationEvent::Removed {
                eid,
                edge: l.edge,
                ty: l.ty,
                a: l.a,
                b: l.b,
                a_idea: l.a_idea,
                b_idea: l.b_idea,
                by: Actor::User,
                undo: true,
                at: now,
            })?;
        }
        Ok(written)
    }
}
