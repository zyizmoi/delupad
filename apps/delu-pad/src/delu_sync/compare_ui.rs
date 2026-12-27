//! Comparing and the last step (docs/spec/sync-settings.md, slice 6; the
//! drawing is `design/mockup-sync-settings.html`): the safety code both devices
//! show before one is added, the ways to say no, and what a new device reads
//! before it sends anything.

use std::time::Duration;

use delu_crypt::{JoinPayload, PairContext, VaultId, device_fingerprint};
use delu_sync::client::{Client, ClientError, InviteEnd};
use gpui::*;

use super::dsync::{format_fingerprint, platform_random};
use super::dsync_ui::{dim, ink};
use super::invite_ui::waiting;
use super::prefs;
use super::setup_ui::{alert, facts};
use super::sheet::SheetContent;
use super::ui::{AddEnd, DeluSheet, SyncUi};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, Separator};

const BOTH_SHOW: &str = "Do both screens show this code?";

/// What the adding device says about an invite the server says has ended.
pub(super) fn add_end(why: InviteEnd) -> AddEnd {
    match why {
        InviteEnd::Digits => AddEnd::Digits,
        _ => AddEnd::Stopped,
    }
}

/// The safety code as both devices show it: four groups to a line at every
/// width, so the eye can go across from one screen to the other.
fn safety_code(fingerprint: &[u8; 16]) -> AnyElement {
    let code = format_fingerprint(fingerprint);
    let groups: Vec<&str> = code.split(' ').collect();
    let lines = groups.chunks(4).enumerate().map(|(line, groups)| {
        div().flex().justify_between().children((0..4).map(|i| {
            // A short group and a missing one keep their width, so the
            // columns hold.
            let group = groups.get(i).copied().unwrap_or_default();
            div()
                .debug_selector(move || format!("delu-code-{}", line * 4 + i))
                .flex_none()
                .child(format!("{group:\u{a0}<4}"))
        }))
    });
    div()
        .id("delu-safety-code")
        .debug_selector(|| "delu-safety-code".into())
        // A label is read out from its value, on Android and the Mac.
        .role(Role::Label)
        .aria_label(code.clone())
        .aria_value(code.clone())
        .w_full()
        .rounded(px(10.))
        .border_1()
        .border_color(delu::color(Token::Rule))
        .bg(crate::design::color::secondary())
        .p(px(16.))
        .child(
            div()
                .w_full()
                .max_w(px(252.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(8.))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(20.))
                .line_height(px(26.))
                .children(lines),
        )
        .into_any_element()
}

/// A paragraph with one run of it in bold.
fn with_bold(words: String, bold: std::ops::Range<usize>) -> AnyElement {
    let strong = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let words = SharedString::from(words);
    div()
        .id("delu-sheet-says")
        .role(Role::Label)
        .aria_label(words.clone())
        .aria_value(words.clone())
        .text_size(px(13.))
        .text_color(delu::color(Token::Ink))
        .child(StyledText::new(words).with_highlights([(bold, strong)]))
        .into_any_element()
}

/// One count of the notes on both sides, and what happens to them.
fn count(number: usize, what: &'static str) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(Separator::new())
        .child(
            div()
                .w_full()
                .flex()
                .gap(px(24.))
                .child(
                    div()
                        .flex_none()
                        .min_w(px(16.))
                        .font_family(crate::theme::MONO_FONT)
                        .font_weight(FontWeight(500.))
                        .text_size(px(13.))
                        .child(number.to_string()),
                )
                .child(ink(what).flex_1().min_w_0()),
        )
}

