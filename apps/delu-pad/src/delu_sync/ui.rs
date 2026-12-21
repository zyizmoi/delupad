//! What sync draws: the status line, the conflict banner, the merge view and the Settings
//! section. Colours are the design tokens (design/design-notes.md); parts are the design system's.

#[cfg(not(target_family = "wasm"))]
use gpui::prelude::FluentBuilder;
use gpui::*;

#[cfg(not(target_family = "wasm"))]
use super::EmbedPhase;
#[cfg(not(target_family = "wasm"))]
use super::model::Status;
#[cfg(not(target_family = "wasm"))]
use super::native::{shared_secrets, shared_secrets_if_opened};
use super::prefs;
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Badge, Field, FieldSize, Switch};
#[cfg(not(target_family = "wasm"))]
use crate::design::{Button, ButtonSize};
use crate::input::{TextField, TextFieldEvent};

/// A URL's host, without user info or port. `None` when there is no scheme and host yet.
fn host_of(url: &str) -> Option<String> {
    let url = url.trim();
    if let Some((_, rest)) = url.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next()?;
        let host = authority.rsplit('@').next()?.split(':').next()?;
        return (!host.is_empty()).then(|| host.to_owned());
    }
    // An ssh remote: `git@github.com:owner/repo.git`, or `github.com:owner/repo.git`.
    let before = url.split_once(':')?.0;
    let host = before.rsplit('@').next()?;
    (!host.is_empty() && !host.contains(['/', '\\'])).then(|| host.to_owned())
}

