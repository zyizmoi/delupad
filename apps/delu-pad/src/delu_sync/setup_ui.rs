//! Setting up sync on the first device (docs/spec/sync-settings.md, slice 3;
//! the drawing is `design/mockup-sync-settings.html`): the rows of the page
//! while sync is off, and the three steps of one sheet. Step 1 asks the
//! server whether it would make a copy, step 2 says what it gets, step 3 is
//! the recovery key, which "Start over" shows too. Nothing is sent to the
//! server before "Turn on sync" but the question of step 1.

use delu_ports::SecretValue;
use delu_sync::client::{Client, PreparedVault};
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::dsync::{CreationCheck, creation_check, creation_secret_key, platform_random};
use super::dsync_ui::{dim, ink, sheet_server_box};
use super::invite_ui::{button_box, paste_button};
use super::prefs;
use super::sheet::{SheetContent, labelled};
use super::ui::{DeluSheet, SyncUi};
use crate::app::Workspace;
use crate::delu_mobile::{Layout, metrics};
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, Checkbox, Separator};

/// How to run a server: Delupad has none of its own.
const GUIDE: &str = "https://github.com/zyizmoi/delupad/blob/main/docs/sync-server.md";

/// What step 1 says when the server wants its setup password. The words between
/// the two halves are the file that holds it on a server that is a computer of
/// yours; Cloudflare never shows it again.
const ASKS_PASSWORD: [&str; 3] = [
    "This server wants its setup password. On a computer of your own, it is in the file ",
    "creation-secret",
    ".",
];
/// The password typed was not taken.
pub(super) const WRONG_PASSWORD: &str = "That is not this server\u{2019}s setup password.";
const NO_SERVER: &str =
    "Nothing answers at that address. Check it, and that the server is running.";
pub(super) const NOT_HTTPS: &str = "The address must start with https://.";

/// A box's label.
pub(super) fn box_label(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight(600.))
        .text_color(delu::color(Token::Ink))
        .child(text)
}

/// What is wrong with a box, where its line of help was.
pub(super) fn alert(words: SharedString, bold: Option<std::ops::Range<usize>>) -> Div {
    let strong = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    // A sheet can hold two at once (a spent invite, and why there is no new
    // one), so each is named by its words.
    let id = SharedString::from(format!("delu-sheet-alert: {words}"));
    div().child(
        div()
            .id(id)
            .debug_selector(|| "delu-sheet-alert".into())
            .role(Role::Alert)
            .aria_label(words.clone())
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(px(12.5))
            .line_height(px(17.))
            .text_color(delu::color(Token::Ink))
            .child(crate::design::icon(
                "triangle-alert",
                14.,
                delu::color(Token::Ink),
            ))
            .child(
                div().flex_1().min_w_0().child(
                    StyledText::new(words).with_highlights(bold.map(|range| (range, strong))),
                ),
            ),
    )
}

/// An [`alert`] under the box `id`: two boxes can have the same fault, so the
/// box names it too.
pub(super) fn box_alert(id: &'static str, words: String) -> Div {
    div().child(div().id(id).child(alert(words.into(), None)))
}

/// The setup password's box, drawn once a server has refused without it, with
/// what is wrong under it.
pub(super) fn password_box(ui: &SyncUi, cx: &Context<Workspace>) -> AnyElement {
    let help = match &ui.delu_error {
        Some(why) => alert(why.clone().into(), None),
        None => {
            let [before, file, _] = ASKS_PASSWORD;
            alert(
                ASKS_PASSWORD.concat().into(),
                Some(before.len()..before.len() + file.len()),
            )
        }
    };
    labelled(
        box_label("Setup password"),
        button_box(
            "delu-setup-password",
            &ui.delu_secret,
            paste_button(
                "delu-setup-password-paste",
                Workspace::dsync_password_pasted,
                cx,
            ),
        ),
        Some(help),
    )
}

/// The setup password as typed, when the box is up and holds one. A recovery
/// key put there is neither sent nor saved.
pub(super) fn typed_password(cx: &App) -> Option<String> {
    let ui = cx.global::<SyncUi>();
    let text = ui.delu_secret.read(cx).text.trim().to_owned();
    (ui.secret_wanted && !text.is_empty() && !super::recovery_page::holds_a_key(&text))
        .then_some(text)
}

/// Saves a setup password the server has taken, for that server alone.
pub(super) async fn keep_password(
    secrets: &(dyn delu_ports::SecretStore + Send + Sync),
    origin: &str,
    typed: String,
) {
    if let Some(server) = prefs::server_name(origin) {
        let _ = secrets
            .set(&creation_secret_key(&server), SecretValue::new(typed))
            .await;
    }
}

