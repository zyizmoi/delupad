//! The set-up against a fake Cloudflare on loopback. No test reaches beyond this computer.
#![cfg(not(target_arch = "wasm32"))]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use delu_cloudflare::fake::{Fake, OTHER, back, files, link_parts};
use delu_cloudflare::{
    AlreadyThere, Change, Cloudflare, Config, Ended, NotStarted, Setup, State, Target, Why,
};
use delu_ports::{HttpClient, HttpRequest, HttpResponse, PortError, PortFuture};
use futures::executor::block_on;

fn start(app: &Cloudflare) -> Setup {
    app.start(Arc::new(Plain)).unwrap()
}

/// The smallest HTTP client that can talk to the fake.
struct Plain;

impl HttpClient for Plain {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move { exchange(&request).ok_or_else(|| PortError::Io("lost".into())) })
    }
}

fn exchange(request: &HttpRequest) -> Option<HttpResponse> {
    let rest = request.url.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/')?;
    assert!(
        host.starts_with("127.0.0.1:"),
        "a test stays on this computer"
    );
    let mut stream = TcpStream::connect(host).ok()?;
    let mut head = format!(
        "{:?} /{path} HTTP/1.1\r\nhost: {host}\r\ncontent-length: {}\r\nconnection: close\r\n",
        request.method,
        request.body.len()
    )
    .replacen("Get", "GET", 1)
    .replacen("Put", "PUT", 1)
    .replacen("Post", "POST", 1)
    .replacen("Delete", "DELETE", 1);
    for (name, value) in &request.headers {
        head.extend([name, ": ", value, "\r\n"]);
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(&request.body).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    Some(HttpResponse {
        status: head.split_whitespace().nth(1)?.parse().ok()?,
        headers,
        body: body.as_bytes().to_vec(),
    })
}

fn next(setup: &mut Setup) -> State {
    block_on(setup.next()).expect("a state")
}

/// The sign-in link's \`state\`, and the port it comes back to.
fn link(setup: &mut Setup) -> (u16, String) {
    let State::WaitingForBrowser { url } = next(setup) else {
        panic!("expected the link first")
    };
    for part in [
        "response_type=code",
        "client_id=test-client",
        "code_challenge_method=S256",
        "code_challenge=",
        "scope=workers-scripts.admin",
    ] {
        assert!(url.contains(part), "{part} in {url}");
    }
    link_parts(&url)
}

fn allow(setup: &mut Setup) -> u16 {
    let (port, state) = link(setup);
    let page = back(port, &format!("code=the-code&state={state}"));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Delupad is connected"));
    assert!(page.contains("You can close this page and go back to Delupad."));
    port
}

/// Every state up to and with the last one.
fn rest(setup: &mut Setup) -> Vec<State> {
    let mut states = Vec::new();
    while let Some(state) = block_on(setup.next()) {
        states.push(state);
    }
    states
}

fn ended(states: &[State]) -> &Ended {
    match states.last() {
        Some(State::Ended(ended)) => ended,
        other => panic!("expected no server: {other:?}"),
    }
}

/// A transport with a bug: it panics when this is in the address.
struct Panics(&'static str);

impl HttpClient for Panics {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        assert!(!request.url.contains(self.0), "a bug in the transport");
        Plain.send(request)
    }
}

/// Runs a set-up that the person allows.
fn run(fake: &Fake) -> Vec<State> {
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    rest(&mut setup)
}

#[test]
fn an_empty_client_id_or_no_server_file_is_not_available() {
    let config = Config {
        client_id: String::new(),
        ..Config::default()
    };
    let no_client = Cloudflare::new(config, Some(files()));
    let fake = Fake::new(|_| {});
    let no_server = Cloudflare::new(fake.config(), None);
    for app in [no_client, no_server] {
        assert!(!app.available());
        assert_eq!(
            app.start(Arc::new(Plain)).unwrap_err(),
            NotStarted::NotAvailable
        );
    }
}

#[test]
fn the_sign_in_client_id_has_cloudflares_shape() {
    let id = delu_cloudflare::CLIENT_ID;
    assert_eq!(id.len(), 32, "{id}");
    assert!(
        id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "{id}"
    );
}

#[test]
fn a_server_is_made_and_the_permission_given_back() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let port = allow(&mut setup);
    let states = rest(&mut setup);
    let State::Done(server) = states.last().unwrap() else {
        panic!("{states:?}")
    };
    assert_eq!(states[..2], [State::SettingUp, State::Connecting]);
    assert_eq!(server.address, fake.base);
    assert_eq!(server.account, "Mine");
    assert_eq!(server.worker, "delupad-sync");
    assert_eq!(server.password.expose(), fake.world.lock().unwrap().secret);
    assert_eq!(server.password.expose().len(), 32);
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
    assert_eq!(fake.asked("PUT "), 1, "no workers.dev name was made");
    assert!(fake.given_back());
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(),
        "closed"
    );
}

