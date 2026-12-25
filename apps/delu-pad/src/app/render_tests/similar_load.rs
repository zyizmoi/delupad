//! The similar-notes model: nothing loads at start, one copy serves every window, it is freed
//! when idle, and on battery only a person's press builds its vectors at once. Loads are
//! handed in here; this machine's files are never read and nothing is sent.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use delu_embed::{Embedder, HashingEmbedder};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::ai_page::{Device, connect};
use super::{draw, open_files};
use crate::app::Workspace;
use crate::delu_graph::ui::Mode;
use crate::delu_reader::runtime::Sensed;
use crate::delu_sync::EmbedPhase;
use crate::delu_sync::similar_model::{self, IDLE_FREE};

const SIZE: (f32, f32) = (1440., 900.);

/// Two notes, one linking the other, so the Graph draws with or without similar notes.
fn open_with_two_notes(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let note = |name: &str, body: &str| (name.to_owned(), format!("# {name}\n\n{body}\n"));
    open_files(
        cx,
        &[
            note(
                "Parking",
                "Cities copy the same parking quota. See [[Newsletter]].",
            ),
            note("Newsletter", "Cities copy the same parking quota."),
        ],
    )
}

/// A counting stand-in for the files: how often they were read, and how often embedded with.
#[derive(Clone, Default)]
pub(super) struct Model {
    reads: Arc<AtomicUsize>,
    embeds: Arc<AtomicUsize>,
}

struct Counted(HashingEmbedder, Arc<AtomicUsize>);

impl Embedder for Counted {
    fn dim(&self) -> usize {
        self.0.dim()
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0.embed(text)
    }
}

impl Model {
    pub(super) fn hand_in() -> Self {
        let model = Self::default();
        let (reads, embeds) = (model.reads.clone(), model.embeds.clone());
        similar_model::set_load_for_test(Some(Arc::new(move || {
            reads.fetch_add(1, Ordering::Relaxed);
            Ok(Arc::new(Counted(HashingEmbedder::new(64), embeds.clone())) as Arc<dyn Embedder>)
        })));
        model
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    fn embeds(&self) -> usize {
        self.embeds.load(Ordering::Relaxed)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        similar_model::set_load_for_test(None);
    }
}

fn settle(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    for _ in 0..3 {
        cx.run_until_parked();
        draw(cx, ws, SIZE);
    }
}

fn phase(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> EmbedPhase {
    ws.read_with(cx, |w, _| w.sync.embed.clone())
}

fn in_memory(cx: &mut VisualTestContext) -> Option<bool> {
    cx.update(|_, app| similar_model::ready(app).map(|m| m.in_memory()))
}

fn open_graph(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    settle(cx, ws);
}

/// H1: a library that opens, and the Delu AI page, read nothing. The Graph does.
#[gpui::test]
fn nothing_loads_until_the_graph_opens(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    let model = Model::hand_in();
    let (ws, cx) = open_with_two_notes(cx);
    settle(cx, &ws);
    assert_eq!((model.reads(), phase(cx, &ws)), (0, EmbedPhase::Off));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    settle(cx, &ws);
    assert_eq!(model.reads(), 0, "looking at the switch reads nothing");
    open_graph(cx, &ws);
    assert_eq!((model.reads(), phase(cx, &ws)), (1, EmbedPhase::Ready));
    assert!(model.embeds() > 0, "the Graph built with them");
}

/// H1: the Connections panel is the other first need.
#[gpui::test]
fn the_connections_panel_loads_them(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    let model = Model::hand_in();
    let (ws, cx) = open_with_two_notes(cx);
    settle(cx, &ws);
    cx.update(|window, app| ws.update(app, |w, cx| w.gx_toggle_panel(window, cx)));
    settle(cx, &ws);
    assert_eq!((model.reads(), phase(cx, &ws)), (1, EmbedPhase::Ready));
}

/// H1: a second window takes the first one's copy, and opening there leaves the shared
/// graph's similar notes in place.
#[gpui::test]
fn one_copy_serves_every_window(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    let model = Model::hand_in();
    let (first, cx) = open_with_two_notes(cx);
    open_graph(cx, &first);
    assert_eq!(model.reads(), 1);
    let (second, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    cx.update(|window, app| {
        second.update(app, |w, cx| {
            let id = w
                .entries
                .iter()
                .next()
                .map(|e| e.id.clone())
                .expect("a note");
            w.open(&id, window, cx);
        });
    });
    settle(cx, &second);
    assert_eq!(model.reads(), 1, "read once for both");
    assert_eq!(phase(cx, &second), EmbedPhase::Ready);
    assert!(second.read_with(cx, |w, _| w.graph_embedder_on()));
}

/// H1: ten minutes unused frees it; the next need reads it back. A use in between keeps it.
#[gpui::test]
fn an_idle_copy_is_freed_and_read_back(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    let model = Model::hand_in();
    let (ws, cx) = open_with_two_notes(cx);
    open_graph(cx, &ws);
    let held = cx
        .update(|_, app| similar_model::ready(app))
        .expect("loaded");
    // The build used it, so the first ten minutes only start the count.
    cx.executor().advance_clock(IDLE_FREE);
    cx.run_until_parked();
    held.embed("still typing");
    cx.executor().advance_clock(IDLE_FREE);
    cx.run_until_parked();
    assert_eq!(in_memory(cx), Some(true), "used in that stretch");
    cx.executor().advance_clock(IDLE_FREE);
    cx.run_until_parked();
    assert_eq!(in_memory(cx), Some(false), "freed");
    assert_eq!(model.reads(), 1);
    ws.update(cx, |_, cx| cx.notify());
    settle(cx, &ws);
    assert_eq!((model.reads(), in_memory(cx)), (2, Some(true)));
    // Switched off, every holder's copy goes and nothing reads it again.
    ws.update(cx, |w, cx| w.set_similar_row(false, cx));
    // What the press saved; the saved file is one for every test thread, the override isn't.
    crate::delu_sync::prefs::set_meaning_for_test(Some(false));
    settle(cx, &ws);
    assert_eq!(in_memory(cx), None);
    assert!(held.embed("anything").is_empty());
    assert_eq!(model.reads(), 2);
}

/// Rest 12: with both single switches off nothing can use the model, so it goes at once.
#[gpui::test]
fn both_single_switches_off_free_it(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    let model = Model::hand_in();
    let (ws, cx) = open_with_two_notes(cx);
    open_graph(cx, &ws);
    let held = cx
        .update(|_, app| similar_model::ready(app))
        .expect("loaded");
    ws.update(cx, |w, cx| w.set_pref(|p| p.graph.similar = false, cx));
    settle(cx, &ws);
    assert!(held.in_memory(), "one switch still uses it");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.same_question = false, cx)
    });
    settle(cx, &ws);
    assert!(!held.in_memory());
    assert_eq!((in_memory(cx), phase(cx, &ws)), (None, EmbedPhase::Off));
    assert_eq!(model.reads(), 1);
}

