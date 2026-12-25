//! A note's Connections page turning into the Graph, and back: where its notes and lines are at
//! `t`, from 0 (the page) to 1 (the Graph), and how much of the rest of the Graph shows.
//!
//! `t` is how far the notes have travelled, so the pace is the caller's, in either direction.
//! No GPUI here, as in [`super::scene`]; [`super::paint`] draws it.

use std::collections::HashMap;

use delu_graph::NoteKey;

use super::scene::{DrawEdge, DrawLabel, DrawNode, Filter, Frame, LabelStyle, Scene, Tile};

/// A point, in px from the canvas's top left where nothing else is said.
pub(crate) type P = [f32; 2];

/// The page as it stands when it turns into the Graph, in px from the window's top left.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FromPage {
    /// Its pane: x, y, width, height.
    pub(crate) pane: [f32; 4],
    pub(crate) notes: Vec<PageNote>,
    /// In the order they are drawn, the strongest last.
    pub(crate) lines: Vec<PageLine>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PageNote {
    pub(crate) key: NoteKey,
    /// x, y, width, height.
    pub(crate) rect: [f32; 4],
    pub(crate) title: String,
    /// The note the page is about.
    pub(crate) held: bool,
}

/// A line of the page. Both its notes are in [`FromPage::notes`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PageLine {
    pub(crate) a: NoteKey,
    pub(crate) b: NoteKey,
    pub(crate) kind: Filter,
    /// From `a` to `b`. The notes of a list share the one line that goes to the list.
    pub(crate) path: Vec<P>,
}

/// How round a sheet's corners are on the page.
const CORNER: f32 = 14.;
/// A lower sheet is a row of the page's list, at the usual text size: the page's rows are 54 high
/// and its cards at least 100.
const ROW: f32 = 64.;
/// From here on the notes are small enough to be drawn over their lines, as dots are.
const SMALL: f32 = 0.7;
/// The rest of the Graph starts to appear.
const REST: f32 = 0.55;
/// It appears in this many steps, from the held note outwards.
const STEPS: u8 = 6;
/// How near an arrowhead is to the middle of its dot in the Graph.
const TIP: f32 = 7.;

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn toward(a: P, b: P, t: f32) -> P {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}

/// How far `t` is through the stretch of `len` that starts at `from`, 0 to 1.
fn share(t: f32, from: f32, len: f32) -> f32 {
    ((t - from) / len).clamp(0., 1.)
}

/// [`share`], slow at both ends.
fn smooth(t: f32, from: f32, len: f32) -> f32 {
    let t = share(t, from, len);
    t * t * (3. - 2. * t)
}

fn far(a: P, b: P) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// How much of a sheet's size is left: a note closes faster than it travels.
fn open(t: f32) -> f32 {
    (1. - t).powf(1.9)
}

/// A note on its way: a sheet, a closing sheet, a dot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sheet {
    /// x, y, width, height.
    pub(crate) rect: [f32; 4],
    pub(crate) radius: f32,
}

impl Sheet {
    fn centre(&self) -> P {
        let [x, y, w, h] = self.rect;
        [x + w / 2., y + h / 2.]
    }

    /// From its middle to its edge, in the direction `to` (of length 1).
    fn reach(&self, to: P) -> f32 {
        let (x, y) = (to[0].abs(), to[1].abs());
        let (w, h) = (self.rect[2] / 2., self.rect[3] / 2.);
        let side = (w / x).min(h / y);
        let (cx, cy) = (w - self.radius, h - self.radius);
        if side * x > cx && side * y > cy {
            let along = x * cx + y * cy;
            along
                + (along * along - cx * cx - cy * cy + self.radius * self.radius)
                    .max(0.)
                    .sqrt()
        } else {
            side
        }
    }
}

/// Where a note starts from, in a pane `tall` px high. One taller than the pane closes from the
/// part that shows, and one out of sight waits just past the edge it is behind.
pub(crate) fn home([x, y, w, h]: [f32; 4], tall: f32) -> [f32; 4] {
    if y >= tall {
        [x, y.min(tall + 6.), w, h.min(tall)]
    } else if y + h <= 0. {
        let h = h.min(tall);
        [x, -h - 6., w, h]
    } else {
        let top = y.max(-24.);
        [x, top, w, (y + h).min(tall + 24.) - top]
    }
}

