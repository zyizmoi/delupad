//! Getting back in with the recovery key (docs/spec/sync-settings.md, slice
//! 4; the drawing is `design/mockup-sync-settings.html`): one paste of the
//! saved page, or its three lines by hand, and the file and the print the
//! page is kept as. A device that still knows its server and library asks for
//! the key only.

use delu_crypt::{RecoveryKey, VaultId};
use delu_sync::client::{Client, ClientError, Recoverable, RecoverableDevice};
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::dsync::{DeluFailure, failure_of_client, id_says, parse_vault_id, platform_random};
use super::dsync_ui::{dim, grace_from_now, ink, sheet_server_box};
use super::invite_ui::{Doing, at_start, button_box, link, paste_box, paste_button, says};
use super::prefs;
use super::recovery_page::{self, Fault, MISTYPED_KEY, Mistyped, NOT_A_PAGE, Page};
use super::setup_ui::{alert, box_alert, box_label, in_fours};
use super::sheet::{SheetContent, labelled, sheet_box};
use super::ui::{DeluSheet, RecoverPhase, SyncUi};
use crate::app::Workspace;
use crate::design::{Button, Checkbox};
use crate::input::TextField;

const TITLE: &str = "Restore with your recovery key";
/// What the sheet says while it asks before a delete.
const CHECKING_KEY: &str = "Checking your recovery key\u{2026}";
/// Longer than a key is, however it is written: a paste around one.
const MORE_THAN_A_KEY: usize = 40;

/// Whether `error` says that the old copy a "Start over" left is not there.
fn old_copy_is_gone(error: &ClientError, vault_id: VaultId) -> bool {
    no_such_library(error) && prefs::get().delu_old_copy == vault_id.to_string()
}

fn no_such_library(error: &ClientError) -> bool {
    matches!(error, ClientError::Rejected { code, .. } if code == "vault_not_found")
}

/// Puts one part of a paste into its box. A part that reads wrong empties it,
/// so nothing older stands in for it; one that was not there leaves it.
fn put(field: &Entity<TextField>, part: Result<String, Fault>, cx: &mut Context<Workspace>) {
    match part {
        Ok(value) => field.update(cx, |f, cx| f.set_text(&value, cx)),
        Err(Fault::Wrong) => field.update(cx, |f, cx| f.set_text("", cx)),
        Err(Fault::Missing) => {}
    }
}

