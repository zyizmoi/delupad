//! Stable incremental force layout, written for this crate.
//!
//! Why our own: the crates on crates.io (forceatlas2, fdg-sim, forcefield, egraph-layout-force
//! and the layout parts of viewer crates) pull in `rand` or `rayon`, do not take saved positions
//! with a per-node anchor, cannot run a few ticks per frame, and have no two-level mode. This one
//! is about 400 lines, has no dependencies, uses no randomness source (the seed is an input) and
//! follows d3-force's constants, so the numbers in the spec carry over.
//!
//! * Barnes-Hut repulsion (theta 0.9), springs along edges, velocity decay 0.4, alpha decay 0.0228,
//!   alpha minimum 0.001.
//! * Two levels: areas are laid out first as super-nodes; notes then start inside their area and are
//!   held there by a weak spring to the area's centre.
//! * Warm start: notes with a saved position start there, with a weak anchor spring, at alpha 0.3.
//!   A note without one starts at the centroid of its placed neighbours.
//! * The caller drives it: [`Layout::step`] runs a few ticks, so a single-threaded app can
//!   spend about 6 ms of a frame on it, and stop asking for frames when it reports
//!   [`Progress::Settled`].

use crate::Compass;
use crate::rng::Rng;

/// A position.
pub type Point = [f32; 2];

/// Layout constants.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutConfig {
    /// Fraction of velocity lost each tick.
    pub velocity_decay: f32,
    /// Barnes-Hut opening angle.
    pub theta: f32,
    /// How fast alpha falls.
    pub alpha_decay: f32,
    /// Alpha below which the layout is settled.
    pub alpha_min: f32,
    /// Alpha when restarting from saved positions.
    pub warm_alpha: f32,
    /// Repulsion between notes (negative pushes apart).
    pub charge: f32,
    /// Spring length between linked notes.
    pub link_distance: f32,
    /// Pull towards the saved position, per tick, scaled by alpha.
    pub anchor_strength: f32,
    /// Pull towards the area's centre.
    pub area_strength: f32,
    /// Most super-nodes in the area level.
    pub max_areas: usize,
    /// Settled once the fastest note moves less than this per tick (below alpha 0.1).
    pub rest_speed: f32,
    /// Most ticks a tidy may run on battery (about 3 s on a laptop; the caller also keeps the clock).
    pub battery_tidy_ticks: u32,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            velocity_decay: 0.4,
            theta: 0.9,
            alpha_decay: 0.0228,
            alpha_min: 0.001,
            warm_alpha: 0.3,
            charge: -30.0,
            link_distance: 30.0,
            anchor_strength: 0.5,
            area_strength: 0.06,
            max_areas: 300,
            rest_speed: 0.06,
            battery_tidy_ticks: 120,
        }
    }
}

/// What to lay out.
#[derive(Debug, Clone, Copy)]
pub struct LayoutInput<'a> {
    /// Number of nodes.
    pub n: usize,
    /// Weighted edges between node indexes. Out-of-range ends are ignored.
    pub edges: &'a [(u32, u32, f32)],
    /// The area of each node, or empty for a single level.
    pub area_of: &'a [Option<u32>],
    /// Saved positions, by node, or empty for a fresh layout.
    pub saved: &'a [Option<Point>],
    /// Seed for the starting jitter.
    pub seed: u64,
}

/// The owned pieces of a note-level [`LayoutInput`]: one row per note (compact indexes in
/// note order), visible note-to-note edges only. Idea, tag and source nodes never enter
/// the layout (graph-idea-nodes 4.1/4.5: layout stays note-level), so turning ideas on
/// or off cannot move a note.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutData {
    /// Number of note rows.
    pub n: usize,
    /// Visible note-to-note edges over compact note indexes.
    pub edges: Vec<(u32, u32, f32)>,
    /// Area per note row.
    pub area_of: Vec<Option<u32>>,
    /// Saved position per note row.
    pub saved: Vec<Option<Point>>,
    /// Seed from the note keys, in row order.
    pub seed: u64,
}

impl LayoutData {
    /// The layout input borrowing this data.
    #[must_use]
    pub fn input(&self) -> LayoutInput<'_> {
        LayoutInput {
            n: self.n,
            edges: &self.edges,
            area_of: &self.area_of,
            saved: &self.saved,
            seed: self.seed,
        }
    }
}

/// Builds the note-level layout data for a graph: rows are the notes in the order
/// `data` holds them; `area_of` and `saved` look a note up by key.
#[must_use]
pub fn layout_data_for(
    data: &crate::GraphData,
    area_of: &dyn Fn(&crate::NoteKey) -> Option<crate::AreaId>,
    saved: &dyn Fn(&crate::NoteKey) -> Option<Point>,
) -> LayoutData {
    let notes: Vec<(crate::NodeId, &crate::NoteNode)> = data.note_nodes().collect();
    let row_of: std::collections::HashMap<crate::NodeId, u32> = notes
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    let mut seed_text = String::new();
    for (_, n) in &notes {
        seed_text.push_str(n.key.as_str());
        seed_text.push('\n');
    }
    LayoutData {
        n: notes.len(),
        edges: data
            .edges()
            .iter()
            .filter(|e| e.status.is_visible())
            .filter_map(|e| Some((*row_of.get(&e.from)?, *row_of.get(&e.to)?, e.weight.get())))
            .collect(),
        area_of: notes
            .iter()
            .map(|(_, n)| area_of(&n.key).map(|a| a.0))
            .collect(),
        saved: notes.iter().map(|(_, n)| saved(&n.key)).collect(),
        seed: crate::content_hash(&seed_text),
    }
}
/// Whether the layout still needs frames.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Progress {
    /// Still moving; ask for another frame.
    Hot {
        /// The current alpha.
        alpha: f32,
    },
    /// At rest; stop asking for frames.
    Settled,
}

const NIL: u32 = u32::MAX;
/// How much of its weight a tie between two areas (or to a note-less tag) keeps in the note layout.
const CROSS_AREA_WEIGHT: f32 = 0.15;
const MAX_DEPTH: u32 = 28;