/// Point 10: while the files are being looked for or read, neither the Graph nor the panel
/// says they are missing.
#[gpui::test]
fn nothing_says_missing_while_they_load(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    // No load handed in: the phase stays at loading.
    let (ws, cx) = open_with_two_notes(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    // With no AI the strip may offer Set up; it never offers what is on its way.
    let offers =
        |cx: &mut VisualTestContext| ws.update(cx, |w, _| w.gx_end_line().map(|line| line.name()));
    draw(cx, &ws, SIZE);
    assert!(
        matches!(offers(cx), None | Some("set-up")),
        "before the look"
    );
    settle(cx, &ws);
    assert_eq!(phase(cx, &ws), EmbedPhase::Loading);
    assert!(matches!(offers(cx), None | Some("set-up")), "while loading");
    cx.update(|window, app| ws.update(app, |w, cx| w.gx_toggle_panel(window, cx)));
    ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
    cx.update(|window, app| ws.update(app, |w, cx| w.gx_toggle_panel(window, cx)));
    settle(cx, &ws);
    // files on the device and loading: no line offers a download
    assert!(cx.debug_bounds("cx-line-similar").is_none());
}

/// The files really missing still say so.
#[gpui::test]
fn missing_files_still_show_the_notice(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, false);
    let (ws, cx) = open_with_two_notes(cx);
    open_graph(cx, &ws);
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Tensions, cx));
    settle(cx, &ws);
    assert!(cx.debug_bounds("gx-notice").is_some());
}

fn on_battery(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_env(
                Sensed {
                    focused: true,
                    on_battery: Some(true),
                    low_power: Some(false),
                },
                cx,
            );
        });
    });
}

/// H2: on battery a load nobody asked for builds no vectors; a person's press does.
#[gpui::test]
fn on_battery_only_a_press_builds_the_vectors(cx: &mut TestAppContext) {
    let _device = Device::new(true, true, true);
    let model = Model::hand_in();
    let (ws, cx) = open_with_two_notes(cx);
    settle(cx, &ws);
    on_battery(cx, &ws);
    ws.update(cx, |w, cx| w.similar_need(false, cx));
    settle(cx, &ws);
    assert_eq!((model.reads(), phase(cx, &ws)), (1, EmbedPhase::Ready));
    assert_eq!(model.embeds(), 0, "the vectors wait for the Graph");
    open_graph(cx, &ws);
    assert!(model.embeds() > 0, "opening the Graph is a press");
}

/// The provider the Graph's comparisons would use.
fn graph_llm(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = Arc::new(delu_ai::MockLlm::new());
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
        disclosure_held: false,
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

fn save_a_change(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    let root = ws.read_with(cx, |w, cx| {
        w.graph.read(cx).library().expect("a library").to_path_buf()
    });
    std::fs::write(
        root.join("Parking.md"),
        "# Parking\n\nCities copy the same parking quota, and nobody checks it.\n",
    )
    .expect("written");
    ws.update(cx, |w, cx| {
        w.graph
            .update(cx, |g, cx| g.note_saved("Parking.md".into(), cx));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    settle(cx, ws);
}

/// H1: a changed note that is due a comparison is a first need; with comparing off it is not.
#[gpui::test]
fn a_comparison_due_loads_them(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    for compares in [false, true] {
        let _device = Device::new(true, true, true);
        let model = Model::hand_in();
        let (ws, cx) = open_with_two_notes(cx);
        connect(&ws, cx);
        ws.update(cx, |w, cx| {
            w.set_pref(|p| crate::delu_ai_rows::set_agree(p, compares), cx)
        });
        settle(cx, &ws);
        graph_llm(cx, &ws);
        settle(cx, &ws);
        assert_eq!(model.reads(), 0, "nothing at start");
        save_a_change(cx, &ws);
        assert_eq!(model.reads(), usize::from(compares), "comparing {compares}");
        // Its graph has a note due: left open, the next round's press would rightly compare it.
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
    }
}
