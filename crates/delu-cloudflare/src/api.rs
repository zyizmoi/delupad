//! The one way to Cloudflare. Every request of this crate is a [`Call`], so there is no
//! way to ask for anything the set-up does not need. A write names a [`Worker`], which only
//! exists once Cloudflare has made an empty one for us under a free name ([`Call::Claim`],
//! which refuses a name that is taken), or a [`NoName`], which only exists once the read
//! said the account has no `workers.dev` name.
//!
//! An earlier set-up's Worker is named by the ids it kept ([`Worker::of`]), and only after
//! the account's list was read and has that id under that name.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_ports::{HttpMethod, HttpRequest, HttpResponse, SecretValue};
use serde_json::{Value, json};

use crate::{Config, Http};

/// Cloudflare's "confirm your e-mail first", as people report it; its pages do not list it.
const UNCONFIRMED: u64 = 10034;
/// "An account has exceeded the number of Workers allowed."
/// <https://developers.cloudflare.com/workers/observability/errors/>
const ACCOUNT_FULL: u64 = 10037;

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

/// The name of ours that `name` is.
pub(crate) fn known_name(name: &str) -> Option<&'static str> {
    NAMES.into_iter().find(|known| *known == name)
}

/// Whether an id may stand in an address.
pub(crate) fn is_worker_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// "Workers Admin": Cloudflare has nothing narrower that may make a Worker.
pub(crate) const SCOPE: &str = "workers-scripts.admin";

/// The secret of the server that holds the setup password.
pub(crate) const PASSWORD_SECRET: &str = "DELU_SYNC_CREATION_SECRET";

/// Cloudflare's "there is no workers.dev name", as its own tool reads it.
const NO_NAME: u64 = 10007;

const REQUEST_MS: u64 = 60_000;
/// A new address is asked again and again, so one question does not hold up cancel.
const CREATION_MS: u64 = 10_000;
const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";

/// An account id as it may stand in an address.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AccountId(String);

impl std::fmt::Debug for AccountId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccountId")
    }
}

impl AccountId {
    pub(crate) fn new(id: &str) -> Option<Self> {
        (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Self(id.to_owned()))
    }
}

/// A Worker this set-up made. Its id is Cloudflare's and is never given to another one,
/// so a delete by it cannot reach anybody else's.
#[derive(Debug, Clone)]
pub(crate) struct Worker {
    account: AccountId,
    name: &'static str,
    id: String,
}

impl Worker {
    /// The Worker in an answer about `name`, when it carries an id that may stand in an
    /// address.
    pub(crate) fn read(account: &AccountId, name: &'static str, result: &Value) -> Option<Self> {
        let id = result["id"].as_str()?;
        is_worker_id(id).then(|| Self::of(account, name, id))
    }

    /// The Worker an earlier set-up kept the ids of.
    pub(crate) fn of(account: &AccountId, name: &'static str, id: &str) -> Self {
        Self {
            account: account.clone(),
            name,
            id: id.to_owned(),
        }
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn name(&self) -> &'static str {
        self.name
    }
}

