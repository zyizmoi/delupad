//! Find similar notes off means off, at once: what shows, what the rows say and what leaves
//! the app, for every combination of the switches. Everything sent goes into a stand-in wire.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use delu_ai::{CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, Usage};
use delu_graph::{EdgeType, Status};
use futures::channel::oneshot;
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};

use super::ai_page::{Device, connect};
use super::similar_load::Model;
use super::{draw, open_files};
use crate::app::Workspace;
use crate::delu_ai_rows::agree_on;
use crate::delu_graph::checks::tests::RelationMock;
use crate::delu_graph::ui::Mode;
use crate::delu_reader::runtime::Sensed;
use crate::delu_sync::prefs::set_meaning_for_test;
use crate::settings::Page;

const SIZE: (f32, f32) = (1440., 2400.);

const SIMILAR: &str = "Finds notes on the same subject, on this device without AI.";
const SIMILAR_NAMING_THE_OPTION: &str = "Finds notes on the same subject, on this device \
     without AI. To see whether they agree, use the option below.";
const AGREE: &str = "Delu compares similar notes and says whether they agree. Uses your AI.";
const AGREE_NO_AI: &str = "Delu compares similar notes and says whether they agree. Needs an AI.";
const READING_ONLY: &str =
    "Delu checks the paragraph you write. Comparing notes is switched off in More.";
const FIRST: &str = "Turn on Find similar notes first.";

const QUOTA: &str = "Cities copy the same parking quota from each other and nobody checks it.";
const QUESTION: &str = "Who pays for the kerb when the whole street is already full?";

/// The one way the Graph's comparisons leave: what was sent, and a reply that can be held.
#[derive(Default)]
struct Wire {
    sent: Mutex<Vec<String>>,
    /// Answer with a relation for every pair; off, answer that there is none.
    finds: AtomicBool,
    /// Every call comes back as a failure.
    fails: AtomicBool,
    hold: Mutex<Option<oneshot::Receiver<()>>>,
}

impl Wire {
    fn calls(&self) -> usize {
        self.sent.lock().expect("sent").len()
    }

    fn sent_since(&self, from: usize) -> String {
        self.sent.lock().expect("sent")[from..].concat()
    }

    fn hold_next(&self) -> oneshot::Sender<()> {
        let (release, hold) = oneshot::channel();
        *self.hold.lock().expect("hold") = Some(hold);
        release
    }
}

impl LlmClient for Wire {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let text = req
            .messages
            .iter()
            .flat_map(|m| &m.content)
            .map(|p| p.text.as_str())
            .collect::<String>();
        self.sent.lock().expect("sent").push(text);
        let hold = self.hold.lock().expect("hold").take();
        let finds = self.finds.load(Ordering::Relaxed);
        let fails = self.fails.load(Ordering::Relaxed);
        Box::pin(async move {
            if let Some(hold) = hold {
                let _ = hold.await;
            }
            if fails {
                return Err(LlmError::InvalidResponse("the stand-in is down".to_owned()));
            }
            if finds {
                return RelationMock.complete(req).await;
            }
            Ok(CompletionResponse {
                text: r#"{"pairs":[]}"#.to_owned(),
                usage: Usage::default(),
                model: req.model.model.clone(),
            })
        })
    }
}

fn settle(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    for _ in 0..4 {
        cx.run_until_parked();
        draw(cx, ws, SIZE);
    }
}

/// Gives the Graph the wire as its provider; `held` is the permission not yet given.
fn plug(cx: &mut VisualTestContext, ws: &Entity<Workspace>, wire: &Arc<Wire>, held: bool) {
    let shared: Arc<dyn LlmClient + Send + Sync> = wire.clone();
    let client = crate::delu_egress::Egress::with_fake_llm_http(
        shared,
        delu_ports::ReplayHttp::new(),
        false,
    );
    let handle = crate::delu_graph::LlmHandle {
        key_hold: crate::key_state::KeyHold::default(),
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "mock".into(),
        },
        test_double: true,
        refusal: None,
        disclosure_held: held,
    };
    ws.update(cx, |w, cx| {
        w.graph_push_llm(handle, cx);
        w.graph.update(cx, |g, cx| {
            g.set_env(
                Sensed {
                    focused: true,
                    on_battery: Some(false),
                    low_power: Some(false),
                },
                cx,
            );
        });
    });
}

