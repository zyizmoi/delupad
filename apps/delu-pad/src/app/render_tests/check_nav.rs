//! Check me and note navigation: a run belongs to the note it was started on.
//!
//! These tests open notes over a temporary library (never a real one), put a logging mock behind
//! the reader, and record every request the model saw (which note, which paragraphs) and the line
//! each note shows. The owner's screenshots (s70/s71) were one note's check printed on another.

use super::{draw, open_files, select_words};
use crate::app::Workspace;
use crate::shared_store::SharedStore;
use crate::store::EntryKey;
use gpui::{Entity, TestAppContext, VisualTestContext};

/// One model call the reader made, as the fake transport saw it: the note its prompt was about
/// (by a marker in the text) and the `<review>` block ids it asked about.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SeenCall {
    pub(super) note: String,
    pub(super) blocks: Vec<String>,
    /// Every word sent.
    pub(super) text: String,
}

/// The calls a test's reader made, in order.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Default)]
pub(super) struct RequestLog(std::sync::Arc<std::sync::Mutex<Vec<SeenCall>>>);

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
        let note = ["NOTE-A", "NOTE-B", "NOTE-C", "NOTE-D"]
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
        self.0.lock().unwrap().push(SeenCall { note, blocks, text });
    }

    pub(super) fn calls(&self) -> Vec<SeenCall> {
        self.0.lock().unwrap().clone()
    }

    fn notes(&self) -> Vec<String> {
        self.calls().into_iter().map(|c| c.note).collect()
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

/// Puts the logging mock behind the bridge, keeping the app's mock pacing ("reading" stays up for
/// a while, and an answer is many streamed pieces).
#[cfg(not(target_family = "wasm"))]
fn recording_bridge(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> RequestLog {
    recording_bridge_with(ws, cx, delu_ai::MockLlm::new())
}

/// The logging mock behind the fake HTTP bridge (the automatic-read rig of
/// `render_tests::ai`): decision-gate requests are counted on the returned
/// `ReplayHttp`, read requests in the log.
#[cfg(not(target_family = "wasm"))]
pub(super) fn recording_fake_bridge(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (RequestLog, delu_ports::ReplayHttp) {
    use std::sync::Arc;
    let log = RequestLog::default();
    let recorder = Recording {
        inner: delu_ai::MockLlm::new(),
        log: log.clone(),
    };
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = Arc::new(recorder);
    let http = delu_ports::ReplayHttp::new();
    let client = crate::delu_egress::Egress::with_fake_llm_http(shared, http.clone(), true);
    let hold = client.test_hold();
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        },
        test_double: false,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        w.reader
            .bridge
            .as_mut()
            .expect("the note has a bridge")
            .set_client(&built);
        w.reader.test_double = false;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
        assert!(w.reader.consent_held);
    });
    (log, http)
}

/// [`recording_bridge`] with the model's replies under the test's hand: a canned one that lands
/// nothing, or an error, so a check's end (and where it is said) is predictable.
#[cfg(not(target_family = "wasm"))]
pub(super) fn recording_bridge_with(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    inner: delu_ai::MockLlm,
) -> RequestLog {
    use std::sync::Arc;
    let log = RequestLog::default();
    let recorder = Recording {
        inner,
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
        test_double: true,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        w.reader
            .bridge
            .as_mut()
            .expect("the note has a bridge")
            .set_client(&built);
        w.reader.test_double = true;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
    });
    log
}

/// The status the phone's pill shows (its reading paragraph, from the open note's own `read_to`)
/// and the words after "Delu" on a wide bar: what each note's line says.
#[cfg(not(target_family = "wasm"))]
fn reader_line(w: &Workspace, cx: &gpui::App, window: gpui::EntityId) -> String {
    let reading = w.reader.reading().then_some(w.reader.read_to.unwrap_or(1));
    let word = if reading.is_some() { "reading" } else { "" };
    format!(
        "path={:?} pill={:?} bar={:?} read_to={:?}",
        w.reader.path,
        crate::delu_mobile::bottom_bar::pill_text(
            w.reader.comment_count(),
            word,
            w.reader.detached.len()
        ),
        w.reader.status_text(cx, window),
        w.reader.read_to
    )
}

/// Runs the clock on until every note's run has landed (the mock's whole pace is 1.5 s each).
#[cfg(not(target_family = "wasm"))]
fn settle_reader(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| {
            w.reader.runs.is_empty() && w.reader.replies.is_empty()
        }) {
            return;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
    }
    panic!("the reader never came back");
}

/// The App is gone: its window closes and its Workspace is dropped, as destroying an Android
/// Activity does while the process keeps living.
#[cfg(not(target_family = "wasm"))]
fn app_gone(ws: Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, _| window.remove_window());
    drop(ws);
    cx.run_until_parked();
}

/// The id of the listed note whose file is `rel`.
#[cfg(not(target_family = "wasm"))]
fn note_id(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .map(|e| e.id.clone())
            .expect("the note is listed")
    })
}

/// Check me on a young note, Back to the note opened before it, and home again: the earlier note
/// never shows the young one's run, its own request count never grows, and the young note's notes
/// are there on return.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_belongs_to_its_note_across_a_step_back(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n\nNOTE-B the second paragraph of the earlier note, with all the obvious evidence nobody needs.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    // B was checked before: a read of it landed
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.read_to),
        Some(2),
        "B's own check landed"
    );
    let b_before = ws.read_with(cx, |w, cx| reader_line(w, cx, ws.entity_id()));
    // the young note is opened and checked; its run is out and still streaming
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "A's check is out"
    );
    // Back to B while A's check is still out: B is not reading, and says its own line
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.reader.reading()),
        "another note's check never makes B read: {}",
        ws.read_with(cx, |w, cx| reader_line(w, cx, ws.entity_id()))
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| reader_line(w, cx, ws.entity_id())),
        b_before,
        "B's own line is unchanged while A is read"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |w, _| w.reader.reading()));
    settle_reader(&ws, cx);
    assert_eq!(
        ws.read_with(cx, |w, cx| reader_line(w, cx, ws.entity_id())),
        b_before,
        "A's check landing does not speak on B"
    );
    // home to A: its notes are there
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "A's check has landed");
        assert_eq!(w.reader.live().count(), 2, "A's two margin notes are there");
    });
    assert_eq!(
        log.notes(),
        ["NOTE-B", "NOTE-A"],
        "one request each, none from Back"
    );
}

/// The earlier note was never checked: its line is only a count, and no request may name it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_note_never_checked_never_reads_it(cx: &mut TestAppContext) {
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
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "A's check is out"
    );
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "B never reads for A's check");
        assert_eq!(
            crate::delu_mobile::bottom_bar::pill_text(
                w.reader.live().count(),
                if w.reader.reading() { "reading" } else { "" },
                w.reader.detached.len(),
            ),
            "Delu",
            "B shows its own count, not A's read"
        );
    });
    settle_reader(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.live().count(), 2, "A's check landed its notes")
    });
    assert_eq!(log.notes(), ["NOTE-A"], "only A was asked");
}

/// Check me on the second note while the first note's check is still out: both are the writer's
/// asks, one per note; neither stops the other, and both land in their own notes.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn check_me_on_another_note_runs_beside_the_first(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota and everyone always agrees it must be right.\n\nNOTE-B the second paragraph of the earlier note, with all the obvious evidence nobody needs.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "A's check is out"
    );
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    // the writer asks B too, before A answered
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.reader.reading(), "B's check is out");
        assert_eq!(w.reader.error(), None, "A's check was not stopped");
    });
    settle_reader(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.live().count(), 2, "B's check landed its notes")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.live().count(), 2, "A's check landed its notes")
    });
    assert_eq!(
        log.notes(),
        ["NOTE-A", "NOTE-B"],
        "one request per press, each for its own note"
    );
}

/// New note instead of Back: the young note's check is out while a new note opens. The new note
/// shows only its own line, and no request names it.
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
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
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
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "the new note does not read");
        assert_eq!(
            crate::delu_mobile::bottom_bar::pill_text(
                w.reader.live().count(),
                if w.reader.reading() { "reading" } else { "" },
                w.reader.detached.len(),
            ),
            "Delu",
            "it shows its own empty count"
        );
    });
    settle_reader(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.live().count(), 2, "A's check landed its notes")
    });
    assert_eq!(log.notes(), ["NOTE-A"], "no request for the new note");
}

