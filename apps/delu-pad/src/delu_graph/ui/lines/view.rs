//! The lines page as it is drawn: each note measured once at its width, put in its place
//! ([`plan`]), and the lines from words to words over them. The rest of the frame is plain boxes.
//!
//! Notes are measured with the elements that draw them, so the text is as large as the system
//! asks for, and a line meets its words at every text size.

use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::super::atoms::{c, mono, sample};
use super::super::from_page::{FromPage, PageLine, PageNote};
use super::super::paint::{self, stroke_of, tile_look, tile_quad};
use super::super::scene::{Filter, Tile};
use super::content::{Content, End, Sheet};
use super::curve::{self, P, Tip};
use super::grow::{self, Flight, Leg, lerp};
use super::plan::{self, CardSize, Columns, HeldSize, Placed, Rect, Stage};
use super::text::{Look, Part};
use super::{Hot, Page};
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::focus::{self, HoldsFocus as _};
use crate::theme;

/// A row of the list, and the list's own title, at the usual text size.
const ROW: f32 = 54.;
const LIST_HEAD: f32 = 44.;
/// Under a note's text: its date.
const FOOT: f32 = 36.;
/// Round a note, as round its card.
const R: f32 = 14.;
/// How far under the middle of its line of text a line runs, and one more line under that one.
const UNDER: f32 = 9.;
const LEVEL: f32 = 3.6;
/// How near a line the pointer is on it.
const NEAR: f32 = 8.;
/// The held note's title, once it has scrolled away on a phone: how high, and from where on.
const PINNED: f32 = 41.;
const PINS: f32 = 30.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Held,
    Card,
    Row,
}

/// A note as measured: every rect is from its own top left.
#[derive(Debug, Clone, Default)]
struct Meas {
    /// The title and what stands above it.
    head: f32,
    /// The title's first line.
    title: Rect,
    /// Each word of the title; none for one that is cut off.
    words: Vec<Option<Rect>>,
    /// Each part's top in the text, and its height.
    parts: Vec<[f32; 2]>,
    /// The height of each part's line of text.
    leads: Vec<f32>,
    text: f32,
    /// The words of each of its lines, in the order of [`Sheet::lines`]: the part they are in, and
    /// their place from that part's top. Empty when the line stands on the title.
    marks: Vec<Vec<(usize, Rect)>>,
}

/// One end of a line, once the sides are known.
#[derive(Debug, Clone, Copy, Default)]
struct Leave {
    /// Which of the end's words it leaves from.
    at: usize,
    level: u8,
}

/// The page measured and placed for one size of the pane.
#[derive(Debug)]
pub(super) struct Laid {
    stage: Stage,
    scale: f32,
    columns: Columns,
    placed: Placed,
    held: Meas,
    notes: Vec<Meas>,
    /// For each line of the page, how it leaves the held note and the other one.
    leaves: Vec<[Leave; 2]>,
    /// On a phone, the lane each line runs down in.
    lanes: Vec<u8>,
    /// Left and right: the upright each kind shares, where many lines leave the title.
    trunks: [Vec<(Filter, f32)>; 2],
    list_words: f32,
}

/// The page at one scroll position, in px from the pane's top left.
#[derive(Debug, Default)]
pub(super) struct Shown {
    held: Rect,
    /// How far the held note's own text has moved up.
    deep: f32,
    notes: Vec<Rect>,
    list: Option<Rect>,
    paths: Vec<(Option<usize>, Vec<P>)>,
}

/// What the pointer is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Under {
    pub(super) hot: Hot,
    /// The note, by its place in [`Content::notes`]; the held one is `None` within.
    pub(super) note: Option<Option<usize>>,
    /// The line whose words these are.
    pub(super) line: Option<usize>,
    pub(super) title: bool,
}

/// A line ready to be painted.
struct Wire {
    kind: Filter,
    path: Vec<P>,
    /// Under the words at both its ends.
    under: Vec<[P; 2]>,
    /// The point of its arrowhead, and a point before it.
    arrow: Option<[P; 2]>,
    /// Where its sign may stand, best place first.
    signs: Vec<P>,
    fade: f32,
    /// How much of its sign is seen.
    sign: f32,
    wide: f32,
}

impl Wire {
    /// Only its first part is drawn yet, 0 to 1; its arrowhead and sign come at the end.
    fn grown(mut self, t: f32) -> Self {
        self.path = curve::cut(&self.path, curve::length(&self.path) * grow::smooth(t));
        for u in &mut self.under {
            u[1][0] = lerp(u[0][0], u[1][0], t);
        }
        self.arrow = self.arrow.filter(|_| t >= 1.);
        self.sign = ((t - 0.6) / 0.4).clamp(0., 1.);
        self
    }
}

/// The colour behind a line's words.
fn wash(kind: Filter) -> Hsla {
    match kind {
        Filter::Links | Filter::Cites | Filter::Expands => c(Token::Ink3),
        _ => stroke_of(kind.look().0, 1).color(),
    }
}

/// Strongest first: what a line covers and which of two washes shows.
fn rank(kind: Filter) -> usize {
    [
        Filter::Pulls,
        Filter::Backs,
        Filter::Expands,
        Filter::SameQuestion,
        Filter::Cites,
        Filter::Links,
        Filter::Similar,
        Filter::Tags,
    ]
    .iter()
    .position(|k| *k == kind)
    .unwrap_or(usize::MAX)
}

/// The relation in a word, over a related note's title.
fn word(kind: Filter) -> &'static str {
    if kind == Filter::Links {
        "Linked"
    } else {
        kind.label()
    }
}

/// The words of one part as drawn: how far they are moved by what stands before them.
#[derive(Clone)]
struct Words {
    text: SharedString,
    styles: Vec<(Range<usize>, HighlightStyle)>,
    /// What is behind or under the words of lines, painted here and not by the text: that would go
    /// on over the space at the end of a wrapped line.
    behind: Vec<(Range<usize>, Behind)>,
    before: usize,
}

#[derive(Debug, Clone, Copy)]
enum Behind {
    Wash(Hsla),
    Underline,
}

/// A part's words, each line's own washed in its colour.
fn words(content: &Content, sheet: &Sheet, part: &Part, mine: bool, hot: &Hot) -> Option<Words> {
    let Part::Words {
        para,
        range,
        pre,
        cut,
    } = part
    else {
        return None;
    };
    let shown = sheet.paras[*para].text.get(range.clone())?;
    let mut text = String::with_capacity(shown.len() + 12);
    if *pre {
        text.push_str("\u{2026} ");
    }
    let before = text.len();
    text.push_str(shown);
    if *cut {
        // after a whole sentence the dots stand apart; a word cut off runs into them
        if !shown.ends_with(char::is_alphanumeric) {
            text.push('\u{a0}');
        }
        text.push('\u{2026}');
    }
    let mut marks: Vec<(Range<usize>, usize)> = Vec::new();
    for &l in &sheet.lines {
        let line = &content.lines[l];
        for (p, r) in if mine { &line.held } else { &line.other }.hits() {
            let r = r.start.max(range.start)..r.end.min(range.end);
            if p == para && r.start < r.end {
                marks.push((r, l));
            }
        }
    }
    let mut cuts: Vec<usize> = marks.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut styles = Vec::new();
    let mut behind = Vec::new();
    for (r, look) in cuts.windows(2).filter_map(|w| {
        let on = || {
            marks
                .iter()
                .filter(|(r, _)| r.start <= w[0] && r.end >= w[1])
                .map(|(_, l)| *l)
        };
        let best = |ls: &mut dyn Iterator<Item = usize>| {
            ls.min_by_key(|l| (!content.lines[*l].main, rank(content.lines[*l].kind)))
        };
        on().next()?;
        let washed = |l: usize, by: f32| Behind::Wash(wash(content.lines[l].kind).opacity(by));
        let look = if let Some(l) = best(&mut on().filter(|l| hot.lines.contains(l))) {
            Some(washed(l, 0.25))
        } else if let Some(l) = best(&mut on().filter(|l| content.lines[*l].main)) {
            (!hot.on()).then(|| washed(l, 0.16))
        } else {
            Some(Behind::Underline)
        };
        let at = |i: usize| i - range.start + before;
        Some((at(w[0])..at(w[1]), look))
    }) {
        let ink = HighlightStyle {
            color: Some(c(Token::Ink)),
            ..HighlightStyle::default()
        };
        behind.extend(look.map(|look| (r.clone(), look)));
        styles.push((r, ink));
    }
    Some(Words {
        text: text.into(),
        styles,
        behind,
        before,
    })
}

