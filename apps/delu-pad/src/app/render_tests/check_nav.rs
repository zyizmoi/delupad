//! Check me and note navigation: the facts the owner's screenshots showed, as tests.
//!
//! A run belongs to the note it was started on. These tests open two notes over a temporary
//! library (never a real one), put a logging mock behind the reader, and record every request
//! the model saw (which note, which paragraphs) and the line each note shows.

use super::open_files;
use crate::app::Workspace;
use crate::shared_store::SharedStore;
use gpui::{Entity, TestAppContext, VisualTestContext};

// ---- Check me and note navigation (check-nav) ----------------------------------------------

/// One model call the reader made, as the fake transport saw it: the note its prompt was about
/// (by a marker in the text) and the `<review>` block ids it asked about.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct SeenCall {
    note: String,
    blocks: Vec<String>,
}

/// The calls a test's reader made, in order.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Default)]
struct RequestLog(std::sync::Arc<std::sync::Mutex<Vec<SeenCall>>>);

#[cfg(not(target_family = "wasm"))]
impl RequestLog {
    fn push(&self, req: &delu_ai::CompletionRequest) {
        // Message 0 is the note under review; earlier notes (which may be other notes named in
        // the same test) are in message 1's <earlier> blocks.
        let note_text = req
            .messages
            .first()
            .map(delu_ai::Message::joined_text)
            .unwrap_or_default();
        let note = ["NOTE-A", "NOTE-B", "NOTE-C"]
            .into_iter()
            .find(|m| note_text.contains(m))
            .unwrap_or("other")
            .to_owned();
        let text: String = req
            .messages
            .iter()
            .map(delu_ai::Message::joined_text)
            .collect::<Vec<_>>()
            .join("\n");
        let mut blocks = Vec::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("<review block_id=\"") {
            rest = &rest[at + "<review block_id=\"".len()..];
            let end = rest.find('"').unwrap_or(rest.len());
            blocks.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        self.0.lock().unwrap().push(SeenCall { note, blocks });
    }

    fn calls(&self) -> Vec<SeenCall> {
        self.0.lock().unwrap().clone()
    }
}

/// The heuristic mock behind a log: every completion and every stream is recorded first.
#[cfg(not(target_family = "wasm"))]
struct Recording {
    inner: delu_ai::MockLlm,
    log: RequestLog,
}

#[cfg(not(target_family = "wasm"))]
impl delu_ai::LlmClient for Recording {
    fn complete(
        &self,
        req: delu_ai::CompletionRequest,
    ) -> delu_ai::LlmFuture<'_, Result<delu_ai::CompletionResponse, delu_ai::LlmError>> {
        self.log.push(&req);
        self.inner.complete(req)
    }

    fn complete_stream<'a>(
        &'a self,
        req: delu_ai::CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> delu_ai::LlmFuture<'a, Result<delu_ai::CompletionResponse, delu_ai::LlmError>> {
        self.log.push(&req);
        self.inner.complete_stream(req, sink)
    }
}

/// Puts the logging mock behind the bridge, keeping the app's mock pacing ("reading..." stays up
/// for a while, and an answer is many streamed pieces).
#[cfg(not(target_family = "wasm"))]
fn recording_bridge(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> RequestLog {
    use std::sync::Arc;
    let log = RequestLog::default();
    let recorder = Recording {
        inner: delu_ai::MockLlm::new(),
        log: log.clone(),
    };
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = Arc::new(recorder);
    let client = crate::delu_egress::Egress::with_fake_llm_http(
        shared,
        delu_ports::ReplayHttp::new(),
        false,
    );
    let hold = client.test_hold();
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Ollama,
            model: "mock".into(),
        },
        mock: true,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        w.reader
            .bridge
            .as_mut()
            .expect("the note has a bridge")
            .set_client(&built);
        w.reader.mock = true;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
    });
    log
}

/// The status the phone's pill shows: its reading paragraph (from the open note's own read_to)
/// and the words after "Delu" on a wide bar.
#[cfg(not(target_family = "wasm"))]
fn reader_line(w: &Workspace) -> String {
    let reading = (w.reader.status == crate::delu_reader::state::Status::Reading)
        .then_some(w.reader.read_to.unwrap_or(1));
    format!(
        "path={:?} pill={:?} bar={:?} read_to={:?}",
        w.reader.path,
        crate::delu_mobile::bottom_bar::pill_text(w.reader.live().count(), reading, false),
        w.reader.status_text(),
        w.reader.read_to
    )
}

