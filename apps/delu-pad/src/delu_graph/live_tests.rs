//! The Graph beside the sidebar, end to end, on a copy of the web demo library (platforms/web/delu-demo).
//!
//! The web build has no file watcher: a rename or a move in the sidebar goes through the Workspace's tree writes
//! and then the glue (`graph_follow_moves`), and the graph rebuilds after its debounce. These tests do what
//! the sidebar does, let the clock run, and check what the Graph shows at every step against what a fresh load of
//! the same library gives. The library is a temporary copy: nothing real is read or written.
//!
//! `cargo test -p delu-pad --bin delu-pad delu_graph::live_tests`

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_doc::top_folders::{TopFolderEntry, TopFolders};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

use super::build::BuildJob;
use super::core::GraphCore;
use super::core::tests::Seq;
use super::prefs::GraphPrefs;
use super::ui::scene::Scene;
use crate::app::Workspace;
use crate::shared_store::SharedStore;

const TALENT: &str = "Essays/Talent is a rumour.md";
const SNAILBOX: &str = "Projects/Snailbox/Snailbox, the case against.md";

/// What the Graph says about the library: the figures of its status line and chips.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Totals {
    notes: usize,
    areas: usize,
    connections: usize,
    tensions: usize,
    proposed: usize,
    /// The watched note's connections, by relation.
    mine: Vec<(String, usize)>,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name();
        if name == ".web" || name == ".DS_Store" {
            continue;
        }
        let dest = to.join(&name);
        if e.path().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// A copy of the web demo library under the temporary folder.
fn demo_copy() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../platforms/web/delu-demo");
    let dir = delu_doc::vfs::temp_dir().join(format!("delu-live-{}", uuid::Uuid::new_v4()));
    copy_dir(&src, &dir);
    dir
}

fn embedder() -> Arc<dyn delu_embed::Embedder> {
    // The web demo's embedder (Cargo feature dev-seed): the same notes give the same similar pairs.
    Arc::new(delu_embed::HashingEmbedder::new(64))
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Path,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    crate::test_state::fresh(cx);
    let entry = TopFolderEntry {
        key: "demo".into(),
        path: lib.to_path_buf(),
        bookmark: None,
        added: 0,
    };
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(TopFolders::open(
            vec![entry],
            true,
        )));
    });
    cx.add_window_view(Workspace::new)
}

/// Lets the clock and the executors run for `ms`, drawing the window every 100 ms the way the app does, and
/// asks `each` after every step.
fn run(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    ms: u64,
    mut each: impl FnMut(&mut VisualTestContext),
) {
    for _ in 0..(ms / 100).max(1) {
        cx.executor().advance_clock(Duration::from_millis(100));
        ws.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        each(cx);
    }
}

fn totals_of(
    data: &delu_graph::GraphData,
    cards: &delu_graph::Cards,
    areas: &[delu_graph::AreaView],
    area_of: &dyn Fn(&delu_graph::NoteKey) -> Option<u32>,
    tensions: usize,
    proposed: usize,
    mine: Vec<(String, usize)>,
) -> Totals {
    let empty = std::collections::HashMap::new();
    let scene = Scene::build(data, cards, &[], areas, area_of, &empty);
    Totals {
        notes: data.note_nodes().count(),
        areas: areas.len(),
        connections: scene.edges.len(),
        tensions,
        proposed,
        mine,
    }
}

fn group_counts(groups: Vec<(delu_graph::EdgeType, Vec<delu_graph::Hop>)>) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = groups
        .into_iter()
        .map(|(t, h)| (format!("{t:?}"), h.len()))
        .collect();
    v.sort();
    v
}

/// What the Graph says now, for the note at `watch`.
fn live(cx: &mut VisualTestContext, ws: &Entity<Workspace>, watch: &str) -> Option<Totals> {
    ws.read_with(cx, |w, cx| {
        let g = w.graph.read(cx);
        let data = g.data()?;
        let areas = g.areas();
        Some(totals_of(
            data,
            g.card_table()?,
            &areas,
            &|k| g.area_of(k),
            g.tensions(None).len(),
            g.found_edges(None).len(),
            group_counts(g.connections(watch)),
        ))
    })
}

