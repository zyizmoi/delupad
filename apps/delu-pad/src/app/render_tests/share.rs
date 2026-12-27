//! Share links: when a note goes out and when nothing may, against the real server on loopback.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use delu_ports::{
    HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture, SecretStore,
    SecretValue,
};
use delu_share::{Kept, LinkId, Opening, ReadingKey, Wait};
use delu_sync_server::http_axum::{AxumState, router};
use delu_sync_server::share::{ReaderFiles, ShareLimits, ShareStore, Sharing as ServerSharing};
use delu_sync_server::{CreationGate, Limits, ServerConfig};
use futures::channel::oneshot;
use gpui::{Entity, Role, TestAppContext, VisualTestContext, px, size};

use super::a11y::{assert_told, listen, said};
use super::{draw, open_files};

mod extras;
use crate::app::{Confirm, Workspace};
use crate::share::sharing;
use crate::store::EntryKey;

const PASSWORD: &str = "the-publish-password";
const NOTE: &str = "# Parking\n\nCities copy the same parking quota.\n";

fn exchange(request: &HttpRequest) -> Result<HttpResponse, PortError> {
    let io = |e: std::io::Error| PortError::Io(e.to_string());
    let rest = request.url.strip_prefix("http://").expect("loopback");
    let (host, path) = rest.split_at(rest.find('/').expect("a path"));
    // `localhost` is this computer too: the server calls itself by its number.
    let at = host.replace("localhost", "127.0.0.1");
    let mut stream = TcpStream::connect(at.parse::<SocketAddr>().expect("address")).map_err(io)?;
    let method = match request.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Delete => "DELETE",
        _ => "PUT",
    };
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\ncontent-length: {}\r\n",
        request.body.len()
    );
    for (name, value) in &request.headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(io)?;
    // The server refuses a stranger before it reads the body and closes; its answer counts.
    let written = stream.write_all(&request.body);
    let mut reply = Vec::new();
    let read = stream.read_to_end(&mut reply);
    let Some(end) = reply.windows(4).position(|w| w == b"\r\n\r\n") else {
        written.map_err(io)?;
        read.map_err(io)?;
        return Err(PortError::Io("no answer".into()));
    };
    let head = std::str::from_utf8(&reply[..end]).expect("a text head");
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status");
    // Sync reads the server's version from a header.
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    Ok(HttpResponse {
        status,
        headers,
        body: reply[end + 4..].to_vec(),
    })
}

fn is_publish(request: &str) -> bool {
    request.starts_with("Put /v1/shares/") && !request.contains("pieces")
}

fn is_new_key(request: &str) -> bool {
    request == "Put /v1/share-keys"
}

fn status(status: u16) -> HttpResponse {
    HttpResponse {
        status,
        headers: Vec::new(),
        body: Vec::new(),
    }
}

/// One request the wire keeps back, until the test lets it go.
type Held = (fn(&str) -> bool, oneshot::Receiver<()>);

/// The wire to the server: cut on demand, and every request noted.
struct Wire {
    held: Mutex<Vec<Held>>,
    /// Carry publishes to the server and answer as a gateway that gave up would.
    bad_gateway: AtomicBool,
    /// Answer publishes with this status and code, as a server that refuses them would.
    refuse: Mutex<Option<(u16, &'static str)>>,
    /// The server's clock, set to the app's test clock at each request.
    server_time: Arc<AtomicI64>,
    cut: AtomicBool,
    sent: Mutex<Vec<String>>,
}

impl Wire {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.sent.lock().expect("lock"))
    }

    /// How many new versions went up since the last look.
    fn published(&self) -> usize {
        self.take().iter().filter(|r| is_publish(r)).count()
    }

    /// Keeps back the next request `which` matches, until the returned end is sent.
    fn hold(&self, which: fn(&str) -> bool) -> oneshot::Sender<()> {
        let (release, held) = oneshot::channel();
        self.held.lock().expect("lock").push((which, held));
        release
    }
}

impl HttpClient for Wire {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            if self.cut.load(Ordering::SeqCst) {
                return Err(PortError::Io("cut".into()));
            }
            let path = request.url.split('/').skip(3).collect::<Vec<_>>().join("/");
            let line = format!("{:?} /{path}", request.method);
            self.sent.lock().expect("lock").push(line.clone());
            let held = {
                let mut held = self.held.lock().expect("lock");
                let at = held.iter().position(|(which, _)| which(&line));
                at.map(|at| held.remove(at).1)
            };
            if let Some(held) = held {
                let _ = held.await;
            }
            let now = i64::try_from(crate::clock::unix_ms()).unwrap_or_default();
            self.server_time.store(now, Ordering::SeqCst);
            let refuse = *self.refuse.lock().expect("lock");
            if let Some((code, why)) = refuse.filter(|_| is_publish(&line)) {
                let mut answer = status(code);
                answer.body = format!(r#"{{"error":{{"code":"{why}"}}}}"#).into_bytes();
                return Ok(answer);
            }
            let answer = exchange(&request);
            if is_publish(&line) && self.bad_gateway.load(Ordering::SeqCst) {
                return Ok(status(502));
            }
            answer
        })
    }
}

/// A window over a temporary library, sharing through a server of its own on loopback.
struct Rig {
    ws: Entity<Workspace>,
    wire: Arc<Wire>,
    library: PathBuf,
    origin: String,
    _server: tokio::runtime::Runtime,
}

