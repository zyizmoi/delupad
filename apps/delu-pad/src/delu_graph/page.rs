//! The "Connections and graph" page of Settings (design/mockup-ideas.html, settings-connections), the
//! minimal form: every switch and number the runtime reads, and the two actions. The UI agent
//! restyles it against the mockup (legend, relation keys, folder chips).

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::app::Workspace;
use crate::settings::{button, desc, group, prefs, row, switch};

impl Workspace {
    /// The page's rows, from the saved preferences and the model's status.
    pub(crate) fn graph_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs().graph;
        let capability = crate::delu_sync::capability::meaning_search(self);
        let desktop_only = capability == crate::delu_sync::capability::MeaningSearch::DesktopOnly;
        let needs_download =
            capability == crate::delu_sync::capability::MeaningSearch::NeedsDownload;
        let inert = desktop_only || needs_download;
        let reason = if desktop_only {
            "Desktop app only; the browser build does not download the model."
        } else if needs_download {
            "Turn on earlier-note search first."
        } else {
            "Needs earlier-note search on"
        };
        let st = self.graph.read(cx).status();
        let (calls, cost) = self.graph.read(cx).library_estimate();
        let counter = |id: &'static str,
                       n: String,
                       minus: fn(&mut crate::settings::Preferences),
                       plus: fn(&mut crate::settings::Preferences),
                       cx: &mut Context<Self>| {
            let less = button(format!("{id}-minus"), "\u{2212}");
            let more = button(format!("{id}-plus"), "+");
            let less = if inert {
                less
            } else {
                less.on_click(cx.listener(move |w, _, _, cx| w.set_pref(minus, cx)))
            };
            let more = if inert {
                more
            } else {
                more.on_click(cx.listener(move |w, _, _, cx| w.set_pref(plus, cx)))
            };
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(less)
                .child(div().min_w(px(20.)).flex().justify_center().child(n))
                .child(more)
        };
        // Nothing to say, nothing shown: no "0 areas", no "Held: off".
        let areas = if st.areas > 0 {
            format!(" \u{b7} {} areas", st.areas)
        } else {
            String::new()
        };
        let status = format!(
            "{}{areas} \u{b7} {} proposed{}",
            crate::plural::counted(st.notes, "note"),
            st.proposed,
            if st.stale {
                " \u{b7} an update is waiting"
            } else {
                ""
            }
        );
        let held = if st.held.is_empty() {
            "Ready".to_owned()
        } else {
            match st.held {
                "off" => "Automatic checks are off".to_owned(),
                h => format!("Held: {h}"),
            }
        };
        let estimate = if calls == 0 {
            "No checks to run (it never starts on its own)".to_owned()
        } else {
            format!("About {calls} checks, up to {cost} (never starts on its own)")
        };
        let col = div().w_full().flex().flex_col().gap(px(crate::settings::SECTION_GAP))
            .child(group("group-graph-status", None, vec![
                row("The graph", Some(status.into()), div()).into_any_element(),
            ]))
            .child(group("group-graph-editor", Some("In the editor"), vec![
                row("Show connections count in the top bar", desc("\u{201c}12 connections \u{b7} 1 tension\u{201d}, after Delu\u{2019}s status"),
                    switch("graph-count", p.show_count).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.show_count = !p.graph.show_count, cx)))).into_any_element(),
            ]))
            .child(group("group-graph-looks", Some("What Delu looks for"), vec![
                row("Find similar notes", Some(format!("Uses the earlier-note search model. {reason}").into()),
                    if desktop_only {
                        div().debug_selector(|| "graph-similar-desktop-only".into())
                            .child(switch("graph-similar", false)).into_any_element()
                    } else {
                        switch("graph-similar", p.similar && !inert)
                            .on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.similar = !p.graph.similar, cx)))
                            .into_any_element()
                    }).into_any_element(),
                row("Same-question detection", Some(format!("Uses the earlier-note search model. Sentences ending in a question mark, compared by meaning. {reason}").into()),
                    if inert {
                        switch("graph-question", false).into_any_element()
                    } else {
                        switch("graph-question", p.same_question)
                            .on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.same_question = !p.graph.same_question, cx)))
                            .into_any_element()
                    }).into_any_element(),
                row("How many similar notes per note", Some(format!("3 to 10. {reason}").into()),
                    counter("graph-per-note", p.per_note().to_string(), |p| p.graph.step_per_note(-1), |p| p.graph.step_per_note(1), cx)).into_any_element(),
                row("Folders left out of similar and same question", Some(format!("Notes stay on the graph, with links only. {reason}").into()),
                    div().text_size(px(12.5)).child(p.ignore_folders.iter().map(|f| format!("{f}/")).collect::<Vec<_>>().join(", "))).into_any_element(),
            ]))
            .child(group("group-graph-model", Some("Relations from your model"), vec![
                row("Find relations with your model", desc("A separate opt-in from Delu. Sends two short passages per pair, never the library"),
                    switch("graph-ai", p.ai_relations).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.ai_relations = !p.graph.ai_relations, cx)))).into_any_element(),
                row("Checks per hour", desc("Their own cap. The dollars count toward Delu's daily limit"),
                    counter("graph-checks", p.hourly_cap().to_string(), |p| p.graph.step_checks(-1), |p| p.graph.step_checks(1), cx)).into_any_element(),
                row("Check the whole library once", Some(estimate.into()),
                    button("graph-pass", "Check").on_click(cx.listener(|w, _, _, cx| {
                        let asked_by = cx.entity_id();
                        w.graph.update(cx, |g, cx| g.start_library_pass(asked_by, cx))
                    }))).into_any_element(),
                row("Status", Some(format!("{held} \u{b7} {}/{} checks this hour", st.checks_used, st.checks_cap).into()), div()).into_any_element(),
                row("Confirming writes to the note", desc("One frontmatter key per relation you confirm, never Delu's words"),
                    div().text_size(px(12.5)).child("always on")).into_any_element(),
            ]))
            .child(group("group-graph-graph", Some("The graph"), vec![
                row("Lay out the graph on battery", desc("Off: new notes appear beside their neighbours until you press Tidy"),
                    switch("graph-battery", p.layout_on_battery).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.layout_on_battery = !p.graph.layout_on_battery, cx)))).into_any_element(),
                row("First lines when zoomed in", desc("The first two lines of a note under its label, close up. Read on this device only"),
                    switch("graph-excerpts", p.excerpts).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.graph.excerpts = !p.graph.excerpts, cx)))).into_any_element(),
                row("Rebuild the graph", desc("Deletes the cache and rebuilds it. Your decisions in .delu/ are kept"),
                    button("graph-rebuild", "Rebuild").on_click(cx.listener(|w, _, _, cx| w.graph.update(cx, |g, cx| g.rebuild(cx))))).into_any_element(),
            ]))
            .child(div().px(px(4.)).text_size(px(12.)).child("Links, tags, sources, areas, layout and paths are worked out on this device with no network. Tensions and proposed relations come from Delu, with your model. A relation you confirm is the only thing added to a .md file: one frontmatter key, never Delu's words."));
        col.into_any_element()
    }
}
