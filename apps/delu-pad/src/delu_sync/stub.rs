//! The web build: sync is not available in the browser (git hosts send no CORS headers, and a
//! page cannot watch a folder). Settings says so; nothing else shows.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px,
};

use crate::app::Workspace;
use crate::delu_theme::{Token, color};

impl Workspace {
    pub(crate) fn sync_start(_cx: &mut Context<Self>) {}
    pub(crate) fn sync_catch_up_on_focus(&mut self, _now_ms: u64, _cx: &mut Context<Self>) {}
    pub(crate) fn sync_on_quit(&mut self) {}
    pub(crate) fn sync_top_bar(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    pub(crate) fn sync_banner(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    pub(crate) fn sync_merge_dialog(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    pub(crate) fn sync_embed_attach(&mut self) {}
    /// No embedding model in the browser: the graph is links, tags and sources there.
    pub(crate) fn graph_embedder(&self) -> Option<std::sync::Arc<dyn delu_embed::Embedder>> {
        // the idea graph and demo libraries of the quick builds have a hashing embedder (Cargo feature dev-seed)
        #[cfg(feature = "dev-seed")]
        if matches!(
            crate::web::library_name().as_str(),
            "delu-graph" | "delu-demo"
        ) {
            return Some(std::sync::Arc::new(delu_embed::HashingEmbedder::new(64)));
        }
        None
    }

    /// The browser build has no model to download (slice E lifts this), so this
    /// only saves the preference, exactly as native does minus the download:
    /// turning on pushes the build's embedder (the dev-seed hashing stand-in on
    /// the demo libraries, none elsewhere) into the graph model; turning off
    /// silences any live state.
    pub(crate) fn sync_set_meaning_search(&mut self, on: bool, cx: &mut Context<Self>) {
        if !on {
            self.gx_live_clear();
        }
        let _ = crate::delu_sync::prefs::update(|p| p.meaning_search = on);
        if on {
            self.graph_push_embedder(cx);
        }
        cx.notify();
    }

    /// The sync and search sections of Settings, in their web state.
    pub(crate) fn sync_groups(&self, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row = |title: &'static str, text: &'static str| {
            crate::settings::row_named(
                title,
                Some(text.into()),
                div()
                    .text_size(px(12.5))
                    .text_color(color(Token::Ink3))
                    .child("Desktop app only"),
                "sync-row-title",
            )
            .into_any_element()
        };
        vec![
            crate::settings::group("group-sync", Some("Sync"), vec![row(
                "Sync with a remote",
                "Git hosts do not let web pages talk to them, and a page cannot watch a folder. No folder is sent from this tab. A library in the browser is synced by the folder you opened it from.",
            )
            .into_any_element()])
            .into_any_element(),
        ]
    }

    /// The "Earlier-note search" row of Settings > Delu, in its web state.
    pub(crate) fn sync_search_row(&self, _cx: &mut Context<Self>) -> AnyElement {
        let t = crate::delu_mobile::touch_targets();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(t, |d| d.border_t_1().border_color(color(Token::Rule)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(if t { 48. } else { 30. }))
                    .text_size(px(if t { 15. } else { 13. }))
                    .child(
                        div()
                            .flex()
                            .when(t, |d| d.flex_col())
                            .when(!t, |d| d.items_baseline())
                            .child("Earlier-note search")
                            .child(
                                div()
                                    .when(!t, |d| d.ml(px(8.)))
                                    .text_size(px(if t { 12.5 } else { 12. }))
                                    .text_color(color(Token::Ink3))
                                    .child("finds contradictions in your library"),
                            ),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex_none()
                            .text_size(px(12.5))
                            .text_color(color(Token::Ink3))
                            .child("Desktop app only"),
                    ),
            )
            .child(
                div()
                    .whitespace_normal()
                    .text_size(px(12.))
                    .text_color(color(Token::Ink3))
                    .child("The browser build does not download the model."),
            )
            .into_any_element()
    }
}