fn unplug(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        let spend = w.reader.spend.clone();
        w.graph.update(cx, |g, cx| g.set_llm(None, spend, true, cx));
    });
}

/// Writes a note and tells the graph, as the watcher does.
fn write(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &str, body: &str) {
    let root = ws.read_with(cx, |w, cx| {
        w.graph.read(cx).library().expect("a library").to_path_buf()
    });
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
    std::fs::write(
        path,
        format!("# {}\n\n{body}\n", name.trim_end_matches(".md")),
    )
    .expect("note");
    ws.update(cx, |w, cx| {
        w.graph_changed(vec![name.to_owned()], Vec::new(), false, cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    settle(cx, ws);
}

/// What the panel, the Graph and the counts read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    similar: bool,
    question: bool,
    found: bool,
    linked: bool,
}

const NOTHING_OF_DELUS: Shown = Shown {
    similar: false,
    question: false,
    found: false,
    linked: true,
};

const EVERYTHING: Shown = Shown {
    similar: true,
    question: true,
    found: true,
    linked: true,
};

fn shown(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> Shown {
    ws.read_with(cx, |w, cx| {
        let graph = w.graph.read(cx);
        let data = graph.data().expect("a graph");
        let listed: Vec<EdgeType> = data
            .note_nodes()
            .flat_map(|(_, n)| graph.connections(n.key.as_str()))
            .map(|(ty, _)| ty)
            .collect();
        // The Graph view draws the edges themselves, idea-level ones too.
        let drawn = |ty| {
            data.edges()
                .iter()
                .any(|e| e.ty == ty && e.status == Status::Live)
        };
        let similar = listed.contains(&EdgeType::SimilarTo);
        let question = listed.contains(&EdgeType::SameQuestion);
        assert_eq!(similar, drawn(EdgeType::SimilarTo), "panel and Graph agree");
        assert_eq!(question, drawn(EdgeType::SameQuestion));
        Shown {
            similar,
            question,
            found: !graph.found_edges(None).is_empty(),
            linked: listed.contains(&EdgeType::LinksTo),
        }
    })
}

/// A library with two notes saying one thing, two asking one question and one link, and a
/// find Delu has already made about the first two. `folder` is where the second note is.
fn seeded<'a>(
    cx: &'a mut TestAppContext,
    folder: &str,
    wire: &Arc<Wire>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let note = |name: &str, body: &str| (name.to_owned(), format!("# {name}\n\n{body}\n"));
    let (ws, cx) = open_files(
        cx,
        &[
            note("Parking", QUOTA),
            (
                format!("{folder}Newsletter"),
                format!("# Newsletter\n\n{QUOTA}\n"),
            ),
            note("Kerb", QUESTION),
            note("Curb", QUESTION),
            note("Index", "See [[Parking]] for the start."),
        ],
    );
    connect(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.ignore_folders.clear(), cx);
        w.gx_open(Mode::Graph, cx);
    });
    settle(cx, &ws);
    wire.finds.store(true, Ordering::Relaxed);
    plug(cx, &ws, wire, false);
    check_the_library(cx, &ws);
    wire.finds.store(false, Ordering::Relaxed);
    assert_eq!(shown(cx, &ws), EVERYTHING, "the start");
    (ws, cx)
}

fn check_the_library(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    let me = ws.entity_id();
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.reset_gate_for_test();
            g.start_library_pass(me, cx);
        });
    });
    settle(cx, ws);
}

/// The press on Find similar notes. The saved file is one for every test thread, so the
/// thread's own answer moves with it.
fn press_row(cx: &mut VisualTestContext, ws: &Entity<Workspace>, on: bool) {
    set_meaning_for_test(Some(on));
    ws.update(cx, |w, cx| {
        w.set_similar_row(on, cx);
        // A press looks for the files on disk and fetches what is missing; here they are
        // the stand-in's, read when something asks, as files already kept are.
        w.sync.embed_armed = false;
    });
}

