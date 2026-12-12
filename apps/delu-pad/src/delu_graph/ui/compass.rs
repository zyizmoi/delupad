//! The local graph, the compass (spec 6.3): the note in the centre, agreement to the west, tension to the east, questions
//! to the north, context to the south. Deterministic, no physics, so it never moves on its own.

use delu_graph::{Compass, EdgeType, Hop, compass_layout};
use gpui::*;

use super::paint;
use super::scene::{DrawEdge, DrawNode, EdgeStyle, Frame, NodeStyle, Tile, fit_block, short};
use crate::delu_theme::Token;

/// One neighbour on the compass.
#[derive(Debug, Clone)]
pub(crate) struct CNode {
    /// The note's path (empty for a "+n" fold).
    pub(crate) path: String,
    pub(crate) title: String,
    pub(crate) ty: EdgeType,
    pub(crate) proposed: bool,
    pub(crate) side: Compass,
    /// Offset from the centre, px.
    pub(crate) p: [f32; 2],
    /// For a fold node, how many notes it holds.
    pub(crate) fold: usize,
}

/// Most nodes on a side before the rest fold into "+n": west, east and north seven, south five.
pub(crate) fn limit(side: Compass) -> usize {
    if matches!(side, Compass::South) { 5 } else { 7 }
}

fn side_rank(c: Compass) -> u8 {
    match c {
        Compass::West => 0,
        Compass::East => 1,
        Compass::North => 2,
        _ => 3,
    }
}

/// Places the direct neighbours on the compass. ring is 72 on a desktop panel and 108 on the phone.
pub(crate) fn build(hops: &[Hop], me: &str, ring: f32) -> Vec<CNode> {
    // One pass to find, per neighbour path, the hop with the best (lowest) rank —
    // first wins a tie — then a second pass emitting those hops in order. The old
    // scan-and-retain per hop was quadratic in a hub note's neighbours.
    let mut best: std::collections::HashMap<&str, (u8, usize)> = std::collections::HashMap::new();
    for (i, h) in hops.iter().enumerate() {
        if h.depth != 1 {
            continue;
        }
        let Some(k) = h.other.note() else { continue };
        if k.as_str() == me || matches!(h.edge.ty, EdgeType::Tagged) {
            continue;
        }
        let r = super::scene::rank(h.edge.ty);
        match best.get(k.as_str()) {
            Some(&(br, _)) if br <= r => {}
            _ => {
                best.insert(k.as_str(), (r, i));
            }
        }
    }
    let mut items: Vec<(Compass, CNode)> = Vec::new();
    for (i, h) in hops.iter().enumerate() {
        if h.depth != 1 {
            continue;
        }
        let Some(k) = h.other.note() else { continue };
        if best.get(k.as_str()).is_none_or(|&(_, at)| at != i) {
            continue;
        }
        let title = match &h.other {
            delu_graph::Endpoint::Note { title, .. } => title.clone(),
            _ => k.as_str().to_owned(),
        };
        let side = h.edge.ty.compass();
        items.push((
            side,
            CNode {
                path: k.as_str().to_owned(),
                title,
                ty: h.edge.ty,
                proposed: h.edge.status == delu_graph::Status::Proposed,
                side,
                p: [0., 0.],
                fold: 0,
            },
        ));
    }
    // strongest first within a side (the weight is not here: the order the engine gave is by strength)
    items.sort_by_key(|(s, _)| side_rank(*s));
    let mut out: Vec<CNode> = Vec::new();
    for side in [Compass::West, Compass::East, Compass::North, Compass::South] {
        let mut on: Vec<CNode> = items
            .iter()
            .filter(|(s, _)| *s == side)
            .map(|(_, n)| n.clone())
            .collect();
        let max = limit(side);
        if on.len() > max {
            let extra = on.len() - (max - 1);
            on.truncate(max - 1);
            on.push(CNode {
                path: String::new(),
                title: format!("+{extra}"),
                ty: EdgeType::LinksTo,
                proposed: false,
                side,
                p: [0., 0.],
                fold: extra,
            });
        }
        out.extend(on);
    }
    let pts = compass_layout(&out.iter().map(|n| (n.side, ())).collect::<Vec<_>>(), ring);
    for (n, p) in out.iter_mut().zip(pts) {
        n.p = p;
    }
    out
}

