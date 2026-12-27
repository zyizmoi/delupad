//! The sheets of "Connect Cloudflare" (design/mockup-sync-cloudflare.html): before the
//! browser, while it is open, while the server is made, what Cloudflare asks, the ready server
//! and every way it can end. The set-up itself is `delu_cloudflare`; this module shows its
//! states and answers them.

use delu_cloudflare::{Account, Ended, Server, Setup, State, WORKERS_PAGE, Why};
use futures::StreamExt as _;
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::dsync_ui::{dim, ink};
use super::invite_ui::link;
use super::pictures::{self, Scene};
use super::prefs;
use super::setup_ui::{
    Releaser, alert, compact, facts, folder_name, keep_password, more, note_half,
};
use super::sheet::{SheetContent, WayOut};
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
    Exists {
        account: String,
        next: &'static str,
        picked: bool,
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
    NameTaken,
    NeverAnswered,
    Offline,
    Failed,
    /// Cancelled here: said only when something is left behind.
    Stopped,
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
            Self::Failed => "Cloudflare couldn\u{2019}t create the server. Nothing was charged.",
            Self::Stopped => "",
        }
    }

    /// What an ending is called here. No arm for the rest: a new reason needs its words.
    fn of(why: Why) -> Self {
        match why {
            Why::EmailNotConfirmed => Self::Email,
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

    fn title(self) -> &'static str {
        match self {
            Self::Email => "Confirm your email",
            Self::NoWorkersName => "One more step at Cloudflare",
            _ => "Setup didn\u{2019}t finish",
        }
    }
}

/// The set-up of this process: one runs at a time (`delu_cloudflare`).
#[derive(Default)]
struct Flow {
    setup: Option<Setup>,
    stage: Stage,
    cancelling: bool,
    /// Which run the task that listens belongs to.
    run: u64,
}

impl Global for Flow {}