/// Everything on again, and similar notes asked for as opening the Graph does.
fn all_on(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.graph.similar = true;
                p.graph.same_question = true;
                p.graph.set_ai_relations(true);
                p.graph.ignore_folders.clear();
            },
            cx,
        );
    });
    press_row(cx, ws, true);
    settle(cx, ws);
    ws.update(cx, |w, cx| w.similar_need(true, cx));
    settle(cx, ws);
}

fn on_screen(cx: &mut VisualTestContext, what: &'static str) -> bool {
    cx.debug_bounds(what).is_some()
}

/// The combinations the screens are checked on: a pairwise set (an orthogonal array of eight
/// rows, so every two switches meet in all four ways), everything on, and each switch off alone
/// from everything on. All 64 are checked without a window in
/// `delu_ai_rows::tests::the_six_switches_agree_in_every_combination`.
fn combinations() -> Vec<u32> {
    let mut all: Vec<u32> = (0..8u32)
        .map(|i| {
            [1u32, 2, 4, 3, 5, 6]
                .iter()
                .enumerate()
                .fold(0, |n, (bit, mask)| {
                    n | (((i & mask).count_ones() & 1) << bit)
                })
        })
        .collect();
    all.push(63);
    all.extend((0..6).map(|bit| 63 ^ (1 << bit)));
    all.sort_unstable();
    all.dedup();
    all
}

/// Every combination of [`combinations`], off and on again in one session: what shows at once,
/// what is sent and what the rows say.
#[gpui::test]
fn every_combination_shows_sends_and_says_the_same(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    // A pair with nothing known about it yet: what a comparison would send.
    write(
        cx,
        &ws,
        "Buses.md",
        "Night buses stop too early for the people who clean offices.",
    );
    write(
        cx,
        &ws,
        "Trains.md",
        "Night buses stop too early for the people who clean offices.",
    );
    for n in combinations() {
        let bit = |i: u32| n & (1 << i) != 0;
        let [row, topic, question, compare, ai, permission] =
            [bit(0), bit(1), bit(2), bit(3), bit(4), bit(5)];
        let case = format!(
            "row {row}, topic {topic}, question {question}, compare {compare}, AI {ai}, \
             permission {permission}"
        );
        unplug(cx, &ws);
        let before = wire.calls();
        ws.update(cx, |w, cx| {
            w.show_view(crate::app::View::Doc, cx);
        });
        connect(&ws, cx);
        unplug(cx, &ws);
        all_on(cx, &ws);
        assert_eq!(shown(cx, &ws), EVERYTHING, "back without a restart: {case}");
        assert_eq!(wire.calls(), before, "and without a call: {case}");
        if !ai {
            ws.update(cx, |w, cx| {
                w.set_pref(
                    |p| p.reader = crate::delu_settings::ReaderPrefs::default(),
                    cx,
                );
            });
        }

        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.graph.set_ai_relations(compare);
                    p.graph.similar = topic;
                    p.graph.same_question = question;
                },
                cx,
            );
        });
        if !row {
            press_row(cx, &ws, false);
        }
        let expected = Shown {
            similar: row && topic,
            question: row && question,
            found: row && (topic || question),
            linked: true,
        };
        assert_eq!(shown(cx, &ws), expected, "at once: {case}");
        settle(cx, &ws);
        assert_eq!(shown(cx, &ws), expected, "after the build: {case}");

        if ai {
            plug(cx, &ws, &wire, !permission);
        }
        let from = wire.calls();
        // Both reworded alike, so they stay a similar pair nothing is known about.
        let body =
            format!("Night buses stop too early for the people who clean offices, take {n}.");
        write(cx, &ws, "Buses.md", &body);
        write(cx, &ws, "Trains.md", &body);
        check_the_library(cx, &ws);
        let sends = row && topic && compare && ai && permission;
        assert_eq!(wire.calls() > from, sends, "sent: {case}");
        if !(row && topic) {
            assert!(!wire.sent_since(from).contains("Night buses"), "{case}");
        }

        unplug(cx, &ws);
        ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
        settle(cx, &ws);
        let similar_on = ws.read_with(cx, |w, _| w.similar_facts().row().on());
        assert_eq!(similar_on, row && (topic || question), "the switch: {case}");
        // The tail names the option below while that option is not on.
        let agreeing = ai && similar_on && agree_on(&crate::settings::prefs());
        let says = if agreeing {
            SIMILAR
        } else {
            SIMILAR_NAMING_THE_OPTION
        };
        assert!(on_screen(cx, says), "similar row: {case}");
        let says = match (ai, similar_on, compare) {
            (false, ..) => AGREE_NO_AI,
            (true, false, _) => FIRST,
            (true, true, true) => AGREE,
            (true, true, false) => READING_ONLY,
        };
        assert!(on_screen(cx, says), "agree row says {says:?}: {case}");
        ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
    }
}