/// Makes one note the way New note does (an empty page, then a title
/// typed and saved, a body written), reads it with Delu, and adds the person's
/// own margin note on a selection. Returns (path, list entry id, annotation
/// log id); asserts every card it shows belongs to that one log and is not
/// detached.
#[cfg(not(target_family = "wasm"))]
fn make_noted_note(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    title: &str,
    body: &str,
) -> (String, String, String) {
    ws.update_in(cx, |w, window, cx| w.new_doc(window, cx));
    cx.run_until_parked();
    draw(cx, ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        use delu_doc::editor::core::{Pos, Selection};
        let ed = w.editor.clone().expect("the new note is open");
        ed.update(cx, |e, cx| {
            e.set_title(title, cx);
            let mut target = None;
            e.core.doc.for_each_block(|b| {
                if target.is_none() && b.kind.has_text() {
                    target = Some(b.id);
                }
            });
            e.core.sel = Selection::caret(Pos::new(target.expect("a body block"), 0));
            e.core.insert_text(body);
            cx.notify();
        });
    });
    cx.run_until_parked();
    // The title's rename is debounced like any save: run the save now.
    ws.update_in(cx, |w, window, cx| {
        if let Some(ed) = w.editor.clone() {
            window.focus(&ed.read(cx).focus.clone(), cx);
        }
        w.schedule_save(window, cx);
        let _ = w.flush(cx);
    });
    cx.run_until_parked();
    let (rel, id) = ws.read_with(cx, |w, _| {
        let e = w
            .entries
            .iter()
            .find(|e| e.meta.rel.starts_with(title))
            .unwrap_or_else(|| {
                panic!(
                    "{title} is listed: {:?}",
                    w.entries.iter().map(|e| &e.meta.rel).collect::<Vec<_>>()
                )
            });
        (e.meta.rel.clone(), e.id.clone())
    });
    // The reader follows the renamed note by its id.
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    cx.run_until_parked();
    draw(cx, ws, (1360., 900.));
    // Delu reads it.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    settle_reader(ws, cx);
    // The person's own note on a selection.
    select_words(ws, cx, "everyone always loves");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_note_cancel(cx));
    let anns = ws.read_with(cx, |w, _| {
        w.reader.bridge.as_ref().expect("bridge").annotations(&rel)
    });
    assert!(!anns.is_empty(), "{rel} kept its cards: {anns:?}");
    let log_id = anns[0].note_id.as_str().to_owned();
    for a in &anns {
        assert_eq!(
            a.note_id.as_str(),
            log_id,
            "{rel}: a card of {} showing here",
            a.note_id
        );
        assert_ne!(
            a.state,
            delu_annot::State::Detached,
            "{rel}: {:?}",
            a.anchor.exact
        );
    }
    (rel, id, log_id)
}

/// Every note made by New note starts life as `Untitled.md`; a second one must not
/// inherit the first's identity (the live web report: three notes' comments in one
/// log, and the later notes showing the first's cards as Detached). Three notes in a
/// row, each titled, written, checked by Delu and noted by the person: three ids,
/// every card under its own note, nothing detached; and a restart finds the same.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn three_new_notes_in_a_row_get_three_identities(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[(
            "Parking".to_owned(),
            "# Parking\n\nCities copy the same parking quota.\n".to_owned(),
        )],
    );
    recording_bridge(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mut made: Vec<(String, String)> = Vec::new();
    for (i, title) in ["Hand test A", "Hand test B", "Hand test C"]
        .iter()
        .enumerate()
    {
        let body = format!(
            "NOTE-{} everyone always loves a quota, so nobody checks the numbers at all.\n",
            ["A", "B", "C"][i]
        );
        let (rel, _, log_id) = make_noted_note(&ws, cx, title, &body);
        made.push((rel, log_id));
    }
    for (i, (rel, id)) in made.iter().enumerate() {
        for (j, (_, other)) in made.iter().enumerate() {
            if i != j {
                assert_ne!(id, other, "{rel} must not share a log with note {j}");
            }
        }
    }
    ws.read_with(cx, |w, _| {
        assert!(
            w.reader.detached.is_empty(),
            "nothing is detached: {:?}",
            w.reader
                .detached
                .iter()
                .map(|d| d.id.clone())
                .collect::<Vec<_>>()
        );
    });
    // A restart: the same notes find the same logs, once each, nothing detached.
    let dir = cx.update(|_, cx| cx.global::<SharedStore>().top_dirs()[0].clone());
    app_gone(ws, cx);
    cx.cx.update(|cx| {
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&dir)
            .expect("the library opens again");
    });
    let (ws, cx) = cx.cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    for (rel, log_id) in &made {
        let entry = ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| &e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        });
        ws.update_in(cx, |w, window, cx| w.open(&entry, window, cx));
        cx.run_until_parked();
        ws.read_with(cx, |w, _| {
            let bridge = w.reader.bridge.as_ref().expect("bridge");
            assert_eq!(
                bridge.note_id_at(rel).as_deref(),
                Some(log_id.as_str()),
                "{rel} keeps its log across a restart"
            );
            let anns = bridge.annotations(rel);
            assert!(!anns.is_empty(), "{rel} shows its cards after a restart");
            assert!(
                anns.iter().all(|a| a.note_id.as_str() == log_id),
                "{rel}: another note's card after a restart: {anns:?}"
            );
            assert!(
                w.reader.detached.is_empty(),
                "{rel}: nothing is detached after a restart: {:?}",
                w.reader
                    .detached
                    .iter()
                    .map(|d| d.id.clone())
                    .collect::<Vec<_>>()
            );
        });
    }
}

/// A note deleted before the next New note is made: the next note still gets a
/// new identity, and the deleted note's log never shows on it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_new_note_after_a_deleted_one_gets_a_new_identity(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[(
            "Parking".to_owned(),
            "# Parking\n\nCities copy the same parking quota.\n".to_owned(),
        )],
    );
    recording_bridge(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (_, entry_a, log_a) = make_noted_note(
        &ws,
        cx,
        "Hand test A",
        "NOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n",
    );
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&entry_a)], window, cx);
    });
    cx.run_until_parked();
    let (rel_b, _, log_b) = make_noted_note(
        &ws,
        cx,
        "Hand test B",
        "NOTE-B everyone always loves a quota, so nobody checks the numbers at all.\n",
    );
    assert_ne!(log_a, log_b, "the next note gets a new identity");
    ws.read_with(cx, |w, _| {
        let anns = w
            .reader
            .bridge
            .as_ref()
            .expect("bridge")
            .annotations(&rel_b);
        assert!(
            anns.iter().all(|a| a.note_id.as_str() != log_a),
            "{rel_b} shows the deleted note's card: {anns:?}"
        );
        assert!(
            w.reader.detached.is_empty(),
            "nothing is detached: {:?}",
            w.reader
                .detached
                .iter()
                .map(|d| d.id.clone())
                .collect::<Vec<_>>()
        );
    });
}

/// Three notes at most are read at once. A fourth Check me says so plainly and stops nothing.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_fourth_check_is_told_the_reader_is_busy_and_stops_nothing(cx: &mut TestAppContext) {
    let text = |note: &str| {
        format!(
            "# {note}\n\nNOTE-{note} everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-{note} another paragraph that always says the obvious thing for all of us.\n"
        )
    };
    let (ws, cx) = open_files(
        cx,
        &[
            ("One".to_owned(), text("A")),
            ("Two".to_owned(), text("B")),
            ("Three".to_owned(), text("C")),
            ("Four".to_owned(), text("D")),
        ],
    );
    let mut id = |rel: &str| note_id(&ws, cx, rel);
    let (a, b, c, d) = (id("One.md"), id("Two.md"), id("Three.md"), id("Four.md"));
    let log = recording_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&c, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert_eq!(log.calls().len(), 3, "three notes are being read");
    // the fourth: a plain reason, and the three runs are left alone
    ws.update_in(cx, |w, window, cx| w.open(&d, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "D did not start");
        let line = w.reader.error().unwrap_or_default();
        assert!(line.contains("already reading"), "the busy line: {line}");
    });
    assert_eq!(log.calls().len(), 3, "D sent nothing");
    ws.update_in(cx, |w, window, cx| w.open(&a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.reader.reading(), "A's run was not stopped")
    });
    settle_reader(&ws, cx);
    for (id, what) in [(&a, "A"), (&b, "B"), (&c, "C")] {
        ws.update_in(cx, |w, window, cx| w.open(id, window, cx));
        cx.run_until_parked();
        ws.read_with(cx, |w, _| {
            assert_eq!(
                w.reader.live().count(),
                2,
                "{what}'s check landed its notes"
            )
        });
    }
}

/// Pressing Check me again on a note stops that note's run only: the other note's check finishes.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_second_press_stops_only_that_notes_check(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota and everyone always agrees it must be right.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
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
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    // the button again on B: B stops, A is untouched
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    settle_reader(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.error(), Some("stopped"), "B was the one stopped");
        assert_eq!(
            w.reader.live().count(),
            0,
            "B's check landed nothing after Stop"
        )
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.error(), None, "A was never stopped");
        assert_eq!(w.reader.live().count(), 2, "A's check landed its notes")
    });
    assert_eq!(log.notes(), ["NOTE-A", "NOTE-B"], "Stop sends nothing");
}

/// Two library folders are two libraries: a check out on a note in the first still lands in its
/// own note after a step to the second (its bridge is kept until the run lands).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_survives_a_step_to_another_library_folder(cx: &mut TestAppContext) {
    use crate::nav_history::Dir;
    crate::test_state::fresh(cx);
    let mk = |name: &str, text: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-two-top-{name}"));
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
        crate::app::bind_keys(cx);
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
            let e = w
                .entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .expect("the note is listed");
            (e.id.clone(), e.top.clone())
        };
        let (a, at) = find("Untitled two.md");
        let (b, bt) = find("Parking two.md");
        assert_ne!(at, bt, "the two folders are two libraries");
        (a, b)
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "A's check is out"
    );
    ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "B is not reading A's check")
    });
    settle_reader(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.reader.live().count(),
            2,
            "A's check landed in its own library"
        )
    });
    assert_eq!(log.notes(), ["NOTE-A"], "one request, for A");
}

