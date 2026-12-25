//! A note's Share panel: a centred dialog, a bottom sheet on a phone.

use delu_doc::share_extras::SharedComment;
use delu_native::OsRandomSource;
use delu_share::{Extras, Kept, LinkId, ReadingKey, Wait, seal_page};
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::send::build;
use super::{now_ms, sharing, words};
use crate::app::Workspace;
use crate::design::{Button, ButtonSize, Checkbox, Segment, Segmented, color};
use crate::note_sheet::{SheetIds, bottom_sheet};
use crate::store::EntryKey;

/// The panel while it is open.
#[derive(Debug, Clone)]
pub(crate) struct SharePanel {
    pub(crate) entry: EntryKey,
    /// How long a new link lasts; none, until stopped.
    pub(crate) days: Option<u32>,
    pub(crate) error: Option<String>,
    /// Why this note cannot have a link, as found when the panel opened.
    why_not: Option<&'static str>,
    /// The boxes before there is a link; a link keeps its own.
    pub(crate) ticks: Extras,
    /// A link's boxes as pressed, while the page with them is checked to fit.
    pressed: Option<Extras>,
    /// What a box would cover and what the page would hold. None while it is worked out.
    found: Option<Found>,
    /// How many times that was asked for, so that an older answer is dropped.
    asked: u64,
    /// The lists shown whole, by box.
    open: [bool; 3],
}

/// What the note has beside it, and what its page holds with the boxes as they are.
#[derive(Debug, Clone, Default)]
struct Found {
    pictures: usize,
    unread: Vec<String>,
    web: usize,
    /// Each thing a comment says, as it would be read.
    comments: Vec<String>,
    /// How many comments the Comments box covers, and how many stay whatever it says.
    covered: usize,
    left_out: usize,
    properties: Vec<String>,
    /// The linked notes, by library id and title.
    linked: Vec<(String, String)>,
    too_big: bool,
}

/// One of the three boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Extra {
    Comments,
    Properties,
    Linked,
}

/// How many lines a box shows of what it covers before "Show all".
const FEW: usize = 3;

