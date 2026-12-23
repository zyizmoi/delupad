//! An open note on touch layouts (design-notes 11.4): the card in the flow under its paragraph
//! (Medium, and Expanded with the library pinned) and the bottom sheet (Compact). Both draw the
//! same content from a [`Card`]: kind row, the words, earlier-note wells for a contradiction, the
//! Argue-back thread, the reply field and the four actions.

use crate::nav_history::BackLayer;
use crate::window_frame::RoundWindow as _;
use delu_annot::State;
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::bridge::Action;
use super::kinds;
use super::margin::MarginView;
use super::state::{Card, CommentsTrouble, UndoList};
use crate::delu_mobile::swipe::{SwipeAction, swipe_card};
use crate::delu_theme::{self as delu, Token};
use crate::design::focus::RING_REACH;
use crate::design::{Button, icon};
use crate::theme;

fn ink(t: Token) -> Hsla {
    delu::color(t)
}

/// The phone sheet's side padding: where its buttons end.
const SHEET_PAD: f32 = 18.;
/// The least room under the sheet's last row (mockup `.sheet`).
const SHEET_FOOT: f32 = 14.;

/// The sheet's close: a 16 px glyph in a 44 px touch target.
const CLOSE_GLYPH: f32 = 16.;
const CLOSE_TARGET: f32 = 44.;
/// The narrowest phone whose action row holds Argue back beside the other buttons.
const ARGUE_FROM: f32 = 360.;

/// Which surface the card is drawn on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Surface {
    /// Under its paragraph, across the text column and the gutter.
    InFlow,
    /// The phone's bottom sheet.
    Sheet,
}

fn tile(c: &Card, size: f32, glyph: f32, radius: f32) -> Div {
    let s = kinds::style(c.kind);
    let h = s.hue();
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(radius))
        .bg(h.tint)
        .flex()
        .items_center()
        .justify_center()
        .child(icon(s.glyph, glyph, h.ink))
}

/// The mono "who" caption of a quote well or a thread line.
fn who(text: &str, mono: bool) -> Div {
    let d = div().text_color(ink(Token::Ink3)).child(text.to_owned());
    if mono {
        d.font_family(theme::MONO_FONT)
            .text_size(px(11.5))
            .mb(px(4.))
    } else {
        d.text_size(px(12.))
            .font_weight(FontWeight(650.))
            .mb(px(1.))
    }
}

impl MarginView {
    /// A comment of Delu's follows a sideways swipe: right is Fair point, left is Dismiss
    /// (design-notes 11.6). Your own comments, a card being written on, and a card already
    /// answered stay put.
    fn swipeable(&self, c: &Card, card: Div, width: f32, writing: bool) -> AnyElement {
        if c.is_own() || writing || matches!(c.state, State::Dismissed | State::Accepted) {
            return card.into_any_element();
        }
        let (ws, id) = (self.ws.clone(), c.id.clone());
        swipe_card(
            "card-swipe",
            self.swipe.clone(),
            width,
            // opaque, so the label behind shows only where the card has left
            div()
                .debug_selector(|| "card-swipe".into())
                .bg(ink(Token::Raised))
                .child(card),
            move |swipe, window, cx| {
                let action = match swipe {
                    SwipeAction::FairPoint => Action::Accept,
                    SwipeAction::Dismiss => Action::Dismiss,
                };
                let _ = ws.update(cx, |w, cx| w.reader_swiped(&id, action, window, cx));
            },
        )
        .into_any_element()
    }