#[derive(Debug, Clone, Copy)]
struct Cell {
    x: f32,
    y: f32,
    half: f32,
    mass: f32,
    cx: f32,
    cy: f32,
    kids: [u32; 4],
    leaf: u32,
}

impl Cell {
    fn new(x: f32, y: f32, half: f32) -> Self {
        Self {
            x,
            y,
            half,
            mass: 0.0,
            cx: 0.0,
            cy: 0.0,
            kids: [NIL; 4],
            leaf: NIL,
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Tree {
    cells: Vec<Cell>,
}

fn quadrant(c: &Cell, x: f32, y: f32) -> usize {
    usize::from(x >= c.x) + 2 * usize::from(y >= c.y)
}

impl Tree {
    fn build(&mut self, pos: &[Point], weight: &[f32]) {
        self.cells.clear();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in pos {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if pos.is_empty() {
            return;
        }
        let half = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 2.0).max(1.0) + 1.0;
        self.cells.push(Cell::new(
            f32::midpoint(lo[0], hi[0]),
            f32::midpoint(lo[1], hi[1]),
            half,
        ));
        for (i, p) in pos.iter().enumerate() {
            let w = weight.get(i).copied().unwrap_or(1.0);
            self.insert(i as u32, *p, w, pos, weight);
        }
    }

    fn child(&mut self, parent: usize, q: usize) -> usize {
        let existing = self.cells.get(parent).map_or(NIL, |c| c.kids[q]);
        if existing != NIL {
            return existing as usize;
        }
        let Some(p) = self.cells.get(parent).copied() else {
            return 0;
        };
        let h = p.half / 2.0;
        let cell = Cell::new(
            p.x + if q & 1 == 1 { h } else { -h },
            p.y + if q & 2 == 2 { h } else { -h },
            h,
        );
        let id = self.cells.len();
        self.cells.push(cell);
        if let Some(c) = self.cells.get_mut(parent) {
            c.kids[q] = id as u32;
        }
        id
    }

    fn add_mass(&mut self, at: usize, p: Point, w: f32) {
        if let Some(c) = self.cells.get_mut(at) {
            let m = c.mass + w;
            c.cx = (c.cx * c.mass + p[0] * w) / m;
            c.cy = (c.cy * c.mass + p[1] * w) / m;
            c.mass = m;
        }
    }

    fn insert(&mut self, i: u32, p: Point, w: f32, pos: &[Point], weight: &[f32]) {
        let mut at = 0_usize;
        let mut depth = 0;
        loop {
            let Some(c) = self.cells.get(at).copied() else {
                return;
            };
            let empty = c.mass == 0.0;
            self.add_mass(at, p, w);
            if empty {
                if let Some(c) = self.cells.get_mut(at) {
                    c.leaf = i;
                }
                return;
            }
            if depth >= MAX_DEPTH {
                if let Some(c) = self.cells.get_mut(at) {
                    c.leaf = NIL - 1; // several points collapsed here
                }
                return;
            }
            if c.leaf != NIL && c.leaf != NIL - 1 {
                // Push the single occupant down one level.
                let j = c.leaf;
                if let Some(c) = self.cells.get_mut(at) {
                    c.leaf = NIL;
                }
                let pj = pos.get(j as usize).copied().unwrap_or(p);
                let wj = weight.get(j as usize).copied().unwrap_or(1.0);
                let qj = quadrant(&c, pj[0], pj[1]);
                let cj = self.child(at, qj);
                self.add_mass(cj, pj, wj);
                if let Some(cc) = self.cells.get_mut(cj) {
                    cc.leaf = j;
                }
            }
            let q = quadrant(&c, p[0], p[1]);
            at = self.child(at, q);
            depth += 1;
        }
    }
}

/// The running layout.
///
/// ```
/// use delu_graph::{Layout, LayoutConfig, LayoutInput, LayoutProgress};
///
/// // A path of six notes.
/// let edges: Vec<(u32, u32, f32)> = (0..5).map(|i| (i, i + 1, 1.0)).collect();
/// let mut layout = Layout::start(
///     &LayoutInput { n: 6, edges: &edges, area_of: &[], saved: &[], seed: 1 },
///     LayoutConfig::default(),
/// );
/// while layout.step(8) != LayoutProgress::Settled {}
/// assert_eq!(layout.positions().len(), 6);
/// ```
#[derive(Debug, Clone)]
pub struct Layout {
    cfg: LayoutConfig,
    pos: Vec<Point>,
    vel: Vec<Point>,
    mass: Vec<f32>,
    radius: Vec<f32>,
    edges: Vec<(u32, u32, f32, f32)>,
    anchor: Vec<Option<Point>>,
    centre_of: Vec<Option<Point>>,
    /// The area of each note, for [`Layout::pack`]; empty for one level.
    groups: Vec<Option<u32>>,
    alpha: f32,
    ticks: u64,
    settled: bool,
    tree: Tree,
}

/// The smallest ring round an area, in world units.
const MIN_RING: f32 = 10.0;

/// The room left between two areas after packing, in world units.
const AREA_GAP: f32 = 24.0;

/// Moves whole areas apart until no two circles (round the area's notes) touch, leaving [`AREA_GAP`] between
/// them. Every note of an area moves with it, so the shapes are kept. Deterministic: pairs are taken in order and
/// areas that sit on one point part along a fixed angle. Returns how many rounds it took (0: already apart).
///
/// ```
/// use delu_graph::pack_areas;
/// let mut pos = [[0.0, 0.0], [10.0, 0.0], [5.0, 0.0], [15.0, 0.0]];
/// let area_of = [Some(0), Some(0), Some(1), Some(1)];
/// assert!(pack_areas(&mut pos, &area_of) > 0);
/// let c0 = (pos[0][0] + pos[1][0]) / 2.0;
/// let c1 = (pos[2][0] + pos[3][0]) / 2.0;
/// assert!((c1 - c0).abs() >= 10.0 + 24.0);
/// ```
#[must_use]
pub fn pack_areas(pos: &mut [Point], area_of: &[Option<u32>]) -> u32 {
    let k = area_of
        .iter()
        .flatten()
        .max()
        .map_or(0, |m| *m as usize + 1);
    if !(2..=4096).contains(&k) {
        return 0;
    }
    let mut c = vec![[0.0_f32; 2]; k];
    let mut n = vec![0.0_f32; k];
    for (p, a) in pos.iter().zip(area_of) {
        if let Some(a) = a.map(|a| a as usize) {
            c[a][0] += p[0];
            c[a][1] += p[1];
            n[a] += 1.0;
        }
    }
    for (c, n) in c.iter_mut().zip(&n) {
        if *n > 0.0 {
            *c = [c[0] / n, c[1] / n];
        }
    }
    let mut r = vec![0.0_f32; k];
    for (p, a) in pos.iter().zip(area_of) {
        if let Some(a) = a.map(|a| a as usize) {
            r[a] = r[a].max(((p[0] - c[a][0]).powi(2) + (p[1] - c[a][1]).powi(2)).sqrt());
        }
    }
    // The ring drawn round an area is never smaller than this (the Graph's scene says the same).
    for (r, n) in r.iter_mut().zip(&n) {
        if *n > 0.0 {
            *r = r.max(MIN_RING);
        }
    }
    let start = c.clone();
    let mut rounds = 0;
    for round in 1..=200 {
        let mut moved = false;
        for a in 0..k {
            for b in a + 1..k {
                if n[a] == 0.0 || n[b] == 0.0 {
                    continue;
                }
                let (dx, dy) = (c[b][0] - c[a][0], c[b][1] - c[a][1]);
                let d = dx.hypot(dy);
                let want = r[a] + r[b] + AREA_GAP;
                if d >= want - 0.01 {
                    continue;
                }
                let (ux, uy) = if d > 1e-3 {
                    (dx / d, dy / d)
                } else {
                    let t = (a * 7 + b) as f32;
                    (t.cos(), t.sin())
                };
                let push = (want - d) / 2.0 + 0.01;
                c[a] = [c[a][0] - ux * push, c[a][1] - uy * push];
                c[b] = [c[b][0] + ux * push, c[b][1] + uy * push];
                moved = true;
            }
        }
        if !moved {
            break;
        }
        rounds = round;
    }
    if rounds == 0 {
        return 0;
    }
    // Rounds ran out with rings still touching (a crowd of big areas): the areas go in rows, largest first, side
    // by side with the gap between them: no two can touch, whatever the layout was.
    let touching = (0..k).any(|a| {
        (a + 1..k).any(|b| {
            n[a] > 0.0
                && n[b] > 0.0
                && (c[b][0] - c[a][0]).hypot(c[b][1] - c[a][1]) < r[a] + r[b] + AREA_GAP - 0.01
        })
    });
    if touching {
        let mut order: Vec<usize> = (0..k).filter(|a| n[*a] > 0.0).collect();
        order.sort_by(|a, b| r[*b].total_cmp(&r[*a]).then(a.cmp(b)));
        let total: f32 = order.iter().map(|a| 2.0 * r[*a] + AREA_GAP).sum();
        let row_w = total.sqrt() * 1.6 + 2.0 * r[order[0]];
        let (mut x, mut y, mut row_h) = (0.0_f32, 0.0_f32, 0.0_f32);
        for a in order {
            let d = 2.0 * r[a] + AREA_GAP;
            if x > 0.0 && x + d > row_w {
                x = 0.0;
                y += row_h;
                row_h = 0.0;
            }
            c[a] = [x + r[a], y + r[a]];
            x += d;
            row_h = row_h.max(d);
        }
        rounds = rounds.max(201);
    }
    for (p, a) in pos.iter_mut().zip(area_of) {
        if let Some(a) = a.map(|a| a as usize) {
            p[0] += c[a][0] - start[a][0];
            p[1] += c[a][1] - start[a][1];
        }
    }
    rounds
}

/// Whether saved positions still make sense for these areas: each area's saved notes sit together (their spread is
/// about what an area of that size takes). Positions saved for other areas (the graph was built again with other
/// ties, so notes moved between areas) scatter an area's notes across the map; a layout started from them keeps the
/// mess, so the caller lays the graph out afresh instead.
///
/// ```
/// use delu_graph::{LayoutConfig, saved_fit_areas};
/// let cfg = LayoutConfig::default();
/// let area_of = [Some(0), Some(0), Some(0)];
/// assert!(saved_fit_areas(&[Some([0.0, 0.0]), Some([10.0, 0.0]), None], &area_of, &cfg));
/// assert!(!saved_fit_areas(&[Some([0.0, 0.0]), Some([900.0, 0.0]), Some([-900.0, 0.0])], &area_of, &cfg));
/// ```
#[must_use]
pub fn saved_fit_areas(
    saved: &[Option<Point>],
    area_of: &[Option<u32>],
    cfg: &LayoutConfig,
) -> bool {
    let k = area_of
        .iter()
        .flatten()
        .max()
        .map_or(0, |m| *m as usize + 1);
    if k == 0 || k > 4096 {
        return true;
    }
    let mut sum = vec![[0.0_f32; 2]; k];
    let mut n = vec![0.0_f32; k];
    for (p, a) in saved.iter().zip(area_of) {
        if let (Some(p), Some(a)) = (p, a.map(|a| a as usize)) {
            sum[a][0] += p[0];
            sum[a][1] += p[1];
            n[a] += 1.0;
        }
    }
    let mut far = vec![0.0_f32; k];
    for (p, a) in saved.iter().zip(area_of) {
        if let (Some(p), Some(a)) = (p, a.map(|a| a as usize)) {
            let c = [sum[a][0] / n[a], sum[a][1] / n[a]];
            far[a] = far[a].max((p[0] - c[0]).hypot(p[1] - c[1]));
        }
    }
    (0..k).all(|a| far[a] <= 4.0 * cfg.link_distance * n[a].max(1.0).sqrt() + 2.0 * AREA_GAP)
}

fn degree(n: usize, edges: &[(u32, u32, f32)]) -> Vec<u32> {
    let mut d = vec![0_u32; n];
    for (a, b, _) in edges {
        for e in [*a, *b] {
            if let Some(x) = d.get_mut(e as usize) {
                *x += 1;
            }
        }
    }
    d
}

fn spiral(i: usize, scale: f32) -> Point {
    // Phyllotaxis: an even spread with no randomness.
    let a = i as f32 * 2.399_963;
    let r = scale * (i as f32 + 0.5).sqrt();
    [r * a.cos(), r * a.sin()]
}

fn jitter(rng: &mut Rng, size: f32) -> Point {
    [
        (rng.unit() as f32 - 0.5) * size,
        (rng.unit() as f32 - 0.5) * size,
    ]
}

impl Layout {
    /// Sets up positions: saved ones are kept, the rest are placed. Nothing is simulated yet.
    #[must_use]
    pub fn start(input: &LayoutInput<'_>, cfg: LayoutConfig) -> Self {
        let n = input.n;
        let edges: Vec<(u32, u32, f32)> = input
            .edges
            .iter()
            .copied()
            .filter(|(a, b, w)| (*a as usize) < n && (*b as usize) < n && a != b && w.is_finite())
            .collect();
        let deg = degree(n, &edges);
        let have_saved = input.saved.iter().filter(|s| s.is_some()).count();
        let mut rng = Rng::new(input.seed);
        let mut pos: Vec<Option<Point>> = (0..n)
            .map(|i| {
                input
                    .saved
                    .get(i)
                    .copied()
                    .flatten()
                    .filter(|p| p[0].is_finite() && p[1].is_finite())
            })
            .collect();
        let saved_mask: Vec<bool> = pos.iter().map(Option::is_some).collect();

        // Area centres: the mean of the members' saved positions, or the area level's layout.
        let areas = Self::area_centres(input, &edges, &pos, &cfg);
        let area_of = |i: usize| input.area_of.get(i).copied().flatten().map(|a| a as usize);

        // Place the notes with no saved position: near their placed neighbours, else in their area.
        let mut nbrs: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (a, b, _) in &edges {
            if let Some(v) = nbrs.get_mut(*a as usize) {
                v.push(*b);
            }
            if let Some(v) = nbrs.get_mut(*b as usize) {
                v.push(*a);
            }
        }
        let mut in_area = vec![0_usize; areas.len()];
        for _pass in 0..3 {
            for i in 0..n {
                if pos.get(i).copied().flatten().is_some() {
                    continue;
                }
                let placed: Vec<Point> = nbrs
                    .get(i)
                    .into_iter()
                    .flatten()
                    .filter_map(|j| pos.get(*j as usize).copied().flatten())
                    .collect();
                if placed.is_empty() {
                    continue;
                }
                let c = placed
                    .iter()
                    .fold([0.0, 0.0], |s, p| [s[0] + p[0], s[1] + p[1]]);
                let k = placed.len() as f32;
                let j = jitter(&mut rng, cfg.link_distance);
                if let Some(slot) = pos.get_mut(i) {
                    *slot = Some([c[0] / k + j[0], c[1] / k + j[1]]);
                }
            }
        }
        let mut next_free = 0_usize;
        let pos: Vec<Point> = (0..n)
            .map(|i| {
                if let Some(p) = pos.get(i).copied().flatten() {
                    return p;
                }
                if let Some(a) = area_of(i).filter(|a| *a < areas.len()) {
                    let k = in_area.get(a).copied().unwrap_or(0);
                    if let Some(s) = in_area.get_mut(a) {
                        *s += 1;
                    }
                    let c = areas.get(a).copied().unwrap_or([0.0, 0.0]);
                    let s = spiral(k, cfg.link_distance * 0.35);
                    return [c[0] + s[0], c[1] + s[1]];
                }
                next_free += 1;
                let s = spiral(next_free, cfg.link_distance * 0.5);
                let j = jitter(&mut rng, 1.0);
                [s[0] + j[0], s[1] + j[1]]
            })
            .collect();

        let centre_of: Vec<Option<Point>> = (0..n)
            .map(|i| area_of(i).and_then(|a| areas.get(a).copied()))
            .collect();
        let anchor: Vec<Option<Point>> = (0..n)
            .map(|i| {
                if saved_mask.get(i).copied().unwrap_or(false) {
                    pos.get(i).copied()
                } else {
                    None
                }
            })
            .collect();
        let alpha = if have_saved > 0 { cfg.warm_alpha } else { 1.0 };
        let links = edges
            .iter()
            .map(|(a, b, w)| {
                let da = deg.get(*a as usize).copied().unwrap_or(1).max(1);
                let db = deg.get(*b as usize).copied().unwrap_or(1).max(1);
                // A tie across two areas, or to a tag or source that belongs to none, is held loosely: it must
                // not pull the areas into one blob. Ties inside an area keep their full weight.
                let across =
                    !input.area_of.is_empty() && area_of(*a as usize) != area_of(*b as usize);
                let w = if across { w * CROSS_AREA_WEIGHT } else { *w };
                (*a, *b, w.clamp(0.02, 1.0), 1.0 / da.min(db) as f32)
            })
            .collect();
        Self {
            cfg,
            vel: vec![[0.0, 0.0]; n],
            pos,
            mass: vec![1.0; n],
            radius: vec![0.0; n],
            edges: links,
            anchor,
            centre_of,
            groups: input.area_of.to_vec(),
            alpha,
            ticks: 0,
            settled: n == 0,
            tree: Tree::default(),
        }
    }

    fn area_centres(
        input: &LayoutInput<'_>,
        edges: &[(u32, u32, f32)],
        pos: &[Option<Point>],
        cfg: &LayoutConfig,
    ) -> Vec<Point> {
        let count = input
            .area_of
            .iter()
            .flatten()
            .map(|a| *a as usize + 1)
            .max()
            .unwrap_or(0)
            .min(cfg.max_areas.max(1));
        if count == 0 {
            return Vec::new();
        }
        let mut sum = vec![[0.0_f32; 2]; count];
        let mut seen = vec![0_u32; count];
        let mut size = vec![0_u32; count];
        for (i, a) in input.area_of.iter().enumerate() {
            let Some(a) = a.map(|a| a as usize).filter(|a| *a < count) else {
                continue;
            };
            if let Some(s) = size.get_mut(a) {
                *s += 1;
            }
            if let Some(p) = pos.get(i).copied().flatten()
                && let (Some(s), Some(k)) = (sum.get_mut(a), seen.get_mut(a))
            {
                s[0] += p[0];
                s[1] += p[1];
                *k += 1;
            }
        }
        let known = seen.iter().filter(|k| **k > 0).count();
        if known * 2 >= count {
            // Anchored: areas keep the place their notes already have.
            return (0..count)
                .map(|a| {
                    let k = seen.get(a).copied().unwrap_or(0);
                    if k > 0 {
                        let s = sum.get(a).copied().unwrap_or([0.0, 0.0]);
                        [s[0] / k as f32, s[1] / k as f32]
                    } else {
                        let s = spiral(a, cfg.link_distance * 6.0);
                        [s[0] * 1.5, s[1] * 1.5]
                    }
                })
                .collect();
        }
        // Area level: super-nodes with summed edge weights, laid out first.
        let mut agg: std::collections::BTreeMap<(u32, u32), f32> =
            std::collections::BTreeMap::new();
        for (a, b, w) in edges {
            let (Some(x), Some(y)) = (
                input
                    .area_of
                    .get(*a as usize)
                    .copied()
                    .flatten()
                    .filter(|x| (*x as usize) < count),
                input
                    .area_of
                    .get(*b as usize)
                    .copied()
                    .flatten()
                    .filter(|x| (*x as usize) < count),
            ) else {
                continue;
            };
            if x != y {
                *agg.entry((x.min(y), x.max(y))).or_insert(0.0) += *w;
            }
        }
        let max_w = agg.values().copied().fold(1.0_f32, f32::max);
        let super_edges: Vec<(u32, u32, f32)> = agg
            .into_iter()
            .map(|((a, b), w)| (a, b, (w / max_w).max(0.1)))
            .collect();
        let start: Vec<Point> = (0..count)
            .map(|a| spiral(a, cfg.link_distance * 4.0))
            .collect();
        let mut upper = Layout {
            cfg: cfg.clone(),
            vel: vec![[0.0, 0.0]; count],
            pos: start,
            mass: size.iter().map(|s| (*s as f32).max(1.0)).collect(),
            radius: size
                .iter()
                .map(|s| 30.0 * (*s as f32).max(1.0).sqrt())
                .collect(),
            edges: super_edges
                .iter()
                .map(|(a, b, w)| (*a, *b, *w, 0.3))
                .collect(),
            anchor: vec![None; count],
            centre_of: vec![None; count],
            groups: Vec::new(),
            alpha: 1.0,
            ticks: 0,
            settled: false,
            tree: Tree::default(),
        };
        // Bounded: at most 512 steps of 16 ticks. The area count is already capped
        // (cfg.max_areas), and an unsettled upper level still gives usable centres;
        // running to settled here would make `start` unbounded work.
        for _ in 0..512 {
            if upper.step(16) == Progress::Settled {
                break;
            }
        }
        upper.pos
    }

    /// Moves areas apart that still touch (see [`pack_areas`]). The caller does this once, when the layout is done
    /// (settled, or out of ticks): the notes that were pulled across by ties between areas stay with their area.
    pub fn pack(&mut self) {
        let _ = pack_areas(&mut self.pos, &self.groups);
    }

    /// The positions, by node.
    #[must_use]
    pub fn positions(&self) -> &[Point] {
        &self.pos
    }

    /// The current alpha.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    /// Ticks run so far.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// True once at rest.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.settled
    }

    /// Heats the layout up again (a note changed): the next steps move the notes a little.
    pub fn reheat(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
        self.settled = self.alpha < self.cfg.alpha_min;
    }

    /// Runs up to `ticks` ticks, stopping early once settled.
    pub fn step(&mut self, ticks: u32) -> Progress {
        for _ in 0..ticks {
            if self.settled {
                break;
            }
            self.tick();
        }
        if self.settled {
            Progress::Settled
        } else {
            Progress::Hot { alpha: self.alpha }
        }
    }

    /// Runs until settled or `max_ticks` is reached.
    pub fn run(&mut self, max_ticks: u32) -> Progress {
        self.step(max_ticks)
    }

    fn tick(&mut self) {
        let n = self.pos.len();
        let alpha = self.alpha;
        // Springs.
        for &(a, b, w, s) in &self.edges {
            let (ai, bi) = (a as usize, b as usize);
            let (Some(pa), Some(pb)) = (self.pos.get(ai).copied(), self.pos.get(bi).copied())
            else {
                continue;
            };
            let (va, vb) = (
                self.vel.get(ai).copied().unwrap_or([0.0; 2]),
                self.vel.get(bi).copied().unwrap_or([0.0; 2]),
            );
            let mut dx = pb[0] + vb[0] - pa[0] - va[0];
            let mut dy = pb[1] + vb[1] - pa[1] - va[1];
            if dx == 0.0 && dy == 0.0 {
                dx = 0.01;
                dy = 0.01;
            }
            let l = (dx * dx + dy * dy).sqrt();
            let rest = self.cfg.link_distance
                + self.radius.get(ai).copied().unwrap_or(0.0)
                + self.radius.get(bi).copied().unwrap_or(0.0);
            let f = (l - rest) / l * alpha * s * w;
            let (fx, fy) = (dx * f, dy * f);
            let (ma, mb) = (
                self.mass.get(ai).copied().unwrap_or(1.0),
                self.mass.get(bi).copied().unwrap_or(1.0),
            );
            let bias = mb / (ma + mb);
            if let Some(v) = self.vel.get_mut(bi) {
                v[0] -= fx * (1.0 - bias);
                v[1] -= fy * (1.0 - bias);
            }
            if let Some(v) = self.vel.get_mut(ai) {
                v[0] += fx * bias;
                v[1] += fy * bias;
            }
        }
        // Repulsion, Barnes-Hut.
        self.tree.build(&self.pos, &self.mass);
        let theta2 = self.cfg.theta * self.cfg.theta;
        let k = self.cfg.charge * alpha;
        let mut stack: Vec<u32> = Vec::with_capacity(64);
        for i in 0..n {
            let Some(p) = self.pos.get(i).copied() else {
                continue;
            };
            let (mut ax, mut ay) = (0.0_f32, 0.0_f32);
            stack.clear();
            stack.push(0);
            while let Some(ci) = stack.pop() {
                let Some(c) = self.tree.cells.get(ci as usize) else {
                    continue;
                };
                if c.mass == 0.0 {
                    continue;
                }
                let (mut dx, mut dy) = (c.cx - p[0], c.cy - p[1]);
                let mut l = dx * dx + dy * dy;
                let size = c.half * 2.0;
                let single = c.leaf != NIL && c.leaf != NIL - 1;
                if single && c.leaf as usize == i {
                    continue;
                }
                if single || size * size < theta2 * l || c.kids == [NIL; 4] {
                    if l == 0.0 {
                        dx = 0.01 * ((i % 7) as f32 - 3.0);
                        dy = 0.01 * ((i % 5) as f32 - 2.0);
                        l = dx * dx + dy * dy + 1e-6;
                    }
                    if l < 1.0 {
                        l = 1.0;
                    }
                    let w = k * c.mass / l;
                    ax += dx * w;
                    ay += dy * w;
                } else {
                    for kid in c.kids {
                        if kid != NIL {
                            stack.push(kid);
                        }
                    }
                }
            }
            if let Some(v) = self.vel.get_mut(i) {
                v[0] += ax;
                v[1] += ay;
            }
        }
        // Weak springs to the saved position and to the area's centre.
        for i in 0..n {
            let Some(p) = self.pos.get(i).copied() else {
                continue;
            };
            let mut add = [0.0_f32; 2];
            if let Some(a) = self.anchor.get(i).copied().flatten() {
                add[0] += (a[0] - p[0]) * self.cfg.anchor_strength * alpha;
                add[1] += (a[1] - p[1]) * self.cfg.anchor_strength * alpha;
            }
            if let Some(c) = self.centre_of.get(i).copied().flatten() {
                add[0] += (c[0] - p[0]) * self.cfg.area_strength * alpha;
                add[1] += (c[1] - p[1]) * self.cfg.area_strength * alpha;
            }
            if let Some(v) = self.vel.get_mut(i) {
                v[0] += add[0];
                v[1] += add[1];
            }
        }
        // Integrate.
        let keep = 1.0 - self.cfg.velocity_decay;
        let mut fastest = 0.0_f32;
        for (p, v) in self.pos.iter_mut().zip(self.vel.iter_mut()) {
            v[0] *= keep;
            v[1] *= keep;
            if !v[0].is_finite() || !v[1].is_finite() {
                *v = [0.0, 0.0];
            }
            p[0] += v[0];
            p[1] += v[1];
            fastest = fastest.max(v[0].abs().max(v[1].abs()));
        }
        self.alpha += (0.0 - self.alpha) * self.cfg.alpha_decay;
        self.ticks += 1;
        if self.alpha < self.cfg.alpha_min || (self.alpha < 0.1 && fastest < self.cfg.rest_speed) {
            self.settled = true;
        }
    }
}

/// Whether the device may spend power on layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Power {
    /// Plugged in, or a phone with the screen on and charging.
    Normal,
    /// On battery or in low-power mode.
    Battery,
}

/// What to do about the layout now.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum LayoutPlan {
    /// Use the saved positions as they are; place new notes without simulating.
    Keep,
    /// Start warm from the saved positions and run until settled.
    Warm {
        /// Alpha to start at.
        alpha: f32,
    },
    /// Lay everything out again from nothing. `max_ticks` caps it on battery.
    Fresh {
        /// The most ticks to run, if capped.
        max_ticks: Option<u32>,
    },
}