const TOO_BIG: &str = "With this it is too big to share.";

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
        let Some(entry) = self.current.as_deref().map(|id| self.store.key(id)) else {
            return;
        };
        self.share_panel = Some(SharePanel {
            entry: entry.clone(),
            days: None,
            error: None,
            why_not: self.share_why_not(&entry),
            ticks: Extras::default(),
            pressed: None,
            found: None,
            asked: 0,
            open: [false; 3],
        });
        window.focus(&self.focus, cx);
        cx.notify();
        sharing(cx).read(cx).ask_keychain_again();
        let kept = self.share_link_at(&entry, cx);
        let ticks = kept.as_ref().map(|k| k.extras.clone()).unwrap_or_default();
        // Coming to look is a good moment to try what waits.
        let linked = kept.is_some();
        if let Some(kept) = kept.filter(|k| k.pending) {
            self.share_send(kept.shared.link, cx);
        }
        // Nothing is read beside a note whose panel shows no boxes.
        let set_up = sharing(cx).read(cx).server().is_some();
        if set_up && (linked || self.share_why_not(&entry).is_none()) {
            self.share_look(ticks, false, cx);
        }
    }

    /// Reads what the boxes would cover and works out the page with them at `ticks`, off the UI
    /// thread. With `apply`, a link takes `ticks` once the page is known to fit.
    fn share_look(&mut self, ticks: Extras, apply: bool, cx: &mut Context<Self>) {
        let Some(panel) = self.share_panel.as_mut() else {
            return;
        };
        panel.asked += 1;
        let (asked, entry) = (panel.asked, panel.entry.clone());
        let all = Extras {
            comments: true,
            properties: true,
            linked: Some(Vec::new()),
        };
        let note = self.entry_at(&entry).and_then(|e| self.share_note_of(e));
        let mut read = match self.share_read(&entry, note.as_deref(), &all) {
            Ok(read) => read,
            Err(wait) => {
                if apply && let Some(panel) = self.share_panel.as_mut() {
                    panel.pressed = None;
                    panel.error = Some(words::waiting(&wait));
                    cx.notify();
                }
                return;
            }
        };
        let mut found = Found {
            comments: read.beside.comments.shared.iter().flat_map(said).collect(),
            covered: read.beside.comments.shared.len(),
            left_out: read.beside.comments.left_out,
            properties: read.beside.properties(&ticks).iter().map(line).collect(),
            linked: read
                .beside
                .linked
                .iter()
                .map(|note| (note.id.clone(), note.name.clone()))
                .collect(),
            ..Found::default()
        };
        read.extras = ticks.clone();
        let task = cx.background_spawn(async move {
            if let Ok(built) = build(read) {
                found.pictures = built.draft.page.pictures.len();
                found.unread = built.unread;
                found.web = built.web;
                found.too_big = !fits(&built.draft.page);
            }
            found
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |w, cx| {
                let Some(panel) = w
                    .share_panel
                    .as_mut()
                    .filter(|p| p.entry == entry && p.asked == asked)
                else {
                    return;
                };
                if apply && found.too_big {
                    panel.pressed = None;
                    panel.error = Some(TOO_BIG.to_owned());
                    return cx.notify();
                }
                // The pictures the new tick brings: one the note already could not read is
                // not agreed to by ticking a box.
                let new: Vec<String> = panel.found.as_ref().map_or_else(Vec::new, |old| {
                    let unread = found.unread.iter().filter(|n| !old.unread.contains(n));
                    unread.cloned().collect()
                });
                panel.found = Some(found);
                if apply {
                    w.share_keep_ticks(ticks, &new, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The link of the panel's note takes `ticks` and the change goes at once. `brought` names
    /// the pictures that cannot be read and come with a new tick: each shows as a placeholder,
    /// as the panel then says.
    fn share_keep_ticks(&mut self, ticks: Extras, brought: &[String], cx: &mut Context<Self>) {
        let Some(entry) = self.share_panel.as_ref().map(|p| p.entry.clone()) else {
            return;
        };
        let Some(link) = self.share_shown(&entry, cx).map(|k| k.shared.link) else {
            return;
        };
        if let Some(panel) = self.share_panel.as_mut() {
            panel.pressed = None;
        }
        sharing(cx).update(cx, |s, cx| {
            let Some(kept) = s.book.get_mut(&link) else {
                return;
            };
            let new = brought.iter().filter(|n| !kept.agreed_unread.contains(n));
            let new: Vec<String> = new.cloned().collect();
            kept.agreed_unread.extend(new);
            kept.extras = ticks;
            kept.pending = true;
            s.changed(cx);
        });
        self.share_send(link, cx);
    }

    /// The boxes now read `ticks`. On a link a box that is emptied takes effect at once, reached
    /// server or not; one that adds waits for the page to be known to fit.
    fn share_tick(&mut self, ticks: Extras, cx: &mut Context<Self>) {
        let Some(entry) = self.share_panel.as_ref().map(|p| p.entry.clone()) else {
            return;
        };
        let kept = self.share_shown(&entry, cx);
        if let Some(panel) = self.share_panel.as_mut() {
            panel.error = None;
            panel.pressed = kept
                .as_ref()
                .filter(|k| ticks.more_than(&k.extras))
                .map(|_| ticks.clone());
        }
        match kept {
            Some(kept) if ticks.more_than(&kept.extras) => self.share_look(ticks, true, cx),
            Some(_) => {
                self.share_keep_ticks(ticks.clone(), &[], cx);
                self.share_look(ticks, false, cx);
            }
            None => {
                if let Some(panel) = self.share_panel.as_mut() {
                    panel.ticks = ticks.clone();
                }
                self.share_look(ticks, false, cx);
            }
        }
        cx.notify();
    }

    /// Whether the header shows the link mark for `entry`.
    pub(crate) fn share_marked(&self, entry: &str, cx: &mut Context<Self>) -> bool {
        self.share_shown(&self.store.key(entry), cx).is_some()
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
        let (body, foot) = self.share_body(&panel, compact, window, cx);
        // Under what scrolls: what is sent and the button that sends it stay in view.
        let foot = foot.map(|foot| {
            foot.flex_none()
                .flex()
                .flex_col()
                .gap(px(12.))
                .pt(px(12.))
                .border_t_1()
                .border_color(crate::design::color::border())
                .when(compact, |d| d.px(px(24.)).pb(px(8.)))
        });
        if compact {
            return Some(bottom_sheet(
                SheetIds {
                    sheet: "share-panel",
                    close: "share-panel-close",
                    mask: "share-panel-mask",
                },
                "Share link".into(),
                std::iter::once(body)
                    .chain(foot.map(IntoElement::into_any_element))
                    .collect(),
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
            .child(body)
            .when_some(foot, |d, foot| d.footer(foot));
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

    fn share_body(
        &self,
        panel: &SharePanel,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<Div>) {
        let state = sharing(cx);
        let set_up = state.read(cx).server().is_some();
        let kept = self.share_shown(&panel.entry, cx);
        let body = div()
            .id("share-body")
            .debug_selector(|| "share-body".into())
            .min_h_0()
            .overflow_y_scroll()
            // Room for the focus ring of a box or a button, which the scroller would cut.
            .m(px(-crate::design::focus::RING_REACH))
            .p(px(crate::design::focus::RING_REACH))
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
            let library = kept.library.clone();
            let ends = match kept.shared.expires_at {
                Some(at) => format!("Ends {}.", words::day(at, now)),
                None => "Lasts until you stop it.".to_owned(),
            };
            let as_of = kept
                .shared
                .sent_at
                .map(|at| format!("Readers see the note as of {}.", words::moment(at, now)));
            let waiting = kept.wait.as_ref().map(words::waiting);
            // With its key gone, or refused by the server, the link takes no change from here.
            let stuck = kept.wait == Some(Wait::NotAllowed)
                || (url.is_none() && !state.read(cx).keychain_refused());
            let still = (kept.pending && !stuck)
                .then(|| words::still_seen(&kept.readers, &kept.extras, kept.wait.as_ref()))
                .flatten();
            let pressed = panel.pressed.as_ref().unwrap_or(&kept.extras);
            let boxes = self.share_boxes(panel, pressed, Some(&kept), window, cx);
            let what = what_is_sent(panel.found.as_ref(), &kept.extras);
            let body = body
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
                .when_some(still, |d, s| {
                    d.child(div().debug_selector(|| "share-still".into()).child(text(s)))
                })
                .child(muted(ends))
                .when(set_up, |d| {
                    if stuck {
                        d.child(muted(words::seen(&kept.readers)))
                    } else {
                        d.child(muted(words::warning(&kept.extras))).child(boxes)
                    }
                });
            let foot = div()
                .when(set_up && !stuck, |d| d.child(what))
                .when_some(panel.error.clone(), |d, why| d.child(error(why)))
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
                                        // A copy of the folder has its own link.
                                        .filter(|k| k.shared.note == note && k.library == library)
                                        .map(|k| k.shared.link.clone())
                                        .collect();
                                    s.stop(&links, cx);
                                });
                                w.close_share_panel(cx);
                                w.show_toast("Stopping the link", cx);
                            })),
                    ),
                );
            return (body.into_any_element(), Some(foot));
        }
        if !set_up {
            let body = body
                .child(text(
                    "Share this note with a link anyone can open. It needs your own server.",
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .child(go_to_settings("Set up", cx)),
                );
            return (body.into_any_element(), None);
        }
        if let Some(why) = panel.why_not {
            return (body.child(text(why)).into_any_element(), None);
        }
        let making = state.read(cx).making.contains(&panel.entry);
        let stop_waits = self.share_stop_waits(&panel.entry, cx);
        let days = panel.days;
        let ticks = &panel.ticks;
        let boxes = self.share_boxes(panel, ticks, None, window, cx);
        let what = what_is_sent(panel.found.as_ref(), ticks);
        let found = panel.found.as_ref();
        // Ticked boxes go only once their page is known to fit.
        let waits = ticks.any() && found.is_none_or(|f| f.too_big);
        let too_big = found.is_some_and(|f| f.too_big) && ticks.any();
        let body = body.child(text(words::warning(ticks))).child(boxes);
        let foot = div()
            .child(what)
            .when(too_big, |d| d.child(error(TOO_BIG.to_owned())))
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
            .when_some(panel.error.clone(), |d, why| d.child(error(why)))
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
                            .disabled(making || waits)
                            .debug_name("share-make")
                            .on_click(cx.listener(|w, _, _, cx| w.share_make(cx))),
                    ),
            );
        (body.into_any_element(), Some(foot))
    }

    /// The three boxes, each with what it covers under it.
    fn share_boxes(
        &self,
        panel: &SharePanel,
        ticks: &Extras,
        kept: Option<&Kept>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let found = panel.found.as_ref();
        let mut column = div().flex().flex_col().gap(px(8.));
        for extra in [Extra::Comments, Extra::Properties, Extra::Linked] {
            let (on, label, id, note) = match extra {
                Extra::Comments => (ticks.comments, "Comments", "share-comments", "No comments."),
                Extra::Properties => (
                    ticks.properties,
                    "Properties",
                    "share-properties",
                    "No properties.",
                ),
                Extra::Linked => (
                    ticks.linked.is_some(),
                    "Linked notes",
                    "share-linked",
                    "No linked notes.",
                ),
            };
            let lines: Vec<String> = found.map_or_else(Vec::new, |f| match extra {
                Extra::Comments => f.comments.clone(),
                Extra::Properties => f.properties.clone(),
                // Ticked on a link, the list is what goes; the new ones are said apart.
                Extra::Linked => f
                    .linked
                    .iter()
                    .filter(|(id, _)| {
                        kept.is_none()
                            || ticks
                                .linked
                                .as_ref()
                                .is_none_or(|agreed| agreed.contains(id))
                    })
                    .map(|(_, name)| name.clone())
                    .collect(),
            });
            // A ticked box can always be emptied.
            let usable = on
                || found.is_some_and(|f| match extra {
                    Extra::Linked => !f.linked.is_empty(),
                    _ => !lines.is_empty(),
                });
            let row = div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(crate::design::R))
                // Said as a box even when greyed and with no press to give it a node.
                .role(gpui::Role::CheckBox)
                .aria_disabled(!usable)
                .child(Checkbox::new(on).disabled(!usable))
                .child(if usable { text(label) } else { muted(label) });
            let row = if usable {
                let mut next = ticks.clone();
                match extra {
                    Extra::Comments => next.comments = !on,
                    Extra::Properties => next.properties = !on,
                    // Ticked: the notes whose names stood by the box.
                    Extra::Linked => {
                        next.linked = (!on).then(|| {
                            let names = found.map_or(&[][..], |f| &f.linked[..]);
                            names.iter().map(|(id, _)| id.clone()).collect()
                        });
                    }
                }
                let row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |w, _, _, cx| w.share_tick(next.clone(), cx)));
                crate::design::focus::control(row, 6., false, false, false, window, cx)
            } else {
                row
            };
            let at = extra as usize;
            let open = panel.open[at];
            let many = lines.len() > FEW;
            let none = found.is_some() && !usable;
            let left_out = found
                .filter(|_| extra == Extra::Comments)
                .and_then(|f| words::left_out(f.left_out));
            let new: Vec<(String, String)> = match (extra, kept, &ticks.linked, found) {
                (Extra::Linked, Some(_), Some(agreed), Some(f)) => f
                    .linked
                    .iter()
                    .filter(|(id, _)| !agreed.contains(id))
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            let shown = if open { lines.len() } else { FEW };
            column =
                column.child(
                    div().flex().flex_col().gap(px(2.)).child(row).child(
                        div()
                            .pl(px(24.))
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(2.))
                            .when(none, |d| d.child(muted(note)))
                            .children(lines.into_iter().take(shown).map(|s| {
                                let line = muted(s).w_full().min_w_0();
                                if open { line } else { line.truncate() }
                            }))
                            .when(many, |d| {
                                d.child(
                                    Button::outline(("share-all", at))
                                        .sized(ButtonSize::Sm)
                                        .label(if open { "Show less" } else { "Show all" })
                                        .debug_name("share-all")
                                        .aria_label(format!(
                                            "{} {}",
                                            if open { "Show less of" } else { "Show all" },
                                            label.to_lowercase()
                                        ))
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            if let Some(panel) = w.share_panel.as_mut() {
                                                panel.open[at] = !open;
                                                cx.notify();
                                            }
                                        })),
                                )
                            })
                            .when_some(left_out, |d, s| d.child(muted(s)))
                            .when(!new.is_empty(), |d| {
                                let mut next = ticks.clone();
                                let ids = next.linked.get_or_insert_default();
                                ids.extend(new.iter().map(|(id, _)| id.clone()));
                                d.child(
                                    div()
                                        .debug_selector(|| "share-new".into())
                                        .child(text(words::new_linked(new.len()))),
                                )
                                .children(new.iter().map(|(_, name)| {
                                    muted(name.clone()).w_full().min_w_0().truncate()
                                }))
                                .child(
                                    Button::outline("share-new-add")
                                        .sized(ButtonSize::Sm)
                                        .label(if new.len() == 1 {
                                            "Share it"
                                        } else {
                                            "Share them"
                                        })
                                        .debug_name("share-new-add")
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            w.share_tick(next.clone(), cx)
                                        })),
                                )
                            }),
                    ),
                );
        }
        column.into_any_element()
    }
}

