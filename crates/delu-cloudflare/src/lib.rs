//! Set up with Cloudflare (docs/spec/sync-server-button.md): the person signs in at
//! Cloudflare in their browser, and the finished sync server is put in their own account.
//!
//! [`Cloudflare::start`] is the one function a screen calls. It runs on a thread of its own
//! and hands back a [`Setup`]: the [`State`]s to show, the answers to what it asks (which of
//! several accounts; another server when there is one), and cancel. However it ends, the
//! permission is given back to Cloudflare, and without a server no Worker of its making is
//! left (or [`Ended::left_behind`] names it).
//!
//! Nothing here writes to disk or a log. The setup password goes to the caller in
//! [`Server`], and keeping it is the caller's job.
//!
//! The crate is native only: on wasm32 it compiles to nothing.
#![cfg(not(target_arch = "wasm32"))]

mod api;
mod callback;
#[cfg(feature = "fake")]
pub mod fake;
mod flow;
mod upload;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use delu_ports::{HttpClient, SecretValue};
use futures::channel::{mpsc, oneshot};

/// The id of Delupad's public sign-in client at Cloudflare. It is not a secret: the client is
/// public (code flow with PKCE), it has no client secret, and every sign-in link carries the id.
pub const CLIENT_ID: &str = "9f0b795e9e05ecae8c696a3484c30359";

/// The ports the browser may come back to, the first free one: each is registered with the
/// sign-in client as `http://localhost:<port>/callback`. Unassigned by IANA (47558-47623),
/// below the range systems hand out themselves, and not wrangler's 8976.
pub const PORTS: [u16; 3] = [47613, 47614, 47615];

/// The version of the finished server this crate's build puts up
/// (`delu_sync_server::SERVER_VERSION`; a test holds the two together).
pub const SERVER_VERSION: u32 = 1;

/// The dashboard page that gives an account its `workers.dev` name.
pub const WORKERS_PAGE: &str = "https://dash.cloudflare.com/?to=/:account/workers-and-pages";

/// The transport the caller gives: every request goes out through it. It must not follow
/// redirects. It is polled inside a tokio runtime.
pub type Http = Arc<dyn HttpClient + Send + Sync>;

/// The finished server (`scripts/sync-worker-build.sh`) as the app carries it: each file
/// zlib-compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerFiles {
    /// `build/index.js`.
    pub script: &'static [u8],
    /// `build/index_bg.wasm`.
    pub wasm: &'static [u8],
}

/// Where the set-up talks to and how long it waits. [`Config::default`] is Cloudflare;
/// tests point it at a fake on this computer.
#[derive(Debug, Clone)]
pub struct Config {
    /// The sign-in client.
    pub client_id: String,
    /// Where the person signs in and tokens are made and given back.
    pub dash: String,
    /// Cloudflare's API.
    pub api: String,
    /// [`PORTS`]. 0 takes any free port.
    pub ports: Vec<u16>,
    /// The server's address instead of `https://<worker>.<name>.workers.dev`. Tests only.
    pub server: Option<String>,
    /// How long the browser may take.
    pub browser_wait: Duration,
    /// How long an answer to what the set-up asks may take.
    pub choice_wait: Duration,
    /// How long a new address may take to answer.
    pub ready_wait: Duration,
    /// When the screen is told that it takes longer than usual.
    pub slow_after: Duration,
    /// The pause between two questions to a new address, and before a retry.
    pub pause: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            client_id: CLIENT_ID.to_owned(),
            dash: "https://dash.cloudflare.com".to_owned(),
            api: "https://api.cloudflare.com".to_owned(),
            ports: PORTS.to_vec(),
            server: None,
            browser_wait: Duration::from_mins(30),
            choice_wait: Duration::from_mins(10),
            ready_wait: Duration::from_mins(15),
            slow_after: Duration::from_secs(20),
            pause: Duration::from_secs(1),
        }
    }
}

/// A Cloudflare account the sign-in opens.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    /// Cloudflare's id of the account.
    pub id: String,
    /// The name the person knows it by.
    pub name: String,
}

// Without the id, which must reach no log.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// The Worker a set-up made or took over, as the app keeps it to change it later. The ids
/// reach no log: [`std::fmt::Debug`] leaves them out.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    account: Account,
    worker: &'static str,
    worker_id: String,
}

impl Target {
    /// `None` when the words name nothing a set-up could have made: only the names a
    /// set-up takes can be changed or removed.
    #[must_use]
    pub fn new(account: Account, worker: &str, worker_id: &str) -> Option<Self> {
        let worker = api::known_name(worker)?;
        api::AccountId::new(&account.id)?;
        api::is_worker_id(worker_id).then(|| Self {
            account,
            worker,
            worker_id: worker_id.to_owned(),
        })
    }