/// Leaving the app with two checks out: the new App resumes each note's check once, on the note
/// that held it, and a third visit sends nothing more.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn leaving_the_app_resumes_each_notes_check_once(cx: &mut TestAppContext) {
    let a = "# Untitled leave\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking leave\n\nNOTE-B cities copy the same parking quota and everyone always agrees it must be right.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let c = "# Blank leave\n\nNOTE-C a third note with nothing to flag and nobody looking.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled leave".to_owned(), a.to_owned()),
            (
                "Stop making cities build parking leave".to_owned(),
                b.to_owned(),
            ),
            ("Blank leave".to_owned(), c.to_owned()),
        ],
    );
    let (id_a, id_b, id_c) = (
        note_id(&ws, cx, "Untitled leave.md"),
        note_id(&ws, cx, "Stop making cities build parking leave.md"),
        note_id(&ws, cx, "Blank leave.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    // The next App is made before the checks are sent: its bridge and the logging mock are in
    // place, then the first App's two checks are left in flight.
    let mut tcx = cx.cx.clone();
    let (ws2, vcx2) = tcx.add_window_view(Workspace::new);
    vcx2.run_until_parked();
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_c, window, cx));
    });
    vcx2.run_until_parked();
    let log2 = recording_bridge(&ws2, vcx2);
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    // the old App is gone (its window closed, its Workspace dropped); a frame on the living
    // window lets the app finish removing the closed one
    app_gone(ws, cx);
    draw(vcx2, &ws2, (1360., 900.));
    // each note that opens in the next App holds a check the dead App left there: one send each
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_a, window, cx));
    });
    for _ in 0..4 {
        vcx2.run_until_parked();
    }
    assert_eq!(log2.notes(), ["NOTE-A"], "A's check resumed once");
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_b, window, cx));
    });
    for _ in 0..4 {
        vcx2.run_until_parked();
    }
    assert_eq!(
        log2.notes(),
        ["NOTE-A", "NOTE-B"],
        "B's check resumed once, on B"
    );
    // the notes are read, and a visit back to A starts nothing new
    settle_reader(&ws2, vcx2);
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_a, window, cx));
    });
    vcx2.run_until_parked();
    vcx2.update(|_, cx| {
        ws2.update(cx, |w, cx| w.reader_resume_interrupted(cx));
    });
    vcx2.run_until_parked();
    assert_eq!(
        log2.notes(),
        ["NOTE-A", "NOTE-B"],
        "each check resumed once at most"
    );
}

/// New note goes into the library picked in the sidebar, not beside a page of another library that
/// is still on screen (a note or a folder page), and still beside the open page when the page is in
/// the library in front.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn new_note_goes_into_the_library_picked_in_the_sidebar(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    let mk = |name: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-picked-{name}"));
        std::fs::create_dir_all(dir.join("Sub")).expect("temp library");
        std::fs::write(dir.join(format!("{name}.md")), "# Here\n\ntext\n").expect("note");
        // its own name: the same path in two libraries reads as one id
        std::fs::write(dir.join("Sub").join(format!("{name}Deep.md")), "# Deep\n").expect("note");
        dir
    };
    let dir_x = mk("First");
    let dir_y = mk("Second");
    cx.update(|cx| {
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&dir_x)
            .expect("first");
        cx.global::<SharedStore>()
            .add_folder(&dir_y)
            .expect("second");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    let tops: Vec<String> = ws.read_with(cx, |w, _| {
        w.store.shown_tops().into_iter().map(|t| t.0).collect()
    });
    // x holds First.md, y is the other library (the listed order is not the order added).
    let x = ws.read_with(cx, |w, _| {
        let first = w.entries.iter().find(|e| e.meta.rel == "First.md");
        first.map(|e| e.top.clone()).expect("First.md is listed")
    });
    let y = tops
        .iter()
        .find(|t| **t != x)
        .cloned()
        .expect("two libraries");
    let new_note_top = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let before = ws.read_with(cx, |w, _| w.current.clone());
        ws.update_in(cx, |w, window, cx| w.new_doc(window, cx));
        cx.run_until_parked();
        cx.simulate_input("a");
        cx.run_until_parked();
        ws.read_with(cx, |w, _| {
            assert_ne!(w.current, before, "a note was made and opened");
            let id = w.current.clone().expect("open");
            w.store.top_of(&id).expect("in a library")
        })
    };
    // an open may wait for the note on screen to be saved
    let open_note = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str| {
        ws.update_in(cx, |w, window, cx| w.open(id, window, cx));
        for _ in 0..3 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(2));
            cx.run_until_parked();
        }
        ws.read_with(cx, |w, _| {
            assert_eq!(w.current.as_deref(), Some(id), "the note is open");
        });
    };
    let first = note_id(&ws, cx, "First.md");
    let deep = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel.ends_with("Deep.md") && e.top == x)
            .map(|e| e.id.clone())
            .expect("the first library's note in a folder")
    });
    // A top-level note and a note in a folder of the first library, then the second picked.
    for open in [&first, &deep] {
        open_note(&ws, cx, open);
        ws.update(cx, |w, cx| w.pick_library(&y, cx));
        cx.run_until_parked();
        assert_eq!(new_note_top(&ws, cx), y, "with {open} on screen");
        // and back beside a page of the library in front
        open_note(&ws, cx, open);
        let (front, page, beside) = ws.read_with(cx, |w, _| {
            (
                w.store.active_top(),
                w.store.top_of(open),
                w.creation_parent(),
            )
        });
        assert_eq!(
            (front.as_deref(), page.as_deref()),
            (Some(&*x), Some(&*x)),
            "opening {open}"
        );
        assert_eq!(
            new_note_top(&ws, cx),
            x,
            "beside the page in the library in front"
        );
        let made = ws.read_with(cx, |w, _| {
            let id = w.current.clone().expect("open");
            w.entries
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.meta.parent.clone())
        });
        // a library's own row is the top level
        let folder_of = |p: Option<String>| p.filter(|p| !p.starts_with("top:"));
        let beside = beside.map(|row| row.id().to_string());
        assert_eq!(folder_of(made), folder_of(beside));
    }
    // A folder page of the second library, opened while the first is in front, brings it forward:
    // the note goes in that folder.
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Sub") && e.top == y)
            .map(|e| e.id.clone())
            .expect("the second library's folder")
    });
    // Its key: the first library has a "Sub" under the same id.
    let folder = EntryKey::new(&y, &folder);
    ws.update(cx, |w, cx| w.pick_library(&x, cx));
    ws.update_in(cx, |w, window, cx| w.open_folder(&folder, window, cx));
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.creation_parent()).as_ref(),
        Some(&folder)
    );
    assert_eq!(new_note_top(&ws, cx), y, "into the folder on screen");
    // The same page with the first library picked afterwards: the note goes there.
    ws.update_in(cx, |w, window, cx| w.open_folder(&folder, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.pick_library(&x, cx));
    cx.run_until_parked();
    assert_eq!(new_note_top(&ws, cx), x);
}

/// Two library folders both hold `Untitled.md` (a note's rel is its name inside its folder).
/// Checking one and then opening the other while it runs must not send a check for the other.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn two_libraries_with_the_same_untitled_note_do_not_resume_each_other(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    let mk = |name: &str, text: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-same-name-{name}"));
        std::fs::write(dir.join(format!("{name}.md")), text).expect("note");
        dir
    };
    let x = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let y = "# Other\n\nNOTE-B cities copy the same parking quota.\n";
    let dir_x = mk("Untitled", x);
    let dir_y = mk("Other", y);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&dir_x)
            .expect("first");
        cx.global::<SharedStore>()
            .add_folder(&dir_y)
            .expect("second");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    let (id_x, id_y) = (
        note_id(&ws, cx, "Untitled.md"),
        note_id(&ws, cx, "Other.md"),
    );
    // the second folder's note takes the same name (as a renamed note keeps its own id)
    ws.update(cx, |w, cx| w.rename_ahead(&id_y, &id_y, "Untitled", cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let row = |id: &str| {
            let e = w.entries.iter().find(|e| e.id == id).expect("the note");
            (e.meta.rel.clone(), e.top.clone())
        };
        let (rel_x, top_x) = row(&id_x);
        let (rel_y, top_y) = row(&id_y);
        assert_eq!(rel_x, "Untitled.md");
        assert_eq!(rel_y, "Untitled.md", "the same name in another folder");
        assert_ne!(top_x, top_y, "two library folders");
        assert_ne!(id_x, id_y, "and two different notes");
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_x, window, cx));
    cx.run_until_parked();
    let _log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.reader.reading()));
    // the other folder's Untitled.md opens while the first is being read
    ws.update_in(cx, |w, window, cx| w.open(&id_y, window, cx));
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.reader.reading()),
        "the other library's note does not read for the first one's check"
    );
    settle_reader(&ws, cx);
}

/// The same note open in two windows: a check running in the first window never starts a second
/// send in the second window.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_second_window_does_not_send_the_first_windows_check(cx: &mut TestAppContext) {
    let a = "# Untitled two windows\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let c = "# Blank two windows\n\nNOTE-C a neutral note with nothing to flag.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled two windows".to_owned(), a.to_owned()),
            ("Blank two windows".to_owned(), c.to_owned()),
        ],
    );
    let (id_a, id_c) = (
        note_id(&ws, cx, "Untitled two windows.md"),
        note_id(&ws, cx, "Blank two windows.md"),
    );
    // a second window, its bridge and logging mock ready before the first window's check
    let mut tcx = cx.cx.clone();
    let (ws2, vcx2) = tcx.add_window_view(Workspace::new);
    vcx2.run_until_parked();
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_c, window, cx));
    });
    vcx2.run_until_parked();
    let log2 = recording_bridge(&ws2, vcx2);
    // the first window reads the note
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.reader.reading()));
    // the second window opens the same note while that check is out
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_a, window, cx));
    });
    for _ in 0..4 {
        vcx2.run_until_parked();
    }
    assert!(
        !ws2.read_with(vcx2, |w, _| w.reader.reading()),
        "the second window does not read a note the first window is reading"
    );
    assert_eq!(log2.notes(), Vec::<String>::new(), "no second send");
    settle_reader(&ws, cx);
}