/// A note in a skipped folder is not compared and has no similar line, for it or from it.
/// Taken off the list, the same pair is both.
#[gpui::test]
fn a_skipped_folder_is_neither_compared_nor_listed(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    const BUSES: &str = "Night buses stop too early for the people who clean offices.";
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.ignore_folders = vec!["Journal".to_owned()], cx);
    });
    write(cx, &ws, "Journal/Buses.md", BUSES);
    write(cx, &ws, "Trains.md", BUSES);
    let similar_to_trains = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.graph
                .read(cx)
                .connections("Trains.md")
                .iter()
                .any(|(ty, _)| *ty == EdgeType::SimilarTo)
        })
    };
    let before = wire.calls();
    check_the_library(cx, &ws);
    assert!(!wire.sent_since(before).contains(BUSES), "never compared");
    assert!(!similar_to_trains(cx), "no similar line");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.ignore_folders.clear(), cx);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    settle(cx, &ws);
    check_the_library(cx, &ws);
    assert!(
        similar_to_trains(cx),
        "the control: listed once not skipped"
    );
    assert!(wire.sent_since(before).contains(BUSES), "and compared");
}

/// Off, a restart, and on again: the find stays stored, hidden while off, and comes back
/// with no call. The same for a find that another device's sync puts in the library's log.
#[gpui::test]
fn off_holds_over_a_restart_and_on_brings_the_finds_back(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    unplug(cx, &ws);
    press_row(cx, &ws, false);
    settle(cx, &ws);
    let restart = |cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| {
            crate::delu_sync::similar_model::release(cx);
            w.similar_drop_closed(cx);
            w.sync.embed_armed = false;
            w.graph_sub = None;
            w.graph = cx.new(|_| crate::delu_graph::GraphModel::new());
        });
        cx.run_until_parked();
        ws.update(cx, |w, cx| w.graph_open(cx));
        settle(cx, &ws);
    };
    let from = wire.calls();
    restart(cx);
    plug(cx, &ws, &wire, false);
    check_the_library(cx, &ws);
    assert_eq!(
        shown(cx, &ws),
        NOTHING_OF_DELUS,
        "read from the log, still off"
    );
    assert_eq!(wire.calls(), from);
    unplug(cx, &ws);
    press_row(cx, &ws, true);
    assert!(
        !shown(cx, &ws).found,
        "with the build that follows, not before"
    );
    settle(cx, &ws);
    assert!(shown(cx, &ws).found);
    restart(cx);
    ws.update(cx, |w, cx| w.similar_need(true, cx));
    settle(cx, &ws);
    assert_eq!(shown(cx, &ws), EVERYTHING);
    assert_eq!(wire.calls(), from);
}