fn now_secs() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Which Delu Sync sheet (mockup sections 2-9) is open, if any. Sheets draw as
/// cards inside the Delu Sync group, so Settings itself stays put.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DeluSheet {
    #[default]
    None,
    Consent,
    Recovery,
    Gated,
    AddDevice,
    Join,
    Recover,
    RemoveDevice,
    DeleteVault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AddPhase {
    #[default]
    ShowCode,
    Approve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum JoinPhase {
    #[default]
    Form,
    Waiting,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RecoverPhase {
    #[default]
    Form,
    Working,
    Done,
    Failed,
}

/// Settings state that is not saved: the text fields.
pub(crate) struct SyncUi {
    pub(crate) remote: Entity<TextField>,
    pub(crate) user: Entity<TextField>,
    pub(crate) device: Entity<TextField>,
    pub(crate) token: Entity<TextField>,
    pub(crate) editing_token: bool,
    pub(crate) delu_server_own: Entity<TextField>,
    pub(crate) delu_secret: Entity<TextField>,
    pub(crate) editing_secret: bool,
    pub(crate) delu_vault: Entity<TextField>,
    pub(crate) delu_pairing: Entity<TextField>,
    pub(crate) delu_code: Entity<TextField>,
    pub(crate) delu_recovery: Entity<TextField>,
    pub(crate) delu_delete: Entity<TextField>,
    pub(crate) advanced_open: bool,
    pub(crate) sheet: DeluSheet,
    pub(crate) add_phase: AddPhase,
    pub(crate) join_phase: JoinPhase,
    pub(crate) recover_phase: RecoverPhase,
    pub(crate) kept_recovery: bool,
    pub(crate) recovery_text: String,
    pub(crate) manual_code: String,
    pub(crate) pairing_id_text: String,
    pub(crate) invite: Option<delu_sync::qr::PairingInvite>,
    pub(crate) joiner: Option<delu_sync::client::DeviceIdentity>,
    pub(crate) manual_join: Option<delu_sync::client::ManualJoinProgress>,
    pub(crate) join_payload: Option<delu_crypt::JoinPayload>,
    pub(crate) manual_approver: Option<delu_sync::client::ManualApprover>,
    pub(crate) manual_ctx: Option<delu_crypt::PairContext>,
    /// 0 = create consent, 1 = consent after Join collect, 2 = after Recover
    /// (M5): nothing uploads until the person accepts on this device.
    pub(crate) consent_return: u8,
    pub(crate) manual_key: Option<Vec<u8>>,
    pub(crate) prepared: Option<delu_sync::client::PreparedVault>,
    pub(crate) devices: Vec<super::dsync::ServerDevice>,
    pub(crate) delu_error: Option<String>,
    pub(crate) busy: bool,
    pub(crate) poll_gen: u64,
    pub(crate) remove_target: Option<super::dsync::ServerDevice>,
    pub(crate) pairing_expiry_ms: i64,
    _subs: Vec<Subscription>,
}

impl Global for SyncUi {}

pub(crate) fn ensure_ui(cx: &mut Context<Workspace>) {
    if cx.has_global::<SyncUi>() {
        return;
    }
    let p = prefs::get();
    let make = |hint: &str, text: &str, mono: bool, masked: bool, cx: &mut Context<Workspace>| {
        let (text, hint) = (text.to_owned(), hint.to_owned());
        cx.new(|cx| {
            let mut f = TextField::new(hint, cx);
            f.mono = mono;
            f.size = 12.5;
            f.line_height = 18.;
            f.placeholder_color = delu::color(Token::Ink3);
            // Secrets draw as dots only (typing, paste, screen readers).
            f.masked = masked;
            f.set_text(&text, cx);
            f
        })
    };
    let remote = make(
        "https://github.com/you/notes.git",
        &p.remote,
        true,
        false,
        cx,
    );
    let user = make("git", &p.user, true, false, cx);
    let device = make(
        &crate::delu_sync::prefs::default_device(),
        &p.device,
        false,
        false,
        cx,
    );
    let token = make("Paste an access token", "", true, true, cx);
    let delu_server_own = make(
        "https://sync.example.com",
        &p.delu_server_own,
        true,
        false,
        cx,
    );
    let delu_secret = make("Creation secret", "", true, true, cx);
    let delu_vault = make("Vault ID", "", true, false, cx);
    let delu_pairing = make("Pairing ID", "", true, true, cx);
    let delu_code = make("8 digits", "", true, true, cx);
    let delu_recovery = make(
        "Paste or type it with or without dashes",
        "",
        true,
        true,
        cx,
    );
    let delu_delete = make("Type DELETE to begin", "", true, false, cx);
    let mut subs = Vec::new();
    subs.push(cx.subscribe(&remote, |w, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed) {
            let t = f.read(cx).text.trim().to_owned();
            let _ = prefs::update(|p| p.remote = t);
            w.sync_poke();
            cx.notify();
        }
    }));
    subs.push(cx.subscribe(&user, |_, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed) {
            let t = f.read(cx).text.trim().to_owned();
            let _ = prefs::update(|p| p.user = t);
        }
    }));
    subs.push(cx.subscribe(&device, |_, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed) {
            let t = f.read(cx).text.trim().to_owned();
            let _ = prefs::update(|p| p.device = t);
        }
    }));
    #[cfg(not(target_family = "wasm"))]
    subs.push(
        cx.subscribe(&token, |w, f, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit => {
                let t = f.read(cx).text.trim().to_owned();
                let remote = prefs::get().remote;
                if !t.is_empty() {
                    shared_secrets(cx).set_token(&remote, &t);
                }
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<SyncUi>().editing_token = false;
                w.sync.status = Status::Off;
                cx.notify();
            }
            TextFieldEvent::Cancel => {
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<SyncUi>().editing_token = false;
                cx.notify();
            }
            _ => {}
        }),
    );
    subs.push(
        cx.subscribe(&delu_server_own, |w, f, ev: &TextFieldEvent, cx| {
            // Saved on Submit only (M3): a half-typed address must never become
            // the origin a round signs for. While a vault is bound the field
            // is not shown at all (read-only effective origin instead).
            if matches!(ev, TextFieldEvent::Submit) {
                let t = f.read(cx).text.trim().to_owned();
                let _ = prefs::update(|p| p.delu_server_own = t);
                w.sync_poke();
                cx.notify();
            }
        }),
    );
    subs.push(
        cx.subscribe(&delu_secret, |w, f, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit => {
                let t = f.read(cx).text.trim().to_owned();
                if !t.is_empty() {
                    let prefs_now = prefs::get();
                    let host = super::dsync::host_of(&prefs_now.delu_server_origin())
                        .unwrap_or_else(|| "delu-sync.example.workers.dev".to_owned());
                    #[cfg(not(target_family = "wasm"))]
                    {
                        shared_secrets(cx).set_creation_secret(&host, &t);
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        let secrets = w.dsync_secrets_arc(cx);
                        let key = format!("delu-creation-secret:{host}");
                        let value = t.clone();
                        cx.spawn(async move |_, _| {
                            let _ = secrets.set(&key, delu_ports::SecretValue::new(value)).await;
                        })
                        .detach();
                    }
                    w.sync.native.delu_creation_saved.insert(host);
                    w.show_toast("Creation secret saved for this server", cx);
                }
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<SyncUi>().editing_secret = false;
                cx.notify();
            }
            TextFieldEvent::Cancel => {
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<SyncUi>().editing_secret = false;
                cx.notify();
            }
            _ => {}
        }),
    );
    subs.push(
        cx.subscribe(&delu_delete, |w, _f, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) {
                w.dsync_delete_typed(cx);
            }
        }),
    );
    cx.set_global(SyncUi {
        remote,
        user,
        device,
        token,
        editing_token: false,
        delu_server_own,
        delu_secret,
        editing_secret: false,
        delu_vault,
        delu_pairing,
        delu_code,
        delu_recovery,
        delu_delete,
        advanced_open: false,
        sheet: DeluSheet::None,
        add_phase: AddPhase::ShowCode,
        join_phase: JoinPhase::Form,
        recover_phase: RecoverPhase::Form,
        kept_recovery: false,
        recovery_text: String::new(),
        manual_code: String::new(),
        pairing_id_text: String::new(),
        invite: None,
        joiner: None,
        manual_join: None,
        join_payload: None,
        manual_approver: None,
        manual_ctx: None,
        consent_return: 0,
        manual_key: None,
        prepared: None,
        devices: Vec::new(),
        delu_error: None,
        busy: false,
        poll_gen: 0,
        remove_target: None,
        pairing_expiry_ms: 0,
        _subs: subs,
    });
}