/// A check on a note that is renamed and whose old name another note takes: opening the other
/// note must not resume the first one's check.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_renamed_notes_old_name_does_not_resume_another_note(cx: &mut TestAppContext) {
    let a = "# Untitled renamed\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Other renamed\n\nNOTE-B cities copy the same parking quota.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled renamed".to_owned(), a.to_owned()),
            ("Other renamed".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled renamed.md"),
        note_id(&ws, cx, "Other renamed.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let _log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.reader.reading()));
    // the checked note takes a new name, and the other note takes the old one
    ws.update(cx, |w, cx| {
        w.rename_ahead(&id_a, &id_a, "Renamed", cx);
        w.rename_ahead(&id_b, &id_b, "Untitled renamed", cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let rel = |id: &str| {
            w.entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.meta.rel.clone())
                .expect("the note is listed")
        };
        assert_eq!(rel(&id_a), "Renamed.md");
        assert_eq!(rel(&id_b), "Untitled renamed.md", "the old name is taken");
    });
    // opening the note that took the old name must not read it for the first note's check
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.reader.reading()),
        "another note under the old name is not read"
    );
    settle_reader(&ws, cx);
}

/// Argue back with its note in one library folder and another folder open before the answer: the
/// reply's bridge is kept while it is out, so the answer lands in its own note's thread.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn argue_back_lands_in_its_own_folder_when_another_is_open(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    let mk = |name: &str, text: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-reply-top-{name}"));
        std::fs::write(dir.join(format!("{name}.md")), text).expect("note");
        dir
    };
    let a = "# Reply home\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Reply away\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the other note.\n";
    let dir_a = mk("Reply home", a);
    let dir_b = mk("Reply away", b);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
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
    let id_a = note_id(&ws, cx, "Reply home.md");
    let id_b = note_id(&ws, cx, "Reply away.md");
    // a card to answer, on the first folder's note
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let _log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    let card = ws.read_with(cx, |w, _| {
        let card = w.reader.cards.first().expect("a card to answer");
        assert!(card.thread.is_empty(), "Delu's note, no reply yet");
        card.id.clone()
    });
    let sent = ws.update(cx, |w, cx| w.reader_reply(&card, "my own words", cx));
    assert!(sent, "the reply started");
    // the other folder opens before the answer lands
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.live().count()),
        0,
        "the reply's words are not on this folder's note"
    );
    settle_reader(&ws, cx);
    // home: the answer is in the thread it belongs to
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let card = w
            .reader
            .cards
            .iter()
            .find(|c| c.id == card)
            .expect("the card is there on return");
        assert_eq!(card.thread.len(), 2, "the author's words and the answer");
        assert!(card.thread[0].mine, "the author's own words first");
        assert!(!card.thread[1].mine, "Delu's answer after them");
        assert_eq!(w.reader.error(), None, "the answer did not fail");
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
    });
}

/// A model whose answers wait for the test: a call is held until its author's words
/// are released, then gives what was planned for them. Lets Stop land between a
/// reply's call and its end, on purpose and in order.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Default)]
struct ReplyGate {
    inner: std::sync::Arc<std::sync::Mutex<GateInner>>,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct GateInner {
    planned: std::collections::HashMap<String, Result<String, delu_ai::LlmError>>,
    waiting: std::collections::HashMap<String, futures::channel::oneshot::Sender<()>>,
}

#[cfg(not(target_family = "wasm"))]
impl ReplyGate {
    /// The answer the call carrying `body` gives once released.
    fn plan(&self, body: &str, result: Result<String, delu_ai::LlmError>) {
        self.inner
            .lock()
            .unwrap()
            .planned
            .insert(body.to_owned(), result);
    }

    /// Lets one held answer through.
    fn release(&self, body: &str) {
        if let Some(tx) = self.inner.lock().unwrap().waiting.remove(body) {
            let _ = tx.send(());
        }
    }

    /// How many answers are held.
    fn waiting(&self) -> usize {
        self.inner.lock().unwrap().waiting.len()
    }
}

#[cfg(not(target_family = "wasm"))]
struct GatedLlm {
    gate: ReplyGate,
}

#[cfg(not(target_family = "wasm"))]
impl delu_ai::LlmClient for GatedLlm {
    fn complete(
        &self,
        req: delu_ai::CompletionRequest,
    ) -> delu_ai::LlmFuture<'_, Result<delu_ai::CompletionResponse, delu_ai::LlmError>> {
        let text: String = req
            .messages
            .iter()
            .map(delu_ai::Message::joined_text)
            .collect::<Vec<_>>()
            .join("\n");
        let gate = self.gate.inner.clone();
        let model = req.model.model.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        let key = {
            let mut g = gate.lock().unwrap();
            let found = g
                .planned
                .keys()
                .find(|k| text.contains(k.as_str()))
                .cloned();
            if let Some(k) = &found {
                g.waiting.insert(k.clone(), tx);
            }
            found
        };
        Box::pin(async move {
            let Some(key) = key else {
                return Ok(delu_ai::CompletionResponse {
                    text: "an answer".into(),
                    usage: delu_ai::Usage::default(),
                    model,
                });
            };
            let _ = rx.await;
            let result = gate
                .lock()
                .unwrap()
                .planned
                .remove(&key)
                .unwrap_or_else(|| Ok("an answer".into()));
            result.map(|text| delu_ai::CompletionResponse {
                text,
                usage: delu_ai::Usage::default(),
                model,
            })
        })
    }
}

/// The gated model behind the bridge, with no hold: each reply waits for the test.
#[cfg(not(target_family = "wasm"))]
fn gated_bridge(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> ReplyGate {
    use std::sync::Arc;
    let gate = ReplyGate::default();
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> =
        Arc::new(GatedLlm { gate: gate.clone() });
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
        test_double: false,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        w.reader
            .bridge
            .as_mut()
            .expect("the note has a bridge")
            .set_client(&built);
        w.reader.test_double = false;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
    });
    gate
}

/// A note read into cards: the setup every reply test shares.
#[cfg(not(target_family = "wasm"))]
fn note_with_cards(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, Vec<String>) {
    let text = "# Reply home\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let (ws, cx) = open_files(cx, &[("Reply home".to_owned(), text.to_owned())]);
    draw(cx, &ws, (1360., 900.));
    let _log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    let cards = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()
    });
    assert!(!cards.is_empty(), "setup: Delu left a card to answer");
    (ws, cx, cards)
}

/// The card `id`'s thread as (the person's lines, Delu's lines).
#[cfg(not(target_family = "wasm"))]
fn thread(w: &Workspace, id: &str) -> (usize, usize) {
    let card = w
        .reader
        .cards
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("the card {id} is there"));
    let mine = card.thread.iter().filter(|l| l.mine).count();
    (mine, card.thread.len() - mine)
}

/// The phone sheet's own Stop, tapped with a reply out: the reply's call is dropped, nothing
/// late lands, and the person's words stay.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_phone_sheets_stop_takes_a_reply_that_is_out(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my first words", Ok("one".into()));
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card.clone()), window, cx)
    });
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my first words", cx));
    });
    for _ in 0..10 {
        draw(cx, &ws, (390., 844.));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    assert_eq!(gate.waiting(), 1, "setup: the reply is out");
    let stop = cx
        .debug_bounds("sheet-sentence-action")
        .expect("the sheet offers Stop");
    cx.simulate_click(stop.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.reader.replies.is_empty(), "the tap stopped the reply");
        assert!(!w.reader.busy(), "not busy");
    });
    gate.release("my first words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &card), (1, 0), "no late answer, the words kept");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Two replies on one card: each has its own Stop, and both are answered.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn two_replies_on_one_card_both_answer(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my first words", Ok("the first answer".into()));
    gate.plan("my second words", Ok("the second answer".into()));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my first words", cx));
        assert!(w.reader_reply(&card, "my second words", cx));
        assert_eq!(
            w.reader
                .replies
                .values()
                .map(|r| r.calls.len())
                .sum::<usize>(),
            2,
            "a second answer does not take the first one's stop"
        );
    });
    cx.run_until_parked();
    assert_eq!(gate.waiting(), 2, "both calls are out");
    gate.release("my first words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &card), (2, 1), "the first answer landed alone");
        assert!(w.reader.busy(), "the second is still on its way");
    });
    gate.release("my second words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &card), (2, 2), "both answered, both words kept");
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
    });
}

/// Two replies on two cards are two answers, each ended by itself.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn replies_on_two_cards_both_answer(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    assert!(cards.len() >= 2, "setup: two cards");
    let (a, b) = (cards[0].clone(), cards[1].clone());
    let gate = gated_bridge(&ws, cx);
    gate.plan("for the first card", Ok("answer one".into()));
    gate.plan("for the second card", Ok("answer two".into()));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&a, "for the first card", cx));
        assert!(w.reader_reply(&b, "for the second card", cx));
    });
    cx.run_until_parked();
    gate.release("for the first card");
    cx.run_until_parked();
    gate.release("for the second card");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &a), (1, 1));
        assert_eq!(thread(w, &b), (1, 1));
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
    });
}

