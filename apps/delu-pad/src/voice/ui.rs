//! The voice surfaces, drawn from the mockup (design/mockup-voice.html, design/voice/): the mic in
//! the top bar, and the popover (a bottom sheet on a phone) that shows listening, finishing, the
//! routing card in its four bands, the picker, the consent sheet, errors and the Unfiled list.
//!
//! Zed's pattern for a layer that holds the keyboard is used: a `focus::Scope` taken on open and
//! given back on close (`design/focus.rs`), an anchored, deferred popover under its button
//! (`design/menu.rs`, `hang`), and keys handled on the layer while it has the focus.

use delu_voice::{Band, ScoredOption, Target};
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, px,
};

use super::{Surface, Voice};
use crate::app::Workspace;
use crate::delu_face::Held;
use crate::delu_theme::{self as delu, Token};
use crate::ui::TitleBarExt;

const WIDTH: f32 = 392.;

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// A small key cap, as in the top bar's Check me.
fn kbd(text: &'static str, color: Hsla) -> gpui::Div {
    crate::design::badge::key_hint_style(
        div()
            .px(px(5.))
            .py(px(3.))
            .rounded(px(4.))
            .border_1()
            .border_color(color)
            .text_color(color),
    )
    .child(crate::shortcuts::keys(text).to_string())
}

fn mono(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(11.5))
        .text_color(c(Token::Ink3))
        .whitespace_nowrap()
        .child(text.into())
}

/// What a held mic shows on a phone (spec §5.2, design/voice/phone-hold*.png): the lock hint above,
/// the cancel hint beside it, both following the thumb.
fn hold_rail(slide: (f32, f32), locked: bool) -> gpui::Div {
    let (dx, dy) = slide;
    let lock = (-dy / super::touch::LOCK_PX).clamp(0., 1.);
    let cancel = (-dx / super::touch::CANCEL_PX).clamp(0., 1.);
    let armed = |k: f32| {
        if k >= 0.5 {
            c(Token::Ink)
        } else {
            c(Token::Ink3)
        }
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded_full()
                .border_1()
                .border_color(if locked {
                    c(Token::Ink)
                } else {
                    c(Token::Rule2)
                })
                .text_size(px(13.))
                .text_color(if locked { c(Token::Ink) } else { armed(lock) })
                .child(if locked {
                    "locked \u{b7} let go and keep talking"
                } else {
                    "\u{2191} slide up to lock"
                }),
        )
        .children((!locked).then(|| {
            div()
                .text_size(px(13.))
                .text_color(armed(cancel))
                .child(if cancel >= 0.5 {
                    "release to cancel"
                } else {
                    "\u{2190} slide to cancel"
                })
        }))
}

/// The level strokes (design/motion.md M2): ink from the left as far as the voice is loud, flat
/// `--rule-2` in a still room.
fn strokes(level: f32, heard: bool) -> gpui::Div {
    const N: usize = 36;
    const H: [f32; 8] = [5., 9., 13., 8., 15., 10., 6., 12.];
    let lit = if heard {
        (level.clamp(0., 1.) * N as f32).ceil() as usize
    } else {
        0
    };
    div()
        .h(px(18.))
        .flex()
        .items_center()
        .gap(px(3.))
        .children((0..N).map(move |i| {
            let on = i < lit;
            div()
                .w(px(2.))
                .h(px(if heard { H[i % H.len()] } else { 4. }))
                .rounded(px(1.))
                .bg(if on { c(Token::Ink) } else { c(Token::Rule2) })
        }))
}

fn engine_label(v: &Voice) -> String {
    let kind = v
        .engine
        .as_ref()
        .map(|e| e.kind())
        .or_else(|| v.session.transcript().map(delu_voice::Transcript::engine));
    match kind {
        Some(delu_ports::SpeechEngineKind::WebBrowserCloud) => {
            format!("to {}", crate::voice::Maker::current().recipient())
        }
        Some(k) => match k.recipient() {
            Some(who) => format!("to {who}"),
            None => "on this device".to_owned(),
        },
        None => String::new(),
    }
}

impl Workspace {
    /// The mic in the top bar: "Speak", or the running clock while it listens.
    pub(crate) fn voice_mic_button(
        &self,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.voice_mic_button_in(touch, true, cx)
    }

