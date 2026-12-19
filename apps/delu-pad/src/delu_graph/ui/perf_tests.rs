//! Frame-cost measurements for the Graph canvas (500 and 2,000 notes). Wall-clock tests are `#[ignore]`d benches
//! (run with `--ignored --nocapture`): they print what they time, and only they compare times. Every normal test
//! here asserts structure, so a busy machine cannot fail it.

use std::time::Instant;

use delu_graph::{Edge, EdgeId, EdgeType, GraphData, NoteKey, Origin};

use super::paint::{LINE_PATHS, line_path, stroke_of};
use super::scene::{
    ALL_ON, Camera, CardParams, EdgeStyle, Frame, Params, Scene, hit_edge, hit_node,
};

/// The grid graph and its places, so a bench can build it twice (at its places, then moved). The strides keep one
/// in that many down-links or diagonals, so a bench can land either side of the hairball guard.
fn grid_graph(
    n: usize,
    down_every: usize,
    diag_every: usize,
) -> (GraphData, Vec<(NoteKey, delu_graph::Point)>) {
    let mut g = GraphData::default();
    let mut pos = Vec::new();
    let side = (n as f32).sqrt().ceil() as usize;
    let ids: Vec<_> = (0..n)
        .map(|i| {
            let k = NoteKey::new(format!("n{i}.md")).unwrap();
            let (x, y) = ((i % side) as f32, (i / side) as f32);
            pos.push((
                k.clone(),
                [
                    x * 60. + (i * 7 % 13) as f32,
                    y * 60. + (i * 11 % 17) as f32,
                ],
            ));
            g.add_note(k, format!("Note {i}"), 10, i as u64, false)
        })
        .collect();
    for i in 0..n {
        for j in [1, side, side + 1] {
            if i % side == side - 1 && j != side {
                continue;
            }
            if j == side && down_every > 1 && i % down_every != 0 {
                continue;
            }
            if j == side + 1 && diag_every > 3 && i % diag_every != 0 {
                continue;
            }
            let t = i + j;
            if t >= n || (j == side + 1 && i % 3 != 0) {
                continue;
            }
            let id = EdgeId::derive(EdgeType::LinksTo, &format!("n{i}"), &format!("n{t}"), "");
            g.add_edge(Edge::new(
                EdgeType::LinksTo,
                ids[i],
                ids[t],
                Origin::Authored,
                id,
            ));
        }
    }
    (g, pos)
}

/// A scene of `n` notes laid on a jittered grid with `2n` lines between near neighbours.
pub(super) fn grid_scene(n: usize) -> Scene {
    let (g, pos) = grid_graph(n, 1, 3);
    Scene::build(
        &g,
        &super::scene::cards_of(&g),
        &pos,
        &[],
        |_| None,
        &std::collections::HashMap::new(),
    )
}

/// The same grid, at its places and moved (a layout landing), for the settle bench.
fn moved_grid_scene(n: usize, down_every: usize, diag_every: usize) -> (Scene, Scene) {
    let (g, pos) = grid_graph(n, down_every, diag_every);
    let empty = std::collections::HashMap::new();
    let at = Scene::build(&g, &super::scene::cards_of(&g), &pos, &[], |_| None, &empty);
    let moved: Vec<_> = pos
        .iter()
        .map(|(k, p)| (k.clone(), [p[0] * 0.94 + 12., p[1] * 1.06 + 8.]))
        .collect();
    let to = Scene::build(
        &g,
        &super::scene::cards_of(&g),
        &moved,
        &[],
        |_| None,
        &empty,
    );
    (at, to)
}

pub(super) fn params(cam: Camera) -> Params<'static> {
    Params {
        line_margin: 0.,
        cam,
        size: [1200., 800.],
        mask: ALL_ON,
        selected: None,
        focus: None,
        scope: None,
        path: None,
        show_all: false,
        touch: false,
        hover: None,
        depth: Default::default(),
        card: None,
        excerpts: None,
        zoom_card: None,
        ideas: None,
    }
}

fn avg_us(n: u32, mut f: impl FnMut()) -> f64 {
    f();
    let t = Instant::now();
    for _ in 0..n {
        f();
    }
    t.elapsed().as_secs_f64() * 1e6 / f64::from(n)
}

fn link_edges(f: &Frame) -> Vec<&super::scene::DrawEdge> {
    f.edges
        .iter()
        .filter(|e| e.style == EdgeStyle::Link)
        .collect()
}

#[test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_for_500_notes_and_1000_lines() {
    let s = grid_scene(500);
    assert!(s.edges.len() >= 900, "{} lines", s.edges.len());
    let cam = s.fit([1200., 800.], 72.);
    let p = params(cam);
    let frame_us = avg_us(50, || {
        std::hint::black_box(s.frame(&p));
    });
    let f = s.frame(&p);
    let links = link_edges(&f);
    let o = gpui::point(gpui::px(0.), gpui::px(0.));
    let st = stroke_of(EdgeStyle::Link, 1);
    let tess_us = avg_us(50, || {
        std::hint::black_box(line_path(&links, o, &st, 0.));
    });
    // a moving pointer: one hit test of each kind on this frame
    let hit_us = avg_us(2000, || {
        std::hint::black_box((
            hit_node(&f, [600., 400.], 8.),
            hit_edge(&f, [601., 399.], 5.),
        ));
    });
    println!(
        "graph perf [{} notes, {} lines drawn]: scene.frame {frame_us:.0} us, tessellate one group of {} lines {tess_us:.0} us, hit test (node + line) {hit_us:.1} us",
        f.nodes.len(),
        f.edges.len(),
        links.len(),
    );
    assert!(frame_us < 200_000. && tess_us < 400_000.);
}

/// Round 5: the per-filter counts built with the scene match a brute-force
/// scan of the built edges, for every filter.
#[test]
fn filter_counts_match_a_brute_force_scan() {
    use super::scene::Filter as F;
    let s = grid_scene(500);
    for f in F::ALL {
        let brute = s
            .edges
            .iter()
            .flat_map(|e| &e.rels)
            .filter(|(ty, _)| F::of(*ty) == f)
            .count();
        assert_eq!(s.filter_counts[f as usize], brute, "filter {f:?}");
    }
}

/// The proof bench for round 5, on the largest grid (2,000 notes): answering
/// every chip count (the row's 24 lookups) from the built histogram.
#[test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn chip_counts_on_2000_notes() {
    use super::scene::Filter;
    let s = grid_scene(2000);
    let lookups_us = avg_us(1000, || {
        for _ in 0..3 {
            for f in Filter::ALL {
                std::hint::black_box(s.filter_counts[f as usize]);
            }
        }
    });
    println!(
        "graph perf [{} notes, {} edges]: 24 chip-count lookups {lookups_us:.2} us (was 24 full edge scans)",
        s.nodes.len(),
        s.edges.len()
    );
    assert!(s.filter_counts[Filter::Links as usize] > 0);
    assert!(lookups_us < 100., "{lookups_us} us for 24 lookups");
}

