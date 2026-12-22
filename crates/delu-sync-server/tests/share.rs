//! Share links over HTTP, from a sharer's signed change to what a reader's browser gets.

#![cfg(feature = "axum")]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
use delu_crypt::{b64_decode, b64_encode, generate_signing_key, signing_public_bytes};
use delu_ports::SequenceRandomSource;
use delu_share::{
    LinkId, Opening, Page, Picture, Publish, ReadingKey, Sealed, picture_ref, seal_page,
    signed_headers,
};
use delu_sync_server::http_axum::{AxumState, router};
use delu_sync_server::share::{ReaderFiles, ShareLimits, ShareStore, Sharing};
use delu_sync_server::{CreationGate, Limits, ServerConfig};
use ed25519_dalek::SigningKey;
use tower::ServiceExt as _;

const ORIGIN: &str = "https://notes.example";
const PASSWORD: &str = "the-publish-password";
const NOW: i64 = 1_800_000_000_000;
const PEER: &str = "203.0.113.7:4000";
/// The sharer in the tests that use the files directly.
const BY: &str = "the-sharing-key";

struct Server {
    app: axum::Router,
    clock: Arc<AtomicI64>,
    key: SigningKey,
    data: tempfile::TempDir,
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    fn code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

fn state() -> AxumState {
    AxumState::in_memory(ServerConfig {
        origin: ORIGIN.into(),
        creation_gate: CreationGate::Closed,
        limits: Limits::default(),
        challenge_secret: [1; 32],
    })
}

fn sharing_key(seed: u8) -> SigningKey {
    generate_signing_key(&mut SequenceRandomSource::new(vec![seed; 32])).unwrap()
}

impl Server {
    /// A server with sharing on and one sharing key let in.
    async fn new() -> Self {
        Self::with(ShareLimits::default()).await
    }