/// The note's box: its place on the page closes to its dot's circle (middle and radius). With no dot
/// it stays where it is.
pub(crate) fn sheet_at(home: [f32; 4], dot: Option<(P, f32)>, t: f32) -> Sheet {
    let [x, y, w, h] = home;
    let round = |r: f32, w: f32, h: f32| r.min(w / 2.).min(h / 2.).max(0.);
    let Some((p, r)) = dot.filter(|_| t > 0.) else {
        return Sheet {
            rect: home,
            radius: round(CORNER, w, h),
        };
    };
    if t >= 1. {
        return Sheet {
            rect: [p[0] - r, p[1] - r, 2. * r, 2. * r],
            radius: r,
        };
    }
    let left = open(t);
    // by ratio, not by length: the size goes steadily all the way down to a dot's
    let e = 1. - (1. - left) * (1. - left);
    let side = |from: f32| (2. * r).powf(1. - e) * from.max(1.).powf(e);
    let (sw, sh) = (side(w), side(h));
    let c = toward([x + w / 2., y + h / 2.], p, t);
    Sheet {
        rect: [c[0] - sw / 2., c[1] - sh / 2., sw, sh],
        radius: round(lerp(r, CORNER, share(left, 0., 0.6)), sw, sh),
    }
}

/// How much of each part of a note shows, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look {
    /// The whole note.
    pub(crate) paper: f32,
    pub(crate) shadow: f32,
    pub(crate) outline: f32,
    /// The title in its place on the sheet.
    pub(crate) title: f32,
    /// How far the paper and the outline have become the dot's.
    pub(crate) dot: f32,
}

/// `row`: it starts as a row of the list, which has no outline. `goes`: it has a dot in the Graph;
/// without one it fades out.
pub(crate) fn look_at(row: bool, goes: bool, t: f32) -> Look {
    let edge = if !row {
        1.
    } else if goes {
        share(t, 0., 1. / 6.)
    } else {
        0.
    };
    let dot = if goes {
        smooth(1. - open(t), 0.7, 0.3)
    } else {
        0.
    };
    Look {
        paper: if goes { 1. } else { stay(t) },
        shadow: if row { 0. } else { 1. - share(t, 0., 0.3) },
        outline: edge * (1. - dot),
        title: 1. - smooth(t, 0., 0.12),
        dot,
    }
}

/// How much is left of what the Graph does not have.
fn stay(t: f32) -> f32 {
    1. - smooth(t, 0., 0.4)
}

/// One end of a line: its note at the start and now.
#[derive(Debug, Clone, Copy)]
pub(crate) struct End {
    pub(crate) home: [f32; 4],
    pub(crate) now: Sheet,
}

impl End {
    /// A point of the page as its note moves: words go with their sheet, what is beside it stays.
    fn ride(&self, p: P) -> P {
        let [x, y, w, h] = self.home;
        if p[0] < x || p[0] > x + w || p[1] < y || p[1] > y + h {
            return p;
        }
        let (c, k) = (self.now.centre(), self.now.rect[2] / w.max(1.));
        [
            c[0] + (p[0] - x - w / 2.) * k,
            c[1] + (p[1] - y - h / 2.) * k,
        ]
    }
}

/// A line's points: along its path on the page, then ever straighter from note to note, and in the
/// end the Graph's own line `to`. A line without a path is straight from the start. `list`: it goes to
/// the page's list, and its notes part sooner.
pub(crate) fn line_at(path: &[P], ends: [End; 2], to: [P; 2], list: bool, t: f32) -> Vec<P> {
    if t >= 1. {
        return to.to_vec();
    }
    let [a, b] = ends.map(|e| e.now.centre());
    let long = far(a, b);
    let u = toward([0., 0.], [b[0] - a[0], b[1] - a[1]], 1. / long.max(0.001));
    // under the dots, a line of the Graph goes on to their middles
    let out = 1. - smooth(t, SMALL, 1. - SMALL);
    let [ra, rb] = ends.map(|e| e.now.reach(u).min(long * 0.48) * out);
    let edges = [
        [a[0] + u[0] * ra, a[1] + u[1] * ra],
        [b[0] - u[0] * rb, b[1] - u[1] * rb],
    ];
    let (Some(&first), Some(&last), true) = (path.first(), path.last(), path.len() > 1) else {
        return edges.to_vec();
    };
    if t <= 0. {
        return path.to_vec();
    }
    let tie = smooth(t, 0.1, 0.25);
    let bend = 1. - smooth(t, 0.1, if list { 0.16 } else { 0.33 });
    let from = toward(ends[0].ride(first), edges[0], tie);
    let to = toward(ends[1].ride(last), edges[1], tie);
    if bend <= 0. {
        return vec![from, to];
    }
    let whole = length(path);
    let mut along = 0.;
    let mut before = first;
    path.iter()
        .enumerate()
        .map(|(i, &p)| {
            along += far(before, p);
            before = p;
            let s = if whole > 0. {
                along / whole
            } else {
                i as f32 / (path.len() - 1) as f32
            };
            // how far the path is off the straight way, laid over the new straight way
            let (was, now) = (toward(first, last, s), toward(from, to, s));
            [
                now[0] + (p[0] - was[0]) * bend,
                now[1] + (p[1] - was[1]) * bend,
            ]
        })
        .collect()
}