/// The hour's limit counts pairs, and a restart does not open a fresh hour: what was sent is
/// read back from the ledger, a failed call too.
#[gpui::test]
fn the_hourly_limit_counts_pairs_and_holds_over_a_restart(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    const BUSES: &str = "Night buses stop too early for the people who clean offices.";
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    let status = |cx: &mut VisualTestContext| ws.read_with(cx, |w, cx| w.graph.read(cx).status());
    // Three notes saying one thing, compared in one call: it counts its pairs.
    unplug(cx, &ws);
    for name in ["Rent.md", "Lease.md", "Deposit.md"] {
        write(
            cx,
            &ws,
            name,
            "Rents rise faster than pay in every town with a station.",
        );
    }
    let (calls, before) = (wire.calls(), status(cx).pairs_used);
    plug(cx, &ws, &wire, false);
    settle(cx, &ws);
    assert_eq!(wire.calls(), calls + 1, "one call");
    let answered = status(cx).pairs_used;
    assert!(
        answered > before + 1,
        "pairs, not calls: {before} to {answered}"
    );

    wire.fails.store(true, Ordering::Relaxed);
    let calls = wire.calls();
    write(cx, &ws, "Buses.md", BUSES);
    write(cx, &ws, "Trains.md", BUSES);
    assert!(wire.calls() > calls, "a call went out and failed");
    let sent = status(cx).pairs_used;
    assert!(
        sent > answered,
        "a failed call counts: {answered} to {sent}"
    );
    wire.fails.store(false, Ordering::Relaxed);

    // A restart, with the limit at what has been sent.
    ws.update(cx, |w, cx| {
        let cap = u8::try_from(sent).expect("few");
        w.set_pref(
            |p| {
                p.graph.checks_per_hour = cap;
                // What a yes on the sheet records; `connect` skips the sheet.
                p.graph.set_ai_relations(true);
            },
            cx,
        );
        crate::delu_sync::similar_model::release(cx);
        w.similar_drop_closed(cx);
        w.sync.embed_armed = false;
        w.graph_sub = None;
        w.graph = cx.new(|_| crate::delu_graph::GraphModel::new());
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.graph_open(cx));
    settle(cx, &ws);
    // A start hands the model the saved settings; the stand-in model takes them here.
    ws.update(cx, |w, cx| {
        let saved = crate::settings::prefs().graph.clone();
        w.graph.update(cx, |g, cx| g.set_prefs(saved, cx));
    });
    plug(cx, &ws, &wire, false);
    ws.update(cx, |w, cx| w.similar_need(true, cx));
    settle(cx, &ws);
    // What Delu starts by itself waits for the next hour.
    let calls = wire.calls();
    write(
        cx,
        &ws,
        "Ferries.md",
        "Ferries stop before the late shift ends.",
    );
    write(
        cx,
        &ws,
        "Piers.md",
        "Ferries stop before the late shift ends.",
    );
    assert_eq!(
        status(cx).pairs_used,
        sent,
        "read back, the failed call too"
    );
    assert_eq!(wire.calls(), calls, "the hour is used up");
    assert_eq!(status(cx).held, "more comparisons later");
    // The person's own press is not held by the hour, and takes nothing from it.
    let me = ws.entity_id();
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.start_library_pass(me, cx));
    });
    settle(cx, &ws);
    assert!(wire.calls() > calls, "the press sends");
    assert!(wire.sent_since(calls).contains("late shift"));
    assert_eq!(status(cx).pairs_used, sent, "not counted in the hour");
    ws.read_with(cx, |w, cx| {
        let g = w.graph.read(cx);
        assert!(!g.library_pass_running(), "done");
        assert_eq!(g.library_estimate().0, 0, "nothing left");
    });
}