    async fn with(limits: ShareLimits) -> Self {
        let data = tempfile::tempdir().unwrap();
        let store = ShareStore::open(data.path(), limits).unwrap();
        let files = ReaderFiles {
            glue: b"glue",
            wasm: b"wasm",
        };
        let clock = Arc::new(AtomicI64::new(NOW));
        let now = Arc::clone(&clock);
        let state = state()
            .with_clock(move || now.load(Ordering::SeqCst))
            .with_sharing(Sharing::new(store, PASSWORD, ORIGIN, files));
        let server = Self {
            app: router(state),
            clock,
            key: sharing_key(3),
            data,
        };
        assert_eq!(server.let_in(&server.key, false).await.status, 200);
        server
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn pass(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let mut request = request.body(Body::from(body)).unwrap();
        let peer: SocketAddr = PEER.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn get(&self, path: &str) -> Reply {
        self.send("GET", path, &[], Vec::new()).await
    }

    async fn signed(&self, key: &SigningKey, method: &str, path: &str, body: Vec<u8>) -> Reply {
        let headers =
            signed_headers(key, method, ORIGIN, path, &body, self.now(), &[5; 16]).unwrap();
        self.send(method, path, &headers, body).await
    }

    async fn owner(&self, method: &str, path: &str) -> Reply {
        let password = [("x-delu-publish-password", PASSWORD.to_owned())];
        self.send(method, path, &password, Vec::new()).await
    }

    async fn let_in(&self, key: &SigningKey, only: bool) -> Reply {
        let body = serde_json::json!({
            "key": b64_encode(&signing_public_bytes(key)),
            "only": only,
        });
        let password = [("x-delu-publish-password", PASSWORD.to_owned())];
        self.send(
            "PUT",
            "/v1/share-keys",
            &password,
            body.to_string().into_bytes(),
        )
        .await
    }

    async fn upload(&self, note: &Note, sealed: &Sealed) {
        for (id, bytes) in &sealed.pieces {
            let path = format!("/v1/shares/{}/pieces/{id}", note.link);
            let reply = self.signed(&self.key, "PUT", &path, bytes.clone()).await;
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
        }
    }

    async fn publish(&self, note: &Note, version: &Publish) -> Reply {
        let path = format!("/v1/shares/{}", note.link);
        let body = serde_json::to_vec(version).unwrap();
        self.signed(&self.key, "PUT", &path, body).await
    }

    /// Uploads and publishes, as a sharer does.
    async fn share(&self, note: &Note, sealed: &Sealed, replaces: u64) -> Reply {
        self.upload(note, sealed).await;
        self.publish(note, &version(sealed, replaces)).await
    }

    /// What a reader's browser ends up showing, fetched piece by piece.
    async fn read(&self, note: &Note) -> Option<String> {
        let manifest = self.get(&format!("/v1/shares/{}", note.link)).await;
        if manifest.status != 200 {
            return None;
        }
        let mut opening = Opening::new(&note.key, note.link, &manifest.body).unwrap();
        for id in opening.needed() {
            let piece = self
                .get(&format!("/v1/shares/{}/pieces/{id}", note.link))
                .await;
            assert_eq!(piece.status, 200);
            opening.add(id, &piece.body).unwrap();
        }
        Some(opening.page().unwrap())
    }
}

struct Note {
    link: LinkId,
    key: ReadingKey,
    rng: std::sync::Mutex<SequenceRandomSource>,
}

impl Note {
    fn new(seed: u8) -> Self {
        let mut rng =
            SequenceRandomSource::new((0..=250).map(|b: u8| b.wrapping_add(seed)).collect());
        Self {
            link: LinkId::random(&mut rng).unwrap(),
            key: ReadingKey::random(&mut rng).unwrap(),
            rng: std::sync::Mutex::new(rng),
        }
    }

    /// The note saying `words`, with a picture of `picture`.
    fn sealed(&self, words: &str, picture: u8) -> Sealed {
        let page = Page {
            html: format!("<p>{words}</p><img src=\"{}\">", picture_ref(0)),
            pictures: vec![Picture {
                mime: "image/png".into(),
                bytes: vec![picture; 100],
            }],
        };
        seal_page(&mut *self.rng.lock().unwrap(), &self.key, self.link, &page).unwrap()
    }
}

fn version(sealed: &Sealed, replaces: u64) -> Publish {
    Publish {
        replaces,
        expires_at: None,
        manifest: b64_encode(&sealed.manifest),
        record: b64_encode(b"sealed record"),
        pieces: sealed.pieces.iter().map(|p| p.0.to_string()).collect(),
    }
}

#[tokio::test]
async fn a_note_is_shared_and_read() {
    let server = Server::new().await;
    let note = Note::new(1);
    let sealed = note.sealed("Hello", 1);
    // The server says which pieces it lacks.
    let early = server.publish(&note, &version(&sealed, 0)).await;
    assert_eq!(
        (early.status, early.code().as_str()),
        (422, "missing_pieces")
    );
    assert_eq!(
        early.json()["missing"],
        serde_json::json!([sealed.pieces[0].0.to_string()])
    );
    let made = server.share(&note, &sealed, 0).await;
    assert_eq!(
        (made.status, made.json()["version"].as_u64()),
        (200, Some(1))
    );
    let read = server.read(&note).await.unwrap();
    assert!(
        read.starts_with("<p>Hello</p><img src=\"data:image/png;base64,"),
        "{read}"
    );
}

#[tokio::test]
async fn unsigned_and_wrongly_signed_changes_are_refused() {
    let server = Server::new().await;
    let note = Note::new(1);
    let sealed = note.sealed("Hello", 1);
    assert_eq!(server.share(&note, &sealed, 0).await.status, 200);

    let link = format!("/v1/shares/{}", note.link);
    let piece = format!("{link}/pieces/{}", sealed.pieces[0].0);
    let next = serde_json::to_vec(&version(&note.sealed("Changed", 1), 1)).unwrap();
    let stranger = sharing_key(9);
    for (method, path, body) in [
        ("PUT", piece.as_str(), sealed.pieces[0].1.clone()),
        ("PUT", link.as_str(), next.clone()),
        ("DELETE", link.as_str(), Vec::new()),
        ("GET", "/v1/shares", Vec::new()),
    ] {
        let unsigned = server.send(method, path, &[], body.clone()).await;
        assert_eq!(unsigned.status, 401, "{method} {path}");
        let strange = server.signed(&stranger, method, path, body.clone()).await;
        assert_eq!(strange.status, 401, "{method} {path}");
    }
    // A signature is for one body, one path and about now.
    let headers = signed_headers(
        &server.key,
        "PUT",
        ORIGIN,
        &link,
        b"other",
        server.now(),
        &[5; 16],
    );
    let swapped = server
        .send("PUT", &link, &headers.unwrap(), next.clone())
        .await;
    assert_eq!(swapped.code(), "bad_signature");
    let old = server.now() - 6 * 60_000;
    let headers = signed_headers(&server.key, "PUT", ORIGIN, &link, &next, old, &[5; 16]).unwrap();
    let late = server.send("PUT", &link, &headers, next.clone()).await;
    assert_eq!(late.code(), "clock_skew");
    // Reader and sharer alike: the link is as it was.
    assert!(
        server
            .read(&note)
            .await
            .unwrap()
            .starts_with("<p>Hello</p>")
    );
}

#[tokio::test]
async fn a_stopped_link_answers_like_an_unknown_one() {
    let server = Server::new().await;
    let (stopped, expired, never) = (Note::new(1), Note::new(2), Note::new(3));
    let sealed = stopped.sealed("Hello", 1);
    assert_eq!(server.share(&stopped, &sealed, 0).await.status, 200);
    let short = expired.sealed("Soon gone", 2);
    server.upload(&expired, &short).await;
    let mut short_version = version(&short, 0);
    short_version.expires_at = Some(server.now() + 60_000);
    assert_eq!(server.publish(&expired, &short_version).await.status, 200);

    assert_eq!(
        server
            .owner("DELETE", &format!("/v1/shares/{}", stopped.link))
            .await
            .status,
        200
    );
    server.pass(60_000);

    let unknown = server.get(&format!("/v1/shares/{}", never.link)).await;
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (404, "not_found")
    );
    for path in [
        format!("/v1/shares/{}", stopped.link),
        format!("/v1/shares/{}", expired.link),
        format!("/v1/shares/{}/pieces/{}", stopped.link, sealed.pieces[0].0),
        format!("/v1/shares/{}/pieces/{}", expired.link, short.pieces[0].0),
        "/v1/shares/not-a-link".to_owned(),
    ] {
        let reply = server.get(&path).await;
        assert_eq!(reply.status, unknown.status, "{path}");
        assert_eq!(reply.body, unknown.body, "{path}");
        assert_eq!(reply.headers, unknown.headers, "{path}");
    }
    // The reader page does not say either.
    let page = |note: &Note| format!("/s/{}", note.link);
    let fresh = server.get(&page(&never)).await;
    for note in [&stopped, &expired] {
        assert_eq!(server.get(&page(note)).await.body, fresh.body);
    }
    // Neither id is used again.
    for (note, sealed) in [(&stopped, &sealed), (&expired, &short)] {
        let again = server.publish(note, &version(sealed, 0)).await;
        assert_eq!((again.status, again.code().as_str()), (410, "stopped"));
    }
    let listed = server.owner("GET", "/v1/shares").await;
    assert_eq!(listed.json()["links"], serde_json::json!([]));
}

#[tokio::test]
async fn an_older_copy_cannot_replace_a_newer_one() {
    let server = Server::new().await;
    let note = Note::new(1);
    let first = note.sealed("first", 1);
    assert_eq!(server.share(&note, &first, 0).await.status, 200);
    let second = note.sealed("second", 1);
    let send = version(&second, 1);
    assert_eq!(server.publish(&note, &send).await.status, 200);
    // The answer was lost and the same send comes again.
    let again = server.publish(&note, &send).await;
    assert_eq!(
        (again.status, again.json()["version"].as_u64()),
        (200, Some(2))
    );
    // A device that only ever saw the first version.
    for replaces in [0, 1] {
        let stale = server
            .publish(&note, &version(&note.sealed("stale", 1), replaces))
            .await;
        assert_eq!(
            (stale.status, stale.code().as_str()),
            (409, "version_conflict")
        );
        assert_eq!(stale.json()["version"].as_u64(), Some(2));
    }
    assert!(server.read(&note).await.unwrap().contains("second"));
}

#[tokio::test]
async fn a_new_version_is_never_seen_half_done() {
    let server = Server::new().await;
    let note = Note::new(1);
    let first = note.sealed("first", 1);
    assert_eq!(server.share(&note, &first, 0).await.status, 200);
    let before = server.read(&note).await.unwrap();

    // The new version's piece is up, but nothing names it yet: readers see the old one whole.
    let second = note.sealed("second", 2);
    server.upload(&note, &second).await;
    assert_eq!(server.read(&note).await.unwrap(), before);
    let new_piece = format!("/v1/shares/{}/pieces/{}", note.link, second.pieces[0].0);
    assert_eq!(server.get(&new_piece).await.status, 404);
    // A send cut off before the switch leaves the same.
    let current = server
        .data
        .path()
        .join("shares/links")
        .join(note.link.to_string());
    std::fs::write(current.join("current.tmp"), b"half").unwrap();
    assert_eq!(server.read(&note).await.unwrap(), before);

    assert_eq!(
        server.publish(&note, &version(&second, 1)).await.status,
        200
    );
    assert!(server.read(&note).await.unwrap().contains("second"));
    // What only the old version used is gone, so a reader caught between asks again.
    let old_piece = format!("/v1/shares/{}/pieces/{}", note.link, first.pieces[0].0);
    assert_eq!(server.get(&old_piece).await.status, 404);
    assert!(
        !current
            .join("pieces")
            .join(first.pieces[0].0.to_string())
            .exists()
    );
}

#[tokio::test]
async fn wrong_passwords_are_counted_and_then_nothing_is_tried() {
    let server = Server::new().await;
    let guess = [("x-delu-publish-password", "wrong".to_owned())];
    for _ in 0..5 {
        let reply = server.send("GET", "/v1/shares", &guess, Vec::new()).await;
        assert_eq!(reply.code(), "wrong_password");
    }
    let right = server.owner("GET", "/v1/shares").await;
    assert_eq!(right.status, StatusCode::TOO_MANY_REQUESTS.as_u16());
    server.pass(60_000);
    assert_eq!(server.owner("GET", "/v1/shares").await.status, 200);
}

#[tokio::test]
async fn a_new_key_can_put_the_others_out() {
    let server = Server::new().await;
    let note = Note::new(1);
    assert_eq!(
        server
            .share(&note, &note.sealed("Hello", 1), 0)
            .await
            .status,
        200
    );
    assert_eq!(server.let_in(&sharing_key(9), true).await.status, 200);
    let next = serde_json::to_vec(&version(&note.sealed("From the old key", 1), 1)).unwrap();
    let path = format!("/v1/shares/{}", note.link);
    assert_eq!(
        server.signed(&server.key, "PUT", &path, next).await.status,
        401
    );
    assert!(server.read(&note).await.unwrap().contains("Hello"));
}

/// A small file still takes a disk block, so it counts as one against the server's limit.
#[tokio::test]
async fn tiny_pieces_cannot_pass_the_server_limit() {
    let server = Server::with(ShareLimits {
        server_bytes: 64 * 1024,
        ..ShareLimits::default()
    })
    .await;
    let note = Note::new(1);
    let mut kept = 0;
    for n in 0..40u128 {
        let id = delu_crypt::BlobId::from_bytes(n.to_be_bytes());
        let path = format!("/v1/shares/{}/pieces/{id}", note.link);
        let reply = server.signed(&server.key, "PUT", &path, vec![1]).await;
        kept += u32::from(reply.status == 200);
    }
    // Sixteen blocks fit, and one of them says whose link it is.
    assert_eq!(kept, 15);
}

/// Only the very same send is answered as done again.
#[tokio::test]
async fn a_resend_that_differs_is_not_called_done() {
    let server = Server::new().await;
    let note = Note::new(1);
    let sealed = note.sealed("Hello", 1);
    assert_eq!(server.share(&note, &sealed, 0).await.status, 200);
    let same = server.publish(&note, &version(&sealed, 0)).await;
    assert_eq!(
        (same.status, same.json()["version"].as_u64()),
        (200, Some(1))
    );
    let mut with_expiry = version(&sealed, 0);
    with_expiry.expires_at = Some(NOW + 1000);
    let mut with_record = version(&sealed, 0);
    with_record.record = b64_encode(b"another record");
    for differs in [with_expiry, with_record] {
        let reply = server.publish(&note, &differs).await;
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "version_conflict")
        );
    }
}

