use crate::app::Workspace;
use crate::store::Entry;
use crate::theme::{self, Theme};
use crate::tree_writes::{PendingMove, TreeWrite};
use crate::ui::{icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use rustc_hash::FxHashMap;
use std::{cell::Cell, collections::HashSet, rc::Rc};
use web_time::Instant;

const PITCH: f32 = crate::sidebar::ROW_H + crate::sidebar::ROW_GAP;
/// Whether clicking a folder open or shut animates (the drawer below): 外观 ›
/// 动画 › 丰富. Otherwise rows appear and go in the same frame. Lifting and
/// dropping an open folder keep their drawers either way.
fn animate_folding() -> bool {
    crate::settings::motion_high()
}
/// Where a row at tree depth `depth` is drawn: a top-level folder is a group heading at the left
/// edge, and what it holds starts there too (no indent for the heading's level).
fn vx(depth: usize) -> f32 {
    depth.saturating_sub(1) as f32 * crate::sidebar::INDENT
}
/// Room above every top-level folder's heading but the first, so the groups stand apart:
/// `g[s]` is what the headings before slot `s` add, and row `i` sits `g[i + 1]` further down.
fn group_gaps(rows: &[Row]) -> Vec<f32> {
    let mut acc = 0.;
    std::iter::once(0.)
        .chain(rows.iter().enumerate().map(|(i, r)| {
            if i > 0 && r.depth == 0 {
                acc += crate::sidebar::TOP_GAP;
            }
            acc
        }))
        .collect()
}

/// Where a top-level folder's heading dragged to `y` (its middle, in the list) goes among `rows`
/// (the others'): before the heading whose top is nearest, or after the last group.
fn top_slot(rows: &[Row], g: &[f32], y: f32) -> usize {
    // how far slot `i`'s middle (row `i`'s, as it stands with no slot open) is from `y`
    let off = |i: usize| {
        (i as f32 * PITCH + g[(i + 1).min(rows.len())] + crate::sidebar::ROW_H / 2. - y).abs()
    };
    rows.iter()
        .enumerate()
        .filter(|(_, r)| r.depth == 0)
        .map(|(i, _)| i)
        .chain([rows.len()])
        .min_by(|a, b| off(*a).total_cmp(&off(*b)))
        .unwrap_or(rows.len())
}

/// A row of the tree; its entry is shared with the cached rows (`RowCache`).
#[derive(Clone)]
struct Row {
    entry: Rc<Entry>,
    depth: usize,
}

/// The tree's rows, kept while the entries (`key`: their `generation`), order and
/// expanded folders stay as they were: building them
/// walks every entry, most of a frame in a vault of 15,000 notes.
#[derive(Default)]
struct RowCache {
    key: (u64, u64),
    order: Option<crate::folder_page::Order>,
    expanded: HashSet<String>,
    rows: Rc<Vec<Row>>,
    by_id: Rc<Vec<usize>>,
    parents: HashSet<String>,
}

/// A row whose middle a drop goes into: a plain folder. A document, one with child pages (#357)
/// too, only opens a slot before or after it (#418): dropping on a page reorders, never nests.
fn takes_drop(e: &Entry) -> bool {
    e.meta.folder.is_some() && e.note.is_none()
}

/// How deep a slot between `prev` and `next` sits, `desired` by the pointer's x: one under `prev`
/// only when it is a folder or its children are shown right below it (among a page's child pages).
fn slot_depth(prev: Option<&Row>, next: Option<&Row>, desired: usize) -> usize {
    let max = prev.map_or(0, |p| {
        p.depth + usize::from(takes_drop(&p.entry) || next.is_some_and(|n| n.depth > p.depth))
    });
    let min = next.map_or(0, |r| r.depth);
    desired.clamp(min.min(max), max)
}

/// Seconds a dragged row must rest on a collapsed folder before it opens.
const DWELL: f32 = 0.45;

/// A damped spring per axis; the layout uses (x, y, width), the drop wash (x, y, width, height).
#[derive(Clone, Copy)]
pub(crate) struct Spring<const N: usize = 3> {
    pub p: [f32; N],
    pub v: [f32; N],
    pub target: [f32; N],
    remainder: [f32; N],
}
impl<const N: usize> Spring<N> {
    pub(crate) fn new(p: [f32; N]) -> Self {
        Self::from_to(p, p)
    }
    pub(crate) fn from_to(p: [f32; N], target: [f32; N]) -> Self {
        Self {
            p,
            v: [0.; N],
            target,
            remainder: [0.; N],
        }
    }
    pub(crate) fn step(&mut self, dt: f32) -> bool {
        if self.p == self.target && self.v == [0.; N] {
            self.remainder = [0.; N];
            return false;
        }
        let mut moving = false;
        for i in 0..N {
            if self.p[i] == self.target[i] && self.v[i] == 0. {
                self.remainder[i] = 0.;
                continue;
            }
            // Integrate relative to the target. At a deep row's absolute y a substep can be
            // smaller than one float increment, leaving the spring requesting frames forever.
            let mut distance = (self.p[i] - self.target[i]) + self.remainder[i];
            for _ in 0..4 {
                self.v[i] += (-420. * distance - 31. * self.v[i]) * dt / 4.;
                distance += self.v[i] * dt / 4.;
            }
            self.p[i] = self.target[i] + distance;
            self.remainder[i] = distance - (self.p[i] - self.target[i]);
            if distance.abs() < 0.05 && self.v[i].abs() < 0.1 {
                self.p[i] = self.target[i];
                self.v[i] = 0.;
                self.remainder[i] = 0.;
            } else {
                moving = true;
            }
        }
        moving
    }
}

/// A scalar spring for opacities and scales: `k` stiffness, `c` damping
/// (critical at 2√k; below that it overshoots, which is what the pops want).
#[derive(Clone, Copy)]
pub(crate) struct Fade {
    pub p: f32,
    pub v: f32,
    pub to: f32,
    k: f32,
    c: f32,
}
impl Fade {
    pub(crate) const fn new(p: f32, k: f32, c: f32) -> Self {
        Self {
            p,
            v: 0.,
            to: p,
            k,
            c,
        }
    }
    pub(crate) fn from(mut self, p: f32, to: f32) -> Self {
        self.p = p;
        self.to = to;
        self.v = 0.;
        self
    }
    pub(crate) fn step(&mut self, dt: f32) -> bool {
        if self.p == self.to && self.v == 0. {
            return false;
        }
        for _ in 0..4 {
            self.v += (self.k * (self.to - self.p) - self.c * self.v) * dt / 4.;
            self.p += self.v * dt / 4.;
        }
        if (self.p - self.to).abs() < 0.002 && self.v.abs() < 0.02 {
            self.p = self.to;
            self.v = 0.;
            false
        } else {
            true
        }
    }
    pub(crate) fn unit(&self) -> f32 {
        self.p.clamp(0., 1.)
    }
}

const SHOW: Fade = Fade::new(1., 260., 30.);
const HOVER_IN: (f32, f32) = (1100., 66.);
const HOVER_OUT: (f32, f32) = (300., 35.);
/// The row the pointer just left for another one: gone in about 80 ms.
const HOVER_SWITCH: (f32, f32) = (2500., 100.);
pub(crate) const QUICK: Fade = Fade::new(0., 520., 46.);
const VANISH: Fade = Fade::new(0., 900., 60.);

/// Everything a row animates besides its place: entering, hover wash, the glow
/// after landing, the icon's bounce and the card it sinks back from.
#[derive(Clone, Copy)]
struct RowFx {
    show: Fade,
    hover: Fade,
    glow: Fade,
    pop: Fade,
    lift: Fade,
}
impl RowFx {
    fn new() -> Self {
        Self {
            show: SHOW,
            hover: Fade::new(0., HOVER_IN.0, HOVER_IN.1),
            glow: Fade::new(0., 22., 9.4),
            pop: Fade::new(1., 600., 15.),
            lift: Fade::new(0., 170., 26.),
        }
    }
    fn step(&mut self, dt: f32) -> bool {
        let mut m = false;
        for f in [
            &mut self.show,
            &mut self.hover,
            &mut self.glow,
            &mut self.pop,
            &mut self.lift,
        ] {
            m |= f.step(dt);
        }
        m
    }
}

/// A row that just left the list some other way than its folder closing (it was
/// deleted, or lifted with a dragged folder): it fades out where it stood.
struct Leaving {
    row: Row,
    pos: Spring,
    alpha: Fade,
}

/// A folder opening or closing, as one drawer: a clip under the folder's row
/// that grows or shrinks, its rows already in their final places inside, so
/// the edge reveals them in reading order and nothing ever overlaps. The rows
/// below ride on the edge. `folder: None`: the whole list as one drawer;
/// `anchor`: a lifted folder has no row on screen, so its drawer closes at
/// that row index instead (the slot the row left).
///
/// Timed, not sprung: the edge only travels the part of the drawer that can
/// be seen (the rest appears or goes at once), in a time that grows with that
/// distance — a couple of rows in 0.15 s, a screenful in 0.25 s — on an
/// ease-out, so it starts at once and stops without a crawl. Closing takes
/// four fifths of that. Reversing starts a new run from where the edge is.
struct Drawer {
    folder: Option<String>,
    rows: Vec<Row>,
    opening: bool,
    anchor: Option<usize>,
    h: f32,
    from: f32,
    t: f32,
    dur: Option<f32>,
    done: bool,
}
impl Drawer {
    fn new(
        folder: Option<String>,
        rows: Vec<Row>,
        opening: bool,
        anchor: Option<usize>,
        h: f32,
    ) -> Self {
        Self {
            folder,
            rows,
            opening,
            anchor,
            h,
            from: h,
            t: 0.,
            dur: None,
            done: false,
        }
    }
    /// One frame: `span` is how far the edge can travel on screen, `full` the drawer's whole height.
    fn step(&mut self, dt: f32, span: f32, full: f32) {
        let span = span.clamp(PITCH.min(full), full.max(0.));
        let goal = if self.opening { span } else { 0. };
        let dur = *self.dur.get_or_insert_with(|| {
            self.from = self.h.min(span);
            let open = (0.13 + 0.012 * (goal - self.from).abs() / PITCH).clamp(0.15, 0.25);
            if self.opening { open } else { open * 0.8 }
        });
        self.t += dt;
        let x = (self.t / dur).min(1.);
        self.h = self.from + (goal - self.from) * (1. - (1. - x).powi(3));
        if x >= 1. {
            self.done = true;
            if self.opening {
                self.h = full;
            }
        }
    }
}

/// The selection: drawn under its row, moving with it (folders opening, rows
/// making room in a drag). A click moves it to the new row at once; with
/// 动画 › 丰富 it glides there instead.
struct Pill {
    id: String,
    pos: Spring,
    travel: bool,
}

pub(crate) struct Drag {
    id: String,
    start: Point<Pixels>,
    at: Point<Pixels>,
    offset: Point<Pixels>,
    started: bool,
    excluded: HashSet<String>,
    index: usize,
    depth: usize,
    initial_depth: usize,
    parent: Option<String>,
    original_index: usize,
    original_depth: usize,
    hover: Option<(String, Instant)>,
    ghost: Spring,
    lift: Fade,
}

#[derive(Default)]
pub(crate) struct SidebarDrag {
    pub active: Option<Drag>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    measured_offset: Rc<Cell<Pixels>>,
    springs: FxHashMap<String, Spring>,
    last_frame: Option<Instant>,
    fx: FxHashMap<String, RowFx>,
    shown: Rc<Vec<Row>>,
    /// Width and hovered row when every row spring reached rest in the ordinary tree layout.
    settled: Option<(f32, Option<String>)>,
    leaving: FxHashMap<String, Leaving>,
    hovered: Option<String>,
    primed: bool,
    pill: Option<Pill>,
    zone: Option<(Spring<4>, Fade)>,
    slot: Option<(Spring, Fade)>,
    drawers: Vec<Drawer>,
    /// The folders open last frame, to notice one opening or closing.
    was_open: HashSet<String>,
    /// A dropped folder whose rows should open back out under it.
    reopen: Option<String>,
    /// The rename field fading in over its row.
    rename_fx: Option<(String, Fade)>,
    /// The press that is about to click a row landed on a folder's icon
    /// (its chevron), and whether ⌥ was down: that folds the whole subtree.
    pub icon_press: bool,
    pub icon_alt: bool,
    /// The tree's rows, and the folders with something in them (they get a chevron).
    rows: std::cell::RefCell<RowCache>,
    /// 置顶's rows, dragged into an order of their own (`pin_drag`).
    pub pins: crate::pin_drag::PinRows,
}

impl SidebarDrag {
    /// How far a row's hover has faded in (0–1): drives its wash and its buttons.
    pub(crate) fn reveal(&self, id: &str) -> f32 {
        self.fx.get(id).map_or(0., |f| f.hover.unit())
    }
    /// The folder icon's scale (rests at 1, bounces when kicked).
    pub(crate) fn pop(&self, id: &str) -> f32 {
        self.fx.get(id).map_or(1., |f| f.pop.p.max(0.5))
    }
    pub(crate) fn has_children(&self, id: &str) -> bool {
        self.rows.borrow().parents.contains(id)
    }
    /// How far the rename field on `id` has faded in (0–1).
    pub(crate) fn rename_in(&self, id: &str) -> f32 {
        self.rename_fx
            .as_ref()
            .filter(|(r, _)| r == id)
            .map_or(1., |(_, f)| f.unit())
    }
    pub(crate) fn kick(&mut self, id: &str, v: f32) {
        if let Some(f) = self.fx.get_mut(id) {
            f.pop.v += v;
            self.settled = None;
        }
    }
}

/// A row's face without its controls: the drag ghost and rows on their way out. Folders keep one glyph, open or not.
pub(crate) fn row_face(e: &Entry) -> Div {
    div()
        .h(px(crate::sidebar::ROW_H))
        .w_full()
        .pl(px(6.))
        .flex()
        .items_center()
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .map(|d| match &e.icon {
                    _ if e.meta.folder.is_some() && e.note.is_none() => {
                        d.child(icon("folder", crate::sidebar::ROW_ICON, Theme::icon()))
                    }
                    _ if e.meta.named_by_file() => d.child(icon(
                        crate::search::file_glyph(&e.meta),
                        crate::sidebar::ROW_ICON,
                        Theme::icon(),
                    )),
                    Some(em) => d.text_size(px(13.)).line_height(px(20.)).child(em.clone()),
                    None => d.child(icon("doc", crate::sidebar::ROW_ICON, Theme::icon())),
                }),
        )
        .child(
            div()
                .pl(px(9.))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(13.))
                .child(ui_text(crate::settings::display_title(&e.title))),
        )
}