/// Decides what to run. Never on a timer: on battery the layout runs only when the user asks
/// for Tidy, and then for a capped number of ticks.
///
/// ```
/// use delu_graph::{LayoutConfig, LayoutPlan, Power, plan_layout};
/// let cfg = LayoutConfig::default();
/// assert_eq!(plan_layout(Power::Battery, 1.0, false, &cfg), LayoutPlan::Keep);
/// assert!(matches!(plan_layout(Power::Battery, 1.0, true, &cfg), LayoutPlan::Fresh { max_ticks: Some(_) }));
/// assert!(matches!(plan_layout(Power::Normal, 0.9, false, &cfg), LayoutPlan::Warm { .. }));
/// assert!(matches!(plan_layout(Power::Normal, 0.0, false, &cfg), LayoutPlan::Fresh { max_ticks: None }));
/// ```
#[must_use]
pub fn plan_layout(
    power: Power,
    saved_fraction: f32,
    tidy: bool,
    cfg: &LayoutConfig,
) -> LayoutPlan {
    match (power, tidy) {
        (Power::Battery, true) => LayoutPlan::Fresh {
            max_ticks: Some(cfg.battery_tidy_ticks),
        },
        (Power::Battery, false) => LayoutPlan::Keep,
        (Power::Normal, false) if saved_fraction >= 0.5 => LayoutPlan::Warm {
            alpha: cfg.warm_alpha,
        },
        (Power::Normal, _) => LayoutPlan::Fresh { max_ticks: None },
    }
}

