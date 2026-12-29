//! The steps, in order, on the set-up's own thread.
//!
//! A request that is on its way is always waited for, never dropped, so that what it did is
//! known before anything is cleaned up; cancel is looked at between the steps and ends every
//! wait at once.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_native::OsRandomSource;
use delu_ports::{CallbackParams, HttpResponse, RandomSource as _, SecretValue};
use futures::FutureExt as _;
use futures::channel::mpsc;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::time::Instant;

use crate::api::{self, AccountId, Api, Call, Lost, NoName, SCOPE, Worker, WorkersName};
use crate::callback::Callback;
use crate::upload;
use crate::{
    Account, AlreadyThere, Answer, Change, Config, Ended, Http, Job, Server, ServerFiles, State,
    Target, Why,
};

/// How often a wait looks for the browser, the choice and cancel.
const TICK: Duration = Duration::from_millis(100);
/// Good answers in a row before an address counts: Cloudflare can say 404 again just
/// after it has answered well.
const GOOD_ANSWERS: u32 = 3;
const TRIES: u32 = 3;
/// How many `workers.dev` names are tried for an account that has none.
const NAME_TRIES: u32 = 5;
/// The most pages of Workers that are read, 100 to a page.
const MAX_PAGES: u64 = 20;

pub(crate) struct Flow {
    pub(crate) config: Config,
    pub(crate) job: Job,
    /// No write that could have changed a server that was there is on record.
    pub(crate) unchanged: bool,
    pub(crate) files: ServerFiles,
    pub(crate) http: Http,
    pub(crate) states: mpsc::UnboundedSender<State>,
    pub(crate) answers: mpsc::UnboundedReceiver<Answer>,
    pub(crate) cancelled: Arc<AtomicBool>,
}

/// What a run that succeeded has to say.
enum Outcome {
    Server(Box<Server>),
    Changed,
}

/// What this set-up has, or may have, put in the account.
enum Made {
    /// Cloudflare said it made this Worker.
    Ours(Worker),
    /// The claim of this name got no clear answer: ours only if it carries `mark`.
    Unsure {
        account: AccountId,
        name: &'static str,
        mark: String,
    },
}

impl Made {
    fn name(&self) -> &'static str {
        match self {
            Self::Ours(worker) => worker.name(),
            Self::Unsure { name, .. } => name,
        }
    }
}