fn row(
    title: &'static str,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    crate::settings::row_named(title, Some(desc.into()), control, "sync-row-title")
        .into_any_element()
}

pub(crate) fn field(id: &'static str, f: &Entity<TextField>, w: f32) -> impl IntoElement {
    Field::new(id)
        .sized(FieldSize::Sm)
        .w(px(w))
        .child(div().flex_1().min_w_0().child(f.clone()))
}

/// A settings row with owned title/description text (Delu Sync device rows).
pub(crate) fn row_pub(
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    crate::settings::row_named(title, Some(desc.into()), control, "sync-row-title")
        .into_any_element()
}

/// The Delu Sync row's words while the gate holds, shared by every gated caller.
pub(crate) const DELU_SYNC_OFF_DESC: &str = "Off: nothing is uploaded. On: notes are encrypted on this device first, and the encrypted copy is kept on the server below.";

/// A greyed-out sync row for a build that cannot sync (beta, and Delu Sync on
/// the web): the live row's words in the disabled ink, a small trailing
/// “Coming soon” badge and an off switch at half opacity. The switch only
/// draws — nothing takes the click, so nothing behind the row can start.
pub(crate) fn coming_soon_row(title: &'static str, desc: &'static str) -> AnyElement {
    crate::settings::row_off(
        title,
        Some(desc.into()),
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .debug_selector(|| "sync-coming-soon".to_owned())
                    .child(
                        Badge::outline("Coming soon")
                            .text_color(crate::design::color::muted_foreground()),
                    ),
            )
            .child(Switch::new(false).disabled(true)),
    )
    .into_any_element()
}

/// The wall clock in Unix seconds, for Delu Sync status lines.
pub(crate) fn now_secs_pub() -> u64 {
    now_secs()
}

/// The most of a key file that is read (and the most an Android pick copies).
const SSH_KEY_MAX: u64 = 64 * 1024;