pub(crate) fn faded(shadows: Vec<BoxShadow>, a: f32) -> Vec<BoxShadow> {
    shadows
        .into_iter()
        .map(|mut s| {
            s.color = s.color.opacity(a);
            s
        })
        .collect()
}

impl Workspace {
    /// The tree's rows as shown (folded folders' insides left out), each with its depth, for the
    /// keys (`tree_keys`).
    pub(crate) fn tree_rows(&self) -> Vec<(String, usize)> {
        self.drag_rows()
            .iter()
            .map(|r| (r.entry.id.clone(), r.depth))
            .collect()
    }
    /// Whether row `id` opens (a folder, a page with child pages).
    pub(crate) fn tree_opens(&self, id: &str) -> bool {
        self.folder_drag.has_children(id)
            || self
                .entries
                .iter()
                .any(|e| e.id == id && e.meta.folder.is_some())
    }
    /// Row `i`'s box in the window as last laid out, the list scrolled as it is now.
    pub(crate) fn tree_row_box(&self, i: usize) -> Option<Bounds<Pixels>> {
        let rows = self.drag_rows();
        let g = group_gaps(&rows);
        let b = self.folder_drag.bounds.get()?;
        let top = b.top()
            + (self.list_scroll.offset().y - self.folder_drag.measured_offset.get())
            + px(i as f32 * PITCH + g.get(i + 1).copied().unwrap_or(0.));
        Some(Bounds::new(
            point(b.left(), top),
            size(b.size.width, px(crate::sidebar::ROW_H)),
        ))
    }
    /// Scrolls the list so row `i` shows whole.
    pub(crate) fn tree_reveal(&mut self, i: usize) {
        let (Some(r), sb) = (self.tree_row_box(i), self.list_scroll.bounds()) else {
            return;
        };
        let mut o = self.list_scroll.offset();
        if r.top() < sb.top() {
            o.y += sb.top() - r.top();
        } else if r.bottom() > sb.bottom() {
            o.y -= r.bottom() - sb.bottom();
        } else {
            return;
        }
        self.list_scroll.set_offset(o);
    }