fn rig<'a>(cx: &'a mut TestAppContext, files: &[(&str, &str)]) -> (Rig, &'a mut VisualTestContext) {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
        .collect();
    let names_first = files[0].0.clone();
    let (ws, cx) = open_files(cx, &files);
    let data = delu_doc::test_dir::test_dir("delu-share");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("runtime");
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("bind");
    let origin = format!("http://{}", listener.local_addr().expect("address"));
    let server_time = Arc::new(AtomicI64::new(0));
    let clock = server_time.clone();
    let state = AxumState::in_memory(ServerConfig {
        origin: origin.clone(),
        creation_gate: CreationGate::Open,
        limits: Limits::default(),
        challenge_secret: [1; 32],
    })
    .with_clock(move || clock.load(Ordering::SeqCst))
    .with_sharing(ServerSharing::new(
        ShareStore::open(&data, ShareLimits::default()).expect("store"),
        PASSWORD,
        &origin,
        ReaderFiles {
            glue: b"glue",
            wasm: b"wasm",
        },
    ));
    let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
    runtime.spawn(async move { axum::serve(listener, service).await });
    let wire = Arc::new(Wire {
        held: Mutex::default(),
        bad_gateway: AtomicBool::new(false),
        refuse: Mutex::default(),
        server_time,
        cut: AtomicBool::new(false),
        sent: Mutex::default(),
    });
    // The first of `files` is the open note, whichever the library lists first.
    let first = format!("{}.md", names_first);
    let library = ws.update_in(cx, |w, window, cx| {
        let (id, file) = w
            .entries
            .iter()
            .filter_map(|e| Some((e.id.clone(), w.store.file_path(&w.store.key(&e.id))?)))
            .find(|(_, file)| file.ends_with(&first))
            .expect("listed");
        w.open(&id, window, cx);
        file.parent().expect("the library").to_path_buf()
    });
    cx.run_until_parked();
    let through = wire.clone();
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, cx| {
            s.set_http(through);
            s.set_server(&origin, PASSWORD.to_owned(), cx);
        });
    });
    cx.run_until_parked();
    wire.take();
    let rig = Rig {
        ws,
        wire,
        library,
        origin,
        _server: runtime,
    };
    (rig, cx)
}

fn wait(cx: &mut VisualTestContext, secs: u64) {
    for _ in 0..secs {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn link(cx: &mut VisualTestContext) -> Option<Kept> {
    cx.update(|_, cx| sharing(cx).read(cx).book.links.first().cloned())
}

/// What a reader of `url` sees; none when the link shows nothing.
fn read(url: &str) -> Option<String> {
    let (address, fragment) = url.split_once('#').expect("a reading key");
    let (origin, id) = address.split_once("/s/").expect("a link");
    let link: LinkId = id.parse().expect("a link id");
    let get = |path: String| {
        exchange(&HttpRequest::new(
            HttpMethod::Get,
            format!("{origin}{path}"),
        ))
        .expect("an answer")
    };
    let manifest = get(format!("/v1/shares/{link}"));
    if manifest.status != 200 {
        return None;
    }
    let key = ReadingKey::from_fragment(fragment).expect("key");
    let mut opening = Opening::new(&key, link, &manifest.body).expect("manifest");
    for id in opening.needed() {
        let piece = get(format!("/v1/shares/{link}/pieces/{id}"));
        opening.add(id, &piece.body).expect("piece");
    }
    Some(opening.page().expect("page"))
}

impl Rig {
    /// How many links the server holds.
    fn server_links(&self) -> usize {
        let request = HttpRequest::new(HttpMethod::Get, format!("{}/v1/shares", self.origin))
            .header("x-delu-publish-password", PASSWORD);
        let answer = exchange(&request).expect("an answer");
        let list: serde_json::Value = serde_json::from_slice(&answer.body).expect("a list");
        list["links"].as_array().expect("links").len()
    }

    /// Opens the Share panel of the open note and presses Make link, without waiting for it.
    fn press_make(&self, cx: &mut VisualTestContext) {
        self.ws
            .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
        cx.run_until_parked();
        self.ws.update(cx, |w, cx| w.share_make(cx));
        cx.run_until_parked();
    }

    /// Another program copied the note, and words went into the copy.
    fn private_copy(&self, cx: &mut VisualTestContext) {
        let text = self.text("Parking.md") + "\nPRIVATE draft.\n";
        std::fs::write(self.file("Parking copy.md"), text).expect("copy");
        self.changed_outside(cx);
    }

    /// Opens the Share panel of the open note and presses Make link.
    fn make(&self, cx: &mut VisualTestContext) -> String {
        self.ws
            .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
        cx.run_until_parked();
        self.ws.update(cx, |w, cx| w.share_make(cx));
        cx.run_until_parked();
        self.ws.update(cx, |w, cx| w.close_share_panel(cx));
        cx.run_until_parked();
        let kept = link(cx).expect("a link was made");
        self.wire.take();
        cx.update(|_, cx| sharing(cx).read(cx).url(&kept.shared.link))
            .expect("its address")
    }

    /// Types into the open note and lets the save land.
    fn write(&self, cx: &mut VisualTestContext, words: &str) {
        self.ws.update_in(cx, |w, window, cx| {
            w.focus_editor(window, cx);
        });
        cx.simulate_input(words);
        cx.executor().advance_clock(crate::app::SAVE_DELAY * 2);
        cx.run_until_parked();
        self.ws.update(cx, |w, cx| w.flush(cx));
        cx.run_until_parked();
    }

    /// Another program changed the files: list them again, then look as coming back does.
    fn changed_outside(&self, cx: &mut VisualTestContext) {
        self.ws.update(cx, |w, cx| {
            let listed = w.store.list();
            w.entries.set(listed);
            w.share_retry(cx);
        });
        cx.run_until_parked();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.library.join(name)
    }

    /// Opens a second folder with its own "Parking.md" saying `text`: both notes have one id
    /// (docs/spec/note-identity.md). The second file, and the rows of the two, the library's first.
    fn second_folder(&self, cx: &mut VisualTestContext, text: &str) -> (PathBuf, [EntryKey; 2]) {
        let dir = delu_doc::test_dir::test_dir("delu-share-second").join("second");
        std::fs::create_dir_all(&dir).expect("temp library");
        let file = dir.join("Parking.md");
        std::fs::write(&file, text).expect("note");
        self.ws.update(cx, |w, _| {
            w.store.add_folder(&dir).expect("added");
        });
        self.changed_outside(cx);
        let rows = self.ws.read_with(cx, |w, _| {
            let row = |second: bool| {
                let at = |e: &&crate::store::Entry| {
                    let top = w.store.top_path(&e.top);
                    e.meta.rel == "Parking.md"
                        && top.is_some_and(|p| p.ends_with("second")) == second
                };
                w.entries.iter().find(at).expect("listed").key()
            };
            [row(false), row(true)]
        });
        assert_eq!(rows[0].id(), rows[1].id(), "one id in both");
        (file, rows)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.file(name)).expect("the note")
    }

    fn id_of(&self, cx: &mut VisualTestContext, name: &str) -> String {
        let path = self.file(name);
        self.ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| w.store.file_path(&w.store.key(&e.id)).as_deref() == Some(path.as_path()))
                .map(|e| e.id.clone())
                .expect("listed")
        })
    }
}