/// The publish password lets keys in, so a link answers to the key that made it and no other:
/// the password can then stop a link, never change what it shows.
#[tokio::test]
async fn only_the_key_that_made_a_link_changes_it() {
    let server = Server::new().await;
    let note = Note::new(1);
    let sealed = note.sealed("Mine", 1);
    assert_eq!(server.share(&note, &sealed, 0).await.status, 200);
    let other = sharing_key(9);
    assert_eq!(server.let_in(&other, false).await.status, 200);

    let link = format!("/v1/shares/{}", note.link);
    let theirs = note.sealed("Theirs", 2);
    let next = serde_json::to_vec(&version(&theirs, 1)).unwrap();
    for (path, body) in [
        (
            format!("{link}/pieces/{}", theirs.pieces[0].0),
            theirs.pieces[0].1.clone(),
        ),
        (
            format!("{link}/pieces/{}", sealed.pieces[0].0),
            sealed.pieces[0].1.clone(),
        ),
        (link.clone(), next),
    ] {
        let reply = server.signed(&other, "PUT", &path, body).await;
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (403, "not_your_link"),
            "{path}"
        );
    }
    let read = server.read(&note).await.unwrap();
    assert!(read.starts_with("<p>Mine</p>"), "{read}");

    // A link is its sender's from the first piece, before any version of it.
    let early = Note::new(2);
    let waiting = early.sealed("Soon", 3);
    server.upload(&early, &waiting).await;
    let path = format!("/v1/shares/{}", early.link);
    let body = serde_json::to_vec(&version(&waiting, 0)).unwrap();
    let reply = server.signed(&other, "PUT", &path, body).await;
    assert_eq!(reply.status, 403);
    assert_eq!(
        server.publish(&early, &version(&waiting, 0)).await.status,
        200
    );

    // Stopping stays open to every key.
    let stopped = server.signed(&other, "DELETE", &link, Vec::new()).await;
    assert_eq!(stopped.status, 200);
}

