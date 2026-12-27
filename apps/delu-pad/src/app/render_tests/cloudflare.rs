//! "Connect Cloudflare" from the Sync page: each sheet and each ending, against the fake
//! Cloudflare on loopback (`delu_cloudflare::fake`). The engine runs on a thread of its own,
//! so these wait for what the screen says, never for a time.

use std::sync::Arc;
use std::time::Duration;

use delu_cloudflare::Cloudflare;
use delu_cloudflare::fake::{Fake, OTHER, World, back, files, link_parts};
use delu_ports::{MemorySecretStore, SecretStore as _};
use futures::executor::block_on;
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext, point, px,
};

use super::a11y::{listen, said};
use super::dsync::{delu_prefs, press, serial_guard};
use super::{draw, open_files, open_page};
use crate::app::Workspace;
use crate::delu_sync::prefs;
use crate::delu_sync::ui::{DeluSheet, SyncUi};

struct App<'a> {
    ws: Entity<Workspace>,
    cx: &'a mut VisualTestContext,
    fake: Fake,
    secrets: Arc<MemorySecretStore>,
}

/// The Sync page of a device with no synced copy. `cloudflare`: this build offers it.
fn open(cx: &mut TestAppContext, cloudflare: bool, change: impl FnOnce(&mut World)) -> App<'_> {
    cx.executor().allow_parking();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    let fake = Fake::new(change);
    let engine = Cloudflare::new(fake.config(), cloudflare.then(files));
    crate::delu_sync::cloudflare::set_for_test(Some(Arc::new(engine)));
    let secrets = Arc::new(MemorySecretStore::new());
    ws.update(cx, |w: &mut Workspace, _| {
        w.sync.native.delu_secrets = Some(secrets.clone());
    });
    delu_prefs(false, &root);
    let _ = prefs::update(|p| p.delu_vault_id = String::new());
    open_page(&ws, cx, "sync", false);
    App {
        ws,
        cx,
        fake,
        secrets,
    }
}

impl App<'_> {
    fn heard(&mut self) -> Vec<String> {
        listen(self.cx, &self.ws, (1100., 2400.));
        said(self.cx).into_iter().map(|node| node.name).collect()
    }

    fn press(&mut self, name: &'static str) {
        press(self.cx, &self.ws, name);
    }

    fn sheet(&mut self) -> DeluSheet {
        self.cx.update(|_, cx| cx.global::<SyncUi>().sheet)
    }

    /// Waits for the engine's thread to bring `words` to the screen.
    fn until(&mut self, words: &str) -> Vec<String> {
        for _ in 0..2000 {
            self.cx.run_until_parked();
            let heard = self.heard();
            if heard.iter().any(|name| name == words) {
                return heard;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("never said {words:?}: {:#?}", self.heard());
    }

    /// Connect, then Continue to Cloudflare: the port and state the browser comes back with.
    fn browser(&mut self) -> (u16, String) {
        self.press("delu-set-up");
        self.press("delu-cf-continue");
        self.until("Continue in your browser");
        link_parts(&self.cx.opened_url().expect("the browser was opened"))
    }

    fn allow(&mut self) {
        let (port, state) = self.browser();
        let _ = back(port, &format!("code=the-code&state={state}"));
    }

    /// A press on the veil, away from the sheet.
    fn press_outside(&mut self) {
        self.cx
            .simulate_click(point(px(4.), px(4.)), Modifiers::none());
        self.cx.run_until_parked();
    }
}

fn says(heard: &[String], words: &[&str]) {
    for word in words {
        assert!(
            heard.iter().any(|name| name == word),
            "{word:?} in {heard:#?}"
        );
    }
}

#[gpui::test]
fn a_server_is_made_saved_and_its_key_shown(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    let page = app.heard();
    says(
        &page,
        &[
            "The same note on your computer and your phone. Your sync server between them is end-to-end encrypted",
            "Privacy and encryption",
        ],
    );
    app.press("delu-set-up");
    says(
        &app.heard(),
        &[
            "Connect your Cloudflare account",
            "Continue to Cloudflare",
            "Cancel",
        ],
    );
    app.press("delu-cf-continue");
    let waiting = app.until("Continue in your browser");
    says(&waiting, &["Open the page again", "Cancel"]);
    // A press outside does nothing while the browser is open.
    app.press_outside();
    assert_eq!(app.sheet(), DeluSheet::Cloudflare);
    let url = app.cx.opened_url().expect("the browser was opened");
    let (port, state) = link_parts(&url);
    let _ = back(port, &format!("code=the-code&state={state}"));
    let ready = app.until("Your sync server is ready");
    says(&ready, &["Not now", "Next"]);
    // Saved before anything more is asked.
    let p = prefs::get();
    assert_eq!(p.delu_server_own, app.fake.base);
    assert_eq!(p.delu_cf_worker, "delupad-sync");
    assert_eq!(p.delu_cf_account, "Mine");
    let server = prefs::server_name(&app.fake.base).expect("a name");
    let password = block_on(app.secrets.get(&format!("delu-creation-secret:{server}")))
        .expect("store")
        .expect("saved");
    assert_eq!(password.expose(), app.fake.world.lock().unwrap().secret);
    app.press("delu-cf-next");
    app.until("Save your recovery key");
    let key = app
        .cx
        .update(|_, cx| cx.global::<SyncUi>().recovery_text.clone());
    assert!(!key.is_empty());
    app.press("delu-rec-not-now");
    let page = app.heard();
    says(
        &page,
        &[
            "Done: Cloudflare connected. Your sync server is ready.",
            "Continue",
        ],
    );
    assert!(!format!("{:?}", prefs::get()).contains(&key));
    app.press("delu-continue");
    app.until("Save your recovery key");
    let again = app
        .cx
        .update(|_, cx| cx.global::<SyncUi>().recovery_text.clone());
    assert_eq!(again, key);
}

#[gpui::test]
fn cancel_pressed_at_cloudflare_comes_back_to_the_first_sheet(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    let (port, state) = app.browser();
    let _ = back(port, &format!("error=access_denied&state={state}"));
    let after = app.until("Cloudflare setup was cancelled. Nothing was changed.");
    says(
        &after,
        &["Connect your Cloudflare account", "Continue to Cloudflare"],
    );
    assert!(prefs::get().delu_half.is_none());
}

#[gpui::test]
fn cancel_while_the_browser_is_open_closes_the_sheet(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    app.browser();
    app.press("delu-cf-cancel");
    for _ in 0..2000 {
        app.cx.run_until_parked();
        if app.sheet() == DeluSheet::None {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.sheet(), DeluSheet::None);
    assert!(app.fake.log().is_empty(), "Cloudflare was asked");
}

#[gpui::test]
fn one_of_two_accounts_is_chosen(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |w| w.accounts.push((OTHER, "Work")));
    app.allow();
    let asked = app.until("Choose an account");
    says(&asked, &["Mine", "Work", "Cancel", "Next"]);
    app.press_outside();
    assert_eq!(app.sheet(), DeluSheet::Cloudflare);
    app.press("delu-cf-next");
    says(&app.heard(), &["Choose an account"]);
    app.press("delu-cf-choice Work");
    app.press("delu-cf-next");
    app.until("Your sync server is ready");
    assert_eq!(prefs::get().delu_cf_account, "Work");
}

#[gpui::test]
fn a_server_there_already_is_said_and_another_made(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |w| w.workers.push("delupad-sync".into()));
    app.allow();
    let asked = app.until("You already have a Delupad server");
    says(&asked, &["Join from that device", "Create another server"]);
    app.press("delu-cf-choice Create another server");
    app.press("delu-cf-next");
    app.until("Your sync server is ready");
    assert_eq!(prefs::get().delu_cf_worker, "delupad-sync-2");
}

