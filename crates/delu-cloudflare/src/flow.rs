//! The steps, in order, on the set-up's own thread.
//!
//! A request that is on its way is always waited for, never dropped, so that what it did is
//! known before anything is cleaned up; cancel is looked at between the steps and ends every
//! wait at once.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_native::OsRandomSource;
use delu_ports::{CallbackParams, HttpResponse, RandomSource as _, SecretValue};
use futures::channel::mpsc;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::time::Instant;

use crate::api::{self, AccountId, Api, Call, Lost, NoName, SCOPE, Worker, WorkersName};
use crate::callback::Callback;
use crate::upload;
use crate::{Account, Config, Ended, Http, Server, ServerFiles, State, Why};

/// How often a wait looks for the browser, the choice and cancel.
const TICK: Duration = Duration::from_millis(100);
/// Good answers in a row before an address counts: Cloudflare can say 404 again just
/// after it has answered well.
const GOOD_ANSWERS: u32 = 3;
const TRIES: u32 = 3;
/// How many `workers.dev` names are tried for an account that has none.
const NAME_TRIES: u32 = 5;

pub(crate) struct Flow {
    pub(crate) config: Config,
    pub(crate) files: ServerFiles,
    pub(crate) http: Http,
    pub(crate) states: mpsc::UnboundedSender<State>,
    pub(crate) chosen: mpsc::UnboundedReceiver<String>,
    pub(crate) cancelled: Arc<AtomicBool>,
    /// Our names that were Workers of the account already.
    pub(crate) existing: Vec<String>,
}