const NOT_SAVED: &str = "Delupad couldn\u{2019}t save your server\u{2019}s setup password. Allow access to your keychain, then try again.";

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
        }
        cx.global_mut::<SyncUi>().sheet = DeluSheet::Cloudflare;
        cx.notify();
    }

    fn dsync_cf_continue(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if flow.setup.is_some() || matches!(flow.stage, Stage::Saving { .. }) {
            return;
        }
        flow.run += 1;
        flow.cancelling = false;
        let run = flow.run;
        let releaser = self.dsync_releaser(cx);
        let secrets = self.dsync_secrets_arc(cx);
        let library = folder_name(self.sync_library_root().as_deref());
        let flow = cx.global_mut::<Flow>();
        let mut setup = match super::cloudflare::start() {
            Ok(setup) => setup,
            // One set-up runs at a time and `Flow` holds it, so this is a thread that did
            // not start.
            Err(_) => {
                flow.stage = Stage::Ended {
                    problem: Problem::Failed,
                    left_behind: None,
                };
                cx.notify();
                return;
            }
        };
        let mut states = setup.take_states();
        flow.setup = Some(setup);
        // Listened to by the app, not by this window: it may be closed before the ending,
        // and the server's password comes with that.
        let app: &mut App = cx;
        app.spawn(async move |cx| {
            let mut ends = Some(Ends {
                secrets,
                releaser,
                library,
            });
            while let Some(state) = states.next().await {
                cx.update(|cx| {
                    heard(run, state, &mut ends, cx);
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
        let ends = Ends {
            releaser: self.dsync_releaser(cx),
            secrets: self.dsync_secrets_arc(cx),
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
            Stage::Exists { picked: true, .. } => {
                if let Some(setup) = &flow.setup {
                    setup.make_another();
                    flow.stage = Stage::Creating;
                }
            }
            Stage::Ready => return self.dsync_key_open(cx),
            _ => {}
        }
        cx.notify();
    }

    /// A sheet of the set-up as a picture draws it, under the drawing's name for it.
    #[cfg(test)]
    pub(crate) fn dsync_cf_show_for_test(&mut self, name: &str, cx: &mut Context<Self>) {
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
                picked: false,
            },
            other => panic!("no Cloudflare sheet {other}"),
        };
        let flow = cx.default_global::<Flow>();
        flow.stage = stage;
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
        end(Ended { why, left_behind }, cx);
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
        let mut sheet = SheetContent {
            track: Some((1, false)),
            title: "Setting up your sync server".into(),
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
                    "Delupad continues automatically after you authorize it. If you closed the page or lost your place, open it again.",
                ));
                sheet.body.push(pictures::trio());
                sheet.action = Some(
                    crate::settings::button("delu-cf-reopen", "Open the page again")
                        .debug_name("delu-cf-reopen")
                        .disabled(cancelling)
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                );
            }
            Stage::Saving { failed: true, .. } => {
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
            Stage::Saving { .. } => {
                sheet.stays = true;
                sheet.body.push(pictures::scene(Scene::Connecting, false));
                sheet.body.push(status("Connecting to the server\u{2026}"));
            }
            Stage::Creating | Stage::Connecting | Stage::Slow => {
                sheet.stays = true;
                let (scene, words) = match flow.stage {
                    Stage::Creating => (Scene::Creating, "Creating the server\u{2026}"),
                    Stage::Connecting => (Scene::Connecting, "Connecting to the server\u{2026}"),
                    _ => (
                        Scene::Connecting,
                        "This is taking longer than usual. Delupad will keep trying for up to 5 minutes.",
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
                sheet.body.push(choice(
                    "delu-cf-another",
                    "Create another server".into(),
                    Some(format!(
                        "It will be named {name}. Both share the account\u{2019}s free limits."
                    )),
                    *picked,
                    cx.listener(|_, _, _, cx| {
                        if let Stage::Exists { picked, .. } = &mut cx.global_mut::<Flow>().stage {
                            *picked = true;
                        }
                        cx.notify();
                    }),
                ));
                sheet.action = Some(next("Next", *picked && !cancelling, cx));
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
                sheet.title = problem.title().into();
                sheet.body.push(pictures::scene(Scene::Creating, false));
                let why = match (problem, left_behind) {
                    // It was not removed: the next line says so.
                    (Problem::NeverAnswered, Some(_)) => {
                        "The server didn\u{2019}t respond. Your notes aren\u{2019}t affected."
                    }
                    _ => problem.words(),
                };
                let left = left_behind.map(|name| {
                    format!("A server named \u{201c}{name}\u{201d} may still be in your account. You can delete it on the Workers page.")
                });
                let said = [Some(why.to_owned()), left]
                    .into_iter()
                    .flatten()
                    .filter(|words| !words.is_empty());
                sheet
                    .body
                    .extend(said.map(|words| alert(words.into(), None).into_any_element()));
                if left_behind.is_some() || problem == Problem::NoWorkersName {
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
                sheet.action = match problem {
                    Problem::PortBusy => Some(go("Try again", cx)),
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
fn heard(run: u64, state: State, ends: &mut Option<Ends>, cx: &mut App) {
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
                picked: false,
            };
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
        State::Ended(ended) => end(ended, cx),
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
            let Server {
                address,
                account,
                worker,
                ..
            } = *server;
            let field = cx.global::<SyncUi>().delu_server_own.clone();
            field.update(cx, |f, cx| f.set_text(&address, cx));
            let mut old = None;
            let _ = prefs::update(|p| {
                p.delu_server_own.clone_from(&address);
                p.delu_cf_account = account;
                p.delu_cf_worker = worker.to_owned();
                old = note_half(p, address, true, library);
            });
            if let Some(old) = old {
                releaser.release(old, cx);
            }
        });
    })
    .detach();
}

fn end(Ended { why, left_behind }: Ended, cx: &mut App) {
    let flow = cx.global_mut::<Flow>();
    flow.setup = None;
    flow.cancelling = false;
    if why == Why::Refused && left_behind.is_none() {
        flow.stage = Stage::Cancelled;
    } else if why == Why::Cancelled && left_behind.is_none() {
        flow.stage = Stage::Before;
        let ui = cx.global_mut::<SyncUi>();
        if ui.sheet == DeluSheet::Cloudflare {
            ui.sheet = DeluSheet::None;
        }
    } else {
        flow.stage = Stage::Ended {
            problem: Problem::of(why),
            left_behind,
        };
    }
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