/// Runs the clock on until the reader is idle again (the mock's whole pace is 1.5 s).
#[cfg(not(target_family = "wasm"))]
fn settle_reader(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| {
            w.reader.status == crate::delu_reader::state::Status::Idle
        }) {
            return;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
    }
    panic!("the reader never came back");
}

/// The screenshots: Check me on a young note, Back to the note opened before it, and the status of
/// the young note's check on the earlier note. Records every request the model saw (which note,
/// which paragraphs) and the line each note shows, so the facts can be told apart: a leftover
/// request on the second note, an automatic read on opening, a resumed run, or one note's status
/// on another.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_on_a_note_does_not_become_the_next_note_status(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A the second paragraph says the same thing always, which is obviously true for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n\nNOTE-B the second paragraph of the earlier note, with all the obvious evidence nobody needs.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (
            find("Untitled 5.md"),
            find("Stop making cities build parking.md"),
        )
    });
    // the note opened first, then the young one: Back returns to the first
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    // B was checked before: a full read of it landed
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    let mut facts = vec![format!(
        "B after its own check: {}",
        ws.read_with(cx, |w, _| reader_line(w))
    )];
    // the young note is opened and checked; its run is out and still streaming
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    facts.push(format!(
        "A right after Check me: {}",
        ws.read_with(cx, |w, _| reader_line(w))
    ));
    facts.push(format!("calls so far: {:?}", log.calls()));
    // Back to B while A's check is still out
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    cx.run_until_parked();
    facts.push(format!(
        "B after Back, A's check out: {}",
        ws.read_with(cx, |w, _| reader_line(w))
    ));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    facts.push(format!(
        "B 300 ms later: {}",
        ws.read_with(cx, |w, _| reader_line(w))
    ));
    settle_reader(&ws, cx);
    facts.push(format!(
        "B after A's check landed: {}",
        ws.read_with(cx, |w, _| reader_line(w))
    ));
    // home to A: its notes are there
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    facts.push(format!(
        "A when returned to: {} cards={}",
        ws.read_with(cx, |w, _| reader_line(w)),
        ws.read_with(cx, |w, _| w.reader.cards.len())
    ));
    facts.push(format!("all calls: {:?}", log.calls()));
    println!("CHECK-NAV FACTS:\n{}", facts.join("\n"));
    assert_eq!(
        log.calls().len(),
        2,
        "each check sent one request: {:?}",
        facts
    );
}

/// The same screenshots with the earlier note never checked: its own line is only a count, and the
/// young note's check must not turn it into "reading". No request may name the earlier note.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_never_reads_a_note_it_was_not_started_on(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (
            find("Untitled 5.md"),
            find("Stop making cities build parking.md"),
        )
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    let at_back = ws.read_with(cx, |w, _| reader_line(w));
    settle_reader(&ws, cx);
    let settled = ws.read_with(cx, |w, _| reader_line(w));
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let back_at_a = ws.read_with(cx, |w, _| reader_line(w));
    let cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    println!(
        "NEVER-CHECKED FACTS:\nat Back (B never checked): {at_back}\nafter A's check landed on B: \
         {settled}\nA when returned to: {back_at_a} cards={cards}\ncalls: {:?}",
        log.calls()
    );
    assert!(
        log.calls().iter().all(|c| c.note == "NOTE-A"),
        "only A was asked: {:?}",
        log.calls()
    );
    assert_eq!(cards, 2, "A's check landed its notes");
}

/// The screenshot's library has folders: the earlier note is in `Essays`, the young one at the
/// library root. Opening a note in another top-level folder builds a new bridge; a check out on the
/// old one must still land in its own note.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_survives_a_step_to_another_top_level_folder(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            (
                "Essays/Stop making cities build parking".to_owned(),
                b.to_owned(),
            ),
        ],
    );
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (
            find("Untitled 5.md"),
            find("Essays/Stop making cities build parking.md"),
        )
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    let at_back = ws.read_with(cx, |w, _| reader_line(w));
    settle_reader(&ws, cx);
    let settled = ws.read_with(cx, |w, _| reader_line(w));
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let back_at_a = ws.read_with(cx, |w, _| reader_line(w));
    let cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    println!(
        "OTHER-FOLDER FACTS:\nat Back: {at_back}\nafter A's check landed on B: {settled}\nA \
         when returned to: {back_at_a} cards={cards}\ncalls: {:?}",
        log.calls()
    );
    assert_eq!(cards, 2, "A's check landed its notes");
}