fn length(path: &[P]) -> f32 {
    path.windows(2).map(|w| far(w[0], w[1])).sum()
}

/// The middle of a line, where its sign stands.
pub(crate) fn middle(path: &[P]) -> Option<P> {
    let mut left = length(path) / 2.;
    for w in path.windows(2) {
        let l = far(w[0], w[1]);
        if left <= l && l > 0. {
            return Some(toward(w[0], w[1], left / l));
        }
        left -= l;
    }
    path.last().copied()
}

/// The path moved `by` px to its side, for a double line.
pub(crate) fn beside(path: &[P], by: f32) -> Vec<P> {
    let last = path.len().saturating_sub(1);
    path.iter()
        .enumerate()
        .map(|(i, p)| {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(last)]);
            let l = far(a, b).max(0.001);
            [p[0] - (b[1] - a[1]) / l * by, p[1] + (b[0] - a[0]) / l * by]
        })
        .collect()
}

/// How much of the rest of the Graph shows, `step` steps out from the held note.
fn rest_at(step: u8, t: f32) -> f32 {
    let t = share(share(t, REST, 1. - REST), 0.1 * f32::from(step), 0.5);
    1. - (1. - t).powi(4)
}

/// Names come when the dots have arrived.
pub(crate) fn names_at(t: f32) -> f32 {
    share(t, 0.93, 0.06)
}

/// A note of the page at this moment.
#[derive(Debug)]
pub(crate) struct NoteAt<'a> {
    key: &'a NoteKey,
    pub(crate) title: &'a str,
    pub(crate) held: bool,
    pub(crate) sheet: Sheet,
    pub(crate) look: Look,
    /// Its dot, an index into the frame's nodes.
    pub(crate) dot: Option<usize>,
    /// The left middle of its title, and the title's size.
    pub(crate) title_at: P,
    pub(crate) title_size: f32,
    home: [f32; 4],
    /// It starts as a row of the list.
    row: bool,
    /// From its dot's place to where it is.
    off: P,
}

/// A note of the page `t` of the way to its dot (middle and radius), on the canvas `b`.
fn note_at(
    n: &PageNote,
    dot: Option<(P, f32)>,
    t: f32,
    b: [f32; 4],
    text: f32,
    phone: bool,
) -> NoteAt<'_> {
    let row = n.rect[3] < ROW * text;
    let top_at = n.rect[1] - b[1];
    let home = home([n.rect[0] - b[0], top_at, n.rect[2], n.rect[3]], b[3]);
    let sheet = sheet_at(home, dot, t);
    // where the page sets the first line of its titles (`lines::view`)
    let left = match (phone, n.held) {
        (true, true) => 34.,
        (true, false) => 14.,
        _ => 18.,
    };
    let (top, title_size) = if n.held {
        (16. + 11. * text, 16. * text)
    } else if row {
        (6. + 10. * text, 14. * text)
    } else {
        (22. + 29. * text, 16. * text)
    };
    let k = sheet.rect[2] / home[2].max(1.);
    let c = sheet.centre();
    NoteAt {
        key: &n.key,
        title: &n.title,
        held: n.held,
        sheet,
        look: look_at(row, dot.is_some(), t),
        dot: None,
        title_at: [
            sheet.rect[0] + left * k,
            sheet.rect[1] + (top + top_at - home[1]) * k,
        ],
        title_size,
        home,
        row,
        off: dot.map_or([0., 0.], |(p, _)| [c[0] - p[0], c[1] - p[1]]),
    }
}

/// A line of the page at this moment.
#[derive(Debug)]
pub(crate) struct LineAt {
    pub(crate) kind: Filter,
    pub(crate) path: Vec<P>,
    pub(crate) fade: f32,
    /// Its line in the Graph, an index into the frame's edges.
    pub(crate) edge: Option<usize>,
    /// How far its look has become that line's.
    pub(crate) turned: f32,
    /// The sign it has on the page.
    sign: Option<Tile>,
    /// The arrowhead: its point, its direction, and how much of it shows.
    pub(crate) arrow: Option<(P, P, f32)>,
}