    /// The mic; `label` false leaves the word off (a tight top bar keeps the icon).
    pub(crate) fn voice_mic_button_in(
        &self,
        touch: bool,
        label: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let listening = self.voice.listening();
        let record = self.voice.mic.clone();
        let ink = c(Token::Ink);
        let h = if touch { 44. } else { 28. };
        let mut b = div()
            .id("tb-voice")
            .no_drag()
            .flex_none()
            .relative()
            .h(px(h))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .cursor_pointer()
            .text_size(px(if touch { 14.5 } else { 12.5 }))
            .font_weight(FontWeight(600.))
            .whitespace_nowrap();
        b = if listening {
            b.bg(ink)
                .border_color(ink)
                .text_color(c(Token::Paper))
                .child(div().size(px(8.)).rounded(px(1.5)).bg(c(Token::Paper)))
                .child(
                    div()
                        .font_family(crate::theme::MONO_FONT)
                        .child(self.voice.clock()),
                )
        } else {
            b.bg(c(Token::Raised))
                .border_color(c(Token::Rule2))
                .text_color(ink)
                .hover(|s| s.bg(c(Token::Paper3)))
                .child(crate::design::icon("dl-mic", 16., c(Token::Ink2)))
                .children(label.then_some("Speak"))
        };
        b.child(
            gpui::canvas(
                move |bounds, _, _| record.set(Some(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        // tap toggles; hold (over 300 ms) is push to talk; on touch, slide up locks and slide away
        // cancels (spec §5.2, touch.rs)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|w, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                w.voice_press(ev.position, window, cx);
            }),
        )
        .on_mouse_up(
            gpui::MouseButton::Left,
            cx.listener(|w, _, window, cx| w.voice_mic_release(window, cx)),
        )
        .on_mouse_up_out(
            gpui::MouseButton::Left,
            cx.listener(|w, _, window, cx| w.voice_mic_release(window, cx)),
        )
    }

    /// The popover (a sheet on a phone) and the scope that holds the keyboard for it.
    pub(crate) fn voice_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let open = self.voice.open();
        if open {
            self.voice_ensure_fields(window, cx);
        }
        let scope = self
            .voice
            .scope
            .get_or_insert_with(|| crate::design::focus::Scope::new(cx).stay());
        scope.sync(open, window, cx);
        if !open {
            return Vec::new();
        }
        let handle = scope.handle.clone();
        let touch = crate::delu_mobile::env(cx).layout == crate::delu_mobile::Layout::Compact;
        let body = self.voice_body(window, cx);
        let card = div()
            .w(px(if touch { 390. } else { WIDTH }))
            .max_w_full()
            .bg(c(Token::Raised))
            .border_1()
            .border_color(c(Token::Rule2))
            .rounded(px(if touch { 16. } else { 12. }))
            .shadow(crate::delu_palette::pop_shadow())
            .occlude()
            .font_family(crate::theme::ui_family())
            .text_color(c(Token::Ink))
            .child(body);
        // it drops 4 px into place as it fades in, like a menu (design/motion.md, "Listening surface");
        // a phone sheet rises by its own height
        let card = crate::design::motion::arrive("voice-arrive", card)
            .from(
                0.,
                if touch {
                    crate::design::motion::SHIFT_M * 3.
                } else {
                    -crate::design::motion::SHIFT_S
                },
            )
            .over(if touch {
                crate::design::motion::MEDIUM
            } else {
                crate::design::motion::SHORT
            });
        let keys =
            crate::design::focus::trap(div().id("voice-keys").key_context("VoiceCard"), &handle)
                .on_key_down(cx.listener(|w, ev: &gpui::KeyDownEvent, window, cx| {
                    let k = &ev.keystroke;
                    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                        return;
                    }
                    if w.voice_key(k.key.as_str(), window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(card);
        let layer = if touch {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .pb(px(8.))
                .child(keys)
                .into_any_element()
        } else {
            let (pos, corner) = match self.voice.mic.get() {
                Some(b) => crate::design::hang(b, crate::design::Align::End, None),
                None => (
                    gpui::point(
                        crate::window_frame::content(window).right() - px(16.),
                        crate::window_frame::content(window).top() + px(52.),
                    ),
                    gpui::Anchor::TopRight,
                ),
            };
            anchored()
                .anchor(corner)
                .position(pos)
                .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                .child(keys)
                .into_any_element()
        };
        let mut out = vec![deferred(layer).with_priority(3).into_any_element()];
        out.extend(self.voice_hold_listener(cx));
        out
    }

    /// While the mic is held, one window listener follows the pointer and the release (touch.rs).
    /// It exists only during the hold, so nothing listens at rest.
    fn voice_hold_listener(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.voice.hold_from?;
        let me = cx.entity();
        Some(
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let m = me.clone();
                    window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, _, _, cx| {
                        m.update(cx, |w, cx| w.voice_slide(ev.position, cx));
                    });
                    let m = me.clone();
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, window, cx| {
                        m.update(cx, |w, cx| w.voice_mic_release(window, cx));
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    fn voice_header(
        &self,
        title: &str,
        sub: Option<String>,
        pose: Held,
        window: &mut Window,
    ) -> gpui::Div {
        let right = engine_label(&self.voice);
        let clock = matches!(self.voice.surface, Surface::Listening).then(|| self.voice.clock());
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            // Delu the character, not the app's logo: one colour, the ink of the title beside it
            .child(crate::delu_face::held(
                28.,
                pose,
                self.voice.entered,
                crate::delu_face::Coat::Mono {
                    ink: c(Token::Ink),
                    through: c(Token::Raised),
                },
                window,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight(650.))
                                    .child(title.to_owned()),
                            )
                            .children(clock.map(|t| {
                                div()
                                    .font_family(crate::theme::MONO_FONT)
                                    .text_size(px(12.))
                                    .text_color(c(Token::Ink2))
                                    .child(t)
                            })),
                    )
                    .children(
                        sub.map(|s| div().text_size(px(13.)).text_color(c(Token::Ink2)).child(s)),
                    ),
            )
            .child(mono(right))
    }

    fn voice_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let surface = self.voice.surface.clone();
        let pad = |d: gpui::Div| d.p(px(16.)).flex().flex_col().gap(px(12.));
        match surface {
            Surface::Listening => self.voice_listening(window, cx),
            Surface::Transcribing => {
                let words = self.voice.session.settled_text();
                pad(div())
                    .child(self.voice_header("Finishing\u{2026}", None, Held::Reading, window))
                    .child(live_words(&words, "", &self.voice.live_scroll))
                    .into_any_element()
            }
            Surface::Card => self.voice_card(window, cx),
            Surface::Consent => {
                let maker = crate::voice::Maker::current();
                pad(div())
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(40.))
                                    .rounded(px(10.))
                                    .bg(c(Token::Paper3))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(crate::design::icon("arrow-up", 20., c(Token::Ink2))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(19.))
                                            .line_height(px(24.))
                                            .font_weight(FontWeight(700.))
                                            .child(maker.heading()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .line_height(px(20.25))
                                            .text_color(c(Token::Ink2))
                                            .child(maker.body()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c(Token::Rule))
                            .bg(c(Token::Paper2))
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.5))
                            .line_height(px(16.1))
                            .text_color(c(Token::Ink3))
                            .child(maker.path()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                crate::design::Button::primary("voice-consent-yes")
                                    .label(maker.primary())
                                    .kbd("\u{21b5}")
                                    .on_click(cx.listener(|w, _, window, cx| {
                                        w.voice_consent(true, window, cx)
                                    })),
                            )
                            .child(
                                crate::design::Button::outline("voice-consent-no")
                                    .label("Not now")
                                    .on_click(cx.listener(|w, _, _, cx| w.voice_dismiss(cx))),
                            ),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.))
                            .line_height(px(15.4))
                            .text_color(c(Token::Ink3))
                            .child(maker.remembered()),
                    )
                    .into_any_element()
            }
            Surface::Failed(why) => pad(div())
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(12.))
                        // something Delu tried went wrong: its worried face, one colour like the
                        // other voice surfaces, beside the sentence that says what
                        .child(crate::delu_face::held(
                            28.,
                            Held::Worried,
                            self.voice.entered,
                            crate::delu_face::Coat::Mono {
                                ink: c(Token::Ink),
                                through: c(Token::Raised),
                            },
                            window,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pt(px(4.))
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .child(why),
                        ),
                )
                .child(
                    div().flex().gap(px(8.)).child(
                        crate::design::Button::outline("voice-failed-close")
                            .label("Close")
                            .kbd("esc")
                            .on_click(cx.listener(|w, _, _, cx| w.voice_dismiss(cx))),
                    ),
                )
                .into_any_element(),
            Surface::Unfiled => self.voice_unfiled(window, cx),
            Surface::Closed => div().into_any_element(),
        }
    }

    fn voice_listening(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let v = &self.voice;
        let heard = v.heard() && !v.paused();
        let pose = if heard { Held::Listening } else { Held::Hush };
        let paused = v.paused();
        let pose = if paused { Held::Paused } else { pose };
        let rail = (crate::delu_mobile::env(cx).layout == crate::delu_mobile::Layout::Compact
            && (v.hold_from.is_some() || v.locked))
            .then(|| hold_rail(v.slide, v.locked));
        let can_pause = self.voice_can_pause();
        let words = v.session.settled_text();
        let partial = v.session.partial().to_owned();
        let head = self.voice_header(
            if paused { "Paused" } else { "Listening" },
            None,
            pose,
            window,
        );
        let v = &self.voice;
        let ink = c(Token::Ink);
        div()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(head)
            .child(strokes(v.session.level(), heard))
            .child(live_words(&words, &partial, &self.voice.live_scroll))
            .children(rail)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("voice-stop")
                            .h(px(32.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(8.))
                            .bg(ink)
                            .text_color(c(Token::Paper))
                            .text_size(px(13.5))
                            .font_weight(FontWeight(600.))
                            .cursor_pointer()
                            .child(div().size(px(9.)).rounded(px(1.5)).bg(c(Token::Paper)))
                            .child("Stop")
                            .child(kbd(
                                crate::shortcuts::keys("\u{2318}\u{21e7}M"),
                                c(Token::Paper3),
                            ))
                            .on_click(cx.listener(|w, _, _, cx| w.voice_stop(cx))),
                    )
                    .children(can_pause.then(|| {
                        div()
                            .id("voice-pause")
                            .h(px(32.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(c(Token::Rule2))
                            .text_size(px(13.5))
                            .text_color(c(Token::Ink2))
                            .cursor_pointer()
                            .hover(|s| s.bg(c(Token::Paper3)))
                            .child(crate::design::icon(
                                if paused { "dl-play" } else { "dl-pause" },
                                14.,
                                c(Token::Ink2),
                            ))
                            .child(if paused { "Resume" } else { "Pause" })
                            .on_click(cx.listener(move |w, _, _, cx| {
                                if w.voice.paused() {
                                    w.voice_resume(cx)
                                } else {
                                    w.voice_pause(cx)
                                }
                            }))
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("voice-cancel")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(13.5))
                            .text_color(c(Token::Ink2))
                            .cursor_pointer()
                            .child("Cancel")
                            .child(kbd("esc", c(Token::Ink3)))
                            .on_click(cx.listener(|w, _, _, cx| w.voice_dismiss(cx))),
                    ),
            )
            .into_any_element()
    }

    fn voice_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(sug) = self.voice.session.suggestion().cloned() else {
            return div().into_any_element();
        };
        let band = sug.band;
        let t = self.voice.session.transcript().cloned();
        let (title, sub, pose) = match band {
            Band::Sure => (
                "Where should this go?",
                "It continues a note you've written.",
                Held::Reading,
            ),
            Band::Likely => (
                "Where should this go?",
                "Likely one of these.",
                Held::Reading,
            ),
            Band::Unsure => (
                "Where should this go?",
                "Not sure where this goes.",
                Held::Unsure,
            ),
            _ => (
                "Where should this go?",
                "This sounds like a new topic.",
                Held::Reading,
            ),
        };
        let head = self.voice_header(title, Some(sub.to_owned()), pose, window);
        let card = &self.voice.card;
        let sel = card.selected;
        let mut col = div().p(px(16.)).flex().flex_col().gap(px(12.)).child(head);

        if card.picker {
            col = col.child(self.voice_picker(&sug.options, cx));
        } else {
            col =
                match band {
                    Band::Sure => {
                        col.children(self.voice_row(&sug.options, 0, sel == Some(0), true, cx))
                    }
                    Band::Likely => col.children(
                        (0..sug
                            .options
                            .iter()
                            .filter(|o| matches!(o.target, Target::Note(_)))
                            .count()
                            .min(3))
                            .filter_map(|i| {
                                self.voice_row(&sug.options, i, sel == Some(i), false, cx)
                            }),
                    ),
                    Band::Unsure => {
                        let specials = sug
                            .options
                            .iter()
                            .enumerate()
                            .filter(|(_, o)| !matches!(o.target, Target::Note(_)));
                        let notes = sug
                            .options
                            .iter()
                            .enumerate()
                            .filter(|(_, o)| matches!(o.target, Target::Note(_)))
                            .take(3);
                        let sp: Vec<usize> = specials.map(|(i, _)| i).collect();
                        let nt: Vec<usize> = notes.map(|(i, _)| i).collect();
                        col.children(sp.into_iter().filter_map(|i| {
                            self.voice_row(&sug.options, i, sel == Some(i), false, cx)
                        }))
                        .child(mono("or maybe"))
                        .children(nt.into_iter().filter_map(|i| {
                            self.voice_row(&sug.options, i, sel == Some(i), false, cx)
                        }))
                    }
                    _ => {
                        let new_ix = sug
                            .options
                            .iter()
                            .position(|o| o.target == Target::NewNote)
                            .unwrap_or(0);
                        let alts: Vec<usize> = sug
                            .options
                            .iter()
                            .enumerate()
                            .filter(|(_, o)| matches!(o.target, Target::Note(_)))
                            .map(|(i, _)| i)
                            .take(2)
                            .collect();
                        col.child(self.voice_title_block(new_ix == sel.unwrap_or(usize::MAX), cx))
                            .children(alts.into_iter().filter_map(|i| {
                                self.voice_row(&sug.options, i, sel == Some(i), false, cx)
                            }))
                    }
                };
            // the spot and the preview, for a note that is taken
            let note_taken = sel
                .and_then(|i| sug.options.get(i))
                .is_some_and(|o| matches!(o.target, Target::Note(_)));
            if note_taken {
                col =
                    col.child(self.voice_spot_and_preview(t.as_ref().map_or("", |t| t.text()), cx));
            } else if let Some(t) = t.as_ref() {
                col = col.child(preview_box(t.text()));
            }
        }
        // actions
        let can = sel.is_some();
        let new_note = sel
            .and_then(|i| sug.options.get(i))
            .is_some_and(|o| o.target == Target::NewNote);
        let label = if new_note {
            "Create note"
        } else {
            "Put it here"
        };
        let ink3 = c(Token::Ink3);
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    crate::design::Button::primary("voice-put")
                        .label(label)
                        .kbd("\u{21b5}")
                        .disabled(!can)
                        .on_click(cx.listener(|w, _, window, cx| w.voice_put_here(window, cx))),
                )
                .child(
                    crate::design::Button::outline("voice-else")
                        .label("Somewhere else")
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.voice.card.picker = !w.voice.card.picker;
                            w.voice.card.touched = true;
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("voice-later")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(13.5))
                        .text_color(c(Token::Ink2))
                        .cursor_pointer()
                        .child("Not now")
                        .child(kbd("esc", ink3))
                        .on_click(cx.listener(|w, _, _, cx| w.voice_dismiss(cx))),
                ),
        );
        col.child(
            div()
                .border_t_1()
                .border_color(c(Token::Rule))
                .pt(px(8.))
                .flex()
                .justify_between()
                .child(mono(if sug.with_model {
                    "suggested with your model"
                } else {
                    "suggested on this device"
                }))
                .child(mono("not in any note yet")),
        )
        .into_any_element()
    }

    /// One option as a row: the title, its folder in mono and the reason in the person's own words.
    fn voice_row(
        &self,
        options: &[ScoredOption],
        i: usize,
        selected: bool,
        chevron: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let o = options.get(i)?;
        let (name, sub) = match &o.target {
            Target::Note(_) => (
                o.title.clone(),
                if o.folder.is_empty() {
                    String::new()
                } else {
                    format!("{}/", o.folder)
                },
            ),
            Target::NewNote => (
                "New note".to_owned(),
                "Title comes from your first words.".to_owned(),
            ),
            _ => ("Inbox".to_owned(), "Inbox.md, sort it later".to_owned()),
        };
        let reason = o.evidence.as_ref().map(|p| {
            crate::delu_reader::own::plain(&p.text)
                .chars()
                .take(110)
                .collect::<String>()
        });
        Some(
            div()
                .id(("voice-row", i))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(if selected {
                    c(Token::Rule3)
                } else {
                    c(Token::Rule2)
                })
                .bg(if selected {
                    c(Token::Paper3)
                } else {
                    c(Token::Raised)
                })
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(crate::design::icon(
                    match o.target {
                        Target::Inbox => "inbox",
                        _ => "file",
                    },
                    16.,
                    c(Token::Ink2),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight(600.))
                                .truncate()
                                .child(name),
                        )
                        .child(
                            div()
                                .font_family(crate::theme::MONO_FONT)
                                .text_size(px(11.5))
                                .text_color(c(Token::Ink3))
                                .truncate()
                                .child(sub),
                        )
                        .children(reason.filter(|_| !chevron || true).map(|r| {
                            div()
                                .mt(px(4.))
                                .font_family(crate::theme::PROSE_FONT)
                                .text_size(px(13.5))
                                .text_color(c(Token::Ink2))
                                .child(format!("matches \u{201c}{r}\u{201d}"))
                        })),
                )
                .children(chevron.then(|| crate::design::icon("dl-chev-d", 16., c(Token::Ink3))))
                .on_click(cx.listener(move |w, _, _, cx| {
                    if chevron {
                        w.voice.card.picker = true;
                        w.voice.card.touched = true;
                        cx.notify();
                    } else {
                        w.voice_choose(Some(i), cx);
                    }
                }))
                .into_any_element(),
        )
    }

    /// The new note's title: an editable field that starts as the first words, and under it Delu's
    /// suggestion in the sans face inside a dashed "proposed" outline (spec §7.5, design/voice/title-states.png).
    fn voice_title_block(&self, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let card = &self.voice.card;
        let taken = card.title_state == super::TitleState::Taken;
        let own = card.title != card.first_words;
        let row: Option<AnyElement> = match card.title_state {
            super::TitleState::Idle => None,
            super::TitleState::Thinking => Some(
                div()
                    .min_h(px(40.))
                    .flex()
                    .items_center()
                    .child(mono("Thinking of a title\u{2026}"))
                    .into_any_element(),
            ),
            super::TitleState::Proposed => card.proposal.as_ref().map(|p| {
                div()
                    .min_h(px(40.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(c(Token::Ink4))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::design::icon("glasses", 14., c(Token::Ink3)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(mono("Delu suggests"))
                            .child(
                                div()
                                    .font_family(crate::theme::ui_family())
                                    .font_weight(FontWeight(500.))
                                    .text_size(px(14.5))
                                    .text_color(c(Token::Ink2))
                                    .child(p.text().to_owned()),
                            ),
                    )
                    .child(
                        crate::design::Button::outline("voice-use-title")
                            .label("Use it")
                            .kbd("A")
                            .on_click(cx.listener(|w, _, _, cx| w.voice_use_title(cx))),
                    )
                    .into_any_element()
            }),
            super::TitleState::Taken => Some(
                div()
                    .min_h(px(40.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(mono("Delu's suggestion, taken by you \u{b7}"))
                    .child(
                        div()
                            .id("voice-undo-title")
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(c(Token::Ink2))
                            .underline()
                            .cursor_pointer()
                            .child("Undo")
                            .on_click(cx.listener(|w, _, _, cx| w.voice_undo_title(cx))),
                    )
                    .into_any_element(),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .id("voice-title-box")
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if selected || taken {
                        c(Token::Rule3)
                    } else {
                        c(Token::Rule2)
                    })
                    .bg(c(Token::Raised))
                    .font_weight(FontWeight(600.))
                    .children(self.voice.title_field.clone()),
            )
            .children(row)
            .child(mono(if own {
                "Your own words"
            } else {
                "Your first words"
            }))
            .into_any_element()
    }

    fn voice_spot_and_preview(&self, said: &str, cx: &mut Context<Self>) -> AnyElement {
        let card = &self.voice.card;
        let label = card
            .spots
            .get(card.spot)
            .map_or("at the end".to_owned(), |s| s.label.clone());
        let many = card.spots.len() > 1;
        let (before, after) = card.around.clone();
        let cut = |s: String| -> String {
            let one: String = s.chars().take(90).collect();
            if s.chars().count() > 90 {
                format!("{one}\u{2026}")
            } else {
                one
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .text_color(c(Token::Ink2))
                    .child(crate::design::icon("dl-list", 16., c(Token::Ink3)))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(
                        div()
                            .id("voice-show")
                            .font_weight(FontWeight(600.))
                            .cursor_pointer()
                            .child("Show in note")
                            .on_click(
                                cx.listener(|w, _, window, cx| w.voice_show_in_note(window, cx)),
                            ),
                    )
                    .children(many.then(|| {
                        div()
                            .id("voice-next-spot")
                            .aria_label("Next place")
                            .cursor_pointer()
                            .child(crate::design::icon("dl-refresh", 16., c(Token::Ink3)))
                            .on_click(cx.listener(|w, _, _, cx| {
                                let n = w.voice.card.spots.len().max(1);
                                w.voice.card.spot = (w.voice.card.spot + 1) % n;
                                w.voice_refresh_around();
                                cx.notify();
                            }))
                    })),
            )
            .children((!before.is_empty()).then(|| context_line(cut(before))))
            .child(preview_box(said))
            .children((!after.is_empty()).then(|| context_line(cut(after))))
            .into_any_element()
    }

    /// "Somewhere else": a search over every note, then the suggestions, New note and Inbox.
    fn voice_picker(&self, options: &[ScoredOption], cx: &mut Context<Self>) -> AnyElement {
        let query = self
            .voice
            .search_field
            .as_ref()
            .map(|f| f.read(cx).text.clone())
            .unwrap_or_default();
        let hits = self.voice_search_hits(&query);
        let searching = !query.trim().is_empty();
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(mono("Somewhere else"))
            .child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(c(Token::Rule3))
                    .bg(c(Token::Raised))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::design::icon("dl-search", 16., c(Token::Ink3)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .children(self.voice.search_field.clone()),
                    ),
            );
        if searching {
            if hits.is_empty() {
                col = col.child(mono("no note matches"));
            }
            col = col.children(hits.into_iter().enumerate().map(|(i, hit)| {
                let (name, sub) = (hit.1.clone(), hit.2.clone());
                div()
                    .id(("voice-hit", i))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Raised))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(Token::Paper3)))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(crate::design::icon("file", 16., c(Token::Ink2)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight(600.))
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .font_family(crate::theme::MONO_FONT)
                                    .text_size(px(11.5))
                                    .text_color(c(Token::Ink3))
                                    .truncate()
                                    .child(if sub.is_empty() {
                                        String::new()
                                    } else {
                                        format!("{sub}/")
                                    }),
                            ),
                    )
                    .on_click(cx.listener(move |w, _, _, cx| w.voice_pick_note(hit.clone(), cx)))
            }));
            return col.into_any_element();
        }
        // Other suggestions first (a few, so the card stays short), then New note and Inbox, which
        // are always offered whatever the band (spec §7.1). Inbox ranks last, so it must never be
        // left to fall off the end of a long list.
        let notes = (0..options.len())
            .filter(|&i| matches!(options[i].target, Target::Note(_)))
            .take(4);
        let specials = [Target::NewNote, Target::Inbox]
            .into_iter()
            .filter_map(|t| options.iter().position(|o| o.target == t));
        let order: Vec<usize> = notes.chain(specials).collect();
        col.children(order.into_iter().filter_map(|i| {
            let sel = self.voice.card.selected == Some(i);
            self.voice_row(options, i, sel, false, cx).map(|el| {
                div()
                    .on_mouse_up(
                        gpui::MouseButton::Left,
                        cx.listener(|w, _, _, cx| {
                            w.voice.card.picker = false;
                            cx.notify();
                        }),
                    )
                    .child(el)
            })
        }))
        .into_any_element()
    }

    fn voice_unfiled(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let head = self.voice_header(
            "Unfiled",
            Some(format!(
                "{} not in any note yet",
                crate::plural::counted(self.voice.unfiled.len(), "voice note")
            )),
            Held::Paused,
            window,
        );
        let rows: Vec<_> = self
            .voice
            .unfiled
            .iter()
            .enumerate()
            .map(|(i, (_, first))| {
                div()
                    .id(("voice-unfiled", i))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .font_family(crate::theme::PROSE_FONT)
                    .text_size(px(14.))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(Token::Paper3)))
                    .child(first.clone())
                    .on_click(cx.listener(move |w, _, _, cx| w.voice_open_unfiled(i, cx)))
            })
            .collect();
        div()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .children(rows)
            .into_any_element()
    }
}

