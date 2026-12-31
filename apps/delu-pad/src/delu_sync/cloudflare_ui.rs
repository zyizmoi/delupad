//! The sheets of "Connect Cloudflare" (design/mockup-sync-cloudflare.html): before the
//! browser, while it is open, while the server is made, what Cloudflare asks, the ready server
//! and every way it can end. The set-up itself is `delu_cloudflare`; this module shows its
//! states and answers them.

use delu_cloudflare::{Account, Change, Ended, Server, Setup, State, Target, WORKERS_PAGE, Why};
use delu_ports::SecretValue;
use futures::StreamExt as _;
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::dsync::creation_secret_key;
use super::dsync_ui::{dim, ink};
use super::invite_ui::link;
use super::pictures::{self, Scene};
use super::prefs;
use super::setup_ui::{
    Releaser, alert, box_label, compact, facts, folder_name, keep_password, more, note_half,
};
use super::sheet::{SheetContent, WayOut, labelled, sheet_box};
use super::ui::{DeluSheet, SyncUi};
use crate::app::Workspace;

type Secrets = std::sync::Arc<dyn delu_ports::SecretStore + Send + Sync>;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, Radio};

/// Whether this build can set a server up at Cloudflare.
pub(super) fn offered() -> bool {
    super::cloudflare::available()
}

/// What the sheet shows.
#[derive(Debug, Default)]
enum Stage {
    /// What is about to happen; `cancelled` when Cancel was pressed at Cloudflare.
    #[default]
    Before,
    Cancelled,
    /// The browser is open at this address.
    Waiting(String),
    Choose(Vec<Account>, Option<usize>),
    /// `picked`: use the server that is there (`true`) or make another.
    Exists {
        account: String,
        next: &'static str,
        picked: Option<bool>,
    },
    /// What a change does, before the browser.
    Confirm(Change),
    /// A new setup password is being saved, before the server takes it; `failed`: the
    /// keychain refused.
    Keeping {
        address: String,
        password: SecretValue,
        failed: bool,
    },
    Creating,
    Connecting,
    Slow,
    /// The server is made and its password is being saved; `failed`: the keychain refused.
    Saving {
        server: Box<Server>,
        library: String,
        failed: bool,
    },
    Ready,
    Ended {
        problem: Problem,
        left_behind: Option<&'static str>,
    },
}

/// Why there is no server, where the sheet says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Problem {
    Email,
    TimedOut,
    PortBusy,
    NoAccount,
    NoWorkersName,
    AccountFull,
    NameTaken,
    NeverAnswered,
    Offline,
    Failed,
    /// Cancelled here: said only when something is left behind.
    Stopped,
    /// Cancelled at Cloudflare, or here before anything was sent.
    ChangeCancelled,
    /// A change to a server that is there, with no clear yes.
    Unconfirmed,
    OtherAccount,
    Gone,
    NotOurs,
}

impl Problem {
    fn words(self) -> &'static str {
        match self {
            Self::Email => {
                "Cloudflare can\u{2019}t create a server until you confirm your email. Open the link it sent you, then continue."
            }
            Self::TimedOut => "Setup timed out. Nothing was changed.",
            Self::PortBusy => {
                "Delupad couldn\u{2019}t connect to your browser. Restart this device, then try again."
            }
            Self::NoAccount => {
                "You didn\u{2019}t choose an account at Cloudflare. Continue, then choose one."
            }
            Self::NoWorkersName => {
                "Your new account isn\u{2019}t ready for servers yet. Open the Workers page once, then continue."
            }
            Self::NameTaken => {
                "This account has no free name for another sync server. Continue, then choose another account."
            }
            Self::NeverAnswered => {
                "The server didn\u{2019}t respond, so Delupad removed it. Your notes aren\u{2019}t affected."
            }
            Self::Offline => {
                "Delupad couldn\u{2019}t reach Cloudflare. Check your internet connection, then continue."
            }
            Self::AccountFull => {
                "Your Cloudflare account already has as many Workers (Cloudflare\u{2019}s servers) as its plan allows. Delete one you don\u{2019}t use, then continue."
            }
            Self::Failed => "Cloudflare couldn\u{2019}t create the server. Nothing was charged.",
            Self::ChangeCancelled => "Cancelled. Your server wasn\u{2019}t changed.",
            Self::Unconfirmed => {
                "Delupad couldn\u{2019}t confirm the change. Your notes on this device aren\u{2019}t affected. Continue to try again."
            }
            Self::Gone => {
                "Your server is no longer in your Cloudflare account. Your notes on this device aren\u{2019}t affected."
            }
            Self::NotOurs => {
                "The server there didn\u{2019}t answer as a Delupad server, so Delupad didn\u{2019}t change it. Continue, then create another server."
            }
            // Names the account: see the sheet.
            Self::OtherAccount | Self::Stopped => "",
        }
    }

    /// What an ending is called here. No arm for the rest: a new reason needs its words.
    /// `changing`: the ending is about a server that was there before.
    fn of(why: Why, changing: bool) -> Self {
        match why {
            Why::Refused | Why::Cancelled if changing => Self::ChangeCancelled,
            Why::Offline
            | Why::Failed
            | Why::NeverAnswered
            | Why::NameTaken
            | Why::NoWorkersName
                if changing =>
            {
                Self::Unconfirmed
            }
            Why::OtherAccount => Self::OtherAccount,
            Why::Gone => Self::Gone,
            Why::NotOurs => Self::NotOurs,
            Why::EmailNotConfirmed => Self::Email,
            Why::AccountFull => Self::AccountFull,
            Why::TimedOut => Self::TimedOut,
            Why::PortBusy => Self::PortBusy,
            Why::NoAccount => Self::NoAccount,
            Why::NoWorkersName => Self::NoWorkersName,
            Why::NameTaken => Self::NameTaken,
            Why::NeverAnswered => Self::NeverAnswered,
            Why::Offline => Self::Offline,
            Why::Cancelled => Self::Stopped,
            // Said on the first sheet unless something is left behind.
            Why::Refused | Why::Failed => Self::Failed,
        }
    }

    fn title(self, job: Option<Change>) -> &'static str {
        match (self, job) {
            (Self::Email, _) => "Confirm your email",
            (Self::NoWorkersName, _) => "One more step at Cloudflare",
            (Self::Gone, _) => "Your sync server is gone",
            (_, Some(Change::Update)) => "Update didn\u{2019}t finish",
            (_, Some(Change::ResetPassword)) => "Reset didn\u{2019}t finish",
            (_, Some(Change::Remove)) => "Removal didn\u{2019}t finish",
            _ => "Setup didn\u{2019}t finish",
        }
    }
}