/// The library as a fresh load reads it: a new graph, nothing carried over.
fn fresh(lib: &Path, watch: &str) -> Totals {
    let cache = delu_doc::vfs::temp_dir().join(format!("delu-fresh-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut core = GraphCore::new(lib.to_path_buf(), cache.clone(), "fresh", Seq::boxed());
    let spec = core.spec(
        &GraphPrefs::default(),
        Some((embedder(), "static-model-v1")),
        (Vec::new(), std::collections::HashMap::new()),
        1,
    );
    core.install(BuildJob::new(spec).run());
    let data = core.petgraph().unwrap().data();
    let t = totals_of(
        data,
        core.card_table(),
        &core.areas(),
        &|k| core.area_of(k),
        core.tensions(None).len(),
        core.found_edges(None).len(),
        group_counts(core.connections(watch)),
    );
    let _ = std::fs::remove_dir_all(cache);
    t
}

/// The chip counts the connections the panel lists and no others (QA 42): a tag or a citation has no row
/// there, and a proposal is listed under "Proposed".
#[test]
fn every_connection_the_chip_counts_has_a_row() {
    let lib = demo_copy();
    let cache = delu_doc::vfs::temp_dir().join(format!("delu-listed-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut core = GraphCore::new(lib.clone(), cache.clone(), "listed", Seq::boxed());
    let spec = core.spec(
        &GraphPrefs::default(),
        Some((embedder(), "static-model-v1")),
        (Vec::new(), std::collections::HashMap::new()),
        1,
    );
    core.install(BuildJob::new(spec).run());
    let keys: Vec<String> = core
        .petgraph()
        .unwrap()
        .data()
        .note_nodes()
        .map(|(_, n)| n.key.as_str().to_owned())
        .collect();
    assert!(keys.len() > 20);
    for k in keys {
        for (ty, hops) in core.connections(&k) {
            assert!(super::core::LISTED.contains(&ty), "{k}: {ty:?} has no row");
            for h in hops {
                assert_ne!(
                    h.edge.status,
                    delu_graph::Status::Proposed,
                    "{k}: a proposal is not a connection"
                );
                assert!(
                    h.other.note().is_some(),
                    "{k}: a {ty:?} hop to something that is not a note"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(cache);
    let _ = std::fs::remove_dir_all(lib);
}

/// The window on the demo library with the Graph open and built.
fn graph_open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Path,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = open(cx, lib);
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        w.gx_open(super::ui::Mode::Graph, cx);
        // the web build's demo embedder, and a power state that never holds a rebuild back
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((embedder(), crate::delu_graph::glue::EMBED_ID.to_owned())),
                true,
                cx,
            );
            g.set_env(
                crate::delu_reader::runtime::Sensed {
                    focused: true,
                    on_battery: Some(false),
                    low_power: Some(false),
                },
                cx,
            );
        });
    });
    run(cx, &ws, 8_000, |_| {});
    (ws, cx)
}

fn id_of(cx: &mut VisualTestContext, ws: &Entity<Workspace>, rel: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("no entry {rel}"))
            .id
            .clone()
    })
}

fn folder_id(cx: &mut VisualTestContext, ws: &Entity<Workspace>, title: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == title)
            .unwrap_or_else(|| panic!("no folder {title}"))
            .id
            .clone()
    })
}

fn rename(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: &str, to: &str) {
    ws.update(cx, |w, cx| w.rename_ahead(id, id, to, cx));
}

/// Every sample the Graph shows while `ms` pass is the base figure, and the selected note stays in the scene.
fn hold(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    watch: &str,
    base: &Totals,
    selected: &str,
    ms: u64,
    what: &str,
) {
    let mut seen: Vec<String> = Vec::new();
    run(cx, ws, ms, |cx| {
        let now = live(cx, ws, watch);
        let (sel, in_scene) = ws.update(cx, |w, cx| {
            let sel = w.gx.selected.clone();
            let scene = w.gx_scene(cx);
            let ok = sel
                .as_deref()
                .zip(scene)
                .is_some_and(|(p, s)| s.by_path.contains_key(p));
            (sel, ok)
        });
        let line = format!("{now:?} selected={sel:?} in_scene={in_scene}");
        if seen.last() != Some(&line) {
            seen.push(line);
        }
    });
    for s in &seen {
        eprintln!("[{what}] {s}");
    }
    let want = format!(
        "{:?} selected={:?} in_scene=true",
        Some(base),
        Some(selected)
    );
    for s in &seen {
        assert_eq!(
            *s, want,
            "{what}: the Graph showed something else on the way"
        );
    }
}

