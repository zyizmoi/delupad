//! Delu Sync screens (mockup `design/mockup-delu-sync.html` sections 1-8,
//! sync-protocol sections 7.2, 7.6, 7.7): the Settings group under git sync,
//! consent, the recovery-key ceremony, devices with per-row Remove, Add a
//! device (QR + typed code + fingerprint approval), Join, Recover, the
//! removed-device panel, the git-on warning and "Sync isn't open yet".
//!
//! Sheets draw as cards inside the group (Settings stays put; the words and
//! states are the mockup's frame by frame). One code path for desktop and
//! Android; the phone's camera prompt is shown and typed entry always works
//! beside it (no camera plumbing exists in GPUI yet — see the slice report).

use crate::window_frame::RoundWindow as _;
use std::path::PathBuf;
use std::time::Duration;

use super::dsync::platform_random;
use delu_crypt::{PairContext, VaultId, device_fingerprint};
use delu_ports::SecretValue;
use delu_sync::client::{Client, ClientConfig, DeviceIdentity, RemovedDevice};
use gpui::*;

use super::dsync::{DeluFailure, EngineCall, Ports, Replaced, RoundError, ServerDevice};
use super::model::{CardLine, Item, ItemKind, Status};
#[cfg(not(target_family = "wasm"))]
use super::native::{shared_secrets, shared_secrets_if_opened};
use super::prefs;
use super::ui::{DeluSheet, JoinPhase, RecoverPhase, SyncUi, field};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize};
use crate::input::TextField;

/// Runs a ceremony's work off the UI thread natively (the background
/// executor); on the web the same future simply runs as the spawned task
/// it already is (one thread, and the ports' futures are not `Send`
/// there). Callers keep their `.await` on the result either way.
macro_rules! off_ui {
    ($cx:expr, $fut:expr) => {{
        #[cfg(not(target_family = "wasm"))]
        {
            $cx.background_executor().spawn($fut)
        }
        #[cfg(target_family = "wasm")]
        {
            $fut
        }
    }};
}

fn ink(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(delu::color(Token::Ink))
        .child(s.into())
}

fn dim(s: impl Into<SharedString>) -> Div {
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

/// The mockup's tinted display box (code, fingerprint, recovery key): a muted
/// rounded panel with centred mono text.
fn tinted_box(child: AnyElement) -> AnyElement {
    div()
        .w_full()
        .rounded(px(10.))
        .bg(crate::design::color::secondary())
        .border_1()
        .border_color(delu::color(Token::Ink3))
        .px(px(16.))
        .py(px(14.))
        .child(child)
        .into_any_element()
}

fn code_display(text: &str) -> AnyElement {
    tinted_box(
        div()
            .w_full()
            .text_center()
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(20.))
            .text_color(delu::color(Token::Ink))
            .child(text.to_owned())
            .into_any_element(),
    )
}

fn fp_box(text: &str) -> AnyElement {
    tinted_box(
        div()
            .w_full()
            .text_center()
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(13.))
            .text_color(delu::color(Token::Ink))
            .child(text.to_owned())
            .into_any_element(),
    )
}

fn mono_small(s: impl Into<SharedString>) -> Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(delu::color(Token::Ink3))
        .child(s.into())
}

/// The mockup's tinted warning callout: icon plus stacked lines on muted.
fn callout(lines: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(px(10.))
        .rounded(px(10.))
        .bg(crate::design::color::secondary())
        .border_1()
        .border_color(delu::color(Token::Ink3))
        .px(px(14.))
        .py(px(12.))
        .child(crate::design::icon("info", 16., delu::color(Token::Ink3)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(lines),
        )
        .into_any_element()
}

/// Text shown read-only in a bordered box like the field it stands in for, so
/// the row keeps its shape.
fn text_control(text: &str, width: f32) -> AnyElement {
    div()
        .w(px(width))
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
        .into_any_element()
}

/// What the one "This device's name" row says, under git sync while that is on
/// and under Delu Sync otherwise.
pub(crate) const DEVICE_NAME_DESC: &str = "Your devices see it, and git sync writes it into each commit. The Delu Sync server can't read it.";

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
        text_control(&shared.read(cx).text, width)
    } else {
        field(id, shared, width).into_any_element()
    }
}

/// The server row's control: the field while no vault is bound; once one is
/// bound, its origin as read-only text (M3: editing the field must never
/// repoint a live vault).
fn dsync_server_control(ui: &SyncUi, id: &'static str, width: f32) -> AnyElement {
    let p = prefs::get();
    if p.delu_vault_origin.trim().is_empty() {
        field(id, &ui.delu_server_own, width).into_any_element()
    } else {
        text_control(&p.delu_server_origin(), width)
    }
}

/// One Delu Sync sheet (mockup sections 2-8) as a dialog: title, description,
/// body and footer, drawn by `dsync_overlay` over a scrim on desktop and as a
/// bottom sheet on the phone — the app's existing modal components.
struct DialogSpec {
    title: String,
    description: Option<String>,
    width: f32,
    alert: bool,
    body: Vec<AnyElement>,
    footer: AnyElement,
}

/// What tells one device from another under its name: when it was added,
/// where the device list says, and its fingerprint.
fn device_detail(device: &ServerDevice) -> String {
    let fingerprint = super::dsync::fingerprint_display(&device.fingerprint);
    let added = device
        .added_ms
        .map(|ms| crate::ui::when(ms / 1000))
        .filter(|when| !when.is_empty());
    match added {
        Some(when) => format!("Added {when} \u{b7} {fingerprint}"),
        None => fingerprint,
    }
}

/// Whether Delu Sync is on for `root` (before pause rules).
fn enabled_for_root(p: &prefs::SyncPrefs, root: &std::path::Path) -> bool {
    p.delu_enabled && !p.delu_deleting && p.delu_root == root.to_string_lossy()
}

fn git_on_for(p: &prefs::SyncPrefs, root: &std::path::Path) -> bool {
    p.enabled && !p.root.is_empty() && p.root == root.to_string_lossy()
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

/// A server that would not make a copy: the sheet closes, because what it asks
/// for is added under Advanced, on the page behind it, and the page says so.
fn close_for_refusal(ui: &mut SyncUi, sentence: String) {
    ui.sheet = DeluSheet::None;
    ui.advanced_open = true;
    ui.delu_error = Some(sentence);
}

/// Start over, on a server that will not make the new copy with what this
/// device has for it.
fn refused_start_over(old_deleting: bool) -> String {
    let host = prefs::get().delu_host();
    let kept = if old_deleting {
        ""
    } else {
        " The synced copy is as it was."
    };
    format!(
        "{host} asks for a creation secret. Add it under Advanced, then start over again.{kept}"
    )
}

/// The join sheet's line when another device got there first.
const OVERTAKEN: &str =
    "Another device already started over. Add this device to it with a code from that device.";

/// Outcome of turning on while a vault deletion is in grace (H1).
enum AfterDelete {
    Resumed,
    Fresh,
    Failed(DeluFailure),
}

/// The way back in for a device whose synced copy went: it joins with a code, like any other.
fn add_again_button(cx: &mut Context<Workspace>) -> AnyElement {
    crate::settings::button("delu-add-again", "Add this device again")
        .debug_name("delu-add-again")
        .on_click(cx.listener(|w, _, _, cx| {
            w.dsync_turn_off(cx);
            w.dsync_join_open(cx);
        }))
        .into_any_element()
}

/// A row saying why syncing stopped, with what to press. A phone puts the
/// buttons under the text: beside it, they would squeeze the message into a
/// narrow column.
fn stop_row(title: String, desc: Option<SharedString>, buttons: Vec<AnyElement>) -> AnyElement {
    let column = div().flex().flex_col().gap(px(6.)).children(buttons);
    let row = |control: Div| crate::settings::row_named(title, desc, control, "sync-row-title");
    if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
        row(div())
            .child(column.items_start().pb(px(7.)))
            .into_any_element()
    } else {
        row(column.items_end()).into_any_element()
    }
}

/// The card's line about the last round that had something to say, with the ×
/// that puts it away (DESIGN.md §7, Banners: said once, dismissible).
fn card_line_row(line: &CardLine, cx: &mut Context<Workspace>) -> AnyElement {
    let phone = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    let hide = div()
        .id("delu-line-hide")
        .debug_selector(|| "delu-line-hide".into())
        .role(Role::Button)
        .aria_label("Hide this line")
        .flex_none()
        .size(px(if phone { 44. } else { 24. }))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(delu::color(Token::Ink3))
        .child("\u{d7}")
        .on_click(cx.listener(|_, _, _, cx| {
            let _ = prefs::update(|p| p.delu_line = None);
            cx.refresh_windows();
        }));
    crate::settings::row_named(
        line.sentence(),
        None,
        crate::design::focus::focusable(hide, 6.),
        "sync-row-title",
    )
    .into_any_element()
}