/// The set-up, or the change, of this process: one runs at a time (`delu_cloudflare`).
#[derive(Default)]
struct Flow {
    setup: Option<Setup>,
    stage: Stage,
    cancelling: bool,
    /// What is being changed; `None`: a set-up.
    job: Option<Change>,
    /// The server the change was pressed for. The settings may name another by the time it
    /// ends.
    made: Option<prefs::Made>,
    /// The set-up takes over the server that is there.
    adopting: bool,
    /// The setup password the keychain held, to put back if the server never got the new one.
    before: Option<(String, Option<SecretValue>)>,
    /// Which run the task that listens belongs to.
    run: u64,
}

impl Global for Flow {}

const NOT_SAVED: &str = "Delupad couldn\u{2019}t save your server\u{2019}s setup password. Allow access to your keychain, then try again.";

const TEMPORARY: &str = "This gives Delupad temporary access to all Workers (Cloudflare\u{2019}s servers) in the account you choose. Access ends as soon as the change is made.";

/// The record of a server Delupad made, as the engine takes it.
fn target(made: &prefs::Made) -> Option<Target> {
    let account = Account {
        id: made.account_id.clone(),
        name: made.account.clone(),
    };
    Target::new(account, &made.worker, &made.worker_id)
}

/// The name of the account the server is in, for the words that say which one to choose.
fn account_name(pressed: Option<&prefs::Made>) -> String {
    pressed
        .cloned()
        .or_else(|| prefs::get().delu_made)
        .map(|made| made.account)
        .unwrap_or_default()
}

/// What "Cloudflare can't see" and the rest fold under on the ready sheet.
const PRIVACY: &str = "Privacy and encryption";

impl Workspace {
    /// Opens the sheet that says what is about to happen. A set-up still running, or a server
    /// whose password is not saved yet, is shown as it is.
    pub(super) fn dsync_cf_open(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if flow.setup.is_none() && !matches!(flow.stage, Stage::Saving { .. }) {
            flow.stage = Stage::Before;
            flow.cancelling = false;
            flow.job = None;
            flow.made = None;
            flow.adopting = false;
        }
        cx.global_mut::<SyncUi>().sheet = DeluSheet::Cloudflare;
        cx.notify();
    }

    pub(super) fn dsync_cf_update_open(&mut self, cx: &mut Context<Self>) {
        self.dsync_cf_change_open(Change::Update, cx);
    }

    pub(super) fn dsync_cf_reset_open(&mut self, cx: &mut Context<Self>) {
        self.dsync_cf_change_open(Change::ResetPassword, cx);
    }

    pub(crate) fn dsync_cf_remove_open(&mut self, cx: &mut Context<Self>) {
        self.dsync_cf_change_open(Change::Remove, cx);
    }

    /// Opens the sheet that says what a change does. What already runs is shown as it is.
    fn dsync_cf_change_open(&mut self, change: Change, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if flow.setup.is_none() && !matches!(flow.stage, Stage::Saving { .. }) {
            flow.stage = Stage::Confirm(change);
            flow.cancelling = false;
            flow.job = Some(change);
            flow.made = None;
            flow.adopting = false;
            let word = cx.global::<SyncUi>().delu_remove.clone();
            word.update(cx, |f, cx| f.set_text("", cx));
        }
        cx.global_mut::<SyncUi>().sheet = DeluSheet::Cloudflare;
        cx.notify();
    }