#[gpui::test]
fn a_note_renamed_in_the_sidebar_and_back_keeps_its_relations(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = graph_open(cx, &lib);
    let base = live(cx, &ws, TALENT).expect("built");
    eprintln!("base {base:?}");
    assert_eq!(
        base,
        fresh(&lib, TALENT),
        "the first build is the fresh one"
    );
    assert!(base.mine.iter().map(|(_, n)| n).sum::<usize>() >= 4);
    let id = id_of(cx, &ws, TALENT);
    ws.update(cx, |w, cx| w.gx_select(Some(TALENT.into()), cx));
    // renamed: the Graph is the same graph at every step, and the note keeps its place in the panel
    rename(cx, &ws, &id, "Talent is a rumour x");
    let moved = "Essays/Talent is a rumour x.md";
    hold(cx, &ws, moved, &base, moved, 9_000, "renamed");
    assert_eq!(live(cx, &ws, moved).unwrap(), fresh(&lib, moved));
    // and back
    let id = id_of(cx, &ws, moved);
    rename(cx, &ws, &id, "Talent is a rumour");
    hold(cx, &ws, TALENT, &base, TALENT, 9_000, "renamed back");
    assert_eq!(live(cx, &ws, TALENT).unwrap(), fresh(&lib, TALENT));
    let _ = std::fs::remove_dir_all(lib);
}

#[gpui::test]
fn a_note_renamed_in_a_folder_with_a_note_of_its_own_keeps_its_relations(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = graph_open(cx, &lib);
    let base = live(cx, &ws, SNAILBOX).expect("built");
    eprintln!("base {base:?}");
    assert_eq!(base, fresh(&lib, SNAILBOX));
    let id = id_of(cx, &ws, SNAILBOX);
    ws.update(cx, |w, cx| w.gx_select(Some(SNAILBOX.into()), cx));
    rename(cx, &ws, &id, "Snailbox, the case against x");
    let moved = "Projects/Snailbox/Snailbox, the case against x.md";
    hold(cx, &ws, moved, &base, moved, 9_000, "renamed");
    assert_eq!(live(cx, &ws, moved).unwrap(), fresh(&lib, moved));
    let id = id_of(cx, &ws, moved);
    rename(cx, &ws, &id, "Snailbox, the case against");
    hold(cx, &ws, SNAILBOX, &base, SNAILBOX, 9_000, "renamed back");
    assert_eq!(live(cx, &ws, SNAILBOX).unwrap(), fresh(&lib, SNAILBOX));
    let _ = std::fs::remove_dir_all(lib);
}

#[gpui::test]
fn a_note_moved_out_of_its_folder_and_back_keeps_its_relations(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = graph_open(cx, &lib);
    let base = live(cx, &ws, TALENT).expect("built");
    let id = id_of(cx, &ws, TALENT);
    let odds = folder_id(cx, &ws, "Odds and ends");
    let essays = folder_id(cx, &ws, "Essays");
    ws.update(cx, |w, cx| w.gx_select(Some(TALENT.into()), cx));
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&id), Some(odds), cx)
    });
    let there = "Inbox/Odds and ends/Talent is a rumour.md";
    hold(cx, &ws, there, &base, there, 9_000, "moved out");
    assert_eq!(live(cx, &ws, there).unwrap(), fresh(&lib, there));
    ws.update(cx, |w, cx| w.move_docs(&[id], Some(essays), cx));
    hold(cx, &ws, TALENT, &base, TALENT, 9_000, "moved back");
    assert_eq!(live(cx, &ws, TALENT).unwrap(), fresh(&lib, TALENT));
    let _ = std::fs::remove_dir_all(lib);
}

#[gpui::test]
fn a_folder_renamed_with_the_graph_open_keeps_the_scene_and_the_panel(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = graph_open(cx, &lib);
    let base = live(cx, &ws, TALENT).expect("built");
    let essays = folder_id(cx, &ws, "Essays");
    ws.update(cx, |w, cx| w.gx_select(Some(TALENT.into()), cx));
    rename(cx, &ws, &essays, "Essays x");
    let there = "Essays x/Talent is a rumour.md";
    hold(cx, &ws, there, &base, there, 9_000, "folder renamed");
    assert_eq!(live(cx, &ws, there).unwrap(), fresh(&lib, there));
    let essays = folder_id(cx, &ws, "Essays x");
    rename(cx, &ws, &essays, "Essays");
    hold(cx, &ws, TALENT, &base, TALENT, 9_000, "folder renamed back");
    assert_eq!(live(cx, &ws, TALENT).unwrap(), fresh(&lib, TALENT));
    let _ = std::fs::remove_dir_all(lib);
}

