//! Small parts the graph screens share, drawn from design/mockup-ideas.html (.kbd, .btn, .fchip, .mseg, .kg).

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::paint::{plum, shape, tile_look, tile_quad};
use super::scene::{DrawEdge, EdgeStyle, Filter, Tile};
use crate::delu_theme::{self as delu, Token};
use crate::design::icon;
use crate::theme;
use crate::ui::TitleBarExt as _;

pub(crate) fn c(t: Token) -> Hsla {
    delu::color(t)
}

pub(crate) fn mono() -> &'static str {
    theme::MONO_FONT
}

/// A key cap (.kbd): 10.5 mono on a hairline box.
pub(crate) fn kbd(s: impl Into<SharedString>) -> Div {
    crate::design::badge::key_hint_style(
        div()
            .px(px(5.))
            .py(px(3.))
            .rounded(px(4.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Paper))
            .text_color(c(Token::Ink3)),
    )
    .child(s.into())
}

/// A smaller key cap for dense rows.
pub(crate) fn kbd_s(s: impl Into<SharedString>, color: Hsla) -> Div {
    crate::design::badge::key_hint_style(
        div()
            .px(px(3.))
            .py(px(2.))
            .rounded(px(4.))
            .border_1()
            .border_color(color)
            .text_color(color),
    )
    .child(s.into())
}

/// A button (.btn): 28 high, hairline, raised.
pub(crate) fn btn(id: impl Into<ElementId>, label: &str) -> Stateful<Div> {
    btn_with(
        id,
        label,
        Token::Raised,
        Token::Rule2,
        Token::Ink,
        Token::Paper3,
    )
}

/// Shared button body. GPUI debug-asserts that `.hover()` is set once per
/// element, so the hover fill is chosen here and callers must not add another.
fn btn_with(
    id: impl Into<ElementId>,
    label: &str,
    bg: Token,
    border: Token,
    fg: Token,
    hover: Token,
) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(c(border))
        .bg(c(bg))
        .text_color(c(fg))
        .font_weight(FontWeight(600.))
        .text_size(px(12.5))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(c(hover)))
        .child(label.to_owned())
}

/// The primary button: ink fill.
pub(crate) fn btn_primary(id: impl Into<ElementId>, label: &str) -> Stateful<Div> {
    btn_with(id, label, Token::Ink, Token::Ink, Token::Paper, Token::Ink2)
}

/// A 28 px icon button.
pub(crate) fn icon_btn(id: impl Into<ElementId>, name: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .no_drag()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(c(Token::Paper3)))
        .child(icon(name, 16., c(Token::Ink2)))
}

/// The tile of a relation kind (.kg): 20 square, tinted, with its glyph.
pub(crate) fn kg_plum(size: f32) -> Div {
    div()
        .size(px(size))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(if size > 18. { 6. } else { 5. }))
        .bg(plum().tint)
        .child(icon("dl-ne", size - 6., plum().ink))
}

/// A mono count after a title.
pub(crate) fn num(s: impl Into<SharedString>) -> Div {
    div()
        .font_family(mono())
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(11.5))
        .text_color(c(Token::Ink3))
        .child(s.into())
}

/// Where a sample's line is drawn, from and to: the equals and unequal signs stand in a gap, so
/// they need no box of their own behind them and sit on any ground.
fn sample_spans(f: Filter, w: f32) -> Vec<[f32; 2]> {
    match f {
        Filter::Backs | Filter::Pulls => vec![[0., w / 2. - 7.], [w / 2. + 7., w]],
        _ => vec![[0., w]],
    }
}