impl Flow {
    pub(crate) fn run(mut self, running: &AtomicBool) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let outcome = match runtime {
            Ok(runtime) => runtime.block_on(self.all()),
            Err(_) => Err((Why::Failed, None)),
        };
        // Free before the last state is seen, so that "Try again" can start at once.
        running.store(false, Ordering::SeqCst);
        let existing = std::mem::take(&mut self.existing);
        self.tell(match outcome {
            Ok((address, password)) => State::Done(Server {
                address,
                password,
                existing,
            }),
            Err((why, left_behind)) => State::Ended(Ended {
                why,
                left_behind,
                existing,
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

    /// The server's address and password, or why there is none and what is left behind.
    async fn all(&mut self) -> Result<(String, SecretValue), (Why, Option<&'static str>)> {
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
        let mut outcome = self.set_up(&api, &mut made).await;
        if let Err(why) = self.go_on() {
            outcome = Err(why);
        }
        let mut left_behind = None;
        if outcome.is_err()
            && let Some(worker) = &made
            && !self.remove(&api, worker).await
        {
            left_behind = Some(worker.name());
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

    async fn set_up(
        &mut self,
        api: &Api,
        made: &mut Option<Worker>,
    ) -> Result<(String, SecretValue), Why> {
        self.go_on()?;
        let account = self.account(api).await?;

        self.go_on()?;
        let listed = good(api.send(Call::Workers(&account)).await)?;
        let taken: Vec<String> = listed
            .as_array()
            .ok_or(Why::Failed)?
            .iter()
            .filter_map(|w| w["id"].as_str().map(str::to_owned))
            .collect();
        self.existing = api::existing(&taken);
        let worker = Worker::free(account.clone(), &taken).ok_or(Why::NameTaken)?;

        self.go_on()?;
        let response = api
            .send(Call::WorkersName(&account))
            .await
            .map_err(|Lost| Why::Offline)?;
        let (name, wait) = match api::workers_name(&account, &response) {
            WorkersName::Has(name) => (name, self.config.ready_wait),
            WorkersName::None(missing) => (
                self.make_name(api, &missing).await?,
                self.config.new_name_wait,
            ),
            WorkersName::Unknown => return Err(Why::Failed),
        };
        let password = SecretValue::new(hex(&random::<16>()?));
        let boundary = format!("delupad-{}", hex(&random::<16>()?));
        let body = upload::body(self.files, &password, &boundary).ok_or(Why::Failed)?;

        self.go_on()?;
        // From this request on the Worker may be there, whatever comes back.
        *made = Some(worker.clone());
        let answer = api
            .send(Call::Upload {
                worker: &worker,
                boundary: &boundary,
                body,
            })
            .await;
        if let Ok(response) = &answer
            && (400..500).contains(&response.status)
        {
            *made = None;
        }
        good(answer)?;

        self.go_on()?;
        good(api.send(Call::TurnOnAddress(&worker)).await)?;

        let address = self
            .config
            .server
            .clone()
            .unwrap_or_else(|| format!("https://{}.{name}.workers.dev", worker.name()));
        self.ready(api, &address, &password, wait).await?;
        Ok((address, password))
    }

    async fn account(&mut self, api: &Api) -> Result<AccountId, Why> {
        let listed = good(api.send(Call::Accounts).await)?;
        let accounts: Vec<Account> = listed
            .as_array()
            .ok_or(Why::Failed)?
            .iter()
            .filter_map(|a| {
                Some(Account {
                    id: a["id"].as_str()?.to_owned(),
                    name: a["name"].as_str()?.to_owned(),
                })
            })
            .collect();
        let id = match accounts.as_slice() {
            [] => return Err(Why::NoAccount),
            [only] => only.id.clone(),
            _ => {
                self.tell(State::ChooseAccount(accounts.clone()));
                let until = Instant::now() + self.config.choice_wait;
                let id = loop {
                    self.go_on()?;
                    if let Ok(id) = self.chosen.try_recv()
                        && accounts.iter().any(|a| a.id == id)
                    {
                        break id;
                    }
                    if Instant::now() >= until {
                        return Err(Why::TimedOut);
                    }
                    tokio::time::sleep(TICK).await;
                };
                self.tell(State::SettingUp);
                id
            }
        };
        AccountId::new(&id).ok_or(Why::Failed)
    }

    /// Makes the `workers.dev` name of an account that has none, as most new accounts do.
    /// The name is public, so it says nothing about the person.
    async fn make_name(&self, api: &Api, missing: &NoName) -> Result<String, Why> {
        for _ in 0..NAME_TRIES {
            self.go_on()?;
            let name = random_name()?;
            let response = api
                .send(Call::MakeWorkersName {
                    missing,
                    name: &name,
                })
                .await
                .map_err(|Lost| Why::Offline)?;
            match response.status {
                _ if api::result(&response).is_some() => return Ok(name),
                // Our permission does not reach this far.
                401 | 403 => break,
                _ => {}
            }
        }
        Err(Why::NoWorkersName)
    }

    /// Waits for the new address. An answer that is not our server's (no error code of
    /// ours) means that Cloudflare does not know the address everywhere yet.
    async fn ready(
        &self,
        api: &Api,
        origin: &str,
        password: &SecretValue,
        wait: Duration,
    ) -> Result<(), Why> {
        let until = Instant::now() + wait;
        let mut good = 0;
        let mut told = false;
        loop {
            self.go_on()?;
            match api.send(Call::Creation { origin, password }).await {
                Ok(response) if response.status == 204 => good += 1,
                answer => {
                    good = 0;
                    if answer.is_ok_and(|response| is_refusal(&response)) {
                        return Err(Why::Failed);
                    }
                    if !std::mem::replace(&mut told, true) {
                        self.tell(State::NotReadyYet);
                    }
                }
            }
            if good == GOOD_ANSWERS {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(Why::NeverAnswered);
            }
            self.pause(self.config.pause).await?;
        }
    }

    /// Removes the Worker. True when it is gone.
    async fn remove(&self, api: &Api, worker: &Worker) -> bool {
        for turn in 0..TRIES {
            let force = turn > 0;
            if let Ok(response) = api.send(Call::Delete { worker, force }).await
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
    api::result(&response).ok_or(Why::Failed)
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
