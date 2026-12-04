//! The touch layer: everything phase one draws over the editor by itself. The selection bar and
//! its two handles, the long press and handle drags that feed them, the note being written, and
//! the keyboard toolbar. One view per editor, created by [`Workspace::mobile_layer`], so the
//! shell only has to place it (a single hook in the root render).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AppContext, Focusable, AnyElement, App, Bounds, Context, Entity, EntityId, InteractiveElement, IntoElement, LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Render, StatefulInteractiveElement, Styled, Subscription, TouchDragEvent, TouchPhase, WeakEntity, Window, canvas, div, point, px,
};

use super::selection::{self, BarItem, BarSlot};
use super::sheet::BottomSheet;
use super::toolbar::{self, ToolKey, ToolbarMode};
use super::{Env, InputMode};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::editor::keymap as k;
use crate::editor::touch::TouchGeometry;
use crate::editor::view::Editor;
use crate::input::{TextField, TextFieldEvent};
use crate::model::BlockId;

/// Which selection handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

/// The layer's state.
pub(crate) struct TouchLayer {
    ws: WeakEntity<Workspace>,
    ed: Entity<Editor>,
    field: Entity<TextField>,
    /// The phone bar's "more" page is open.
    more: bool,
    drag: Option<Edge>,
    /// The ranges a note is being written on.
    compose: Option<Vec<(BlockId, Range<usize>)>>,
    /// "Hide keyboard" was pressed: the toolbar stays away until the next tap in the text.
    dismissed: bool,
    /// The selection's ends as of the last paint: the editor's layout exists only after it paints.
    geo: Rc<Cell<Option<TouchGeometry>>>,
    _subs: Vec<Subscription>,
}

/// What the shell keeps: the layer of the open editor.
#[derive(Default)]
pub(crate) struct MobileUi {
    layer: Option<(EntityId, Entity<TouchLayer>)>,
}

