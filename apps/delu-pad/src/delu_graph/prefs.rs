//! What the idea graph saves (docs/spec/specs/idea-visualisation.md 6.17; where each control
//! is now: docs/spec/specs/ai-connections.md §10.2).
//!
//! Pure data, shared with the web build. Saved with the other preferences.

use delu_graph::BuildConfig;
use serde::{Deserialize, Serialize};

/// Similar notes shown per note in a new library. No control any more (ai-connections
/// §10.2); a number a person chose keeps working as chosen.
pub const PER_NOTE: u8 = 5;
/// Pairs compared per hour in a new library, kept the same way.
pub const CHECKS_PER_HOUR: u8 = 6;
/// The most the old controls could save.
const PER_NOTE_MAX: u8 = 10;
const CHECKS_MAX: u8 = 12;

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
    /// Folders Delu skips: no automatic read, no similar topic or same question, no pair check and
    /// no quote from their notes in another note's check. They stay on the graph with links only.
    pub ignore_folders: Vec<String>,
    /// Similar notes shown per note. No control any more: see [`PER_NOTE`].
    /// A saved number stands.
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
    /// Pairs compared per hour. No control any more: see [`CHECKS_PER_HOUR`]. The dollars
    /// count toward the one daily cap.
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
            per_note: PER_NOTE,
            layout_on_battery: false,
            ai_relations: false,
            ai_relations_decided: false,
            checks_per_hour: CHECKS_PER_HOUR,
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

    /// Similar notes per note: what is saved, within what could be chosen.
    #[must_use]
    pub fn per_note(&self) -> usize {
        usize::from(self.per_note.clamp(1, PER_NOTE_MAX))
    }

    /// Pairs compared per hour, the same way.
    #[must_use]
    pub fn hourly_cap(&self) -> u32 {
        u32::from(self.checks_per_hour.clamp(1, CHECKS_MAX))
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

    /// True if `path` is in a folder Delu skips.
    #[must_use]
    pub fn ignores(&self, path: &str) -> bool {
        in_folders(&self.ignore_folders, path)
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

/// True if `path` is one of `folders` or inside one.
pub(crate) fn in_folders(folders: &[String], path: &str) -> bool {
    folders.iter().any(|f| {
        let f = f.trim_matches('/');
        !f.is_empty() && (path == f || path.strip_prefix(f).is_some_and(|r| r.starts_with('/')))
    })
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
    fn chosen_numbers_keep_working_and_old_files_load() {
        let more: GraphPrefs =
            serde_json::from_str(r#"{"per_note":8,"checks_per_hour":12}"#).unwrap();
        assert_eq!((more.per_note(), more.hourly_cap()), (8, 12));
        assert_eq!(more.build_config().similar.per_note_cap, 8);
        let fewer: GraphPrefs =
            serde_json::from_str(r#"{"per_note":3,"checks_per_hour":1}"#).unwrap();
        assert_eq!((fewer.per_note(), fewer.hourly_cap()), (3, 1));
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