    /// Asks the server Delupad made for its version, once each time the page is opened.
    pub(super) fn dsync_cf_check_version(&mut self, cx: &mut Context<Self>) {
        if cx.has_global::<SyncUi>() {
            cx.global_mut::<SyncUi>().server_update = false;
        }
        let p = prefs::get();
        let Some(made) = p.made().filter(|_| offered()) else {
            return;
        };
        let address = made.address.clone();
        let answer = super::cloudflare::server_version(&address);
        cx.spawn(async move |this, cx| {
            let version = answer.await.ok().flatten();
            let _ = this.update(cx, |_, cx| {
                if cx.has_global::<SyncUi>() && prefs::get().made_at(&address).is_some() {
                    cx.global_mut::<SyncUi>().server_update =
                        version.is_some_and(|v| v < delu_cloudflare::SERVER_VERSION);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The server is gone from the account: this device forgets it, on the person's press
    /// only. `again`: and sets one up.
    fn dsync_cf_forget_gone(&mut self, again: bool, cx: &mut Context<Self>) {
        let Some(made) = cx.default_global::<Flow>().made.clone() else {
            return;
        };
        let releaser = self.dsync_releaser(cx);
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            releaser.forget_server(&made.address, cx);
            let flow = cx.default_global::<Flow>();
            flow.stage = Stage::Before;
            flow.job = None;
            let _ = this.update(cx, |w, cx| {
                if again {
                    w.dsync_cf_open(cx);
                } else {
                    w.dsync_close_sheet(cx);
                }
            });
        });
    }

    fn dsync_cf_continue(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if flow.setup.is_some() || matches!(flow.stage, Stage::Saving { .. }) {
            return;
        }
        flow.run += 1;
        flow.cancelling = false;
        flow.before = None;
        // A take-over that failed says nothing about what this run makes.
        flow.adopting = false;
        // The press that starts a change fixes its server; "Continue" after an ending
        // stays with it.
        if matches!(flow.stage, Stage::Confirm(_)) {
            flow.made = prefs::get().delu_made;
        }
        let run = flow.run;
        let job = flow.job;
        let releaser = self.dsync_releaser(cx);
        let secrets = self.dsync_secrets_asked(cx);
        let library = folder_name(self.sync_library_root().as_deref());
        let flow = cx.global_mut::<Flow>();
        let started = match job {
            None => Some(super::cloudflare::start()),
            Some(change) => flow
                .made
                .as_ref()
                .and_then(target)
                .map(|target| super::cloudflare::change(change, target)),
        };
        // One run at a time and `Flow` holds it, so an error is a thread that did not
        // start, or a record that names nothing.
        let Some(Ok(mut setup)) = started else {
            flow.stage = Stage::Ended {
                problem: Problem::of(Why::Failed, job.is_some()),
                left_behind: None,
            };
            cx.notify();
            return;
        };
        let mut states = setup.take_states();
        flow.setup = Some(setup);
        // Listened to by the app, not by this window: it may be closed before the ending,
        // and the server's password comes with that.
        let app: &mut App = cx;
        app.spawn(async move |cx| {
            let kept = secrets.clone();
            let mut ends = Some(Ends {
                secrets,
                releaser,
                library,
            });
            while let Some(state) = states.next().await {
                cx.update(|cx| {
                    heard(run, state, &mut ends, &kept, cx);
                    cx.refresh_windows();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn dsync_cf_cancel(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if let Some(setup) = &flow.setup {
            setup.cancel();
            flow.cancelling = true;
        } else {
            flow.job = None;
            // A server whose password is not saved yet stays for "Try again".
            if !matches!(flow.stage, Stage::Saving { .. }) {
                flow.stage = Stage::Before;
            }
            // Closed as every sheet is, so a recovery key still on its way does not
            // bring a sheet back.
            self.dsync_close_sheet(cx);
        }
        cx.notify();
    }

    /// "Try again" after the keychain refused: only saves.
    fn dsync_cf_save_again(&mut self, cx: &mut Context<Self>) {
        if matches!(cx.default_global::<Flow>().stage, Stage::Keeping { .. }) {
            let secrets = self.dsync_secrets_asked(cx);
            keep(secrets, cx);
            cx.notify();
            return;
        }
        let ends = Ends {
            releaser: self.dsync_releaser(cx),
            secrets: self.dsync_secrets_asked(cx),
            library: String::new(),
        };
        save(ends, cx);
        cx.notify();
    }

    fn dsync_cf_next(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        match &flow.stage {
            Stage::Choose(accounts, Some(i)) => {
                if let (Some(setup), Some(account)) = (&flow.setup, accounts.get(*i)) {
                    setup.choose(&account.id);
                    flow.stage = Stage::Creating;
                }
            }
            Stage::Exists {
                picked: Some(use_it),
                ..
            } => {
                let use_it = *use_it;
                if let Some(setup) = &flow.setup {
                    if use_it {
                        setup.use_existing();
                    } else {
                        setup.make_another();
                    }
                    flow.adopting = use_it;
                    flow.stage = Stage::Creating;
                }
            }
            Stage::Ready => return self.dsync_key_open(cx),
            _ => {}
        }
        cx.notify();
    }

    /// A sheet of the set-up as a picture draws it, under the drawing's name for it.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn dsync_cf_show_for_test(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut job = None;
        let ended = |problem, left_behind| Stage::Ended {
            problem,
            left_behind,
        };
        let account = |id: &str, name: &str| Account {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        let stage = match name {
            "before" => Stage::Before,
            "cancelled" => Stage::Cancelled,
            "wait" => Stage::Waiting("https://dash.cloudflare.com/".to_owned()),
            "making" | "cancelling" => Stage::Creating,
            "making-wait" => Stage::Connecting,
            "making-slow" => Stage::Slow,
            "ready" => Stage::Ready,
            "not-saved" => Stage::Saving {
                server: Box::new(Server {
                    address: "https://delupad-sync.mika.example.com".to_owned(),
                    password: delu_ports::SecretValue::new(String::new()),
                    account: "Mika\u{2019}s account".to_owned(),
                    worker: "delupad-sync",
                    account_id: String::new(),
                    worker_id: String::new(),
                }),
                library: String::new(),
                failed: true,
            },
            "confirm" => ended(Problem::Email, None),
            "offline" => ended(Problem::Offline, None),
            "gave-up" => ended(Problem::NeverAnswered, None),
            "left-behind" => ended(Problem::Offline, Some("delupad-sync")),
            "first-page" => ended(Problem::NoWorkersName, None),
            "accounts" => Stage::Choose(
                vec![
                    account("1", "Mika\u{2019}s account"),
                    account("2", "Studio Kerb"),
                ],
                None,
            ),
            "exists" => Stage::Exists {
                account: "Mika\u{2019}s account".to_owned(),
                next: "delupad-sync-2",
                picked: None,
            },
            "update" => {
                job = Some(Change::Update);
                Stage::Confirm(Change::Update)
            }
            "updating" => {
                job = Some(Change::Update);
                Stage::Creating
            }
            "password" => {
                job = Some(Change::ResetPassword);
                Stage::Confirm(Change::ResetPassword)
            }
            "remove" => {
                job = Some(Change::Remove);
                Stage::Confirm(Change::Remove)
            }
            "gone" => {
                job = Some(Change::ResetPassword);
                ended(Problem::Gone, None)
            }
            other => panic!("no Cloudflare sheet {other}"),
        };
        let flow = cx.default_global::<Flow>();
        flow.stage = stage;
        flow.job = job;
        flow.cancelling = name == "cancelling";
        cx.global_mut::<SyncUi>().sheet = DeluSheet::Cloudflare;
        cx.notify();
    }

    /// The sheet as the engine's ending `why` leaves it.
    #[cfg(test)]
    pub(crate) fn dsync_cf_end_for_test(
        &mut self,
        why: Why,
        left_behind: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        cx.default_global::<Flow>();
        cx.global_mut::<SyncUi>().sheet = DeluSheet::Cloudflare;
        let ended = Ended {
            why,
            left_behind,
            unchanged: true,
        };
        end(ended, None, cx);
        cx.notify();
    }

    pub(super) fn dsync_cf_way_out(&self, cx: &App) -> Option<WayOut> {
        let flow = cx.try_global::<Flow>()?;
        let out = match flow.stage {
            _ if flow.cancelling => WayOut {
                id: "delu-cf-cancel",
                label: "Cancel",
                disabled: true,
                press: Workspace::dsync_cf_cancel,
            },
            Stage::Ready => WayOut {
                id: "delu-cf-not-now",
                label: "Not now",
                disabled: false,
                press: Workspace::dsync_cf_cancel,
            },
            _ => WayOut {
                id: "delu-cf-cancel",
                label: "Cancel",
                disabled: false,
                press: Workspace::dsync_cf_cancel,
            },
        };
        Some(out)
    }

    pub(super) fn dsync_cf_sheet(&self, cx: &mut Context<Self>) -> Option<SheetContent> {
        let open = cx.global::<SyncUi>().more_sheet;
        let flow = cx.try_global::<Flow>()?;
        let cancelling = flow.cancelling;
        let next = |label: &'static str, ready: bool, cx: &Context<Workspace>| {
            Button::primary("delu-cf-next")
                .debug_name("delu-cf-next")
                .label(label)
                .disabled(!ready)
                .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_next(cx)))
        };
        let go = |label: &'static str, cx: &Context<Workspace>| {
            Button::primary("delu-cf-continue")
                .debug_name("delu-cf-continue")
                .label(label)
                .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_continue(cx)))
        };
        let job = flow.job;
        let mut sheet = SheetContent {
            track: job.is_none().then_some((1, false)),
            title: match job {
                None => "Setting up your sync server",
                Some(Change::Update) => "Updating your sync server",
                Some(Change::ResetPassword) => "Setting the new password",
                Some(Change::Remove) => "Removing your sync server",
            }
            .into(),
            description: None,
            careful: false,
            wide: false,
            stays: false,
            body: Vec::new(),
            pinned: None,
            action: None,
        };
        match &flow.stage {
            Stage::Before | Stage::Cancelled => {
                sheet.wide = true;
                sheet.title = "Connect your Cloudflare account".into();
                sheet.body.push(if matches!(flow.stage, Stage::Cancelled) {
                    alert("Cloudflare setup was cancelled. Nothing was changed.".into(), None)
                        .into_any_element()
                } else {
                    ink("A few clicks in your browser, then Delupad sets up your sync server for you.")
                        .into_any_element()
                });
                sheet.body.push(pictures::trio());
                sheet.pinned = Some(
                    dim("This gives Delupad temporary access to all Workers (Cloudflare\u{2019}s servers) in the account you choose. Access ends as soon as your sync server is set up.")
                        .into_any_element(),
                );
                sheet.action = Some(go("Continue to Cloudflare", cx));
            }
            Stage::Waiting(url) => {
                let url = url.clone();
                sheet.wide = true;
                sheet.stays = true;
                sheet.title = "Continue in your browser".into();
                sheet.body.push(status(
                    "Delupad continues automatically after you authorize it. If you just signed up or lost your place, open the page again.",
                ));
                sheet.body.push(if job.is_some() {
                    sheet.wide = false;
                    pictures::cfpic()
                } else {
                    pictures::trio()
                });
                sheet.action = Some(
                    crate::settings::button("delu-cf-reopen", "Open the page again")
                        .debug_name("delu-cf-reopen")
                        .disabled(cancelling)
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                );
            }
            Stage::Confirm(change) => confirm(&mut sheet, *change, go, cx),
            Stage::Saving { failed: true, .. } | Stage::Keeping { failed: true, .. } => {
                sheet.stays = true;
                sheet.body.push(pictures::scene(Scene::Connecting, false));
                sheet
                    .body
                    .push(alert(NOT_SAVED.into(), None).into_any_element());
                sheet.action = Some(
                    Button::primary("delu-cf-save")
                        .debug_name("delu-cf-save")
                        .label("Try again")
                        .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_save_again(cx))),
                );
            }
            Stage::Saving { .. } | Stage::Keeping { .. } => {
                sheet.stays = true;
                sheet.body.push(pictures::scene(Scene::Connecting, false));
                sheet.body.push(status("Connecting to the server\u{2026}"));
            }
            Stage::Creating | Stage::Connecting | Stage::Slow => {
                sheet.stays = true;
                let (scene, words) = match flow.stage {
                    _ if job.is_some() => (
                        Scene::Made,
                        match job {
                            Some(Change::Update) => "Installing the update\u{2026}",
                            Some(Change::ResetPassword) => "Setting the new password\u{2026}",
                            _ => "Removing the server\u{2026}",
                        },
                    ),
                    Stage::Creating if flow.adopting => {
                        (Scene::Made, "Setting the new password\u{2026}")
                    }
                    Stage::Creating => (Scene::Creating, "Creating the server\u{2026}"),
                    Stage::Connecting => (Scene::Connecting, "Connecting to the server\u{2026}"),
                    _ => (
                        Scene::Connecting,
                        "Cloudflare is still preparing your server\u{2019}s address. This can take a few minutes.",
                    ),
                };
                sheet.body.push(pictures::scene(scene, false));
                // Cancelling takes the line's place: one line says what happens now.
                sheet.body.push(status(if cancelling {
                    "Cancelling\u{2026}"
                } else {
                    words
                }));
            }
            Stage::Choose(accounts, picked) => {
                sheet.stays = true;
                sheet.title = "Choose an account".into();
                sheet.body.push(
                    ink("You gave Delupad access to more than one account. Choose one for your sync server.")
                        .into_any_element(),
                );
                let rows = accounts.iter().enumerate().map(|(i, account)| {
                    let name = SharedString::from(account.name.clone());
                    choice(
                        ("delu-cf-account", i),
                        name,
                        None,
                        *picked == Some(i),
                        cx.listener(move |_, _, _, cx| {
                            if let Stage::Choose(_, picked) = &mut cx.global_mut::<Flow>().stage {
                                *picked = Some(i);
                            }
                            cx.notify();
                        }),
                    )
                });
                sheet.body.push(
                    div()
                        .id("delu-cf-accounts")
                        .role(Role::RadioGroup)
                        .aria_label("Account")
                        .w_full()
                        .flex()
                        .flex_col()
                        .border_b_1()
                        .border_color(delu::color(Token::Rule2))
                        .children(rows)
                        .into_any_element(),
                );
                sheet.action = Some(next("Next", picked.is_some() && !cancelling, cx));
            }
            Stage::Exists {
                account,
                next: name,
                picked,
            } => {
                sheet.stays = true;
                sheet.title = "You already have a Delupad server".into();
                sheet.body.push(
                    ink(format!("It\u{2019}s in \u{201c}{account}\u{201d}.")).into_any_element(),
                );
                sheet.body.push(
                    ink("If another device already syncs with it, join from that device instead.")
                        .into_any_element(),
                );
                sheet.body.push(
                    div()
                        .flex()
                        .child(
                            link("delu-cf-join", "Join from that device").on_click(cx.listener(
                                |w, _, _, cx| {
                                    w.dsync_cf_cancel(cx);
                                    w.dsync_join_open(cx);
                                },
                            )),
                        )
                        .into_any_element(),
                );
                let pick = |use_it: bool| {
                    move |_: &mut Workspace,
                          _: &ClickEvent,
                          _: &mut Window,
                          cx: &mut Context<Workspace>| {
                        if let Stage::Exists { picked, .. } = &mut cx.global_mut::<Flow>().stage {
                            *picked = Some(use_it);
                        }
                        cx.notify();
                    }
                };
                let use_it = choice(
                    "delu-cf-use",
                    "Use it with a new setup password".into(),
                    Some("Libraries and devices that already use it keep syncing.".to_owned()),
                    *picked == Some(true),
                    cx.listener(pick(true)),
                );
                let another = choice(
                    "delu-cf-another",
                    "Create another server".into(),
                    Some(format!(
                        "It will be named {name}. Both share the account\u{2019}s free limits."
                    )),
                    *picked == Some(false),
                    cx.listener(pick(false)),
                );
                sheet.body.push(
                    div()
                        .id("delu-cf-servers")
                        .role(Role::RadioGroup)
                        .aria_label("Server")
                        .w_full()
                        .flex()
                        .flex_col()
                        .border_b_1()
                        .border_color(delu::color(Token::Rule2))
                        .child(use_it)
                        .child(another)
                        .into_any_element(),
                );
                sheet.action = Some(next("Next", picked.is_some() && !cancelling, cx));
            }
            Stage::Ready => {
                sheet.track = Some((2, false));
                sheet.title = "Your sync server is ready".into();
                sheet.body.push(pictures::scene(Scene::Ready, false));
                sheet.body.push(
                    ink("Save your recovery key next. Then your notes start syncing, encrypted so that only you can read them.")
                        .into_any_element(),
                );
                sheet.body.push(more(
                    "delu-privacy-sheet",
                    PRIVACY,
                    open,
                    |ui| ui.more_sheet = !ui.more_sheet,
                    || facts(true).into_any_element(),
                    cx,
                ));
                if let Some(why) = &cx.global::<SyncUi>().delu_error {
                    sheet
                        .body
                        .push(alert(why.clone().into(), None).into_any_element());
                }
                sheet.action = Some(next("Next", true, cx));
            }
            Stage::Ended {
                problem,
                left_behind,
            } => {
                let (problem, left_behind) = (*problem, *left_behind);
                let changing = job.is_some() || flow.adopting;
                sheet.track = (!changing).then_some((1, false));
                sheet.title = problem.title(job).into();
                sheet.body.push(pictures::scene(
                    match problem {
                        Problem::Gone => Scene::Gone,
                        _ if changing => Scene::Made,
                        _ => Scene::Creating,
                    },
                    false,
                ));
                let why = match (problem, left_behind) {
                    // It was not removed: the next line says so.
                    (Problem::NeverAnswered, Some(_)) => {
                        "The server didn\u{2019}t respond. Your notes aren\u{2019}t affected."
                            .to_owned()
                    }
                    (Problem::OtherAccount, _) => format!(
                        "Your server isn\u{2019}t in that account. Choose \u{201c}{}\u{201d}.",
                        account_name(flow.made.as_ref())
                    ),
                    // "Setup timed out" is of a set-up; a change times out before it is sent.
                    (Problem::TimedOut, _) if job.is_some() => {
                        "Timed out. Your server wasn\u{2019}t changed.".to_owned()
                    }
                    _ => problem.words().to_owned(),
                };
                let left = left_behind.map(|name| {
                    format!("A server named \u{201c}{name}\u{201d} may still be in your account. You can delete it on the Workers page.")
                });
                let said = [Some(why), left]
                    .into_iter()
                    .flatten()
                    .filter(|words| !words.is_empty());
                sheet
                    .body
                    .extend(said.map(|words| alert(words.into(), None).into_any_element()));
                if left_behind.is_some()
                    || matches!(problem, Problem::NoWorkersName | Problem::AccountFull)
                {
                    sheet.body.push(
                        div()
                            .flex()
                            .child(
                                crate::settings::button("delu-cf-workers", "Open Workers page")
                                    .debug_name("delu-cf-workers")
                                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(WORKERS_PAGE))),
                            )
                            .into_any_element(),
                    );
                }
                if problem == Problem::Gone {
                    sheet.body.push(
                        div()
                            .flex()
                            .child(
                                crate::settings::button("delu-cf-off", "Turn off sync")
                                    .debug_name("delu-cf-off")
                                    .on_click(cx.listener(|w, _, _, cx| {
                                        w.dsync_cf_forget_gone(false, cx);
                                    })),
                            )
                            .into_any_element(),
                    );
                }
                sheet.action = match problem {
                    Problem::PortBusy => Some(go("Try again", cx)),
                    Problem::Gone => Some(
                        Button::primary("delu-cf-again")
                            .debug_name("delu-cf-again")
                            .label("Set up again")
                            .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_forget_gone(true, cx))),
                    ),
                    _ => Some(go("Continue to Cloudflare", cx)),
                };
            }
        }
        if cancelling
            && !matches!(
                flow.stage,
                Stage::Creating | Stage::Connecting | Stage::Slow
            )
        {
            sheet.body.push(status("Cancelling\u{2026}"));
        }
        Some(sheet)
    }
}