/// What a line of the Graph does meanwhile.
#[derive(Debug)]
pub(crate) enum EdgeAt {
    /// A line of the page is drawn for it.
    Page,
    /// It appears in its place, at this step.
    Rest(u8),
    /// It appears at this step, and follows a note of the page.
    Tied(u8, DrawEdge),
}

/// The Graph's picture on the way from the page.
#[derive(Debug)]
pub(crate) struct Turn<'a> {
    t: f32,
    /// The held note last: it is on top.
    pub(crate) notes: Vec<NoteAt<'a>>,
    pub(crate) lines: Vec<LineAt>,
    /// For each of the frame's edges.
    pub(crate) edges: Vec<EdgeAt>,
    /// The page's notes that have a dot, by their place in the scene: indexes into `notes`.
    at: HashMap<u32, usize>,
    /// The rest appears from here outwards, and is all there this far away.
    hub: P,
    wide: f32,
}

impl<'a> Turn<'a> {
    /// `b` is where the canvas is in the window, `text` the system's text scale; `phone` says which of
    /// its two layouts the page had.
    pub(crate) fn new(
        from: &'a FromPage,
        t: f32,
        f: &Frame,
        scene: &Scene,
        b: [f32; 4],
        text: f32,
        phone: bool,
    ) -> Self {
        let size = [b[2], b[3]];
        let mut order: Vec<&PageNote> = from.notes.iter().collect();
        order.sort_by_key(|n| n.held);
        let mut at: HashMap<u32, usize> = HashMap::new();
        for (i, n) in order.iter().enumerate() {
            if let Some(&ix) = scene.by_path.get(n.key.as_str()) {
                at.entry(ix).or_insert(i);
            }
        }
        let mut dots: Vec<Option<usize>> = vec![None; order.len()];
        for (d, n) in f.nodes.iter().enumerate() {
            if let Some(&i) = at.get(&n.ix) {
                dots[i] = Some(d);
            }
        }
        at.retain(|_, i| dots[*i].is_some());
        // the held note's title is not on its sheet when it is on its way to be its name
        let named = |ix: u32| {
            let mut labels = f.labels.iter();
            labels.any(|l| l.node == Some(ix) && l.style != LabelStyle::Excerpt)
        };
        let notes: Vec<NoteAt<'a>> = order
            .into_iter()
            .zip(dots)
            .map(|(n, dot)| {
                let d = dot.and_then(|d| f.nodes.get(d));
                let mut note = note_at(n, d.map(|d| (d.p, d.r)), t, b, text, phone);
                note.dot = dot;
                // the others' go with the page's words, which are drawn over this
                if !n.held || d.is_some_and(|d| named(d.ix)) {
                    note.look.title = 0.;
                }
                note
            })
            .collect();
        let hub = notes
            .iter()
            .rev()
            .find_map(|n| f.nodes.get(n.dot?))
            .map_or([size[0] / 2., size[1] / 2.], |n| n.p);
        let mut turn = Self {
            t,
            notes,
            lines: Vec::new(),
            edges: Vec::new(),
            at,
            hub,
            wide: (size[0].hypot(size[1]) / 2.).max(1.),
        };
        turn.lay_lines(from, [b[0], b[1]], f, scene);
        turn
    }

