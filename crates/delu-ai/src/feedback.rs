//! Feedback ledger: what the author did with each kind of annotation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::NoteId;
use crate::schema::Kind;

/// How long a muted kind stays muted in a note: 7 days.
pub const MUTE_DURATION_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// Dismissals of one kind before "fewer like this" is offered.
const SUGGEST_FEWER_AT: u32 = 2;
/// Consecutive dismissals in one note that mute the kind there.
const MUTE_AT: u32 = 3;
/// Dismissed fingerprints kept per note, newest last; older ones fall out (C09-10). A
/// fingerprint names a session block id, so an old one rarely matches again anyway.
const MAX_DISMISSED_PER_NOTE: usize = 256;

/// What the author did with an annotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FeedbackAction {
    /// "Fair point".
    Accept,
    /// Dismissed.
    Dismiss,
    /// Argued back.
    Reply,
    /// Pinned.
    Pin,
}

/// Counts of actions for one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindCounts {
    /// Accepts.
    pub accept: u32,
    /// Dismissals.
    pub dismiss: u32,
    /// Replies.
    pub reply: u32,
    /// Pins.
    pub pin: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct NoteKindState {
    consecutive_dismissals: u32,
    muted_until_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct NoteFeedback {
    kinds: BTreeMap<Kind, NoteKindState>,
    /// Oldest first, no repeats, at most [`MAX_DISMISSED_PER_NOTE`]. Serialised as the same
    /// JSON array the earlier set was, so saved ledgers still load.
    dismissed: Vec<String>,
}

/// Remembers `fp` as the newest dismissal in `list`, dropping the oldest past the cap.
fn remember_dismissal(list: &mut Vec<String>, fp: &str) {
    list.retain(|d| d != fp);
    list.push(fp.to_owned());
    let over = list.len().saturating_sub(MAX_DISMISSED_PER_NOTE);
    list.drain(..over);
}

/// The ledger. Serialisable so the app can persist it.
///
/// ```
/// use delu_ai::{Feedback, FeedbackAction, Kind, NoteId};
/// let mut fb = Feedback::default();
/// let note = NoteId::new("n1");
/// fb.record(&note, Kind::Fallacy, "fp1", FeedbackAction::Dismiss, 0);
/// fb.record(&note, Kind::Fallacy, "fp2", FeedbackAction::Dismiss, 1);
/// assert!(fb.suggest_fewer(Kind::Fallacy));
/// assert!(fb.is_dismissed(&note, "fp1"));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    totals: BTreeMap<Kind, KindCounts>,
    notes: BTreeMap<NoteId, NoteFeedback>,
}

impl Feedback {
    /// Records an action on an annotation of `kind` with the given fingerprint.
    pub fn record(
        &mut self,
        note: &NoteId,
        kind: Kind,
        fingerprint: &str,
        action: FeedbackAction,
        now_ms: u64,
    ) {
        let totals = self.totals.entry(kind).or_default();
        let note_fb = self.notes.entry(note.clone()).or_default();
        let state = note_fb.kinds.entry(kind).or_default();
        match action {
            FeedbackAction::Dismiss => {
                totals.dismiss += 1;
                remember_dismissal(&mut note_fb.dismissed, fingerprint);
                state.consecutive_dismissals += 1;
                if state.consecutive_dismissals >= MUTE_AT {
                    state.muted_until_ms = Some(now_ms.saturating_add(MUTE_DURATION_MS));
                }
            }
            FeedbackAction::Accept => totals.accept += 1,
            FeedbackAction::Reply => totals.reply += 1,
            FeedbackAction::Pin => totals.pin += 1,
        }
        if action != FeedbackAction::Dismiss {
            state.consecutive_dismissals = 0;
        }
    }

    /// Action counts for a kind across all notes.
    pub fn counts(&self, kind: Kind) -> KindCounts {
        self.totals.get(&kind).copied().unwrap_or_default()
    }

    /// True once a kind has been dismissed twice: offer "fewer like this".
    pub fn suggest_fewer(&self, kind: Kind) -> bool {
        self.counts(kind).dismiss >= SUGGEST_FEWER_AT
    }

    /// True while `kind` is muted in `note` (three dismissals in a row, for 7 days).
    pub fn is_muted(&self, note: &NoteId, kind: Kind, now_ms: u64) -> bool {
        self.notes
            .get(note)
            .and_then(|n| n.kinds.get(&kind))
            .and_then(|s| s.muted_until_ms)
            .is_some_and(|until| now_ms < until)
    }

