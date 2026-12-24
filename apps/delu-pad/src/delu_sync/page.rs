//! Settings › Sync once this library has a synced copy: what sync is doing, the devices and
//! the server (docs/spec/sync-settings.md, slice 7). Before that the page is
//! `setup_ui::off_page`. One code path for desktop and phone.

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::dsync::{DeluFailure, EngineCall, ServerDevice, fingerprint_display};
use super::model::CardLine;
use super::prefs;
use super::ui::{DeluSheet, SyncUi};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize};

/// Whether this device is still a member of its synced copy, as far as what stopped sync says.
fn member(stop: Option<&DeluFailure>) -> bool {
    !matches!(
        stop,
        Some(
            DeluFailure::Revoked
                | DeluFailure::KeyLost
                | DeluFailure::UnknownDevice
                | DeluFailure::LeftOut
                | DeluFailure::NewSigner
                | DeluFailure::VaultGone
                | DeluFailure::VaultDeleting
        )
    )
}

/// When a device was added, where the device list says.
fn added(device: &ServerDevice) -> Option<SharedString> {
    device
        .added_ms
        .map(|ms| crate::ui::when(ms / 1000))
        .filter(|when| !when.is_empty())
        .map(|when| format!("Added {when}").into())
}

/// One device: its name, when it was added, its safety code while codes are shown, and what
/// there is to do with it.
fn device_row(
    title: impl Into<SharedString>,
    device: Option<&ServerDevice>,
    codes: bool,
    control: impl IntoElement,
) -> AnyElement {
    let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    let code = device
        .filter(|_| codes)
        .map(|d| SharedString::from(fingerprint_display(&d.fingerprint)));
    div()
        .w_full()
        .child(
            crate::design::Item::new(title)
                .title_debug_selector("sync-row-title")
                .description(device.and_then(added))
                .code(code)
                .px(px(0.))
                .py(px(7.))
                .min_h(px(44.))
                .when(compact, |i| i.flex_wrap())
                .child(control),
        )
        .into_any_element()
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

/// A row with more than one thing to press, or one that says why syncing stopped. A phone puts
/// the buttons under the words: beside them, they would squeeze them into a narrow column. They
/// stay inside the row, so each is still read as the row's title first.
fn buttons_row(title: String, desc: Option<SharedString>, buttons: Vec<AnyElement>) -> AnyElement {
    let column = div().flex().flex_col().gap(px(6.)).children(buttons);
    let column = if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
        column.items_start()
    } else {
        column.items_end()
    };
    crate::settings::row_under(title, desc, column, "sync-row-title").into_any_element()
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

/// The page's untitled first group, under its own hairline.
fn untitled(id: &'static str, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(crate::design::Separator::new())
        .child(crate::settings::group(id, None, rows))
        .into_any_element()
}

impl Workspace {
    /// Whether the devices of a synced copy are listed for this library: the box for this
    /// device's name is then the first of them.
    pub(super) fn dsync_names_device(&self) -> bool {
        if super::gate::sync_off() {
            return false;
        }
        let p = prefs::get();
        let on_here = self
            .sync_library_root()
            .is_some_and(|r| super::dsync_ui::enabled_for_root(&p, &r));
        on_here && member(self.dsync_stop().as_ref())
    }

    pub(crate) fn dsync_group(&self, cx: &mut Context<Self>) -> AnyElement {
        if super::gate::sync_off() {
            // No live control is built while the gate holds.
            let row = super::ui::coming_soon_row("Delu Sync", super::ui::DELU_SYNC_SOON_DESC);
            return crate::settings::group("group-delu-sync", Some("Delu Sync"), vec![row])
                .into_any_element();
        }
        let p = prefs::get();
        let root = self.sync_library_root();
        let on_here = root
            .as_deref()
            .is_some_and(|r| super::dsync_ui::enabled_for_root(&p, r));
        let bound_here = !p.delu_vault_id.trim().is_empty()
            && root
                .as_deref()
                .is_some_and(|r| p.delu_root == r.to_string_lossy());
        // What waits for the person here; the sign outside Settings reads the
        // same record and scrolls to the first row below that it gets.
        let stop = self.dsync_stop();
        if !on_here && !bound_here {
            let ui = cx.global::<SyncUi>();
            let said = ui
                .delu_error
                .clone()
                .filter(|_| ui.sheet == DeluSheet::None);
            let mut rows = Vec::new();
            if stop == Some(DeluFailure::VaultGone) {
                rows.push(self.dsync_vault_gone_row(&p.delu_host(), cx));
            }
            rows.extend(said.map(|why| {
                crate::settings::row_named(why, None, div(), "sync-row-title").into_any_element()
            }));
            return super::setup_ui::off_page(rows, cx);
        }
        let deleting = p.delu_deleting && bound_here;
        let member = member(stop.as_ref());
        let mut groups = vec![self.dsync_state_group(on_here, deleting, stop.as_ref(), cx)];
        if self.dsync_names_device() {
            groups.push(self.dsync_devices_group(cx));
        }
        if bound_here {
            groups.push(self.dsync_server_group(member && !deleting, cx));
        }
        #[cfg(target_family = "wasm")]
        groups.push(
            super::dsync_ui::dim(
                "The site that serves Delupad can read your notes while this tab is open. Join this browser from a device you trust.",
            )
            .into_any_element(),
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(crate::design::geo().section_gap))
            .children(groups)
            .into_any_element()
    }

    /// What sync is doing here, and what stands in its way.
    fn dsync_state_group(
        &self,
        on_here: bool,
        deleting: bool,
        stop: Option<&DeluFailure>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = prefs::get();
        let mut rows: Vec<AnyElement> = Vec::new();
        if deleting {
            rows.push(super::ui::row_pub(
                "The synced copy is being deleted",
                "Gone for good within 7 days. Nothing syncs now. Your notes stay on your devices.",
                crate::settings::button("delu-cancel-delete", "Keep the copy")
                    .debug_name("delu-cancel-delete")
                    .disabled(cx.global::<SyncUi>().busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_on_begin(cx))),
            ));
        } else {
            rows.push(self.dsync_switch_row(on_here, stop, cx));
        }
        rows.extend(
            p.delu_line
                .as_ref()
                .filter(|_| on_here)
                .map(|line| card_line_row(line, cx)),
        );
        let ui = cx.global::<SyncUi>();
        if ui.sheet == DeluSheet::None
            && let Some(err) = &ui.delu_error
        {
            rows.push(
                crate::settings::row_named(err.clone(), None, div(), "sync-row-title")
                    .into_any_element(),
            );
        }
        if !on_here {
            // The synced copy went while sync was on: said until the person joins the new one
            // or keeps it off.
            if stop == Some(&DeluFailure::VaultGone) {
                rows.push(self.dsync_vault_gone_row(&p.delu_host(), cx));
            }
            return untitled("group-delu-sync", rows);
        }
        self.dsync_stop_rows(&mut rows, stop.cloned(), cx);
        untitled("group-delu-sync", rows)
    }

    /// "Sync this library": when it last synced, and the switch for this device.
    fn dsync_switch_row(
        &self,
        on_here: bool,
        stop: Option<&DeluFailure>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = prefs::get();
        // With no key nothing can sync, so nothing here reads as on.
        let syncing = on_here && stop != Some(&DeluFailure::KeyLost);
        let busy = self.sync.native.delu_running || self.git_running();
        let desc: SharedString = if !syncing {
            "Off on this device. Nothing is sent or fetched. Your other devices go on syncing."
                .into()
        } else if p.delu_paused {
            "Paused on this device. Nothing is sent from here.".into()
        } else if self.sync.native.delu_running {
            "Syncing\u{2026}".into()
        } else if let Some(why) = stop
            .map(|why| why.sentence(&p.delu_host()))
            .or_else(|| self.sync.native.delu_failed.clone())
        {
            why.into()
        } else if p.delu_last_sync_secs > 0 {
            format!(
                "Synced {}",
                super::model::ago_secs(super::ui::now_secs_pub(), p.delu_last_sync_secs)
            )
            .into()
        } else {
            "Not synced yet".into()
        };
        let run = syncing.then(|| {
            if p.delu_paused {
                crate::settings::button("delu-resume", "Resume")
                    .debug_name("delu-resume")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_resume(cx)))
            } else {
                crate::settings::button("delu-sync-now", "Sync now")
                    .debug_name("delu-sync-now")
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_run_now(cx)))
            }
        });
        let control = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(12.))
            .children(run)
            .child(
                crate::settings::switch_labeled("delu-sync-enabled", syncing, "Sync this library")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_toggle(cx))),
            );
        super::ui::row_pub("Sync this library", desc, control)
    }

    /// The rows under the switch for what stopped sync here, or could.
    fn dsync_stop_rows(
        &self,
        rows: &mut Vec<AnyElement>,
        stop: Option<DeluFailure>,
        cx: &mut Context<Self>,
    ) {
        let p = prefs::get();
        let host = p.delu_host();
        let root = self.sync_library_root();
        let git_also_on = root
            .as_deref()
            .is_some_and(|r| super::dsync_ui::git_on_for(&p, r));
        let external = self.delu_external_signals();
        let key_lost = stop == Some(DeluFailure::KeyLost);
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
            let row = buttons_row(
                DeluFailure::KeyLost.sentence(&host),
                None,
                vec![
                    add_again_button(cx),
                    recover.into_any_element(),
                    off.into_any_element(),
                ],
            );
            rows.push(self.dsync_stop_anchor(row, cx));
        } else {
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
                _ if !p.delu_starting_over.is_empty() => Some({
                    let finish =
                        crate::settings::button("delu-start-over-finish", "Finish starting over")
                            .debug_name("delu-start-over-finish")
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_start_over_open(cx)));
                    buttons_row(
                        "Start over did not finish. Your notes are unchanged.".to_owned(),
                        None,
                        vec![finish.into_any_element()],
                    )
                }),
                Some(DeluFailure::ServerWentBack) => Some(self.dsync_went_back_row(
                    &self.sync.native.delu_returned,
                    busy || p.delu_paused,
                    cx,
                )),
                Some(
                    why @ (DeluFailure::UnknownDevice
                    | DeluFailure::LeftOut
                    | DeluFailure::NewSigner),
                ) => Some(buttons_row(
                    why.sentence(&host),
                    None,
                    vec![add_again_button(cx)],
                )),
                _ => extra.map(|extra| {
                    buttons_row(
                        stop.as_ref()
                            .map(|why| why.sentence(&host))
                            .unwrap_or_default(),
                        None,
                        vec![extra],
                    )
                }),
            };
            // A removed device's own row, above, is the one the sign goes to.
            rows.extend(row.map(|row| match &stop {
                Some(why) if *why != DeluFailure::Revoked => self.dsync_stop_anchor(row, cx),
                _ => row,
            }));
            if let Some(DeluFailure::MassDeletePaused(gone)) = stop
                && !busy
            {
                let files = if gone == 1 {
                    "1 synced file is".to_owned()
                } else {
                    format!("{gone} synced files are")
                };
                rows.push(buttons_row(
                    "Delu Sync paused".to_owned(),
                    Some(format!("{files} gone from this folder. Nothing was deleted anywhere. Restore the synced copies, or confirm the deletions are intended.").into()),
                    vec![
                        crate::settings::button("delu-mass-intended", "These deletions are intended").debug_name("delu-mass-intended").on_click(cx.listener(|w, _, _, cx| {
                            w.sync.native.delu_allow_mass_next = true;
                            w.dsync_run(cx);
                        }))
                            .into_any_element(),
                        crate::settings::button("delu-mass-restore", "Restore from the synced copy").debug_name("delu-mass-restore").on_click(cx.listener(|w, _, _, cx| w.dsync_restore_mass(cx)))
                            .into_any_element(),
                    ],
                ));
            }
            if git_also_on && !p.delu_keep_both && !p.delu_paused {
                rows.push(buttons_row(
                    "Git sync is also on".to_owned(),
                    Some("Git sync and Delu Sync would both write to this library. Two syncs writing one folder can hurt notes, so one should pause here.".into()),
                    vec![
                        crate::settings::button("delu-keep-both", "Keep both on").debug_name("delu-keep-both").on_click(cx.listener(|w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_keep_both = true);
                            w.sync.native.delu_debounce.edited(crate::time::now_ms());
                            w.dsync_arm_retry(cx);
                            w.sync_poke();
                            cx.notify();
                        }))
                            .into_any_element(),
                        crate::settings::button("delu-pause-here", "Pause Delu Sync here").debug_name("delu-pause-here").on_click(cx.listener(|_w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_paused = true);
                            cx.notify();
                        }))
                            .into_any_element(),
                    ],
                ));
            } else if !external.is_empty() && !p.delu_paused {
                let words = external
                    .iter()
                    .map(|s| s.words())
                    .collect::<Vec<_>>()
                    .join("; ");
                rows.push(buttons_row(
                    "Another sync tool uses this folder".to_owned(),
                    Some(format!("{words}. Delu Sync would also write to this library. Two syncs writing one folder can hurt notes, so one should pause here.").into()),
                    vec![
                        crate::settings::button("delu-keep-external", "Keep both on").debug_name("delu-keep-external").on_click(cx.listener(|_w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_keep_external = true);
                            cx.notify();
                        }))
                            .into_any_element(),
                        crate::settings::button("delu-pause-here", "Pause Delu Sync here").debug_name("delu-pause-here").on_click(cx.listener(|_w, _, _, cx| {
                            let _ = prefs::update(|q| q.delu_paused = true);
                            cx.notify();
                        }))
                            .into_any_element(),
                    ],
                ));
            }
        }
    }

    /// The devices of the synced copy, the way to add another, and their safety codes.
    fn dsync_devices_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = cx.global::<SyncUi>();
        let devices = ui.devices.clone();
        let devices_row = ui.devices_row.clone();
        let codes = ui.codes_shown;
        // The join sheet draws this field itself.
        let name = super::dsync_ui::page_field(
            "delu-device",
            &ui.device,
            150.,
            ui.sheet == DeluSheet::Join,
            cx,
        );
        // 150 wide on a phone too, beside its words.
        let name = div()
            .w(px(150.))
            .a11y_field("Name of this device")
            .child(name);
        let own = devices.iter().find(|d| d.is_own);
        let mut rows = vec![
            div()
                .relative()
                .w_full()
                .debug_selector(|| "sync-device-name".into())
                .child(device_row("This device", own, codes, name))
                .child(
                    gpui::canvas(move |b, _, _| devices_row.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .into_any_element(),
        ];
        for device in devices.iter().filter(|d| !d.is_own) {
            let title: SharedString = if device.name.is_empty() {
                "A device".into()
            } else {
                device.name.clone().into()
            };
            let target = device.clone();
            let remove = crate::settings::button(
                format!("delu-remove-device-{}", device.fingerprint),
                "Remove\u{2026}",
            )
            .on_click(cx.listener(move |w, _, _, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.remove_target = Some(target.clone());
                ui.remove_unlisted = None;
                ui.sheet = DeluSheet::RemoveDevice;
                ui.delu_error = None;
                w.dsync_remove_check(cx);
                cx.notify();
            }));
            rows.push(device_row(title, Some(device), codes, remove));
        }
        rows.push(super::ui::row_pub(
            "Another phone or computer",
            "Have it beside you.",
            crate::settings::button("delu-add-device", "Add\u{2026}")
                .debug_name("delu-add-device")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_add_begin(cx))),
        ));
        rows.push(super::ui::row_pub(
            "Safety codes",
            "To check a device against its own screen.",
            crate::settings::button("delu-safety-codes", if codes { "Hide" } else { "Show" })
                .debug_name("delu-safety-codes")
                .on_click(cx.listener(|_, _, _, cx| {
                    let ui = cx.global_mut::<SyncUi>();
                    ui.codes_shown = !ui.codes_shown;
                    cx.notify();
                })),
        ));
        crate::settings::group("group-delu-devices", Some("Devices"), rows).into_any_element()
    }

    /// The server's address and, where this device can ask for it, deleting the copy there.
    fn dsync_server_group(&self, can_delete: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = vec![super::ui::row_pub(
            "Address",
            prefs::get().delu_server_origin(),
            div(),
        )];
        if can_delete {
            rows.push(super::ui::row_pub(
                "Synced copy",
                "Deleting it leaves your notes on every device.",
                crate::settings::button("delu-delete-vault", "Delete\u{2026}")
                    .debug_name("delu-delete-vault")
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.global_mut::<SyncUi>().sheet = DeluSheet::DeleteVault;
                        cx.notify();
                    })),
            ));
        }
        crate::settings::group("group-delu-server", Some("Your server"), rows).into_any_element()
    }

    /// The synced copy went while this device used it.
    fn dsync_vault_gone_row(&self, host: &str, cx: &mut Context<Self>) -> AnyElement {
        let off = crate::settings::button("delu-gone-off", "Turn Delu Sync off on this device")
            .debug_name("delu-gone-off")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_off(cx)));
        let row = buttons_row(
            DeluFailure::VaultGone.sentence(host),
            None,
            vec![add_again_button(cx), off.into_any_element()],
        );
        self.dsync_stop_anchor(row, cx)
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
        buttons_row(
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
}