/// Reset sharing: every link is stopped, a new key puts the old one out and shares the same note
/// as a new link.
#[tokio::test]
async fn after_a_reset_a_new_key_shares_the_note_again() {
    let mut server = Server::new().await;
    let old = Note::new(1);
    assert_eq!(
        server.share(&old, &old.sealed("Hello", 1), 0).await.status,
        200
    );
    let link = format!("/v1/shares/{}", old.link);
    assert_eq!(server.owner("DELETE", &link).await.status, 200);
    let new_key = sharing_key(9);
    assert_eq!(server.let_in(&new_key, true).await.status, 200);
    let old_key = std::mem::replace(&mut server.key, new_key);

    let again = Note::new(2);
    let sealed = again.sealed("Hello", 1);
    assert_eq!(server.share(&again, &sealed, 0).await.status, 200);
    assert!(server.read(&again).await.is_some());
    assert!(server.read(&old).await.is_none());
    let onto_stopped = server.publish(&old, &version(&sealed, 0)).await;
    assert_eq!(onto_stopped.status, 410);
    let path = format!("/v1/shares/{}", again.link);
    let refused = server.signed(&old_key, "PUT", &path, Vec::new()).await;
    assert_eq!(refused.status, 401);
}

#[tokio::test]
async fn limits_refuse_and_leave_the_last_good_copy() {
    let server = Server::with(ShareLimits {
        link_bytes: 40_000,
        links: 1,
        sends_per_hour: 2,
        reads_per_min: 3,
        download_bytes_per_day: 100_000,
        ..ShareLimits::default()
    })
    .await;
    let note = Note::new(1);
    assert_eq!(
        server
            .share(&note, &note.sealed("Hello", 1), 0)
            .await
            .status,
        200
    );

    // Too big for the link: the manifest alone is 16 KiB a step.
    let big = note.sealed(&"word ".repeat(8000), 1);
    server.upload(&note, &big).await;
    let refused = server.publish(&note, &version(&big, 1)).await;
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (413, "too_large")
    );
    assert!(server.read(&note).await.unwrap().contains("Hello"));

    // Too many links.
    let other = Note::new(2);
    let sealed = other.sealed("Other", 2);
    let path = format!("/v1/shares/{}/pieces/{}", other.link, sealed.pieces[0].0);
    let full = server
        .signed(&server.key, "PUT", &path, sealed.pieces[0].1.clone())
        .await;
    assert_eq!((full.status, full.code().as_str()), (507, "too_many_links"));

    // Sends an hour.
    assert_eq!(
        server
            .publish(&note, &version(&note.sealed("two", 1), 1))
            .await
            .status,
        200
    );
    let third = version(&note.sealed("three", 1), 2);
    assert_eq!(server.publish(&note, &third).await.status, 429);
    server.pass(3_600_000);
    assert_eq!(server.publish(&note, &third).await.status, 200);

    // Reads a minute.
    let path = format!("/v1/shares/{}", note.link);
    server.pass(60_000);
    for _ in 0..3 {
        assert_eq!(server.get(&path).await.status, 200);
    }
    assert_eq!(server.get(&path).await.status, 429);

    // Bytes a day: each manifest is a little over 16 KiB.
    server.pass(60_000);
    let mut opened = 0;
    loop {
        server.pass(60_000);
        if server.get(&path).await.status == 429 {
            break;
        }
        opened += 1;
        assert!(opened < 10, "no daily cap");
    }
    server.pass(24 * 3_600_000);
    assert_eq!(server.get(&path).await.status, 200);
}