    /// True if an annotation with this fingerprint was dismissed in the note.
    pub fn is_dismissed(&self, note: &NoteId, fingerprint: &str) -> bool {
        self.notes
            .get(note)
            .is_some_and(|n| n.dismissed.iter().any(|d| d == fingerprint))
    }

    /// Moves one note's per-note state (dismissed fingerprints and mute streaks) from `from`
    /// to `to`, for when the note's key changes, such as when it gains a frontmatter id.
    /// Action totals are not kept per note, so they do not change. If `to` already has state,
    /// the two are merged: dismissals are united and each kind keeps the longer streak and the
    /// later mute.
    ///
    /// ```
    /// use delu_ai::{Feedback, FeedbackAction, Kind, NoteId};
    /// let mut fb = Feedback::default();
    /// fb.record(&NoteId::new("Essay.md"), Kind::Fallacy, "fp", FeedbackAction::Dismiss, 0);
    /// fb.rekey_note(&NoteId::new("Essay.md"), &NoteId::new("01ABC"));
    /// assert!(fb.is_dismissed(&NoteId::new("01ABC"), "fp"));
    /// assert!(!fb.is_dismissed(&NoteId::new("Essay.md"), "fp"));
    /// ```
    pub fn rekey_note(&mut self, from: &NoteId, to: &NoteId) {
        if from == to {
            return;
        }
        let Some(moved) = self.notes.remove(from) else {
            return;
        };
        let target = self.notes.entry(to.clone()).or_default();
        for fp in &moved.dismissed {
            remember_dismissal(&mut target.dismissed, fp);
        }
        for (kind, state) in moved.kinds {
            let slot = target.kinds.entry(kind).or_default();
            slot.consecutive_dismissals = slot
                .consecutive_dismissals
                .max(state.consecutive_dismissals);
            slot.muted_until_ms = slot.muted_until_ms.max(state.muted_until_ms);
        }
    }

