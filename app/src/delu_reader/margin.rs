//! The right margin: one card per note, level with its paragraph, stacked so none overlap.

use delu_annot::State;
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::bridge::Action;
use super::kinds;
use super::layout::{Want, stack};
use super::state::{Card, MARGIN_W};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, color, icon};
use crate::editor::view::Editor;
use crate::ui::TipExt;
use crate::model::BlockId;
use crate::theme;

/// Space left of the cards for the leader line.
const GUTTER: f32 = 24.;
/// Vertical space kept between two cards.
const GAP: f32 = 12.;
/// Height assumed for a card not measured yet.
const GUESS: f32 = 110.;

/// The margin column. Observes the editor so cards follow scrolling and edits.
pub(crate) struct MarginView {
    ws: WeakEntity<Workspace>,
    editor: Entity<Editor>,
}

impl MarginView {
    pub(crate) fn new(ws: WeakEntity<Workspace>, editor: Entity<Editor>) -> Self {
        Self { ws, editor }
    }
}

fn ink(t: Token) -> Hsla {
    delu::color(t)
}

impl Render for MarginView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.ws.upgrade() else { return div().into_any_element() };
        let r = &ws.read(cx).reader;
        let (cards, selected, hover, replying) = (r.cards.clone(), r.selected.clone(), r.hover.clone(), r.replying.clone());
        let undo: Vec<String> = r.undo.iter().map(|(i, _)| i.clone()).collect();
        let (fewer, focus, field, heights, origin) = (r.fewer, r.focus.clone(), r.reply_field.clone(), r.heights.clone(), r.origin.clone());
        let ed = self.editor.read(cx);
        let oy = ed.content_origin.get().y;
        let bounds = {
            let cur = ed.block_bounds.borrow();
            if cur.is_empty() { ed.margin.last_bounds.borrow().clone() } else { cur.clone() }
        };
        // each card wants the top of its block
        let placed: Vec<(&Card, f32)> = cards.iter().filter_map(|c| {
            let b = bounds.get(&BlockId(c.block?))?;
            Some((c, f32::from(b.top() - oy)))
        }).collect();
        let placed_blocks: Vec<(u64, f32)> = placed.iter().filter_map(|(c, _)| { let id = c.block?; Some((id, f32::from(bounds.get(&BlockId(id))?.top()))) }).collect();
        let wants: Vec<Want> = placed.iter().map(|(c, top)| Want { top: *top, height: heights.borrow().get(&c.id).copied().unwrap_or(GUESS) }).collect();
        let tops = stack(&wants, GAP);
        let entity = cx.entity();
        let top_pad: f32 = if fewer.is_some() { 56. } else { 0. };
        let col = div()
            .id("reader-margin")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(theme::UI_FONT)
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let m = ev.keystroke.modifiers;
                if m.platform || m.control || m.alt { return }
                let Some(ws) = this.ws.upgrade() else { return };
                let id = ws.read(cx).reader.selected.clone();
                let Some(id) = id else { return };
                let key = ev.keystroke.key.as_str();
                ws.update(cx, |w, cx| match key {
                    "a" => w.reader_act(&id, Action::Accept, cx),
                    "d" => w.reader_act(&id, Action::Dismiss, cx),
                    "p" => w.reader_act(&id, Action::Pin, cx),
                    "r" => w.reader_begin_reply(&id, window, cx),
                    "escape" => w.reader_select(None, window, cx),
                    _ => (),
                });
                cx.stop_propagation();
            }));
        let prompt = fewer.map(|k| fewer_prompt(k, &self.ws, cx).into_any_element());
        let cards_el = placed.into_iter().zip(tops).map(|((c, _), top)| {
            let open = selected.as_deref() == Some(c.id.as_str()) || replying.as_deref() == Some(c.id.as_str());
            let lit = open || hover.as_deref() == Some(c.id.as_str());
            let dismissed = undo.contains(&c.id) && c.state == State::Dismissed;
            let measure = {
                let (heights, id, entity) = (heights.clone(), c.id.clone(), entity.clone());
                canvas(move |b, window, _| {
                    let h = f32::from(b.size.height);
                    if heights.borrow().get(&id).is_none_or(|old| (old - h).abs() > 0.5) {
                        heights.borrow_mut().insert(id.clone(), h);
                        let entity = entity.clone();
                        window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                    }
                }, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
            };
            let body = if dismissed { dismissed_strip(c, cx).into_any_element() } else { card(c, open, lit, replying.as_deref() == Some(c.id.as_str()), field.clone(), cx).into_any_element() };
            div().absolute().top(px(top + top_pad.min(0.))).left(px(0.)).w_full().child(
                div().relative().ml(px(GUTTER)).child(body).child(measure)
                    .when(open && !dismissed, |d| d.child(leader(c)))
            )
        }).collect::<Vec<_>>();
        // Once this frame's layout is known, a card whose block moved asks for another frame.
        let used: Vec<(u64, f32)> = placed_blocks;
        let watch = {
            let (editor, entity) = (self.editor.clone(), entity.clone());
            canvas(move |_, window, cx| {
                let ed = editor.read(cx);
                let cur = ed.block_bounds.borrow();
                if cur.is_empty() { return }
                *ed.margin.last_bounds.borrow_mut() = cur.clone();
                let moved = used.iter().any(|(id, top)| cur.get(&BlockId(*id)).is_none_or(|b| (f32::from(b.top()) - top).abs() > 0.5));
                if moved {
                    let entity = entity.clone();
                    window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                }
            }, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
        };
        let _ = (window, origin);
        col.child(watch).children(prompt).children(cards_el).into_any_element()
    }
}

