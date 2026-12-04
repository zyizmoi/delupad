//! The web build: sync is not available in the browser (git hosts send no CORS headers, and a
//! page cannot watch a folder). Settings says so; nothing else shows.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};

use crate::app::Workspace;
use crate::delu_theme::{Token, color};

impl Workspace {
    pub(crate) fn sync_start(_cx: &mut Context<Self>) {}
    pub(crate) fn sync_on_quit(&mut self) {}
    pub(crate) fn sync_top_bar(&self, _cx: &mut Context<Self>) -> Option<AnyElement> { None }
    pub(crate) fn sync_banner(&self, _cx: &mut Context<Self>) -> Option<AnyElement> { None }
    pub(crate) fn sync_merge_dialog(&self, _cx: &mut Context<Self>) -> Option<AnyElement> { None }
    pub(crate) fn sync_embed_attach(&mut self) {}
    /// No embedding model in the browser: the graph is links, tags and sources there.
    pub(crate) fn graph_embedder(&self) -> Option<std::sync::Arc<dyn delu_embed::Embedder>> { None }

    /// The sync and search sections of Settings, in their web state.
    pub(crate) fn sync_groups(&self, _cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row = |title: &'static str, text: &'static str| {
            div().w_full().child(crate::design::Item::new(title).description(Some(gpui::SharedString::from(text))).child(
                div().text_size(px(12.5)).text_color(color(Token::Ink3)).child("Not available in the browser"),
            ))
        };
        vec![
            crate::settings::group("group-sync", Some("Sync"), vec![row(
                "Sync with a remote",
                "Git hosts do not let web pages talk to them, and a page cannot watch a folder. A vault in the browser is synced by the folder you opened it from.",
            )
            .into_any_element()])
            .into_any_element(),
            crate::settings::group("group-search", Some("Earlier-note search"), vec![row(
                "Search by meaning",
                "Needs a model that is downloaded to your computer. The desktop app does this; the browser finds earlier notes by keywords.",
            )
            .into_any_element()])
            .into_any_element(),
        ]
    }
}
