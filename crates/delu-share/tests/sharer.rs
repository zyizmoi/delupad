//! The sharer against the real server on loopback: what reaches readers, and when nothing may.

#![cfg(not(target_arch = "wasm32"))]

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture,
    SequenceRandomSource,
};
use delu_share::{
    Auth, Client, Draft, Fingerprint, LinkId, Opening, Page, Picture, ReadingKey, Refusal, Sent,
    ServerAddress, Shared, SharingKey, picture_ref, send,
};
use delu_sync_server::http_axum::{AxumState, router};
use delu_sync_server::share::{ReaderFiles, ShareLimits, ShareStore, Sharing};
use delu_sync_server::{CreationGate, Limits, ServerConfig};
use futures::executor::block_on;

const PASSWORD: &str = "the-publish-password";
const NOW: i64 = 1_800_000_000_000;

#[derive(Clone)]
struct Time(Arc<AtomicI64>);

impl Clock for Time {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A plain HTTP/1.1 client over one loopback connection a request, which can be cut.
#[derive(Default)]
struct Wire {
    cut: AtomicBool,
    /// Carry the next publish to the server and lose its answer.
    lose_publish: AtomicBool,
    sent: Mutex<Vec<String>>,
}

impl Wire {
    /// The requests sent since the last call, as `METHOD path`.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.sent.lock().unwrap())
    }
}

fn exchange(request: &HttpRequest) -> Result<HttpResponse, PortError> {
    let io = |e: std::io::Error| PortError::Io(e.to_string());
    let rest = request.url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_at(rest.find('/').unwrap());
    let mut stream = TcpStream::connect(host.parse::<SocketAddr>().unwrap()).map_err(io)?;
    let method = match request.method {
        HttpMethod::Get => "GET",
        HttpMethod::Delete => "DELETE",
        _ => "PUT",
    };
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\ncontent-length: {}\r\n",
        request.body.len()
    );
    for (name, value) in &request.headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(io)?;
    // The server refuses a stranger before it reads the body and closes: the answer it sent
    // still counts, as it does for the app's client.
    let written = stream.write_all(&request.body);
    let mut reply = Vec::new();
    let read = stream.read_to_end(&mut reply);
    let Some(end) = reply.windows(4).position(|w| w == b"\r\n\r\n") else {
        written.map_err(io)?;
        read.map_err(io)?;
        return Err(PortError::Io("no answer".into()));
    };
    let head = std::str::from_utf8(&reply[..end]).unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    Ok(HttpResponse {
        status,
        headers: Vec::new(),
        body: reply[end + 4..].to_vec(),
    })
}

impl HttpClient for Wire {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            if self.cut.load(Ordering::SeqCst) {
                return Err(PortError::Io("cut".into()));
            }
            let path = request.url.split('/').skip(3).collect::<Vec<_>>().join("/");
            self.sent
                .lock()
                .unwrap()
                .push(format!("{:?} /{path}", request.method));
            let answer = exchange(&request);
            let publish = request.method == HttpMethod::Put
                && path.starts_with("v1/shares/")
                && !path.contains("pieces");
            if publish && self.lose_publish.swap(false, Ordering::SeqCst) {
                return Err(PortError::Io("the answer was lost".into()));
            }
            answer
        })
    }
}

struct Server {
    address: ServerAddress,
    time: Time,
    data: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
}

impl Server {
    fn start() -> Self {
        let data = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let time = Time(Arc::new(AtomicI64::new(NOW)));
        let clock = time.clone();
        let store = ShareStore::open(data.path(), ShareLimits::default()).unwrap();
        let files = ReaderFiles {
            glue: b"glue",
            wasm: b"wasm",
        };
        let state = AxumState::in_memory(ServerConfig {
            origin: origin.clone(),
            creation_gate: CreationGate::Closed,
            limits: Limits::default(),
            challenge_secret: [1; 32],
        })
        .with_clock(move || clock.now_ms())
        .with_sharing(Sharing::new(store, PASSWORD, &origin, files));
        let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
        runtime.spawn(async move { axum::serve(listener, service).await });
        Self {
            address: ServerAddress::parse(&origin).unwrap(),
            time,
            data,
            _runtime: runtime,
        }
    }

    fn client<'a>(&'a self, wire: &'a Wire) -> Client<'a, Wire, Time> {
        Client {
            server: &self.address,
            http: wire,
            clock: &self.time,
        }
    }

    fn links_dir(&self) -> PathBuf {
        self.data.path().join("shares/links")
    }
}

/// One device with the sharing key.
struct Device {
    wire: Wire,
    key: SharingKey,
    rng: SequenceRandomSource,
}

fn random(seed: u8) -> SequenceRandomSource {
    SequenceRandomSource::new((0..=250).map(|b: u8| b.wrapping_add(seed)).collect())
}

impl Device {
    /// A device whose sharing key the server has let in.
    fn new(server: &Server) -> Self {
        let device = Self {
            wire: Wire::default(),
            key: SharingKey::random(&mut random(3)).unwrap(),
            rng: random(9),
        };
        let public = device.key.public();
        block_on(
            server
                .client(&device.wire)
                .add_key(PASSWORD, &public, false),
        )
        .unwrap();
        device.wire.take();
        device
    }