    /// The account the Worker is in.
    #[must_use]
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// The Worker's name.
    #[must_use]
    pub fn worker(&self) -> &'static str {
        self.worker
    }

    /// Cloudflare's id of the Worker.
    #[must_use]
    pub fn worker_id(&self) -> &str {
        &self.worker_id
    }
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("account", &self.account)
            .field("worker", &self.worker)
            .finish_non_exhaustive()
    }
}

/// A change to a server a set-up made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Puts this build's server in its place. What it holds, and its secrets, stay.
    Update,
    /// Gives it a new setup password, which is asked to be kept first.
    ResetPassword,
    /// Deletes the Worker and all it holds.
    Remove,
}

/// What a run of the engine is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Job {
    SetUp,
    Change(Change, Target),
}

/// A Delupad server is in the account already. The likely reason is that the person syncs
/// with it on another device and wants to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlreadyThere {
    /// The account it is in.
    pub account: Account,
    /// The Workers that have a name of ours.
    pub servers: Vec<String>,
    /// The name another server would take.
    pub next: &'static str,
}

/// What the screen answers.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Account(String),
    MakeAnother,
    UseExisting,
    Kept,
}

/// The server that was made, or taken over.
#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    /// `https://…workers.dev`.
    pub address: String,
    /// The setup password, for the keychain.
    pub password: SecretValue,
    /// The name the person knows the account by.
    pub account: String,
    /// The Worker's name in that account.
    pub worker: &'static str,
    /// Cloudflare's ids of the account and the Worker, to change it later.
    pub account_id: String,
    /// See `account_id`.
    pub worker_id: String,
}

// Without the ids, which must reach no log.
impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("account", &self.account)
            .field("worker", &self.worker)
            .finish_non_exhaustive()
    }
}

/// Why a set-up ended without a server.
///
/// Not `#[non_exhaustive]`: the screen matches every reason, so that a new one does not
/// compile until it has words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Cloudflare takes no Worker from an account whose e-mail is not confirmed: the
    /// person presses the link in Cloudflare's mail, then tries again.
    EmailNotConfirmed,
    /// The account has all the Workers its plan allows (error 10037): one has to go before
    /// another can be made.
    AccountFull,
    /// The person cancelled here.
    Cancelled,
    /// The account the server is in was not ticked.
    OtherAccount,
    /// The account was read whole, and the Worker is not in it.
    Gone,
    /// The Worker to take over does not answer as a Delupad server: it was not touched.
    NotOurs,
    /// The person pressed Cancel on Cloudflare's page.
    Refused,
    /// The browser or the choice of an account took too long.
    TimedOut,
    /// Other programs hold every port the browser may come back to.
    PortBusy,
    /// No account was ticked.
    NoAccount,
    /// The account has no `workers.dev` name and Cloudflare would not, or could not, make
    /// one for us. It
    /// gives one when its Workers page is first opened ([`WORKERS_PAGE`]).
    NoWorkersName,
    /// Every name the server could take (`delupad-sync`, `-2` to `-9`) is a Worker already.
    NameTaken,
    /// The server was put up, but its address did not answer in time.
    NeverAnswered,
    /// Cloudflare could not be reached.
    Offline,
    /// Cloudflare or the server said no, or answered in a way Delupad does not know.
    Failed,
}

/// How a set-up ended without a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// Why.
    pub why: Why,
    /// A Worker that may still be in the account because removing it failed: tell the
    /// person its name.
    pub left_behind: Option<&'static str>,
    /// Nothing was sent that could have changed a server that was there before.
    pub unchanged: bool,
}

/// What the screen shows. [`State::Done`] or [`State::Ended`] is the last one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Open this address in the browser and wait. The person has to tick an account there.
    WaitingForBrowser {
        /// Cloudflare's sign-in page.
        url: String,
    },
    /// Keep this setup password, then answer with [`Setup::password_kept`]: the server takes
    /// it next. `address` is the server's, when it is one a set-up takes over.
    KeepPassword {
        /// The server's address, when the engine is the one that knows it.
        address: Option<String>,
        /// The password to keep.
        password: SecretValue,
    },
    /// Several accounts were ticked: answer with [`Setup::choose`].
    ChooseAccount(Vec<Account>),
    /// The server is being put in the account.
    SettingUp,
    /// The server is in the account, and its address is asked until it answers.
    Connecting,
    /// There is one already: answer with [`Setup::make_another`], or cancel.
    AlreadyThere(AlreadyThere),
    /// The server is there, and its address takes longer than usual to answer.
    TakingLonger,
    /// The server answers.
    Done(Server),
    /// The [`Change`] is made.
    Changed,
    /// There is no server.
    Ended(Ended),
}

/// Why [`Cloudflare::start`] started nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotStarted {
    /// This build has no sign-in client or no server files.
    NotAvailable,
    /// A set-up is running.
    AlreadyRunning,
    /// The system gave no thread.
    NoThread,
}