#[tokio::test]
async fn the_reader_page_is_one_page_that_loads_nothing_from_elsewhere() {
    let server = Server::new().await;
    let (one, two) = (Note::new(1), Note::new(2));
    let page = server.get(&format!("/s/{}", one.link)).await;
    assert_eq!(page.status, 200);
    assert_eq!(
        page.body,
        server.get(&format!("/s/{}", two.link)).await.body
    );
    let policy = page.headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("default-src 'none'"));
    assert!(
        policy.contains("script-src 'self' 'wasm-unsafe-eval';"),
        "{policy}"
    );
    assert!(policy.contains("form-action 'none'"));
    assert!(policy.contains("frame-ancestors 'none'"));
    for (name, value) in [
        ("referrer-policy", "no-referrer"),
        ("x-robots-tag", "noindex, nofollow, noarchive"),
        ("x-content-type-options", "nosniff"),
        ("cache-control", "no-store"),
        ("strict-transport-security", "max-age=31536000"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ),
    ] {
        assert_eq!(page.headers[name], value, "{name}");
    }
    let html = String::from_utf8(page.body).unwrap();
    // The note's frame runs no script, sends no form and cannot reach this page.
    assert!(
        html.contains("sandbox=\"allow-popups allow-popups-to-escape-sandbox\""),
        "{html}"
    );
    assert!(!html.contains("allow-scripts") && !html.contains("allow-same-origin"));
    assert_eq!(html.matches("<script").count(), 1);
    assert!(html.contains("<script type=\"module\" src=\"reader/boot.js\"></script>"));
    assert!(html.contains("<title>Delupad</title>"));
    assert!(html.contains("content=\"A note shared with Delupad\""));
    assert!(html.contains("content=\"https://notes.example/s/reader/logo.png\""));
    for (file, kind) in [
        ("boot.js", "text/javascript; charset=utf-8"),
        ("reader.js", "text/javascript; charset=utf-8"),
        ("reader_bg.wasm", "application/wasm"),
        ("logo.png", "image/png"),
    ] {
        let asset = server.get(&format!("/s/reader/{file}")).await;
        assert_eq!(
            (asset.status, &asset.headers["content-type"]),
            (200, &kind.parse().unwrap())
        );
    }
    assert_eq!(server.get("/s/reader/other").await.status, 404);
}

