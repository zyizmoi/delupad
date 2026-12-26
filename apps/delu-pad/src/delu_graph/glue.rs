//! The workspace's side of the graph: what feeds the model (the open library, saves, the watcher, power,
//! the embedder and the reader's provider) and the actions the UI calls. No UI here.

use gpui::{App, Context};

use super::core::{ActionError, PickUndo};
use super::model::{GraphEvent, LlmHandle};
use super::still;
use crate::app::Workspace;
use delu_graph::EdgeId;

/// Names the local embedding model in the cache; a different model's vectors are never reused.
pub(crate) const EMBED_ID: &str = "static-model-v1";

/// One pick as the window made it, kept for its Undo.
#[derive(Debug)]
pub(crate) struct PickedHere {
    /// The line the message says.
    pub(crate) message: &'static str,
    undo: PickUndo,
    margin: Vec<(String, delu_annot::AnnotationId, delu_annot::State)>,
}

impl Workspace {
    /// A document was opened: make sure the graph is built for its library. Cheap when it is.
    pub(crate) fn graph_open(&mut self, cx: &mut Context<Self>) {
        // With no note open, the library in front: the one named above the sidebar.
        let top = self.working_top();
        let Some(root) = top.as_deref().and_then(|t| self.store.top_path(t)) else {
            return;
        };
        // Peer windows on one library share one model: the graph is built and held once.
        let shared = super::model::shared_for(&root, &self.graph, cx);
        if shared != self.graph {
            self.graph = shared;
            self.graph_sub = None;
        }
        if self.graph_sub.is_none() {
            self.graph_sub = Some(cx.subscribe(&self.graph, |w, _, ev: &GraphEvent, cx| {
                w.graph_event(ev, cx)
            }));
        }
        let (prefs, reader) = (
            crate::settings::prefs().graph,
            crate::settings::prefs().reader,
        );
        let sensed = self.reader_sense();
        // The web build has no sync tick to start a saved-on model load; opening a
        // library is its moment (slice E).
        #[cfg(target_family = "wasm")]
        self.web_embed_kick(cx);
        #[cfg(target_family = "wasm")]
        self.web_dsync_kick(cx);
        // Nothing loads for opening a library. A copy another window loaded is taken, so
        // this window's handle never takes similar notes out of a graph they share.
        self.similar_drop_closed(cx);
        if matches!(self.sync.embed, crate::delu_sync::EmbedPhase::Off)
            && self.similar_facts().wanted
            && let Some(model) = crate::delu_sync::similar_model::ready(cx)
        {
            self.similar_take(model);
        }
        let embedder = self.graph_embedder();
        let spend = self.reader.spend.clone();
        let outside = top
            .as_deref()
            .and_then(|t| self.graph_new_outside(t, &root, cx));
        let (traces, unchosen_off) = self.graph.update(cx, |g, cx| {
            if let Some((stamp, links)) = outside {
                g.set_outside(&root, stamp, links, cx);
            }
            g.set_prefs(prefs, cx);
            g.set_env(sensed, cx);
            g.set_embedder(embedder.map(|e| (e, EMBED_ID.to_owned())), false, cx);
            g.set_battery_on_ask(reader.battery_on_ask, cx);
            g.set_spend(spend, cx);
            g.open_library(root, cx);
            let unchosen_off = !g.prefs().ai_relations_decided && !g.prefs().ai_relations;
            (g.relations_traces_if_needed(), unchosen_off)
        });
        // Review H2: a stored off with no choice marker, beside an earlier
        // yes, is from before the marker existed (every yes now writes it).
        // With results on disk that person switched comparisons off: off,
        // marker written. Without a yes nothing was switched off, whatever a
        // synced library holds. Unreadable: checked stays false and the
        // first automatic comparison holds.
        if traces.is_some() {
            self.graph
                .update(cx, |g, cx| g.mark_relations_traces_checked(cx));
        }
        // A yes given before the choice had a marker, and nothing compared yet: on, written
        // now, so the results that follow are not read as a switch-off either.
        if let Some(traces) = traces
            && unchosen_off
            && reader.consent_once
        {
            self.set_pref(|p| p.graph.set_ai_relations(!traces), cx);
        }
        self.reader_open_library(cx);
    }

    /// A library is in front: once the app is at rest its index is made, whatever is on screen, so that
    /// Connections and the Graph have it when they are opened. Once per library and start.
    pub(crate) fn graph_soon(&mut self, cx: &mut Context<Self>) {
        self.graph_soon = Some(cx.spawn(async move |this, cx| {
            // the window draws first
            cx.background_executor().timer(still::REST).await;
            still::rest(cx, |_| false).await;
            let _ = this.update(cx, |w, cx| w.graph_at_rest(cx));
        }));
    }

