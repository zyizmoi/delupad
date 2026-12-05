//! The Graph canvas as a view of its own (Zed's pattern: a heavy, fast-changing surface is an `Entity` that notifies
//! itself, see vendor/zed/crates/editor and its `EditorElement`). Pan, zoom and hover notify this entity only; the
//! Workspace hears of a pick, an edge peek or a click, through the [Sink]. It also keeps what a frame costs:
//!
//! - the last [Frame], reused while nothing it depends on changed (the Workspace redrawing for another reason, a
//!   toast, a hover on the side panel);
//! - the line paths ([PathCache]), moved on a pan with `Path::transformed` instead of stroked again;
//! - the shaped labels (in [paint]), by text.
//!
//! Idle stays at 0 fps: a frame is asked for only while a layout settles or a hover fades.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use delu_graph::EdgeId;
use gpui::*;

use super::HoverFade;
use super::atoms::{c, mono};
use super::paint::{self, Detail, PaintStats, PathCache, View};
use super::scene::{Camera, Depth, Frame, Params, PathMark, Scene, hit_area, hit_edge, hit_node};
use crate::app::Workspace;
use crate::delu_theme::Token;
use web_time::Instant;

/// What the canvas tells the Workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Out {
    /// The pointer is on a line (or left it): the peek card.
    Peek(Option<u32>),
    /// A click that was not a drag: the note, area disc or line under it.
    Click {
        node: Option<u32>,
        area: Option<u32>,
        edge: Option<u32>,
    },
    /// The hairball guard changed with the last frame: the status strip says "Showing area links only".
    Guard,
}

pub(crate) type Sink = Rc<dyn Fn(Out, &mut App)>;

/// How long after the last drag step, wheel or pinch the view counts as moving. Then one more frame draws the whole
/// picture (dashed lines, tiles, every label).
pub(crate) const SETTLE: std::time::Duration = std::time::Duration::from_millis(160);

/// A camera flying to a place (G5): the zoom buttons, Fit, an area opening or a recentre. At Playful it is a spring
/// over [`crate::design::motion::CAMERA`], at Gentle an ease over `SHORT`, and Off sets the camera at once. A pan,
/// a wheel and a pinch are the finger's own and stay direct. Zed's `AnimationElement` is the same contract (frames
/// only while it runs, a static end state with none: `vendor/zed/crates/gpui/src/elements/animation.rs`); this view
/// is the canvas entity, so it asks its own window directly (`Window::request_animation_frame`).
#[derive(Clone, Copy)]
struct CameraMove {
    from: Camera,
    to: Camera,
    at: Instant,
    dur: std::time::Duration,
    spring: bool,
}

/// How a camera move plays now: None is Off (the OS reduced-motion setting, and later the Settings Off preset),
/// Some(spring) is Playful's camera spring, the ease is Gentle. The motion-v2 presets land in `motion::level`; until
/// then this reads the two bits the module already has.
fn camera_motion() -> Option<(std::time::Duration, bool)> {
    use crate::design::motion as m;
    #[cfg(test)]
    if FORCE_OFF.with(std::cell::Cell::get) {
        return None;
    }
    if m::os_reduced() {
        None
    } else if m::full() {
        Some((m::CAMERA, true))
    } else {
        Some((m::SHORT, false))
    }
}