/// The id line of a note, whatever else its front matter holds.
fn id_line(text: &str) -> &str {
    text.lines()
        .find(|line| line.starts_with("delu-id:"))
        .expect("an id line")
}

fn shows(url: &str, words: &str) -> bool {
    read(url).is_some_and(|page| page.contains(words))
}

#[gpui::test]
fn nothing_leaves_and_no_file_changes_before_make_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.ws
        .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
    cx.run_until_parked();
    rig.write(cx, "alpha ");
    wait(cx, 60);
    assert_eq!(rig.wire.take(), Vec::<String>::new());
    assert!(!rig.text("Parking.md").contains("delu-id"));
}

#[gpui::test]
fn the_share_panel_says_what_readers_will_see(cx: &mut TestAppContext) {
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    // a desktop's dialog, then a phone's sheet
    for size in [(1280., 800.), (390., 844.)] {
        listen(cx, &rig.ws, size);
        rig.ws
            .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
        cx.run_until_parked();
        for _ in 0..3 {
            draw(cx, &rig.ws, size);
        }
        let tree = said(cx);
        for words in [
            "Anyone with the link sees this note, including what you write from now on.",
            "No comments.",
            "How long the link works",
            "Sends the title and text.",
            "Does not send comments, properties, linked notes or attached files.",
        ] {
            assert_told(&tree, words);
        }
        // a box's words are its name, not told a second time
        let comments: Vec<Role> = tree
            .iter()
            .filter(|node| node.name == "Comments")
            .map(|node| node.role)
            .collect();
        assert_eq!(comments, [Role::CheckBox], "{tree:#?}");
        rig.ws.update(cx, |w, cx| w.close_share_panel(cx));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn make_link_sends_the_note_and_adds_only_the_id_line(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    assert!(shows(&url, "parking quota"));
    let text = rig.text("Parking.md");
    let without: String = text
        .lines()
        .filter(|l| !l.starts_with("delu-id:") && *l != "---")
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(without.trim_start(), NOTE, "the words are as they were");
    assert!(link(cx).is_some_and(|k| !k.pending && k.wait.is_none()));
}

#[gpui::test]
fn pressing_make_again_while_it_is_being_made_makes_one_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    for _ in 0..2 {
        rig.ws
            .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
        rig.ws.update(cx, |w, cx| {
            w.share_make(cx);
            w.close_share_panel(cx);
        });
    }
    cx.run_until_parked();
    let links = cx.update(|_, cx| sharing(cx).read(cx).book.links.len());
    assert_eq!(links, 1);
}

#[gpui::test]
fn a_save_goes_out_after_a_pause_and_at_most_every_thirty_seconds(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    wait(cx, 40);
    rig.write(cx, "alpha ");
    wait(cx, 3);
    assert_eq!(rig.wire.published(), 0, "typing has not paused long enough");
    wait(cx, 3);
    assert_eq!(rig.wire.published(), 1);
    assert!(shows(&url, "alpha"));
    rig.write(cx, "beta ");
    wait(cx, 10);
    assert_eq!(rig.wire.published(), 0, "too soon after the last send");
    wait(cx, 25);
    assert_eq!(rig.wire.published(), 1);
    assert!(shows(&url, "beta"));
}

#[gpui::test]
fn leaving_the_note_sends_at_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    rig.write(cx, "alpha ");
    assert_eq!(rig.wire.published(), 0);
    let other = rig.id_of(cx, "Newsletter.md");
    rig.ws
        .update_in(cx, |w, window, cx| w.open(&other, window, cx));
    cx.run_until_parked();
    assert_eq!(rig.wire.published(), 1);
    assert!(shows(&url, "alpha"));
}

#[gpui::test]
fn leaving_the_app_sends_at_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    rig.write(cx, "alpha ");
    rig.ws
        .update_in(cx, |w, window, cx| w.flush_on_window_inactive(window, cx));
    cx.run_until_parked();
    assert_eq!(rig.wire.published(), 1);
    assert!(shows(&url, "alpha"));
}