/// What the ending of a set-up needs, taken from the window that started it.
struct Ends {
    secrets: Secrets,
    releaser: Releaser,
    library: String,
}

/// What the engine says, as the sheet's stage.
fn heard(run: u64, state: State, ends: &mut Option<Ends>, secrets: &Secrets, cx: &mut App) {
    if cx.global::<Flow>().run != run {
        return;
    }
    if let State::WaitingForBrowser { url } = &state {
        cx.open_url(url);
    }
    let flow = cx.global_mut::<Flow>();
    match state {
        State::WaitingForBrowser { url } => flow.stage = Stage::Waiting(url),
        State::ChooseAccount(accounts) => flow.stage = Stage::Choose(accounts, None),
        State::AlreadyThere(there) => {
            flow.stage = Stage::Exists {
                account: there.account.name,
                next: there.next,
                picked: None,
            };
        }
        State::KeepPassword { address, password } => {
            // A reset knows its server; a server taken over is named by the engine.
            let address = address.or_else(|| flow.made.as_ref().map(|made| made.address.clone()));
            flow.stage = Stage::Keeping {
                address: address.unwrap_or_default(),
                password,
                failed: false,
            };
            keep(secrets.clone(), cx);
        }
        State::Changed => {
            if let Some(ends) = ends.take() {
                changed(ends.releaser, cx);
            }
        }
        State::SettingUp => flow.stage = Stage::Creating,
        State::Connecting => flow.stage = Stage::Connecting,
        State::TakingLonger => flow.stage = Stage::Slow,
        State::Done(server) => {
            flow.setup = None;
            // Cancel came too late: there is a server, and the sheet goes on.
            flow.cancelling = false;
            let Some(ends) = ends.take() else {
                return;
            };
            flow.stage = Stage::Saving {
                server: Box::new(server),
                library: ends.library.clone(),
                failed: false,
            };
            save(ends, cx);
        }
        State::Ended(ended) => end(ended, Some(secrets), cx),
    }
}