impl Flow {
    pub(crate) fn run(mut self, running: &AtomicBool) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        // A panic must not leave the set-up "running" for good, or the screen waiting.
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
            runtime.map(|runtime| runtime.block_on(self.all()))
        }));
        let outcome = match outcome {
            Ok(Ok(outcome)) => outcome,
            _ => Err((Why::Failed, None)),
        };
        // Free before the last state is seen, so that "Try again" can start at once.
        running.store(false, Ordering::SeqCst);
        let unchanged = self.unchanged;
        self.tell(match outcome {
            Ok(Outcome::Server(server)) => State::Done(*server),
            Ok(Outcome::Changed) => State::Changed,
            Err((why, left_behind)) => State::Ended(Ended {
                why,
                left_behind,
                unchanged,
            }),
        });
    }

    fn tell(&self, state: State) {
        let _ = self.states.unbounded_send(state);
    }

    fn go_on(&self) -> Result<(), Why> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err(Why::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Sleeps, unless cancelled.
    async fn pause(&self, time: Duration) -> Result<(), Why> {
        let until = Instant::now() + time;
        loop {
            self.go_on()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            tokio::time::sleep(left.min(TICK)).await;
        }
    }

    /// What was done, or why it was not and what is left behind.
    async fn all(&mut self) -> Result<Outcome, (Why, Option<&'static str>)> {
        let none = |why| (why, None);
        let callback = Callback::bind(&self.config.ports).map_err(|e| {
            none(if e.kind() == std::io::ErrorKind::AddrInUse {
                Why::PortBusy
            } else {
                Why::Failed
            })
        })?;
        let redirect = callback.redirect_uri();
        let (code, verifier) = self.browser(callback).await.map_err(none)?;
        self.tell(State::SettingUp);
        let mut api = Api::new(&self.config, self.http.clone());
        let refresh = token(&mut api, &code, &verifier, &redirect)
            .await
            .map_err(none)?;

        // From here the permission is given back, and what was made removed, on every way.
        let mut made = None;
        // A panic in a step is a failure like any other: what follows still runs.
        let job = self.job.clone();
        let mut outcome = AssertUnwindSafe(async {
            match job {
                Job::SetUp => self
                    .set_up(&api, &mut made)
                    .await
                    .map(Box::new)
                    .map(Outcome::Server),
                Job::Change(change, target) => self
                    .change(&api, change, &target)
                    .await
                    .map(|()| Outcome::Changed),
            }
        })
        .catch_unwind()
        .await
        .unwrap_or(Err(Why::Failed));
        // A Worker made here is taken away again. A change to one that was there cannot
        // be taken back: cancel was too late.
        if made.is_some()
            && let Err(why) = self.go_on()
        {
            outcome = Err(why);
        }
        let mut left_behind = None;
        if outcome.is_err()
            && let Some(made) = &made
            && !AssertUnwindSafe(self.remove(&api, made))
                .catch_unwind()
                .await
                .unwrap_or(false)
        {
            left_behind = Some(made.name());
        }
        if let Some(refresh) = &refresh {
            self.give_back(&api, refresh, "refresh_token").await;
        }
        if let Some(token) = &api.token {
            self.give_back(&api, token, "access_token").await;
        }
        outcome.map_err(|why| (why, left_behind))
    }

    /// Sends the person to Cloudflare and waits for the code. The listener is closed on
    /// the way out.
    async fn browser(&self, callback: Callback) -> Result<(String, String), Why> {
        let verifier = URL_SAFE_NO_PAD.encode(random::<32>()?);
        let state = URL_SAFE_NO_PAD.encode(random::<24>()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let url = format!(
            "{}/oauth2/auth?{}",
            self.config.dash,
            api::query(&[
                ("response_type", "code"),
                ("client_id", &self.config.client_id),
                ("redirect_uri", &callback.redirect_uri()),
                ("scope", SCOPE),
                ("state", &state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ])
        );
        self.tell(State::WaitingForBrowser { url });
        let until = Instant::now() + self.config.browser_wait;
        let params: CallbackParams = loop {
            self.go_on()?;
            if let Some(params) = callback.poll(&state) {
                break params;
            }
            if Instant::now() >= until {
                return Err(Why::TimedOut);
            }
            tokio::time::sleep(TICK).await;
        };
        match (params.get("code"), params.get("error")) {
            (Some(code), None) => Ok((code.to_owned(), verifier)),
            (_, Some("access_denied")) => Err(Why::Refused),
            _ => Err(Why::Failed),
        }
    }

    async fn set_up(&mut self, api: &Api, made: &mut Option<Made>) -> Result<Server, Why> {
        self.go_on()?;
        let (account, shown) = self.account(api).await?;

        self.go_on()?;
        let listed = good(api.send(Call::Workers(&account)).await)?;
        let taken: Vec<String> = listed
            .as_array()
            .ok_or(Why::Failed)?
            .iter()
            .filter_map(|w| w["id"].as_str().map(str::to_owned))
            .collect();
        let next = api::free(&taken).next().ok_or(Why::NameTaken)?;
        let servers = api::existing(&taken);
        if !servers.is_empty() {
            self.tell(State::AlreadyThere(AlreadyThere {
                account: shown.clone(),
                servers: servers.clone(),
                next,
            }));
            let take_over = self
                .answer(|answer| match answer {
                    Answer::UseExisting => Some(true),
                    Answer::MakeAnother => Some(false),
                    _ => None,
                })
                .await?;
            self.tell(State::SettingUp);
            if take_over {
                return self.take_over(api, &account, shown, &servers).await;
            }
        }

        self.go_on()?;
        let response = api
            .send(Call::WorkersName(&account))
            .await
            .map_err(|Lost| Why::Offline)?;
        let name = match api::workers_name(&account, &response) {
            WorkersName::Has(name) => name,
            WorkersName::None(missing) => self.make_name(api, &account, missing).await?,
            WorkersName::Unknown => return Err(refused(&response)),
        };
        let password = SecretValue::new(hex(&random::<16>()?));
        let boundary = format!("delupad-{}", hex(&random::<16>()?));
        let body = upload::body(self.files, Some(&password), &boundary).ok_or(Why::Failed)?;

        let worker = self.claim(api, &account, &taken, made).await?;

        self.go_on()?;
        good(
            api.send(Call::Upload {
                worker: &worker,
                boundary: &boundary,
                body,
            })
            .await,
        )?;

        self.go_on()?;
        good(api.send(Call::TurnOnAddress(&worker)).await)?;

        let address = self
            .config
            .server
            .clone()
            .unwrap_or_else(|| format!("https://{}.{name}.workers.dev", worker.name()));
        self.tell(State::Connecting);
        self.ready(api, &address, &password, false).await?;
        Ok(Server {
            address,
            password,
            account: shown.name,
            account_id: shown.id,
            worker: worker.name(),
            worker_id: worker.id().to_owned(),
        })
    }

    /// Gives the server that is there a new setup password, once it has answered as ours.
    /// Nothing else about it changes, and it is never removed.
    async fn take_over(
        &mut self,
        api: &Api,
        account: &AccountId,
        shown: Account,
        servers: &[String],
    ) -> Result<Server, Why> {
        self.go_on()?;
        let name = self.workers_dev_name(api, account).await?;
        let workers = self.workers(api, account).await?;
        let mut found = None;
        for server in servers {
            self.go_on()?;
            // Cloudflare compares names without case.
            let Some((id, server)) = workers
                .iter()
                .find(|(_, other)| other.eq_ignore_ascii_case(server))
                .and_then(|(id, _)| Some((id, api::known_name(server)?)))
            else {
                continue;
            };
            let address = self.address(server, &name);
            if version(api, &address).await.is_some() {
                found = Some((Worker::of(account, server, id), address));
                break;
            }
        }
        let (worker, address) = found.ok_or(Why::NotOurs)?;
        if !api::is_worker_id(worker.id()) {
            return Err(Why::Failed);
        }
        let password = SecretValue::new(hex(&random::<16>()?));
        self.keep(Some(&address), &password).await?;
        self.set_password(api, &worker, &address, &password).await?;
        Ok(Server {
            address,
            password,
            account: shown.name,
            account_id: shown.id,
            worker: worker.name(),
            worker_id: worker.id().to_owned(),
        })
    }

    /// Changes the Worker an earlier set-up made, found by the ids it kept.
    async fn change(&mut self, api: &Api, change: Change, target: &Target) -> Result<(), Why> {
        self.go_on()?;
        let accounts = self.accounts(api).await?;
        if !accounts.iter().any(|a| a.id == target.account().id) {
            return Err(Why::OtherAccount);
        }
        let account = AccountId::new(&target.account().id).ok_or(Why::Failed)?;
        self.go_on()?;
        // Gone only when the whole list was read and has no Worker with its id.
        let workers = self.workers(api, &account).await?;
        let Some((_, name)) = workers.iter().find(|(id, _)| id == target.worker_id()) else {
            // For a removal that is what was asked for: the answer to an earlier one was
            // lost, or the app ended before it forgot the server.
            return match change {
                Change::Remove => Ok(()),
                Change::Update | Change::ResetPassword => Err(Why::Gone),
            };
        };
        if !name.eq_ignore_ascii_case(target.worker()) {
            return Err(Why::Failed);
        }
        let worker = Worker::of(&account, target.worker(), target.worker_id());
        match change {
            Change::Update => self.update(api, &account, &worker).await,
            Change::ResetPassword => {
                let name = self.workers_dev_name(api, &account).await?;
                let address = self.address(worker.name(), &name);
                let password = SecretValue::new(hex(&random::<16>()?));
                self.keep(None, &password).await?;
                self.set_password(api, &worker, &address, &password).await
            }
            Change::Remove => {
                self.go_on()?;
                self.unchanged = false;
                if self.remove(api, &Made::Ours(worker)).await {
                    Ok(())
                } else {
                    Err(Why::Failed)
                }
            }
        }
    }

    /// Puts this build's server over the one there; its secrets and its storage stay.
    async fn update(&mut self, api: &Api, account: &AccountId, worker: &Worker) -> Result<(), Why> {
        let name = self.workers_dev_name(api, account).await?;
        let address = self.address(worker.name(), &name);
        // Another device may have updated it, to this version or a newer one. A server that
        // does not say which it is may be newer: nothing is put over it.
        if version(api, &address).await.ok_or(Why::Offline)? >= crate::SERVER_VERSION {
            return Ok(());
        }
        let boundary = format!("delupad-{}", hex(&random::<16>()?));
        let body = upload::body(self.files, None, &boundary).ok_or(Why::Failed)?;
        self.go_on()?;
        let upload = Call::Upload {
            worker,
            boundary: &boundary,
            body,
        };
        self.write(api, upload).await
    }

    /// Hands the caller the password to keep, and waits until it says it has.
    async fn keep(&mut self, address: Option<&str>, password: &SecretValue) -> Result<(), Why> {
        self.tell(State::KeepPassword {
            address: address.map(str::to_owned),
            password: password.clone(),
        });
        self.answer(|answer| (answer == Answer::Kept).then_some(()))
            .await
    }

    /// Gives a server that is there its new password, and waits until it takes it: for some
    /// seconds Cloudflare still answers with the one before.
    async fn set_password(
        &mut self,
        api: &Api,
        worker: &Worker,
        address: &str,
        password: &SecretValue,
    ) -> Result<(), Why> {
        self.go_on()?;
        self.tell(State::SettingUp);
        self.write(api, Call::SetPassword { worker, password })
            .await?;
        // The server has the new password now, whatever the wait says: there is no way back,
        // and a cancel is too late.
        self.tell(State::Connecting);
        let _ = self.ready(api, address, password, true).await;
        Ok(())
    }

    /// A request that changes a server that was there. Only a refusal is known to have left
    /// it as it was; once it is sent, a cancel is too late.
    async fn write(&mut self, api: &Api, call: Call<'_>) -> Result<(), Why> {
        self.unchanged = false;
        let response = api.send(call).await.map_err(|Lost| Why::Offline)?;
        if (400..500).contains(&response.status) {
            self.unchanged = true;
        }
        if response.is_success() && api::result(&response).is_some() {
            Ok(())
        } else {
            Err(refused(&response))
        }
    }

    /// Where a Worker of the account answers.
    fn address(&self, worker: &str, workers_dev: &str) -> String {
        self.config
            .server
            .clone()
            .unwrap_or_else(|| format!("https://{worker}.{workers_dev}.workers.dev"))
    }

    /// The account's `workers.dev` name, which one with a server has.
    async fn workers_dev_name(&self, api: &Api, account: &AccountId) -> Result<String, Why> {
        let response = api
            .send(Call::WorkersName(account))
            .await
            .map_err(|Lost| Why::Offline)?;
        match api::workers_name(account, &response) {
            WorkersName::Has(name) => Ok(name),
            _ => Err(refused(&response)),
        }
    }

    /// Every Worker of the account, as (id, name): all pages, or an error.
    async fn workers(&self, api: &Api, account: &AccountId) -> Result<Vec<(String, String)>, Why> {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            self.go_on()?;
            let response = api
                .send(Call::WorkerPage { account, page })
                .await
                .map_err(|Lost| Why::Offline)?;
            let (workers, pages) = api::page(&response).ok_or_else(|| refused(&response))?;
            for worker in workers {
                let (Some(id), Some(name)) = (worker["id"].as_str(), worker["name"].as_str())
                else {
                    return Err(Why::Failed);
                };
                all.push((id.to_owned(), name.to_owned()));
            }
            if page >= pages {
                return Ok(all);
            }
        }
        Err(Why::Failed)
    }

    /// Takes the first free name by making an empty Worker under it, which Cloudflare
    /// refuses for a name that is taken: nothing made since the list is ever written over.
    async fn claim(
        &self,
        api: &Api,
        account: &AccountId,
        taken: &[String],
        made: &mut Option<Made>,
    ) -> Result<Worker, Why> {
        let mark = format!("delupad-setup-{}", hex(&random::<16>()?));
        for name in api::free(taken) {
            self.go_on()?;
            // From this request on the Worker may be there, whatever comes back.
            *made = Some(Made::Unsure {
                account: account.clone(),
                name,
                mark: mark.clone(),
            });
            let response = api
                .send(Call::Claim {
                    account,
                    name,
                    mark: &mark,
                })
                .await
                .map_err(|Lost| Why::Offline)?;
            if (400..500).contains(&response.status) {
                *made = None;
                if response.status == 409 {
                    continue;
                }
                return Err(refused(&response));
            }
            let worker = api::result(&response)
                .and_then(|result| Worker::read(account, name, &result))
                .ok_or(Why::Failed)?;
            *made = Some(Made::Ours(worker.clone()));
            return Ok(worker);
        }
        Err(Why::NameTaken)
    }

    /// Waits for an answer of the screen that `pick` takes; others are dropped.
    async fn answer<T>(&mut self, pick: impl Fn(Answer) -> Option<T>) -> Result<T, Why> {
        let until = Instant::now() + self.config.choice_wait;
        loop {
            self.go_on()?;
            if let Ok(answer) = self.answers.try_recv()
                && let Some(picked) = pick(answer)
            {
                return Ok(picked);
            }
            if Instant::now() >= until {
                return Err(Why::TimedOut);
            }
            tokio::time::sleep(TICK).await;
        }
    }

    /// The accounts the sign-in opens.
    async fn accounts(&self, api: &Api) -> Result<Vec<Account>, Why> {
        let listed = good(api.send(Call::Accounts).await)?;
        Ok(listed
            .as_array()
            .ok_or(Why::Failed)?
            .iter()
            .filter_map(|a| {
                Some(Account {
                    id: a["id"].as_str()?.to_owned(),
                    name: a["name"].as_str()?.to_owned(),
                })
            })
            .collect())
    }

    /// The account to use, and how to show it.
    async fn account(&mut self, api: &Api) -> Result<(AccountId, Account), Why> {
        let accounts = self.accounts(api).await?;
        let account = match accounts.as_slice() {
            [] => return Err(Why::NoAccount),
            [only] => only.clone(),
            _ => {
                self.tell(State::ChooseAccount(accounts.clone()));
                let chosen = self
                    .answer(|answer| match answer {
                        Answer::Account(id) => accounts.iter().find(|a| a.id == id).cloned(),
                        _ => None,
                    })
                    .await?;
                self.tell(State::SettingUp);
                chosen
            }
        };
        let id = AccountId::new(&account.id).ok_or(Why::Failed)?;
        Ok((id, account))
    }

    /// Makes the `workers.dev` name of an account that has none, as most new accounts do.
    /// The name is public, so it says nothing about the person. After a 5xx or a lost answer
    /// it may have been made: it is read again, and only that same name is asked for.
    async fn make_name(
        &self,
        api: &Api,
        account: &AccountId,
        missing: NoName,
    ) -> Result<String, Why> {
        // `None`: the last read did not say that there is no name, so nothing is sent.
        let mut missing = Some(missing);
        let mut name = random_name()?;
        let mut unclear = false;
        let mut why = Why::NoWorkersName;
        for turn in 0..NAME_TRIES {
            self.go_on()?;
            if let Some(missing) = &missing {
                let call = Call::MakeWorkersName {
                    missing,
                    name: &name,
                };
                match api.send(call).await {
                    Ok(r) if api::result(&r).is_some() => return Ok(name),
                    Ok(r) if api::unconfirmed(&r) => return Err(Why::EmailNotConfirmed),
                    // Our permission does not reach this far.
                    Ok(r) if matches!(r.status, 401 | 403) => return Err(Why::NoWorkersName),
                    // Refused, and none was made: another name.
                    Ok(r) if !unclear && (400..500).contains(&r.status) => {
                        name = random_name()?;
                        continue;
                    }
                    Ok(_) => why = Why::NoWorkersName,
                    Err(Lost) => why = Why::Offline,
                }
                unclear = true;
            }
            self.pause(self.config.pause * (2 << turn)).await?;
            let read = api.send(Call::WorkersName(account)).await;
            missing = match read.map(|r| api::workers_name(account, &r)) {
                Ok(WorkersName::Has(name)) => return Ok(name),
                Ok(WorkersName::None(none)) => Some(none),
                Ok(WorkersName::Unknown) => {
                    why = Why::NoWorkersName;
                    None
                }
                Err(Lost) => {
                    why = Why::Offline;
                    None
                }
            };
        }
        Err(why)
    }

    /// Waits for the address to take the password. An answer that is not our server's (no
    /// error code of ours) means that Cloudflare does not know the address everywhere yet.
    /// With `changing`, a server that refuses may still have the password before.
    async fn ready(
        &self,
        api: &Api,
        origin: &str,
        password: &SecretValue,
        changing: bool,
    ) -> Result<(), Why> {
        let start = Instant::now();
        let mut good = 0;
        let mut told = false;
        loop {
            self.go_on()?;
            let password = Some(password);
            match api.send(Call::Creation { origin, password }).await {
                Ok(response) if response.status == 204 => good += 1,
                answer => {
                    good = 0;
                    if !changing && answer.is_ok_and(|response| is_refusal(&response)) {
                        return Err(Why::Failed);
                    }
                }
            }
            if good == GOOD_ANSWERS {
                return Ok(());
            }
            let waited = start.elapsed();
            if waited >= self.config.ready_wait {
                return Err(Why::NeverAnswered);
            }
            if waited >= self.config.slow_after && !std::mem::replace(&mut told, true) {
                self.tell(State::TakingLonger);
            }
            self.pause(self.config.pause).await?;
        }
    }

    /// Removes what this set-up made, and only that. True when none of it is left.
    async fn remove(&self, api: &Api, made: &Made) -> bool {
        for turn in 0..TRIES {
            let force = turn > 0;
            let worker = match made {
                Made::Ours(worker) => Some(worker.clone()),
                Made::Unsure {
                    account,
                    name,
                    mark,
                } => match api.send(Call::Find { account, name }).await {
                    Ok(response) if response.status == 404 => return true,
                    Ok(response) => match api::result(&response) {
                        // Somebody else's: nothing of ours is there.
                        Some(found) if !has_tag(&found, mark) => return true,
                        found => found.and_then(|w| Worker::read(account, name, &w)),
                    },
                    Err(Lost) => None,
                },
            };
            if let Some(worker) = &worker
                && let Ok(response) = api.send(Call::Delete { worker, force }).await
                && (response.is_success() || response.status == 404)
            {
                return true;
            }
            tokio::time::sleep(self.config.pause).await;
        }
        false
    }

    /// Gives a token back. One that cannot be given back ends by itself within the hour.
    async fn give_back(&self, api: &Api, token: &SecretValue, hint: &'static str) {
        for _ in 0..TRIES {
            if let Ok(response) = api.send(Call::Revoke { token, hint }).await
                && response.is_success()
            {
                return;
            }
            tokio::time::sleep(self.config.pause).await;
        }
    }
}

/// The version the server at `address` says it is.
pub(crate) async fn version(api: &Api, address: &str) -> Option<u32> {
    let call = Call::Creation {
        origin: address,
        password: None,
    };
    let response = api.send(call).await.ok()?;
    response.header("x-delu-sync-version")?.parse().ok()
}

fn has_tag(worker: &Value, mark: &str) -> bool {
    worker["tags"]
        .as_array()
        .is_some_and(|tags| tags.iter().any(|t| t == mark))
}

/// An error of our own server, other than "slow down".
fn is_refusal(response: &HttpResponse) -> bool {
    response.status != 429
        && serde_json::from_slice::<Value>(&response.body)
            .is_ok_and(|body| body["error"]["code"].is_string())
}

/// Swaps the code for a token and returns the refresh token, should one come.
async fn token(
    api: &mut Api,
    code: &str,
    verifier: &str,
    redirect: &str,
) -> Result<Option<SecretValue>, Why> {
    let response = api
        .send(Call::Token {
            code,
            verifier,
            redirect,
        })
        .await
        .map_err(|Lost| Why::Offline)?;
    let body: Value = serde_json::from_slice(&response.body).map_err(|_| Why::Failed)?;
    let token = body["access_token"]
        .as_str()
        .filter(|_| response.is_success())
        .ok_or(Why::Failed)?;
    api.token = Some(SecretValue::new(token));
    Ok(body["refresh_token"].as_str().map(SecretValue::new))
}

fn good(answer: Result<HttpResponse, Lost>) -> Result<Value, Why> {
    let response = answer.map_err(|Lost| Why::Offline)?;
    api::result(&response).ok_or_else(|| refused(&response))
}

/// Why an answer of the API that is not a good one ends the set-up.
fn refused(response: &HttpResponse) -> Why {
    if api::unconfirmed(response) {
        Why::EmailNotConfirmed
    } else if api::full(response) {
        Why::AccountFull
    } else {
        Why::Failed
    }
}

fn random<const N: usize>() -> Result<[u8; N], Why> {
    let mut bytes = [0; N];
    OsRandomSource.fill(&mut bytes).map_err(|_| Why::Failed)?;
    Ok(bytes)
}

/// `notes-` and eight letters and digits.
fn random_name() -> Result<String, Why> {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let tail: String = random::<8>()?
        .iter()
        .filter_map(|b| LETTERS.get(usize::from(b % 32)).map(|&c| char::from(c)))
        .collect();
    Ok(format!("notes-{tail}"))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut hex, b| {
        // Writing to a String cannot fail.
        let _ = write!(hex, "{b:02x}");
        hex
    })
}
