//! The sheets of "Connect Cloudflare" (design/mockup-sync-cloudflare.html): before the
//! browser, while it is open, while the server is made, what Cloudflare asks, the ready server
//! and every way it can end. The set-up itself is `delu_cloudflare`; this module shows its
//! states and answers them.

use delu_cloudflare::{Account, Ended, NotStarted, Server, Setup, State, WORKERS_PAGE, Why};
use futures::StreamExt as _;
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::dsync_ui::{dim, ink};
use super::invite_ui::link;
use super::pictures::{self, Scene};
use super::prefs;
use super::setup_ui::{alert, compact, facts, keep_password, more};
use super::sheet::{SheetContent, WayOut};
use super::ui::{DeluSheet, SyncUi};
use crate::app::Workspace;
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
    AlreadyRunning,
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
                "The server didn\u{2019}t respond, so Delupad removed it. Your notes and your Cloudflare account aren\u{2019}t affected."
            }
            Self::Offline => {
                "Delupad couldn\u{2019}t reach Cloudflare. Check your internet connection, then continue."
            }
            Self::Failed => "Cloudflare couldn\u{2019}t create the server. Nothing was charged.",
            Self::AlreadyRunning => "Sync is already being set up in another window.",
            Self::Stopped => "",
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

/// What "Cloudflare can't see" and the rest fold under on the ready sheet.
const PRIVACY: &str = "Privacy and encryption";

impl Workspace {
    /// Opens the sheet that says what is about to happen. A set-up still running, or a server
    /// that is ready, is shown as it is.
    pub(super) fn dsync_cf_open(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if flow.setup.is_none() {
            flow.stage = Stage::Before;
            flow.cancelling = false;
        }
        cx.global_mut::<SyncUi>().sheet = DeluSheet::Cloudflare;
        cx.notify();
    }

    fn dsync_cf_continue(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if flow.setup.is_some() {
            return;
        }
        flow.run += 1;
        flow.cancelling = false;
        let run = flow.run;
        let mut setup = match super::cloudflare::start() {
            Ok(setup) => setup,
            Err(why) => {
                let problem = match why {
                    NotStarted::AlreadyRunning => Problem::AlreadyRunning,
                    _ => Problem::Failed,
                };
                flow.stage = Stage::Ended {
                    problem,
                    left_behind: None,
                };
                cx.notify();
                return;
            }
        };
        let mut states = setup.take_states();
        flow.setup = Some(setup);
        cx.spawn(async move |this, cx| {
            while let Some(state) = states.next().await {
                if this
                    .update(cx, |w, cx| w.dsync_cf_state(run, state, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn dsync_cf_state(&mut self, run: u64, state: State, cx: &mut Context<Self>) {
        let flow = cx.global_mut::<Flow>();
        if flow.run != run {
            return;
        }
        match state {
            State::WaitingForBrowser { url } => {
                cx.open_url(&url);
                cx.global_mut::<Flow>().stage = Stage::Waiting(url);
            }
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
                self.dsync_cf_done(server, cx);
            }
            State::Ended(Ended { why, left_behind }) => {
                flow.setup = None;
                flow.cancelling = false;
                let problem = match why {
                    Why::EmailNotConfirmed => Problem::Email,
                    Why::TimedOut => Problem::TimedOut,
                    Why::PortBusy => Problem::PortBusy,
                    Why::NoAccount => Problem::NoAccount,
                    Why::NoWorkersName => Problem::NoWorkersName,
                    Why::NameTaken => Problem::NameTaken,
                    Why::NeverAnswered => Problem::NeverAnswered,
                    Why::Offline => Problem::Offline,
                    Why::Cancelled => Problem::Stopped,
                    _ => Problem::Failed,
                };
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
                        problem,
                        left_behind,
                    };
                }
            }
        }
        cx.notify();
    }

    /// The server answers: its address and setup password are saved before anything more
    /// is asked of the person.
    fn dsync_cf_done(&mut self, server: Server, cx: &mut Context<Self>) {
        let Server {
            address,
            password,
            account,
            worker,
        } = server;
        let secrets = self.dsync_secrets_arc(cx);
        let field = cx.global::<SyncUi>().delu_server_own.clone();
        field.update(cx, |f, cx| f.set_text(&address, cx));
        let _ = prefs::update(|p| {
            p.delu_server_own.clone_from(&address);
            p.delu_cf_account = account;
            p.delu_cf_worker = worker.to_owned();
        });
        self.dsync_keep_half(address.clone(), true, cx);
        cx.spawn(async move |this, cx| {
            off_ui!(cx, async move {
                keep_password(secrets.as_ref(), &address, password.expose().to_owned()).await;
            })
            .await;
            let _ = this.update(cx, |_, cx| {
                cx.global_mut::<Flow>().stage = Stage::Ready;
                cx.notify();
            });
        })
        .detach();
    }

    fn dsync_cf_cancel(&mut self, cx: &mut Context<Self>) {
        let flow = cx.default_global::<Flow>();
        if let Some(setup) = &flow.setup {
            setup.cancel();
            flow.cancelling = true;
        } else {
            flow.stage = Stage::Before;
            cx.global_mut::<SyncUi>().sheet = DeluSheet::None;
        }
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
                let left = left_behind.map(|name| {
                    format!("A server named \u{201c}{name}\u{201d} may still be in your account. You can delete it on the Workers page.")
                });
                let said = [Some(problem.words().to_owned()), left]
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
                    Problem::AlreadyRunning => None,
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