impl TouchLayer {
    fn new(ws: WeakEntity<Workspace>, ed: Entity<Editor>, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new("Your note", cx));
        let subs = vec![
            cx.observe(&ed, |_, _, cx| cx.notify()),
            cx.subscribe(&field, |t, _, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Submit => t.finish_note(true, cx),
                TextFieldEvent::Cancel => t.finish_note(false, cx),
                _ => {}
            }),
        ];
        Self { ws, ed, field, more: false, drag: None, compose: None, dismissed: false, geo: Rc::default(), _subs: subs }
    }

    /// Highlight the selection (`note` false) or highlight it and open a note to write.
    pub(crate) fn highlight(&mut self, note: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ranges = self.ed.read(cx).touch_block_ranges();
        if ranges.is_empty() {
            return;
        }
        if note {
            self.compose = Some(ranges);
            self.field.update(cx, |f, cx| f.set_text("", cx));
            let h = self.field.read(cx).focus_handle(cx);
            window.focus(&h, cx);
            window.request_virtual_keyboard();
        } else {
            self.add(&ranges, "", cx);
            self.ed.update(cx, |e, cx| e.touch_collapse(cx));
        }
        self.more = false;
        cx.notify();
    }

    fn add(&mut self, ranges: &[(BlockId, Range<usize>)], body: &str, cx: &mut Context<Self>) {
        let r = ranges.to_vec();
        let b = body.to_owned();
        // deferred: the workspace may be updating while this runs from its own action handler
        let ws = self.ws.clone();
        cx.defer(move |cx| {
            let _ = ws.update(cx, |w, cx| w.reader_add_user(&r, &b, cx));
        });
    }

    /// Done (`save`) or Esc on the note being written. An empty note is discarded and the
    /// highlight stays.
    fn finish_note(&mut self, save: bool, cx: &mut Context<Self>) {
        let Some(ranges) = self.compose.take() else { return };
        let body = if save { self.field.read(cx).text.to_string() } else { String::new() };
        self.add(&ranges, &body, cx);
        self.ed.update(cx, |e, cx| e.touch_collapse(cx));
        cx.notify();
        let ed = self.ed.clone();
        cx.defer(move |cx| {
            let f = ed.read(cx).focus.clone();
            if let Some(h) = cx.windows().first().copied() {
                let _ = h.update(cx, |_, window, cx| window.focus(&f, cx));
            }
        });
    }

    fn press(&mut self, key: ToolKey, window: &mut Window, cx: &mut Context<Self>) {
        let ed = self.ed.clone();
        match key {
            ToolKey::AddBlock => ed.update(cx, |e, cx| e.touch_insert("/", window, cx)),
            ToolKey::WikiLink => ed.update(cx, |e, cx| e.touch_insert("[[", window, cx)),
            ToolKey::TurnInto => ed.update(cx, |e, cx| e.touch_turn_into(window, cx)),
            ToolKey::Bold => window.dispatch_action(Box::new(k::Bold), cx),
            ToolKey::Italic => window.dispatch_action(Box::new(k::Italic), cx),
            ToolKey::Todo => window.dispatch_action(Box::new(k::TurnTodo), cx),
            ToolKey::Nest => window.dispatch_action(Box::new(k::Tab), cx),
            ToolKey::Unnest => window.dispatch_action(Box::new(k::ShiftTab), cx),
            ToolKey::MoveUp => window.dispatch_action(Box::new(k::MoveBlockUp), cx),
            ToolKey::MoveDown => window.dispatch_action(Box::new(k::MoveBlockDown), cx),
            ToolKey::Undo => window.dispatch_action(Box::new(k::Undo), cx),
            ToolKey::Redo => window.dispatch_action(Box::new(k::Redo), cx),
            ToolKey::Highlight => self.highlight(false, window, cx),
            ToolKey::CheckMe => {
                let ws = self.ws.clone();
                cx.defer(move |cx| {
                    let _ = ws.update(cx, |w, cx| w.reader_check_me(cx));
                });
            }
            ToolKey::Done => {
                if self.compose.is_some() {
                    self.finish_note(true, cx);
                } else {
                    self.hide_keyboard(window, cx);
                }
            }
            ToolKey::HideKeyboard => self.hide_keyboard(window, cx),
        }
        cx.notify();
    }

    fn hide_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.dismiss_virtual_keyboard();
        self.dismissed = true;
        cx.notify();
    }

    fn bar_press(&mut self, item: BarItem, window: &mut Window, cx: &mut Context<Self>) {
        match item {
            BarItem::Highlight => self.highlight(false, window, cx),
            BarItem::Note => self.highlight(true, window, cx),
            BarItem::Copy => window.dispatch_action(Box::new(k::Copy), cx),
            BarItem::Cut => window.dispatch_action(Box::new(k::Cut), cx),
            BarItem::Paste => window.dispatch_action(Box::new(k::Paste), cx),
            BarItem::Bold => window.dispatch_action(Box::new(k::Bold), cx),
            BarItem::Italic => window.dispatch_action(Box::new(k::Italic), cx),
            BarItem::Link => window.dispatch_action(Box::new(k::Link), cx),
            BarItem::More => self.more = true,
            BarItem::Back => self.more = false,
        }
        if !matches!(item, BarItem::More | BarItem::Back | BarItem::Highlight | BarItem::Note) {
            self.more = false;
        }
        cx.notify();
    }

    /// Long press at `p`: selects the word and claims the gesture.
    fn long_press(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ok = self.ed.update(cx, |e, cx| e.touch_select_word_at(p, window, cx));
        if ok {
            self.more = false;
            self.dismissed = false;
            cx.notify();
        }
        ok
    }

    fn drag_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(edge) = self.drag else { return };
        // the finger is on the knob: aim at the text line the knob hangs from
        let aim = match edge {
            Edge::Start => point(p.x, p.y + px(selection::KNOB + 10.)),
            Edge::End => point(p.x, p.y - px(selection::KNOB + 10.)),
        };
        self.ed.update(cx, |e, cx| e.touch_drag_edge(edge == Edge::Start, aim, cx));
        cx.notify();
    }
}

