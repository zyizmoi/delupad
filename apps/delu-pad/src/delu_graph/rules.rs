//! Which links exist under the person's switches. The panel, the Graph, the counts and the
//! pair checks all read the installed graph, so it is cut to these rules where it is installed
//! (`GraphCore`), not at each reader. Nothing is deleted from the library: what a switch
//! hides comes back with the next build.

use delu_graph::{Edge, EdgeType, GraphData, NodeId, NoteKey, Origin, Status};

use super::prefs::{GraphPrefs, in_folders};

/// The switches that decide similar links, as they stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkRules {
    /// Find similar notes and its Similar topic switch.
    topic: bool,
    /// Find similar notes and its Same question switch.
    question: bool,
    /// Folders Delu skips.
    left_out: Vec<String>,
    /// The agree row: whether what Delu found is shown.
    finds: bool,
}

impl Default for LinkRules {
    fn default() -> Self {
        Self {
            topic: true,
            question: true,
            left_out: Vec::new(),
            finds: true,
        }
    }
}

impl LinkRules {
    /// What `prefs` and the saved Find similar notes switch allow now.
    pub(crate) fn of(prefs: &GraphPrefs) -> Self {
        let row = crate::delu_sync::prefs::get().meaning_search;
        let mut all = crate::settings::prefs();
        all.graph = prefs.clone();
        Self {
            finds: crate::delu_ai_rows::agree_on(&all),
            topic: row && prefs.similar,
            question: row && prefs.same_question,
            left_out: prefs.ignore_folders.clone(),
        }
    }

    /// Whether similar topic links exist.
    pub(crate) fn topic(&self) -> bool {
        self.topic
    }

    /// Whether same question links exist.
    pub(crate) fn question(&self) -> bool {
        self.question
    }

    /// Whether Find similar notes is on: either single switch under it.
    pub(crate) fn similar(&self) -> bool {
        self.topic || self.question
    }

    /// Whether what Delu found is shown.
    pub(crate) fn finds(&self) -> bool {
        self.finds
    }

    /// The folders Delu skips.
    pub(crate) fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// Whether `path` is in a folder Delu skips.
    pub(crate) fn leaves_out(&self, path: &str) -> bool {
        in_folders(&self.left_out, path)
    }

    /// Whether the passages of these two notes may be compared by AI.
    pub(crate) fn may_compare(&self, a: &NoteKey, b: &NoteKey) -> bool {
        self.similar() && !self.leaves_out(a.as_str()) && !self.leaves_out(b.as_str())
    }

    /// Whether these rules take `e` out of the graph. Only what Delu made can go: a likeness
    /// it computed, or a find nobody has answered. What the person wrote, confirmed or marked
    /// as not related stays, and so do the margin's tensions.
    pub(crate) fn hides(&self, data: &GraphData, e: &Edge) -> bool {
        let on = match (e.status, e.origin, e.ty) {
            (Status::Proposed, _, _) => self.similar(),
            (Status::Live, Origin::Computed, EdgeType::SimilarTo) => self.topic,
            (Status::Live, Origin::Computed, EdgeType::SameQuestion) => self.question,
            _ => return false,
        };
        let out = |id: NodeId| {
            data.note(id)
                .or_else(|| data.idea(id).and_then(|i| data.note(i.note)))
                .is_some_and(|n| self.leaves_out(n.key.as_str()))
        };
        !on || out(e.from) || out(e.to)
    }
}