#[tokio::test]
async fn a_server_without_sharing_has_no_share_routes() {
    let app = router(state());
    let mut request = Request::builder()
        .uri(format!("/s/{}", Note::new(1).link))
        .body(Body::empty())
        .unwrap();
    let peer: SocketAddr = PEER.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    assert_eq!(app.oneshot(request).await.unwrap().status(), 404);
}

#[test]
fn a_record_is_handed_back_as_it_came() {
    let data = tempfile::tempdir().unwrap();
    let store = ShareStore::open(data.path(), ShareLimits::default()).unwrap();
    let note = Note::new(1);
    let sealed = note.sealed("Hello", 1);
    for (id, bytes) in &sealed.pieces {
        store
            .put_piece(note.link, &id.to_string(), bytes, BY, NOW)
            .unwrap();
    }
    store
        .publish(note.link, &version(&sealed, 0), BY, NOW)
        .unwrap();
    let listed = store.list(NOW).unwrap();
    assert_eq!(b64_decode(&listed[0].record).unwrap(), b"sealed record");
    assert_eq!(
        (listed[0].id.clone(), listed[0].version),
        (note.link.to_string(), 1)
    );
}

#[test]
fn the_sweep_ends_expired_links_and_drops_pieces_nothing_names() {
    let data = tempfile::tempdir().unwrap();
    let store = ShareStore::open(data.path(), ShareLimits::default()).unwrap();
    // Real time: a piece's age is read from its file.
    let now = i64::try_from(std::time::UNIX_EPOCH.elapsed().unwrap().as_millis()).unwrap();
    let (short, cut_off) = (Note::new(1), Note::new(2));
    let sealed = short.sealed("Hello", 1);
    let loose = cut_off.sealed("never published", 2);
    for (note, sealed) in [(&short, &sealed), (&cut_off, &loose)] {
        for (id, bytes) in &sealed.pieces {
            store
                .put_piece(note.link, &id.to_string(), bytes, BY, now)
                .unwrap();
        }
    }
    let mut ends = version(&sealed, 0);
    ends.expires_at = Some(now + 1000);
    store.publish(short.link, &ends, BY, now).unwrap();
    let dir = |note: &Note| data.path().join("shares/links").join(note.link.to_string());

    store.sweep(now).unwrap();
    assert!(dir(&short).exists() && dir(&cut_off).exists());
    store.sweep(now + 2000).unwrap();
    assert!(!dir(&short).exists() && store.knows(short.link));
    assert!(dir(&cut_off).exists());
    store.sweep(now + 25 * 3_600_000).unwrap();
    assert!(!dir(&cut_off).exists());
    // Never published, never stopped: the id is still free.
    assert!(!store.knows(cut_off.link));
}

#[test]
fn limits_come_from_the_settings() {
    let set = |name: &str| (name == "DELU_SHARE_LINK_MB").then(|| "5".to_owned());
    let limits = ShareLimits::from_vars(set).unwrap();
    assert_eq!(limits.link_bytes, 5 * 1024 * 1024);
    assert_eq!(limits.links, ShareLimits::default().links);
    assert!(ShareLimits::from_vars(|_| Some("0".to_owned())).is_err());
    assert!(ShareLimits::from_vars(|_| Some("many".to_owned())).is_err());
}
