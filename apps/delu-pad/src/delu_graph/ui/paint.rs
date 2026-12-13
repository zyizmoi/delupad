//! Paints a [Frame] on the Graph canvas: flat fills and strokes, one path per line style, quads for notes,
//! at most 80 shaped labels (CONSTITUTION: opaque, no gradients, no blur, nothing animated at rest).

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::*;

use super::scene::{DrawEdge, EdgeStyle, Frame, LabelStyle, NodeStyle, Tile};
use crate::delu_reader::kinds;
use crate::delu_theme::{self as delu, Token};
use crate::theme;

fn tok(t: Token) -> Hsla {
    delu::color(t)
}

/// A colour mixed between two tokens (the card fill travels from the dot's ink
/// to `--raised` as the dot opens).
pub(crate) fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    Hsla {
        h: a.h + (b.h - a.h) * t,
        s: a.s + (b.s - a.s) * t,
        l: a.l + (b.l - a.l) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn pt(p: [f32; 2], o: Point<Pixels>) -> Point<Pixels> {
    point(o.x + px(p[0]), o.y + px(p[1]))
}

/// The plum of tensions (line, tint, ink): the one coloured line.
pub(crate) fn plum() -> kinds::Hue {
    kinds::style(delu_annot::Kind::Contradiction).hue()
}

thread_local! {
    /// Shaped labels by text, size, style and colour. Bounded: cleared when it passes 512 lines.
    /// The colour bits are part of the key: GPUI bakes the run colour into the shaped
    /// line, so sharing one entry across colours would paint labels in the first
    /// colour ever shaped (Note in Ink2, then NoteDim in Ink3 reusing it).
    static SHAPED: RefCell<HashMap<(String, u32, u8, [u32; 4]), ShapedLine>> =
        RefCell::new(HashMap::new());
}

#[cfg(test)]
thread_local! {
    /// Line groups cut, for the structural path tests: a moved path must not be cut again.
    pub(crate) static LINE_PATHS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 0 = UI sans, 1 = mono, 2 = serif (the writer's words).
fn family_named(kind: u8) -> &'static str {
    match kind {
        1 => theme::MONO_FONT,
        2 => theme::PROSE_FONT,
        _ => theme::UI_FONT,
    }
}

/// Shapes (or reuses) a line of text.
pub(crate) fn shape(
    text: &str,
    size: f32,
    weight: f32,
    mono: bool,
    color: Hsla,
    window: &mut Window,
) -> ShapedLine {
    shape_inner(text, size, weight, u8::from(mono), color, window)
}

/// Shapes a line in family `kind` (0 sans, 1 mono, 2 serif).
pub(crate) fn shape_kind(
    text: &str,
    size: f32,
    weight: f32,
    kind: u8,
    color: Hsla,
    window: &mut Window,
) -> ShapedLine {
    shape_inner(text, size, weight, kind, color, window)
}

fn shape_inner(
    text: &str,
    size: f32,
    weight: f32,
    kind: u8,
    color: Hsla,
    window: &mut Window,
) -> ShapedLine {
    let key = (
        text.to_owned(),
        (size * 10.) as u32,
        (weight / 50.) as u8
            | if kind == 1 { 0x80 } else { 0 }
            | if kind == 2 { 0x20 } else { 0 }
            | (u8::from(theme::dark()) << 6),
        [
            color.h.to_bits(),
            color.s.to_bits(),
            color.l.to_bits(),
            color.a.to_bits(),
        ],
    );
    let hit = SHAPED.with(|s| s.borrow().get(&key).cloned());
    if let Some(l) = hit {
        return l;
    }
    let mut f = font(family_named(kind));
    f.weight = FontWeight(weight);
    let run = TextRun {
        len: text.len(),
        font: f,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(size),
        &[run],
        None,
    );
    SHAPED.with(|s| {
        let mut s = s.borrow_mut();
        if s.len() > 512 {
            s.clear();
        }
        s.insert(key, line.clone());
    });
    line
}

/// Paints text with its left edge (or centre) at x and its middle at y, over a paper halo so a line never runs through a letter.
pub(crate) fn text(
    window: &mut Window,
    cx: &mut App,
    o: Point<Pixels>,
    p: [f32; 2],
    s: &str,
    size: f32,
    weight: f32,
    mono: bool,
    color: Hsla,
    centre: bool,
    halo: bool,
) {
    let line = shape(s, size, weight, mono, color, window);
    let w = f32::from(line.width);
    let lh = size * 1.25;
    let x = if centre { p[0] - w / 2. } else { p[0] };
    if halo {
        let b = Bounds::new(
            pt([x - 2., p[1] - lh / 2. - 1.], o),
            gpui::size(px(w + 4.), px(lh + 2.)),
        );
        window.paint_quad(fill(b, tok(Token::Paper)).corner_radii(px(3.)));
    }
    let _ = line.paint(
        pt([x, p[1] - lh / 2.], o),
        px(lh),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}
/// [`text`] in the serif face: the writer's own words (idea labels, slice 6).
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_serif(
    window: &mut Window,
    cx: &mut App,
    o: Point<Pixels>,
    p: [f32; 2],
    s: &str,
    size: f32,
    weight: f32,
    color: Hsla,
    centre: bool,
    halo: bool,
) {
    let line = shape_kind(s, size, weight, 2, color, window);
    let w = f32::from(line.width);
    let lh = size * 1.25;
    let x = if centre { p[0] - w / 2. } else { p[0] };
    if halo {
        let b = Bounds::new(
            pt([x - 2., p[1] - lh / 2. - 1.], o),
            gpui::size(px(w + 4.), px(lh + 2.)),
        );
        window.paint_quad(fill(b, tok(Token::Paper)).corner_radii(px(3.)));
    }
    let _ = line.paint(
        pt([x, p[1] - lh / 2.], o),
        px(lh),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

pub(crate) struct Stroke {
    color: Hsla,
    pub(crate) width: f32,
    dash: Option<[f32; 2]>,
}

impl Stroke {
    /// This stroke in another opacity (a sample preview fading its lines in).
    pub(crate) fn faded(self, alpha: f32) -> Self {
        Self {
            color: self.color.opacity(alpha),
            ..self
        }
    }

    /// The stroke's colour, for painting the path it built.
    pub(crate) fn color(&self) -> Hsla {
        self.color
    }
}

pub(crate) fn stroke_of(s: EdgeStyle, proposed: bool, count: u16) -> Stroke {
    let (color, width, dash) = match s {
        EdgeStyle::Link => (tok(Token::Rule2), 1., None),
        EdgeStyle::LinkFocus => (tok(Token::Ink3), 1.5, None),
        EdgeStyle::Similar => (tok(Token::Rule3), 1., Some([2., 3.])),
        EdgeStyle::Question => (tok(Token::Ink3), 1., None),
        EdgeStyle::Cites => (tok(Token::Ink4), 1., None),
        EdgeStyle::Tag => (tok(Token::Rule3), 1., Some([1., 4.])),
        EdgeStyle::Supports => (tok(Token::Ink2), 1.5, None),
        EdgeStyle::Expands => (tok(Token::Ink3), 1.5, Some([4., 3.])),
        EdgeStyle::Tension => (plum().line, 1.5, None),
        EdgeStyle::Path => (tok(Token::Ink), 2., None),
        EdgeStyle::Agg => (
            tok(Token::Rule2),
            1. + (f32::from(count).sqrt() / 3.).min(2.),
            None,
        ),
        EdgeStyle::Dim | EdgeStyle::All => (tok(Token::Rule), 1., None),
    };
    Stroke {
        color: if proposed { tok(Token::Ink4) } else { color },
        width,
        dash,
    }
}

pub(crate) fn line_path(
    edges: &[&DrawEdge],
    o: Point<Pixels>,
    st: &Stroke,
    offset: f32,
) -> Option<Path> {
    #[cfg(test)]
    LINE_PATHS.with(|n| n.set(n.get() + 1));
    let mut b = PathBuilder::stroke(px(st.width));
    if let Some([on, off]) = st.dash {
        b = b.dash_array(&[px(on), px(off)]);
    }
    for e in edges {
        let (dx, dy) = (e.b[0] - e.a[0], e.b[1] - e.a[1]);
        let l = (dx * dx + dy * dy).sqrt().max(0.001);
        let (nx, ny) = (-dy / l * offset, dx / l * offset);
        b.move_to(pt([e.a[0] + nx, e.a[1] + ny], o));
        b.line_to(pt([e.b[0] + nx, e.b[1] + ny], o));
    }
    b.build().ok()
}

/// The arrowheads of `edges` as one fill path (one tessellation and one paint call, not one per line).
fn arrows_path(edges: &[&DrawEdge], o: Point<Pixels>) -> Option<Path> {
    let mut b = PathBuilder::fill();
    let mut any = false;
    for e in edges.iter().filter(|e| e.arrow) {
        any |= add_arrow(&mut b, o, e);
    }
    if any { b.build().ok() } else { None }
}

/// Adds one arrowhead to `b`; false when the line is too short for one.
fn add_arrow(b: &mut PathBuilder, o: Point<Pixels>, e: &DrawEdge) -> bool {
    let (dx, dy) = (e.b[0] - e.a[0], e.b[1] - e.a[1]);
    let l = (dx * dx + dy * dy).sqrt();
    if l < 14. {
        return false;
    }
    let (ux, uy) = (dx / l, dy / l);
    // Stop at the note's edge, not its centre.
    let tip = [e.b[0] - ux * 7., e.b[1] - uy * 7.];
    let base = [tip[0] - ux * 5., tip[1] - uy * 5.];
    let (px_, py_) = (-uy * 2.6, ux * 2.6);
    b.move_to(pt(tip, o));
    b.line_to(pt([base[0] + px_, base[1] + py_], o));
    b.line_to(pt([base[0] - px_, base[1] - py_], o));
    b.close();
    true
}

fn arrow(window: &mut Window, o: Point<Pixels>, e: &DrawEdge, color: Hsla) {
    let mut b = PathBuilder::fill();
    if add_arrow(&mut b, o, e)
        && let Ok(p) = b.build()
    {
        window.paint_path(p, color);
    }
}

/// How much of the frame to draw. The picture at rest is always [Detail::Full]; while the view moves (a drag, a wheel or
/// pinch zoom, see `canvas::Motion`) the canvas draws [Detail::Pan] or [Detail::Zoom], which leave out what the eye
/// cannot read in motion, and the settle frame draws everything again (nothing is kept from the lighter frame).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Detail {
    /// Everything: dashed lines, glyph tiles and count pills, every label.
    #[default]
    Full,
    /// The view is being dragged: the cached lines move; dashed lines (their many short strokes are the dearest to cut
    /// into tiles), tiles and the lower labels wait for the settle.
    Pan,
    /// The view is being zoomed: as [Detail::Pan], and the lines are stroked only where the canvas shows them (a zoom
    /// changes every line, so the margin kept for a pan would be stroked again on every step).
    Zoom,
    /// The camera is flying to a new zoom (G5: a zoom button, Fit, an area opening): as [Detail::Zoom], and the
    /// semantic-zoom labels come along, because labels arriving as they can be read is the point of the move.
    Camera,
}

impl Detail {
    /// Labels drawn while moving (areas first, then the notes by rank).
    pub(crate) const MOVING_LABELS: usize = 40;

    fn moving(self) -> bool {
        self != Self::Full
    }
}

/// What a paint drew: the tests compare the rest picture before a move and after it settles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PaintStats {
    pub(crate) paths: usize,
    pub(crate) quads: usize,
    pub(crate) labels: usize,
    pub(crate) tiles: usize,
}

/// Where the camera and the canvas were when a path was built (screen = (world - cam) * zoom + size / 2 + origin).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct View {
    pub(crate) cam: [f32; 2],
    pub(crate) zoom: f32,
    pub(crate) size: [f32; 2],
    pub(crate) origin: [f32; 2],
}

impl View {
    /// How far everything built at `built` has moved on screen since, or None when it was not a pure pan (a zoom or a
    /// resize changes the geometry, not only the place).
    fn shift_from(&self, built: &View) -> Option<[f32; 2]> {
        (self.zoom == built.zoom && self.size == built.size).then(|| {
            [
                (built.cam[0] - self.cam[0]) * self.zoom + self.origin[0] - built.origin[0],
                (built.cam[1] - self.cam[1]) * self.zoom + self.origin[1] - built.origin[1],
            ]
        })
    }
}

/// A line group's paths and the view they were built for.
struct Built {
    view: View,
    paths: Vec<Path>,
    used: bool,
    /// Stroked for the canvas only (a zoom frame): good for this exact view, not for a pan, which needs the margin.
    visible_only: bool,
}

/// The line paths kept between frames. A pan moves them (`Path::transformed`, one pass over the curves) instead of
/// stroking every line again: GPUI documents this as the way to paint a built path at another scroll position. The
/// owner clears it when the lines themselves change (see `canvas::Epoch`); a pan further than [Self::MARGIN] rebuilds,
/// because lines past the margin were never collected.
#[derive(Default)]
pub(crate) struct PathCache {
    groups: HashMap<(u8, bool, u16, bool, u32), Built>,
    /// Groups stroked, and groups moved or reused, since the cache was made (for tests and the probe).
    pub(crate) built: usize,
    pub(crate) reused: usize,
}

impl PathCache {
    /// The pixels past the canvas in which lines are collected and kept (`Params::line_margin`).
    pub(crate) const MARGIN: f32 = 360.;

    pub(crate) fn clear(&mut self) {
        self.groups.clear();
    }

    fn get(
        &mut self,
        key: (u8, bool, u16, bool, u32),
        view: View,
        visible_only: bool,
        make: impl FnOnce() -> Vec<Path>,
    ) -> Vec<Path> {
        if let Some(b) = self.groups.get_mut(&key)
            && let Some(d) = view.shift_from(&b.view)
            && d[0].abs() <= Self::MARGIN
            && d[1].abs() <= Self::MARGIN
            && (!b.visible_only || d == [0., 0.])
        {
            b.used = true;
            self.reused += 1;
            return if d == [0., 0.] {
                b.paths.clone()
            } else {
                let at = point(px(d[0]), px(d[1]));
                b.paths.iter().map(|p| p.transformed(1., at)).collect()
            };
        }
        let paths = make();
        self.built += 1;
        self.groups.insert(
            key,
            Built {
                view,
                paths: paths.clone(),
                used: true,
                visible_only,
            },
        );
        paths
    }

    /// Keeps a group this frame leaves out (dashed lines while moving), so the settle frame moves it into place
    /// instead of stroking it again.
    fn keep(&mut self, key: (u8, bool, u16, bool, u32)) {
        if let Some(b) = self.groups.get_mut(&key) {
            b.used = true;
        }
    }

    /// Drops the groups this frame did not use, so the cache holds one frame's worth.
    fn sweep(&mut self) {
        self.groups.retain(|_, b| std::mem::take(&mut b.used));
    }
}

/// Paints the whole frame at origin o (the canvas's top left), with nothing kept for the next one.
pub(crate) fn paint_frame(f: &Frame, o: Point<Pixels>, window: &mut Window, cx: &mut App) {
    paint_frame_cached(
        f,
        o,
        View::default(),
        &mut PathCache::default(),
        Detail::Full,
        window,
        cx,
    );
}

/// [paint_frame] taking the line paths from `cache` when the view only panned.
pub(crate) fn paint_frame_cached(
    f: &Frame,
    o: Point<Pixels>,
    view: View,
    cache: &mut PathCache,
    detail: Detail,
    window: &mut Window,
    cx: &mut App,
) -> PaintStats {
    let mut stats = PaintStats::default();
    // rings round opened areas
    for (c, r) in &f.rings {
        let b = Bounds::new(pt([c[0] - r, c[1] - r], o), size(px(2. * r), px(2. * r)));
        window.paint_quad(quad(
            b,
            px(*r),
            gpui::transparent_black(),
            px(1.),
            tok(Token::Rule),
            BorderStyle::Solid,
        ));
        stats.quads += 1;
    }
    // lines: one path per style
    let mut groups: HashMap<(u8, bool, u16, bool), Vec<&DrawEdge>> = HashMap::new();
    for (i, e) in f.edges.iter().enumerate() {
        // a relation being confirmed is drawn below, dashed first and solid along it
        if f.drawn.iter().any(|(d, _)| *d == i) {
            continue;
        }
        let w = if e.style == EdgeStyle::Agg {
            e.count.min(36) / 4
        } else {
            0
        };
        groups
            .entry((
                e.style as u8,
                e.proposed,
                w,
                f.faded.binary_search(&i).is_ok(),
            ))
            .or_default()
            .push(e);
    }
    let mut keys: Vec<_> = groups.keys().copied().collect();
    keys.sort_unstable();
    for k in keys {
        let es = &groups[&k];
        let mut st = stroke_of(es[0].style, k.1, es[0].count);
        if k.3 {
            // the lines of notes that are not hovered fade towards 35 % with the note labels (--dur-micro)
            st.color = st.color.opacity(1. - 0.65 * f.dim_t);
        }
        let key = (k.0, k.1, k.2, k.3, st.width.to_bits());
        let akey = (k.0, k.1, k.2, k.3, u32::MAX);
        if detail.moving() && st.dash.is_some() {
            // dashed lines wait for the settle (kept, so it moves them rather than stroking them again)
            cache.keep(key);
            cache.keep(akey);
            continue;
        }
        let visible_only = matches!(detail, Detail::Zoom | Detail::Camera);
        fn shown_of<'a>(es: &[&'a DrawEdge], visible_only: bool) -> Vec<&'a DrawEdge> {
            if visible_only {
                es.iter().copied().filter(|e| e.vis).collect()
            } else {
                es.to_vec()
            }
        }
        let paths = cache.get(key, view, visible_only, || {
            let offsets: &[f32] = if es[0].style == EdgeStyle::Tension {
                &[-1.75, 1.75]
            } else {
                &[0.]
            };
            let es = shown_of(es, visible_only);
            offsets
                .iter()
                .filter_map(|off| line_path(&es, o, &st, *off))
                .collect()
        });
        for p in paths {
            window.paint_path(p, st.color);
            stats.paths += 1;
        }
        // the arrowheads of the group are one path too, kept and moved like the lines (an edge past the canvas but inside
        // the margin has its head already, for when a pan brings it in)
        if es.iter().any(|e| e.arrow) {
            let heads = cache.get(akey, view, visible_only, || {
                arrows_path(&shown_of(es, visible_only), o)
                    .into_iter()
                    .collect()
            });
            for p in heads {
                window.paint_path(p, st.color);
                stats.paths += 1;
            }
        }
    }
    cache.sweep();
    for (i, t) in &f.drawn {
        let Some(e) = f.edges.get(*i) else { continue };
        let base = Stroke {
            color: tok(Token::Ink4),
            width: stroke_of(e.style, false, e.count).width,
            dash: Some([4., 3.]),
        };
        if let Some(p) = line_path(&[e], o, &base, 0.) {
            window.paint_path(p, base.color);
            stats.paths += 1;
        }
        let mut solid = stroke_of(e.style, false, e.count);
        solid.dash = None;
        let part = DrawEdge {
            b: [
                e.a[0] + (e.b[0] - e.a[0]) * t,
                e.a[1] + (e.b[1] - e.a[1]) * t,
            ],
            ..e.clone()
        };
        if let Some(p) = line_path(&[&part], o, &solid, 0.) {
            window.paint_path(p, solid.color);
            stats.paths += 1;
        }
        if *t >= 1. {
            arrow(window, o, e, solid.color);
        }
    }
    // notes
    for n in &f.nodes {
        // The zoom card's note is drawn as the card below, not as a dot.
        if f.card.as_ref().is_some_and(|c| c.node == n.ix) {
            continue;
        }
        let b = Bounds::new(
            pt([n.p[0] - n.r, n.p[1] - n.r], o),
            size(px(2. * n.r), px(2. * n.r)),
        );
        let q = match n.style {
            NodeStyle::Normal if f.dim_t > 0. && !f.dim_keep.contains(&n.ix) => fill(
                b,
                tok(Token::Ink3).blend(tok(Token::Rule2).opacity(f.dim_t)),
            ),
            NodeStyle::Normal => fill(b, tok(Token::Ink3)),
            NodeStyle::Dim => fill(b, tok(Token::Rule2)),
            NodeStyle::OnPath => fill(b, tok(Token::Ink)),
            NodeStyle::Current => quad(
                b,
                px(n.r),
                tok(Token::Hl),
                px(1.5),
                tok(Token::HlEdge),
                BorderStyle::Solid,
            ),
            NodeStyle::Fold => quad(
                b,
                px(n.r),
                tok(Token::Paper3),
                px(1.),
                tok(Token::Rule2),
                BorderStyle::Solid,
            ),
            // no note of it in the scope: its fill leaves the page and its ring is the faintest rule
            NodeStyle::FoldDim => quad(
                b,
                px(n.r),
                tok(Token::Paper),
                px(1.),
                tok(Token::Rule),
                BorderStyle::Solid,
            ),
        };
        window.paint_quad(
            if matches!(
                n.style,
                NodeStyle::Normal | NodeStyle::Dim | NodeStyle::OnPath
            ) {
                q.corner_radii(px(n.r))
            } else {
                q
            },
        );
        stats.quads += 1;
    }
    // Idea rings (slice 6): lines behind the discs, then the discs in the mockup's
    // treatments (paper + ink-3, pear when selected, ink on a path, hollow when loose).
    for e in &f.idea_edges {
        let solid = stroke_of(e.style, e.proposed, e.count);
        if let Some(path) = line_path(&[e], o, &solid, 0.) {
            window.paint_path(path, solid.color);
            stats.paths += 1;
        }
    }
    for idea in &f.ideas {
        if f.card
            .as_ref()
            .is_some_and(|c| c.idea.as_ref().is_some_and(|(id, _)| id == &idea.id))
        {
            continue;
        }
        let b = Bounds::new(
            pt([idea.p[0] - idea.r, idea.p[1] - idea.r], o),
            size(px(2. * idea.r), px(2. * idea.r)),
        );
        let q = match idea.style {
            super::scene::IdeaStyle::Selected => quad(
                b,
                px(idea.r),
                tok(Token::Hl),
                px(1.5),
                tok(Token::HlEdge),
                BorderStyle::Solid,
            ),
            super::scene::IdeaStyle::OnPath => fill(b, tok(Token::Ink)),
            super::scene::IdeaStyle::Loose => quad(
                b,
                px(idea.r),
                tok(Token::Paper),
                px(1.),
                tok(Token::Rule3),
                BorderStyle::Solid,
            ),
            super::scene::IdeaStyle::Normal => quad(
                b,
                px(idea.r),
                tok(Token::Paper),
                px(1.),
                tok(Token::Ink3),
                BorderStyle::Solid,
            ),
        };
        window.with_element_opacity(Some(idea.alpha), |window| {
            window.paint_quad(q.corner_radii(px(idea.r)));
        });
        stats.quads += 1;
    }
    // The zoom card's surface (slice 3): the target note's dot, opened. Its text
    // is painted by the canvas, which owns the shaped lines; the surface itself
    // needs no shaping. Lines to the target ran behind it above.
    if let Some(c) = &f.card {
        let b = Bounds::new(
            pt([c.rect[0], c.rect[1]], o),
            size(px(c.rect[2] - c.rect[0]), px(c.rect[3] - c.rect[1])),
        );
        if c.morph >= 1. {
            // The whisper shadow, from the card stage on (the mockup's values).
            let sb = Bounds::new(
                pt([c.rect[0] - 1., c.rect[1] - 1.], o),
                size(
                    px(c.rect[2] - c.rect[0] + 2.),
                    px(c.rect[3] - c.rect[1] + 2.),
                ),
            );
            window.paint_quad(
                fill(
                    sb,
                    tok(Token::Ink).opacity(if theme::dark() { 0.4 } else { 0.07 }),
                )
                .corner_radii(px(c.radius + 1.)),
            );
            stats.quads += 1;
        }
        window.paint_quad(quad(
            b,
            px(c.radius),
            lerp_hsla(tok(Token::Ink3), tok(Token::Raised), c.fill_mix),
            px(1.),
            tok(Token::Rule2).opacity(c.fill_mix),
            BorderStyle::Solid,
        ));
        stats.quads += 1;
    }
    // glyph tiles and count pills — decluttered in edge order (F03 at 800: midpoints of a
    // dense cluster converge on the hub, and every tile drew over its neighbours)
    let mut placed: Vec<[f32; 4]> = Vec::new();
    let clash = |placed: &Vec<[f32; 4]>, r: [f32; 4]| {
        placed.iter().any(|k| super::scene::rects_meet(r, *k, 2.))
    };
    for e in f.edges.iter().filter(|e| e.vis && !detail.moving()) {
        stats.tiles += 1;
        let m = [(e.a[0] + e.b[0]) / 2., (e.a[1] + e.b[1]) / 2.];
        if let Some(t) = e.tile {
            let (s, glyph, col) = match t {
                Tile::Question => (16., "?", tok(Token::Ink2)),
                Tile::Quote => (16., "\u{201d}", tok(Token::Ink2)),
                Tile::Hash => (16., "#", tok(Token::Ink2)),
                Tile::NotEqual => (20., "\u{2260}", plum().ink),
                Tile::Plus => (16., "+", tok(Token::Ink3)),
            };
            let b = Bounds::new(pt([m[0] - s / 2., m[1] - s / 2.], o), size(px(s), px(s)));
            let tile_r = [m[0] - s / 2., m[1] - s / 2., m[0] + s / 2., m[1] + s / 2.];
            if clash(&placed, tile_r) {
                continue;
            }
            placed.push(tile_r);
            let q = match t {
                Tile::NotEqual => fill(b, plum().tint).corner_radii(px(5.)),
                Tile::Plus => quad(
                    b,
                    px(4.),
                    tok(Token::Paper),
                    px(1.),
                    tok(Token::Ink4),
                    BorderStyle::Dashed,
                ),
                _ => quad(
                    b,
                    px(4.),
                    tok(Token::Paper),
                    px(1.),
                    tok(Token::Rule2),
                    BorderStyle::Solid,
                ),
            };
            window.paint_quad(q);
            if e.src.is_none() && e.count > 1 {
                text(
                    window,
                    cx,
                    o,
                    [m[0], m[1] + 1.],
                    &e.count.to_string(),
                    10.5,
                    500.,
                    true,
                    plum().ink,
                    true,
                    false,
                );
            } else {
                text(
                    window,
                    cx,
                    o,
                    [m[0], m[1]],
                    glyph,
                    11.,
                    700.,
                    false,
                    col,
                    true,
                    false,
                );
            }
        } else if e.src.is_some() && e.count > 1 {
            let at = [
                e.a[0] + (e.b[0] - e.a[0]) * 0.3,
                e.a[1] + (e.b[1] - e.a[1]) * 0.3,
            ];
            let b = Bounds::new(pt([at[0] - 9., at[1] - 7.], o), size(px(18.), px(14.)));
            let pill_r = [at[0] - 9., at[1] - 7., at[0] + 9., at[1] + 7.];
            if clash(&placed, pill_r) {
                continue;
            }
            placed.push(pill_r);
            window.paint_quad(fill(b, tok(Token::Paper3)).corner_radii(px(7.)));
            text(
                window,
                cx,
                o,
                at,
                &e.count.to_string(),
                10.,
                500.,
                true,
                tok(Token::Ink2),
                true,
                false,
            );
        }
    }
    // labels
    let shown_labels = if matches!(detail, Detail::Full | Detail::Camera) {
        usize::MAX
    } else {
        Detail::MOVING_LABELS
    };
    for l in f.labels.iter().take(shown_labels) {
        stats.labels += 1;
        // a label's stage has arrived this far: the whole label (halo included) fades in at its semantic-zoom
        // threshold (G5). The layer opacity leaves the shaped line's cached colour alone.
        window.with_element_opacity(Some(l.alpha), |window| match l.style {
            LabelStyle::Note => text(
                window,
                cx,
                o,
                l.p,
                &l.text,
                12.,
                500.,
                false,
                tok(Token::Ink2),
                false,
                true,
            ),
            LabelStyle::NoteBold => text(
                window,
                cx,
                o,
                l.p,
                &l.text,
                12.,
                650.,
                false,
                tok(Token::Ink),
                false,
                true,
            ),
            LabelStyle::NoteDim => text(
                window,
                cx,
                o,
                l.p,
                &l.text,
                12.,
                500.,
                false,
                tok(Token::Ink3),
                false,
                true,
            ),
            LabelStyle::Area => text(
                window,
                cx,
                o,
                [l.p[0], l.p[1] + 7.],
                &l.text,
                13.,
                650.,
                false,
                tok(Token::Ink2),
                true,
                true,
            ),
            LabelStyle::Keywords => text(
                window,
                cx,
                o,
                [l.p[0], l.p[1] + 6.],
                &l.text,
                11.,
                400.,
                true,
                tok(Token::Ink3),
                true,
                true,
            ),
            LabelStyle::Count => text(
                window,
                cx,
                o,
                l.p,
                &l.text,
                11.,
                400.,
                true,
                tok(Token::Ink3),
                true,
                false,
            ),
            LabelStyle::Excerpt => text(
                window,
                cx,
                o,
                l.p,
                &l.text,
                12.,
                400.,
                false,
                tok(Token::Ink3),
                false,
                true,
            ),
            LabelStyle::Idea => text_serif(
                window,
                cx,
                o,
                l.p,
                &l.text,
                12.,
                400.,
                tok(Token::Ink2),
                false,
                true,
            ),
        });
    }
    stats
}