pub(crate) fn bar_item(item: BarItem, press: &Rc<dyn Fn(BarItem, &mut Window, &mut App)>, n: usize) -> AnyElement {
    let p = press.clone();
    let mut d = div().id(("selbar", n)).flex_none().h(px(selection::BAR_H)).flex().items_center().justify_center().gap(px(7.)).cursor_pointer()
        .text_color(delu::color(Token::Ink)).on_click(move |_, w, cx| p(item, w, cx));
    let ico = |name: &str| crate::design::icon(name, 18., delu::color(Token::Ink));
    d = match item {
        BarItem::Highlight => d.px(px(11.)).child(div().size(px(24.)).rounded(px(7.)).bg(delu::color(Token::Hl)).flex().items_center().justify_center().child(crate::design::icon("marker", 16., delu::color(Token::HlInk)))).child("Highlight"),
        BarItem::Note => d.px(px(11.)).child(ico("note-bubble")).child("Note"),
        BarItem::Copy => d.px(px(11.)).child("Copy"),
        BarItem::Cut => d.px(px(11.)).child("Cut"),
        BarItem::Paste => d.px(px(11.)).child("Paste"),
        BarItem::Bold => d.w(px(44.)).font_weight(gpui::FontWeight::BOLD).text_size(px(17.)).child("B"),
        BarItem::Italic => d.w(px(44.)).font_family(crate::theme::PROSE_FONT).italic().text_size(px(19.)).child("I"),
        BarItem::Link => d.w(px(44.)).font_family(crate::theme::MONO_FONT).text_size(px(14.)).child("[["),
        BarItem::More => d.w(px(44.)).child(ico("ellipsis")),
        BarItem::Back => d.w(px(44.)).child(ico("chevron-left")),
    };
    d.into_any_element()
}

/// The selection bar's surface around its items, at (`x`, `y`).
pub(crate) fn bar(items: Vec<AnyElement>, x: f32, y: f32) -> impl IntoElement {
    div().id("selection-bar").occlude().absolute().left(px(x)).top(px(y)).h(px(selection::BAR_H)).px(px(4.)).flex().items_center()
        .bg(delu::color(Token::Raised)).border_1().border_color(delu::color(Token::Rule2)).rounded(px(14.)).shadow(crate::design::shadow::popover())
        .font_family(crate::theme::UI_FONT).text_size(px(14.5)).font_weight(gpui::FontWeight::SEMIBOLD).whitespace_nowrap().children(items)
}

/// A bar's items for a demo or still (no live press handler).
pub(crate) fn bar_items(slots: &[BarSlot], press: Rc<dyn Fn(BarItem, &mut Window, &mut App)>) -> Vec<AnyElement> {
    slots.iter().enumerate().map(|(n, s)| match s {
        BarSlot::Item(i) => bar_item(*i, &press, n),
        BarSlot::Sep => div().flex_none().w(px(1.)).h(px(22.)).mx(px(2.)).bg(delu::color(Token::Rule2)).into_any_element(),
    }).collect()
}