impl Workspace {
    /// The library Delu Sync effectively runs for now: on for it, not paused,
    /// and not still undecided at the git-on warning. `None` while off here.
    pub(crate) fn dsync_effective_root(&self) -> Option<PathBuf> {
        if super::gate::sync_off() {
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

    fn dsync_ports(&mut self) -> Ports {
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

    /// Whether built-in git sync is running (never on the web, where it does
    /// not exist): Delu Sync rounds step aside for it natively.
    fn git_running(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.sync.native.running
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    fn dsync_config(&self, creation_secret: Option<String>) -> ClientConfig {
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
        ui.poll_gen += 1;
        cx.notify();
    }

    // -- the Settings group ---------------------------------------------------

    pub(crate) fn dsync_group(&self, cx: &mut Context<Self>) -> AnyElement {
        if super::gate::sync_off() {
            // Gated callers draw this row inside the one Sync group; returning the bare
            // row here keeps any other caller from ever building a live control.
            return super::ui::coming_soon_row("Delu Sync", super::ui::DELU_SYNC_OFF_DESC);
        }
        let p = prefs::get();
        let root = self.sync_library_root();
        let on_here = root.as_deref().is_some_and(|r| enabled_for_root(&p, r));
        let host = p.delu_host();
        let said = p
            .delu_line
            .as_ref()
            .filter(|_| on_here)
            .map(|line| card_line_row(line, cx));
        let ui = cx.global::<SyncUi>();
        let (sheet, advanced_open, editing_secret) =
            (ui.sheet, ui.advanced_open, ui.editing_secret);
        let secret_f = ui.delu_secret.clone();
        let device_f = ui.device.clone();
        let devices = ui.devices.clone();
        let devices_row = ui.devices_row.clone();
        let saved_secret = self.sync.native.delu_creation_saved.contains(&host);
        // Also one saved in an earlier run, when the keychain is already open.
        #[cfg(not(target_family = "wasm"))]
        let saved_secret = saved_secret
            || shared_secrets_if_opened(cx).is_some_and(|s| s.creation_secret(&host).is_some());
        let git_also_on = root.as_deref().is_some_and(|r| git_on_for(&p, r));
        let external = if on_here {
            self.delu_external_signals()
        } else {
            Vec::new()
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        // What waits for the person here; the sign outside Settings reads the
        // same record and scrolls to the first row below that it gets.
        let stop = self.dsync_stop();
        // With no key nothing can sync, so nothing here reads as on.
        let key_lost = on_here && stop == Some(DeluFailure::KeyLost);
        let syncing = on_here && !key_lost;
        let switch_desc = if syncing {
            if p.delu_paused {
                format!("Paused for this library. The encrypted copy stays on {host}.")
            } else {
                format!("On: encrypted copy on {host}.")
            }
        } else if p.delu_deleting {
            format!(
                "Deleting from {host} \u{b7} purge within 7 days. Files on this device are not deleted."
            )
        } else {
            "Off: nothing is uploaded. On: notes are encrypted on this device first, and the encrypted copy is kept on the server below.".to_owned()
        };
        rows.push(super::ui::row_pub(
            "Delu Sync",
            switch_desc,
            crate::settings::switch_labeled("delu-sync-enabled", syncing, "Delu Sync")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_toggle(cx))),
        ));
        rows.extend(said);
        if ui.sheet == DeluSheet::None
            && let Some(err) = &ui.delu_error
        {
            // The line states the problem itself, as the mockup's error line does: no second
            // "Delu Sync" title under the switch row it belongs to.
            rows.push(
                crate::settings::row_named(err.clone(), None, div(), "sync-row-title")
                    .into_any_element(),
            );
        }
        if p.delu_deleting {
            rows.push(super::ui::row_pub(
                "Deleting from the server",
                format!("{host} purges the encrypted copy within 7 days. You can cancel any time before the purge."),
                crate::settings::button("delu-cancel-delete", "Cancel deletion").on_click(
                    cx.listener(|w, _, _, cx| w.dsync_cancel_delete(cx)),
                ),
            ));
        }
        let server_desc = if !p.delu_vault_origin.trim().is_empty() {
            "This library is bound to this server. Turning Delu Sync off does not change it; delete the vault on the server to start on another."
                .to_owned()
        } else if p.delu_server_own.trim().is_empty() {
            "The https address of your own server. Your notes are sent only after you turn Delu Sync on."
                .to_owned()
        } else {
            "Your own server receives encrypted pieces with random names, their sizes and times. It never receives file names or words.".to_owned()
        };
        // The Join and Recover sheets draw the address field themselves.
        let server_control = if p.delu_vault_origin.trim().is_empty() {
            page_field(
                "delu-server",
                &ui.delu_server_own,
                280.,
                matches!(ui.sheet, DeluSheet::Join | DeluSheet::Recover),
                cx,
            )
        } else {
            dsync_server_control(ui, "delu-server", 280.)
        };
        rows.push(super::ui::row_pub(
            "Delu Sync server",
            server_desc,
            server_control,
        ));
        // With git sync on, the name's row is in its group, above.
        if cfg!(target_family = "wasm") || !p.enabled {
            rows.push(super::ui::row_pub(
                "This device's name",
                DEVICE_NAME_DESC,
                page_field(
                    "delu-device",
                    &device_f,
                    160.,
                    ui.sheet == DeluSheet::Join,
                    cx,
                ),
            ));
        }

        if stop == Some(DeluFailure::Revoked) {
            let row = super::ui::row_pub(
                "This device was removed",
                format!(
                    "Another device removed this device from Delu Sync. It can no longer sync with {host}. Files already on this device are unchanged, and this device can still read them. To sync again, pair this device from a device that is still in, or recover with the recovery key."
                ),
                crate::settings::button("delu-removed-off", "Turn Delu Sync off on this device")
                    .debug_name("delu-removed-off")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_off(cx))),
            );
            rows.push(self.dsync_stop_anchor(row, cx));
        }

        if key_lost {
            let recover = crate::settings::button("delu-lost-recover", "Recover\u{2026}")
                .debug_name("delu-lost-recover")
                .on_click(cx.listener(|w, _, _, cx| {
                    w.dsync_turn_off(cx);
                    w.dsync_recover_open(cx);
                }));
            let off = crate::settings::button("delu-lost-off", "Turn Delu Sync off on this device")
                .debug_name("delu-lost-off")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_off(cx)));
            let row = stop_row(
                DeluFailure::KeyLost.sentence(&host),
                None,
                vec![
                    add_again_button(cx),
                    recover.into_any_element(),
                    off.into_any_element(),
                ],
            );
            rows.push(self.dsync_stop_anchor(row, cx));
        } else if on_here {
            // The stop outlasts a restart, which forgets the last round's line.
            let failed = stop
                .as_ref()
                .map(|why| why.sentence(&host))
                .or_else(|| self.sync.native.delu_failed.clone());
            let line = if self.sync.native.delu_running {
                "Syncing\u{2026}".to_owned()
            } else if let Some(why) = &failed {
                why.clone()
            } else if p.delu_last_sync_secs > 0 {
                format!(
                    "Synced {} to {host}.",
                    super::model::ago_secs(super::ui::now_secs_pub(), p.delu_last_sync_secs)
                )
            } else {
                "Not synced yet.".to_owned()
            };
            let busy = self.sync.native.delu_running || self.git_running();
            // What else there is to press, under Sync now.
            let extra = match &stop {
                Some(
                    DeluFailure::UncheckedKey
                    | DeluFailure::NothingReadable
                    | DeluFailure::RootRefused,
                ) => Some(
                    Button::outline("delu-start-over")
                        .debug_name("delu-start-over")
                        .sized(ButtonSize::Sm)
                        .label("Start over\u{2026}")
                        .disabled(busy || p.delu_paused)
                        .on_click(cx.listener(|w, _, _, cx| w.dsync_start_over_open(cx)))
                        .into_any_element(),
                ),
                Some(DeluFailure::VaultDeleting) => Some(add_again_button(cx)),
                _ => None,
            };
            let row = match &stop {
                _ if !p.delu_starting_over.is_empty() => {
                    let finish =
                        crate::settings::button("delu-start-over-finish", "Finish starting over")
                            .debug_name("delu-start-over-finish")
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_start_over_open(cx)));
                    stop_row(
                        "Start over did not finish. Your notes are unchanged.".to_owned(),
                        None,
                        vec![finish.into_any_element()],
                    )
                }
                Some(DeluFailure::ServerWentBack) => self.dsync_went_back_row(
                    &self.sync.native.delu_returned,
                    busy || p.delu_paused,
                    cx,
                ),
                Some(
                    why @ (DeluFailure::UnknownDevice
                    | DeluFailure::LeftOut
                    | DeluFailure::NewSigner),
                ) => stop_row(why.sentence(&host), None, vec![add_again_button(cx)]),
                _ => super::ui::row_pub(
                    "Sync now",
                    line,
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(6.))
                        .child(
                            Button::outline("delu-sync-now")
                                .debug_name("delu-sync-now")
                                .sized(ButtonSize::Sm)
                                .label(if busy { "Syncing\u{2026}" } else { "Sync now" })
                                .disabled(busy || p.delu_paused)
                                .on_click(cx.listener(|w, _, _, cx| {
                                    // An unchecked key or copy stops the rounds
                                    // Delupad starts itself; the person may have seen
                                    // to the server.
                                    if matches!(
                                        w.dsync_stop(),
                                        Some(DeluFailure::UncheckedKey | DeluFailure::RootRefused)
                                    ) {
                                        w.sync.native.delu_stopped = false;
                                    }
                                    w.dsync_run(cx);
                                })),
                        )
                        .children(extra),
                ),
            };
            // A removed device's own row, above, is the one the sign goes to.
            rows.push(match &stop {
                Some(why) if *why != DeluFailure::Revoked => self.dsync_stop_anchor(row, cx),
                _ => row,
            });
            if let Some(DeluFailure::MassDeletePaused(gone)) = stop
                && !busy
            {
                let files = if gone == 1 {
                    "1 synced file is".to_owned()
                } else {
                    format!("{gone} synced files are")
                };
                rows.push(super::ui::row_pub(
                    "Delu Sync paused",
                    format!("{files} gone from this folder. Nothing was deleted anywhere. Restore the synced copies, or confirm the deletions are intended."),
                    div().flex().flex_col().gap(px(6.)).items_end()
                        .child(crate::settings::button("delu-mass-intended", "These deletions are intended").on_click(cx.listener(|w, _, _, cx| {
                            w.sync.native.delu_allow_mass_next = true;
                            w.dsync_run(cx);
                        })))
                        .child(crate::settings::button("delu-mass-restore", "Restore from the synced copy").on_click(cx.listener(|w, _, _, cx| w.dsync_restore_mass(cx)))),
                ));
            }
            if p.delu_paused {
                rows.push(super::ui::row_pub(
                    "Paused here",
                    "Delu Sync is paused for this library. Nothing is uploaded from here.",
                    crate::settings::button("delu-resume", "Resume").on_click(cx.listener(
                        |w, _, _, cx| {
                            let _ = prefs::update(|q| {
                                q.delu_paused = false;
                                q.delu_keep_both = true;
                            });
                            w.sync.native.delu_debounce.edited(crate::time::now_ms());
                            w.dsync_arm_retry(cx);
                            w.sync_poke();
                            cx.notify();
                        },
                    )),
                ));
            } else if git_also_on && !p.delu_keep_both {
                rows.push(super::ui::row_pub(
                    "Git sync is also on",
                    "Sync with a remote and Delu Sync would both write to this library. Two syncs writing one folder can hurt notes, so one should pause here.",
                    div().flex().flex_col().gap(px(6.)).items_end()
                        .child(crate::settings::button("delu-keep-both", "Keep both on").on_click(cx.listener(|w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_keep_both = true);
                            w.sync.native.delu_debounce.edited(crate::time::now_ms());
                            w.dsync_arm_retry(cx);
                            w.sync_poke();
                            cx.notify();
                        })))
                        .child(crate::settings::button("delu-pause-here", "Pause Delu Sync here").on_click(cx.listener(|_w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_paused = true);
                            cx.notify();
                        }))),
                ));
            } else if !external.is_empty() {
                let words = external
                    .iter()
                    .map(|s| s.words())
                    .collect::<Vec<_>>()
                    .join("; ");
                rows.push(super::ui::row_pub(
                    "Another sync tool uses this folder",
                    format!("{words}. Delu Sync would also write to this library. Two syncs writing one folder can hurt notes, so one should pause here."),
                    div().flex().flex_col().gap(px(6.)).items_end()
                        .child(crate::settings::button("delu-keep-external", "Keep both on").on_click(cx.listener(|_w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_keep_external = true);
                            cx.notify();
                        })))
                        .child(crate::settings::button("delu-pause-here", "Pause Delu Sync here").on_click(cx.listener(|_w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_paused = true);
                            cx.notify();
                        }))),
                ));
            }
            rows.push(
                div()
                    .relative()
                    .w_full()
                    .child(super::ui::row_pub(
                        "Devices",
                        "Devices enrolled in this library's encrypted copy.",
                        div(),
                    ))
                    .child(
                        gpui::canvas(move |b, _, _| devices_row.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                    )
                    .into_any_element(),
            );
            for dev in devices {
                let label = if dev.name.is_empty() {
                    "A device".to_owned()
                } else {
                    dev.name.clone()
                };
                let label = if dev.is_own {
                    format!("{label} \u{b7} This device")
                } else {
                    label
                };
                let control: AnyElement = if dev.is_own {
                    div()
                        .text_size(px(12.5))
                        .text_color(delu::color(Token::Ink3))
                        .child("This device")
                        .into_any_element()
                } else {
                    let target = dev.clone();
                    crate::settings::button(
                        format!("delu-remove-device-{}", dev.fingerprint),
                        "Remove\u{2026}",
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        let ui2 = cx.global_mut::<SyncUi>();
                        ui2.remove_target = Some(target.clone());
                        ui2.remove_unlisted = None;
                        ui2.sheet = DeluSheet::RemoveDevice;
                        ui2.delu_error = None;
                        w.dsync_remove_check(cx);
                        cx.notify();
                    }))
                    .into_any_element()
                };
                rows.push(super::ui::row_pub(label, device_detail(&dev), control));
            }
            rows.push(super::ui::row_pub(
                "Add a device",
                "Pair another device with an 8-digit code.",
                crate::settings::button("delu-add-device", "Add a device")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_add_begin(cx))),
            ));
            rows.push(super::ui::row_pub(
                "Turn off",
                "The copy stays on the server, and this device stays on your device list. Only Delete vault on server\u{2026} removes the copy.",
                crate::settings::button("delu-turn-off", "Turn off")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_off(cx))),
            ));
            rows.push(super::ui::row_pub(
                "Delete vault on server\u{2026}",
                "Your server, your limits. This deletes the encrypted copy on the server (purge within 7 days). Files on this device are not deleted.",
                crate::settings::button("delu-delete-vault", "Delete vault on server\u{2026}").on_click(
                    cx.listener(|_w, _, _, cx| {
                        cx.global_mut::<SyncUi>().sheet = DeluSheet::DeleteVault;
                        cx.notify();
                    }),
                ),
            ));
        } else {
            // The vault went while Delu Sync was on: say so until the person
            // starts a new one or keeps it off.
            if stop == Some(DeluFailure::VaultGone) {
                let off =
                    crate::settings::button("delu-gone-off", "Turn Delu Sync off on this device")
                        .debug_name("delu-gone-off")
                        .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_off(cx)));
                let row = stop_row(
                    DeluFailure::VaultGone.sentence(&host),
                    None,
                    vec![add_again_button(cx), off.into_any_element()],
                );
                rows.push(self.dsync_stop_anchor(row, cx));
            }
            rows.push(super::ui::row_pub(
                "Add this device\u{2026}",
                "Join a library that is already on Delu Sync, by typed code.",
                crate::settings::button("delu-join-open", "Add this device\u{2026}")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_join_open(cx))),
            ));
            rows.push(super::ui::row_pub(
                "Recover\u{2026}",
                "No enrolled device left: open the synced copy with the recovery key.",
                crate::settings::button("delu-recover-open", "Recover\u{2026}")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_open(cx))),
            ));
            rows.push(super::ui::row_pub(
                "Turn on Delu Sync",
                "Nothing is uploaded until you turn this on.",
                crate::settings::button("delu-turn-on", "Turn on Delu Sync")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_on_begin(cx))),
            ));
        }

        rows.push(super::ui::row_pub(
            "Advanced",
            "The creation secret, for a server that asks for one.",
            crate::settings::button("delu-advanced", if advanced_open { "Hide" } else { "Show" })
                .on_click(cx.listener(|_w, _, _, cx| {
                    cx.global_mut::<SyncUi>().advanced_open = !cx.global::<SyncUi>().advanced_open;
                    cx.notify();
                })),
        ));
        if advanced_open {
            #[cfg(target_family = "wasm")]
            rows.push(super::ui::row_pub(
                "Delu Sync in the browser",
                "This web version reaches a server on this device (localhost). A server at another address needs a web build made with that address allowed.",
                div(),
            ));
            let secret_control = if editing_secret {
                field("delu-secret", &secret_f, 280.).into_any_element()
            } else {
                div().flex().items_center().gap(px(8.))
                    .child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if saved_secret { "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} saved" } else { "none yet" }))
                    .child(crate::settings::button("delu-secret-edit", if saved_secret { "Replace" } else { "Add" }).on_click(cx.listener(|_w, _, window, cx| {
                        cx.global_mut::<SyncUi>().editing_secret = true;
                        let f = cx.global::<SyncUi>().delu_secret.clone();
                        window.focus(&f.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    })))
                    .into_any_element()
            };
            rows.push(super::ui::row_pub(
                "Creation secret",
                format!(
                    "Only for a server that asks for one. {} for {}; sent only to that server.",
                    if cfg!(target_family = "wasm") {
                        "Kept wrapped in this browser"
                    } else if crate::delu_settings::SESSION_ONLY_DEV {
                        "Kept for this session only"
                    } else {
                        "Kept in your keychain"
                    },
                    if host.is_empty() {
                        "your server"
                    } else {
                        host.as_str()
                    }
                ),
                secret_control,
            ));
        }
        let _ = sheet;
        let group = crate::settings::group("group-delu-sync", Some("Delu Sync"), rows);
        // Sheets draw as dialogs over the window (`dsync_overlay`, wired in the
        // workspace root), not as cards in this group.
        let mut stack = div().w_full().flex().flex_col().gap(px(10.)).child(group);
        if syncing {
            stack = stack.child(dim(format!(
                "On {host}: your notes in encrypted pieces and a list of changes (random ids, sizes, times), this library's device public keys, and the recovery slot (scrambled, useless without your recovery key). Not stored: file names, note text, your email. There is no account."
            )));
        }
        #[cfg(target_family = "wasm")]
        {
            stack = stack.child(dim(
                "The site serving Delu can read this vault while the tab runs. Enrol this browser from a device you trust.",
            ));
        }
        stack.into_any_element()
    }

    /// The server went back in time: what happened, what the press does, and
    /// which removed devices it removes again.
    fn dsync_went_back_row(
        &self,
        back: &[delu_sync::client::RemovedDevice],
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A merge removes and sends, so it waits for a removal to end.
        let busy = busy || cx.global::<SyncUi>().busy;
        let names: Vec<&str> = back.iter().map(|d| d.name.as_str()).collect();
        let mut buttons = vec![
            crate::settings::button("delu-merge", "Merge and sync")
                .debug_name("delu-merge")
                .disabled(busy)
                .on_click(cx.listener(|w, _, _, cx| {
                    w.dsync_server_went_back(EngineCall::Merge, cx);
                }))
                .into_any_element(),
        ];
        if back.is_empty() {
            buttons.push(
                Button::link("delu-see-devices")
                    .debug_name("delu-see-devices")
                    .sized(ButtonSize::Sm)
                    .label("Check the device list")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_show_devices(cx)))
                    .into_any_element(),
            );
        }
        stop_row(
            DeluFailure::ServerWentBack.sentence(""),
            Some(
                format!(
                    "{} {}",
                    super::model::MERGE_EXPLAINED,
                    super::model::removed_back_sentence(&names)
                )
                .into(),
            ),
            buttons,
        )
    }

    fn dsync_sheet(&self, cx: &mut Context<Self>) -> Option<DialogSpec> {
        let p = prefs::get();
        let host = p.delu_host();
        let ui = cx.global::<SyncUi>();
        let err = ui.delu_error.clone().unwrap_or_default();
        let err_el = (!err.is_empty()).then(|| dim(err.clone()).into_any_element());
        match ui.sheet {
            DeluSheet::None => None,
            DeluSheet::Consent => {
                let server_note = format!(
                    "{host} is a server you chose. There is no account and no email. Nothing is uploaded until you turn this on."
                );
                let busy = ui.busy;
                // A joined or recovered device: say what its first sync does with the
                // notes already here, and wait for the count before Turn on.
                let joining = ui.consent_return > 0;
                let checking = joining && ui.join_checking;
                let preview = ui.join_preview.filter(|_| joining);
                let shared =
                    preview.and_then(|p| super::model::join_preview_sentence(p.same, p.differ));
                let merges = if shared.is_some() {
                    ""
                } else {
                    ", which merges what is here with the synced copy"
                };
                Some(DialogSpec {
                    title: "Delu Sync".into(),
                    description: Some(host.clone()),
                    width: 480.,
                    alert: false,
                    body: vec![
                        ink(format!("Delu Sync keeps an encrypted copy of this library on {host}. Your notes are encrypted on this device first. The server gets encrypted pieces with random names. It never gets your file names or your words. It can see their sizes, times, and how many changes you make.")).into_any_element(),
                        if joining {
                            ink(format!("Your files on this device are unchanged until you accept. Nothing is uploaded from this device until then: accepting turns Delu Sync on and starts the first sync{merges}. The copy on the server can only be opened with a device key or the recovery key. The server cannot read it.")).into_any_element()
                        } else {
                            ink("Delu Sync creates a recovery key for this library and shows it once. Keep it somewhere safe: if you lose every device and the recovery key, the cloud copy can't be opened again. Your files on this device are not affected.").into_any_element()
                        },
                        match shared {
                            Some(sentence) => ink(sentence).into_any_element(),
                            None if checking => dim("Comparing the notes here with the synced copy\u{2026}").into_any_element(),
                            None => div().into_any_element(),
                        },
                        dim(server_note).into_any_element(),
                        err_el.unwrap_or_else(|| div().into_any_element()),
                    ],
                    footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                        .child(Button::ghost("delu-not-now").sized(ButtonSize::Sm).label("Not now").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                        .child(Button::primary("delu-consent-yes").debug_name("delu-consent-yes").sized(ButtonSize::Sm).label("Turn on Delu Sync").disabled(busy || checking).on_click(cx.listener(|w, _, _, cx| w.dsync_consent_confirm(cx))))
                        .into_any_element(),
                })
            }
            DeluSheet::Recovery => {
                let kept = ui.kept_recovery;
                let busy = ui.busy;
                let key_text = ui.recovery_text.clone();
                let replacing = ui.starting_over;
                Some(DialogSpec {
                    title: "Keep this recovery key".into(),
                    description: Some(if replacing {
                        format!("For the new synced copy on {host}. This key is shown once. Delupad does not keep a copy. Your old key stops working.")
                    } else {
                        format!("For this library on {host}. This key is shown once. Delupad does not keep a copy.")
                    }),
                    width: 480.,
                    alert: false,
                    body: vec![
                        tinted_box(
                            div()
                                .w_full()
                                .text_center()
                                .font_family(crate::theme::MONO_FONT)
                                .text_size(px(14.))
                                .text_color(delu::color(Token::Ink))
                                .child(key_text)
                                .into_any_element(),
                        ),
                        div().flex().gap(px(8.)).flex_wrap()
                            .child(crate::settings::button("delu-key-print", "Print").icon("printer").on_click(cx.listener(|w, _, window, cx| w.dsync_print_recovery(window, cx))))
                            .child(crate::settings::button("delu-key-save", "Save as file\u{2026}").icon("download").on_click(cx.listener(|w, _, window, cx| w.dsync_save_recovery(window, cx))))
                            .into_any_element(),
                        callout(vec![
                            ink("If you lose every device and this key, the synced copy can't be opened again.").into_any_element(),
                            dim("Your files on this device are not affected.").into_any_element(),
                        ]),
                        div().flex().items_center().gap(px(8.))
                            .child(crate::settings::switch("delu-kept", kept).on_click(cx.listener(|_w, _, _, cx| {
                                cx.global_mut::<SyncUi>().kept_recovery = !cx.global::<SyncUi>().kept_recovery;
                                cx.notify();
                            })))
                            .child(ink("I kept this recovery key somewhere safe"))
                            .into_any_element(),
                        if replacing {
                            dim("Finish deletes the old synced copy and makes the new one.").into_any_element()
                        } else {
                            div().into_any_element()
                        },
                        err_el.unwrap_or_else(|| div().into_any_element()),
                    ],
                    footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                        .child(Button::ghost("delu-rec-not-now").debug_name("delu-rec-not-now").sized(ButtonSize::Sm).label("Not now").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_recovery_cancel(cx))))
                        .child(Button::primary("delu-rec-finish").debug_name("delu-rec-finish").sized(ButtonSize::Sm).label("Finish").disabled(busy || !kept).on_click(cx.listener(|w, _, _, cx| w.dsync_recovery_finish(cx))))
                        .into_any_element(),
                })
            }
            DeluSheet::AddDevice => Some(self.dsync_add_sheet(cx, &err)),
            DeluSheet::Join => Some(self.dsync_join_sheet(cx, &err)),
            DeluSheet::Recover => Some(self.dsync_recover_sheet(cx, &err)),
            DeluSheet::RemoveDevice => {
                let target = ui.remove_target.clone().unwrap_or(ServerDevice {
                    fingerprint: String::new(),
                    name: String::new(),
                    added_ms: None,
                    is_own: false,
                });
                let detail = device_detail(&target);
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
                let mut body = vec![ink(super::model::remove_sentence(&name)).into_any_element()];
                body.extend(add_again.map(|line| ink(line).into_any_element()));
                body.push(dim(super::model::RECOVERY_KEY_THERE).into_any_element());
                body.push(err_el.unwrap_or_else(|| div().into_any_element()));
                Some(DialogSpec {
                    title: format!("Remove {name}?"),
                    description: Some(detail),
                    width: 448.,
                    alert: true,
                    body,
                    footer: div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .flex_wrap()
                        .child(
                            Button::ghost("delu-remove-cancel")
                                .sized(ButtonSize::Sm)
                                .label("Cancel")
                                .disabled(busy)
                                .on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))),
                        )
                        .child(
                            Button::destructive("delu-remove-confirm")
                                .sized(ButtonSize::Sm)
                                .label("Remove device")
                                .disabled(busy || waiting)
                                .on_click(cx.listener(|w, _, _, cx| w.dsync_remove_confirm(cx))),
                        )
                        .into_any_element(),
                })
            }
            DeluSheet::StartOver => {
                let busy = ui.busy;
                Some(DialogSpec {
                    title: "Start over on this server?".into(),
                    description: None,
                    width: 448.,
                    alert: true,
                    body: vec![
                        ink(format!("This deletes the synced copy on {host} and makes a new one from the notes on this device. Your notes stay on every device. Your other devices must be added again with a code from this one, and you get a new recovery key. Try Sync now first.")).into_any_element(),
                        err_el.unwrap_or_else(|| div().into_any_element()),
                    ],
                    footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                        .child(Button::ghost("delu-start-over-cancel").sized(ButtonSize::Sm).label("Cancel").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                        .child(Button::destructive("delu-start-over-go").debug_name("delu-start-over-go").sized(ButtonSize::Sm).label("Start over").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_start_over_check(cx))))
                        .into_any_element(),
                })
            }
            DeluSheet::DeleteVault => {
                let typed = ui.delu_delete.read(cx).text.clone();
                let ready = typed.trim() == "DELETE";
                let busy = ui.busy;
                let delete_f = ui.delu_delete.clone();
                Some(DialogSpec {
                    title: "Delete vault on server?".into(),
                    description: None,
                    width: 448.,
                    alert: true,
                    body: vec![
                        ink(format!("This permanently deletes the encrypted copy on {host}: every encrypted piece, the change list, and the device keys. The server purges it within 7 days; you can cancel any time before the purge. After that it cannot be undone or recovered, by us either. Files on this device are not deleted.")).into_any_element(),
                        dim("Type DELETE to begin").into_any_element(),
                        field("delu-delete-type", &delete_f, 220.).into_any_element(),
                        err_el.unwrap_or_else(|| div().into_any_element()),
                    ],
                    footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                        .child(Button::ghost("delu-delete-cancel").sized(ButtonSize::Sm).label("Cancel").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                        .child(Button::destructive("delu-delete-confirm").sized(ButtonSize::Sm).label("Delete vault").disabled(busy || !ready).on_click(cx.listener(|w, _, _, cx| w.dsync_delete_confirm(cx))))
                        .into_any_element(),
                })
            }
        }
    }
    /// Whether a Delu Sync dialog is up (the workspace root's focus sync).
    pub(crate) fn dsync_sheet_is_open(&self, cx: &App) -> bool {
        cx.try_global::<SyncUi>()
            .is_some_and(|ui| ui.sheet != DeluSheet::None)
    }

    /// Dismisses the open sheet the way its own dismissal button does: the
    /// recovery ceremony's "Not now" discards the prepared vault.
    pub(crate) fn dsync_dismiss(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().sheet == DeluSheet::Recovery {
            self.dsync_recovery_cancel(cx);
        } else {
            self.dsync_close_sheet(cx);
        }
    }

    /// The open Delu Sync sheet as a dialog over a scrim (desktop) or a bottom
    /// sheet (phone): the app's existing modal components, the same pattern as
    /// the note sheet and the refused-files dialog.
    pub(crate) fn dsync_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.dsync_sheet_is_open(cx) {
            return None;
        }
        let spec = self.dsync_sheet(cx)?;
        let compact = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        if compact {
            return Some(self.dsync_compact_sheet(spec, window, cx));
        }
        let ws = cx.entity().downgrade();
        let mut dialog = if spec.alert {
            crate::design::Dialog::alert("delu-sync-dialog")
        } else {
            crate::design::Dialog::new("delu-sync-dialog")
        }
        .keys(
            &self.dialog_focus,
            move |_, cx| {
                let _ = ws.update(cx, |w, cx| w.dsync_dismiss(cx));
            },
            None::<fn(&mut Window, &mut App)>,
        )
        .w(px(spec.width))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .title(spec.title.clone());
        if let Some(description) = &spec.description {
            dialog = dialog.description(description.clone());
        }
        for el in spec.body {
            dialog = dialog.child(el);
        }
        let dialog = dialog.footer(spec.footer);
        Some(
            deferred(
                crate::design::scrim()
                    .id("delu-sync-scrim")
                    .debug_selector(|| "delu-sync-scrim".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| w.dsync_dismiss(cx)),
                    )
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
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
        if super::gate::sync_off() {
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

    /// The Compact placement: the same title, body and footer as a sheet rising
    /// from the bottom edge (the note sheet's pattern).
    fn dsync_compact_sheet(
        &self,
        spec: DialogSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let vh = f32::from(crate::window_frame::content(window).size.height);
        let vw = f32::from(crate::window_frame::content(window).size.width);
        let mut body_col = div()
            .id("delu-sync-sheet-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.));
        if let Some(description) = &spec.description {
            body_col = body_col.child(dim(description.clone()));
        }
        for el in spec.body {
            body_col = body_col.child(el);
        }
        let inner = div()
            .id("delu-sync-sheet")
            .debug_selector(|| "delu-sync-sheet".into())
            .relative()
            .w(px(vw))
            .h(px(vh * 0.85))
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
                    .h(px(5.))
                    .rounded(px(3.))
                    .bg(crate::design::color::border())
                    .mx_auto()
                    .mt(px(8.))
                    .mb(px(2.)),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(48.))
                    .px(px(24.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(20.))
                            .child(spec.title.clone()),
                    )
                    .child(
                        crate::design::Button::ghost("delu-sync-close")
                            .debug_selector(|| "delu-sync-close".into())
                            .sized(crate::design::ButtonSize::Sm)
                            .icon("x")
                            .aria_label("Close")
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_dismiss(cx))),
                    ),
            )
            .child(body_col)
            .child(
                div()
                    .flex_none()
                    .px(px(20.))
                    .pb(px(crate::delu_mobile::insets::foot(12.)))
                    .child(spec.footer),
            );
        let scrim = div()
            .id("delu-sync-scrim")
            .debug_selector(|| "delu-sync-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(crate::design::color::overlay())
            .round_window()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, _, cx| w.dsync_dismiss(cx)),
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

    fn dsync_expiry_text(&self, cx: &App) -> String {
        let ui = cx.global::<SyncUi>();
        let left_ms = ui.pairing_expiry_ms - crate::time::now_ms() as i64;
        if left_ms <= 0 {
            return "This code has expired. Make a new code.".to_owned();
        }
        let secs = left_ms / 1000;
        format!(
            "Expires in {}:{:02} \u{b7} after 10 minutes, make a new code",
            secs / 60,
            secs % 60
        )
    }

    fn dsync_add_sheet(&self, cx: &mut Context<Self>, err: &str) -> DialogSpec {
        let p = prefs::get();
        let host = p.delu_host();
        let ui = cx.global::<SyncUi>();
        let err_el = (!err.is_empty()).then(|| dim(err.to_owned()).into_any_element());
        let busy = ui.busy;
        let cancel = Button::ghost("delu-add-cancel")
            .sized(ButtonSize::Sm)
            .label("Cancel")
            .disabled(busy)
            .on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx)));
        match ui.join_payload.clone() {
            // Approving is offered only beside the fingerprint it is about.
            None => DialogSpec {
                title: "Add a device".into(),
                description: Some("On the new device, press Add this device. Paste or type what is below, then type the code.".into()),
                width: 480.,
                alert: false,
                body: vec![
                    code_display(&ui.manual_code),
                    mono_small(self.dsync_expiry_text(cx)).into_any_element(),
                    mono_small(format!("Vault ID {}", p.delu_vault_id)).into_any_element(),
                    mono_small(format!("Pairing ID {}", ui.pairing_id_text)).into_any_element(),
                    div()
                        .flex()
                        .child(
                            crate::settings::button("delu-add-copy", "Copy address and IDs")
                                .debug_name("delu-add-copy")
                                .icon("copy")
                                .on_click(cx.listener(|w, _, _, cx| w.dsync_copy_pairing(cx))),
                        )
                        .into_any_element(),
                    ink("Waiting for a device. The new device connects on its own. When it does, its name and fingerprint appear here for approval.").into_any_element(),
                    err_el.unwrap_or_else(|| div().into_any_element()),
                ],
                footer: div().flex().items_center().gap(px(8.)).child(cancel).into_any_element(),
            },
            Some(payload) => {
                let name = if payload.device_name.is_empty() {
                    "The new device".to_owned()
                } else {
                    payload.device_name.clone()
                };
                let fp =
                    super::dsync::format_fingerprint(&device_fingerprint(&payload.ed_public));
                DialogSpec {
                    title: format!("{name} wants to join"),
                    description: Some(format!("{host} \u{b7} this library")),
                    width: 480.,
                    alert: false,
                    body: vec![
                        dim("Fingerprint on the new device. Check it matches its screen").into_any_element(),
                        fp_box(&fp),
                        ink("Approve only if the new device shows the same fingerprint.").into_any_element(),
                        err_el.unwrap_or_else(|| div().into_any_element()),
                    ],
                    footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                        .child(Button::ghost("delu-approve-not-now").sized(ButtonSize::Sm).label("Not now").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                        .child(Button::primary("delu-approve-go").sized(ButtonSize::Sm).label(format!("Approve {name}")).disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_approve(cx))))
                        .into_any_element(),
                }
            }
        }
    }

    fn dsync_join_sheet(&self, cx: &mut Context<Self>, err: &str) -> DialogSpec {
        let p = prefs::get();
        let ui = cx.global::<SyncUi>();
        let err_el = (!err.is_empty()).then(|| dim(err.to_owned()).into_any_element());
        let busy = ui.busy;
        match ui.join_phase {
            JoinPhase::Form => DialogSpec {
                title: "Join a Delu Sync library".into(),
                description: Some("Type the code from a device that is already in.".into()),
                width: 480.,
                alert: false,
                body: vec![
                    dim("Delu Sync server \u{b7} your own server's https address").into_any_element(),
                    dsync_server_control(ui, "delu-join-server", 420.),
                    dim("Vault ID \u{b7} from the other device's screen").into_any_element(),
                    field("delu-join-vault", &ui.delu_vault.clone(), 420.).into_any_element(),
                    dim("Pairing ID \u{b7} from the other device's screen").into_any_element(),
                    field("delu-join-pairing", &ui.delu_pairing.clone(), 420.).into_any_element(),
                    dim("Pairing code \u{b7} 8 digits").into_any_element(),
                    field("delu-join-code", &ui.delu_code.clone(), 420.).into_any_element(),
                    dim("This device's name \u{b7} your other devices see it").into_any_element(),
                    field("delu-join-device", &ui.device.clone(), 420.).into_any_element(),
                    err_el.unwrap_or_else(|| div().into_any_element()),
                ],
                footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                    .child(Button::ghost("delu-join-cancel").sized(ButtonSize::Sm).label("Cancel").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                    .child(Button::primary("delu-join-go").debug_name("delu-join-go").sized(ButtonSize::Sm).label("Join").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_join_submit(cx))))
                    .into_any_element(),
            },
            JoinPhase::Waiting(fingerprint) => {
                let fp = super::dsync::format_fingerprint(&fingerprint);
                DialogSpec {
                    title: "Waiting for approval".into(),
                    description: None,
                    width: 448.,
                    alert: false,
                    body: vec![
                        ink("The other device hasn't approved this device yet. Keep this screen open.").into_any_element(),
                        dim("This device's fingerprint. The other device will show it to check").into_any_element(),
                        fp_box(&fp),
                        err_el.unwrap_or_else(|| div().into_any_element()),
                    ],
                    footer: div().flex().items_center().gap(px(8.))
                        .child(Button::ghost("delu-join-cancel2").sized(ButtonSize::Sm).label("Cancel").on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                        .into_any_element(),
                }
            }
            JoinPhase::Done => DialogSpec {
                title: format!("{} is in", p.device_name()),
                description: None,
                width: 448.,
                alert: false,
                body: vec![
                    ink(format!("This device now syncs with {}. Notes already here stay; the first sync merges them with the synced copy.", p.delu_host())).into_any_element(),
                ],
                footer: div().flex().items_center().gap(px(8.))
                    .child(Button::primary("delu-join-open-lib").sized(ButtonSize::Sm).label("Open library").on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                    .into_any_element(),
            },
        }
    }

    fn dsync_recover_sheet(&self, cx: &mut Context<Self>, err: &str) -> DialogSpec {
        let ui = cx.global::<SyncUi>();
        let err_el = (!err.is_empty()).then(|| dim(err.to_owned()).into_any_element());
        let busy = ui.busy;
        match ui.recover_phase {
            RecoverPhase::Form | RecoverPhase::Failed => DialogSpec {
                title: "Recover on this device".into(),
                description: Some("Use the recovery key from when Delu Sync was turned on.".into()),
                width: 480.,
                alert: false,
                body: vec![
                    dim("Delu Sync server \u{b7} your own server's https address").into_any_element(),
                    dsync_server_control(ui, "delu-rec-server", 420.),
                    dim("Vault ID").into_any_element(),
                    field("delu-rec-vault", &ui.delu_vault.clone(), 420.).into_any_element(),
                    dim("Recovery key").into_any_element(),
                    field("delu-rec-key", &ui.delu_recovery.clone(), 420.).into_any_element(),
                    dim("Paste or type it with or without dashes. The key stays on this device and is not stored after recovery.").into_any_element(),
                    err_el.unwrap_or_else(|| div().into_any_element()),
                ],
                footer: div().flex().items_center().gap(px(8.)).flex_wrap()
                    .child(Button::ghost("delu-rec-cancel").sized(ButtonSize::Sm).label("Cancel").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                    .child(Button::primary("delu-rec-go").sized(ButtonSize::Sm).label("Recover").disabled(busy).on_click(cx.listener(|w, _, _, cx| w.dsync_recover_submit(cx))))
                    .into_any_element(),
            },
            RecoverPhase::Working => DialogSpec {
                title: "Recover on this device".into(),
                description: None,
                width: 448.,
                alert: false,
                body: vec![
                    ink("Opening the synced copy\u{2026}").into_any_element(),
                    dim("\u{2713} Recovery key checked on this device").into_any_element(),
                    dim(format!("Downloading encrypted notes from {} \u{b7} First sync", prefs::get().delu_host())).into_any_element(),
                ],
                footer: div().flex().items_center().gap(px(8.))
                    .child(Button::ghost("delu-rec-cancel2").sized(ButtonSize::Sm).label("Cancel").on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                    .into_any_element(),
            },
            RecoverPhase::Done => DialogSpec {
                title: "Library recovered".into(),
                description: None,
                width: 448.,
                alert: false,
                body: vec![
                    ink(format!("This device is in Devices, and syncs with {}. Keep the recovery key where it is. It is still the only way back in if every device is lost.", prefs::get().delu_host())).into_any_element(),
                ],
                footer: div().flex().items_center().gap(px(8.))
                    .child(Button::primary("delu-rec-open-lib").sized(ButtonSize::Sm).label("Open library").on_click(cx.listener(|w, _, _, cx| w.dsync_close_sheet(cx))))
                    .into_any_element(),
            },
        }
    }

    // -- actions --------------------------------------------------------------

    pub(crate) fn dsync_delete_typed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn dsync_toggle(&mut self, cx: &mut Context<Self>) {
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

    fn dsync_turn_off(&mut self, cx: &mut Context<Self>) {
        let _ = prefs::update(|p| {
            p.delu_enabled = false;
            p.delu_stop = None;
            p.delu_line = None;
        });
        self.sync.native.delu_failed = None;
        self.sync.native.delu_stopped = false;
        self.sync.native.delu_returned.clear();
        self.sync.native.delu_failures = 0;
        self.sync.native.delu_debounce = delu_ports::CommitDebounce::default();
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
        self.sync_poke();
        cx.notify();
    }

    pub(crate) fn dsync_turn_on_begin(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.sync_library_root() else {
            self.show_toast("Open a library first, then turn Delu Sync on", cx);
            return;
        };
        let p = prefs::get();
        if !p.delu_starting_over.is_empty() && p.delu_root == root.to_string_lossy() {
            self.dsync_start_over_open(cx);
            return;
        }
        if p.delu_deleting
            && !p.delu_vault_id.trim().is_empty()
            && p.delu_root == root.to_string_lossy()
        {
            self.dsync_turn_on_after_delete(cx);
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
        // A secret still in its field is kept too, not only one entered.
        let secret = self.dsync_take_secret(cx);
        if !self.dsync_server_ready(cx) {
            return;
        }
        cx.global_mut::<SyncUi>().delu_error = None;
        self.dsync_ask_creation(
            secret,
            |_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.sheet == DeluSheet::None {
                    ui.sheet = DeluSheet::Consent;
                }
            },
            cx,
        );
        cx.notify();
    }

    /// The server field is the one place a server address comes from. Before a
    /// vault is bound, the press that needs the address saves what the field
    /// holds (typing alone saves nothing, M3). With no address the press stops
    /// and says so: Delu has no server to fall back on.
    fn dsync_server_ready(&mut self, cx: &mut Context<Self>) -> bool {
        self.dsync_commit_server(cx);
        if prefs::get().delu_has_server() {
            return true;
        }
        cx.global_mut::<SyncUi>().delu_error =
            Some("Type your server's https address first.".to_owned());
        cx.notify();
        false
    }

    /// Before a vault is bound, saves what the server field holds.
    fn dsync_commit_server(&mut self, cx: &mut Context<Self>) {
        if prefs::get().delu_vault_origin.trim().is_empty() {
            let typed = cx
                .global::<SyncUi>()
                .delu_server_own
                .read(cx)
                .text
                .trim()
                .to_owned();
            let _ = prefs::update(|p| p.delu_server_own = typed);
        }
    }

    /// What the creation-secret field holds, as it is to be saved for the server
    /// named. With no server it stays in the field: nothing typed or pasted is
    /// dropped.
    pub(crate) fn dsync_take_secret(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(String, SecretValue)> {
        let field = cx.global::<SyncUi>().delu_secret.clone();
        let text = field.read(cx).text.trim().to_owned();
        if text.is_empty() {
            return None;
        }
        self.dsync_commit_server(cx);
        let server = prefs::server_name(&prefs::get().delu_server_origin())?;
        field.update(cx, |f, cx| f.set_text("", cx));
        cx.global_mut::<SyncUi>().editing_secret = false;
        let key = super::dsync::creation_secret_key(&server);
        self.sync.native.delu_creation_saved.insert(server);
        self.show_toast("Creation secret saved for this server", cx);
        Some((key, SecretValue::new(text)))
    }

    /// Saves `secret`, asks the server named whether it would make a new copy
    /// with what this device has for it, and goes on with `then` unless it says
    /// no. A server that cannot be asked has not said no.
    pub(crate) fn dsync_ask_creation(
        &mut self,
        secret: Option<(String, SecretValue)>,
        then: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let origin = prefs::get().delu_server_origin();
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        cx.spawn(async move |this, cx| {
            let asked = origin.clone();
            let refused = off_ui!(cx, async move {
                if let Some((key, value)) = secret {
                    let _ = secrets.set(&key, value).await;
                }
                super::dsync::creation_refusal(&ports, secrets.as_ref(), &asked).await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                // The address was changed while this one was asked.
                if prefs::get().delu_server_origin() != origin {
                    return;
                }
                let ui = cx.global_mut::<SyncUi>();
                if let Some(why) = refused {
                    ui.advanced_open = true;
                    ui.delu_error = Some(why);
                } else {
                    if ui.sheet == DeluSheet::None {
                        ui.delu_error = None;
                    }
                    then(w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Turn on while a vault deletion is in its grace: cancel the deletion
    /// and resume if the vault still exists; if it is already gone (purged,
    /// or this device can no longer sign for it), clear the dead binding and
    /// fall through to the consent flow for a fresh vault (H1).
    fn dsync_turn_on_after_delete(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            self.dsync_finish_delete_gone(cx);
            return;
        };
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
                match outcome {
                    AfterDelete::Resumed => {
                        let _ = prefs::update(|q| {
                            q.delu_deleting = false;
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
                        w.dsync_finish_delete_gone(cx);
                    }
                    AfterDelete::Failed(f) => {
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
        let _ = prefs::update(|q| {
            q.delu_deleting = false;
            q.delu_enabled = false;
            q.delu_consent_pending = 0;
            q.delu_starting_over = String::new();
            q.delu_vault_id = String::new();
            q.delu_root = String::new();
            q.delu_vault_origin = String::new();
        });
    }

    /// The deleted vault is gone for good: clear its binding and fall through
    /// to the consent flow for a fresh vault.
    pub(crate) fn dsync_finish_delete_gone(&mut self, cx: &mut Context<Self>) {
        self.dsync_clear_dead_vault();
        self.dsync_turn_on_begin(cx);
    }

    /// Opens the consent sheet of a joined (1) or recovered (2) device and counts the notes it
    /// shares with the synced copy, so the sheet can say what the first sync does with them.
    fn dsync_ask_first_sync(&mut self, after: u8, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.consent_return = after;
        ui.sheet = DeluSheet::Consent;
        ui.delu_error = None;
        ui.join_preview = None;
        ui.join_checking = false;
        cx.notify();
        let p = prefs::get();
        let (Some(root), Ok(vault_id)) =
            (self.sync_library_root(), p.delu_vault_id.parse::<VaultId>())
        else {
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
            let _ = this.update(cx, |_w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.poll_gen != stamp {
                    return;
                }
                ui.join_checking = false;
                match preview {
                    Ok(preview) => ui.join_preview = Some(preview),
                    Err(e) => crate::logging::write(&format!("Delu Sync preview failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn dsync_consent_confirm(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        // M5: after Join/Recover the vault binding is already stored; accepting
        // here is what enables sync (and the first round). Nothing uploaded
        // before this point.
        let consent_return = cx.global::<SyncUi>().consent_return;
        if consent_return > 0 {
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
            match consent_return {
                1 => {
                    ui.sheet = DeluSheet::Join;
                    ui.join_phase = JoinPhase::Done;
                }
                _ => {
                    ui.sheet = DeluSheet::Recover;
                    ui.recover_phase = RecoverPhase::Done;
                }
            }
            self.sync.native.delu_debounce.edited(crate::time::now_ms());
            self.dsync_refresh_devices(cx);
            self.dsync_run(cx);
            cx.notify();
            return;
        }
        cx.global_mut::<SyncUi>().busy = true;
        // L8: a leftover prepared vault from an abandoned ceremony is
        // discarded first (its pending secrets deleted), never orphaned.
        let stale = cx.global_mut::<SyncUi>().prepared.take();
        let stale_id = stale.map(|p| p.session.vault_id);
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                if let Some(old) = stale_id {
                    let _ = client.discard_prepared(old).await;
                }
                client.prepare_vault().await
            })
            .await;
            let _ = this.update(cx, |_w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                match result {
                    Ok(prepared) => {
                        ui.recovery_text = prepared.recovery_key.to_string();
                        ui.kept_recovery = false;
                        ui.prepared = Some(prepared);
                        ui.sheet = DeluSheet::Recovery;
                    }
                    Err(e) => {
                        let f = super::dsync::failure_of_client(&e, false);
                        ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dsync_recovery_finish(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy || !cx.global::<SyncUi>().kept_recovery {
            return;
        }
        if cx.global::<SyncUi>().starting_over {
            self.dsync_start_over_finish(cx);
            return;
        }
        let Some(mut prepared) = cx.global_mut::<SyncUi>().prepared.take() else {
            return;
        };
        cx.global_mut::<SyncUi>().busy = true;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let p = prefs::get();
        let config = ClientConfig {
            server_origin: p.delu_server_origin(),
            device_name: p.device_name(),
            creation_secret: None,
        };
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let created_secret =
                    super::dsync::creation_secret_for(secrets.as_ref(), &config.server_origin)
                        .await;
                let config = ClientConfig {
                    creation_secret: created_secret,
                    ..config
                };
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
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                match result {
                    Ok(prepared) => {
                        let vault_id = prepared.session.vault_id;
                        ui.prepared = None;
                        ui.recovery_text.clear();
                        ui.kept_recovery = false;
                        ui.sheet = DeluSheet::None;
                        w.dsync_bind_new(vault_id, cx);
                    }
                    Err((e, prepared)) => {
                        let f = super::dsync::failure_of_client(&e, false);
                        if matches!(f, DeluFailure::Gated) {
                            // L8: the ceremony is over — discard the prepared
                            // vault and its shown key. The server asks for a
                            // creation secret: say so in the row, with Advanced
                            // open where it is added.
                            let vid = prepared.session.vault_id;
                            drop(prepared);
                            ui.prepared = None;
                            ui.recovery_text.clear();
                            ui.kept_recovery = false;
                            close_for_refusal(ui, f.sentence(&prefs::get().delu_host()));
                            w.dsync_discard_prepared(vid, cx);
                        } else {
                            ui.prepared = Some(prepared);
                            ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                        }
                    }
                }
                cx.notify();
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
        let Some(prepared) = cx.global_mut::<SyncUi>().prepared.take() else {
            self.dsync_close_sheet(cx);
            return;
        };
        self.dsync_discard_prepared(prepared.session.vault_id, cx);
        let ui = cx.global_mut::<SyncUi>();
        ui.recovery_text.clear();
        ui.kept_recovery = false;
        ui.starting_over = false;
        ui.delu_error = None;
        ui.sheet = DeluSheet::None;
        cx.notify();
    }

    /// Forgets a vault that was prepared and not made.
    fn dsync_discard_prepared(&mut self, vault_id: VaultId, cx: &mut Context<Self>) {
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let _ = off_ui!(cx, async move {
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
    fn dsync_bind_new(&mut self, vault_id: VaultId, cx: &mut Context<Self>) {
        let root = self.sync_library_root();
        let origin = prefs::get().delu_server_origin();
        let _ = prefs::update(|q| {
            q.delu_enabled = true;
            q.delu_stop = None;
            q.delu_starting_over.clear();
            if let Some(r) = &root {
                q.delu_root = r.to_string_lossy().into_owned();
            }
            q.delu_vault_id = vault_id.to_string();
            q.delu_vault_origin = origin;
        });
        self.sync.native.delu_failed = None;
        self.sync.native.delu_stopped = false;
        self.sync.native.delu_failures = 0;
        cx.global_mut::<SyncUi>().devices.clear();
        self.dsync_refresh_devices(cx);
        self.dsync_run(cx);
    }

    // -- start over -------------------------------------------------------------

    /// Says what "Start over" deletes and keeps. Nothing happens yet.
    pub(crate) fn dsync_start_over_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::StartOver;
        ui.delu_error = None;
        cx.notify();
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
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.delu_error = None;
        let stamp = ui.poll_gen;
        let stale = ui.prepared.take().map(|p| p.session.vault_id);
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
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
                if let Some(new) = began
                    && client.load_session(new).await?.is_some()
                {
                    return Ok(StartOver::Made(new));
                }
                let old = client
                    .load_session(old_id)
                    .await?
                    .ok_or(DeluFailure::DamagedState)?;
                let intact = match super::dsync::list_devices(
                    &ports,
                    &old.identity,
                    &config,
                    old_id,
                )
                .await
                {
                    Ok(_) => true,
                    Err(DeluFailure::VaultDeleting | DeluFailure::VaultGone) if began.is_some() => {
                        false
                    }
                    Err(DeluFailure::VaultDeleting | DeluFailure::VaultGone) => {
                        return Ok(StartOver::Overtaken);
                    }
                    Err(why) => return Err(why),
                };
                for unused in stale.into_iter().chain(began) {
                    let _ = client.discard_prepared(unused).await;
                }
                // Asked before a new recovery key is made and shown.
                let refused =
                    super::dsync::creation_refusal(&ports, secrets.as_ref(), &config.server_origin)
                        .await;
                if refused.is_some() {
                    return Ok(StartOver::Refused(!intact));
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
                        w.dsync_discard_prepared(prepared.session.vault_id, cx);
                    }
                    return;
                }
                match found {
                    Ok(StartOver::Made(new)) => {
                        ui.sheet = DeluSheet::None;
                        w.dsync_bind_new(new, cx);
                        Self::dsync_forget_state(old_id, cx);
                    }
                    Ok(StartOver::Ready(prepared, intact)) => {
                        // Nothing of an earlier try is left to carry on from.
                        if intact {
                            let _ = prefs::update(|q| q.delu_starting_over.clear());
                        }
                        ui.recovery_text = prepared.recovery_key.to_string();
                        ui.kept_recovery = false;
                        ui.prepared = Some(*prepared);
                        ui.starting_over = true;
                        ui.sheet = DeluSheet::Recovery;
                    }
                    Ok(StartOver::Overtaken) => w.dsync_leave_for_join(cx),
                    Ok(StartOver::Refused(old_deleting)) => {
                        close_for_refusal(ui, refused_start_over(old_deleting));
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
        if prefs::update(|q| q.delu_starting_over = new_id.to_string()).is_err() {
            let _ = prefs::update(|q| q.delu_starting_over = p.delu_starting_over);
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
        ui.delu_error = None;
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
                    Ok(mut client) => match client.load_session(old_id).await {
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
                        ui.recovery_text.clear();
                        ui.kept_recovery = false;
                        ui.starting_over = false;
                        ui.sheet = DeluSheet::None;
                        w.dsync_bind_new(new_id, cx);
                        Self::dsync_forget_state(old_id, cx);
                    }
                    Replaced::Overtaken => {
                        w.dsync_discard_prepared(new_id, cx);
                        w.dsync_leave_for_join(cx);
                    }
                    Replaced::Failed { why, old_deleting } => {
                        if !old_deleting {
                            let _ = prefs::update(|q| q.delu_starting_over.clear());
                        }
                        let host = prefs::get().delu_host();
                        if why == DeluFailure::Gated {
                            ui.recovery_text.clear();
                            ui.kept_recovery = false;
                            ui.starting_over = false;
                            close_for_refusal(ui, refused_start_over(old_deleting));
                            w.dsync_discard_prepared(new_id, cx);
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

    fn dsync_print_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::printing::SUPPORTED {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                "Printing needs macOS or Windows. Use Save as file instead.",
                cx,
            );
            return;
        }
        let key = cx.global::<SyncUi>().recovery_text.clone();
        let html = format!(
            "<html><body style=\"font-family: sans-serif; padding: 40px;\"><h1>Delu Sync recovery key</h1><p style=\"font-family: monospace; font-size: 20px;\">{key}</p><p>Keep this key somewhere safe. If you lose every device and this key, the synced copy can't be opened again. Your files on each device are not affected. Delupad does not keep a copy of this key.</p></body></html>"
        );
        let view = crate::printing::parent_of(window);
        cx.spawn_in(window, async move |this, cx| {
            let res = crate::printing::run(
                html,
                "Delu Sync recovery key".to_owned(),
                crate::printing::Job::Print,
                view,
                cx,
            )
            .await;
            let _ = this.update(cx, |w, cx| {
                if let Err(e) = res {
                    w.show_toast_kind(crate::ui::ToastKind::Error, &e, cx);
                }
            });
        })
        .detach();
    }

    fn dsync_save_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = cx.global::<SyncUi>().recovery_text.clone();
        let place = crate::save::ask("delu-recovery-key.txt", cx);
        cx.spawn_in(window, async move |this, cx| {
            let place = match place.await {
                Ok(Some(place)) => place,
                Ok(None) => return,
                Err(e) => {
                    log::warn!("recovery key: the save screen did not open: {e:#}");
                    let _ = this.update(cx, |w, cx| {
                        w.show_toast_kind(crate::ui::ToastKind::Error, crate::save::not_opened(), cx)
                    });
                    return;
                }
            };
            let written = off_ui!(cx, async move {
                    let path = place.local().to_path_buf();
                    let text = format!(
                        "Delu Sync recovery key\n\n{key}\n\nKeep this key somewhere safe. If you lose every device and this key, the synced copy can't be opened again. Your files on each device are not affected. Delupad does not keep a copy of this key.\n"
                    );
                    std::fs::write(&path, text)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt as _;
                        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                    }
                    place.finish()
                })
                .await;
            let _ = this.update(cx, |w, cx| match written {
                Ok(_) => w.show_toast("Recovery key saved. Keep it somewhere safe.", cx),
                Err(e) => {
                    log::warn!("recovery key not saved: {e:#}");
                    w.show_toast_kind(crate::ui::ToastKind::Error, "That file could not be saved", cx)
                }
            });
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
        if !self.flush(cx) {
            return;
        }
        self.sync.native.delu_running = true;
        self.sync.native.delu_failed = None;
        self.sync.status = Status::Syncing;
        self.sync.outcome = None;
        let allow_mass = std::mem::take(&mut self.sync.native.delu_allow_mass_next);
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let at = super::ui::now_secs_pub();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                super::dsync::run_round(&ports, secrets.as_ref(), &p, &root, vault_id, allow_mass)
                    .await
            })
            .await;
            let _ = this.update(cx, |w, cx| w.dsync_round_done(result, at, cx));
        })
        .detach();
    }

    /// H2: "Restore from the synced copy": write the base copies back over
    /// the local deletions a paused round refused, then sync normally.
    pub(crate) fn dsync_restore_mass(&mut self, cx: &mut Context<Self>) {
        if self.sync.native.delu_running || !self.flush(cx) {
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
        let secrets = self.dsync_secrets_arc(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let restored = off_ui!(cx, async move {
                super::dsync::restore_base_copy(&ports, secrets.as_ref(), &p, &root, vault_id).await
            })
            .await;
            let _ = this.update(cx, |w, cx| match restored {
                Ok(_) => w.dsync_run(cx),
                Err(e) => {
                    crate::logging::write(&format!("Delu Sync restore failed: {e}"));
                    let f = super::dsync::failure_of_engine(&e);
                    w.sync.native.delu_running = false;
                    w.sync.native.delu_failed = Some(f.sentence(&prefs::get().delu_host()));
                    w.sync.status =
                        Status::Failed(w.sync.native.delu_failed.clone().unwrap_or_default());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Runs one of the two calls of a device whose server went back. A merge
    /// that lands lets rounds run again; the next one sends what is new here.
    fn dsync_server_went_back(&mut self, call: EngineCall, cx: &mut Context<Self>) {
        let merging = call == EngineCall::Merge;
        if merging && (self.sync.native.delu_running || !self.flush(cx)) {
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
                    Ok(_) if merging => {
                        n.delu_returned.clear();
                        n.delu_stopped = false;
                        n.delu_failures = 0;
                        w.dsync_set_stop(None, cx);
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

    /// Brings the device list to the top of the settings page.
    fn dsync_show_devices(&mut self, cx: &mut Context<Self>) {
        self.dsync_refresh_devices(cx);
        let Some(row) = cx.global::<SyncUi>().devices_row.get() else {
            return;
        };
        self.scroll_settings_to(row.top(), cx);
    }

    pub(crate) fn dsync_round_done(
        &mut self,
        result: Result<delu_sync::engine::RoundReport, RoundError>,
        at: u64,
        cx: &mut Context<Self>,
    ) {
        let n = &mut self.sync.native;
        n.delu_running = false;
        #[cfg(not(target_family = "wasm"))]
        {
            n.calm_until_ms = crate::time::now_ms() + super::native::SETTLE_MS;
        }
        match result {
            Ok(report) => {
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
                // A change the server would not take still waits here: say why
                // and try again, further apart. Never "Synced".
                let waiting = report
                    .pending_push
                    .then(|| super::dsync::failure_of_refusal(report.refusal.as_ref()));
                // Nor while nothing of the other devices can be read.
                let unreadable = report.nothing_read.then_some(DeluFailure::NothingReadable);
                let told = match &waiting {
                    Some(why) if why.needs_you() => waiting.clone(),
                    _ => unreadable.or_else(|| waiting.clone()),
                };
                // "Slow down" is not a failure: the sync goes on after the pause.
                let held = matches!(told, Some(DeluFailure::RateLimited { .. }));
                n.delu_waiting = held;
                // A resend that is told to wait has no count: the last one stands.
                n.delu_progress = held.then(|| report.upload.or(n.delu_progress)).flatten();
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
                    n.delu_debounce = delu_ports::CommitDebounce::default();
                    n.delu_failures = 0;
                }
                // M2: an un-understood vault version stops rounds (and
                // signed requests) until the person toggles sync off/on. A
                // round that went through ends any other stop.
                n.delu_stopped = unknown;
                n.delu_failed = if unknown {
                    Some(DeluFailure::UpdateNeeded.sentence(""))
                } else {
                    told.as_ref()
                        .filter(|_| !held)
                        .map(|why| why.sentence(&prefs::get().delu_host()))
                };
                if let Some(why) = n.delu_failed.clone().filter(|_| told.is_some()) {
                    self.sync.status = Status::Failed(why);
                } else if held && !unknown {
                    self.sync.status = Status::Syncing;
                } else if !unknown {
                    let _ = prefs::update(|q| q.delu_last_sync_secs = at);
                    self.sync.status = Status::Synced(at);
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
            }
            Err(e) => {
                crate::logging::write(&format!("Delu Sync failed: {e}"));
                let f = DeluFailure::from(&e);
                n.delu_waiting = matches!(f, DeluFailure::RateLimited { .. });
                if n.delu_waiting {
                    n.delu_failed = None;
                    self.sync.status = Status::Syncing;
                } else {
                    n.delu_progress = None;
                    n.delu_failed = Some(f.sentence(&prefs::get().delu_host()));
                    self.sync.status = Status::Failed(n.delu_failed.clone().unwrap_or_default());
                }
                // Before a dead vault's binding is cleared below.
                self.dsync_after_failed_round(&f, cx);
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

    /// Window deactivated (the phone going to pocket is the same signal):
    /// flush pending Delu Sync changes at once instead of stranding them.
    pub(crate) fn dsync_background_flush(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return;
        }
        if self.sync.native.delu_debounce.pending()
            && !self.sync.native.delu_waiting
            && self.dsync_effective_root().is_some()
        {
            self.dsync_run(cx);
        }
    }

    fn dsync_refresh_devices(&mut self, cx: &mut Context<Self>) {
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
                    let server =
                        super::dsync::list_devices(&ports, &session.identity, &config, vault_id)
                            .await
                            .ok();
                    rows =
                        super::dsync::device_rows(server, &known, (&own_fp, &config.device_name));
                }
                rows
            })
            .await;
            let _ = this.update(cx, |_w, cx| {
                // Settings may never have been opened this run (the round that
                // triggered this refresh runs on app start): no SyncUi global
                // exists yet, and the group creates it on first draw.
                if !devices.is_empty() && cx.has_global::<SyncUi>() {
                    cx.global_mut::<SyncUi>().devices = devices;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn dsync_add_begin(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let Ok(vault_id) = p.delu_vault_id.parse::<VaultId>() else {
            return;
        };
        crate::logging::write("Delu Sync add-device tapped");
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.delu_error = None;
        ui.poll_gen += 1;
        let stamp = ui.poll_gen;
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
                let head = super::dsync::approver_head(&session).ok_or(
                    delu_sync::client::ClientError::WrongState(
                        "sync once first, then add a device",
                    ),
                )?;
                let invite = client.open_pairing(&session).await?;
                let (_hello, approver) = client
                    .start_manual_approver(&session, invite.pairing_id, head, &code)
                    .await?;
                Ok::<_, delu_sync::client::ClientError>((invite, code, approver))
            })
            .await;
            match opened {
                Ok((invite, code, approver)) => {
                    let cut = 4.min(code.len());
                    let display = format!("{} {}", &code[..cut], &code[cut..]);
                    let _ = this.update(cx, |w, cx| {
                        let ui = cx.global_mut::<SyncUi>();
                        if ui.poll_gen != stamp {
                            return;
                        }
                        ui.busy = false;
                        ui.pairing_id_text = invite.pairing_id.to_string();
                        ui.manual_ctx = Some(PairContext {
                            vault_id: invite.vault_id,
                            pairing_id: invite.pairing_id,
                        });
                        ui.invite = Some(invite);
                        ui.manual_code = display;
                        ui.manual_approver = Some(approver);
                        ui.manual_key = None;
                        ui.join_payload = None;
                        ui.pairing_expiry_ms = crate::time::now_ms() as i64 + 10 * 60 * 1000;
                        ui.sheet = DeluSheet::AddDevice;
                        cx.notify();
                        w.dsync_add_poll(stamp, cx);
                    });
                }
                Err(e) => {
                    crate::logging::write(&format!("Delu Sync add-device failed: {e}"));
                    let _ = this.update(cx, |w, cx| {
                        let sentence = super::dsync::failure_of_client(&e, false)
                            .sentence(&prefs::get().delu_host());
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        ui.delu_error = Some(sentence.clone());
                        w.show_toast_kind(crate::ui::ToastKind::Error, &sentence, cx);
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
                        cx.global_mut::<SyncUi>().delu_error =
                            Some(DeluFailure::Expired.sentence(&prefs::get().delu_host()));
                        cx.notify();
                    });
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
                        // Typed-code PAKE only (L9): the QR poll is gone with
                        // the QR image; a 410 surfaces as Expired (M1).
                        let gone = |e: &delu_sync::client::ClientError| {
                            matches!(
                                e,
                                delu_sync::client::ClientError::Rejected { code, .. }
                                    if code == "gone"
                            )
                        };
                        if has_approver && tick_key.is_none() {
                            match client.poll_manual_msg_a(&session, ctx).await {
                                Ok(msg_a) => return Ok(Tick::MsgA(msg_a)),
                                Err(e) if gone(&e) => return Err(e),
                                Err(_) => {}
                            }
                        }
                        if let Some(key) = &tick_key {
                            let mut arr = [0u8; 32];
                            if key.len() == 32 {
                                arr.copy_from_slice(key);
                            }
                            match client.poll_manual_join(&session, ctx, &arr).await {
                                Ok(payload) => return Ok(Tick::Found(payload)),
                                Err(e) if gone(&e) => return Err(e),
                                Err(_) => {}
                            }
                        }
                        Ok(Tick::Waiting)
                    }
                    .await;
                    (outcome, tick_invite)
                })
                .await;
                invite = back_invite;
                match outcome {
                    Ok(Tick::Found(payload)) => {
                        let _ = this.update(cx, |_w, cx| {
                            let ui = cx.global_mut::<SyncUi>();
                            ui.join_payload = Some(payload);
                            ui.invite = invite.take();
                            ui.manual_approver = approver.take();
                            ui.manual_key = manual_key.take();
                            cx.notify();
                        });
                        return;
                    }
                    Ok(Tick::MsgA(msg_a)) => {
                        if let Some(app) = approver.take() {
                            match app.finish(&msg_a) {
                                Ok(key) => manual_key = Some(key.to_vec()),
                                Err(_) => {
                                    let _ = this.update(cx, |_w, cx| {
                                        cx.global_mut::<SyncUi>().delu_error = Some(
                                            DeluFailure::WrongCode
                                                .sentence(&prefs::get().delu_host()),
                                        );
                                        cx.notify();
                                    });
                                }
                            }
                        }
                    }
                    Ok(Tick::Waiting) => {}
                    Err(e) => {
                        let f = super::dsync::failure_of_client(&e, false);
                        if matches!(f, DeluFailure::Expired) {
                            let _ = this.update(cx, |_w, cx| {
                                let ui = cx.global_mut::<SyncUi>();
                                ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                                cx.notify();
                            });
                            break;
                        }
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

    fn dsync_approve(&mut self, cx: &mut Context<Self>) {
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
        let manual_ctx = ui
            .manual_ctx
            .or_else(|| ui.manual_approver.as_ref().map(|a| a.ctx()));
        ui.busy = true;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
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
                    let head = super::dsync::approver_head(&session).ok_or(
                        delu_sync::client::ClientError::WrongState("sync once first, then approve"),
                    )?;
                    if let (Some(key), Some(ctx)) = (&manual_key, manual_ctx) {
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
                match result {
                    Ok(()) => {
                        ui.sheet = DeluSheet::None;
                        ui.join_payload = None;
                        ui.manual_approver = None;
                        ui.manual_key = None;
                        ui.poll_gen += 1;
                        cx.notify();
                        w.show_toast("Device added. It will sync in a moment.", cx);
                        w.dsync_refresh_devices(cx);
                        w.dsync_run(cx);
                    }
                    Err(e) => {
                        ui.invite = invite_back;
                        ui.delu_error = Some(
                            super::dsync::failure_of_client(&e, false)
                                .sentence(&prefs::get().delu_host()),
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn dsync_copy_pairing(&mut self, cx: &mut Context<Self>) {
        let p = prefs::get();
        let text = super::dsync::pairing_text(
            &p.delu_server_origin(),
            &p.delu_vault_id,
            &cx.global::<SyncUi>().pairing_id_text,
        );
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.show_toast("Address and IDs copied", cx);
    }

    /// Fills the join form when the line another device copied was pasted,
    /// into whichever box.
    pub(crate) fn dsync_paste_pairing(&mut self, into: &Entity<TextField>, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        if ui.sheet != DeluSheet::Join || !matches!(ui.join_phase, JoinPhase::Form) {
            return;
        }
        let Some((server, vault, pairing)) = super::dsync::parse_pairing_text(&into.read(cx).text)
        else {
            return;
        };
        let server_field = ui.delu_server_own.clone();
        let (vault_field, pairing_field) = (ui.delu_vault.clone(), ui.delu_pairing.clone());
        into.update(cx, |f, cx| f.set_text("", cx));
        let p = prefs::get();
        // A device that already has a server keeps it, and says so.
        let other = if p.delu_vault_origin.trim().is_empty() {
            server_field.update(cx, |f, cx| f.set_text(&server, cx));
            false
        } else {
            prefs::server_name(&server) != prefs::server_name(&p.delu_server_origin())
        };
        vault_field.update(cx, |f, cx| f.set_text(&vault.to_string(), cx));
        pairing_field.update(cx, |f, cx| f.set_text(&pairing.to_string(), cx));
        cx.global_mut::<SyncUi>().delu_error = other.then(|| {
            format!(
                "That was copied for another server. This library is on {}.",
                p.delu_host()
            )
        });
        cx.notify();
    }

    /// The recovery form, empty but for the vault this device already knows.
    fn dsync_recover_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::Recover;
        ui.recover_phase = RecoverPhase::Form;
        ui.delu_error = None;
        let (vault, key) = (ui.delu_vault.clone(), ui.delu_recovery.clone());
        let known = prefs::get().delu_vault_id;
        vault.update(cx, |f, cx| f.set_text(&known, cx));
        key.update(cx, |f, cx| f.set_text("", cx));
        cx.notify();
    }

    pub(crate) fn dsync_join_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::Join;
        // Pairing is by typed code only (owner decision): the form is the join.
        ui.join_phase = JoinPhase::Form;
        ui.delu_error = None;
        let device = ui.device.clone();
        let spent = [
            ui.delu_vault.clone(),
            ui.delu_pairing.clone(),
            ui.delu_code.clone(),
        ];
        // A new attempt starts empty: the last one's ids and code are spent.
        for field in spent {
            field.update(cx, |f, cx| f.set_text("", cx));
        }
        // A name to start with, which can be changed before joining.
        if device.read(cx).text.trim().is_empty() {
            device.update(cx, |f, cx| f.set_text(&prefs::default_device(), cx));
        }
        cx.notify();
    }

    /// Test-only sheet opener for the render tests (mockup sections 1-8):
    /// `which` 0 consent, 1 recovery, 3 add-show, 4 add-approve,
    /// 5 join-form, 7 join-waiting, 8 join-done, 9 recover-form,
    /// 10 recover-working, 11 recover-done, 12 remove, 13 delete,
    /// 14 consent-after-join, 15 consent-after-recover.
    #[cfg(any(test, feature = "debug-api"))]
    pub(crate) fn dsync_show_for_test(&mut self, cx: &mut Context<Self>, which: u8) {
        use delu_crypt::device_fingerprint_text;
        let ui = cx.global_mut::<SyncUi>();
        ui.delu_error = None;
        ui.busy = false;
        match which {
            0 => ui.sheet = DeluSheet::Consent,
            1 => {
                ui.sheet = DeluSheet::Recovery;
                ui.recovery_text = "7K2Q-4M9X-8T3A-6BPD-K5R9-2W7C-9H3F".into();
                ui.kept_recovery = false;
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
            5 => {
                ui.sheet = DeluSheet::Join;
                ui.join_phase = JoinPhase::Form;
            }
            6 => {
                ui.sheet = DeluSheet::Join;
                ui.join_phase = JoinPhase::Form;
            }
            7 => {
                ui.sheet = DeluSheet::Join;
                ui.join_phase = JoinPhase::Waiting(device_fingerprint(&[3u8; 32]));
            }
            8 => {
                ui.sheet = DeluSheet::Join;
                ui.join_phase = JoinPhase::Done;
            }
            9 => {
                ui.sheet = DeluSheet::Recover;
                ui.recover_phase = RecoverPhase::Form;
            }
            10 => {
                ui.sheet = DeluSheet::Recover;
                ui.recover_phase = RecoverPhase::Working;
            }
            11 => {
                ui.sheet = DeluSheet::Recover;
                ui.recover_phase = RecoverPhase::Done;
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
            14 => {
                ui.sheet = DeluSheet::Consent;
                ui.consent_return = 1;
                ui.join_checking = false;
                ui.join_preview = Some(delu_sync::engine::JoinPreview {
                    same: 9,
                    differ: 3,
                    ..Default::default()
                });
            }
            15 => {
                ui.sheet = DeluSheet::Consent;
                ui.consent_return = 2;
            }
            16 => {
                ui.sheet = DeluSheet::None;
                ui.advanced_open = true;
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

    fn dsync_join_submit(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy || !self.dsync_server_ready(cx) {
            return;
        }
        let ui = cx.global::<SyncUi>();
        let vault_text = ui.delu_vault.read(cx).text.trim().to_owned();
        let pairing_text = ui.delu_pairing.read(cx).text.trim().to_owned();
        let code = ui.delu_code.read(cx).text.trim().to_owned();
        let vault_id = match super::dsync::parse_vault_id(&vault_text) {
            Ok(v) => v,
            Err(f) => {
                cx.global_mut::<SyncUi>().delu_error = Some(f.sentence(&prefs::get().delu_host()));
                cx.notify();
                return;
            }
        };
        let pairing_id = match super::dsync::parse_pairing_id(&pairing_text) {
            Ok(v) => v,
            Err(f) => {
                cx.global_mut::<SyncUi>().delu_error = Some(f.sentence(&prefs::get().delu_host()));
                cx.notify();
                return;
            }
        };
        if code.is_empty() {
            cx.global_mut::<SyncUi>().delu_error =
                Some("Type the 8-digit code from the other device.".to_owned());
            cx.notify();
            return;
        }
        cx.global_mut::<SyncUi>().busy = true;
        cx.global_mut::<SyncUi>().delu_error = None;
        cx.global_mut::<SyncUi>().poll_gen += 1;
        let stamp = cx.global::<SyncUi>().poll_gen;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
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
                        ui.join_phase = JoinPhase::Waiting(device_fingerprint(&identity.ed_pub()));
                        cx.notify();
                        w.dsync_join_collect(identity, progress, stamp, cx);
                    });
                }
                Err(e) => {
                    let _ = this.update(cx, |_w, cx| {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        let f = super::dsync::failure_of_client(&e, false);
                        // L2: only a code/authentication failure reads as a wrong
                        // code; offline/clock/gated/revoked failures say so.
                        ui.delu_error = Some(match f {
                            DeluFailure::Expired
                            | DeluFailure::Unreachable
                            | DeluFailure::ClockSkew
                            | DeluFailure::Gated
                            | DeluFailure::Revoked => f.sentence(&prefs::get().delu_host()),
                            _ => DeluFailure::WrongCode.sentence(&prefs::get().delu_host()),
                        });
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
        cx: &mut Context<Self>,
    ) {
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let (mut identity, mut progress) = (identity, progress);
            loop {
                let alive = this
                    .update(cx, |_w, cx| {
                        let ui = cx.global::<SyncUi>();
                        ui.poll_gen == stamp && ui.sheet == DeluSheet::Join
                    })
                    .unwrap_or(false);
                if !alive {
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
                match result {
                    Ok(session) => {
                        let vault_id = session.vault_id;
                        let _ = this.update(cx, |w, cx| {
                            // M5: bind the vault, then consent on this device
                            // before anything uploads (the first round waits
                            // for acceptance in dsync_consent_confirm).
                            let root = w.sync_library_root();
                            let origin = prefs::get().delu_server_origin();
                            let _ = prefs::update(|q| {
                                if let Some(r) = &root {
                                    q.delu_root = r.to_string_lossy().into_owned();
                                }
                                q.delu_vault_id = vault_id.to_string();
                                q.delu_vault_origin = origin;
                                q.delu_enabled = false;
                                q.delu_consent_pending = 1;
                                q.delu_starting_over.clear();
                            });
                            w.dsync_ask_first_sync(1, cx);
                        });
                        return;
                    }
                    Err(delu_sync::client::ClientError::Pending) => {}
                    Err(e) => {
                        let _ = this.update(cx, |_w, cx| {
                            let ui = cx.global_mut::<SyncUi>();
                            ui.delu_error = Some(
                                super::dsync::failure_of_client(&e, false)
                                    .sentence(&prefs::get().delu_host()),
                            );
                            ui.join_phase = JoinPhase::Form;
                            cx.notify();
                        });
                        return;
                    }
                }
                let _ = cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    fn dsync_recover_submit(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy || !self.dsync_server_ready(cx) {
            return;
        }
        let ui = cx.global::<SyncUi>();
        let vault_text = ui.delu_vault.read(cx).text.trim().to_owned();
        let key_text = ui.delu_recovery.read(cx).text.trim().to_owned();
        let vault_id = match super::dsync::parse_vault_id(&vault_text) {
            Ok(v) => v,
            Err(f) => {
                cx.global_mut::<SyncUi>().delu_error = Some(f.sentence(&prefs::get().delu_host()));
                cx.notify();
                return;
            }
        };
        let recovery_key = match super::dsync::parse_recovery_key(&key_text) {
            Ok(k) => k,
            Err(f) => {
                cx.global_mut::<SyncUi>().delu_error = Some(f.sentence(&prefs::get().delu_host()));
                cx.global_mut::<SyncUi>().recover_phase = RecoverPhase::Failed;
                cx.notify();
                return;
            }
        };
        let ui2 = cx.global_mut::<SyncUi>();
        ui2.busy = true;
        ui2.recover_phase = RecoverPhase::Working;
        ui2.delu_error = None;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let result = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                client.recover(vault_id, &recovery_key).await
            })
            .await;
            let _ = this.update(cx, |w, cx| match result {
                Ok(session) => {
                    // M5: bind the vault, then consent before the first round.
                    let recovery_f = {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        ui.delu_recovery.clone()
                    };
                    recovery_f.update(cx, |f, cx| f.set_text("", cx));
                    let root = w.sync_library_root();
                    let origin = prefs::get().delu_server_origin();
                    let _ = prefs::update(|q| {
                        if let Some(r) = &root {
                            q.delu_root = r.to_string_lossy().into_owned();
                        }
                        q.delu_vault_id = session.vault_id.to_string();
                        q.delu_vault_origin = origin;
                        q.delu_enabled = false;
                        q.delu_consent_pending = 2;
                        q.delu_starting_over.clear();
                    });
                    w.dsync_ask_first_sync(2, cx);
                }
                Err(e) => {
                    let ui = cx.global_mut::<SyncUi>();
                    ui.busy = false;
                    let f = super::dsync::failure_of_client(&e, true);
                    ui.recover_phase = RecoverPhase::Failed;
                    ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Finds which devices the open sheet's removal would leave without the
    /// new key, to name them before the press.
    fn dsync_remove_check(&mut self, cx: &mut Context<Self>) {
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
        let secrets = self.dsync_secrets_arc(cx);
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
        if !self.flush(cx) {
            return;
        }
        cx.global_mut::<SyncUi>().busy = true;
        self.sync.native.delu_running = true;
        self.sync.status = Status::Syncing;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let at = super::ui::now_secs_pub();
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
                let round =
                    super::dsync::run_round(&ports, secrets.as_ref(), &p, &root, vault_id, false)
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
                    Ok(_) => {
                        ui.sheet = DeluSheet::None;
                        ui.remove_target = None;
                        w.dsync_refresh_devices(cx);
                        // Publishes the list without it, under the new key.
                        w.dsync_run(cx);
                    }
                    Err(e) => {
                        let f = super::dsync::failure_of_engine(&e);
                        ui.delu_error = Some(f.sentence(&prefs::get().delu_host()));
                        // Name the device that turned up before the next press.
                        if matches!(e, delu_sync::engine::EngineError::UnnamedDevices) {
                            ui.remove_unlisted = None;
                            w.dsync_remove_check(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
        let secrets = self.dsync_secrets_arc(cx);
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
                Ok(()) => {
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

    fn dsync_cancel_delete(&mut self, cx: &mut Context<Self>) {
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
        let secrets = self.dsync_secrets_arc(cx);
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
                Ok(()) => {
                    let _ = prefs::update(|q| q.delu_deleting = false);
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
                                "The vault is already gone from the server. Turn Delu Sync on to start a new one.",
                                cx,
                            );
                            cx.notify();
                        }
                        // Another device already cancelled: vault is active.
                        DeluFailure::AlreadyActive => {
                            let _ = prefs::update(|q| q.delu_deleting = false);
                            w.show_toast(
                                "That vault is already active on the server.",
                                cx,
                            );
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
}