#[test]
fn a_refresh_token_that_comes_is_given_back_too() {
    let fake = Fake::new(|w| w.refresh_token = true);
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    assert!(fake.given_back());
}

#[test]
fn refused_asks_cloudflare_nothing() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let (port, state) = link(&mut setup);
    let page = back(port, &format!("error=access_denied&state={state}"));
    assert!(page.contains("Setup cancelled"));
    assert!(page.contains("Nothing was changed. You can close this page."));
    assert_eq!(ended(&rest(&mut setup)).why, Why::Refused);
    assert_eq!(fake.log(), [""; 0]);
}

#[test]
fn a_wrong_state_is_left_alone_and_cancel_ends_the_wait() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let (port, state) = link(&mut setup);
    for wrong in ["x".repeat(state.len()), "short".into()] {
        let page = back(port, &format!("code=the-code&state={wrong}"));
        assert!(page.starts_with("HTTP/1.1 400"), "{page}");
    }
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert_eq!(fake.log(), [""; 0], "no code was swapped");
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(),
        "closed"
    );
}

#[test]
fn pressed_twice_runs_once_and_can_start_again() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut first = start(&app);
    assert_eq!(
        app.start(Arc::new(Plain)).unwrap_err(),
        NotStarted::AlreadyRunning
    );
    link(&mut first);
    first.cancel();
    rest(&mut first);
    let mut again = start(&app);
    link(&mut again);
}

#[test]
fn a_browser_that_never_returns_times_out() {
    let fake = Fake::new(|_| {});
    let mut config = fake.config();
    config.browser_wait = Duration::from_millis(50);
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    link(&mut setup);
    assert_eq!(ended(&rest(&mut setup)).why, Why::TimedOut);
}

#[test]
fn the_first_free_port_is_taken_and_all_busy_says_so() {
    let fake = Fake::new(|_| {});
    let holder = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let held = holder.local_addr().unwrap().port();

    let mut config = fake.config();
    config.ports = vec![held, 0];
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    assert_ne!(link(&mut setup).0, held);

    let mut config = fake.config();
    config.ports = vec![held];
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    assert_eq!(ended(&rest(&mut setup)).why, Why::PortBusy);
}

#[test]
fn several_accounts_come_back_as_a_choice() {
    let fake = Fake::new(|w| w.accounts.push((OTHER, "Work")));
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    assert_eq!(next(&mut setup), State::SettingUp);
    let State::ChooseAccount(accounts) = next(&mut setup) else {
        panic!("expected a choice")
    };
    assert_eq!(
        accounts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["Mine", "Work"]
    );
    setup.choose("not-one-of-them");
    setup.choose(OTHER);
    assert!(matches!(rest(&mut setup).last(), Some(State::Done(_))));
    let in_work = format!("/client/v4/accounts/{OTHER}/");
    assert!(
        fake.log()
            .iter()
            .filter(|l| l.contains("/workers/"))
            .all(|l| l.contains(&in_work))
    );
}

#[test]
fn no_ticked_account_makes_nothing() {
    let fake = Fake::new(|w| w.accounts.clear());
    assert_eq!(ended(&run(&fake)).why, Why::NoAccount);
    assert_eq!(fake.asked("PUT "), 0);
    assert!(fake.given_back());
}

/// Runs until the set-up asks about the server that is there.
fn asked_about_the_server(setup: &mut Setup) -> AlreadyThere {
    loop {
        match next(setup) {
            State::AlreadyThere(there) => return there,
            State::SettingUp => {}
            other => panic!("expected the question: {other:?}"),
        }
    }
}

