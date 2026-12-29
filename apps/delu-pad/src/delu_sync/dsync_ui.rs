//! Delu Sync screens (mockup `design/mockup-delu-sync.html` sections 1-8,
//! sync-protocol sections 7.2, 7.6, 7.7): the Settings group under git sync,
//! consent, the recovery-key ceremony, devices with per-row Remove, Add a
//! device (QR + typed code + fingerprint approval), Join, Recover, the
//! removed-device panel, the git-on warning and "Sync isn't open yet".
//!
//! Sheets draw over the window in the one frame of `sheet.rs` (the words and
//! states are the mockup's frame by frame). One code path for desktop and
//! Android; the phone's camera prompt is shown and typed entry always works
//! beside it (no camera plumbing exists in GPUI yet — see the slice report).

use crate::window_frame::RoundWindow as _;
use std::path::PathBuf;
use std::time::Duration;

use delu_sync::engine::FileProgress;
use futures::StreamExt as _;

use super::dsync::platform_random;
use super::not_syncing::{Step, steps};
use delu_crypt::{PairContext, RecoveryKey, VaultId, device_fingerprint};
use delu_sync::client::{Client, ClientConfig, DeviceIdentity, RemovedDevice};
use gpui::*;

use super::dsync::{
    CreationCheck, DeluFailure, EngineCall, Ports, Replaced, RoundError, ServerDevice,
};
use super::invite_ui::Doing;
use super::model::{CardLine, Item, ItemKind, Status};
#[cfg(not(target_family = "wasm"))]
use super::native::shared_secrets;
use super::not_syncing::said;
use super::prefs;
use super::setup_ui::{box_label, pair};
use super::sheet::{SheetContent, WayOut, labelled, sheet_box};
use super::ui::AddEnd;
use super::ui::{DeluSheet, JoinPhase, RecoverPhase, SyncUi, field, row_box};
use crate::app::Workspace;
use crate::delu_egress::ADDRESS_PAUSES;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize};
use crate::input::TextField;
use delu_sync::client::{ClientError, InviteEnd};

pub(super) fn ink(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(delu::color(Token::Ink))
        .child(s.into())
}

pub(super) fn dim(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(17.))
        .text_color(delu::color(Token::Ink3))
        .child(s.into())
}

/// A muted paragraph with bold lead-ins (mockup-epoch-raise `.lede2 b` and
/// `.backupbox b`): each segment is (text, bold); bold takes ink at weight
/// 650, plain stays ink-3. Used only by the epoch prompt, which is rare.
fn rich_dim(segments: &[(&str, bool)], size: f32, line: f32, window: &Window) -> AnyElement {
    let mut base = window.text_style();
    base.font_family = crate::theme::ui_family().into();
    base.font_size = px(size).into();
    base.line_height = px(line).into();
    let mut text = String::new();
    let mut runs = Vec::new();
    for (seg, bold) in segments {
        let mut style = base.clone();
        if *bold {
            style.font_weight = FontWeight(650.);
            style.color = delu::color(Token::Ink);
        } else {
            style.color = delu::color(Token::Ink3);
        }
        runs.push(style.to_run(seg.len()));
        text.push_str(seg);
    }
    div()
        .child(StyledText::new(text).with_runs(runs))
        .into_any_element()
}

fn mono_small(s: impl Into<SharedString>) -> Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(delu::color(Token::Ink3))
        .child(s.into())
}

/// Text shown read-only in a bordered box like the field it stands in for, so
/// the row keeps its shape. The caller gives it its width.
fn text_control(text: &str) -> Div {
    div()
        .h(px(28.))
        .rounded(px(6.))
        .border_1()
        .border_color(delu::color(Token::Rule))
        .px(px(8.))
        .flex()
        .items_center()
        .overflow_hidden()
        .child(
            div()
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(12.5))
                .text_color(delu::color(Token::Ink))
                .child(text.to_owned()),
        )
}

/// A field the settings page shares with a sheet. While the sheet draws it, the
/// page shows its words as text: GPUI takes one focused node a frame, so one
/// field is never drawn twice.
pub(crate) fn page_field(
    id: &'static str,
    shared: &Entity<TextField>,
    width: f32,
    in_sheet: bool,
    cx: &App,
) -> AnyElement {
    if in_sheet {
        row_box(id, width)
            .child(text_control(&shared.read(cx).text).w_full())
            .into_any_element()
    } else {
        field(id, shared, width).into_any_element()
    }
}

/// The server's address in a sheet: the box while no synced copy is bound, then the address as
/// text, so editing it never repoints a live copy (M3).
pub(super) fn sheet_server_box(ui: &SyncUi, id: &'static str) -> AnyElement {
    let p = prefs::get();
    if p.delu_vault_origin.trim().is_empty() {
        sheet_box(id, &ui.delu_server_own)
    } else {
        sheet_fixed_box(&p.delu_server_origin())
    }
}

/// Ties this device to the synced copy it has just made on `origin`, and ends a half-way
/// set-up in the same save. That set-up is handed back to be let go of.
fn bind_copy(
    vault_id: VaultId,
    origin: String,
    root: Option<&std::path::Path>,
) -> Option<prefs::HalfWay> {
    let mut half = None;
    let _ = prefs::update(|q| {
        q.delu_enabled = true;
        q.delu_stop = None;
        q.delu_starting_over.clear();
        q.delu_newer_missing = false;
        q.delu_deleting = false;
        q.delu_delete_at = 0;
        q.delu_delete_by_key = false;
        if let Some(r) = root {
            q.delu_root = r.to_string_lossy().into_owned();
        }
        q.delu_vault_id = vault_id.to_string();
        q.delu_vault_origin = origin;
        q.delu_last_sync_secs = 0;
        half = super::setup_ui::end_half(q);
    });
    half
}

/// Takes away this device's tie to its synced copy.
pub(super) fn unbind(q: &mut prefs::SyncPrefs) {
    q.delu_deleting = false;
    q.delu_delete_at = 0;
    q.delu_delete_by_key = false;
    q.delu_newer_missing = false;
    q.delu_enabled = false;
    q.delu_consent_pending = 0;
    q.delu_starting_over = String::new();
    q.delu_vault_id = String::new();
    q.delu_root = String::new();
    q.delu_vault_origin = String::new();
    q.delu_last_sync_secs = 0;
}

/// A server the sheet is for and the person cannot change.
pub(super) fn sheet_fixed_box(server: &str) -> AnyElement {
    text_control(server)
        .w_full()
        .debug_selector(|| "sync-sheet-box".into())
        .into_any_element()
}

/// An answer about a synced copy counts only while this device is still tied to it: another may
/// have taken its place while the server was asked.
fn still_tied(vault_id: VaultId) -> bool {
    prefs::get().delu_vault_id == vault_id.to_string()
}

/// "The folder X will sync", with what that takes in set apart.
fn folder_will_sync(name: &str) -> Div {
    let words =
        format!("The folder \u{201c}{name}\u{201d} will sync, including the notes already in it.");
    let from = words.find(", including").map_or(words.len(), |at| at + 2);
    let bold = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let end = words.len();
    ink("").child(StyledText::new(words).with_highlights([(from..end, bold)]))
}

/// Whether Delu Sync is on for `root` (before pause rules).
pub(super) fn enabled_for_root(p: &prefs::SyncPrefs, root: &std::path::Path) -> bool {
    p.delu_enabled && !p.delu_deleting && p.delu_root == root.to_string_lossy()
}

pub(super) fn git_on_for(p: &prefs::SyncPrefs, root: &std::path::Path) -> bool {
    !super::gate::git_off() && p.enabled && !p.root.is_empty() && p.root == root.to_string_lossy()
}

/// What "Start over" found before anything was changed.
enum StartOver {
    /// The new synced copy was already made, before a quit: only this device has to use it.
    Made(VaultId),
    /// Ready for the new recovery key. `true`: the server has the old copy, not being deleted.
    Ready(Box<delu_sync::client::PreparedVault>, bool),
    /// Another device deleted the old copy first.
    Overtaken,
    /// The server would not make a new copy. `true`: the old one is being deleted.
    Refused(bool),
}

/// Start over, on a server that will not make the new copy with what this
/// device has for it: said under the password box in the sheet.
fn refused_start_over(typed: bool, old_deleting: bool) -> String {
    let asks = if typed {
        super::setup_ui::WRONG_PASSWORD.to_owned()
    } else {
        format!("{} asks for a setup password.", prefs::get().delu_host())
    };
    if old_deleting {
        asks
    } else {
        format!("{asks} The synced copy is as it was.")
    }
}

/// The join sheet's line when another device got there first.
/// How long an invite is good for, as the server keeps it.
const INVITE_MS: u64 = 10 * 60 * 1000;

const OVERTAKEN: &str =
    "Another device already made a new copy. Join it with an invite from that device.";

/// Outcome of turning on while a vault deletion is in grace (H1).
enum AfterDelete {
    Resumed,
    Fresh,
    Failed(DeluFailure),
}

/// The day the delete this device knows of purges the copy.
pub(super) fn delete_day(p: &prefs::SyncPrefs) -> String {
    let at = if p.delu_delete_at > 0 {
        p.delu_delete_at
    } else {
        grace_from_now()
    };
    super::model::day_of(at, crate::time::local_offset())
}

/// When a copy deleted now is purged, Unix milliseconds.
pub(super) fn grace_from_now() -> i64 {
    i64::try_from(crate::time::now_ms())
        .unwrap_or(i64::MAX)
        .saturating_add(super::model::GRACE_MS)
}

/// The way back that deletes nothing: the sheet that chooses who stays.
fn use_key_button(cx: &Context<Workspace>) -> AnyElement {
    crate::settings::button("delu-use-key", "Use recovery key\u{2026}")
        .debug_name("delu-use-key")
        .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_open(cx)))
        .into_any_element()
}

/// A new synced copy from these notes, the old one deleted with the recovery
/// key: for when that key was saved on a device that must be shut out.
fn key_start_over_button(cx: &Context<Workspace>) -> AnyElement {
    crate::settings::button("delu-key-start-over", "Make a new copy\u{2026}")
        .debug_name("delu-key-start-over")
        .on_click(cx.listener(|w, _, _, cx| w.dsync_key_start_over_open(cx)))
        .into_any_element()
}

/// When a round last started, or input last asked for one, in any window.
#[derive(Clone, Copy)]
struct LastLook(crate::clock::Instant);
impl gpui::Global for LastLook {}

/// How old the last look is before the person's input asks again.
const LOOK_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

impl Workspace {
    /// The library Delu Sync effectively runs for now: on for it, not paused,
    /// and not still undecided at the git-on warning. `None` while off here.
    pub(crate) fn dsync_effective_root(&self) -> Option<PathBuf> {
        if super::gate::dsync_off() {
            return None;
        }
        let root = self.sync_library_root()?;
        let p = prefs::get();
        if !enabled_for_root(&p, &root) || p.delu_paused || self.sync.native.delu_stopped {
            return None;
        }
        // Between the old synced copy and the new one there is nothing to sync with.
        if !p.delu_starting_over.is_empty() {
            return None;
        }
        if git_on_for(&p, &root) && !p.delu_keep_both {
            return None;
        }
        if p.delu_vault_id.trim().is_empty() {
            return None;
        }
        Some(root)
    }

    /// Another sync tool may also write this library (the Settings warning
    /// row reads this): empty while Delu Sync is off here, paused here, or
    /// kept both on at the warning.
    pub(crate) fn delu_external_signals(&self) -> Vec<super::dsync::ExternalSync> {
        let Some(root) = self.sync_library_root() else {
            return Vec::new();
        };
        let p = prefs::get();
        if !enabled_for_root(&p, &root) || p.delu_paused || p.delu_keep_external {
            return Vec::new();
        }
        let copies: Vec<String> = self
            .sync_items()
            .into_iter()
            .filter_map(|i| match i.kind {
                ItemKind::Copy { copy } => Some(copy),
                _ => None,
            })
            .collect();
        let home = dirs::home_dir();
        let marker = delu_doc::vfs::metadata(root.join(".dropbox")).is_ok()
            || home.as_ref().is_some_and(|h| {
                delu_doc::vfs::metadata(h.join("Dropbox").join(".dropbox")).is_ok()
            });
        super::dsync::external_sync_signals(
            &root,
            home.as_deref(),
            git_on_for(&p, &root),
            delu_doc::vfs::metadata(root.join(".git")).is_ok(),
            marker,
            &copies,
        )
    }

    pub(super) fn dsync_ports(&mut self) -> Ports {
        self.sync
            .native
            .delu_ports
            .get_or_insert_with(Ports::default)
            .clone()
    }

