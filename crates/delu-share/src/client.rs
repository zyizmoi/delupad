//! The sharer's side of the server's share routes, over the app's HTTP port.
//!
//! Nothing here decides when to send; see [`crate::send`].

use delu_crypt::b64_encode;
use delu_ports::{Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, RandomSource};
use serde::Deserialize;

use crate::address::ServerAddress;
use crate::error::Error;
use crate::link::LinkId;
use crate::record::SharingKey;
use crate::wire::{Publish, signed_headers};

/// How long one request may take.
const TIMEOUT_MS: u64 = 60_000;
const PASSWORD_HEADER: &str = "x-delu-publish-password";

/// Why the server, or the way to it, did not do what was asked. Nothing changed there.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Refusal {
    /// No answer.
    #[error("could not reach the server")]
    Offline,
    /// The server answers, but not for share links.
    #[error("this server does not keep share links")]
    NotSharing,
    /// The publish password is wrong.
    #[error("the publish password is wrong")]
    WrongPassword,
    /// The server does not know this sharing key: sharing was reset.
    #[error("the server does not take this device's sharing key")]
    UnknownKey,
    /// This device's clock is far from the server's.
    #[error("this device's clock is wrong")]
    Clock,
    /// The link was stopped or has expired.
    #[error("this link has ended")]
    Stopped,
    /// Another sharing key made the link.
    #[error("another device made this link")]
    NotYours,
    /// Another version is live; 0 when there is none.
    #[error("another version is live")]
    Conflict(u64),
    /// The version names pieces the server does not have.
    #[error("pieces are missing")]
    Missing(Vec<String>),
    /// Over a link's size.
    #[error("the note is too large to share")]
    TooLarge,
    /// The server holds as many links as it takes.
    #[error("the server has no room for another link")]
    TooManyLinks,
    /// The server's share of the disk is used.
    #[error("the server has no room left")]
    ServerFull,
    /// Too many requests.
    #[error("the server asks to wait")]
    Busy,
    /// An answer this build does not understand, by its status.
    #[error("the server answered {0}")]
    Server(u16),
    /// The link could not be locked or opened on this device.
    #[error(transparent)]
    Local(#[from] Error),
}

/// What lets a request list and stop links.
#[derive(Debug, Clone, Copy)]
pub enum Auth<'a> {
    /// The publish password: any device can list and stop with it.
    Password(&'a str),
    /// A sharing key the server let in.
    Key(&'a SharingKey),
}

/// One link as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Listed {
    /// Which link.
    pub id: String,
    /// Its live version.
    pub version: u64,
    /// When it ends, Unix milliseconds.
    pub expires_at: Option<i64>,
    /// When the live version arrived.
    pub updated_at: i64,
    /// The sharer's sealed record of it, base64url.
    pub record: String,
}

/// One server, reached through `http`.
#[derive(Debug, Clone, Copy)]
pub struct Client<'a, H: ?Sized, C: ?Sized> {
    /// Where the links are.
    pub server: &'a ServerAddress,
    /// The transport.
    pub http: &'a H,
    /// The time changes are signed with.
    pub clock: &'a C,
}

