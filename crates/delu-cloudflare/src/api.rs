//! The one way to Cloudflare. Every request of this crate is a [`Call`], so there is no
//! way to ask for anything the set-up does not need. A write names a [`Worker`], which only
//! exists for a name that was free when the account's Workers were read, or a [`NoName`],
//! which only exists once the read said the account has no `workers.dev` name.
//!
//! Update and remove (docs/spec/sync-server-button.md, slice 8) are calls that are here
//! already (`Upload`, `Delete`); they need a way to name the Worker of an earlier set-up.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_ports::{HttpMethod, HttpRequest, HttpResponse, SecretValue};
use serde_json::{Value, json};

use crate::{Config, Http};

/// The names the server may take, in this order.
const NAMES: [&str; 9] = [
    "delupad-sync",
    "delupad-sync-2",
    "delupad-sync-3",
    "delupad-sync-4",
    "delupad-sync-5",
    "delupad-sync-6",
    "delupad-sync-7",
    "delupad-sync-8",
    "delupad-sync-9",
];

/// "Workers Admin": Cloudflare has nothing narrower that may make a Worker.
pub(crate) const SCOPE: &str = "workers-scripts.admin";

/// Cloudflare's "there is no workers.dev name", as its own tool reads it.
const NO_NAME: u64 = 10007;

const REQUEST_MS: u64 = 60_000;
/// A new address is asked again and again, so one question does not hold up cancel.
const CREATION_MS: u64 = 10_000;
const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";

/// An account id as it may stand in an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountId(String);

impl AccountId {
    pub(crate) fn new(id: &str) -> Option<Self> {
        (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Self(id.to_owned()))
    }
}

/// The Worker this set-up makes.
#[derive(Debug, Clone)]
pub(crate) struct Worker {
    account: AccountId,
    name: &'static str,
}

impl Worker {
    /// The first of our names that no Worker of the account has.
    pub(crate) fn free(account: AccountId, taken: &[String]) -> Option<Self> {
        let name = NAMES.into_iter().find(|name| !has(taken, name))?;
        Some(Self { account, name })
    }

    pub(crate) fn name(&self) -> &'static str {
        self.name
    }
}

/// Our names that are Workers of the account already.
pub(crate) fn existing(taken: &[String]) -> Vec<String> {
    NAMES
        .into_iter()
        .filter(|name| has(taken, name))
        .map(str::to_owned)
        .collect()
}

fn has(taken: &[String], name: &str) -> bool {
    taken.iter().any(|t| t.eq_ignore_ascii_case(name))
}

/// An account that was read to have no `workers.dev` name.
#[derive(Debug)]
pub(crate) struct NoName(AccountId);

/// What the read of the account's `workers.dev` name said.
#[derive(Debug)]
pub(crate) enum WorkersName {
    Has(String),
    None(NoName),
    Unknown,
}

pub(crate) fn workers_name(account: &AccountId, response: &HttpResponse) -> WorkersName {
    let none = || WorkersName::None(NoName(account.clone()));
    if let Some(result) = result(response) {
        return match result["subdomain"].as_str() {
            Some(name) if !name.is_empty() => {
                if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    WorkersName::Has(name.to_owned())
                } else {
                    WorkersName::Unknown
                }
            }
            _ => none(),
        };
    }
    let code = serde_json::from_slice::<Value>(&response.body)
        .ok()
        .and_then(|body| body["errors"][0]["code"].as_u64());
    if code == Some(NO_NAME) || response.status == 404 {
        none()
    } else {
        WorkersName::Unknown
    }
}