    fn drag_rows(&self) -> Rc<Vec<Row>> {
        let (key, order) = (self.list_key(), self.folder_page.order());
        let mut c = self.folder_drag.rows.borrow_mut();
        if c.key != key || c.order != Some(order) || c.expanded != self.expanded {
            c.rows = crate::tree::Tree::with_order(&self.entries, Some(order))
                .rows(|id| self.expanded.contains(id))
                .into_iter()
                .map(|(e, depth)| Row {
                    entry: Rc::new(crate::tree::face(e)),
                    depth,
                })
                .collect::<Vec<_>>()
                .into();
            // A folder's 正文 is its own row, not something inside it.
            let notes: HashSet<&str> = self
                .entries
                .iter()
                .filter_map(|e| e.note.as_deref())
                .collect();
            let parents = self
                .entries
                .iter()
                .filter(|e| !notes.contains(e.id.as_str()))
                .filter_map(|e| e.meta.parent.clone())
                .collect();
            let mut by_id: Vec<usize> = (0..c.rows.len()).collect();
            by_id.sort_by(|&a, &b| c.rows[a].entry.id.cmp(&c.rows[b].entry.id));
            *c = RowCache {
                by_id: by_id.into(),
                key,
                order: Some(order),
                expanded: self.expanded.clone(),
                rows: std::mem::take(&mut c.rows),
                parents,
            };
        }
        let Some(drag) = self.folder_drag.active.as_ref().filter(|d| d.started) else {
            return c.rows.clone();
        };
        Rc::new(
            c.rows
                .iter()
                .filter(|r| !drag.excluded.contains(&r.entry.id))
                .cloned()
                .collect(),
        )
    }

