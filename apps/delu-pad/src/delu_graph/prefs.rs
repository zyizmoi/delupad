//! What the "Connections and graph" section of Settings saves (docs/spec/specs/idea-visualisation.md 6.17).
//!
//! Pure data, shared with the web build. Saved with the other preferences.

use delu_graph::BuildConfig;
use serde::{Deserialize, Serialize};

/// Fewest and most similar notes shown per note.
pub const SIMILAR_RANGE: (u8, u8) = (3, 10);
/// Fewest and most relation checks per hour.
pub const CHECKS_RANGE: (u8, u8) = (1, 12);

/// The settings of the idea graph. Everything that costs power or tokens is off or cheap by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphPrefs {
    /// Show the connections count in the top bar.
    pub show_count: bool,
    /// Find similar notes (needs the local embedding model).
    pub similar: bool,
    /// Same-question detection (needs the local embedding model).
    pub same_question: bool,
    /// Notes in these folders are left out of similar and same question; they stay on the graph with links only.
    pub ignore_folders: Vec<String>,
    /// Similar notes shown per note, 3 to 10.
    pub per_note: u8,
    /// Lay the graph out on battery (off: only when the person presses Tidy, capped at 3 s).
    pub layout_on_battery: bool,
    /// "Find relations with your model": Delu proposes relations between notes. Stored
    /// beside [`Self::ai_relations_decided`]: see [`Self::ai_relations_on`].
    pub ai_relations: bool,
    /// The person chose the relations switch at least once. Builds before
    /// this marker wrote `ai_relations: false` on every save whether or not
    /// anyone chose, so a stored `false` with no marker cannot be told from
    /// never chosen; the marker (absent in old files) is what separates a
    /// real choice from that automatic `false`.
    pub ai_relations_decided: bool,
    /// Relation checks per hour, 1 to 12. Their own cap; the dollars count toward the one daily cap.
    pub checks_per_hour: u8,
    /// The first-open card of the Graph was dismissed; it is not shown again.
    pub onboarded: bool,
    /// The first lines of a note under its label at close zoom (graph-zoom slice 1). On by
    /// default; old saved prefs without the key take this default (`#[serde(default)]` on
    /// the struct fills missing fields from `Default`).
    pub excerpts: bool,
    /// Idea discs inside expanded notes in the Graph (graph-idea-nodes slice 6). On by
    /// default; off draws today's graph exactly. Old saved prefs without the key take
    /// this default (`#[serde(default)]` on the struct).
    pub idea_nodes: bool,
}

impl Default for GraphPrefs {
    fn default() -> Self {
        Self {
            show_count: true,
            similar: true,
            same_question: true,
            ignore_folders: vec!["Journal".to_owned()],
            per_note: 5,
            layout_on_battery: false,
            ai_relations: false,
            ai_relations_decided: false,
            checks_per_hour: delu_graph::DEFAULT_HOURLY_CAP as u8,
            onboarded: false,
            idea_nodes: true,
            excerpts: true,
        }
    }
}

impl GraphPrefs {
    /// Whether relation checks are on. A chosen off stays off; never
    /// chosen is on: with a provider connected and the consent sheet
    /// answered yes, every AI feature is on (owner, 16 Dec 2026). Files
    /// from before the decided marker carry no marker and a stored
    /// `false` written without asking, so they read as never chosen.
    #[must_use]
    pub fn ai_relations_on(&self) -> bool {
        !self.ai_relations_decided || self.ai_relations
    }

    /// Records the person's choice on the relations switch.
    pub fn set_ai_relations(&mut self, on: bool) {
        self.ai_relations = on;
        self.ai_relations_decided = true;
    }

    /// Whether relation checks may run yet: the choice above, and, while
    /// it is still unchosen, the library's earlier-comparison traces have
    /// been read (review H2). Until they are read, the first automatic
    /// comparison holds rather than guessing from the flag alone.
    #[must_use]
    pub fn ai_relations_may_run(&self, traces_checked: bool) -> bool {
        self.ai_relations_on() && (self.ai_relations_decided || traces_checked)
    }

    /// Similar notes per note, within its range.
    #[must_use]
    pub fn per_note(&self) -> usize {
        usize::from(self.per_note.clamp(SIMILAR_RANGE.0, SIMILAR_RANGE.1))
    }

    /// Relation checks per hour, within its range.
    #[must_use]
    pub fn hourly_cap(&self) -> u32 {
        u32::from(self.checks_per_hour.clamp(CHECKS_RANGE.0, CHECKS_RANGE.1))
    }

    /// Moves "similar notes per note" by `steps`, kept in range.
    pub fn step_per_note(&mut self, steps: i32) {
        let v = i32::from(self.per_note() as u8) + steps;
        self.per_note =
            u8::try_from(v.clamp(i32::from(SIMILAR_RANGE.0), i32::from(SIMILAR_RANGE.1)))
                .unwrap_or(5);
    }