fn context_line(text: String) -> gpui::Div {
    div()
        .px(px(12.))
        .font_family(crate::theme::PROSE_FONT)
        .text_size(px(13.5))
        .line_height(px(19.))
        .text_color(c(Token::Ink3))
        .child(text)
}

/// The voice note as it will land: serif, in a dashed outline (not yet in the note).
fn preview_box(said: &str) -> gpui::Div {
    let cut: String = said.chars().take(420).collect();
    let cut = if said.chars().count() > 420 {
        format!("{cut}\u{2026}")
    } else {
        cut
    };
    div()
        .px(px(12.))
        .py(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_dashed()
        .border_color(c(Token::Ink4))
        .font_family(crate::theme::PROSE_FONT)
        .text_size(px(15.))
        .line_height(px(22.))
        .child(cut)
}

/// The live words: settled ink, unsettled grey (design/motion.md M3).
fn live_words(
    settled: &str,
    partial: &str,
    scroll: &gpui::ScrollHandle,
) -> gpui::Stateful<gpui::Div> {
    // a box of five lines whatever has been said (design/mockup-voice.html, `.vn-live.is-clip`): the
    // words scroll inside it, newest at the bottom, so Stop, Pause and Cancel stay where they are
    scroll.scroll_to_bottom();
    let mut d = div()
        .id("voice-live")
        .font_family(crate::theme::PROSE_FONT)
        .text_size(px(16.5))
        .line_height(px(24.))
        .h(px(120.))
        .overflow_y_scroll()
        .track_scroll(scroll);
    if settled.is_empty() && partial.is_empty() {
        return d
            .text_color(c(Token::Ink3))
            .child("Say what you're thinking\u{2026}");
    }
    d = d.child(div().text_color(c(Token::Ink)).child(settled.to_owned()));
    if !partial.is_empty() {
        d = d.child(div().text_color(c(Token::Ink3)).child(partial.to_owned()));
    }
    d
}

impl Workspace {
    /// A key the voice surface answers: Esc, ↩, 1 to 3 and "a". The window's root asks first (also
    /// when the caret is in the note, where the editor would take Esc, ↩ and digits), so an open
    /// voice surface always has them. False: not ours.
    pub(crate) fn voice_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.voice.open() || self.voice_typing(window, cx) {
            return false;
        }
        // another text field (the sidebar search, a settings filter) keeps its own keys
        let ours = window.focused(cx).is_none()
            || self
                .voice
                .scope
                .as_ref()
                .is_some_and(|s| s.handle.contains_focused(window, cx))
            || self
                .editor
                .as_ref()
                .is_some_and(|e| e.read(cx).focus.is_focused(window));
        if !ours {
            return false;
        }
        match key {
            "a" if self.voice.surface == Surface::Card
                && self.voice.card.title_state == super::TitleState::Proposed =>
            {
                self.voice_use_title(cx)
            }
            "escape" => self.voice_dismiss(cx),
            "enter" => match self.voice.surface {
                Surface::Card if self.voice.card.selected.is_some() => {
                    self.voice_put_here(window, cx)
                }
                Surface::Listening => self.voice_stop(cx),
                Surface::Consent => self.voice_consent(true, window, cx),
                _ => return false,
            },
            d @ ("1" | "2" | "3") if self.voice.surface == Surface::Card => {
                let n: usize = d.parse().unwrap_or(1);
                self.voice_pick_row(n - 1, cx);
            }
            _ => return false,
        }
        true
    }

    /// The consent sheet's answer.
    pub(crate) fn voice_consent(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !yes {
            self.voice_dismiss(cx);
            return;
        }
        self.set_pref(|p| p.voice.cloud_consent = true, cx);
        self.voice_start(window, cx);
    }

    /// 1, 2, 3 pick a row (Likely and Unsure).
    pub(crate) fn voice_pick_row(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(s) = self.voice.session.suggestion() else {
            return;
        };
        let notes: Vec<usize> = s
            .options
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o.target, Target::Note(_)))
            .map(|(i, _)| i)
            .collect();
        if let Some(i) = notes.get(n).copied() {
            self.voice_choose(Some(i), cx);
        }
    }

    /// "Show in note": the note opens, the card stays.
    pub(crate) fn voice_show_in_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rel = self
            .voice
            .card
            .selected
            .and_then(|i| {
                self.voice
                    .session
                    .suggestion()
                    .and_then(|s| s.options.get(i))
            })
            .and_then(|o| match &o.target {
                Target::Note(k) => Some(k.as_str().to_owned()),
                _ => None,
            });
        if let Some(row) = rel.and_then(|r| {
            self.entries
                .iter()
                .find(|e| e.meta.rel == r)
                .map(crate::store::Entry::key)
        }) {
            self.open_key(&row, window, cx);
        }
    }

    /// Opens the Unfiled list.
    pub(crate) fn voice_show_unfiled(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.voice_root() else {
            return;
        };
        self.voice.unfiled = super::store::unfiled(&root);
        self.voice.surface = Surface::Unfiled;
        self.voice.entered = Some(crate::clock::now());
        cx.notify();
    }
}