impl Workspace {
    /// The new device, while the other one decides.
    pub(super) fn dsync_compare_sheet(&self, fingerprint: &[u8; 16], err: &str) -> SheetContent {
        const WHAT: [&str; 3] = [
            "Look at your other device. If its code is the same, press ",
            "Same code, add it",
            " there. If it is different, press Cancel here.",
        ];
        let bold = WHAT[0].len()..WHAT[0].len() + WHAT[1].len();
        let mut body = vec![
            safety_code(fingerprint),
            with_bold(WHAT.concat(), bold),
            waiting("Waiting for your other device\u{2026}"),
        ];
        body.extend(
            (!err.is_empty()).then(|| alert(err.to_owned().into(), None).into_any_element()),
        );
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: None,
            title: BOTH_SHOW.into(),
            description: None,
            careful: false,
            body,
            action: None,
        }
    }

    /// The adding device, once the new one has asked: the only place a device
    /// is added.
    pub(super) fn dsync_approve_sheet(
        &self,
        payload: &JoinPayload,
        err: &str,
        cx: &mut Context<Self>,
    ) -> SheetContent {
        let name = if payload.device_name.is_empty() {
            "The new device"
        } else {
            &payload.device_name
        };
        let mut body = vec![
            safety_code(&device_fingerprint(&payload.ed_public)),
            with_bold(
                format!(
                    "{name} wants to join. Once added, it can read and change every note in this library."
                ),
                0..name.len(),
            ),
        ];
        body.extend(
            (!err.is_empty()).then(|| alert(err.to_owned().into(), None).into_any_element()),
        );
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            pinned: None,
            title: BOTH_SHOW.into(),
            description: None,
            careful: true,
            body,
            action: Some(
                Button::primary("delu-approve-go")
                    .debug_name("delu-approve-go")
                    .label("Same code, add it")
                    .disabled(cx.global::<SyncUi>().busy)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_approve(cx))),
            ),
        }
    }

    /// The last step of joining and of recovering: nothing is uploaded from
    /// this device before "Start syncing".
    pub(super) fn dsync_last_step_sheet(&self, err: &str, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let busy = ui.busy;
        let checking = ui.join_checking;
        let shared = ui
            .join_preview
            .and_then(|p| super::model::shared_notes(p.same, p.differ));
        let arriving = ui
            .join_preview
            .and_then(|p| super::model::arriving_notes(p.only_there));
        let notes = match shared {
            Some((head, counts)) => Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(ink(head))
                    .children(counts.into_iter().map(|(n, what)| count(n, what)))
                    .into_any_element(),
            ),
            None => checking.then(|| {
                dim("Comparing the notes here with the synced copy\u{2026}").into_any_element()
            }),
        };
        let mut body: Vec<AnyElement> = arriving
            .map(|words| ink(words).into_any_element())
            .into_iter()
            .chain(notes)
            .collect();
        body.push(facts(!prefs::get().delu_cf_worker.is_empty()).into_any_element());
        let counted = ui.join_preview.is_some();
        let after = ui.consent_return;
        body.extend(
            (!err.is_empty()).then(|| alert(err.to_owned().into(), None).into_any_element()),
        );
        body.extend((!counted && !checking && !err.is_empty()).then(|| {
            div()
                .flex()
                .child(
                    Button::outline("delu-consent-again")
                        .debug_name("delu-consent-again")
                        .label("Try again")
                        .on_click(
                            cx.listener(move |w, _, _, cx| w.dsync_ask_first_sync(after, cx)),
                        ),
                )
                .into_any_element()
        }));
        SheetContent {
            track: None,
            wide: false,
            stays: false,
            // Tied already: nothing is sent until the press.
            pinned: self.dsync_folder_lines(Some(prefs::get().delu_root.into())),
            title: "Start syncing on this device?".into(),
            description: None,
            careful: false,
            body,
            action: Some(
                Button::primary("delu-consent-yes")
                    .debug_name("delu-consent-yes")
                    .label("Start syncing")
                    // The counts are read before they can be agreed to.
                    .disabled(busy || !counted)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_consent_confirm(cx))),
            ),
        }
    }

    /// "They differ", and Cancel before that: the invite ends for both, and no
    /// key is sent.
    pub(super) fn dsync_add_leave(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        // After a lost answer the device may be in already: the server is asked.
        if std::mem::take(&mut ui.approve_unsure)
            && let Some(ctx) = ui.manual_ctx
        {
            self.dsync_add_leave_unsure(ctx, cx);
            return;
        }
        let ui = cx.global_mut::<SyncUi>();
        let ctx = ui.manual_ctx.take();
        ui.invite = None;
        ui.join_payload = None;
        ui.manual_approver = None;
        ui.manual_key = None;
        if let Some(ctx) = ctx {
            self.dsync_end_invite(ctx, InviteEnd::Refused, cx);
        }
        self.dsync_close_sheet(cx);
    }

    /// "They differ" when the answer to "Same code, add it" never came.
    fn dsync_add_leave_unsure(&mut self, ctx: PairContext, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.busy = true;
        ui.delu_error = None;
        let stamp = ui.poll_gen;
        let joiner = ui.join_payload.as_ref().map(|p| p.ed_public);
        let told = self.dsync_tell_end(ctx, InviteEnd::Refused, cx);
        cx.spawn(async move |this, cx| {
            // Whether the device is in, where the server can say.
            let added = match told.await {
                Ok(()) => Some(false),
                Err(ClientError::Rejected { code, .. }) if code == "invalid_state" => Some(true),
                // The invite is gone, taken with the key or run out.
                Err(ClientError::Rejected { code, .. })
                    if code == "not_found" || code == "gone" =>
                {
                    match this.update(cx, |w, cx| joiner.map(|j| w.dsync_listed(j, cx))) {
                        Ok(Some(listed)) => listed.await,
                        _ => None,
                    }
                }
                Err(_) => None,
            };
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                if ui.poll_gen != stamp {
                    return;
                }
                match added {
                    Some(false) => {
                        // Told already: the sheet just closes.
                        ui.manual_ctx = None;
                        w.dsync_add_leave(cx);
                    }
                    Some(true) => w.dsync_add_was_added(cx),
                    // The next press closes the sheet.
                    None => {
                        ui.join_payload = None;
                        ui.add_end = Some(AddEnd::MaybeAdded);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The invite is over or gone. The device list says whether the new device
    /// got in first; `otherwise` is what happened where it did not.
    pub(super) fn dsync_add_ended(&mut self, otherwise: AddEnd, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        let Some(joiner) = ui.join_payload.as_ref().map(|p| p.ed_public) else {
            return;
        };
        ui.busy = true;
        let stamp = ui.poll_gen;
        let listed = self.dsync_listed(joiner, cx);
        cx.spawn(async move |this, cx| {
            let listed = listed.await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.busy = false;
                if ui.poll_gen != stamp {
                    return;
                }
                if listed == Some(true) {
                    w.dsync_add_was_added(cx);
                    return;
                }
                ui.join_payload = None;
                ui.add_end = Some(listed.map_or(AddEnd::MaybeAdded, |_| otherwise));
                ui.delu_error = None;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Whether the server lists the device with `ed_public`; `None` where it
    /// cannot be asked.
    fn dsync_listed(&mut self, ed_public: [u8; 32], cx: &mut Context<Self>) -> Task<Option<bool>> {
        let vault_id = super::prefs::get().delu_vault_id.parse::<VaultId>().ok();
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |_, cx| {
            off_ui!(cx, async move {
                let vault_id = vault_id?;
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
                let devices =
                    super::dsync::list_devices(&ports, &session.identity, &config, vault_id)
                        .await
                        .ok()?;
                let wanted = delu_crypt::device_fingerprint_text(&ed_public);
                Some(devices.iter().any(|d| d.fingerprint == wanted))
            })
            .await
        })
    }

    /// The new device turns out to be in: said, and the list read again.
    pub(super) fn dsync_add_was_added(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.join_payload = None;
        ui.manual_approver = None;
        ui.manual_key = None;
        ui.approve_unsure = false;
        ui.add_end = Some(AddEnd::Added);
        ui.delu_error = None;
        self.dsync_refresh_devices(cx);
        cx.notify();
    }

    /// Tells the server this device's invite is over, for the other one to
    /// hear. A server from before that keeps it until it runs out.
    pub(super) fn dsync_end_invite(
        &mut self,
        ctx: PairContext,
        why: InviteEnd,
        cx: &mut Context<Self>,
    ) {
        let told = self.dsync_tell_end(ctx, why, cx);
        cx.spawn(async move |_, _| {
            let _ = told.await;
        })
        .detach();
    }

    /// The same, for a caller that needs the server's answer.
    fn dsync_tell_end(
        &mut self,
        ctx: PairContext,
        why: InviteEnd,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), ClientError>> {
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |_, cx| {
            off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                let session = client
                    .load_session(ctx.vault_id)
                    .await?
                    .ok_or(ClientError::BadResponse)?;
                if why == InviteEnd::Digits {
                    client.end_wrong_digits(&session, ctx).await
                } else {
                    client.refuse_invite(&session, ctx).await
                }
            })
            .await
        })
    }

    /// While the code is compared here, the new device may stop and the invite
    /// may run out: the question is then withdrawn.
    pub(super) fn dsync_add_watch(
        &mut self,
        ctx: PairContext,
        key: Vec<u8>,
        stamp: u64,
        cx: &mut Context<Self>,
    ) {
        let Ok(key) = <[u8; 32]>::try_from(key) else {
            return;
        };
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let config = self.dsync_config(None);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let state = this.update(cx, |_, cx| {
                    let ui = cx.global::<SyncUi>();
                    let asking = ui.poll_gen == stamp
                        && ui.sheet == DeluSheet::AddDevice
                        && ui.join_payload.is_some();
                    let late = crate::time::now_ms() as i64 > ui.pairing_expiry_ms;
                    (asking, ui.busy, late)
                });
                let Ok((true, busy, late)) = state else {
                    break;
                };
                if busy {
                    continue;
                }
                let end = if late {
                    Some(AddEnd::TimeUp)
                } else {
                    let (ports, secrets, config) = (ports.clone(), secrets.clone(), config.clone());
                    off_ui!(cx, async move {
                        let mut rng = platform_random();
                        let Ok(mut client) = Client::try_new(
                            ports.http.as_ref(),
                            secrets.as_ref(),
                            &ports.clock,
                            config,
                            &mut rng,
                        ) else {
                            return None;
                        };
                        let Ok(Some(session)) = client.load_session(ctx.vault_id).await else {
                            return None;
                        };
                        match client.poll_manual_join(&session, ctx, &key).await {
                            Err(ClientError::Ended(why)) => Some(add_end(why)),
                            _ => None,
                        }
                    })
                    .await
                };
                if let Some(end) = end {
                    let _ = this.update(cx, |w, cx| {
                        let ui = cx.global_mut::<SyncUi>();
                        if ui.poll_gen == stamp && !ui.busy {
                            // After a lost answer it may be in all the same.
                            if ui.approve_unsure {
                                w.dsync_add_ended(end, cx);
                                return;
                            }
                            ui.join_payload = None;
                            ui.add_end = Some(end);
                            ui.delu_error = None;
                            cx.notify();
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }
}