/// The demo library as a fresh load lays it out: built, laid out to rest, packed (what `request_layout` does).
fn laid_out(
    lib: &Path,
) -> (
    Vec<(delu_graph::NoteKey, delu_graph::Point)>,
    Vec<Option<u32>>,
    Scene,
) {
    use delu_graph::{GraphEngine as _, Layout, LayoutConfig};
    let cache = delu_doc::vfs::temp_dir().join(format!("delu-fresh-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut core = GraphCore::new(lib.to_path_buf(), cache.clone(), "fresh", Seq::boxed());
    let spec = core.spec(
        &GraphPrefs::default(),
        Some((embedder(), "static-model-v1")),
        (Vec::new(), std::collections::HashMap::new()),
        1,
    );
    core.install(BuildJob::new(spec).run());
    let pg = core.petgraph().unwrap();
    let data = pg.data();
    let notes: Vec<(usize, delu_graph::NoteKey)> = data
        .note_nodes()
        .enumerate()
        .map(|(i, (_, n))| (i, n.key.clone()))
        .collect();
    let layout_data = delu_graph::layout_data_for(data, &|k| pg.area_of(k), &|_| None);
    let area_of = layout_data.area_of.clone();
    let mut layout = Layout::start(&layout_data.input(), LayoutConfig::default());
    layout.run(1_000);
    layout.pack();
    let pos: Vec<(delu_graph::NoteKey, delu_graph::Point)> = notes
        .iter()
        .map(|(i, k)| (k.clone(), layout.positions()[*i]))
        .collect();
    let areas = core.areas();
    let scene = Scene::build(
        data,
        core.card_table(),
        &pos,
        &areas,
        |k: &delu_graph::NoteKey| core.area_of(k),
        &std::collections::HashMap::new(),
    );
    let _ = std::fs::remove_dir_all(cache);
    (pos, area_of, scene)
}

#[gpui::test]
fn the_demo_lays_out_the_same_every_time_and_its_areas_do_not_touch(_cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (first, areas, scene) = laid_out(&lib);
    for _ in 0..3 {
        let (again, areas_again, _) = laid_out(&lib);
        assert_eq!(areas, areas_again, "the same areas every load");
        assert_eq!(first, again, "the same places every load");
    }
    // no two rings (round an area's notes) touch
    for (i, a) in scene.areas.iter().enumerate() {
        for b in &scene.areas[i + 1..] {
            let d = (a.c[0] - b.c[0]).hypot(a.c[1] - b.c[1]);
            assert!(
                d >= a.r + b.r,
                "the rings of {} and {} overlap: {d} < {} + {}",
                a.label,
                b.label,
                a.r,
                b.r
            );
        }
    }
    assert!(
        scene.areas.len() >= 5,
        "the demo has its areas: {}",
        scene.areas.len()
    );
    let _ = std::fs::remove_dir_all(lib);
}

#[gpui::test]
fn the_graph_on_screen_is_the_fresh_layout_and_its_rings_do_not_touch(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = graph_open(cx, &lib);
    let (on_screen, scene) = ws.update(cx, |w, cx| {
        let pos = w.graph.read(cx).positions().to_vec();
        (pos.clone(), w.gx_scene(cx).expect("a scene"))
    });
    for (i, a) in scene.areas.iter().enumerate() {
        for b in &scene.areas[i + 1..] {
            let d = (a.c[0] - b.c[0]).hypot(a.c[1] - b.c[1]);
            assert!(
                d >= a.r + b.r,
                "rings of {} and {} overlap ({d} < {} + {})",
                a.label,
                b.label,
                a.r,
                b.r
            );
        }
    }
    let (fresh_pos, _, _) = laid_out(&lib);
    let mut a = on_screen;
    a.sort_by(|x, y| x.0.cmp(&y.0));
    let mut b = fresh_pos;
    b.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(a, b, "the window shows the layout a fresh load makes");
    let _ = std::fs::remove_dir_all(lib);
}

/// Item 6 (review round 2/3): a shape change after the first layout warm-starts
/// from the places already on screen — existing notes stay put (within a loose
/// bound), instead of the whole graph being laid out cold again.
#[gpui::test]
fn adding_one_note_keeps_existing_places_warm(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = graph_open(cx, &lib);
    let before: HashMap<String, [f32; 2]> = ws.update(cx, |w, cx| {
        w.graph
            .read(cx)
            .positions()
            .iter()
            .map(|(k, p)| (k.as_str().to_owned(), *p))
            .collect()
    });
    assert!(!before.is_empty(), "a layout landed");
    std::fs::write(
        lib.join("Essays/Warm start note.md"),
        "# Warm start note\n\nA new note linking back to [[Stop making cities build parking]] with more words.\n",
    )
    .unwrap();
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.paths_changed(cx));
    });
    run(cx, &ws, 30_000, |_| {});
    let after: HashMap<String, [f32; 2]> = ws.update(cx, |w, cx| {
        w.graph
            .read(cx)
            .positions()
            .iter()
            .map(|(k, p)| (k.as_str().to_owned(), *p))
            .collect()
    });
    assert!(
        after.contains_key("Essays/Warm start note.md"),
        "the new note is laid out"
    );
    let mut worst = 0f32;
    let mut total = 0f32;
    let mut common = 0usize;
    for (k, p) in &before {
        if let Some(q) = after.get(k) {
            let d = (p[0] - q[0]).hypot(p[1] - q[1]);
            worst = worst.max(d);
            total += d;
            common += 1;
        }
    }
    assert!(common > 100, "most notes carry over: {common}");
    let mean = total / common.max(1) as f32;
    assert!(
        mean < 40. && worst < 250.,
        "warm start keeps places (mean {mean:.1}px, worst {worst:.1}px)"
    );
    let _ = std::fs::remove_dir_all(lib);
}
/// W1 (review round 4): with default preferences (meaning search off, so no
/// embedder ever arrives) and similar on, the first layout must still land —
/// the embedder deferral must not stall it forever.
#[gpui::test]
fn first_layout_lands_with_no_embedder_at_default_prefs(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, cx) = open(cx, &lib);
    ws.update(cx, |w, cx| {
        // The startup wiring with meaning search off: no embedder, ever.
        w.graph.update(cx, |g, cx| g.set_embedder(None, true, cx));
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
    });
    run(cx, &ws, 20_000, |_| {});
    let laid = ws.update(cx, |w, cx| !w.graph.read(cx).positions().is_empty());
    assert!(laid, "positions land without an embedder");
    let _ = std::fs::remove_dir_all(lib);
}