    pub(crate) fn arm_folder_drag(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        let rows = self.drag_rows();
        let Some(index) = rows.iter().position(|r| r.entry.id == id) else {
            return;
        };
        let Some(bounds) = self.folder_drag.bounds.get() else {
            return;
        };
        let Some(s) = self.folder_drag.springs.get(id) else {
            return;
        };
        let origin = bounds.origin + point(px(s.p[0]), px(s.p[1]));
        self.folder_drag.active = Some(Drag {
            id: id.to_string(),
            start: at,
            at,
            offset: at - origin,
            started: false,
            excluded: crate::tree::Tree::new(&self.entries)
                .subtree(id)
                .into_iter()
                .collect(),
            index,
            depth: rows[index].depth,
            initial_depth: rows[index].depth,
            parent: rows[index].entry.meta.parent.clone(),
            original_index: index,
            original_depth: rows[index].depth,
            hover: None,
            ghost: Spring::new([f32::from(origin.x), f32::from(origin.y), s.p[2]]),
            lift: Fade::new(0., 520., 24.),
        });
        cx.notify();
    }

    pub(crate) fn move_folder_drag(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.folder_drag.active.as_mut() else {
            return;
        };
        d.at = at;
        // A top-level folder's row moves among the others only (`project_folder_drop`), never into one; in 批量操作 not at all.
        let top = crate::shared_store::top_of_row(&d.id).is_some();
        if !d.started
            && (!top || (self.batch.is_none() && self.store.shown_tops().len() > 1))
            && (f32::from(at.x - d.start.x).hypot(f32::from(at.y - d.start.y)) >= 4.)
        {
            d.started = true;
            d.lift.to = 1.;
            self.folder_drag.icon_press = false;
            self.folder_drag.icon_alt = false;
            self.row_menu = None;
            self.create_menu = None;
            window.focus(&self.focus, cx);
        }
        self.project_folder_drop();
        cx.notify();
    }

