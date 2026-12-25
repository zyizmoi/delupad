//! Settings › Sharing: the server, its password and the links.

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::{Row, Sharing, now_ms, sharing, words};
use crate::app::{Confirm, Workspace};
use crate::design::{Field, FieldSize, color};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{button, group, row};

/// The two text fields, which are not saved as they are typed.
struct ShareFields {
    address: Entity<TextField>,
    password: Entity<TextField>,
    _submits: [Subscription; 2],
}

impl Global for ShareFields {}

fn ensure_fields(cx: &mut Context<Workspace>) {
    if cx.has_global::<ShareFields>() {
        return;
    }
    let make = |hint: &'static str, masked: bool, cx: &mut Context<Workspace>| {
        cx.new(|cx| {
            let mut field = TextField::new(hint, cx);
            field.mono = true;
            field.size = 12.5;
            field.line_height = 18.;
            // A password draws as dots only.
            field.masked = masked;
            field
        })
    };
    let address = make("https://notes.example.com", false, cx);
    let password = make("Publish password", true, cx);
    let submits = [&address, &password].map(|field| {
        cx.subscribe(field, |w, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submit) {
                w.share_save_server(cx);
            }
        })
    });
    cx.set_global(ShareFields {
        address,
        password,
        _submits: submits,
    });
}

fn field(id: &'static str, text: &Entity<TextField>) -> impl IntoElement {
    Field::new(id)
        .sized(FieldSize::Sm)
        .w(px(260.))
        .max_w_full()
        .child(div().flex_1().min_w_0().child(text.clone()))
}

fn note(s: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(18.))
        .child(crate::ui::ui_para(s.into()))
}

/// One link as the page shows it.
pub(crate) struct Line {
    link: String,
    title: String,
    pub(crate) said: String,
    stopping: bool,
}

impl Workspace {
    /// Forgets what was typed and listed: the page asks the server again.
    pub(crate) fn share_page_opened(&mut self, cx: &mut Context<Self>) {
        if let Some(fields) = cx.try_global::<ShareFields>() {
            let password = fields.password.clone();
            password.update(cx, |f, cx| f.set_text("", cx));
        }
        sharing(cx).update(cx, |s, cx| {
            s.ask_keychain_again();
            if !s.settings.busy {
                s.settings = Default::default();
                cx.notify();
            }
        });
    }

    fn share_save_server(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = cx.try_global::<ShareFields>() else {
            return;
        };
        let (address, password) = (fields.address.clone(), fields.password.clone());
        let state = sharing(cx);
        let typed = match &state.read(cx).book.server {
            Some(server) => server.clone(),
            None => address.read(cx).text.trim().to_owned(),
        };
        let given = password.read(cx).text.trim().to_owned();
        password.update(cx, |f, cx| f.set_text("", cx));
        state.update(cx, |s, cx| s.set_server(&typed, given, cx));
    }

    /// Remove server: asks first while links are live on it.
    fn share_ask_remove(&mut self, cx: &mut Context<Self>) {
        let state = sharing(cx);
        let live = state.read(cx).link_count();
        if live == 0 {
            state.update(cx, |s, cx| s.remove_server(cx));
        } else {
            self.confirm = Some(Confirm::RemoveShareServer {
                live,
                unreachable: false,
                asked: Vec::new(),
            });
        }
        cx.notify();
    }

    /// Forgets the server, leaving its links as they are: also `asked`, which a stop could not
    /// reach.
    pub(crate) fn share_remove_server(&mut self, asked: &[String], cx: &mut Context<Self>) {
        sharing(cx).update(cx, |s, cx| {
            s.keep_live(asked, cx);
            s.remove_server(cx);
        });
    }

    pub(crate) fn share_stop_all(&mut self, cx: &mut Context<Self>) {
        sharing(cx).update(cx, |s, cx| s.stop_all_pressed(cx));
    }

    pub(crate) fn share_reset(&mut self, cx: &mut Context<Self>) {
        sharing(cx).update(cx, |s, cx| s.reset(cx));
    }