/// Everything the set-up may ask for.
pub(crate) enum Call<'a> {
    Token {
        code: &'a str,
        verifier: &'a str,
        redirect: &'a str,
    },
    Revoke {
        token: &'a SecretValue,
        hint: &'static str,
    },
    Accounts,
    Workers(&'a AccountId),
    WorkersName(&'a AccountId),
    MakeWorkersName {
        missing: &'a NoName,
        name: &'a str,
    },
    Upload {
        worker: &'a Worker,
        boundary: &'a str,
        body: Vec<u8>,
    },
    TurnOnAddress(&'a Worker),
    Delete {
        worker: &'a Worker,
        force: bool,
    },
    /// The new server's own `GET /v1/creation`.
    Creation {
        origin: &'a str,
        password: &'a SecretValue,
    },
}

/// No answer came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lost;

pub(crate) struct Api {
    http: Http,
    dash: String,
    cloudflare: String,
    client_id: String,
    pub(crate) token: Option<SecretValue>,
}

impl Api {
    pub(crate) fn new(config: &Config, http: Http) -> Self {
        Self {
            http,
            dash: config.dash.clone(),
            cloudflare: config.api.clone(),
            client_id: config.client_id.clone(),
            token: None,
        }
    }

    pub(crate) async fn send(&self, call: Call<'_>) -> Result<HttpResponse, Lost> {
        let limit = match call {
            Call::Creation { .. } => CREATION_MS,
            _ => REQUEST_MS,
        };
        let request = self.request(call).timeout_ms(limit);
        self.http.send(request).await.map_err(|_| Lost)
    }

    fn request(&self, call: Call<'_>) -> HttpRequest {
        let v4 = format!("{}/client/v4", self.cloudflare);
        let workers = |a: &AccountId| format!("{v4}/accounts/{}/workers", a.0);
        let script = |w: &Worker| format!("{}/scripts/{}", workers(&w.account), w.name);
        let signed = |method, url: String| {
            let request = HttpRequest::new(method, url);
            match &self.token {
                Some(t) => request.header("Authorization", format!("Bearer {}", t.expose())),
                None => request,
            }
        };
        let form = |path: &str, pairs: &[(&str, &str)]| {
            HttpRequest::new(HttpMethod::Post, format!("{}{path}", self.dash))
                .header("Content-Type", FORM)
                .body(query(pairs).into_bytes())
        };
        match call {
            Call::Token {
                code,
                verifier,
                redirect,
            } => form(
                "/oauth2/token",
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", redirect),
                    ("client_id", &self.client_id),
                    ("code_verifier", verifier),
                ],
            ),
            Call::Revoke { token, hint } => form(
                "/oauth2/revoke",
                &[
                    ("token", token.expose()),
                    ("token_type_hint", hint),
                    ("client_id", &self.client_id),
                ],
            ),
            Call::Accounts => signed(HttpMethod::Get, format!("{v4}/accounts?per_page=50")),
            Call::Workers(a) => signed(HttpMethod::Get, format!("{}/scripts", workers(a))),
            Call::WorkersName(a) => signed(HttpMethod::Get, format!("{}/subdomain", workers(a))),
            Call::MakeWorkersName { missing, name } => signed(
                HttpMethod::Put,
                format!("{}/subdomain", workers(&missing.0)),
            )
            .header("Content-Type", JSON)
            .body(json!({ "subdomain": name }).to_string().into_bytes()),
            Call::Upload {
                worker,
                boundary,
                body,
            } => signed(HttpMethod::Put, script(worker))
                .header(
                    "Content-Type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(body),
            Call::TurnOnAddress(worker) => {
                signed(HttpMethod::Post, format!("{}/subdomain", script(worker)))
                    .header("Content-Type", JSON)
                    .body(br#"{"enabled":true,"previews_enabled":false}"#.to_vec())
            }
            Call::Delete { worker, force } => {
                let force = if force { "?force=true" } else { "" };
                signed(HttpMethod::Delete, format!("{}{force}", script(worker)))
            }
            Call::Creation { origin, password } => {
                HttpRequest::new(HttpMethod::Get, format!("{origin}/v1/creation")).header(
                    "X-Delu-Creation-Secret",
                    URL_SAFE_NO_PAD.encode(password.expose()),
                )
            }
        }
    }
}

/// The `result` of a good answer of the API.
pub(crate) fn result(response: &HttpResponse) -> Option<Value> {
    if !response.is_success() {
        return None;
    }
    let mut body: Value = serde_json::from_slice(&response.body).ok()?;
    (body["success"] == true).then(|| body["result"].take())
}

/// `a=b&c=d`, percent-encoded.
pub(crate) fn query(pairs: &[(&str, &str)]) -> String {
    let encode = |text: &str| {
        text.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._\x7e".contains(&b) {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}