#[cfg(test)]
thread_local! {
    /// The tests' Off preset (thread-local, so a parallel test's level is untouched).
    static FORCE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: make camera moves land at once, as Off does (the OS reduced-motion setting).
#[cfg(test)]
pub(crate) fn force_camera_off(on: bool) {
    FORCE_OFF.with(|o| o.set(on));
}

/// A camera part way along a move: the zoom is interpolated exponentially, so doubling and halving read at the same
/// speed (as in Maps and Figma).
fn camera_at(from: Camera, to: Camera, t: f32) -> Camera {
    Camera {
        x: from.x + (to.x - from.x) * t,
        y: from.y + (to.y - from.y) * t,
        zoom: (from.zoom.ln() + (to.zoom.ln() - from.zoom.ln()) * t)
            .exp()
            .clamp(Camera::MIN, Camera::MAX),
    }
}

/// State the Workspace and the canvas both read: the camera and the last frame.
#[derive(Clone, Default)]
pub(crate) struct Cells {
    pub(crate) cam: Rc<Cell<Option<Camera>>>,
    pub(crate) frame: Rc<RefCell<Option<Rc<Frame>>>>,
    pub(crate) origin: Rc<Cell<[f32; 2]>>,
    pub(crate) size: Rc<Cell<[f32; 2]>>,
    /// The user panned or zoomed: a new layout no longer refits the view.
    pub(crate) touched: Rc<Cell<bool>>,
    /// The camera the last frame drew, as `Camera::to_rel` of that frame's layout. A model change
    /// clears `cam` when the user never moved it (so the next frame refits), but what was on
    /// screen stays here for the history to keep.
    pub(crate) shown: Rc<Cell<Option<[f32; 3]>>>,
}

/// What the Workspace hands the canvas on every draw.
#[derive(Clone)]
pub(crate) struct Input {
    pub(crate) scene: Rc<Scene>,
    pub(crate) selected: Option<u32>,
    pub(crate) depth: u8,
    pub(crate) mask: u16,
    pub(crate) show_all: bool,
    pub(crate) touch: bool,
    pub(crate) path: Option<PathMark>,
    /// A relation being drawn in: its id and how far along (0 to 1).
    pub(crate) draw: Option<(EdgeId, f32)>,
    /// The notes the scope button keeps in full ink (its number changes with the set), if it narrows them.
    pub(crate) scope: Option<(u64, Rc<HashSet<u32>>)>,
    /// Something moves (a path being drawn, a line drawing in): the canvas asks for frames until it is whole.
    pub(crate) animate: bool,
    /// An overlay (the phone's library drawer) is open: the canvas keeps its camera, whatever its size does.
    pub(crate) hold: bool,
}

/// Everything a frame depends on. Equal keys draw the same frame.
#[derive(Clone, PartialEq)]
struct Key {
    /// The scene's own number: an address would be reused by a later scene.
    scene: u64,
    selected: Option<u32>,
    depth: u8,
    mask: u16,
    show_all: bool,
    touch: bool,
    path: Option<PathMark>,
    draw: Option<(EdgeId, u32)>,
    scope: u64,
    cam: [u32; 3],
    size: [u32; 2],
    hover: (Option<u32>, u32),
    settle: u32,
    /// The depth planes (G5): a frame while a camera moves is a different picture.
    planes: Depth,
}

impl Key {
    /// What the lines' geometry depends on: all but where the camera is (a pan), how far a line is drawn in and how far
    /// the others have faded. A zoom changes `cam[2]`, so it is kept.
    fn epoch(&self) -> Self {
        let mut k = self.clone();
        k.cam = [0, 0, self.cam[2]];
        k.draw = k.draw.map(|(id, _)| (id, 0));
        k.hover.1 = 0;
        // the planes move the notes and labels on screen, not the line geometry: a pan keeps its cached paths
        k.planes = Depth::default();
        k
    }
}

// Renders and paints counted per thread, for the tests.
#[cfg(test)]
thread_local! {
    pub(crate) static COUNTS: Cell<(u32, u32, u32)> = const { Cell::new((0, 0, 0)) };
}

#[cfg(test)]
thread_local! {
    /// Time spent in the canvas's paint, nanoseconds.
    pub(crate) static PAINT_NS: Cell<u64> = const { Cell::new(0) };
    /// Each paint's time since the samples were last taken, nanoseconds (the frame-cost benchmarks).
    pub(crate) static PAINT_SAMPLES: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

pub(crate) struct GraphCanvas {
    sink: Sink,
    /// The Workspace the input is read from when this renders (None in tests, which set `input` themselves).
    ws: Option<WeakEntity<Workspace>>,
    _follow: Option<Subscription>,
    pub(crate) input: Option<Input>,
    cells: Cells,
    drag: Option<([f32; 2], Camera, bool)>,
    hover: HoverFade,
    hover_edge: Option<u32>,
    /// The camera this canvas fitted, and the size it fitted it to.
    fitted: Option<(Camera, [f32; 2])>,
    paths: PathCache,
    /// The view moved within [SETTLE]: frames draw less ([Detail]).
    moving: bool,
    /// Ends the motion; replaced by each step, so only the last one fires.
    settle: Option<Task<()>>,
    /// The zoom of the last paint, to tell a zoom step from a pan step.
    zoom_bits: u32,
    /// A camera move in flight (G5); None at rest, so the stored camera costs nothing.
    camera_move: Option<CameraMove>,
    /// The depth planes of the last wheel, pinch or drag step (G5), gone on the settle frame.
    depth: Option<Depth>,
    /// What the last paint drew.
    pub(crate) stats: PaintStats,
    epoch: Option<Key>,
    guard: bool,
    last: Option<(Key, Rc<Frame>)>,
    focus: Option<((u64, u32, u8, u16), Rc<HashSet<u32>>)>,
    near: Option<((u64, u32, u16), Rc<HashSet<u32>>)>,
    /// Tests: stroke the lines again on every paint, as before the cache.
    #[cfg(test)]
    pub(crate) uncached: bool,
}

impl GraphCanvas {
    pub(crate) fn new(sink: Sink, cells: Cells) -> Self {
        Self {
            sink,
            ws: None,
            _follow: None,
            input: None,
            cells,
            drag: None,
            hover: HoverFade::default(),
            hover_edge: None,
            fitted: None,
            paths: PathCache::default(),
            moving: false,
            settle: None,
            zoom_bits: 0,
            camera_move: None,
            depth: None,
            stats: PaintStats::default(),
            epoch: None,
            guard: false,
            last: None,
            focus: None,
            near: None,
            #[cfg(test)]
            uncached: false,
        }
    }

    /// Follows the Workspace: it renders again when the Workspace notifies (a filter, a pick, a zoom button, a Back
    /// restore), and reads its input from it then. A pan or hover notifies this view alone.
    pub(crate) fn follow(&mut self, ws: &Entity<Workspace>, cx: &mut Context<Self>) {
        self.ws = Some(ws.downgrade());
        self._follow = Some(cx.observe(ws, |_, _, cx| cx.notify()));
    }

    /// Tests and the web QA probe: the labels of the frame this canvas last painted — what is
    /// drawn, not what was asked for. Empty before the first paint.
    #[cfg(any(test, all(target_family = "wasm", feature = "debug-api")))]
    pub(crate) fn painted_labels(&self) -> Vec<String> {
        self.last
            .as_ref()
            .map(|(_, f)| f.labels.iter().map(|l| l.text.clone()).collect())
            .unwrap_or_default()
    }

    /// The web QA probe: the node indexes the last painted frame drew (folded areas are
    /// `u32::MAX - area`).
    #[cfg(all(target_family = "wasm", feature = "debug-api"))]
    pub(crate) fn painted_nodes(&self) -> Vec<u32> {
        self.last
            .as_ref()
            .map(|(_, f)| f.nodes.iter().map(|n| n.ix).collect())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn path_cache(&self) -> &PathCache {
        &self.paths
    }

    /// The view moved: draw lighter frames until [SETTLE] passes without a step, then once more in full. (Devtools
    /// `FDL_BASELINE` keeps the full detail always, to measure against.)
    fn moved(&mut self, cx: &mut Context<Self>) {
        if crate::devtools::baseline() {
            return;
        }
        self.moving = true;
        self.settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |t, cx| {
                t.moving = false;
                t.settle = None;
                // G5: the depth planes belong to the move, and the settle frame is the exact picture; a line group
                // built during a zoom carries its planes' offset, so it is stroked once more here
                t.depth = None;
                t.paths.clear();
                cx.notify();
            });
        }));
    }

    #[cfg(test)]
    pub(crate) fn is_moving(&self) -> bool {
        self.moving
    }

    #[cfg(test)]
    pub(crate) fn is_flying(&self) -> bool {
        self.camera_move.is_some()
    }

    /// Whether a direct step (a wheel, a pinch, a drag) carries the depth planes: Playful only (G5: Gentle has no
    /// parallax, Off is a flat camera).
    fn depth_planes() -> bool {
        crate::design::motion::full() && !crate::design::motion::os_reduced()
    }

    /// Starts the depth planes from this step; None when they do not play.
    fn depth_step(&self, d: Depth) -> Option<Depth> {
        Self::depth_planes().then_some(d)
    }

    /// The depth planes of the last direct step; the settle clears them, so the settle frame is exact.
    fn depth_now(&self) -> Depth {
        self.depth.unwrap_or_default()
    }

    /// The depth planes for this frame: a camera move's remaining travel, else the last step's, until the settle
    /// clears them. Zero at rest.
    fn camera_depth(&self, cam: Camera, size: [f32; 2]) -> Depth {
        if !Self::depth_planes() {
            return Depth::default();
        }
        match self.camera_move {
            Some(m) => Depth {
                anchor: [size[0] / 2., size[1] / 2.],
                zoom: m.to.zoom / cam.zoom - 1.,
                pan: [(m.to.x - cam.x) * cam.zoom, (m.to.y - cam.y) * cam.zoom],
            },
            None => self.depth_now(),
        }
    }

    /// Works out this frame of a camera move (G5). The camera is stored each frame, so a retarget starts from what is
    /// on screen; when the move ends the final camera is drawn once more in full and no frame is asked for.
    fn step_camera(&mut self, window: &mut Window) {
        let Some(m) = self.camera_move else {
            return;
        };
        if camera_motion().is_none() {
            // Off arrived mid-move: land at once
            self.cells.cam.set(Some(m.to));
            self.camera_move = None;
            self.moving = false;
            self.depth = None;
            return;
        }
        let t = crate::design::motion::since(m.at).as_secs_f32() / m.dur.as_secs_f32();
        if t >= 1. {
            self.cells.cam.set(Some(m.to));
            self.camera_move = None;
            self.moving = false;
            self.depth = None;
            self.paths.clear();
            return;
        }
        let e = if m.spring {
            crate::design::motion::spring_camera(t)
        } else {
            crate::design::motion::ease_move(t)
        };
        self.cells.cam.set(Some(camera_at(m.from, m.to, e)));
        self.moving = true;
        window.request_animation_frame();
    }

    /// Flies the camera to `to` (G5): the zoom buttons, Fit, an area opening, a recentre. A second call retargets from
    /// where the camera is now, so nothing queues. Off sets it at once; the stored camera is all that is kept after.
    pub(crate) fn move_camera(&mut self, to: Camera, cx: &mut Context<Self>) {
        self.depth = None;
        self.settle = None;
        let from = self.cells.cam.get().unwrap_or(to);
        let same = (from.x - to.x).abs() < 0.01
            && (from.y - to.y).abs() < 0.01
            && (from.zoom / to.zoom - 1.).abs() < 1e-4;
        if same {
            self.camera_move = None;
            self.moving = false;
            cx.notify();
            return;
        }
        match camera_motion() {
            None => {
                self.cells.cam.set(Some(to));
                self.camera_move = None;
                self.moving = false;
            }
            Some((dur, spring)) => {
                self.camera_move = Some(CameraMove {
                    from,
                    to,
                    at: crate::design::motion::now(),
                    dur,
                    spring,
                });
                self.moving = true;
            }
        }
        cx.notify();
    }

    /// Fits the whole graph again, as the Fit button and a fresh layout do, but as a camera move (G5).
    pub(crate) fn fit_camera(&mut self, cx: &mut Context<Self>) {
        let Some(scene) = self.input.as_ref().map(|i| i.scene.clone()) else {
            self.cells.cam.set(None);
            cx.notify();
            return;
        };
        let size = self.cells.size.get();
        let to = scene.fit(size, 72.);
        self.fitted = Some((to, size));
        self.move_camera(to, cx);
    }

    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        let o = self.cells.origin.get();
        [f32::from(p.x) - o[0], f32::from(p.y) - o[1]]
    }

    fn touch(&self) -> bool {
        self.input.as_ref().is_some_and(|i| i.touch)
    }

    /// Zooms by `f` about the canvas point `at` (the centre when None).
    pub(crate) fn zoom(&mut self, f: f32, at: Option<[f32; 2]>, cx: &mut Context<Self>) {
        let Some(cam) = self.cells.cam.get() else {
            return;
        };
        let size = self.cells.size.get();
        let at = at.unwrap_or([size[0] / 2., size[1] / 2.]);
        self.cells.touched.set(true);
        let next = cam.zoom_at(f, at, size);
        self.cells.cam.set(Some(next));
        // G5: a wheel or pinch carries the depth planes, and it takes the camera back from any move in flight
        self.camera_move = None;
        self.depth = self.depth_step(Depth {
            anchor: at,
            zoom: next.zoom / cam.zoom - 1.,
            pan: [0., 0.],
        });
        self.moved(cx);
        cx.notify();
    }

    /// Forgets a drag in progress (the camera was set from outside, e.g. by Back) and any camera move.
    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
        self.camera_move = None;
        self.depth = None;
    }

    pub(crate) fn pointer_down(&mut self, at: [f32; 2]) {
        self.camera_move = None;
        if let Some(cam) = self.cells.cam.get() {
            self.drag = Some((at, cam, false));
        }
    }

    pub(crate) fn pointer_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let at = [f32::from(pos.x), f32::from(pos.y)];
        if let Some((start, cam, moved)) = self.drag {
            let (dx, dy) = (at[0] - start[0], at[1] - start[1]);
            if moved || dx.abs() + dy.abs() > 3. {
                self.cells.touched.set(true);
                self.cells.cam.set(Some(Camera {
                    x: cam.x - dx / cam.zoom,
                    y: cam.y - dy / cam.zoom,
                    zoom: cam.zoom,
                }));
                // G5: the line and label planes trail the notes by a few px while the finger moves
                self.depth = self.depth_step(Depth {
                    anchor: [0., 0.],
                    zoom: 0.,
                    pan: [dx, dy],
                });
                self.drag = Some((start, cam, true));
                // the pan notifies this view only; GPUI coalesces the notifies of many events into one draw
                self.moved(cx);
                cx.notify();
            }
            return;
        }
        let l = self.local(pos);
        let (over, hit) = {
            let f = self.cells.frame.borrow();
            let Some(f) = f.as_ref() else { return };
            let node = hit_node(f, l, 8.);
            let edge = if hit_node(f, l, 12.).is_some() {
                None
            } else {
                hit_edge(f, l, 5.)
            };
            (node.filter(|_| !self.touch()), edge)
        };
        // a note under the pointer: the others fade to a faint ink (not while one is selected)
        if self.hover.set(over) {
            cx.notify();
        }
        if hit != self.hover_edge {
            self.hover_edge = hit;
            (self.sink)(Out::Peek(hit), cx);
        }
    }

    pub(crate) fn pointer_up(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((_, _, moved)) = self.drag.take() else {
            return;
        };
        if moved {
            return;
        }
        let l = self.local(pos);
        let slop = if self.touch() { 24. } else { 12. };
        let out = {
            let f = self.cells.frame.borrow();
            let Some(f) = f.as_ref() else { return };
            Out::Click {
                node: hit_node(f, l, slop),
                area: hit_area(f, l),
                edge: hit_edge(f, l, 6.),
            }
        };
        (self.sink)(out, cx);
    }

    fn paint(&mut self, b: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        let began = std::time::Instant::now();
        self.paint_inner(b, window, cx);
        #[cfg(test)]
        {
            let ns = began.elapsed().as_nanos() as u64;
            PAINT_NS.with(|n| n.set(n.get() + ns));
            PAINT_SAMPLES.with(|s| s.borrow_mut().push(ns));
        }
    }

    fn paint_inner(&mut self, b: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(inp) = self.input.clone() else {
            return;
        };
        let size = [f32::from(b.size.width), f32::from(b.size.height)];
        self.cells.size.set(size);
        let origin = [f32::from(b.origin.x), f32::from(b.origin.y)];
        self.cells.origin.set(origin);
        let scene = inp.scene.clone();
        // a camera this canvas fitted, and never moved since, follows the canvas's size (a window made a phone's)
        if let (Some(cur), Some((fitted, at))) = (self.cells.cam.get(), self.fitted)
            && cur == fitted
            && at != size
            && !inp.hold
        {
            self.cells.cam.set(None);
        }
        let cam = self.cells.cam.get().unwrap_or_else(|| {
            // The design frames (desktop-graph-10, desktop-graph-2000) open at "fit": the whole
            // library in view, the current note highlighted. A big library reads as area discs
            // there, and the current note's area is the one that is open. Opening zoomed on the
            // note left the rest far off screen ("I don't see the graph").
            let cam = scene.fit(size, 72.);
            self.cells.cam.set(Some(cam));
            self.fitted = Some((cam, size));
            cam
        });
        self.cells.shown.set(Some(cam.to_rel(scene.bounds)));
        let sid = scene.id;
        let level = self.hover.level();
        let hover_node = self.hover.node().filter(|_| inp.selected.is_none());
        let planes = self.camera_depth(cam, size);
        let key = Key {
            scene: sid,
            selected: inp.selected,
            depth: inp.depth,
            mask: inp.mask,
            show_all: inp.show_all,
            touch: inp.touch,
            path: inp.path.clone().filter(|m| !m.nodes.is_empty()),
            draw: inp.draw.as_ref().map(|(id, t)| (id.clone(), t.to_bits())),
            scope: inp.scope.as_ref().map_or(0, |s| s.0),
            cam: [cam.x.to_bits(), cam.y.to_bits(), cam.zoom.to_bits()],
            size: [size[0].to_bits(), size[1].to_bits()],
            hover: (hover_node, level.to_bits()),
            settle: scene.settle_bits(),
            planes,
        };
        let frame = match &self.last {
            Some((k, f)) if *k == key => f.clone(),
            _ => {
                let focus = inp.selected.map(|s| {
                    let fk = (sid, s, inp.depth, inp.mask);
                    match &self.focus {
                        Some((k, set)) if *k == fk => set.clone(),
                        _ => {
                            let set = Rc::new(scene.neighbourhood(s, inp.depth, inp.mask));
                            self.focus = Some((fk, set.clone()));
                            set
                        }
                    }
                });
                let near = hover_node.map(|h| {
                    let nk = (sid, h, inp.mask);
                    match &self.near {
                        Some((k, set)) if *k == nk => set.clone(),
                        _ => {
                            let set = Rc::new(scene.neighbourhood(h, 1, inp.mask));
                            self.near = Some((nk, set.clone()));
                            set
                        }
                    }
                });
                let p = Params {
                    line_margin: PathCache::MARGIN,
                    cam,
                    size,
                    mask: inp.mask,
                    selected: inp.selected,
                    focus: focus.as_deref(),
                    scope: inp.scope.as_ref().map(|s| &*s.1),
                    path: key.path.as_ref(),
                    show_all: inp.show_all,
                    touch: inp.touch,
                    hover: near.as_deref().map(|s| (s, level)),
                    draw: inp.draw.as_ref().map(|(id, t)| (id, *t)),
                    depth: planes,
                };
                let f = Rc::new(scene.frame(&p));
                self.last = Some((key.clone(), f.clone()));
                f
            }
        };
        // the lines are stroked again when their geometry (not their place) changed
        let epoch = key.epoch();
        if self.epoch.as_ref() != Some(&epoch) || self.guard != frame.guard {
            self.paths.clear();
            self.epoch = Some(epoch);
            if self.guard != frame.guard {
                self.guard = frame.guard;
                // the strip reads it; told after this paint, not during it
                let sink = self.sink.clone();
                cx.defer(move |cx| sink(Out::Guard, cx));
            }
        }
        #[cfg(test)]
        if self.uncached {
            self.paths.clear();
        }
        window.paint_quad(fill(b, c(Token::Paper)));
        let view = View {
            cam: [cam.x, cam.y],
            zoom: cam.zoom,
            size,
            origin,
        };
        let detail = match (self.moving, self.zoom_bits == cam.zoom.to_bits()) {
            (false, _) => Detail::Full,
            (true, true) => Detail::Pan,
            // a camera move keeps the semantic labels: they are what the move is for (G5)
            (true, false) if self.camera_move.is_some() => Detail::Camera,
            (true, false) => Detail::Zoom,
        };
        self.zoom_bits = cam.zoom.to_bits();
        self.stats =
            paint::paint_frame_cached(&frame, b.origin, view, &mut self.paths, detail, window, cx);
        *self.cells.frame.borrow_mut() = Some(frame);
        #[cfg(test)]
        COUNTS.with(|k| k.set((k.get().0, k.get().1 + 1, k.get().2)));
    }
}

