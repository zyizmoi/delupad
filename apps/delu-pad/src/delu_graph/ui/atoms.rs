//! Small parts the graph screens share, drawn from design/mockup-ideas.html (.kbd, .btn, .fchip, .mseg, .kg).

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::paint::{plum, shape};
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
    div()
        .px(px(5.))
        .py(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(c(Token::Rule2))
        .bg(c(Token::Paper))
        .font_family(mono())
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(10.5))
        .line_height(px(10.5))
        .text_color(c(Token::Ink3))
        .child(s.into())
}

/// A smaller key cap for dense rows.
pub(crate) fn kbd_s(s: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .px(px(3.))
        .py(px(2.))
        .rounded(px(4.))
        .border_1()
        .border_color(color)
        .font_family(mono())
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(10.))
        .line_height(px(10.))
        .text_color(color)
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

/// A segmented control (.mseg): the labels, which is on, and a click for each.
pub(crate) fn seg(
    id: &'static str,
    labels: &[&'static str],
    on: usize,
    disabled: Option<usize>,
    click: impl Fn(usize) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
) -> Div {
    let mut d = div()
        .flex()
        .flex_none()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(c(Token::Rule2))
        .bg(c(Token::Paper2));
    for (i, l) in labels.iter().enumerate() {
        let item = div()
            .id(SharedString::from(format!("{id}-{i}")))
            .h(px(22.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(4.))
            .text_size(px(12.))
            .whitespace_nowrap()
            .font_weight(if i == on {
                FontWeight(650.)
            } else {
                FontWeight(550.)
            })
            .text_color(if disabled == Some(i) {
                c(Token::Ink4)
            } else if i == on {
                c(Token::Ink)
            } else {
                c(Token::Ink2)
            })
            .when(i == on, |d| {
                d.bg(c(Token::Raised)).shadow(vec![BoxShadow {
                    color: gpui::black().opacity(0.07),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .child(*l);
        d = d.child(if disabled == Some(i) {
            item.into_any_element()
        } else {
            item.cursor_pointer().on_click(click(i)).into_any_element()
        });
    }
    d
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

/// The line sample of a relation (the chips double as the legend): w px wide, 16 high, drawn flat.
pub(crate) fn sample(f: Filter, proposed: bool, w: f32, bg: Hsla) -> impl IntoElement {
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
                Filter::Backs => (EdgeStyle::Supports, None, true),
                Filter::Expands => (EdgeStyle::Expands, None, true),
                Filter::Pulls => (EdgeStyle::Tension, None, false),
            };
            let e = DrawEdge {
                a: [0., mid],
                b: [w, mid],
                style,
                proposed,
                arrow,
                tile: None,
                count: 1,
                src: None,
                vis: true,
            };
            let fr = super::scene::Frame {
                edges: vec![e],
                ..Default::default()
            };
            super::paint::paint_frame(&fr, o, window, cx);
            if let Some(t) = tile {
                let (s, g) = match t {
                    Tile::Question => (14., "?"),
                    Tile::Quote => (14., "\u{201d}"),
                    _ => (14., "#"),
                };
                let tb = Bounds::new(
                    point(o.x + px(w / 2. - s / 2.), o.y + px(mid - s / 2.)),
                    size(px(s), px(s)),
                );
                window.paint_quad(quad(
                    tb,
                    px(4.),
                    bg,
                    px(1.),
                    c(Token::Rule2),
                    BorderStyle::Solid,
                ));
                let line = shape(g, 10., 700., false, c(Token::Ink2), window);
                let _ = line.paint(
                    point(o.x + px(w / 2.) - line.width / 2., o.y + px(mid - 6.)),
                    px(12.),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            if f == Filter::Pulls {
                let tb = Bounds::new(
                    point(o.x + px(w / 2. - 8.), o.y + px(mid - 8.)),
                    size(px(16.), px(16.)),
                );
                window.paint_quad(fill(tb, bg).corner_radii(px(4.)));
                let line = shape("\u{2260}", 11., 700., false, plum().ink, window);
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