/// The server refused: the open sheet asks for its password.
pub(super) fn ask_password(ui: &mut SyncUi, why: Option<String>) {
    ui.secret_wanted = true;
    ui.delu_error = why;
}

/// Shows the key of a copy made ready on this device: nothing of it is on the
/// server yet.
pub(super) fn show_key(ui: &mut SyncUi, prepared: PreparedVault) {
    ui.recovery_text = prepared.recovery_key.to_string();
    ui.kept_recovery = false;
    ui.commit_tried = false;
    // Kept beside the key: "Turn on sync" takes the prepared copy while it runs.
    ui.recovery_library = prepared.session.vault_id.to_string();
    ui.prepared = Some(prepared);
    ui.delu_error = None;
    ui.sheet = DeluSheet::Recovery;
}

/// An ID in fours, as it is read and typed.
pub(super) fn in_fours(id: &str) -> String {
    let mut out = String::with_capacity(id.len() + id.len() / 4);
    for (i, c) in id.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

pub(super) fn compact() -> bool {
    metrics::current() == Layout::Compact
}

/// One term and what it says: beside it on a desktop, under it on a phone.
pub(super) fn pair(term: &'static str, width: f32, value: Div) -> Div {
    let term = div().flex_none().font_weight(FontWeight(600.)).child(term);
    div().w_full().flex().map(|d| {
        if compact() {
            d.flex_col().gap(px(2.)).child(term).child(value)
        } else {
            d.gap(px(12.))
                .child(term.w(px(width)))
                .child(value.flex_1().min_w_0())
        }
    })
}

/// What leaves this device, what the server can still tell, and what it never
/// gets: step 2 of set-up, and the last step of joining and recovering.
pub(super) fn what_is_sent() -> Div {
    let fact = |term, text: &'static str| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Separator::new())
            .child(pair(term, 104., ink(text)))
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(13.))
        .child(fact("Sent", "Everything in this library except version history: notes, files, Delu\u{2019}s questions, your replies, links and any voice transcripts. It is locked on this device first. Only your devices and your recovery key can open it."))
        .child(fact("The server can tell", "How big the locked pieces are, when and from which internet address they come, how many devices you have and which one sent what."))
        .child(fact("It never gets", "Anything it can read: no words, no names of notes or devices, no key, no email."))
}

/// The page while this device has no synced copy: the three ways in, and where
/// to get a server. `first` is what waits for the person, if anything.
pub(super) fn off_page(first: Vec<AnyElement>, cx: &mut Context<Workspace>) -> AnyElement {
    let mut ways = first;
    ways.push(super::ui::row_pub(
        "Start with this device",
        "Set up sync here, then add your others. You need a server of your own.",
        crate::settings::button("delu-set-up", "Set up\u{2026}")
            .debug_name("delu-set-up")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_on_begin(cx))),
    ));
    ways.push(super::ui::row_pub(
        "Already syncing on another device",
        "Join with a code from that device.",
        crate::settings::button("delu-join-open", "Join\u{2026}")
            .debug_name("delu-join-open")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_join_open(cx))),
    ));
    ways.push(super::ui::row_pub(
        "Lost your other devices",
        "Open the synced copy with your recovery key.",
        crate::settings::button("delu-recover-open", "Use key\u{2026}")
            .debug_name("delu-recover-open")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_open(cx))),
    ));
    let guide = super::ui::row_pub(
        "No server yet",
        "Delupad has none of its own. The guide shows how to run one.",
        crate::settings::button("delu-guide", "Read the guide")
            .debug_name("delu-guide")
            .on_click(|_, _, cx| cx.open_url(GUIDE)),
    );
    let part = |id, rows| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(Separator::new())
            .child(crate::settings::group(id, None, rows))
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(32.))
        .child(part("group-delu-sync", ways))
        .child(part("group-delu-guide", vec![guide]))
        .into_any_element()
}