    /// The thread, reply pill and actions are shared; `pos` is "3 of 4".
    #[allow(clippy::too_many_arguments)]
    pub(super) fn touch_card(
        &self,
        c: &Card,
        pos: (usize, usize),
        surface: Surface,
        replying: bool,
        field: Entity<crate::input::TextField>,
        editing: bool,
        note_field: Entity<crate::input::TextField>,
        now: i64,
        cx: &mut Context<Self>,
    ) -> Div {
        // dismissed or deleted: the Undo line stands where the card was
        if c.state == State::Dismissed && !editing {
            let deleted = cx
                .try_global::<UndoList>()
                .and_then(|l| l.of(&c.id))
                .is_some_and(|g| g.deleted);
            return super::margin::gone_strip(&c.id, deleted, cx).justify_center();
        }
        let sheet = surface == Surface::Sheet;
        let s = kinds::style(c.kind);
        let hue = s.hue();
        let mine = c.is_own();
        // This note's save failed: its card carries the retry line, and
        // nowhere else (no toast on top of it).
        let failed = editing
            && self.ws.upgrade().is_some_and(|ws| {
                ws.read(cx)
                    .reader
                    .comment_failed
                    .as_ref()
                    .is_some_and(|(id, _)| id == &c.id)
            });
        let draft = self
            .ws
            .upgrade()
            .and_then(|ws| ws.read(cx).reader.drafts.get(&c.id).cloned());
        // A card action that could not be saved: its line, in this card only.
        let tap_done = crate::delu_mobile::metrics::current().phone()
            && !(crate::delu_mobile::touch_density() && crate::delu_mobile::shortcut_hints());
        let card_failed_line = self.ws.upgrade().and_then(|ws| {
            let (failed_id, field_open) = ws.read(cx).reader.card_failed.clone()?;
            if failed_id != c.id {
                return None;
            }
            Some(if field_open {
                if tap_done {
                    "Not saved. Tap Done to try again.".to_string()
                } else {
                    format!(
                        "Not saved. Press {} to try again.",
                        crate::shortcuts::keys("\u{21b5}")
                    )
                }
            } else {
                "Not saved.".to_string()
            })
        });
        let comments_trouble = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).reader.comments_trouble)
            .unwrap_or(CommentsTrouble::None);
        let body_size = if sheet { 16.5 } else { 15.5 };
        let pad_l = if sheet { 0. } else { 30. };
        let mut col = div().flex().flex_col();
        if let Some(sentence) = comments_trouble.sentence() {
            let name = comments_trouble.name().unwrap_or("comments-open-failed");
            col = col.child(
                div()
                    .ml(px(pad_l))
                    .mb(px(8.))
                    .id(name)
                    .debug_selector(move || name.into())
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .text_color(ink(Token::Ink2))
                            .child(sentence),
                    )
                    .child(
                        Button::outline(format!("{name}-retry"))
                            .when(cfg!(test), |b| {
                                let name = name.to_owned();
                                b.debug_selector(move || format!("{name}-retry"))
                            })
                            .label("Try again")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let _ = this
                                    .ws
                                    .update(cx, |w, cx| w.reader_retry_comments_open(window, cx));
                            })),
                    ),
            );
        }
        // head: the in-flow card has the kind row; the sheet's tabs are drawn by the caller
        if !sheet {
            let small = |t: Token| {
                div()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .text_color(ink(t))
            };
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(22.))
                    .mb(px(6.))
                    .child(tile(c, 22., 14., 7.))
                    .child(
                        small(Token::Ink)
                            .font_weight(FontWeight(650.))
                            .text_color(hue.ink)
                            .child(if mine { "You" } else { c.label }),
                    )
                    .when_some(c.sub_label(), |d, f| {
                        d.child(small(Token::Ink3).font_weight(FontWeight::MEDIUM).child(f))
                    })
                    .child(div().flex_1())
                    .when(pos.1 > 1, |d| {
                        d.child(
                            div()
                                .font_family(theme::MONO_FONT)
                                .text_size(px(12.))
                                .text_color(ink(Token::Ink3))
                                .child(format!("{} of {}", pos.0, pos.1)),
                        )
                    })
                    .when(c.state == State::Pinned, |d| {
                        d.child(icon("pin-tack", 14., ink(Token::Ink3)))
                    }),
            );
        } else {
            let mut h4 = div()
                .flex()
                .gap(px(6.))
                .mb(px(6.))
                .text_size(px(15.5))
                .font_weight(FontWeight(700.))
                .text_color(hue.ink)
                .child(if mine { "You" } else { c.label });
            if let Some(f) = c.sub_label() {
                h4 = h4.child(
                    div()
                        .text_color(ink(Token::Ink3))
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("\u{b7} {f}")),
                );
            }
            col = col.child(h4);
        }
        // earlier notes a contradiction rests on
        let contra = c.kind == delu_annot::Kind::Contradiction;
        let source = |i: usize, src: &super::state::Source, cx: &mut Context<Self>| {
            let (note_id, quote) = (src.note_id.clone(), src.quote.clone());
            let cite = match &src.date {
                Some(d) => format!("{} \u{b7} {d}", src.title),
                None => src.title.clone(),
            };
            div()
                .id(SharedString::from(format!("tsrc-{}-{i}", c.id)))
                .cursor_pointer()
                .rounded(px(6.))
                .bg(ink(Token::Well))
                .px(px(12.))
                .py(px(10.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let (n, q) = (note_id.clone(), quote.clone());
                    let _ = this
                        .ws
                        .update(cx, |w, cx| w.reader_open_source(&n, &q, window, cx));
                }))
                .child(
                    who(if sheet { "" } else { "Earlier note" }, true)
                        .when(sheet, |d| d.h(px(0.)).mb(px(0.))),
                )
                .child(
                    div()
                        .font_family(theme::PROSE_FONT)
                        .text_size(px(if sheet { 16.5 } else { 17. }))
                        .line_height(px(if sheet { 22.8 } else { 23.5 }))
                        .text_color(ink(Token::Ink))
                        .child(format!("\u{201c}{}\u{201d}", src.quote)),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .gap(px(6.))
                        .font_family(theme::MONO_FONT)
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(ink(Token::Ink3))
                        // a long title ends in an ellipsis; the way in stays in view
                        .child(
                            div()
                                .min_w_0()
                                .flex_shrink(1.)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(cite),
                        )
                        .child(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .child("\u{b7} open note \u{203a}"),
                        ),
                )
        };
        if contra && !c.sources.is_empty() {
            if sheet {
                col = col.child(div().mb(px(8.)).child(source(0, &c.sources[0], cx)));
            } else {
                let this_draft = div()
                    .flex_1()
                    .min_w_0()
                    .rounded(px(6.))
                    .bg(ink(Token::Well))
                    .px(px(12.))
                    .py(px(10.))
                    .child(who("This draft \u{b7} now", true))
                    .child(
                        div()
                            .font_family(theme::PROSE_FONT)
                            .text_size(px(17.))
                            .line_height(px(23.5))
                            .text_color(ink(Token::Ink))
                            .child(format!("\u{201c}{}\u{201d}", c.quote)),
                    );
                col = col.child(
                    div()
                        .flex()
                        .items_stretch()
                        .gap(px(10.))
                        .ml(px(pad_l))
                        .mt(px(4.))
                        .mb(px(10.))
                        .child(this_draft)
                        .child(
                            div()
                                .w(px(26.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(
                                    kinds::style(delu_annot::Kind::Contradiction).glyph,
                                    18.,
                                    hue.ink,
                                )),
                        )
                        .child(div().flex_1().min_w_0().child(source(0, &c.sources[0], cx))),
                );
            }
        }
        // The same text code as the desktop margin (item 62): Delu's words
        // go through `italics`, so `*emphasis*` never shows raw asterisks
        // on a phone while the desktop renders it.
        let text = |s: &str, t: Token| {
            div()
                .ml(px(pad_l))
                .text_size(px(body_size))
                .line_height(px(body_size * 1.45))
                .text_color(ink(t))
                .child(super::margin::italics(s))
        };
        if mine {
            if editing {
                // your own note being written (design-notes §11.7 step 4): a real editor in the
                // sheet/card, serif italic like the words it will hold; Done saves, Cancel
                // discards a fresh note (the highlight stays) or keeps the old words.
                col = col.child(
                    div()
                        .id("own-note-field")
                        .debug_selector(|| "own-note-field".into())
                        .ml(px(pad_l))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(ink(Token::Rule3))
                        .bg(ink(Token::Paper))
                        .px(px(10.))
                        .py(px(8.))
                        .font_family(theme::PROSE_FONT)
                        .italic()
                        .text_size(px(18.))
                        .line_height(px(25.2))
                        .text_color(ink(Token::Ink))
                        .child(note_field.clone()),
                );
                if failed {
                    // The retry is the Done button here, unless the
                    // reviewer came with a keyboard (a phone shape with a
                    // physical key seen): words follow the input in hand.
                    let tap_done = crate::delu_mobile::metrics::current().phone()
                        && !(crate::delu_mobile::touch_density()
                            && crate::delu_mobile::shortcut_hints());
                    col = col.child(
                        div()
                            .ml(px(pad_l))
                            .mt(px(4.))
                            .font_family(theme::MONO_FONT)
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(ink(Token::Ink3))
                            .debug_selector(|| "note-save-failed".into())
                            .child(if tap_done {
                                "Not saved. Tap Done to try again.".to_string()
                            } else {
                                format!(
                                    "Not saved. Press {} to try again.",
                                    crate::shortcuts::keys("\u{21b5}")
                                )
                            }),
                    );
                }
            } else {
                col = col.child(
                    div()
                        .ml(px(pad_l))
                        .font_family(theme::PROSE_FONT)
                        .italic()
                        .text_size(px(18.))
                        .line_height(px(25.2))
                        .text_color(ink(Token::Ink))
                        .child(c.body.clone()),
                );
            }
        } else {
            if c.state == State::Uncertain
                && let Some(h) = &c.hint
            {
                col = col.child(
                    div()
                        .ml(px(pad_l))
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(ink(Token::Ink3))
                        .child(h.clone()),
                );
            }
            if !c.body.is_empty() {
                col = col.child(text(
                    &c.body,
                    if c.state == State::Uncertain {
                        Token::Ink2
                    } else {
                        Token::Ink
                    },
                ));
            }
            if !contra {
                for (i, src) in c.sources.iter().enumerate() {
                    col = col.child(div().ml(px(pad_l)).mt(px(4.)).child(source(i, src, cx)));
                }
            }
            if let Some(q) = &c.question {
                col =
                    col.child(text(q, Token::Ink).mt(px(if c.body.is_empty() { 0. } else { 6. })));
            }
        }
        let meta = c.meta(now);
        if !sheet {
            col = col.child(
                div()
                    .ml(px(pad_l))
                    .mt(px(6.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    .child(meta),
            );
        }
        if let Some(line) = card_failed_line {
            col = col.child(
                div()
                    .ml(px(pad_l))
                    .mt(px(4.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    .debug_selector(|| "card-save-failed".into())
                    .child(line),
            );
        }
        // the Argue-back thread: the author in the prose face, the reader in sans
        if !c.thread.is_empty() {
            let mut th = div()
                .ml(px(pad_l))
                .mt(px(14.))
                .pt(px(12.))
                .border_t_1()
                .border_color(ink(Token::Rule))
                .flex()
                .flex_col()
                .gap(px(10.));
            for line in &c.thread {
                th = th.child(
                    div()
                        .child(who(if line.mine { "You" } else { "Delu" }, false))
                        .child(if line.mine {
                            div()
                                .font_family(theme::PROSE_FONT)
                                .text_size(px(17.))
                                .line_height(px(23.8))
                                .text_color(ink(Token::Ink))
                                .child(line.body.clone())
                        } else {
                            div()
                                .text_size(px(15.))
                                .line_height(px(21.75))
                                .text_color(ink(Token::Ink))
                                .child(super::margin::italics(&line.body))
                        }),
                );
            }
            col = col.child(th);
        }
        if mine {
            // your own note: no Fair point / Dismiss / Argue back (those are the reader's). While
            // writing, Done saves and Cancel discards; otherwise Edit rewrites and Delete removes.
            let own_btn = |key: &'static str, label: &'static str, primary: bool| {
                let d = div()
                    .id(SharedString::from(format!("{key}-{}", c.id)))
                    .debug_selector(move || key.into())
                    .h(px(if sheet { 48. } else { 44. }))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .text_size(px(14.5))
                    .font_weight(FontWeight(600.))
                    .whitespace_nowrap()
                    .border_1();
                if primary {
                    d.bg(ink(Token::Ink))
                        .border_color(ink(Token::Ink))
                        .text_color(ink(Token::Paper))
                        .child(label)
                } else {
                    d.bg(ink(Token::Raised))
                        .border_color(ink(Token::Rule2))
                        .text_color(ink(Token::Ink))
                        .child(label)
                }
            };
            let oid = c.id.clone();
            let row = if editing {
                div()
                    .flex()
                    .gap(px(8.))
                    .child(crate::design::focus::focusable(
                        own_btn("own-done", "Done", true)
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let saved = this
                                    .ws
                                    .update(cx, |w, cx| w.reader_note_submit(cx))
                                    .unwrap_or(false);
                                if !saved {
                                    // The save failed: the keys stay with the words.
                                    let _ = this.ws.update(cx, |w, cx| {
                                        let f = w.reader.note_field.focus_handle(cx);
                                        window.focus(&f, cx);
                                    });
                                }
                            })),
                        10.,
                    ))
                    .child(crate::design::focus::focusable(
                        own_btn("own-cancel", "Cancel", false)
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let _ = this.ws.update(cx, |w, cx| {
                                    w.reader_note_cancel(cx);
                                    w.reader_hand_back_keys(window, cx);
                                });
                            })),
                        10.,
                    ))
            } else {
                let eid = oid.clone();
                div()
                    .flex()
                    .gap(px(8.))
                    .child(crate::design::focus::focusable(
                        own_btn("own-edit", "Edit", false)
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let id = eid.clone();
                                let _ = this
                                    .ws
                                    .update(cx, |w, cx| w.reader_edit_note(&id, window, cx));
                            })),
                        10.,
                    ))
                    .child(crate::design::focus::focusable(
                        own_btn("own-delete", "Delete", false)
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let id = oid.clone();
                                let _ = this.ws.update(cx, |w, cx| {
                                    w.reader_delete(&id, cx);
                                    w.reader_hand_back_keys(window, cx);
                                });
                            })),
                        10.,
                    ))
            };
            return col.child(div().ml(px(pad_l)).mt(px(12.)).child(row));
        }
        // reply pill: the arrow sends once the field has words (QA 50 P2-2: it was inert while
        // replying, so a pointer could not submit a held or a live reply at tablet widths)
        let id = c.id.clone();
        let pill = div()
            .id(SharedString::from(format!("reply-{}", c.id)))
            // one card is open at a time: the tests find its reply pill here (the in-flow
            // card's Argue back is this pill, not a button)
            .debug_selector(|| "reply-pill".into())
            .ml(px(pad_l))
            .mt(px(14.))
            .min_h(px(if sheet { 42. } else { 46. }))
            .pl(px(16.))
            .pr(px(6.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(23.))
            .border_1()
            .border_color(ink(Token::Rule3))
            .bg(ink(Token::Paper))
            .text_size(px(15.))
            .text_color(ink(Token::Ink3))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(replying, |d| {
                        d.font_family(theme::PROSE_FONT)
                            .text_size(px(17.))
                            .text_color(ink(Token::Ink))
                            .child(field.clone())
                    })
                    .when(!replying, |d| match draft {
                        // half-typed words wait in the pill, as typed
                        Some(words) => d
                            .debug_selector(|| "reply-draft".into())
                            .font_family(theme::PROSE_FONT)
                            .text_size(px(17.))
                            .text_color(ink(Token::Ink2))
                            .child(words),
                        None => d.child("Argue back\u{2026}"),
                    }),
            )
            .child(
                crate::design::focus::focusable(
                    div()
                        .id(SharedString::from(format!("reply-send-{}", c.id)))
                        // one reply field is open at a time; the tests find its arrow here
                        .debug_selector(|| "reply-send".into())
                        .size(px(36.))
                        .flex_none()
                        .rounded_full()
                        .bg(if replying {
                            ink(Token::Ink)
                        } else {
                            ink(Token::Paper3)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(replying, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let _ = this.ws.update(cx, |w, cx| w.reader_submit_reply(cx));
                                }))
                        })
                        .child(icon(
                            "arrow-up",
                            18.,
                            if replying {
                                ink(Token::Paper)
                            } else {
                                ink(Token::Ink3)
                            },
                        )),
                    18.,
                )
                .disabled(!replying),
            )
            .when(!replying, |d| {
                d.cursor_text()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let id = id.clone();
                        let _ = this
                            .ws
                            .update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
                    }))
            });
        // while the field is open the keys are in it, and the pill is no button
        col = col.child(crate::design::focus::focusable(pill, 23.).disabled(replying));
        // actions
        let act = |action: Action, id: String| {
            cx.listener(move |this, _, window, cx| {
                // the card must not shut under the button (QA 50 P2-2)
                cx.stop_propagation();
                let id = id.clone();
                let _ = this.ws.update(cx, |w, cx| {
                    w.dismiss_soft_keyboard(window, cx);
                    w.reader_act(&id, action, cx);
                    w.reader_hand_back_keys(window, cx);
                });
            })
        };
        let btn = |key: &'static str, label: &'static str, primary: bool| {
            let text = div()
                .debug_selector(move || format!("act-{key}-label"))
                .whitespace_nowrap()
                .child(label);
            let d = div()
                .id(SharedString::from(format!("{key}-{}", c.id)))
                .debug_selector(move || format!("act-{key}"))
                .h(px(if sheet { 48. } else { 44. }))
                .px(px(if sheet { 8. } else { 16. }))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .cursor_pointer()
                .text_size(px(14.5))
                .font_weight(FontWeight(600.))
                .whitespace_nowrap()
                .border_1();
            let d = if primary {
                d.bg(ink(Token::Ink))
                    .border_color(ink(Token::Ink))
                    .text_color(ink(Token::Paper))
                    .child(text)
            } else {
                d.bg(ink(Token::Raised))
                    .border_color(ink(Token::Rule2))
                    .text_color(ink(Token::Ink))
                    .child(text)
            };
            crate::design::focus::focusable(d, 10.)
        };
        let rpl = c.id.clone();
        let pinned = c.state == State::Pinned;
        let pin = crate::design::focus::focusable(
            div()
                .id(SharedString::from(format!("pin-{}", c.id)))
                .size(px(if sheet { 48. } else { 44. }))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .cursor_pointer()
                .border_1()
                .border_color(ink(Token::Rule2))
                .bg(if pinned {
                    ink(Token::Paper3)
                } else {
                    ink(Token::Raised)
                })
                .debug_selector(|| "card-pin".into())
                .aria_label("Pin")
                .aria_selected(pinned)
                .child(icon("pin-tack", 20., ink(Token::Ink))),
            10.,
        )
        .on_click(act(Action::Pin, c.id.clone()));
        let (a, d, r) = (
            btn("fair", "Fair point", true).on_click(act(Action::Accept, c.id.clone())),
            btn("dismiss", "Dismiss", false).on_click(act(Action::Dismiss, c.id.clone())),
            btn("argue", "Argue back", false).on_click(cx.listener(move |this, _, window, cx| {
                // the card (or its sheet) keeps its selection; only the reply field opens
                cx.stop_propagation();
                let id = rpl.clone();
                let _ = this
                    .ws
                    .update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
            })),
        );
        let keep = btn(
            "keep-here",
            crate::settings::tr("就放这里", "Keep here"),
            false,
        )
        .on_click(act(Action::KeepHere, c.id.clone()));
        let phone = crate::delu_mobile::env(cx).size.0;
        let argue_fits = phone >= ARGUE_FROM;
        if sheet {
            // A doubtful comment's "Keep here" has a line of its own above the row: five
            // controls do not fit a phone's width.
            let doubtful = c.state == State::Uncertain;
            if doubtful {
                col = col.child(div().mt(px(12.)).flex().child(keep.flex_1()));
            }
            col = col.child(
                div()
                    .mt(px(if doubtful { 8. } else { 12. }))
                    .flex()
                    // Under 390 px the labels need the room more than the gaps do.
                    .gap(px(if phone < 390. { 6. } else { 8. }))
                    // Each as wide as its label, the spare room shared: a label keeps
                    // its 8 px while the row fits, and the pin stays on the edge.
                    .child(a.flex_auto().min_w_0())
                    .child(d.flex_auto().min_w_0())
                    // on a small phone the label runs over its border; the reply
                    // field right above does the same
                    .children(argue_fits.then(|| r.flex_auto().min_w_0()))
                    .child(pin),
            );
        } else {
            col = col.child(
                div()
                    .mt(px(14.))
                    .ml(px(pad_l))
                    .flex()
                    .gap(px(6.))
                    .when(c.state == State::Uncertain, |row| row.child(keep))
                    .child(a)
                    .child(d)
                    .child(pin),
            );
        }
        col
    }
}