/// What goes with the boxes at `ticks`, then what stays.
fn what_is_sent(found: Option<&Found>, ticks: &Extras) -> AnyElement {
    let linked = found.map_or(0, |f| {
        let agreed = ticks.linked.iter().flatten();
        agreed
            .filter(|id| f.linked.iter().any(|(at, _)| at == *id))
            .count()
    });
    let sent = words::Sent {
        pictures: found.map_or(0, |f| f.pictures),
        comments: found.filter(|_| ticks.comments).map_or(0, |f| f.covered),
        properties: ticks.properties && found.is_some_and(|f| !f.properties.is_empty()),
        linked,
    };
    let unread = found.and_then(|f| words::unread(&f.unread));
    let web = found.is_some_and(|f| f.web > 0);
    div()
        .debug_selector(|| "share-what".into())
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(muted(words::sends(sent)))
        .child(muted(words::stays(ticks)))
        .when(web, |d| {
            d.child(muted("Pictures from the web show as a placeholder."))
        })
        .when_some(unread, |d, s| d.child(text(s)))
        .into_any_element()
}

/// Whether `page` is within what one link holds.
fn fits(page: &delu_share::Page) -> bool {
    let (Ok(link), Ok(key)) = (
        LinkId::random(&mut OsRandomSource),
        ReadingKey::random(&mut OsRandomSource),
    ) else {
        return true;
    };
    !matches!(
        seal_page(&mut OsRandomSource, &key, link, page),
        Err(delu_share::Error::TooLarge)
    )
}

/// What a comment says, a line for each side.
fn said(comment: &SharedComment) -> Vec<String> {
    comment
        .turns
        .iter()
        .enumerate()
        .map(|(i, turn)| {
            let by = if turn.by_delu { "Delu (AI)" } else { "Author" };
            let text = turn.text.join(" ").replace('\n', " ");
            if i == 0 {
                let quote = comment.quote.replace('\n', " ");
                format!("\u{201c}{quote}\u{201d} {by}: {text}")
            } else {
                format!("{by}: {text}")
            }
        })
        .collect()
}

fn line(property: &crate::html::PageProperty) -> String {
    let values: Vec<String> = property
        .values
        .iter()
        .map(|value| value.iter().map(|(words, _)| words.as_str()).collect())
        .collect();
    format!("{}: {}", property.name, values.join(", "))
}

fn error(why: String) -> Div {
    div()
        .debug_selector(|| "share-error".into())
        .child(text(why).text_color(color::destructive()))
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
