//! The Graph canvas as a view of its own (Zed's pattern: a heavy, fast-changing surface is an `Entity` that notifies
//! itself, see zed:crates/editor and its `EditorElement`). Pan, zoom and hover notify this entity only; the
//! Workspace hears of a pick, an edge peek or a click, through the [Sink]. It also keeps what a frame costs:
//!
//! - the last [Frame], reused while nothing it depends on changed (the Workspace redrawing for another reason, a
//!   toast, a hover on the side panel);
//! - the line paths ([PathCache]), moved on a pan with `Path::transformed` instead of stroked again;
//! - the shaped labels (in [paint]), by text.
//!
//! Idle stays at 0 fps: a frame is asked for only while a layout settles or a hover fades.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::HoverFade;
use super::atoms::{c, mono};
use super::card::{CardText, CardTexts};
use super::excerpts::{self, Entry, Excerpts};
use super::from_page::{FromPage, Turn, names_at};
use super::paint::{self, Detail, PaintStats, PathCache, View};
use super::scene::{
    Camera, CardParams, Depth, ExcerptParams, ExcerptReady, Frame, PAGE_ZOOM, Params, PathMark,
    Scene, hit_area, hit_edge, hit_excerpt, hit_idea, hit_node,
};
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::motion;

/// What the canvas tells the Workspace.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Out {
    /// The pointer is on a line (or left it): the peek card.
    Peek(Option<u32>),
    /// A click that was not a drag: the note, area disc or line under it.
    Click {
        node: Option<u32>,
        area: Option<u32>,
        edge: Option<u32>,
        /// The idea disc under the click, when one was hit instead of its note.
        idea: Option<delu_graph::IdeaId>,
    },
    /// The hairball guard changed with the last frame: the status strip says "Showing area links only".
    Guard,
    /// Slice 4: the zoom reached the landing trigger on `node` (zoom at
    /// [`super::scene::LAND_ZOOM`] or the card covering 85% of the canvas);
    /// open it, remembering the camera from before the card zoom.
    LandCard {
        node: u32,
        pre_cam: Option<[f32; 3]>,
        /// The idea the card landed on, when the zoom focus was inside its ring.
        idea: Option<delu_graph::IdeaId>,
    },
}

pub(crate) type Sink = Rc<dyn Fn(Out, &mut App)>;

/// How long after the last drag step, wheel or pinch the view counts as moving. Then one more frame draws the whole
/// picture (dashed lines, tiles, every label).
pub(crate) const SETTLE: std::time::Duration = std::time::Duration::from_millis(160);

/// The first `max_bytes` of `s`, cut on a char boundary (the live head of a note).
fn head_text(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    s[..end].to_owned()
}