/// Everything the window shows of the graph that is not a person's choice: the figures, the lines, the rings round
/// the areas (what is open as a disc follows from their size) and where every note sits.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    /// Every visible line of the graph: relation, ends, weight.
    edges: Vec<String>,
    totals: Totals,
    lines: usize,
    rings: Vec<(String, [f32; 2], f32)>,
    places: Vec<(String, [f32; 2])>,
}

fn shown(cx: &mut VisualTestContext, ws: &Entity<Workspace>, watch: &str) -> Shown {
    let totals = live(cx, ws, watch).expect("a built graph");
    ws.update(cx, |w, cx| {
        let mut places: Vec<(String, [f32; 2])> = w
            .graph
            .read(cx)
            .positions()
            .iter()
            .map(|(k, p)| (k.as_str().to_owned(), *p))
            .collect();
        places.sort_by(|a, b| a.0.cmp(&b.0));
        let scene = w.gx_scene(cx).expect("a scene");
        let mut rings: Vec<(String, [f32; 2], f32)> = scene
            .areas
            .iter()
            .map(|a| (a.label.clone(), a.c, a.r))
            .collect();
        rings.sort_by(|a, b| a.0.cmp(&b.0));
        let g = w.graph.read(cx);
        let data = g.data().expect("data");
        let name: std::collections::HashMap<usize, String> = data
            .note_nodes()
            .map(|(id, n)| (id.index(), n.key.as_str().to_owned()))
            .collect();
        let mut dbg: Vec<String> = data
            .edges()
            .iter()
            .filter(|e| e.status.is_visible())
            .map(|e| {
                format!(
                    "{:?} {} -> {} {:.4}",
                    e.ty,
                    name.get(&e.from.index()).cloned().unwrap_or_default(),
                    name.get(&e.to.index()).cloned().unwrap_or_default(),
                    e.weight.get()
                )
            })
            .collect();
        dbg.sort();
        Shown {
            edges: dbg,
            totals,
            lines: scene.edges.len(),
            rings,
            places,
        }
    })
}