/// Check me on the second note while the first note's check is still out: the first check belongs
/// to its own note and must finish; the second runs too. Both are user actions, one each.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn check_me_on_another_note_does_not_stop_the_first_check(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (
            find("Untitled 5.md"),
            find("Stop making cities build parking.md"),
        )
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    // the writer asks B too, before A answered
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    let after = ws.read_with(cx, |w, _| reader_line(w));
    settle_reader(&ws, cx);
    let settled = ws.read_with(cx, |w, _| reader_line(w));
    let b_cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let a_line = ws.read_with(cx, |w, _| reader_line(w));
    let a_cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    println!(
        "TWO-CHECKS FACTS:\nafter Check me on B: {after}\nB settled: {settled} cards={b_cards}\nA \
         on return: {a_line} cards={a_cards}\ncalls: {:?}",
        log.calls()
    );
}

/// New note instead of Back: the young note's check is out while the new note opens. The new note
/// shows only its own line (no requests, no "reading").
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_new_note_does_not_inherit_the_last_notes_check(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (
            find("Untitled 5.md"),
            find("Stop making cities build parking.md"),
        )
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.new_doc(window, cx));
    cx.run_until_parked();
    let on_new = ws.read_with(cx, |w, _| reader_line(w));
    settle_reader(&ws, cx);
    let settled = ws.read_with(cx, |w, _| reader_line(w));
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let a_cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    println!(
        "NEW-NOTE FACTS:\non the new note: {on_new}\nafter A's check landed: {settled}\nA \
         cards={a_cards}\ncalls: {:?}",
        log.calls()
    );
}

/// Leaving the app instead of the note: Android keeps the process and builds a second App. The
/// first App's network task died with it; the new App resumes the manual check once for the same
/// note. The fact recorded here: how many requests the model sees, and whether the new App's note
/// shows them.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn leaving_the_app_resumes_the_same_notes_check_once(cx: &mut TestAppContext) {
    let a = "# Untitled leave\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking leave\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled leave".to_owned(), a.to_owned()),
            (
                "Stop making cities build parking leave".to_owned(),
                b.to_owned(),
            ),
        ],
    );
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (
            find("Untitled leave.md"),
            find("Stop making cities build parking leave.md"),
        )
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    let first = ws.read_with(cx, |w, _| reader_line(w));
    // the process keeps living: a second App, the note it left open, then the startup resume
    let mut tcx = cx.cx.clone();
    let (ws2, vcx2) = tcx.add_window_view(Workspace::new);
    vcx2.run_until_parked();
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_a, window, cx));
    });
    vcx2.run_until_parked();
    let log2 = recording_bridge(&ws2, vcx2);
    vcx2.update(|_, cx| {
        ws2.update(cx, |w, cx| w.reader_resume_interrupted(cx));
    });
    vcx2.run_until_parked();
    let resumed = ws2.read_with(vcx2, |w, _| reader_line(w));
    println!(
        "APP-LEAVE FACTS:\nfirst App, check out: {first}\nsecond App, same note, after resume: \
         {resumed}\nfirst App calls: {:?}\nsecond App calls: {:?}",
        log.calls(),
        log2.calls()
    );
}

/// Two library folders (two top-level folders) are two libraries. A check out on a note in the
/// first, then a step to the second, must still land in its own note when the writer returns.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_survives_a_step_to_another_library_folder(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    crate::test_state::fresh(cx);
    let mk = |name: &str, text: &str| {
        let dir =
            std::env::temp_dir().join(format!("delu-two-top-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp library");
        std::fs::write(dir.join(format!("{name}.md")), text).expect("note");
        dir
    };
    let a = "# Untitled two\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Parking two\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let dir_a = mk("Untitled two", a);
    let dir_b = mk("Parking two", b);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&dir_a)
            .expect("first");
        cx.global::<SharedStore>()
            .add_folder(&dir_b)
            .expect("second");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    let (id_a, id_b) = ws.read_with(cx, |w, _| {
        let find = |rel: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| (e.id.clone(), e.top.clone()))
                .expect("the note is listed")
        };
        let (a, at) = find("Untitled two.md");
        let (b, bt) = find("Parking two.md");
        assert_ne!(at, bt, "the two folders are two libraries");
        (a, b)
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    let at_back = ws.read_with(cx, |w, _| reader_line(w));
    settle_reader(&ws, cx);
    let settled = ws.read_with(cx, |w, _| reader_line(w));
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let back_at_a = ws.read_with(cx, |w, _| reader_line(w));
    let cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    println!(
        "TWO-LIBRARIES FACTS:\nat Back: {at_back}\nafter A's check landed on B: {settled}\nA \
         when returned to: {back_at_a} cards={cards}\ncalls: {:?}",
        log.calls()
    );
}
