//! Adding a device and joining one (docs/spec/sync-settings.md, slice 5; the
//! drawing is `design/mockup-sync-settings.html`): the invite, the 8 digits
//! that are read across, and the way by hand for where nothing can be pasted.

use delu_sync::client::{ClientError, InviteEnd};
use gpui::*;

use super::dsync::{DeluFailure, failure_of_client, id_says};
use super::dsync_ui::{dim, ink, sheet_server_box};
use super::prefs;
use super::setup_ui::{alert, box_alert, box_label, compact, in_fours, pair};
use super::sheet::{SheetContent, labelled, sheet_box};
use super::ui::{AddEnd, DeluSheet, JoinPhase, SyncUi};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, Field, FieldSize};
use crate::input::TextField;

const NOT_AN_INVITE: &str =
    "That is not an invite. On the other device press Add, then Copy invite.";
/// The server has no such invite: it was ended, used or never made.
const UNKNOWN_INVITE: &str =
    "The server does not know this invite. Press Add a device on the other one again.";
const INVITE_USED: &str =
    "Another device already used that invite. Press Add a device on the other one again.";
/// Said on the new device when the adding one could not open what it sent.
const NOT_ADDED: &str = "The other device did not add this one.";

impl AddEnd {
    /// Why the invite on screen is no good any more.
    fn says(self) -> &'static str {
        match self {
            Self::TimeUp => "Time is up.",
            Self::Digits => "The digits typed there didn\u{2019}t match.",
            Self::Stopped => "The new device stopped.",
            Self::Newer => "The new device runs a newer Delupad. Update this one.",
            Self::Added => "That device was already added. You can remove it under Devices.",
            Self::MaybeAdded => {
                "The server did not answer, so the new device may have been added. Check the list under Devices."
            }
        }
    }
}