    fn link(&mut self, expires_at: Option<i64>) -> Shared {
        Shared::new(&mut self.rng, &self.key, "01NOTE", "Plan", expires_at).unwrap()
    }

    fn send(
        &mut self,
        server: &Server,
        shared: &mut Shared,
        draft: &Draft,
    ) -> Result<Sent, Refusal> {
        let client = server.client(&self.wire);
        block_on(send(&client, &self.key, &mut self.rng, shared, draft))
    }
}

fn draft(title: &str, words: &str) -> Draft {
    Draft {
        title: title.into(),
        built: Fingerprint::of(title, words.as_bytes(), &[]),
        page: Page {
            html: format!("<p>{words}</p>"),
            pictures: Vec::new(),
        },
    }
}

/// What a reader of `url` sees; none when the link shows nothing.
fn read(url: &str) -> Option<String> {
    let (address, fragment) = url.split_once('#').unwrap();
    let (origin, id) = address.split_once("/s/").unwrap();
    let link: LinkId = id.parse().unwrap();
    let get = |path: String| {
        exchange(&HttpRequest::new(
            HttpMethod::Get,
            format!("{origin}{path}"),
        ))
        .unwrap()
    };
    let manifest = get(format!("/v1/shares/{link}"));
    if manifest.status != 200 {
        return None;
    }
    let key = ReadingKey::from_fragment(fragment).unwrap();
    let mut opening = Opening::new(&key, link, &manifest.body).unwrap();
    for id in opening.needed() {
        let piece = get(format!("/v1/shares/{link}/pieces/{id}"));
        opening.add(id, &piece.body).unwrap();
    }
    Some(opening.page().unwrap())
}

/// Every byte the server keeps, as text.
fn everything_under(folder: &Path, out: &mut String) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            everything_under(&path, out);
        } else {
            out.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
        }
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn a_link_reads_back_and_the_server_learns_neither_words_nor_title() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    let note = draft("Secret plans", "the harbour at dawn");
    assert_eq!(device.send(&server, &mut shared, &note), Ok(Sent::Done));
    assert_eq!(shared.sent_at, Some(NOW));
    let url = shared.url(&server.address, &device.key).unwrap();
    assert_eq!(read(&url).as_deref(), Some("<p>the harbour at dawn</p>"));

    let mut kept = String::new();
    everything_under(server.data.path(), &mut kept);
    let (_, reading) = url.split_once('#').unwrap();
    for secret in ["harbour", "Secret plans", "01NOTE", reading] {
        assert!(!kept.contains(secret), "{secret}");
    }
    // What the device keeps opens nothing without the sharing key.
    let saved = serde_json::to_string(&shared).unwrap();
    assert!(!saved.contains(reading) && !saved.contains("Secret plans"));
    let other = SharingKey::random(&mut random(77)).unwrap();
    assert!(shared.url(&server.address, &other).is_err());
}

#[test]
fn nothing_is_sent_for_the_same_text_and_a_new_title_goes_out() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    device.wire.take();
    let same = device.send(&server, &mut shared, &draft("Plan", "one"));
    assert_eq!(same, Ok(Sent::Unchanged));
    assert_eq!(device.wire.take(), Vec::<String>::new());
    // The app asks this before it reads a key.
    assert!(shared.shows(&draft("Plan", "one").built));
    assert!(!shared.shows(&draft("Plan", "two").built));

    let renamed = device.send(&server, &mut shared, &draft("Plans", "one"));
    assert_eq!(renamed, Ok(Sent::Done));
    let listed = block_on(
        server
            .client(&device.wire)
            .list(&mut device.rng, Auth::Key(&device.key)),
    )
    .unwrap();
    let record = device
        .key
        .open_record(shared.link.parse().unwrap(), &listed[0].record)
        .unwrap();
    assert_eq!(record.title, "Plans");
}

#[test]
fn an_unchanged_picture_is_not_uploaded_again() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    let with = |words: &str| {
        let mut draft = draft("Plan", words);
        draft.page.html = format!("<p>{words}</p><img src=\"{}\">", picture_ref(0));
        draft.page.pictures = vec![Picture {
            mime: "image/png".into(),
            bytes: vec![1, 2, 3],
        }];
        draft
    };
    device.send(&server, &mut shared, &with("one")).unwrap();
    let pieces = |wire: &Wire| wire.take().iter().filter(|r| r.contains("pieces")).count();
    assert_eq!(pieces(&device.wire), 1);
    device.send(&server, &mut shared, &with("two")).unwrap();
    assert_eq!(pieces(&device.wire), 0);
    let url = shared.url(&server.address, &device.key).unwrap();
    assert!(read(&url).unwrap().contains("two"));
    assert!(read(&url).unwrap().contains("data:image/png;base64,AQID"));
}