#[test]
fn a_server_there_already_asks_before_anything_is_made() {
    let fake = Fake::new(|w| w.workers.push("delupad-sync".into()));
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    let there = asked_about_the_server(&mut setup);
    assert_eq!(there.account.name, "Mine");
    assert_eq!(there.servers, ["delupad-sync"]);
    assert_eq!(there.next, "delupad-sync-2");
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
    setup.make_another();
    assert!(matches!(rest(&mut setup).last(), Some(State::Done(_))));
    assert_eq!(
        fake.workers(),
        ["personal-site", "delupad-sync", "delupad-sync-2"]
    );
    assert!(
        !fake
            .log()
            .iter()
            .any(|l| l.ends_with("/scripts/delupad-sync"))
    );
}

#[test]
fn cancelled_at_the_question_makes_nothing() {
    let fake = Fake::new(|w| {
        w.workers.push("delupad-sync".into());
        w.name = None;
    });
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    asked_about_the_server(&mut setup);
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert_eq!(fake.asked("PUT "), 0, "not even a workers.dev name");
    assert_eq!(fake.asked("POST /client"), 0);
    assert!(fake.given_back());
}

#[test]
fn every_name_taken_says_so() {
    let fake = Fake::new(|w| {
        w.workers.push("delupad-sync".into());
        w.workers
            .extend((2..=9).map(|n| format!("delupad-sync-{n}")));
        w.name = None;
    });
    let states = run(&fake);
    assert_eq!(ended(&states).why, Why::NameTaken);
    assert_eq!(fake.asked("PUT "), 0, "not even a workers.dev name");
    assert!(fake.given_back());
}

#[test]
fn an_account_without_a_name_gets_a_neutral_one() {
    let fake = Fake::new(|w| {
        w.name = None;
        w.names_taken = 2;
    });
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    let name = fake.world.lock().unwrap().name.clone().unwrap();
    let tail = name.strip_prefix("notes-").unwrap();
    assert_eq!(tail.len(), 8);
    assert!(
        tail.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    );
}

#[test]
fn a_name_cloudflare_will_not_give_ends_with_nothing_made() {
    for (forbidden, taken, tries) in [(true, 0, 1), (false, 9, 5)] {
        let fake = Fake::new(|w| {
            w.name = None;
            w.name_forbidden = forbidden;
            w.names_taken = taken;
        });
        assert_eq!(ended(&run(&fake)).why, Why::NoWorkersName);
        assert_eq!(fake.asked("PUT "), tries);
        assert_eq!(fake.workers(), ["personal-site"]);
        assert!(fake.given_back());
    }
}