/// The server answers: its setup password is saved first, and only then its address and the
/// half-way set-up, in one save. Cloudflare never shows the password again.
fn save(ends: Ends, cx: &mut App) {
    let Stage::Saving {
        server,
        library,
        failed,
    } = &mut cx.global_mut::<Flow>().stage
    else {
        return;
    };
    *failed = false;
    let (server, library) = (server.clone(), library.clone());
    let adopted = cx.global::<Flow>().adopting;
    let Ends {
        secrets, releaser, ..
    } = ends;
    cx.spawn(async move |cx| {
        let address = server.address.clone();
        let password = server.password.expose().to_owned();
        let saved = off_ui!(cx, async move {
            keep_password(secrets.as_ref(), &address, password).await
        })
        .await;
        cx.update(|cx| {
            cx.refresh_windows();
            let flow = cx.global_mut::<Flow>();
            if let Stage::Saving { failed, .. } = &mut flow.stage
                && !saved
            {
                *failed = true;
                return;
            }
            flow.stage = Stage::Ready;
            flow.before = None;
            let Server {
                address,
                account,
                worker,
                account_id,
                worker_id,
                ..
            } = *server;
            let field = cx.global::<SyncUi>().delu_server_own.clone();
            field.update(cx, |f, cx| f.set_text(&address, cx));
            let mut old = None;
            let _ = prefs::update(|p| {
                p.delu_server_own.clone_from(&address);
                // The same server, taken over again, keeps what syncs with it.
                let libraries = p.made_at(&address).map(|made| made.libraries.clone());
                p.delu_made = Some(prefs::Made {
                    libraries: libraries.unwrap_or_default(),
                    address: address.clone(),
                    account,
                    account_id,
                    worker: worker.to_owned(),
                    worker_id,
                    adopted,
                });
                old = note_half(p, address, true, library);
            });
            if let Some(old) = old {
                releaser.release(old, cx);
            }
        });
    })
    .detach();
}

