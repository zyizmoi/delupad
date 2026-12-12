//! The web build: git sync is not available in the browser (git hosts send no CORS headers, and a
//! page cannot watch a folder). Settings says so; nothing else shows. Earlier-note search is:
//! the pinned model downloads on opt-in into the browser's private storage (OPFS) and runs
//! on this device, as on desktop (slice E).

use std::cell::Cell;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px,
};

use super::{EmbedPhase, embed};
use crate::app::Workspace;
use crate::delu_theme::{Token, color};
/// The demo libraries of the quick builds carry a hashing stand-in instead of a
/// model (Cargo feature dev-seed), as they did before slice E.
fn demo_hashing() -> bool {
    #[cfg(feature = "dev-seed")]
    {
        matches!(
            crate::web::library_name().as_str(),
            "delu-graph" | "delu-demo"
        )
    }
    #[cfg(not(feature = "dev-seed"))]
    {
        false
    }
}

thread_local! {
    /// Invalidates a model load still in flight when the switch goes off.
    static WEB_MODEL_GEN: Cell<u64> = const { Cell::new(0) };
}

/// Reads the pinned model from the browser's private storage, fetching and checking
/// each file on opt-in only. This is the web spelling of `embed::ensure_in`'s loop
/// (the shared core the native build runs): the browser's storage answers
/// asynchronously, so the loop cannot be the synchronous one; the pins, the checks
/// and the errors are the same.
async fn load_web_model(
    progress: &embed::DownloadProgress,
) -> Result<Arc<delu_embed::StaticModel>, String> {
    let total_all: u64 = embed::MODEL_FILES.iter().map(|f| f.bytes).sum();
    let mut done: u64 = 0;
    let mut weights = None;
    let mut vocab = None;
    for f in embed::MODEL_FILES {
        let kept = crate::web::storage::read_model_file(f.name)
            .await
            .map_err(|e| e.to_string())?;
        // A file stored after its check carries a marker naming its pin: a later visit trusts
        // it by size instead of hashing 30 MB on the page's only thread before every search.
        // Only checked bytes are ever stored, and the marker is cleared before a file is
        // replaced, so a torn write is never marked.
        let marker = format!("{}.verified", f.name);
        let pin = format!("{} {}", f.sha256, f.bytes);
        let marked = crate::web::storage::read_model_file(&marker)
            .await
            .ok()
            .flatten()
            .is_some_and(|m| m == pin.as_bytes());
        let kept_ok = match &kept {
            Some(b) if marked => b.len() as u64 == f.bytes,
            Some(b) => {
                progress.set_verifying(true);
                let ok = embed::verified(&f, b);
                progress.set_verifying(false);
                if ok {
                    let _ = crate::web::storage::write_model_file(&marker, pin.as_bytes()).await;
                }
                ok
            }
            None => false,
        };
        let bytes = match kept {
            Some(b) if kept_ok => {
                done = done.saturating_add(f.bytes);
                progress.report(done, Some(total_all));
                b
            }
            _ => {
                let fetched = crate::web::storage::fetch_model_file(
                    f.url, f.bytes, progress, done, total_all,
                )
                .await
                .map_err(|e| format!("Could not download the model: {e}"))?;
                progress.set_verifying(true);
                let ok = embed::verified(&f, &fetched);
                progress.set_verifying(false);
                if !ok {
                    return Err(format!(
                        "The downloaded {} did not match the expected file, so it was thrown away.",
                        f.name
                    ));
                }
                let _ = crate::web::storage::write_model_file(&marker, b"").await;
                crate::web::storage::write_model_file(f.name, &fetched)
                    .await
                    .map_err(|e| e.to_string())?;
                let _ = crate::web::storage::write_model_file(&marker, pin.as_bytes()).await;
                done = done.saturating_add(f.bytes);
                progress.report(done, Some(total_all));
                fetched
            }
        };
        if f.name == "vocab.txt" {
            vocab = Some(bytes);
        } else {
            weights = Some(bytes);
        }
    }
    let (Some(weights), Some(vocab)) = (weights, vocab) else {
        return Err("the model files are incomplete".to_owned());
    };
    let vocab = String::from_utf8(vocab).map_err(|_| "vocab.txt is not UTF-8".to_owned())?;
    delu_embed::StaticModel::from_parts(&weights, &vocab)
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

impl Workspace {
    pub(crate) fn sync_start(_cx: &mut Context<Self>) {}
    pub(crate) fn sync_catch_up_on_focus(&mut self, _now_ms: u64, _cx: &mut Context<Self>) {}
    pub(crate) fn sync_on_quit(&mut self) {}
    pub(crate) fn sync_top_bar(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    /// Delu Sync dialogs are native-only for now (the web slice is later);
    /// the debug-api QA preview below draws its own instead.
    pub(crate) fn dsync_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.dsync_qa_overlay(window, cx)
    }
    pub(crate) fn dsync_sheet_is_open(&self, _cx: &App) -> bool {
        #[cfg(feature = "debug-api")]
        {
            super::qa_preview::is_open()
        }
        #[cfg(not(feature = "debug-api"))]
        {
            false
        }
    }
    /// The QA preview overlay (debug-api builds only; see `QA_PREVIEW`).
    #[cfg(feature = "debug-api")]
    pub(crate) fn dsync_qa_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        super::qa_preview::overlay(self, window, cx)
    }
    #[cfg(not(feature = "debug-api"))]
    pub(crate) fn dsync_qa_overlay(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
    /// `__delu.dsyncOpen(name)`: shows one native Delu Sync screen in the web
    /// build for pixel checks (quick builds only, never release).
    #[cfg(feature = "debug-api")]
    pub(crate) fn dsync_qa_open(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        super::qa_preview::open(self, name, cx)
    }
    pub(crate) fn sync_review_merge(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.show_toast("Review is not available in the web build yet.", cx);
    }
    pub(crate) fn sync_review_first_item(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.show_toast("Review is not available in the web build yet.", cx);
    }
    /// The reader bridge stays word-based in the browser (its index syncs all at
    /// once, with no slicing); the graph gets the model through
    /// `graph_push_embedder`, as on desktop.
    pub(crate) fn sync_embed_attach(&mut self) {}
    /// The embedding model for the graph, once meaning search is on and the model
    /// is ready: the dev-seed demo's hashing stand-in on the demo libraries, the
    /// OPFS-loaded model elsewhere.
    pub(crate) fn graph_embedder(&self) -> Option<std::sync::Arc<dyn delu_embed::Embedder>> {
        if demo_hashing() {
            return Some(std::sync::Arc::new(delu_embed::HashingEmbedder::new(64)));
        }
        let ready =
            crate::delu_sync::prefs::get().meaning_search && self.sync.embed == EmbedPhase::Ready;
        if !ready {
            return None;
        }
        self.sync
            .web_embedder
            .clone()
            .map(|e| e as std::sync::Arc<dyn delu_embed::Embedder>)
    }

    /// Turns earlier-note search on or off. On: loads the pinned model from OPFS
    /// (fetching it first on the very first turn-on), then hands it to the graph.
    /// Off: drops the embedder — the model's memory with it, 0 MB while off, as on
    /// desktop — and silences any live state.
    pub(crate) fn sync_set_meaning_search(&mut self, on: bool, cx: &mut Context<Self>) {
        if !on {
            self.gx_live_clear();
            WEB_MODEL_GEN.with(|g| g.set(g.get() + 1));
            self.sync.embed = EmbedPhase::Off;
            self.sync.web_embedder = None;
            self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
            self.sync.embed_received = 0;
            self.sync.embed_total = None;
            self.sync.embed_verifying = false;
        }
        let _ = crate::delu_sync::prefs::update(|p| p.meaning_search = on);
        if on && matches!(self.sync.embed, EmbedPhase::Failed(_)) {
            self.sync.embed = EmbedPhase::Off;
        }
        if on {
            self.web_embed_kick(cx);
        }
        self.graph_push_embedder(cx);
        cx.notify();
    }

    /// Starts the OPFS model load when the saved preference is on and nothing is
    /// loading or loaded (a library opening after a reload). Native ticks the same
    /// states from `sync_poke`; the web has no such tick, so a library opening is
    /// the moment (see `graph_open`).
    pub(crate) fn web_embed_kick(&mut self, cx: &mut Context<Self>) {
        if demo_hashing()
            || !crate::delu_sync::prefs::get().meaning_search
            || self.sync.embed != EmbedPhase::Off
        {
            return;
        }
        self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
        let generation = self.sync.embed_gen;
        self.sync.embed = EmbedPhase::Downloading;
        self.sync.embed_received = 0;
        self.sync.embed_total = None;
        self.sync.embed_verifying = false;
        let ticket = WEB_MODEL_GEN.with(|g| g.get());
        let progress = embed::DownloadProgress::new();
        // The ticker, as native: copy the newest report into the sync state
        // while this download runs, repainting only on a percent change.
        let tick_progress = progress.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let (received, total, verifying) = tick_progress.snapshot();
                let cont = this.update(cx, |w, cx| {
                    if w.sync.embed_gen != generation || w.sync.embed != EmbedPhase::Downloading {
                        return false;
                    }
                    let old_pct = embed::percent_of(w.sync.embed_received, w.sync.embed_total);
                    let old_verifying = w.sync.embed_verifying;
                    w.sync.embed_received = received;
                    w.sync.embed_total = total;
                    w.sync.embed_verifying = verifying;
                    if embed::percent_of(received, total) != old_pct || verifying != old_verifying {
                        cx.notify();
                    }
                    true
                });
                if !matches!(cont, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let loaded = load_web_model(&progress).await;
            let _ = this.update(cx, |w, cx| {
                if WEB_MODEL_GEN.with(|g| g.get()) != ticket
                    || !crate::delu_sync::prefs::get().meaning_search
                {
                    return;
                }
                match loaded {
                    Ok(model) => {
                        w.sync.web_embedder =
                            Some(Arc::new(delu_embed::LazyEmbedder::new(move || {
                                Ok(model.clone() as Arc<dyn delu_embed::Embedder>)
                            })));
                        w.sync.embed = EmbedPhase::Ready;
                        w.graph_push_embedder(cx);
                    }
                    Err(e) => {
                        w.sync.embed_verifying = false;
                        let text = embed::failed_copy(&e);
                        w.sync.embed = EmbedPhase::Failed(e);
                        w.show_toast_kind(crate::ui::ToastKind::Error, &text, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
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
            // Delu Sync in the browser is spec slice 6 (later): the same group desktop
            // shows, in its coming-soon state. Nothing is uploaded from this tab.
            crate::settings::group(
                "group-delu-sync",
                Some("Delu Sync"),
                vec![crate::settings::row_named(
                    "Delu Sync",
                    Some(
                        "Coming to the browser soon. On the desktop app and the phone, notes are encrypted on this device first and the encrypted copy is kept on our hosted server (or one of your own). Nothing is uploaded from this tab."
                            .into(),
                    ),
                    div()
                        .text_size(px(12.5))
                        .text_color(color(Token::Ink3))
                        .child("Coming soon"),
                    "sync-row-title",
                )
                .into_any_element()],
            )
            .into_any_element(),
        ]
    }

    /// The "Earlier-note search" row of Settings > Delu, in its web state: the same
    /// switch and model states as desktop; only where the model lives differs (the
    /// browser's private storage instead of the app cache).
    pub(crate) fn sync_search_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::delu_mobile::touch_targets();
        let on = crate::delu_sync::prefs::get().meaning_search;
        let retry = matches!(self.sync.embed, EmbedPhase::Failed(_));
        let status = if !on {
            "Downloads a 30 MB model from huggingface.co once, then runs on this device. Nothing is sent anywhere.".to_owned()
        } else {
            match &self.sync.embed {
                EmbedPhase::Ready => "Ready. Search runs on this device.".to_owned(),
                EmbedPhase::Failed(e) => embed::failed_copy(e),
                EmbedPhase::Verifying => "Checking the model on this device\u{2026}".to_owned(),
                EmbedPhase::Loading => "Loading the model on this device\u{2026}".to_owned(),
                EmbedPhase::Downloading => {
                    match embed::percent_of(self.sync.embed_received, self.sync.embed_total) {
                        Some(p) if self.sync.embed_verifying => {
                            format!("Checking the model on this device\u{2026} {p}%")
                        }
                        Some(p) => format!("Downloading from huggingface.co\u{2026} {p}%"),
                        None => "Downloading from huggingface.co\u{2026}".to_owned(),
                    }
                }
                EmbedPhase::Off => "Downloading from huggingface.co\u{2026}".to_owned(),
            }
        };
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
                    .child(div().ml_auto().flex_none().child(
                        crate::settings::switch("search-meaning", on).on_click(
                            cx.listener(move |w, _, _, cx| w.sync_set_meaning_search(!on, cx)),
                        ),
                    )),
            )
            .child(
                div()
                    .whitespace_normal()
                    .text_size(px(12.))
                    .text_color(color(Token::Ink3))
                    .child(status),
            )
            .when(retry, |d| {
                d.child(
                    crate::settings::button("search-retry", "Try again")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx))),
                )
            })
            .into_any_element()
    }
}
