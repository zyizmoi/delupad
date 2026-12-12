//! What sync draws: the status line, the conflict banner, the merge view and the Settings
//! section. Colours are the design tokens (design/design-notes.md); parts are the design system's.

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::model::{ItemKind, Status, banner_text};
use super::native::Secrets;
use super::{Choice, EmbedPhase, prefs};
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, Dialog, Field, FieldSize};
use crate::input::{TextField, TextFieldEvent};

/// A URL's host, without user info or port. `None` when there is no scheme and host yet.
fn host_of(url: &str) -> Option<String> {
    let url = url.trim();
    if let Some((_, rest)) = url.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next()?;
        let host = authority.rsplit('@').next()?.split(':').next()?;
        return (!host.is_empty()).then(|| host.to_owned());
    }
    // An ssh remote: `git@github.com:owner/repo.git`, or `github.com:owner/repo.git`.
    let before = url.split_once(':')?.0;
    let host = before.rsplit('@').next()?;
    (!host.is_empty() && !host.contains(['/', '\\'])).then(|| host.to_owned())
}

fn now_secs() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Settings state that is not saved: the text fields.
pub(crate) struct SyncUi {
    remote: Entity<TextField>,
    user: Entity<TextField>,
    device: Entity<TextField>,
    token: Entity<TextField>,
    editing_token: bool,
    _subs: Vec<Subscription>,
}

impl Global for SyncUi {}

fn ensure_ui(cx: &mut Context<Workspace>) {
    if cx.has_global::<SyncUi>() {
        return;
    }
    let p = prefs::get();
    let make = |hint: &str, text: &str, mono: bool, cx: &mut Context<Workspace>| {
        let (text, hint) = (text.to_owned(), hint.to_owned());
        cx.new(|cx| {
            let mut f = TextField::new(hint, cx);
            f.mono = mono;
            f.size = 12.5;
            f.line_height = 18.;
            f.placeholder_color = delu::color(Token::Ink3);
            f.set_text(&text, cx);
            f
        })
    };
    let remote = make("https://github.com/you/notes.git", &p.remote, true, cx);
    let user = make("git", &p.user, true, cx);
    let device = make(
        &crate::delu_sync::prefs::default_device(),
        &p.device,
        false,
        cx,
    );
    let token = make("Paste an access token", "", true, cx);
    let mut subs = Vec::new();
    subs.push(cx.subscribe(&remote, |w, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed) {
            let t = f.read(cx).text.trim().to_owned();
            let _ = prefs::update(|p| p.remote = t);
            w.sync_poke();
            cx.notify();
        }
    }));
    subs.push(cx.subscribe(&user, |_, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed) {
            let t = f.read(cx).text.trim().to_owned();
            let _ = prefs::update(|p| p.user = t);
        }
    }));
    subs.push(cx.subscribe(&device, |_, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed) {
            let t = f.read(cx).text.trim().to_owned();
            let _ = prefs::update(|p| p.device = t);
        }
    }));
    subs.push(
        cx.subscribe(&token, |w, f, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit => {
                let t = f.read(cx).text.trim().to_owned();
                let remote = prefs::get().remote;
                if !t.is_empty() {
                    w.sync
                        .native
                        .secrets
                        .get_or_insert_with(Secrets::open)
                        .set_token(&remote, &t);
                }
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<SyncUi>().editing_token = false;
                w.sync.status = Status::Off;
                cx.notify();
            }
            TextFieldEvent::Cancel => {
                f.update(cx, |f, cx| f.set_text("", cx));
                cx.global_mut::<SyncUi>().editing_token = false;
                cx.notify();
            }
            _ => {}
        }),
    );
    cx.set_global(SyncUi {
        remote,
        user,
        device,
        token,
        editing_token: false,
        _subs: subs,
    });
}

fn row(
    title: &'static str,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    crate::settings::row_named(title, Some(desc.into()), control, "sync-row-title")
        .into_any_element()
}

fn field(id: &'static str, f: &Entity<TextField>, w: f32) -> impl IntoElement {
    Field::new(id)
        .sized(FieldSize::Sm)
        .w(px(w))
        .child(div().flex_1().min_w_0().child(f.clone()))
}