fn end(ended: Ended, secrets: Option<&Secrets>, cx: &mut App) {
    let Ended {
        why,
        left_behind,
        unchanged,
    } = ended;
    let flow = cx.global_mut::<Flow>();
    flow.setup = None;
    flow.cancelling = false;
    // A server that never got the new password still has the old one.
    let before = flow.before.take().filter(|_| unchanged);
    let changing = flow.job.is_some() || (flow.adopting && !unchanged);
    if why == Why::Cancelled && left_behind.is_none() && !(changing && !unchanged) {
        flow.stage = Stage::Before;
        flow.job = None;
        let ui = cx.global_mut::<SyncUi>();
        if ui.sheet == DeluSheet::Cloudflare {
            ui.sheet = DeluSheet::None;
        }
    } else if why == Why::Refused && !changing && !flow.adopting && left_behind.is_none() {
        flow.stage = Stage::Cancelled;
    } else {
        flow.stage = Stage::Ended {
            problem: Problem::of(why, changing || flow.adopting),
            left_behind,
        };
    }
    if let (Some(before), Some(secrets)) = (before, secrets) {
        put_back(secrets.clone(), before, cx);
    }
}

/// The change is made.
fn changed(releaser: Releaser, cx: &mut App) {
    let flow = cx.global_mut::<Flow>();
    flow.setup = None;
    flow.cancelling = false;
    flow.before = None;
    flow.stage = Stage::Before;
    let job = flow.job.take();
    let made = flow.made.take();
    let ui = cx.global_mut::<SyncUi>();
    if ui.sheet == DeluSheet::Cloudflare {
        ui.sheet = DeluSheet::None;
    }
    let said = match job {
        Some(Change::Update) => {
            ui.server_update = false;
            "Server updated"
        }
        Some(Change::ResetPassword) => "New setup password saved",
        Some(Change::Remove) => {
            let Some(made) = made else {
                return;
            };
            releaser.forget_server(&made.address, cx);
            "Server removed. Your notes are still on this device."
        }
        None => return,
    };
    toast(said, cx);
}