#[test]
fn an_upload_cut_off_half_way_is_removed() {
    let fake = Fake::new(|w| w.cut_upload = true);
    let states = run(&fake);
    assert_eq!(ended(&states).why, Why::Offline);
    assert_eq!(ended(&states).left_behind, None);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn a_refused_upload_leaves_nothing() {
    let fake = Fake::new(|w| w.upload_status = Some(403));
    assert_eq!(ended(&run(&fake)).why, Why::Failed);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn a_claim_whose_answer_is_lost_is_removed_by_its_mark() {
    let fake = Fake::new(|w| w.cut_claim = true);
    let states = run(&fake);
    assert_eq!(ended(&states).why, Why::Offline);
    assert_eq!(ended(&states).left_behind, None);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn a_new_address_gets_fifteen_minutes_and_says_slow_after_twenty_seconds() {
    let config = Config::default();
    // signing up and confirming an e-mail takes a while
    assert_eq!(config.browser_wait, Duration::from_mins(30));
    assert_eq!(config.ready_wait, Duration::from_mins(15));
    assert_eq!(config.slow_after, Duration::from_secs(20));
}

#[test]
fn a_404_after_a_good_answer_is_asked_again() {
    let fake = Fake::new(|w| {
        w.early_404 = 2;
        w.late_404 = 1;
    });
    let states = run(&fake);
    assert!(matches!(states.last(), Some(State::Done(_))));
    assert_eq!(fake.asked("GET /v1/creation"), 2 + 1 + 1 + 3);
}

#[test]
fn an_address_that_never_answers_is_removed() {
    let fake = Fake::new(|w| w.never_ready = true);
    let mut config = fake.config();
    config.ready_wait = Duration::from_millis(300);
    config.slow_after = Duration::from_millis(100);
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    allow(&mut setup);
    let states = rest(&mut setup);
    let slow = states.iter().filter(|s| **s == State::TakingLonger);
    assert_eq!(slow.count(), 1, "{states:?}");
    assert_eq!(ended(&states).why, Why::NeverAnswered);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn cancelled_after_the_upload_leaves_nothing() {
    let fake = Fake::new(|w| w.never_ready = true);
    let mut config = fake.config();
    config.slow_after = Duration::from_millis(20);
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    allow(&mut setup);
    while next(&mut setup) != State::TakingLonger {}
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn a_name_taken_since_the_list_is_not_overwritten() {
    let fake = Fake::new(|w| w.made_meanwhile = Some("delupad-sync"));
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    assert_eq!(fake.world.lock().unwrap().overwritten, [""; 0]);
    assert_eq!(
        fake.workers(),
        ["personal-site", "delupad-sync", "delupad-sync-2"]
    );
}

#[test]
fn a_lost_write_never_deletes_somebody_elses_worker() {
    let fake = Fake::new(|w| w.lose_first_write = true);
    let states = run(&fake);
    assert_eq!(ended(&states).why, Why::Offline);
    assert_eq!(ended(&states).left_behind, None);
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
    assert!(fake.given_back());
}

#[test]
fn an_unconfirmed_e_mail_has_its_own_end_and_leaves_nothing() {
    for call in [
        "GET scripts",
        "GET subdomain",
        "PUT subdomain",
        "POST workers",
        "PUT scripts/delupad-sync",
    ] {
        let fake = Fake::new(|w| {
            w.name = None;
            w.unconfirmed = Some(call);
        });
        let states = run(&fake);
        assert_eq!(ended(&states).why, Why::EmailNotConfirmed, "{call}");
        assert_eq!(ended(&states).left_behind, None);
        assert_eq!(fake.workers(), ["personal-site"]);
        assert!(fake.given_back());
    }
}

#[test]
fn a_full_account_has_its_own_end_and_leaves_nothing() {
    for call in ["POST workers", "PUT scripts/delupad-sync"] {
        let fake = Fake::new(|w| w.full = Some(call));
        let states = run(&fake);
        assert_eq!(ended(&states).why, Why::AccountFull, "{call}");
        assert_eq!(ended(&states).left_behind, None);
        assert_eq!(fake.workers(), ["personal-site"]);
        assert!(fake.given_back());
    }
}

#[test]
fn a_404_that_does_not_say_no_name_makes_none() {
    let fake = Fake::new(|w| w.odd_name_read = true);
    assert_eq!(ended(&run(&fake)).why, Why::Failed);
    assert_eq!(fake.asked("PUT "), 0, "the name there is stays");
    assert!(fake.given_back());
}

/// Sends the address a real set-up would ask, which has the name in it, to the fake.
struct AtItsAddress {
    fake: String,
    name_seen: Arc<Mutex<Option<String>>>,
}

impl HttpClient for AtItsAddress {
    fn send(&self, mut request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let address = request
            .url
            .strip_prefix("https://delupad-sync.")
            .and_then(|rest| rest.split_once(".workers.dev"));
        if let Some((name, path)) = address {
            *self.name_seen.lock().unwrap() = Some(name.to_owned());
            request.url = format!("{}{path}", self.fake);
        }
        Plain.send(request)
    }
}

#[test]
fn a_name_made_despite_an_unclear_answer_is_read_and_used() {
    for lost in [false, true] {
        let fake = Fake::new(|w| {
            w.name = None;
            w.name_answer_500 = !lost;
            w.cut_name = lost;
        });
        let mut config = fake.config();
        config.server = None;
        let app = Cloudflare::new(config, Some(files()));
        let name_seen = Arc::new(Mutex::new(None));
        let http = AtItsAddress {
            fake: fake.base.clone(),
            name_seen: name_seen.clone(),
        };
        let mut setup = app.start(Arc::new(http)).unwrap();
        allow(&mut setup);
        let states = rest(&mut setup);
        let Some(State::Done(server)) = states.last() else {
            panic!("{states:?}")
        };
        assert_eq!(fake.asked("PUT "), 2, "the name and the upload");
        let asked = fake.world.lock().unwrap().names_asked.clone();
        let [name] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        assert_eq!(name_seen.lock().unwrap().as_ref(), Some(name));
        assert_eq!(
            server.address,
            format!("https://delupad-sync.{name}.workers.dev")
        );
    }
}

#[test]
fn a_name_cloudflare_failed_to_make_is_asked_for_again() {
    let fake = Fake::new(|w| {
        w.name = None;
        w.name_fails = 2;
    });
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    let asked = fake.world.lock().unwrap().names_asked.clone();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|name| *name == asked[0]), "{asked:?}");
}

#[test]
fn a_name_made_late_is_not_changed() {
    let fake = Fake::new(|w| {
        w.name = None;
        w.name_late = true;
    });
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    let world = fake.world.lock().unwrap();
    assert_eq!(world.name.as_ref(), world.names_asked.first());
}

#[test]
fn a_name_cloudflare_keeps_failing_to_make_ends_at_its_page() {
    let fake = Fake::new(|w| {
        w.name = None;
        w.name_fails = 9;
    });
    assert_eq!(ended(&run(&fake)).why, Why::NoWorkersName);
    assert_eq!(fake.asked("PUT "), 5);
    assert_eq!(fake.world.lock().unwrap().name, None);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn cancel_ends_the_pause_before_a_name_is_asked_again() {
    let fake = Fake::new(|w| {
        w.name = None;
        w.name_fails = 9;
    });
    let mut config = fake.config();
    config.pause = Duration::from_secs(10);
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    allow(&mut setup);
    let asked_by = tokio::time::Instant::now() + Duration::from_secs(10);
    while fake.asked("PUT ") == 0 {
        assert!(tokio::time::Instant::now() < asked_by, "{:?}", fake.log());
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancelled = tokio::time::Instant::now();
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert!(cancelled.elapsed() < Duration::from_secs(4));
    assert_eq!(fake.asked("PUT "), 1);
    assert!(fake.given_back());
}

#[test]
fn an_address_that_closes_on_the_first_questions_is_asked_again() {
    let fake = Fake::new(|w| w.early_cut = 3);
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    assert_eq!(fake.asked("GET /v1/creation"), 3 + 3);
}

#[test]
fn a_page_that_hangs_does_not_hold_the_set_up() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let (port, _) = link(&mut setup);
    let mut slow = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    std::thread::Builder::new()
        .spawn(move || {
            for _ in 0..40 {
                if slow.write_all(b"x").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let cancelled = tokio::time::Instant::now();
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert!(cancelled.elapsed() < Duration::from_secs(4));
}

#[test]
fn a_panic_still_gives_the_permission_back() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = app.start(Arc::new(Panics("/workers/"))).unwrap();
    allow(&mut setup);
    assert_eq!(ended(&rest(&mut setup)).why, Why::Failed);
    assert!(fake.given_back());
    let mut again = start(&app);
    link(&mut again);
}

#[test]
fn an_account_id_is_not_printed() {
    let fake = Fake::new(|w| w.accounts.push((OTHER, "Work")));
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    assert_eq!(next(&mut setup), State::SettingUp);
    let shown = format!("{:?}", next(&mut setup));
    assert!(shown.contains("Work") && !shown.contains(OTHER), "{shown}");
}

const OLD: &str = "0123456789abcdef0123456789abcdef";

/// A change the person allows; a password it asks to keep is kept.
fn change(fake: &Fake, change: Change, target: Target) -> Vec<State> {
    change_over(fake, Arc::new(Plain), change, target)
}

fn change_over(
    fake: &Fake,
    http: Arc<dyn HttpClient + Send + Sync>,
    change: Change,
    target: Target,
) -> Vec<State> {
    let app = fake.app();
    let mut setup = app.change(http, change, target).unwrap();
    allow(&mut setup);
    let mut states = Vec::new();
    while let Some(state) = block_on(setup.next()) {
        if matches!(state, State::KeepPassword { .. }) {
            setup.password_kept();
        }
        states.push(state);
    }
    states
}

/// A fake with a server of an earlier set-up in it.
fn made(change_world: impl FnOnce(&mut delu_cloudflare::fake::World)) -> (Fake, Target) {
    let fake = Fake::new(|_| {});
    let target = fake.has_server("delupad-sync", OLD);
    change_world(&mut fake.world.lock().unwrap());
    (fake, target)
}

/// Every request that could change something in the account.
fn writes(fake: &Fake) -> Vec<String> {
    fake.log()
        .into_iter()
        .filter(|line| !line.starts_with("GET ") && !line.contains("/oauth2/"))
        .collect()
}

#[test]
fn an_update_sends_no_password_and_drops_none() {
    let (fake, target) = made(|w| w.version = Some(0));
    let states = change(&fake, Change::Update, target);
    assert_eq!(states.last(), Some(&State::Changed), "{states:?}");
    let world = fake.world.lock().unwrap();
    assert_eq!((world.updates, world.secret.as_str()), (1, OLD));
    drop(world);
    assert_eq!(writes(&fake).len(), 1);
    assert!(fake.given_back());
}

#[test]
fn a_server_another_device_updated_is_not_uploaded_again() {
    let (fake, target) = made(|_| {});
    let states = change(&fake, Change::Update, target);
    assert_eq!(states.last(), Some(&State::Changed), "{states:?}");
    assert_eq!(writes(&fake), [""; 0]);
}

/// It may be newer than this build's: nothing is put over a server that did not say.
#[test]
fn a_server_that_does_not_say_its_version_is_not_uploaded_over() {
    let (fake, target) = made(|w| w.version = None);
    let states = change(&fake, Change::Update, target);
    let end = ended(&states);
    assert_eq!((end.why, end.unchanged), (Why::Offline, true));
    assert_eq!(writes(&fake), [""; 0]);
    assert!(fake.given_back());
}

#[test]
fn a_new_password_is_asked_to_be_kept_before_the_server_takes_it() {
    let (fake, target) = made(|_| {});
    let app = fake.app();
    let mut setup = app
        .change(Arc::new(Plain), Change::ResetPassword, target)
        .unwrap();
    allow(&mut setup);
    assert_eq!(next(&mut setup), State::SettingUp);
    let State::KeepPassword { password, .. } = next(&mut setup) else {
        panic!("expected the password")
    };
    assert_ne!(password.expose(), OLD);
    assert_eq!(password.expose().len(), 32);
    assert_eq!(writes(&fake), [""; 0], "not sent before it is kept");
    setup.password_kept();
    assert_eq!(rest(&mut setup).last(), Some(&State::Changed));
    assert_eq!(fake.world.lock().unwrap().secret, password.expose());
    assert!(fake.given_back());
}

/// Cloudflare answers with the old password for some seconds after it took the new one.
#[test]
fn a_reset_is_done_only_when_the_server_takes_the_new_password() {
    let (fake, target) = made(|w| w.late_password = 4);
    let states = change(&fake, Change::ResetPassword, target);
    assert!(states.contains(&State::Connecting), "{states:?}");
    assert_eq!(states.last(), Some(&State::Changed), "{states:?}");
    let world = fake.world.lock().unwrap();
    assert_eq!((world.late_password, world.good_answers), (0, 3));
}

#[test]
fn cancel_while_the_password_is_being_kept_changes_nothing() {
    let (fake, target) = made(|_| {});
    let app = fake.app();
    let mut setup = app
        .change(Arc::new(Plain), Change::ResetPassword, target)
        .unwrap();
    allow(&mut setup);
    assert_eq!(next(&mut setup), State::SettingUp);
    assert!(matches!(next(&mut setup), State::KeepPassword { .. }));
    setup.cancel();
    let states = rest(&mut setup);
    let end = ended(&states);
    assert_eq!((end.why, end.unchanged), (Why::Cancelled, true));
    assert_eq!(fake.world.lock().unwrap().secret, OLD);
    assert_eq!(writes(&fake), [""; 0]);
    assert!(fake.given_back());
}

#[test]
fn remove_deletes_only_the_worker_with_the_kept_id() {
    let fake = Fake::new(|w| {
        w.workers.push("delupad-sync-2".into());
        w.page_size = 1;
    });
    let target = fake.has_server("delupad-sync", OLD);
    let states = change(&fake, Change::Remove, target);
    assert_eq!(states.last(), Some(&State::Changed), "{states:?}");
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync-2"]);
    assert_eq!(fake.asked("DELETE "), 1);
    assert!(fake.given_back());
}

#[test]
fn another_account_is_said_and_nothing_is_touched() {
    for job in [Change::Update, Change::ResetPassword, Change::Remove] {
        let (fake, target) = made(|w| w.accounts = vec![(OTHER, "Mine")]);
        let states = change(&fake, job, target);
        let end = ended(&states);
        assert_eq!(
            (end.why, end.unchanged),
            (Why::OtherAccount, true),
            "{job:?}"
        );
        assert_eq!(writes(&fake), [""; 0]);
        assert!(fake.given_back());
    }
}

/// Gone ends an update and a reset; for a removal it is what was asked for.
fn assert_gone(job: Change, states: &[State]) {
    if job == Change::Remove {
        assert_eq!(states.last(), Some(&State::Changed), "{states:?}");
    } else {
        assert_eq!(ended(states).why, Why::Gone, "{job:?}");
    }
}

#[test]
fn a_server_is_gone_only_when_the_whole_list_says_so() {
    for job in [Change::Update, Change::ResetPassword, Change::Remove] {
        // Not there at all, and another Worker under its name.
        let (absent, target) = made(|w| w.workers.retain(|n| n != "delupad-sync"));
        assert_gone(job, &change(&absent, job, target));
        let (anew, target) = made(|w| {
            w.other_ids.push(("delupad-sync".into(), "f".repeat(32)));
        });
        assert_gone(job, &change(&anew, job, target));
        assert_eq!(writes(&anew), [""; 0]);
        assert_eq!(anew.workers(), ["personal-site", "delupad-sync"]);
    }
}

#[test]
fn a_list_that_was_not_read_whole_is_an_ordinary_failure() {
    type Fault = fn(&mut delu_cloudflare::fake::World);
    let faults: [Fault; 2] = [
        |w| {
            w.page_size = 1;
            w.broken_page = Some(2);
        },
        |w| w.no_total = true,
    ];
    for fault in faults {
        let (fake, target) = made(fault);
        let end_states = change(&fake, Change::Remove, target);
        let end = ended(&end_states);
        assert_eq!((end.why, end.unchanged), (Why::Failed, true));
        assert_eq!(writes(&fake), [""; 0]);
    }
}

#[test]
fn a_refused_change_leaves_the_server_as_it_was() {
    for job in [Change::Update, Change::ResetPassword] {
        let (fake, target) = made(|w| {
            w.version = Some(0);
            w.write_status = Some(403);
        });
        let states = change(&fake, job, target);
        let end = ended(&states);
        assert_eq!((end.why, end.unchanged), (Why::Failed, true), "{job:?}");
        let world = fake.world.lock().unwrap();
        assert_eq!((world.updates, world.secret.as_str()), (0, OLD));
    }
    let (fake, target) = made(|w| w.write_status = Some(403));
    assert_eq!(
        ended(&change(&fake, Change::Remove, target)).why,
        Why::Failed
    );
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
}

#[test]
fn an_answer_lost_on_the_way_is_not_called_unchanged() {
    for applied in [false, true] {
        for job in [Change::Update, Change::ResetPassword] {
            let (fake, target) = made(|w| {
                w.version = Some(0);
                w.cut_write = Some(applied);
            });
            let states = change(&fake, job, target);
            let end = ended(&states);
            assert_eq!((end.why, end.unchanged), (Why::Offline, false), "{job:?}");
            assert!(fake.given_back());
        }
    }
    // A delete whose answer is lost is asked again, and finds it done.
    let (fake, target) = made(|w| w.cut_write = Some(true));
    let states = change(&fake, Change::Remove, target);
    assert_eq!(states.last(), Some(&State::Changed), "{states:?}");
    // One that never arrives leaves the server.
    let (fake, target) = made(|w| w.cut_write = Some(false));
    let states = change(&fake, Change::Remove, target);
    let end = ended(&states);
    assert_eq!((end.why, end.unchanged), (Why::Failed, false));
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
}

/// A connection that is lost at this request.
struct LostAt(&'static str);

impl HttpClient for LostAt {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        if request.url.contains(self.0) {
            return Box::pin(async { Err(PortError::Io("lost".into())) });
        }
        Plain.send(request)
    }
}

#[test]
fn a_connection_lost_before_the_change_leaves_the_server() {
    for job in [Change::Update, Change::ResetPassword, Change::Remove] {
        let (fake, target) = made(|w| w.version = Some(0));
        let states = change_over(&fake, Arc::new(LostAt("/workers?page=")), job, target);
        let end = ended(&states);
        assert_eq!((end.why, end.unchanged), (Why::Offline, true), "{job:?}");
        assert_eq!(writes(&fake), [""; 0]);
    }
}

#[test]
fn cancel_and_refusal_at_cloudflare_change_nothing() {
    let (fake, target) = made(|_| {});
    let app = fake.app();
    for refuse in [false, true] {
        let mut setup = app
            .change(Arc::new(Plain), Change::Remove, target.clone())
            .unwrap();
        let (port, state) = link(&mut setup);
        if refuse {
            let _ = back(port, &format!("error=access_denied&state={state}"));
        } else {
            setup.cancel();
        }
        let states = rest(&mut setup);
        let end = ended(&states);
        let why = if refuse { Why::Refused } else { Why::Cancelled };
        assert_eq!((end.why, end.unchanged), (why, true));
    }
    assert_eq!(fake.log(), [""; 0]);
}

/// A set-up that takes over the server that is there.
fn take_over(fake: &Fake) -> Vec<State> {
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    let mut states = Vec::new();
    while let Some(state) = block_on(setup.next()) {
        match state {
            State::AlreadyThere(_) => setup.use_existing(),
            State::KeepPassword { .. } => {
                assert_eq!(writes(fake), [""; 0], "kept before it is sent");
                setup.password_kept();
            }
            _ => {}
        }
        states.push(state);
    }
    states
}

#[test]
fn the_server_there_is_taken_over_with_a_new_password_and_nothing_else() {
    let fake = Fake::new(|_| {});
    fake.has_server("delupad-sync", OLD);
    let states = take_over(&fake);
    let Some(State::Done(server)) = states.last() else {
        panic!("{states:?}")
    };
    assert_eq!(server.worker, "delupad-sync");
    assert_eq!(server.account_id, delu_cloudflare::fake::ACCOUNT);
    assert_ne!(server.password.expose(), OLD);
    assert_eq!(fake.world.lock().unwrap().secret, server.password.expose());
    assert_eq!(writes(&fake).len(), 1, "only the password");
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
    assert!(fake.given_back());
    let shown = format!("{server:?}");
    assert!(!shown.contains(&server.account_id) && !shown.contains(&server.worker_id));
}

#[test]
fn a_worker_that_is_not_a_delupad_server_is_left_alone() {
    let fake = Fake::new(|w| {
        w.workers.push("delupad-sync".into());
        w.version = None;
    });
    let states = take_over(&fake);
    let end = ended(&states);
    assert_eq!((end.why, end.unchanged), (Why::NotOurs, true));
    assert_eq!(writes(&fake), [""; 0]);
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
}

#[test]
fn a_taken_over_server_is_not_removed_when_the_password_is_refused() {
    let fake = Fake::new(|w| w.write_status = Some(403));
    fake.has_server("delupad-sync", OLD);
    let states = take_over(&fake);
    assert_eq!(ended(&states).why, Why::Failed);
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
    assert_eq!(fake.asked("DELETE "), 0);
}

#[test]
fn only_the_names_a_setup_takes_can_be_changed() {
    let account = || delu_cloudflare::Account {
        id: delu_cloudflare::fake::ACCOUNT.to_owned(),
        name: "Mine".to_owned(),
    };
    for name in ["personal-site", "delupad-sync-10", "Delupad-Sync", ""] {
        assert!(Target::new(account(), name, "abc").is_none(), "{name}");
    }
    assert!(Target::new(account(), "delupad-sync-9", "a/b").is_none());
    let target = Target::new(account(), "delupad-sync", "abc123").unwrap();
    let shown = format!("{target:?}");
    assert!(!shown.contains(delu_cloudflare::fake::ACCOUNT) && !shown.contains("abc123"));
}