impl Workspace {
    /// Opens set-up at its first step.
    pub(super) fn dsync_setup_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::Server;
        ui.secret_wanted = false;
        ui.checking = false;
        ui.delu_error = None;
        ui.consent_return = 0;
        let address = ui.delu_server_own.clone();
        address.update(cx, |f, cx| {
            f.name = Some("Address".into());
            cx.notify();
        });
        cx.notify();
    }

    /// The address changed: what was said about the old one no longer holds.
    pub(super) fn dsync_server_typed(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        if ui.sheet == DeluSheet::Server {
            ui.secret_wanted = false;
            ui.checking = false;
            ui.delu_error = None;
            ui.poll_gen += 1;
            // The password was typed for the address as it was.
            let password = ui.delu_secret.clone();
            password.update(cx, |f, cx| f.set_text("", cx));
            cx.notify();
        }
    }

    /// "Paste" beside the setup password: a phone has no ⌘V.
    fn dsync_password_pasted(&mut self, text: &str, cx: &mut Context<Self>) {
        let field = cx.global::<SyncUi>().delu_secret.clone();
        field.update(cx, |f, cx| f.set_text(text.trim(), cx));
        cx.notify();
    }

    /// Step 1's Next: asks the server whether it would make a copy, before
    /// there is a key to show.
    pub(super) fn dsync_setup_next(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        if ui.sheet != DeluSheet::Server || ui.checking {
            return;
        }
        let wanted = ui.secret_wanted;
        if !self.dsync_commit_server(cx) {
            return;
        }
        let origin = prefs::get().delu_server_origin();
        let typed = typed_password(cx);
        if origin.is_empty() || (wanted && typed.is_none()) {
            return;
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.checking = true;
        ui.delu_error = None;
        ui.poll_gen += 1;
        let stamp = ui.poll_gen;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let tried = typed.is_some();
        cx.spawn(async move |this, cx| {
            let check = off_ui!(cx, async move {
                let check =
                    creation_check(&ports, secrets.as_ref(), &origin, typed.as_deref()).await;
                if check == CreationCheck::Open
                    && let Some(typed) = typed
                {
                    keep_password(secrets.as_ref(), &origin, typed).await;
                }
                check
            })
            .await;
            let _ = this.update(cx, |_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.poll_gen != stamp {
                    return;
                }
                ui.checking = false;
                match check {
                    CreationCheck::Open => {
                        ui.secret_wanted = false;
                        ui.sheet = DeluSheet::Sends;
                        let field = ui.delu_secret.clone();
                        field.update(cx, |f, cx| f.set_text("", cx));
                    }
                    CreationCheck::Refused => {
                        ask_password(ui, tried.then(|| WRONG_PASSWORD.to_owned()));
                    }
                    CreationCheck::Unreachable => {
                        ui.secret_wanted = false;
                        ui.delu_error = Some(NO_SERVER.to_owned());
                    }
                    other => {
                        ui.secret_wanted = false;
                        ui.delu_error = other
                            .failure()
                            .map(|why| why.sentence(&prefs::get().delu_host()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Step 2's Next: makes the copy ready on this device and shows its key.
    pub(super) fn dsync_setup_prepare(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        if ui.busy || ui.sheet != DeluSheet::Sends {
            return;
        }
        ui.busy = true;
        ui.delu_error = None;
        ui.starting_over = false;
        let stamp = ui.poll_gen;
        // A copy made ready and left behind is discarded, never orphaned.
        let stale = ui.prepared.take().map(|p| p.session.vault_id);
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
                if let Some(old) = stale {
                    let _ = client.discard_prepared(old).await;
                }
                client.prepare_vault().await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                match result {
                    Ok(prepared) if ui.poll_gen == stamp => show_key(ui, prepared),
                    Ok(prepared) => w.dsync_discard_prepared(prepared.session.vault_id, None, cx),
                    Err(e) => {
                        let why = super::dsync::failure_of_client(&e, false);
                        ui.delu_error = Some(why.sentence(&prefs::get().delu_host()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Step 1: where the server is.
    pub(super) fn dsync_server_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let p = prefs::get();
        let address = if p.delu_vault_origin.trim().is_empty() {
            ui.delu_server_own.read(cx).text.trim().to_owned()
        } else {
            p.delu_vault_origin.clone()
        };
        let wanted = ui.secret_wanted;
        let checking = ui.checking;
        let help = match &ui.delu_error {
            Some(why) if !wanted => alert(why.clone().into(), None),
            _ => dim("It starts with https://. If someone else runs the server, ask them."),
        };
        let mut body = vec![labelled(
            box_label("Address"),
            sheet_server_box(ui, "delu-setup-server"),
            Some(help),
        )];
        if wanted {
            body.push(password_box(ui, cx));
        }
        #[cfg(target_family = "wasm")]
        body.push(
            dim("This web version reaches a server on this device (localhost). A server at another address needs a web build made with that address allowed.")
                .into_any_element(),
        );
        let ready = !address.is_empty() && (!wanted || typed_password(cx).is_some());
        SheetContent {
            step: Some("1 of 3"),
            pinned: None,
            title: "Where is your server?".into(),
            description: None,
            careful: false,
            body,
            action: Some(
                Button::primary("delu-setup-next")
                    .debug_name("delu-setup-next")
                    .label(if checking { "Checking\u{2026}" } else { "Next" })
                    .disabled(checking || !ready)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_setup_next(cx))),
            ),
        }
    }

    /// Step 2: what the server gets, and what it never does.
    pub(super) fn dsync_sends_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let busy = ui.busy;
        let error = ui.delu_error.clone();
        let mut body = vec![
            what_is_sent().into_any_element(),
            dim("None of your notes are sent until the last step.").into_any_element(),
        ];
        body.extend(error.map(|why| alert(why.into(), None).into_any_element()));
        SheetContent {
            step: Some("2 of 3"),
            pinned: None,
            title: format!("What {} gets", prefs::get().delu_host()).into(),
            description: None,
            careful: false,
            body,
            action: Some(
                Button::primary("delu-sends-next")
                    .debug_name("delu-sends-next")
                    .label("Next")
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_setup_prepare(cx))),
            ),
        }
    }

    /// The recovery key, with the address and the Library ID it opens: step 3
    /// of set-up, and the middle of "Start over".
    pub(super) fn dsync_key_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let kept = ui.kept_recovery;
        let busy = ui.busy;
        let replacing = ui.starting_over;
        let error = ui.delu_error.clone();
        let key = ui.recovery_text.clone();
        // Held by the prepared copy, which "Turn on sync" takes while it runs.
        let library = ui.recovery_library.clone();
        let server = prefs::get().delu_server_origin();
        let mono = |text: String| {
            div()
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(12.5))
                .line_height(px(17.))
                .child(text)
        };
        let well = div()
            .w_full()
            .debug_selector(|| "delu-key-well".into())
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(10.))
            .bg(crate::design::color::secondary())
            .border_1()
            .border_color(delu::color(Token::Rule2))
            .px(px(16.))
            .py(px(14.))
            .text_color(delu::color(Token::Ink))
            .child(pair("Server", 124., mono(server)))
            .child(pair("Library ID", 124., mono(in_fours(&library))))
            .child(pair(
                "Recovery key",
                124.,
                mono(key).font_weight(FontWeight::BOLD),
            ));
        let mut keep = div().flex().gap(px(8.)).flex_wrap().child(
            crate::settings::button("delu-key-save", "Save as file\u{2026}")
                .debug_name("delu-key-save")
                .icon("download")
                .on_click(cx.listener(|w, _, window, cx| w.dsync_save_recovery(window, cx))),
        );
        if crate::printing::SUPPORTED {
            keep = keep.child(
                crate::settings::button("delu-key-print", "Print")
                    .debug_name("delu-key-print")
                    .icon("printer")
                    .on_click(cx.listener(|w, _, window, cx| w.dsync_print_recovery(window, cx))),
            );
        }
        const KEPT: &str = "I have kept it somewhere safe, and not only on this device";
        let tick = crate::design::focus::focusable(
            div()
                .id("delu-kept")
                .debug_selector(|| "delu-kept".into())
                .aria_label(KEPT)
                .flex()
                .items_start()
                .gap(px(10.))
                .cursor_pointer()
                .when(compact(), |d| d.min_h(px(44.)))
                .child(Checkbox::new(kept).mt(px(1.)))
                .child(ink(KEPT).flex_1().min_w_0()),
            6.,
        )
        .on_click(cx.listener(|_, _, _, cx| {
            let ui = cx.global_mut::<SyncUi>();
            ui.kept_recovery = !ui.kept_recovery;
            cx.notify();
        }));
        let mut body = vec![
            ink("If you lose every device, this is the only way back to the synced copy. It is shown once, and Delupad keeps no copy.").into_any_element(),
            well.into_any_element(),
            keep.into_any_element(),
            dim("Anyone who has all three can read your notes.").into_any_element(),
        ];
        if replacing {
            body.push(
                dim("Your old key stops working. Finish deletes the old synced copy and makes the new one.")
                    .into_any_element(),
            );
        }
        body.extend(error.map(|why| alert(why.into(), None).into_any_element()));
        SheetContent {
            step: (!replacing).then_some("3 of 3"),
            pinned: Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(self.dsync_folder_lines(self.sync_library_root()))
                    .child(tick)
                    .into_any_element(),
            ),
            title: "Keep your recovery key".into(),
            description: None,
            // Start over's Finish deletes the old copy.
            careful: replacing,
            body,
            action: Some(
                Button::primary("delu-rec-finish")
                    .debug_name("delu-rec-finish")
                    .label(if replacing { "Finish" } else { "Turn on sync" })
                    .disabled(busy || !kept)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recovery_finish(cx))),
            ),
        }
    }
}