    /// Moves "relation checks per hour" by `steps`, kept in range.
    pub fn step_checks(&mut self, steps: i32) {
        let v = i32::from(self.hourly_cap() as u8) + steps;
        self.checks_per_hour =
            u8::try_from(v.clamp(i32::from(CHECKS_RANGE.0), i32::from(CHECKS_RANGE.1)))
                .unwrap_or(6);
    }

    /// The build settings these preferences ask for.
    #[must_use]
    pub fn build_config(&self) -> BuildConfig {
        let mut cfg = BuildConfig::default();
        cfg.similar.per_note_cap = self.per_note();
        cfg.similar.ignore_folders.clone_from(&self.ignore_folders);
        cfg.question.ignore_folders.clone_from(&self.ignore_folders);
        cfg
    }

    /// True if `path` is in a folder left out of similar and same question.
    #[must_use]
    pub fn ignores(&self, path: &str) -> bool {
        self.ignore_folders.iter().any(|f| {
            let f = f.trim_matches('/');
            !f.is_empty() && (path == f || path.strip_prefix(f).is_some_and(|r| r.starts_with('/')))
        })
    }

    /// Everything that changes what a build produces. When this differs a rebuild is due; a change
    /// to anything else (the count in the top bar, the check cap) needs none.
    #[must_use]
    pub fn build_key(&self) -> (bool, bool, Vec<String>, usize) {
        (
            self.similar,
            self.same_question,
            self.ignore_folders.clone(),
            self.per_note(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_the_spec() {
        let p = GraphPrefs::default();
        assert!(p.show_count && p.similar && p.same_question && p.excerpts);
        assert_eq!(p.ignore_folders, ["Journal"]);
        assert_eq!((p.per_note(), p.hourly_cap()), (5, 6));
        assert!(
            !p.layout_on_battery,
            "battery layout is off until asked for"
        );
        assert!(
            p.ai_relations_on(),
            "relations are on by default (never chosen)"
        );
    }

    /// The relations switch is tri-state in effect: never chosen is on, a
    /// chosen off stays off (and survives a save), a chosen on stays on.
    /// A file from before the decided marker (no key, or the automatic
    /// `false` old builds wrote on every save) reads as never chosen.
    #[test]
    fn ai_relations_choice_is_tri_state() {
        // Never chosen: fresh defaults and a file without the keys.
        assert!(GraphPrefs::default().ai_relations_on());
        let fresh: GraphPrefs = serde_json::from_str("{}").unwrap();
        assert!(fresh.ai_relations_on(), "no keys in the file: never chosen");
        // An old file: explicit false, no marker (written without asking).
        let old: GraphPrefs = serde_json::from_str(r#"{"ai_relations":false}"#).unwrap();
        assert!(old.ai_relations_on(), "an old file reads as never chosen");
        // An old opt-in stays on.
        let old_on: GraphPrefs = serde_json::from_str(r#"{"ai_relations":true}"#).unwrap();
        assert!(old_on.ai_relations_on());
        // Chosen off stays off, through a save round-trip.
        let mut off = GraphPrefs::default();
        off.set_ai_relations(false);
        assert!(!off.ai_relations_on());
        let saved = serde_json::to_string(&off).unwrap();
        let back: GraphPrefs = serde_json::from_str(&saved).unwrap();
        assert!(
            !back.ai_relations_on(),
            "chosen off survives the save: {saved}"
        );
        // Chosen on stays on.
        let mut on = GraphPrefs::default();
        on.set_ai_relations(false);
        on.set_ai_relations(true);
        assert!(on.ai_relations_on());
    }

    /// The hold-until-read gate (review H2): an unchosen choice may not
    /// run until the traces were read; a recorded choice needs no read.
    #[test]
    fn relations_hold_until_the_traces_are_read() {
        let mut p = GraphPrefs::default();
        assert!(!p.ai_relations_may_run(false), "unchosen: held until read");
        assert!(p.ai_relations_may_run(true), "unchosen + read: on");
        p.set_ai_relations(false);
        assert!(!p.ai_relations_may_run(true), "chosen off: never");
        p.set_ai_relations(true);
        assert!(p.ai_relations_may_run(false), "chosen on: no read needed");
    }

    #[test]
    fn steps_stay_in_range_and_old_files_load() {
        let mut p = GraphPrefs::default();
        p.step_per_note(-9);
        p.step_checks(99);
        assert_eq!((p.per_note(), p.hourly_cap()), (3, 12));
        let q: GraphPrefs = serde_json::from_str(r#"{"ai_relations":true,"future":1}"#).unwrap();
        assert!(q.ai_relations && q.similar);
    }

    #[test]
    fn the_journal_folder_is_ignored_by_default_and_flows_into_the_build() {
        let p = GraphPrefs::default();
        assert!(
            p.ignores("Journal/2026-03-14.md")
                && !p.ignores("Journals/x.md")
                && !p.ignores("Essays/a.md")
        );
        let cfg = p.build_config();
        assert_eq!(cfg.similar.ignore_folders, ["Journal"]);
        assert_eq!(cfg.question.ignore_folders, ["Journal"]);
    }
}
