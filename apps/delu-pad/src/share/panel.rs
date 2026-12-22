//! A note's Share panel: a centred dialog, a bottom sheet on a phone.

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::{now_ms, sharing, words};
use crate::app::Workspace;
use crate::design::{Button, ButtonSize, Segment, Segmented, color};
use crate::note_sheet::{SheetIds, bottom_sheet};

/// The panel while it is open.
#[derive(Debug, Clone)]
pub(crate) struct SharePanel {
    pub(crate) entry: String,
    /// How long a new link lasts; none, until stopped.
    pub(crate) days: Option<u32>,
    pub(crate) error: Option<String>,
    /// Why this note cannot have a link, as found when the panel opened.
    why_not: Option<&'static str>,
    /// What the page would hold. None while it is worked out.
    holds: Option<Holds>,
}

/// What a new link would hold.
#[derive(Debug, Clone, Default)]
struct Holds {
    pictures: usize,
    unread: Vec<String>,
    web: usize,
}

const WARNING: &str = "Anyone with the link sees this note, including what you write from now on.";

const DAYS: [(Option<u32>, &str, &str); 4] = [
    (None, "share-until-stopped", "Until I stop"),
    (Some(1), "share-one-day", "1 day"),
    (Some(7), "share-seven-days", "7 days"),
    (Some(30), "share-thirty-days", "30 days"),
];