/// A short notice, in the window in front.
fn toast(said: &str, cx: &mut App) {
    let window = cx
        .active_window()
        .into_iter()
        .chain(cx.windows())
        .find_map(|window| window.downcast::<Workspace>());
    if let Some(window) = window {
        let _ = window.update(cx, |w, _, cx| w.show_toast(said, cx));
    }
}

/// Saves the new setup password before the server takes it, and only then lets the engine
/// go on.
fn keep(secrets: Secrets, cx: &mut App) {
    let flow = cx.global_mut::<Flow>();
    let run = flow.run;
    let Stage::Keeping {
        address,
        password,
        failed,
    } = &mut flow.stage
    else {
        return;
    };
    *failed = false;
    let (address, password) = (address.clone(), password.expose().to_owned());
    cx.spawn(async move |cx| {
        let store = secrets.clone();
        let kept = off_ui!(cx, async move {
            let server = prefs::server_name(&address)?;
            let key = creation_secret_key(&server);
            let before = store.get(&key).await.ok()?;
            keep_password(store.as_ref(), &address, password)
                .await
                .then_some((server, before))
        })
        .await;
        cx.update(|cx| {
            cx.refresh_windows();
            let flow = cx.global_mut::<Flow>();
            // Cancelled meanwhile: nothing was sent.
            if flow.run != run || flow.setup.is_none() {
                if let Some(before) = kept {
                    put_back(secrets, before, cx);
                }
                return;
            }
            match kept {
                Some(before) => {
                    flow.before.get_or_insert(before);
                    if let Some(setup) = &flow.setup {
                        setup.password_kept();
                    }
                    flow.stage = Stage::Creating;
                }
                None => {
                    if let Stage::Keeping { failed, .. } = &mut flow.stage {
                        *failed = true;
                    }
                }
            }
        });
    })
    .detach();
}

/// The keychain as it was before [`keep`].
fn put_back(secrets: Secrets, (server, before): (String, Option<SecretValue>), cx: &mut App) {
    if before.is_none() {
        let _ = prefs::update(|p| p.note_password(&server, false));
    }
    cx.spawn(async move |cx| {
        off_ui!(cx, async move {
            let key = creation_secret_key(&server);
            match before {
                Some(before) => {
                    let _ = secrets.set(&key, before).await;
                }
                None => {
                    let _ = secrets.delete(&key).await;
                }
            }
        })
        .await;
    })
    .detach();
}