/// What [`Setup::take_states`] hands out; the last state ends the stream.
pub type States = mpsc::UnboundedReceiver<State>;

/// One running set-up. Dropping it cancels.
#[derive(Debug)]
pub struct Setup {
    states: mpsc::UnboundedReceiver<State>,
    answers: mpsc::UnboundedSender<Answer>,
    cancelled: Arc<AtomicBool>,
}

impl Setup {
    /// The next state, or `None` after the last one.
    pub async fn next(&mut self) -> Option<State> {
        futures::StreamExt::next(&mut self.states).await
    }

    /// The states as a stream of their own, so that one task can wait for them while
    /// another answers or cancels. After this, [`Setup::next`] gives nothing.
    pub fn take_states(&mut self) -> States {
        let (_, none) = mpsc::unbounded();
        std::mem::replace(&mut self.states, none)
    }

    /// Chooses the account with this id, after [`State::ChooseAccount`].
    pub fn choose(&self, account_id: &str) {
        let answer = Answer::Account(account_id.to_owned());
        let _ = self.answers.unbounded_send(answer);
    }

    /// Makes one more server beside the one there, after [`State::AlreadyThere`].
    pub fn make_another(&self) {
        let _ = self.answers.unbounded_send(Answer::MakeAnother);
    }

    /// Takes over the server that is there with a new setup password, after
    /// [`State::AlreadyThere`].
    pub fn use_existing(&self) {
        let _ = self.answers.unbounded_send(Answer::UseExisting);
    }

    /// The password of [`State::KeepPassword`] is kept.
    pub fn password_kept(&self) {
        let _ = self.answers.unbounded_send(Answer::Kept);
    }

    /// Stops the set-up. What was made is removed and the permission given back before
    /// the last state, which is [`Why::Cancelled`], or [`State::Done`] when it was too late.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The set-up, one at a time.
#[derive(Debug)]
pub struct Cloudflare {
    config: Config,
    server: Option<ServerFiles>,
    running: Arc<AtomicBool>,
}

impl Cloudflare {
    /// `server` is `None` in a build that carries no finished server.
    ///
    /// ```
    /// use delu_cloudflare::{Cloudflare, Config};
    /// assert!(!Cloudflare::new(Config::default(), None).available());
    /// ```
    #[must_use]
    pub fn new(config: Config, server: Option<ServerFiles>) -> Self {
        Self {
            config,
            server,
            running: Arc::default(),
        }
    }

    /// Whether the screen offers the set-up at all.
    #[must_use]
    pub fn available(&self) -> bool {
        self.server.is_some() && !self.config.client_id.is_empty()
    }

    /// Starts a set-up.
    ///
    /// # Errors
    /// [`NotStarted`].
    pub fn start(&self, http: Http) -> Result<Setup, NotStarted> {
        self.run(http, Job::SetUp)
    }

    /// Starts a change to the server a set-up made. Its states end with [`State::Changed`]
    /// or [`State::Ended`].
    ///
    /// # Errors
    /// [`NotStarted`].
    pub fn change(&self, http: Http, change: Change, target: Target) -> Result<Setup, NotStarted> {
        self.run(http, Job::Change(change, target))
    }

    /// The version the server at `address` says it is, asked once and without a password.
    /// `None` when it says none.
    pub fn server_version(&self, http: Http, address: &str) -> oneshot::Receiver<Option<u32>> {
        let (send, answer) = oneshot::channel();
        let config = self.config.clone();
        // A test's fake answers for every address, so that none is asked for real.
        let address = config.server.clone().unwrap_or_else(|| address.to_owned());
        // A thread that did not start drops the sender, which the caller reads as "none".
        let _ = std::thread::Builder::new()
            .name("delu-cloudflare".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                if let Ok(runtime) = runtime {
                    let api = api::Api::new(&config, http);
                    let _ = send.send(runtime.block_on(flow::version(&api, &address)));
                }
            });
        answer
    }

    fn run(&self, http: Http, job: Job) -> Result<Setup, NotStarted> {
        let files = self
            .server
            .filter(|_| self.available())
            .ok_or(NotStarted::NotAvailable)?;
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(NotStarted::AlreadyRunning);
        }
        let (states, shown) = mpsc::unbounded();
        let (answers, answered) = mpsc::unbounded();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flow = flow::Flow {
            config: self.config.clone(),
            job,
            unchanged: true,
            files,
            http,
            states,
            answers: answered,
            cancelled: cancelled.clone(),
        };
        let running = self.running.clone();
        std::thread::Builder::new()
            .name("delu-cloudflare".into())
            .spawn(move || flow.run(&running))
            .map_err(|_| {
                self.running.store(false, Ordering::SeqCst);
                NotStarted::NoThread
            })?;
        Ok(Setup {
            states: shown,
            answers,
            cancelled,
        })
    }
}