#[gpui::test]
fn an_unconfirmed_email_is_said_and_can_be_tried_again(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |w| {
        w.unconfirmed = Some("PUT scripts/delupad-sync")
    });
    app.allow();
    let ended = app.until("Confirm your email");
    says(
        &ended,
        &[
            "Cloudflare can\u{2019}t create a server until you confirm your email. Open the link it sent you, then continue.",
            "Cancel",
            "Continue to Cloudflare",
        ],
    );
    app.press("delu-cf-continue");
    app.until("Continue in your browser");
    app.press("delu-cf-cancel");
}

#[gpui::test]
fn a_server_that_never_answers_is_removed_and_said(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |w| w.never_ready = true);
    app.allow();
    let slow = app.until("Setup didn\u{2019}t finish");
    says(
        &slow,
        &[
            "The server didn\u{2019}t respond, so Delupad removed it. Your notes and your Cloudflare account aren\u{2019}t affected.",
        ],
    );
    assert!(prefs::get().delu_half.is_none());
    assert_eq!(app.fake.workers(), ["personal-site"]);
}

#[gpui::test]
fn the_second_half_of_a_double_press_is_dropped(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    app.press("delu-set-up");
    draw(app.cx, &app.ws, (1100., 820.));
    let at = point(px(4.), px(4.));
    app.cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    app.cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    app.cx.run_until_parked();
    assert_eq!(
        app.sheet(),
        DeluSheet::Cloudflare,
        "a double press closed it"
    );
    app.press_outside();
    assert_eq!(
        app.sheet(),
        DeluSheet::None,
        "a single press outside closes it"
    );
}

#[gpui::test]
fn with_no_cloudflare_the_first_step_connects_a_server(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, false, |_| {});
    let page = app.heard();
    says(
        &page,
        &[
            "Connect your server. Its address, and its setup password if it asks.",
            "Connect\u{2026}",
        ],
    );
    assert!(
        !page.iter().any(|name| name.contains("Cloudflare")),
        "{page:#?}"
    );
    assert!(app.cx.debug_bounds("delu-own-server").is_none());
    app.press("delu-set-up");
    assert_eq!(app.sheet(), DeluSheet::Server);
    says(
        &app.heard(),
        &["Connect to your own server", "Address", "Next"],
    );
}

#[gpui::test]
fn a_phone_joins_from_a_computer_and_starts_nothing(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    crate::delu_sync::set_phone_for_test(Some(true));
    let mut app = open(cx, true, |_| {});
    let page = app.heard();
    crate::delu_sync::set_phone_for_test(None);
    says(
        &page,
        &[
            "Set up sync on your computer, in Settings \u{203a} Sync.",
            "Join\u{2026}",
            "Lost your devices, Restore\u{2026}",
        ],
    );
    assert!(app.cx.debug_bounds("delu-set-up").is_none());
}