#[gpui::test]
fn nothing_is_sent_while_nothing_changes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.make(cx);
    wait(cx, 600);
    rig.ws.update(cx, |w, cx| {
        w.share_retry(cx);
        w.share_flush(cx);
    });
    cx.run_until_parked();
    assert_eq!(rig.wire.take(), Vec::<String>::new());
}

#[gpui::test]
fn offline_waits_and_goes_when_the_app_comes_back(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    rig.wire.cut.store(true, Ordering::SeqCst);
    rig.write(cx, "alpha ");
    wait(cx, 40);
    assert_eq!(link(cx).and_then(|k| k.wait), Some(Wait::Offline));
    assert!(!shows(&url, "alpha"));
    rig.wire.cut.store(false, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_retry(cx));
    cx.run_until_parked();
    assert!(shows(&url, "alpha"));
    assert!(link(cx).is_some_and(|k| !k.pending && k.wait.is_none()));
}

#[gpui::test]
fn an_emptied_note_leaves_readers_the_last_version(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let id = id_line(&rig.text("Parking.md")).to_owned();
    std::fs::write(rig.file("Parking.md"), format!("---\n{id}\n---\n")).expect("emptied");
    rig.changed_outside(cx);
    assert_eq!(link(cx).and_then(|k| k.wait), Some(Wait::Empty));
    assert!(shows(&url, "parking quota"));
}

#[gpui::test]
fn two_clashing_versions_leave_readers_the_last_good_one(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let text = rig.text("Parking.md")
        + "\n<!-- delu-clash -->\nmine\n<!-- delu-clash-also -->\ntheirs\n<!-- /delu-clash -->\n";
    std::fs::write(rig.file("Parking.md"), text).expect("clashed");
    rig.changed_outside(cx);
    assert_eq!(link(cx).and_then(|k| k.wait), Some(Wait::Clash));
    assert!(shows(&url, "parking quota") && !shows(&url, "theirs"));
}

#[gpui::test]
fn a_renamed_and_moved_note_is_followed_by_its_id_line(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let text = rig.text("Parking.md") + "\nMoved and edited.\n";
    std::fs::create_dir_all(rig.file("Cities")).expect("folder");
    std::fs::write(rig.file("Cities/Quota.md"), text).expect("moved");
    std::fs::remove_file(rig.file("Parking.md")).expect("old place");
    rig.changed_outside(cx);
    assert!(shows(&url, "Moved and edited"));
}

#[gpui::test]
fn two_files_with_one_id_send_nothing_and_are_named(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let text = rig.text("Parking.md") + "\nOnly in the copy.\n";
    std::fs::write(rig.file("Parking copy.md"), text).expect("copy");
    // The next change of either is what would go out.
    std::fs::write(
        rig.file("Parking.md"),
        rig.text("Parking.md") + "\nEdited since.\n",
    )
    .expect("edited");
    rig.changed_outside(cx);
    let Some(Wait::TwoFiles(a, b)) = link(cx).and_then(|k| k.wait) else {
        panic!("{:?}", link(cx));
    };
    let mut names = [a, b];
    names.sort();
    assert_eq!(names, ["Parking copy.md", "Parking.md"]);
    assert!(!shows(&url, "Only in the copy") && !shows(&url, "Edited since"));
}

#[gpui::test]
fn a_note_that_disappears_keeps_its_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    std::fs::remove_file(rig.file("Parking.md")).expect("gone");
    rig.changed_outside(cx);
    assert_eq!(link(cx).and_then(|k| k.wait), Some(Wait::NotFound));
    assert!(shows(&url, "parking quota"));
}

#[gpui::test]
fn a_note_trashed_elsewhere_stops_its_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    // As sync leaves a note that another device deleted.
    let trash = rig.file(".delu/library/trash");
    std::fs::create_dir_all(&trash).expect("trash");
    std::fs::rename(rig.file("Parking.md"), trash.join("Parking.md")).expect("trashed");
    rig.changed_outside(cx);
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

#[gpui::test]
fn deleting_a_linked_note_asks_first_and_stops_the_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    let id = rig.id_of(cx, "Parking.md");
    rig.ws.update(cx, |w, cx| w.ask_delete(&id, cx));
    cx.run_until_parked();
    assert!(
        rig.ws
            .read_with(cx, |w, _| matches!(w.confirm, Some(Confirm::Delete { .. })))
    );
    assert!(rig.file("Parking.md").exists() && shows(&url, "parking quota"));
    rig.ws
        .update_in(cx, |w, window, cx| w.confirm_ok(window, cx));
    wait(cx, 3);
    assert!(!rig.file("Parking.md").exists());
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

/// The note with the link is deleted from its row while its namesake in another folder is open:
/// it still asks first, and the link stops.
#[gpui::test]
fn deleting_a_linked_note_asks_though_its_namesake_is_open(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let (_, [linked, namesake]) = rig.second_folder(cx, "Other words.\n");
    rig.ws
        .update_in(cx, |w, window, cx| w.open_entry(&namesake, window, cx));
    cx.run_until_parked();
    rig.ws.update(cx, |w, cx| w.ask_delete_row(&linked, cx));
    assert!(
        rig.ws
            .read_with(cx, |w, _| matches!(w.confirm, Some(Confirm::Delete { .. }))),
        "the note has a link and nothing asked"
    );
    rig.ws
        .update_in(cx, |w, window, cx| w.confirm_ok(window, cx));
    wait(cx, 3);
    assert!(!rig.file("Parking.md").exists());
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

/// The folder was copied, id line and all, and the copy is opened beside it: words typed into
/// the copy do not go out on the original's link.
#[gpui::test]
fn a_copy_of_the_folder_never_reaches_the_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let (copy_file, [_, copy]) = rig.second_folder(cx, &rig.text("Parking.md"));
    rig.ws
        .update_in(cx, |w, window, cx| w.open_entry(&copy, window, cx));
    cx.run_until_parked();
    rig.write(cx, "PRIVATE ");
    wait(cx, 40);
    let typed = std::fs::read_to_string(copy_file).expect("the copy");
    assert!(typed.contains("PRIVATE"), "typed into the copy: {typed}");
    assert!(!rig.text("Parking.md").contains("PRIVATE"));
    assert!(
        !shows(&url, "PRIVATE"),
        "the copy's words went out on the link"
    );
}