    fn graph_at_rest(&mut self, cx: &mut Context<Self>) {
        // still being listed: `loaded` asks again
        if self.store.loading() || self.reader_sense().low_power == Some(true) {
            return;
        }
        let top = self.working_top();
        let Some(root) = top.as_deref().and_then(|t| self.store.top_path(t)) else {
            return;
        };
        if still::first(&root, cx) && self.graph.read(cx).library() != Some(root.as_path()) {
            self.graph_open(cx);
        }
    }

    fn graph_event(&mut self, ev: &GraphEvent, cx: &mut Context<Self>) {
        match ev {
            // The same figure the reader keeps, so one restart restores both.
            GraphEvent::Spend(day, micro, runs) => {
                let (day, micro, runs) = (*day, *micro, *runs);
                self.set_pref(
                    |p| {
                        p.reader.spent_day = day;
                        p.reader.spent_micro = micro;
                        p.reader.spent_runs = runs;
                    },
                    cx,
                );
            }
            GraphEvent::Changed => {
                #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
                if crate::web::library_name() == "delu-graph" && !crate::web::query_flag("noprop") {
                    self.graph.update(cx, |g, cx| g.dev_seed(cx));
                }
                self.gx_changed(cx)
            }
            GraphEvent::NoteWritten(_) => {}
            // The hold is the key state's, raised by the check's own read; the reader's bar and
            // gate catch up with it.
            GraphEvent::KeyUnreachable => self.reader_key_hold_changed(cx),
            GraphEvent::NeedSimilar => self.similar_need(false, cx),
            GraphEvent::Looked(pairs) => self.gx_found(pairs, cx),
            GraphEvent::Consent(asked_by) => {
                if *asked_by == cx.entity_id() {
                    let _ = crate::delu_consent::request_relations(cx);
                }
            }
        }
    }

    /// The reader's contradiction annotations go to the graph, for tensions.
    pub(crate) fn graph_push_annotations(&mut self, cx: &mut Context<Self>) {
        // comments for a note that is not open come only this way
        self.comment_counts_follow(cx);
        let Some(b) = self.reader.bridge.as_ref() else {
            return;
        };
        let (anns, keys) = b.contradictions();
        self.graph
            .update(cx, |g, cx| g.set_annotations(anns, keys, cx));
    }

    /// The reader's provider changed (or was built): relation checks use the same one.
    pub(crate) fn graph_push_llm(&mut self, handle: LlmHandle, cx: &mut Context<Self>) {
        let spend = self.reader.spend.clone();
        let battery = crate::settings::prefs().reader.battery_on_ask;
        self.graph
            .update(cx, |g, cx| g.set_llm(Some(handle), spend, battery, cx));
    }

    /// Focus, power or visibility changed.
    pub(crate) fn graph_push_env(&mut self, cx: &mut Context<Self>) {
        let sensed = self.reader_sense();
        self.graph.update(cx, |g, cx| g.set_env(sensed, cx));
    }

    /// The embedding model appeared or went away. Its vectors are built at once only when
    /// a person asked (a press, or opening Connections or the Graph); on battery they
    /// otherwise wait for the Graph. Going away is always built at once.
    pub(crate) fn graph_push_embedder(&mut self, cx: &mut Context<Self>) {
        let embedder = self.graph_embedder();
        let force = embedder.is_none() || self.sync.embed_armed || self.sync.similar_opened;
        self.graph.update(cx, |g, cx| {
            g.set_embedder(embedder.map(|e| (e, EMBED_ID.to_owned())), force, cx)
        });
    }

    /// Links to and from other main folders, read again from the listing: a changed set builds the
    /// graph again.
    pub(crate) fn graph_push_outside(&mut self, cx: &mut Context<Self>) {
        let Some(top) = self.working_top() else {
            return;
        };
        let Some(root) = self.store.top_path(&top) else {
            return;
        };
        if self.graph.read(cx).library() != Some(root.as_path()) {
            return;
        }
        if let Some((stamp, links)) = self.graph_new_outside(&top, &root, cx) {
            self.graph
                .update(cx, |g, cx| g.set_outside(&root, stamp, links, cx));
        }
    }

    /// The links between `top` and the other main folders, when they may differ from what the graph
    /// of `root` was last given.
    fn graph_new_outside(
        &self,
        top: &str,
        root: &std::path::Path,
        cx: &App,
    ) -> Option<(u64, Vec<delu_graph::OutsideLink>)> {
        let stamp = self.graph_outside_stamp(top);
        (!self.graph.read(cx).has_outside(root, stamp)).then(|| (stamp, self.graph_outside(top)))
    }

    /// The open note was saved to disk.
    pub(crate) fn graph_saved(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.reader.path.clone() {
            self.graph.update(cx, |g, cx| g.note_saved(p, cx));
        }
        self.graph_push_outside(cx);
    }