/// The structural gate behind the ignored wall-clock benches: at a close zoom
/// over a 2,000-note scene the frame keeps only the visible subset (a small
/// fraction of the nodes and lines), so a culling regression fails a normal
/// test run instead of only showing up in a hand-run bench.
#[test]
fn a_close_zoom_frame_keeps_only_the_visible_subset() {
    let s = grid_scene(2000);
    let fit = s.fit([1200., 800.], 72.);
    let near = s.frame(&params(Camera {
        x: fit.x,
        y: fit.y,
        zoom: 8.,
    }));
    assert!(
        near.nodes.len() < 100,
        "zoomed frame keeps {} of {} nodes",
        near.nodes.len(),
        s.nodes.len()
    );
    assert!(
        near.edges.len() < 200,
        "zoomed frame keeps {} of {} lines",
        near.edges.len(),
        s.edges.len()
    );
    assert!(
        near.labels.len() < 100,
        "zoomed frame keeps {} labels",
        near.labels.len()
    );
}

use super::canvas::{COUNTS, Cells, GraphCanvas, Input, Out, PAINT_NS, PAINT_SAMPLES, Sink};
use gpui::{
    AppContext as _, Background, Bounds, ContentMask, Context, Entity, IntoElement, Modifiers,
    MouseButton, PaintedPath, ParentElement, Render, Styled, TestAppContext, Window, div, point,
    px, size, transparent_black,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    static HOST: Cell<u32> = const { Cell::new(0) };
}

/// Stands for the Workspace: the canvas's parent, which renders on every draw (an uncached root view does).
struct Host(Entity<GraphCanvas>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        HOST.with(|h| h.set(h.get() + 1));
        div()
            .relative()
            .w(px(1200.))
            .h(px(800.))
            .child(self.0.clone())
    }
}

struct Rig {
    canvas: Entity<GraphCanvas>,
    cells: Cells,
    seen: Rc<RefCell<Vec<Out>>>,
}

fn rig(cx: &mut TestAppContext, notes: usize) -> (Rig, &mut gpui::VisualTestContext) {
    rig_with(cx, Rc::new(grid_scene(notes)))
}

fn rig_with(cx: &mut TestAppContext, scene: Rc<Scene>) -> (Rig, &mut gpui::VisualTestContext) {
    cx.update(|cx| {
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let _ = cx;
    });
    let cells = Cells::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink: Sink = {
        let seen = seen.clone();
        Rc::new(move |o, _| seen.borrow_mut().push(o))
    };
    let canvas = cx.new(|_| GraphCanvas::new(sink, cells.clone()));
    canvas.update(cx, |c, _| {
        c.input = Some(Input {
            scene,
            selected: None,
            centre_selected: false,
            depth: 1,
            mask: ALL_ON,
            show_all: false,
            touch: false,
            path: None,
            scope: None,
            animate: false,
            hold: false,
            onboarding: false,
            excerpts: false,
            idea_nodes: false,
            selected_idea: None,
            root: None,
            excerpt_drops: Vec::new(),
            page_dy: 0.,
        });
    });
    let host = canvas.clone();
    let (_, vcx) = cx.add_window_view(move |_, _| Host(host));
    vcx.run_until_parked();
    (
        Rig {
            canvas,
            cells,
            seen,
        },
        vcx,
    )
}