/// The switch for one kind of line, with its sample and how many there are. The caller gives it its
/// click.
pub(crate) fn kind_chip(
    id: SharedString,
    f: Filter,
    count: Option<usize>,
    on: bool,
    available: bool,
    touch: bool,
) -> crate::design::focus::Focusable {
    let lit = on && available;
    let bg = c(if lit { Token::Paper3 } else { Token::Paper });
    let border = if !available {
        c(Token::Rule)
    } else if on {
        gpui::transparent_black()
    } else {
        c(Token::Rule2)
    };
    let h = super::page::chip_h(touch);
    let chip = div()
        .id(id)
        .h(px(h))
        .pl(px(7.))
        .pr(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(c(if lit { Token::Ink } else { Token::Ink3 }))
        .text_size(px(12.))
        .font_weight(FontWeight(550.))
        .whitespace_nowrap()
        .when(available, |d| d.cursor_pointer())
        .child(
            div()
                .opacity(if lit { 1. } else { 0.55 })
                .child(sample(f, 28., bg)),
        )
        .child(f.chip())
        .when_some(count, |d, n| {
            d.child(
                div()
                    .flex_none()
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(n.to_string()),
            )
        });
    crate::design::focus::focusable(chip, h / 2.).disabled(!available)
}

/// The line sample of a relation (the chips double as the legend): w px wide, 16 high, drawn flat.
pub(crate) fn sample(f: Filter, w: f32, bg: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let o = b.origin;
            let mid = 8.;
            let (style, tile, arrow) = match f {
                Filter::Links => (EdgeStyle::LinkFocus, None, true),
                Filter::Similar => (EdgeStyle::Similar, None, false),
                Filter::SameQuestion => (EdgeStyle::Question, Some(Tile::Question), false),
                Filter::Cites => (EdgeStyle::Cites, Some(Tile::Quote), false),
                Filter::Tags => (EdgeStyle::Tag, Some(Tile::Hash), false),
                // no arrowhead: the sign alone tells it from a link's arrow line, without colour
                Filter::Backs => (EdgeStyle::Supports, None, false),
                Filter::Expands => (EdgeStyle::Expands, None, true),
                Filter::Pulls => (EdgeStyle::Tension, None, false),
            };
            let edges = sample_spans(f, w)
                .into_iter()
                .map(|[from, to]| DrawEdge {
                    a: [from, mid],
                    b: [to, mid],
                    style,
                    arrow,
                    tile: None,
                    count: 1,
                    src: None,
                    vis: true,
                    mark: [w / 2., mid],
                })
                .collect();
            let fr = super::scene::Frame {
                edges,
                ..Default::default()
            };
            super::paint::paint_frame(&fr, o, window, cx);
            if let Some(t) = tile {
                let s = 14.;
                let (g, hue) = tile_look(t);
                let tb = Bounds::new(
                    point(o.x + px(w / 2. - s / 2.), o.y + px(mid - s / 2.)),
                    size(px(s), px(s)),
                );
                window.paint_quad(tile_quad(tb, hue, bg));
                let ink = hue.map_or(c(Token::Ink2), |h| h.ink);
                let line = shape(g, 10., 700., false, ink, window);
                let _ = line.paint(
                    point(o.x + px(w / 2.) - line.width / 2., o.y + px(mid - 6.)),
                    px(12.),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            let sign = match f {
                Filter::Backs => Some(Tile::Equal),
                Filter::Pulls => Some(Tile::NotEqual),
                _ => None,
            };
            if let Some((sign, Some(hue))) = sign.map(tile_look) {
                let line = shape(sign, 11., 700., false, hue.ink, window);
                let _ = line.paint(
                    point(o.x + px(w / 2.) - line.width / 2., o.y + px(mid - 7.)),
                    px(14.),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        },
    )
    .w(px(w))
    .h(px(16.))
    .flex_none()
}

#[cfg(test)]
mod sample_tests {
    use super::{Filter, sample_spans};

    #[test]
    fn the_agrees_and_disagrees_signs_stand_in_a_gap_of_their_line() {
        for (f, w) in [Filter::Backs, Filter::Pulls]
            .into_iter()
            .flat_map(|f| [(f, 22.), (f, 28.)])
        {
            let spans = sample_spans(f, w);
            assert_eq!(spans.len(), 2, "{f:?} {spans:?}");
            assert!(spans[0][1] <= w / 2. - 4. && spans[1][0] >= w / 2. + 4.);
        }
        // a link keeps one unbroken line
        assert_eq!(sample_spans(Filter::Links, 22.), [[0., 22.]]);
    }
}