    fn project_folder_drop(&mut self) {
        let Some(bounds) = self.folder_drag.bounds.get() else {
            return;
        };
        // Each frame calls this: the rows are only built while a row is dragged.
        if !self.folder_drag.active.as_ref().is_some_and(|d| d.started) {
            return;
        }
        let rows = self.drag_rows();
        let g = group_gaps(&rows);
        let Some(d) = self.folder_drag.active.as_mut().filter(|d| d.started) else {
            return;
        };
        let y = f32::from(d.at.y - d.offset.y - bounds.top()) + crate::sidebar::ROW_H / 2.;
        if crate::shared_store::top_of_row(&d.id).is_some() {
            // A top-level folder (its rows folded away under it): a slot before another's heading, or after the last.
            d.index = top_slot(&rows, &g, y);
            (d.depth, d.parent, d.hover) = (0, None, None);
            return;
        }
        // never out to the top-level folders' own level: what is moved stays inside one
        let desired = (d.initial_depth as i32
            + (f32::from(d.at.x - d.start.x) / crate::sidebar::INDENT).round() as i32)
            .max(1) as usize;
        // Hit the visible folder row with the pointer, including collapsed folders.
        // Accept immediately; the dwell timer only controls automatic expansion.
        let pointer_y = f32::from(d.at.y - bounds.top());
        let folder = rows.iter().enumerate().find(|(i, r)| {
            let top = self.folder_drag.springs.get(&r.entry.id).map_or(
                (*i + usize::from(*i >= d.index)) as f32 * PITCH + g[*i + 1],
                |s| s.p[1],
            );
            takes_drop(&r.entry)
                && pointer_y > top + 5.
                && pointer_y < top + 26.
                && f32::from(d.at.x - bounds.left()) >= vx(r.depth)
        });
        if let Some((i, r)) = folder {
            if d.hover.as_ref().is_none_or(|(id, _)| *id != r.entry.id) {
                d.hover = Some((r.entry.id.clone(), Instant::now()));
                d.initial_depth = r.depth + 1;
                d.start.x = d.at.x;
                // The folder notices the row: a small bounce as its lid opens.
                if let Some(f) = self.folder_drag.fx.get_mut(&r.entry.id) {
                    f.pop.v += 3.2;
                }
            }
            d.index = i + 1;
            d.depth = r.depth + 1;
            d.parent = Some(r.entry.id.clone());
            if d.hover
                .as_ref()
                .is_some_and(|(_, t)| t.elapsed().as_secs_f32() >= DWELL)
                && self.expanded.insert(r.entry.id.clone())
                && let Some(f) = self.folder_drag.fx.get_mut(&r.entry.id)
            {
                f.pop.v += 4.;
            }
            return;
        }
        let slot_y = d.index as f32 * PITCH + g[d.index.min(rows.len())];
        let in_slot = y >= slot_y && y <= slot_y + PITCH;
        d.hover = None;
        let index = if in_slot {
            d.index
        } else {
            rows.iter()
                .enumerate()
                .filter(|(i, _)| {
                    y > (*i + usize::from(*i >= d.index)) as f32 * PITCH
                        + g[*i + 1]
                        + crate::sidebar::ROW_H / 2.
                })
                .count()
        };
        let depth = slot_depth(
            index.checked_sub(1).and_then(|i| rows.get(i)),
            rows.get(index),
            desired,
        );
        let parent = if depth == 0 {
            None
        } else {
            rows[..index]
                .iter()
                .rev()
                .find(|r| r.depth + 1 == depth && r.entry.meta.folder.is_some())
                .map(|r| r.entry.id.clone())
        };
        d.index = index;
        d.depth = depth;
        d.parent = parent;
    }