/// A note that was never shared shows no link, though a note of the same id in another folder
/// has one.
#[gpui::test]
fn a_namesake_never_shows_the_other_notes_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.make(cx);
    let (_, [_, namesake]) = rig.second_folder(cx, "Other words.\n");
    rig.ws
        .update_in(cx, |w, window, cx| w.open_entry(&namesake, window, cx));
    cx.run_until_parked();
    assert!(
        !rig.ws.update(cx, |w, cx| w.share_marked(namesake.id(), cx)),
        "the other folder's link shows on this note"
    );
}

#[gpui::test]
fn deleting_a_copy_of_a_linked_note_keeps_its_link(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    std::fs::write(rig.file("Parking copy.md"), rig.text("Parking.md")).expect("copy");
    rig.changed_outside(cx);
    let copy = rig.id_of(cx, "Parking copy.md");
    rig.ws.update(cx, |w, cx| w.ask_delete(&copy, cx));
    assert!(rig.ws.read_with(cx, |w, _| w.confirm.is_none()));
    wait(cx, 3);
    assert!(!rig.file("Parking copy.md").exists());
    assert!(shows(&url, "parking quota"));
    assert!(link(cx).is_some_and(|k| !k.stopping));
}

#[gpui::test]
fn a_note_without_a_link_is_deleted_without_asking(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    let id = rig.id_of(cx, "Newsletter.md");
    rig.ws.update(cx, |w, cx| w.ask_delete(&id, cx));
    assert!(rig.ws.read_with(cx, |w, _| w.confirm.is_none()));
    wait(cx, 3);
    assert!(!rig.file("Newsletter.md").exists(), "the note is gone");
    assert!(
        shows(&url, "parking quota"),
        "the other note keeps its link"
    );
}

#[gpui::test]
fn a_stop_made_offline_is_asked_again_until_the_server_answers(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    rig.wire.cut.store(true, Ordering::SeqCst);
    let id = rig.id_of(cx, "Parking.md");
    rig.ws.update(cx, |w, cx| w.ask_delete(&id, cx));
    rig.ws
        .update_in(cx, |w, window, cx| w.confirm_ok(window, cx));
    wait(cx, 3);
    assert!(link(cx).is_some_and(|k| k.stopping));
    assert!(shows(&url, "parking quota"));
    rig.wire.cut.store(false, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_retry(cx));
    cx.run_until_parked();
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

#[gpui::test]
fn only_a_newly_unreadable_picture_holds_an_update(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let note = "# Parking\n\nWords.\n\n![](missing.png)\n";
    let (rig, cx) = rig(cx, &[("Parking", note)]);
    // Unreadable when the person agreed: the link is made and follows edits.
    let url = rig.make(cx);
    let text = rig.text("Parking.md") + "\nMore words.\n";
    std::fs::write(rig.file("Parking.md"), &text).expect("edited");
    rig.changed_outside(cx);
    assert!(shows(&url, "More words"));
    std::fs::write(
        rig.file("Parking.md"),
        text + "\nNewest.\n\n![](second.png)\n",
    )
    .expect("edited");
    rig.changed_outside(cx);
    assert_eq!(
        link(cx).and_then(|k| k.wait),
        Some(Wait::Picture("second.png".to_owned()))
    );
    assert!(!shows(&url, "Newest"));
}

#[gpui::test]
fn stop_all_leaves_nothing_readable(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.stop_all_pressed(cx)));
    cx.run_until_parked();
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

/// Duplicate makes a note of its own: the link goes on following the original, and nothing
/// typed into the copy goes out, even once the original is deleted.
#[gpui::test]
fn duplicating_a_shared_note_leaves_its_link_on_the_original(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    let id = rig.id_of(cx, "Parking.md");
    rig.ws
        .update_in(cx, |w, window, cx| w.duplicate_doc(&id, window, cx));
    wait(cx, 3);
    // The copy is the open note now.
    rig.write(cx, "PRIVATE ");
    wait(cx, 40);
    std::fs::write(
        rig.file("Parking.md"),
        rig.text("Parking.md") + "\nEdited since.\n",
    )
    .expect("edited");
    rig.changed_outside(cx);
    assert!(shows(&url, "Edited since"), "{:?}", link(cx));
    assert!(!shows(&url, "PRIVATE"));
}