/// The 2 px leader from the text to the open note.
fn leader(c: &Card) -> Div {
    let hue = kinds::style(c.kind).hue();
    div().absolute().top(px(18.)).left(px(-GUTTER)).w(px(GUTTER)).h(px(2.)).bg(hue.line)
}

fn glyph(c: &Card) -> Div {
    let hue = kinds::style(c.kind).hue();
    div().flex_none().size(px(20.)).rounded(px(6.)).bg(hue.tint).flex().items_center().justify_center().child(icon(kinds::style(c.kind).glyph, 14., hue.line))
}

fn label_row(c: &Card) -> Div {
    let hue = kinds::style(c.kind).hue();
    div().flex().items_center().gap(px(8.))
        .child(glyph(c))
        .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(hue.ink).child(c.label))
        .when_some(c.fallacy.clone(), |d, f| d.child(div().text_size(px(13.)).line_height(px(20.)).text_color(ink(Token::Ink3)).child(f)))
        .child(div().flex_1())
        .when(c.state == State::Accepted, |d| d.child(icon("check", 14., hue.ink)))
        .when(c.state == State::Pinned, |d| d.child(icon("pin-filled", 14., ink(Token::Ink3))))
}

fn card(c: &Card, open: bool, lit: bool, replying: bool, field: Entity<crate::input::TextField>, cx: &mut Context<MarginView>) -> impl IntoElement {
    let hue = kinds::style(c.kind).hue();
    let id = c.id.clone();
    let id_hover = c.id.clone();
    let text = |s: String, t: Token| div().text_size(px(13.5)).line_height(px(20.)).text_color(ink(t)).child(s);
    let base = div()
        .id(SharedString::from(format!("note-{}", c.id)))
        .w(px(MARGIN_W - GUTTER - 8.))
        .flex().flex_col().gap(px(6.))
        .cursor_default()
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            let id = id_hover.clone();
            let _ = this.ws.update(cx, |w, cx| w.reader_hover_card(over.then_some(id), cx));
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            let id = id.clone();
            let _ = this.ws.update(cx, |w, cx| {
                let next = if w.reader.selected.as_deref() == Some(id.as_str()) { None } else { Some(id) };
                w.reader_select(next, window, cx)
            });
        }))
        .child(label_row(c));
    if !open {
        // closed: plain text in the margin, no box
        let shown = if c.body.is_empty() { c.title.clone() } else { c.body.clone() };
        return base.pl(px(0.)).py(px(4.)).opacity(if lit { 1. } else { 0.92 })
            .child(div().pl(px(28.)).child(text(shown, Token::Ink2)));
    }
    let mut col = div().pl(px(28.)).flex().flex_col().gap(px(6.));
    if !c.title.is_empty() { col = col.child(div().text_size(px(13.5)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(ink(Token::Ink)).child(c.title.clone())); }
    if !c.body.is_empty() { col = col.child(text(c.body.clone(), Token::Ink2)); }
    for (title, quote) in &c.sources {
        col = col.child(div().rounded(px(6.)).bg(ink(Token::Well)).p(px(8.)).flex().flex_col().gap(px(2.))
            .child(div().text_size(px(13.)).line_height(px(18.)).text_color(ink(Token::Ink2)).child(format!("\u{201c}{quote}\u{201d}")))
            .child(div().font_family(theme::MONO_FONT).text_size(px(11.)).text_color(ink(Token::Ink3)).child(title.clone())));
    }
    if let Some(q) = &c.question { col = col.child(div().text_size(px(13.5)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(ink(Token::Ink)).child(q.clone())); }
    for line in &c.thread {
        col = col.child(if line.mine {
            div().font_family(theme::PROSE_FONT).italic().text_size(px(14.)).line_height(px(21.)).text_color(ink(Token::Ink)).child(line.body.clone())
        } else {
            div().text_size(px(13.5)).line_height(px(20.)).text_color(ink(Token::Ink2)).child(line.body.clone())
        });
    }
    col = col.child(div().font_family(theme::MONO_FONT).text_size(px(11.)).text_color(ink(Token::Ink3)).child(format!("{} \u{b7} not a verdict", c.model)));
    if replying {
        col = col.child(div().w_full().rounded(px(6.)).border_1().border_color(color::input()).bg(color::field()).px(px(8.)).py(px(4.)).font_family(theme::PROSE_FONT).text_size(px(14.)).child(field));
    }
    let (a, d, p, rpl) = (c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone());
    let act = |action: Action, id: String| cx.listener(move |this, _, _, cx| { let id = id.clone(); let _ = this.ws.update(cx, |w, cx| w.reader_act(&id, action, cx)); });
    col = col.child(div().flex().flex_wrap().items_center().gap(px(6.)).pt(px(4.))
        .child(Button::primary("note-accept").sized(ButtonSize::Sm).label("Fair point").tip("Fair point", Some("A")).on_click(act(Action::Accept, a)))
        .child(Button::outline("note-dismiss").sized(ButtonSize::Sm).label("Dismiss").tip("Dismiss", Some("D")).on_click(act(Action::Dismiss, d)))
        .child(Button::outline("note-argue").sized(ButtonSize::Sm).label("Argue back").tip("Argue back", Some("R")).on_click(cx.listener(move |this, _, window, cx| {
            let id = rpl.clone();
            let _ = this.ws.update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
        })))
        .child(Button::ghost("note-pin").sized(ButtonSize::Sm).icon(if c.state == State::Pinned { "pin-filled" } else { "pin" }).tip("Pin", Some("P")).on_click(act(Action::Pin, p))));
    let _ = hue;
    base.p(px(14.)).ml(px(-14.)).w(px(MARGIN_W - GUTTER + 6.)).rounded(px(10.)).bg(ink(Token::Raised)).border_1().border_color(ink(Token::Rule2))
        .shadow(crate::design::shadow::frame()).child(col)
}

fn dismissed_strip(c: &Card, cx: &mut Context<MarginView>) -> impl IntoElement {
    let id = c.id.clone();
    div().w(px(MARGIN_W - GUTTER - 8.)).opacity(0.55).flex().items_center().gap(px(8.)).py(px(4.))
        .child(div().text_size(px(13.)).text_color(ink(Token::Ink3)).child("Dismissed"))
        .child(Button::link("note-undo").sized(ButtonSize::Xs).label("Undo").on_click(cx.listener(move |this, _, _, cx| {
            let id = id.clone();
            let _ = this.ws.update(cx, |w, cx| w.reader_undo(&id, cx));
        })))
}

fn fewer_prompt(kind: delu_annot::Kind, _ws: &WeakEntity<Workspace>, cx: &mut Context<MarginView>) -> impl IntoElement {
    let label = kinds::style(kind).label;
    div().absolute().top(px(0.)).left(px(GUTTER)).w(px(MARGIN_W - GUTTER - 8.)).p(px(10.)).rounded(px(10.)).bg(ink(Token::Well)).flex().flex_col().gap(px(6.))
        .child(div().text_size(px(13.)).line_height(px(18.)).text_color(ink(Token::Ink2)).child(format!("You dismissed two {} notes. Fewer like this?", label.to_lowercase())))
        .child(div().flex().gap(px(6.))
            .child(Button::outline("fewer-yes").sized(ButtonSize::Sm).label("Fewer").on_click(cx.listener(|this, _, _, cx| { let _ = this.ws.update(cx, |w, cx| w.reader_fewer(true, cx)); })))
            .child(Button::ghost("fewer-no").sized(ButtonSize::Sm).label("Keep as is").on_click(cx.listener(|this, _, _, cx| { let _ = this.ws.update(cx, |w, cx| w.reader_fewer(false, cx)); }))))
}