    /// Two notes have one line in the Graph. The strongest of the page's lines between them becomes
    /// it, and the others fade out.
    fn lay_lines(&mut self, from: &FromPage, o: P, f: &Frame, scene: &Scene) {
        let pair = |a: u32, b: u32| (a.min(b), a.max(b));
        let place = |k: &NoteKey| {
            let ix = scene.by_path.get(k.as_str()).copied();
            ix.filter(|ix| self.at.contains_key(ix))
        };
        let mut claims: HashMap<(u32, u32), usize> = HashMap::new();
        for (l, line) in from.lines.iter().enumerate() {
            if let (Some(a), Some(b)) = (place(&line.a), place(&line.b)) {
                claims.insert(pair(a, b), l);
            }
        }
        // each line's edge, and whether the edge runs the same way
        let mut found: Vec<Option<(usize, bool)>> = vec![None; from.lines.len()];
        let mut edges = Vec::with_capacity(f.edges.len());
        for (i, e) in f.edges.iter().enumerate() {
            let step = self.step(e.a).max(self.step(e.b));
            let ends = match e.src.and_then(|s| scene.edges.get(s as usize)) {
                Some(s) => {
                    if let Some(&l) = claims.get(&pair(s.a, s.b)) {
                        found[l] = Some((i, place(&from.lines[l].a) == Some(s.a)));
                        edges.push(EdgeAt::Page);
                        continue;
                    }
                    [self.at.get(&s.a), self.at.get(&s.b)].map(|i| i.map(|i| self.notes[*i].off))
                }
                // a line to an area does not say which note it is from: its end is at the note's dot
                None => [e.a, e.b].map(|p| {
                    let here = |n: &&NoteAt<'_>| {
                        n.dot
                            .and_then(|d| f.nodes.get(d))
                            .is_some_and(|d| far(d.p, p) < 0.5)
                    };
                    self.notes.iter().find(here).map(|n| n.off)
                }),
            };
            edges.push(if ends == [None, None] {
                EdgeAt::Rest(step)
            } else {
                let [a, b] = ends.map(Option::unwrap_or_default);
                let mut e = e.clone();
                e.a = [e.a[0] + a[0], e.a[1] + a[1]];
                e.b = [e.b[0] + b[0], e.b[1] + b[1]];
                e.mark = [
                    e.mark[0] + (a[0] + b[0]) / 2.,
                    e.mark[1] + (a[1] + b[1]) / 2.,
                ];
                EdgeAt::Tied(step, e)
            });
        }
        let note = |k: &NoteKey| self.notes.iter().find(|n| n.key == k);
        let lines = from.lines.iter().zip(found).enumerate();
        self.lines = lines
            .filter_map(|(l, (line, found))| {
                // the notes of a list start on one line: until they part, only one of them draws it
                let again = line.path.len() > 1
                    && from.lines[..l].iter().any(|other| other.path == line.path);
                let ends = [note(&line.a)?, note(&line.b)?];
                let path: Vec<P> = line
                    .path
                    .iter()
                    .map(|p| [p[0] - o[0], p[1] - o[1]])
                    .collect();
                Some(self.line(line.kind, &path, ends, found, again, f))
            })
            .collect();
        self.edges = edges;
    }

    fn line(
        &self,
        kind: Filter,
        path: &[P],
        ends: [&NoteAt<'_>; 2],
        found: Option<(usize, bool)>,
        again: bool,
        f: &Frame,
    ) -> LineAt {
        let t = self.t;
        let edge = found.and_then(|(i, same)| f.edges.get(i).map(|e| (i, same, e)));
        let [a, b] = ends.map(|n| n.sheet.centre());
        let to = match edge {
            Some((_, true, e)) => [e.a, e.b],
            Some((_, false, e)) => [e.b, e.a],
            None => [a, b],
        };
        let list = ends.iter().any(|n| n.row);
        let on = line_at(
            path,
            ends.map(|n| End {
                home: n.home,
                now: n.sheet,
            }),
            to,
            list,
            t,
        );
        let mut fade = if path.len() < 2 {
            smooth(t, 0.19, 0.62)
        } else if again {
            share(t, 0.1, 0.25)
        } else {
            1.
        };
        if edge.is_none() {
            fade *= stay(t);
        }
        LineAt {
            kind,
            path: on,
            fade,
            edge: found.map(|(i, _)| i),
            turned: smooth(t, 0.3, 0.4),
            // a line to the list has none
            sign: kind.look().1.filter(|_| !list),
            arrow: edge.filter(|(_, _, e)| e.arrow).and_then(|(_, same, _)| {
                let (from, to, n) = if same {
                    (a, b, ends[1])
                } else {
                    (b, a, ends[0])
                };
                let long = far(from, to);
                if long < 2. * TIP {
                    return None;
                }
                let u = [(to[0] - from[0]) / long, (to[1] - from[1]) / long];
                let back = lerp(
                    n.sheet.reach(u).min(long * 0.48),
                    TIP,
                    smooth(t, SMALL, 1. - SMALL),
                );
                let tip = [to[0] - u[0] * back, to[1] - u[1] * back];
                Some((tip, u, smooth(t, 0.45, 0.3)))
            }),
        }
    }

    /// How many steps out from the held note a place is.
    fn step(&self, p: P) -> u8 {
        let k = far(self.hub, p) / self.wide * f32::from(STEPS);
        (k as u8).min(STEPS - 1)
    }

    /// The notes are small: they are drawn over their lines from here on.
    pub(crate) fn small(&self) -> bool {
        self.t >= SMALL
    }

    /// How much of the Graph's lines at `step` shows: they come a little after their dots.
    pub(crate) fn lines_at(&self, step: u8) -> f32 {
        rest_at(step, self.t).powi(2)
    }

    /// The signs on a line of the page, and how much of each shows. `next` is the one the Graph has
    /// there.
    pub(crate) fn signs(&self, l: &LineAt, next: Option<Tile>) -> [(Option<Tile>, f32); 2] {
        if l.sign == next {
            [(None, 0.), (next, l.fade)]
        } else {
            [
                (l.sign, l.fade * (1. - smooth(self.t, 0.31, 0.62))),
                (next, l.fade * share(self.t, 0.5, 0.5)),
            ]
        }
    }

    /// How much of the rings round open areas shows.
    pub(crate) fn rings(&self) -> f32 {
        rest_at(3, self.t)
    }

    /// How much shows of what belongs to a dot that has arrived.
    pub(crate) fn names(&self) -> f32 {
        names_at(self.t)
    }

    /// The radius of a dot or an area's disc that is not on the page, and how much of it shows.
    pub(crate) fn node(&self, n: &DrawNode) -> Option<(f32, f32)> {
        if self.at.contains_key(&n.ix) {
            None
        } else if n.style.is_fold() {
            Some((n.r, rest_at(4, self.t)))
        } else {
            let shown = rest_at(self.step(n.p), self.t);
            Some((n.r * lerp(0.3, 1., shown), shown))
        }
    }

    /// Where a label is, and how much of it shows.
    pub(crate) fn label(&self, l: &DrawLabel) -> (P, f32) {
        let off = l
            .node
            .and_then(|ix| self.at.get(&ix))
            .map_or([0., 0.], |&i| self.notes[i].off);
        let shown = if l.style == LabelStyle::Count {
            rest_at(4, self.t)
        } else {
            self.names()
        };
        ([l.p[0] + off[0], l.p[1] + off[1]], shown)
    }

    /// The held note's title goes all the way and becomes its name `l`: where it is and its size,
    /// from the title's to `size`.
    pub(crate) fn name(&self, l: &DrawLabel, size: f32) -> Option<(P, f32)> {
        let n = self.notes.get(*self.at.get(&l.node?)?)?;
        if !n.held || l.style == LabelStyle::Excerpt {
            return None;
        }
        let k = n.sheet.rect[2] / n.home[2].max(1.);
        Some((
            toward(n.title_at, self.label(l).0, smooth(self.t, 0.12, 0.75)),
            (n.title_size * k).max(size),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::scene::{EdgeStyle, NodeStyle, SEdge};
    use super::*;
    use delu_graph::{EdgeId, EdgeType};

    const PANE: [f32; 2] = [1000., 700.];
    const RECT: [f32; 4] = [100., 80., 320., 260.];
    const DOT: (P, f32) = ([640., 410.], 6.);

    fn steps() -> impl Iterator<Item = f32> {
        (0..=1000).map(|i| i as f32 / 1000.)
    }

    fn near(a: P, b: P, by: f32) -> bool {
        far(a, b) <= by
    }

    fn ends(t: f32) -> [End; 2] {
        let (a, b) = ([40., 60., 300., 400.], [560., 90., 280., 180.]);
        [
            End {
                home: a,
                now: sheet_at(a, Some(DOT), t),
            },
            End {
                home: b,
                now: sheet_at(b, Some(([300., 200.], 4.)), t),
            },
        ]
    }

    const TO: [P; 2] = [[640., 410.], [300., 200.]];

    #[test]
    fn a_sheet_starts_as_the_page_has_it_and_ends_as_the_dot() {
        let page = sheet_at(RECT, Some(DOT), 0.);
        assert_eq!((page.rect, page.radius), (RECT, CORNER));
        let dot = sheet_at(RECT, Some(DOT), 1.);
        assert_eq!((dot.rect, dot.radius), ([634., 404., 12., 12.], 6.));
        // a note without a dot stays
        assert_eq!(sheet_at(RECT, None, 1.).rect, RECT);
    }

    #[test]
    fn a_sheet_closes_without_a_jump() {
        for rect in [RECT, [20., 600., 300., 54.], [0., 0., 0., 0.]] {
            let mut before = sheet_at(rect, Some(DOT), 0.001);
            for t in steps().skip(2) {
                let now = sheet_at(rect, Some(DOT), t);
                for (a, b) in now.rect.iter().zip(before.rect) {
                    assert!(a.is_finite() && (a - b).abs() < 3., "{rect:?} at {t}");
                }
                assert!(now.rect[2] <= before.rect[2].max(12.) + 0.01);
                assert!(now.radius <= now.rect[2] / 2. + 0.01);
                assert!((now.radius - before.radius).abs() < 0.5);
                before = now;
            }
        }
    }

    #[test]
    fn a_sheet_out_of_sight_waits_at_the_edge_and_a_tall_one_closes_from_what_shows() {
        assert_eq!(home(RECT, 700.), RECT);
        assert_eq!(home([0., 3000., 300., 200.], 700.)[1], 706.);
        assert_eq!(home([0., -3000., 300., 200.], 700.)[1], -206.);
        assert_eq!(home([0., -500., 300., 2000.], 700.), [0., -24., 300., 748.]);
    }

    #[test]
    fn what_shows_of_a_note_at_both_ends() {
        let card = look_at(false, true, 0.);
        assert_eq!((card.paper, card.outline, card.title), (1., 1., 1.));
        assert_eq!((card.shadow, card.dot), (1., 0.));
        let row = look_at(true, true, 0.);
        assert_eq!((row.outline, row.shadow), (0., 0.));
        for row in [true, false] {
            let dot = look_at(row, true, 1.);
            assert_eq!((dot.paper, dot.dot), (1., 1.));
            assert_eq!((dot.outline, dot.title, dot.shadow), (0., 0., 0.));
            assert_eq!(look_at(row, false, 1.).paper, 0.);
        }
        assert_eq!(look_at(false, false, 0.).paper, 1.);
    }

    #[test]
    fn a_line_starts_on_its_path_and_ends_as_the_graphs() {
        let path = [[200., 100.], [340., 100.], [450., 160.], [580., 160.]];
        for list in [true, false] {
            assert_eq!(line_at(&path, ends(0.), TO, list, 0.), path);
            assert_eq!(line_at(&path, ends(1.), TO, list, 1.), TO);
        }
    }

    #[test]
    fn a_line_moves_without_a_jump_and_is_never_nan() {
        let paths: [&[P]; 5] = [
            &[],
            &[[200., 100.]],
            &[[200., 100.], [580., 100.]],
            &[[200., 100.], [200., 100.], [200., 100.]],
            &[[200., 100.], [340., 100.], [450., 160.], [580., 160.]],
        ];
        for path in paths {
            for list in [true, false] {
                let mut before: Option<[P; 3]> = None;
                for t in steps() {
                    let now = line_at(path, ends(t), TO, list, t);
                    assert!(
                        now.iter().flatten().all(|v| v.is_finite()),
                        "{path:?} at {t}"
                    );
                    let marks = [now[0], middle(&now).unwrap(), now[now.len() - 1]];
                    if let Some(b) = before {
                        for (a, b) in marks.iter().zip(b) {
                            assert!(near(*a, b, 6.), "{path:?} at {t}: {a:?} {b:?}");
                        }
                    }
                    before = Some(marks);
                }
            }
        }
        // two notes at one place
        let same = [ends(0.5)[0]; 2];
        let now = line_at(&[], same, TO, false, 0.5);
        assert!(now.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn a_line_leaves_a_note_at_its_edge() {
        let dot = Sheet {
            rect: [0., 0., 12., 12.],
            radius: 6.,
        };
        for to in [[1., 0.], [0., -1.], [0.6, 0.8]] {
            assert!((dot.reach(to) - 6.).abs() < 0.001);
        }
        let sheet = Sheet {
            rect: [0., 0., 200., 100.],
            radius: 14.,
        };
        assert_eq!(sheet.reach([1., 0.]), 100.);
        assert_eq!(sheet.reach([0., 1.]), 50.);
    }

    #[test]
    fn the_rest_comes_from_the_held_note_outwards_and_is_all_there_at_the_end() {
        for step in 0..STEPS {
            assert_eq!(rest_at(step, REST), 0.);
            assert_eq!(rest_at(step, 1.), 1.);
            assert!(rest_at(step, 0.7) >= rest_at(step + 1, 0.7));
        }
        assert_eq!((names_at(0.9), names_at(1.)), (0., 1.));
    }

    #[test]
    fn a_double_line_runs_on_both_sides() {
        assert_eq!(beside(&[[0., 0.], [10., 0.]], 2.), [[0., 2.], [10., 2.]]);
        assert!(beside(&[], 2.).is_empty());
        assert_eq!(middle(&[[0., 0.], [10., 0.], [10., 10.]]), Some([10., 0.]));
        assert_eq!(middle(&[]), None);
    }

    fn key(i: u32) -> NoteKey {
        NoteKey::new(format!("n{i}.md")).unwrap()
    }

    /// Four notes in the Graph, all linked with the first; the page has the first three, and one
    /// that the Graph lacks.
    fn graph() -> (FromPage, Scene, Frame) {
        let (mut scene, mut f) = (Scene::default(), Frame::default());
        for i in 0..4 {
            scene.by_path.insert(format!("n{i}.md"), i);
            f.nodes.push(DrawNode {
                ix: i,
                p: [500. + i as f32 * 60., 350.],
                r: 5.,
                style: NodeStyle::Normal,
            });
        }
        for (i, (a, b)) in [(0, 1), (2, 0), (0, 3), (1, 2)].into_iter().enumerate() {
            scene.edges.push(SEdge {
                a,
                b,
                rels: vec![(
                    EdgeType::LinksTo,
                    EdgeId::derive(EdgeType::LinksTo, &a.to_string(), &b.to_string(), ""),
                )],
                mask: Filter::Links.bit(),
            });
            let (a, b) = (f.nodes[a as usize].p, f.nodes[b as usize].p);
            f.edges.push(DrawEdge {
                a,
                b,
                style: EdgeStyle::LinkFocus,
                arrow: true,
                tile: None,
                count: 1,
                src: Some(i as u32),
                vis: true,
                mark: toward(a, b, 0.5),
            });
        }
        let note = |i: u32, held: bool| PageNote {
            key: key(i),
            rect: [i as f32 * 200., 100., 180., 160.],
            title: format!("Note {i}"),
            held,
        };
        let line = |b: u32| PageLine {
            a: key(0),
            b: key(b),
            kind: Filter::Links,
            path: vec![[90., 180.], [b as f32 * 200. + 90., 180.]],
        };
        let from = FromPage {
            pane: [0., 0., PANE[0], PANE[1]],
            notes: vec![
                note(0, true),
                note(1, false),
                note(2, false),
                note(9, false),
            ],
            lines: vec![line(1), line(2), line(9)],
        };
        (from, scene, f)
    }

    #[test]
    fn no_note_and_no_line_is_drawn_twice_and_what_is_tied_follows() {
        let (from, scene, f) = graph();
        let turn = Turn::new(
            &from,
            0.6,
            &f,
            &scene,
            [0., 0., PANE[0], PANE[1]],
            1.,
            false,
        );
        assert!(turn.notes.last().unwrap().held);
        let drawn = f.nodes.iter().filter(|n| turn.node(n).is_some()).count();
        assert_eq!(drawn, 1, "only the note that is not on the page");
        assert!(matches!(turn.edges[0], EdgeAt::Page));
        assert!(matches!(turn.edges[1], EdgeAt::Page));
        assert!(matches!(turn.edges[2], EdgeAt::Tied(..)));
        assert!(matches!(turn.edges[3], EdgeAt::Tied(..)));
        assert_eq!(turn.lines[1].edge, Some(1));
        assert_eq!(turn.lines[2].edge, None);
        assert_eq!(turn.lines[2].fade, 0., "its note is not in the Graph");
    }

    #[test]
    fn at_the_end_every_part_is_where_the_graph_has_it() {
        let (from, scene, f) = graph();
        let turn = Turn::new(&from, 1., &f, &scene, [0., 0., PANE[0], PANE[1]], 1., false);
        for n in &turn.notes {
            if let Some(d) = n.dot.map(|d| &f.nodes[d]) {
                assert_eq!(n.sheet.rect, [d.p[0] - d.r, d.p[1] - d.r, 10., 10.]);
            } else {
                assert_eq!(n.look.paper, 0.);
            }
        }
        assert_eq!(turn.lines[0].path, [f.edges[0].a, f.edges[0].b]);
        // this one runs the other way in the Graph
        assert_eq!(turn.lines[1].path, [f.edges[1].b, f.edges[1].a]);
        assert_eq!(turn.lines[1].fade, 1.);
        let (tip, _, shown) = turn.lines[1].arrow.unwrap();
        assert!(near(tip, [f.edges[1].b[0] + TIP, f.edges[1].b[1]], 0.01));
        assert_eq!(shown, 1.);
        for (e, i) in turn.edges.iter().zip(&f.edges) {
            if let EdgeAt::Tied(_, e) = e {
                assert!(near(e.a, i.a, 0.01) && near(e.b, i.b, 0.01));
            }
        }
        assert_eq!(turn.node(&f.nodes[3]), Some((5., 1.)));
    }

    #[test]
    fn notes_of_a_list_start_on_one_line() {
        let (mut from, scene, f) = graph();
        from.lines[1].path = from.lines[0].path.clone();
        let turn = Turn::new(&from, 0., &f, &scene, [0., 0., PANE[0], PANE[1]], 1., false);
        assert_eq!((turn.lines[0].fade, turn.lines[1].fade), (1., 0.));
        let turn = Turn::new(
            &from,
            0.5,
            &f,
            &scene,
            [0., 0., PANE[0], PANE[1]],
            1.,
            false,
        );
        assert_eq!((turn.lines[0].fade, turn.lines[1].fade), (1., 1.));
    }
}