/// Stop on the note takes every reply on its way: the count ends now, no late
/// answer is stored or shown, and the person's own words stay.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn stop_takes_every_reply_on_the_note(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my first words", Ok("one".into()));
    gate.plan("my second words", Ok("two".into()));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my first words", cx));
        assert!(w.reader_reply(&card, "my second words", cx));
    });
    cx.run_until_parked();
    assert_eq!(gate.waiting(), 2);
    ws.update(cx, |w, cx| {
        assert!(w.reader_stop_anything(cx), "Stop takes them all");
        assert!(!w.reader.busy(), "the count ends with Stop");
        assert!(w.reader.replies.is_empty(), "nothing left waiting");
    });
    gate.release("my first words");
    gate.release("my second words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &card), (2, 0), "no late answer, both words kept");
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
        assert!(
            w.reader.stopped_replies.is_empty(),
            "every late answer ended itself"
        );
    });
}

/// A send right after Stop, before the stopped call has ended: its late end leaves the
/// new answer's place alone, and the new answer lands.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_stopped_reply_ending_late_leaves_the_next_one_alone(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my first words", Ok("one".into()));
    gate.plan("my second words", Ok("two".into()));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my first words", cx));
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        assert!(w.reader_stop_anything(cx));
        assert!(w.reader_reply(&card, "my second words", cx));
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.reader.busy(), "the second send is still on its way");
    });
    gate.release("my first words");
    gate.release("my second words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &card), (2, 1), "only the second answer is stored");
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
    });
}

/// The first reply failing ends only itself: the second still lands.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_failed_first_reply_does_not_take_the_second(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan(
        "first words",
        Err(delu_ai::LlmError::InvalidResponse("no answer".into())),
    );
    gate.plan("second words", Ok("the answer".into()));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "first words", cx));
        assert!(w.reader_reply(&card, "second words", cx));
    });
    cx.run_until_parked();
    gate.release("first words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.reader.busy(), "the second is still on its way");
    });
    gate.release("second words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            thread(w, &card),
            (2, 1),
            "one answer landed, both words kept"
        );
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
    });
}

/// Stop in the same tick as the answer: the call is already back, and the
/// answer still is neither stored nor shown.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn stop_in_the_same_tick_as_the_answer_drops_it(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my words", Ok("the late answer".into()));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my words", cx));
    });
    cx.run_until_parked();
    gate.release("my words");
    // No frame runs in between: the call is ready and Stop comes first.
    ws.update(cx, |w, cx| {
        assert!(w.reader_stop_anything(cx));
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(thread(w, &card), (1, 0), "the answer is dropped");
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
        assert!(
            w.reader.stopped_replies.is_empty(),
            "the late answer ended itself"
        );
    });
}

/// A reply whose note is renamed before the answer lands still lands on it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_reply_lands_on_its_note_after_a_rename(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my words", Ok("the answer".into()));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my words", cx));
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        w.rename_ahead(&id, &id, "Renamed while answering", cx)
    });
    cx.run_until_parked();
    gate.release("my words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            thread(w, &card),
            (1, 1),
            "the answer landed after the rename"
        );
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
    });
}

/// A reply whose note is deleted before the answer lands leaves nothing stuck.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_reply_after_a_delete_leaves_nothing_stuck(cx: &mut TestAppContext) {
    let (ws, cx, cards) = note_with_cards(cx);
    let card = cards[0].clone();
    let gate = gated_bridge(&ws, cx);
    gate.plan("my words", Ok("the answer".into()));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update(cx, |w, cx| {
        assert!(w.reader_reply(&card, "my words", cx));
    });
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&id)], window, cx)
    });
    cx.run_until_parked();
    gate.release("my words");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.busy(), "not busy");
        assert!(w.reader.replies.is_empty(), "nothing stuck");
        assert!(
            w.reader.stopped_replies.is_empty(),
            "the answer ended itself"
        );
    });
}
/// A note opened and left and opened again while its check runs does not spend that check's one
/// resume: a second App still finds the marker and sends it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn returning_to_a_running_note_does_not_spend_its_resume(cx: &mut TestAppContext) {
    let a = "# Untitled keep\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking keep\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let c = "# Blank keep\n\nNOTE-C a third note with nothing to flag and nobody looking.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled keep".to_owned(), a.to_owned()),
            (
                "Stop making cities build parking keep".to_owned(),
                b.to_owned(),
            ),
            ("Blank keep".to_owned(), c.to_owned()),
        ],
    );
    let (id_a, id_b, id_c) = (
        note_id(&ws, cx, "Untitled keep.md"),
        note_id(&ws, cx, "Stop making cities build parking keep.md"),
        note_id(&ws, cx, "Blank keep.md"),
    );
    // the next App is made before the check (its bridge and logging mock are in place)
    let mut tcx = cx.cx.clone();
    let (ws2, vcx2) = tcx.add_window_view(Workspace::new);
    vcx2.run_until_parked();
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_c, window, cx));
    });
    vcx2.run_until_parked();
    let log2 = recording_bridge(&ws2, vcx2);
    // the check goes out, then the note is left and opened twice while it still runs
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "A's check is out"
    );
    for id in [&id_b, &id_a, &id_b, &id_a] {
        ws.update_in(cx, |w, window, cx| w.open(id, window, cx));
        cx.run_until_parked();
    }
    assert!(ws.read_with(cx, |w, _| w.reader.reading()), "still running");
    // the old App is gone; its marker was not spent by the visits
    app_gone(ws, cx);
    draw(vcx2, &ws2, (1360., 900.));
    // the next App opens the same note: the one resume is still there
    vcx2.update(|window, cx| {
        ws2.update(cx, |w, cx| w.open(&id_a, window, cx));
    });
    for _ in 0..4 {
        vcx2.run_until_parked();
    }
    assert_eq!(log2.notes(), ["NOTE-A"], "A's check resumed once");
    settle_reader(&ws2, vcx2);
}

/// A send stopped on one note leaves the resume markers of every other note alone.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_blocked_send_spends_only_its_own_marker(cx: &mut TestAppContext) {
    let a = "# Untitled marks\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking marks\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let c = "# Blank marks\n\nNOTE-C a third note with a sentence long enough for the reader.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled marks".to_owned(), a.to_owned()),
            (
                "Stop making cities build parking marks".to_owned(),
                b.to_owned(),
            ),
            ("Blank marks".to_owned(), c.to_owned()),
        ],
    );
    let (id_a, id_b, id_c) = (
        note_id(&ws, cx, "Untitled marks.md"),
        note_id(&ws, cx, "Stop making cities build parking marks.md"),
        note_id(&ws, cx, "Blank marks.md"),
    );
    // two checks out, each with its marker
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let path_a = ws.read_with(cx, |w, _| w.reader.path.clone().expect("A's path"));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    let path_b = ws.read_with(cx, |w, _| w.reader.path.clone().expect("B's path"));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    // a third run, blocked by the consent sheet before it can be sent
    ws.update_in(cx, |w, window, cx| w.open(&id_c, window, cx));
    cx.run_until_parked();
    let path_c = ws.read_with(cx, |w, _| w.reader.path.clone().expect("C's path"));
    let run = ws.update(cx, |w, _| {
        w.reader
            .bridge
            .as_mut()
            .expect("a bridge")
            .check_me(&path_c)
            .expect("a run for C")
    });
    ws.update(cx, |w, cx| {
        w.reader.consent_held = true;
        w.reader_start(run, cx);
    });
    let marks = crate::delu_reader::interrupted_paths_for_test();
    assert!(
        marks.contains(&path_a) && marks.contains(&path_b),
        "the other notes' markers stay: {marks:?}"
    );
    ws.update(cx, |w, _| w.reader.consent_held = false);
    settle_reader(&ws, cx);
}

/// A bridge taken back from parking reads the reader settings current at that moment: a cadence
/// changed while another library folder was open is in force when the note is shown again.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_bridge_taken_back_from_parking_reads_the_current_settings(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    let mk = |name: &str, text: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-parked-top-{name}"));
        std::fs::write(dir.join(format!("{name}.md")), text).expect("note");
        dir
    };
    let a = "# Parked home\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Parked away\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the other note.\n";
    let dir_a = mk("Parked home", a);
    let dir_b = mk("Parked away", b);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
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
    let id_a = note_id(&ws, cx, "Parked home.md");
    let id_b = note_id(&ws, cx, "Parked away.md");
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let _log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.reader.reading()));
    // another library folder opens while the check is out: the first bridge is parked
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    // the cadence changes while that folder is open
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.cadence = crate::delu_settings::Cadence::OnAsk,
            cx,
        )
    });
    // back to the first folder while its check is still out: the parked bridge is taken back
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let mode = w
            .reader
            .bridge
            .as_ref()
            .expect("the first bridge is back")
            .mode();
        assert_eq!(
            mode,
            delu_ai::Mode::Manual,
            "the settings changed while parked"
        );
    });
    settle_reader(&ws, cx);
}

