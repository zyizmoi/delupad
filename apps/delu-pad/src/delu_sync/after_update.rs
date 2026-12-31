//! An ad-hoc signed Mac build is a new app to the keychain: after an update, reading the sync
//! entry brings up a password question. So a build that has not read it yet does not read it
//! by itself: a card says what is coming, and a press does the read.
//!
//! All of it is here, to be removed once the packages are properly signed: [`Gate`], the card,
//! [`SyncPrefs::delu_key_build`](super::prefs::SyncPrefs) and the words of [`owed`].

use gpui::*;

use super::prefs;
use crate::app::Workspace;
#[cfg(not(target_family = "wasm"))]
use crate::delu_theme::{self as delu, Token};
#[cfg(not(target_family = "wasm"))]
use crate::design::{Button, ButtonSize};

/// The row's words beside Try now while this build still has to ask.
pub(super) const ROW: &str = "Delupad was updated. To go on syncing, your Mac will ask for your password. Choose Always Allow and it won\u{2019}t ask again until the next update.";

const TITLE: &str = "Delupad was updated";
const BODY: &str = "To go on syncing, your Mac will ask for your password. Choose Always Allow and it won\u{2019}t ask again until the next update.";

#[cfg(test)]
thread_local! {
    static TEST_MAC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes one test thread behave as on a Mac, or not. A test is off by default.
#[cfg(test)]
pub(crate) fn set_for_test(mac: bool) {
    TEST_MAC.with(|c| c.set(mac));
}

/// Only a Mac asks about each new build.
fn asks() -> bool {
    #[cfg(test)]
    return TEST_MAC.with(std::cell::Cell::get);
    #[cfg(not(test))]
    cfg!(target_os = "macos")
}

/// Whether a library here syncs and this build has not yet read or written its keys.
pub(super) fn owed() -> bool {
    if !asks() {
        return false;
    }
    let p = prefs::get();
    !p.delu_vault_id.trim().is_empty() && p.delu_key_build != crate::buildinfo::display()
}

#[cfg(not(target_family = "wasm"))]
pub(super) use gate::Gate;

#[cfg(not(target_family = "wasm"))]
mod gate {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    use delu_ports::{PortError, PortFuture, SecretStore, SecretValue};

    use super::{asks, owed, prefs};

    /// The sync keychain, holding back the read of a library's entry until a press.
    pub(crate) struct Gate {
        inner: Arc<dyn SecretStore + Send + Sync>,
        held: AtomicBool,
        /// The card was closed in this run.
        closed: AtomicBool,
    }

    /// The entry that holds what a synced device needs (docs/spec/sync-protocol.md).
    fn is_entry(key: &str) -> bool {
        key.starts_with("delu-sync/") && key.ends_with("/device")
    }

    /// This build has read or written the entry: the Mac knows it now, or has been asked.
    fn remember() {
        let build = crate::buildinfo::display();
        if asks()
            && prefs::get().delu_key_build != build
            && let Err(e) = prefs::update(|p| p.delu_key_build = build)
        {
            crate::logging::write(&format!("[delu-sync] build not remembered: {e}"));
        }
    }

    impl Gate {
        pub(crate) fn new(inner: Arc<dyn SecretStore + Send + Sync>) -> Self {
            Self {
                inner,
                held: AtomicBool::new(owed()),
                closed: AtomicBool::new(false),
            }
        }

        /// The person pressed something that reads the keys.
        pub(crate) fn release(&self) {
            self.held.store(false, SeqCst);
        }

        /// "Not now": the card goes, the hold stays.
        pub(crate) fn close(&self) {
            self.closed.store(true, SeqCst);
        }

        /// Whether the card is to be shown.
        pub(crate) fn asking(&self) -> bool {
            self.held.load(SeqCst) && !self.closed.load(SeqCst)
        }
    }

    impl SecretStore for Gate {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
            Box::pin(async move {
                if !is_entry(key) {
                    return self.inner.get(key).await;
                }
                if self.held.load(SeqCst) {
                    return Err(PortError::Locked(
                        "waits for a press after an update".into(),
                    ));
                }
                let got = self.inner.get(key).await;
                if matches!(got, Ok(Some(_))) {
                    remember();
                }
                got
            })
        }

        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> PortFuture<'a, Result<(), PortError>> {
            Box::pin(async move {
                let done = self.inner.set(key, value).await;
                if is_entry(key) && done.is_ok() {
                    // Set up, joined or restored here: nothing is left to ask about.
                    self.release();
                    remember();
                }
                done
            })
        }

        fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
            self.inner.delete(key)
        }
    }
}

impl Workspace {
    /// The card at the foot of the sidebar that goes before the Mac's password question.
    pub(crate) fn dsync_update_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
            None
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let secrets = super::native::shared_secrets_if_opened(cx)?;
            // Not `dsync_effective_root`: the round this hold refused has stopped sync.
            let p = prefs::get();
            let on = !super::gate::dsync_off()
                && !p.delu_paused
                && !p.delu_vault_id.trim().is_empty()
                && self
                    .sync_library_root()
                    .is_some_and(|root| super::dsync_ui::enabled_for_root(&p, &root));
            if !on || !secrets.gate().is_some_and(Gate::asking) {
                return None;
            }
            let close = Button::ghost("delu-updated-close")
                .sized(ButtonSize::Sm)
                .icon("x")
                .aria_label("Not now")
                .debug_name("delu-updated-close")
                .on_click(cx.listener(|_, _, _, cx| {
                    if let Some(gate) = super::native::shared_secrets_if_opened(cx)
                        .as_ref()
                        .and_then(|s| s.gate())
                    {
                        gate.close();
                    }
                    cx.refresh_windows();
                }));
            let head = div()
                .flex()
                .items_start()
                .gap(px(4.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h(px(28.))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .line_height(relative(1.4))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(TITLE),
                )
                .child(close);
            let body = div()
                .id("delu-updated-body")
                .role(Role::Label)
                .aria_label(BODY)
                .pr(px(4.))
                .text_size(px(12.5))
                .line_height(relative(1.4))
                .text_color(delu::color(Token::Ink2))
                .child(BODY);
            let go = div().mt(px(8.)).flex().child(
                Button::primary("delu-updated-continue")
                    .sized(ButtonSize::Sm)
                    .label("Continue")
                    .debug_name("delu-updated-continue")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.dsync_run_now(cx);
                        cx.refresh_windows();
                    })),
            );
            Some(
                crate::design::Card::new("delu-updated-card")
                    .debug_selector(|| "delu-updated-card".into())
                    .role(Role::Group)
                    .aria_label(TITLE)
                    .flex_none()
                    .m(px(8.))
                    .pl(px(12.))
                    .pr(px(8.))
                    .pt(px(8.))
                    .pb(px(10.))
                    .child(head)
                    .child(body)
                    .child(go)
                    .into_any_element(),
            )
        }
    }
}