    pub(crate) fn dsync_secrets_arc(
        &mut self,
        _cx: &mut App,
    ) -> std::sync::Arc<dyn delu_ports::SecretStore + Send + Sync> {
        // The platform secret store, cached per window as a clone of the one
        // app-wide store: the keychain store natively (shared_secrets), the
        // wrapped IndexedDB store in the browser.
        #[cfg(not(target_family = "wasm"))]
        {
            if self.sync.native.delu_secrets.is_none() {
                self.sync.native.delu_secrets = Some(shared_secrets(_cx).store_arc());
            }
        }
        #[cfg(target_family = "wasm")]
        {
            if self.sync.native.delu_secrets.is_none() {
                self.sync.native.delu_secrets =
                    Some(std::sync::Arc::new(super::web::IndexedDbSecretStore));
            }
        }
        self.sync
            .native
            .delu_secrets
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(delu_ports::MemorySecretStore::new()))
    }

    /// The person pressed something: a key store that refused may be asked again.
    pub(crate) fn dsync_ask_again(cx: &App) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(secrets) = super::native::shared_secrets_if_opened(cx) {
            secrets.ask_again();
        }
        #[cfg(target_family = "wasm")]
        let _ = cx;
    }

    /// This device's hold on a copy ended: the keys read for it are dropped from memory.
    pub(crate) fn dsync_forget_keys(cx: &App) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(secrets) = super::native::shared_secrets_if_opened(cx) {
            secrets.forget();
        }
        #[cfg(target_family = "wasm")]
        let _ = cx;
    }

    /// The secrets for something the person pressed. What runs by itself takes
    /// [`dsync_secrets_arc`](Self::dsync_secrets_arc), which leaves a refusal standing.
    pub(super) fn dsync_secrets_asked(
        &mut self,
        cx: &mut App,
    ) -> std::sync::Arc<dyn delu_ports::SecretStore + Send + Sync> {
        Self::dsync_ask_again(cx);
        self.dsync_secrets_arc(cx)
    }

    /// Whether keys here are kept only until the app quits.
    pub(super) fn dsync_until_quit(cx: &App) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            super::native::shared_secrets_if_opened(cx)
                .is_some_and(|s| s.kept_in() == crate::delu_settings::KeptIn::Session)
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
            false
        }
    }

    /// Whether built-in git sync is running (never on the web, where it does
    /// not exist): Delu Sync rounds step aside for it natively.
    pub(super) fn git_running(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.sync.native.running
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    pub(super) fn dsync_config(&self, creation_secret: Option<String>) -> ClientConfig {
        let p = prefs::get();
        ClientConfig {
            server_origin: p.delu_server_origin(),
            device_name: p.device_name(),
            creation_secret,
        }
    }

    pub(crate) fn dsync_close_sheet(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        // Declining the post-join/recover consent (M5): nothing was enabled,
        // the pairing state is dropped, and a later Turn on resumes plainly.
        match ui.consent_return {
            1 => {}
            2 => ui.recover_phase = RecoverPhase::Form,
            _ => {}
        }
        ui.consent_return = 0;
        ui.sheet = DeluSheet::None;
        ui.delu_error = None;
        ui.checking = false;
        ui.secret_wanted = false;
        ui.gated_server = None;
        ui.add_end = None;
        ui.approve_unsure = false;
        ui.poll_gen += 1;
        let server = ui.delu_server_own.clone();
        // A password, or a recovery key typed or pasted, goes with its sheet.
        for field in [
            ui.delu_secret.clone(),
            ui.delu_recovery.clone(),
            ui.delu_page.clone(),
        ] {
            field.update(cx, |f, cx| f.set_text("", cx));
        }
        // A page pasted into the server box goes too.
        if server.read(cx).text.trim().contains(char::is_whitespace) {
            let saved = prefs::get().delu_server_own;
            server.update(cx, |f, cx| f.set_text(&saved, cx));
        }
        cx.notify();
    }

    // -- the Settings group ---------------------------------------------------

    /// The way out of the open sheet: the button it shows, and what Escape, Back and a press on
    /// the veil do in its place.
    fn dsync_way_out(&self, cx: &App) -> Option<WayOut> {
        let ui = cx.global::<SyncUi>();
        let busy = ui.busy;
        let close: fn(&mut Workspace, &mut Context<Workspace>) = Workspace::dsync_close_sheet;
        let way = |id, label, disabled| WayOut {
            id,
            label,
            disabled,
            press: close,
        };
        Some(match ui.sheet {
            DeluSheet::None => return None,
            // Asking changes nothing on the server, so it can always be left.
            DeluSheet::Server => way("delu-setup-cancel", "Cancel", false),
            DeluSheet::Cloudflare => return self.dsync_cf_way_out(cx),
            DeluSheet::Consent => way("delu-not-now", "Not now", busy),
            DeluSheet::Recovery => WayOut {
                press: Workspace::dsync_recovery_cancel,
                ..way("delu-rec-not-now", "Not now", busy)
            },
            DeluSheet::AddDevice => WayOut {
                press: Workspace::dsync_add_leave,
                ..if ui.join_payload.is_some() {
                    way("delu-approve-differ", "They differ", busy)
                } else {
                    way("delu-add-cancel", "Cancel", busy)
                }
            },
            DeluSheet::Join => match ui.join_phase {
                JoinPhase::Form => way("delu-join-cancel", "Cancel", busy),
                JoinPhase::Waiting(_) => way("delu-join-cancel2", "Cancel", false),
            },
            DeluSheet::Recover => match ui.recover_phase {
                RecoverPhase::Form | RecoverPhase::Failed => way("delu-rec-cancel", "Cancel", busy),
                // The delete is cancelled by then: there is nothing left to take back.
                RecoverPhase::Choose if ui.kept_copy => way("delu-rec-done", "Done", busy),
                RecoverPhase::Choose => way("delu-rec-cancel", "Cancel", busy),
                // Back to the step it was opened from.
                RecoverPhase::Delete => WayOut {
                    press: Workspace::dsync_recover_delete_back,
                    ..way("delu-rec-delete-cancel", "Cancel", busy)
                },
                RecoverPhase::Working => way("delu-rec-cancel2", "Cancel", false),
            },
            DeluSheet::RemoveDevice => way("delu-remove-cancel", "Cancel", busy),
            DeluSheet::StartOver => way("delu-start-over-cancel", "Cancel", busy),
            DeluSheet::DeleteVault => way("delu-delete-cancel", "Cancel", busy),
        })
    }

    /// What the open sheet says and offers.
    fn dsync_content(&self, window: &Window, cx: &mut Context<Self>) -> Option<SheetContent> {
        let p = prefs::get();
        let host = p.delu_host();
        let ui = cx.global::<SyncUi>();
        let err = ui.delu_error.clone().unwrap_or_default();
        let err_el = (!err.is_empty()).then(|| dim(err.clone()).into_any_element());
        let keeps_a_key = matches!(
            ui.sheet,
            DeluSheet::Server | DeluSheet::Cloudflare | DeluSheet::Join | DeluSheet::Recover
        );
        let content = match ui.sheet {
            DeluSheet::None => None,
            DeluSheet::Server => Some(self.dsync_server_sheet(cx)),
            DeluSheet::Cloudflare => self.dsync_cf_sheet(cx),
            DeluSheet::Recovery => Some(self.dsync_key_sheet(cx)),
            DeluSheet::Consent => Some(self.dsync_last_step_sheet(&err, cx)),
            DeluSheet::AddDevice => Some(match ui.join_payload.clone() {
                // Approving is offered only beside the code it is about.
                None => self.dsync_invite_sheet(cx),
                Some(payload) => self.dsync_approve_sheet(&payload, &err, cx),
            }),
            DeluSheet::Join => Some(match ui.join_phase {
                JoinPhase::Form => self.dsync_join_form(window, cx),
                JoinPhase::Waiting(fingerprint) => self.dsync_compare_sheet(&fingerprint, &err),
            }),
            DeluSheet::Recover => Some(self.dsync_recover_sheet(window, cx)),
            DeluSheet::RemoveDevice => {
                let target = ui.remove_target.clone().unwrap_or(ServerDevice {
                    fingerprint: String::new(),
                    name: String::new(),
                    added_ms: None,
                    is_own: false,
                });
                let added = target
                    .added_ms
                    .map(|ms| crate::ui::when(ms / 1000))
                    .filter(|when| !when.is_empty());
                let code = super::dsync::fingerprint_display(&target.fingerprint);
                let name = if target.name.is_empty() {
                    "That device".to_owned()
                } else {
                    target.name.clone()
                };
                let busy = ui.busy;
                let waiting = ui.remove_unlisted.is_none() || self.sync.native.delu_running;
                let names: Vec<&str> = ui
                    .remove_unlisted
                    .iter()
                    .flatten()
                    .map(|device| device.name.as_str())
                    .collect();
                let add_again = super::model::removed_too_sentence(&names);
                let mut body = vec![ink(super::model::REMOVE_SENTENCE).into_any_element()];
                body.extend(add_again.map(|line| ink(line).into_any_element()));
                body.push(dim(super::model::REMOVE_FAILS).into_any_element());
                body.push(use_key_button(cx));
                let [question, answer] = super::model::RECOVERY_KEY_THERE;
                let bold = HighlightStyle {
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                };
                body.push(
                    ink("")
                        .child(
                            StyledText::new(format!("{question} {answer}"))
                                .with_highlights([(0..question.len(), bold)]),
                        )
                        .into_any_element(),
                );
                body.push(key_start_over_button(cx));
                body.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .text_size(px(13.))
                        .text_color(delu::color(Token::Ink))
                        .children(added.map(|when| pair("Added", 104., div().child(when))))
                        .child(pair(
                            "Safety code",
                            104.,
                            div().font_family(crate::theme::MONO_FONT).child(code),
                        ))
                        .into_any_element(),
                );
                body.extend(err_el);
                Some(SheetContent {
                    track: None,
                    wide: false,
                    stays: false,
                    pinned: None,
                    title: format!("Remove {name}?").into(),
                    description: None,
                    careful: true,
                    body,
                    action: Some(
                        Button::destructive("delu-remove-confirm")
                            .debug_name("delu-remove-confirm")
                            .label("Remove device")
                            .disabled(busy || waiting)
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_remove_confirm(cx))),
                    ),
                })
            }
            DeluSheet::StartOver => {
                let busy = ui.busy;
                let by_key = ui.start_over_by_key;
                let mut body = if by_key {
                    // The server's date, once the typed key has been asked about.
                    let date = ui
                        .delete_at
                        .map(|at| super::model::day_of(at, crate::time::local_offset()));
                    vec![
                        ink(super::model::key_start_over_sentence(date.as_deref()))
                            .into_any_element(),
                        labelled(
                            dim("Recovery key"),
                            sheet_box("delu-start-over-key", &ui.delu_recovery),
                            None,
                        ),
                    ]
                } else {
                    // Named only where its button is on the page behind, and then first.
                    let try_now = !p.delu_paused
                        && p.delu_starting_over.is_empty()
                        && self
                            .dsync_stop()
                            .or_else(|| self.sync.native.delu_failed.clone())
                            .is_some_and(|why| steps(&why).contains(&Step::TryNow));
                    let first = if try_now { "Press Try now first. " } else { "" };
                    vec![
                        ink(format!("{first}This deletes the synced copy on {host} and makes a new one from the notes on this device. Your notes stay on every device. Your other devices must be added again with a code from this one, and you get a new recovery key.")).into_any_element(),
                    ]
                };
                // The key's 28 characters. Whether they are right is said on the press.
                let short = by_key
                    && ui
                        .delu_recovery
                        .read(cx)
                        .text
                        .chars()
                        .filter(|c| *c != '-' && !c.is_whitespace())
                        .count()
                        < 28;
                let wanted = ui.secret_wanted;
                if wanted {
                    body.push(super::setup_ui::password_box(ui, cx));
                } else {
                    body.extend(err_el);
                }
                let waits = wanted && super::setup_ui::typed_password(cx).is_none();
                Some(SheetContent {
                    track: None,
                    wide: false,
                    stays: false,
                    pinned: self.dsync_folder_lines(self.sync_library_root()),
                    title: "Make a new copy?".into(),
                    description: None,
                    careful: true,
                    body,
                    action: Some(
                        Button::destructive("delu-start-over-go")
                            .debug_name("delu-start-over-go")
                            .label("Make a new copy")
                            .disabled(busy || waits || short)
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_start_over_check(cx))),
                    ),
                })
            }
            DeluSheet::DeleteVault => {
                let typed = ui.delu_delete.read(cx).text.clone();
                let ready = typed.trim() == "DELETE";
                let busy = ui.busy;
                let delete_f = ui.delu_delete.clone();
                let mut body = vec![
                    ink("Sync stops on all your devices. Your notes stay on each of them.")
                        .into_any_element(),
                    ink(super::model::delete_sentence(
                        &host,
                        &super::model::day_of(
                            ui.delete_at.unwrap_or_else(grace_from_now),
                            crate::time::local_offset(),
                        ),
                    ))
                    .into_any_element(),
                    dim(super::model::which_library(&host, &p.delu_vault_id)).into_any_element(),
                    labelled(
                        box_label("Type DELETE to confirm"),
                        sheet_box("delu-delete-type", &delete_f),
                        None,
                    ),
                ];
                body.extend(err_el);
                Some(SheetContent {
                    track: None,
                    wide: false,
                    stays: false,
                    pinned: None,
                    title: "Delete the synced copy?".into(),
                    description: None,
                    careful: true,
                    body,
                    action: Some(
                        Button::destructive("delu-delete-confirm")
                            .debug_name("delu-delete-confirm")
                            .label("Delete the copy")
                            .disabled(busy || !ready)
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_delete_confirm(cx))),
                    ),
                })
            }
        };
        content.map(|mut content| {
            if keeps_a_key && Self::dsync_until_quit(cx) {
                let line = crate::delu_settings::until_quit_line("Sync key");
                content.body.push(
                    line.debug_selector(|| "sync-key-until-quit".into())
                        .into_any_element(),
                );
            }
            content
        })
    }
    /// Whether a Delu Sync dialog is up (the workspace root's focus sync).
    pub(crate) fn dsync_sheet_is_open(&self, cx: &App) -> bool {
        cx.try_global::<SyncUi>()
            .is_some_and(|ui| ui.sheet != DeluSheet::None)
    }

    /// Does what the way out does: nothing while it is disabled, so a step that must not be cut
    /// is not cut. Escape, the system Back, Back and a press on the veil come here.
    pub(crate) fn dsync_dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(way) = self.dsync_way_out(cx).filter(|way| !way.disabled) {
            (way.press)(self, cx);
        }
    }

    /// The open Delu Sync sheet over its veil.
    pub(crate) fn dsync_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.dsync_sheet_is_open(cx);
        let way_out = open.then(|| self.dsync_way_out(cx)).flatten();
        let content = open.then(|| self.dsync_content(window, cx)).flatten();
        let shown = content.as_ref().map(|content| content.title.clone());
        if !cx.has_global::<SyncUi>() {
            return None;
        }
        let last = cx.global::<SyncUi>().framed.clone();
        if last != shown {
            let ui = cx.global_mut::<SyncUi>();
            ui.framed.clone_from(&shown);
            ui.pressed_on = None;
            // The open sheet changed under the keyboard: it starts again, on the new sheet's
            // way out when that one needs care.
            if last.is_some() && shown.is_some() {
                window.focus(&self.dialog_focus.handle, cx);
                crate::design::focus::enter_later(&self.dialog_focus.handle, window);
            }
        }
        if let Some(field) = cx.global_mut::<SyncUi>().focus_box.take() {
            let handle = field.focus_handle(cx);
            window.focus(&handle, cx);
            // A sheet that has just opened gives the keys to its marked control.
            crate::design::focus::autofocus(&handle);
        }
        Some(super::sheet::frame(
            &self.dialog_focus,
            way_out?,
            content?,
            window,
            cx,
        ))
    }

    /// The format-version raise prompt (mockup-epoch-raise, approved): once
    /// per launch per synced vault, only behind the real gate — this stable
    /// build writes a higher data format epoch than the vault holds. "Not now" (or Escape, or the scrim) puts it off
    /// until the next launch; nothing is remembered past that.
    pub(crate) fn epoch_prompt_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.epoch_prompt.is_none() {
            self.epoch_prompt = self.pending_epoch_prompt();
        }
        let (_root, from, to, asked_ms) = self.epoch_prompt.clone()?;
        let body = format!(
            "This folder uses format version {from}. Delupad {} writes version {to}, \
             and this folder syncs to your other devices. They will need Delupad {} \
             or later to edit Delu's notes. Older versions will open it read-only.",
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION")
        );
        let backup_path = format!("format-backups/before-format-{from}-{asked_ms}");
        let compact = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        if compact {
            return Some(self.epoch_prompt_sheet(from, env!("CARGO_PKG_VERSION"), window, cx));
        }
        let ws = cx.entity().downgrade();
        let dialog = crate::design::Dialog::new("epoch-raise-dialog")
            .keys(
                &self.dialog_focus,
                move |_, cx| {
                    let _ = ws.update(cx, |w, cx| w.epoch_prompt_not_now(cx));
                },
                None::<fn(&mut Window, &mut App)>,
            )
            .w(px(440.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .title("Update this folder\u{2019}s format?")
            .description(body)
            .child(
                div()
                    .bg(delu::color(Token::Well))
                    .border_1()
                    .border_color(delu::color(Token::Rule))
                    .rounded(px(10.))
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(rich_dim(
                        &[
                            ("First, a backup on this device.", true),
                            (
                                " Delu copies the folder\u{2019}s sidecars (annotations and \
                                 graph notes) into this device\u{2019}s app data, kept for 30 \
                                 days. Your notes do not change.",
                                false,
                            ),
                        ],
                        12.5,
                        17.,
                        window,
                    ))
                    .child(mono_small(backup_path)),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::outline("epoch-raise-not-now")
                            .sized(ButtonSize::Sm)
                            .label("Not now")
                            .debug_name("epoch-raise-not-now")
                            .on_click(cx.listener(|w, _, _, cx| w.epoch_prompt_not_now(cx))),
                    )
                    .child(
                        Button::primary("epoch-raise-update")
                            .sized(ButtonSize::Sm)
                            .label("Update format")
                            .debug_name("epoch-raise-update")
                            .on_click(cx.listener(|w, _, _, cx| w.epoch_prompt_raise(cx))),
                    ),
            );
        Some(
            deferred(
                crate::design::scrim()
                    .id("epoch-raise-scrim")
                    .debug_selector(|| "epoch-raise-dialog".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| w.epoch_prompt_not_now(cx)),
                    )
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// The phone placement (mockup-epoch-raise frame 2): frame 2's shorter
    /// words as a bottom sheet, grab handle and title at the mockup's sizes,
    /// stacked full-width 48px buttons, primary first.
    fn epoch_prompt_sheet(
        &self,
        from: delu_annot::Epoch,
        ver: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let vh = f32::from(crate::window_frame::content(window).size.height);
        let vw = f32::from(crate::window_frame::content(window).size.width);
        // Frame 2's shorter words: no path, no sidecar list (the desktop box
        // keeps both). Key phrases bold, as the mockup's `.lede2 b`.
        let from_words = format!("format version {from}");
        let ver_words = format!("Delupad {ver} or later");
        let inner = div()
            .id("epoch-raise-sheet")
            .debug_selector(|| "epoch-raise-dialog".into())
            .relative()
            .pt(px(10.))
            .w(px(vw))
            .flex()
            .flex_col()
            .bg(crate::design::color::popover())
            .border_t_1()
            .border_color(crate::design::color::border())
            .rounded_t(px(crate::delu_mobile::sheet::RADIUS))
            .round_window_bottom()
            .shadow(crate::design::shadow::popover())
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(36.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(delu::color(Token::Rule2))
                    .mx_auto()
                    .mt(px(4.))
                    .mb(px(14.)),
            )
            .child(
                div()
                    .px(px(20.))
                    .text_size(px(19.))
                    .line_height(px(23.))
                    .font_weight(FontWeight(700.))
                    .child("Update this folder\u{2019}s format?"),
            )
            .child(
                div()
                    .px(px(20.))
                    .pt(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(rich_dim(
                        &[
                            ("This folder uses ", false),
                            (&from_words, true),
                            (". It syncs to your other devices, which will need ", false),
                            (&ver_words, true),
                            (" to edit Delu's notes.", false),
                        ],
                        14.,
                        21.7,
                        window,
                    ))
                    .child(
                        div()
                            .bg(delu::color(Token::Well))
                            .border_1()
                            .border_color(delu::color(Token::Rule))
                            .rounded(px(10.))
                            .px(px(14.))
                            .py(px(12.))
                            .child(rich_dim(
                                &[
                                    ("First, a backup on this device", true),
                                    (", kept for 30 days. Your notes do not change.", false),
                                ],
                                13.,
                                20.,
                                window,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(20.))
                    .pt(px(18.))
                    .pb(px(crate::delu_mobile::insets::foot(20.)))
                    .child(
                        Button::primary("epoch-raise-update")
                            .sized(ButtonSize::Touch)
                            .label("Update format")
                            .w_full()
                            .debug_name("epoch-raise-update")
                            .on_click(cx.listener(|w, _, _, cx| w.epoch_prompt_raise(cx))),
                    )
                    .child(
                        Button::outline("epoch-raise-not-now")
                            .sized(ButtonSize::Touch)
                            .label("Not now")
                            .w_full()
                            .debug_name("epoch-raise-not-now")
                            .on_click(cx.listener(|w, _, _, cx| w.epoch_prompt_not_now(cx))),
                    ),
            );
        let scrim = div()
            .id("epoch-raise-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(crate::design::color::overlay())
            .round_window()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, _, cx| w.epoch_prompt_not_now(cx)),
            );
        div()
            .absolute()
            .inset_0()
            .child(scrim)
            .child(
                deferred(
                    anchored()
                        .position(crate::window_frame::at(window, 0., vh))
                        .anchor(Anchor::BottomLeft)
                        .child(inner),
                )
                .with_priority(3),
            )
            .into_any_element()
    }

    /// Drops the cached epoch-gate verdict: the next render re-reads
    /// `.delu/format.json` once. Called when a sync round ends and when a
    /// sync toggle flips (either may have changed what the gate decides).
    pub(crate) fn epoch_gate_invalidate(&mut self) {
        self.epoch_gate = None;
    }

    /// The watcher hook: a reported change to the open library's
    /// `.delu/format.json` (or an ancestor of it, or a rescan) drops the
    /// cached verdict, so the next render re-reads it once.
    pub(crate) fn epoch_gate_note_paths(&mut self, paths: &[PathBuf], rescan: bool) {
        let Some(root) = self.sync_library_root() else {
            return;
        };
        let format = root.join(".delu").join("format.json");
        if rescan || paths.iter().any(|p| p == &format || format.starts_with(p)) {
            self.epoch_gate = None;
        }
    }

    /// The prompt state behind the gate, or `None`: a raise is due (stable
    /// build writing higher than the vault), the vault syncs somewhere, and
    /// it was not put off this launch. The verdict (due or not) is cached
    /// per root in `epoch_gate` — render may call this every frame, but
    /// `format.json` is read only on a cache miss (M1).
    fn pending_epoch_prompt(
        &mut self,
    ) -> Option<(PathBuf, delu_annot::Epoch, delu_annot::Epoch, u64)> {
        if super::gate::dsync_off() {
            return None;
        }
        let root = self.sync_library_root()?;
        if self.epoch_prompt_off.contains(&root) {
            return None;
        }
        if let Some((cached_root, due)) = &self.epoch_gate
            && cached_root == &root
        {
            return due.map(|(from, to, asked)| (root.clone(), from, to, asked));
        }
        let due =
            (|p: &super::prefs::SyncPrefs| -> Option<(delu_annot::Epoch, delu_annot::Epoch, u64)> {
                if !enabled_for_root(p, &root) && !git_on_for(p, &root) {
                    return None;
                }
                let from = crate::delu_reader::vault::vault_epoch(&root).ok()?;
                let to = crate::delu_reader::vault::support()
                    .raise_to(from, crate::buildinfo::format_channel())?;
                Some((from, to, crate::time::now_ms()))
            })(&prefs::get());
        self.epoch_gate = Some((root.clone(), due));
        due.map(|(from, to, asked)| (root, from, to, asked))
    }

    fn epoch_prompt_not_now(&mut self, cx: &mut Context<Self>) {
        if let Some((root, ..)) = self.epoch_prompt.take() {
            self.epoch_prompt_off.insert(root);
        }
        cx.notify();
    }

    fn epoch_prompt_raise(&mut self, cx: &mut Context<Self>) {
        let Some((root, _, to, asked_ms)) = self.epoch_prompt.clone() else {
            return;
        };
        let backups = delu_doc::app_dirs::data_dir().join("format-backups");
        match crate::delu_reader::vault::raise_epoch(
            &root,
            &backups,
            crate::delu_reader::vault::support(),
            crate::buildinfo::format_channel(),
            asked_ms,
        ) {
            Ok(Some(_)) => {
                self.epoch_prompt = None;
                self.epoch_prompt_off.insert(root);
                self.epoch_gate_invalidate();
                self.show_toast(
                    &format!(
                        "Folder format updated to version {to}. Backup kept on this device for 30 days. Your notes did not change."
                    ),
                    cx,
                );
            }
            Ok(None) => {
                self.epoch_prompt = None;
                self.epoch_gate_invalidate();
            }
            Err(_) => {
                self.show_toast_kind(
                    crate::ui::ToastKind::Error,
                    "Could not update the format. The folder stays as it was.",
                    cx,
                );
            }
        }
        cx.notify();
    }

    pub(super) fn dsync_expiry_text(&self, cx: &App) -> String {
        let ui = cx.global::<SyncUi>();
        // Rounded up: "0:00" is never shown beside an invite that still works.
        let secs = ((ui.pairing_expiry_ms - crate::time::now_ms() as i64).max(0) + 999) / 1000;
        format!("Expires in {}:{:02}", secs / 60, secs % 60)
    }

    // -- actions --------------------------------------------------------------

    pub(crate) fn dsync_delete_typed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub(super) fn dsync_toggle(&mut self, cx: &mut Context<Self>) {
        Self::dsync_ask_again(cx);
        let root = self.sync_library_root();
        let p = prefs::get();
        let on = root.as_deref().is_some_and(|r| enabled_for_root(&p, r));
        // A switch that reads off tries again when pressed.
        if on && self.dsync_stop() != Some(DeluFailure::KeyLost) {
            self.dsync_turn_off(cx);
        } else {
            self.dsync_turn_on_begin(cx);
        }
        self.epoch_gate_invalidate();
    }

    pub(crate) fn dsync_turn_off(&mut self, cx: &mut Context<Self>) {
        let _ = prefs::update(|p| {
            p.delu_enabled = false;
            p.delu_stop = None;
            p.delu_line = None;
        });
        self.sync.native.delu_failed = None;
        self.sync.native.delu_busy = 0;
        self.sync.native.delu_stopped = false;
        self.sync.native.delu_returned.clear();
        self.sync.native.delu_skips.clear();
        self.sync.native.delu_skip_tries = 0;
        self.sync.native.delu_failures = 0;
        self.sync.native.delu_debounce = delu_ports::CommitDebounce::default();
        Self::dsync_forget_keys(cx);
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::None;
        ui.consent_return = 0;
        ui.devices.clear();
        ui.poll_gen += 1;
        // Drop every in-memory identity clone (a prepared vault's session; a
        // join in flight ends itself): turning off ends this tab's hold on the seeds.
        // The wrapped record itself stays, as on desktop, so turning back on
        // resumes this device; the server vault is untouched (turn off is
        // not delete).
        ui.manual_approver = None;
        ui.prepared = None;
        ui.starting_over = false;
        ui.recovery_text.clear();
        ui.codes_shown = false;
        self.sync_poke();
        cx.notify();
    }

    /// "Resume": sync again after the person paused it for the folder's other sync.
    pub(super) fn dsync_resume(&mut self, cx: &mut Context<Self>) {
        Self::dsync_ask_again(cx);
        let _ = prefs::update(|q| {
            q.delu_paused = false;
            q.delu_keep_both = true;
        });
        self.sync.native.delu_debounce.edited(crate::time::now_ms());
        self.dsync_arm_retry(cx);
        self.sync_poke();
        cx.notify();
    }

    /// "Sync now": a round at once.
    pub(super) fn dsync_run_now(&mut self, cx: &mut Context<Self>) {
        Self::dsync_ask_again(cx);
        // An unchecked key or copy, or a key store that did not open, stops the rounds Delupad
        // starts itself; the person may have seen to it.
        if matches!(
            self.dsync_stop(),
            Some(DeluFailure::UncheckedKey | DeluFailure::RootRefused | DeluFailure::KeyLocked)
        ) {
            self.sync.native.delu_stopped = false;
        }
        self.dsync_run(cx);
    }

    pub(crate) fn dsync_turn_on_begin(&mut self, cx: &mut Context<Self>) {
        Self::dsync_ask_again(cx);
        let Some(root) = self.sync_library_root() else {
            self.show_toast("Open a library first, then turn Delu Sync on", cx);
            return;
        };
        let p = prefs::get();
        if !p.delu_starting_over.is_empty() && p.delu_root == root.to_string_lossy() {
            if p.delu_old_copy.is_empty() {
                self.dsync_start_over_open(cx);
            } else {
                self.dsync_old_copy_delete(cx);
            }
            return;
        }
        if p.delu_deleting
            && !p.delu_vault_id.trim().is_empty()
            && p.delu_root == root.to_string_lossy()
        {
            if self.dsync_end_delete(false, cx) {
                self.dsync_setup_open(cx);
            } else {
                self.dsync_turn_on_after_delete(cx);
            }
            return;
        }
        if !p.delu_vault_id.trim().is_empty() && p.delu_root == root.to_string_lossy() {
            if p.delu_consent_pending > 0 {
                self.dsync_ask_first_sync(p.delu_consent_pending, cx);
                return;
            }
            let _ = prefs::update(|q| {
                q.delu_enabled = true;
                q.delu_stop = None;
            });
            self.sync.native.delu_stopped = false;
            self.sync.native.delu_failures = 0;
            self.sync
                .native
                .delu_debounce
                .edited(crate::time::now_ms().saturating_sub(delu_ports::COMMIT_IDLE_MS));
            self.dsync_arm_retry(cx);
            self.sync_poke();
            cx.notify();
            return;
        }
        self.dsync_setup_start(cx);
    }

    /// What a sheet that ties `folder` to a synced copy says before the press:
    /// its name, and that another folder syncing now stops.
    pub(super) fn dsync_folder_lines(&self, folder: Option<PathBuf>) -> Option<AnyElement> {
        let p = prefs::get();
        let folder = folder?;
        let name = folder.file_name()?.to_string_lossy();
        let other = (p.delu_enabled
            && !p.delu_vault_id.is_empty()
            && p.delu_root != folder.to_string_lossy())
        .then(|| std::path::Path::new(&p.delu_root).file_name())
        .flatten();
        let stops = other.map(|other| {
            ink(format!(
                "Sync works with one folder on this device. \u{201c}{}\u{201d} stops syncing; its notes stay here.",
                other.to_string_lossy()
            ))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(folder_will_sync(&name))
                .children(stops)
                .into_any_element(),
        )
    }

    /// The server field is the one place a server address comes from. Before a
    /// vault is bound, the press that needs the address saves what the field
    /// holds (typing alone saves nothing, M3). With no address the press stops
    /// and says so: Delu has no server to fall back on.
    pub(super) fn dsync_server_ready(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.dsync_commit_server(cx) {
            return false;
        }
        let p = prefs::get();
        let why = if !p.delu_has_server() {
            "Type your server's https address first."
        } else if delu_sync::qr::validate_server_origin(&p.delu_server_origin()).is_err() {
            super::setup_ui::NOT_HTTPS
        } else {
            return true;
        };
        cx.global_mut::<SyncUi>().delu_error = Some(why.to_owned());
        cx.notify();
        false
    }

    /// Before a vault is bound, saves what the server field holds. False, and
    /// said, when that is more than an address: a recovery page pasted there
    /// holds the key.
    pub(super) fn dsync_commit_server(&mut self, cx: &mut Context<Self>) -> bool {
        if !prefs::get().delu_vault_origin.trim().is_empty() {
            return true;
        }
        let typed = cx
            .global::<SyncUi>()
            .delu_server_own
            .read(cx)
            .text
            .trim()
            .to_owned();
        if typed.contains(char::is_whitespace) {
            cx.global_mut::<SyncUi>().delu_error =
                Some(super::recovery_page::WRONG_SERVER.to_owned());
            cx.notify();
            return false;
        }
        let _ = prefs::update(|p| p.delu_server_own = typed);
        true
    }

    /// "Keep the copy", while a deletion is in its grace: cancel the deletion
    /// and resume if the vault still exists; if it is already gone (purged,
    /// or this device can no longer sign for it), clear the dead binding and
    /// fall through to the consent flow for a fresh vault (H1).
    fn dsync_turn_on_after_delete(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            self.dsync_finish_delete_gone(cx);
            return;
        };
        // Only the recovery key takes this delete back.
        if p.delu_delete_by_key {
            self.dsync_recover_open(cx);
            return;
        }
        if cx.global::<SyncUi>().busy {
            return;
        }
        cx.global_mut::<SyncUi>().busy = true;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let outcome = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = match Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                ) {
                    Ok(c) => c,
                    Err(e) => {
                        return AfterDelete::Failed(super::dsync::failure_of_client(&e, false));
                    }
                };
                match client.load_session(vault_id).await {
                    Ok(Some(session)) => match super::dsync::cancel_delete(
                        &ports,
                        &session.identity,
                        &config,
                        vault_id,
                    )
                    .await
                    {
                        Ok(()) => AfterDelete::Resumed,
                        // H1: purged (404) or unreachable: fresh start.
                        // Already cancelled elsewhere (409): resume.
                        Err(
                            DeluFailure::Expired | DeluFailure::Revoked | DeluFailure::VaultGone,
                        ) => AfterDelete::Fresh,
                        Err(DeluFailure::AlreadyActive) => AfterDelete::Resumed,
                        Err(f) => AfterDelete::Failed(f),
                    },
                    // No local session: nothing can sign a cancel (evicted
                    // keys, restored prefs). The vault is unreachable from
                    // here either way — start fresh.
                    Ok(None) | Err(_) => AfterDelete::Fresh,
                }
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                cx.global_mut::<SyncUi>().busy = false;
                if !still_tied(vault_id) {
                    cx.notify();
                    return;
                }
                match outcome {
                    AfterDelete::Resumed => {
                        let _ = prefs::update(|q| {
                            q.delu_deleting = false;
                            q.delu_delete_at = 0;
                            q.delu_delete_by_key = false;
                            q.delu_enabled = true;
                            q.delu_stop = None;
                        });
                        w.sync.native.delu_stopped = false;
                        w.sync.native.delu_failures = 0;
                        w.sync.native.delu_debounce.edited(
                            crate::time::now_ms().saturating_sub(delu_ports::COMMIT_IDLE_MS),
                        );
                        w.sync_poke();
                        cx.notify();
                    }
                    AfterDelete::Fresh => {
                        w.show_toast(
                            "This device can no longer reach that synced copy. Set up sync again to make a new one.",
                            cx,
                        );
                        w.dsync_finish_delete_gone(cx);
                    }
                    AfterDelete::Failed(f) => {
                        // The key took the delete over: its sheet is the way on.
                        if f == DeluFailure::KeyDelete {
                            let _ = prefs::update(|q| q.delu_delete_by_key = true);
                            w.dsync_recover_open(cx);
                        }
                        w.show_toast_kind(
                            crate::ui::ToastKind::Error,
                            &f.sentence(&prefs::get().delu_host()),
                            cx,
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Clears a dead vault binding (purged server-side, or unreachable from
    /// this device): the next Turn on starts fresh.
    fn dsync_clear_dead_vault(&mut self) {
        let _ = prefs::update(unbind);
    }

    /// The deleted vault is gone for good: clear its binding and fall through
    /// to the consent flow for a fresh vault.
    pub(crate) fn dsync_finish_delete_gone(&mut self, cx: &mut Context<Self>) {
        self.dsync_clear_dead_vault();
        self.dsync_turn_on_begin(cx);
    }

    /// The date of the delete of the synced copy that is running, Unix milliseconds (0: not
    /// known): one asked for here, or one a round was told of.
    fn dsync_running_delete(&self) -> Option<i64> {
        let p = prefs::get();
        if p.delu_deleting {
            return Some(p.delu_delete_at);
        }
        match self.dsync_stop() {
            Some(DeluFailure::VaultDeleting { purge_after_ms, .. }) => Some(purge_after_ms),
            _ => None,
        }
    }

    /// Whether that delete is over by its date, whoever asked and however it is cancelled.
    pub(super) fn dsync_delete_over(&self) -> bool {
        self.dsync_running_delete().is_some_and(|at| {
            u64::try_from(at).is_ok_and(|at| at > 0 && crate::time::now_ms() >= at)
        })
    }

    /// Ends a running delete that is over, by its date or because the server `answered` that it
    /// has no such library: this device then stands as the others do. False when there was
    /// none to end.
    pub(super) fn dsync_end_delete(&mut self, answered: bool, cx: &mut Context<Self>) -> bool {
        if self.dsync_running_delete().is_none() || !(answered || self.dsync_delete_over()) {
            return false;
        }
        let p = prefs::get();
        let _ = prefs::update(|q| {
            super::dsync::clear_dead_vault_binding(q);
            q.delu_stop = Some(super::dsync::DeluStop {
                why: DeluFailure::VaultGone,
                root: p.delu_root.clone(),
            });
        });
        if let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() {
            Self::dsync_forget_state(vault_id, cx);
        }
        Self::dsync_forget_keys(cx);
        self.sync.native.delu_failed = None;
        cx.refresh_windows();
        true
    }

    /// Opens the consent sheet of a joined (1) or recovered (2) device and counts the notes it
    /// shares with the synced copy, so the sheet can say what the first sync does with them.
    pub(super) fn dsync_ask_first_sync(&mut self, after: u8, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.consent_return = after;
        ui.sheet = DeluSheet::Consent;
        ui.delu_error = None;
        ui.join_preview = None;
        ui.join_checking = false;
        cx.notify();
        let p = prefs::get();
        let root = (!p.delu_root.is_empty()).then(|| PathBuf::from(&p.delu_root));
        let (Some(root), Ok(vault_id)) = (root, p.delu_vault_id.parse::<VaultId>()) else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.join_checking = true;
        let stamp = ui.poll_gen;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        cx.spawn(async move |this, cx| {
            let preview = off_ui!(cx, async move {
                let state = super::dsync::platform_state_store();
                super::dsync::join_preview(&ports, secrets.as_ref(), &state, &p, &root, vault_id)
                    .await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                // A Recover's key change made by the count is done whatever
                // became of the sheet, so it is said first.
                if let Ok(preview) = &preview {
                    w.dsync_say_others_signed_out(preview.signed_out, cx);
                }
                let ui = cx.global_mut::<SyncUi>();
                if ui.poll_gen != stamp {
                    return;
                }
                ui.join_checking = false;
                match preview {
                    Ok(preview) => ui.join_preview = Some(preview),
                    Err(e) => {
                        crate::logging::write(&format!("Delu Sync preview failed: {e}"));
                        ui.delu_error = Some(
                            super::dsync::failure_of_engine(&e).sentence(&prefs::get().delu_host()),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn dsync_consent_confirm(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        // M5: after Join/Recover the vault binding is already stored; accepting
        // here is what enables sync (and the first round). Nothing uploaded
        // before this point.
        let ui = cx.global::<SyncUi>();
        // Nothing starts before the counts were read.
        if ui.consent_return == 0 || ui.join_preview.is_none() {
            return;
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.consent_return = 0;
        let _ = prefs::update(|q| {
            q.delu_enabled = true;
            q.delu_stop = None;
            q.delu_consent_pending = 0;
        });
        self.sync.native.delu_stopped = false;
        self.sync.native.delu_failures = 0;
        self.sync.native.delu_failed = None;
        // The page behind says this device is in: no sheet follows.
        ui.sheet = DeluSheet::None;
        ui.join_phase = JoinPhase::Form;
        ui.recover_phase = RecoverPhase::Form;
        self.sync.native.delu_debounce.edited(crate::time::now_ms());
        self.dsync_refresh_devices(cx);
        self.dsync_run(cx);
        cx.notify();
    }

    pub(crate) fn dsync_recovery_finish(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy || !cx.global::<SyncUi>().kept_recovery {
            return;
        }
        if cx.global::<SyncUi>().starting_over {
            self.dsync_start_over_finish(cx);
            return;
        }
        // The half-way set-up this key was made for says the server and the library.
        let shown = cx
            .global::<SyncUi>()
            .prepared
            .as_ref()
            .map(|prepared| prepared.session.vault_id.to_string());
        let Some(half) = prefs::get()
            .delu_half
            .filter(|half| Some(&half.vault) == shown.as_ref())
        else {
            return;
        };
        let Some(mut prepared) = cx.global_mut::<SyncUi>().prepared.take() else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.commit_tried = true;
        ui.delu_error = None;
        let releaser = self.dsync_releaser(cx);
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = ClientConfig {
            server_origin: half.server.clone(),
            device_name: prefs::get().device_name(),
            creation_secret: None,
        };
        // Ended by the app: the copy is bound also when the window is closed meanwhile.
        let window = cx.weak_entity();
        let app: &mut App = cx;
        app.spawn(async move |cx| {
            let (store, origin) = (secrets.clone(), config.server_origin.clone());
            let creation_secret = off_ui!(cx, async move {
                super::dsync::creation_secret_for(store.as_ref(), &origin).await
            })
            .await;
            let config = ClientConfig {
                creation_secret,
                ..config
            };
            // A server made seconds ago can refuse its first library: the one Delupad made
            // is asked again, with the same copy, after the pauses of a new address.
            let mut pauses = half
                .cloudflare
                .then_some(ADDRESS_PAUSES)
                .into_iter()
                .flatten();
            let result = loop {
                let (ports, secrets, config) = (ports.clone(), secrets.clone(), config.clone());
                let result = off_ui!(cx, async move {
                    let mut rng = platform_random();
                    match Client::try_new(
                        ports.http.as_ref(),
                        secrets.as_ref(),
                        &ports.clock,
                        config,
                        &mut rng,
                    ) {
                        Ok(mut client) => match client.commit_create(&mut prepared).await {
                            Ok(_) => Ok(prepared),
                            Err(e) => Err((e, prepared)),
                        },
                        Err(e) => Err((e, prepared)),
                    }
                })
                .await;
                let refused = matches!(
                    &result,
                    Err((ClientError::Rejected { code, .. }, _)) if code == "internal_error"
                );
                match (refused.then(|| pauses.next()).flatten(), result) {
                    (Some(pause), Err((_, kept))) => {
                        prepared = kept;
                        cx.background_executor()
                            .timer(Duration::from_secs(pause))
                            .await;
                    }
                    (_, result) => break result,
                }
                // Sync was turned off or the set-up reset meanwhile: nobody waits for this.
                let wanted = cx.update(|cx| {
                    cx.global::<SyncUi>().sheet == DeluSheet::Recovery
                        && prefs::get()
                            .delu_half
                            .is_some_and(|now| now.vault == half.vault)
                });
                if !wanted {
                    cx.update(|cx| {
                        cx.global_mut::<SyncUi>().busy = false;
                        cx.refresh_windows();
                    });
                    return;
                }
            };
            cx.update(|cx| {
                cx.refresh_windows();
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                match result {
                    Ok(prepared) => {
                        let vault_id = prepared.session.vault_id;
                        ui.prepared = None;
                        ui.recovery_text.clear();
                        ui.kept_recovery = false;
                        ui.sheet = DeluSheet::None;
                        let library =
                            (!half.library.is_empty()).then(|| PathBuf::from(&half.library));
                        let old = bind_copy(vault_id, half.server.clone(), library.as_deref());
                        // With no window left, the next one reads the settings.
                        let _ = window.update(cx, |w, cx| {
                            // The first sync's count stands at the top of the page.
                            w.settings_scroll.set_offset(point(px(0.), px(0.)));
                            w.dsync_bound(cx);
                        });
                        if let Some(old) = old {
                            releaser.release(old, cx);
                        }
                    }
                    Err((e, prepared)) => {
                        let f = super::dsync::failure_of_client(&e, false);
                        ui.prepared = Some(prepared);
                        if matches!(f, DeluFailure::Gated) {
                            // The server asks for its password: the address sheet takes it.
                            // The key stays, for after.
                            ui.sheet = DeluSheet::Server;
                            ui.gated_server = Some(half.server.clone());
                            super::setup_ui::ask_password(ui, None);
                        } else {
                            let host = prefs::server_name(&half.server).unwrap_or_default();
                            ui.delu_error = Some(f.sentence(&host));
                        }
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn dsync_recovery_cancel(&mut self, cx: &mut Context<Self>) {
        // A Finish on its way runs to its end: it says how it went.
        if cx.global::<SyncUi>().busy {
            return;
        }
        // Setting up, the key stays as it is until sync is on: Not now only puts it away.
        if !cx.global::<SyncUi>().starting_over {
            let ui = cx.global_mut::<SyncUi>();
            ui.prepared = None;
            ui.recovery_text.clear();
            self.dsync_close_sheet(cx);
            return;
        }
        let Some(prepared) = cx.global_mut::<SyncUi>().prepared.take() else {
            self.dsync_close_sheet(cx);
            return;
        };
        let session = prepared.session;
        let made = std::mem::take(&mut cx.global_mut::<SyncUi>().commit_tried);
        let ui = cx.global::<SyncUi>();
        let by_key = ui.start_over_by_key;
        // A new key the person has saved is worth nothing now, and they are told once.
        let kept = ui.key_saved.is_some();
        let current = !matches!(
            self.dsync_stop(),
            Some(DeluFailure::VaultGone | DeluFailure::Revoked | DeluFailure::UnknownDevice)
        );
        if made {
            // "Finish" was pressed, so the server may hold the new copy.
            self.dsync_leave_start_over(session.vault_id, session.identity, by_key, cx);
        } else {
            self.dsync_discard_prepared(session.vault_id, None, cx);
            if by_key {
                // The new copy goes, so the old one is the copy again.
                let _ = prefs::update(|q| {
                    q.delu_starting_over.clear();
                    q.delu_old_copy.clear();
                });
            }
        }
        if kept && !made {
            let words = if current {
                "Nothing was changed. The recovery key you just saved won\u{2019}t work. Your current one still does."
            } else {
                "Nothing was changed. The recovery key you just saved won\u{2019}t work."
            };
            self.show_toast(words, cx);
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.recovery_text.clear();
        ui.kept_recovery = false;
        ui.starting_over = false;
        ui.delu_error = None;
        ui.sheet = DeluSheet::None;
        cx.notify();
    }

    /// "Not now" after "Finish" of "Start over": a new copy the server made is
    /// kept, with what is saved to carry on from. One it never made, or made
    /// without its first snapshot, is forgotten.
    fn dsync_leave_start_over(
        &mut self,
        new_id: VaultId,
        identity: DeviceIdentity,
        by_key: bool,
        cx: &mut Context<Self>,
    ) {
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let made = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                Ok::<_, delu_sync::client::ClientError>(
                    client.finish_pending(new_id).await?.is_some(),
                )
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                // No answer: it may be there, so everything stays.
                if !matches!(made, Ok(false)) {
                    return;
                }
                // What the server has of it, if anything, is empty.
                w.dsync_discard_prepared(new_id, Some(identity), cx);
                if by_key && prefs::get().delu_starting_over == new_id.to_string() {
                    let _ = prefs::update(|q| {
                        q.delu_starting_over.clear();
                        q.delu_old_copy.clear();
                    });
                    cx.refresh_windows();
                }
            });
        })
        .detach();
    }

    /// Forgets a vault that was prepared and not turned on. With `made`, the
    /// server may hold the copy already and is asked to delete it first, while
    /// the key that may ask is still here.
    pub(super) fn dsync_discard_prepared(
        &mut self,
        vault_id: VaultId,
        made: Option<DeviceIdentity>,
        cx: &mut Context<Self>,
    ) {
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let _ = off_ui!(cx, async move {
                // A server that never got the copy refuses; so does a line
                // that is down, and the sealed, empty copy then stays.
                if let Some(identity) = made {
                    let _ = super::dsync::delete_vault(&ports, &identity, &config, vault_id).await;
                }
                let mut rng = platform_random();
                if let Ok(mut client) = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                ) {
                    let _ = client.discard_prepared(vault_id).await;
                }
            })
            .await;
            let _ = this.update(cx, |_w, cx| cx.notify());
        })
        .detach();
    }

    /// Uses a synced copy this device has just made.
    fn dsync_bind_new(&mut self, vault_id: VaultId, root: Option<PathBuf>, cx: &mut Context<Self>) {
        let origin = prefs::get().delu_server_origin();
        let releaser = self.dsync_releaser(cx);
        if let Some(old) = bind_copy(vault_id, origin, root.as_deref()) {
            releaser.release(old, cx);
        }
        self.dsync_bound(cx);
    }

    /// What a window does once [`bind_copy`] has tied this device to a copy.
    fn dsync_bound(&mut self, cx: &mut Context<Self>) {
        self.sync.native.delu_failed = None;
        self.sync.native.delu_stopped = false;
        self.sync.native.delu_failures = 0;
        cx.global_mut::<SyncUi>().devices.clear();
        self.dsync_refresh_devices(cx);
        self.dsync_read_password_stored(cx);
        self.dsync_run(cx);
    }

    // -- start over -------------------------------------------------------------

    /// Says what "Start over" deletes and keeps. Nothing happens yet.
    pub(crate) fn dsync_start_over_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::StartOver;
        ui.start_over_by_key = false;
        ui.delete_at = None;
        ui.secret_wanted = false;
        ui.delu_error = None;
        cx.notify();
    }

    /// "Start over" where this device cannot sign the others out: the old copy
    /// goes by the recovery key.
    pub(crate) fn dsync_key_start_over_open(&mut self, cx: &mut Context<Self>) {
        self.dsync_start_over_open(cx);
        let ui = cx.global_mut::<SyncUi>();
        ui.start_over_by_key = true;
        let key = ui.delu_recovery.clone();
        key.update(cx, |f, cx| f.set_text("", cx));
    }

    /// The sheet's "Start over": checks with the server that there is an old copy this device
    /// may replace, then shows the new recovery key. Nothing is deleted here.
    fn dsync_start_over_check(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let p = prefs::get();
        let Ok(old_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        // An earlier try that did not finish.
        let began = p.delu_starting_over.parse::<VaultId>().ok();
        let typed = super::setup_ui::typed_password(cx);
        let tried = typed.is_some();
        if cx.global::<SyncUi>().secret_wanted && !tried {
            return;
        }
        let by_key = match self.dsync_old_key(cx) {
            Ok(key) => key,
            Err(why) => {
                let ui = cx.global_mut::<SyncUi>();
                ui.delu_error = Some(why.sentence(&p.delu_host()));
                cx.notify();
                return;
            }
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.delu_error = None;
        let stamp = ui.poll_gen;
        let half = prefs::get().delu_half.map(|half| half.vault);
        let stale = ui
            .prepared
            .take()
            .map(|p| p.session.vault_id)
            .filter(|id| half != Some(id.to_string()));
        let root = self.sync_library_root();
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let found = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                )?;
                // One made just before a quit is not marked as made: the server
                // says whether it is there.
                if let Some(new) = began
                    && client.finish_pending(new).await?.is_some()
                {
                    return Ok(StartOver::Made(new));
                }
                let intact = if let Some(key) = &by_key {
                    // A wrong key is said before a new one is made. No list is
                    // read: a copy full of them can still be replaced.
                    client
                        .recovery_delete_date(old_id, key)
                        .await
                        .map_err(|e| super::dsync::failure_of_client(&e, true))?;
                    true
                } else {
                    let old = client
                        .load_session(old_id)
                        .await?
                        .ok_or(DeluFailure::DamagedState)?;
                    match super::dsync::list_devices(&ports, &old.identity, &config, old_id).await {
                        Ok(_) => true,
                        Err(DeluFailure::VaultDeleting { .. } | DeluFailure::VaultGone)
                            if began.is_some() =>
                        {
                            false
                        }
                        Err(DeluFailure::VaultDeleting { .. } | DeluFailure::VaultGone) => {
                            return Ok(StartOver::Overtaken);
                        }
                        Err(why) => return Err(why),
                    }
                };
                for unused in stale.into_iter().chain(began) {
                    let _ = client.discard_prepared(unused).await;
                }
                // Asked before a new recovery key is made and shown.
                let check = super::dsync::creation_check(
                    &ports,
                    secrets.as_ref(),
                    &config.server_origin,
                    typed.as_deref(),
                )
                .await;
                if check == CreationCheck::Refused {
                    return Ok(StartOver::Refused(!intact));
                }
                if let Some(why) = check.failure() {
                    return Err(why);
                }
                if check == CreationCheck::Open
                    && let Some(typed) = typed
                {
                    super::setup_ui::keep_password(secrets.as_ref(), &config.server_origin, typed)
                        .await;
                }
                let prepared = client.prepare_vault().await?;
                Ok::<_, DeluFailure>(StartOver::Ready(Box::new(prepared), intact))
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                // The sheet was closed while the server was asked.
                if ui.poll_gen != stamp {
                    if let Ok(StartOver::Ready(prepared, _)) = found {
                        w.dsync_discard_prepared(prepared.session.vault_id, None, cx);
                    }
                    return;
                }
                match found {
                    Ok(StartOver::Made(new)) => {
                        ui.sheet = DeluSheet::None;
                        w.dsync_bind_new(new, root, cx);
                        Self::dsync_forget_state(old_id, cx);
                    }
                    Ok(StartOver::Ready(prepared, intact)) => {
                        // Nothing of an earlier try is left to carry on from.
                        if intact {
                            let _ = prefs::update(|q| {
                                q.delu_starting_over.clear();
                                q.delu_old_copy.clear();
                            });
                        }
                        ui.secret_wanted = false;
                        ui.starting_over = true;
                        super::setup_ui::show_key(ui, *prepared);
                    }
                    Ok(StartOver::Overtaken) => w.dsync_leave_for_join(cx),
                    Ok(StartOver::Refused(old_deleting)) => {
                        let why = refused_start_over(tried, old_deleting);
                        super::setup_ui::ask_password(ui, Some(why));
                    }
                    Err(why) => {
                        ui.delu_error = Some(why.sentence(&prefs::get().delu_host()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The old recovery key typed on the "Start over" sheet, when it is the one
    /// that deletes the old copy.
    fn dsync_old_key(&self, cx: &App) -> Result<Option<RecoveryKey>, DeluFailure> {
        let ui = cx.global::<SyncUi>();
        if !ui.start_over_by_key {
            return Ok(None);
        }
        RecoveryKey::parse(ui.delu_recovery.read(cx).text.trim())
            .map(Some)
            .map_err(|_| DeluFailure::Other(super::recovery_page::MISTYPED_KEY.to_owned()))
    }

    /// "Finish" on the key ceremony of "Start over": the old synced copy goes and the new one
    /// is made. What to carry on from is saved before anything is sent.
    fn dsync_start_over_finish(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(old_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        let Some(mut prepared) = cx.global_mut::<SyncUi>().prepared.take() else {
            return;
        };
        let new_id = prepared.session.vault_id;
        let asked_before = !p.delu_starting_over.is_empty();
        // The sheet parsed it before the new key was shown.
        let by_key = self.dsync_old_key(cx).unwrap_or_default();
        // With the key the old copy goes last: what is left of it after a quit is
        // saved, so that the next start says so. The key itself is not kept.
        let with_key = by_key.is_some();
        let old_copy = if with_key {
            old_id.to_string()
        } else {
            String::new()
        };
        let saved = prefs::update(|q| {
            q.delu_starting_over = new_id.to_string();
            q.delu_old_copy = old_copy;
        });
        if saved.is_err() {
            let _ = prefs::update(|q| {
                q.delu_starting_over = p.delu_starting_over;
                q.delu_old_copy = p.delu_old_copy;
            });
            let ui = cx.global_mut::<SyncUi>();
            ui.prepared = Some(prepared);
            ui.delu_error = Some(
                "Could not save on this device, so nothing was changed. Try again.".to_owned(),
            );
            cx.notify();
            return;
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.commit_tried = true;
        ui.delu_error = None;
        let root = self.sync_library_root();
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let (replaced, prepared) = off_ui!(cx, async move {
                let config = ClientConfig {
                    creation_secret: super::dsync::creation_secret_for(
                        secrets.as_ref(),
                        &config.server_origin,
                    )
                    .await,
                    ..config
                };
                let mut rng = platform_random();
                let replaced = match Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                ) {
                    Ok(mut client) => match &by_key {
                        Some(key) => {
                            super::dsync::replace_with_key(&mut client, old_id, key, &mut prepared)
                                .await
                        }
                        None => match client.load_session(old_id).await {
                            Ok(Some(old)) => {
                                super::dsync::replace_synced_copy(
                                    &ports,
                                    &mut client,
                                    &config,
                                    &old.identity,
                                    old_id,
                                    &mut prepared,
                                    asked_before,
                                )
                                .await
                            }
                            _ => Replaced::Failed {
                                why: DeluFailure::DamagedState,
                                old_deleting: asked_before,
                            },
                        },
                    },
                    Err(e) => Replaced::Failed {
                        why: super::dsync::failure_of_client(&e, false),
                        old_deleting: asked_before,
                    },
                };
                (replaced, prepared)
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                match replaced {
                    Replaced::Done => {
                        let _ = prefs::update(|q| q.delu_old_copy.clear());
                        ui.recovery_text.clear();
                        ui.kept_recovery = false;
                        ui.starting_over = false;
                        ui.sheet = DeluSheet::None;
                        let key = ui.delu_recovery.clone();
                        key.update(cx, |f, cx| f.set_text("", cx));
                        w.dsync_bind_new(new_id, root, cx);
                        Self::dsync_forget_state(old_id, cx);
                    }
                    Replaced::Overtaken => {
                        w.dsync_discard_prepared(new_id, None, cx);
                        w.dsync_leave_for_join(cx);
                    }
                    Replaced::Failed { why, old_deleting } => {
                        // With the key the new copy may be made already: what is
                        // saved stays until it is turned down or finished.
                        if !old_deleting && (!with_key || why == DeluFailure::Gated) {
                            let _ = prefs::update(|q| {
                                q.delu_starting_over.clear();
                                q.delu_old_copy.clear();
                            });
                        }
                        let host = prefs::get().delu_host();
                        if why == DeluFailure::Gated {
                            // The new key goes with the new copy: say so if it was saved.
                            let lost = ui.key_saved.take().is_some();
                            ui.recovery_text.clear();
                            ui.kept_recovery = false;
                            ui.starting_over = false;
                            ui.sheet = DeluSheet::StartOver;
                            let why = refused_start_over(false, old_deleting);
                            super::setup_ui::ask_password(ui, Some(why));
                            w.dsync_discard_prepared(new_id, None, cx);
                            if lost {
                                w.show_toast(
                                    "The recovery key you just saved won\u{2019}t work.",
                                    cx,
                                );
                            }
                        } else {
                            // Finish tries again with the same key.
                            ui.prepared = Some(prepared);
                            ui.delu_error = Some(why.sentence(&host));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Another device already replaced the synced copy: this one joins it by code.
    fn dsync_leave_for_join(&mut self, cx: &mut Context<Self>) {
        let _ = prefs::update(|q| q.delu_starting_over.clear());
        self.dsync_turn_off(cx);
        self.dsync_join_open(cx);
        cx.global_mut::<SyncUi>().delu_error = Some(OVERTAKEN.to_owned());
    }

    /// Drops the engine state of a synced copy that is no more. Never the notes.
    fn dsync_forget_state(vault_id: VaultId, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let store = super::dsync::platform_state_store();
            let _ = off_ui!(cx, async move {
                super::dsync::clear_vault_state(&store, vault_id).await
            })
            .await;
            let _ = this.update(cx, |_w, cx| cx.notify());
        })
        .detach();
    }

    /// One Delu Sync round (manual, due, focus, background — same path).
    pub(crate) fn dsync_run(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_family = "wasm")]
        if !crate::web::storage::is_leader() {
            return;
        }
        if self.sync.native.delu_running || self.git_running() {
            return;
        }
        let Some(root) = self.dsync_effective_root() else {
            return;
        };
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        if !self.flush_inner(true, cx) {
            return;
        }
        cx.set_global(LastLook(crate::clock::now()));
        // This round takes what waits; an edit made while it runs keeps its own wait.
        self.sync.native.delu_debounce.committed();
        self.sync.native.delu_running = true;
        self.sync.native.delu_failed = None;
        self.sync.status = Status::Syncing;
        self.sync.outcome = None;
        let allow_mass = std::mem::take(&mut self.sync.native.delu_allow_mass_next);
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let at = super::ui::now_secs_pub();
        cx.notify();
        let (moved, mut moving) = futures::channel::mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            let round = off_ui!(cx, async move {
                // Held here, so that the listener ends with the round.
                let moved = moved;
                let told = |at| {
                    if super::dsync::worth_telling(at) {
                        let _ = moved.unbounded_send(at);
                    }
                };
                super::dsync::run_round(
                    &ports,
                    secrets.as_ref(),
                    &p,
                    &root,
                    vault_id,
                    allow_mass,
                    &told,
                )
                .await
            });
            let shown = async {
                while let Some(at) = moving.next().await {
                    let _ = this.update(cx, |w, cx| w.dsync_moved(at, cx));
                }
            };
            let (result, ()) = futures::join!(round, shown);
            let _ = this.update(cx, |w, cx| {
                if still_tied(vault_id) {
                    w.dsync_round_done(result, at, cx);
                    return;
                }
                // The copy now here has its own round to run.
                w.sync.native.delu_running = false;
                w.sync.status = Status::Off;
                w.dsync_run(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A long round has moved more files. A round that starts over counts from the start what
    /// an earlier one sent, so the count on screen never goes back.
    fn dsync_moved(&mut self, at: FileProgress, cx: &mut Context<Self>) {
        let shown = &mut self.sync.native.delu_shown;
        if shown.is_none_or(|was| was.total != at.total || was.done < at.done) {
            *shown = Some(at);
            cx.notify();
        }
    }

    /// At launch: makes the key change a Recover still owes. A quit before the
    /// first-sync yes leaves no round to make it, and until it is made the
    /// synced copy has its old key. It reads and writes no note.
    pub(crate) fn dsync_change_owed_key(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_family = "wasm")]
        if !crate::web::storage::is_leader() {
            return;
        }
        let p = prefs::get();
        // 2 is the first-sync question of a Recover, still to be answered.
        if p.delu_consent_pending != 2 || p.delu_root.is_empty() {
            return;
        }
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        let root = PathBuf::from(&p.delu_root);
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let state = super::dsync::platform_state_store();
                super::dsync::engine_call(
                    &ports,
                    secrets.as_ref(),
                    &state,
                    &p,
                    &root,
                    vault_id,
                    EngineCall::ChangeKey,
                )
                .await
            })
            .await;
            let _ = this.update(cx, |w, cx| match result {
                Ok(went) => w.dsync_say_signed_out(&went, &[], cx),
                // The first-sync check and every round try again.
                Err(e) => crate::logging::write(&format!("[delu-sync] no new key yet: {e}")),
            });
        })
        .detach();
    }

    /// H2: "Restore from the synced copy": write the base copies back over
    /// the local deletions a paused round refused, then sync normally.
    pub(crate) fn dsync_restore_mass(&mut self, cx: &mut Context<Self>) {
        if self.sync.native.delu_running || !self.flush_inner(true, cx) {
            return;
        }
        let Some(root) = self.dsync_effective_root() else {
            return;
        };
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        self.sync.native.delu_running = true;
        self.sync.status = Status::Syncing;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let restored = off_ui!(cx, async move {
                super::dsync::restore_base_copy(&ports, secrets.as_ref(), &p, &root, vault_id).await
            })
            .await;
            let _ = this.update(cx, |w, cx| match restored {
                Ok(_) => {
                    // The restore held the running flag, which would turn its own round away.
                    w.sync.native.delu_running = false;
                    w.dsync_run(cx);
                }
                Err(e) => {
                    crate::logging::write(&format!("Delu Sync restore failed: {e}"));
                    let f = super::dsync::failure_of_engine(&e);
                    w.sync.native.delu_running = false;
                    w.sync.status = Status::Failed(said(&f, &[], Self::dsync_until_quit(cx)));
                    w.sync.native.delu_failed = Some(f);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Runs one of the two calls of a device whose server went back. A merge
    /// that lands lets rounds run again; the next one sends what is new here.
    pub(super) fn dsync_server_went_back(&mut self, call: EngineCall, cx: &mut Context<Self>) {
        let merging = call == EngineCall::Merge;
        if merging && (self.sync.native.delu_running || !self.flush_inner(true, cx)) {
            return;
        }
        let p = prefs::get();
        let (Some(root), Ok(vault_id)) =
            (self.sync_library_root(), p.delu_vault_id.parse::<VaultId>())
        else {
            return;
        };
        if merging {
            self.sync.native.delu_running = true;
            self.sync.status = Status::Syncing;
        }
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let state = super::dsync::platform_state_store();
                super::dsync::engine_call(
                    &ports,
                    secrets.as_ref(),
                    &state,
                    &p,
                    &root,
                    vault_id,
                    call,
                )
                .await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                // Turned off while the call ran: nothing left to show.
                let stopped_here = w.dsync_went_back();
                let n = &mut w.sync.native;
                if merging {
                    n.delu_running = false;
                }
                if !stopped_here {
                    return;
                }
                match result {
                    Ok(went) if merging => {
                        // Those the card named are expected to go.
                        let named: Vec<String> = std::mem::take(&mut n.delu_returned)
                            .into_iter()
                            .map(|d| d.fingerprint)
                            .collect();
                        n.delu_stopped = false;
                        n.delu_failures = 0;
                        w.dsync_set_stop(None, cx);
                        w.dsync_say_signed_out(&went, &named, cx);
                        w.dsync_run(cx);
                    }
                    Ok(returned) => n.delu_returned = returned,
                    Err(e) => {
                        crate::logging::write(&format!("Delu Sync, older server: {e}"));
                        if merging {
                            let f = super::dsync::failure_of_engine(&e);
                            let why = f.sentence(&prefs::get().delu_host());
                            w.sync.status = Status::Failed(why.clone());
                            w.show_toast_kind(crate::ui::ToastKind::Error, &why, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Says how many devices the server signed out besides the `chosen` ones.
    fn dsync_say_signed_out(
        &mut self,
        went: &[RemovedDevice],
        chosen: &[String],
        cx: &mut Context<Self>,
    ) {
        let others = went
            .iter()
            .filter(|d| !chosen.contains(&d.fingerprint))
            .count();
        self.dsync_say_others_signed_out(others, cx);
    }

    fn dsync_say_others_signed_out(&mut self, others: usize, cx: &mut Context<Self>) {
        if let Some(sentence) = super::model::signed_out_too_sentence(others) {
            let toast = crate::design::Toast::new(crate::ui::ToastKind::Info, sentence);
            self.show_toast_with(toast.lingering(), cx);
        }
    }

    pub(crate) fn dsync_round_done(
        &mut self,
        result: Result<delu_sync::engine::RoundReport, RoundError>,
        at: u64,
        cx: &mut Context<Self>,
    ) {
        // A round that changed the key after a Recover may have signed out
        // one a server let in since.
        if let Ok(report) = &result {
            let went: Vec<RemovedDevice> = report
                .signed_out
                .iter()
                .map(|fingerprint| RemovedDevice {
                    fingerprint: fingerprint.clone(),
                    name: String::new(),
                })
                .collect();
            self.dsync_say_signed_out(&went, &[], cx);
        }
        self.sync.native.delu_running = false;
        #[cfg(not(target_family = "wasm"))]
        self.dsync_round_wrote(
            result.as_ref().map_or(&[][..], |report| &report.written),
            cx,
        );
        let mut try_now = false;
        let n = &mut self.sync.native;
        match result {
            Ok(report) => {
                n.delu_skips = super::model::told_skips(&report.skip_reasons);
                // A line each, so the log keeps how many and what kind of file.
                for path in &report.missing {
                    crate::logging::write(&format!("Delu Sync, missing on the server: {path}"));
                }
                if let Some(line) = CardLine::of(&report) {
                    let _ = prefs::update(|q| q.delu_line = Some(line));
                    cx.refresh_windows();
                }
                let unknown = report.stopped_unknown_version;
                let kept = report
                    .conflicts
                    .iter()
                    .filter(|c| {
                        matches!(
                            c.kind,
                            delu_sync::planner::PlannedConflict::EditedAndDeleted
                        )
                    })
                    .count();
                let binary = report
                    .conflicts
                    .iter()
                    .filter(|c| {
                        matches!(
                            c.kind,
                            delu_sync::planner::PlannedConflict::FileEditedOnBoth
                        )
                    })
                    .count();
                let mut notices: Vec<Item> = report
                    .conflicts
                    .iter()
                    .filter(|c| {
                        matches!(
                            c.kind,
                            delu_sync::planner::PlannedConflict::EditedAndDeleted
                        )
                    })
                    .map(|c| Item {
                        path: c.path.clone(),
                        kind: ItemKind::Kept,
                    })
                    .collect();
                notices.append(&mut self.sync.notices.clone());
                // L6: keep one notice per kept path across rounds.
                {
                    let mut seen = std::collections::HashSet::new();
                    notices.retain(|it| seen.insert(it.path.clone()));
                }
                self.sync.notices = notices;
                let clash_notes = {
                    let mut paths: Vec<&str> =
                        report.clashes.iter().map(|c| c.path.as_str()).collect();
                    paths.sort();
                    paths.dedup();
                    paths.len()
                };
                let deleted_elsewhere = report
                    .remote_deletes
                    .iter()
                    .filter(|p| p.ends_with(".md") || p.ends_with(".xml"))
                    .count();
                let outcome = super::model::outcome_sentence(
                    clash_notes,
                    binary,
                    kept,
                    deleted_elsewhere,
                    &report.their_device,
                );
                self.sync.outcome = if outcome.is_empty() {
                    None
                } else {
                    Some(outcome)
                };
                self.sync.last_clash_paths =
                    report.clashes.iter().map(|c| c.path.clone()).collect();
                self.sync.last_clash_paths.sort();
                self.sync.last_clash_paths.dedup();
                // A Recover whose key change is not made: the round only
                // read.
                let owed = report.key_owed.map(super::dsync::failure_of_owed);
                // A change the server would not take still waits here: say why
                // and try again, further apart. Never "Synced".
                let waiting = report
                    .pending_push
                    .then(|| super::dsync::failure_of_refusal(report.refusal.as_ref()));
                // Nor while nothing of the other devices can be read.
                let unreadable = report.nothing_read.then_some(DeluFailure::NothingReadable);
                let told = match &waiting {
                    _ if owed.is_some() => owed,
                    Some(why) if why.needs_you() => waiting.clone(),
                    _ => unreadable.or_else(|| waiting.clone()),
                };
                // "Slow down" is not a failure: the sync goes on after the pause.
                let held = matches!(told, Some(DeluFailure::RateLimited { .. }));
                n.delu_waiting = held;
                // A resend that is told to wait has no count: the last one stands.
                let sent = n.delu_progress.map(|p| p.done);
                n.delu_progress = held.then(|| report.upload.or(n.delu_progress)).flatten();
                n.delu_shown = n.delu_shown.filter(|_| held);
                // Said once the wait has outlasted a retry that sent nothing more.
                n.delu_busy = match held {
                    false => 0,
                    true if n.delu_progress.map(|p| p.done) != sent => 1,
                    true => n.delu_busy.saturating_add(1),
                };
                if let Some(DeluFailure::Other(why)) = &told {
                    crate::logging::write(&format!("Delu Sync was refused: {why}"));
                }
                if let Some(why) = &waiting {
                    let (next, failures) = super::dsync::retry_edit_at(
                        why,
                        n.delu_failures,
                        crate::time::now_ms(),
                        n.delu_away,
                    );
                    n.delu_failures = failures;
                    if let Some(t) = next {
                        n.delu_debounce.edited(t);
                    }
                } else {
                    n.delu_failures = 0;
                }
                // A file another try may get through: once at once, then further apart.
                if !report.skip_reasons.iter().any(super::model::tried_again) {
                    n.delu_skip_tries = 0;
                } else {
                    if n.delu_skip_tries == 0 {
                        try_now = true;
                    } else if let (Some(t), _) = super::dsync::retry_edit_at(
                        &DeluFailure::Other(String::new()),
                        n.delu_skip_tries - 1,
                        crate::time::now_ms(),
                        n.delu_away,
                    ) {
                        n.delu_debounce.edited(t);
                    }
                    n.delu_skip_tries = n.delu_skip_tries.saturating_add(1);
                }
                // M2: an un-understood vault version stops rounds (and
                // signed requests) until the person toggles sync off/on. A
                // round that went through ends any other stop.
                n.delu_stopped = unknown;
                n.delu_failed = if unknown {
                    Some(DeluFailure::UpdateNeeded)
                } else {
                    told.clone().filter(|_| !held || n.delu_busy > 1)
                };
                // The app's own files left for later go now, a round at a time.
                let more = report.more && told.is_none() && !unknown;
                if more || (held && !unknown) {
                    self.sync.status = Status::Syncing;
                } else if let Some(why) = n.delu_failed.as_ref().filter(|_| told.is_some()) {
                    self.sync.status = Status::Failed(said(why, &[], Self::dsync_until_quit(cx)));
                } else if !unknown {
                    let _ = prefs::update(|q| {
                        q.delu_last_sync_secs = at;
                        q.note_library_of_the_server();
                    });
                    self.sync.status = Status::Synced(at, n.delu_skips.len());
                }
                self.dsync_after_round(unknown, told, cx);
                if report.pulled > 0 || !report.clashes.is_empty() {
                    self.entries.set(self.store.list());
                    self.sort();
                    self.refresh_refusals(cx);
                }
                self.sync_rescan(cx);
                self.sync_refresh_open(cx);
                self.dsync_refresh_devices(cx);
                if more {
                    self.dsync_run(cx);
                }
            }
            Err(e) => {
                crate::logging::write(&format!("Delu Sync failed: {e}"));
                let f = DeluFailure::from(&e);
                n.delu_waiting = matches!(f, DeluFailure::RateLimited { .. });
                if n.delu_waiting {
                    n.delu_busy = n.delu_busy.saturating_add(1);
                    n.delu_failed = (n.delu_busy > 1).then(|| f.clone());
                    self.sync.status = Status::Syncing;
                } else {
                    n.delu_busy = 0;
                    n.delu_progress = None;
                    n.delu_shown = None;
                    self.sync.status = Status::Failed(said(&f, &[], Self::dsync_until_quit(cx)));
                    n.delu_failed = Some(f.clone());
                }
                // Before a dead vault's binding is cleared below.
                self.dsync_after_failed_round(&f, cx);
                // With the server away, the devices as last synced.
                if f == DeluFailure::Unreachable {
                    self.dsync_list_known_devices(cx);
                }
                // Removed, gone, or no usable key: what was read is of no use, and the next
                // try reads what is stored.
                if matches!(
                    f,
                    DeluFailure::Revoked
                        | DeluFailure::VaultGone
                        | DeluFailure::UnknownDevice
                        | DeluFailure::KeyLost
                ) {
                    Self::dsync_forget_keys(cx);
                }
                let n = &mut self.sync.native;
                // M2 + rate-limit advice: terminal failures never re-arm,
                // 429 holds the backoff and retries at Retry-After, other
                // transient failures back off exponentially.
                if matches!(
                    f,
                    DeluFailure::Revoked
                        | DeluFailure::VaultGone
                        | DeluFailure::ServerWentBack
                        | DeluFailure::UnknownDevice
                        | DeluFailure::UncheckedKey
                        | DeluFailure::RootRefused
                        | DeluFailure::LeftOut
                        | DeluFailure::NewSigner
                        | DeluFailure::KeyLost
                        | DeluFailure::KeyLocked
                ) {
                    n.delu_stopped = true;
                }
                if f == DeluFailure::ServerWentBack {
                    n.delu_returned.clear();
                }
                if matches!(f, DeluFailure::VaultGone) {
                    // H5: clear the dead binding and this vault's sync state
                    // (never library files) so the next Turn on reaches fresh
                    // consent instead of resuming the corpse.
                    let gone_id = prefs::get().delu_vault_id.parse::<VaultId>().ok();
                    let _ = prefs::update(super::dsync::clear_dead_vault_binding);
                    if let Some(vault_id) = gone_id {
                        Self::dsync_forget_state(vault_id, cx);
                    }
                }
                match &e {
                    RoundError::Engine(delu_sync::engine::EngineError::BadState) => {
                        n.delu_debounce = delu_ports::CommitDebounce::default();
                    }
                    _ => {
                        let (at, failures) = super::dsync::retry_edit_at(
                            &f,
                            n.delu_failures,
                            crate::time::now_ms(),
                            n.delu_away,
                        );
                        n.delu_failures = failures;
                        match at {
                            Some(t) => n.delu_debounce.edited(t),
                            None => n.delu_debounce = delu_ports::CommitDebounce::default(),
                        }
                    }
                }
            }
        }
        if self.dsync_went_back() {
            // The device list is part of the stopped screen, and a restart
            // may not have loaded it yet.
            super::ui::ensure_ui(cx);
            self.dsync_refresh_devices(cx);
            self.dsync_server_went_back(EngineCall::ReturnedDevices, cx);
        }
        self.dsync_arm_retry(cx);
        // A round may have pulled a new format.json: re-check the gate once.
        self.epoch_gate_invalidate();
        // The app was left while this round ran: what came after it looked at the disk goes now.
        if std::mem::take(&mut self.sync.native.delu_leave_again) {
            self.dsync_leaving(cx);
        }
        if try_now {
            self.dsync_run_soon(cx);
        }
        self.sync_poke();
        cx.notify();
    }
    /// Arms the debounce wake-up a finished round may have set (a failure's
    /// retry time): native needs nothing (its timer loop watches the
    /// debounce), the web build arms its one-shot timer.
    pub(crate) fn dsync_arm_retry(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_family = "wasm")]
        self.web_arm_debounce(cx);
        #[cfg(not(target_family = "wasm"))]
        let _ = cx;
    }

    /// The app is being left (another window in front, Home, the screen off, the page hidden):
    /// what is on disk and not yet sent goes now. The disk is asked, not the edit timer, and
    /// everything the person wrote must be there already.
    pub(crate) fn dsync_leaving(&mut self, cx: &mut Context<Self>) {
        // A held quit sends for itself: hiding the app must not start a second look.
        if cx.has_global::<crate::app::HeldQuit>() || !self.dsync_may_send(cx) {
            return;
        }
        if self.sync.native.delu_running {
            self.sync.native.delu_leave_again = true;
            return;
        }
        self.dsync_if_unsent(cx, |w, cx| {
            if w.sync.native.delu_running {
                w.sync.native.delu_leave_again = true;
            } else {
                w.dsync_run_soon(cx);
            }
        });
    }

    /// Whether this device has the server's setup password, for the page that says so. Read
    /// when that page is opened, never at start.
    fn dsync_read_password_stored(&mut self, cx: &mut Context<Self>) {
        let Some(server) = super::prefs::server_name(&prefs::get().delu_server_origin()) else {
            return;
        };
        let secrets = self.dsync_secrets_arc(cx);
        cx.spawn(async move |this, cx| {
            let stored = off_ui!(cx, async move {
                secrets
                    .get(&super::dsync::creation_secret_key(&server))
                    .await
                    .is_ok_and(|password| password.is_some())
            })
            .await;
            let _ = this.update(cx, |_, cx| {
                if cx.has_global::<SyncUi>() {
                    cx.global_mut::<SyncUi>().password_stored = stored;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The Sync page was opened: what was only for the last visit is put away.
    pub(crate) fn dsync_page_opened(&mut self, cx: &mut Context<Self>) {
        if cx.has_global::<SyncUi>() {
            let ui = cx.global_mut::<SyncUi>();
            ui.just_in = None;
            ui.server_shown = false;
        }
        if !prefs::get().delu_vault_id.is_empty() {
            self.dsync_read_password_stored(cx);
        }
        // A kept key the keychain would not delete is tried again.
        let p = prefs::get();
        if !p.delu_key_owed.is_empty() {
            let owed = prefs::HalfWay {
                server: p.delu_server_origin(),
                vault: p.delu_key_owed,
                ..prefs::HalfWay::default()
            };
            self.dsync_releaser(cx).release(owed, cx);
        }
        self.dsync_cf_check_version(cx);
        self.dsync_look_for_keyring(cx);
        self.dsync_look(cx);
    }

    /// Finds out whether this system has a keyring, so the sheets can say before sync is
    /// turned on that its key would last only until quit. Reads no secret.
    fn dsync_look_for_keyring(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            // Elsewhere there is always a keychain, and opening this page must not make the
            // store: the git rows read it once it exists.
            let secrets = super::native::shared_secrets_if_opened(cx).or_else(|| {
                crate::delu_settings::keychain_may_be_absent()
                    .then(|| super::native::shared_secrets(cx))
            });
            let Some(look) = secrets.and_then(|secrets| secrets.keyring_look()) else {
                return;
            };
            cx.spawn(async move |this, cx| {
                cx.background_spawn(async move { look() }).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        #[cfg(target_family = "wasm")]
        let _ = cx;
    }

    /// The person did something (a key, a press, a scroll, the Sync page opened): a window in
    /// front looks for changes when the last round started over a minute ago. Nobody there, no
    /// request. Asked for every input event, so the answer "not yet" is one clock read and no
    /// allocation.
    pub(crate) fn dsync_look(&mut self, cx: &mut Context<Self>) {
        // No round has started: nothing here syncs, or the one opening starts is on its way.
        let Some(&LastLook(at)) = cx.try_global::<LastLook>() else {
            return;
        };
        let now = crate::clock::now();
        if now.duration_since(at) <= LOOK_AFTER {
            return;
        }
        cx.set_global(LastLook(now));
        // A round would save what is being written and send half of it. An edit that waits, a
        // server's pause, a spent daily limit and a failed round's next try keep their own times.
        let n = &self.sync.native;
        if self.unsaved
            || self.autosave.is_some()
            || self.reader.editing.is_some()
            || n.delu_running
            || n.delu_waiting
            || n.delu_failed.is_some()
            || n.delu_debounce.pending()
            || self.dsync_effective_root().is_none()
        {
            return;
        }
        self.dsync_run(cx);
    }

    /// A round now, or as soon as git sync, which is running, is done.
    pub(crate) fn dsync_run_soon(&mut self, cx: &mut Context<Self>) {
        if !self.git_running() {
            self.dsync_run(cx);
            return;
        }
        let now = crate::time::now_ms();
        self.sync.native.delu_debounce.committed();
        self.sync
            .native
            .delu_debounce
            .edited(now.saturating_sub(delu_ports::COMMIT_IDLE_MS));
        self.sync_poke();
    }

    /// Whether what is on disk may be sent now: sync is on here, and the server has not asked
    /// for a pause.
    fn dsync_may_send(&self, cx: &App) -> bool {
        cx.try_global::<crate::app::DataRemoved>().is_none()
            && !self.sync.native.delu_waiting
            && self.dsync_effective_root().is_some()
    }

    /// Quitting on a Mac: ends once what is on disk has had its round. `None` when there is
    /// nothing to wait for: no round runs, and none could.
    pub(crate) fn dsync_send_before_quit(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if !self.sync.native.delu_running && !self.dsync_may_send(cx) {
            return None;
        }
        Some(cx.spawn(async move |this, cx| {
            // A round that is running may have looked at the disk before the last edit.
            Self::dsync_round_over(&this, cx).await;
            let Ok(Some(look)) = this.update(cx, |w, cx| {
                w.dsync_may_send(cx).then(|| w.dsync_unsent(cx)).flatten()
            }) else {
                return;
            };
            if look.await && this.update(cx, |w, cx| w.dsync_run(cx)).is_ok() {
                Self::dsync_round_over(&this, cx).await;
            }
        }))
    }

    /// Waits until no round runs in this window.
    async fn dsync_round_over(this: &WeakEntity<Self>, cx: &mut AsyncApp) {
        let (over, ended) = futures::channel::oneshot::channel();
        let mut over = Some(over);
        let Ok(Some(_watch)) = this.update(cx, |w, cx| {
            w.sync.native.delu_running.then(|| {
                cx.observe_self(move |w, _| {
                    if !w.sync.native.delu_running
                        && let Some(over) = over.take()
                    {
                        let _ = over.send(());
                    }
                })
            })
        }) else {
            return;
        };
        let _ = ended.await;
    }

    /// Runs `then` if the files differ from what was last synced.
    pub(crate) fn dsync_if_unsent(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let Some(look) = self.dsync_unsent(cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if look.await {
                let _ = this.update(cx, then);
            }
        })
        .detach();
    }

    /// Looks off the UI thread whether the files differ from what was last synced. A look that
    /// fails counts as a difference, so the round says why.
    fn dsync_unsent(&mut self, cx: &mut Context<Self>) -> Option<Task<bool>> {
        let root = self.dsync_effective_root()?;
        let p = prefs::get();
        let vault_id = p.delu_vault_id.parse::<VaultId>().ok()?;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        Some(cx.spawn(async move |_, cx| {
            let unsent = off_ui!(cx, async move {
                super::dsync::has_unsent(&ports, secrets.as_ref(), &p, &root, vault_id).await
            })
            .await;
            let unsent = unsent.unwrap_or_else(|e| {
                crate::logging::write(&format!("Delu Sync, looking for unsent changes: {e}"));
                true
            });
            unsent && still_tied(vault_id)
        }))
    }

    pub(crate) fn dsync_refresh_devices(&mut self, cx: &mut Context<Self>) {
        self.dsync_load_devices(true, cx);
    }

    /// The devices as last synced, asking the server nothing, for a page that has no list yet.
    fn dsync_list_known_devices(&mut self, cx: &mut Context<Self>) {
        if cx
            .try_global::<SyncUi>()
            .is_none_or(|ui| ui.devices.is_empty())
        {
            self.dsync_load_devices(false, cx);
        }
    }

    fn dsync_load_devices(&mut self, ask_server: bool, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let devices = off_ui!(cx, async move {
                let mut rows = Vec::new();
                let mut rng = platform_random();
                if let Ok(mut client) = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                ) && let Ok(Some(session)) = client.load_session(vault_id).await
                {
                    let own_fp = delu_crypt::device_fingerprint_text(&session.identity.ed_pub());
                    let state = super::dsync::platform_state_store();
                    // The list as last synced, then the entries this device
                    // made itself, which a new device's approval is until a
                    // round has read it back.
                    let mut known = delu_sync::engine::listed_devices(&state, vault_id)
                        .await
                        .unwrap_or_default();
                    known.extend(session.roster.iter().cloned());
                    let server = if ask_server {
                        super::dsync::list_devices(&ports, &session.identity, &config, vault_id)
                            .await
                            .ok()
                    } else {
                        None
                    };
                    rows =
                        super::dsync::device_rows(server, &known, (&own_fp, &config.device_name));
                }
                rows
            })
            .await;
            let _ = this.update(cx, |_w, cx| {
                // The round that opening the app starts gets here before the page was ever
                // drawn: the list is kept for it.
                if !devices.is_empty() && still_tied(vault_id) {
                    super::ui::ensure_ui(cx);
                    cx.global_mut::<SyncUi>().devices = devices;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn dsync_add_begin(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        crate::logging::write("Delu Sync add-device tapped");
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        let ui = cx.global_mut::<SyncUi>();
        if ui.busy {
            return;
        }
        ui.busy = true;
        ui.delu_error = None;
        // The sheet it was asked from, and the invite shown there, stay until
        // the new one exists.
        let (stamp, from) = (ui.poll_gen, ui.sheet);
        cx.spawn(async move |this, cx| {
            let opened = off_ui!(cx, async move {
                let mut rng = platform_random();
                let code = delu_crypt::generate_manual_code(&mut rng)?;
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                )?;
                let session = client
                    .load_session(vault_id)
                    .await?
                    .ok_or(delu_sync::client::ClientError::BadResponse)?;
                let state = super::dsync::platform_state_store();
                let head = delu_sync::engine::approver_head(&state, &session).await?;
                let invite = client.open_pairing(&session).await?;
                let (_hello, approver) = client
                    .start_manual_approver(&session, invite.pairing_id, head, &code)
                    .await?;
                Ok::<_, delu_sync::client::ClientError>((invite, code, approver, head))
            })
            .await;
            match opened {
                Ok((invite, code, approver, head)) => {
                    let cut = 4.min(code.len());
                    let display = format!("{} {}", &code[..cut], &code[cut..]);
                    let _ = this.update(cx, |w, cx| {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        let ctx = PairContext {
                            vault_id: invite.vault_id,
                            pairing_id: invite.pairing_id,
                        };
                        if ui.poll_gen != stamp || ui.sheet != from {
                            w.dsync_end_invite(ctx, InviteEnd::Refused, cx);
                            cx.notify();
                            return;
                        }
                        ui.poll_gen += 1;
                        let stamp = ui.poll_gen;
                        ui.add_end = None;
                        ui.add_by_hand = false;
                        ui.approve_unsure = false;
                        ui.pairing_id_text = invite.pairing_id.to_string();
                        ui.manual_ctx = Some(ctx);
                        ui.invite_head = Some(head);
                        ui.invite = Some(invite);
                        ui.manual_code = display;
                        ui.manual_approver = Some(approver);
                        ui.manual_key = None;
                        ui.join_payload = None;
                        ui.pairing_expiry_ms = (crate::time::now_ms() + INVITE_MS) as i64;
                        ui.sheet = DeluSheet::AddDevice;
                        cx.notify();
                        w.dsync_add_poll(stamp, cx);
                    });
                }
                Err(e) => {
                    crate::logging::write(&format!("Delu Sync add-device failed: {e}"));
                    let _ = this.update(cx, |w, cx| {
                        // This device may be the one that owes the key: then
                        // it is its own Recover to finish.
                        let why = match w.dsync_stop() {
                            Some(owed @ DeluFailure::KeyOwed { .. })
                                if super::dsync::refused_for_recover(&e) =>
                            {
                                owed
                            }
                            _ => super::dsync::failure_of_client(&e, false),
                        };
                        let sentence = why.sentence(&prefs::get().delu_host());
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        if ui.poll_gen == stamp && ui.sheet == from {
                            ui.delu_error = Some(sentence.clone());
                            w.show_toast_kind(crate::ui::ToastKind::Error, &sentence, cx);
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Polls the pairing session (QR join, then manual PAKE) while the sheet
    /// is up. Bounded by the sheet closing or the code expiring; no timer runs
    /// at rest, and a finished poll loop never wakes again.
    fn dsync_add_poll(&mut self, stamp: u64, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let mut invite = this
                .update(cx, |_w, cx| cx.global_mut::<SyncUi>().invite.take())
                .ok()
                .flatten();
            let mut approver = this
                .update(cx, |_w, cx| {
                    cx.global_mut::<SyncUi>().manual_approver.take()
                })
                .ok()
                .flatten();
            let mut manual_key: Option<Vec<u8>> = None;
            // The line that says the server cannot be asked, while it cannot.
            let mut unheard = false;
            // What this invite's answers may change: nothing, once the sheet
            // has gone on to another.
            let current = move |cx: &App| cx.global::<SyncUi>().poll_gen == stamp;
            loop {
                let (alive, expired) = this
                    .update(cx, |_w, cx| {
                        let (gen_ok, sheet_ok, expired) = {
                            let ui = cx.global::<SyncUi>();
                            (
                                ui.poll_gen == stamp,
                                ui.sheet == DeluSheet::AddDevice,
                                ui.pairing_expiry_ms > 0
                                    && crate::time::now_ms() as i64 > ui.pairing_expiry_ms,
                            )
                        };
                        // Re-render each tick so the countdown text steps (M1).
                        cx.notify();
                        (gen_ok && sheet_ok && invite.is_some(), expired)
                    })
                    .unwrap_or((false, false));
                if !alive {
                    break;
                }
                if expired {
                    let _ = this.update(cx, |_w, cx| {
                        cx.global_mut::<SyncUi>().add_end = Some(AddEnd::TimeUp);
                        cx.notify();
                    });
                    // `alive` was just read: this is still the invite shown.
                    break;
                }
                let ctx = PairContext {
                    vault_id,
                    pairing_id: invite.as_ref().expect("checked above").pairing_id,
                };
                let tick_ports = ports.clone();
                let tick_secrets = secrets.clone();
                let tick_config = config.clone();
                let tick_invite = invite.take();
                let tick_key = manual_key.clone();
                let has_approver = approver.is_some();
                let (outcome, back_invite) = off_ui!(cx, async move {
                    let mut rng = platform_random();
                    let outcome = async {
                        let mut client = Client::try_new(
                            tick_ports.http.as_ref(),
                            tick_secrets.as_ref(),
                            &tick_ports.clock,
                            tick_config.clone(),
                            &mut rng,
                        )?;
                        let session = client
                            .load_session(vault_id)
                            .await?
                            .ok_or(delu_sync::client::ClientError::BadResponse)?;
                        // Typed-code PAKE only (L9). `WrongState` is the
                        // step not having arrived yet.
                        if has_approver && tick_key.is_none() {
                            match client.poll_manual_msg_a(&session, ctx).await {
                                Ok(msg_a) => return Ok(Tick::MsgA(msg_a)),
                                Err(ClientError::Ended(why)) => return Ok(Tick::ended(why)),
                                Err(ClientError::WrongState(_)) => {}
                                Err(e) => return Err(e),
                            }
                        }
                        if let Some(key) = &tick_key {
                            let mut arr = [0u8; 32];
                            if key.len() == 32 {
                                arr.copy_from_slice(key);
                            }
                            match client.poll_manual_join(&session, ctx, &arr).await {
                                Ok(payload) => return Ok(Tick::Found(payload)),
                                Err(ClientError::Ended(why)) => return Ok(Tick::ended(why)),
                                Err(ClientError::WrongState(_)) => {}
                                // A message this version cannot read says
                                // nothing about the digits.
                                Err(ClientError::Crypto(delu_crypt::Error::UnknownVersion(_))) => {
                                    let _ = client.refuse_invite(&session, ctx).await;
                                    return Ok(Tick::Ended(AddEnd::Newer));
                                }
                                // Sealed with other digits: one try, and the
                                // invite is over for both.
                                Err(ClientError::Crypto(_)) => {
                                    let _ = client.end_wrong_digits(&session, ctx).await;
                                    return Ok(Tick::Ended(AddEnd::Digits));
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        Ok(Tick::Waiting)
                    }
                    .await;
                    (outcome, tick_invite)
                })
                .await;
                invite = back_invite;
                if !this.update(cx, |_w, cx| current(cx)).unwrap_or(false) {
                    break;
                }
                if outcome.is_ok() && std::mem::take(&mut unheard) {
                    let _ = this.update(cx, |_w, cx| {
                        cx.global_mut::<SyncUi>().delu_error = None;
                        cx.notify();
                    });
                }
                match outcome {
                    Ok(Tick::Found(payload)) => {
                        let _ = this.update(cx, |w, cx| {
                            let ui = cx.global_mut::<SyncUi>();
                            ui.join_payload = Some(payload);
                            ui.invite = invite.take();
                            ui.manual_approver = approver.take();
                            ui.manual_key = manual_key.clone();
                            cx.notify();
                            if let Some(key) = manual_key.take() {
                                w.dsync_add_watch(ctx, key, stamp, cx);
                            }
                        });
                        return;
                    }
                    Ok(Tick::MsgA(msg_a)) => {
                        if let Some(app) = approver.take() {
                            match app.finish(&msg_a) {
                                Ok(key) => manual_key = Some(key.to_vec()),
                                // A message no digit exchange can use.
                                Err(_) => {
                                    let _ = this.update(cx, |w, cx| {
                                        cx.global_mut::<SyncUi>().add_end = Some(AddEnd::Digits);
                                        w.dsync_end_invite(ctx, InviteEnd::Digits, cx);
                                        cx.notify();
                                    });
                                    break;
                                }
                            }
                        }
                    }
                    Ok(Tick::Waiting) => {}
                    Ok(Tick::Ended(end)) => {
                        let _ = this.update(cx, |_w, cx| {
                            cx.global_mut::<SyncUi>().add_end = Some(end);
                            cx.notify();
                        });
                        break;
                    }
                    Err(e) => {
                        let f = super::dsync::failure_of_client(&e, false);
                        if matches!(f, DeluFailure::Expired) {
                            let _ = this.update(cx, |_w, cx| {
                                cx.global_mut::<SyncUi>().add_end = Some(AddEnd::TimeUp);
                                cx.notify();
                            });
                            break;
                        }
                        unheard = true;
                        let _ = this.update(cx, |_w, cx| {
                            cx.global_mut::<SyncUi>().delu_error =
                                Some(super::invite_ui::says(Doing::Adding, &e));
                            cx.notify();
                        });
                    }
                }
                let _ = cx.background_executor().timer(Duration::from_secs(2)).await;
            }
            let _ = this.update(cx, |_w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.poll_gen == stamp {
                    if ui.invite.is_none() {
                        ui.invite = invite.take();
                    }
                    if ui.manual_approver.is_none() {
                        ui.manual_approver = approver.take();
                    }
                    if ui.manual_key.is_none() {
                        ui.manual_key = manual_key.take();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn dsync_approve(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        if ui.busy {
            return;
        }
        let Some(payload) = ui.join_payload.clone() else {
            return;
        };
        let invite = ui.invite.take();
        let manual_key = ui.manual_key.clone();
        // The one the new device was shown: a round since may have moved on.
        let head = ui.invite_head;
        let manual_ctx = ui
            .manual_ctx
            .or_else(|| ui.manual_approver.as_ref().map(|a| a.ctx()));
        let joining = SharedString::from(payload.device_name.clone());
        ui.busy = true;
        ui.delu_error = None;
        let stamp = ui.poll_gen;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let approved = async {
                    let mut rng = platform_random();
                    let mut client = Client::try_new(
                        ports.http.as_ref(),
                        secrets.as_ref(),
                        &ports.clock,
                        config,
                        &mut rng,
                    )?;
                    let mut session = client
                        .load_session(vault_id)
                        .await?
                        .ok_or(delu_sync::client::ClientError::BadResponse)?;
                    if let (Some(key), Some(ctx), Some(head)) = (&manual_key, manual_ctx, head) {
                        let mut arr = [0u8; 32];
                        if key.len() == 32 {
                            arr.copy_from_slice(key);
                        }
                        client
                            .approve_manual(&mut session, ctx, &arr, &payload, head)
                            .await?;
                    } else {
                        // Typed-code only (L9): no QR wrap path remains.
                        return Err(delu_sync::client::ClientError::WrongState(
                            "no pairing in progress",
                        ));
                    }
                    Ok::<(), delu_sync::client::ClientError>(())
                }
                .await;
                (approved, invite)
            })
            .await;
            let (result, invite_back) = result;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                if ui.poll_gen != stamp {
                    // Added all the same: the list is read again.
                    w.dsync_refresh_devices(cx);
                    return;
                }
                let code = match &result {
                    Err(ClientError::Rejected { code, .. }) => Some(code.as_str()),
                    _ => None,
                };
                match (&result, code) {
                    (Ok(()), _) => {
                        ui.sheet = DeluSheet::None;
                        ui.join_payload = None;
                        ui.manual_approver = None;
                        ui.manual_key = None;
                        ui.poll_gen += 1;
                        ui.just_in = Some(joining);
                        cx.notify();
                        w.dsync_refresh_devices(cx);
                        w.dsync_run(cx);
                    }
                    // The new device stopped, or the time ran out, just before.
                    (_, Some("not_found" | "gone")) => {
                        let otherwise = if code == Some("gone") {
                            AddEnd::TimeUp
                        } else {
                            AddEnd::Stopped
                        };
                        w.dsync_add_ended(otherwise, cx);
                    }
                    // An earlier press did it, and its answer was lost.
                    (_, Some("invalid_state")) => w.dsync_add_was_added(cx),
                    (Err(e), _) => {
                        ui.invite = invite_back;
                        ui.approve_unsure |= super::invite_ui::passing(e);
                        ui.delu_error = Some(super::invite_ui::says(Doing::Adding, e));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn dsync_copy_pairing(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let text = super::dsync::pairing_text(
            &p.delu_server_origin(),
            &p.delu_vault_id,
            &cx.global::<SyncUi>().pairing_id_text,
        );
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.show_toast("Invite copied", cx);
    }

    pub(crate) fn dsync_join_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::Join;
        // Pairing is by typed code only (owner decision): the form is the join.
        ui.join_phase = JoinPhase::Form;
        ui.delu_error = None;
        ui.join_by_hand = false;
        ui.join_host = None;
        ui.join_naming = false;
        ui.invite_wrong = false;
        let device = ui.device.clone();
        let server = ui.delu_server_own.clone();
        let spent = [
            ui.delu_invite.clone(),
            ui.delu_vault.clone(),
            ui.delu_pairing.clone(),
            ui.delu_code.clone(),
        ];
        // A new attempt starts empty: the last one's ids and code are spent.
        for field in spent {
            field.update(cx, |f, cx| f.set_text("", cx));
        }
        server.update(cx, |f, cx| {
            f.name = Some("Server address".into());
            cx.notify();
        });
        // A name to start with, which can be changed before joining.
        if device.read(cx).text.trim().is_empty() {
            device.update(cx, |f, cx| f.set_text(&prefs::default_device(), cx));
        }
        cx.notify();
    }

    /// Test-only sheet opener for the render tests (mockup sections 1-8):
    /// `which` 0 the address sheet, 1 recovery, 3 add-show, 4 add-approve,
    /// 5 join-form, 7 join-waiting, 9 recover-form,
    /// 10 recover-working, 12 remove, 13 delete,
    /// 14 consent-after-join, 15 consent-after-recover, 18 start over,
    /// 27 keep-these-devices, 28 delete with the key, 29 start over with the key,
    /// 30 a delete running, before the copy is kept, 31 delete the old copy, 32 the sheet of
    /// 29 once the typed key has been asked about.
    #[cfg(any(test, feature = "debug-api"))]
    pub(crate) fn dsync_show_for_test(&mut self, cx: &mut Context<Self>, which: u8) {
        use delu_crypt::device_fingerprint_text;
        let ui = cx.global_mut::<SyncUi>();
        ui.delu_error = None;
        ui.busy = false;
        ui.checking = false;
        ui.secret_wanted = false;
        ui.add_end = None;
        ui.add_by_hand = false;
        ui.join_by_hand = false;
        ui.join_host = None;
        ui.join_naming = false;
        ui.invite_wrong = false;
        // A sheet the app can open with no server answer is opened as the app
        // opens it; the others are given what an answer would have filled.
        match which {
            0 => return self.dsync_setup_open(cx),
            // The key and the Library ID are made here.
            1 => {
                let server = prefs::get().delu_server_origin();
                self.dsync_keep_half(server, false, cx);
                return self.dsync_key_open(cx);
            }
            3 => {
                ui.sheet = DeluSheet::AddDevice;
                ui.join_payload = None;
                ui.manual_code = "4829 1357".into();
                ui.pairing_id_text = "3F8A9H3F7K2Q4M9X8T3A".into();
                ui.pairing_expiry_ms = crate::time::now_ms() as i64 + 9 * 60 * 1000;
            }
            4 => {
                ui.sheet = DeluSheet::AddDevice;
                ui.join_payload = Some(delu_crypt::JoinPayload {
                    ed_public: [3u8; 32],
                    x25519_public: [4u8; 32],
                    wrap_signature: [0u8; 64],
                    ephemeral_public: [5u8; 32],
                    device_name: "Pixel 9".into(),
                });
            }
            5 => return self.dsync_join_open(cx),
            // The drawing's join sheet by hand, one character short.
            6 => {
                self.dsync_join_open(cx);
                let ui = cx.global_mut::<SyncUi>();
                ui.join_by_hand = true;
                let filled = [
                    (ui.delu_server_own.clone(), "https://sync.example.com"),
                    (ui.delu_vault.clone(), "7K2Q 4M9X 8T3A 6BPD K5R9 2W7C 9H"),
                    (ui.delu_pairing.clone(), "3F8A 0DVN YQ51 HZ6E 4RTC W9KJ 2"),
                    (ui.delu_code.clone(), "4829 1357"),
                ];
                for (field, text) in filled {
                    field.update(cx, |f, cx| f.set_text(text, cx));
                }
            }
            // And after a paste.
            22 => {
                self.dsync_join_open(cx);
                let p = prefs::get();
                let server = if p.delu_vault_origin.trim().is_empty() {
                    "https://sync.example.com".to_owned()
                } else {
                    p.delu_server_origin()
                };
                self.dsync_invite_pasted(
                    &super::dsync::pairing_text(
                        &server,
                        "7K2Q4M9X8T3A6BPDK5R92W7C9H",
                        "3F8A0DVNYQ51HZ6E4RTCW9KJ2G",
                    ),
                    cx,
                );
                let code = cx.global::<SyncUi>().delu_code.clone();
                code.update(cx, |f, cx| f.set_text("4829 1357", cx));
            }
            20 => {
                ui.sheet = DeluSheet::AddDevice;
                ui.join_payload = None;
                ui.add_by_hand = true;
                ui.manual_code = "4829 1357".into();
                ui.pairing_id_text = "3F8A0DVNYQ51HZ6E4RTCW9KJ2G".into();
                ui.pairing_expiry_ms = crate::time::now_ms() as i64 + 9 * 60 * 1000;
            }
            21 => {
                ui.sheet = DeluSheet::AddDevice;
                ui.join_payload = None;
                ui.add_end = Some(AddEnd::Digits);
                ui.manual_code = "4829 1357".into();
            }
            7 => {
                ui.sheet = DeluSheet::Join;
                ui.join_phase = JoinPhase::Waiting(device_fingerprint(&[3u8; 32]));
            }
            // The "Use key" sheet: the paste box or the key alone, as this
            // device knows its server or not; 23 filled by a paste, 24 by hand.
            9 => return self.dsync_recover_open(cx),
            23 | 25 | 26 => {
                self.dsync_recover_open(cx);
                let p = prefs::get();
                let server = if p.delu_vault_origin.trim().is_empty() {
                    "https://sync.example.com".to_owned()
                } else {
                    p.delu_server_origin()
                };
                let key = delu_crypt::RecoveryKey::from_bytes([7; 16]).to_string();
                let page = super::recovery_page::Page {
                    server: &server,
                    library: "7K2Q4M9X8T3A6BPDK5R92W7C9H",
                    // 25 and 26: a key that does not read; 26 has it shown.
                    key: if which == 23 { &key } else { &key[..20] },
                };
                self.dsync_recover_pasted(&page.file(), cx);
                if which == 26 {
                    let field = cx.global::<SyncUi>().delu_recovery.clone();
                    field.update(cx, |f, cx| {
                        f.shown = true;
                        cx.notify();
                    });
                }
                return;
            }
            24 => {
                self.dsync_recover_open(cx);
                cx.global_mut::<SyncUi>().recover_by_hand = true;
            }
            10 => {
                self.dsync_recover_open(cx);
                cx.global_mut::<SyncUi>().recover_phase = RecoverPhase::Working;
            }
            12 => {
                ui.sheet = DeluSheet::RemoveDevice;
                ui.remove_target = Some(super::dsync::ServerDevice {
                    fingerprint: device_fingerprint_text(&[7u8; 32]),
                    name: "Pixel 9".into(),
                    added_ms: Some(crate::time::now_ms().saturating_sub(3 * 86_400_000)),
                    is_own: false,
                });
                ui.remove_unlisted = Some(Vec::new());
            }
            // The last step, after a join and after a recovery.
            14 | 15 => {
                ui.sheet = DeluSheet::Consent;
                ui.consent_return = if which == 14 { 1 } else { 2 };
                ui.join_checking = false;
                ui.join_preview = Some(delu_sync::engine::JoinPreview {
                    same: 9,
                    differ: 3,
                    ..Default::default()
                });
            }
            16 => {
                self.dsync_setup_open(cx);
                super::setup_ui::ask_password(cx.global_mut::<SyncUi>(), None);
            }
            18 => return self.dsync_start_over_open(cx),
            // The Use key sheet after the key opened, and its delete step.
            27 | 28 | 30 => {
                self.dsync_recover_open(cx);
                let ui = cx.global_mut::<SyncUi>();
                let device = |byte: u8, name: Option<&str>, days: i64, can_stay: bool| {
                    delu_sync::client::RecoverableDevice {
                        fingerprint: device_fingerprint_text(&[byte; 32]),
                        name: name.map(str::to_owned),
                        added_ms: grace_from_now() - super::model::GRACE_MS - days * 86_400_000,
                        entry: can_stay.then(|| delu_sync::manifest::RosterEntry {
                            fingerprint: device_fingerprint_text(&[byte; 32]),
                            ed_pub: String::new(),
                            x25519_pub: String::new(),
                            name: String::new(),
                            scope: "admin".into(),
                            wrap_sig: String::new(),
                            extra: Default::default(),
                        }),
                    }
                };
                ui.found = Some(delu_sync::client::Recoverable {
                    devices: Some(vec![
                        device(7, Some("Pixel 9"), 40, true),
                        device(8, Some("Work laptop"), 12, true),
                        device(9, None, 1, false),
                    ]),
                    deleting: (which == 30).then(|| delu_sync::client::Deleting {
                        purge_after_ms: grace_from_now(),
                        by_key: true,
                    }),
                });
                ui.recover_phase = if which == 28 {
                    RecoverPhase::Delete
                } else {
                    RecoverPhase::Choose
                };
            }
            29 => return self.dsync_key_start_over_open(cx),
            31 => return self.dsync_old_copy_sheet(VaultId::from_bytes([5; 16]), cx),
            // A made-up key and the date a server would answer with.
            32 => {
                self.dsync_key_start_over_open(cx);
                let ui = cx.global_mut::<SyncUi>();
                ui.delete_at = Some(grace_from_now());
                let key = ui.delu_recovery.clone();
                key.update(cx, |f, cx| {
                    f.set_text("B4XE-0N7T-QG2V-93KA-ZD5H-R8YM-1CPJ", cx);
                });
            }
            17 => {
                ui.sheet = DeluSheet::None;
                ui.devices = vec![
                    super::dsync::ServerDevice {
                        fingerprint: device_fingerprint_text(&[7u8; 32]),
                        name: "android".into(),
                        added_ms: Some(crate::time::now_ms().saturating_sub(3 * 86_400_000)),
                        is_own: true,
                    },
                    super::dsync::ServerDevice {
                        fingerprint: device_fingerprint_text(&[9u8; 32]),
                        name: "Studio Mac".into(),
                        added_ms: Some(crate::time::now_ms().saturating_sub(3 * 86_400_000)),
                        is_own: false,
                    },
                ];
            }
            _ => {
                ui.sheet = DeluSheet::DeleteVault;
            }
        }
        cx.notify();
    }

    pub(super) fn dsync_join_submit(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let Some((vault_id, pairing_id, code)) = self.dsync_join_typed(cx) else {
            return;
        };
        cx.global_mut::<SyncUi>().invite_wrong = false;
        if !self.dsync_commit_server(cx) {
            return;
        }
        let origin = prefs::get().delu_server_origin();
        let ui = cx.global_mut::<SyncUi>();
        if delu_sync::qr::validate_server_origin(origin.trim_end_matches('/')).is_err() {
            ui.delu_error = Some(super::setup_ui::NOT_HTTPS.to_owned());
            cx.notify();
            return;
        }
        ui.busy = true;
        ui.delu_error = None;
        cx.global_mut::<SyncUi>().poll_gen += 1;
        let stamp = cx.global::<SyncUi>().poll_gen;
        let root = self.sync_library_root();
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        let device_name = prefs::get().device_name();
        cx.spawn(async move |this, cx| {
            let joined = off_ui!(cx, async move {
                let mut rng = platform_random();
                // New keys each join: a removed device's keys stay out.
                let identity = DeviceIdentity::generate(&mut rng)?;
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                let progress = client
                    .join_manual(vault_id, pairing_id, &code, &identity, &device_name)
                    .await?;
                Ok::<_, delu_sync::client::ClientError>((identity, progress))
            })
            .await;
            match joined {
                Ok((identity, progress)) => {
                    let _ = this.update(cx, |w, cx| {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        if ui.poll_gen == stamp {
                            ui.join_phase =
                                JoinPhase::Waiting(device_fingerprint(&identity.ed_pub()));
                        }
                        cx.notify();
                        // Left while asking: the loop's first look says so to
                        // the other device.
                        w.dsync_join_collect(identity, progress, stamp, root, cx);
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |_w, cx| {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        if ui.poll_gen == stamp {
                            ui.delu_error = Some(super::invite_ui::says(Doing::Asking, &e));
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn dsync_join_collect(
        &mut self,
        identity: DeviceIdentity,
        progress: delu_sync::client::ManualJoinProgress,
        stamp: u64,
        root: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let (mut identity, mut progress) = (identity, progress);
            // Nothing is collected once the invite's time is over.
            let until = crate::time::now_ms() + INVITE_MS;
            let alive = |this: &WeakEntity<Workspace>, cx: &mut AsyncApp| {
                this.update(cx, |_w, cx| {
                    let ui = cx.global::<SyncUi>();
                    ui.poll_gen == stamp && ui.sheet == DeluSheet::Join
                })
                .unwrap_or(false)
            };
            // Tells the other device: no key is sent to a wait that was left.
            let leave = |progress: delu_sync::client::ManualJoinProgress, cx: &mut AsyncApp| {
                let (ports, secrets, config) = (ports.clone(), secrets.clone(), config.clone());
                off_ui!(cx, async move {
                    let mut rng = platform_random();
                    if let Ok(mut client) = Client::try_new(
                        ports.http.as_ref(),
                        secrets.as_ref(),
                        &ports.clock,
                        config,
                        &mut rng,
                    ) {
                        let _ = client.leave_invite(&progress).await;
                    }
                })
            };
            let mut unheard = false;
            loop {
                if !alive(&this, cx) {
                    leave(progress, cx).await;
                    break;
                }
                let tick_ports = ports.clone();
                let tick_secrets = secrets.clone();
                let tick_config = config.clone();
                let (result, back_progress, back_identity) = off_ui!(cx, async move {
                    let mut rng = platform_random();
                    let result = match Client::try_new(
                        tick_ports.http.as_ref(),
                        tick_secrets.as_ref(),
                        &tick_ports.clock,
                        tick_config,
                        &mut rng,
                    ) {
                        Ok(mut client) => client.collect_manual(&progress, &identity).await,
                        Err(e) => Err(e),
                    };
                    (result, progress, identity)
                })
                .await;
                progress = back_progress;
                identity = back_identity;
                // An answer that lands after Cancel binds nothing.
                if !alive(&this, cx) {
                    leave(progress, cx).await;
                    break;
                }
                match result {
                    Ok(session) => {
                        let vault_id = session.vault_id;
                        let _ = this.update(cx, |w, cx| {
                            // What stopped the device this was is over.
                            w.dsync_turn_off(cx);
                            // M5: bind the vault, then consent on this device
                            // before anything uploads (the first round waits
                            // for acceptance in dsync_consent_confirm).
                            let origin = prefs::get().delu_server_origin();
                            let releaser = w.dsync_releaser(cx);
                            let mut half = None;
                            let _ = prefs::update(|q| {
                                if let Some(r) = &root {
                                    q.delu_root = r.to_string_lossy().into_owned();
                                }
                                q.delu_vault_id = vault_id.to_string();
                                q.delu_vault_origin = origin;
                                q.delu_last_sync_secs = 0;
                                q.delu_enabled = false;
                                q.delu_consent_pending = 1;
                                q.delu_starting_over.clear();
                                q.delu_newer_missing = false;
                                half = super::setup_ui::end_half(q);
                            });
                            if let Some(half) = half {
                                releaser.release(half, cx);
                            }
                            w.dsync_ask_first_sync(1, cx);
                        });
                        return;
                    }
                    Err(ClientError::Pending) => {
                        if std::mem::take(&mut unheard) {
                            let _ = this.update(cx, |_w, cx| {
                                cx.global_mut::<SyncUi>().delu_error = None;
                                cx.notify();
                            });
                        }
                    }
                    // A lost answer is not an end: the other device can still
                    // add this one.
                    Err(e) if super::invite_ui::passing(&e) && crate::time::now_ms() < until => {
                        unheard = true;
                        let _ = this.update(cx, |_w, cx| {
                            cx.global_mut::<SyncUi>().delu_error =
                                Some(super::invite_ui::says(Doing::Waiting, &e));
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        // An invite the other side ended, or that ran out,
                        // is spent: the form starts again without it.
                        let spent = matches!(e, ClientError::Ended(_))
                            || matches!(
                                &e,
                                ClientError::Rejected { code, .. }
                                    if code == "gone" || code == "not_found"
                            );
                        let _ = this.update(cx, |w, cx| {
                            if spent {
                                w.dsync_invite_clear(cx);
                                let code = cx.global::<SyncUi>().delu_code.clone();
                                code.update(cx, |f, cx| f.set_text("", cx));
                            }
                            let ui = cx.global_mut::<SyncUi>();
                            ui.invite_wrong = false;
                            ui.delu_error = Some(super::invite_ui::says(Doing::Waiting, &e));
                            ui.join_phase = JoinPhase::Form;
                            cx.notify();
                        });
                        // Given up on an invite that may still be live.
                        if !spent {
                            leave(progress, cx).await;
                        }
                        return;
                    }
                }
                let _ = cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    /// "Delete the old copy": uses the new one first where "Start over" with the recovery key
    /// did not get that far, then offers the delete.
    pub(super) fn dsync_old_copy_delete(&mut self, cx: &mut Context<Self>) {
        self.dsync_use_new_copy(true, cx);
    }

    /// "Finish" where the old copy is still there: uses the new one and leaves the old one its
    /// own row.
    pub(super) fn dsync_old_copy_finish(&mut self, cx: &mut Context<Self>) {
        self.dsync_use_new_copy(false, cx);
    }

    /// Uses the new copy where it was made, then with `delete` offers to delete the old one.
    /// Where no new copy was made, "Start over" begins again.
    fn dsync_use_new_copy(&mut self, delete: bool, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(old_id) = p.delu_old_copy.parse::<VaultId>() else {
            return;
        };
        // Nothing left to carry on from: this device uses the new copy already.
        let Ok(new_id) = p.delu_starting_over.parse::<VaultId>() else {
            self.dsync_old_copy_sheet(old_id, cx);
            return;
        };
        if cx.global::<SyncUi>().busy {
            return;
        }
        cx.global_mut::<SyncUi>().busy = true;
        let root = self.sync_library_root();
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let made = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                Ok::<_, delu_sync::client::ClientError>(
                    client.finish_pending(new_id).await?.is_some(),
                )
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                cx.global_mut::<SyncUi>().busy = false;
                match made {
                    Ok(true) => {
                        w.dsync_bind_new(new_id, root, cx);
                        Self::dsync_forget_state(old_id, cx);
                        if delete {
                            w.dsync_old_copy_sheet(old_id, cx);
                        }
                    }
                    Ok(false) => {
                        let _ = prefs::update(|q| {
                            q.delu_starting_over.clear();
                            q.delu_old_copy.clear();
                        });
                        w.dsync_discard_prepared(new_id, None, cx);
                        w.dsync_key_start_over_open(cx);
                    }
                    Err(e) => {
                        let why = super::dsync::failure_of_client(&e, false);
                        w.show_toast_kind(
                            crate::ui::ToastKind::Error,
                            &why.sentence(&prefs::get().delu_host()),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The sheet that deletes the old copy with its key, and does nothing else.
    fn dsync_old_copy_sheet(&mut self, old_id: VaultId, cx: &mut Context<Self>) {
        self.dsync_recover_open(cx);
        let ui = cx.global_mut::<SyncUi>();
        ui.old_copy = Some(old_id);
        let library = ui.delu_vault.clone();
        library.update(cx, |f, cx| f.set_text(&old_id.to_string(), cx));
    }

    /// Finds which devices the open sheet's removal would leave without the
    /// new key, to name them before the press.
    pub(super) fn dsync_remove_check(&mut self, cx: &mut Context<Self>) {
        let Some(target) = cx.global::<SyncUi>().remove_target.clone() else {
            return;
        };
        let p = prefs::get();
        let (Some(root), Ok(vault_id)) = (
            self.dsync_effective_root(),
            p.delu_vault_id.parse::<VaultId>(),
        ) else {
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let gone = target.fingerprint.clone();
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let state = super::dsync::platform_state_store();
                super::dsync::engine_call(
                    &ports,
                    secrets.as_ref(),
                    &state,
                    &p,
                    &root,
                    vault_id,
                    EngineCall::Unlisted(vec![gone]),
                )
                .await
            })
            .await;
            let _ = this.update(cx, |_w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.remove_target.as_ref() != Some(&target) {
                    return;
                }
                let unlisted = result
                    .unwrap_or_else(|e| {
                        crate::logging::write(&format!("Delu Sync, device check: {e}"));
                        Vec::new()
                    })
                    .into_iter()
                    .map(|device| {
                        let name = ui
                            .devices
                            .iter()
                            .find(|d| d.fingerprint == device.fingerprint && !d.name.is_empty())
                            .map_or_else(
                                || super::dsync::fingerprint_display(&device.fingerprint),
                                |d| d.name.clone(),
                            );
                        RemovedDevice { name, ..device }
                    })
                    .collect();
                ui.remove_unlisted = Some(unlisted);
                cx.notify();
            });
        })
        .detach();
    }

    fn dsync_remove_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(target) = cx.global::<SyncUi>().remove_target.clone() else {
            return;
        };
        if cx.global::<SyncUi>().busy || self.sync.native.delu_running || self.git_running() {
            return;
        }
        let p = prefs::get();
        let (Some(root), Ok(vault_id)) = (
            self.dsync_effective_root(),
            p.delu_vault_id.parse::<VaultId>(),
        ) else {
            return;
        };
        if !self.flush_inner(true, cx) {
            return;
        }
        cx.global_mut::<SyncUi>().busy = true;
        self.sync.native.delu_running = true;
        self.sync.status = Status::Syncing;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let at = super::ui::now_secs_pub();
        let chosen = target.fingerprint.clone();
        // The device asked for, and those the sheet named with it.
        let mut gone = vec![RemovedDevice {
            fingerprint: target.fingerprint,
            name: target.name,
        }];
        gone.extend(
            cx.global::<SyncUi>()
                .remove_unlisted
                .iter()
                .flatten()
                .cloned(),
        );
        cx.spawn(async move |this, cx| {
            let (round, removed) = off_ui!(cx, async move {
                // A round first: it publishes the device list the others
                // check the removal against. One that cannot finish does not
                // stop the removal.
                let round = super::dsync::run_round(
                    &ports,
                    secrets.as_ref(),
                    &p,
                    &root,
                    vault_id,
                    false,
                    &|_| {},
                )
                .await;
                let state = super::dsync::platform_state_store();
                let removed = super::dsync::engine_call(
                    &ports,
                    secrets.as_ref(),
                    &state,
                    &p,
                    &root,
                    vault_id,
                    EngineCall::Remove(gone),
                )
                .await;
                (round, removed)
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                w.dsync_round_done(round, at, cx);
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                match removed {
                    Ok(went) => {
                        ui.sheet = DeluSheet::None;
                        ui.remove_target = None;
                        w.dsync_say_signed_out(&went, &[chosen], cx);
                        w.dsync_refresh_devices(cx);
                        // Publishes the list without it, under the new key.
                        w.dsync_run(cx);
                    }
                    Err(e) => {
                        let f = super::dsync::failure_of_engine(&e);
                        ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens "Delete the synced copy?" and asks the server which date a delete would have.
    /// Until it answers, or if it cannot, the sheet counts from this device's clock.
    pub(super) fn dsync_delete_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::DeleteVault;
        ui.delu_error = None;
        ui.delete_at = None;
        let stamp = ui.poll_gen;
        cx.notify();
        let Ok(vault_id) = prefs::get().delu_vault_id.parse::<VaultId>() else {
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let date = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                )
                .ok()?;
                let session = client.load_session(vault_id).await.ok()??;
                super::dsync::delete_date(&ports, &session.identity, &config, vault_id)
                    .await
                    .ok()
            })
            .await;
            let _ = this.update(cx, |_w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.sheet == DeluSheet::DeleteVault && ui.poll_gen == stamp {
                    ui.delete_at = date;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn dsync_delete_confirm(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        cx.global_mut::<SyncUi>().busy = true;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                )?;
                let session = client
                    .load_session(vault_id)
                    .await?
                    .ok_or(delu_sync::client::ClientError::BadResponse)?;
                super::dsync::delete_vault(&ports, &session.identity, &config, vault_id).await
            })
            .await;
            let _ = this.update(cx, |_w, cx| match result {
                Ok(purge_after_ms) => {
                    let delete_f = {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        ui.sheet = DeluSheet::None;
                        ui.delu_delete.clone()
                    };
                    delete_f.update(cx, |f, cx| f.set_text("", cx));
                    let _ = prefs::update(|q| {
                        q.delu_enabled = false;
                        q.delu_deleting = true;
                        q.delu_delete_at = purge_after_ms;
                        q.delu_delete_by_key = false;
                        q.delu_stop = None;
                        q.delu_starting_over.clear();
                    });
                    cx.notify();
                }
                Err(f) => {
                    let ui = cx.global_mut::<SyncUi>();
                    ui.busy = false;
                    ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn dsync_cancel_delete(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        if p.delu_vault_id.trim().is_empty() {
            self.dsync_clear_dead_vault();
            cx.notify();
            return;
        }
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            self.dsync_clear_dead_vault();
            cx.notify();
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                    let mut rng = platform_random();
                    let mut client = Client::try_new(
                        ports.http.as_ref(),
                        secrets.as_ref(),
                        &ports.clock,
                        config.clone(),
                        &mut rng,
                    )?;
                    let session = client
                        .load_session(vault_id)
                        .await?
                        .ok_or(delu_sync::client::ClientError::BadResponse)?;
                    super::dsync::cancel_delete(&ports, &session.identity, &config, vault_id).await
                })
                .await;
            let _ = this.update(cx, |w, cx| match result {
                _ if !still_tied(vault_id) => {}
                Ok(()) => {
                    let _ = prefs::update(|q| {
                        q.delu_deleting = false;
                        q.delu_delete_at = 0;
                        q.delu_delete_by_key = false;
                        q.delu_stop = None;
                    });
                    w.sync.native.delu_stopped = false;
                    w.sync.native.delu_failed = None;
                    w.sync_poke();
                    cx.notify();
                }
                Err(f) => {
                    match f {
                        // H1: purged/unreachable — clear the dead binding.
                        DeluFailure::Expired
                        | DeluFailure::Revoked
                        | DeluFailure::VaultGone => {
                            w.dsync_clear_dead_vault();
                            w.show_toast(
                                "The synced copy is already gone from the server. Turn Delu Sync on to make a new one.",
                                cx,
                            );
                            cx.notify();
                        }
                        // Another device already cancelled: vault is active.
                        DeluFailure::AlreadyActive => {
                            let _ = prefs::update(|q| q.delu_deleting = false);
                            w.show_toast("The synced copy is not being deleted.", cx);
                            cx.notify();
                        }
                        // The key took the delete over: the row now says so.
                        DeluFailure::KeyDelete => {
                            let _ = prefs::update(|q| q.delu_delete_by_key = true);
                            w.show_toast(&f.sentence(&prefs::get().delu_host()), cx);
                            cx.notify();
                        }
                        _ => w.show_toast_kind(
                            crate::ui::ToastKind::Error,
                            &f.sentence(&prefs::get().delu_host()),
                            cx,
                        ),
                    }
                }
            });
        })
        .detach();
    }
}

enum Tick {
    Waiting,
    MsgA(Vec<u8>),
    Found(delu_crypt::JoinPayload),
    Ended(AddEnd),
}

impl Tick {
    /// What the adding device says when the server tells it the invite ended.
    fn ended(why: InviteEnd) -> Self {
        Self::Ended(super::compare_ui::add_end(why))
    }
}