impl<H: HttpClient + ?Sized, C: Clock + ?Sized> Client<'_, H, C> {
    fn request(&self, method: HttpMethod, path: &str) -> HttpRequest {
        HttpRequest::new(method, format!("{}{path}", self.server)).timeout_ms(TIMEOUT_MS)
    }

    /// A request signed by `key`, in the form Delu Sync signs its own.
    fn signed<R: RandomSource>(
        &self,
        rng: &mut R,
        key: &SharingKey,
        method: HttpMethod,
        path: &str,
        body: Vec<u8>,
    ) -> Result<HttpRequest, Refusal> {
        let mut nonce = [0u8; 16];
        rng.fill(&mut nonce).map_err(|_| Error::Random)?;
        // The share routes use these three.
        let name = match method {
            HttpMethod::Get => "GET",
            HttpMethod::Delete => "DELETE",
            _ => "PUT",
        };
        let headers = signed_headers(
            key.signing(),
            name,
            self.server.as_str(),
            path,
            &body,
            self.clock.now_ms(),
            &nonce,
        )
        .map_err(Error::from)?;
        let mut request = self.request(method, path).body(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        Ok(request)
    }

    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Refusal> {
        let response = self
            .http
            .send(request)
            .await
            .map_err(|_| Refusal::Offline)?;
        if response.is_success() {
            Ok(response)
        } else {
            Err(refusal(&response))
        }
    }

    /// Lets a sharing key in. With `only`, every other key is put out.
    ///
    /// # Errors
    /// [`Refusal`].
    pub async fn add_key(
        &self,
        password: &str,
        public: &[u8; 32],
        only: bool,
    ) -> Result<(), Refusal> {
        let body = serde_json::json!({ "key": b64_encode(public), "only": only });
        let request = self
            .request(HttpMethod::Put, "/v1/share-keys")
            .header(PASSWORD_HEADER, password)
            .body(body.to_string().into_bytes());
        self.send(request).await.map(|_| ())
    }

    async fn as_owner<R: RandomSource>(
        &self,
        rng: &mut R,
        auth: Auth<'_>,
        method: HttpMethod,
        path: &str,
    ) -> Result<HttpResponse, Refusal> {
        let request = match auth {
            Auth::Password(password) => {
                self.request(method, path).header(PASSWORD_HEADER, password)
            }
            Auth::Key(key) => self.signed(rng, key, method, path, Vec::new())?,
        };
        self.send(request).await
    }

    /// Every live link on the server.
    ///
    /// # Errors
    /// [`Refusal`].
    pub async fn list<R: RandomSource>(
        &self,
        rng: &mut R,
        auth: Auth<'_>,
    ) -> Result<Vec<Listed>, Refusal> {
        #[derive(Deserialize)]
        struct List {
            links: Vec<Listed>,
        }
        let response = self
            .as_owner(rng, auth, HttpMethod::Get, "/v1/shares")
            .await?;
        serde_json::from_slice::<List>(&response.body)
            .map(|list| list.links)
            .map_err(|_| Refusal::NotSharing)
    }

    /// Stops a link for good. Stopping one that has ended is done too.
    ///
    /// # Errors
    /// [`Refusal`]; the link may still be live.
    pub async fn stop<R: RandomSource>(
        &self,
        rng: &mut R,
        auth: Auth<'_>,
        link: LinkId,
    ) -> Result<(), Refusal> {
        let path = format!("/v1/shares/{link}");
        self.as_owner(rng, auth, HttpMethod::Delete, &path)
            .await
            .map(|_| ())
    }

    pub(crate) async fn put_piece<R: RandomSource>(
        &self,
        rng: &mut R,
        key: &SharingKey,
        link: LinkId,
        piece: &str,
        bytes: Vec<u8>,
    ) -> Result<(), Refusal> {
        let path = format!("/v1/shares/{link}/pieces/{piece}");
        let request = self.signed(rng, key, HttpMethod::Put, &path, bytes)?;
        self.send(request).await.map(|_| ())
    }

    pub(crate) async fn publish<R: RandomSource>(
        &self,
        rng: &mut R,
        key: &SharingKey,
        link: LinkId,
        version: &Publish,
    ) -> Result<u64, Refusal> {
        #[derive(Deserialize)]
        struct Done {
            version: u64,
        }
        let path = format!("/v1/shares/{link}");
        let body = serde_json::to_vec(version).map_err(|_| Error::Unreadable)?;
        let request = self.signed(rng, key, HttpMethod::Put, &path, body)?;
        let response = self.send(request).await?;
        serde_json::from_slice::<Done>(&response.body)
            .map(|done| done.version)
            .map_err(|_| Refusal::NotSharing)
    }
}

/// What a refusing answer says.
fn refusal(response: &HttpResponse) -> Refusal {
    #[derive(Deserialize, Default)]
    struct Answer {
        #[serde(default)]
        error: Code,
        #[serde(default)]
        version: u64,
        #[serde(default)]
        missing: Vec<String>,
    }
    #[derive(Deserialize, Default)]
    struct Code {
        #[serde(default)]
        code: String,
    }
    let answer: Answer = serde_json::from_slice(&response.body).unwrap_or_default();
    match (response.status, answer.error.code.as_str()) {
        (401, "wrong_password") => Refusal::WrongPassword,
        (401, "clock_skew") => Refusal::Clock,
        (401, "bad_signature") => Refusal::UnknownKey,
        (403, "not_your_link") => Refusal::NotYours,
        (409, "version_conflict") => Refusal::Conflict(answer.version),
        (410, "stopped") => Refusal::Stopped,
        (422, "missing_pieces") => Refusal::Missing(answer.missing),
        (413, _) => Refusal::TooLarge,
        (429, _) => Refusal::Busy,
        (507, "too_many_links") => Refusal::TooManyLinks,
        (507, _) => Refusal::ServerFull,
        // A server without share links has no such route.
        (404 | 405, _) => Refusal::NotSharing,
        (status, _) => Refusal::Server(status),
    }
}