/// Comparing Delu starts by itself runs inside When: every 5 minutes waits for the sweep,
/// only when I ask sends nothing, and the person's own press sends either way.
#[gpui::test]
fn comparing_runs_inside_when(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    use crate::delu_settings::Cadence;
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    let when = |cx: &mut VisualTestContext, c: Cadence| {
        ws.update(cx, |w, cx| {
            w.set_pref(|p| p.reader.cadence = c, cx);
            w.graph.update(cx, |g, _| g.reset_gate_for_test());
        });
    };
    let sweep = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(300));
        settle(cx, &ws);
    };

    unplug(cx, &ws);
    when(cx, Cadence::FiveMinutes);
    plug(cx, &ws, &wire, false);
    settle(cx, &ws);
    let from = wire.calls();
    let body = "Ferry timetables ignore the night shift.";
    write(cx, &ws, "Ferry.md", body);
    write(cx, &ws, "Pier.md", body);
    assert_eq!(wire.calls(), from, "waits for the sweep");
    sweep(cx);
    assert!(wire.calls() > from, "the sweep compares what changed");

    when(cx, Cadence::OnAsk);
    let from = wire.calls();
    let body = "Bakeries deserve cheaper morning electricity.";
    write(cx, &ws, "Bread.md", body);
    write(cx, &ws, "Ovens.md", body);
    sweep(cx);
    sweep(cx);
    assert_eq!(wire.calls(), from, "only when I ask: nothing by itself");
    assert!(!ws.read_with(cx, |w, cx| w.graph.read(cx).status().pending_recheck));
    let me = ws.entity_id();
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.start_library_pass(me, cx));
    });
    settle(cx, &ws);
    assert!(wire.sent_since(from).contains("morning electricity"));
    when(cx, Cadence::Paragraph);
}

/// Stop ends a check of the whole library: what was already sent is answered, nothing more
/// leaves, and only today's dollar limit would have held it before.
#[gpui::test]
fn stop_ends_a_check_of_the_whole_library(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    // Written with no AI connected, so more than one call's worth waits.
    unplug(cx, &ws);
    for (i, body) in [
        "Ferry timetables ignore the night shift.",
        "Bakeries deserve cheaper morning electricity.",
        "Primary schools need shaded playgrounds.",
        "Allotment waiting lists punish renters.",
        "Swimming lessons belong inside the curriculum.",
        "Cinema subtitles help far more than deaf viewers.",
        "Pharmacy queues waste everybody's lunch hour.",
    ]
    .iter()
    .enumerate()
    {
        write(cx, &ws, &format!("A{i}.md"), body);
        write(cx, &ws, &format!("B{i}.md"), body);
    }
    all_on(cx, &ws);
    // An hour of one pair: what Delu starts by itself sends one and waits.
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.checks_per_hour = 1, cx);
        w.graph.update(cx, |g, _| g.reset_gate_for_test());
    });
    plug(cx, &ws, &wire, false);
    settle(cx, &ws);
    ws.update(cx, |w, cx| w.gx_open(Mode::Tensions, cx));
    settle(cx, &ws);
    ws.read_with(cx, |w, cx| {
        let g = w.graph.read(cx);
        assert_eq!(g.status().held, "more comparisons later");
        assert!(
            g.library_estimate().0 > 5,
            "more than one call's worth waits"
        );
    });
    let from = wire.calls();
    let release = wire.hold_next();
    let me = ws.entity_id();
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.start_library_pass(me, cx));
    });
    settle(cx, &ws);
    assert_eq!(wire.calls(), from + 1, "on its way");
    ws.read_with(cx, |w, cx| {
        let g = w.graph.read(cx);
        assert!(g.library_pass_running());
    });
    assert!(on_screen(cx, "gx-pass-stop") && !on_screen(cx, "gx-pass"));
    let at = cx.debug_bounds("gx-pass-stop").expect("Stop").center();
    cx.simulate_click(at, gpui::Modifiers::default());
    let _ = release.send(());
    settle(cx, &ws);
    assert_eq!(wire.calls(), from + 1, "nothing more leaves");
    assert!(ws.read_with(cx, |w, cx| !w.graph.read(cx).library_pass_running()));
    assert!(on_screen(cx, "gx-pass") && !on_screen(cx, "gx-pass-stop"));
}