    /// Stops the server's links, then removes it. When it does not answer, asks again.
    pub(crate) fn share_stop_and_remove(&mut self, live: usize, cx: &mut Context<Self>) {
        let state = sharing(cx);
        let asked: Vec<String> = state
            .read(cx)
            .book
            .live()
            .map(|k| k.shared.link.clone())
            .collect();
        let stopped = state.update(cx, |s, cx| {
            s.settings.busy = true;
            s.stop_all(cx)
        });
        cx.spawn(async move |this, cx| {
            let stopped = stopped.await;
            let _ = this.update(cx, |w, cx| {
                sharing(cx).update(cx, |s, cx| {
                    s.settings.busy = false;
                    if stopped.is_ok() {
                        s.remove_server(cx);
                    }
                    cx.notify();
                });
                if stopped.is_err() {
                    w.confirm = Some(Confirm::RemoveShareServer {
                        live,
                        unreachable: true,
                        asked,
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the Reset sheet says before the press: also which stops it would strand.
    pub(crate) fn share_reset_says(&self, cx: &mut Context<Self>) -> String {
        const SAYS: &str =
            "Every link on this server stops, and a new sharing key is made. You cannot undo it.";
        match sharing(cx).read(cx).stops_elsewhere() {
            0 => SAYS.to_owned(),
            1 => format!(
                "{SAYS} 1 link is still waiting to stop. After a reset it can only be stopped by \
                 adding its server again."
            ),
            n => format!(
                "{SAYS} {n} links are still waiting to stop. After a reset they can only be \
                 stopped by adding their server again."
            ),
        }
    }

    pub(crate) fn share_lines(&self, s: &Sharing) -> Vec<Line> {
        let now = now_ms();
        let server = s.book.server.as_deref();
        let title_here = |kept: &delu_share::Kept| {
            self.share_home(kept)
                .map(|e| crate::settings::display_title(&e.title))
        };
        let ends = |at: Option<i64>| match at {
            Some(at) => format!("ends {}", words::day(at, now)),
            None => "until you stop it".to_owned(),
        };
        let said = |updated: Option<i64>, expires: Option<i64>| match updated {
            Some(at) => format!("Updated {} \u{b7} {}", words::day(at, now), ends(expires)),
            None => ends(expires),
        };
        let listed: &[Row] = s.settings.listed.as_deref().unwrap_or_default();
        let mut lines: Vec<Line> = listed
            .iter()
            .filter(|row| !s.book.links.iter().any(|k| k.shared.link == row.link))
            .map(|row| Line {
                link: row.link.clone(),
                title: row
                    .title
                    .clone()
                    .unwrap_or_else(|| "A link made on another device".to_owned()),
                said: said(row.updated_at, row.expires_at),
                stopping: false,
            })
            .collect();
        for kept in &s.book.links {
            // A link that was never confirmed is not shown while it is cleared away.
            let shown = if kept.stopping {
                kept.shared.sent_at.is_some()
            } else {
                server == Some(kept.server.as_str())
            };
            if !shown {
                continue;
            }
            let on_server = listed.iter().find(|row| row.link == kept.shared.link);
            let title = title_here(kept)
                .or_else(|| on_server.and_then(|row| row.title.clone()))
                .unwrap_or_else(|| "A note that is not here".to_owned());
            let said = if kept.stopping && server == Some(kept.server.as_str()) {
                "Stopping: the server has not answered yet.".to_owned()
            } else if kept.stopping {
                format!(
                    "This link may still work. Add {} again to stop it.",
                    kept.server
                )
            } else if kept.wait == Some(delu_share::Wait::NotFound) {
                "Note not found".to_owned()
            } else {
                said(kept.shared.sent_at, kept.shared.expires_at)
            };
            lines.push(Line {
                link: kept.shared.link.clone(),
                title,
                said,
                stopping: kept.stopping,
            });
        }
        lines
    }

    pub(crate) fn sharing_page(&self, cx: &mut Context<Self>) -> AnyElement {
        ensure_fields(cx);
        let state = sharing(cx);
        let (address_field, password_field) = {
            let fields = cx.global::<ShareFields>();
            (fields.address.clone(), fields.password.clone())
        };
        let s = state.read(cx);
        let server = s.book.server.clone();
        let busy = s.settings.busy;
        let error = s.settings.error.clone();
        // The list is asked for once per visit; a failure waits for the next.
        let ask = server.is_some() && s.settings.listed.is_none() && !busy && error.is_none();
        let lines = self.share_lines(s);
        let has_password = server.is_some() && s.has_password();
        if ask && has_password {
            let state = state.clone();
            cx.defer(move |cx| state.update(cx, |s, cx| s.refresh_list(cx)));
        }
        let save = || {
            button("share-save", "Save")
                .debug_name("share-save")
                .disabled(busy)
        };
        let password_row = |desc: &'static str, cx: &mut Context<Self>| {
            row(
                "Publish password",
                Some(desc.into()),
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .items_center()
                    .gap(px(8.))
                    .child(field("share-password", &password_field))
                    .child(save().on_click(cx.listener(|w, _, _, cx| w.share_save_server(cx)))),
            )
            .into_any_element()
        };
        let server_rows = match &server {
            None => vec![
                row("Address", None, field("share-address", &address_field)).into_any_element(),
                password_row(words::PASSWORD_WHERE, cx),
            ],
            Some(address) => {
                let mut rows = vec![
                    row(
                        "Address",
                        Some(address.clone().into()),
                        button("share-remove-server", "Remove server")
                            .debug_name("share-remove-server")
                            .disabled(busy)
                            .on_click(cx.listener(|w, _, _, cx| w.share_ask_remove(cx))),
                    )
                    .into_any_element(),
                ];
                rows.push(if has_password {
                    row(
                        "Publish password",
                        Some("Saved. It is not shown again.".into()),
                        div(),
                    )
                    .into_any_element()
                } else {
                    password_row("Type it again to list and make links.", cx)
                });
                rows
            }
        };
        let mut link_rows: Vec<AnyElement> = lines
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let link = line.link;
                row(
                    line.title,
                    Some(line.said.into()),
                    button(("share-stop-link", i), "Stop")
                        .debug_name("share-stop-link")
                        .disabled(line.stopping)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let link = link.clone();
                            sharing(cx).update(cx, |s, cx| s.stop_one(&link, cx));
                        })),
                )
                .into_any_element()
            })
            .collect();
        let count = link_rows.len();
        if count == 0 {
            link_rows.push(
                row(
                    if busy {
                        "Asking the server\u{2026}"
                    } else {
                        "No links yet"
                    },
                    Some(
                        "To make one, open a note and choose Share link in its \u{2026} menu."
                            .into(),
                    ),
                    div(),
                )
                .into_any_element(),
            );
        }
        let can_change = server.is_some() && has_password;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(crate::settings::SECTION_GAP))
            .child(group(
                "group-share-server",
                Some("Your server"),
                server_rows,
            ))
            .when_some(error, |d, why| {
                d.child(
                    note(why)
                        .debug_selector(|| "share-settings-error".into())
                        .text_color(color::destructive()),
                )
            })
            .when(server.is_some() || count > 0, |d| {
                d.child(group("group-share-links", Some("Links"), link_rows))
            })
            .when(can_change, |d| {
                d.child(group(
                    "group-share-all",
                    None,
                    vec![
                        row(
                            "Stop all links",
                            Some("Every link on this server, made here or elsewhere.".into()),
                            button("share-stop-all", "Stop all")
                                .debug_name("share-stop-all")
                                .disabled(busy)
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    w.confirm = Some(Confirm::StopAllLinks);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                        row(
                            "Reset sharing",
                            Some(
                                "Stops every link. Other devices can no longer change links here."
                                    .into(),
                            ),
                            button("share-reset", "Reset")
                                .debug_name("share-reset")
                                .disabled(busy)
                                .on_click(cx.listener(|w, _, _, cx| {
                                    w.confirm = Some(Confirm::ResetSharing);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                    ],
                ))
            })
            .into_any_element()
    }
}
