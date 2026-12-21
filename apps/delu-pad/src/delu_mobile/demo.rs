//! The mobile components on one scrolling page: live readout of the environment, the selection
//! bar, both keyboard toolbars, a draggable bottom sheet, the glyph gutter, a swipeable card with
//! its 8 s undo, and the phone bottom bar. The web build opens it with `?demo=mobile`; the
//! component gallery (src/gallery) shows the stills.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use delu_annot::Kind;
use gpui::{
    AnyElement, App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::bottom_bar::{BottomBarActions, phone_bottom_bar};
use super::gutter::{GlyphKind, GutterItem, glyph_gutter};
use super::layer::{bar, bar_items};
use super::selection::{bar_slots, fit};
use super::sheet::{
    BottomSheet, Detent, DragPhase, Release, drag_strip, grab_handle, height, release,
};
use super::swipe::{SwipeAction, SwipeTracker, UNDO_SECS, swipe_card, undo_strip};
use super::toolbar::{ToolbarMode, toolbar};
use crate::delu_theme::{self as delu, Token};

fn section(title: &str, note: &str, body: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .pb(px(22.))
        .child(
            div()
                .font_weight(gpui::FontWeight::BOLD)
                .text_size(px(15.))
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(delu::color(Token::Ink3))
                .child(note.to_owned()),
        )
        .child(body)
        .into_any_element()
}

fn noop<T: 'static>() -> Rc<dyn Fn(T, &mut Window, &mut App)> {
    Rc::new(|_, _, _| {})
}

fn framed(h: f32, body: impl IntoElement) -> impl IntoElement {
    div()
        .relative()
        .w_full()
        .h(px(h))
        .overflow_hidden()
        .rounded(px(14.))
        .border_1()
        .border_color(delu::color(Token::Rule))
        .bg(delu::color(Token::Paper))
        .child(body)
}

/// The selection bar sections (closed, then Aa's format group).
fn selection_stills() -> AnyElement {
    let one = |format_open: bool, w: f32| {
        let slots = bar_slots(format_open, false, false, false);
        let (bw, tight) = fit(&slots, w);
        framed(
            64.,
            bar(
                bar_items(&slots, noop(), tight),
                ((w - bw) / 2.).max(8.),
                8.,
            ),
        )
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(one(false, 358.))
        .child(one(true, 358.))
        .into_any_element()
}

fn toolbar_stills() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(toolbar(
            ToolbarMode::Full,
            &[super::toolbar::ToolKey::Redo],
            super::toolbar::CheckKey::default(),
            noop(),
            crate::design::scroll::handle("kb-toolbar-demo-full"),
        ))
        .child(toolbar(
            ToolbarMode::Reduced,
            &[super::toolbar::ToolKey::Redo],
            super::toolbar::CheckKey::default(),
            noop(),
            crate::design::scroll::handle("kb-toolbar-demo-reduced"),
        ))
        .into_any_element()
}

fn gutter_stills(compact: bool) -> AnyElement {
    let items = vec![
        GutterItem {
            id: "a".into(),
            y: 8.,
            kind: GlyphKind::Reader(Kind::Counterpoint),
            selected: false,
        },
        GutterItem {
            id: "b".into(),
            y: 20.,
            kind: GlyphKind::Own,
            selected: false,
        },
        GutterItem {
            id: "c".into(),
            y: 130.,
            kind: GlyphKind::Reader(Kind::Assumption),
            selected: false,
        },
        GutterItem {
            id: "d".into(),
            y: 230.,
            kind: GlyphKind::Reader(Kind::Fallacy),
            selected: true,
        },
        GutterItem {
            id: "e".into(),
            y: 300.,
            kind: GlyphKind::Reader(Kind::Contradiction),
            selected: false,
        },
    ];
    let w = super::gutter::width_for(compact);
    div().flex().w_full().h(px(340.)).rounded(px(14.)).border_1().border_color(delu::color(Token::Rule)).bg(delu::color(Token::Paper)).p(px(0.))
        .child(div().flex_1().p(px(16.)).font_family(crate::theme::PROSE_FONT).text_size(px(17.5)).line_height(px(27.)).child("Almost every new building in an American city arrives with a legal quota of parking spaces attached. The numbers look like engineering. They are closer to folklore, copied from one city's code into the next for seventy years."))
        .child(glyph_gutter(&items, w, None, Rc::new(|_: &str, _: &mut Window, _: &mut App| {}))).into_any_element()
}