/// Packs positions as little-endian f32 pairs (the `layout.bin` cache format).
#[must_use]
pub fn encode_positions(pos: &[Point]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pos.len() * 8);
    for p in pos {
        out.extend_from_slice(&p[0].to_le_bytes());
        out.extend_from_slice(&p[1].to_le_bytes());
    }
    out
}

/// Reads positions written by [`encode_positions`]. A length that is not a multiple of 8 gives
/// `None`.
///
/// ```
/// use delu_graph::{decode_positions, encode_positions};
/// let p = [[1.5, -2.0], [0.0, 3.25]];
/// assert_eq!(decode_positions(&encode_positions(&p)), Some(p.to_vec()));
/// assert_eq!(decode_positions(&[1, 2, 3]), None);
/// ```
#[must_use]
pub fn decode_positions(bytes: &[u8]) -> Option<Vec<Point>> {
    if !bytes.len().is_multiple_of(8) {
        return None;
    }
    Some(
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| {
                let f = |s: &[u8]| s.try_into().map_or(0.0, f32::from_le_bytes);
                [f(c.get(0..4).unwrap_or(&[])), f(c.get(4..8).unwrap_or(&[]))]
            })
            .collect(),
    )
}

/// The local graph: the centre at the origin and its neighbours on the compass, west for
/// agreement, east for tension, north for questions, south for context. Deterministic, no
/// simulation: the order of `items` is the order along each side.
///
/// ```
/// use delu_graph::{Compass, compass_layout};
/// let p = compass_layout(&[(Compass::West, 0), (Compass::East, 1), (Compass::West, 2)], 100.0);
/// assert_eq!(p[1], [100.0, 0.0]);
/// assert!(p[0][0] < 0.0 && p[2][0] < 0.0 && p[0][1] != p[2][1]);
/// ```
#[must_use]
pub fn compass_layout<T: Copy>(items: &[(Compass, T)], ring: f32) -> Vec<Point> {
    let mut per_side = [0_usize; 4];
    let side = |c: Compass| match c {
        Compass::West => 0,
        Compass::East => 1,
        Compass::North => 2,
        _ => 3,
    };
    for (c, _) in items {
        if let Some(n) = per_side.get_mut(side(*c)) {
            *n += 1;
        }
    }
    let mut seen = [0_usize; 4];
    items
        .iter()
        .map(|(c, _)| {
            let s = side(*c);
            let total = per_side.get(s).copied().unwrap_or(1);
            let k = seen.get(s).copied().unwrap_or(0);
            if let Some(x) = seen.get_mut(s) {
                *x += 1;
            }
            // Up to five on the first ring, then a second ring further out.
            let (row, col) = (k / 5, k % 5);
            let on_row = total.saturating_sub(row * 5).min(5);
            let gap = ring * 0.42;
            let along = (col as f32 - (on_row as f32 - 1.0) / 2.0) * gap;
            let r = ring * (1.0 + 0.55 * row as f32);
            match c {
                Compass::West => [-r, along],
                Compass::East => [r, along],
                Compass::North => [along, -r],
                _ => [along, r],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Layout, LayoutConfig, LayoutInput, Point, pack_areas, saved_fit_areas};

    /// Six dense areas of ten notes, a few weaker links between neighbouring areas.
    #[allow(clippy::type_complexity, reason = "a test fixture")]
    fn six_areas() -> (usize, Vec<(u32, u32, f32)>, Vec<Option<u32>>) {
        let (k, per) = (6_u32, 10_u32);
        let mut edges = Vec::new();
        for a in 0..k {
            for i in 0..per {
                for step in 1..=3 {
                    edges.push((a * per + i, a * per + (i + step) % per, 1.0));
                }
            }
            for b in 0..k {
                if b != a {
                    for j in 0..2 {
                        edges.push((a * per + j + b % 3, b * per + j + 4, 0.5));
                    }
                }
            }
        }
        edges.push((3, 33, 0.5));
        // tags: three nodes with no area, each tying three notes of every area together
        let mut area_of: Vec<Option<u32>> = (0..k * per).map(|i| Some(i / per)).collect();
        for t in 0..3 {
            let tag = k * per + t;
            area_of.push(None);
            for a in 0..k {
                for j in 0..3 {
                    edges.push((tag, a * per + (j * 3 + t) % per, 1.0));
                }
            }
        }
        (area_of.len(), edges, area_of)
    }

    fn dist(a: Point, b: Point) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
    }

    /// (share of notes nearest their own area's centre, the least gap between two areas as a multiple of their
    /// radii: 1.0 means the areas just touch).
    fn separation(pos: &[Point], area_of: &[Option<u32>]) -> (f32, f32) {
        let k = area_of
            .iter()
            .flatten()
            .max()
            .map_or(0, |m| *m as usize + 1);
        let mut c = vec![[0.0_f32; 2]; k];
        let mut n = vec![0.0_f32; k];
        for (p, a) in pos.iter().zip(area_of) {
            if let Some(a) = a {
                c[*a as usize][0] += p[0];
                c[*a as usize][1] += p[1];
                n[*a as usize] += 1.0;
            }
        }
        for (c, n) in c.iter_mut().zip(&n) {
            *c = [c[0] / n, c[1] / n];
        }
        let mut r = vec![0.0_f32; k];
        let mut own = 0;
        for (p, a) in pos.iter().zip(area_of) {
            let Some(a) = a.map(|a| a as usize) else {
                continue;
            };
            r[a] = r[a].max(dist(*p, c[a]));
            let nearest = (0..k)
                .min_by(|x, y| dist(*p, c[*x]).total_cmp(&dist(*p, c[*y])))
                .unwrap_or(0);
            own += usize::from(nearest == a);
        }
        let mut gap = f32::MAX;
        for a in 0..k {
            for b in a + 1..k {
                gap = gap.min(dist(c[a], c[b]) / (r[a] + r[b]));
            }
        }
        (own as f32 / area_of.iter().flatten().count() as f32, gap)
    }

    /// A small library (the demo's size): eight areas of six notes, every area tied to every other.
    #[test]
    fn a_small_cross_linked_library_still_separates_its_areas() {
        let (k, per) = (8_u32, 6_u32);
        let mut edges = Vec::new();
        for a in 0..k {
            for i in 0..per {
                for step in 1..=2 {
                    edges.push((a * per + i, a * per + (i + step) % per, 1.0));
                }
            }
            for b in a + 1..k {
                for j in 0..2 {
                    edges.push((a * per + j, b * per + j + 2, 0.7));
                }
            }
        }
        let area_of: Vec<Option<u32>> = (0..k * per).map(|i| Some(i / per)).collect();
        let mut l = Layout::start(
            &LayoutInput {
                n: (k * per) as usize,
                edges: &edges,
                area_of: &area_of,
                saved: &[],
                seed: 7,
            },
            LayoutConfig::default(),
        );
        l.run(3000);
        let (own, gap) = separation(l.positions(), &area_of);
        assert!(own >= 0.95, "own-area share {own}");
        assert!(gap >= 1.5, "areas overlap: gap {gap}");
    }

    /// QA 31: the demo's big areas sat in one tangle at fit. Whatever the simulation leaves, no two areas' circles touch.
    /// However crowded, after packing no two rings (the mean of an area's notes, and the farthest note) touch.
    #[test]
    fn packing_leaves_no_two_rings_touching_even_for_a_crowd() {
        for areas in [3_u32, 9, 40] {
            let mut pos = Vec::new();
            let mut area_of = Vec::new();
            for a in 0..areas {
                for i in 0..(5 + a % 7) {
                    let t = (a * 31 + i) as f32;
                    pos.push([
                        t.cos() * (30.0 + (i * 9) as f32),
                        t.sin() * (30.0 + (i * 9) as f32),
                    ]);
                    area_of.push(Some(a));
                }
            }
            let _ = pack_areas(&mut pos, &area_of);
            let mut c = vec![[0.0_f32; 2]; areas as usize];
            let mut n = vec![0.0_f32; areas as usize];
            for (p, a) in pos.iter().zip(&area_of) {
                let a = a.unwrap() as usize;
                c[a] = [c[a][0] + p[0], c[a][1] + p[1]];
                n[a] += 1.0;
            }
            let mut r = vec![10.0_f32; areas as usize];
            for (a, c) in c.iter_mut().enumerate() {
                *c = [c[0] / n[a], c[1] / n[a]];
            }
            for (p, a) in pos.iter().zip(&area_of) {
                let a = a.unwrap() as usize;
                r[a] = r[a].max((p[0] - c[a][0]).hypot(p[1] - c[a][1]));
            }
            for a in 0..areas as usize {
                for b in a + 1..areas as usize {
                    let d = (c[a][0] - c[b][0]).hypot(c[a][1] - c[b][1]);
                    assert!(
                        d >= r[a] + r[b],
                        "areas {a} and {b} touch after packing ({areas} areas)"
                    );
                }
            }
        }
    }

    #[test]
    fn places_saved_for_other_areas_are_not_started_from() {
        let cfg = LayoutConfig::default();
        let area_of = [Some(0), Some(0), Some(1), Some(1)];
        let tidy = [
            Some([0.0, 0.0]),
            Some([20.0, 0.0]),
            Some([400.0, 0.0]),
            Some([420.0, 0.0]),
        ];
        assert!(saved_fit_areas(&tidy, &area_of, &cfg));
        // the second area's notes were saved at the far ends of the map
        let scattered = [
            Some([0.0, 0.0]),
            Some([20.0, 0.0]),
            Some([-900.0, 0.0]),
            Some([900.0, 0.0]),
        ];
        assert!(!saved_fit_areas(&scattered, &area_of, &cfg));
    }

    #[test]
    fn packing_moves_touching_areas_apart_and_keeps_their_shapes() {
        use super::pack_areas;
        let mut pos: Vec<Point> = Vec::new();
        let mut area_of: Vec<Option<u32>> = Vec::new();
        for a in 0..5_u32 {
            for i in 0..8_u32 {
                let t = i as f32 * 0.8;
                // five areas of radius 40 whose centres are 30 apart: one tangle
                pos.push([
                    a as f32 * 30.0 + 40.0 * t.cos(),
                    40.0 * t.sin() + (a % 2) as f32 * 20.0,
                ]);
                area_of.push(Some(a));
            }
        }
        let before = pos.clone();
        assert!(pack_areas(&mut pos, &area_of) > 0);
        let circle = |p: &[Point], a: u32| {
            let m: Vec<Point> = p
                .iter()
                .zip(&area_of)
                .filter(|(_, x)| **x == Some(a))
                .map(|(q, _)| *q)
                .collect();
            let c = [
                m.iter().map(|q| q[0]).sum::<f32>() / m.len() as f32,
                m.iter().map(|q| q[1]).sum::<f32>() / m.len() as f32,
            ];
            let r = m.iter().map(|q| dist(*q, c)).fold(0.0, f32::max);
            (c, r)
        };
        for a in 0..5 {
            for b in a + 1..5 {
                let ((ca, ra), (cb, rb)) = (circle(&pos, a), circle(&pos, b));
                assert!(dist(ca, cb) >= ra + rb, "areas {a} and {b} still touch");
            }
            // shape kept: the same spread round the centre
            assert!((circle(&pos, a).1 - circle(&before, a).1).abs() < 0.01);
        }
        // apart already: nothing moves
        let mut again = pos.clone();
        assert_eq!(pack_areas(&mut again, &area_of), 0);
        assert_eq!(again, pos);
    }

    #[test]
    fn areas_pull_apart_instead_of_piling_into_one_blob() {
        let (n, edges, area_of) = six_areas();
        let mut l = Layout::start(
            &LayoutInput {
                n,
                edges: &edges,
                area_of: &area_of,
                saved: &[],
                seed: 7,
            },
            LayoutConfig::default(),
        );
        l.run(3000);
        let (own, gap) = separation(l.positions(), &area_of);
        assert!(own >= 0.98, "own-area share {own}");
        assert!(gap >= 1.5, "areas overlap: gap {gap}");
    }
}