/// Argue back is the author's own words: it starts while that note is being read and while three
/// notes are.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn an_argue_back_send_starts_while_its_note_reads(cx: &mut TestAppContext) {
    let a = "# Untitled replying\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking replying\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let c = "# Blank replying\n\nNOTE-C everyone always loves a sentence long enough for the reader.\n\nNOTE-C another paragraph that always says the obvious thing for all of us.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled replying".to_owned(), a.to_owned()),
            (
                "Stop making cities build parking replying".to_owned(),
                b.to_owned(),
            ),
            ("Blank replying".to_owned(), c.to_owned()),
        ],
    );
    let (id_a, id_b, id_c) = (
        note_id(&ws, cx, "Untitled replying.md"),
        note_id(&ws, cx, "Stop making cities build parking replying.md"),
        note_id(&ws, cx, "Blank replying.md"),
    );
    // a card to answer on C, from an earlier read
    ws.update_in(cx, |w, window, cx| w.open(&id_c, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    let card = ws.read_with(cx, |w, _| {
        w.reader.cards.first().expect("a card").id.clone()
    });
    // three notes read at once, C's own note among them
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_c, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.reader.runs.len()), 3);
    let before = log.calls().len();
    let sent = ws.update(cx, |w, cx| w.reader_reply(&card, "my own words", cx));
    assert!(sent, "the author's words start their own send");
    for _ in 0..4 {
        cx.run_until_parked();
    }
    assert_eq!(
        log.calls().len(),
        before + 1,
        "the reply was sent while three notes read"
    );
    settle_reader(&ws, cx);
}

/// A check whose note is edited before its reply lands: the run is discarded, the other note's
/// file is untouched, and nothing is written to the note's own text.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_that_lands_after_an_edit_writes_nothing_to_another_note(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    let b_path = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_b)).expect("B's file")
    });
    let b_before = std::fs::read(&b_path).expect("B's bytes");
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
    // the writer adds words while the reply is on its way
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                window.focus(&ed.read(cx).focus.clone(), cx);
            }
        })
    });
    cx.simulate_input(" and one more thought");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    settle_reader(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading());
        assert_eq!(w.reader.live().count(), 0, "nothing landed on B");
    });
    assert_eq!(
        std::fs::read(&b_path).expect("B's bytes"),
        b_before,
        "B's note is untouched"
    );
    assert_eq!(log.notes(), ["NOTE-A"], "one request, on A");
}

/// A check whose note is renamed before its reply lands: no crash, no note made again under the
/// old name, and nothing written to another note.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_that_lands_after_a_rename_writes_nothing_to_another_note(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    let a_old = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_a)).expect("A's file")
    });
    let b_path = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_b)).expect("B's file")
    });
    let b_before = std::fs::read(&b_path).expect("B's bytes");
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
    // the title changes: the file is renamed while the reply is on its way
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| e.set_title("Untitled renamed", cx));
        }
    });
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    settle_reader(&ws, cx);
    let a_new = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id_a))
            .expect("A's new file")
    });
    assert_ne!(a_new, a_old, "the note moved to its new name");
    assert!(a_new.exists(), "the renamed note is on disk");
    assert!(!a_old.exists(), "nothing was made again under the old name");
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading());
        assert_eq!(w.reader.live().count(), 0, "nothing landed on B");
    });
    assert_eq!(
        std::fs::read(&b_path).expect("B's bytes"),
        b_before,
        "B's note is untouched"
    );
    assert_eq!(log.notes(), ["NOTE-A"], "one request, on A");
}

/// A check whose note is moved to another folder before its reply lands: no crash, nothing written
/// to another note, and no note made again at the old place.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_that_lands_after_a_move_writes_nothing_to_another_note(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
            (
                "Essays/Stand-in".to_owned(),
                "# Stand-in\n\nA sentence long enough to be a note.\n".to_owned(),
            ),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.meta.rel.ends_with("Essays"))
            .map(|e| e.id.clone())
            .expect("the folder is listed")
    });
    let a_old = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_a)).expect("A's file")
    });
    let b_path = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_b)).expect("B's file")
    });
    let b_before = std::fs::read(&b_path).expect("B's bytes");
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
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&id_a), Some(folder), cx)
    });
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    settle_reader(&ws, cx);
    assert!(!a_old.exists(), "nothing was made again at the old place");
    assert_eq!(
        std::fs::read(&b_path).expect("B's bytes"),
        b_before,
        "B's note is untouched"
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading());
        assert_eq!(w.reader.live().count(), 0, "nothing landed on B");
    });
    assert!(log.notes().iter().all(|n| n == "NOTE-A"));
}

/// A check whose note is deleted before its reply lands: no crash, no note file made again, and
/// nothing written to another note.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_that_lands_after_a_delete_writes_nothing_to_another_note(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n\nNOTE-A another paragraph that always says the obvious thing for all of us.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities copy the same parking quota.\n\nNOTE-B a second paragraph of the earlier note.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    let a_path = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_a)).expect("A's file")
    });
    let b_path = ws.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id_b)).expect("B's file")
    });
    let b_before = std::fs::read(&b_path).expect("B's bytes");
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
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&id_a)], window, cx)
    });
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    settle_reader(&ws, cx);
    assert!(
        !a_path.exists(),
        "the deleted note is gone and was not made again"
    );
    assert_eq!(
        std::fs::read(&b_path).expect("B's bytes"),
        b_before,
        "B's note is untouched"
    );
    assert!(!log.notes().is_empty(), "the check had been sent");
    assert!(
        log.notes().iter().all(|n| n == "NOTE-A"),
        "nothing was sent for another note: {:?}",
        log.notes()
    );
}

/// The phone case: two checks out, the library shown when their replies land. Each check belongs
/// to its own note. An empty result shows no phrase when that note opens, however long the writer
/// was away.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn two_empty_checks_keep_their_own_results_on_the_library(cx: &mut TestAppContext) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let empty = || Ok(r#"{"annotations":[],"nothing_to_flag":true}"#.to_string());
    let log = recording_bridge_with(&ws, cx, delu_ai::MockLlm::with_results([empty(), empty()]));
    // A's check goes out; the library opens over it.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    // B opens and its check goes out; Back leaves B for the library.
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default, "Back left B for the library");
    });
    // Both replies land while the library is on screen, and the library stays up.
    for _ in 0..12 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    }
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.runs.len()),
        0,
        "both checks landed"
    );
    assert_eq!(
        log.notes(),
        vec!["NOTE-A".to_owned(), "NOTE-B".to_owned()],
        "one request per check, each for its own note"
    );
    // B's empty result is B's alone when B opens.
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert_eq!(
            w.reader.live().count(),
            0,
            "B landed no notes: {}",
            reader_line(w, cx, ws.entity_id())
        );
        assert!(
            !w.reader
                .status_text(cx, ws.entity_id())
                .contains("nothing to add")
        );
    });
    // A's result waited too, and is the only one A sees.
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert_eq!(
            w.reader.live().count(),
            0,
            "A landed no notes: {}",
            reader_line(w, cx, ws.entity_id())
        );
        assert!(
            !w.reader
                .status_text(cx, ws.entity_id())
                .contains("nothing to add")
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A check's comments land on its own note even when its reply lands while the library is up:
/// two checks, one request each, and each note has its own cards when it is opened.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn two_checks_landing_on_the_library_keep_their_own_comments(cx: &mut TestAppContext) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default, "Back left B for the library");
    });
    settle_reader(&ws, cx);
    assert_eq!(
        log.notes(),
        vec!["NOTE-A".to_owned(), "NOTE-B".to_owned()],
        "one request per check, each for its own note"
    );
    // Each note has its own comments, and only its own.
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let b_cards: Vec<_> = w.reader.live().map(|c| c.quote.clone()).collect();
        assert!(!b_cards.is_empty(), "B's check landed its cards");
        assert!(
            b_cards.iter().all(|q| q.contains("NOTE-B")),
            "B's cards quote B: {b_cards:?}"
        );
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let a_cards: Vec<_> = w.reader.live().map(|c| c.quote.clone()).collect();
        assert!(!a_cards.is_empty(), "A's check landed its cards");
        assert!(
            a_cards.iter().all(|q| q.contains("NOTE-A")),
            "A's cards quote A: {a_cards:?}"
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A check that fails while the library is up leaves its words on its own note's line, ready when
/// the note is opened again: the failure is not swallowed by the note being away.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_failed_check_on_the_library_tells_its_note_on_return(cx: &mut TestAppContext) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let failed = || {
        Err(delu_ai::LlmError::Network(
            "the model could not be reached".into(),
        ))
    };
    let log = recording_bridge_with(
        &ws,
        cx,
        delu_ai::MockLlm::with_results([failed(), failed()]),
    );
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        w.android_back(window, cx);
    });
    settle_reader(&ws, cx);
    assert_eq!(log.notes().len(), 2, "each check was sent once");
    // The failure waits on its own note.
    for (id, marker) in [(&id_b, "NOTE-B"), (&id_a, "NOTE-A")] {
        ws.update_in(cx, |w, window, cx| w.open(id, window, cx));
        cx.run_until_parked();
        ws.read_with(cx, |w, cx| {
            assert!(
                w.reader.error().is_some(),
                "{marker}'s failure is on {marker}'s line: {}",
                reader_line(w, cx, ws.entity_id())
            );
            assert!(w.reader.troubled(), "{marker} is marked worried");
        });
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// B2 regression: with "Also check on manual saves" on, switching away and back must not
/// lose a failed check's error line (F10's flush hook synced and cleared it on the
/// switch) and must not start another run. The trigger belongs to the explicit save
/// only (H1); the window is marked active so the on-save gate is genuinely open.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_failed_check_keeps_its_error_after_a_note_switch_with_on_save_on(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let (id_a, id_b) = (
        note_id(&ws, cx, "Untitled 5.md"),
        note_id(&ws, cx, "Stop making cities build parking.md"),
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let failed = || {
        Err(delu_ai::LlmError::Network(
            "the model could not be reached".into(),
        ))
    };
    let log = recording_bridge_with(
        &ws,
        cx,
        delu_ai::MockLlm::with_results([failed(), failed()]),
    );
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.on_save_check = true, cx);
        w.reader.window_active = true;
        w.reader_check_me(cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader.error().is_some(),
            "the failure is on A's line: {}",
            reader_line(w, cx, ws.entity_id())
        );
    });
    // away to B and back: the switch flushes A, which must neither clear the line
    // nor (with on-save on) start a fresh run
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    settle_reader(&ws, cx);
    assert_eq!(log.notes().len(), 1, "the switch started no extra run");
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader.error().is_some(),
            "A's failure survived the switch: {}",
            reader_line(w, cx, ws.entity_id())
        );
        assert!(w.reader.troubled(), "A is marked worried");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Back after the reply has landed (going back both before and after it arrives): the comments