/// The link is of the file it was made on: deleting that file stops it, though another file
/// carries the same id line. The other one was never shared.
#[gpui::test]
fn deleting_the_linked_note_stops_its_link_though_a_copy_remains(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    let original = rig.id_of(cx, "Parking.md");
    rig.private_copy(cx);
    // Looking at the copy's panel does not move the link to the copy.
    let copy = rig.id_of(cx, "Parking copy.md");
    rig.ws.update_in(cx, |w, window, cx| {
        w.open(&copy, window, cx);
        w.open_share_panel(window, cx);
        w.close_share_panel(cx);
    });
    cx.run_until_parked();
    rig.ws.update(cx, |w, cx| w.ask_delete(&original, cx));
    assert!(
        rig.ws
            .read_with(cx, |w, _| matches!(w.confirm, Some(Confirm::Delete { .. }))),
        "the delete asks"
    );
    rig.ws
        .update_in(cx, |w, window, cx| w.confirm_ok(window, cx));
    wait(cx, 3);
    rig.changed_outside(cx);
    wait(cx, 40);
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

#[gpui::test]
fn a_linked_note_trashed_by_sync_stops_though_a_copy_remains(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE), ("Newsletter", "Other words.\n")]);
    let url = rig.make(cx);
    rig.private_copy(cx);
    let original = rig.id_of(cx, "Parking.md");
    // As a sync round applies another device's delete: no dialog here.
    rig.ws.update(cx, |w, _| {
        w.store.delete(&w.store.key(&original)).expect("trashed")
    });
    rig.changed_outside(cx);
    wait(cx, 40);
    assert_eq!(read(&url), None, "the copy went out instead");
    assert_eq!(link(cx), None);
}

/// Stop all, and removing the server, count the link that is still on its way up.
#[gpui::test]
fn stop_all_reaches_a_link_still_being_made(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let release = rig.wire.hold(is_publish);
    rig.press_make(cx);
    cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.stop_all_pressed(cx)));
    cx.run_until_parked();
    release.send(()).expect("held");
    wait(cx, 3);
    assert_eq!(rig.server_links(), 0);
    assert_eq!(link(cx), None);
}

#[gpui::test]
fn removing_the_server_reaches_a_link_still_being_made(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let release = rig.wire.hold(is_publish);
    rig.press_make(cx);
    cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.remove_server(cx)));
    cx.run_until_parked();
    release.send(()).expect("held");
    wait(cx, 3);
    assert_eq!(rig.server_links(), 0);
    assert_eq!(link(cx), None);
}

#[gpui::test]
fn reset_reaches_a_link_still_being_made(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let publish = rig.wire.hold(is_publish);
    rig.press_make(cx);
    // The link goes up after the reset has listed, before the old key is put out.
    let new_key = rig.wire.hold(is_new_key);
    cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.reset(cx)));
    cx.run_until_parked();
    publish.send(()).expect("held");
    cx.run_until_parked();
    new_key.send(()).expect("held");
    wait(cx, 3);
    assert_eq!(rig.server_links(), 0);
    assert_eq!(link(cx), None);
}

/// "Remove and leave links live" does what it says, after a stop that could not reach.
#[gpui::test]
fn links_left_live_are_left_live(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    rig.wire.cut.store(true, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_stop_and_remove(1, cx));
    cx.run_until_parked();
    assert!(rig.ws.read_with(cx, |w, _| matches!(
        w.confirm,
        Some(Confirm::RemoveShareServer {
            unreachable: true,
            ..
        })
    )));
    rig.ws
        .update_in(cx, |w, window, cx| w.confirm_ok(window, cx));
    cx.run_until_parked();
    rig.wire.cut.store(false, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_retry(cx));
    wait(cx, 3);
    assert!(shows(&url, "parking quota"));
    assert!(link(cx).is_some_and(|k| !k.stopping));
}

/// The server took the link and the answer was an error: nobody is left with a live link that
/// the panel says was not made.
#[gpui::test]
fn a_first_send_the_server_may_have_taken_is_stopped(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.wire.bad_gateway.store(true, Ordering::SeqCst);
    rig.press_make(cx);
    wait(cx, 3);
    assert_eq!(rig.server_links(), 0);
    assert_eq!(link(cx), None);
}

/// What is read is checked to be the linked note: the list's cache goes by time and size.
#[gpui::test]
fn another_note_put_under_the_linked_name_is_not_sent(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    rig.wire.cut.store(true, Ordering::SeqCst);
    rig.write(cx, "alpha ");
    wait(cx, 40);
    rig.changed_outside(cx);
    let path = rig.file("Parking.md");
    let len = rig.text("Parking.md").len();
    let written = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("a time");
    let mut other = "# Diary\n\nPRIVATE words.\n".to_owned();
    other.push_str(&"x".repeat(len - other.len()));
    std::fs::write(&path, other).expect("swapped");
    std::fs::File::options()
        .write(true)
        .open(&path)
        .and_then(|f| f.set_modified(written))
        .expect("the old time");
    rig.wire.cut.store(false, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_retry(cx));
    cx.run_until_parked();
    assert!(!shows(&url, "PRIVATE"));
}

#[gpui::test]
fn make_link_leaves_an_empty_note_as_it_was(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", "")]);
    rig.press_make(cx);
    wait(cx, 3);
    assert_eq!(rig.text("Parking.md"), "");
    assert_eq!(rig.server_links(), 0);
}

/// A keychain that does not answer.
struct Refuses;

impl SecretStore for Refuses {
    fn get<'a>(&'a self, _: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(async { Err(PortError::Io("refused".into())) })
    }

    fn set<'a>(&'a self, _: &'a str, _: SecretValue) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async { Err(PortError::Io("refused".into())) })
    }

    fn delete<'a>(&'a self, _: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async { Err(PortError::Io("refused".into())) })
    }
}