/// The words' text, over what is behind it.
fn words_view(words: &Words) -> (Div, TextLayout) {
    let text = StyledText::new(words.text.clone()).with_highlights(words.styles.clone());
    let layout = text.layout().clone();
    let (at, w) = (layout.clone(), words.clone());
    let behind = canvas(
        |_, _, _| (),
        move |b, (), window, _| {
            let Some(line) = at.line_layout_for_index(0) else {
                return;
            };
            let (up, down) = (line.unwrapped_layout.ascent, line.unwrapped_layout.descent);
            for (r, look) in &w.behind {
                for q in boxes(&at, &w.text, r.clone()) {
                    let place = |y: Pixels, h: Pixels| {
                        Bounds::new(b.origin + point(px(q.x), px(q.y) + y), size(px(q.w), h))
                    };
                    let (place, hue) = match look {
                        Behind::Wash(hue) => (place(px(0.), px(q.h)), *hue),
                        // where GPUI puts an underline
                        Behind::Underline => {
                            let y = (px(q.h) + up - down) / 2. + down * 0.618;
                            (place(y, px(1.)), c(Token::Rule3))
                        }
                    };
                    window.paint_quad(fill(place, hue));
                }
            }
        },
    );
    let view = div()
        .relative()
        .when(!words.behind.is_empty(), |d| {
            d.child(behind.absolute().inset_0())
        })
        .child(text);
    (view, layout)
}

fn prose() -> Div {
    div()
        .font_family(crate::editor_theme::body_font())
        .font_weight(theme::prose_weight())
        .text_size(px(16.))
        .line_height(px(25.))
        .text_color(c(Token::Ink2))
}

/// One part of a note, how far in its words begin, and the air under it.
fn part_view(look: Option<Look>, fold: usize, words: Option<Div>) -> (Div, f32, f32) {
    let Some(look) = look else {
        let rule = || div().flex_1().h(px(1.)).bg(c(Token::Rule));
        return (
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .font_family(mono())
                .text_size(px(11.))
                .line_height(px(18.))
                .text_color(c(Token::Ink3))
                .child(rule())
                .child(format!(
                    "{fold} {}",
                    if fold == 1 { "paragraph" } else { "paragraphs" }
                ))
                .child(rule()),
            0.,
            8.,
        );
    };
    let lead = |mark: Div, w: f32| {
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(px(w))
            .h(px(25. * crate::themes::system_text_scale()))
            .flex()
            .items_center()
            .child(mark)
    };
    let (base, mark, inset, under) = match look {
        Look::Body => (prose(), None, 0., 8.),
        Look::Heading => (
            prose()
                .font_family(theme::ui_family())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(c(Token::Ink)),
            None,
            0.,
            3.,
        ),
        Look::Bullet => (
            prose(),
            Some(lead(
                div()
                    .ml(px(2.))
                    .size(px(4.))
                    .rounded_full()
                    .bg(c(Token::Ink3)),
                16.,
            )),
            16.,
            5.,
        ),
        Look::Number(n) => (
            prose(),
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .font_family(mono())
                    .text_size(px(12.))
                    .line_height(px(25.))
                    .text_color(c(Token::Ink3))
                    .child(format!("{n}.")),
            ),
            24.,
            5.,
        ),
        Look::Todo(done) => (
            prose().when(done, |d| d.text_color(c(Token::Ink3))),
            Some(lead(
                div()
                    .size(px(14.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if done { c(Token::Ink) } else { c(Token::Rule3) })
                    .when(done, |d| d.bg(c(Token::Ink)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(done.then(|| crate::design::icon("check", 10., c(Token::Paper)))),
                24.,
            )),
            24.,
            5.,
        ),
        Look::Quote => (
            prose(),
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.))
                    .bg(c(Token::Rule3)),
            ),
            14.,
            8.,
        ),
    };
    (
        base.relative().children(mark).pl(px(inset)).children(words),
        inset,
        under,
    )
}

/// The part `i` of `sheet` as it is drawn, with its words' layout.
fn part_of(
    content: &Content,
    sheet: &Sheet,
    i: usize,
    mine: bool,
    hot: &Hot,
) -> (Div, f32, f32, Option<(TextLayout, Words)>) {
    let part = &sheet.parts[i];
    let words = words(content, sheet, part, mine, hot);
    let (text, layout) = words.as_ref().map(words_view).unzip();
    let (look, fold) = match part {
        Part::Words { para, .. } => (Some(sheet.paras[*para].look), 0),
        Part::Fold(n) => (None, *n),
    };
    let (el, inset, under) = part_view(look, fold, text);
    (el, inset, under, layout.zip(words))
}

fn title_view(title: &str, row: bool) -> (Div, TextLayout) {
    let text = StyledText::new(title.to_owned());
    let layout = text.layout().clone();
    let (size, line) = if row { (14., 20.) } else { (16., 22.) };
    (
        div()
            .text_size(px(size))
            .line_height(px(line))
            .font_weight(FontWeight::BOLD)
            .text_color(c(Token::Ink))
            .when(row, |d| d.truncate())
            .child(text),
        layout,
    )
}

/// Each line of text that `r` touches, from the text's top left, to its last letter there.
pub(super) fn boxes(layout: &TextLayout, text: &str, r: Range<usize>) -> Vec<Rect> {
    let Some(line) = layout.line_layout_for_index(0) else {
        return Vec::new();
    };
    let tall = layout.line_height();
    let at = |i: usize| {
        line.position_for_index(i, tall)
            .map(|p| [f32::from(p.x), f32::from(p.y)])
    };
    let mut out: Vec<Rect> = Vec::new();
    for (i, ch) in text.get(r.clone()).unwrap_or_default().char_indices() {
        if ch.is_whitespace() {
            continue;
        }
        let i = r.start + i;
        let (Some(from), Some(to)) = (at(i), at(i + ch.len_utf8())) else {
            continue;
        };
        // where a line of text ends, the same place is also the next one's start
        let x = if to[1] > from[1] { 0. } else { from[0] };
        match out.last_mut() {
            Some(b) if (b.y - to[1]).abs() < 1. => b.w = to[0] - b.x,
            _ => out.push(Rect {
                x,
                y: to[1],
                w: to[0] - x,
                h: f32::from(tall),
            }),
        }
    }
    out
}

/// The room at the left and right of a note's words.
fn pads(kind: Kind, phone: bool) -> (f32, f32) {
    match (kind, phone) {
        (Kind::Held, true) => (plan::INSET, 14.),
        (_, true) => (14., 14.),
        _ => (18., 18.),
    }
}

/// A related note's title block: how it is related, and its title.
/// `leg`: on its way, when its title may be drawn apart ([`Leg::title`]).
fn head_view(
    content: &Content,
    sheet: &Sheet,
    kind: Kind,
    phone: bool,
    leg: Option<Leg<'_>>,
) -> (Div, TextLayout) {
    let (left, right) = pads(kind, phone);
    let (title, layout) = title_view(&sheet.title, kind == Kind::Row);
    // the held note's goes on to be its name in the Graph
    let apart = |l: Leg<'_>| l.card.own || l.bare && kind == Kind::Held;
    let title = title.when(leg.is_some_and(apart), |d| d.opacity(0.));
    let kinds = kinds_of(content, sheet);
    let head = div().pl(px(left)).pr(px(right));
    let head = match kind {
        Kind::Row => {
            // a plain link needs no sign: it is what the list is about
            let signs: Vec<_> = kinds
                .into_iter()
                .filter(|k| *k != Filter::Links)
                .take(2)
                .map(|k| sample(k, 26., c(Token::Paper)).into_any_element())
                .collect();
            head.pt(px(6.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(title.flex_1().min_w_0())
                .children(signs)
        }
        _ => head
            .pt(px(16.))
            .pb(px(8.))
            .when(kind == Kind::Card, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(12.))
                        .gap_y(px(2.))
                        .mb(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(Token::Ink2))
                        .children(kinds.into_iter().map(|k| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(sample(k, 26., c(Token::Paper)))
                                .child(word(k))
                        })),
                )
            })
            .child(title),
    };
    (head, layout)
}