    /// Where something dragged in from outside the tree lands at `at`: into the
    /// folder row under it (`takes_drop`), or a slot between rows (as a row being moved gets),
    /// beside the row below it.
    /// tree, not back in its own section.
    pub(crate) fn sidebar_target(
        &self,
        at: Point<Pixels>,
    ) -> Option<crate::sidebar_drop::SidebarDropAt> {
        use crate::sidebar_drop::SidebarDropAt;
        if !self.list_scroll.bounds().contains(&at) {
            return None;
        }
        let Some(b) = self.folder_drag.bounds.get() else {
            return Some(SidebarDropAt::top());
        };
        let rows = self.drag_rows();
        let y = f32::from(at.y - b.top());
        let g = group_gaps(&rows);
        // Below the tree: the end of 我的文档.
        if y > (rows.len() + 1) as f32 * PITCH + g[rows.len()] + 6. {
            return Some(SidebarDropAt {
                parent: None,
                slot: Some((rows.len(), 0)),
                before: None,
            });
        }
        // Rows where they stand with the open slot, as for a row being moved: the hit stays put while they make room.
        let cur = self.sidebar_drop.as_ref().and_then(|t| t.slot).map(|s| s.0);
        let top_of =
            |i: usize| (i + usize::from(cur.is_some_and(|c| i >= c))) as f32 * PITCH + g[i + 1];
        if let Some((_, r)) = rows
            .iter()
            .enumerate()
            .find(|(i, r)| takes_drop(&r.entry) && y > top_of(*i) + 5. && y < top_of(*i) + 26.)
        {
            return Some(SidebarDropAt {
                parent: Some(r.entry.id.clone()),
                slot: None,
                before: None,
            });
        }
        let index = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| y > top_of(*i) + crate::sidebar::ROW_H / 2.)
            .count();
        Some(match rows.get(index) {
            Some(r) => SidebarDropAt {
                parent: r.entry.meta.parent.clone(),
                slot: Some((index, r.depth)),
                before: Some(r.entry.id.clone()),
            },
            None => SidebarDropAt {
                parent: None,
                slot: Some((index, 0)),
                before: None,
            },
        })
    }

    pub(crate) fn folder_drop_target(&self, id: &str) -> bool {
        self.sidebar_drop
            .as_ref()
            .is_some_and(|t| t.parent.as_deref() == Some(id))
            || self.folder_drag.active.as_ref().is_some_and(|d| {
                let b = self.list_scroll.bounds();
                d.started
                    && d.parent.as_deref() == Some(id)
                    && d.at.x >= b.left()
                    && d.at.x <= b.right()
                    && d.at.y >= b.top()
                    && d.at.y <= b.bottom()
            })
    }

    pub(crate) fn end_folder_drag(&mut self, cancel: bool, cx: &mut Context<Self>) {
        if self.folder_drag.pins.active.is_some() {
            return self.end_pin_drag(cancel, cx);
        }
        let rows = self.drag_rows();
        // 自动排序 decides the order among siblings: a drop that only reorders them springs back.
        let sorted = self.folder_page.order().field != crate::folder_page::PageSort::Manual;
        let held = self
            .folder_drag
            .active
            .as_ref()
            .and_then(|d| self.entries.iter().find(|e| e.id == d.id))
            .map(|e| e.meta.parent.clone());
        let Some(d) = self.folder_drag.active.as_mut() else {
            return;
        };
        if !d.started {
            self.folder_drag.active = None;
            cx.notify();
            return;
        }
        let b = self.list_scroll.bounds();
        let cancel = cancel
            || d.at.x < b.left()
            || d.at.x > b.right()
            || d.at.y < b.top()
            || d.at.y > b.bottom();
        let top = crate::shared_store::top_of_row(&d.id).map(str::to_string);
        let reorder = !cancel && sorted && top.is_none() && held.as_ref() == Some(&d.parent);
        let before = rows
            .get(d.index)
            .filter(|r| r.entry.meta.parent == d.parent)
            .map(|r| r.entry.id.clone());
        // A top-level folder: the order of the headings, whatever the sort; put back where it was, nothing to write.
        let tops = top.as_ref().map(|k| {
            let was: Vec<String> = self.store.top_folders().into_iter().map(|t| t.0).collect();
            let mut now: Vec<String> = was.iter().filter(|x| *x != k).cloned().collect();
            let at = before
                .as_deref()
                .and_then(crate::shared_store::top_of_row)
                .and_then(|b| now.iter().position(|x| x == b))
                .unwrap_or(now.len());
            now.insert(at, k.clone());
            (was, now)
        });
        let cancel = cancel || reorder || tops.as_ref().is_some_and(|(was, now)| was == now);
        let Some(d) = self.folder_drag.active.as_mut() else {
            return;
        };
        let mut movement = PendingMove {
            id: d.id.clone(),
            parent: d.parent.clone(),
            before,
            history: 0,
            joined: false,
        };
        let depth = if cancel { d.original_depth } else { d.depth };
        let index = if cancel { d.original_index } else { d.index };
        // Drop the overlay immediately: normal row color and hit testing resume this frame.
        // Seed the real row at the pointer so it settles without a second visual swap.
        let bounds = self.folder_drag.bounds.get();
        // The card keeps its lifted size and shadow and sinks back from there.
        let lift = d.lift.unit();
        let mut spring = d.ghost;
        if let Some(b) = bounds {
            spring.p[0] -= f32::from(b.left());
            spring.p[1] -= f32::from(b.top());
        }
        spring.p[0] -= 3. * lift;
        spring.p[1] -= lift;
        spring.p[2] += 6. * lift;
        spring.target = [
            vx(depth),
            index as f32 * PITCH + group_gaps(&rows).get(index).copied().unwrap_or(0.),
            spring.p[2],
        ];
        self.folder_drag.settled = None;
        self.folder_drag.springs.insert(movement.id.clone(), spring);
        let fx = self
            .folder_drag
            .fx
            .entry(movement.id.clone())
            .or_insert_with(RowFx::new);
        fx.show = SHOW;
        fx.lift = fx.lift.from(lift, 0.);
        if !cancel {
            fx.glow = fx.glow.from(1., 0.);
        }
        if !cancel && let Some(parent) = &movement.parent {
            self.folder_drag.kick(parent, 4.5);
        }
        self.folder_drag.active = None;
        // The card covers the slot as it lands; the slot goes at once instead of stacking under it.
        self.folder_drag.slot = None;
        // A folder carried open comes back open: its rows open out under it.
        if self.expanded.contains(&movement.id) {
            self.folder_drag.reopen = Some(movement.id.clone());
        }
        if !cancel && let Some((was, now)) = tops {
            match self.store.arrange_tops(&now) {
                Ok(()) => self.remember_places(
                    crate::file_history::Places {
                        pins: vec![],
                        tops: Some((was, now)),
                    },
                    crate::settings::tr("拖拽移动", "Drag move"),
                ),
                Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx),
            }
            self.tops_changed(cx);
        } else if !cancel {
            if let Some(parent) = &movement.parent {
                self.expanded.insert(parent.clone());
            }
            let file_before = self.entries.to_vec();
            self.apply_tree_move(&movement);
            movement.history =
                self.remember_tree_move(file_before, crate::settings::tr("拖拽移动", "Drag move"));
            self.queue_tree_write(TreeWrite::Move(movement), cx);
            self.sync_sub_pages(cx);
        }
        if reorder {
            self.show_toast_with(
                crate::design::Toast::new(
                    crate::ui::ToastKind::Info,
                    crate::settings::tr("当前按自动顺序排列", "Pages are sorted automatically"),
                )
                .description(crate::settings::tr(
                    "在文件夹页的「显示」里选「手动排序」后可以拖动",
                    "Choose Manual order in a folder's View menu to drag them",
                )),
                cx,
            );
        }
        cx.notify();
    }

    /// Put `id` last in `folder` (a drop on a folder card), saved like a sidebar drop.
    pub(crate) fn move_into_folder(&mut self, id: &str, folder: &str, cx: &mut Context<Self>) {
        let mut movement = PendingMove {
            id: id.to_string(),
            parent: Some(folder.to_string()),
            before: None,
            history: 0,
            joined: false,
        };
        let file_before = self.entries.to_vec();
        self.apply_tree_move(&movement);
        movement.history =
            self.remember_tree_move(file_before, crate::settings::tr("拖拽移动", "Drag move"));
        self.queue_tree_write(TreeWrite::Move(movement), cx);
        self.sync_sub_pages(cx);
        cx.notify();
    }

    /// 手动排序 on a folder's page: `id` put before `before` among its siblings (`None`: last),
    /// saved and undone like a sidebar drop.
    pub(crate) fn reorder_page_item(
        &mut self,
        id: &str,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let parent = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.meta.parent.clone());
        let mut movement = PendingMove {
            id: id.to_string(),
            parent,
            before,
            history: 0,
            joined: false,
        };
        let file_before = self.entries.to_vec();
        self.apply_tree_move(&movement);
        movement.history =
            self.remember_tree_move(file_before, crate::settings::tr("拖拽移动", "Drag move"));
        self.queue_tree_write(TreeWrite::Move(movement), cx);
        self.sync_sub_pages(cx);
        cx.notify();
    }

    /// A click on a row. A folder opens its page and unfolds, like a page does;
    /// its chevron (or clicking the folder already shown) only folds and unfolds
    /// it, and ⌥ on the chevron does the same to every folder inside.
    pub(crate) fn sidebar_click(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let on_icon =
            std::mem::take(&mut self.folder_drag.icon_press) && self.folder_drag.has_children(id);
        let all = std::mem::take(&mut self.folder_drag.icon_alt);
        // A document with children opens; its chevron folds it.
        if let Some(note) = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.note.clone())
        {
            if on_icon {
                if !self.expanded.remove(id) {
                    self.expanded.insert(id.to_string());
                }
                cx.notify();
            } else {
                self.open(&note, window, cx);
            }
            return;
        }
        if self
            .entries
            .iter()
            .any(|e| e.id == id && e.meta.folder.is_some())
        {
            let shown =
                self.view == crate::app::View::Folder && self.folder_current.as_deref() == Some(id);
            if on_icon || shown {
                let opening = !self.expanded.contains(id);
                let folders: Vec<String> = if on_icon && all {
                    crate::tree::Tree::new(&self.entries)
                        .subtree(id)
                        .into_iter()
                        .filter(|k| {
                            self.entries
                                .iter()
                                .any(|e| &e.id == k && e.meta.folder.is_some())
                        })
                        .collect()
                } else {
                    vec![id.to_string()]
                };
                // Unfolded again: what was opened in it moves to its latest visit (`HELD`).
                for f in folders {
                    if opening {
                        crate::folder_page::release_visits(Some(&f));
                        self.expanded.insert(f);
                    } else {
                        self.expanded.remove(&f);
                    }
                }
            } else if !self.open_folder(id, window, cx) {
                return;
            }
            // Its own row clicked: opened and unfolded (opening a folder elsewhere leaves the tree, #556).
            else {
                self.expanded.insert(id.to_string());
            }
            self.folder_drag.kick(id, 3.5);
            cx.notify();
        } else {
            self.open(id, window, cx);
        }
    }

    pub(crate) fn track_sidebar_press(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.folder_drag.active.as_ref().is_some_and(|d| !d.started) {
            return;
        }
        if ev.pressed_button == Some(MouseButton::Left) {
            self.move_folder_drag(ev.position, window, cx);
        } else {
            self.folder_drag.active = None;
        }
    }

    pub(crate) fn finish_sidebar_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let click = self
            .folder_drag
            .active
            .as_ref()
            .filter(|d| !d.started)
            .map(|d| d.id.clone());
        if let Some(id) = click {
            self.folder_drag.active = None;
            self.sidebar_click(&id, window, cx);
        }
    }

    pub(crate) fn render_folder_drag_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(pin) = self.render_pin_drag_overlay(cx) {
            return Some(pin);
        }
        let d = self.folder_drag.active.as_ref().filter(|d| d.started)?;
        let mut layer = div()
            .id("folder-drag-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    w.end_folder_drag(true, cx);
                    return;
                }
                w.move_folder_drag(ev.position, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|w, _, window, cx| {
                    let click = w
                        .folder_drag
                        .active
                        .as_ref()
                        .filter(|d| !d.started)
                        .map(|d| d.id.clone());
                    if let Some(id) = click {
                        w.folder_drag.active = None;
                        w.sidebar_click(&id, window, cx);
                    } else {
                        w.end_folder_drag(false, cx);
                    }
                }),
            );
        if d.started
            && let Some(e) = self.entries.iter().find(|e| e.id == d.id)
        {
            // Lifted: a touch wider and higher than the row, with a shadow that grows in.
            let [x, y, width] = d.ghost.p;
            let l = d.lift.p.max(0.);
            let inside = d.excluded.len().saturating_sub(1);
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(x - 3. * l))
                    .top(px(y - l))
                    .w(px(width + 6. * l))
                    .h(px(crate::sidebar::ROW_H))
                    .pr(px(6.))
                    .rounded(px(crate::sidebar::ROW_R))
                    .bg(theme::raised(Theme::bg_body()))
                    .shadow(faded(crate::design::shadow::toast(), l.min(1.)))
                    .flex()
                    .items_center()
                    .text_color(Theme::text())
                    .child(row_face(e).flex_1().min_w_0().pl(px(6. + 3. * l)))
                    .when(inside > 0, |g| {
                        g.child(
                            div()
                                .flex_none()
                                .h(px(18.))
                                .min_w(px(18.))
                                .px(px(5.))
                                .rounded(px(9.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(Theme::sidebar_drop_slot())
                                .text_size(px(11.))
                                .text_color(Theme::sidebar_text())
                                .font_weight(FontWeight::MEDIUM)
                                .opacity(d.lift.unit())
                                .child(inside.to_string()),
                        )
                    }),
            );
        }
        Some(deferred(layer).with_priority(5).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, PITCH, Row, Spring, group_gaps, slot_depth, takes_drop, top_slot};

    /// A row thousands of rows down settles as one at the top does, in the same frames: its last
    /// substeps used to be smaller than one float step at that y, and it asked for frames forever.
    #[test]
    fn a_deep_row_settles_like_a_shallow_one() {
        let frames = |y: f32| {
            let mut s = Spring::<1>::from_to([y - 6.], [y]);
            let mut path = vec![];
            while s.step(1. / 120.) {
                path.push(s.p[0] - y);
                assert!(path.len() < 400, "still moving at y {y}");
            }
            path
        };
        let top = frames(0.);
        for y in [100., 5_000., 50_000., 100_000., 450_000.] {
            let deep = frames(y);
            assert!(
                deep.len().abs_diff(top.len()) <= 1,
                "y {y}: {} frames, at the top {}",
                deep.len(),
                top.len()
            );
        }
        // The motion near the origin is the old absolute integration's.
        let (mut p, mut v, mut old) = (-6f32, 0f32, vec![]);
        loop {
            for _ in 0..4 {
                v += (420. * (0. - p) - 31. * v) / 120. / 4.;
                p += v / 120. / 4.;
            }
            if p.abs() < 0.05 && v.abs() < 0.1 {
                break;
            }
            old.push(p);
        }
        assert_eq!(old.len(), top.len());
        for (a, b) in old.iter().zip(&top) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
    }

    fn row(kind: &str, depth: usize) -> Row {
        let meta = crate::store::Meta {
            folder: (kind != "doc").then(String::new),
            ..Default::default()
        };
        let note = (kind == "page").then(|| "note".to_string());
        Row {
            entry: Entry {
                id: kind.into(),
                meta,
                title: String::new(),
                icon: None,
                body: "".into(),
                reminders: vec![],
                links: vec![],
                note,
                top: String::new(),
            }
            .into(),
            depth,
        }
    }

    /// A top-level folder's heading lands before another's heading or after the last group, never inside one.
    #[test]
    fn a_top_level_folder_lands_between_the_others() {
        // the other two: A (two rows open under it) and B (one)
        let rows = [
            row("folder", 0),
            row("doc", 1),
            row("doc", 1),
            row("folder", 0),
            row("doc", 1),
        ];
        let g = group_gaps(&rows);
        let mid = |i: usize| i as f32 * PITCH + g[i + 1] + crate::sidebar::ROW_H / 2.;
        assert_eq!(top_slot(&rows, &g, mid(0) - 20.), 0);
        assert_eq!(
            top_slot(&rows, &g, mid(1)),
            0,
            "nearer A's heading than B's"
        );
        assert_eq!(top_slot(&rows, &g, mid(2) + 10.), 3);
        assert_eq!(top_slot(&rows, &g, mid(4) + 20.), 5, "after the last group");
    }

    /// #418: a drop on a document, one with child pages too, reorders; only a folder takes it in.
    #[test]
    fn only_folders_take_a_drop_into_them() {
        assert!(takes_drop(&row("folder", 0).entry));
        assert!(!takes_drop(&row("doc", 0).entry));
        assert!(
            !takes_drop(&row("page", 0).entry),
            "a document with child pages is not a drop target"
        );
    }

    /// A slot's depth: pulled right under a document it stays beside it; under a folder it goes in.
    #[test]
    fn a_slot_nests_only_under_folders_and_among_shown_child_pages() {
        let (doc, page, folder) = (row("doc", 0), row("page", 0), row("folder", 0));
        assert_eq!(slot_depth(Some(&doc), None, 3), 0);
        assert_eq!(
            slot_depth(Some(&page), None, 3),
            0,
            "a collapsed page does not take the row as a child"
        );
        assert_eq!(slot_depth(Some(&folder), None, 3), 1);
        assert_eq!(slot_depth(Some(&folder), None, 0), 0);
        // An expanded page: the slot before its first child page is among them (reordering child pages).
        let kid = row("doc", 1);
        assert_eq!(slot_depth(Some(&page), Some(&kid), 0), 1);
        // Between two child pages, or dragged out past the last one.
        assert_eq!(slot_depth(Some(&kid), Some(&row("doc", 1)), 0), 1);
        assert_eq!(
            slot_depth(Some(&kid), Some(&doc), 1),
            1,
            "after the last child page, kept among them"
        );
        assert_eq!(
            slot_depth(Some(&kid), Some(&doc), 0),
            0,
            "or pulled left, out of them"
        );
        assert_eq!(slot_depth(Some(&kid), None, 0), 0, "out of the child pages");
        assert_eq!(slot_depth(Some(&kid), None, 1), 1);
        assert_eq!(slot_depth(None, Some(&doc), 2), 0);
    }
}