/// What [`MarginView::touch_open`] hands back: the element and, for the in-flow card, its block and room.
pub(super) struct Open {
    pub(super) el: AnyElement,
    pub(super) inflow: Option<(u64, f32)>,
}

impl MarginView {
    /// The head of the phone's comments sheet: the bar's sentence, the button
    /// that helps and the sheet's one close. The same words and the same
    /// button the desktop popover draws (see `Workspace::bar_sentence`).
    ///
    /// With no comment in the sheet the button is full width under the
    /// sentence. Beside comments the state is one row: the sentence, a
    /// secondary button and the close, the button going under the sentence
    /// only where the row is too short for both.
    fn sheet_head(&self, alone: bool, cx: &mut Context<Self>) -> Div {
        let beside_comments = !alone;
        let ws = self.ws.upgrade();
        let speech = ws
            .as_ref()
            .and_then(|ws| ws.read(cx).bar_sentence(cx, ws.entity_id()));
        let sentence = speech.as_ref().map(|(s, _)| s.clone());
        let has_sentence = sentence.is_some();
        let button = speech.and_then(|(_, a)| a).map(|a| {
            use crate::delu_reader::state::SentenceAction as A;
            let (id, label) = match a {
                A::OpenSettings => ("sheet-sentence-settings", "Open Settings"),
                A::SetUp => ("sheet-sentence-setup", "Set up"),
                A::ChangeModel => ("sheet-sentence-change", "Change model"),
                A::TryAgain => ("sheet-sentence-retry", "Try again"),
                A::Review => ("sheet-sentence-review", "Review"),
                A::Stop => ("sheet-sentence-stop", "Stop"),
            };
            let ws = self.ws.clone();
            let button = if a.is_main(beside_comments) {
                crate::design::Button::primary(id)
            } else {
                // The card's own second buttons (Dismiss, Argue back).
                let b = crate::design::Button::outline(id)
                    .border_color(ink(Token::Rule2))
                    .bg(ink(Token::Raised))
                    .shadow_none();
                if beside_comments {
                    b.rounded(px(10.))
                        .px(px(16.))
                        .text_size(px(14.5))
                        .font_weight(FontWeight(600.))
                } else {
                    b
                }
            };
            // Which weight was drawn, for the tests.
            let weight = if a.is_main(beside_comments) {
                "sheet-action-main"
            } else {
                "sheet-action-second"
            };
            div()
                .debug_selector(|| "sheet-sentence-action".into())
                .when(beside_comments, |d| d.flex_none())
                .child(
                    div()
                        .debug_selector(move || weight.into())
                        .flex()
                        .flex_col()
                        .child(
                            button
                                .label(label)
                                // Alone, as tall as the sheet's other buttons; in the
                                // row, the least touch target.
                                .sized(if beside_comments {
                                    crate::design::ButtonSize::SmTouch
                                } else {
                                    crate::design::ButtonSize::Touch
                                })
                                .on_click(cx.listener(move |_this, _, window, cx| {
                                    let _ = ws.update(cx, |w, cx| {
                                        w.reader.stopped_open = false;
                                        match a {
                                            A::TryAgain => w.reader_check_me(cx),
                                            A::Review => crate::delu_consent::review(cx),
                                            A::Stop => {
                                                w.reader_stop_anything(cx);
                                            }
                                            _ => w.open_reader_settings(false, window, cx),
                                        }
                                    });
                                })),
                        ),
                )
        });
        let sentence = sentence.map(|sentence| {
            div()
                .debug_selector(|| "sheet-sentence".into())
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(ink(Token::Ink2))
                .child(sentence)
        });
        let close = self.sheet_close(alone, cx);
        if beside_comments {
            // No pull up into the handle here: the button is a full target tall.
            return div()
                .mb(px(12.))
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(8.))
                        // as tall as the button, so both centre on one line
                        .children(sentence.map(|s| s.max_w_full().py(px(12.))))
                        .children(button),
                )
                .child(close);
        }
        div()
            .mb(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .when(!has_sentence, |d| d.child(div().flex_1()))
                    .children(sentence.map(|s| s.flex_1()))
                    .child(close.when(has_sentence, |d| d.mt(px(-12.)))),
            )
            .children(button)
    }

    /// True when the sheet's head has something to say. Without it (the banner says the
    /// permission sentence itself) there is no head row, and the close rides in the sheet's
    /// own first row.
    fn sheet_has_head(&self, cx: &mut Context<Self>) -> bool {
        self.ws
            .upgrade()
            .is_some_and(|ws| ws.read(cx).bar_sentence(cx, ws.entity_id()).is_some())
    }

    /// The sheet's one close. Its target reaches the sheet's edge, so the glyph ends where
    /// the buttons below end.
    fn sheet_close(&self, alone: bool, cx: &mut Context<Self>) -> crate::design::focus::Focusable {
        let close = div()
            .id("sheet-close")
            .debug_selector(|| "sheet-close".into())
            .role(Role::Button)
            .aria_label("Close")
            .flex_none()
            .size(px(CLOSE_TARGET))
            .mr(px(-SHEET_PAD))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(ink(Token::Paper3)))
            .child(
                div()
                    .debug_selector(|| "sheet-close-glyph".into())
                    .child(icon("x", CLOSE_GLYPH, ink(Token::Ink3))),
            );
        crate::design::focus::focusable(close, 8.).on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                let _ = this.ws.update(cx, |w, cx| {
                    if alone {
                        w.reader_close_detached_sheet(window, cx)
                    } else {
                        w.reader_select(None, window, cx)
                    }
                });
            },
        ))
    }

    /// The phone comments sheet with no living card to open on: the bar's
    /// sentence at its top, and the Detached list under it when there is one.
    pub(super) fn sheet_alone(
        &self,
        items: &[super::state::Detached],
        open: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Open {
        let env = crate::delu_mobile::env(cx);
        // the sheet ends at the screen's edge (or the keyboard's); its foot clears the bars
        let vh = (env.size.1 - env.keyboard).max(200.);
        let vw = env.size.0;
        let selected = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).reader.selected.clone())
            .unwrap_or_default();
        let keys = self
            .ws
            .upgrade()
            .is_some_and(|ws| super::margin::card_keys(&ws.read(cx).reader, window, cx));
        // without a workspace nothing is drawn that could take the keys
        let focus = self
            .ws
            .upgrade()
            .map_or_else(|| cx.focus_handle(), |ws| ws.read(cx).reader.focus.clone());
        let (comments_trouble, card_failed_id) = self
            .ws
            .upgrade()
            .map(|ws| {
                let r = ws.read(cx);
                (
                    r.reader.comments_trouble,
                    r.reader.card_failed.as_ref().map(|(id, _)| id.clone()),
                )
            })
            .unwrap_or((CommentsTrouble::None, None));
        let open_failed_el = comments_trouble.sentence().map(|sentence| {
            let name = comments_trouble.name().unwrap_or("comments-open-failed");
            div()
                .id(name)
                .debug_selector(move || name.into())
                .mb(px(10.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(19.))
                        .text_color(ink(Token::Ink2))
                        .child(sentence),
                )
                .child(
                    Button::outline(format!("{name}-retry"))
                        .when(cfg!(test), |b| {
                            let name = name.to_owned();
                            b.debug_selector(move || format!("{name}-retry"))
                        })
                        .label("Try again")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let _ = this
                                .ws
                                .update(cx, |w, cx| w.reader_retry_comments_open(window, cx));
                        })),
                )
        });
        // No sentence to head the sheet: the close rides in the list's heading.
        let head = items.is_empty() || open_failed_el.is_some() || self.sheet_has_head(cx);
        let heading_close = (!head).then(|| self.sheet_close(true, cx));
        let inner = div()
            .relative()
            .w(px(vw))
            .flex()
            .flex_col()
            .bg(ink(Token::Raised))
            .border_t_1()
            .border_color(ink(Token::Rule2))
            .rounded_t(px(22.))
            .round_window_bottom()
            .shadow(crate::design::shadow::popover())
            .px(px(SHEET_PAD))
            .pt(px(8.))
            .pb(px(crate::delu_mobile::insets::page_foot(SHEET_FOOT)))
            .text_size(px(15.))
            // Item 63: at 85% the sheet covered the writing, so there was
            // no way to select the new words while it was open. At 62%
            // the top of the note stays reachable for the selection;
            // the list scrolls inside the sheet.
            .max_h(px(vh * 0.62))
            .child(
                div()
                    .w(px(36.))
                    .h(px(5.))
                    .rounded(px(3.))
                    .bg(ink(Token::Rule2))
                    .mx_auto()
                    .mb(px(10.)),
            )
            .children(head.then(|| self.sheet_head(true, cx)))
            .children(open_failed_el)
            .when(!items.is_empty(), |d| {
                d.child(
                    div()
                        .mb(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(15.5))
                                .font_weight(FontWeight(700.))
                                .text_color(ink(Token::Ink2))
                                .child(format!("Detached ({})", items.len())),
                        )
                        .children(heading_close),
                )
            })
            .when(!items.is_empty(), |d| {
                d.child(
                    div()
                        .id("detached-sheet-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(super::margin::detached_group(
                            items,
                            open,
                            selected,
                            &focus,
                            keys,
                            true,
                            false,
                            None,
                            true,
                            card_failed_id,
                            cx,
                        )),
                )
            });
        let el = deferred(
            anchored()
                .position(crate::window_frame::at(window, 0., vh))
                .anchor(Anchor::BottomLeft)
                .fit_none()
                .child(
                    crate::design::motion::arrive(
                        "touch-sheet-arrive",
                        div()
                            .id("touch-sheet")
                            .debug_selector(|| "touch-sheet".into())
                            .occlude()
                            .child(inner),
                    )
                    .travel(crate::design::motion::Travel::OwnHeight)
                    .spring(0.62)
                    .over(crate::design::motion::SHEET)
                    .leave_if(None),
                ),
        )
        .with_priority(5)
        .into_any_element();
        Open { el, inflow: None }
    }

    /// The open note on this layout: the sheet over the window (Compact) or the card in the flow.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn touch_open(
        &self,
        c: &Card,
        live: &[&Card],
        bounds: &std::collections::HashMap<crate::model::BlockId, Bounds<Pixels>>,
        oy: f32,
        (ml, content, side): (f32, f32, f32),
        replying: bool,
        field: Entity<crate::input::TextField>,
        editing: bool,
        note_field: Entity<crate::input::TextField>,
        detached: (&[super::state::Detached], bool),
        heights: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, f32>>>,
        now: i64,
        leaving: Option<f32>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Open {
        let pos = (
            live.iter().position(|l| l.id == c.id).map_or(1, |i| i + 1),
            live.len(),
        );
        let selected = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).reader.selected.clone())
            .unwrap_or_default();
        let keys = self
            .ws
            .upgrade()
            .is_some_and(|ws| super::margin::card_keys(&ws.read(cx).reader, window, cx));
        // without a workspace nothing is drawn that could take the keys
        let focus = self
            .ws
            .upgrade()
            .map_or_else(|| cx.focus_handle(), |ws| ws.read(cx).reader.focus.clone());
        // The detached entry hint flashes here too on touch widths where
        // R is a button press, not the phone sheet's arm-and-attach flow.
        let (hint_id, hint_flashing) = self.ws.upgrade().map_or((None, false), |ws| {
            let r = &ws.read(cx).reader;
            (
                r.detached_hint_id.clone(),
                r.detached_hint_until > super::clock::now_ms(),
            )
        });
        let card_failed_id = self.ws.upgrade().and_then(|ws| {
            ws.read(cx)
                .reader
                .card_failed
                .as_ref()
                .map(|(id, _)| id.clone())
        });
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let measure = {
            let (heights, id, editor, entity) = (
                heights.clone(),
                c.id.clone(),
                self.editor.clone(),
                cx.entity(),
            );
            canvas(
                move |b, window, _| {
                    let h = f32::from(b.size.height);
                    if heights
                        .borrow()
                        .get(&id)
                        .is_none_or(|old| (old - h).abs() > 0.5)
                    {
                        heights.borrow_mut().insert(id.clone(), h);
                        let (editor, entity) = (editor.clone(), entity.clone());
                        window.on_next_frame(move |_, cx| {
                            editor.update(cx, |e, cx| e.relayout(cx));
                            entity.update(cx, |_, cx| cx.notify());
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        if compact {
            let env = crate::delu_mobile::env(cx);
            // the sheet's bottom edge sits above the on-screen keyboard, not at the window's
            // bottom edge behind it (QA3/F03: the peek sheet's Delete hid under Gboard and
            // its taps landed in the text). With no keyboard it is the screen's edge: the sheet's
            // fill runs under the navigation bar and its foot keeps the last row clear.
            let (vw, vh) = (env.size.0, (env.size.1 - env.keyboard).max(200.));
            let full = replying || (editing && c.is_own());
            let gone = c.state == State::Dismissed;
            // Glyph tabs (design-notes §11.4/§11.5): 48 px hit height, and the strip scrolls
            // sideways when a note has more margin notes than fit (UI audit F08).
            let tabs = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mb(px(12.))
                .child(
                    div()
                        .id("sheet-tabs")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .m(px(-RING_REACH))
                        .p(px(RING_REACH))
                        .children(live.iter().map(|l| {
                            let s = kinds::style(l.kind);
                            let h = s.hue();
                            let on = l.id == c.id;
                            let id = l.id.clone();
                            let tid = l.id.clone();
                            let tab = div()
                                .id(SharedString::from(format!("tab-{}", l.id)))
                                .aria_label(format!("{} comment", crate::settings::text(s.label)))
                                .aria_selected(on)
                                .debug_selector(move || format!("tab-{tid}"))
                                .flex_none()
                                .w(px(44.))
                                .h(px(48.))
                                .rounded(px(10.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(on, |d| d.bg(h.tint))
                                .when(!on, |d| d.border_1().border_color(ink(Token::Rule)))
                                .child(icon(
                                    s.glyph,
                                    18.,
                                    if on { h.ink } else { ink(Token::Ink3) },
                                ));
                            crate::design::focus::focusable(tab, 10.).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let id = id.clone();
                                    let _ =
                                        this.ws.update(cx, |w, cx| w.reader_show(id, window, cx));
                                },
                            ))
                        })),
                )
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(12.))
                        .text_color(ink(Token::Ink3))
                        .when(!gone, |d| d.child(format!("{} of {}", pos.0, pos.1))),
                );
            let quote = full.then(|| {
                div()
                    .font_family(theme::PROSE_FONT)
                    .text_size(px(16.))
                    .line_height(px(23.2))
                    .text_color(ink(Token::Ink2))
                    .pb(px(12.))
                    .mb(px(12.))
                    .border_b_1()
                    .border_color(ink(Token::Rule))
                    .child(StyledText::new(c.quote.clone()).with_highlights([(
                        0..c.quote.len(),
                        HighlightStyle {
                            underline: Some(UnderlineStyle {
                                thickness: px(1.5),
                                color: Some(kinds::style(c.kind).hue().line),
                                wavy: c.kind == delu_annot::Kind::Fallacy,
                            }),
                            ..Default::default()
                        },
                    )]))
            });
            let body = self.touch_card(
                c,
                pos,
                Surface::Sheet,
                replying,
                field,
                editing,
                note_field.clone(),
                now,
                cx,
            );
            let (detached_items, detached_open) = detached;
            let has_head = self.sheet_has_head(cx);
            let close = (!has_head).then(|| self.sheet_close(false, cx));
            let (tab_close, full_close) = if full { (None, close) } else { (close, None) };
            let inner = div()
                .relative()
                .w(px(vw))
                .flex()
                .flex_col()
                .bg(ink(Token::Raised))
                .border_t_1()
                .border_color(ink(Token::Rule2))
                .rounded_t(px(22.))
                .round_window_bottom()
                .shadow(crate::design::shadow::popover())
                .px(px(SHEET_PAD))
                .pt(px(8.))
                .pb(px(if full {
                    SHEET_FOOT
                } else {
                    crate::delu_mobile::insets::page_foot(SHEET_FOOT)
                }))
                .text_size(px(15.))
                .overflow_hidden()
                .child(
                    div()
                        .w(px(36.))
                        .h(px(5.))
                        .rounded(px(3.))
                        .bg(ink(Token::Rule2))
                        .mx_auto()
                        .mb(px(10.)),
                )
                // The bar's sentence and its helping button ride at the top
                // of the sheet (the same words the desktop popover draws),
                // whatever the state and however many comments there are.
                .children(has_head.then(|| self.sheet_head(false, cx)))
                .when(!full, |d| d.child(tabs.children(tab_close)))
                .when(full, |d| {
                    // Full height (replying or writing your own note): the tab row is
                    // hidden, so the position keeps a row of its own. The sheet's one
                    // close stays in the head above.
                    d.child(
                        div()
                            .mb(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .font_family(theme::MONO_FONT)
                                    .text_size(px(12.))
                                    .text_color(ink(Token::Ink3))
                                    .child(format!("{} of {}", pos.0, pos.1)),
                            )
                            .children(full_close),
                    )
                })
                .children(quote)
                .child(
                    // the body scrolls when the card (with the Detached group last)
                    // outgrows the sheet; the head stays pinned
                    div()
                        .id("sheet-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        // a scroll box clips: room for the focus rings, and nothing moves
                        .m(px(-RING_REACH))
                        .p(px(RING_REACH))
                        .flex()
                        .flex_col()
                        .child(self.swipeable(c, body, vw - 2. * SHEET_PAD, replying || editing))
                        .when(!detached_items.is_empty() && !full, |d| {
                            d.child(div().mt(px(12.)).child(super::margin::detached_group(
                                detached_items,
                                detached_open,
                                selected,
                                &focus,
                                keys,
                                true,
                                hint_flashing,
                                hint_id.clone(),
                                true,
                                card_failed_id.clone(),
                                cx,
                            )))
                        }),
                )
                .child(measure)
                // (the Detached group rides at the scroll body's end, above)
                .when(full, |d| d.h(px((vh - env.safe.top - 6. - 48.).max(200.))))
                .when(!full, |d| d.max_h(px(vh * 0.85)));
            // delu 0154: a predictive Back gesture in flight carries the sheet down
            // by its progress through its own (measured) height; Motion Off never
            // follows. Commit closes through the ladder; cancel drops the offset
            // at once (this sheet has no finger-drag settle of its own to hand
            // back to — the card swipe is its drag).
            let back_dy = if crate::design::motion::animating() {
                let h = heights.borrow().get(&c.id).copied().unwrap_or(0.);
                self.ws
                    .upgrade()
                    .and_then(|ws| {
                        ws.update(cx, |w, cx| w.back_follow(BackLayer::Card, window, cx))
                    })
                    .map_or(0., |p| crate::delu_mobile::sheet::back_dy(p, h))
            } else {
                0.
            };
            let el = deferred(
                anchored()
                    .position(crate::window_frame::at(
                        window,
                        0.,
                        if full {
                            env.safe.top + 6. + back_dy
                        } else {
                            vh + back_dy
                        },
                    ))
                    .anchor(if full {
                        Anchor::TopLeft
                    } else {
                        Anchor::BottomLeft
                    })
                    // delu 0157: no window fitting — the snap-back would cancel the
                    // predictive offset above every frame.
                    .fit_none()
                    // the sheet rises from the bottom edge by its own height, once per opening (design/motion.md, "Phone bottom sheet")
                    .child(
                        crate::design::motion::arrive(
                            "touch-sheet-arrive",
                            div()
                                .id("touch-sheet")
                                .debug_selector(|| "touch-sheet".into())
                                .occlude()
                                .child(inner),
                        )
                        .travel(crate::design::motion::Travel::OwnHeight)
                        .spring(0.62)
                        .over(crate::design::motion::SHEET)
                        .leave_if(leaving),
                    ),
            )
            .with_priority(5)
            .into_any_element();
            return Open { el, inflow: None };
        }
        // in the flow: under the block that holds the anchor, across the text column and the gutter
        let h = heights.borrow().get(&c.id).copied().unwrap_or(260.);
        let placed = c.block.and_then(|block| {
            let b = bounds.get(&crate::model::BlockId(block))?;
            Some((f32::from(b.top()) - oy, f32::from(b.bottom()) - oy))
        });
        // A card being written stays on screen when its words scroll away or are gone.
        let pane_h = (f32::from(crate::window_frame::content(window).size.height) - 84.).max(120.);
        let writing = replying || (editing && c.is_own());
        let away =
            writing && placed.is_none_or(|(_, bottom)| bottom < 0. || bottom + 12. > pane_h - 40.);
        if placed.is_none() && !away {
            return Open {
                el: div().into_any_element(),
                inflow: None,
            };
        }
        let (top, bottom) = placed.unwrap_or_default();
        let card_top = if away {
            (pane_h - h - 8.).max(0.)
        } else {
            bottom + 12.
        };
        let hue = kinds::style(c.kind).hue();
        let width = content + side;
        let card = self.touch_card(
            c,
            pos,
            Surface::InFlow,
            replying,
            field,
            editing,
            note_field.clone(),
            now,
            cx,
        );
        let body = div()
            .relative()
            .w(px(width))
            .p(px(14.))
            .pr(px(16.))
            .rounded(px(10.))
            .bg(ink(Token::Raised))
            .border_1()
            .border_color(ink(Token::Rule2))
            .shadow(crate::design::shadow::note())
            .child(self.swipeable(c, card, width - 30., replying || editing))
            .child(measure);
        let leader = div()
            .absolute()
            .left(px(ml + width - 14.))
            .top(px(top + 30.))
            .w(px(2.))
            .h(px((bottom + 12. - top - 30.).max(0.)))
            .bg(hue.line);
        let el = div()
            .absolute()
            .inset_0()
            .children((!away).then_some(leader))
            .child(
                div()
                    .id("inflow-card")
                    .debug_selector(|| "inflow-card".into())
                    // a press on the card is not a press in the text under it
                    .block_mouse_except_scroll()
                    .absolute()
                    .left(px(ml))
                    .top(px(card_top))
                    .child(body),
            )
            .into_any_element();
        Open {
            el,
            // the text keeps the card's room under its words, wherever the card is drawn
            inflow: c.block.map(|block| (block, h + 12.)),
        }
    }
}