fn kinds_of(content: &Content, sheet: &Sheet) -> Vec<Filter> {
    let mut kinds: Vec<Filter> = sheet.lines.iter().map(|l| content.lines[*l].kind).collect();
    kinds.sort_by_key(|k| rank(*k));
    kinds.dedup();
    kinds
}

pub(super) fn tall(el: impl IntoElement, w: f32, window: &mut Window, cx: &mut App) -> f32 {
    let room = size(AvailableSpace::Definite(px(w)), AvailableSpace::MinContent);
    let size = div()
        .w(px(w))
        .child(el)
        .into_any_element()
        .layout_as_root(room, window, cx);
    f32::from(size.height)
}

fn measure(
    content: &Content,
    sheet: &Sheet,
    kind: Kind,
    w: f32,
    phone: bool,
    window: &mut Window,
    cx: &mut App,
) -> Meas {
    let (left, right) = pads(kind, phone);
    let inner = (w - left - right).max(1.);
    let mine = kind == Kind::Held;
    let (head, title) = head_view(content, sheet, kind, phone, None);
    let head = tall(head, w, window, cx);
    let first = boxes(&title, &sheet.title, 0..sheet.title.len())
        .first()
        .copied()
        .unwrap_or(Rect {
            h: 22.,
            ..Rect::default()
        });
    let line = title.line_layout_for_index(0);
    let lines = line
        .as_ref()
        .map_or(1., |l| 1. + l.wrap_boundaries().len() as f32);
    // a title cut short ends after its dots
    let wide = match &line {
        Some(l) if kind == Kind::Row => f32::from(l.unwrapped_layout.width),
        _ => first.w,
    };
    let under = if kind == Kind::Row { 0. } else { 8. };
    let mut out = Meas {
        head,
        title: Rect {
            x: left,
            y: head - under - lines * first.h,
            w: wide.min(inner),
            h: first.h,
        },
        marks: vec![Vec::new(); sheet.lines.len()],
        ..Meas::default()
    };
    out.words = grow::words_of(&sheet.title)
        .map(|r| {
            let b = *boxes(&title, &sheet.title, r).first()?;
            Some(Rect {
                x: out.title.x + b.x,
                y: out.title.y + b.y,
                ..b
            })
        })
        .collect();
    for (i, part) in sheet.parts.iter().enumerate() {
        let (el, inset, air, words) = part_of(content, sheet, i, mine, &Hot::default());
        let el = el.when(kind == Kind::Row, |d| {
            d.text_size(px(15.))
                .line_height(px(22.))
                .whitespace_nowrap()
        });
        let h = tall(el, inner, window, cx);
        out.parts.push([out.text, h]);
        // a fold is one line, there whole or not
        out.leads.push(
            words
                .as_ref()
                .map_or(h, |(layout, _)| f32::from(layout.line_height())),
        );
        out.text += h + air;
        let (Some((layout, words)), Part::Words { para, range, .. }) = (words, part) else {
            continue;
        };
        for (k, l) in sheet.lines.iter().enumerate() {
            let line = &content.lines[*l];
            for (p, r) in if mine { &line.held } else { &line.other }.hits() {
                let r = r.start.max(range.start)..r.end.min(range.end);
                if p != para || r.start >= r.end {
                    continue;
                }
                let at = |x: usize| x - range.start + words.before;
                for mut b in boxes(&layout, &words.text, at(r.start)..at(r.end)) {
                    b.x = (b.x + inset).min(inner) + left;
                    b.w = b.w.min(left + inner - b.x).max(0.);
                    out.marks[k].push((i, b));
                }
            }
        }
    }
    out
}

impl Laid {
    pub(super) fn fits(&self, stage: Stage, scale: f32) -> bool {
        self.stage == stage && self.scale == scale
    }

    pub(super) fn over(&self) -> f32 {
        self.placed.over
    }