/// A device the recovery key found: ticked, it stays through Recover.
fn keep_row(device: &RecoverableDevice, kept: bool, cx: &Context<Workspace>) -> AnyElement {
    let name = device
        .name
        .clone()
        .unwrap_or_else(|| "Unknown device".to_owned());
    let added = format!(
        "Added {}",
        super::model::day_of(device.added_ms, crate::time::local_offset())
    );
    // Two devices can share a name; the safety code tells them apart.
    let added = format!(
        "{added} \u{b7} {}",
        super::dsync::fingerprint_display(&device.fingerprint)
    );
    let note = if device.can_stay() {
        added
    } else {
        format!("{added} \u{b7} Cannot stay. Add it again afterwards.")
    };
    let row = div()
        .id(SharedString::from(format!(
            "delu-keep-{}",
            device.fingerprint
        )))
        .aria_label(SharedString::from(format!("{name}, {note}")))
        .flex()
        .items_start()
        .gap(px(10.))
        .when(super::setup_ui::compact(), |d| d.min_h(px(44.)))
        .child(Checkbox::new(kept).disabled(!device.can_stay()).mt(px(1.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(ink(name))
                .child(dim(note)),
        );
    if !device.can_stay() {
        return row.into_any_element();
    }
    let fingerprint = device.fingerprint.clone();
    // Read out as what it is, ticked or not.
    let row = row.role(Role::CheckBox).aria_toggled(kept.into());
    crate::design::focus::focusable(row.cursor_pointer(), 6.)
        .on_click(cx.listener(move |_, _, _, cx| {
            let ui = cx.global_mut::<SyncUi>();
            if !ui.keep.remove(&fingerprint) {
                ui.keep.insert(fingerprint.clone());
            }
            cx.notify();
        }))
        .into_any_element()
}

/// The page of the key on screen, as `write` sets it out.
fn page_on_screen(cx: &App, write: fn(&Page<'_>) -> String) -> String {
    let ui = cx.global::<SyncUi>();
    let server = super::setup_ui::setup_server(cx);
    write(&Page {
        server: &server,
        library: &ui.recovery_library,
        key: &ui.recovery_text,
    })
}

impl Workspace {
    /// Whether this device still knows which server and library the key opens,
    /// for the library that is open: another one takes a page of its own.
    fn dsync_recover_known(&self, cx: &App) -> bool {
        // The sheet that deletes an old copy fills its ID in itself.
        if cx.global::<SyncUi>().old_copy.is_some() {
            return true;
        }
        let p = prefs::get();
        !p.delu_vault_origin.trim().is_empty()
            && !p.delu_vault_id.trim().is_empty()
            && self
                .sync_library_root()
                .is_some_and(|root| p.delu_root == root.to_string_lossy())
    }

    pub(super) fn dsync_recover_open(&mut self, cx: &mut Context<Self>) {
        cx.global_mut::<SyncUi>().old_copy = None;
        let known = self.dsync_recover_known(cx);
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::Recover;
        ui.recover_phase = RecoverPhase::Form;
        ui.recover_by_hand = false;
        ui.recover_host = None;
        ui.delu_error = None;
        ui.focus_box = None;
        let vault = ui.delu_vault.clone();
        let secret = [ui.delu_recovery.clone(), ui.delu_page.clone()];
        let library = if known {
            prefs::get().delu_vault_id
        } else {
            String::new()
        };
        vault.update(cx, |f, cx| f.set_text(&library, cx));
        for field in secret {
            field.update(cx, |f, cx| {
                f.shown = false;
                f.set_text("", cx);
            });
        }
        cx.notify();
    }

    /// Whether "Open" has what it needs: all that it needs is also on screen,
    /// as a box or as the server's name.
    fn dsync_recover_ready(&self, cx: &App) -> bool {
        let ui = cx.global::<SyncUi>();
        let server = !prefs::get().delu_vault_origin.trim().is_empty()
            || !ui.delu_server_own.read(cx).text.trim().is_empty();
        (self.dsync_recover_known(cx) || ui.recover_by_hand || ui.recover_host.is_some())
            && server
            && parse_vault_id(&ui.delu_vault.read(cx).text).is_ok()
            && !ui.delu_recovery.read(cx).text.trim().is_empty()
    }

    /// Something was typed or pasted in a box of this sheet, or in the key box
    /// of "Start over".
    pub(crate) fn dsync_recover_typed(&mut self, into: &Entity<TextField>, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        if ui.sheet == DeluSheet::StartOver && ui.start_over_by_key && *into == ui.delu_recovery {
            self.dsync_start_over_date(cx);
            return;
        }
        if ui.sheet != DeluSheet::Recover || ui.recover_phase == RecoverPhase::Working {
            return;
        }
        let text = into.read(cx).text.trim().to_owned();
        let pasted = *into == ui.delu_page;
        // A page pasted into any box fills the form.
        if recovery_page::has_labels(&text) || (pasted && !text.is_empty()) {
            if !pasted {
                into.update(cx, |f, cx| f.set_text("", cx));
            }
            self.dsync_recover_pasted(&text, cx);
            return;
        }
        // The older file, which held the key alone, pasted into the key's box.
        if *into == ui.delu_recovery
            && text.len() > MORE_THAN_A_KEY
            && let Some(Ok(key)) = recovery_page::read(&text).map(|page| page.key)
        {
            into.update(cx, |f, cx| f.set_text(&key.to_string(), cx));
        }
        cx.global_mut::<SyncUi>().delu_error = None;
        cx.notify();
    }

    /// Fills the form from a pasted page, or says what of it is not there.
    pub(super) fn dsync_recover_pasted(&mut self, text: &str, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        if ui.sheet != DeluSheet::Recover || ui.recover_phase == RecoverPhase::Working {
            return;
        }
        let page_field = ui.delu_page.clone();
        let server_field = ui.delu_server_own.clone();
        let (vault_field, key_field) = (ui.delu_vault.clone(), ui.delu_recovery.clone());
        let Some(pasted) = recovery_page::read(text) else {
            // Left alone while it is typed in, so the cursor stays put.
            if page_field.read(cx).text.trim() != text.trim() {
                page_field.update(cx, |f, cx| f.set_text(text.trim(), cx));
            }
            let ui = cx.global_mut::<SyncUi>();
            ui.recover_host = None;
            ui.delu_error = Some(NOT_A_PAGE.to_owned());
            cx.notify();
            return;
        };
        page_field.update(cx, |f, cx| f.set_text("", cx));
        let ui_old_copy = cx.global::<SyncUi>().old_copy;
        let p = prefs::get();
        let bound = !p.delu_vault_origin.trim().is_empty();
        let known = self.dsync_recover_known(cx);
        // A device keeps its one server, and a library the one it syncs with:
        // a page for another says which it is for and where it does open.
        let other_server = pasted.server.as_ref().ok().and_then(|server| {
            let name = prefs::server_name(server)?;
            (bound && Some(&name) != prefs::server_name(&p.delu_server_origin()).as_ref())
                .then_some(name)
        });
        let expected = ui_old_copy.or_else(|| parse_vault_id(&p.delu_vault_id).ok());
        let other_library = pasted
            .library
            .ok()
            .filter(|id| known && expected != Some(*id));
        let refused = match (other_server, other_library) {
            (server, library)
                if ui_old_copy.is_some() && (server.is_some() || library.is_some()) =>
            {
                Some("This page is for another synced copy.".to_owned())
            }
            (Some(name), _) => Some(format!(
                "That page is for {name}, and this device syncs with {}. Open it on a device that has not synced before.",
                p.delu_host()
            )),
            (None, Some(id)) => Some(format!(
                "That page is for library {}. Make a new library here and use the page in it.",
                in_fours(&id.to_string())
            )),
            (None, None) => None,
        };
        if let Some(why) = refused {
            let ui = cx.global_mut::<SyncUi>();
            ui.recover_host = None;
            ui.delu_error = Some(why);
            cx.notify();
            return;
        }
        let says = pasted.says(!bound, !known);
        let host = pasted
            .server
            .as_ref()
            .ok()
            .map(|server| prefs::server_name(server).unwrap_or_else(|| server.clone()));
        // The cursor goes to the first box that wants the person.
        let wanted = says.is_some().then(|| {
            if !bound && pasted.server.is_err() {
                server_field.clone()
            } else if !known && pasted.library.is_err() {
                vault_field.clone()
            } else {
                key_field.clone()
            }
        });
        if !bound {
            put(&server_field, pasted.server, cx);
        }
        if !known {
            let library = pasted.library.map(|id| in_fours(&id.to_string()));
            put(&vault_field, library, cx);
        }
        put(&key_field, pasted.key.map(|key| key.to_string()), cx);
        if let Some(Mistyped(as_pasted)) = pasted.mistyped {
            key_field.update(cx, |f, cx| f.set_text(&as_pasted, cx));
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.recover_phase = RecoverPhase::Form;
        ui.recover_by_hand = says.is_some() && !known;
        // A device that has its server needs none from the page.
        ui.recover_host = host
            .or_else(|| bound.then(|| p.delu_host()))
            .filter(|_| says.is_none());
        ui.delu_error = says;
        ui.focus_box = wanted;
        cx.notify();
    }

    /// Forgets the pasted page.
    fn dsync_recover_clear(&mut self, cx: &mut Context<Self>) {
        let known = self.dsync_recover_known(cx);
        let ui = cx.global::<SyncUi>();
        let mut fields = vec![ui.delu_recovery.clone(), ui.delu_page.clone()];
        if !known {
            fields.push(ui.delu_vault.clone());
        }
        if prefs::get().delu_vault_origin.trim().is_empty() {
            fields.push(ui.delu_server_own.clone());
        }
        for field in fields {
            field.update(cx, |f, cx| {
                f.shown = false;
                f.set_text("", cx);
            });
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.recover_host = None;
        ui.delu_error = None;
        cx.notify();
    }

    /// Swaps the paste box for the three boxes, or back.
    fn dsync_recover_by_hand(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.recover_by_hand = by_hand;
        ui.delu_error = None;
        cx.notify();
    }

    /// The step the sheet is on: the key, who stays, the delete, or the wait.
    pub(super) fn dsync_recover_sheet(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        match cx.global::<SyncUi>().recover_phase {
            RecoverPhase::Form | RecoverPhase::Failed
                if cx.global::<SyncUi>().old_copy.is_some() =>
            {
                self.dsync_old_copy_form(cx)
            }
            RecoverPhase::Form | RecoverPhase::Failed => self.dsync_recover_form(window, cx),
            RecoverPhase::Choose => self.dsync_recover_choose(cx),
            RecoverPhase::Delete => self.dsync_recover_delete_step(cx),
            RecoverPhase::Working => {
                let ui = cx.global::<SyncUi>();
                let body = if let Some(says) = ui.working_says {
                    vec![ink(says).into_any_element()]
                } else if ui.found.is_none() {
                    vec![ink(CHECKING_KEY).into_any_element()]
                } else {
                    vec![
                        ink("Opening the synced copy\u{2026}").into_any_element(),
                        dim("\u{2713} Recovery key checked on this device").into_any_element(),
                        dim(format!(
                            "Downloading encrypted notes from {}",
                            prefs::get().delu_host()
                        ))
                        .into_any_element(),
                    ]
                };
                SheetContent {
                    track: None,
                    wide: false,
                    stays: false,
                    pinned: None,
                    title: TITLE.into(),
                    description: None,
                    careful: false,
                    body,
                    action: None,
                }
            }
        }
    }

    /// The old copy a "Start over" left: its key, and Delete.
    fn dsync_old_copy_form(&self, cx: &mut Context<Self>) -> SheetContent {
        let ready = self.dsync_recover_ready(cx);
        let ui = cx.global::<SyncUi>();
        let help = ui.delu_error.clone().map(|why| alert(why.into(), None));
        let body = vec![labelled(
            box_label("Recovery key"),
            sheet_box("delu-rec-key", &ui.delu_recovery),
            help,
        )];
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: None,
            title: "Delete the old copy".into(),
            description: Some("Type the old recovery key.".into()),
            careful: true,
            body,
            action: Some(
                Button::destructive("delu-rec-delete")
                    .debug_name("delu-rec-delete")
                    .label("Delete\u{2026}")
                    .disabled(!ready || ui.busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_delete_begin(cx))),
            ),
        }
    }

    /// The delete, offered from the first step: it needs the address, the ID and
    /// the key, and reads nothing else.
    fn dsync_delete_offer(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        at_start(
            crate::settings::button("delu-rec-delete", "Delete the synced copy\u{2026}")
                .debug_name("delu-rec-delete")
                .disabled(!ready || cx.global::<SyncUi>().busy)
                .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_delete_begin(cx))),
        )
        .into_any_element()
    }

    /// The paste box, or the boxes by hand; the key's alone where the rest is
    /// known.
    fn dsync_recover_form(&self, window: &Window, cx: &mut Context<Self>) -> SheetContent {
        let paste = paste_button("delu-rec-paste", Workspace::dsync_recover_pasted, cx);
        let clear = crate::settings::button("delu-rec-clear", "Clear")
            .debug_name("delu-rec-clear")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_clear(cx)));
        let known = self.dsync_recover_known(cx);
        let ui = cx.global::<SyncUi>();
        let by_hand = ui.recover_by_hand;
        let error = ui.delu_error.clone();
        let mut body = Vec::new();
        if known || by_hand {
            if !known {
                let typing = ui.delu_vault.focus_handle(cx).is_focused(window);
                let library_help = id_says(&ui.delu_vault.read(cx).text, typing)
                    .map(|why| box_alert("delu-rec-library-says", why));
                body.push(labelled(
                    box_label("Server address"),
                    sheet_server_box(ui, "delu-rec-server"),
                    None,
                ));
                body.push(labelled(
                    box_label("Library ID"),
                    sheet_box("delu-rec-vault", &ui.delu_vault),
                    library_help,
                ));
            }
            let help = match error {
                Some(why) => alert(why.into(), None),
                None => dim("With or without dashes."),
            };
            // Dots until asked: a key is checked against its page by eye.
            let shown = ui.delu_recovery.read(cx).shown;
            let (label, says) = if shown {
                ("Hide", "Hide the recovery key")
            } else {
                ("Show", "Show the recovery key")
            };
            let show = crate::settings::button("delu-rec-show", label)
                .debug_name("delu-rec-show")
                .aria_label(says)
                .on_click(cx.listener(|_, _, _, cx| {
                    let key = cx.global::<SyncUi>().delu_recovery.clone();
                    key.update(cx, |f, cx| {
                        f.shown = !f.shown;
                        cx.notify();
                    });
                    cx.notify();
                }));
            body.push(labelled(
                box_label("Recovery key"),
                button_box("delu-rec-key", &ui.delu_recovery, show),
                Some(help),
            ));
        } else {
            let help = match error {
                Some(why) => alert(why.into(), None),
                // A paste that filled the form says that it was whole.
                None if ui.recover_host.is_some() => {
                    dim(if prefs::get().delu_vault_origin.trim().is_empty() {
                        "Server address, Library ID and key found."
                    } else {
                        "Library ID and key found."
                    })
                }
                None => dim("Paste all the text from your recovery file."),
            };
            let page = paste_box(
                "delu-rec-page",
                &ui.delu_page,
                ui.recover_host.clone(),
                paste,
                clear,
            );
            body.push(labelled(box_label("Recovery key"), page, Some(help)));
        }
        if !known {
            let swap = if by_hand {
                link("delu-rec-by-paste", "Paste it instead")
            } else {
                link("delu-rec-by-hand", "I have it on paper")
            };
            body.push(
                at_start(swap.on_click(
                    cx.listener(move |w, _, _, cx| w.dsync_recover_by_hand(!by_hand, cx)),
                ))
                .into_any_element(),
            );
        }
        body.push(
            dim("Your key is used only on this device and isn\u{2019}t stored.").into_any_element(),
        );
        let ready = self.dsync_recover_ready(cx);
        body.push(self.dsync_delete_offer(ready, cx));
        let busy = cx.global::<SyncUi>().busy;
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: self.dsync_folder_lines(self.sync_library_root()),
            title: TITLE.into(),
            description: None,
            careful: false,
            body,
            action: Some(
                Button::primary("delu-rec-go")
                    .debug_name("delu-rec-go")
                    .label("Restore")
                    .disabled(busy || !ready)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_submit(cx))),
            ),
        }
    }

    /// Who stays; while a delete runs, only the way to keep the copy.
    fn dsync_recover_choose(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let err_el = ui
            .delu_error
            .clone()
            .map(|err| alert(err.into(), None).into_any_element());
        let busy = ui.busy;
        let found = ui.found.clone().unwrap_or(Recoverable {
            devices: None,
            deleting: None,
        });
        // A delete is running: keeping the copy comes first, and signs nobody
        // out. Choosing devices is the step after.
        if let Some(deleting) = found.deleting {
            let date = super::model::day_of(deleting.purge_after_ms, crate::time::local_offset());
            let mut body = vec![
                alert(super::model::opening_keeps_it(&date).into(), None).into_any_element(),
                self.dsync_delete_offer(true, cx),
            ];
            body.extend(err_el);
            return SheetContent {
                track: None,
                wide: false,
                stays: false,
                pinned: None,
                title: TITLE.into(),
                description: None,
                careful: false,
                body,
                action: Some(
                    Button::primary("delu-rec-keep-copy")
                        .debug_name("delu-rec-keep-copy")
                        .label("Keep the synced copy")
                        .disabled(busy)
                        .on_click(cx.listener(|w, _, _, cx| w.dsync_keep_copy(cx))),
                ),
            };
        }
        let mut body = Vec::new();
        if ui.kept_copy {
            body.push(ink(super::model::COPY_KEPT).into_any_element());
        }
        match &found.devices {
            None => body.push(
                ink("The list of devices cannot be read, so every device is signed out. Add yours again afterwards.")
                    .into_any_element(),
            ),
            Some(devices) if devices.is_empty() => {
                body.push(ink("No other device is listed.").into_any_element());
            }
            Some(devices) => {
                let kept = ui.keep.clone();
                for device in devices {
                    body.push(keep_row(device, kept.contains(&device.fingerprint), cx));
                }
            }
        }
        body.push(self.dsync_delete_offer(true, cx));
        body.extend(err_el);
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: self.dsync_folder_lines(self.sync_library_root()),
            title: "Keep these devices".into(),
            description: Some(
                "Tick the devices that are yours and with you. The rest are signed out. Nothing on them is deleted."
                    .into(),
            ),
            careful: false,
            body,
            action: Some(
                Button::primary("delu-rec-keep")
                    .debug_name("delu-rec-keep")
                    .label("Recover")
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_confirm(cx))),
            ),
        }
    }

    /// The date of a delete with the key, before the press.
    fn dsync_recover_delete_step(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let date = super::model::day_of(
            ui.delete_at.unwrap_or_else(grace_from_now),
            crate::time::local_offset(),
        );
        let library = ui.delu_vault.read(cx).text.clone();
        let mut body = vec![
            ink(super::model::key_delete_sentence(&date)).into_any_element(),
            dim(super::model::which_library(
                &prefs::get().delu_host(),
                &library,
            ))
            .into_any_element(),
        ];
        body.extend(
            ui.delu_error
                .clone()
                .map(|err| alert(err.into(), None).into_any_element()),
        );
        let busy = ui.busy;
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: None,
            title: "Delete the synced copy?".into(),
            description: None,
            careful: true,
            body,
            action: Some(
                Button::destructive("delu-rec-delete-go")
                    .debug_name("delu-rec-delete-go")
                    .label("Delete the copy")
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_key_delete(cx))),
            ),
        }
    }

    /// What the sheet's Library ID and recovery key boxes hold; says of a key
    /// that does not read.
    fn dsync_typed_key(&mut self, cx: &mut Context<Self>) -> Option<(VaultId, RecoveryKey)> {
        let ui = cx.global::<SyncUi>();
        let Ok(vault_id) = parse_vault_id(&ui.delu_vault.read(cx).text) else {
            return None;
        };
        let Ok(recovery_key) = RecoveryKey::parse(&ui.delu_recovery.read(cx).text) else {
            let ui = cx.global_mut::<SyncUi>();
            ui.delu_error = Some(MISTYPED_KEY.to_owned());
            ui.recover_phase = RecoverPhase::Failed;
            cx.notify();
            return None;
        };
        Some((vault_id, recovery_key))
    }

    /// Opens the synced copy far enough to list its devices. Changes nothing.
    pub(crate) fn dsync_recover_submit(&mut self, cx: &mut Context<Self>) {
        // Opening the old copy would tie this library to it again.
        if cx.global::<SyncUi>().old_copy.is_some() {
            if self.dsync_recover_ready(cx) {
                self.dsync_recover_delete_begin(cx);
            }
            return;
        }
        if cx.global::<SyncUi>().busy
            || !self.dsync_recover_ready(cx)
            || !self.dsync_server_ready(cx)
        {
            return;
        }
        let Some((vault_id, recovery_key)) = self.dsync_typed_key(cx) else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.recover_phase = RecoverPhase::Working;
        ui.delu_error = None;
        ui.found = None;
        ui.keep.clear();
        ui.kept_copy = false;
        ui.working_says = None;
        ui.poll_gen += 1;
        let stamp = ui.poll_gen;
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
                    config,
                    &mut rng,
                )?;
                client.look(vault_id, &recovery_key).await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                // Left with Cancel: neither what was found nor its error is taken.
                if ui.poll_gen != stamp {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(found) => {
                        ui.found = Some(found);
                        ui.recover_phase = RecoverPhase::Choose;
                    }
                    Err(e) => {
                        ui.recover_phase = RecoverPhase::Failed;
                        ui.delu_error = Some(says(Doing::Recovering, &e));
                        if !w.dsync_delete_answered_gone(&e, vault_id, cx) {
                            w.dsync_recover_type_again(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// "No library with that ID" about the copy a running delete is taking: the delete is over,
    /// so the sheet goes and the page shows the ways on. False for any other answer.
    fn dsync_delete_answered_gone(
        &mut self,
        error: &ClientError,
        vault_id: VaultId,
        cx: &mut Context<Self>,
    ) -> bool {
        if !no_such_library(error)
            || prefs::get().delu_vault_id != vault_id.to_string()
            || !self.dsync_end_delete(true, cx)
        {
            return false;
        }
        self.dsync_close_sheet(cx);
        true
    }

    /// After a refusal the keys go back to the box that was typed or pasted into.
    fn dsync_recover_type_again(&mut self, cx: &mut Context<Self>) {
        let known = self.dsync_recover_known(cx);
        let ui = cx.global_mut::<SyncUi>();
        let keyed = known || ui.recover_by_hand || ui.old_copy.is_some();
        ui.focus_box = Some(if keyed {
            ui.delu_recovery.clone()
        } else {
            ui.delu_page.clone()
        });
    }

    /// Recovers, keeping the ticked devices.
    pub(crate) fn dsync_recover_confirm(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let Some((vault_id, recovery_key)) = self.dsync_typed_key(cx) else {
            return;
        };
        // The folder the key was used for, not the one shown when the answer lands.
        let root = self.sync_library_root();
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.recover_phase = RecoverPhase::Working;
        ui.delu_error = None;
        // The entries of the ticked devices: what the new key is wrapped to.
        let stays: Vec<_> = ui
            .found
            .as_ref()
            .and_then(|found| found.devices.as_ref())
            .into_iter()
            .flatten()
            .filter(|device| ui.keep.contains(&device.fingerprint))
            .filter_map(|device| device.entry.clone())
            .collect();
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
                    config,
                    &mut rng,
                )?;
                client.recover(vault_id, &recovery_key, &stays).await
            })
            .await;
            let _ = this.update(cx, |w, cx| match result {
                Ok(session) => {
                    // What stopped the device this was is over.
                    w.dsync_turn_off(cx);
                    // M5: bind the vault, then consent before the first round.
                    let recovery_f = {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        ui.found = None;
                        ui.recover_host = None;
                        ui.delu_recovery.clone()
                    };
                    recovery_f.update(cx, |f, cx| f.set_text("", cx));
                    let origin = prefs::get().delu_server_origin();
                    let releaser = w.dsync_releaser(cx);
                    let mut half = None;
                    let _ = prefs::update(|q| {
                        if let Some(r) = &root {
                            q.delu_root = r.to_string_lossy().into_owned();
                        }
                        q.delu_vault_id = session.vault_id.to_string();
                        q.delu_vault_origin = origin;
                        q.delu_last_sync_secs = 0;
                        q.delu_enabled = false;
                        q.delu_consent_pending = 2;
                        q.delu_starting_over.clear();
                        q.delu_deleting = false;
                        q.delu_delete_at = 0;
                        q.delu_delete_by_key = false;
                        q.delu_newer_missing = session.newer_missing;
                        half = super::setup_ui::end_half(q);
                    });
                    if let Some(half) = half {
                        releaser.release(half, cx);
                    }
                    w.dsync_ask_first_sync(2, cx);
                }
                Err(e) => {
                    let ui = cx.global_mut::<SyncUi>();
                    ui.busy = false;
                    let why = says(Doing::Recovering, &e);
                    ui.recover_phase = RecoverPhase::Failed;
                    ui.delu_error = Some(why);
                    w.dsync_recover_type_again(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Checks the key and asks the server for the date, then shows what a delete does. Reads
    /// no list and changes nothing.
    fn dsync_recover_delete_begin(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy || !self.dsync_server_ready(cx) {
            return;
        }
        let Some((vault_id, recovery_key)) = self.dsync_typed_key(cx) else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.recover_phase = RecoverPhase::Working;
        ui.working_says = Some(CHECKING_KEY);
        ui.delu_error = None;
        ui.delete_at = None;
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
                    config,
                    &mut rng,
                )?;
                client.recovery_delete_date(vault_id, &recovery_key).await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                // The sheet was closed while the server answered.
                if ui.sheet != DeluSheet::Recover || ui.recover_phase != RecoverPhase::Working {
                    return;
                }
                match result {
                    Ok(at) => {
                        ui.delete_at = Some(at);
                        ui.recover_phase = RecoverPhase::Delete;
                    }
                    Err(e) if old_copy_is_gone(&e, vault_id) => w.dsync_old_copy_gone(cx),
                    Err(e) => {
                        ui.recover_phase = RecoverPhase::Failed;
                        let wrong = failure_of_client(&e, true) == DeluFailure::WrongRecoveryKey;
                        ui.delu_error = Some(if wrong && ui.old_copy.is_some() {
                            "This is not the old recovery key.".to_owned()
                        } else {
                            says(Doing::Recovering, &e)
                        });
                        if !w.dsync_delete_answered_gone(&e, vault_id, cx) {
                            w.dsync_recover_type_again(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// "Cancel" on the delete step goes back to the step it was opened from.
    pub(super) fn dsync_recover_delete_back(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.recover_phase = if ui.found.is_some() {
            RecoverPhase::Choose
        } else {
            RecoverPhase::Form
        };
        ui.delu_error = None;
        cx.notify();
    }

    /// Cancels the running delete with the recovery key. Nobody is signed out.
    fn dsync_keep_copy(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let Some((vault_id, recovery_key)) = self.dsync_typed_key(cx) else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.recover_phase = RecoverPhase::Working;
        ui.working_says = Some("Keeping the synced copy\u{2026}");
        ui.delu_error = None;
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
                    config,
                    &mut rng,
                )?;
                client.keep_with_recovery_key(vault_id, &recovery_key).await
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                // The server did it whether or not the sheet is still open.
                if result.is_ok() {
                    w.dsync_copy_kept(vault_id, cx);
                }
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                if ui.sheet != DeluSheet::Recover || ui.recover_phase != RecoverPhase::Working {
                    return;
                }
                if let Err(e) = &result
                    && w.dsync_delete_answered_gone(e, vault_id, cx)
                {
                    return;
                }
                let ui = cx.global_mut::<SyncUi>();
                ui.recover_phase = RecoverPhase::Choose;
                match result {
                    Ok(()) => {
                        ui.kept_copy = true;
                        if let Some(found) = ui.found.as_mut() {
                            found.deleting = None;
                        }
                    }
                    Err(e) => {
                        ui.delu_error = Some(says(Doing::Recovering, &e));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The delete of this library's copy is cancelled: nothing here says it any more.
    fn dsync_copy_kept(&mut self, vault_id: VaultId, cx: &mut Context<Self>) {
        let p = prefs::get();
        let stopped = matches!(self.dsync_stop(), Some(DeluFailure::VaultDeleting { .. }));
        if p.delu_vault_id != vault_id.to_string() || !(p.delu_deleting || stopped) {
            return;
        }
        let _ = prefs::update(|q| {
            q.delu_deleting = false;
            q.delu_delete_at = 0;
            q.delu_delete_by_key = false;
            q.delu_stop = None;
        });
        self.sync.native.delu_stopped = false;
        self.sync.native.delu_failed = None;
        self.sync_poke();
        cx.notify();
    }

    /// Deletes the synced copy with the recovery key: 7 days, and only the key cancels.
    fn dsync_key_delete(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let Some((vault_id, recovery_key)) = self.dsync_typed_key(cx) else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.delu_error = None;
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
                    config,
                    &mut rng,
                )?;
                client
                    .delete_with_recovery_key(vault_id, &recovery_key)
                    .await
            })
            .await;
            let _ = this.update(cx, |w, cx| match result {
                Ok(purge_after_ms) => {
                    let key = {
                        let ui = cx.global_mut::<SyncUi>();
                        ui.busy = false;
                        ui.found = None;
                        ui.sheet = DeluSheet::None;
                        ui.delu_recovery.clone()
                    };
                    key.update(cx, |f, cx| f.set_text("", cx));
                    let date = super::model::day_of(purge_after_ms, crate::time::local_offset());
                    w.show_toast(
                        &format!("The synced copy is gone on {date}. Your notes are still here."),
                        cx,
                    );
                    let gone = vault_id.to_string();
                    let p = prefs::get();
                    if p.delu_old_copy == gone {
                        let _ = prefs::update(|q| q.delu_old_copy.clear());
                    }
                    // Where it is this library's copy, the round says it too. With
                    // Delu Sync off or stopped no round runs, so the date is saved here.
                    if p.delu_vault_id == gone {
                        if p.delu_enabled && w.dsync_stop().is_none() {
                            w.dsync_run(cx);
                        } else {
                            w.dsync_turn_off(cx);
                            let _ = prefs::update(|q| {
                                q.delu_deleting = true;
                                q.delu_delete_at = purge_after_ms;
                                q.delu_delete_by_key = true;
                                q.delu_stop = None;
                            });
                        }
                    }
                    cx.notify();
                }
                Err(e) => {
                    let ui = cx.global_mut::<SyncUi>();
                    ui.busy = false;
                    if old_copy_is_gone(&e, vault_id) {
                        w.dsync_old_copy_gone(cx);
                        return;
                    }
                    if w.dsync_delete_answered_gone(&e, vault_id, cx) {
                        return;
                    }
                    let ui = cx.global_mut::<SyncUi>();
                    ui.delu_error = Some(says(Doing::Recovering, &e));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The server holds no old copy: that counts as deleted.
    fn dsync_old_copy_gone(&mut self, cx: &mut Context<Self>) {
        let _ = prefs::update(|q| q.delu_old_copy.clear());
        self.dsync_close_sheet(cx);
        self.show_toast("The old synced copy is already gone.", cx);
    }

    /// Asks the server what date a delete made now would have, once the key
    /// typed for "Start over" reads. A wrong key is said on the press.
    fn dsync_start_over_date(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.delete_at = None;
        ui.delu_error = None;
        let field = ui.delu_recovery.clone();
        cx.notify();
        let text = field.read(cx).text.clone();
        let (Ok(vault_id), Ok(key)) = (
            prefs::get().delu_vault_id.parse::<VaultId>(),
            RecoveryKey::parse(&text),
        ) else {
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            let date = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                client.recovery_delete_date(vault_id, &key).await
            })
            .await;
            let _ = this.update(cx, |_, cx| {
                let ui = cx.global::<SyncUi>();
                // Only for the key still in the box.
                if ui.sheet != DeluSheet::StartOver || ui.delu_recovery.read(cx).text != text {
                    return;
                }
                cx.global_mut::<SyncUi>().delete_at = date.ok();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn dsync_print_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let html = page_on_screen(cx, |page| page.html());
        let view = crate::printing::parent_of(window);
        cx.spawn_in(window, async move |this, cx| {
            let res = crate::printing::run(
                html,
                "Delupad recovery page".to_owned(),
                crate::printing::Job::Print,
                view,
                cx,
            )
            .await;
            let _ = this.update(cx, |w, cx| match res {
                Ok(true) => w.dsync_key_kept("Printed".to_owned(), cx),
                Ok(false) => {}
                Err(e) => w.show_toast_kind(crate::ui::ToastKind::Error, &e, cx),
            });
        })
        .detach();
    }

    pub(super) fn dsync_save_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = page_on_screen(cx, |page| page.file());
        let ui = cx.global::<SyncUi>();
        let name = super::setup_ui::key_file_name(ui.starting_over);
        // The panel does not hold the window: the key on screen may be another by then.
        let library = ui.recovery_library.clone();
        let place = crate::save::ask(name, cx);
        cx.spawn_in(window, async move |this, cx| {
            let place = match place.await {
                Ok(Some(place)) => place,
                Ok(None) => return,
                Err(e) => {
                    log::warn!("recovery page: the save screen did not open: {e:#}");
                    let _ = this.update(cx, |w, cx| {
                        w.show_toast_kind(
                            crate::ui::ToastKind::Error,
                            crate::save::not_opened(),
                            cx,
                        )
                    });
                    return;
                }
            };
            let folder = place
                .local()
                .parent()
                .and_then(|p| p.file_name())
                .map(|name| name.to_string_lossy().into_owned());
            let written = off_ui!(cx, async move {
                let path = place.local().to_path_buf();
                delu_doc::vfs::write(&path, text)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                }
                place.finish()
            })
            .await;
            let _ = this.update(cx, |w, cx| match written {
                // Where it was put, said on the sheet. A phone's picker names no folder.
                Ok(_) if cx.global::<SyncUi>().recovery_library == library => w.dsync_key_kept(
                    folder
                        .filter(|_| !super::setup_ui::on_a_phone_system())
                        .map_or_else(|| "Saved".to_owned(), |f| format!("Saved in {f}")),
                    cx,
                ),
                Ok(_) => {}
                Err(e) => {
                    log::warn!("recovery page not saved: {e:#}");
                    w.show_toast_kind(
                        crate::ui::ToastKind::Error,
                        "That file could not be saved",
                        cx,
                    )
                }
            });
        })
        .detach();
    }
}