/// The 8 digits out of what was typed, spaces and hyphens aside.
fn digits(text: &str) -> Option<String> {
    let digits: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    (digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

/// What was being done when the server or the line refused: the same answer
/// means something else to each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Doing {
    /// The new device asks to join.
    Asking,
    /// The new device waits for the other one.
    Waiting,
    /// The adding device waits for the new one, or adds it.
    Adding,
    /// The recovery key opens the synced copy.
    Recovering,
}

/// What a failed step of adding, joining or recovering says: the one place
/// they are worded. Only an invite that is no good says so.
pub(super) fn says(doing: Doing, error: &ClientError) -> String {
    let code = match error {
        ClientError::Rejected { code, .. } => Some(code.as_str()),
        _ => None,
    };
    let host = prefs::get().delu_host();
    match (doing, error, code) {
        // No message to join with is left once another device has asked.
        (Doing::Asking, ClientError::Pending, _) => INVITE_USED.to_owned(),
        (Doing::Asking, _, Some("not_found" | "invalid_state")) => UNKNOWN_INVITE.to_owned(),
        // A mistyped ID far more often than a copy that was deleted.
        (Doing::Asking, _, Some("vault_not_found")) => {
            "The server has no library with that ID. Check it on the other device.".to_owned()
        }
        (Doing::Recovering, _, Some("vault_not_found")) => {
            "The server has no library with that ID. Check it against your page.".to_owned()
        }
        (Doing::Waiting, ClientError::Ended(InviteEnd::Digits), _) => {
            DeluFailure::WrongCode.sentence(&host)
        }
        (Doing::Waiting, ClientError::Ended(_), _) => NOT_ADDED.to_owned(),
        (Doing::Waiting, _, Some("not_found")) => DeluFailure::Expired.sentence(&host),
        _ => failure_of_client(error, doing == Doing::Recovering).sentence(&host),
    }
}

/// A failure that may be gone at the next look: the line, or a busy or failing
/// server.
pub(super) fn passing(error: &ClientError) -> bool {
    match error {
        ClientError::Transport(_) => true,
        ClientError::Rejected { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

/// The text of a link in a sheet: it changes what the sheet shows, no more.
pub(super) fn link(id: &'static str, label: &'static str) -> Button {
    Button::link(id)
        .debug_name(id)
        .sized(if compact() {
            ButtonSize::Touch
        } else {
            ButtonSize::Sm
        })
        .label(label)
}

/// A button at the start of its line, not stretched across it.
pub(super) fn at_start(button: Button) -> Div {
    div().flex().child(button)
}

/// "Paste": hands `then` the text on the clipboard.
pub(super) fn paste_button(
    id: &'static str,
    then: fn(&mut Workspace, &str, &mut Context<Workspace>),
    cx: &Context<Workspace>,
) -> Button {
    crate::settings::button(id, "Paste")
        .debug_name(id)
        .on_click(cx.listener(move |w, _, window, cx| {
            crate::clipboard::read_then(w, window, cx, move |w, item, _, cx| {
                if let Some(text) = item.and_then(|item| item.text()) {
                    then(w, &text, cx);
                }
            });
        }))
}

/// A box for a text that is pasted: empty with its Paste button, or the server
/// the text names, so a person sees which one it is before going on.
pub(super) fn paste_box(
    id: &'static str,
    field: &Entity<TextField>,
    host: Option<String>,
    paste: Button,
    clear: Button,
) -> AnyElement {
    let Some(host) = host else {
        return button_box(id, field, paste);
    };
    in_sheet(
        tall_field(id)
            .child(crate::design::icon("check", 14., delu::color(Token::Ink)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(12.5))
                    .child(host),
            )
            .child(clear),
    )
}

/// A box with a button at its end.
pub(super) fn button_box(
    id: &'static str,
    field: &Entity<TextField>,
    button: Button,
) -> AnyElement {
    in_sheet(
        tall_field(id)
            .child(div().flex_1().min_w_0().child(field.clone()))
            .child(button),
    )
}

/// A box that holds a button, so it is as tall as one.
fn tall_field(id: &'static str) -> Field {
    let size = if compact() {
        FieldSize::Touch
    } else {
        FieldSize::Default
    };
    Field::new(id).sized(size).w_full()
}

fn in_sheet(boxed: Field) -> AnyElement {
    div()
        .w_full()
        .debug_selector(|| "sync-sheet-box".into())
        .child(boxed)
        .into_any_element()
}

/// One of the numbered things to do, in the order they happen.
fn numbered(number: &'static str, what: Vec<AnyElement>) -> Div {
    div()
        .w_full()
        .flex()
        .gap(px(12.))
        .child(
            div()
                .flex_none()
                .w(px(30.))
                .text_color(delu::color(Token::Ink3))
                .child(number),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(what),
        )
}

/// The 8 digits to read across: the largest thing on the sheet. Dimmed, as a
/// disabled button is, once they no longer work.
fn digits_shown(code: &str, spent: bool) -> Div {
    div()
        .opacity(if spent { 0.5 } else { 1. })
        .w_full()
        .debug_selector(|| "sync-sheet-box".into())
        .rounded(px(10.))
        .border_1()
        .border_color(delu::color(Token::Rule))
        .bg(crate::design::color::secondary())
        .py(px(18.))
        .text_center()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(if compact() { 30. } else { 26. }))
        .child(code.to_owned())
}

/// A line that says what is being waited for, read out when it appears.
pub(super) fn waiting(words: &'static str) -> AnyElement {
    div()
        .id("delu-sheet-waiting")
        .role(Role::Status)
        .aria_label(words)
        .child(dim(words))
        .into_any_element()
}

impl Workspace {
    /// The invite and the digits, while no device has asked yet.
    pub(super) fn dsync_invite_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let p = prefs::get();
        let ui = cx.global::<SyncUi>();
        let by_hand = ui.add_by_hand;
        // Out of time is said at once, not at the next look at the server.
        let late = ui.pairing_expiry_ms > 0 && crate::time::now_ms() as i64 >= ui.pairing_expiry_ms;
        let end = ui.add_end.or(late.then_some(AddEnd::TimeUp));
        let error = ui.delu_error.clone();
        let code = ui.manual_code.clone();
        let invite_id = ui.pairing_id_text.clone();

        let mut send = vec![
            ink("Send yourself this invite and paste it there. It doesn\u{2019}t work without the code below.")
                .into_any_element(),
        ];
        if by_hand {
            let id = |term, id: &str| {
                pair(
                    term,
                    88.,
                    div()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(12.5))
                        .child(id.to_owned()),
                )
            };
            send.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(id("Server", &p.delu_server_origin()))
                    .child(id("Library ID", &in_fours(&p.delu_vault_id)))
                    .child(id("Invite ID", &in_fours(&invite_id)))
                    .into_any_element(),
            );
            send.push(
                at_start(
                    link("delu-add-by-paste", "Copy the invite instead").on_click(cx.listener(
                        |_, _, _, cx| {
                            cx.global_mut::<SyncUi>().add_by_hand = false;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
            );
        } else {
            send.push(
                at_start(
                    crate::settings::button("delu-add-copy", "Copy invite")
                        .debug_name("delu-add-copy")
                        .icon("copy")
                        .disabled(end.is_some())
                        .on_click(cx.listener(|w, _, _, cx| w.dsync_copy_pairing(cx))),
                )
                .into_any_element(),
            );
            send.push(
                at_start(
                    link("delu-add-by-hand", "Can\u{2019}t paste there?").on_click(cx.listener(
                        |_, _, _, cx| {
                            cx.global_mut::<SyncUi>().add_by_hand = true;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
            );
        }

        let mut read = vec![
            ink("Enter this code there. Don\u{2019}t send it to anyone.").into_any_element(),
            digits_shown(&code, end.is_some()).into_any_element(),
        ];
        match end {
            None => read.push(dim(self.dsync_expiry_text(cx)).into_any_element()),
            Some(end) => {
                read.push(alert(end.says().into(), None).into_any_element());
                read.push(
                    at_start(
                        crate::settings::button("delu-add-new", "New invite")
                            .debug_name("delu-add-new")
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_add_begin(cx))),
                    )
                    .into_any_element(),
                );
            }
        }

        let mut body = vec![
            numbered(
                "1",
                vec![
                    ink("On the new device, install Delupad, open Settings \u{203a} Sync and press Join.")
                        .into_any_element(),
                ],
            )
            .into_any_element(),
            numbered("2", send).into_any_element(),
            numbered("3", read).into_any_element(),
        ];
        // While the server cannot be asked, nothing is being waited for.
        if end.is_none() && error.is_none() {
            body.push(waiting("Waiting for the new device\u{2026}"));
        }
        body.extend(error.map(|why| alert(why.into(), None).into_any_element()));
        SheetContent {
            // The third step of setting up, until a second device is in.
            track: matches!(cx.global::<SyncUi>().devices.as_slice(), [only] if only.is_own)
                .then(|| (3, p.delu_cf_worker.is_empty())),
            wide: false,
            stays: false,
            pinned: None,
            title: "Add a device".into(),
            description: None,
            careful: false,
            body,
            action: None,
        }
    }

    /// The invite box, filled by the "Paste" press or a pasted invite.
    fn dsync_invite_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let paste = paste_button("delu-invite-paste", Workspace::dsync_invite_pasted, cx);
        let clear = crate::settings::button("delu-invite-clear", "Clear")
            .debug_name("delu-invite-clear")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_invite_clear(cx)));
        let ui = cx.global::<SyncUi>();
        paste_box(
            "delu-join-invite",
            &ui.delu_invite,
            ui.join_host.clone(),
            paste,
            clear,
        )
    }

    /// The new device's form: the invite, or the three things by hand, and the
    /// 8 digits.
    pub(super) fn dsync_join_form(&self, window: &Window, cx: &mut Context<Self>) -> SheetContent {
        let invite = self.dsync_invite_box(cx);
        let ui = cx.global::<SyncUi>();
        let by_hand = ui.join_by_hand;
        let naming = ui.join_naming;
        let busy = ui.busy;
        let error = ui.delu_error.clone();
        // What is wrong with the paste is said under the invite; anything else
        // under the digits, which are the last thing typed.
        let under_invite = ui.invite_wrong && !by_hand;
        let mut body = Vec::new();
        if by_hand {
            let id_help = |under: &'static str, field: &Entity<TextField>| {
                let typing = field.focus_handle(cx).is_focused(window);
                id_says(&field.read(cx).text, typing).map(|why| box_alert(under, why))
            };
            let library_help = id_help("delu-join-library-says", &ui.delu_vault);
            let invite_help = id_help("delu-join-invite-says", &ui.delu_pairing);
            body.push(labelled(
                box_label("Server address"),
                sheet_server_box(ui, "delu-join-server"),
                Some(dim(
                    "These three are on the other device, under \u{201c}Can\u{2019}t paste there?\u{201d}.",
                )),
            ));
            body.push(labelled(
                box_label("Library ID"),
                sheet_box("delu-join-vault", &ui.delu_vault),
                library_help,
            ));
            body.push(labelled(
                box_label("Invite ID"),
                sheet_box("delu-join-pairing", &ui.delu_pairing),
                invite_help,
            ));
        } else {
            let help = match &error {
                Some(why) if under_invite => alert(why.clone().into(), None),
                _ => dim(
                    "On your other device, open Settings \u{203a} Sync, press Add, then Copy invite.",
                ),
            };
            body.push(labelled(box_label("Invite"), invite, Some(help)));
        }
        let swap = if by_hand {
            link("delu-join-by-paste", "Paste the invite instead")
        } else {
            link("delu-join-by-hand", "Can\u{2019}t paste? Type it instead")
        };
        body.push(
            at_start(
                swap.on_click(cx.listener(move |w, _, _, cx| w.dsync_join_by_hand(!by_hand, cx))),
            )
            .into_any_element(),
        );
        let big = div()
            .w_full()
            .debug_selector(|| "sync-sheet-box".into())
            .child(
                Field::new("delu-join-code").w_full().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(if compact() { 50. } else { 42. }))
                        .flex()
                        .items_center()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(if compact() { 22. } else { 20. }))
                        .child(div().w_full().child(ui.delu_code.clone())),
                ),
            )
            .into_any_element();
        body.push(labelled(
            box_label("8-digit code"),
            big,
            error
                .filter(|_| !under_invite)
                .map(|why| alert(why.into(), None)),
        ));
        let name = ui.device.read(cx).text.trim().to_owned();
        let name = if name.is_empty() {
            prefs::default_device()
        } else {
            name
        };
        if naming {
            body.push(labelled(
                box_label("This device\u{2019}s name"),
                sheet_box("delu-join-device", &ui.device),
                Some(dim("Your other devices see it.")),
            ));
        } else {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dim(format!("Joins as \u{201c}{name}\u{201d}")))
                    .child(link("delu-join-rename", "Change").on_click(cx.listener(
                        |_, _, _, cx| {
                            cx.global_mut::<SyncUi>().join_naming = true;
                            cx.notify();
                        },
                    )))
                    .into_any_element(),
            );
        }
        let ready = self.dsync_join_typed(cx).is_some();
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: self.dsync_folder_lines(self.sync_library_root()),
            title: "Join from another device".into(),
            description: None,
            careful: false,
            body,
            action: Some(
                Button::primary("delu-join-go")
                    .debug_name("delu-join-go")
                    .label("Ask to join")
                    .disabled(busy || !ready)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_join_submit(cx))),
            ),
        }
    }

    /// What asking needs, once all of it is there: a server, both IDs and the
    /// 8 digits.
    pub(super) fn dsync_join_typed(
        &self,
        cx: &App,
    ) -> Option<(delu_crypt::VaultId, delu_crypt::PairingId, String)> {
        let ui = cx.global::<SyncUi>();
        let p = prefs::get();
        if p.delu_vault_origin.trim().is_empty()
            && ui.delu_server_own.read(cx).text.trim().is_empty()
        {
            return None;
        }
        Some((
            super::dsync::parse_vault_id(&ui.delu_vault.read(cx).text).ok()?,
            super::dsync::parse_pairing_id(&ui.delu_pairing.read(cx).text).ok()?,
            digits(&ui.delu_code.read(cx).text)?,
        ))
    }

    /// Something was typed or pasted in a box of the join form.
    pub(crate) fn dsync_paste_pairing(&mut self, into: &Entity<TextField>, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        if ui.sheet != DeluSheet::Join || !matches!(ui.join_phase, JoinPhase::Form) {
            return;
        }
        // A copied invite pasted into any box fills the form.
        let text = into.read(cx).text.trim().to_owned();
        if super::dsync::parse_pairing_text(&text).is_some() {
            if *into != ui.delu_invite {
                into.update(cx, |f, cx| f.set_text("", cx));
            }
            self.dsync_invite_pasted(&text, cx);
            return;
        }
        let pasted = *into == ui.delu_invite;
        let by_hand =
            *into == ui.delu_server_own || *into == ui.delu_vault || *into == ui.delu_pairing;
        let ui = cx.global_mut::<SyncUi>();
        ui.invite_wrong = pasted && !text.is_empty();
        ui.delu_error = ui.invite_wrong.then(|| NOT_AN_INVITE.to_owned());
        if by_hand {
            // What was pasted is no longer what the boxes hold.
            ui.join_host = None;
        }
        cx.notify();
    }

    /// Fills the form from an invite, or says that the text is not one.
    pub(super) fn dsync_invite_pasted(&mut self, text: &str, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        let invite_field = ui.delu_invite.clone();
        let server_field = ui.delu_server_own.clone();
        let (vault_field, pairing_field) = (ui.delu_vault.clone(), ui.delu_pairing.clone());
        let Some((server, vault, pairing)) = super::dsync::parse_pairing_text(text) else {
            invite_field.update(cx, |f, cx| f.set_text(text.trim(), cx));
            let ui = cx.global_mut::<SyncUi>();
            ui.join_host = None;
            ui.invite_wrong = true;
            ui.delu_error = Some(NOT_AN_INVITE.to_owned());
            cx.notify();
            return;
        };
        invite_field.update(cx, |f, cx| f.set_text("", cx));
        let p = prefs::get();
        // A device that already has a server keeps it, and says so.
        if !p.delu_vault_origin.trim().is_empty()
            && prefs::server_name(&server) != prefs::server_name(&p.delu_server_origin())
        {
            let ui = cx.global_mut::<SyncUi>();
            ui.join_host = None;
            ui.invite_wrong = true;
            ui.delu_error = Some(format!(
                "That was copied for another server. This library is on {}.",
                p.delu_host()
            ));
            cx.notify();
            return;
        }
        if p.delu_vault_origin.trim().is_empty() {
            server_field.update(cx, |f, cx| f.set_text(&server, cx));
        }
        vault_field.update(cx, |f, cx| f.set_text(&in_fours(&vault.to_string()), cx));
        pairing_field.update(cx, |f, cx| f.set_text(&in_fours(&pairing.to_string()), cx));
        let ui = cx.global_mut::<SyncUi>();
        ui.join_host = Some(prefs::server_name(&server).unwrap_or(server));
        ui.invite_wrong = false;
        ui.delu_error = None;
        cx.notify();
    }

    /// Forgets the pasted invite.
    pub(super) fn dsync_invite_clear(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        let mut fields = vec![
            ui.delu_invite.clone(),
            ui.delu_vault.clone(),
            ui.delu_pairing.clone(),
        ];
        if prefs::get().delu_vault_origin.trim().is_empty() {
            fields.push(ui.delu_server_own.clone());
        }
        for field in fields {
            field.update(cx, |f, cx| f.set_text("", cx));
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.join_host = None;
        ui.invite_wrong = false;
        ui.delu_error = None;
        cx.notify();
    }

    /// Swaps the paste box for the three boxes, or back.
    fn dsync_join_by_hand(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.join_by_hand = by_hand;
        ui.invite_wrong = false;
        ui.delu_error = None;
        let pasted = ui.join_host.is_some();
        // The paste box holds an invite or nothing: nothing typed by hand
        // stays behind it unseen.
        if !by_hand && !pasted {
            for field in [ui.delu_vault.clone(), ui.delu_pairing.clone()] {
                field.update(cx, |f, cx| f.set_text("", cx));
            }
        }
        cx.notify();
    }
}