fn bottom_bar_stills() -> AnyElement {
    let n = || BottomBarActions {
        search: Rc::new(|_, _| {}),
        notes: Rc::new(|_, _| {}),
        new_note: Rc::new(|_, _, _| {}),
        new_note_tip: "New note".to_string(),
        check: Rc::new(|_, _| {}),
        speak: Rc::new(|_, _, _| {}),
        speak_up: Rc::new(|_, _| {}),
        listening: false,
        troubled: false,
        review: false,
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(phone_bottom_bar(
            4,
            None,
            "",
            0,
            None,
            34.,
            390.,
            0.,
            false,
            super::TouchTarget::default(),
            n(),
        ))
        .child(phone_bottom_bar(
            4,
            Some(6),
            "reading",
            0,
            None,
            34.,
            390.,
            0.,
            false,
            super::TouchTarget::default(),
            n(),
        ))
        .into_any_element()
}

/// The stills for the component gallery: every component once, no state.
pub(crate) fn stills() -> Vec<(&'static str, AnyElement)> {
    vec![
        ("Selection bar", selection_stills()),
        ("Keyboard toolbar, full and reduced", toolbar_stills()),
        ("Glyph gutter, phone", gutter_stills(true)),
        ("Phone bottom bar", bottom_bar_stills()),
    ]
}

/// The interactive page.
pub(crate) struct MobileDemo {
    detent: Detent,
    drag: f32,
    /// After a drag that ends on a detent: how far the top edge still is from it, and since when.
    released: Option<(f32, web_time::Instant)>,
    start: Rc<Cell<Option<f32>>>,
    sheet_open: bool,
    swipe: Rc<RefCell<SwipeTracker>>,
    /// `Some(deadline id)` while the card is dismissed and can be undone.
    dismissed: Option<u32>,
    fair: bool,
    epoch: u32,
}

impl MobileDemo {
    fn new() -> Self {
        Self {
            detent: Detent::Content,
            drag: 0.,
            released: None,
            start: Rc::default(),
            sheet_open: true,
            swipe: Rc::default(),
            dismissed: None,
            fair: false,
            epoch: 0,
        }
    }
}

/// Opens the demo window (web: `?demo=mobile`).
pub(crate) fn open(cx: &mut App) {
    cx.open_window(gpui::WindowOptions::default(), |_, cx| {
        cx.new(|_| MobileDemo::new())
    })
    .detach();
}

impl Render for MobileDemo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let env = super::sync(window, cx);
        let me = cx.entity();
        let vh = env.size.1;
        let content_h = 330.;
        let sheet_h = height(self.detent, vh, content_h, env.safe.top + 8.);

        let readout = format!(
            "layout {:?} | touch {} | input {:?} | hw keyboard {} | hints {} | {:.0} x {:.0} | safe t{:.0} b{:.0} | keyboard {:.0}",
            env.layout,
            super::touch_targets(),
            env.input.mode(),
            env.input.hardware_keyboard(),
            env.input.shortcut_hints(),
            env.size.0,
            env.size.1,
            env.safe.top,
            env.safe.bottom,
            env.keyboard
        );

        // swipe card
        let card_w = (env.size.0 - 36.).max(100.);
        let m = me.clone();
        let card = swipe_card(
            "demo-card",
            self.swipe.clone(),
            card_w,
            div().w_full().p(px(16.)).rounded(px(14.)).border_1().border_color(delu::color(Token::Rule2)).bg(delu::color(Token::Raised)).flex().flex_col().gap(px(6.))
                .child(div().font_weight(gpui::FontWeight::BOLD).text_color(delu::color(Token::Ink)).child("Unstated assumption"))
                .child(div().text_size(px(15.5)).child("This holds only if the developer carries the whole cost of building too little. Swipe right for Fair point, left to dismiss.")),
            move |a, _, cx| {
                m.update(cx, |d, cx| {
                    d.epoch += 1;
                    match a {
                        SwipeAction::FairPoint => d.fair = true,
                        SwipeAction::Dismiss => {
                            d.dismissed = Some(d.epoch);
                            let e = d.epoch;
                            // one scheduled callback, not a countdown that repaints
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_secs(UNDO_SECS)).await;
                                let _ = this.update(cx, |d, cx| if d.dismissed == Some(e) { d.dismissed = None; cx.notify(); });
                            }).detach();
                        }
                    }
                    cx.notify();
                });
            },
        );
        let m = me.clone();
        let card_area: AnyElement = if self.dismissed.is_some() {
            undo_strip(move |_, cx| {
                m.update(cx, |d, cx| {
                    d.dismissed = None;
                    cx.notify();
                });
            })
            .into_any_element()
        } else {
            card.into_any_element()
        };

        // sheet
        let (m1, m2, start) = (me.clone(), me.clone(), self.start.clone());
        let content_h_now = content_h;
        let on_drag: Rc<dyn Fn(DragPhase, f32, &mut Window, &mut App)> =
            Rc::new(move |ph, dy, _, cx| match ph {
                DragPhase::Move => {
                    m1.update(cx, |d, cx| {
                        d.drag = dy;
                        d.released = None;
                        cx.notify();
                    });
                }
                DragPhase::End => {
                    m1.update(cx, |d, cx| {
                        let h = height(d.detent, vh, content_h_now, 55.);
                        match release(
                            d.detent,
                            dy,
                            h,
                            height(Detent::Content, vh, content_h_now, 55.),
                        ) {
                            Release::Settle(x) => {
                                d.detent = x;
                                // it springs from where the finger left its top edge to the detent
                                // (design/motion.md, "Phone bottom sheet": release)
                                let from = dy.max(0.) + height(x, vh, content_h_now, 55.) - h;
                                d.released = (from > 0.5).then(|| (from, crate::clock::now()));
                            }
                            Release::Close => {
                                d.sheet_open = false;
                                d.detent = Detent::Content;
                            }
                        }
                        d.drag = 0.;
                        cx.notify();
                    });
                }
            });
        let reopen = div()
            .id("sheet-open")
            .h(px(44.))
            .px(px(16.))
            .flex()
            .items_center()
            .rounded(px(12.))
            .border_1()
            .border_color(delu::color(Token::Rule2))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                m2.update(cx, |d, cx| {
                    d.sheet_open = true;
                    cx.notify();
                });
            })
            .child("Open the sheet");

        // after a release the top edge springs home; frames are asked for only while it does
        let springing = self
            .released
            .and_then(|(from, at)| crate::design::motion::release(from, crate::clock::since(at)));
        if springing.is_some() {
            window.request_animation_frame();
        }
        let drag_now = self.drag.max(0.) + springing.unwrap_or(0.);
        let sheet = self.sheet_open.then(|| {
            div().absolute().left_0().w_full().bottom_0().child(
                BottomSheet::new().height(sheet_h).drag(drag_now).safe_bottom(env.safe.bottom)
                    .handle(div().relative().w_full().child(grab_handle()).child(drag_strip(start, on_drag)))
                    .child(div().pt(px(6.)).flex().flex_col().gap(px(8.))
                        .child(div().font_weight(gpui::FontWeight::BOLD).text_color(delu::color(Token::Ink)).child("Fallacy \u{b7} appeal to motive"))
                        .child(div().text_size(px(15.5)).child("Their motive does not make the spillover worry false. Answer the claim first."))
                        .child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(format!("Drag the handle: down closes, from full height first to content height. Now {:?}.", self.detent)))),
            )
        });

        let body = div().w_full().flex().flex_col().p(px(18.)).pb(px(420.)).bg(delu::color(Token::Paper)).text_color(delu::color(Token::Ink)).font_family(crate::theme::UI_FONT)
            .child(div().font_weight(gpui::FontWeight::BOLD).text_size(px(22.)).pb(px(6.)).child("Mobile components"))
            .child(section("Environment", "Size class, input mode, safe area and keyboard, re-read every frame.", div().text_size(px(12.)).font_family(crate::theme::MONO_FONT).child(readout)))
            .children(stills().into_iter().filter(|(t, _)| !t.starts_with("Phone bottom")).map(|(t, e)| section(t, "", e)))
            .child(section("Swipe card", "Right is Fair point, left is Dismiss with an 8 s undo. Commits past 96 px or 35 % of the width.", div().flex().flex_col().gap(px(8.)).child(card_area).child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if self.fair { "Fair point recorded." } else { "" }))))
            .child(section("Bottom sheet", "Two detents, drag handle.", reopen))
            .child(section("Phone bottom bar", "Search, the N notes pill, Check me.", bottom_bar_stills()));

        div()
            .id("mobile-demo")
            .size_full()
            .relative()
            .bg(delu::color(Token::Paper))
            .child(
                div()
                    .id("mobile-demo-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(body),
            )
            .children(sheet)
    }
}