#[test]
fn a_device_that_is_behind_sends_nothing_and_the_newest_text_wins() {
    let server = Server::start();
    let mut newest = Device::new(&server);
    let mut behind = Device::new(&server);
    let mut at_newest = newest.link(None);
    newest
        .send(&server, &mut at_newest, &draft("Plan", "one"))
        .unwrap();
    let mut at_behind = at_newest.clone();

    newest
        .send(&server, &mut at_newest, &draft("Plan", "two"))
        .unwrap();
    // An edit on the old text: the link shows words this copy never had.
    let sent = behind.send(&server, &mut at_behind, &draft("Plan", "one and a bit"));
    assert_eq!(sent, Ok(Sent::Behind));
    let url = at_newest.url(&server.address, &newest.key).unwrap();
    assert_eq!(read(&url).as_deref(), Some("<p>two</p>"));

    // Once sync brings "two" there, its next edit goes out.
    assert_eq!(
        behind.send(&server, &mut at_behind, &draft("Plan", "two")),
        Ok(Sent::Done)
    );
    assert_eq!(
        behind.send(&server, &mut at_behind, &draft("Plan", "three")),
        Ok(Sent::Done)
    );
    assert_eq!(read(&url).as_deref(), Some("<p>three</p>"));
}

#[test]
fn an_older_version_restored_on_the_sharing_device_is_followed() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    for words in ["one", "two", "one"] {
        assert_eq!(
            device.send(&server, &mut shared, &draft("Plan", words)),
            Ok(Sent::Done)
        );
    }
    let url = shared.url(&server.address, &device.key).unwrap();
    assert_eq!(read(&url).as_deref(), Some("<p>one</p>"));
}

#[test]
fn a_lost_answer_is_not_a_clash() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    device.wire.lose_publish.store(true, Ordering::SeqCst);
    let two = draft("Plan", "two");
    assert_eq!(
        device.send(&server, &mut shared, &two),
        Err(Refusal::Offline)
    );
    assert_eq!(device.send(&server, &mut shared, &two), Ok(Sent::Done));
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "three")),
        Ok(Sent::Done)
    );
}

#[test]
fn offline_keeps_what_readers_see_and_sends_later() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    let url = shared.url(&server.address, &device.key).unwrap();
    device.wire.cut.store(true, Ordering::SeqCst);
    let before = shared.sent_at;
    server.time.0.fetch_add(60_000, Ordering::SeqCst);
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "two")),
        Err(Refusal::Offline)
    );
    assert_eq!(shared.sent_at, before);
    assert_eq!(read(&url).as_deref(), Some("<p>one</p>"));
    device.wire.cut.store(false, Ordering::SeqCst);
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "two")),
        Ok(Sent::Done)
    );
    assert_eq!(shared.sent_at, Some(NOW + 60_000));
}

#[test]
fn a_server_restored_from_a_backup_gets_the_current_version() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    let backup = tempfile::tempdir().unwrap();
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    copy(&server.links_dir(), backup.path());
    device
        .send(&server, &mut shared, &draft("Plan", "two"))
        .unwrap();
    std::fs::remove_dir_all(server.links_dir()).unwrap();
    copy(backup.path(), &server.links_dir());
    let url = shared.url(&server.address, &device.key).unwrap();
    assert_eq!(read(&url).as_deref(), Some("<p>one</p>"));

    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "three")),
        Ok(Sent::Done)
    );
    assert_eq!(read(&url).as_deref(), Some("<p>three</p>"));

    // And one older than the link itself.
    std::fs::remove_dir_all(server.links_dir()).unwrap();
    std::fs::create_dir(server.links_dir()).unwrap();
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "four")),
        Ok(Sent::Done)
    );
    assert_eq!(read(&url).as_deref(), Some("<p>four</p>"));
}

#[test]
fn a_stopped_link_takes_nothing_more() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(None);
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    let url = shared.url(&server.address, &device.key).unwrap();
    // Any device with the password stops it, without the sharing key.
    let other = Wire::default();
    let link = shared.link.parse().unwrap();
    block_on(
        server
            .client(&other)
            .stop(&mut random(1), Auth::Password(PASSWORD), link),
    )
    .unwrap();
    assert_eq!(read(&url), None);
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "two")),
        Err(Refusal::Stopped)
    );
    assert_eq!(read(&url), None);
}

#[test]
fn an_expired_link_takes_nothing_more() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let mut shared = device.link(Some(NOW + 1_000));
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    server.time.0.fetch_add(2_000, Ordering::SeqCst);
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "two")),
        Err(Refusal::Stopped)
    );
}

#[test]
fn what_the_server_refuses_is_told_apart() {
    let server = Server::start();
    let mut device = Device::new(&server);
    let wire = Wire::default();
    let public = device.key.public();
    assert_eq!(
        block_on(server.client(&wire).add_key("wrong", &public, false)),
        Err(Refusal::WrongPassword)
    );
    let mut shared = device.link(None);
    device
        .send(&server, &mut shared, &draft("Plan", "one"))
        .unwrap();
    // Another device's key cannot change the link, and after a reset the old key is unknown.
    let new = SharingKey::random(&mut random(55)).unwrap();
    block_on(server.client(&wire).add_key(PASSWORD, &new.public(), true)).unwrap();
    assert_eq!(
        device.send(&server, &mut shared, &draft("Plan", "two")),
        Err(Refusal::UnknownKey)
    );
}
