//! "Connect Cloudflare" from the Sync page: each sheet and each ending, against the fake
//! Cloudflare on loopback (`delu_cloudflare::fake`). The engine runs on a thread of its own,
//! so these wait for what the screen says, never for a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use delu_cloudflare::fake::{Fake, OTHER, World, back, files, link_parts};
use delu_cloudflare::{Cloudflare, Why};
use delu_ports::{MemorySecretStore, PortError, PortFuture, SecretStore, SecretValue};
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

    fn key(&mut self, name: &'static str) {
        self.cx.simulate_keystrokes(name);
        let keystroke = gpui::Keystroke::parse(name).expect("a keystroke");
        self.cx.update(|window, cx| {
            window.dispatch_event(
                gpui::InputEvent::to_platform_input(gpui::KeyUpEvent { keystroke }),
                cx,
            );
        });
        self.cx.run_until_parked();
        draw(self.cx, &self.ws, (1100., 820.));
    }

    /// Whether the focus ring is drawn round `name`.
    fn ringed(&mut self, name: &'static str) -> bool {
        let ring = self.cx.debug_bounds("focus-ring");
        let control = self.cx.debug_bounds(name);
        ring.zip(control)
            .is_some_and(|(ring, control)| ring.contains(&control.center()))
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
    app.press("delu-rec-not-now");
    app.press("delu-start-again");
    let toasts = app.cx.update(|_, cx| crate::design::toast::titles(cx));
    let said = "Setup was reset. The server is still in your Cloudflare account.";
    assert!(toasts.iter().any(|t| t == said), "{toasts:?}");
    says(&app.heard(), &["Connect"]);
    assert!(prefs::get().delu_cf_worker.is_empty());
}

/// A keychain that refuses the server's setup password until it is allowed.
struct Refusing {
    inner: Arc<MemorySecretStore>,
    refuse: Arc<AtomicBool>,
}

impl SecretStore for Refusing {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        self.inner.get(key)
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        if self.refuse.load(Ordering::SeqCst) && key.starts_with("delu-creation-secret:") {
            return Box::pin(async { Err(PortError::Io("denied".into())) });
        }
        self.inner.set(key, value)
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.delete(key)
    }
}

