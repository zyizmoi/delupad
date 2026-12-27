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
use futures::channel::mpsc;

/// The id of Delupad's public sign-in client. Empty: the client does not exist yet, and
/// until it does the set-up reports itself as not available.
pub const CLIENT_ID: &str = "";

/// The ports the browser may come back to, the first free one: each is registered with the
/// sign-in client as `http://localhost:<port>/callback`. Unassigned by IANA (47558-47623),
/// below the range systems hand out themselves, and not wrangler's 8976.
pub const PORTS: [u16; 3] = [47613, 47614, 47615];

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
            ready_wait: Duration::from_mins(5),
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
}

/// The server that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// `https://…workers.dev`.
    pub address: String,
    /// The setup password, for the keychain.
    pub password: SecretValue,
    /// The name the person knows the account by.
    pub account: String,
    /// The Worker's name in that account.
    pub worker: &'static str,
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
    /// The person cancelled here.
    Cancelled,
    /// The person pressed Cancel on Cloudflare's page.
    Refused,
    /// The browser or the choice of an account took too long.
    TimedOut,
    /// Other programs hold every port the browser may come back to.
    PortBusy,
    /// No account was ticked.
    NoAccount,
    /// The account has no `workers.dev` name and Cloudflare would not take one from us. It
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
}

/// What the screen shows. [`State::Done`] or [`State::Ended`] is the last one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Open this address in the browser and wait. The person has to tick an account there.
    WaitingForBrowser {
        /// Cloudflare's sign-in page.
        url: String,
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
