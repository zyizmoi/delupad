//! What sync draws: the status line, the conflict banner, the merge view and the Settings
//! section. Colours are the design tokens (design/design-notes.md); parts are the design system's.

use gpui::*;

#[cfg(not(target_family = "wasm"))]
use super::model::Status;
#[cfg(not(target_family = "wasm"))]
use super::native::{shared_secrets, shared_secrets_if_opened};
use super::prefs;
use crate::app::Workspace;
#[cfg(not(target_family = "wasm"))]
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
    crate::clock::unix_ms() / 1000
}

/// Which Delu Sync sheet (mockup sections 2-8) is open, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DeluSheet {
    #[default]
    None,
    /// Set up: where a server of one's own is.
    Server,
    /// Set up at Cloudflare (`cloudflare_ui`).
    Cloudflare,
    /// The counts before a joined or recovered device's first round.
    Consent,
    /// The recovery key: of set-up, and of "Make a new copy".
    Recovery,
    AddDevice,
    Join,
    Recover,
    RemoveDevice,
    DeleteVault,
    /// What "Start over" deletes and keeps, before anything happens.
    StartOver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum JoinPhase {
    #[default]
    Form,
    /// Asked, and waiting to be approved: the fingerprint this device shows,
    /// which the other one shows too.
    Waiting([u8; 16]),
}