/// stay on the note through the library and the return, and the check was sent once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_comment_landing_on_its_note_survives_the_library(cx: &mut TestAppContext) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[("Stop making cities build parking".to_owned(), b.to_owned())],
    );
    draw(cx, &ws, (390., 844.));
    let id_b = note_id(&ws, cx, "Stop making cities build parking.md");
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    let cards = ws.read_with(cx, |w, _| w.reader.live().count());
    assert!(cards > 0, "the check landed its cards while B was open");
    // Back to the library, long past the four seconds, then home to B.
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default);
    });
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    }
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.reader.live().count(), cards, "B's cards are still there");
        assert!(
            w.reader.live().all(|c| c.quote.contains("NOTE-B")),
            "B's cards quote B"
        );
    });
    assert_eq!(log.notes(), vec!["NOTE-B".to_owned()], "one request");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The same after-case for a failure: the words land on the open note, and Back and a return do
/// not swallow them (the failure is told again on its own note).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_failure_landing_on_its_note_survives_the_library(cx: &mut TestAppContext) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[("Stop making cities build parking".to_owned(), b.to_owned())],
    );
    draw(cx, &ws, (390., 844.));
    let id_b = note_id(&ws, cx, "Stop making cities build parking.md");
    let failed = Err(delu_ai::LlmError::Network(
        "the model could not be reached".into(),
    ));
    let log = recording_bridge_with(&ws, cx, delu_ai::MockLlm::with_results([failed]));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle_reader(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert!(w.reader.error().is_some(), "the failure is on B's line");
        assert!(w.reader.troubled(), "B is marked worried");
    });
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default);
    });
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    }
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader.error().is_some(),
            "B's failure is still on B's line: {}",
            reader_line(w, cx, ws.entity_id())
        );
        assert!(w.reader.troubled(), "B is still marked worried");
    });
    assert_eq!(log.notes(), vec!["NOTE-B".to_owned()], "one request");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A failed call whose run the engine discards still says so on its own note. Today the finish path
/// treats `Ok(Discarded)` as success and clears the line; this pins that hole.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_failed_call_that_the_engine_discards_still_says_so(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Stop making cities build parking\n\nNOTE-B cities keep copying the same parking quota and everyone always agrees it must be right.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Stop making cities build parking".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let id_a = note_id(&ws, cx, "Untitled 5.md");
    let id_b = note_id(&ws, cx, "Stop making cities build parking.md");
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let log = recording_bridge(&ws, cx);
    let (key, run) = ws.update(cx, |w, _| {
        let path = w.reader.path.clone().expect("the note has a path");
        let run = w
            .reader
            .bridge
            .as_mut()
            .expect("a bridge")
            .check_me(&path)
            .expect("a run");
        let key = w.reader.note_key().expect("a note key").to_owned();
        (key, run)
    });
    let top = ws.read_with(cx, |w, _| w.store.top_of(&id_a));
    assert_eq!(
        key,
        crate::delu_reader::state::run_key(top.as_deref(), &id_a),
        "the run belongs to the open note"
    );
    ws.update(cx, |w, _| {
        let _ = w.reader.bridge.as_mut().expect("a bridge").finish(
            run.clone(),
            Err(delu_ai::LlmError::Network(
                "the model could not be reached".into(),
            )),
        );
    });
    ws.update(cx, |w, _| w.seed_run_for_test(&key));
    ws.update(cx, |w, cx| {
        w.reader_finish_for_test(
            &key,
            run,
            "mock",
            "check_me",
            0,
            Err(delu_ai::LlmError::Network(
                "the model could not be reached".into(),
            )),
            cx,
        );
    });
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader
                .error()
                .is_some_and(|e| e.contains("couldn't reach")),
            "the failure waits on A: {}",
            reader_line(w, cx, ws.entity_id())
        );
        assert!(w.reader.troubled(), "A still has the worried mark");
    });
    assert!(log.notes().is_empty(), "a discarded call sends nothing");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The drawn automatic-unreadable line at phone width: word, tip and status.
#[cfg(not(target_family = "wasm"))]
fn assert_unreadable_drawn(ws: &Entity<Workspace>, cx: &mut VisualTestContext, where_: &str) {
    draw(cx, ws, (390., 844.));
    let (word, tip, status) = ws.read_with(cx, |w, cx| {
        let bare = w.reader.bar_status(cx, ws.entity_id());
        (
            bare.word.clone(),
            bare.tip.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_eq!(
        word, "couldn't read",
        "{where_}: phone word, status {status:?}"
    );
    assert!(
        tip.contains("couldn't read the answer"),
        "{where_}: the line beside the note: {tip:?}"
    );
    assert!(
        status.contains("couldn't read the answer"),
        "{where_}: drawn status: {status:?}"
    );
}

/// An automatic read whose every card was dropped leaves its plain line
/// drawn beside the note (desktop word and phone word alike), still there
/// on returning to the note, and never as a toast (H1).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn an_automatic_unreadable_read_draws_its_line_here_and_on_return(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Other\n\nNOTE-B something else entirely is written in this second note here now.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Other 6".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let id_a = note_id(&ws, cx, "Untitled 5.md");
    let id_b = note_id(&ws, cx, "Other 6.md");
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let _log = recording_bridge(&ws, cx);
    let (key, run) = ws.update(cx, |w, _cx| {
        let path = w.reader.path.clone().expect("the note has a path");
        let md = format!("{a}\nA short new paragraph about rent in this street.\n");
        let bridge = w.reader.bridge.as_mut().expect("a bridge");
        bridge.apply_settings(delu_ai::ReaderSettings {
            on_save: true,
            cooldown_ms: 0,
            ..delu_ai::ReaderSettings::default()
        });
        bridge.sync_note(&path, &md).expect("syncs");
        let run = bridge
            .saved(
                &path,
                delu_ai::EnvState {
                    focused: true,
                    on_battery: false,
                    low_power: false,
                },
            )
            .expect("saved reads")
            .expect("the new paragraph reads on save");
        let key = w.reader.note_key().expect("a note key").to_owned();
        (key, run)
    });
    assert!(!run.plan().manual, "the saved run is automatic");
    let reply = r#"{"annotations":[{"block_id":"b1","quote":"words that are nowhere in the note at all","kind":"assumption","severity":"minor","confidence":"high","title":"Somewhere else","body":"This is about shoppers.","question_for_author":"What would you tell them?","sources":[]}],"nothing_to_flag":false}"#;
    ws.update(cx, |w, _| w.seed_run_for_test(&key));
    ws.update(cx, |w, cx| {
        w.reader_finish_for_test(
            &key,
            run,
            "mock",
            "critique",
            0,
            Ok(delu_ai::CompletionResponse {
                text: reply.to_owned(),
                usage: delu_ai::Usage::default(),
                model: "mock".into(),
            }),
            cx,
        );
    });
    cx.run_until_parked();
    assert_unreadable_drawn(&ws, cx, "on the note");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        !titles.iter().any(|t| t.contains("couldn't read")),
        "no toast for an automatic read: {titles:?}"
    );
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    assert_unreadable_drawn(&ws, cx, "on return");
    draw(cx, &ws, (1440., 900.));
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(
        status.contains("couldn't read the answer"),
        "desktop width draws the same line: {status:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// An automatic read that found nothing starts its few calm seconds when
/// the note is returned to, if the read landed while it was away (H1).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn nothing_to_ask_shows_for_a_few_seconds_on_return(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let b = "# Other\n\nNOTE-B something else entirely is written in this second note here now.\n";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Untitled 5".to_owned(), a.to_owned()),
            ("Other 6".to_owned(), b.to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    let id_a = note_id(&ws, cx, "Untitled 5.md");
    let id_b = note_id(&ws, cx, "Other 6.md");
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let _log = recording_bridge(&ws, cx);
    let (key, run) = ws.update(cx, |w, _cx| {
        let path = w.reader.path.clone().expect("the note has a path");
        let md = format!("{a}\nA short new paragraph about rent in this street.\n");
        let bridge = w.reader.bridge.as_mut().expect("a bridge");
        bridge.apply_settings(delu_ai::ReaderSettings {
            on_save: true,
            cooldown_ms: 0,
            ..delu_ai::ReaderSettings::default()
        });
        bridge.sync_note(&path, &md).expect("syncs");
        let run = bridge
            .saved(
                &path,
                delu_ai::EnvState {
                    focused: true,
                    on_battery: false,
                    low_power: false,
                },
            )
            .expect("saved reads")
            .expect("the new paragraph reads on save");
        let key = w.reader.note_key().expect("a note key").to_owned();
        (key, run)
    });
    // Leave before the read lands: the finish happens with this note away.
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    cx.run_until_parked();
    ws.update(cx, |w, _| w.seed_run_for_test(&key));
    ws.update(cx, |w, cx| {
        w.reader_finish_for_test(
            &key,
            run,
            "mock",
            "critique",
            0,
            Ok(delu_ai::CompletionResponse {
                text: r#"{"annotations":[],"nothing_to_flag":true}"#.to_owned(),
                usage: delu_ai::Usage::default(),
                model: "mock".into(),
            }),
            cx,
        );
    });
    cx.run_until_parked();
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let (word, status) = ws.read_with(cx, |w, cx| {
        (
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_eq!(word, "nothing new", "phone word on return: {status:?}");
    assert!(
        status.contains("nothing to ask"),
        "nothing-to-ask drawn on return: {status:?}"
    );
    draw(cx, &ws, (1440., 900.));
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(
        status.contains("nothing to ask"),
        "desktop width draws it too: {status:?}"
    );
    // Seen once: opening the note again (second and third returns, via
    // the other note each time) never brings the calm seconds back.
    for attempt in ["second", "third"] {
        ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
        cx.run_until_parked();
        ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        let (word, status) = ws.read_with(cx, |w, cx| {
            (
                w.reader.bar_status(cx, ws.entity_id()).word.clone(),
                w.reader.status_text(cx, ws.entity_id()),
            )
        });
        assert_ne!(
            word, "nothing new",
            "{attempt} return must not replay: {status:?}"
        );
        assert!(
            !status.contains("nothing to ask"),
            "{attempt} return must not replay: {status:?}"
        );
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A Check me press with every kind switched off sends nothing: the engine
/// refuses (cloud and local alike; the cloud refusal is pinned in
/// `delu-reader`'s session tests), and the note's plain line says why,
/// drawn beside the note (H2).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_press_with_every_kind_off_sends_nothing_and_says_so(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), a.to_owned())]);
    draw(cx, &ws, (390., 844.));
    let _log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [false; 5];
            },
            cx,
        );
    });
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(
        _log.notes().is_empty(),
        "nothing sent with every switch off: {:?}",
        _log.notes()
    );
    let (word, tip, status) = ws.read_with(cx, |w, cx| {
        let bare = w.reader.bar_status(cx, ws.entity_id());
        (
            bare.word.clone(),
            bare.tip.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_eq!(word, "nothing switched on", "drawn word: {status:?}");
    assert_eq!(tip, "Everything Delu looks for is switched off.");
    assert!(
        status.contains("Everything Delu looks for is switched off."),
        "drawn status: {status:?}"
    );
    draw(cx, &ws, (1440., 900.));
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(
        status.contains("Everything Delu looks for is switched off."),
        "desktop width draws it too: {status:?}"
    );
    // At 320 the top bar still carries the word (the dock pill shortens
    // to "all off" there, pinned in bottom_bar's unit tests).
    draw(cx, &ws, (320., 650.));
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    assert_eq!(word, "nothing switched on", "320px top-bar word");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Phone, every kind off: a tap on the pill always opens something. With
/// comments it opens the comments sheet with the off sentence and its
/// button at the top; Check me opens the same sentence instead of doing
/// nothing.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_phone_tap_with_every_kind_off_always_opens_something(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), a.to_owned())]);
    draw(cx, &ws, (390., 844.));
    let _log = recording_bridge(&ws, cx);
    // One comment, so the sheet has something to show.
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader_check_me(cx);
    });
    settle_reader(&ws, cx);
    assert!(ws.read_with(cx, |w, _| !w.reader.cards.is_empty()));
    // The last kind off: the word comes at once, with no press.
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.kinds = [false; 5], cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).word),
        "nothing switched on",
        "the off word is the settings' fact, drawn at once"
    );
    // The pill: the comments sheet, the off sentence at its top.
    let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
    cx.simulate_click(pill.center(), gpui::Modifiers::none());
    // The sheet arrives with an animation: let it land before reading it.
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.selected.is_some()),
        "the comments sheet opened"
    );
    assert!(
        cx.debug_bounds("sheet-sentence-action").is_some(),
        "the off sentence and its button are at the sheet's top"
    );
    // Closed again, Check me: the sentence opens instead of nothing.
    ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
    draw(cx, &ws, (390., 844.));
    let check = cx.debug_bounds("bb-check").expect("the check button");
    cx.simulate_click(check.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.selected.is_some()),
        "Check me opened the off sentence, not silence"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Phone, every kind off and no comments: the pill's tap opens the comments