    /// Drops the per-note state of every note `keep` rejects, such as notes that no longer
    /// exist, before the ledger is saved. Action totals stay.
    ///
    /// ```
    /// use delu_ai::{Feedback, FeedbackAction, Kind, NoteId};
    /// let mut fb = Feedback::default();
    /// fb.record(&NoteId::new("gone.md"), Kind::Fallacy, "fp", FeedbackAction::Dismiss, 0);
    /// fb.retain_notes(|n| n.as_str() != "gone.md");
    /// assert!(!fb.is_dismissed(&NoteId::new("gone.md"), "fp"));
    /// assert_eq!(fb.counts(Kind::Fallacy).dismiss, 1);
    /// ```
    pub fn retain_notes(&mut self, mut keep: impl FnMut(&NoteId) -> bool) {
        self.notes.retain(|n, _| keep(n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n() -> NoteId {
        NoteId::new("n")
    }

    #[test]
    fn two_dismissals_suggest_fewer() {
        let mut fb = Feedback::default();
        fb.record(&n(), Kind::Question, "a", FeedbackAction::Dismiss, 0);
        assert!(!fb.suggest_fewer(Kind::Question));
        fb.record(
            &NoteId::new("other"),
            Kind::Question,
            "b",
            FeedbackAction::Dismiss,
            0,
        );
        assert!(fb.suggest_fewer(Kind::Question));
        assert!(!fb.suggest_fewer(Kind::Fallacy));
    }

    #[test]
    fn three_consecutive_mute_for_seven_days() {
        let mut fb = Feedback::default();
        for i in 0..3 {
            assert!(!fb.is_muted(&n(), Kind::Fallacy, 100));
            fb.record(
                &n(),
                Kind::Fallacy,
                &format!("f{i}"),
                FeedbackAction::Dismiss,
                100,
            );
        }
        assert!(fb.is_muted(&n(), Kind::Fallacy, 100 + MUTE_DURATION_MS - 1));
        assert!(!fb.is_muted(&n(), Kind::Fallacy, 100 + MUTE_DURATION_MS));
        assert!(!fb.is_muted(&NoteId::new("other"), Kind::Fallacy, 100));
        assert!(!fb.is_muted(&n(), Kind::Question, 100));
    }

    #[test]
    fn accept_breaks_the_streak() {
        let mut fb = Feedback::default();
        fb.record(&n(), Kind::Fallacy, "a", FeedbackAction::Dismiss, 0);
        fb.record(&n(), Kind::Fallacy, "b", FeedbackAction::Dismiss, 0);
        fb.record(&n(), Kind::Fallacy, "c", FeedbackAction::Pin, 0);
        fb.record(&n(), Kind::Fallacy, "d", FeedbackAction::Dismiss, 0);
        assert!(!fb.is_muted(&n(), Kind::Fallacy, 1));
        let c = fb.counts(Kind::Fallacy);
        assert_eq!((c.dismiss, c.pin, c.accept, c.reply), (3, 1, 0, 0));
    }

    #[test]
    fn rekey_moves_dismissals_and_mutes_and_keeps_totals() {
        let mut fb = Feedback::default();
        let old = NoteId::new("old.md");
        let new = NoteId::new("01ID");
        for i in 0..3 {
            fb.record(
                &old,
                Kind::Question,
                &format!("f{i}"),
                FeedbackAction::Dismiss,
                100,
            );
        }
        fb.rekey_note(&old, &new);
        assert!(fb.is_dismissed(&new, "f0"));
        assert!(fb.is_muted(&new, Kind::Question, 200));
        assert!(!fb.is_dismissed(&old, "f0"));
        assert!(!fb.is_muted(&old, Kind::Question, 200));
        assert_eq!(fb.counts(Kind::Question).dismiss, 3);
    }

    #[test]
    fn rekey_merges_into_existing_state_and_ignores_missing_or_same_keys() {
        let mut fb = Feedback::default();
        let a = NoteId::new("a");
        let b = NoteId::new("b");
        fb.record(&a, Kind::Fallacy, "fa", FeedbackAction::Dismiss, 0);
        fb.record(&b, Kind::Fallacy, "fb", FeedbackAction::Dismiss, 0);
        fb.record(&b, Kind::Fallacy, "fb2", FeedbackAction::Dismiss, 0);
        fb.rekey_note(&a, &b);
        assert!(fb.is_dismissed(&b, "fa") && fb.is_dismissed(&b, "fb"));
        // The longer streak carried over: one more dismissal mutes the kind.
        fb.record(&b, Kind::Fallacy, "fb3", FeedbackAction::Dismiss, 500);
        assert!(fb.is_muted(&b, Kind::Fallacy, 501));
        let before = fb.clone();
        fb.rekey_note(&NoteId::new("nowhere"), &b);
        fb.rekey_note(&b, &b);
        assert_eq!(fb, before);
    }

    /// C09-10: a note keeps only its newest dismissals; a repeat moves to the newest place.
    #[test]
    fn dismissals_per_note_are_capped_oldest_first() {
        let mut fb = Feedback::default();
        fb.record(&n(), Kind::Question, "keep", FeedbackAction::Dismiss, 0);
        for i in 0..MAX_DISMISSED_PER_NOTE {
            if i == MAX_DISMISSED_PER_NOTE / 2 {
                fb.record(&n(), Kind::Question, "keep", FeedbackAction::Dismiss, 0);
            }
            fb.record(
                &n(),
                Kind::Question,
                &format!("f{i}"),
                FeedbackAction::Dismiss,
                0,
            );
        }
        assert!(!fb.is_dismissed(&n(), "f0"), "the oldest fell out");
        assert!(fb.is_dismissed(&n(), "keep"), "a repeat was refreshed");
        let last = format!("f{}", MAX_DISMISSED_PER_NOTE - 1);
        assert!(fb.is_dismissed(&n(), &last));
        assert_eq!(fb.notes[&n()].dismissed.len(), MAX_DISMISSED_PER_NOTE);
    }

    #[test]
    fn dismissed_fingerprints_and_serde() {
        let mut fb = Feedback::default();
        fb.record(&n(), Kind::Question, "fp", FeedbackAction::Dismiss, 0);
        fb.record(&n(), Kind::Question, "ok", FeedbackAction::Reply, 0);
        assert!(fb.is_dismissed(&n(), "fp"));
        assert!(!fb.is_dismissed(&n(), "ok"));
        assert!(!fb.is_dismissed(&NoteId::new("x"), "fp"));
        let j = serde_json::to_string(&fb).unwrap();
        assert_eq!(serde_json::from_str::<Feedback>(&j).unwrap(), fb);
    }
}