    pub(super) fn new(
        content: &Content,
        stage: Stage,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let rows = content.notes.len() - content.cards;
        let columns = Columns::of(stage, content.cards, rows > 0);
        let phone = stage.phone;
        let held = measure(
            content,
            &content.held,
            Kind::Held,
            columns.held,
            phone,
            window,
            cx,
        );
        let notes: Vec<Meas> = content
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let kind = if i < content.cards {
                    Kind::Card
                } else {
                    Kind::Row
                };
                measure(content, n, kind, columns.other, phone, window, cx)
            })
            .collect();
        let size = HeldSize {
            head: held.head,
            parts: held.parts.clone(),
            text: held.text,
            foot: FOOT * scale,
        };
        let cards: Vec<CardSize> = notes[..content.cards]
            .iter()
            .zip(&content.notes)
            .map(|(m, n)| {
                // its strongest line, first of its own
                let l = n.lines.first().copied().unwrap_or(0);
                let mine = held.marks.get(l).and_then(|v| v.first());
                let its = m.marks.first().and_then(|v| v.first());
                let y = |m: &Meas, b: Option<&(usize, Rect)>| {
                    b.map_or(m.title.y + m.title.h / 2., |(p, b)| {
                        m.head + m.parts[*p][0] + b.y + b.h / 2.
                    })
                };
                CardSize {
                    tall: m.head + m.text + FOOT * scale,
                    from: mine.map(|(p, _)| *p),
                    held_y: y(&held, mine),
                    here_y: y(m, its),
                    rank: rank(content.lines[l].kind) as u8,
                    both: mine.is_some() && its.is_some(),
                }
            })
            .collect();
        let list = (rows > 0).then_some((LIST_HEAD + rows as f32 * ROW) * scale + 6.);
        let placed = plan::place(&columns, &size, &cards, list);
        let words = tall_wide(&content.list_words(), window, cx);
        let mut laid = Self {
            stage,
            scale,
            columns,
            placed,
            held,
            notes,
            leaves: vec![Default::default(); content.lines.len()],
            lanes: vec![0; content.lines.len()],
            trunks: Default::default(),
            list_words: words,
        };
        laid.settle(content);
        laid
    }

    /// Whether a note stands right of the held one.
    fn right(&self, content: &Content, note: usize) -> bool {
        if note < content.cards {
            self.placed.cards[note].right
        } else {
            self.placed.list.is_none_or(|l| l.right)
        }
    }

    /// Lines that leave along the same line of text go under each other, the nearest on top; many
    /// from one title share an upright; on a phone each has its lane.
    fn settle(&mut self, content: &Content) {
        let phone = self.stage.phone;
        let mut sheets: Vec<(&Meas, &Sheet, bool, f32)> =
            vec![(&self.held, &content.held, true, self.columns.held)];
        sheets.extend(
            self.notes
                .iter()
                .zip(&content.notes)
                .map(|(m, s)| (m, s, false, self.columns.other)),
        );
        let mut leaves = self.leaves.clone();
        for (m, s, mine, w) in sheets {
            let mut ends: Vec<(f32, usize, usize, bool)> = Vec::new();
            for (k, &l) in s.lines.iter().enumerate() {
                let right = !phone && self.right(content, content.lines[l].note) == mine;
                let gap = |b: &Rect| if right { w - b.x - b.w } else { b.x };
                let words = &m.marks[k];
                // the words nearest the edge, but not further down for a few px
                let at = (0..words.len()).reduce(|a, b| {
                    if gap(&words[b].1) < gap(&words[a].1) - 24. {
                        b
                    } else {
                        a
                    }
                });
                if let Some(at) = at {
                    ends.push((gap(&words[at].1), k, at, right));
                }
            }
            ends.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut took: Vec<(u8, f32, f32, f32)> = Vec::new();
            for (_, k, at, right) in ends {
                let y = |(p, b): &(usize, Rect)| m.parts[*p][0] + b.y;
                let b = &m.marks[k][at];
                let (from, to) = if right {
                    (b.1.x, w)
                } else {
                    (0., b.1.x + b.1.w)
                };
                let mut level = 0;
                while took
                    .iter()
                    .any(|t| t.0 == level && (t.1 - y(b)).abs() < 6. && t.2 < to && t.3 > from)
                {
                    level += 1;
                }
                leaves[s.lines[k]][usize::from(!mine)] = Leave { at, level };
                took.push((level, y(b), from, to));
                for (i, o) in m.marks[k].iter().enumerate() {
                    if i != at {
                        took.push((level, y(o), o.1.x, o.1.x + o.1.w));
                    }
                }
            }
        }
        self.leaves = leaves;
        if phone {
            self.lay_lanes(content);
            return;
        }
        for right in [false, true] {
            let mut kinds: Vec<Filter> = content
                .lines
                .iter()
                .filter(|l| l.held == End::Title && self.right(content, l.note) == right)
                .map(|l| l.kind)
                .collect();
            kinds.extend(
                content
                    .list_line()
                    .filter(|_| self.placed.list.is_some_and(|l| l.right == right))
                    .map(|l| l.0),
            );
            if kinds.len() > 2 {
                // the weakest stands nearest the held note
                kinds.sort_by_key(|k| std::cmp::Reverse(rank(*k)));
                kinds.dedup();
                self.trunks[usize::from(right)] = kinds
                    .into_iter()
                    .enumerate()
                    .map(|(i, k)| (k, 16. + i as f32 * 8.))
                    .collect();
            }
        }
    }

    fn lay_lanes(&mut self, content: &Content) {
        let shown = self.shown(content, 0.);
        let mut order: Vec<usize> = (0..content.lines.len())
            .filter(|&l| content.lines[l].held != End::Title)
            .collect();
        order.sort_by_key(|&l| !content.lines[l].main);
        let mut busy: Vec<(u8, f32, f32)> = Vec::new();
        for l in order {
            let (a, b) = (
                self.tip(content, &shown, l, true).0.at[1],
                self.tip(content, &shown, l, false).0.at[1],
            );
            let (from, to) = (a.min(b) - 4., a.max(b) + 4.);
            let lane = (1..3)
                .find(|k| !busy.iter().any(|q| q.0 == *k && q.1 < to && q.2 > from))
                .unwrap_or(3);
            busy.push((lane, from, to));
            self.lanes[l] = lane;
        }
    }

    /// Where everything stands with the page scrolled by `by`.
    pub(super) fn shown(&self, content: &Content, by: f32) -> Shown {
        let (side, deep) = self.placed.scrolled(by);
        let up = |r: Rect| Rect { y: r.y - side, ..r };
        let list = self.placed.list.map(|l| up(l.rect));
        let mut notes: Vec<Rect> = self.placed.cards.iter().map(|s| up(s.rect)).collect();
        if let Some(l) = list {
            let row = ROW * self.scale;
            notes.extend((0..content.notes.len() - content.cards).map(|i| Rect {
                y: l.y + LIST_HEAD * self.scale + i as f32 * row,
                h: row,
                ..l
            }));
        }
        Shown {
            held: if self.stage.phone {
                up(self.placed.held)
            } else {
                self.placed.held
            },
            deep,
            notes,
            list,
            paths: Vec::new(),
        }
    }

    /// The sheets between their cards and their places. `now`: where the held note belongs just now.
    fn on_the_way(&self, shown: &mut Shown, flight: &Flight, now: Rect) {
        let held = shown.held;
        shown.held = flight.at(0, now);
        for (i, r) in shown.notes.iter_mut().enumerate() {
            *r = if self.stage.phone {
                flight.unfold(i + 1, *r, shown.held, held)
            } else {
                flight.beside(i + 1, *r, shown.held)
            };
        }
        let i = shown.notes.len() + 1;
        shown.list = shown.list.map(|r| {
            if self.stage.phone {
                flight.unfold(i, r, shown.held, held)
            } else {
                flight.beside(i, r, shown.held)
            }
        });
    }

    /// A part's top in the held note's text or in another's.
    fn top(&self, m: &Meas, part: usize, mine: bool) -> f32 {
        if mine {
            self.placed.parts[part]
        } else {
            m.parts[part][0]
        }
    }

    /// How far down its sheet the held note's text shows, wide panes only: to the end of the last
    /// line that is there whole when the text is scrolled up by `deep`. The rest is scrolled.
    fn shows(&self, held: &Rect, deep: f32) -> f32 {
        let room = (held.h - self.held.head - FOOT * self.scale).max(0.);
        let low = deep + room;
        let cut = self.held.parts.iter().zip(&self.held.leads).enumerate();
        for (i, ([_, tall], lead)) in cut {
            let top = self.placed.parts[i];
            if top < low && low < top + tall {
                // a half px: line tops are sums of floats
                return top + ((low - top + 0.5) / lead).floor() * lead - deep;
            }
        }
        room
    }

    /// The part of the held note's sheet its lines' words are seen in.
    fn window(&self, held: &Rect, deep: f32) -> [f32; 2] {
        [
            held.y + self.held.head + 3.,
            held.y + self.held.head + self.shows(held, deep) - 2.,
        ]
    }

    /// One end of line `l`: where it leaves the note, the strokes under its words, and whether
    /// the words are scrolled out of the held note.
    fn tip(
        &self,
        content: &Content,
        shown: &Shown,
        l: usize,
        mine: bool,
    ) -> (Tip, Vec<[P; 2]>, bool) {
        let line = &content.lines[l];
        let (m, r, sheet) = if mine {
            (&self.held, &shown.held, &content.held)
        } else {
            (
                &self.notes[line.note],
                &shown.notes[line.note],
                &content.notes[line.note],
            )
        };
        let right = !self.stage.phone && self.right(content, line.note) == mine;
        let edge = if right { r.x + r.w } else { r.x };
        let k = sheet.lines.iter().position(|x| *x == l).unwrap_or(0);
        let words = &m.marks[k];
        let leave = self.leaves[l][usize::from(!mine)];
        let deep = if mine { shown.deep } else { 0. };
        let Some((part, at)) = words.get(leave.at) else {
            return (self.title_tip(m, r, right), Vec::new(), false);
        };
        let low = (UNDER + LEVEL * f32::from(leave.level)) * self.scale;
        let y = |part: usize, b: &Rect| {
            r.y + m.head + self.top(m, part, mine) + b.y + b.h / 2. + low - deep
        };
        let x = r.x + if right { at.x + at.w } else { at.x };
        let own = y(*part, at);
        let [lo, hi] = self.window(r, shown.deep);
        let clips = mine && !self.stage.phone;
        let out = clips && !(lo..=hi).contains(&own);
        // words scrolled out of the held note: the line ends at its edge, on the side they went
        let own = if out { own.min(hi).max(lo) } else { own };
        let under = words
            .iter()
            .map(|(p, b)| (y(*p, b), b))
            .filter(|(y, _)| !out && (!clips || (lo - 2.0..=hi + 4.).contains(y)))
            .map(|(y, b)| [[r.x + b.x, y], [r.x + b.x + b.w, y]])
            .collect();
        (
            Tip {
                at: [if out { edge } else { x }, own],
                edge,
                right,
            },
            under,
            out,
        )
    }

    fn title_tip(&self, m: &Meas, r: &Rect, right: bool) -> Tip {
        let t = &m.title;
        Tip {
            at: [
                r.x + if right { t.x + t.w + 6. } else { t.x - 5. },
                r.y + t.y + t.h / 2.,
            ],
            edge: if right { r.x + r.w } else { r.x },
            right,
        }
    }

    /// The path between two ends.
    fn path(
        &self,
        kind: Filter,
        a: Tip,
        b: Tip,
        from_title: bool,
        lane: u8,
        pinned: bool,
    ) -> Vec<P> {
        if self.stage.phone {
            // a title that has scrolled away stays at the top: its lines go on up into it
            let mut a = a.at;
            if from_title && pinned {
                a[1] = a[1].max(PINNED - 20.);
            }
            return curve::upright(a, b.at, self.columns.lane() + f32::from(lane) * 7.);
        }
        let shared = self.trunks[usize::from(a.right)]
            .iter()
            .find(|(k, _)| from_title && *k == kind);
        match shared {
            // almost level, a corner down and one back up would be a kink
            Some((_, x)) if (a.at[1] - b.at[1]).abs() > 2. * curve::BEND => {
                curve::upright(a.at, b.at, a.edge + if a.right { *x } else { -*x })
            }
            _ => curve::across(a, b),
        }
    }

    /// The lines that show: each card's strongest, the one to the list, and those pointed at.
    fn wires(&self, content: &Content, shown: &mut Shown, hot: &Hot, pinned: bool) -> Vec<Wire> {
        let mut out: Vec<(usize, bool, Wire)> = Vec::new();
        let look = |lit: bool, off: bool| {
            let fade = if lit || !hot.on() { 1. } else { 0.16 };
            (
                if off { fade * 0.5 } else { fade },
                if lit { 0.4 } else { 0. },
            )
        };
        for (l, line) in content.lines.iter().enumerate() {
            let lit = hot.lines.contains(&l);
            if !line.main && !lit {
                continue;
            }
            let (a, mut under, a_off) = self.tip(content, shown, l, true);
            let (b, there, _) = self.tip(content, shown, l, false);
            under.extend(there);
            let title = line.held == End::Title;
            let path = self.path(line.kind, a, b, title, self.lanes[l], pinned);
            let (fade, wide) = look(lit, a_off);
            let ends_in = match line.out {
                Some(true) => Some((&line.other, false)),
                Some(false) => Some((&line.held, true)),
                None => None,
            };
            let points = matches!(line.kind, Filter::Links | Filter::Cites | Filter::Expands);
            let arrow = ends_in
                .filter(|(end, _)| {
                    points && !a_off && (**end == End::Title || line.kind == Filter::Expands)
                })
                .and_then(|(_, back)| head_of(&path, back));
            let signs = self.signs(line.kind, &path, a, b, title, self.lanes[l]);
            shown.paths.push((Some(l), path.clone()));
            out.push((
                rank(line.kind),
                lit,
                Wire {
                    kind: line.kind,
                    path,
                    under,
                    arrow,
                    signs,
                    fade,
                    sign: 1.,
                    wide,
                },
            ));
        }
        if let (Some((kind, way)), Some(list)) = (content.list_line(), shown.list) {
            let right = self.placed.list.is_some_and(|l| l.right);
            let a = self.title_tip(&self.held, &shown.held, right && !self.stage.phone);
            let beside = self.stage.phone || right;
            let b = Tip {
                at: [
                    if beside {
                        list.x + 13.
                    } else {
                        list.x + 25. + self.list_words
                    },
                    list.y + 22. * self.scale,
                ],
                edge: if beside { list.x } else { list.x + list.w },
                right: !beside,
            };
            let path = self.path(kind, a, b, true, 0, pinned);
            let (fade, wide) = look(hot.list, false);
            shown.paths.push((None, path.clone()));
            out.push((
                rank(kind),
                hot.list,
                Wire {
                    kind,
                    // one line stands for many: it points only where all of them do
                    arrow: (way == Some(false)).then(|| head_of(&path, true)).flatten(),
                    path,
                    under: Vec::new(),
                    signs: Vec::new(),
                    fade,
                    sign: 1.,
                    wide,
                },
            ));
        }
        // the strongest over the others, and those pointed at over all
        out.sort_by_key(|(rank, lit, _)| (*lit, std::cmp::Reverse(*rank)));
        out.into_iter().map(|w| w.2).collect()
    }

    /// The places along a line where its sign may stand.
    fn signs(&self, kind: Filter, path: &[P], a: Tip, b: Tip, title: bool, lane: u8) -> Vec<P> {
        if kind.look().1.is_none() {
            return Vec::new();
        }
        if self.stage.phone {
            let x = self.columns.lane() + f32::from(lane) * 7.;
            let top = a.at[1].min(b.at[1]).max(0.) + 14.;
            let low = a.at[1].max(b.at[1]).min(self.stage.h) - 14.;
            return if low > top {
                [0.5, 0.3, 0.7].map(|t| [x, top + (low - top) * t]).to_vec()
            } else {
                Vec::new()
            };
        }
        let shared = self.trunks[usize::from(a.right)]
            .iter()
            .find(|(k, _)| title && *k == kind);
        if let Some((_, x)) = shared {
            let x = a.edge + if a.right { *x } else { -*x };
            return vec![[(x + b.edge) / 2., b.at[1]]];
        }
        let long = curve::length(path);
        [0.5, 0.36, 0.64, 0.24, 0.76]
            .iter()
            .filter_map(|t| curve::point_at(path, long * t))
            .collect()
    }

    /// What stands at `p`.
    pub(super) fn under(&self, content: &Content, shown: &Shown, p: P) -> Under {
        let inside = |r: &Rect| p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h;
        let near = || {
            let line = shown
                .paths
                .iter()
                .map(|(l, path)| (l, curve::distance(path, p)))
                .filter(|(_, d)| *d < NEAR)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match line {
                Some((Some(l), _)) => Hot {
                    lines: vec![*l],
                    list: false,
                },
                Some((None, _)) => Hot {
                    lines: Vec::new(),
                    list: true,
                },
                None => Hot::default(),
            }
        };
        // the lines whose words are here, and whether this is the title
        let on = |m: &Meas, r: &Rect, sheet: &Sheet, mine: bool| {
            let deep = if mine { shown.deep } else { 0. };
            let at = |b: &Rect, y: f32| {
                let (x, y) = (p[0] - r.x - b.x, p[1] - r.y - y - b.y);
                (-2.0..b.w + 2.).contains(&x) && (0.0..b.h).contains(&y)
            };
            let [lo, hi] = self.window(r, shown.deep);
            let clipped = mine && !self.stage.phone && !(lo..hi).contains(&p[1]);
            let words: Vec<usize> = sheet
                .lines
                .iter()
                .zip(&m.marks)
                .filter(|(_, bs)| {
                    !clipped
                        && bs
                            .iter()
                            .any(|(i, b)| at(b, m.head + self.top(m, *i, mine) - deep))
                })
                .map(|(l, _)| *l)
                .collect();
            let title = p[1] < r.y + m.head && p[1] >= r.y + m.title.y;
            (words, title)
        };
        let first = |words: &[usize]| {
            words
                .iter()
                .copied()
                .min_by_key(|l| (!content.lines[*l].main, rank(content.lines[*l].kind)))
        };
        if let Some(i) = shown.notes.iter().position(inside) {
            let (words, title) = on(&self.notes[i], &shown.notes[i], &content.notes[i], false);
            return Under {
                hot: Hot {
                    lines: content.notes[i].lines.clone(),
                    list: false,
                },
                note: Some(Some(i)),
                line: first(&words),
                title,
            };
        }
        if shown.list.as_ref().is_some_and(inside) {
            return Under {
                hot: Hot {
                    lines: Vec::new(),
                    list: true,
                },
                ..Under::default()
            };
        }
        if inside(&shown.held) {
            let (words, title) = on(&self.held, &shown.held, &content.held, true);
            let hot = if !words.is_empty() {
                Hot {
                    lines: words.clone(),
                    list: false,
                }
            } else if title {
                Hot {
                    lines: (0..content.lines.len())
                        .filter(|l| content.lines[*l].held == End::Title)
                        .collect(),
                    list: shown.list.is_some(),
                }
            } else {
                near()
            };
            return Under {
                hot,
                note: Some(None),
                line: first(&words),
                title,
            };
        }
        Under {
            hot: near(),
            ..Under::default()
        }
    }

    /// The scroll that brings the list's top to the pane's.
    fn list_at(&self) -> f32 {
        let tall = self.stage.h;
        self.placed.list.map_or(0., |l| {
            self.placed.reach(&Rect { h: tall, ..l.rect }, 0., tall)
        })
    }
}