/// sheet with the off sentence and its button drawn, never a dead tap.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_phone_tap_with_no_comments_opens_the_off_sentence(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), a.to_owned())]);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.kinds = [false; 5], cx);
    });
    draw(cx, &ws, (390., 844.));
    let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
    cx.simulate_click(pill.center(), gpui::Modifiers::none());
    // The sheet arrives with an animation: let it land before reading it.
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("touch-sheet").is_some(),
        "the comments sheet opened with no comments"
    );
    assert!(
        cx.debug_bounds("sheet-sentence").is_some(),
        "the off sentence is drawn at its top"
    );
    assert!(
        cx.debug_bounds("sheet-sentence-action").is_some(),
        "with its way to Settings"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Double message (batch B): stopping a check by hand says "stopped"
/// once — on the note's line, in the bar. A stream that then lands as
/// an error (the cancel raced it) must not add a failure toast.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_check_stopped_by_hand_says_stopped_once(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), a.to_owned())]);
    draw(cx, &ws, (390., 844.));
    let id_a = note_id(&ws, cx, "Untitled 5.md");
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    cx.run_until_parked();
    let (key, run) = ws.update(cx, |w, _| {
        let path = w.reader.path.clone().expect("the note has a path");
        let run = w
            .reader
            .bridge
            .as_mut()
            .expect("a bridge")
            .check_me(&path)
            .expect("a run");
        let key = w.reader.note_key().expect("a note key").to_owned();
        (key, run)
    });
    ws.update(cx, |w, _| w.seed_run_for_test(&key));
    // The author pressed stop (reader_stop_run's flag), then the stream
    // landed as an error anyway.
    ws.update(cx, |w, _| {
        if let Some(r) = w.reader.runs.get_mut(&key) {
            r.stopped_by_author = true;
        }
    });
    ws.update(cx, |w, cx| {
        w.reader_finish_for_test(
            &key,
            run,
            "mock",
            "check_me",
            0,
            Err(delu_ai::LlmError::Network("cancelled".into())),
            cx,
        );
    });
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.error().map(str::to_owned)),
        Some("stopped".to_owned()),
        "the line says stopped, once"
    );
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.is_empty(),
        "no toast on top of the bar's stopped: {titles:?}"
    );
}

/// A manual network failure offers one Try again action, and nothing calls the model until a
/// person clicks it. Today there is no toast, so the click finds no action.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_manual_network_failure_offers_try_again(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), a.to_owned())]);
    draw(cx, &ws, (390., 844.));
    let log = recording_bridge(&ws, cx);
    let (key, run) = ws.update(cx, |w, _| {
        let path = w.reader.path.clone().expect("the note has a path");
        let run = w
            .reader
            .bridge
            .as_mut()
            .expect("a bridge")
            .check_me(&path)
            .expect("a run");
        let key = w.reader.note_key().expect("a note key").to_owned();
        (key, run)
    });
    ws.update(cx, |w, _| {
        let _ = w.reader.bridge.as_mut().expect("a bridge").finish(
            run.clone(),
            Err(delu_ai::LlmError::Network(
                "the model could not be reached".into(),
            )),
        );
    });
    ws.update(cx, |w, _| w.seed_run_for_test(&key));
    ws.update(cx, |w, cx| {
        w.reader_finish_for_test(
            &key,
            run,
            "mock",
            "check_me",
            0,
            Err(delu_ai::LlmError::Network(
                "the model could not be reached".into(),
            )),
            cx,
        );
    });
    cx.run_until_parked();
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t.contains("couldn't reach")),
        "the failure is also a toast: {titles:?}"
    );
    assert!(log.notes().is_empty(), "no automatic retry");
    let clicked = ws.update_in(cx, |_, window, cx| {
        crate::design::toast::click_action(window, cx, "Try again")
    });
    assert!(clicked, "the toast offers Try again");
    cx.run_until_parked();
    settle_reader(&ws, cx);
    assert_eq!(log.notes().len(), 1, "one more call, only on the click");
}

/// A streamed Check me logs when its first card landed, alongside the usage the provider sent.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_manual_read_logs_its_first_card(cx: &mut TestAppContext) {
    let a = "# Untitled\n\nNOTE-A everyone always loves a quota, so nobody checks the numbers at all.\n";
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), a.to_owned())]);
    draw(cx, &ws, (390., 844.));
    let log = recording_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    // The executor's test clock drives both durations through settle_reader: no real-clock read.
    settle_reader(&ws, cx);
    assert_eq!(log.notes().len(), 1, "one call was sent");
    let call = cx
        .update(|_, _cx| crate::delu_reader::decide::last_call_for_test())
        .expect("the call was logged");
    assert_eq!(call.task, "check_me");
    assert!(
        call.first_card_ms.is_some_and(|ms| ms <= call.ms),
        "the first card was timed within the read: {:?} of {} ms",
        call.first_card_ms,
        call.ms
    );
    assert!(call.ms > 0, "the test clock advanced the read");
}