/// An unread keychain is not a refusal of the server's: the panel does not say to stop the link.
#[gpui::test]
fn a_keychain_that_does_not_answer_says_nothing_false(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.make(cx);
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, _| {
            s.set_secrets(crate::delu_settings::Secrets::over(Arc::new(Refuses)));
        });
    });
    rig.write(cx, "alpha ");
    wait(cx, 40);
    let kept = link(cx).expect("kept");
    assert!(kept.pending);
    assert_eq!(kept.wait, None);
}

/// A note the server refused as too large is not uploaded again until it changes: not on coming
/// back to the app, nor on leaving it.
#[gpui::test]
fn a_note_refused_as_too_large_waits_for_a_change(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    *rig.wire.refuse.lock().expect("lock") = Some((413, "too_large"));
    rig.write(cx, "alpha ");
    wait(cx, 40);
    assert_eq!(link(cx).and_then(|k| k.wait), Some(Wait::TooLarge));
    rig.wire.take();
    rig.ws.update(cx, |w, cx| {
        w.share_retry(cx);
        w.share_flush(cx);
    });
    cx.run_until_parked();
    assert_eq!(rig.wire.take(), Vec::<String>::new());
    *rig.wire.refuse.lock().expect("lock") = None;
    rig.write(cx, "beta ");
    wait(cx, 40);
    assert!(shows(&url, "beta"));
    assert_eq!(link(cx).and_then(|k| k.wait), None);
}

/// The same for a note refused for this device or for room, until something changes that could
/// mend it: here, the server typed again.
#[gpui::test]
fn a_refused_note_waits_until_something_changes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    let cases = [
        (401, "bad_signature", Wait::NotAllowed, "alpha "),
        (403, "not_your_link", Wait::NotAllowed, "beta "),
        (507, "storage_full", Wait::Full, "gamma "),
    ];
    for (code, why, waits, word) in cases {
        *rig.wire.refuse.lock().expect("lock") = Some((code, why));
        rig.write(cx, word);
        wait(cx, 40);
        assert_eq!(link(cx).and_then(|k| k.wait), Some(waits.clone()));
        rig.wire.take();
        rig.ws.update(cx, |w, cx| {
            w.share_retry(cx);
            w.share_flush(cx);
        });
        cx.run_until_parked();
        assert_eq!(rig.wire.take(), Vec::<String>::new(), "{code}");
        assert_eq!(link(cx).and_then(|k| k.wait), Some(waits));
        *rig.wire.refuse.lock().expect("lock") = None;
        let origin = rig.origin.clone();
        cx.update(|_, cx| {
            sharing(cx).update(cx, |s, cx| s.set_server(&origin, PASSWORD.to_owned(), cx));
        });
        cx.run_until_parked();
        rig.ws.update(cx, |w, cx| w.share_retry(cx));
        cx.run_until_parked();
        assert!(shows(&url, word), "{code}");
        assert_eq!(link(cx).and_then(|k| k.wait), None);
    }
}

/// A keychain that holds nothing: the sharing key is gone.
struct Forgot;

impl SecretStore for Forgot {
    fn get<'a>(&'a self, _: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(async { Ok(None) })
    }

    fn set<'a>(&'a self, _: &'a str, _: SecretValue) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async { Ok(()) })
    }

    fn delete<'a>(&'a self, _: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async { Ok(()) })
    }
}

#[gpui::test]
fn a_gone_sharing_key_is_said_in_the_panel(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.make(cx);
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, _| {
            s.set_secrets(crate::delu_settings::Secrets::over(Arc::new(Forgot)));
        });
    });
    rig.ws
        .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("share-key-gone").is_some());
}

/// Make link with an address the server does not call itself: the key was let in a moment
/// before, so the words send the person to the address and not to Reset.
#[gpui::test]
fn an_address_the_server_does_not_call_itself_is_said_so(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let typed = rig.origin.replace("127.0.0.1", "localhost");
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, cx| s.set_server(&typed, PASSWORD.to_owned(), cx));
    });
    cx.run_until_parked();
    rig.press_make(cx);
    wait(cx, 3);
    let said = rig
        .ws
        .read_with(cx, |w, _| {
            w.share_panel.as_ref().and_then(|p| p.error.clone())
        })
        .expect("said");
    assert!(said.contains("Check that the address"), "{said}");
    assert!(!said.contains("eset"), "{said}");
    assert_eq!(rig.server_links(), 0);
}

#[gpui::test]
fn the_panel_says_a_stopped_link_waits_for_the_server(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    rig.make(cx);
    rig.wire.cut.store(true, Ordering::SeqCst);
    let made = link(cx).expect("kept").shared.link;
    cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.stop(&[made], cx)));
    cx.run_until_parked();
    rig.ws
        .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("share-make").is_some());
    assert!(cx.debug_bounds("share-old-link").is_some());
    rig.wire.cut.store(false, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_retry(cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("share-old-link").is_none());
}

/// A stop left behind with a removed server says how to finish it, the Reset sheet warns of it,
/// and adding that server again finishes it at once.
#[gpui::test]
fn a_stop_left_for_a_removed_server_says_how_to_finish_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);
    rig.wire.cut.store(true, Ordering::SeqCst);
    let made = link(cx).expect("kept").shared.link;
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, cx| {
            s.stop(&[made], cx);
            s.remove_server(cx);
        });
    });
    cx.run_until_parked();
    let said: Vec<String> = cx.update(|_, cx| {
        let state = sharing(cx);
        let lines = rig.ws.read(cx).share_lines(state.read(cx));
        lines.into_iter().map(|line| line.said).collect()
    });
    let origin = rig.origin.clone();
    assert_eq!(
        said,
        [format!(
            "This link may still work. Add {origin} again to stop it."
        )]
    );
    let sheet = rig.ws.update(cx, |w, cx| w.share_reset_says(cx));
    assert!(
        sheet.contains("1 link is still waiting to stop."),
        "{sheet}"
    );
    rig.wire.cut.store(false, Ordering::SeqCst);
    // Another server answering says nothing about the removed one: it is not asked.
    let other = origin.replace("127.0.0.1", "localhost");
    rig.wire.take();
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, cx| s.set_server(&other, PASSWORD.to_owned(), cx));
    });
    wait(cx, 3);
    let sent = rig.wire.take();
    assert!(!sent.iter().any(|r| r.starts_with("Delete ")), "{sent:?}");
    cx.update(|_, cx| {
        sharing(cx).update(cx, |s, cx| s.set_server(&origin, PASSWORD.to_owned(), cx));
    });
    wait(cx, 3);
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
}