impl Workspace {
    /// "Choose your SSH key": the system's open panel hands the app that one file (the sandbox
    /// allows nothing more); its text is checked and kept in the keychain for this remote's host.
    /// The text is never logged or shown, and the file is read once, at most 64 KiB of it.
    pub(crate) fn sync_choose_ssh_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let remote = prefs::get().remote;
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use This Key".into()),
            extensions: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|v| v.into_iter().next())
            else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Read as _;
                    let mut text = String::new();
                    std::fs::File::open(path)
                        .and_then(|f| f.take(64 * 1024).read_to_string(&mut text))
                        .map(|_| text)
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                let result = match read {
                    Ok(text) => delu_git::check_ssh_key(&text)
                        .map(|()| text)
                        .map_err(|e| e.to_string()),
                    Err(_) => Err("that file could not be read".to_owned()),
                };
                match result {
                    Ok(text) => {
                        w.sync
                            .native
                            .secrets
                            .get_or_insert_with(Secrets::open)
                            .set_ssh_key(&remote, &text);
                        w.sync.status = Status::Off;
                        w.show_toast("SSH key saved", cx);
                    }
                    Err(why) => w.show_toast_kind(crate::ui::ToastKind::Error, &why, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The top bar's "Sync · synced 3 min ago", when sync is on.
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(
            dead_code,
            reason = "web-only: only the browser's shell shows the sync top bar"
        )
    )]
    pub(crate) fn sync_top_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = prefs::get();
        let n = self.sync_items().len();
        let line = self
            .sync
            .status
            .line(now_secs(), p.last_sync_secs, n, self.refused.len());
        if line.is_empty() {
            return None;
        }
        let bad = matches!(self.sync.status, Status::Failed(_)) || n > 0;
        Some(
            div()
                .id("sync-status")
                .flex()
                .items_center()
                .gap(px(6.))
                .mr(px(12.))
                .whitespace_nowrap()
                .cursor_pointer()
                .font_family(crate::theme::UI_FONT)
                .text_size(px(13.))
                .line_height(px(20.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(delu::color(Token::Ink))
                        .child("Sync"),
                )
                .child(
                    div()
                        .text_color(delu::color(if bad { Token::HlInk } else { Token::Ink3 }))
                        .child(format!("\u{b7} {line}")),
                )
                .on_click(cx.listener(move |w, _, _, cx| {
                    if n > 0 {
                        w.sync_open_merge(cx)
                    } else {
                        w.sync_run(cx)
                    }
                }))
                .into_any_element(),
        )
    }

    /// Under the header: "2 notes were changed on two devices. Both versions are kept."
    pub(crate) fn sync_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.sync_items().len();
        if n == 0 || self.sync.banner_hidden {
            return None;
        }
        Some(
            div()
                .id("sync-banner")
                .flex_none()
                .h(px(40.))
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(10.))
                .bg(delu::color(Token::Hl))
                .border_b_1()
                .border_color(delu::color(Token::HlEdge))
                .font_family(crate::theme::UI_FONT)
                .text_size(px(13.))
                .text_color(delu::color(Token::HlInk))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(banner_text(n)),
                )
                .child(
                    Button::outline("sync-review")
                        .sized(ButtonSize::Tool)
                        .label("Review")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_open_merge(cx))),
                )
                .child(
                    Button::ghost("sync-banner-hide")
                        .sized(ButtonSize::Tool)
                        .label("Not now")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_dismiss_banner(cx))),
                )
                .into_any_element(),
        )
    }

    /// The merge view: both versions side by side, and what to keep.
    pub(crate) fn sync_merge_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let v = self.sync.merge.as_ref()?;
        let pane = |id: &'static str, heading: &'static str, text: &str| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(delu::color(Token::Ink3))
                        .child(heading),
                )
                .child(
                    div()
                        .id(id)
                        .h(px(220.))
                        .overflow_y_scroll()
                        .p(px(12.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(delu::color(Token::Rule2))
                        .bg(delu::color(Token::Well))
                        .font_family(crate::theme::PROSE_FONT)
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .text_color(delu::color(Token::Ink))
                        .child(if text.is_empty() {
                            SharedString::from("Deleted here.")
                        } else {
                            SharedString::from(text.to_owned())
                        }),
                )
        };
        let (kind, labels) = match &v.item.kind {
            ItemKind::Callouts => (
                "callouts",
                ["Keep this device's", "Keep the other device's", "Keep both"],
            ),
            ItemKind::Copy { .. } => (
                "copy",
                [
                    "Keep this note, delete the other",
                    "Use the other version",
                    "Keep both",
                ],
            ),
            ItemKind::Kept => ("kept", ["Got it", "", ""]),
            ItemKind::NotUtf8 { .. } => ("kept", ["Got it", "", ""]),
        };
        let title = format!("{} ({} of {})", v.item.path, v.pos, v.total);
        let buttons = div()
            .flex()
            .justify_end()
            .items_center()
            .gap(px(8.))
            .flex_wrap()
            .when(v.total > 1, |d| {
                d.child(
                    Button::ghost("sync-skip")
                        .sized(ButtonSize::Tool)
                        .label("Next")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_skip(cx))),
                )
            })
            .child(
                Button::outline("sync-close")
                    .label("Close")
                    .on_click(cx.listener(|w, _, _, cx| w.sync_close_merge(cx))),
            )
            .when(kind != "kept", |d| {
                d.child(
                    Button::outline("sync-both")
                        .label(labels[2])
                        .on_click(cx.listener(|w, _, _, cx| w.sync_choose(Choice::Both, cx))),
                )
                .child(
                    Button::outline("sync-other")
                        .label(labels[1])
                        .on_click(cx.listener(|w, _, _, cx| w.sync_choose(Choice::Other, cx))),
                )
            })
            .child(
                Button::primary("sync-this")
                    .label(labels[0])
                    .on_click(cx.listener(|w, _, _, cx| w.sync_choose(Choice::This, cx))),
            );
        let note = match &v.item.kind {
            ItemKind::Callouts => {
                "Both versions are in the note as a callout. Keeping one removes the callout. The other device's whole note also stays beside it as a copy until you delete it."
            }
            ItemKind::Copy { .. } => {
                "The other device's whole note was kept beside this one, so nothing is lost."
            }
            ItemKind::Kept => {
                "One device deleted this note and the other edited it. The edited note was kept."
            }
            ItemKind::NotUtf8 { .. } => {
                "This file is not UTF-8. Delu Pad left it untouched; the other device's version is beside it as a copy."
            }
        };
        let dialog = Dialog::new("sync-merge")
            .title(title)
            .description(note)
            .w(px(760.))
            .closable(cx.listener(|w, _, _, cx| w.sync_close_merge(cx)))
            .when(kind != "kept", |d| {
                d.child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .child(pane("sync-left", v.left.0, &v.left.1))
                        .child(pane("sync-right", v.right.0, &v.right.1)),
                )
            })
            .children(v.error.clone().map(|e| {
                div()
                    .text_size(px(12.5))
                    .text_color(delu::color(Token::HlInk))
                    .child(e)
            }))
            .footer(buttons);
        Some(
            crate::design::dialog::scrim()
                .child(dialog)
                .into_any_element(),
        )
    }

    /// The sync and earlier-note-search sections of Settings (Vault and files).
    pub(crate) fn sync_groups(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        ensure_ui(cx);
        let ui = cx.global::<SyncUi>();
        let (remote, user, device, token, editing) = (
            ui.remote.clone(),
            ui.user.clone(),
            ui.device.clone(),
            ui.token.clone(),
            ui.editing_token,
        );
        let p = prefs::get();
        let mut rows = vec![row(
            "Sync with a remote",
            "Off: sync sends nothing. On: after two idle minutes and when you quit, this folder is sent to the git host you name.",
            crate::settings::switch("sync-enabled", p.enabled).on_click(
                cx.listener(move |w, _, _, cx| w.sync_set_enabled(!prefs::get().enabled, cx)),
            ),
        )];
        if p.enabled {
            let secrets = self.sync.native.secrets.as_ref();
            let saved = secrets.is_some_and(|s| s.token(&p.remote).is_some());
            let keychain_note = if secrets.is_some_and(|s| !s.in_keychain) {
                " No keychain was found, so it is kept until you quit.".to_owned()
            } else {
                format!(
                    " It lives in {}, never in your notes.",
                    crate::delu_settings::Provider::key_location()
                )
            };
            let host = host_of(&p.remote);
            let token_host = host.clone().unwrap_or_else(|| "the host".to_owned());
            let remote_note = match &host {
                // Sync refuses plain http and git:// (they would send the notes and the token
                // unencrypted); the note says so before the first sync fails.
                Some(h)
                    if ["http://", "git://"]
                        .iter()
                        .any(|s| p.remote.trim_start().to_ascii_lowercase().starts_with(s)) =>
                {
                    format!(
                        "{h} would get your notes and token unencrypted, so sync will not use this address. Use an https or ssh address."
                    )
                }
                Some(h) => format!(
                    "{h} \u{b7} the host receives this folder, including .delu/, when sync runs."
                ),
                None => "No host yet. Nothing is sent.".to_owned(),
            };
            rows.push(row(
                "Remote address",
                remote_note,
                field("sync-remote", &remote, 280.),
            ));
            rows.push(row(
                "User name",
                "Sent with the token. Most hosts accept anything.",
                field("sync-user", &user, 160.),
            ));
            let token_control = if editing {
                field("sync-token", &token, 280.).into_any_element()
            } else {
                div().flex().items_center().gap(px(8.))
                    .child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if saved { "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022} saved" } else { "none yet" }))
                    .child(crate::settings::button("sync-token-edit", if saved { "Replace" } else { "Add" }).on_click(cx.listener(|w, _, window, cx| {
                        w.sync.native.secrets.get_or_insert_with(Secrets::open);
                        cx.global_mut::<SyncUi>().editing_token = true;
                        let f = cx.global::<SyncUi>().token.clone();
                        window.focus(&f.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    })))
                    .into_any_element()
            };
            rows.push(row(
                "Access token",
                format!("For HTTPS remotes. Sent to {token_host} over HTTPS.{keychain_note}"),
                token_control,
            ));
            // ssh remotes: the sandbox hides ~/.ssh, so the user hands over the key file once.
            if !p.remote.trim().is_empty() && !p.remote.trim_start().starts_with("http") {
                let key_saved = secrets.is_some_and(|s| s.has_ssh_key(&p.remote));
                rows.push(row(
                    "SSH key",
                    format!(
                        "For ssh remotes. Choose your private key file (press {} in the panel to see the hidden .ssh folder). A copy is kept in your system keychain; the file is not read again. Keys with a passphrase are not supported: use an https address and a token instead.{keychain_note}",
                        crate::shortcuts::display_keys("\u{2318}\u{21e7}.")
                    ),
                    div().flex().items_center().gap(px(8.))
                        .child(div().text_size(px(12.5)).text_color(delu::color(Token::Ink3)).child(if key_saved { "saved" } else { "none yet" }))
                        .child(crate::settings::button("sync-ssh-key", if key_saved { "Replace" } else { "Choose\u{2026}" })
                            .on_click(cx.listener(|w, _, window, cx| w.sync_choose_ssh_key(window, cx)))),
                ));
            }
            rows.push(row(
                "This device's name",
                "Names the copy kept when two devices change the same words. Sent with each sync.",
                field("sync-device", &device, 160.),
            ));
            let line = match &self.sync.status {
                Status::Failed(why) => why.clone(),
                _ if p.last_sync_secs > 0 => format!(
                    "Last synced {} to {}.",
                    super::model::ago_secs(now_secs(), p.last_sync_secs),
                    host.as_deref().unwrap_or("the host")
                ),
                _ => "Not synced yet.".to_owned(),
            };
            let busy = matches!(self.sync.status, Status::Syncing);
            rows.push(row(
                "Sync now",
                line,
                Button::outline("sync-now")
                    .sized(ButtonSize::Sm)
                    .label(if busy { "Syncing\u{2026}" } else { "Sync now" })
                    .disabled(busy || p.remote.trim().is_empty())
                    .on_click(cx.listener(|w, _, _, cx| w.sync_run(cx))),
            ));
            let n = self.sync_items().len();
            if n > 0 {
                rows.push(row(
                    "Notes to look at",
                    banner_text(n),
                    crate::settings::button("sync-review-settings", "Review")
                        .on_click(cx.listener(|w, _, _, cx| w.sync_open_merge(cx))),
                ));
            }
        }
        // A fact about the library, so it shows with sync off too; it is where the sync report
        // lives (§5).
        if !self.refused.is_empty() {
            let n = self.refused.len();
            rows.push(row(
                delu_doc::not_utf8::NOT_UTF8_LABEL,
                if n == 1 {
                    "1 file in the library was not opened or changed.".to_owned()
                } else {
                    format!("{n} files in the library were not opened or changed.")
                },
                crate::settings::button("sync-refused-show", "Show").on_click(cx.listener(
                    |w, _, window, cx| {
                        if let Some(f) = w.refused.first().map(|f| f.path.clone()) {
                            w.show_refused_group(&f, window, cx);
                        }
                    },
                )),
            ));
        }
        vec![
            crate::settings::group("group-sync", Some("Sync"), rows).into_any_element(),
            div()
                .w_full()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(delu::color(Token::Ink3))
                .child("Sync copies .delu/ too: margin notes, the relation log and any kept voice transcripts.")
                .into_any_element(),
        ]
    }

    /// The "Earlier-note search" row of Settings > Delu: the switch, and the model's state.
    pub(crate) fn sync_search_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = prefs::get().meaning_search;
        let ink3 = delu::color(Token::Ink3);
        let reader = crate::settings::prefs().reader;
        let target = if reader.provider.is_remote() {
            reader.provider.host().to_owned()
        } else {
            String::new()
        };
        let goes = |what: &str| {
            if target.is_empty() {
                format!("{what} Nothing is sent anywhere.")
            } else {
                format!("{what} Matched passages can go with a Delu read to {target}.")
            }
        };
        let download_pct =
            super::embed::percent_of(self.sync.embed_received, self.sync.embed_total);
        let status = on.then(|| match &self.sync.embed {
            EmbedPhase::Off => ("Downloading from huggingface.co\u{2026}".to_owned(), false),
            EmbedPhase::Downloading => (
                match download_pct {
                    Some(p) if self.sync.embed_verifying => {
                        format!("Checking the model on this device\u{2026} {p}%")
                    }
                    Some(p) => format!("Downloading from huggingface.co\u{2026} {p}%"),
                    None => "Downloading from huggingface.co\u{2026}".to_owned(),
                },
                false,
            ),
            EmbedPhase::Verifying => (
                "Checking the model on this device\u{2026}".to_owned(),
                false,
            ),
            EmbedPhase::Loading => ("Loading the model on this device\u{2026}".to_owned(), false),
            EmbedPhase::Ready => (goes("Ready. Search runs on this device."), false),
            EmbedPhase::Failed(e) => (super::embed::failed_copy(e), true),
        });
        div().flex().flex_col().gap(px(2.))
            .child(
                div().flex().items_center().gap(px(10.)).min_h(px(30.)).text_size(px(13.))
                    .child(div().flex().items_baseline().child("Earlier-note search").child(
                        div().ml(px(8.)).text_size(px(12.)).text_color(ink3).child("finds contradictions in your library"),
                    ))
                    .child(div().ml_auto().child(
                        crate::settings::switch("search-meaning", on).on_click(cx.listener(move |w, _, _, cx| w.sync_set_meaning_search(!prefs::get().meaning_search, cx))),
                    )),
            )
            .child(div().whitespace_normal().text_size(px(12.)).text_color(ink3).child(match &status {
                Some((t, _)) => t.clone(),
                None => if target.is_empty() {
                    "Downloads a 30 MB model from huggingface.co once, then runs on this device. Nothing is sent anywhere.".to_owned()
                } else {
                    format!("Downloads a 30 MB model from huggingface.co once, then runs on this device. When it finds an earlier passage, that passage can go with a Delu read to {target}.")
                },
            }))
            .when(status.as_ref().is_some_and(|s| s.1), |d| {
                d.child(crate::settings::button("search-retry", "Try again").on_click(cx.listener(|w, _, _, cx| w.sync_set_meaning_search(true, cx))))
            })
            .into_any_element()
    }
}