impl Workspace {
    /// Share link…, for the open note.
    pub(crate) fn open_share_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.doc_menu = false;
        self.doc_sub = None;
        // The panel and the link are of what is on disk.
        self.flush(cx);
        let Some(entry) = self.current.clone() else {
            return;
        };
        self.share_panel = Some(SharePanel {
            entry: entry.clone(),
            days: None,
            error: None,
            why_not: self.share_why_not(&entry),
            holds: None,
        });
        window.focus(&self.focus, cx);
        cx.notify();
        sharing(cx).read(cx).ask_keychain_again();
        if let Some(kept) = self.share_link_of(&entry, cx) {
            // Coming to look is a good moment to try what waits.
            if kept.pending {
                self.share_send(kept.shared.link, cx);
            }
            return;
        }
        let Some(root) = self
            .store
            .top_of(&entry)
            .and_then(|key| self.store.top_path(&key))
        else {
            return;
        };
        let Ok(doc) = self.store.load(&entry) else {
            return;
        };
        let holds = cx.background_spawn(async move {
            crate::html::share_page(&doc, &root).ok().map(|out| Holds {
                pictures: out.page.pictures.len(),
                unread: out.unread,
                web: out.web,
            })
        });
        cx.spawn(async move |this, cx| {
            let holds = holds.await;
            let _ = this.update(cx, |w, cx| {
                if let Some(panel) = w.share_panel.as_mut().filter(|p| p.entry == entry) {
                    panel.holds = holds;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether the header shows the link mark for `entry`.
    pub(crate) fn share_marked(&self, entry: &str, cx: &mut Context<Self>) -> bool {
        self.share_shown(entry, cx).is_some()
    }

    pub(crate) fn close_share_panel(&mut self, cx: &mut Context<Self>) {
        if self.share_panel.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn render_share_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.share_panel.clone()?;
        let compact = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        let body = self.share_body(&panel, compact, cx);
        if compact {
            return Some(bottom_sheet(
                SheetIds {
                    sheet: "share-panel",
                    close: "share-panel-close",
                    mask: "share-panel-mask",
                },
                "Share link".into(),
                vec![body],
                Workspace::close_share_panel,
                false,
                window,
                cx,
            ));
        }
        let ws = cx.entity().downgrade();
        let close = cx.listener(|w, _, _, cx| w.close_share_panel(cx));
        let modal = crate::design::Dialog::new("share-panel")
            .keys(
                &self.dialog_focus,
                move |_, cx| {
                    let _ = ws.update(cx, |w, cx| w.close_share_panel(cx));
                },
                None::<fn(&mut Window, &mut App)>,
            )
            .title("Share link")
            .w(px(480.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(close)
            .child(body);
        Some(
            deferred(
                crate::design::scrim()
                    .id("share-panel-mask")
                    .debug_selector(|| "share-panel-mask".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| w.close_share_panel(cx)),
                    )
                    .child(modal),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    fn share_body(&self, panel: &SharePanel, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let state = sharing(cx);
        let set_up = state.read(cx).server().is_some();
        let kept = self.share_shown(&panel.entry, cx);
        let body = div()
            .id("share-body")
            .debug_selector(|| "share-body".into())
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(compact, |d| d.px(px(24.)).pb(px(8.)));
        let go_to_settings = |label: &'static str, cx: &mut Context<Self>| {
            Button::primary("share-set-up")
                .label(label)
                .debug_name("share-set-up")
                .on_click(cx.listener(|w, _, _, cx| {
                    w.close_share_panel(cx);
                    w.open_settings(crate::settings::Page::Sharing, cx);
                }))
        };
        if let Some(kept) = kept {
            let now = now_ms();
            let url = state.read(cx).url(&kept.shared.link);
            let note = kept.shared.note.clone();
            let ends = match kept.shared.expires_at {
                Some(at) => format!("Ends {}.", words::day(at, now)),
                None => "Lasts until you stop it.".to_owned(),
            };
            let as_of = kept
                .shared
                .sent_at
                .map(|at| format!("Readers see your edits from {}.", words::moment(at, now)));
            let waiting = kept.wait.as_ref().map(words::waiting);
            return body
                .child(match url {
                    Some(url) => link_row(url, compact, cx),
                    None if state.read(cx).keychain_refused() => {
                        text(super::NO_KEYCHAIN).into_any_element()
                    }
                    None => div()
                        .debug_selector(|| "share-key-gone".into())
                        .child(text(words::KEY_GONE))
                        .into_any_element(),
                })
                .when_some(as_of, |d, s| d.child(text(s)))
                .when_some(waiting, |d, s| {
                    d.child(
                        div()
                            .debug_selector(|| "share-waiting".into())
                            .child(text(s)),
                    )
                })
                .child(muted(ends))
                .when(set_up, |d| d.child(muted(WARNING)))
                .child(
                    div().flex().justify_end().child(
                        Button::outline("share-stop")
                            .label("Stop sharing")
                            .debug_name("share-stop")
                            .on_click(cx.listener(move |w, _, _, cx| {
                                sharing(cx).update(cx, |s, cx| {
                                    let links: Vec<String> = s
                                        .book
                                        .live()
                                        .filter(|k| k.shared.note == note)
                                        .map(|k| k.shared.link.clone())
                                        .collect();
                                    s.stop(&links, cx);
                                });
                                w.close_share_panel(cx);
                                w.show_toast("Stopping the link", cx);
                            })),
                    ),
                )
                .into_any_element();
        }
        if !set_up {
            return body
                .child(text(
                    "Share this note with a link anyone can open. It needs your own server.",
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .child(go_to_settings("Set up", cx)),
                )
                .into_any_element();
        }
        if let Some(why) = panel.why_not {
            return body.child(text(why)).into_any_element();
        }
        let making = state.read(cx).making.contains(&panel.entry);
        let stop_waits = self.share_stop_waits(&panel.entry, cx);
        let days = panel.days;
        let pictures = panel.holds.as_ref().map_or(0, |h| h.pictures);
        // Said before the press: what goes, then what stays.
        let sent = match pictures {
            0 => "Sends the title and text.".to_owned(),
            1 => "Sends the title, text and 1 picture.".to_owned(),
            n => format!("Sends the title, text and {n} pictures."),
        };
        let unread = panel
            .holds
            .as_ref()
            .and_then(|h| match h.unread.as_slice() {
                [] => None,
                [name] => Some(format!(
                    "1 picture cannot be read (\u{201c}{name}\u{201d}). Readers see a placeholder."
                )),
                names => Some(format!(
                    "{} pictures cannot be read. Readers see a placeholder.",
                    names.len()
                )),
            });
        let web = panel.holds.as_ref().is_some_and(|h| h.web > 0);
        body.child(text(WARNING))
            .child(
                div()
                    .debug_selector(|| "share-what".into())
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(muted(sent))
                    .child(muted(
                        "Does not send comments, properties, linked notes or attached files.",
                    ))
                    .when(web, |d| {
                        d.child(muted("Pictures from the web show as a placeholder."))
                    })
                    .when_some(unread, |d, s| d.child(text(s))),
            )
            .child(muted("How long the link works"))
            .child(
                Segmented::new()
                    .named("share-days")
                    .children(DAYS.into_iter().map(|(value, id, label)| {
                        div().flex_1().debug_selector(move || id.into()).child(
                            Segment::new(id, label)
                                .selected(days == value)
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if let Some(panel) = w.share_panel.as_mut() {
                                        panel.days = value;
                                        cx.notify();
                                    }
                                })),
                        )
                    })),
            )
            .when_some(panel.error.clone(), |d, why| {
                d.child(
                    div()
                        .debug_selector(|| "share-error".into())
                        .child(text(why).text_color(color::destructive())),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(12.))
                    .when(stop_waits, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "share-old-link".into())
                                .flex_1()
                                .min_w_0()
                                .child(muted(words::OLD_LINK)),
                        )
                    })
                    .child(
                        Button::primary("share-make")
                            .label(if making {
                                "Making link\u{2026}"
                            } else {
                                "Make link"
                            })
                            .disabled(making)
                            .debug_name("share-make")
                            .on_click(cx.listener(|w, _, _, cx| w.share_make(cx))),
                    ),
            )
            .into_any_element()
    }
}

fn text(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(color::foreground())
        .child(crate::ui::ui_para(s.into()))
}

fn muted(s: impl Into<SharedString>) -> Div {
    text(s).text_color(color::muted_foreground())
}

/// The link, in the face of a path, with Copy.
fn link_row(url: String, compact: bool, cx: &mut Context<Workspace>) -> AnyElement {
    let copied = url.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .debug_selector(|| "share-url".into())
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(crate::design::R))
                .bg(color::muted())
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(12.5))
                .line_height(px(20.))
                .truncate()
                .child(url),
        )
        .child(
            Button::primary("share-copy")
                .when(!compact, |b| b.sized(ButtonSize::Sm))
                .label("Copy")
                .debug_name("share-copy")
                .on_click(cx.listener(move |w, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    w.show_toast("Link copied", cx);
                })),
        )
        .into_any_element()
}