#[gpui::test]
fn a_password_the_keychain_refuses_is_kept_and_saved_again(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    let refuse = Arc::new(AtomicBool::new(true));
    let store = Arc::new(Refusing {
        inner: app.secrets.clone(),
        refuse: refuse.clone(),
    });
    app.ws.update(app.cx, |w: &mut Workspace, _| {
        w.sync.native.delu_secrets = Some(store);
    });
    app.allow();
    app.until("Delupad couldn\u{2019}t save your server\u{2019}s setup password. Allow access to your keychain, then try again.");
    // Nothing says there is a server while its password is nowhere.
    assert!(prefs::get().delu_half.is_none());
    assert!(prefs::get().delu_server_own.is_empty());
    app.press("delu-cf-cancel");
    app.press("delu-set-up");
    says(&app.heard(), &["Try again"]);
    refuse.store(false, Ordering::SeqCst);
    app.press("delu-cf-save");
    app.until("Your sync server is ready");
    let server = prefs::server_name(&app.fake.base).expect("a name");
    let password = block_on(app.secrets.get(&format!("delu-creation-secret:{server}")))
        .expect("store")
        .expect("saved");
    assert_eq!(password.expose(), app.fake.world.lock().unwrap().secret);
    assert!(prefs::get().delu_half.is_some());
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
    // The window is closed while the server is made: the ending still lands.
    let App {
        ws,
        cx,
        fake,
        secrets,
    } = app;
    cx.update(|window, _| window.remove_window());
    drop(ws);
    let server = prefs::server_name(&fake.base).expect("a name");
    let key = format!("delu-creation-secret:{server}");
    for _ in 0..2000 {
        cx.run_until_parked();
        if block_on(secrets.get(&key)).expect("store").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(block_on(secrets.get(&key)).expect("store").is_some());
    assert_eq!(prefs::get().delu_cf_worker, "delupad-sync-2");
    assert_eq!(
        prefs::get().delu_half.map(|half| half.server),
        Some(fake.base.clone())
    );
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
            "The server didn\u{2019}t respond, so Delupad removed it. Your notes aren\u{2019}t affected.",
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

/// Every reason the engine has for no server, with and without something left behind, has its
/// sentence and its button. A new reason fails to compile here and in `Problem::of`.
#[gpui::test]
fn every_ending_says_why_and_offers_its_button(cx: &mut TestAppContext) {
    const LEFT: &str = "A server named \u{201c}delupad-sync\u{201d} may still be in your account. You can delete it on the Workers page.";
    const GO: &str = "Continue to Cloudflare";
    const WORKERS: &str = "Open Workers page";
    const FAILED: &str = "Cloudflare couldn\u{2019}t create the server. Nothing was charged.";
    let all = [
        Why::EmailNotConfirmed,
        Why::Cancelled,
        Why::Refused,
        Why::TimedOut,
        Why::PortBusy,
        Why::NoAccount,
        Why::NoWorkersName,
        Why::NameTaken,
        Why::NeverAnswered,
        Why::Offline,
        Why::Failed,
    ];
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    for why in all {
        for left in [None, Some("delupad-sync")] {
            let sentence = match why {
                Why::EmailNotConfirmed => {
                    "Cloudflare can\u{2019}t create a server until you confirm your email. Open the link it sent you, then continue."
                }
                // Cancelled here with nothing left: the sheet goes away.
                Why::Cancelled => "",
                Why::Refused if left.is_none() => {
                    "Cloudflare setup was cancelled. Nothing was changed."
                }
                Why::Refused | Why::Failed => FAILED,
                Why::TimedOut => "Setup timed out. Nothing was changed.",
                Why::PortBusy => {
                    "Delupad couldn\u{2019}t connect to your browser. Restart this device, then try again."
                }
                Why::NoAccount => {
                    "You didn\u{2019}t choose an account at Cloudflare. Continue, then choose one."
                }
                Why::NoWorkersName => {
                    "Your new account isn\u{2019}t ready for servers yet. Open the Workers page once, then continue."
                }
                Why::NameTaken => {
                    "This account has no free name for another sync server. Continue, then choose another account."
                }
                Why::NeverAnswered if left.is_none() => {
                    "The server didn\u{2019}t respond, so Delupad removed it. Your notes aren\u{2019}t affected."
                }
                Why::NeverAnswered => {
                    "The server didn\u{2019}t respond. Your notes aren\u{2019}t affected."
                }
                Why::Offline => {
                    "Delupad couldn\u{2019}t reach Cloudflare. Check your internet connection, then continue."
                }
            };
            app.ws.update(app.cx, |w: &mut Workspace, cx| {
                w.dsync_cf_end_for_test(why, left, cx);
            });
            if why == Why::Cancelled && left.is_none() {
                assert_eq!(app.sheet(), DeluSheet::None);
                continue;
            }
            let heard = app.heard();
            let button = match why {
                Why::PortBusy => "Try again",
                _ => GO,
            };
            let mut words = vec![button, "Cancel"];
            if !sentence.is_empty() {
                words.push(sentence);
            }
            if left.is_some() {
                words.push(LEFT);
            }
            if left.is_some() || why == Why::NoWorkersName {
                words.push(WORKERS);
            }
            says(&heard, &words);
        }
    }
}

/// A set-up whose server never answers, waiting on it.
fn waiting_on_a_server(cx: &mut TestAppContext, slow_after: Duration) -> App<'_> {
    let app = open(cx, true, |w| w.never_ready = true);
    let mut config = app.fake.config();
    config.slow_after = slow_after;
    let engine = Cloudflare::new(config, Some(files()));
    crate::delu_sync::cloudflare::set_for_test(Some(Arc::new(engine)));
    app
}

impl App<'_> {
    fn closed(&mut self) {
        for _ in 0..2000 {
            self.cx.run_until_parked();
            if self.sheet() == DeluSheet::None {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the sheet stayed: {:#?}", self.heard());
    }
}

#[gpui::test]
fn cancelling_is_said_until_what_was_made_is_removed(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = waiting_on_a_server(cx, Duration::from_secs(60));
    app.allow();
    app.until("Connecting to the server\u{2026}");
    // Cloudflare answers nothing while the world is held, so the removal cannot finish.
    let held = app.fake.world.clone();
    let held = held.lock().unwrap();
    app.press("delu-cf-cancel");
    let heard = app.heard();
    says(&heard, &["Cancelling\u{2026}"]);
    drop(held);
    app.closed();
    assert_eq!(app.fake.workers(), ["personal-site"]);
    assert!(prefs::get().delu_half.is_none());
}

#[gpui::test]
fn a_slow_address_is_said_to_be_slow(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = waiting_on_a_server(cx, Duration::from_millis(20));
    app.allow();
    app.until("This is taking longer than usual. Delupad will keep trying for up to 5 minutes.");
    app.press("delu-cf-cancel");
    app.closed();
}

/// Tab goes through the recovery key's sheet in the order it is read, and leaving it gives the
/// keys back to the button that opened it.
#[gpui::test]
fn tab_goes_through_a_sheet_and_leaving_returns_to_its_button(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let mut app = open(cx, true, |_| {});
    draw(app.cx, &app.ws, (1100., 820.));
    let mut tabs = 0;
    while !app.ringed("delu-set-up") {
        app.key("tab");
        tabs += 1;
        assert!(tabs < 60, "Tab never reaches Connect");
    }
    app.key("enter");
    assert_eq!(app.sheet(), DeluSheet::Cloudflare);
    // The keys start on the way out, so Tab goes on to the action and round again.
    let order = ["delu-cf-continue", "delu-cf-cancel"];
    draw(app.cx, &app.ws, (1100., 820.));
    for name in order.into_iter().chain(order) {
        app.key("tab");
        assert!(app.ringed(name), "Tab reaches {name}");
    }
    app.key("escape");
    assert_eq!(app.sheet(), DeluSheet::None);
    app.key("enter");
    assert_eq!(
        app.sheet(),
        DeluSheet::Cloudflare,
        "the keys were not given back"
    );
}