    /// A rename or a move of notes landed: the graph checks which notes there are.
    pub(crate) fn graph_paths_changed(&mut self, cx: &mut Context<Self>) {
        self.graph.update(cx, |g, cx| g.paths_changed(cx));
        self.graph_push_outside(cx);
    }

    /// The watcher saw these notes change (paths relative to the library).
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the desktop file watcher reports changed notes to the graph"
        )
    )]
    pub(crate) fn graph_changed(
        &mut self,
        changed: Vec<String>,
        removed: Vec<String>,
        rescan: bool,
        cx: &mut Context<Self>,
    ) {
        self.graph
            .update(cx, |g, cx| g.notes_changed(changed, removed, rescan, cx));
        self.graph_push_outside(cx);
    }

    /// The Markdown notes of the window's list as (id, path), taken before a tree write lands.
    pub(crate) fn graph_paths(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter(|e| e.meta.folder.is_none() && e.meta.rel.to_lowercase().ends_with(".md"))
            .map(|e| (e.id.clone(), e.meta.rel.clone()))
            .collect()
    }

    /// A rename or move landed (QA 34): the notes whose path changed since `was` are told to the graph
    /// at once (its notes, the side panel's selected path), with no reload.
    pub(crate) fn graph_follow_moves(
        &mut self,
        was: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let now: std::collections::HashMap<&str, &str> = self
            .entries
            .iter()
            .map(|e| (e.id.as_str(), e.meta.rel.as_str()))
            .collect();
        let moved: Vec<(String, String)> = was
            .into_iter()
            .filter_map(|(id, old)| {
                let new = now.get(id.as_str())?;
                (*new != old).then(|| (old, (*new).to_string()))
            })
            .collect();
        if moved.is_empty() {
            return;
        }
        self.gx.follow_paths(&moved);
        self.graph.update(cx, |g, cx| g.paths_moved(moved, cx));
        cx.notify();
    }

    // ---- actions for the UI

    /// The open note goes to disk first, so the write below never lands on older text than the editor holds.
    fn graph_settle(&mut self, cx: &mut Context<Self>) -> Result<(), ActionError> {
        if self.flush(cx) {
            Ok(())
        } else {
            Err(ActionError("Couldn't save the note first.".into()))
        }
    }

    /// One choice of a card's menu (§5.1). The open note is saved first; a margin note about
    /// what the choice takes away goes with it. The answer holds what the one Undo restores.
    pub(crate) fn graph_pick(
        &mut self,
        card: &delu_graph::Card,
        pick: delu_graph::Pick,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Result<PickedHere, ActionError> {
        self.graph_settle(cx)?;
        let done = self.graph.update(cx, |g, cx| g.pick(card, pick, cx))?;
        // this window is on the stack: refresh_external must not read it as a peer
        self.refresh_external(Some(window.window_handle().window_id()), cx);
        let margin = match self.reader.bridge.as_mut() {
            Some(b) if done.ends_find => {
                b.dismiss_between(card.open().as_str(), card.other().as_str())
            }
            _ => Vec::new(),
        };
        if !margin.is_empty() {
            self.reader_refresh(cx);
            self.graph_push_annotations(cx);
        }
        Ok(PickedHere {
            message: done.message,
            undo: done.undo,
            margin,
        })
    }

    /// Puts one choice back: the note's lines, what was logged and the margin note.
    pub(crate) fn graph_undo_pick(
        &mut self,
        picked: &PickedHere,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.graph_settle(cx)?;
        self.graph
            .update(cx, |g, cx| g.undo_pick(&picked.undo, cx))?;
        self.refresh_external(Some(window.window_handle().window_id()), cx);
        if !picked.margin.is_empty()
            && let Some(b) = self.reader.bridge.as_mut()
        {
            b.restore_states(&picked.margin);
            self.reader_refresh(cx);
            self.graph_push_annotations(cx);
        }
        Ok(())
    }

    /// "Not related": nothing is written to any note.
    pub(crate) fn graph_dismiss(
        &mut self,
        edge: &EdgeId,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.graph.update(cx, |g, cx| g.dismiss(edge, cx))
    }

    /// "Not related" for a live passage hit: logs the passage-basis dismissal;
    /// nothing is written to any note.
    pub(crate) fn graph_dismiss_passage(
        &mut self,
        a: &delu_graph::NoteKey,
        b: &delu_graph::NoteKey,
        basis: String,
        cx: &mut Context<Self>,
    ) -> Result<(), ActionError> {
        self.graph
            .update(cx, |g, cx| g.dismiss_passage(a, b, basis, cx))
    }

    /// Quitting: the cache and the small state files are written.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the desktop app flushes the graph cache on quit"
        )
    )]
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(
            dead_code,
            reason = "web-only: the browser flushes the graph cache on page unload"
        )
    )]
    pub(crate) fn graph_on_quit(&mut self, cx: &mut Context<Self>) {
        self.graph.update(cx, |g, _| g.flush_cache());
    }
}