/// Why the invite on the Add a device sheet is no good any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AddEnd {
    /// Its ten minutes are over.
    TimeUp,
    /// The digits typed on the new device did not match.
    Digits,
    /// The new device stopped.
    Stopped,
    /// The new device runs a version this one cannot read.
    Newer,
    /// The device was added after all: the server's answer was lost.
    Added,
    /// The server did not say whether the device was added.
    MaybeAdded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RecoverPhase {
    #[default]
    Form,
    /// The key opened: which devices stay.
    Choose,
    /// Asked before the copy is deleted with the key.
    Delete,
    Working,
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
    /// The server refused to make a copy without its setup password: the open
    /// sheet draws the box for it.
    pub(crate) secret_wanted: bool,
    /// Set up is asking the server it was given.
    pub(crate) checking: bool,
    /// The box a copied invite is pasted into.
    pub(crate) delu_invite: Entity<TextField>,
    pub(crate) delu_vault: Entity<TextField>,
    pub(crate) delu_pairing: Entity<TextField>,
    pub(crate) delu_code: Entity<TextField>,
    /// The join sheet shows the three boxes instead of the invite.
    pub(crate) join_by_hand: bool,
    /// The server named by the invite that filled the join form.
    pub(crate) join_host: Option<String>,
    /// The join sheet shows the box for this device's name.
    pub(crate) join_naming: bool,
    /// What the join sheet says is wrong is about the invite box.
    pub(crate) invite_wrong: bool,
    /// The Add a device sheet shows the IDs, for where nothing can be pasted.
    pub(crate) add_by_hand: bool,
    pub(crate) add_end: Option<AddEnd>,
    /// "Same code, add it" was pressed and no answer came: the device may be in.
    pub(crate) approve_unsure: bool,
    pub(crate) delu_recovery: Entity<TextField>,
    /// The box a saved recovery page is pasted into.
    pub(crate) delu_page: Entity<TextField>,
    /// The "Use key" sheet shows the three boxes instead of the paste.
    pub(crate) recover_by_hand: bool,
    /// The server named by the page that filled the "Use key" sheet.
    pub(crate) recover_host: Option<String>,
    /// The box that takes the cursor when the sheet is next drawn.
    pub(crate) focus_box: Option<Entity<TextField>>,
    pub(crate) delu_delete: Entity<TextField>,
    /// The typed word of "Remove your sync server?".
    pub(crate) delu_remove: Entity<TextField>,
    /// The server Delupad made is older than the one in this build.
    pub(crate) server_update: bool,
    pub(crate) sheet: DeluSheet,
    /// The title of the sheet last drawn, to see it change under the keyboard.
    pub(crate) framed: Option<SharedString>,
    /// The sheet the last single press landed on.
    pub(crate) pressed_on: Option<SharedString>,
    /// The open sheet's scroll.
    pub(crate) scroll: ScrollHandle,
    /// The box of the sheet last brought above the on-screen keyboard
    /// ([`crate::delu_settings::reveal_field_above_keyboard`]).
    pub(super) revealed: std::rc::Rc<std::cell::RefCell<Option<(gpui::FocusHandle, u32)>>>,
    /// "Privacy and encryption" is open on the page, and on a sheet.
    pub(crate) more_page: bool,
    pub(crate) more_sheet: bool,
    /// "Write it down instead" is open.
    pub(crate) more_paper: bool,
    /// How the person said they kept the recovery key shown (`None`: not yet).
    pub(crate) key_saved: Option<SharedString>,
    /// The name of the device that was just added, until the page is left.
    pub(crate) just_in: Option<SharedString>,
    /// The page's row for the server's own settings was pressed.
    pub(crate) server_shown: bool,
    /// This device has the server's setup password.
    pub(crate) password_stored: bool,
    /// The server "Turn on sync" was refused by, while the address sheet asks its password.
    pub(crate) gated_server: Option<String>,
    pub(crate) join_phase: JoinPhase,
    pub(crate) recover_phase: RecoverPhase,
    /// What the recovery key found, for the choice of who stays.
    pub(crate) found: Option<delu_sync::client::Recoverable>,
    /// The fingerprints ticked to stay through Recover.
    pub(crate) keep: std::collections::BTreeSet<String>,
    /// The key cancelled a delete on the open sheet: choosing devices is now its own step.
    pub(crate) kept_copy: bool,
    /// What the Use key sheet says while it waits, where it is not opening the copy.
    pub(crate) working_says: Option<&'static str>,
    /// The server's date for the delete the open sheet offers; `None` until it answers.
    pub(crate) delete_at: Option<i64>,
    /// The old copy the open Recover sheet is there to delete, and nothing else.
    pub(crate) old_copy: Option<delu_crypt::VaultId>,
    /// The open "Start over" deletes the old copy with the recovery key.
    pub(crate) start_over_by_key: bool,
    pub(crate) kept_recovery: bool,
    /// "Turn on sync" was pressed for the key shown, so the server may hold the copy.
    pub(crate) commit_tried: bool,
    /// The open recovery-key ceremony is "Start over"'s: its Finish replaces the synced copy.
    pub(crate) starting_over: bool,
    pub(crate) recovery_text: String,
    /// The Library ID shown beside the key.
    pub(crate) recovery_library: String,
    pub(crate) manual_code: String,
    pub(crate) pairing_id_text: String,
    pub(crate) invite: Option<delu_sync::qr::PairingInvite>,
    pub(crate) join_payload: Option<delu_crypt::JoinPayload>,
    pub(crate) manual_approver: Option<delu_sync::client::ManualApprover>,
    pub(crate) manual_ctx: Option<delu_crypt::PairContext>,
    /// The head the invite shows the new device, signed again at approval.
    pub(crate) invite_head: Option<delu_crypt::BlobId>,
    /// 0 = create consent, 1 = consent after Join collect, 2 = after Recover
    /// (M5): nothing uploads until the person accepts on this device.
    pub(crate) consent_return: u8,
    /// The notes shared with the synced copy, for the consent sheet after a join or recovery.
    pub(crate) join_preview: Option<delu_sync::engine::JoinPreview>,
    /// The count above is still being taken; Turn on waits for it.
    pub(crate) join_checking: bool,
    pub(crate) manual_key: Option<Vec<u8>>,
    pub(crate) prepared: Option<delu_sync::client::PreparedVault>,
    pub(crate) devices: Vec<super::dsync::ServerDevice>,
    /// The sign was pressed: the next draw of the stop row scrolls to it.
    pub(crate) seek_stop: std::rc::Rc<std::cell::Cell<bool>>,
    pub(crate) delu_error: Option<String>,
    pub(crate) busy: bool,
    pub(crate) poll_gen: u64,
    /// Each device's safety code stands under its name, until Hide or turning sync off.
    pub(crate) codes_shown: bool,
    pub(crate) remove_target: Option<super::dsync::ServerDevice>,
    /// The devices the open Remove sheet's removal would leave without the
    /// new key, by name; `None` while that is being checked.
    pub(crate) remove_unlisted: Option<Vec<delu_sync::client::RemovedDevice>>,
    pub(crate) pairing_expiry_ms: i64,
    _subs: Vec<Subscription>,
}