/// How wide the list's title is.
fn tall_wide(words: &str, window: &mut Window, cx: &mut App) -> f32 {
    let size = list_title(words).into_any_element().layout_as_root(
        size(AvailableSpace::MaxContent, AvailableSpace::MinContent),
        window,
        cx,
    );
    f32::from(size.width)
}

fn list_title(words: &str) -> Div {
    div()
        .flex()
        .text_size(px(13.))
        .line_height(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(Token::Ink2))
        .whitespace_nowrap()
        .child(words.to_owned())
}

/// The arrowhead at the path's end, or at its start.
fn head_of(path: &[P], back: bool) -> Option<[P; 2]> {
    let path: Vec<P> = if back {
        path.iter().rev().copied().collect()
    } else {
        path.to_vec()
    };
    let long = curve::length(&path);
    Some([*path.last()?, curve::point_at(&path, (long - 9.).max(0.))?])
}

fn paint_wires(wires: &[Wire], b: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let at = |p: P| point(b.origin.x + px(p[0]), b.origin.y + px(p[1]));
    let mut taken: Vec<P> = Vec::new();
    let mut signs: Vec<(P, Tile, f32, f32)> = Vec::new();
    // the ones on top choose the place of their sign first
    for w in wires.iter().rev() {
        let Some(tile) = w.kind.look().1 else {
            continue;
        };
        let free = w.signs.iter().find(|p| {
            p[1] > 12.
                && p[1] < f32::from(b.size.height) - 12.
                && !taken
                    .iter()
                    .any(|t| (t[0] - p[0]).abs() < 20. && (t[1] - p[1]).abs() < 20.)
        });
        if let Some(p) = free {
            taken.push(*p);
            signs.push((*p, tile, w.fade, w.sign));
        }
    }
    for w in wires {
        let stroke = stroke_of(w.kind.look().0, 1).wider(w.wide).faded(w.fade);
        let lines = std::iter::once(w.path.clone()).chain(w.under.iter().map(|u| u.to_vec()));
        for line in lines {
            // a line of two strokes is the Graph's sign for notes that disagree
            let sides: &[f32] = if w.kind == Filter::Pulls {
                &[1.6, -1.6]
            } else {
                &[0.]
            };
            for by in sides {
                let line = curve::beside(&line, *by);
                if let Some(path) = paint::bent_path(&line, b.origin, &stroke) {
                    window.paint_path(path, stroke.color());
                }
            }
        }
        if let Some([tip, from]) = w.arrow {
            let (dx, dy) = (tip[0] - from[0], tip[1] - from[1]);
            let l = dx.hypot(dy).max(0.001);
            let (ux, uy) = (dx / l, dy / l);
            let mut head = PathBuilder::fill();
            head.move_to(at([tip[0] + ux, tip[1] + uy]));
            for side in [3.6, -3.6] {
                head.line_to(at([
                    tip[0] - ux * 6.5 - uy * side,
                    tip[1] - uy * 6.5 + ux * side,
                ]));
            }
            head.close();
            if let Ok(head) = head.build() {
                window.paint_path(head, stroke.color());
            }
        }
    }
    for (p, tile, fade, seen) in signs.into_iter().filter(|s| s.3 > 0.) {
        let s = if tile == Tile::NotEqual { 20. } else { 16. };
        let (sign, hue) = tile_look(tile);
        let ink = hue.map_or(c(Token::Ink2), |h| h.ink);
        let place = Bounds::new(at([p[0] - s / 2., p[1] - s / 2.]), size(px(s), px(s)));
        // the line passes behind the sign, also where it is pale
        window.paint_quad(fill(place, c(Token::Paper).opacity(seen)).corner_radii(px(5.)));
        window.with_element_opacity(Some(fade * seen), |window| {
            window.paint_quad(tile_quad(place, hue, c(Token::Paper)));
        });
        paint::text(
            window,
            cx,
            b.origin,
            [p[0], p[1] + if tile == Tile::Quote { 2. } else { 0. }],
            sign,
            if s > 16. { 13. } else { 11. },
            600.,
            false,
            ink.opacity(fade * seen),
            true,
            false,
        );
    }
}

