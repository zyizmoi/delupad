//! The local graph, the compass (spec 6.3): the note in the centre, agreement to the west, tension to the east, questions
//! to the north, context to the south. Deterministic, no physics, so it never moves on its own.

use delu_graph::{Compass, EdgeType, Hop, compass_layout};
use gpui::*;

use super::paint::{self, plum};
use super::scene::{DrawEdge, DrawNode, EdgeStyle, Frame, NodeStyle, Tile, short};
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
    let mut items: Vec<(Compass, CNode)> = Vec::new();
    for h in hops.iter().filter(|h| h.depth == 1) {
        let Some(k) = h.other.note() else { continue };
        if k.as_str() == me || matches!(h.edge.ty, EdgeType::Tagged) {
            continue;
        }
        if items.iter().any(|(_, n)| n.path == k.as_str() && super::scene::rank(n.ty) <= super::scene::rank(h.edge.ty)) {
            continue;
        }
        let title = match &h.other {
            delu_graph::Endpoint::Note { title, .. } => title.clone(),
            _ => k.as_str().to_owned(),
        };
        let side = h.edge.ty.compass();
        items.retain(|(_, n)| n.path != k.as_str());
        items.push((side, CNode { path: k.as_str().to_owned(), title, ty: h.edge.ty, proposed: h.edge.status == delu_graph::Status::Proposed, side, p: [0., 0.], fold: 0 }));
    }
    // strongest first within a side (the weight is not here: the order the engine gave is by strength)
    items.sort_by_key(|(s, _)| side_rank(*s));
    let mut out: Vec<CNode> = Vec::new();
    for side in [Compass::West, Compass::East, Compass::North, Compass::South] {
        let mut on: Vec<CNode> = items.iter().filter(|(s, _)| *s == side).map(|(_, n)| n.clone()).collect();
        let max = limit(side);
        if on.len() > max {
            let extra = on.len() - (max - 1);
            on.truncate(max - 1);
            on.push(CNode { path: String::new(), title: format!("+{extra}"), ty: EdgeType::LinksTo, proposed: false, side, p: [0., 0.], fold: extra });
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
    (style, tile, !matches!(ty, EdgeType::SimilarTo | EdgeType::SameQuestion | EdgeType::PullsAgainst | EdgeType::Cites))
}

/// Splits a title into at most two lines at a space near the middle.
fn wrap(title: &str, at: usize) -> Vec<String> {
    let t = short(title);
    if t.chars().count() <= at {
        return vec![t];
    }
    let mid = t.chars().count() / 2;
    let split = t.char_indices().filter(|(_, ch)| *ch == ' ').min_by_key(|(i, _)| i.abs_diff(mid));
    match split {
        Some((i, _)) => vec![t[..i].to_owned(), t[i + 1..].to_owned()],
        None => vec![t],
    }
}

/// The canvas of the compass, w by h. axis: the four faint labels.
pub(crate) fn element(nodes: Vec<CNode>, w: f32, h: f32, axis: bool, phone: bool) -> impl IntoElement {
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
                    f.nodes.push(DrawNode { ix: 1, p: n.p, r: 9., style: NodeStyle::Fold });
                    labels.push((n.title.clone(), n.p, Compass::South, true, false));
                    continue;
                }
                let (style, tile, arrow) = style_of(n.ty, n.proposed);
                let tile = tile.filter(|_| true);
                f.edges.push(DrawEdge { a: [0., 0.], b: n.p, style, proposed: n.proposed, arrow, tile, count: 1, src: None });
                f.nodes.push(DrawNode { ix: 0, p: n.p, r: 5., style: NodeStyle::Normal });
                labels.push((n.title.clone(), n.p, n.side, false, n.proposed));
            }
            f.nodes.push(DrawNode { ix: 0, p: [0., 0.], r: 6., style: NodeStyle::Current });
            paint::paint_frame(&f, o, window, cx);
            let ink2 = crate::delu_theme::color(Token::Ink2);
            for (t, p, side, fold, _) in labels {
                if fold {
                    paint::text(window, cx, o, p, &t, 11., 500., true, crate::delu_theme::color(Token::Ink3), true, false);
                    continue;
                }
                let lines = wrap(&t, 14);
                let lh = 13.5;
                let y0 = match side {
                    Compass::South => p[1] + 14.,
                    Compass::North => p[1],
                    _ => p[1] - (lines.len() as f32 - 1.) * lh / 2.,
                };
                for (i, l) in lines.iter().enumerate() {
                    let y = y0 + i as f32 * lh;
                    let wd = f32::from(paint::shape(l, 12., 500., false, ink2, window).width);
                    let (x, centre) = match side {
                        Compass::West => (p[0] - 11. - wd, false),
                        Compass::East | Compass::North => (p[0] + 11., false),
                        _ => (p[0], true),
                    };
                    let y = if phone && matches!(side, Compass::West | Compass::East) { p[1] + 16. + i as f32 * lh } else { y };
                    let x = if phone && matches!(side, Compass::West | Compass::East) { p[0] - wd / 2. } else { x };
                    let centre = centre && !phone;
                    paint::text(window, cx, o, [x, y], l, 12., 500., false, ink2, centre, true);
                }
            }
            if axis {
                let ink4 = crate::delu_theme::color(Token::Ink4);
                let (hw, hh) = (cxp - 6., cyp - 8.);
                for (s, p) in [("agrees", [-hw + 26., -hh + 4.]), ("pulls against", [hw - 34., -hh + 4.]), ("asks", [0., -hh + 4.]), ("context", [0., hh + 4.])] {
                    let _ = (s, p);
                }
                let _ = (ink4, plum());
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
        assert_eq!(wrap("Shoup \u{2014} The High Cost of Free Parking", 14).len(), 2);
        assert_eq!(wrap("Flat hunt", 14), vec!["Flat hunt".to_owned()]);
    }
}