/// A check that is planned but not yet sent is not sent, and the answer to one already sent
/// is dropped: the row, both single switches, or the folder added to the left-out list.
#[gpui::test]
fn a_check_on_its_way_stops_or_is_dropped(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    let offs: [(&str, fn(&mut VisualTestContext, &Entity<Workspace>)); 3] = [
        ("the row", |cx, ws| press_row(cx, ws, false)),
        ("both singles", |cx, ws| {
            ws.update(cx, |w, cx| {
                w.set_pref(|p| p.graph.similar = false, cx);
                w.set_pref(|p| p.graph.same_question = false, cx);
            });
        }),
        ("the folder", |cx, ws| {
            ws.update(cx, |w, cx| {
                w.set_pref(|p| p.graph.ignore_folders.push("Late".to_owned()), cx);
            });
        }),
    ];
    for (i, (what, off)) in offs.into_iter().enumerate() {
        for sent in [false, true] {
            all_on(cx, &ws);
            unplug(cx, &ws);
            let body = format!("Libraries close before shift workers can get there, {i} {sent}.");
            write(cx, &ws, "Late/Hours.md", &body);
            write(cx, &ws, "Late/Doors.md", &body);
            let finds = shown(cx, &ws).found;
            let count = |cx: &mut VisualTestContext| {
                ws.read_with(cx, |w, cx| w.graph.read(cx).found_edges(None).len())
            };
            let had = count(cx);
            plug(cx, &ws, &wire, false);
            let from = wire.calls();
            wire.finds.store(true, Ordering::Relaxed);
            let release = wire.hold_next();
            let me = ws.entity_id();
            // Planned here; it leaves when the executor next runs.
            ws.update(cx, |w, cx| {
                w.graph.update(cx, |g, cx| {
                    g.reset_gate_for_test();
                    g.start_library_pass(me, cx);
                });
            });
            let planned = ws.read_with(cx, |w, cx| w.graph.read(cx).status().checking);
            assert!(planned, "{what} (sent {sent}): a check is planned");
            if sent {
                settle(cx, &ws);
                assert_eq!(wire.calls(), from + 1, "{what}: on its way");
                off(cx, &ws);
                let _ = release.send(());
                settle(cx, &ws);
                assert_eq!(wire.calls(), from + 1, "{what}: nothing more");
            } else {
                off(cx, &ws);
                settle(cx, &ws);
                assert_eq!(wire.calls(), from, "{what}: never sent");
                *wire.hold.lock().expect("hold") = None;
            }
            wire.finds.store(false, Ordering::Relaxed);
            unplug(cx, &ws);
            all_on(cx, &ws);
            assert!(finds, "{what}: the earlier find is back");
            assert_eq!(count(cx), had, "{what} (sent {sent}): no answer was kept");
        }
    }
}

/// Comparisons that were waiting when similar notes went off are planned again when they
/// are on, with no note edited and no library check: by the row, and by both single switches.
#[gpui::test]
fn waiting_comparisons_survive_off_and_on(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    let offs: [(&str, fn(&mut VisualTestContext, &Entity<Workspace>)); 2] = [
        ("the row", |cx, ws| press_row(cx, ws, false)),
        ("both singles", |cx, ws| {
            ws.update(cx, |w, cx| {
                w.set_pref(|p| p.graph.similar = false, cx);
                w.set_pref(|p| p.graph.same_question = false, cx);
            });
        }),
    ];
    for (i, (what, off)) in offs.into_iter().enumerate() {
        // Written with no AI connected, so they wait.
        unplug(cx, &ws);
        let body = format!("Ferry timetables ignore the night shift, number{i}.");
        write(cx, &ws, &format!("Ferry{i}.md"), &body);
        write(cx, &ws, &format!("Pier{i}.md"), &body);
        off(cx, &ws);
        settle(cx, &ws);
        let from = wire.calls();
        plug(cx, &ws, &wire, false);
        ws.update(cx, |w, cx| {
            w.graph.update(cx, |g, _| g.reset_gate_for_test());
        });
        check_the_library(cx, &ws);
        assert_eq!(wire.calls(), from, "{what}: off, nothing is sent");
        unplug(cx, &ws);
        all_on(cx, &ws);
        plug(cx, &ws, &wire, false);
        settle(cx, &ws);
        assert!(
            wire.sent_since(from).contains(&format!("number{i}")),
            "{what}: the waiting pair is planned again"
        );
    }
}