impl Workspace {
    /// "Choose your SSH key": the system's open panel hands the app that one file (the sandbox
    /// allows nothing more); its text is checked and kept in the keychain for this remote's host.
    /// The text is never logged or shown, and the file is read once, at most 64 KiB of it.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sync_choose_ssh_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let remote = prefs::get().remote;
        let picked = crate::picked::files(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Use This Key".into()),
                extensions: None,
            },
            SSH_KEY_MAX,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(picked) = picked.await else { return };
            let Some(path) = picked.paths().first().cloned() else {
                let _ = this.update(cx, |w, cx| {
                    if let Some(problem) = picked.problem() {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                });
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Read as _;
                    let mut text = String::new();
                    std::fs::File::open(path)
                        .and_then(|f| f.take(SSH_KEY_MAX).read_to_string(&mut text))
                        .map(|_| text)
                })
                .await;
            // The key is in memory: an Android pick's copy of the file goes.
            drop(picked);
            let _ = this.update(cx, |w, cx| {
                let result = match read {
                    Ok(text) => delu_git::check_ssh_key(&text)
                        .map(|()| text)
                        .map_err(|e| e.to_string()),
                    Err(_) => Err("that file could not be read".to_owned()),
                };
                match result {
                    Ok(text) => {
                        shared_secrets(cx).set_ssh_key(&remote, &text);
                        w.sync.status = Status::Off;
                        w.show_toast("SSH key saved", cx);
                    }
                    Err(why) => w.show_toast_kind(crate::ui::ToastKind::Error, &why, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The sync and earlier-note-search sections of Settings (Vault and files).
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sync_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        ensure_ui(cx);
        if super::gate::sync_off() {
            return self.sync_groups_off(cx);
        }
        let ui = cx.global::<SyncUi>();
        let (remote, user, device, token, editing) = (
            ui.remote.clone(),
            ui.user.clone(),
            ui.device.clone(),
            ui.token.clone(),
            ui.editing_token,
        );
        let p = prefs::get();
        let mut rows = vec![row(
            "Sync with a remote",
            "Off: sync sends nothing. On: after two idle minutes and when you quit, this folder is sent to the git host you name.",
            crate::settings::switch("sync-enabled", p.enabled).on_click(
                cx.listener(move |w, _, _, cx| w.sync_set_enabled(!prefs::get().enabled, cx)),
            ),
        )];
        if p.enabled {
            let secrets = shared_secrets_if_opened(cx);
            let saved = secrets
                .as_ref()
                .is_some_and(|s| s.token(&p.remote).is_some());
            let keychain_note = if crate::delu_settings::SESSION_ONLY_DEV {
                " This build keeps it until you quit; no keychain is used.".to_owned()
            } else if secrets.as_ref().is_some_and(|s| !s.in_keychain) {
                " No keychain was found, so it is kept until you quit.".to_owned()
            } else {
                format!(
                    " It lives in {}, never in your notes.",
                    crate::delu_settings::Provider::key_location()
                )
            };
            let host = host_of(&p.remote);
            let token_host = host.clone().unwrap_or_else(|| "the host".to_owned());
            let remote_note = match &host {
                // Sync refuses plain http and git:// (they would send the notes and the token
                // unencrypted); the note says so before the first sync fails.
                Some(h)
                    if ["http://", "git://"]
                        .iter()
                        .any(|s| p.remote.trim_start().to_ascii_lowercase().starts_with(s)) =>
                {
                    format!(
                        "{h} would get your notes and token unencrypted, so sync will not use this address. Use an https or ssh address."
                    )
                }
                Some(h) => format!(
                    "{h} \u{b7} the host receives this folder, including .delu/, when sync runs."
                ),
                None => "No host yet. Nothing is sent.".to_owned(),
            };
            rows.push(row(
                "Remote address",
                remote_note,
                field("sync-remote", &remote, 280.),
            ));
            rows.push(row(
                "User name",
                "Sent with the token. Most hosts accept anything.",
                field("sync-user", &user, 160.),
            ));
            let token_control = if editing {
                field("sync-token", &token, 280.).into_any_element()
            } else {
                div().flex().items_center().gap(px(8.))
                    .child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if saved { "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} saved" } else { "none yet" }))
                    .child(crate::settings::button("sync-token-edit", if saved { "Replace" } else { "Add" }).on_click(cx.listener(|_w, _, window, cx| {
                        shared_secrets(cx);
                        cx.global_mut::<SyncUi>().editing_token = true;
                        let f = cx.global::<SyncUi>().token.clone();
                        window.focus(&f.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    })))
                    .into_any_element()
            };
            rows.push(row(
                "Access token",
                format!("For HTTPS remotes. Sent to {token_host} over HTTPS.{keychain_note}"),
                token_control,
            ));
            // ssh remotes: the sandbox hides ~/.ssh, so the user hands over the key file once.
            if !p.remote.trim().is_empty() && !p.remote.trim_start().starts_with("http") {
                let key_saved = secrets.is_some_and(|s| s.has_ssh_key(&p.remote));
                rows.push(row(
                    "SSH key",
                    format!(
                        "For ssh remotes. Choose your private key file (press {} in the panel to see the hidden .ssh folder). {} the file is not read again. Keys with a passphrase are not supported: use an https address and a token instead.{keychain_note}",
                        crate::shortcuts::display_keys("\u{2318}\u{21e7}."),
                        if crate::delu_settings::SESSION_ONLY_DEV {
                            "A copy is kept until you quit;"
                        } else {
                            "A copy is kept in your system keychain;"
                        }
                    ),
                    div().flex().items_center().gap(px(8.))
                        .child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if key_saved { "saved" } else { "none yet" }))
                        .child(crate::settings::button("sync-ssh-key", if key_saved { "Replace" } else { "Choose\u{2026}" })
                            .on_click(cx.listener(|w, _, window, cx| w.sync_choose_ssh_key(window, cx)))),
                ));
            }
            rows.push(row(
                "This device's name",
                "Names the copy kept when two devices change the same words. Sent with each sync.",
                field("sync-device", &device, 160.),
            ));
            let line = match &self.sync.status {
                Status::Failed(why) => why.clone(),
                _ if p.last_sync_secs > 0 => format!(
                    "Last synced {} to {}.",
                    super::model::ago_secs(now_secs(), p.last_sync_secs),
                    host.as_deref().unwrap_or("the host")
                ),
                _ => "Not synced yet.".to_owned(),
            };
            let busy = matches!(self.sync.status, Status::Syncing);
            rows.push(row(
                "Sync now",
                line,
                Button::outline("sync-now")
                    .sized(ButtonSize::Sm)
                    .label(if busy { "Syncing\u{2026}" } else { "Sync now" })
                    .disabled(busy || p.remote.trim().is_empty())
                    .on_click(cx.listener(|w, _, _, cx| w.sync_run(cx))),
            ));
            let n = self.sync_items().len();
            if n > 0 {
                // Review only names an action that reviews; anything else the
                // row can do is set the item aside (files stay on disk).
                let reviewable = self.current_has_clash()
                    || !self.sync.last_clash_paths.is_empty()
                    || self
                        .sync_items()
                        .first()
                        .is_some_and(|i| matches!(i.kind, super::model::ItemKind::Callouts));
                let action = if reviewable {
                    crate::settings::button("sync-review-settings", "Review").on_click(
                        cx.listener(|w, _, window, cx| w.sync_review_first_item(window, cx)),
                    )
                } else {
                    crate::settings::button("sync-dismiss-settings", "Dismiss")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_dismiss_first_item(cx)))
                };
                rows.push(row(
                    "Notes to look at",
                    self.sync
                        .outcome
                        .clone()
                        .unwrap_or_else(|| format!("{n} need a look.")),
                    action,
                ));
            }
        }
        // A fact about the library, so it shows with sync off too; it is where the sync report
        // lives (§5).
        if !self.refused.is_empty() {
            let n = self.refused.len();
            rows.push(row(
                delu_doc::not_utf8::NOT_UTF8_LABEL,
                if n == 1 {
                    "1 file in the library was not opened or changed.".to_owned()
                } else {
                    format!("{n} files in the library were not opened or changed.")
                },
                crate::settings::button("sync-refused-show", "Show").on_click(cx.listener(
                    |w, _, window, cx| {
                        if let Some(f) = w.refused.first().map(|f| f.path.clone()) {
                            w.show_refused_group(&f, window, cx);
                        }
                    },
                )),
            ));
        }
        let mut groups = vec![
            crate::settings::group("group-sync", Some("Sync"), rows).into_any_element(),
            div()
                .w_full()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(delu::color(Token::Ink3))
                .child(if cfg!(feature = "voice") {
                    "Sync copies .delu/ too: Delu's notes, the relation log and any kept voice transcripts."
                } else {
                    "Sync copies .delu/ too: Delu's notes, the relation log and any voice transcripts left by older builds."
                })
                .into_any_element(),
        ];
        groups.push(self.dsync_group(cx));
        groups
    }

    /// The sync sections while the gate holds (beta builds): git sync and
    /// Delu Sync as greyed “Coming soon” rows, and the refused-files fact,
    /// which is about the library, not about sync. No live control is built.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sync_groups_off(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![
            coming_soon_row(
                "Sync with a remote",
                "Off: sync sends nothing. On: after two idle minutes and when you quit, this folder is sent to the git host you name.",
            ),
            coming_soon_row("Delu Sync", DELU_SYNC_OFF_DESC),
        ];
        if !self.refused.is_empty() {
            let n = self.refused.len();
            rows.push(row(
                delu_doc::not_utf8::NOT_UTF8_LABEL,
                if n == 1 {
                    "1 file in the library was not opened or changed.".to_owned()
                } else {
                    format!("{n} files in the library were not opened or changed.")
                },
                crate::settings::button("sync-refused-show", "Show").on_click(cx.listener(
                    |w, _, window, cx| {
                        if let Some(f) = w.refused.first().map(|f| f.path.clone()) {
                            w.show_refused_group(&f, window, cx);
                        }
                    },
                )),
            ));
        }
        vec![crate::settings::group("group-sync", Some("Sync"), rows).into_any_element()]
    }

    /// The "Earlier-note search" row of Settings > Delu: the switch, and the model's state.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sync_search_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = prefs::get().meaning_search;
        let ink3 = delu::color(Token::Ink3);
        let armed = self.sync.embed_armed;
        let ready = matches!(self.sync.embed, EmbedPhase::Ready);
        // The switch shows the truth, not just the saved wish: off until the
        // person turns it on (the saved default is only a wish), on while the
        // model loads or is ready.
        let shown_on = on && (armed || !matches!(self.sync.embed, EmbedPhase::Off));
        let download_pct =
            super::embed::percent_of(self.sync.embed_received, self.sync.embed_total);
        let status: Option<(String, bool)> = match &self.sync.embed {
            EmbedPhase::Failed(e) => Some((super::embed::failed_copy(e), true)),
            EmbedPhase::Downloading => Some((
                match download_pct {
                    Some(p) if self.sync.embed_verifying => {
                        format!("Checking the model on this device\u{2026} {p}%")
                    }
                    Some(p) => format!("Downloading from huggingface.co\u{2026} {p}%"),
                    None => "Downloading from huggingface.co\u{2026}".to_owned(),
                },
                false,
            )),
            EmbedPhase::Verifying => Some((
                "Checking the model on this device\u{2026}".to_owned(),
                false,
            )),
            EmbedPhase::Loading => {
                Some(("Loading the model on this device\u{2026}".to_owned(), false))
            }
            EmbedPhase::Ready => None,
            EmbedPhase::Off => (!ready).then(|| ("One 30 MB download.".to_owned(), false)),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(30.))
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .child("Earlier-note search")
                            .child(
                                div()
                                    .ml(px(8.))
                                    .whitespace_normal()
                                    .text_size(px(12.))
                                    .text_color(ink3)
                                    .child("Finds contradictions in your library."),
                            ),
                    )
                    .child(div().ml_auto().flex_none().child(
                        crate::settings::switch("search-meaning", shown_on).on_click(cx.listener(
                            move |w, _, _, cx| {
                                let cur = prefs::get().meaning_search;
                                let arm_only = cur
                                    && matches!(w.sync.embed, EmbedPhase::Off)
                                    && !w.sync.embed_armed;
                                w.sync_set_meaning_search(!cur || arm_only, cx)
                            },
                        )),
                    )),
            )
            .children(status.clone().map(|(t, _)| {
                div()
                    .whitespace_normal()
                    .text_size(px(12.))
                    .text_color(ink3)
                    .child(t)
            }))
            .when(status.as_ref().is_some_and(|s| s.1), |d| {
                d.child(
                    crate::settings::button("search-retry", "Try again")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx))),
                )
            })
            .into_any_element()
    }
}