/// Once the server answers anything, a stop that waits for it goes: the person need not leave
/// the app and come back.
#[gpui::test]
fn a_waiting_stop_goes_once_the_server_answers(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let stop_offline = |cx: &mut VisualTestContext| {
        rig.wire.cut.store(true, Ordering::SeqCst);
        let made = link(cx).expect("kept").shared.link;
        cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.stop(&[made], cx)));
        cx.run_until_parked();
        rig.wire.cut.store(false, Ordering::SeqCst);
    };
    // Settings › Sharing asks the server for its list.
    let url = rig.make(cx);
    stop_offline(cx);
    cx.update(|_, cx| sharing(cx).update(cx, |s, cx| s.refresh_list(cx)));
    wait(cx, 3);
    assert_eq!(read(&url), None);
    assert_eq!(link(cx), None);
    // Make link reaches it.
    let url = rig.make(cx);
    stop_offline(cx);
    rig.press_make(cx);
    wait(cx, 3);
    assert_eq!(read(&url), None);
    assert_eq!(rig.server_links(), 1);
}

/// The sheet that asks about live links has three buttons with long labels: all of them stay on
/// the card, also in the smallest window.
#[gpui::test]
fn the_remove_server_buttons_stay_on_the_card(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    for side in [1200., 480.] {
        cx.simulate_resize(size(px(side), px(side)));
        rig.ws.update(cx, |w, cx| {
            w.confirm = Some(Confirm::RemoveShareServer {
                live: 12,
                unreachable: false,
                asked: Vec::new(),
            });
            cx.notify();
        });
        wait(cx, 1);
        let card = cx.debug_bounds("dialog-card").expect("card");
        for name in ["confirm-cancel", "confirm-leave-links", "confirm-ok"] {
            let button = cx.debug_bounds(name).expect(name);
            assert!(
                button.left() >= card.left() && button.right() <= card.right(),
                "{name} at {side}: {button:?} leaves {card:?}"
            );
        }
    }
}

/// "Start over" deletes the synced copy and makes a new one. Links are kept apart from it,
/// on the same server too.
#[gpui::test]
fn a_share_link_still_opens_after_start_over(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["the-publish-password"]);
    use delu_sync::client::{Client, ClientConfig};
    use futures::executor::block_on;

    use super::dsync::{delu_prefs, press, serial_guard, set_stop};
    use crate::delu_sync::dsync::{DeluFailure, PlatformClock, Ports, platform_random};
    use crate::delu_sync::ui::SyncUi;

    let _serial = serial_guard();
    let (rig, cx) = rig(cx, &[("Parking", NOTE)]);
    let url = rig.make(cx);

    // The same server keeps this library's synced copy.
    let secrets = Arc::new(delu_ports::MemorySecretStore::new());
    let config = ClientConfig {
        server_origin: rig.origin.clone(),
        device_name: "Laptop".into(),
        creation_secret: None,
    };
    let old = {
        let clock = PlatformClock::default();
        let mut rng = platform_random();
        let mut client = Client::try_new(
            rig.wire.as_ref(),
            secrets.as_ref(),
            &clock,
            config,
            &mut rng,
        )
        .expect("client");
        let mut prepared = block_on(client.prepare_vault()).expect("prepare");
        block_on(client.commit_create(&mut prepared)).expect("commit");
        prepared.session.vault_id
    };
    let root = rig
        .ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_vault_id = old.to_string();
        p.delu_vault_origin = rig.origin.clone();
    });
    set_stop(Some(DeluFailure::NothingReadable), &root);
    rig.ws.update(cx, |w, _| {
        w.sync.native.delu_ports = Some(Ports {
            http: rig.wire.clone(),
            clock: PlatformClock::default(),
        });
        w.sync.native.delu_secrets = Some(secrets.clone());
    });
    super::open_page(&rig.ws, cx, "sync", false);

    press(cx, &rig.ws, "delu-start-over");
    press(cx, &rig.ws, "delu-start-over-go");
    cx.update(|_, cx| {
        let ui = cx.global_mut::<SyncUi>();
        ui.key_saved = Some("Written down".into());
        ui.kept_recovery = true;
    });
    press(cx, &rig.ws, "delu-rec-finish");
    assert_ne!(
        crate::delu_sync::prefs::get().delu_vault_id,
        old.to_string()
    );

    // Eight days on, the old copy is gone for good.
    crate::clock::advance(Duration::from_secs(8 * 86_400));
    let slot = HttpRequest::new(
        HttpMethod::Get,
        format!("{}/v1/vaults/{old}/slot", rig.origin),
    );
    assert_eq!(
        block_on(rig.wire.send(slot)).expect("an answer").status,
        404
    );
    assert!(shows(&url, "parking quota"));
    assert_eq!(rig.server_links(), 1);
}