/// A note's box: the sheet, its line and its lift, like its card's.
fn sheet_box(id: ElementId, r: &Rect, held: bool) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
        .rounded(px(R))
        .when(!held, |d| d.shadow(crate::design::shadow::sheet()))
}

fn sheet_line(held: bool) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(R))
        .border(px(if held { 1.5 } else { crate::folder_card::EDGE }))
        .border_color(if held {
            c(Token::Ink3)
        } else {
            theme::Theme::line_sheet()
        })
}

fn foot_view(words: &str) -> Div {
    div()
        .font_family(mono())
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(c(Token::Ink3))
        .truncate()
        .child(words.to_owned())
}

impl Workspace {
    /// The page in a pane of `b`, at the scroll position it has.
    pub(super) fn lines_stage(
        &mut self,
        b: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let phone = self.gx_touch_phone();
        let stage = Stage {
            w: f32::from(b.size.width),
            h: f32::from(b.size.height),
            phone,
            foot: crate::delu_mobile::insets::page_foot(if phone { 12. } else { 16. }),
        };
        let scale = crate::themes::system_text_scale();
        let cards = self.lines_cards();
        let going = self.lines_going(b.origin);
        let page = self.lines.as_mut()?;
        let content = page.content.clone()?;
        page.pane = b;
        let laid = match page.laid.clone().filter(|l| l.fits(stage, scale)) {
            Some(laid) => laid,
            None => {
                let laid = Rc::new(Laid::new(&content, stage, scale, window, cx));
                page.laid = Some(laid.clone());
                laid
            }
        };
        let turned = self.lines_turn.as_mut().map(|turn| {
            // the way back from the Graph begins when the page is laid out
            if turn.from.is_none() {
                turn.from = page.stands().map(Rc::new);
            }
            turn.words()
        });
        if turned.is_some_and(|words| words <= 0.) {
            return None;
        }
        let mut by = (-f32::from(page.scroll.offset().y)).clamp(0., laid.over());
        // the keyboard moved to a note: the page follows it, once
        let on = page.keyed(window);
        if std::mem::replace(&mut page.followed, on) != on
            && let Some(r) = on.and_then(|i| laid.shown(&content, 0.).notes.get(i).copied())
        {
            by = laid.placed.reach(&r, by, stage.h);
            page.scroll.set_offset(point(px(0.), px(-by)));
        }
        let hot = if turned.is_some() {
            Hot::default()
        } else {
            page.pointed(&content, window)
        };
        let mut shown = laid.shown(&content, by);
        let bare = going
            .as_ref()
            .map(|_| Flight::bare(content.notes.len() + 2));
        let grow = page.grow.as_mut().filter(|_| bare.is_none());
        let mut now = shown.held;
        let flight = bare.or_else(|| {
            let g = grow?;
            now = g.held(shown.held, b.origin);
            g.flight()?;
            let titles: Vec<&str> = std::iter::once(&content.held)
                .chain(&content.notes)
                .map(|n| n.title.as_str())
                .collect();
            g.find(&cards, &titles, b.origin, window, cx);
            g.flight()
        });
        if let Some(f) = flight.as_ref().filter(|f| !f.bare) {
            laid.on_the_way(&mut shown, f, now);
        }
        // on the way the sheets go over the whole pane and do not scroll
        let flies = flight.as_ref().is_some_and(|f| !f.ready);
        let pinned = phone && by > PINS && (!flies || going.is_some());
        let mut wires = laid.wires(&content, &mut shown, &hot, pinned);
        if let Some(going) = &going {
            // the Graph has the lines and their signs; what is under the words goes with them
            for w in &mut wires {
                w.path.clear();
                w.signs.clear();
            }
            shown.held = going.at(0, shown.held);
            for (i, r) in shown.notes.iter_mut().enumerate() {
                *r = going.at(i + 1, *r);
            }
        }
        if let Some(f) = flight.as_ref().filter(|f| f.lines < 1.) {
            wires = if f.lines > 0. {
                wires.into_iter().map(|w| w.grown(f.lines)).collect()
            } else {
                Vec::new()
            };
        }
        // the page scrolls as one box; what stands still in the pane goes down with it
        let down = |r: &Rect| Rect {
            y: r.y + if flies { 0. } else { by },
            ..*r
        };
        let in_sight = |r: &Rect| r.y < stage.h && r.y + r.h > 0.;
        let leg = |i: usize| flight.as_ref().and_then(|f| f.leg(i));
        let r = down(&shown.held);
        let mut held = Some(self.lines_held(&content, &laid, &shown, r, &hot, leg(0), window, cx));
        // on its way the held note is over the others; on a phone they are in its text
        let over = held.take_if(|_| flight.is_some() && !phone);
        let mut body = div()
            .relative()
            .w_full()
            .h(px(stage.h + if flies { 0. } else { laid.over() }))
            .children(held);
        if let Some(list) = shown.list.filter(|l| in_sight(l)) {
            let pale = hot.on()
                && !hot.list
                && !hot
                    .lines
                    .iter()
                    .any(|l| content.lines[*l].note >= content.cards);
            body = body.child(
                sheet_box("lines-list".into(), &down(&list), going.is_some())
                    .when(going.is_none(), |d| d.bg(theme::Theme::bg_body()))
                    .when_some(leg(content.notes.len() + 1), |d, l| {
                        d.overflow_hidden().opacity(l.seen() * l.text)
                    })
                    .child(
                        div()
                            .absolute()
                            .left(px(if phone { 14. } else { 18. }))
                            .top(px(12.))
                            .when(pale, |d| d.opacity(0.42))
                            .child(list_title(&content.list_words())),
                    )
                    .child(sheet_line(false)),
            );
        }
        for (i, r) in shown.notes.iter().enumerate() {
            if in_sight(r) {
                let leg = leg(i + 1);
                body =
                    body.child(self.lines_note(&content, &laid, i, down(r), &hot, leg, window, cx));
            } else if let Some(keys) = self.lines.as_ref().and_then(|p| p.keys.get(i + 1)) {
                // out of sight: only a place for Tab to go to
                body = body.child(div().id(("lines-note", i)).absolute().holds(keys));
            }
        }
        let body = body.children(over);
        let below = shown
            .list
            .filter(|l| !flies && content.cards > 0 && l.y > stage.h - LIST_HEAD * scale - 6.);
        let page = self.lines.as_mut()?;
        page.shown = Rc::new(shown);
        let scroll = page.scroll.clone();
        let bar = page.bar.render(&scroll);
        let to_list = laid.list_at();
        let stage = div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("lines-scroll")
                    .debug_selector(|| "lines-scroll".into())
                    .size_full()
                    .when(!flies, |d| d.overflow_y_scroll().track_scroll(&scroll))
                    .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, _, cx| {
                        // a finger points with a tap
                        if !crate::delu_mobile::touch_targets() {
                            let under = w.lines_under(ev.position);
                            w.lines_point(under.hot, cx);
                        }
                    }))
                    .on_hover(cx.listener(|w, over: &bool, _, cx| {
                        if !over && !crate::delu_mobile::touch_targets() {
                            w.lines_point(Hot::default(), cx);
                        }
                    }))
                    .on_click(cx.listener(|w, ev: &ClickEvent, window, cx| {
                        w.lines_click(ev.position(), window, cx);
                    }))
                    .child(body),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, (), window, cx| {
                        window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
                            paint_wires(&wires, b, window, cx);
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .when(pinned, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(laid.placed.held.x))
                        .w(px(laid.placed.held.w))
                        .top_0()
                        .h(px(PINNED))
                        .occlude()
                        .pl(px(plan::INSET))
                        .pr(px(14.))
                        .flex()
                        .items_center()
                        .bg(theme::Theme::bg_body())
                        .border_b_1()
                        .border_color(c(Token::Rule))
                        .child(title_view(&content.held.title, true).0.min_w_0()),
                )
            })
            .when_some(below, |d, list| {
                d.child(
                    div()
                        .absolute()
                        .left(px(list.x))
                        .w(px(list.w))
                        .bottom(px(stage.foot - 2.))
                        .flex()
                        .justify_center()
                        .child(
                            focus::focusable(
                                div()
                                    .id("lines-below")
                                    .debug_selector(|| "lines-below".into())
                                    .occlude()
                                    .h(px(if phone { 36. } else { 30. }))
                                    .px(px(12.))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .bg(c(Token::Raised))
                                    .border_1()
                                    .border_color(c(Token::Rule2))
                                    .shadow(crate::design::shadow::sheet())
                                    .child(list_title(&content.list_words()))
                                    .child(crate::design::icon(
                                        "chevron-down",
                                        14.,
                                        c(Token::Ink3),
                                    )),
                                15.,
                            )
                            .on_click(cx.listener(
                                move |w, _, _, cx| {
                                    if let Some(page) = &w.lines {
                                        page.scroll.set_offset(point(px(0.), px(-to_list)));
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                )
            })
            .when(!flies, |d| d.child(bar));
        if let Some(words) = turned {
            let stage = stage.when(going.is_none(), |d| d.bg(theme::Theme::bg_body()));
            let stage = crate::design::motion::inert(stage).seen(words);
            return Some(stage.into_any_element());
        }
        Some(if flies {
            crate::design::motion::inert(stage).into_any_element()
        } else {
            stage.into_any_element()
        })
    }

    /// The held note, with its own text scrolled so that its words stay beside the others'.
    #[allow(clippy::too_many_arguments, reason = "one frame's facts, passed once")]
    fn lines_held(
        &self,
        content: &Content,
        laid: &Laid,
        shown: &Shown,
        r: Rect,
        hot: &Hot,
        leg: Option<Leg<'_>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let phone = laid.stage.phone;
        let (left, right) = pads(Kind::Held, phone);
        let m = &laid.held;
        let bare = leg.is_some_and(|l| l.bare);
        let foot = FOOT * laid.scale;
        let room = (r.h - m.head - foot).max(0.);
        let shows = if phone {
            room
        } else {
            laid.shows(&r, shown.deep)
        };
        let mut text = div()
            .debug_selector(|| "lines-held-text".into())
            .absolute()
            .left_0()
            .right_0()
            .top(px(m.head))
            .h(px(shows))
            .when(!phone, |d| d.overflow_hidden());
        for i in 0..content.held.parts.len() {
            let top = laid.placed.parts[i] - shown.deep;
            let y = shown.held.y + m.head + top;
            if y > laid.stage.h || y + m.parts[i][1] < 0. || !phone && top >= shows {
                continue;
            }
            text = text.child(
                part_of(content, &content.held, i, true, hot)
                    .0
                    .absolute()
                    .left(px(left))
                    .right(px(right))
                    .top(px(top)),
            );
        }
        let rule = |d: Div| {
            d.absolute()
                .left(px(1.5))
                .right(px(1.5))
                .h(px(1.))
                .bg(c(Token::Rule))
        };
        let more = laid.placed.held.h < m.head + m.text + foot - 2. && !phone;
        let left_over = m.head + m.text + foot - r.h - shown.deep;
        let page = self.lines.as_ref();
        let id: ElementId = "lines-held".into();
        // the text keeps its width while the sheet grows round it
        let inner = div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(laid.placed.held.w))
            .h_full()
            .when_some(leg, |d, l| d.opacity(l.text))
            .child(head_view(content, &content.held, Kind::Held, phone, leg).0)
            .child(text);
        sheet_box(id, &r, true)
            .when(leg.is_some(), |d| d.overflow_hidden())
            .debug_selector(|| "lines-held".into())
            .when(!bare, |d| d.bg(theme::Theme::bg_body()))
            .when_some(page.and_then(|p| p.keys.first()), |d, keys| {
                d.holds(keys).key_context("Button")
            })
            .aria_label(format!("{}. Opens the note", content.held.title))
            .on_click(focus::keyboard_click(cx.listener(|w, _, window, cx| {
                w.lines_go(None, None, window, cx);
            })))
            .child(inner)
            .when_some(leg, |d, l| {
                let words = self.lines_card_words(0, l.size(), window);
                d.children(l.old_words(words, m.head)).children(l.title(
                    &content.held.title,
                    &m.words,
                    false,
                ))
            })
            .when(more && shown.deep > 2., |d| {
                d.child(rule(div()).top(px(m.head)))
            })
            .when(more && left_over > 2., |d| {
                d.child(rule(div()).bottom(px(foot - 3.)))
            })
            .child(
                foot_view(&content.held.foot)
                    .absolute()
                    .left(px(leg.map_or(left, |l| l.left(left))))
                    .right(px(right))
                    .bottom(px(14.)),
            )
            .when(!bare, |d| d.child(sheet_line(true)))
            .into_any_element()
    }

    /// A related note: a card, or a row of the list.
    #[allow(clippy::too_many_arguments, reason = "one frame's facts, passed once")]
    fn lines_note(
        &self,
        content: &Content,
        laid: &Laid,
        i: usize,
        r: Rect,
        hot: &Hot,
        leg: Option<Leg<'_>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let phone = laid.stage.phone;
        let sheet = &content.notes[i];
        let row = i >= content.cards;
        let kind = if row { Kind::Row } else { Kind::Card };
        let (left, right) = pads(kind, phone);
        let m = &laid.notes[i];
        let lit = sheet.lines.iter().any(|l| hot.lines.contains(l));
        let keys = self.lines.as_ref().and_then(|p| p.keys.get(i + 1));
        let bare = leg.is_some_and(|l| l.bare);
        let ringed = keys.is_some_and(|k| focus::visible() && k.is_focused(window));
        let id: ElementId = ("lines-note", i).into();
        let base = if row {
            // a card lies down in the list: its sheet and its line go
            let sheet = leg.filter(|l| l.card.own).map(|l| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(R))
                    .bg(theme::Theme::bg_body())
                    .opacity(1. - (l.u - 0.8) / 0.2)
                    .child(sheet_line(false).opacity(1. - l.u * l.u))
            });
            div()
                .id(id)
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .when(lit, |d| d.bg(c(Token::Paper3).opacity(0.5)))
                .children(sheet)
                .child(
                    div()
                        .absolute()
                        .left(px(left))
                        .right(px(right))
                        .top_0()
                        .h(px(1.))
                        .when_some(leg, |d, l| d.opacity(l.text))
                        .bg(c(Token::Rule)),
                )
        } else {
            sheet_box(id, &r, bare).when(!bare, |d| d.bg(theme::Theme::bg_body()))
        };
        let kinds: Vec<&str> = kinds_of(content, sheet).into_iter().map(word).collect();
        let pale = hot.on() && !lit && !(row && hot.list);
        let mut inner = div()
            .w(px(laid.columns.other))
            .h_full()
            .overflow_hidden()
            .when(pale, |d| d.opacity(0.42))
            .when_some(leg, |d, l| d.opacity(l.text))
            .child(head_view(content, sheet, kind, phone, leg).0);
        for p in 0..sheet.parts.len() {
            let el = part_of(content, sheet, p, false, hot).0;
            inner = inner.child(
                if row {
                    el.text_size(px(15.)).line_height(px(22.)).truncate()
                } else {
                    el
                }
                .absolute()
                .left(px(left))
                .right(px(right))
                .top(px(m.head + m.parts[p][0])),
            );
        }
        base.debug_selector(move || format!("lines-note-{i}"))
            .aria_label(format!(
                "{}. {}. Opens the note",
                sheet.title,
                kinds.join(", ")
            ))
            .when_some(keys, |d, keys| d.holds(keys).key_context("Button"))
            .on_click(focus::keyboard_click(cx.listener(
                move |w, _, window, cx| {
                    let line = w.lines_first(i);
                    w.lines_go(Some(i), line, window, cx);
                },
            )))
            .child(inner)
            .when_some(leg, |d, l| {
                let words = self.lines_card_words(i + 1, l.size(), window);
                d.overflow_hidden()
                    .opacity(l.seen())
                    .children(l.old_words(words, m.head))
                    .children(l.title(&sheet.title, &m.words, row))
            })
            .when(!row, |d| {
                d.child(
                    foot_view(&sheet.foot)
                        .when(pale, |d| d.opacity(0.42))
                        .when_some(leg.filter(|l| !l.card.own), |d, l| d.opacity(l.text))
                        .absolute()
                        .left(px(leg.map_or(left, |l| l.left(left))))
                        .right(px(right))
                        .bottom(px(14.)),
                )
                .when(!bare, |d| d.child(sheet_line(false)))
            })
            .when(ringed, |d| {
                d.child(if row {
                    focus::inset_ring(6.)
                } else {
                    focus::ring(R)
                })
            })
            .into_any_element()
    }
}