impl Render for TouchLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let env: Env = super::env(cx);
        let touch = env.input.mode() == InputMode::Touch;
        let this = cx.entity();
        let vis: Bounds<Pixels> = window.fully_visible_bounds();
        let (vw, vh) = env.size;
        let mut root = div().absolute().inset_0().font_family(crate::theme::UI_FONT);

        // Listeners: long press, handle drags (finger and mouse). They claim only what is theirs.
        let selecting = touch && !self.ed.read(cx).core.sel.is_collapsed();
        let geo = if selecting { self.geo.get() } else { None };
        let knobs = geo.map(|g| {
            let f = |p: Point<Pixels>| (f32::from(p.x), f32::from(p.y));
            selection::knob_centres((f(g.start.0), f32::from(g.start.1)), (f(g.end.0), f32::from(g.end.1)))
        });
        let (t, geo_cell, ed) = (this.clone(), self.geo.clone(), self.ed.clone());
        root = root.child(canvas(|_, _, _| (), move |_, _, window, cx| {
            // after the editor has painted, its layout is there to measure
            let now = if touch { ed.read(cx).touch_geometry() } else { None };
            if now != geo_cell.get() {
                geo_cell.set(now);
                window.refresh();
            }
            let hit = move |p: Point<Pixels>| -> Option<Edge> {
                let k = knobs?;
                let q = (f32::from(p.x), f32::from(p.y));
                if selection::handle_hit(q, k.0) { Some(Edge::Start) } else if selection::handle_hit(q, k.1) { Some(Edge::End) } else { None }
            };
            let tt = t.clone();
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if !phase.bubble() { return }
                match e.phase {
                    TouchPhase::Started => {
                        if tt.update(cx, |l, cx| l.long_press(e.start_position, window, cx)) {
                            window.capture_long_press(&tt);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }
                    TouchPhase::Moved if window.has_long_press_capture(&tt) => {
                        let (p, ed) = (e.position, tt.read(cx).ed.clone());
                        ed.update(cx, |ed, cx| ed.touch_extend_to(p, cx));
                    }
                    _ => {}
                }
            });
            let tt = t.clone();
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() { return }
                match e.phase {
                    TouchPhase::Started => {
                        if let Some(edge) = hit(e.start_position) {
                            tt.update(cx, |l, _| l.drag = Some(edge));
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }
                    TouchPhase::Moved => { tt.update(cx, |l, cx| l.drag_to(e.position, cx)); cx.stop_propagation(); }
                    _ => { tt.update(cx, |l, _| l.drag = None); }
                }
            });
            // the same drag with a mouse
            let tt = t.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if !phase.bubble() || e.button != MouseButton::Left { return }
                if let Some(edge) = hit(e.position) {
                    tt.update(cx, |l, _| l.drag = Some(edge));
                    cx.stop_propagation();
                } else {
                    tt.update(cx, |l, cx| { l.more = false; l.dismissed = false; cx.notify(); });
                }
            });
            let tt = t.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if !phase.bubble() { return }
                if tt.read(cx).drag.is_some() && e.dragging() {
                    tt.update(cx, |l, cx| l.drag_to(e.position, cx));
                    cx.stop_propagation();
                }
            });
            let tt = t.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase.bubble() { tt.update(cx, |l, _| l.drag = None); }
            });
        }).absolute().inset_0());

        // The selection: two handles and the bar.
        if let (Some(g), Some(k)) = (geo, knobs) {
            let (sx, sy) = (f32::from(g.start.0.x), f32::from(g.start.0.y));
            let (ex, ey) = (f32::from(g.end.0.x), f32::from(g.end.0.y));
            let (slh, elh) = (f32::from(g.start.1), f32::from(g.end.1));
            let caret = delu::color(Token::Caret);
            let handle = |c: (f32, f32), stem_x: f32, stem_top: f32, stem_h: f32, id: &'static str| {
                [
                    div().absolute().left(px(stem_x - 1.)).top(px(stem_top)).w(px(selection::STEM)).h(px(stem_h)).bg(caret).into_any_element(),
                    div().id(id).absolute().left(px(c.0 - selection::HANDLE_HIT / 2.)).top(px(c.1 - selection::HANDLE_HIT / 2.)).size(px(selection::HANDLE_HIT)).flex().items_center().justify_center()
                        .child(div().size(px(selection::KNOB)).rounded_full().bg(caret)).into_any_element(),
                ]
            };
            root = root.children(handle(k.0, sx, sy, slh, "hs")).children(handle(k.1, ex, ey, elh, "he"));
            let compact = env.size_class() == super::SizeClass::Compact;
            let slots = selection::bar_slots(compact, self.more);
            let w = selection::bar_width(&slots);
            let mid = if (sy - ey).abs() < 1. { (sx + ex) / 2. } else { vw / 2. };
            let place = selection::place_bar(sy, ey + elh + selection::KNOB + 2., mid, w, vw, vis.origin.y.into(), f32::from(vis.bottom()));
            let t = this.clone();
            let press: Rc<dyn Fn(BarItem, &mut Window, &mut App)> = Rc::new(move |i, window, cx| { t.update(cx, |l, cx| l.bar_press(i, window, cx)); });
            let items = slots.iter().enumerate().map(|(n, s)| match s {
                BarSlot::Item(i) => bar_item(*i, &press, n),
                BarSlot::Sep => div().flex_none().w(px(1.)).h(px(22.)).mx(px(2.)).bg(delu::color(Token::Rule2)).into_any_element(),
            });
            root = root.child(bar(items.collect(), place.x, place.y));
        }

        // The keyboard toolbar, on the bottom of what is visible, and the note being written above it.
        let composing = self.compose.is_some();
        let editing = self.ed.read(cx).touch_caret_in_text() && self.ed.read(cx).focus.is_focused(window);
        let show_tb = !self.dismissed && (composing || env.input.keyboard_toolbar(editing));
        let bottom_y = f32::from(vis.bottom());
        if show_tb {
            let t = this.clone();
            let mode = if composing { ToolbarMode::Reduced } else { ToolbarMode::Full };
            let press: Rc<dyn Fn(ToolKey, &mut Window, &mut App)> = Rc::new(move |k, window, cx| { t.update(cx, |l, cx| l.press(k, window, cx)); });
            root = root.child(div().absolute().left_0().w_full().top(px(toolbar::top_for(bottom_y))).child(toolbar::toolbar(mode, &[], press)));
        }
        if composing {
            let sheet_bottom = vh - bottom_y + if show_tb { toolbar::HEIGHT } else { 0. };
            let t = this.clone();
            root = root.child(
                div().absolute().left_0().w_full().bottom(px(sheet_bottom)).child(
                    BottomSheet::new().child(
                        div().w_full().flex().flex_col().gap(px(10.)).pb(px(10.))
                            .child(
                                div().flex().items_center().gap(px(10.)).child(div().size(px(40.)).rounded(px(10.)).bg(delu::color(Token::Hl)))
                                    .child(div().font_weight(gpui::FontWeight::BOLD).child("You"))
                                    .child(div().text_color(delu::color(Token::Ink3)).font_weight(gpui::FontWeight::MEDIUM).child("on your highlight"))
                                    .child(
                                        div().id("note-done").ml_auto().h(px(44.)).px(px(18.)).rounded(px(12.)).bg(delu::color(Token::Ink)).text_color(delu::color(Token::Paper)).flex().items_center()
                                            .font_weight(gpui::FontWeight::SEMIBOLD).cursor_pointer().on_click(move |_, _, cx| { t.update(cx, |l, cx| l.finish_note(true, cx)); }).child("Done"),
                                    ),
                            )
                            .child(self.field.clone()),
                    ),
                ),
            );
        }
        root
    }
}

impl Workspace {
    /// The touch layer for the open editor (hook: the root render places it).
    pub(crate) fn mobile_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ed = self.editor.clone()?;
        let id = ed.entity_id();
        if self.mobile.layer.as_ref().is_none_or(|(i, _)| *i != id) {
            let ws = cx.entity().downgrade();
            let layer = cx.new(|cx| TouchLayer::new(ws, ed, cx));
            self.mobile.layer = Some((id, layer));
        }
        self.mobile.layer.as_ref().map(|(_, l)| l.clone().into_any_element())
    }

    /// Cmd/Ctrl+Shift+Y (`note` false) and Cmd/Ctrl+Shift+K (`note` true).
    pub(crate) fn mobile_highlight(&mut self, note: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, l)) = self.mobile.layer.clone() {
            l.update(cx, |l, cx| l.highlight(note, window, cx));
        }
    }

    /// A long press at `p` (debug API and tests).
    pub(crate) fn mobile_long_press(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.mobile.layer.clone().is_some_and(|(_, l)| l.update(cx, |l, cx| l.long_press(p, window, cx)))
    }
}