// Tests: make camera moves land at once, as Off does (the OS reduced-motion setting), without touching the
// thread-global level a parallel test may read.
#[cfg(test)]
thread_local! {
    static FORCE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: make camera moves land at once.
#[cfg(test)]
pub(crate) fn force_camera_off(on: bool) {
    FORCE_OFF.with(|o| o.set(on));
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
    /// Show in graph (gx_show_in_graph): the first camera is on `selected` and what is around it
    /// ([`Scene::around`]), not on the whole graph (item 20).
    pub(crate) centre_selected: bool,
    pub(crate) depth: u8,
    pub(crate) mask: u16,
    pub(crate) show_all: bool,
    pub(crate) touch: bool,
    pub(crate) path: Option<PathMark>,
    /// The notes the scope button keeps in full ink (its number changes with the set), if it narrows them.
    pub(crate) scope: Option<(u64, Rc<HashSet<u32>>)>,
    /// Something moves (a path being drawn, a line drawing in): the canvas asks for frames until it is whole.
    pub(crate) animate: bool,
    /// An overlay (the phone's library drawer) is open: the canvas keeps its camera, whatever its size does.
    pub(crate) hold: bool,
    /// The first-open card stands over the canvas' top-left: a fit keeps clear of it (F03).
    pub(crate) onboarding: bool,
    /// "First lines when zoomed in" (graph-zoom slice 1): excerpt boxes past the close
    /// zoom, read on this device only.
    pub(crate) excerpts: bool,
    /// Idea rings inside expanded notes (slice 6): the preference, and the selected idea.
    pub(crate) idea_nodes: bool,
    pub(crate) selected_idea: Option<delu_graph::IdeaId>,
    /// The library folder excerpt reads come from; `None` reads nothing.
    pub(crate) root: Option<PathBuf>,
    /// Note paths whose cached excerpt went stale since the last draw.
    pub(crate) excerpt_drops: Vec<String>,
    /// Canvas-local y of the editor pane's top (slice 4 landing geometry):
    /// below the Graph's chips row the canvas starts lower than the note page
    /// will, so the page rect starts up by the chips row's height.
    pub(crate) page_dy: f32,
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
    scope: u64,
    cam: [u32; 3],
    size: [u32; 2],
    hover: (Option<u32>, u32),
    settle: u32,
    /// The depth planes (G5): a frame while a camera moves is a different picture.
    planes: Depth,
    /// The first-open card stands over the canvas: labels declutter around it (F03).
    card: bool,
    /// Excerpts (slice 1): the cache version and the late-fade bucket.
    excerpts: (u64, u32),
    /// The zoom card's sticky target path (slice 3), when the stage is on.
    zoom_card: Option<String>,
    /// The selected idea (slice 6): its ring restyles, so the frame differs.
    selected_idea: Option<delu_graph::IdeaId>,
    /// The zoom focus (slice 7): the card's idea target depends on it.
    zoom_focus: [u32; 2],
}

impl Key {
    /// What the lines' geometry depends on: all but where the camera is (a pan), how far
    /// the others have faded. A zoom changes `cam[2]`, so it is kept.
    fn epoch(&self) -> Self {
        let mut k = self.clone();
        k.cam = [0, 0, self.cam[2]];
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

/// A camera move the app asked for (an area picked, Focus, a zoom button): where it began, where it
/// goes, and when it started. The canvas eases the camera between them (motion-v2 §3.2).
#[derive(Clone, Copy)]
struct CamMove {
    from: Camera,
    to: Camera,
    at: web_time::Instant,
    dur: std::time::Duration,
    /// `spring_camera` at Playful; `ease_move` at Gentle.
    spring: bool,
}

pub(crate) struct GraphCanvas {
    sink: Sink,
    /// The Workspace the input is read from when this renders (None in tests, which set `input` themselves).
    ws: Option<WeakEntity<Workspace>>,
    _follow: Option<Subscription>,
    pub(crate) input: Option<Input>,
    cells: Cells,
    drag: Option<([f32; 2], Camera, bool)>,
    /// An eased camera move in flight; a pan or zoom by the user cancels it.
    cam_move: Option<CamMove>,
    hover: HoverFade,
    hover_edge: Option<u32>,
    /// The camera this canvas fitted, and the size it fitted it to.
    fitted: Option<(Camera, [f32; 2])>,
    /// That fit left room for the first-open card.
    fitted_by_card: bool,
    paths: PathCache,
    /// The view moved within [SETTLE]: frames draw less ([Detail]).
    moving: bool,
    /// Ends the motion; replaced by each step, so only the last one fires.
    settle: Option<Task<()>>,
    /// The zoom of the last paint, to tell a zoom step from a pan step.
    zoom_bits: u32,
    /// The depth planes of the last wheel, pinch or drag step (G5), gone on the settle frame.
    depth: Option<Depth>,
    /// The Connections page this canvas is coming from, and how far it is (0 to 1).
    from_page: Option<(Rc<FromPage>, f32)>,
    /// What the last paint drew.
    pub(crate) stats: PaintStats,
    epoch: Option<Key>,
    guard: bool,
    last: Option<(Key, Rc<Frame>)>,
    focus: Option<((u64, u32, u8, u16), Rc<HashSet<u32>>)>,
    near: Option<((u64, u32, u16), Rc<HashSet<u32>>)>,
    /// Close-zoom excerpts (slice 1): the cache and its in-flight reads. Dropped when
    /// the Graph closes; saves and moves drop single entries through the input.
    excerpts: Excerpts,
    /// Idea-label texts (slice 6): full note text by key for the current scene,
    /// read on this device for expanded notes only; cleared on scene change.
    idea_texts: std::cell::RefCell<HashMap<delu_graph::NoteKey, String>>,
    idea_text_scene: u64,
    excerpt_tasks: Vec<(u64, Task<()>)>,
    excerpt_seq: u64,
    /// Zoom card (slice 3): note texts, in-flight reads, the sticky target path,
    /// its shaped text, and the last zoom focus.
    card_texts: CardTexts,
    card_tasks: Vec<(u64, Task<()>)>,
    card_seq: u64,
    card_key: Option<String>,
    /// The latched zoom-card idea per note (slice 7, review S7-2): stays the card's
    /// idea until the zoom falls under PAGE_ZOOM, like `card_key` for the note.
    card_idea: Option<(String, delu_graph::IdeaId)>,
    card_shaped: Option<((String, Option<(u32, u32)>), Rc<CardText>)>,
    zoom_focus: Option<[f32; 2]>,
    #[cfg(test)]
    card_painted: bool,
    /// The camera from just before the zoom crossed [`PAGE_ZOOM`] (slice 4):
    /// where landing's history entry and the reverse leaving return to.
    pre_card_cam: Option<Camera>,
    /// A landing was already told for this zoom-in (cleared under PAGE_ZOOM).
    land_told: bool,
    /// THROWAWAY spike (slice 2 gate): shaped card text + sweep start. Dev-seed/test only.
    #[cfg(any(test, feature = "dev-seed"))]
    spike_cache: Option<(
        super::card_spike::SpikeText,
        super::card_spike::SpikeText,
        bool,
    )>,
    #[cfg(any(test, feature = "dev-seed"))]
    spike_started: Option<web_time::Instant>,
    #[cfg(test)]
    spike_static: Option<f32>,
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
            cam_move: None,
            hover: HoverFade::default(),
            hover_edge: None,
            fitted: None,
            fitted_by_card: false,
            paths: PathCache::default(),
            moving: false,
            settle: None,
            zoom_bits: 0,
            depth: None,
            from_page: None,
            stats: PaintStats::default(),
            epoch: None,
            guard: false,
            last: None,
            focus: None,
            near: None,
            excerpts: Excerpts::default(),
            idea_texts: std::cell::RefCell::new(HashMap::new()),
            idea_text_scene: 0,
            excerpt_tasks: Vec::new(),
            excerpt_seq: 0,
            card_texts: CardTexts::default(),
            card_tasks: Vec::new(),
            card_seq: 0,
            card_key: None,
            card_idea: None,
            card_shaped: None,
            zoom_focus: None,
            #[cfg(test)]
            card_painted: false,
            pre_card_cam: None,
            land_told: false,
            #[cfg(any(test, feature = "dev-seed"))]
            spike_cache: None,
            #[cfg(any(test, feature = "dev-seed"))]
            spike_started: None,
            #[cfg(test)]
            spike_static: None,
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

    /// Draws the Graph on its way from a Connections page: `t` of the way there, 0 the page and 1
    /// the Graph. The caller moves `t`, in either direction; below 1 the pointer does nothing here.
    fn set_from_page(&mut self, from: Option<Rc<FromPage>>, t: f32, cx: &mut Context<Self>) {
        let t = if t.is_finite() { t.clamp(0., 1.) } else { 1. };
        let same = match (&self.from_page, &from) {
            (Some((old, at)), Some(new)) => {
                let page = Rc::ptr_eq(old, new);
                if page && *at == t {
                    return;
                }
                page
            }
            (None, None) => return,
            (_, new) => new.is_none(),
        };
        if !same {
            // which lines are the page's is part of the kept paths, and not of their keys
            self.paths.clear();
        }
        if t < 1. {
            self.drag = None;
        }
        self.from_page = from.map(|page| (page, t));
        cx.notify();
    }

    /// It is on its way from a page.
    fn coming(&self) -> bool {
        self.from_page.as_ref().is_some_and(|(_, t)| *t < 1.)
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

    /// Tests and the web QA probe: the excerpt lines of the frame this canvas last
    /// painted (empty before the first paint, or when none were placed).
    #[cfg(any(test, all(target_family = "wasm", feature = "debug-api")))]
    pub(crate) fn painted_excerpts(&self) -> Vec<String> {
        self.last
            .as_ref()
            .map(|(_, f)| {
                f.labels
                    .iter()
                    .filter(|l| l.style == super::scene::LabelStyle::Excerpt)
                    .map(|l| l.text.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Drops every cached excerpt (the Graph closed): nothing is held after it.
    pub(crate) fn clear_excerpts(&mut self) {
        self.excerpts.clear();
    }

    /// THROWAWAY (slice 2 gate): whether the card spike sweeps its scale by itself
    /// (web `?cardspike`, Android dev-seed). Never in release builds.
    #[cfg(any(test, feature = "dev-seed"))]
    fn spike_auto(&self) -> bool {
        #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
        {
            if super::card_spike::static_query_scale().is_some() {
                return false;
            }
            if crate::web::query_flag("cardspike") {
                return true;
            }
        }
        #[cfg(all(feature = "dev-seed", target_os = "android"))]
        {
            return true;
        }
        false
    }

    /// THROWAWAY: the spike's scale this frame, if it is showing. Only when a test
    /// pins it, the web `?cardspike` query asks, or an Android dev-seed build runs:
    /// zoom alone never shows it (a canvas test or dev-seed run at close zoom used
    /// to paint the spike unasked). `None` in release builds, which do not compile
    /// this at all.
    #[cfg(any(test, feature = "dev-seed"))]
    fn spike_scale(&mut self, _zoom: f32) -> Option<f32> {
        #[cfg(test)]
        if let Some(s) = self.spike_static {
            return Some(s);
        }
        #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
        if let Some(s) = super::card_spike::static_query_scale() {
            return Some(s);
        }
        if self.spike_auto() {
            let start = *self.spike_started.get_or_insert_with(crate::clock::now);
            let t = (crate::design::motion::since(start).as_secs_f32() % 12.) / 12.;
            return Some(0.35 + 0.65 * t);
        }
        None
    }

    /// THROWAWAY: tests pin the spike at one scale (frame/atlas/idle measures).
    #[cfg(test)]
    pub(crate) fn set_spike_static(&mut self, scale: Option<f32>) {
        self.spike_static = scale;
    }

    /// THROWAWAY: paints the spike card over the graph frame (Latin, or CJK under
    /// `?cjk` on the web), clipped to the canvas.
    #[cfg(any(test, feature = "dev-seed"))]
    fn paint_spike(
        &mut self,
        b: Bounds<Pixels>,
        zoom: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scale) = self.spike_scale(zoom) else {
            return;
        };
        let dark = crate::theme::dark();
        if self
            .spike_cache
            .as_ref()
            .is_none_or(|(_, _, prepared_dark)| *prepared_dark != dark)
        {
            let (latin, cjk) = super::card_spike::prepare(window);
            self.spike_cache = Some((latin, cjk, dark));
        }
        let cjk = {
            #[cfg(all(feature = "dev-seed", target_family = "wasm"))]
            {
                crate::web::query_flag("cjk")
            }
            #[cfg(not(all(feature = "dev-seed", target_family = "wasm")))]
            {
                false
            }
        };
        let (latin, cjk_text, _) = self.spike_cache.as_ref().expect("prepared above");
        let shown = if cjk { cjk_text } else { latin };
        let origin = point(
            (b.right() - px(664.)).max(b.origin.x + px(24.)),
            b.origin.y + px(24.),
        );
        super::card_spike::paint_card(shown, origin, scale, b, window, cx);
    }

    /// Slice 3: shapes the card target's text once it arrives and paints it over
    /// the card surface the frame drew. Dropped when the target changes or the
    /// zoom falls under `PAGE_ZOOM` (the caller clears both there).
    fn paint_zoom_card(
        &mut self,
        frame: &Frame,
        scene: &Scene,
        b: Bounds<Pixels>,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dc) = &frame.card else { return };
        // The text paints at full alpha from the first card frame; the mockup's
        // fade-in is the veil quad below, not a pop and not reshaped alpha.
        let Some(n) = scene.nodes.get(dc.node as usize) else {
            return;
        };
        let rel = n.key.as_str().to_owned();
        let shape_key = (rel.clone(), dc.idea.as_ref().map(|(_, r)| (r.start, r.end)));
        if self
            .card_shaped
            .as_ref()
            .is_none_or(|(k, _)| *k != shape_key)
        {
            let Some(super::card::Entry::Ready(md)) = self.card_texts.get(&rel) else {
                return;
            };
            let (col_w, _, _) = super::scene::card_metrics(size[0]);
            let (body, title_px, h2_px) = if size[0] < 600. {
                (17.5, 29., 21.)
            } else {
                (20., 38., 24.)
            };
            // Slice 7/S7-1: a card landed on an idea starts AT the idea (the title is
            // folded away as the mockup shows), so its passage is the first screen
            // and the selection quad below sits on it, not on the title lines.
            let md_slice: &str = match &dc.idea {
                Some((_, range)) => md.get(range.start as usize..).unwrap_or(md),
                None => md,
            };
            let shaped = super::card::CardText::shape(
                window,
                md_slice,
                if dc.idea.is_some() { "" } else { &n.title },
                col_w,
                body,
                title_px,
                h2_px,
            );
            self.card_shaped = Some((shape_key, Rc::new(shaped)));
        }
        let Some((_, text)) = self.card_shaped.clone() else {
            return;
        };
        let origin = point(
            b.origin.x + px(dc.text_origin[0]),
            b.origin.y + px(dc.text_origin[1]),
        );
        let bounds = Bounds::new(
            point(b.origin.x + px(dc.rect[0]), b.origin.y + px(dc.rect[1])),
            gpui::size(px(dc.rect[2] - dc.rect[0]), px(dc.rect[3] - dc.rect[1])),
        )
        .intersect(&b);
        if dc.idea.is_some() {
            // The idea's passage carries the selection colour in the card too
            // (mockup frame 7): a neutral --sel quad behind its first line,
            // exactly where landing will select it. Never pear (that is the
            // reader's highlight, not a selection).
            let (col_w, _, _) = super::scene::card_metrics(size[0]);
            let body = if size[0] < 600. { 17.5 } else { 20. };
            let h = body * 1.55 * dc.text_scale;
            let w = (col_w * dc.text_scale).min(f32::from(bounds.size.width));
            let q = Bounds::new(origin, gpui::size(px(w), px(h)));
            window.paint_quad(fill(q, c(Token::Sel)).corner_radii(px(3.)));
            let caret = Bounds::new(origin, gpui::size(px(2.), px(h)));
            window.paint_quad(fill(caret, c(Token::Ink)));
        }
        super::card::paint_card_text(&text, origin, dc.text_scale, bounds, window, cx);
        if dc.text_fade > 0. {
            // One quad over the card in the card's fill, at the veil's opacity:
            // the text fades in under it exactly as the mockup draws, with no
            // reshaping and no new glyphs.
            let veil = super::paint::lerp_hsla(c(Token::Ink3), c(Token::Raised), dc.fill_mix)
                .opacity(dc.text_fade);
            window.paint_quad(fill(bounds, veil).corner_radii(px(dc.radius)));
        }
        #[cfg(test)]
        {
            self.card_painted = true;
        }
    }

    /// THROWAWAY: frames are requested only while the spike sweeps (measurement mode).
    fn spike_sweeping(&self) -> bool {
        #[cfg(any(test, feature = "dev-seed"))]
        {
            self.spike_auto()
        }
        #[cfg(not(any(test, feature = "dev-seed")))]
        {
            false
        }
    }

    /// Tests: seed a ready excerpt with its lines already wrapped.
    #[cfg(test)]
    pub(crate) fn put_excerpt_for_test(&mut self, key: &str, lines: [String; 2]) {
        let text = lines.join(" ");
        self.excerpts.insert_read(
            key,
            Some(text),
            crate::clock::now() - std::time::Duration::from_secs(1),
        );
        if let Some(Entry::Ready { lines: slot, .. }) = self.excerpts.get_mut_entry(key) {
            *slot = Some(lines);
        }
    }

    /// Tests: seed a card text directly (the read is skipped).
    #[cfg(test)]
    pub(crate) fn put_card_for_test(&mut self, key: &str, md: &str) {
        self.card_texts.insert_read(key, Some(md.to_owned()));
    }

    /// Tests: whether the last paint drew the zoom card's text.
    #[cfg(test)]
    pub(crate) fn painted_card(&self) -> bool {
        self.card_painted
    }

    /// Test accessor (slice 7): the zoom card's first shaped line.
    #[cfg(test)]
    pub(crate) fn painted_card_first_line(&self) -> Option<String> {
        let ((_, _), text) = self.card_shaped.as_ref()?;
        text.first_line_text(1.0)
    }

    /// Test setter (slice 7): aim the zoom focus at a drawn idea disc.
    #[cfg(test)]
    pub(crate) fn set_zoom_focus_for_test(&mut self, p: [f32; 2]) {
        self.zoom_focus = Some(p);
    }
    /// Asks once for each wanted note not yet held: live text first when the note is
    /// open in the editor (its unsaved text, as `Workspace::reader_note` reads it),
    /// else the head of its file. The read and the excerpt run off the UI thread; the
    /// result lands on this entity and notifies once, and its fade is the only frame
    /// drawn without input.
    fn ask_excerpts(
        &mut self,
        wants: &[(String, String)],
        root: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        for (rel, title) in wants {
            if !self.excerpts.ask(rel) {
                continue;
            }
            let live = self.live_excerpt_text(rel, cx);
            let seq = self.excerpt_seq;
            self.excerpt_seq = self.excerpt_seq.wrapping_add(1);
            let rel_read = rel.clone();
            let title_read = title.clone();
            let root = root.clone();
            let task = cx.spawn(async move |this, cx| {
                let rel_bg = rel_read.clone();
                let text = cx
                    .background_executor()
                    .spawn(async move {
                        let md = match live {
                            Some(md) => Some(md),
                            None => root.and_then(|r| {
                                super::super::library::read_note_head(&r, &rel_bg, 4096)
                            }),
                        };
                        md.and_then(|md| {
                            delu_graph::excerpt(&md, &title_read, delu_graph::EXCERPT_CHARS)
                        })
                    })
                    .await;
                let _ = this.update(cx, |t, cx| {
                    t.excerpt_tasks.retain(|(id, _)| *id != seq);
                    t.excerpts.insert_read(&rel_read, text, crate::clock::now());
                    cx.notify();
                });
            });
            self.excerpt_tasks.push((seq, task));
        }
    }

    /// The open note's live Markdown head, when `rel` is the note in the editor.
    fn live_excerpt_text(&self, rel: &str, cx: &mut Context<Self>) -> Option<String> {
        let ws = self.ws.as_ref().and_then(WeakEntity::upgrade)?;
        let w = ws.read(cx);
        if w.reader.path.as_deref() != Some(rel) {
            return None;
        }
        let (_, md) = w.reader_note(cx)?;
        Some(head_text(&md, 4096))
    }

    /// Asks once for the card target's text (slice 3): live text first when the
    /// note is open in the editor, else the head of its file, read off the UI
    /// thread like an excerpt. Only the target is ever asked.
    fn ask_card(&mut self, rel: &str, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if !self.card_texts.ask(rel) {
            return;
        }
        let live = self.live_card_text(rel, cx);
        let seq = self.card_seq;
        self.card_seq = self.card_seq.wrapping_add(1);
        let rel_read = rel.to_owned();
        let task = cx.spawn(async move |this, cx| {
            let rel_bg = rel_read.clone();
            let text = cx
                .background_executor()
                .spawn(async move {
                    match live {
                        Some(md) => Some(md),
                        None => root.and_then(|r| {
                            super::super::library::read_note_head(
                                &r,
                                &rel_bg,
                                super::card::CARD_HEAD_BYTES,
                            )
                        }),
                    }
                })
                .await;
            let _ = this.update(cx, |t, cx| {
                t.card_tasks.retain(|(id, _)| *id != seq);
                t.card_texts.insert_read(&rel_read, text);
                cx.notify();
            });
        });
        self.card_tasks.push((seq, task));
    }

    /// The open note's live Markdown head, when `rel` is the note in the editor.
    fn live_card_text(&self, rel: &str, cx: &mut Context<Self>) -> Option<String> {
        let ws = self.ws.as_ref().and_then(WeakEntity::upgrade)?;
        let w = ws.read(cx);
        if w.reader.path.as_deref() != Some(rel) {
            return None;
        }
        let (_, md) = w.reader_note(cx)?;
        Some(head_text(&md, super::card::CARD_HEAD_BYTES))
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

    /// The camera on screen, for the debug API's graph probe (dev builds): what zoom a probe is looking at.
    #[cfg(all(target_family = "wasm", feature = "debug-api"))]
    pub(crate) fn camera(&self) -> Option<Camera> {
        self.cells.cam.get()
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
        self.cam_move.is_some()
    }

    /// Whether a direct step (a wheel, a pinch, a drag) carries the depth planes: Playful only (G5: Gentle has no
    /// parallax, Off is a flat camera).
    fn depth_planes() -> bool {
        motion::playful()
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
        match self.cam_move {
            Some(m) => Depth {
                anchor: [size[0] / 2., size[1] / 2.],
                zoom: m.to.zoom / cam.zoom - 1.,
                pan: [(m.to.x - cam.x) * cam.zoom, (m.to.y - cam.y) * cam.zoom],
            },
            None => self.depth_now(),
        }
    }

    /// Fits the whole graph again, as the Fit button and a fresh layout do, but as a camera move (G5).
    pub(crate) fn fit_camera(&mut self, cx: &mut Context<Self>) {
        let Some(scene) = self.input.as_ref().map(|i| i.scene.clone()) else {
            self.cells.cam.set(None);
            cx.notify();
            return;
        };
        let size = self.cells.size.get();
        let to = self.fit_for(&scene, size);
        self.fitted = Some((to, size));
        self.fitted_by_card = self.input.as_ref().is_some_and(|i| i.onboarding);
        self.ease_to(to, cx);
    }

    /// The fit for this canvas: around the first-open card while it stands (F03), the plain
    /// 72 px-margin fit otherwise. Below a usable size the card still overlays — it is
    /// dismissible, and squeezing the whole graph to a sliver would hide more than it saves.
    fn fit_for(&self, scene: &Scene, size: [f32; 2]) -> Camera {
        let card = self.input.as_ref().is_some_and(|i| i.onboarding);
        if card && size[0] >= 660. && size[1] >= 480. {
            // the card: left 20 + 320 wide, top 16, up to ~200 tall
            let usable = [364., 232., size[0] - 16., size[1] - 16.];
            scene.fit_in(size, usable)
        } else {
            scene.fit(size, 72.)
        }
    }

    /// The room for a note and what is around it: the pane with a margin, beside or under the
    /// first-open card while that stands, whichever leaves more.
    fn usable(&self, size: [f32; 2]) -> [f32; 4] {
        let [w, h] = size;
        let m = 46_f32.min(w / 8.).min(h / 8.);
        if !self.input.as_ref().is_some_and(|i| i.onboarding) || w < 660. || h < 480. {
            return [m, m, w - m, h - m];
        }
        if (w - 364.) * h > w * (h - 232.) {
            [364. + m, m, w - m, h - m]
        } else {
            [m, 232. + m, w - m, h - m]
        }
    }

    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        let o = self.cells.origin.get();
        [f32::from(p.x) - o[0], f32::from(p.y) - o[1]]
    }

    fn touch(&self) -> bool {
        self.input.as_ref().is_some_and(|i| i.touch)
    }

    /// Eases the camera to `to` rather than cutting there (design/motion.md, "Graph"; motion-v2
    /// §3.2): Playful springs it over `motion::CAMERA`, Gentle eases it on `ease_move` over
    /// `motion::SHORT`, Off cuts. A second move starts from where the camera is now, so nothing
    /// queues; the user's own pan or zoom cancels it.
    pub(crate) fn ease_to(&mut self, to: Camera, cx: &mut Context<Self>) {
        use crate::design::motion::{self, Level};
        self.depth = None;
        self.settle = None;
        let from = self.cells.cam.get().unwrap_or(to);
        #[cfg(test)]
        let off = FORCE_OFF.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let off = false;
        self.cam_move = if off {
            None
        } else {
            match motion::level() {
                Level::Off => None,
                Level::Gentle => Some(CamMove {
                    from,
                    to,
                    at: crate::clock::now(),
                    dur: motion::SHORT,
                    spring: false,
                }),
                Level::Playful => Some(CamMove {
                    from,
                    to,
                    at: crate::clock::now(),
                    dur: motion::CAMERA,
                    spring: true,
                }),
            }
        };
        if self.cam_move.is_none() {
            self.cells.cam.set(Some(to));
        }
        self.moving = self.cam_move.is_some();
        cx.notify();
    }

    /// Slice 4: plays the leaving growth in reverse after a zoom-landed note:
    /// the camera flies from `from` (the landing zoom centred on the note)
    /// back to the pre-zoom camera `to`, the sticky card shrinking into its
    /// dot as it goes. Motion Off cuts (ease_to lands on `to` at once).
    pub(crate) fn begin_reverse(
        &mut self,
        key: &str,
        from: Camera,
        to: Camera,
        cx: &mut Context<Self>,
    ) {
        self.card_key = Some(key.to_owned());
        self.land_told = true;
        self.pre_card_cam = None;
        self.fitted = None;
        self.cells.touched.set(true);
        self.cells.cam.set(Some(from));
        self.ease_to(to, cx);
    }

    /// Zooms by `f` about the canvas point `at` (the centre when None).
    pub(crate) fn zoom(&mut self, f: f32, at: Option<[f32; 2]>, cx: &mut Context<Self>) {
        if !f.is_finite() || f <= 0. || self.coming() {
            return;
        }
        let Some(cam) = self.cells.cam.get() else {
            return;
        };
        let size = self.cells.size.get();
        let at = at.unwrap_or([size[0] / 2., size[1] / 2.]);
        self.zoom_focus = Some(at);
        self.cam_move = None;
        self.cells.touched.set(true);
        let next = cam.zoom_at(f, at, size);
        if cam.zoom < PAGE_ZOOM && next.zoom >= PAGE_ZOOM {
            self.pre_card_cam = Some(cam);
        }
        self.cells.cam.set(Some(next));
        // G5: a wheel or pinch carries the depth planes; the user takes the camera back from any move in flight
        self.depth = self.depth_step(Depth {
            anchor: at,
            zoom: next.zoom / cam.zoom - 1.,
            pan: [0., 0.],
        });
        self.moved(cx);
        cx.notify();
    }

    /// Pans the camera by a finger's travel in this step: the point under the finger stays under it. A one-finger
    /// drag reaches a canvas as scroll events from GPUI's touch recognizer, not as mouse moves (its
    /// `ScrollSource::Touch` steps, and the platform's fling after the finger lifts:
    /// vendor/gpui/crates/gpui/src/gestures.rs). Idea-visualisation §7.2: one-finger drag pans the canvas.
    pub(crate) fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !dx.is_finite() || !dy.is_finite() || self.coming() {
            return;
        }
        if dx == 0. && dy == 0. {
            // the stream's own bookkeeping steps (a fling caught, a pinch taking over) move nothing
            return;
        }
        let Some(cam) = self.cells.cam.get() else {
            return;
        };
        // the user takes the camera back from any move in flight, as a press does
        self.cam_move = None;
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
        self.moved(cx);
        cx.notify();
    }

    /// Forgets a drag or an eased camera move in progress (the camera was set from outside, e.g. by
    /// Back). The camera itself is already the caller's.
    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
        self.cam_move = None;
        self.depth = None;
        self.moving = false;
    }

    /// Tells the Workspace `out` at the end of the effect cycle, never during this update: the
    /// Workspace answers some outs by updating this canvas (an area tap eases the camera here),
    /// and GPUI refuses an update on an entity already being updated. The Guard paint below told
    /// the same way; every out does now.
    fn tell(&self, out: Out, cx: &mut Context<Self>) {
        let sink = self.sink.clone();
        cx.defer(move |cx| sink(out, cx));
    }

    pub(crate) fn pointer_down(&mut self, at: [f32; 2]) {
        if self.coming() {
            return;
        }
        if self.cam_move.take().is_some() {
            // a click takes the camera where it is; the next drag is direct
            self.moving = false;
            self.depth = None;
        }
        if let Some(cam) = self.cells.cam.get() {
            self.drag = Some((at, cam, false));
        }
    }

    pub(crate) fn pointer_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.coming() {
            return;
        }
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
            self.tell(Out::Peek(hit), cx);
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
            let idea_hit = hit_idea(f, l, slop);
            Out::Click {
                // A disc tap selects its note too (the inspector lives under the
                // note's selection): the idea's note wins over any other hit.
                node: idea_hit
                    .as_ref()
                    .map(|(n, _)| *n)
                    .or_else(|| hit_node(f, l, slop))
                    .or_else(|| hit_excerpt(f, l)),
                area: hit_area(f, l),
                edge: hit_edge(f, l, 6.),
                idea: idea_hit.map(|(_, id)| id),
            }
        };
        self.tell(out, cx);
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
        if !inp.excerpt_drops.is_empty() {
            self.excerpts.apply_drops(&inp.excerpt_drops);
        }
        // Wrap arrivals now, with this window to measure with, before the frame key
        // is read: the version bump from the arrival already distinguishes the frame.
        self.excerpts.wrap_pending(window);
        let size = [f32::from(b.size.width), f32::from(b.size.height)];
        self.cells.size.set(size);
        let origin = [f32::from(b.origin.x), f32::from(b.origin.y)];
        self.cells.origin.set(origin);
        let scene = inp.scene.clone();
        // a camera this canvas fitted, and never moved since, follows the canvas's size (a window made a phone's)
        // and takes the first-open card's room when the card goes, as the Fit button would
        if let (Some(cur), Some((fitted, at))) = (self.cells.cam.get(), self.fitted)
            && cur == fitted
            && !inp.hold
        {
            if at != size {
                self.cells.cam.set(None);
            } else if self.fitted_by_card && !inp.onboarding {
                self.fitted_by_card = false;
                // a move that starts while painting gets no frames
                cx.on_next_frame(window, |c, _, cx| c.fit_camera(cx));
            }
        }
        // a camera asked to move eases there; it lands on the frame its time is up and asks for no more
        if let Some(m) = self.cam_move {
            let t = crate::design::motion::since(m.at).as_secs_f32() / m.dur.as_secs_f32();
            if t >= 1. {
                self.cells.cam.set(Some(m.to));
                self.cam_move = None;
                self.moving = false;
                self.depth = None;
                // a line group built while the camera flew carries its planes' offset: stroke it once more exactly
                self.paths.clear();
            } else {
                self.moving = true;
                let e = if m.spring {
                    crate::design::motion::spring_camera(t)
                } else {
                    crate::design::motion::ease_move(t)
                };
                let mix = |a: f32, b: f32| a + (b - a) * e;
                self.cells.cam.set(Some(Camera {
                    x: mix(m.from.x, m.to.x),
                    y: mix(m.from.y, m.to.y),
                    zoom: mix(m.from.zoom, m.to.zoom),
                }));
            }
        }
        let cam = self.cells.cam.get().unwrap_or_else(|| {
            // The design frames (desktop-graph-10, desktop-graph-2000) open at "fit": the whole
            // library in view, the current note highlighted. A big library reads as area discs
            // there, and the current note's area is the one that is open. Opening zoomed on the
            // note left the rest far off screen ("I don't see the graph").
            let fit = self.fit_for(&scene, size);
            // Show in graph (item 20) asked for its note: that note in the middle and clear of its
            // neighbours, instead of wherever the fit of them all leaves it.
            let cam = if inp.centre_selected {
                inp.selected
                    .map_or(fit, |ix| scene.around(ix, size, self.usable(size)))
            } else {
                fit
            };
            self.cells.cam.set(Some(cam));
            self.fitted = Some((cam, size));
            self.fitted_by_card = inp.onboarding && !inp.centre_selected;
            cam
        });
        // Show in graph (item 20): keep the asked-for note centred while the
        // layout settles (its first position is not its landed one), until the
        // person moves the camera themselves (touched) or a camera move flies.
        let cam = if inp.centre_selected && !self.cells.touched.get() && self.cam_move.is_none() {
            match inp.selected {
                Some(ix) => {
                    let cam = scene.around(ix, size, self.usable(size));
                    self.cells.cam.set(Some(cam));
                    self.fitted = Some((cam, size));
                    cam
                }
                None => cam,
            }
        } else {
            cam
        };
        if cam.zoom < PAGE_ZOOM {
            self.card_key = None;
            self.card_idea = None;
            self.card_shaped = None;
            self.land_told = false;
            self.pre_card_cam = None;
        }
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
            scope: inp.scope.as_ref().map_or(0, |s| s.0),
            cam: [cam.x.to_bits(), cam.y.to_bits(), cam.zoom.to_bits()],
            size: [size[0].to_bits(), size[1].to_bits()],
            hover: (hover_node, level.to_bits()),
            settle: scene.settle_bits(),
            planes,
            card: inp.onboarding,
            excerpts: (self.excerpts.version(), self.excerpts.fade_bucket()),
            zoom_card: (inp.excerpts && cam.zoom >= PAGE_ZOOM)
                .then(|| self.card_key.clone())
                .flatten(),
            selected_idea: inp.selected_idea.clone(),
            zoom_focus: self
                .zoom_focus
                .map_or([0, 0], |p| [p[0].to_bits(), p[1].to_bits()]),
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
                let (ready_map, unavail) = if inp.excerpts {
                    let mut ready_map: HashMap<u32, ExcerptReady> = HashMap::new();
                    let mut unavail: HashSet<u32> = HashSet::new();
                    for (key, entry) in self.excerpts.entries() {
                        let Some(node) = scene.by_path.get(key.as_str()) else {
                            continue;
                        };
                        match entry {
                            Entry::Ready {
                                lines: Some(lines),
                                at,
                                ..
                            } => {
                                ready_map.insert(
                                    *node,
                                    ExcerptReady {
                                        lines: Rc::new(lines.clone()),
                                        fade: excerpts::fade_of(*at),
                                    },
                                );
                            }
                            Entry::None => {
                                unavail.insert(*node);
                            }
                            _ => {}
                        }
                    }
                    (ready_map, unavail)
                } else {
                    (HashMap::new(), HashSet::new())
                };
                let ex_params = inp.excerpts.then_some(ExcerptParams {
                    ready: &ready_map,
                    unavailable: &unavail,
                    hover: hover_node,
                });
                if self.idea_text_scene != sid {
                    self.idea_text_scene = sid;
                    self.idea_texts.borrow_mut().clear();
                }
                let cache = &self.idea_texts;
                let root_c = inp.root.clone();
                let text_of = move |k: &delu_graph::NoteKey| -> Option<String> {
                    let root = root_c.as_ref()?;
                    let mut cache = cache.borrow_mut();
                    let hit = cache.get(k).cloned();
                    if let Some(t) = hit {
                        return Some(t);
                    }
                    let t = super::super::library::read_note(root, k.as_str()).unwrap_or_default();
                    if t.is_empty() {
                        return None;
                    }
                    cache.insert(k.clone(), t.clone());
                    Some(t)
                };
                let idea_params = if inp.idea_nodes {
                    let (max_expanded, max_discs, max_labels, max_edges) = if size[0] < 600. {
                        (1, 16, 1, 32)
                    } else if size[0] < 900. {
                        (1, 32, 4, 64)
                    } else {
                        (4, 96, 12, 256)
                    };
                    Some(super::scene::IdeaParams {
                        text_of: &text_of,
                        selected: inp.selected_idea.clone(),
                        max_expanded,
                        max_discs,
                        max_labels,
                        max_edges,
                    })
                } else {
                    None
                };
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
                    depth: planes,
                    // the card: left 20 + 320 wide, top 16 (52 under the notice), ~170 tall
                    card: inp.onboarding.then_some([0., 0., 352., 232.]),
                    excerpts: ex_params,
                    zoom_card: inp.excerpts.then(|| CardParams {
                        target: self
                            .card_key
                            .as_ref()
                            .and_then(|k| scene.by_path.get(k.as_str()).copied()),
                        focus: self.zoom_focus.unwrap_or([size[0] / 2., size[1] / 2.]),
                        page_dy: inp.page_dy,
                        idea: self
                            .card_idea
                            .as_ref()
                            .filter(|(rel, _)| self.card_key.as_deref() == Some(rel.as_str()))
                            .map(|(_, id)| id.clone()),
                    }),
                    ideas: idea_params,
                };
                let f = Rc::new(scene.frame(&p));
                self.last = Some((key.clone(), f.clone()));
                f
            }
        };
        // Reads only for nodes whose box passed the declutter (the frame's wants);
        // `ask` makes each one once per settled view.
        if inp.excerpts && !frame.excerpt_wants.is_empty() {
            let wants: Vec<(String, String)> = frame
                .excerpt_wants
                .iter()
                .filter_map(|&node| {
                    scene
                        .nodes
                        .get(node as usize)
                        .map(|n| (n.key.as_str().to_owned(), n.title.clone()))
                })
                .collect();
            let root = inp.root.clone();
            self.ask_excerpts(&wants, root, cx);
        }
        // The card's note (slice 3): the frame's target becomes the sticky pick,
        // and its text is asked for once.
        if inp.excerpts
            && let Some(dc) = &frame.card
            && let Some(n) = scene.nodes.get(dc.node as usize)
        {
            let rel = n.key.as_str().to_owned();
            if self.card_key.as_deref() != Some(rel.as_str()) {
                self.card_key = Some(rel.clone());
            }
            if let Some((id, _)) = &dc.idea {
                self.card_idea = Some((rel.clone(), id.clone()));
            }
            let root = inp.root.clone();
            self.ask_card(&rel, root, cx);
        }
        // Landing (slice 4): at the landing zoom, or when the card covers
        // 85% of the canvas, the note opens (Workspace answers through the
        // sink). Told once per zoom-in; cleared under PAGE_ZOOM above.
        if inp.excerpts
            && !self.land_told
            && let Some(dc) = &frame.card
        {
            let area = (dc.rect[2] - dc.rect[0]).max(0.) * (dc.rect[3] - dc.rect[1]).max(0.);
            if cam.zoom >= super::scene::LAND_ZOOM || area >= 0.85 * size[0] * size[1] {
                self.land_told = true;
                self.tell(
                    Out::LandCard {
                        node: dc.node,
                        pre_cam: self.pre_card_cam.map(|c| [c.x, c.y, c.zoom]),
                        idea: dc.idea.as_ref().map(|(id, _)| id.clone()),
                    },
                    cx,
                );
            }
        }
        // the lines are stroked again when their geometry (not their place) changed
        let epoch = key.epoch();
        if self.epoch.as_ref() != Some(&epoch) || self.guard != frame.guard {
            self.paths.clear();
            self.epoch = Some(epoch);
            if self.guard != frame.guard {
                self.guard = frame.guard;
                // the strip reads it; told after this paint, not during it
                self.tell(Out::Guard, cx);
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
            (true, false) if self.cam_move.is_some() => Detail::Camera,
            (true, false) => Detail::Zoom,
        };
        self.zoom_bits = cam.zoom.to_bits();
        let coming = self.from_page.as_ref().filter(|(_, t)| *t < 1.);
        let turn = coming.map(|(page, t)| {
            let phone = inp.touch && size[0] < 600.;
            let text = crate::themes::system_text_scale();
            let b = [origin[0], origin[1], size[0], size[1]];
            Turn::new(page, *t, &frame, &scene, b, text, phone)
        });
        let names = turn.as_ref().map_or(1., Turn::names);
        let room = coming.map_or(b, |(page, _)| {
            let [x, y, w, h] = page.pane.map(px);
            b.union(&Bounds::new(point(x, y), gpui::size(w, h)))
        });
        self.stats = window.with_content_mask(Some(ContentMask { bounds: room }), |window| {
            paint::paint_frame_cached(
                &frame,
                b.origin,
                view,
                &mut self.paths,
                detail,
                turn.as_ref(),
                window,
                cx,
            )
        });
        #[cfg(any(test, feature = "dev-seed"))]
        self.paint_spike(b, cam.zoom, window, cx);
        #[cfg(test)]
        {
            self.card_painted = false;
        }
        if inp.excerpts {
            window.with_element_opacity(Some(names), |window| {
                self.paint_zoom_card(&frame, &scene, b, size, window, cx);
            });
        }
        *self.cells.frame.borrow_mut() = Some(frame);
        #[cfg(test)]
        COUNTS.with(|k| k.set((k.get().0, k.get().1 + 1, k.get().2)));
    }
}