fn style_of(ty: EdgeType, proposed: bool) -> (EdgeStyle, Option<Tile>, bool) {
    let tile = match ty {
        EdgeType::PullsAgainst => Some(Tile::NotEqual),
        EdgeType::SameQuestion => Some(Tile::Question),
        EdgeType::Cites => Some(Tile::Quote),
        EdgeType::Supports | EdgeType::ExpandsOn if proposed => Some(Tile::Plus),
        _ => None,
    };
    let style = match ty {
        EdgeType::PullsAgainst => EdgeStyle::Tension,
        EdgeType::Supports => EdgeStyle::Supports,
        EdgeType::ExpandsOn => EdgeStyle::Expands,
        EdgeType::SameQuestion => EdgeStyle::Question,
        EdgeType::Cites => EdgeStyle::Cites,
        EdgeType::SimilarTo => EdgeStyle::Similar,
        _ => EdgeStyle::LinkFocus,
    };
    (
        style,
        tile,
        !matches!(
            ty,
            EdgeType::SimilarTo | EdgeType::SameQuestion | EdgeType::PullsAgainst | EdgeType::Cites
        ),
    )
}

/// Splits a title into at most two lines of about `at` characters; what does not fit ends in "...".
fn wrap(title: &str, at: usize) -> Vec<String> {
    let t = short(title);
    let cut = |s: &str, n: usize| -> String {
        if s.chars().count() <= n {
            s.to_owned()
        } else {
            format!(
                "{}...",
                s.chars()
                    .take(n.saturating_sub(3))
                    .collect::<String>()
                    .trim_end()
            )
        }
    };
    if t.chars().count() <= at {
        return vec![t];
    }
    let mut first = String::new();
    let mut rest: Vec<&str> = Vec::new();
    for (i, w) in t.split(' ').enumerate() {
        let joined = if first.is_empty() {
            w.to_owned()
        } else {
            format!("{first} {w}")
        };
        if rest.is_empty() && (first.is_empty() || joined.chars().count() <= at) && i < 64 {
            first = joined;
        } else {
            rest.push(w);
        }
    }
    let first = cut(&first, at);
    if rest.is_empty() {
        vec![first]
    } else {
        vec![first, cut(&rest.join(" "), at)]
    }
}

/// A title cut to `n` characters with "..." when longer.
fn cut_to(s: &str, n: usize) -> String {
    let t = short(s);
    if t.chars().count() <= n {
        t
    } else {
        format!(
            "{}...",
            t.chars()
                .take(n.saturating_sub(3))
                .collect::<String>()
                .trim_end()
        )
    }
}

/// A faint axis word turned by `degrees` about `at` (relative to `o`): -90 reads bottom to top, 90 top to bottom.
/// Glyphs cannot be turned, so the word is drawn as a one-line SVG and turned as a sprite, like the board's text.
fn side_word(
    window: &mut Window,
    cx: &mut App,
    o: Point<Pixels>,
    word: &str,
    at: [f32; 2],
    degrees: f32,
    color: Hsla,
) {
    let wd = f32::from(paint::shape(word, 10., 500., true, color, window).width);
    let (bw, bh) = (wd + 6., 14.);
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {bw} {bh}" width="{bw}" height="{bh}"><text x="{}" y="10.5" text-anchor="middle" font-family="{}" font-size="10" font-weight="500" fill="#000">{word}</text></svg>"##,
        bw / 2.,
        crate::theme::MONO_FONT,
    );
    let centre = point(o.x + px(at[0]), o.y + px(at[1]));
    let bounds = Bounds::new(
        point(centre.x - px(bw / 2.), centre.y - px(bh / 2.)),
        size(px(bw), px(bh)),
    );
    let c = centre.scale(window.scale_factor());
    let turn = TransformationMatrix::unit()
        .translate(c)
        .rotate(radians(degrees.to_radians()))
        .translate(point(-c.x, -c.y));
    let _ = window.paint_svg(
        bounds,
        SharedString::from(format!("delu-compass-{word}.svg")),
        Some(svg.as_bytes()),
        turn,
        color,
        cx,
    );
}