impl Render for GraphCanvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        COUNTS.with(|k| k.set((k.get().0 + 1, k.get().1, k.get().2)));
        self.step_camera(window);
        if let Some(ws) = self.ws.as_ref().and_then(WeakEntity::upgrade) {
            self.input = ws.update(cx, |w, wcx| w.gx_input(wcx));
        }
        // frames only while something moves: a layout settling, a hover fading, a path or a line drawing in
        if self
            .input
            .as_ref()
            .is_some_and(|i| i.animate || i.scene.settling())
            || self.hover.moving()
            || self.camera_move.is_some()
        {
            window.request_animation_frame();
        }
        let pct = self
            .cells
            .cam
            .get()
            .map_or(100, |c| (c.zoom * 100.).round() as i32);
        let this = cx.entity();
        div()
            .id("gx-canvas")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(c(Token::Paper))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, cx| this.update(cx, |t, cx| t.paint(b, window, cx)),
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .right(px(16.))
                    .bottom(px(120.))
                    .w(px(34.))
                    .text_center()
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(format!("{pct}%")),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, ev: &MouseDownEvent, _, _| {
                    t.pointer_down([f32::from(ev.position.x), f32::from(ev.position.y)]);
                }),
            )
            .on_mouse_move(
                cx.listener(|t, ev: &MouseMoveEvent, _, cx| t.pointer_move(ev.position, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|t, ev: &MouseUpEvent, _, cx| t.pointer_up(ev.position, cx)),
            )
            // two-finger scroll and the mouse wheel: scrolling up zooms in, about the pointer
            .on_scroll(cx.listener(|t, ev: &ScrollEvent, _, cx| {
                let dy = match ev.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(l) => l.y * Camera::WHEEL_NOTCH,
                };
                let at = t.local(ev.position);
                let fine = ev.modifiers.control || ev.modifiers.platform;
                t.zoom(Camera::wheel_factor(dy, fine), Some(at), cx);
            }))
            // a trackpad pinch (macOS magnify, Android two fingers), about the pointer
            .on_pinch(cx.listener(|t, ev: &PinchEvent, _, cx| {
                let at = t.local(ev.position);
                t.zoom(Camera::pinch_factor(ev.delta), Some(at), cx);
            }))
    }
}