impl Global for SyncUi {}

/// The line under the Sync page's heading: once there is a synced copy, through what; and
/// while Delu Sync is in beta, to keep a backup.
pub(crate) fn sync_intro() -> &'static str {
    if super::gate::dsync_off() {
        return crate::settings::Page::Sync.intro_en();
    }
    if prefs::get().delu_vault_id.trim().is_empty() {
        "The same notes on all your devices. Keep a backup of your notes while sync is in beta."
    } else {
        "The same notes on all your devices, through your own server. Keep a backup of your notes while sync is in beta."
    }
}

/// The mark beside the Sync page's title while Delu Sync is in beta.
pub(crate) fn beta_mark() -> Option<AnyElement> {
    (!super::gate::dsync_off()).then(|| {
        div()
            .debug_selector(|| "sync-beta".to_owned())
            .child(Badge::outline("Beta").text_color(crate::design::color::muted_foreground()))
            .into_any_element()
    })
}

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
    device.update(cx, |f, _| f.ellipsis = true);
    let token = make("Paste an access token", "", true, true, cx);
    let delu_server_own = make(
        "https://sync.example.com",
        &p.delu_server_own,
        true,
        false,
        cx,
    );
    let delu_secret = make("", "", true, true, cx);
    delu_secret.update(cx, |f, _| f.name = Some("Setup password".into()));
    delu_server_own.update(cx, |f, _| f.name = Some("Address".into()));
    let delu_invite = make("", "", true, false, cx);
    delu_invite.update(cx, |f, _| f.name = Some("Invite".into()));
    let delu_vault = make("", "", true, false, cx);
    delu_vault.update(cx, |f, _| f.name = Some("Library ID".into()));
    let delu_pairing = make("", "", true, false, cx);
    delu_pairing.update(cx, |f, _| f.name = Some("Invite ID".into()));
    let delu_code = make("0000 0000", "", true, false, cx);
    delu_code.update(cx, |f, _| {
        f.name = Some("8-digit code".into());
        // A phone shows its number keyboard for them.
        f.digits = true;
        // As large as the box it is read into.
        f.size = if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
            22.
        } else {
            20.
        };
        f.line_height = f.size + 8.;
    });
    let delu_recovery = make("", "", true, true, cx);
    delu_recovery.update(cx, |f, _| f.name = Some("Recovery key".into()));
    // A page holds the key: it draws as dots too.
    let delu_page = make("", "", true, true, cx);
    delu_page.update(cx, |f, _| f.name = Some("Recovery key".into()));
    let delu_delete = make("Type DELETE to begin", "", true, false, cx);
    let delu_remove = make("", "", true, false, cx);
    delu_remove.update(cx, |f, _| f.name = Some("Type REMOVE to confirm".into()));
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
            if matches!(ev, TextFieldEvent::Changed) {
                w.dsync_server_typed(cx);
                w.dsync_paste_pairing(&f, cx);
                w.dsync_recover_typed(&f, cx);
            } else if matches!(ev, TextFieldEvent::Submit) {
                if cx.global::<SyncUi>().sheet == DeluSheet::Server {
                    w.dsync_setup_next(cx);
                    return;
                }
                if cx.global::<SyncUi>().sheet == DeluSheet::Recover {
                    w.dsync_recover_submit(cx);
                    return;
                }
                let t = f.read(cx).text.trim().to_owned();
                let _ = prefs::update(|p| p.delu_server_own = t);
                w.sync_poke();
                cx.notify();
            }
        }),
    );
    subs.push(
        cx.subscribe(&delu_secret, |w, _, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit if cx.global::<SyncUi>().sheet == DeluSheet::Server => {
                w.dsync_setup_next(cx);
            }
            // The sheet's button waits for something to be typed.
            TextFieldEvent::Changed => cx.notify(),
            _ => {}
        }),
    );
    for field in [&delu_invite, &delu_vault, &delu_pairing, &delu_code] {
        subs.push(cx.subscribe(field, |w, f, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) {
                w.dsync_paste_pairing(&f, cx);
                w.dsync_recover_typed(&f, cx);
            } else if matches!(ev, TextFieldEvent::Submit) {
                match cx.global::<SyncUi>().sheet {
                    DeluSheet::Join => w.dsync_join_submit(cx),
                    DeluSheet::Recover => w.dsync_recover_submit(cx),
                    _ => {}
                }
            }
        }));
    }
    for field in [&delu_recovery, &delu_page] {
        subs.push(cx.subscribe(field, |w, f, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) {
                w.dsync_recover_typed(&f, cx);
            } else if matches!(ev, TextFieldEvent::Submit) {
                w.dsync_recover_submit(cx);
            }
        }));
    }
    subs.push(cx.subscribe(&delu_remove, |_, _, ev: &TextFieldEvent, cx| {
        // The button waits for the word; Return does not press it.
        if matches!(ev, TextFieldEvent::Changed) {
            cx.notify();
        }
    }));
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
        secret_wanted: false,
        checking: false,
        delu_invite,
        delu_vault,
        delu_pairing,
        delu_code,
        join_by_hand: false,
        join_host: None,
        join_naming: false,
        invite_wrong: false,
        add_by_hand: false,
        add_end: None,
        approve_unsure: false,
        delu_recovery,
        delu_page,
        recover_by_hand: false,
        recover_host: None,
        focus_box: None,
        delu_delete,
        delu_remove,
        server_update: false,
        sheet: DeluSheet::None,
        framed: None,
        pressed_on: None,
        scroll: ScrollHandle::new(),
        revealed: Default::default(),
        more_page: false,
        more_sheet: false,
        more_paper: false,
        key_saved: None,
        just_in: None,
        server_shown: false,
        password_stored: false,
        gated_server: None,
        join_phase: JoinPhase::Form,
        recover_phase: RecoverPhase::Form,
        found: None,
        keep: std::collections::BTreeSet::new(),
        kept_copy: false,
        working_says: None,
        delete_at: None,
        old_copy: None,
        start_over_by_key: false,
        kept_recovery: false,
        commit_tried: false,
        starting_over: false,
        recovery_text: String::new(),
        recovery_library: String::new(),
        manual_code: String::new(),
        pairing_id_text: String::new(),
        invite: None,
        join_payload: None,
        manual_approver: None,
        manual_ctx: None,
        invite_head: None,
        consent_return: 0,
        join_preview: None,
        join_checking: false,
        manual_key: None,
        prepared: None,
        devices: Vec::new(),
        codes_shown: false,
        seek_stop: std::rc::Rc::default(),
        delu_error: None,
        busy: false,
        poll_gen: 0,
        remove_target: None,
        remove_unlisted: None,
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
    row_box(id, w).child(
        Field::new(id)
            .sized(FieldSize::Sm)
            .w_full()
            .child(div().flex_1().min_w_0().child(f.clone())),
    )
}