impl Render for GraphCanvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        COUNTS.with(|k| k.set((k.get().0 + 1, k.get().1, k.get().2)));
        if let Some(ws) = self.ws.as_ref().and_then(WeakEntity::upgrade) {
            let from = ws.read(cx).lines_turn.as_ref().and_then(|t| t.picture());
            let (page, t) = from.map_or((None, 1.), |(page, t)| (Some(page), t));
            self.set_from_page(page, t, cx);
            self.input = ws.update(cx, |w, wcx| w.gx_input(wcx));
        }
        // frames only while something moves: a layout settling, a camera easing, a hover fading, a
        // path or a line drawing in
        if self
            .input
            .as_ref()
            .is_some_and(|i| i.animate || i.scene.settling())
            || self.hover.moving()
            || self.cam_move.is_some()
            || self.excerpts.fading()
            || self.spike_sweeping()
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
            // on the way from a page its notes are over the whole pane
            .when(!self.coming(), |d| d.overflow_hidden())
            // A finger's pan follows both axes here: the Graph is a map, not a list, so its content stays under the
            // finger on a diagonal (GPUI's `free_touch_pan`; lists keep the recognizer's axis lock). The wheel and a
            // trackpad's scroll still zoom, in the handler below.
            .free_touch_pan()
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
                    .when_some(self.from_page.as_ref(), |d, (_, t)| d.opacity(names_at(*t)))
                    .debug_selector(|| "gx-zoom-pct".into())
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
            // a finger's one-finger drag (and the fling after it) pans; the mouse wheel and a trackpad's two-finger
            // scroll zoom. GPUI's touch recognizer reports both as scroll events; `ScrollSource` tells them apart.
            .on_scroll(cx.listener(|t, ev: &ScrollEvent, _, cx| {
                if ev.source == ScrollSource::Touch {
                    let (dx, dy) = match ev.delta {
                        ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                        // a touch platform that counts lines: 16 px a line, as the phone's swipes read them
                        ScrollDelta::Lines(l) => (l.x * 16., l.y * 16.),
                    };
                    t.pan_by(dx, dy, cx);
                    return;
                }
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

#[cfg(test)]
mod from_page_tests {
    use super::super::from_page::{FromPage, PageLine, PageNote};
    use super::super::perf_tests::grid_scene;
    use super::super::scene::{ALL_ON, Filter, Scene};
    // by name: GPUI's own `test` would hide the plain one
    use super::{COUNTS, Cells, GraphCanvas, Input, Sink};
    use gpui::prelude::*;
    use gpui::{
        Context, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, Window, div,
        point, px,
    };
    use std::cell::Cell;
    use std::rc::Rc;

    struct Host(Entity<GraphCanvas>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .w(px(1200.))
                .h(px(800.))
                .child(self.0.clone())
        }
    }

    fn input(scene: Rc<Scene>, selected: u32) -> Input {
        Input {
            scene,
            selected: Some(selected),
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
        }
    }

    /// On the way the pointer does nothing. At the end, and with the page let go, the picture is the
    /// usual one; and with no page there is no frame for it.
    #[gpui::test]
    fn a_page_turns_into_the_usual_picture(cx: &mut TestAppContext) {
        cx.update(|_| {
            crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        });
        let scene = Rc::new(grid_scene(60));
        let (a, b) = (scene.edges[0].a, scene.edges[0].b);
        let note = |ix: u32, held: bool| PageNote {
            key: scene.nodes[ix as usize].key.clone(),
            rect: [if held { 40. } else { 700. }, 60., 320., 260.],
            title: scene.nodes[ix as usize].title.clone(),
            held,
        };
        let (held, other) = (note(a, true), note(b, false));
        let page = Rc::new(FromPage {
            pane: [0., 0., 1200., 800.],
            lines: vec![PageLine {
                a: held.key.clone(),
                b: other.key.clone(),
                kind: Filter::Links,
                path: vec![[200., 100.], [500., 100.], [720., 180.]],
            }],
            notes: vec![held, other],
        });
        let cells = Cells::default();
        let sink: Sink = Rc::new(|_, _| {});
        let canvas = cx.new(|_| GraphCanvas::new(sink, cells.clone()));
        canvas.update(cx, |c, _| c.input = Some(input(scene.clone(), a)));
        let host = canvas.clone();
        let (_, vcx) = cx.add_window_view(move |_, _| Host(host));
        vcx.run_until_parked();
        let usual = canvas.read_with(vcx, |c, _| c.stats);
        let cam = cells.cam.get();
        let go = |vcx: &mut VisualTestContext, page: Option<Rc<FromPage>>, t: f32| {
            canvas.update(vcx, |c, cx| c.set_from_page(page, t, cx));
            vcx.run_until_parked();
            canvas.read_with(vcx, |c, _| c.stats)
        };

        COUNTS.with(|k| k.set((0, 0, 0)));
        go(vcx, None, 0.5);
        assert_eq!(COUNTS.with(Cell::get), (0, 0, 0), "no page, no frame");

        for t in [0., 0.3, 0.7, 0.99] {
            go(vcx, Some(page.clone()), t);
            vcx.simulate_mouse_down(
                point(px(600.), px(400.)),
                MouseButton::Left,
                Modifiers::none(),
            );
            vcx.simulate_mouse_move(
                point(px(660.), px(400.)),
                MouseButton::Left,
                Modifiers::none(),
            );
            vcx.simulate_mouse_up(
                point(px(660.), px(400.)),
                MouseButton::Left,
                Modifiers::none(),
            );
            vcx.run_until_parked();
            assert!(!cells.touched.get() && cells.cam.get() == cam, "at {t}");
        }
        assert_eq!(go(vcx, Some(page), 1.), usual);
        assert_eq!(go(vcx, None, 1.), usual);
    }
}
