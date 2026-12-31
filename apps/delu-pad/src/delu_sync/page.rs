//! Settings › Sync once this library has a synced copy: what sync is doing, the devices and
//! the server (docs/spec/sync-settings.md, slices 7 and 8). Before that the page is
//! `setup_ui::off_page`. One code path for desktop and phone.

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::dsync::{DeluFailure, EngineCall, ServerDevice, fingerprint_display};
use super::dsync_ui::delete_day;
use super::model::CardLine;
use super::not_syncing::{Step, said, steps};
use super::notice::NOT_SYNCING;
use super::pictures::{self, Scene};
use super::prefs;
use super::ui::{DeluSheet, SyncUi};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::Button;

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
                | DeluFailure::VaultDeleting { .. }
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
/// The box for this device's name: wide enough for "Apple Virtual Machine 1". A longer
/// name ends in "…".
const NAME_BOX: f32 = 200.;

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

/// A row with a sentence or more and one button: on a phone the words take the full width and
/// the button goes under them.
fn long_row(title: &'static str, desc: SharedString, button: impl IntoElement) -> AnyElement {
    crate::settings::row_under(title, Some(desc), button, "sync-row-title").into_any_element()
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

/// The second device is in: both hold the same note. It stays until the page is left.
fn device_in(name: SharedString) -> AnyElement {
    let title = SharedString::from(format!("{name} is connected"));
    div()
        .w_full()
        .debug_selector(|| "delu-device-in".into())
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(pictures::scene(
            Scene::In(name),
            super::setup_ui::on_a_phone_system(),
        ))
        .child(
            div()
                .id("delu-device-in-said")
                .role(Role::Status)
                .aria_label(title.clone())
                .text_size(px(13.))
                .font_weight(FontWeight::BOLD)
                .text_color(delu::color(Token::Ink))
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(delu::color(Token::Ink2))
                .child("Your notes now sync between your devices."),
        )
        .into_any_element()
}

/// The controls at the end of a row, side by side, wrapping when there are several.
fn controls() -> Div {
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(px(12.))
        .max_w(px(320.))
}

/// The "Not syncing" row: the title with its warning sign, the reason, what to press, and the
/// switch, which keeps the top right whatever else is in the row. A phone puts the buttons
/// under the words, which beside them would be a narrow column, and the switch then ends the
/// title's line.
fn warning_row(words: String, buttons: Vec<AnyElement>, switch: Option<AnyElement>) -> AnyElement {
    let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
    let buttons = (!buttons.is_empty()).then(|| {
        controls()
            .min_w_0()
            .when(compact, |c| c.justify_start())
            .children(buttons)
    });
    let under = compact && buttons.is_some();
    let (on_title, at_end) = if compact {
        (switch, None)
    } else {
        (None, switch)
    };
    // Beside the buttons, not among them, and as tall as one of them: when they wrap, the
    // switch stays on their first line.
    let at_end = at_end.map(|switch| {
        div()
            .flex_none()
            .h(px(crate::design::geo().button_sm_h))
            .flex()
            .items_center()
            .child(switch)
    });
    let end = (buttons.is_some() || at_end.is_some()).then(|| {
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .max_w_full()
            .children(buttons)
            .children(at_end)
    });
    div()
        .w_full()
        .child(
            crate::design::Item::new(NOT_SYNCING)
                .warning(true)
                .title_debug_selector("sync-row-title")
                .description(Some(words))
                .px(px(0.))
                .py(px(7.))
                .min_h(px(44.))
                .title_end(on_title)
                .stacked(under)
                .children(end),
        )
        .into_any_element()
}

impl Workspace {
    /// Whether the devices of a synced copy are listed for this library: the box for this
    /// device's name is then the first of them.
    pub(super) fn dsync_names_device(&self) -> bool {
        if super::gate::dsync_off() {
            return false;
        }
        let p = prefs::get();
        let on_here = self
            .sync_library_root()
            .is_some_and(|r| super::dsync_ui::enabled_for_root(&p, &r));
        on_here && member(self.dsync_stop().as_ref())
    }

    pub(crate) fn dsync_group(&self, cx: &mut Context<Self>) -> AnyElement {
        if super::gate::dsync_off() {
            // No live control is built while the gate holds.
            let row = super::ui::coming_soon_row("Delu Sync", super::ui::DELU_SYNC_SOON_DESC);
            return crate::settings::group("group-delu-sync", Some("Delu Sync"), vec![row])
                .into_any_element();
        }
        // A delete past its date leaves this device as it leaves the others. Put off: drawing
        // writes nothing.
        if self.dsync_delete_over() {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = this.update(cx, |w, cx| w.dsync_end_delete(false, cx));
            });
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
                rows.push(self.dsync_not_syncing_row(DeluFailure::VaultGone, None, cx));
            }
            rows.extend(said.map(|why| {
                crate::settings::row_named(why, None, div(), "sync-row-title").into_any_element()
            }));
            let library = super::setup_ui::folder_name(root.as_deref());
            return super::setup_ui::off_page(rows, &library, cx);
        }
        let deleting = p.delu_deleting && bound_here;
        let member = member(stop.as_ref());
        // Why sync is not going on: what waits for the person, else what the last round ran
        // into. A pause of the person's own says neither, while this device is still in.
        let why = if !on_here {
            stop.clone().filter(|why| *why == DeluFailure::VaultGone)
        } else if p.delu_paused && member {
            None
        } else {
            stop.clone()
                .or_else(|| self.sync.native.delu_failed.clone())
        };
        let syncing = on_here && !p.delu_paused && why.is_none();
        let mut groups = vec![self.dsync_state_group(on_here, deleting, stop.as_ref(), why, cx)];
        if on_here && stop == Some(DeluFailure::KeyLost) {
            groups.push(self.dsync_get_back_in_group(cx));
        }
        // Sync with one device does nothing for anybody: until a second one is in, adding it
        // is the step the page shows.
        let ui = cx.global::<SyncUi>();
        let alone = on_here
            && member
            && !deleting
            && ui.just_in.is_none()
            && matches!(ui.devices.as_slice(), [only] if only.is_own);
        // "Now sync between your devices" holds only while they do.
        if let Some(name) = ui.just_in.clone().filter(|_| syncing) {
            groups.insert(0, device_in(name));
        }
        if alone {
            let add = Button::primary("delu-add-device")
                .debug_name("delu-add-device")
                .sized(super::setup_ui::page_button())
                .label("Add\u{2026}")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_add_begin(cx)));
            let own = p.made().is_none();
            groups.push(pictures::path(3, own, add.into_any_element(), None));
        }
        if self.dsync_names_device() {
            groups.push(self.dsync_devices_group(alone, cx));
        }
        if bound_here {
            groups.push(if alone && !cx.global::<SyncUi>().server_shown {
                Self::dsync_server_row(cx)
            } else {
                self.dsync_server_group(member && !deleting, cx)
            });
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

    /// What sync is doing here, or why it is not going on.
    fn dsync_state_group(
        &self,
        on_here: bool,
        deleting: bool,
        stop: Option<&DeluFailure>,
        why: Option<DeluFailure>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = prefs::get();
        let member = member(stop);
        let mut rows: Vec<AnyElement> = Vec::new();
        // "Start over" with the recovery key has not deleted the old copy.
        let old_left = on_here && !p.delu_old_copy.is_empty();
        let unfinished = !p.delu_starting_over.is_empty();
        if deleting {
            rows.push(Self::dsync_deleting_row(cx));
        } else if on_here && (member || old_left) && unfinished {
            rows.push(self.dsync_unfinished_row(stop.is_some(), cx));
        } else if let Some(why) = why {
            // The switch, unless the row offers to turn sync off itself, or nothing here
            // can be on.
            let switch = (why != DeluFailure::KeyLost && !steps(&why).contains(&Step::TurnOff))
                .then_some(on_here);
            let row = self.dsync_not_syncing_row(why, switch, cx);
            // The sign beside a note goes to it.
            rows.push(match stop {
                Some(_) => self.dsync_stop_anchor(row, cx),
                None => row,
            });
        } else {
            rows.push(self.dsync_switch_row(on_here, cx));
            // The files the last round could not take, one line each.
            if on_here && !p.delu_paused {
                let lines = self.sync.native.delu_skips.iter();
                rows.extend(lines.filter_map(super::model::skip_line).map(|line| {
                    crate::settings::row_named(line, None, div(), "sync-skip-line")
                        .into_any_element()
                }));
            }
        }
        // Beside the row above, which says how sync goes on the new copy.
        if old_left && !unfinished {
            rows.push(buttons_row(
                "The old synced copy is still on the server.".to_owned(),
                None,
                vec![Self::dsync_old_copy_button(cx)],
            ));
        }
        if on_here && member && !deleting && p.delu_newer_missing {
            rows.push(long_row(
                "Opened in part",
                super::model::NEWER_MISSING.into(),
                crate::settings::button("delu-part-start-over", "Make a new copy\u{2026}")
                    .debug_name("delu-part-start-over")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_start_over_open(cx))),
            ));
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
        if on_here && member && !deleting {
            self.dsync_other_sync_rows(&mut rows, cx);
        }
        untitled("group-delu-sync", rows)
    }

    /// A delete that is running: when the copy goes, and the way back.
    fn dsync_deleting_row(cx: &mut Context<Self>) -> AnyElement {
        let p = prefs::get();
        // A delete made with the recovery key is cancelled with it, on its sheet.
        let back = if p.delu_delete_by_key {
            crate::settings::button("delu-deleting-use-key", "Restore\u{2026}")
                .debug_name("delu-deleting-use-key")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_open(cx)))
        } else {
            crate::settings::button("delu-cancel-delete", "Keep the copy")
                .debug_name("delu-cancel-delete")
                .disabled(cx.global::<SyncUi>().busy)
                .on_click(cx.listener(|w, _, _, cx| w.dsync_turn_on_begin(cx)))
        };
        long_row(
            "The synced copy is being deleted",
            format!(
                "Gone for good on {}. {} Nothing syncs now. Your notes stay on your devices.",
                delete_day(&p),
                super::model::who_can_cancel(p.delu_delete_by_key)
            )
            .into(),
            back,
        )
    }

    fn dsync_old_copy_button(cx: &mut Context<Self>) -> AnyElement {
        crate::settings::button("delu-old-copy-delete", "Delete the old copy\u{2026}")
            .debug_name("delu-old-copy-delete")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_old_copy_delete(cx)))
            .into_any_element()
    }

    /// The switch for this device's sync.
    fn dsync_switch(on: bool, cx: &mut Context<Self>) -> AnyElement {
        crate::settings::switch_labeled("delu-sync-enabled", on, "Sync this library")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_toggle(cx)))
            .into_any_element()
    }

    /// "Sync this library": when it last synced, and the switch for this device.
    fn dsync_switch_row(&self, on_here: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs::get();
        let n = &self.sync.native;
        let desc: SharedString = if !on_here {
            "Off on this device. Nothing is sent or fetched. Your other devices go on syncing."
                .into()
        } else if p.delu_paused {
            "Paused on this device. Nothing is sent from here.".into()
        } else if n.delu_running || n.delu_waiting {
            match n.delu_shown {
                Some(at) => format!(
                    "Syncing\u{2026} {} of {} files",
                    crate::loading::grouped(at.done),
                    crate::loading::grouped(at.total)
                )
                .into(),
                None => "Syncing\u{2026}".into(),
            }
        } else if p.delu_last_sync_secs > 0 {
            super::model::synced_words(
                &super::model::ago_secs(super::ui::now_secs_pub(), p.delu_last_sync_secs),
                n.delu_skips.len(),
            )
            .into()
        } else {
            "Not synced yet".into()
        };
        let busy = n.delu_running || self.git_running();
        let run = on_here.then(|| {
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
        let control = controls()
            .children(run)
            .child(Self::dsync_switch(on_here, cx));
        super::ui::row_pub("Sync this library", desc, control)
    }

    /// "Not syncing", with the reason and what helps. `switch` is the switch's state, when
    /// the row has one.
    fn dsync_not_syncing_row(
        &self,
        why: DeluFailure,
        switch: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = said(
            &why,
            &self.sync.native.delu_returned,
            Self::dsync_until_quit(cx),
        );
        // On a full server a new copy is what clears it: the words say "Start".
        let full = why == DeluFailure::ServerFull;
        let buttons: Vec<AnyElement> = steps(&why)
            .iter()
            .map(|&step| {
                let words = if full && step == Step::NewCopy {
                    "Start a new copy\u{2026}"
                } else {
                    step.words()
                };
                self.dsync_step_button(step, words, cx)
            })
            .collect();
        warning_row(words, buttons, switch.map(|on| Self::dsync_switch(on, cx)))
    }

    /// A new copy that was started and not finished.
    fn dsync_unfinished_row(&self, stopped: bool, cx: &mut Context<Self>) -> AnyElement {
        // With the recovery key the new copy may be made and the old one not yet deleted:
        // finishing and deleting are then two presses.
        let old_left = !prefs::get().delu_old_copy.is_empty();
        let finish = crate::settings::button("delu-start-over-finish", "Finish\u{2026}")
            .debug_name("delu-start-over-finish")
            .on_click(cx.listener(move |w, _, _, cx| {
                if old_left {
                    w.dsync_old_copy_finish(cx);
                } else {
                    w.dsync_start_over_open(cx);
                }
            }));
        let mut buttons = vec![finish.into_any_element()];
        let words = if old_left {
            buttons.push(Self::dsync_old_copy_button(cx));
            "The new copy was not finished, and the old one is still on the server. Your notes here are unchanged."
        } else {
            "The new copy was not finished. Your notes here are unchanged."
        };
        let row = warning_row(
            words.to_owned(),
            buttons,
            Some(Self::dsync_switch(true, cx)),
        );
        if stopped {
            self.dsync_stop_anchor(row, cx)
        } else {
            row
        }
    }

    /// The button for one next step.
    fn dsync_step_button(
        &self,
        step: Step,
        words: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = self.sync.native.delu_running || self.git_running();
        let waits = match step {
            Step::TryNow
            | Step::TryAgain
            | Step::NewCopy
            | Step::NewCopyByKey
            | Step::Restore
            | Step::DeleteEverywhere => running,
            // A merge removes and sends, so it waits for a removal to end too.
            Step::Merge => running || cx.global::<SyncUi>().busy,
            Step::KeepCopy => cx.global::<SyncUi>().busy,
            Step::Join | Step::UseKey | Step::OpenKey | Step::TurnOff => false,
        };
        crate::settings::button(step.id(), words)
            .debug_name(step.id())
            .disabled(waits)
            .on_click(cx.listener(move |w, _, _, cx| w.dsync_step(step, cx)))
            .into_any_element()
    }

    fn dsync_step(&mut self, step: Step, cx: &mut Context<Self>) {
        Self::dsync_ask_again(cx);
        match step {
            Step::TryNow | Step::TryAgain => self.dsync_run_now(cx),
            // Opening a sheet changes nothing: what stopped sync stands until a join or a
            // restore goes through.
            Step::Join => self.dsync_join_open(cx),
            Step::UseKey | Step::OpenKey => self.dsync_recover_open(cx),
            Step::KeepCopy => self.dsync_cancel_delete(cx),
            Step::TurnOff => {
                let removed = self.dsync_stop() == Some(DeluFailure::Revoked);
                self.dsync_turn_off(cx);
                // A removed device is not tied to the copy any more: it starts as a new one,
                // with nothing of that copy to delete.
                if removed {
                    let _ = prefs::update(super::dsync::clear_dead_vault_binding);
                }
            }
            Step::Merge => self.dsync_server_went_back(EngineCall::Merge, cx),
            Step::NewCopy => self.dsync_start_over_open(cx),
            Step::NewCopyByKey => self.dsync_key_start_over_open(cx),
            Step::Restore => self.dsync_restore_mass(cx),
            Step::DeleteEverywhere => {
                self.sync.native.delu_allow_mass_next = true;
                self.dsync_run(cx);
            }
        }
    }

    /// The other ways back for a device with no key.
    fn dsync_get_back_in_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let ways = [
            (
                "Another device still syncs",
                "Join again with an invite from it.",
                Step::Join,
            ),
            (
                "Lost your devices",
                "Restore your notes with your recovery key.",
                Step::UseKey,
            ),
            (
                "Leave sync off here",
                "Your other devices go on syncing.",
                Step::TurnOff,
            ),
        ];
        let rows = ways
            .into_iter()
            .map(|(title, desc, step)| {
                super::ui::row_pub(title, desc, self.dsync_step_button(step, step.words(), cx))
            })
            .collect();
        crate::settings::group("group-delu-back", Some("Get back in"), rows).into_any_element()
    }

    /// Another thing writes this folder too: git sync, or another sync tool.
    fn dsync_other_sync_rows(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let p = prefs::get();
        let git_also_on = self
            .sync_library_root()
            .is_some_and(|r| super::dsync_ui::git_on_for(&p, &r));
        let external = self.delu_external_signals();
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

    /// The devices of the synced copy, the way to add another, and their safety codes.
    fn dsync_devices_group(&self, alone: bool, cx: &mut Context<Self>) -> AnyElement {
        let ui = cx.global::<SyncUi>();
        let devices = ui.devices.clone();
        let codes = ui.codes_shown;
        // The join sheet draws this field itself.
        let name = super::dsync_ui::page_field(
            "delu-device",
            &ui.device,
            NAME_BOX,
            ui.sheet == DeluSheet::Join,
            cx,
        );
        // As wide on a phone too, beside its words.
        let name = div()
            .w(px(NAME_BOX))
            .a11y_field("Name of this device")
            .child(name);
        let own = devices.iter().find(|d| d.is_own);
        let mut rows = vec![
            div()
                .w_full()
                .debug_selector(|| "sync-device-name".into())
                .child(device_row("This device", own, codes, name))
                .into_any_element(),
        ];
        for device in devices.iter().filter(|d| !d.is_own) {
            let title: SharedString = if device.name.is_empty() {
                "A device".into()
            } else {
                device.name.clone().into()
            };
            let target = device.clone();
            let name = format!("delu-remove-device-{}", device.fingerprint);
            let button = crate::settings::button(name.clone(), "Remove\u{2026}").on_click(
                cx.listener(move |w, _, _, cx| {
                    let ui = cx.global_mut::<SyncUi>();
                    ui.remove_target = Some(target.clone());
                    ui.remove_unlisted = None;
                    ui.sheet = DeluSheet::RemoveDevice;
                    ui.delu_error = None;
                    w.dsync_remove_check(cx);
                    cx.notify();
                }),
            );
            // One name a row, so a test can press the one it means.
            let remove = div().debug_selector(move || name).child(button);
            rows.push(device_row(title, Some(device), codes, remove));
        }
        if alone {
            return crate::settings::group("group-delu-devices", Some("Devices"), rows)
                .into_any_element();
        }
        rows.push(super::ui::row_pub(
            "Add another device",
            "An Android phone or another computer.",
            crate::settings::button("delu-add-device", "Add\u{2026}")
                .debug_name("delu-add-device")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_add_begin(cx))),
        ));
        rows.push(super::ui::row_pub(
            "Safety codes",
            "Compare them to verify a device.",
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
        // What Delupad made at Cloudflare it can also change, in a build that signs in there.
        let made = super::setup_ui::cloudflare_offered() && prefs::get().made().is_some();
        let ui = cx.global::<SyncUi>();
        let newer = made && ui.server_update;
        // Without a keyring the password goes when the app quits, and the note of it stays.
        let stored = prefs::get().password_stored() && !Self::dsync_until_quit(cx);
        let mut rows = Vec::new();
        if newer {
            rows.push(super::ui::row_pub(
                "Server update available",
                "Your notes and devices aren\u{2019}t affected.",
                crate::settings::button("delu-cf-update", "Update\u{2026}")
                    .debug_name("delu-cf-update")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_update_open(cx))),
            ));
        }
        rows.push(super::ui::row_pub(
            "Address",
            prefs::get().delu_server_origin(),
            div(),
        ));
        if stored || made {
            let words = if stored {
                "Stored on this device. You only need it to sync another library."
            } else {
                "You only need it to sync another library."
            };
            let reset = made.then(|| {
                crate::settings::button("delu-cf-reset", "Reset\u{2026}")
                    .debug_name("delu-cf-reset")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_reset_open(cx)))
            });
            rows.push(super::ui::row_pub(
                "Setup password",
                words,
                div().children(reset),
            ));
        }
        if can_delete {
            rows.push(super::ui::row_pub(
                "Synced copy",
                "Delete it from the server. Your notes stay on your devices.",
                crate::settings::button("delu-delete-vault", "Delete\u{2026}")
                    .debug_name("delu-delete-vault")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_delete_open(cx))),
            ));
        }
        if made {
            rows.push(super::ui::row_pub(
                "Remove from Cloudflare",
                "Delete the server and everything synced to it. Your notes stay on your devices.",
                crate::settings::button("delu-cf-remove", "Remove\u{2026}")
                    .debug_name("delu-cf-remove")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_remove_open(cx))),
            ));
        }
        crate::settings::group("group-delu-server", Some("Your sync server"), rows)
            .into_any_element()
    }

    /// The server's own settings behind one row, while they are nothing to touch.
    fn dsync_server_row(cx: &mut Context<Self>) -> AnyElement {
        let made = super::setup_ui::cloudflare_offered() && prefs::get().made().is_some();
        let row = super::ui::row_pub(
            "Your sync server",
            if made {
                "Address, setup password and removal."
            } else {
                "Address and setup password."
            },
            crate::settings::button("delu-server-show", "Show")
                .debug_name("delu-server-show")
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.global_mut::<SyncUi>().server_shown = true;
                    cx.notify();
                })),
        );
        untitled("group-delu-server", vec![row])
    }
}