impl Page {
    /// The page as it stands, for the Graph it turns into.
    pub(super) fn stands(&self) -> Option<FromPage> {
        let (content, laid) = (self.content.as_ref()?, self.laid.as_ref()?);
        let by = (-f32::from(self.scroll.offset().y)).clamp(0., laid.over());
        let mut shown = laid.shown(content, by);
        let pinned = laid.stage.phone && by > PINS;
        laid.wires(content, &mut shown, &Hot::default(), pinned);
        let (o, size) = (self.pane.origin.map(f32::from), self.pane.size);
        let note = |sheet: &Sheet, r: &Rect, held: bool| PageNote {
            key: sheet.key.clone(),
            rect: [r.x + o.x, r.y + o.y, r.w, r.h],
            title: sheet.title.clone(),
            held,
        };
        let others = content.notes.iter().zip(&shown.notes);
        let notes = std::iter::once(note(&content.held, &shown.held, true))
            .chain(others.map(|(n, r)| note(n, r, false)))
            .collect();
        let mut lines = Vec::new();
        for (line, path) in shown.paths {
            let path: Vec<P> = path.iter().map(|p| [p[0] + o.x, p[1] + o.y]).collect();
            let (to, kind) = match (line.map(|l| &content.lines[l]), content.list_line()) {
                (Some(l), _) => (&content.notes[l.note..=l.note], l.kind),
                // the one line to the list is each of its notes'
                (None, Some((kind, _))) => (&content.notes[content.cards..], kind),
                (None, None) => continue,
            };
            lines.extend(to.iter().map(|n| PageLine {
                a: content.held.key.clone(),
                b: n.key.clone(),
                kind,
                path: path.clone(),
            }));
        }
        lines.sort_by_key(|l| std::cmp::Reverse(rank(l.kind)));
        Some(FromPage {
            pane: [o.x, o.y, size.width.into(), size.height.into()],
            notes,
            lines,
        })
    }

    /// What stands out: what is pointed at, or the note the keyboard is on.
    fn pointed(&self, content: &Content, window: &Window) -> Hot {
        match self.keyed(window) {
            Some(i) if !self.hot.on() => Hot {
                lines: content.notes[i].lines.clone(),
                list: false,
            },
            _ => self.hot.clone(),
        }
    }

    /// The related note the keyboard is on.
    fn keyed(&self, window: &Window) -> Option<usize> {
        let on = self.keys.iter().position(|k| k.is_focused(window))?;
        on.checked_sub(1).filter(|_| focus::visible())
    }
}