/// A pan of a few dozen pointer moves renders the canvas once per move and never rebuilds the Workspace's own
/// state; the lines are stroked once and then moved. (The host, like the Workspace, renders on every draw: GPUI
/// re-renders every uncached ancestor of a notified view.)
#[gpui::test]
fn a_pan_draws_the_canvas_and_moves_the_cached_lines(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 500);
    COUNTS.with(|k| k.set((0, 0, 0)));
    HOST.with(|h| h.set(0));
    let built0 = rig.canvas.read_with(vcx, |c, _| c.path_cache().built);
    vcx.simulate_mouse_down(
        point(px(600.), px(400.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    let moves = 40;
    for i in 1..=moves {
        vcx.simulate_mouse_move(
            point(px(600. + i as f32 * 3.), px(400.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        vcx.run_until_parked();
    }
    vcx.simulate_mouse_up(
        point(px(720.), px(400.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    let (renders, paints, _) = COUNTS.with(Cell::get);
    let host = HOST.with(Cell::get);
    let (built, reused) = rig.canvas.read_with(vcx, |c, _| {
        (c.path_cache().built - built0, c.path_cache().reused)
    });
    println!(
        "graph pan x{moves}: canvas renders {renders}, canvas paints {paints}, host (Workspace stand-in) renders {host}, line groups stroked {built}, moved {reused}"
    );
    assert!(rig.seen.borrow().is_empty(), "a pan is not a click");
    assert!(rig.cells.touched.get());
    // one canvas render and paint per move, and the 120 px pan stays inside the margin: nothing was stroked again
    assert!(
        renders <= moves + 2 && paints <= moves + 2,
        "{renders} {paints}"
    );
    assert_eq!(built, 0);
    assert!(reused > 0);
    // the same pan with the lines stroked on every paint (what a frame cost before the cache)
    let timed = |vcx: &mut gpui::VisualTestContext, y: f32| {
        PAINT_NS.with(|n| n.set(0));
        let t = Instant::now();
        vcx.simulate_mouse_down(point(px(600.), px(y)), MouseButton::Left, Modifiers::none());
        for i in 1..=moves {
            vcx.simulate_mouse_move(
                point(px(600. - i as f32 * 3.), px(y)),
                MouseButton::Left,
                Modifiers::none(),
            );
            vcx.run_until_parked();
        }
        vcx.simulate_mouse_up(point(px(480.), px(y)), MouseButton::Left, Modifiers::none());
        let paint_ms = PAINT_NS.with(Cell::get) as f64 / 1e6 / f64::from(moves);
        (t.elapsed().as_secs_f64() * 1e3 / f64::from(moves), paint_ms)
    };
    let (cached_ms, cached_paint) = timed(vcx, 400.);
    rig.canvas.update(vcx, |c, _| c.uncached = true);
    let (stroked_ms, stroked_paint) = timed(vcx, 400.);
    println!(
        "graph pan frame (dev profile): cached lines: draw {cached_ms:.2} ms, canvas paint {cached_paint:.2} ms; lines stroked every frame: draw {stroked_ms:.2} ms, canvas paint {stroked_paint:.2} ms"
    );
}

/// A move draws a lighter frame; the settle frame restores the rest picture exactly (same primitives as before the
/// move, the view being back where it started), and a settled canvas asks for no more frames.
#[gpui::test]
fn the_rest_picture_returns_when_a_move_settles(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 500);
    let rest = rig.canvas.read_with(vcx, |c, _| c.stats);
    let frame0 = rig.cells.frame.borrow().clone().unwrap();
    assert!(rest.paths > 0 && rest.quads > 0);
    vcx.simulate_mouse_down(
        point(px(600.), px(400.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    for x in [620., 640., 600.] {
        vcx.simulate_mouse_move(point(px(x), px(400.)), MouseButton::Left, Modifiers::none());
        vcx.run_until_parked();
    }
    vcx.simulate_mouse_up(
        point(px(600.), px(400.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert!(rig.canvas.read_with(vcx, |c, _| c.is_moving()));
    let moving = rig.canvas.read_with(vcx, |c, _| c.stats);
    assert!(
        moving.labels <= rest.labels && moving.tiles == 0,
        "{moving:?} {rest:?}"
    );
    vcx.executor()
        .advance_clock(super::canvas::SETTLE + std::time::Duration::from_millis(50));
    vcx.run_until_parked();
    assert!(!rig.canvas.read_with(vcx, |c, _| c.is_moving()));
    assert_eq!(rig.canvas.read_with(vcx, |c, _| c.stats), rest);
    assert_eq!(
        format!("{:?}", rig.cells.frame.borrow().clone().unwrap()),
        format!("{frame0:?}")
    );
}

/// Idle: a settled canvas asks for no frames. Nothing draws after the first paint.
#[gpui::test]
fn an_idle_canvas_draws_no_frames(cx: &mut TestAppContext) {
    let (_rig, vcx) = rig(cx, 500);
    COUNTS.with(|k| k.set((0, 0, 0)));
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    vcx.run_until_parked();
    assert_eq!(COUNTS.with(Cell::get), (0, 0, 0));
}

/// Idle with excerpts on screen (slice 1 budget): past the close zoom, a settled canvas
/// with excerpt lines painted asks for no frames.
#[gpui::test]
fn an_idle_canvas_at_close_zoom_draws_no_frames_with_excerpts(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 100);
    rig.canvas.update(vcx, |c, _| {
        for i in 0..100 {
            c.put_excerpt_for_test(
                &format!("n{i}.md"),
                [
                    "the first line of the note".to_owned(),
                    "and the second line".to_owned(),
                ],
            );
        }
        if let Some(inp) = &mut c.input {
            inp.excerpts = true;
        }
    });
    let cam = rig.cells.cam.get().expect("fitted");
    rig.cells.cam.set(Some(Camera { zoom: 2., ..cam }));
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    let shown = rig.canvas.read_with(vcx, |c, _| c.painted_excerpts());
    assert!(
        !shown.is_empty(),
        "excerpts are on screen before the idle check"
    );
    COUNTS.with(|k| k.set((0, 0, 0)));
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    vcx.run_until_parked();
    assert_eq!(COUNTS.with(Cell::get), (0, 0, 0));
}

/// Slice 1 budget: excerpts add at most 0.3 ms to a frame's preparation. Manual bench.
#[test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_with_excerpts() {
    use super::scene::{ExcerptParams, ExcerptReady};
    use std::collections::{HashMap, HashSet};
    use std::rc::Rc;
    let s = grid_scene(500);
    let fit = s.fit([1200., 800.], 72.);
    let cam = Camera { zoom: 2., ..fit };
    let ready: HashMap<u32, ExcerptReady> = (0..500)
        .map(|n| {
            (
                n,
                ExcerptReady {
                    lines: Rc::new([
                        "the first line of the note body".to_owned(),
                        "and the second line of it".to_owned(),
                    ]),
                    fade: 1.,
                },
            )
        })
        .collect();
    let unavail: HashSet<u32> = HashSet::new();
    let p_without = params(cam);
    let p_with = Params {
        excerpts: Some(ExcerptParams {
            ready: &ready,
            unavailable: &unavail,
            hover: None,
        }),
        ..params(cam)
    };
    let f = s.frame(&p_with);
    let placed = f.labels.iter().filter(|l| l.excerpt.is_some()).count();
    let without_us = avg_us(50, || {
        std::hint::black_box(s.frame(&p_without));
    });
    let with_us = avg_us(50, || {
        std::hint::black_box(s.frame(&p_with));
    });
    println!(
        "graph frame with excerpts ({placed} placed): {with_us:.0} us vs {without_us:.0} us without (delta {:.0} us)",
        with_us - without_us
    );
    assert!(placed > 0, "the bench must actually place excerpts");
    assert!(
        with_us <= without_us + 300.,
        "excerpts add at most 0.3 ms in this dev-profile bench: {with_us} vs {without_us} us"
    );
}

/// Slice 3, gate row 1's scene half: the card's geometry adds no measurable frame
/// cost (the shaped text is painted, not shaped, per frame; the spike test owns
/// the paint timing).
#[test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_with_card() {
    let s = grid_scene(500);
    let fit = s.fit([1200., 800.], 72.);
    let cam = Camera { zoom: 8., ..fit };
    let p_without = params(cam);
    let p_with = Params {
        zoom_card: Some(CardParams {
            target: None,
            focus: [600., 400.],
            page_dy: 0.,
            idea: None,
        }),
        ..params(cam)
    };
    let f = s.frame(&p_with);
    assert!(f.card.is_some(), "the bench must actually draw a card");
    let without_us = avg_us(50, || {
        std::hint::black_box(s.frame(&p_without));
    });
    let with_us = avg_us(50, || {
        std::hint::black_box(s.frame(&p_with));
    });
    println!(
        "graph frame with card: {with_us:.0} us vs {without_us:.0} us without (delta {:.0} us)",
        with_us - without_us
    );
    assert!(
        with_us <= without_us + 300.,
        "the card adds at most 0.3 ms in this dev-profile bench: {with_us} vs {without_us} us"
    );
}

/// Gate row 6 (slice 2): a settled canvas with the spike card on screen (static scale,
/// no sweep) asks for no frames.
#[gpui::test]
fn an_idle_canvas_with_a_card_draws_no_frames(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 100);
    rig.canvas
        .update(vcx, |c, _| c.set_spike_static(Some(0.71)));
    let cam = rig.cells.cam.get().expect("fitted");
    rig.cells.cam.set(Some(Camera { zoom: 8., ..cam }));
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    COUNTS.with(|k| k.set((0, 0, 0)));
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    vcx.run_until_parked();
    assert_eq!(COUNTS.with(Cell::get), (0, 0, 0));
}

/// Gate row 6, the product card (slice 3): a settled canvas at card zoom, with
/// the card's text shaped and painted, asks for no frames.
#[gpui::test]
fn an_idle_canvas_with_a_product_card_draws_no_frames(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 100);
    rig.canvas.update(vcx, |c, _| {
        if let Some(inp) = &mut c.input {
            inp.excerpts = true;
        }
    });
    let cam = rig.cells.cam.get().expect("fitted");
    rig.cells.cam.set(Some(Camera { zoom: 8., ..cam }));
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    let node = rig
        .cells
        .frame
        .borrow()
        .as_ref()
        .and_then(|f| f.card.clone())
        .map(|card| card.node)
        .expect("a card at zoom 8");
    let key = rig.canvas.read_with(vcx, |c, _| {
        c.input.as_ref().expect("input").scene.nodes[node as usize]
            .key
            .as_str()
            .to_owned()
    });
    rig.canvas.update(vcx, |c, _| {
        c.put_card_for_test(&key, "# Note\n\nSome card words for the idle check.\n")
    });
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    assert!(
        rig.canvas.read_with(vcx, |c, _| c.painted_card()),
        "the card's text painted"
    );
    COUNTS.with(|k| k.set((0, 0, 0)));
    vcx.run_until_parked();
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    vcx.run_until_parked();
    assert_eq!(COUNTS.with(Cell::get), (0, 0, 0));
}

/// Gate row 4 (slice 4): the landing frame at the landing zoom, with the
/// card's text already shaped, stays inside the 100 ms open-a-note budget.
/// Wall-clock, so ignored like the other benches; the structural landing
/// (the canvas tells LandCard once) is covered by the app render tests.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn landing_frame_time_within_budget(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 100);
    rig.canvas.update(vcx, |c, _| {
        if let Some(inp) = &mut c.input {
            inp.excerpts = true;
        }
    });
    let cam = rig.cells.cam.get().expect("fitted");
    rig.cells.cam.set(Some(Camera { zoom: 8., ..cam }));
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    let node = rig
        .cells
        .frame
        .borrow()
        .as_ref()
        .and_then(|f| f.card.clone())
        .map(|card| card.node)
        .expect("a card at zoom 8");
    let key = rig.canvas.read_with(vcx, |c, _| {
        c.input.as_ref().expect("input").scene.nodes[node as usize]
            .key
            .as_str()
            .to_owned()
    });
    rig.canvas.update(vcx, |c, _| {
        c.put_card_for_test(&key, "# Note\n\nSome card words for the landing check.\n")
    });
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    assert!(
        rig.canvas.read_with(vcx, |c, _| c.painted_card()),
        "the card paints before the landing zoom"
    );
    let cam = rig.cells.cam.get().expect("fitted");
    rig.cells.cam.set(Some(Camera {
        zoom: crate::delu_graph::ui::scene::LAND_ZOOM,
        ..cam
    }));
    let t = Instant::now();
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    println!("graph landing frame: {ms:.1} ms");
    assert!(
        rig.seen
            .borrow()
            .iter()
            .any(|o| matches!(o, super::canvas::Out::LandCard { .. })),
        "the landing was told"
    );
    assert!(ms < 100., "the landing frame inside 100 ms: {ms:.1} ms");
}

/// A click on a note reports it; a click on nothing reports nothing under the pointer.
#[gpui::test]
fn a_click_reports_what_is_under_it(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 100);
    let f = rig
        .cells
        .frame
        .borrow()
        .clone()
        .expect("a frame was painted");
    let n = f.nodes.iter().find(|n| !n.style.is_fold()).unwrap();
    let at = point(px(n.p[0]), px(n.p[1]));
    vcx.simulate_click(at, Modifiers::none());
    assert!(
        matches!(
            rig.seen.borrow().last(),
            Some(Out::Click { node: Some(_), .. })
        ),
        "{:?}",
        rig.seen.borrow()
    );
}

#[test]
fn moving_a_built_line_path_does_not_cut_it_again() {
    let s = grid_scene(500);
    let cam = s.fit([1200., 800.], 72.);
    let f = s.frame(&params(cam));
    let links = link_edges(&f);
    let o = gpui::point(gpui::px(0.), gpui::px(0.));
    let st = stroke_of(EdgeStyle::Link, 1);
    let path = line_path(&links, o, &st, 0.).expect("a path for the lines");
    assert_eq!(
        LINE_PATHS.with(Cell::get),
        1,
        "the group is cut once, when it is built"
    );
    LINE_PATHS.with(|n| n.set(0));
    for _ in 0..50 {
        std::hint::black_box(path.transformed(1., gpui::point(gpui::px(5.), gpui::px(2.))));
    }
    assert_eq!(
        LINE_PATHS.with(Cell::get),
        0,
        "a pan moves the built path; it never cuts it again"
    );
    // the times stay information only
    let stroke_us = avg_us(50, || {
        std::hint::black_box(line_path(&links, o, &st, 0.));
    });
    let move_us = avg_us(50, || {
        std::hint::black_box(path.transformed(1., gpui::point(gpui::px(5.), gpui::px(2.))));
    });
    println!(
        "graph perf (information only): stroke {} lines {stroke_us:.0} us, move the built path {move_us:.0} us",
        links.len()
    );
}

/// Two touches spread apart zoom the canvas by the pinch: the recognizer in GPUI (the Android route, where fingers
/// arrive as raw touches) hands the canvas the same `PinchEvent` a Mac trackpad does.
#[gpui::test]
fn two_fingers_spreading_zoom_the_canvas(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId, TouchPhase};
    let (rig, vcx) = rig(cx, 100);
    let before = rig.cells.cam.get().expect("fitted").zoom;
    let touch = |id: u64, phase, x: f32| TouchEvent {
        id: TouchId(id),
        phase,
        position: point(px(x), px(400.)),
        predicted_position: None,
        force: None,
    };
    vcx.simulate_event(touch(1, TouchPhase::Started, 500.));
    vcx.simulate_event(touch(2, TouchPhase::Started, 600.));
    vcx.simulate_event(touch(2, TouchPhase::Moved, 700.));
    vcx.run_until_parked();
    let after = rig.cells.cam.get().unwrap().zoom;
    assert!(
        (after / before - 2.).abs() < 0.01,
        "zoom {before} -> {after}"
    );
    vcx.simulate_event(touch(1, TouchPhase::Ended, 500.));
    vcx.simulate_event(touch(2, TouchPhase::Ended, 700.));
    assert!(rig.seen.borrow().is_empty(), "a pinch is not a click");
}

/// One finger dragged across the canvas pans it (idea-visualisation §7.2), on both axes at once: the canvas opts out
/// of the recognizer's dominant-axis lock (GPUI's `free_touch_pan`), so a diagonal drag keeps the content under the
/// finger. Android delivers the drag as a `TouchEvent` stream, and GPUI's recognizer turns it into scroll events
/// (`TouchPhase` + `ScrollSource::Touch`, vendor/gpui/crates/gpui/src/gestures.rs).
#[gpui::test]
fn one_finger_drag_pans_the_canvas(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId, TouchPhase};
    let (rig, vcx) = rig(cx, 100);
    let start = rig.cells.cam.get().expect("fitted");
    let touch = |phase, x: f32, y: f32| TouchEvent {
        id: TouchId(1),
        phase,
        position: point(px(x), px(y)),
        predicted_position: None,
        force: None,
    };
    // a diagonal drag: 100 px right and 70 px down, in two steps the old lock would have flattened
    vcx.simulate_event(touch(TouchPhase::Started, 500., 400.));
    vcx.simulate_event(touch(TouchPhase::Moved, 540., 430.));
    vcx.simulate_event(touch(TouchPhase::Moved, 600., 470.));
    vcx.run_until_parked();
    let moved = rig.cells.cam.get().expect("the camera");
    assert!(
        (moved.x - (start.x - 100. / start.zoom)).abs() < 0.01
            && (moved.y - (start.y - 70. / start.zoom)).abs() < 0.01,
        "the finger went (100, 70): {start:?} -> {moved:?}"
    );
    assert_eq!(moved.zoom, start.zoom, "a one-finger drag is a pan");
    vcx.simulate_event(touch(TouchPhase::Ended, 600., 470.));
    assert!(rig.seen.borrow().is_empty(), "a pan is not a click");
    // and a drag whose dominant axis is vertical still pans down the canvas
    let from = rig.cells.cam.get().unwrap();
    vcx.simulate_event(touch(TouchPhase::Started, 600., 380.));
    vcx.simulate_event(touch(TouchPhase::Moved, 600., 440.));
    vcx.run_until_parked();
    let down = rig.cells.cam.get().unwrap();
    assert!(
        (down.y - (from.y - 60. / from.zoom)).abs() < 0.01,
        "the finger went 60 px down: {from:?} -> {down:?}"
    );
    vcx.simulate_event(touch(TouchPhase::Ended, 600., 440.));
    assert!(rig.seen.borrow().is_empty(), "a pan is not a click");
}

/// Momentum is the platform's (design/motion.md, Graph, "Pan and pinch: follow the fingers, momentum is the
/// platform's"): GPUI's recognizer sends the fling as further touch-sourced scroll steps after the finger lifts, and
/// every step, whatever its phase, pans. GPUI's own tests pin the fling curve
/// (vendor/gpui/crates/gpui/src/gestures.rs, `fast_release_starts_momentum_that_decays_to_a_stop`); this pins the
/// canvas's side of it, with no wall clock.
#[gpui::test]
fn every_touch_scroll_step_pans_the_canvas(cx: &mut TestAppContext) {
    use gpui::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
    let (rig, vcx) = rig(cx, 100);
    let start = rig.cells.cam.get().expect("fitted");
    let step = |dx: f32, phase| ScrollEvent {
        position: point(px(500.), px(400.)),
        delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
        modifiers: Modifiers::none(),
        touch_phase: phase,
        source: ScrollSource::Touch,
    };
    vcx.simulate_event(step(40., TouchPhase::Started));
    vcx.simulate_event(step(40., TouchPhase::Moved));
    vcx.simulate_event(step(20., TouchPhase::Ended));
    vcx.run_until_parked();
    let panned = rig.cells.cam.get().expect("the camera");
    assert!(
        (panned.x - (start.x - 100. / start.zoom)).abs() < 0.01,
        "every step of the gesture pans: {start:?} -> {panned:?}"
    );
    assert_eq!(panned.zoom, start.zoom, "a touch scroll never zooms");
    assert!(rig.seen.borrow().is_empty(), "a pan is not a click");
}

thread_local! {
    static SIDE: Cell<u32> = const { Cell::new(0) };
}

/// A cached sibling of the canvas, as the page's top bar, side panel and strip are.
struct Side;
impl Render for Side {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        SIDE.with(|s| s.set(s.get() + 1));
        div().size_full()
    }
}

/// The Workspace stand-in with the page's shape: the canvas and a sibling, both embedded cached.
struct Page(Entity<GraphCanvas>, Entity<Side>);
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui::{AnyView, StyleRefinement};
        div()
            .relative()
            .w(px(1200.))
            .h(px(800.))
            .child(
                AnyView::from(self.0.clone())
                    .cached(StyleRefinement::default().absolute().inset_0()),
            )
            .child(
                AnyView::from(self.1.clone())
                    .cached(StyleRefinement::default().w(px(100.)).h(px(100.))),
            )
    }
}

/// A drag renders the canvas on every step and a cached sibling not at all (perf-shell-plan.md, batch 4).
#[gpui::test]
fn a_pan_renders_no_cached_sibling(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let _ = cx;
    });
    let cells = Cells::default();
    let sink: Sink = Rc::new(|_, _| {});
    let canvas = cx.new(|_| GraphCanvas::new(sink, cells));
    canvas.update(cx, |c, _| {
        c.input = Some(Input {
            scene: Rc::new(grid_scene(500)),
            selected: None,
            centre_selected: false,
            depth: 1,
            mask: ALL_ON,
            show_all: false,
            touch: false,
            path: None,
            scope: None,
            animate: false,
            hold: false,
            onboarding: false,
            excerpts: false,
            idea_nodes: false,
            selected_idea: None,
            root: None,
            excerpt_drops: Vec::new(),
            page_dy: 0.,
        });
    });
    let side = cx.new(|_| Side);
    let (c2, s2) = (canvas.clone(), side.clone());
    let (_, vcx) = cx.add_window_view(move |_, _| Page(c2, s2));
    vcx.run_until_parked();
    // the first frames settle (the canvas's layout fit, the sibling's first cache key)
    for _ in 0..3 {
        canvas.update(vcx, |_, cx| cx.notify());
        vcx.run_until_parked();
    }
    COUNTS.with(|k| k.set((0, 0, 0)));
    SIDE.with(|s| s.set(0));
    vcx.simulate_mouse_down(
        point(px(600.), px(400.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    for i in 1..=20 {
        vcx.simulate_mouse_move(
            point(px(600. + i as f32 * 3.), px(400.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        vcx.run_until_parked();
        if i == 5 {
            // the first step of a drag settles the sibling's cache key once; after that it is replayed
            SIDE.with(|s| s.set(0));
        }
    }
    vcx.simulate_mouse_up(
        point(px(660.), px(400.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    let (renders, _, _) = COUNTS.with(Cell::get);
    assert!(
        renders >= 20,
        "the canvas renders once per drag step: {renders}"
    );
    assert!(
        SIDE.with(Cell::get) <= 1,
        "a cached sibling renders during a pan: {}",
        SIDE.with(Cell::get)
    );
}

/// Runs the frame the canvas asked for (GPUI tests have no platform frame loop), then parks.
fn next_frame(vcx: &mut gpui::VisualTestContext) -> usize {
    let n = vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    n
}

/// G5: a camera move is one shot. It starts where the camera was, passes between the two places in the middle, lands
/// exactly on the target, and then asks for no more frames.
#[gpui::test]
fn a_camera_move_starts_middles_and_settles(cx: &mut TestAppContext) {
    use crate::design::motion;
    let (rig, vcx) = rig(cx, 500);
    let from = rig.cells.cam.get().expect("fitted");
    let to = Camera {
        x: from.x + 80.,
        y: from.y - 40.,
        zoom: from.zoom * 1.5,
    };
    motion::freeze(Some(std::time::Duration::ZERO));
    rig.canvas.update(vcx, |c, cx| c.ease_to(to, cx));
    vcx.run_until_parked();
    let start = rig.cells.cam.get().unwrap();
    assert!((start.x - from.x).abs() < 0.01, "{start:?} {from:?}");
    assert!((start.zoom / from.zoom - 1.).abs() < 1e-4);
    assert!(rig.canvas.read_with(vcx, |c, _| c.is_flying()));
    assert!(next_frame(vcx) > 0, "a moving camera asks for a frame");

    // an eighth of the move: the spring has not reached the target yet (half of it already overshoots a little)
    motion::freeze(Some(motion::CAMERA / 8));
    assert!(next_frame(vcx) > 0);
    let mid = rig.cells.cam.get().unwrap();
    assert!(mid.x > from.x && mid.x < to.x, "mid x {}", mid.x);
    assert!(mid.y < from.y && mid.y > to.y, "mid y {}", mid.y);
    assert!(
        mid.zoom > from.zoom && mid.zoom < to.zoom,
        "mid zoom {}",
        mid.zoom
    );

    motion::freeze(Some(motion::CAMERA + std::time::Duration::from_millis(1)));
    assert!(next_frame(vcx) > 0);
    let end = rig.cells.cam.get().unwrap();
    assert_eq!(end, to, "the camera lands exactly");
    assert!(!rig.canvas.read_with(vcx, |c, _| c.is_flying()));
    // the landing frame's render asked for the next frame before the paint had landed it: drain that one, then
    // nothing schedules another
    let _ = next_frame(vcx);
    assert_eq!(next_frame(vcx), 0, "a settled camera asks for no frames");
    motion::freeze(None);
}

/// G5: Off (the OS reduced-motion setting) is an instant state: the camera is there at once, with no frame asked for.
#[gpui::test]
fn off_lands_the_camera_at_once(cx: &mut TestAppContext) {
    let (rig, vcx) = rig(cx, 500);
    let from = rig.cells.cam.get().expect("fitted");
    let to = Camera {
        x: from.x + 80.,
        y: from.y,
        zoom: from.zoom * 2.,
    };
    super::canvas::force_camera_off(true);
    rig.canvas.update(vcx, |c, cx| c.ease_to(to, cx));
    vcx.run_until_parked();
    assert_eq!(rig.cells.cam.get().unwrap(), to);
    assert!(!rig.canvas.read_with(vcx, |c, _| c.is_flying()));
    assert_eq!(next_frame(vcx), 0);
    super::canvas::force_camera_off(false);
}

/// `samples` in ms, sorted, at `p` (0 to 100).
fn pct(samples: &mut [f64], p: f64) -> f64 {
    samples.sort_by(f64::total_cmp);
    let i = ((samples.len() - 1) as f64 * p / 100.).round() as usize;
    samples[i]
}

/// The 2k-note scene: frame preparation at fit and near, and a pan's per-frame paint cost (G5's budget, measured before
/// and after the camera work). The dev profile is an upper bound; the assertion is generous so a slow machine passes.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_for_2000_notes(cx: &mut TestAppContext) {
    let s = grid_scene(2000);
    let fit = s.fit([1200., 800.], 72.);
    let at = |zoom: f32| Params {
        cam: Camera {
            x: fit.x,
            y: fit.y,
            zoom,
        },
        ..params(fit)
    };
    let fit_us = avg_us(20, || {
        std::hint::black_box(s.frame(&at(fit.zoom)));
    });
    let near_us = avg_us(20, || {
        std::hint::black_box(s.frame(&at(1.)));
    });
    let f = s.frame(&at(fit.zoom));
    let near = s.frame(&at(1.));
    println!(
        "graph 2k frame prep (dev): fit zoom {:.2}: {fit_us:.0} us ({} nodes, {} lines, {} labels); near zoom 1.0: {near_us:.0} us ({} nodes, {} lines, {} labels)",
        fit.zoom,
        f.nodes.len(),
        f.edges.len(),
        f.labels.len(),
        near.nodes.len(),
        near.edges.len(),
        near.labels.len()
    );
    // Ideas on (review S6-3): the same scene with idea nodes on every note
    // note and the ring pass active at zoom 2 — the delta against the no-ideas
    // frame at the same zoom is the ring pass's cost, bounded by the draw caps.
    let (mut g, pos) = grid_graph(2000, 1, 3);
    let mut prev_idea: Option<delu_graph::NodeId> = None;
    for (ix, key) in g
        .note_nodes()
        .map(|(id, n)| (id, n.key.clone()))
        .collect::<Vec<_>>()
    {
        for j in 0..5u64 {
            let id = delu_graph::IdeaId::derive(&key, 500 + j, 0);
            let node = g.add_idea(delu_graph::IdeaNode::new(
                id,
                ix,
                (j * 20) as u32..(j * 20 + 10) as u32,
                500 + j,
                u32::MAX,
                false,
            ));
            if let Some(prev) = prev_idea {
                g.add_edge(delu_graph::Edge::new(
                    delu_graph::EdgeType::SimilarTo,
                    prev,
                    node,
                    delu_graph::Origin::Computed,
                    delu_graph::EdgeId::derive(
                        delu_graph::EdgeType::SimilarTo,
                        &format!("{prev:?}"),
                        &format!("{node:?}"),
                        "",
                    ),
                ));
            }
            prev_idea = Some(node);
        }
    }
    let with_ideas = Scene::build(
        &g,
        &super::scene::cards_of(&g),
        &pos,
        &[],
        |_| None,
        &std::collections::HashMap::new(),
    );
    let sel_ix = pos
        .iter()
        .enumerate()
        .min_by_key(|(_, (_, p))| {
            (((p[0] - fit.x).powi(2) + (p[1] - fit.y).powi(2)) * 1024.) as u64
        })
        .map(|(i, _)| i as u32)
        .unwrap_or(0);
    let mut p2 = at(2.0);
    p2.selected = Some(sel_ix);
    p2.ideas = Some(super::scene::IdeaParams {
        text_of: &|_| None,
        selected: None,
        max_expanded: 4,
        max_discs: 96,
        max_labels: 12,
        max_edges: 256,
    });
    let base_us = avg_us(20, || {
        let mut q = at(2.0);
        q.selected = Some(sel_ix);
        std::hint::black_box(with_ideas.frame(&q));
    });
    let ideas_us = avg_us(20, || {
        std::hint::black_box(with_ideas.frame(&p2));
    });
    let fi = with_ideas.frame(&p2);
    println!(
        "graph 2k frame prep with ideas (dev): zoom 2.0 selected: {ideas_us:.0} us vs {base_us:.0} us without ({} discs, {} idea lines)",
        fi.ideas.len(),
        fi.idea_edges.len()
    );
    assert!(
        ideas_us < base_us + 8_000.,
        "the ring pass stays inside the 8 ms frame budget: {ideas_us:.0} us vs {base_us:.0} us"
    );

    let (rig, vcx) = rig(cx, 2000);
    // near zoom, where the semantic labels are on: the case G5 changes
    let fitted = rig.cells.cam.get().expect("fitted");
    rig.cells.cam.set(Some(Camera { zoom: 1., ..fitted }));
    // warm the atlas and the line cache with one drag, then let it settle
    let drag = |vcx: &mut gpui::VisualTestContext, moves: usize, step: f32| {
        vcx.simulate_mouse_down(
            point(px(600.), px(400.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        for i in 1..=moves {
            vcx.simulate_mouse_move(
                point(px(600. + i as f32 * step), px(400.)),
                MouseButton::Left,
                Modifiers::none(),
            );
            vcx.run_until_parked();
        }
        vcx.simulate_mouse_up(
            point(px(600. + moves as f32 * step), px(400.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        vcx.executor()
            .advance_clock(super::canvas::SETTLE + std::time::Duration::from_millis(50));
        vcx.run_until_parked();
    };
    drag(vcx, 10, 2.);

    let measure = |vcx: &mut gpui::VisualTestContext| {
        PAINT_SAMPLES.with(|s| s.borrow_mut().clear());
        let moves = 60;
        drag(vcx, moves, -2.);
        let mut ms: Vec<f64> = PAINT_SAMPLES
            .with(|s| std::mem::take(&mut *s.borrow_mut()))
            .into_iter()
            .map(|ns| ns as f64 / 1e6)
            .collect();
        assert!(ms.len() >= moves, "{} paints", ms.len());
        (
            pct(&mut ms, 50.),
            pct(&mut ms, 95.),
            pct(&mut ms, 100.),
            ms.len(),
        )
    };
    let (p50, p95, max, painted) = measure(vcx);
    super::scene::baseline_frame(true);
    let (old_p50, old_p95, old_max, old_painted) = measure(vcx);
    super::scene::baseline_frame(false);
    println!(
        "graph 2k pan at zoom 1.0 (dev profile): G5 canvas paint p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms over {painted} paints; before G5 p50 {old_p50:.2} ms, p95 {old_p95:.2} ms, max {old_max:.2} ms over {old_painted} paints"
    );
    assert!(fit_us < 200_000. && near_us < 300_000. && p95 < 50.);
}

/// Runs one settle at `cam` and prints what each frame cost: the canvas paint (the frame's preparation
/// included), the frame preparation alone, the line group stroked and binned, and the instance records a custom
/// primitive would build instead. Leaves the clock at the last settle frame, for its line probe.
fn measure_settle(
    rig: &Rig,
    vcx: &mut gpui::VisualTestContext,
    scene: &Rc<Scene>,
    name: &str,
    cam: Camera,
    frames: u32,
    step: std::time::Duration,
) {
    use crate::design::motion;
    let wide = Params {
        line_margin: super::paint::PathCache::MARGIN,
        ..params(cam)
    };
    // frame preparation alone, as the canvas runs it each frame while the settle moves the notes
    let prep_us = avg_us(10, || {
        for i in 0..frames {
            motion::freeze(Some(step * i));
            std::hint::black_box(scene.frame(&wide));
        }
    }) / f64::from(frames);
    // the camera, then one paint at age 0 to warm the atlas and the line cache
    rig.cells.cam.set(Some(cam));
    motion::freeze(Some(std::time::Duration::ZERO));
    rig.canvas.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    // the frames the canvas paints: one per 16 ms step over the settle, then the rest frame
    let mut built_per_frame = Vec::new();
    let mut last_built = rig.canvas.read_with(vcx, |c, _| c.path_cache().built);
    let mut stats = None;
    let mut settle_frames = 0;
    let mut ms = Vec::new();
    for i in 0..=frames {
        motion::freeze(Some(step * i));
        PAINT_SAMPLES.with(|s| s.borrow_mut().clear());
        rig.canvas.update(vcx, |_, cx| cx.notify());
        vcx.run_until_parked();
        let (built, s) = rig
            .canvas
            .read_with(vcx, |c, _| (c.path_cache().built, c.stats));
        built_per_frame.push(built - last_built);
        last_built = built;
        stats = Some(s);
        // a step may paint more than once (a deferred notify): the step's cost is all of it
        let step_ms: f64 = PAINT_SAMPLES
            .with(|s| std::mem::take(&mut *s.borrow_mut()))
            .into_iter()
            .map(|ns| ns as f64 / 1e6)
            .sum();
        assert!(step_ms > 0., "no paint on settle step {i}");
        ms.push(step_ms);
        if scene.settling() {
            settle_frames += 1;
        }
    }
    let rest_ms = ms.pop().expect("the rest frame");
    let total: f64 = ms.iter().sum();
    let mut sorted = ms.clone();
    let stats = stats.expect("a frame was painted");
    println!(
        "graph 2k settle at {name} (dev profile): {settle_frames} frames + 1 rest over {:?}; canvas paint p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms, total {total:.1} ms; rest frame {rest_ms:.2} ms; scene.frame prep {prep_us:.0} us per frame; {} paths, {} quads, {} labels; line groups rebuilt over the settle {}",
        motion::settle_len(),
        pct(&mut sorted, 50.),
        pct(&mut sorted, 95.),
        pct(&mut sorted, 100.),
        stats.paths,
        stats.quads,
        stats.labels,
        built_per_frame.iter().sum::<usize>(),
    );
    assert!(sorted.iter().all(|m| *m > 0.));
    assert!(pct(&mut sorted, 100.) < 200.);

    // the last settle frame: its lines' CPU cost, and the instance records a custom primitive would build instead
    motion::freeze(Some(step * (frames - 1)));
    let last = Rc::new(scene.frame(&wide));
    let mut grouped: std::collections::HashMap<u8, Vec<&super::scene::DrawEdge>> =
        Default::default();
    for e in &last.edges {
        grouped.entry(e.style as u8).or_default().push(e);
    }
    let groups: Vec<_> = grouped.into_values().collect();
    let o = point(px(0.), px(0.));
    let mask = ContentMask {
        bounds: Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(800.))),
    };
    let mut tiles = 0usize;
    let line_us = avg_us(20, || {
        let mut n = 0usize;
        for es in &groups {
            let st = stroke_of(es[0].style, es[0].count);
            let offsets: &[f32] = if es[0].style == EdgeStyle::Tension {
                &[-1.75, 1.75]
            } else {
                &[0.]
            };
            for off in offsets {
                if let Some(p) = line_path(es, o, &st, *off) {
                    n += PaintedPath::new(p, 1., mask, Background::from(transparent_black()))
                        .tile_count();
                }
            }
        }
        std::hint::black_box(n);
    });
    for es in &groups {
        let st = stroke_of(es[0].style, es[0].count);
        if let Some(p) = line_path(es, o, &st, 0.) {
            tiles +=
                PaintedPath::new(p, 1., mask, Background::from(transparent_black())).tile_count();
        }
    }
    // what the renderer walks each frame for those paths: paints, curves and tiles appended to the instance arrays
    let paths: Vec<PaintedPath> = groups
        .iter()
        .flat_map(|es| {
            let st = stroke_of(es[0].style, es[0].count);
            let offsets: &[f32] = if es[0].style == EdgeStyle::Tension {
                &[-1.75, 1.75]
            } else {
                &[0.]
            };
            offsets.iter().filter_map(move |off| {
                line_path(es, o, &st, *off)
                    .map(|p| PaintedPath::new(p, 1., mask, Background::from(transparent_black())))
            })
        })
        .collect();
    let mut paints: Vec<gpui::PathPaint> = Vec::new();
    let mut curves: Vec<gpui::PathCurve> = Vec::new();
    let mut path_tiles: Vec<gpui::PathTile> = Vec::new();
    let append_us = avg_us(20, || {
        paints.clear();
        curves.clear();
        path_tiles.clear();
        for p in &paths {
            p.append_to(&mut paints, &mut curves, &mut path_tiles);
        }
        std::hint::black_box((curves.len(), path_tiles.len()));
    });
    let path_bytes = paints.len() * size_of::<gpui::PathPaint>()
        + curves.len() * size_of::<gpui::PathCurve>()
        + path_tiles.len() * size_of::<gpui::PathTile>();
    let mut nodes: Vec<[f32; 4]> = Vec::with_capacity(last.nodes.len());
    let mut edges: Vec<[f32; 6]> = Vec::with_capacity(last.edges.len());
    let inst_us = avg_us(100, || {
        nodes.clear();
        edges.clear();
        for n in &last.nodes {
            nodes.push([n.p[0], n.p[1], n.r, n.style as u8 as f32]);
        }
        for e in &last.edges {
            let w = stroke_of(e.style, e.count).width;
            edges.push([e.a[0], e.a[1], e.b[0], e.b[1], w, e.style as u8 as f32]);
        }
        std::hint::black_box((nodes.len(), edges.len()));
    });
    println!(
        "graph 2k settle at {name}: guard {}, {} nodes, {} edges ({} visible lines), {} labels; line geometry stroked and binned {line_us:.0} us per frame ({tiles} tiles), its path instances appended {append_us:.0} us ({path_bytes} bytes); instance records a custom primitive must build {inst_us:.1} us ({} bytes a frame)",
        last.guard,
        last.nodes.len(),
        last.edges.len(),
        last.lines,
        last.labels.len(),
        nodes.len() * 16 + edges.len() * 24,
    );
}

/// G1 (docs/plans/gpu-ui-ideas.html): what the Graph's layout settle costs the canvas at 2,000 notes, at the fit
/// view the Graph opens on (where this grid is above the hairball guard) and at zoom 1.0 where the lines and the
/// note labels are on. The scene moves as a layout landing does, so every frame rebuilds the frame and restrokes
/// every line. Wall clock, dev profile (an upper bound); the numbers go in PERFORMANCE.md, "G1 GPU graph settle".
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn settle_cost_for_2000_notes(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::freeze(Some(std::time::Duration::ZERO));
    let (prev, moved) = moved_grid_scene(2000, 1, 3);
    let scene = Rc::new(moved.settle_from(Some(&prev)));
    assert!(scene.settling(), "Playful is the test default");
    let (rig, vcx) = rig_with(cx, scene.clone());
    let fit = rig.cells.cam.get().expect("fitted");
    let step = std::time::Duration::from_millis(16);
    let frames = motion::settle_len().as_millis() as u32 / 16 + 1;
    measure_settle(&rig, vcx, &scene, "fit", fit, frames, step);
    measure_settle(
        &rig,
        vcx,
        &scene,
        "near zoom 1.0",
        Camera { zoom: 1., ..fit },
        frames,
        step,
    );
    motion::freeze(Some(motion::settle_len()));
    assert!(!scene.settling(), "the settle is over after 520 ms");
    motion::freeze(None);
}

/// G1: the heaviest picture the design allows at fit, just under the hairball guard: 2,000 notes and 2,770
/// visible lines, so every line is drawn and restroked each settle frame. The bench above is above the guard and
/// draws none at fit, so this is the case that decides the spike.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn settle_cost_at_fit_below_the_hairball_guard(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::freeze(Some(std::time::Duration::ZERO));
    let (prev, moved) = moved_grid_scene(2000, 3, 12);
    assert!(
        (2_500..3_000).contains(&moved.edges.len()),
        "{} lines, not just under the guard",
        moved.edges.len()
    );
    let scene = Rc::new(moved.settle_from(Some(&prev)));
    assert!(scene.settling(), "Playful is the test default");
    let (rig, vcx) = rig_with(cx, scene.clone());
    let fit = rig.cells.cam.get().expect("fitted");
    let step = std::time::Duration::from_millis(16);
    let frames = motion::settle_len().as_millis() as u32 / 16 + 1;
    measure_settle(
        &rig,
        vcx,
        &scene,
        "fit, just below the guard",
        fit,
        frames,
        step,
    );
    motion::freeze(Some(motion::settle_len()));
    assert!(!scene.settling(), "the settle is over after 520 ms");
    motion::freeze(None);
}
