//! The web build: git sync is not available in the browser (git hosts send no CORS headers, and a
//! page cannot watch a folder). Settings says so; nothing else shows. Earlier-note search is:
//! the pinned model downloads on opt-in into the browser's private storage (OPFS) and runs
//! on this device, as on desktop (slice E).

use std::cell::Cell;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder, px,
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
/// and the errors are the same. With `allow_fetch` false (the start-of-session
/// probe, items 15/38) a missing or unverified file is an error, never a fetch:
/// the probe loads what a previous visit downloaded and asks for nothing.
async fn load_web_model(
    progress: &embed::DownloadProgress,
    allow_fetch: bool,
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
            _ if !allow_fetch => {
                return Err("not downloaded".to_owned());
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
    /// Web start (slice 6): the shared Delu Sync UI state, the creation-secret
    /// mirror seeded from the wrapped store, and the page lifecycle listeners
    /// the spec names — hidden flushes, visible/focus/online catch up. No
    /// timer runs at rest: the workspace is woken by the events themselves
    /// (and by the storage saver's change tick, via `web::vfs_changed`).
    pub(crate) fn sync_start(cx: &mut Context<Self>) {
        super::ui::ensure_ui(cx);
        super::web::note_workspace(cx.weak_entity(), cx.to_async());
        crate::web::storage::note_workspace(cx.weak_entity(), cx.to_async());
        // Seed the "creation secret saved" mirror from the wrapped store, so
        // the gated check after a reload reads the same answer as desktop's
        // keychain cache.
        cx.spawn(async move |this, cx| {
            let seeded = this.update(cx, |w, cx| {
                let secrets = w.dsync_secrets_arc(cx);
                let origin = crate::delu_sync::prefs::get().delu_server_origin();
                let known = super::dsync::host_of(&origin)
                    .is_some_and(|host| w.sync.native.delu_creation_saved.contains(&host));
                (secrets, origin, known)
            });
            let Ok((secrets, origin, known)) = seeded else {
                return;
            };
            if known {
                return;
            }
            if let Some(secret) = super::dsync::creation_secret_for(secrets.as_ref(), &origin).await
                && !secret.is_empty()
                && let Some(host) = super::dsync::host_of(&origin)
            {
                let _ = this.update(cx, |w, _cx| {
                    w.sync.native.delu_creation_saved.insert(host);
                });
            }
        })
        .detach();
        super::web::install_lifecycle(cx.weak_entity(), cx.to_async());
    }

    /// Focus/visible/online catch-up: one round when edits are pending, or at
    /// most one per five minutes (the native focus window), never a poll.
    pub(crate) fn sync_catch_up_on_focus(&mut self, now_ms: u64, cx: &mut Context<Self>) {
        // M3: Delu Sync rounds run only in the leader tab.
        if !crate::web::storage::is_leader() {
            return;
        }
        if self.sync.native.delu_running || self.dsync_effective_root().is_none() {
            return;
        }
        thread_local! {
            static LAST_FOCUS_ROUND: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
        }
        let pending = self.sync.native.delu_debounce.pending();
        let due = LAST_FOCUS_ROUND.with(|c| now_ms as i64 - c.get() >= 300_000);
        if pending || due {
            LAST_FOCUS_ROUND.with(|c| c.set(now_ms as i64));
            self.sync.native.delu_debounce.committed();
            self.dsync_run(cx);
        }
    }

    /// A library change reached the debounced round: mark the edit and arm
    /// the one wake-up at the debounce deadline (the native timer loop's
    /// shape, without its loop).
    pub(crate) fn web_dsync_edited(&mut self, cx: &mut Context<Self>) {
        // M3: a follower tab neither marks edits nor arms rounds.
        if !crate::web::storage::is_leader() {
            return;
        }
        if self.dsync_effective_root().is_none() {
            return;
        }
        // Edits arriving while a round runs (including the round's own
        // writes) are held and marked when it ends, so a pull does not
        // schedule a second no-op round (L1).
        if !self
            .sync
            .native
            .delu_edit_gate
            .on_edit(self.sync.native.delu_running)
        {
            return;
        }
        let now_ms = crate::time::now_ms();
        self.sync.native.delu_debounce.edited(now_ms);
        self.web_arm_debounce(cx);
    }

    /// Arms the one wake-up at the debounce deadline (also after a round,
    /// for its failure retry and any edit held during it). One timer is
    /// live at a time: a burst of edits only moves the deadline, and the
    /// live timer re-arms once when it fires early (M2). No timer runs
    /// while nothing is pending.
    pub(crate) fn web_arm_debounce(&mut self, cx: &mut Context<Self>) {
        if self.sync.native.delu_edit_gate.on_round_end() {
            let now_ms = crate::time::now_ms();
            self.sync.native.delu_debounce.edited(now_ms);
        }
        if !self.sync.native.delu_debounce.pending() {
            return;
        }
        thread_local! {
            /// Unix ms at which the live timer fires (0 = none live).
            static ARMED_UNTIL: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
        }
        let now_ms = crate::time::now_ms();
        let wait = self
            .sync
            .native
            .delu_debounce
            .wait_ms(now_ms)
            .unwrap_or(120_000);
        let now_i64 = i64::try_from(now_ms).unwrap_or(i64::MAX);
        let deadline = now_i64 + i64::try_from(wait).unwrap_or(i64::MAX);
        let armed_until = ARMED_UNTIL.with(|a| a.get());
        if !super::dsync::debounce_arm_needed(armed_until, now_i64, deadline) {
            return;
        }
        ARMED_UNTIL.with(|a| a.set(deadline));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait))
                .await;
            ARMED_UNTIL.with(|a| a.set(0));
            let _ = this.update(cx, |w, cx| {
                let now = crate::time::now_ms();
                if w.sync.native.delu_running {
                    return;
                }
                if w.sync.native.delu_debounce.due(now) {
                    w.sync.native.delu_debounce.committed();
                    w.dsync_run(cx);
                } else if w.sync.native.delu_debounce.pending() {
                    // Edits moved the deadline past this timer: arm once
                    // for the remaining wait.
                    w.web_arm_debounce(cx);
                }
            });
        })
        .detach();
    }

    /// First library open of the run: kick the round the native watcher
    /// would start (called beside `web_embed_kick` at library open).
    pub(crate) fn web_dsync_kick(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.dsync_effective_root() else {
            return;
        };
        if self.sync.native.delu_started_for.as_ref() == Some(&root) {
            return;
        }
        self.sync.native.delu_started_for = Some(root);
        self.dsync_run(cx);
    }

    pub(crate) fn sync_poke(&mut self) {}

    /// Same as native: a clean editor takes the synced text, an unsaved one
    /// saves first (`refresh_external` is shared app code).
    pub(crate) fn sync_refresh_open(&mut self, cx: &mut Context<Self>) {
        self.refresh_external(None, cx);
    }

    /// The web spelling of the native library scan (`scan.rs` over `std::fs`):
    /// the same items (conflict copies beside their original, notes carrying
    /// conflict callouts) found by walking the in-memory tree the OPFS saver
    /// journals. Runs on round completion only, like native.
    pub(crate) fn sync_rescan(&mut self, _cx: &mut Context<Self>) {
        let Some(root) = self.sync_library_root() else {
            return;
        };
        const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;
        let mut items: Vec<super::model::Item> = Vec::new();
        let mut pending = vec![(root.clone(), String::new())];
        while let Some((dir, rel)) = pending.pop() {
            let Ok(entries) = delu_doc::vfs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let child = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                };
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    pending.push((entry.path(), child));
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let abs = entry.path();
                if let Some(copy) = delu_sync::detect_conflict_copy(&child) {
                    let original = root.join(&copy.original);
                    if delu_doc::vfs::metadata(&original).is_ok() {
                        let len = delu_doc::vfs::metadata(&original).map_or(0, |m| m.len());
                        let is_text = delu_doc::vfs::read(&original).map_or(true, |bytes| {
                            let head = &bytes[..bytes.len().min(MAX_NOTE_BYTES)];
                            match std::str::from_utf8(head) {
                                Ok(_) => true,
                                Err(e) => len as usize > MAX_NOTE_BYTES && e.error_len().is_none(),
                            }
                        });
                        items.push(super::model::Item {
                            path: copy.original,
                            kind: if is_text {
                                super::model::ItemKind::Copy { copy: child }
                            } else {
                                super::model::ItemKind::NotUtf8 { copy: child }
                            },
                        });
                    }
                    continue;
                }
                if child.ends_with(".md")
                    && delu_doc::vfs::metadata(&abs).map_or(0, |m| m.len()) <= MAX_NOTE_BYTES as u64
                    && delu_doc::vfs::read_to_string(&abs)
                        .is_ok_and(|t| !delu_sync::find_conflicts(&t).is_empty())
                {
                    items.push(super::model::Item {
                        path: child,
                        kind: super::model::ItemKind::Callouts,
                    });
                }
            }
        }
        items.sort_by(|a, b| a.path.cmp(&b.path));
        items.dedup();
        if self.sync.items != items {
            self.sync.items = items;
        }
    }
    pub(crate) fn sync_on_quit(&mut self, _cx: &mut Context<Self>) -> bool {
        true
    }
    /// `__delu.dsyncOpen(name)`: shows one Delu Sync screen in the web build
    /// for pixel checks (quick builds only, never release), through the same
    /// shared sheets the desktop draws.
    #[cfg(feature = "debug-api")]
    pub(crate) fn dsync_qa_open(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let which = match name {
            "consent" => 0,
            "recovery" => 1,
            "gated" => 2,
            "add" => 3,
            "approve" => 4,
            "join" => 5,
            "join-waiting" => 7,
            "join-done" => 8,
            "recover" => 9,
            "recover-working" => 10,
            "recover-done" => 11,
            "remove" => 12,
            "delete" => 13,
            "on-advanced" => 16,
            "on" => 17,
            "off" => 16,
            _ => return false,
        };
        self.dsync_show_for_test(cx, which);
        true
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
        self.sync.embed_armed = on;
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
    /// The start-of-session probe (items 15/38): the saved switch is on but
    /// nobody tapped Download this session, so load the model a previous
    /// visit left in OPFS if it is still there — the web file does persist
    /// (see `load_web_model`'s marker) — and fetch nothing. Absent: back
    /// to Off, and the Download button arms the fetching kick.
    pub(crate) fn web_embed_kick_cached(&mut self, cx: &mut Context<Self>) {
        if demo_hashing()
            || self.sync.embed_armed
            || self.sync.embed_probed
            || !crate::delu_sync::prefs::get().meaning_search
            || self.sync.embed != EmbedPhase::Off
        {
            return;
        }
        self.sync.embed_probed = true;
        self.web_embed_load(cx, false);
    }

    pub(crate) fn web_embed_kick(&mut self, cx: &mut Context<Self>) {
        if demo_hashing() {
            // The demo stand-in counts as ready once armed: phase Ready
            // keeps the status line honest (no "tap Download" over an
            // armed switch with no button).
            if self.sync.embed_armed && self.sync.embed == EmbedPhase::Off {
                self.sync.embed = EmbedPhase::Ready;
                self.graph_push_embedder(cx);
                cx.notify();
            }
            return;
        }
        if !self.sync.embed_armed
            || !crate::delu_sync::prefs::get().meaning_search
            || self.sync.embed != EmbedPhase::Off
        {
            return;
        }
        self.web_embed_load(cx, true);
    }

    /// One OPFS model load: fetching when `allow_fetch`, storage only when
    /// not. The progress ticker and the landing are shared.
    fn web_embed_load(&mut self, cx: &mut Context<Self>, allow_fetch: bool) {
        self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
        let generation = self.sync.embed_gen;
        self.sync.embed = EmbedPhase::Downloading;
        self.sync.embed_received = 0;
        self.sync.embed_total = None;
        self.sync.embed_verifying = false;
        let ticket = WEB_MODEL_GEN.with(|g| g.get());
        let progress = embed::DownloadProgress::new();
        if !allow_fetch {
            // The probe checks what is stored; it does not download.
            progress.set_verifying(true);
            self.sync.embed_verifying = true;
        }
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
            let loaded = load_web_model(&progress, allow_fetch).await;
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
                    Err(e) if e == "not downloaded" => {
                        // The probe found nothing stored: not a failure,
                        // just back to Off for the Download button.
                        w.sync.embed_verifying = false;
                        w.sync.embed = EmbedPhase::Off;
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

    /// The sync sections of Settings, in their web state: git sync stays
    /// desktop-only (no CORS, no folder watching in a page); Delu Sync is the
    /// shared group, over this build's OPFS and wrapped-secret adapters.
    pub(crate) fn sync_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        super::ui::ensure_ui(cx);
        // A reload that lands on Settings never opens a document, so the
        // library-open kick may not have fired: try it here too (guarded
        // inside by the started-for root, so renders do not re-run it).
        if self.sync.native.delu_started_for.is_none() && self.dsync_effective_root().is_some() {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |w, cx| w.web_dsync_kick(cx));
            })
            .detach();
        }
        let row = crate::settings::row_named(
            "Sync with a remote",
            Some(
                "Git hosts do not let web pages talk to them, and a page cannot watch a folder. No folder is sent from this tab."
                    .into(),
            ),
            div()
                .text_size(px(12.5))
                .text_color(color(Token::Ink3))
                .child("Desktop app only"),
            "sync-row-title",
        )
        .into_any_element();
        if super::gate::sync_off() {
            let delu_row = super::ui::coming_soon_row("Delu Sync", super::ui::DELU_SYNC_OFF_DESC);
            return vec![
                crate::settings::group("group-sync", Some("Sync"), vec![row, delu_row])
                    .into_any_element(),
            ];
        }
        vec![
            crate::settings::group("group-sync", Some("Sync"), vec![row]).into_any_element(),
            self.dsync_group(cx),
        ]
    }

    /// The "Earlier-note search" row of Settings > Delu, in its web state: the same
    /// switch and model states as desktop; only where the model lives differs (the
    /// browser's private storage instead of the app cache).
    pub(crate) fn sync_search_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::delu_mobile::touch_targets();
        let on = crate::delu_sync::prefs::get().meaning_search;
        let armed = self.sync.embed_armed;
        // The switch shows the truth, not just the saved wish: off until the
        // person turns it on (the saved default is only a wish), on while the
        // model loads or is ready.
        let shown_on = on && (armed || !matches!(self.sync.embed, EmbedPhase::Off));
        let status: Option<(String, bool)> = match &self.sync.embed {
            EmbedPhase::Failed(e) => Some((embed::failed_copy(e), true)),
            EmbedPhase::Verifying => Some((
                "Checking the model on this device\u{2026}".to_owned(),
                false,
            )),
            EmbedPhase::Loading => {
                Some(("Loading the model on this device\u{2026}".to_owned(), false))
            }
            EmbedPhase::Downloading => Some((
                match embed::percent_of(self.sync.embed_received, self.sync.embed_total) {
                    Some(p) if self.sync.embed_verifying => {
                        format!("Checking the model on this device\u{2026} {p}%")
                    }
                    Some(p) => format!("Downloading from huggingface.co\u{2026} {p}%"),
                    None => "Downloading from huggingface.co\u{2026}".to_owned(),
                },
                false,
            )),
            EmbedPhase::Ready => None,
            EmbedPhase::Off => Some(("One 30 MB download.".to_owned(), false)),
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
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .when(t, |d| d.flex_col())
                            .when(!t, |d| d.items_baseline())
                            .child("Earlier-note search")
                            .child(
                                div()
                                    .when(!t, |d| d.ml(px(8.)))
                                    .whitespace_normal()
                                    .text_size(px(if t { 12.5 } else { 12. }))
                                    .text_color(color(Token::Ink3))
                                    .child("Finds contradictions in your library."),
                            ),
                    )
                    .child(div().ml_auto().flex_none().child(
                        crate::settings::switch("search-meaning", shown_on).on_click(cx.listener(
                            move |w, _, _, cx| {
                                let arm_only = on
                                    && matches!(w.sync.embed, EmbedPhase::Off)
                                    && !w.sync.embed_armed;
                                w.sync_set_meaning_search(!on || arm_only, cx)
                            },
                        )),
                    )),
            )
            .children(status.clone().map(|(text, _)| {
                div()
                    .whitespace_normal()
                    .text_size(px(12.))
                    .text_color(color(Token::Ink3))
                    .child(text)
            }))
            .when(matches!(self.sync.embed, EmbedPhase::Failed(_)), |d| {
                d.child(
                    crate::settings::button("search-retry", "Try again")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx))),
                )
            })
            .into_any_element()
    }
}