/// A folder added to the left-out list loses its links and finds at once, is never sent,
/// and gets them back when it is taken off the list.
#[gpui::test]
fn a_left_out_folder_leaves_at_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "Work/", &wire);
    let touches = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let graph = w.graph.read(cx);
            (
                graph.connections("Work/Newsletter.md").len(),
                graph.found_edges(Some("Work/Newsletter.md")).len(),
            )
        })
    };
    let before = touches(cx);
    assert!(before.0 > 0 && before.1 > 0, "{before:?}");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.ignore_folders.push("Work".to_owned()), cx);
    });
    assert_eq!(touches(cx), (0, 0), "at once");
    settle(cx, &ws);
    write(cx, &ws, "Work/Newsletter.md", &format!("{QUOTA} Zebra."));
    write(cx, &ws, "Parking.md", &format!("{QUOTA} Again."));
    let from = wire.calls();
    check_the_library(cx, &ws);
    assert!(!wire.sent_since(from).contains("Zebra"));
    assert_eq!(touches(cx), (0, 0));
    unplug(cx, &ws);
    write(cx, &ws, "Work/Newsletter.md", QUOTA);
    write(cx, &ws, "Parking.md", QUOTA);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.ignore_folders.clear(), cx);
    });
    settle(cx, &ws);
    assert_eq!(touches(cx), before);
}

/// A held check of the whole library was priced for one provider and model: with another it
/// ends, and only a new press starts one.
#[gpui::test]
fn a_held_check_of_the_library_ends_when_the_model_changes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    unplug(cx, &ws);
    write(
        cx,
        &ws,
        "Ferry.md",
        "Ferry timetables ignore the night shift.",
    );
    write(
        cx,
        &ws,
        "Pier.md",
        "Ferry timetables ignore the night shift.",
    );
    all_on(cx, &ws);
    plug(cx, &ws, &wire, false);
    let env = |cx: &mut VisualTestContext, focused: bool| {
        ws.update(cx, |w, cx| {
            w.graph.update(cx, |g, cx| {
                g.set_env(
                    Sensed {
                        focused,
                        on_battery: Some(false),
                        low_power: Some(false),
                    },
                    cx,
                );
            });
        });
    };
    settle(cx, &ws);
    env(cx, false);
    write(
        cx,
        &ws,
        "Bread.md",
        "Bakeries deserve cheaper morning electricity.",
    );
    write(
        cx,
        &ws,
        "Ovens.md",
        "Bakeries deserve cheaper morning electricity.",
    );
    let me = ws.entity_id();
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.start_library_pass(me, cx));
    });
    settle(cx, &ws);
    assert!(
        ws.read_with(cx, |w, cx| w.graph.read(cx).library_pass_running()),
        "held, not ended"
    );
    // The same model again, as a settings write pushes it: the press stands.
    let handle = |model: &str| {
        let shared: Arc<dyn LlmClient + Send + Sync> = wire.clone();
        crate::delu_graph::LlmHandle {
            key_hold: crate::key_state::KeyHold::default(),
            client: delu_reader::SharedLlm::new(crate::delu_egress::Egress::with_fake_llm_http(
                shared,
                delu_ports::ReplayHttp::new(),
                false,
            )),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Anthropic,
                model: model.into(),
            },
            test_double: true,
            refusal: None,
            disclosure_held: false,
        }
    };
    ws.update(cx, |w, cx| w.graph_push_llm(handle("mock"), cx));
    assert!(ws.read_with(cx, |w, cx| w.graph.read(cx).library_pass_running()));
    ws.update(cx, |w, cx| w.graph_push_llm(handle("another"), cx));
    assert!(!ws.read_with(cx, |w, cx| w.graph.read(cx).library_pass_running()));
}

/// With nothing to compare there is nothing to press.
#[gpui::test]
fn check_the_whole_library_is_off_beside_nothing_to_compare(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let _device = Device::new(true, true, true);
    let _model = Model::hand_in();
    let wire = Arc::new(Wire::default());
    let (ws, cx) = seeded(cx, "", &wire);
    all_on(cx, &ws);
    ws.update(cx, |w, cx| w.gx_open(Mode::Tensions, cx));
    settle(cx, &ws);
    assert_eq!(
        ws.read_with(cx, |w, cx| w.graph.read(cx).library_estimate().0),
        0
    );
    assert!(on_screen(cx, "gx-pass-off") && !on_screen(cx, "gx-pass"));
}