/// Our names that no Worker of the account has, the one to take first.
pub(crate) fn free(taken: &[String]) -> impl Iterator<Item = &'static str> {
    NAMES.into_iter().filter(|name| !has(taken, name))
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
    // "None" leads to a write, and a name that is there must never change: only an answer
    // that says so counts.
    if let Some(result) = result(response) {
        return match result.as_object().map(|r| r.get("subdomain")) {
            None if result.is_null() => none(),
            Some(Some(Value::Null)) => none(),
            Some(Some(Value::String(name))) if name.is_empty() => none(),
            Some(Some(Value::String(name)))
                if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') =>
            {
                WorkersName::Has(name.clone())
            }
            _ => WorkersName::Unknown,
        };
    }
    if error_code(response) == Some(NO_NAME) {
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
    /// Makes an empty Worker, only if no Worker has the name (409 otherwise). `mark` is its
    /// tag, by which it is known again when the answer is lost.
    Claim {
        account: &'a AccountId,
        name: &'static str,
        mark: &'a str,
    },
    /// The Worker of this name, to see whether it carries our mark.
    Find {
        account: &'a AccountId,
        name: &'static str,
    },
    Upload {
        worker: &'a Worker,
        boundary: &'a str,
        body: Vec<u8>,
    },
    /// One page of the account's Workers, with their ids, from page 1.
    WorkerPage {
        account: &'a AccountId,
        page: u64,
    },
    /// Sets the setup password of a Worker that is there.
    SetPassword {
        worker: &'a Worker,
        password: &'a SecretValue,
    },
    TurnOnAddress(&'a Worker),
    Delete {
        worker: &'a Worker,
        force: bool,
    },
    /// The server's own `GET /v1/creation`. Without the password it is refused, which
    /// still says what answers there.
    Creation {
        origin: &'a str,
        password: Option<&'a SecretValue>,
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

    #[expect(clippy::too_many_lines, reason = "one arm for each call there is")]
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
            Call::Claim {
                account,
                name,
                mark,
            } => signed(HttpMethod::Post, format!("{}/workers", workers(account)))
                .header("Content-Type", JSON)
                .body(
                    json!({
                        "name": name,
                        "tags": [mark],
                        "logpush": false,
                        "observability": { "enabled": false },
                        "subdomain": { "enabled": false, "previews_enabled": false },
                        "tail_consumers": [],
                    })
                    .to_string()
                    .into_bytes(),
                ),
            Call::Find { account, name } => signed(
                HttpMethod::Get,
                format!("{}/workers/{name}", workers(account)),
            ),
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
                signed(
                    HttpMethod::Delete,
                    format!("{}/workers/{}{force}", workers(&worker.account), worker.id),
                )
            }
            Call::WorkerPage { account, page } => signed(
                HttpMethod::Get,
                format!("{}/workers?page={page}&per_page=100", workers(account)),
            ),
            Call::SetPassword { worker, password } => {
                signed(HttpMethod::Put, format!("{}/secrets", script(worker)))
                    .header("Content-Type", JSON)
                    .body(
                        json!({
                            "name": PASSWORD_SECRET,
                            "text": password.expose(),
                            "type": "secret_text",
                        })
                        .to_string()
                        .into_bytes(),
                    )
            }
            Call::Creation { origin, password } => {
                let request = HttpRequest::new(HttpMethod::Get, format!("{origin}/v1/creation"));
                match password {
                    Some(password) => request.header(
                        "X-Delu-Creation-Secret",
                        URL_SAFE_NO_PAD.encode(password.expose()),
                    ),
                    None => request,
                }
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

/// One page of a list, and how many pages there are. Cloudflare says how many items there
/// are in all and how many go on a page. `None` when the answer does not say both, so that a
/// list cannot pass for whole without saying so.
pub(crate) fn page(response: &HttpResponse) -> Option<(Vec<Value>, u64)> {
    if !response.is_success() {
        return None;
    }
    let mut body: Value = serde_json::from_slice(&response.body).ok()?;
    if body["success"] != true {
        return None;
    }
    let info = &body["result_info"];
    let total = info["total_count"].as_u64()?;
    let per_page = info["per_page"].as_u64().filter(|n| *n > 0)?;
    match body["result"].take() {
        Value::Array(items) => Some((items, total.div_ceil(per_page))),
        _ => None,
    }
}

/// Whether the answer says that the account holds all the Workers it may.
pub(crate) fn full(response: &HttpResponse) -> bool {
    error_code(response) == Some(ACCOUNT_FULL)
}

/// Whether the answer says that the account's e-mail is not confirmed.
pub(crate) fn unconfirmed(response: &HttpResponse) -> bool {
    error_code(response) == Some(UNCONFIRMED)
}

fn error_code(response: &HttpResponse) -> Option<u64> {
    let body: Value = serde_json::from_slice(&response.body).ok()?;
    body["errors"][0]["code"].as_u64()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(info: &Value) -> Option<u64> {
        let body = json!({ "success": true, "result": [], "result_info": info });
        let response = HttpResponse {
            status: 200,
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        };
        page(&response).map(|(_, pages)| pages)
    }

    #[test]
    fn the_pages_of_a_list_come_from_its_size() {
        let listed = |total, per| pages(&json!({ "total_count": total, "per_page": per }));
        assert_eq!(listed(7, 100), Some(1));
        assert_eq!(listed(100, 100), Some(1));
        assert_eq!(listed(101, 100), Some(2));
        assert_eq!(listed(7, 0), None);
        assert_eq!(pages(&json!({ "per_page": 100 })), None);
        assert_eq!(pages(&json!({ "total_count": 7 })), None);
        assert_eq!(pages(&Value::Null), None);
    }
}
