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

fn pt(p: [f32; 2], o: Point<Pixels>) -> Point<Pixels> {
    point(o.x + px(p[0]), o.y + px(p[1]))
}

/// The plum of tensions (line, tint, ink): the one coloured line.
pub(crate) fn plum() -> kinds::Hue {
    kinds::style(delu_annot::Kind::Contradiction).hue()
}

thread_local! {
    /// Shaped labels by text, size and style. Bounded: cleared when it passes 512 lines.
    static SHAPED: RefCell<HashMap<(String, u32, u8), ShapedLine>> = RefCell::new(HashMap::new());
}

fn family(mono: bool) -> &'static str {
    if mono {
        theme::MONO_FONT
    } else {
        theme::UI_FONT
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
    let key = (
        text.to_owned(),
        (size * 10.) as u32,
        (weight / 50.) as u8 | if mono { 0x80 } else { 0 } | (u8::from(theme::dark()) << 6),
    );
    let hit = SHAPED.with(|s| s.borrow().get(&key).cloned());
    if let Some(l) = hit {
        return l;
    }
    let mut f = font(family(mono));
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

struct Stroke {
    color: Hsla,
    width: f32,
    dash: Option<[f32; 2]>,
}

fn stroke_of(s: EdgeStyle, proposed: bool, count: u16) -> Stroke {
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

fn line_path(edges: &[&DrawEdge], o: Point<Pixels>, st: &Stroke, offset: f32) -> Option<Path> {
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

fn arrow(window: &mut Window, o: Point<Pixels>, e: &DrawEdge, color: Hsla) {
    let (dx, dy) = (e.b[0] - e.a[0], e.b[1] - e.a[1]);
    let l = (dx * dx + dy * dy).sqrt();
    if l < 14. {
        return;
    }
    let (ux, uy) = (dx / l, dy / l);
    // Stop at the note's edge, not its centre.
    let tip = [e.b[0] - ux * 7., e.b[1] - uy * 7.];
    let base = [tip[0] - ux * 5., tip[1] - uy * 5.];
    let (px_, py_) = (-uy * 2.6, ux * 2.6);
    let mut b = PathBuilder::fill();
    b.move_to(pt(tip, o));
    b.line_to(pt([base[0] + px_, base[1] + py_], o));
    b.line_to(pt([base[0] - px_, base[1] - py_], o));
    b.close();
    if let Ok(p) = b.build() {
        window.paint_path(p, color);
    }
}

/// Paints the whole frame at origin o (the canvas's top left).
pub(crate) fn paint_frame(f: &Frame, o: Point<Pixels>, window: &mut Window, cx: &mut App) {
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
        if es[0].style == EdgeStyle::Tension {
            for off in [-1.75, 1.75] {
                if let Some(p) = line_path(es, o, &st, off) {
                    window.paint_path(p, st.color);
                }
            }
        } else if let Some(p) = line_path(es, o, &st, 0.) {
            window.paint_path(p, st.color);
        }
        for e in es.iter().filter(|e| e.arrow) {
            arrow(window, o, e, st.color);
        }
    }
    for (i, t) in &f.drawn {
        let Some(e) = f.edges.get(*i) else { continue };
        let base = Stroke {
            color: tok(Token::Ink4),
            width: stroke_of(e.style, false, e.count).width,
            dash: Some([4., 3.]),
        };
        if let Some(p) = line_path(&[e], o, &base, 0.) {
            window.paint_path(p, base.color);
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
        }
        if *t >= 1. {
            arrow(window, o, e, solid.color);
        }
    }
    // notes
    for n in &f.nodes {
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
            NodeStyle::Loose => quad(
                b,
                px(n.r),
                tok(Token::Paper),
                px(1.),
                tok(Token::Rule3),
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
    }
    // glyph tiles and count pills
    for e in &f.edges {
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
    for l in &f.labels {
        match l.style {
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
                tok(Token::Ink4),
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
        }
    }
}