/// The place of a box in a Settings row: `width` wide, and on a phone as wide as the row
/// ([`box_row`] puts it under the words there).
pub(super) fn row_box(id: &'static str, width: f32) -> Div {
    let phone = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    let place = div().debug_selector(move || format!("box-{id}"));
    if phone {
        place.w_full()
    } else {
        place.w(px(width))
    }
}

/// [`box_row`] while the row's control is a box, else [`row_pub`].
pub(crate) fn box_row_if(
    boxed: bool,
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    if boxed {
        box_row(title, desc, control)
    } else {
        row_pub(title, desc, control)
    }
}

/// A Settings row that holds a text box.
pub(crate) fn box_row(
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    crate::settings::row_under(title, Some(desc.into()), control, "sync-row-title")
        .into_any_element()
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

/// The "Coming soon" row's words for Delu Sync: nothing is under it to point at.
pub(crate) const DELU_SYNC_SOON_DESC: &str =
    "Your notes, locked on this device first, then copied to your own server.";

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

/// The one wake-up of the Sync page's times. It is element state of the page: leaving the page
/// drops it, and the timer with it.
#[derive(Default)]
struct TimesTick {
    /// The Unix second it wakes at.
    armed: Option<(u64, Task<()>)>,
    _visibility: Option<Subscription>,
}

/// Draws the Sync page again when one of its times ("Synced 3 min ago", "Added yesterday") can
/// say something else. A window nobody sees has no timer; coming back draws the page, so what it
/// shows is right again, also after the computer slept.
fn keep_times_right(window: &mut Window, cx: &mut Context<Workspace>) {
    let tick = window.use_keyed_state("sync-times", cx, |window, cx: &mut Context<TimesTick>| {
        let tick = cx.weak_entity();
        let visibility = window.observe_window_visibility(move |_, _, cx| {
            let _ = tick.update(cx, |tick, cx| {
                tick.armed = None;
                cx.notify();
            });
        });
        TimesTick {
            armed: None,
            _visibility: Some(visibility),
        }
    });
    let p = prefs::get();
    let now_ms = crate::clock::unix_ms();
    let now = now_ms / 1000;
    let added = cx
        .global::<SyncUi>()
        .devices
        .iter()
        .filter_map(|d| d.added_ms);
    let due = [p.delu_last_sync_secs, p.last_sync_secs]
        .into_iter()
        .chain(added.map(|ms| ms / 1000))
        .filter_map(|then| crate::ui::when_changes_in(now, then))
        .min()
        .filter(|_| window.is_visible())
        .map(|wait| now + wait);
    tick.update(cx, |tick, cx| {
        if tick.armed.as_ref().map(|(at, _)| *at) == due {
            return;
        }
        tick.armed = due.map(|at| {
            let wait = std::time::Duration::from_millis((at * 1000).saturating_sub(now_ms));
            let task = cx.spawn(async move |tick, cx| {
                cx.background_executor().timer(wait).await;
                let _ = tick.update(cx, |tick, cx| {
                    tick.armed = None;
                    cx.notify();
                });
            });
            (at, task)
        });
    });
}

/// Git sync's group on the Sync page, as design/mockup-sync-settings.html words it.
pub(crate) const GIT_GROUP: &str = "With git instead";
/// Its first row.
pub(crate) const GIT_ROW: &str = "Send to a git host";
#[cfg(not(target_family = "wasm"))]
const GIT_ROW_DESC: &str =
    "For notes you already keep in git. Not encrypted: the host can read them.";
/// When git sync sends, said under its status while it is on.
#[cfg(not(target_family = "wasm"))]
const GIT_WHEN: &str = "Sends after two idle minutes and when you quit.";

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

    /// Settings › Sync: Delu Sync, then git sync as the last group.
    pub(crate) fn sync_page(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        ensure_ui(cx);
        keep_times_right(window, cx);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(crate::design::geo().section_gap))
            .child(self.dsync_group(cx))
            .children(self.git_sync_groups(cx))
            .into_any_element()
    }

    /// Git sync's rows: the group the Sync page ends with.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn git_sync_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        ensure_ui(cx);
        if super::gate::git_off() {
            return self.git_sync_groups_off();
        }
        let ui = cx.global::<SyncUi>();
        let (remote, user, token, editing) = (
            ui.remote.clone(),
            ui.user.clone(),
            ui.token.clone(),
            ui.editing_token,
        );
        let device = ui.device.clone();
        let p = prefs::get();
        let mut rows = vec![row(
            GIT_ROW,
            GIT_ROW_DESC,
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
            } else if secrets
                .as_ref()
                .is_some_and(|s| s.kept_in() == crate::delu_settings::KeptIn::Session)
            {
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
                    "{h} \u{b7} the host receives this folder, with what Delu keeps about your notes, when sync runs."
                ),
                None => "No host yet. Nothing is sent.".to_owned(),
            };
            rows.push(box_row(
                "Remote address",
                remote_note,
                field("sync-remote", &remote, 280.),
            ));
            rows.push(box_row(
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
            // A box while it is typed, else what is saved and its button.
            rows.push(box_row_if(
                editing,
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
            let line = match &self.sync.status {
                Status::Failed(why) => why.clone(),
                _ if p.last_sync_secs > 0 => format!(
                    "Last synced {} to {}. {GIT_WHEN}",
                    super::model::ago_secs(now_secs(), p.last_sync_secs),
                    host.as_deref().unwrap_or("the host")
                ),
                _ => format!("Not synced yet. {GIT_WHEN}"),
            };
            let busy = matches!(self.sync.status, Status::Syncing);
            rows.push(row(
                "Sync now",
                line,
                Button::outline("sync-now")
                    .sized(ButtonSize::Sm)
                    .label(if busy { "Syncing\u{2026}" } else { "Sync now" })
                    .disabled(busy || p.remote.trim().is_empty())
                    .on_click(cx.listener(|w, _, _, cx| {
                        Self::dsync_ask_again(cx);
                        w.sync_run(cx);
                    })),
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
        // Git writes this name into each commit. While Delu Sync lists its devices, the box is
        // in that list.
        if p.enabled && !self.dsync_names_device() {
            // The box shows the model while it is empty; git is not told that.
            let empty = prefs::SyncPrefs::default().git_device();
            let said = if empty == prefs::default_device() {
                "Git sync writes it into each commit.".to_owned()
            } else {
                format!(
                    "Git sync writes it into each commit. Left empty, it writes \u{201c}{empty}\u{201d}."
                )
            };
            let name = box_row(
                "This device's name",
                said,
                super::dsync_ui::page_field(
                    "sync-device",
                    &device,
                    160.,
                    cx.global::<SyncUi>().sheet == DeluSheet::Join,
                    cx,
                ),
            );
            rows.push(
                div()
                    .w_full()
                    .debug_selector(|| "sync-device-name".into())
                    .child(name)
                    .into_any_element(),
            );
        }
        let mut groups =
            vec![crate::settings::group("group-sync", Some(GIT_GROUP), rows).into_any_element()];
        if p.enabled {
            groups.push(
                div()
                    .w_full()
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(delu::color(Token::Ink3))
                    .child(if cfg!(feature = "voice") {
                        "Sync also copies what Delu keeps about your notes: its questions, your replies, links between notes and kept voice transcripts."
                    } else {
                        "Sync also copies what Delu keeps about your notes: its questions, your replies, links between notes and any voice transcripts from older versions."
                    })
                    .into_any_element(),
            );
        }
        groups
    }

    /// Git sync's row while the gate holds (beta builds): greyed, “Coming soon”, and no live
    /// control.
    #[cfg(not(target_family = "wasm"))]
    fn git_sync_groups_off(&self) -> Vec<AnyElement> {
        let row = coming_soon_row(GIT_ROW, GIT_ROW_DESC);
        vec![crate::settings::group("group-sync", Some(GIT_GROUP), vec![row]).into_any_element()]
    }

    /// The files of the library that were not read as text, for General: a fact about the
    /// library, whatever sync does.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn refused_group(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.refused.len();
        if n == 0 {
            return None;
        }
        let row = row(
            delu_doc::not_utf8::NOT_UTF8_LABEL,
            if n == 1 {
                "1 file in the library was not opened or changed.".to_owned()
            } else {
                format!("{n} files in the library were not opened or changed.")
            },
            crate::settings::button("refused-show", "Show").on_click(cx.listener(
                |w, _, window, cx| {
                    if let Some(f) = w.refused.first().map(|f| f.path.clone()) {
                        w.show_refused_group(&f, window, cx);
                    }
                },
            )),
        );
        Some(crate::settings::group("group-refused", None, vec![row]).into_any_element())
    }
}