/// A library read for the first time and the same library read again from what the first read saved (the vectors,
/// the places, the layout) are the same graph: the same figures, lines, areas and places.
#[gpui::test]
fn a_graph_loaded_again_from_its_saved_state_is_the_graph_the_first_load_made(
    cx: &mut TestAppContext,
) {
    let lib = demo_copy();
    let first = {
        let (ws, vcx) = graph_open(cx, &lib);
        // the cache is written a minute after a build, as in the app
        run(vcx, &ws, 70_000, |_| {});
        shown(vcx, &ws, TALENT)
    };
    let again = {
        let (ws, vcx) = graph_open(cx, &lib);
        run(vcx, &ws, 70_000, |_| {});
        shown(vcx, &ws, TALENT)
    };
    assert_eq!(first.edges, again.edges, "the relations and their weights");
    assert_eq!(first.totals, again.totals, "the figures");
    assert_eq!(first.lines, again.lines, "the lines drawn");
    assert_eq!(first.rings, again.rings, "the areas, as rings");
    assert_eq!(first.places, again.places, "where the notes sit");
    let _ = std::fs::remove_dir_all(lib);
}

/// A tension shows the two passages a find rests on, each as its note has it, or none: the
/// person's own "Disagrees" is listed too, and nothing is quoted for it.
#[gpui::test]
fn the_tensions_page_quotes_only_what_the_notes_say(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, vcx) = graph_open(cx, &lib);
    let list = ws.read_with(vcx, |w, cx| {
        w.gx_tensions_of(None, cx)
            .iter()
            .cloned()
            .collect::<Vec<_>>()
    });

    assert!(!list.is_empty(), "the demo library has tensions");
    for t in list {
        assert!(matches!(t.edge.quotes.len(), 0 | 2), "{:?}", t.edge.quotes);
        for q in &t.edge.quotes {
            let text = std::fs::read_to_string(lib.join(q.note.as_str())).expect("the note");
            assert!(
                !q.exact.is_empty() && text.contains(&q.exact),
                "{}",
                q.exact
            );
        }
    }
    let _ = std::fs::remove_dir_all(lib);
}

/// Computed Similar edges answer `why` from note text without storing the quotes.
#[test]
fn every_computed_relation_answers_why() {
    let lib = demo_copy();
    let cache = delu_doc::vfs::temp_dir().join(format!("delu-why-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut core = GraphCore::new(lib.clone(), cache.clone(), "why", Seq::boxed());
    let spec = core.spec(
        &GraphPrefs::default(),
        Some((embedder(), "static-model-v1")),
        (Vec::new(), std::collections::HashMap::new()),
        1,
    );
    core.install(BuildJob::new(spec).run());
    let ids: Vec<_> = core
        .petgraph()
        .unwrap()
        .data()
        .edges()
        .iter()
        .filter(|e| e.ty == delu_graph::EdgeType::SimilarTo)
        .map(|e| e.id.clone())
        .collect();
    assert!(!ids.is_empty(), "the demo has similar edges");
    for id in ids {
        let quotes = core.why(&id);
        assert_eq!(quotes.len(), 2, "{id}: one passage from each note");
        assert!(quotes.iter().all(|q| !q.exact.is_empty()));
    }
    let _ = std::fs::remove_dir_all(cache);
    let _ = std::fs::remove_dir_all(lib);
}

/// The Table's evidence cell asks the same `why` for a visible Similar row.
#[gpui::test]
fn the_table_can_fill_evidence_for_a_similar_row(cx: &mut TestAppContext) {
    let lib = demo_copy();
    let (ws, vcx) = graph_open(cx, &lib);
    let found = ws.update(vcx, |w, cx| {
        w.gx.mode = super::ui::Mode::Table;
        let Some(scene) = w.gx_scene(cx) else {
            return false;
        };
        let rows = w.gx_table_rows(&scene, cx);
        let query = std::collections::HashSet::from([delu_graph::EdgeType::SimilarTo]);
        rows.iter().filter(|r| query.contains(&r.ty)).any(|r| {
            w.gx_why(&r.id, cx)
                .first()
                .is_some_and(|q| !q.exact.is_empty())
        })
    });
    assert!(found, "a similar row in the Table has serif evidence");
    let _ = std::fs::remove_dir_all(lib);
}