/// What a change does, and the way on to Cloudflare.
fn confirm(
    sheet: &mut SheetContent,
    change: Change,
    go: impl Fn(&'static str, &Context<Workspace>) -> Button,
    cx: &Context<Workspace>,
) {
    let account = account_name(None);
    sheet.track = None;
    match change {
        Change::Update | Change::ResetPassword => {
            let (title, words) = if change == Change::Update {
                (
                    "Update your sync server",
                    format!(
                        "Your notes and devices aren\u{2019}t affected. Approve the update in your browser and choose \u{201c}{account}\u{201d}."
                    ),
                )
            } else {
                (
                    "Reset the setup password?",
                    format!(
                        "The old password stops working. Your devices keep syncing. Approve the change in your browser and choose \u{201c}{account}\u{201d}."
                    ),
                )
            };
            sheet.title = title.into();
            sheet.body.push(ink(words).into_any_element());
            sheet.body.push(pictures::cfpic());
            sheet.pinned = Some(dim(TEMPORARY).into_any_element());
            sheet.action = Some(go("Continue to Cloudflare", cx));
        }
        Change::Remove => {
            let word = cx.global::<SyncUi>().delu_remove.clone();
            let ready = word.read(cx).text.trim() == "REMOVE";
            sheet.title = "Remove your sync server?".into();
            sheet.careful = true;
            sheet.body.push(ink("This deletes the server and everything synced to it immediately. You can\u{2019}t undo it, and your recovery key will stop working.").into_any_element());
            sheet.body.push(
                ink("Syncing stops on all your devices. Your notes stay on each of them.")
                    .into_any_element(),
            );
            if let Some(words) = also_deleted(&prefs::get()) {
                sheet.body.push(ink(words).into_any_element());
            }
            sheet.body.push(labelled(
                box_label("Type REMOVE to confirm"),
                sheet_box("delu-remove-type", &word),
                Some(dim(format!(
                    "Next, approve this in your browser and choose \u{201c}{account}\u{201d}."
                ))),
            ));
            sheet.action = Some(
                Button::destructive("delu-cf-remove-go")
                    .debug_name("delu-cf-remove-go")
                    .label("Remove server")
                    .disabled(!ready)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_continue(cx))),
            );
        }
    }
}

/// What removing the server takes besides this library: the other folders of this device that
/// have synced with it, by name.
fn also_deleted(p: &prefs::SyncPrefs) -> Option<String> {
    let names: Vec<String> = p
        .delu_made
        .as_ref()?
        .libraries
        .iter()
        .filter(|root| **root != p.delu_root)
        .map(|root| {
            let path = std::path::Path::new(root);
            let name = path.file_name().map(|name| name.to_string_lossy());
            format!("\u{201c}{}\u{201d}", name.as_deref().unwrap_or(root))
        })
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "This also deletes the synced copy of {}.",
            names.join(" and ")
        )
    })
}

/// The one line of the sheet that changes, which a screen reader is told.
fn status(words: &'static str) -> AnyElement {
    div()
        .id(SharedString::from(words))
        .debug_selector(|| "delu-cf-status".into())
        .role(Role::Status)
        .aria_label(words)
        .w_full()
        .text_color(delu::color(Token::Ink2))
        .child(words)
        .into_any_element()
}

/// One of the things to choose from.
fn choice(
    id: impl Into<ElementId>,
    name: SharedString,
    small: Option<String>,
    on: bool,
    press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let row = div()
        .id(id.into())
        .debug_selector({
            let name = name.clone();
            move || format!("delu-cf-choice {name}")
        })
        .role(Role::RadioButton)
        .aria_toggled(on.into())
        .aria_label(name.clone())
        .w_full()
        .flex()
        .items_start()
        .gap(px(10.))
        // A hairline over each, as the drawing rules its rows.
        .py(px(10.))
        .border_t_1()
        .border_color(delu::color(Token::Rule2))
        .cursor_pointer()
        .when(compact(), |d| d.min_h(px(44.)))
        .child(Radio::new(on).mt(px(1.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_color(delu::color(Token::Ink)).child(name))
                .children(small.map(dim)),
        );
    crate::design::focus::focusable(row, 6.)
        .on_click(press)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{also_deleted, prefs};

    #[test]
    fn removing_a_server_names_the_other_folders_that_sync_with_it() {
        let server = "https://delupad-sync.mika.workers.dev";
        let mut p = prefs::SyncPrefs {
            delu_vault_origin: server.to_owned(),
            delu_made: Some(prefs::Made {
                address: server.to_owned(),
                ..prefs::Made::default()
            }),
            ..prefs::SyncPrefs::default()
        };
        p.delu_root = "/n/Work".to_owned();
        p.note_library_of_the_server();
        assert_eq!(also_deleted(&p), None, "only this library");
        p.delu_root = "/n/Essays".to_owned();
        p.note_library_of_the_server();
        p.note_library_of_the_server();
        assert_eq!(
            also_deleted(&p).as_deref(),
            Some("This also deletes the synced copy of \u{201c}Work\u{201d}.")
        );
        // A server of one's own is not one Delupad can remove.
        p.delu_vault_origin = "https://sync.example.com".to_owned();
        p.delu_root = "/n/Other".to_owned();
        p.note_library_of_the_server();
        assert_eq!(p.delu_made.expect("kept").libraries.len(), 2);
    }
}
