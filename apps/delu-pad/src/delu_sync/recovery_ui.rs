//! Getting back in with the recovery key (docs/spec/sync-settings.md, slice
//! 4; the drawing is `design/mockup-sync-settings.html`): one paste of the
//! saved page, or its three lines by hand, and the file and the print the
//! page is kept as. A device that still knows its server and library asks for
//! the key only.

use delu_crypt::RecoveryKey;
use delu_sync::client::Client;
use gpui::*;

use super::dsync::{id_says, parse_vault_id, platform_random};
use super::dsync_ui::{dim, ink, sheet_server_box};
use super::invite_ui::{Doing, at_start, button_box, link, paste_box, paste_button, says};
use super::prefs;
use super::recovery_page::{self, Fault, MISTYPED_KEY, Mistyped, NOT_A_PAGE, Page};
use super::setup_ui::{alert, box_alert, box_label, in_fours};
use super::sheet::{SheetContent, labelled, sheet_box};
use super::ui::{DeluSheet, RecoverPhase, SyncUi};
use crate::app::Workspace;
use crate::design::Button;
use crate::input::TextField;

const TITLE: &str = "Open the synced copy with your key";
/// Longer than a key is, however it is written: a paste around one.
const MORE_THAN_A_KEY: usize = 40;

/// Puts one part of a paste into its box. A part that reads wrong empties it,
/// so nothing older stands in for it; one that was not there leaves it.
fn put(field: &Entity<TextField>, part: Result<String, Fault>, cx: &mut Context<Workspace>) {
    match part {
        Ok(value) => field.update(cx, |f, cx| f.set_text(&value, cx)),
        Err(Fault::Wrong) => field.update(cx, |f, cx| f.set_text("", cx)),
        Err(Fault::Missing) => {}
    }
}

/// The page of the key on screen, as `write` sets it out.
fn page_on_screen(cx: &App, write: fn(&Page<'_>) -> String) -> String {
    let ui = cx.global::<SyncUi>();
    let server = prefs::get().delu_server_origin();
    write(&Page {
        server: &server,
        library: &ui.recovery_library,
        key: &ui.recovery_text,
    })
}

impl Workspace {
    /// Whether this device still knows which server and library the key opens,
    /// for the library that is open: another one takes a page of its own.
    fn dsync_recover_known(&self) -> bool {
        let p = prefs::get();
        !p.delu_vault_origin.trim().is_empty()
            && !p.delu_vault_id.trim().is_empty()
            && self
                .sync_library_root()
                .is_some_and(|root| p.delu_root == root.to_string_lossy())
    }

    pub(super) fn dsync_recover_open(&mut self, cx: &mut Context<Self>) {
        let known = self.dsync_recover_known();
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
        (self.dsync_recover_known() || ui.recover_by_hand || ui.recover_host.is_some())
            && server
            && parse_vault_id(&ui.delu_vault.read(cx).text).is_ok()
            && !ui.delu_recovery.read(cx).text.trim().is_empty()
    }

    /// Something was typed or pasted in a box of this sheet.
    pub(crate) fn dsync_recover_typed(&mut self, into: &Entity<TextField>, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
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
        let p = prefs::get();
        let bound = !p.delu_vault_origin.trim().is_empty();
        let known = self.dsync_recover_known();
        // A device keeps its one server, and a library the one it syncs with:
        // a page for another says which it is for and where it does open.
        let other_server = pasted.server.as_ref().ok().and_then(|server| {
            let name = prefs::server_name(server)?;
            (bound && Some(&name) != prefs::server_name(&p.delu_server_origin()).as_ref())
                .then_some(name)
        });
        let other_library = pasted
            .library
            .ok()
            .filter(|id| known && parse_vault_id(&p.delu_vault_id).ok() != Some(*id));
        let refused = match (other_server, other_library) {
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
        let known = self.dsync_recover_known();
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

    /// The paste box, or the boxes by hand; the key's alone where the rest is
    /// known.
    pub(super) fn dsync_recover_sheet(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        if cx.global::<SyncUi>().recover_phase == RecoverPhase::Working {
            return SheetContent {
                step: None,
                pinned: None,
                title: TITLE.into(),
                description: None,
                careful: false,
                body: vec![
                    ink("Opening the synced copy\u{2026}").into_any_element(),
                    dim("\u{2713} Recovery key checked on this device").into_any_element(),
                    dim(format!(
                        "Downloading encrypted notes from {}",
                        prefs::get().delu_host()
                    ))
                    .into_any_element(),
                ],
                action: None,
            };
        }
        let paste = paste_button("delu-rec-paste", Workspace::dsync_recover_pasted, cx);
        let clear = crate::settings::button("delu-rec-clear", "Clear")
            .debug_name("delu-rec-clear")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_clear(cx)));
        let known = self.dsync_recover_known();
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
                None => dim("Paste the whole text of your recovery file."),
            };
            let page = paste_box(
                "delu-rec-page",
                &ui.delu_page,
                ui.recover_host.clone(),
                paste,
                clear,
            );
            body.push(labelled(box_label("What you saved"), page, Some(help)));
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
            dim("The key stays on this device and is not kept afterwards.").into_any_element(),
        );
        let ready = self.dsync_recover_ready(cx);
        let busy = cx.global::<SyncUi>().busy;
        SheetContent {
            step: None,
            pinned: self.dsync_folder_lines(self.sync_library_root()),
            title: TITLE.into(),
            description: None,
            careful: false,
            body,
            action: Some(
                Button::primary("delu-rec-go")
                    .debug_name("delu-rec-go")
                    .label("Open")
                    .disabled(busy || !ready)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_submit(cx))),
            ),
        }
    }

    pub(crate) fn dsync_recover_submit(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy
            || !self.dsync_recover_ready(cx)
            || !self.dsync_server_ready(cx)
        {
            return;
        }
        let ui = cx.global::<SyncUi>();
        let Ok(vault_id) = parse_vault_id(&ui.delu_vault.read(cx).text) else {
            return;
        };
        let Ok(recovery_key) = RecoveryKey::parse(&ui.delu_recovery.read(cx).text) else {
            let ui = cx.global_mut::<SyncUi>();
            ui.delu_error = Some(MISTYPED_KEY.to_owned());
            ui.recover_phase = RecoverPhase::Failed;
            cx.notify();
            return;
        };
        let root = self.sync_library_root();
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.recover_phase = RecoverPhase::Working;
        ui.delu_error = None;
        ui.poll_gen += 1;
        let stamp = ui.poll_gen;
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
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                // Left with Cancel: neither the copy nor its error is taken.
                if ui.poll_gen != stamp {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(session) => {
                        // M5: bind the vault, then consent before the first round.
                        ui.recover_host = None;
                        let recovery_f = ui.delu_recovery.clone();
                        recovery_f.update(cx, |f, cx| f.set_text("", cx));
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
                        ui.recover_phase = RecoverPhase::Failed;
                        ui.delu_error = Some(says(Doing::Recovering, &e));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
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
            let _ = this.update(cx, |w, cx| {
                if let Err(e) = res {
                    w.show_toast_kind(crate::ui::ToastKind::Error, &e, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn dsync_save_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = page_on_screen(cx, |page| page.file());
        let place = crate::save::ask("delu-recovery-key.txt", cx);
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
                Ok(_) => w.show_toast("Recovery page saved. Keep it somewhere safe.", cx),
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