/// Where a turned axis word may sit on its edge: centred at 0 unless a kept node label
/// covers it there, in which case it slides along the edge to the first clear place
/// (QA3/F11: "agrees" ran under the Corner shops label, "pulls against" against the
/// lively-street label). `kept` rects and the limits are compass-relative, like the
/// labels; `word_w` is the word's unturned width. None when no place is clear: the
/// word is hidden rather than drawn over a label.
fn side_word_at(word_w: f32, x: f32, kept: &[[f32; 4]], lo: f32, hi: f32) -> Option<f32> {
    let half = word_w / 2. + 3.;
    let clear = |cy: f32| {
        cy >= lo
            && cy <= hi
            && !kept.iter().any(|r| {
                r[0] < x + 9. && r[2] > x - 9. && r[1] < cy + half + 2. && r[3] > cy - half - 2.
            })
    };
    if clear(0.) {
        return Some(0.);
    }
    let mut up = 2.;
    loop {
        if up > hi {
            break;
        }
        if clear(up) {
            return Some(up);
        }
        up += 2.;
    }
    let mut down = -2.;
    loop {
        if down < lo {
            break;
        }
        if clear(down) {
            return Some(down);
        }
        down -= 2.;
    }
    None
}

/// The canvas of the compass, w by h. axis: the four faint labels.
pub(crate) fn element(
    nodes: Vec<CNode>,
    w: f32,
    h: f32,
    axis: bool,
    phone: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let cxp = w / 2.;
            let cyp = h / 2. - if phone { 0. } else { 4. };
            let o = point(b.origin.x + px(cxp), b.origin.y + px(cyp));
            let mut f = Frame::default();
            let mut labels: Vec<(String, [f32; 2], Compass, bool, bool)> = Vec::new();
            for n in &nodes {
                if n.fold > 0 {
                    f.nodes.push(DrawNode {
                        ix: 1,
                        p: n.p,
                        r: 9.,
                        style: NodeStyle::Fold,
                    });
                    labels.push((n.title.clone(), n.p, Compass::South, true, false));
                    continue;
                }
                let (style, tile, arrow) = style_of(n.ty, n.proposed);
                let tile = tile.filter(|_| true);
                f.edges.push(DrawEdge {
                    a: [0., 0.],
                    b: n.p,
                    style,
                    proposed: n.proposed,
                    arrow,
                    tile,
                    count: 1,
                    src: None,
                    vis: true,
                });
                f.nodes.push(DrawNode {
                    ix: 0,
                    p: n.p,
                    r: 5.,
                    style: NodeStyle::Normal,
                });
                labels.push((n.title.clone(), n.p, n.side, false, n.proposed));
            }
            f.nodes.push(DrawNode {
                ix: 0,
                p: [0., 0.],
                r: 6.,
                style: NodeStyle::Current,
            });
            paint::paint_frame(&f, o, window, cx);
            let ink2 = crate::delu_theme::color(Token::Ink2);
            // labels keep inside the canvas and never run into each other (nearest neighbours first)
            let bounds = [-cxp + 2., -cyp, w - cxp - 2., h - cyp];
            let mut kept: Vec<[f32; 4]> = Vec::new();
            for (t, p, side, fold, _) in labels {
                if fold {
                    let wd = f32::from(paint::shape(&t, 11., 500., true, ink2, window).width);
                    let r = [p[0] - wd / 2., p[1] - 8., p[0] + wd / 2., p[1] + 8.];
                    let Some(dx) = fit_block(r, bounds, &kept) else {
                        continue;
                    };
                    kept.push([r[0] + dx, r[1], r[2] + dx, r[3]]);
                    paint::text(
                        window,
                        cx,
                        o,
                        [p[0] + dx, p[1]],
                        &t,
                        11.,
                        500.,
                        true,
                        crate::delu_theme::color(Token::Ink3),
                        true,
                        false,
                    );
                    continue;
                }
                let south = matches!(side, Compass::South);
                let lines = if south {
                    vec![cut_to(&t, if phone { 30 } else { 24 })]
                } else {
                    wrap(&t, 13)
                };
                let lh = 13.5;
                let y0 = match side {
                    Compass::South => p[1] + 12.,
                    _ => p[1] - lines.len() as f32 * lh / 2.,
                };
                let placed: Vec<(f32, f32, f32)> = lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let wd = f32::from(paint::shape(l, 12., 500., false, ink2, window).width);
                        let x = match side {
                            Compass::West => p[0] - 12. - wd,
                            Compass::East | Compass::North => p[0] + 12.,
                            _ => p[0] - wd / 2.,
                        };
                        (x, y0 + i as f32 * lh, wd)
                    })
                    .collect();
                let r = placed.iter().fold(
                    [
                        f32::MAX,
                        y0 - lh / 2.,
                        f32::MIN,
                        y0 + lines.len() as f32 * lh - lh / 2.,
                    ],
                    |r, (x, _, wd)| [r[0].min(*x), r[1], r[2].max(x + wd), r[3]],
                );
                let Some(dx) = fit_block(r, bounds, &kept) else {
                    continue;
                };
                kept.push([r[0] + dx, r[1], r[2] + dx, r[3]]);
                for (l, (x, y, _)) in lines.iter().zip(placed) {
                    paint::text(
                        window,
                        cx,
                        o,
                        [x + dx, y],
                        l,
                        12.,
                        500.,
                        false,
                        ink2,
                        false,
                        true,
                    );
                }
            }
            if axis {
                // the four faint axis words; the two on the sides are turned a quarter, as the design has them
                let ink4 = crate::delu_theme::color(Token::Ink4);
                let (hw, top, bottom) = (cxp - 14., -cyp + 14., h - cyp - 12.);
                paint::text(
                    window,
                    cx,
                    o,
                    [0., top],
                    "asks",
                    10.,
                    500.,
                    true,
                    ink4,
                    true,
                    false,
                );
                paint::text(
                    window,
                    cx,
                    o,
                    [0., bottom],
                    "context",
                    10.,
                    500.,
                    true,
                    ink4,
                    true,
                    false,
                );
                // the side words slide along their edge clear of the node labels beside
                // them, and hide rather than overprint one (QA3/F11)
                for (word, x, deg) in [("agrees", -hw, -90.), ("pulls against", hw, 90.)] {
                    let wd = f32::from(paint::shape(word, 10., 500., true, ink4, window).width);
                    let half = wd / 2. + 3.;
                    if let Some(cy) = side_word_at(wd, x, &kept, top + half, bottom - half) {
                        side_word(window, cx, o, word, [x, cy], deg, ink4);
                    }
                }
            }
        },
    )
    .w(px(w))
    .h(px(h))
    .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui::* brings its own #[test]; the plain one is meant here
    use core::prelude::v1::test;

    #[test]
    fn sides_fold_after_their_limit() {
        assert_eq!((limit(Compass::West), limit(Compass::South)), (7, 5));
    }

    #[test]
    fn long_titles_wrap_to_two_lines() {
        assert_eq!(
            wrap("Shoup \u{2014} The High Cost of Free Parking", 14).len(),
            2
        );
        assert_eq!(wrap("Flat hunt", 14), vec!["Flat hunt".to_owned()]);
    }

    #[test]
    fn a_side_word_slides_clear_of_a_node_label() {
        // "agrees" (35 px wide) at the west edge x=-170, limits ±110: clear ground keeps 0
        assert_eq!(side_word_at(35., -170., &[], -110., 110.), Some(0.));
        // a west label covering the middle pushes it along the edge, clear at last
        let kept = [[-240., -14., -120., 14.]];
        let at = side_word_at(35., -170., &kept, -110., 110.).expect("a clear place");
        assert!(at.abs() >= 14. + 35. / 2. + 5., "clear of the label: {at}");
        // a label on the other side does not move it
        let kept = [[120., -14., 240., 14.]];
        assert_eq!(side_word_at(35., -170., &kept, -110., 110.), Some(0.));
        // labels everywhere: hidden rather than overprinted
        let kept = [[-240., -200., -120., 200.]];
        assert_eq!(side_word_at(35., -170., &kept, -110., 110.), None);
    }
}
