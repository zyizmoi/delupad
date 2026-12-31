//! Setting up sync on the first device (docs/spec/sync-server-button.md, slice 7; the drawing
//! is `design/mockup-sync-cloudflare.html`): the page while sync is off or half-way, the sheet
//! for a server of one's own, and the two sheets of the recovery key, which "Make a new copy"
//! shows too. The sheets of Set up with Cloudflare are in `cloudflare_ui`. Nothing is sent to a
//! server before "Turn on sync" but the question whether it would make a copy.

use delu_ports::SecretValue;
use delu_sync::client::{Client, PreparedVault};
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::dsync::{CreationCheck, creation_check, creation_secret_key, platform_random};
use super::dsync_ui::{dim, ink, sheet_server_box};
use super::invite_ui::{button_box, link, paste_button};
use super::pictures::{self, Scene};
use super::prefs::{self, HalfWay};
use super::sheet::{SheetContent, labelled};
use super::ui::{DeluSheet, SyncUi, row_pub};
use crate::app::Workspace;
use crate::delu_mobile::{Layout, metrics};
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, Checkbox, Separator};

/// How to run a server: Delupad has none of its own.
const GUIDE: &str = "https://github.com/zyizmoi/delupad/blob/main/docs/sync-server.md";

/// What the address sheet says when the server wants its setup password. The words between
/// the two halves are the file that holds it on a server that is a computer of
/// yours; Cloudflare never shows it again.
const ASKS_PASSWORD: [&str; 3] = [
    "This server wants its setup password. On a computer of your own, it is in the file ",
    "creation-secret",
    ".",
];
/// The password typed was not taken.
pub(super) const WRONG_PASSWORD: &str = "That is not this server\u{2019}s setup password.";
const KEY_GONE: &str = "The recovery key you saved before won\u{2019}t work. Save this one.";
const NO_SERVER: &str =
    "Nothing answers at that address. Check it, and that the server is running.";
pub(super) const NOT_HTTPS: &str = "The address must start with https://.";
/// The recovery file's name, as the sheets show it and the save screen suggests it.
const KEY_FILE: &str = "Delupad recovery key.txt";
const NEW_KEY_FILE: &str = "Delupad recovery key (new).txt";

/// The recovery file's name. A new copy's key gets its own, so that saving it does not
/// write over the old key's file.
pub(super) fn key_file_name(replacing: bool) -> &'static str {
    if replacing { NEW_KEY_FILE } else { KEY_FILE }
}

/// A box's label.
pub(super) fn box_label(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight(600.))
        .text_color(delu::color(Token::Ink))
        .child(text)
}

/// What is wrong with a box, where its line of help was.
pub(super) fn alert(words: SharedString, bold: Option<std::ops::Range<usize>>) -> Div {
    let strong = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    // A sheet can hold two at once (a spent invite, and why there is no new
    // one), so each is named by its words.
    let id = SharedString::from(format!("delu-sheet-alert: {words}"));
    div().child(
        div()
            .id(id)
            .debug_selector(|| "delu-sheet-alert".into())
            .role(Role::Alert)
            .aria_label(words.clone())
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(px(12.5))
            .line_height(px(17.))
            .text_color(delu::color(Token::Ink))
            .child(crate::design::icon(
                "triangle-alert",
                14.,
                delu::color(Token::Ink),
            ))
            .child(
                div().flex_1().min_w_0().child(
                    StyledText::new(words).with_highlights(bold.map(|range| (range, strong))),
                ),
            ),
    )
}

/// An [`alert`] under the box `id`: two boxes can have the same fault, so the
/// box names it too.
pub(super) fn box_alert(id: &'static str, words: String) -> Div {
    div().child(div().id(id).child(alert(words.into(), None)))
}

/// The setup password's box, drawn once a server has refused without it, with
/// what is wrong under it.
pub(super) fn password_box(ui: &SyncUi, cx: &Context<Workspace>) -> AnyElement {
    let help = match &ui.delu_error {
        Some(why) => alert(why.clone().into(), None),
        None => {
            let [before, file, _] = ASKS_PASSWORD;
            alert(
                ASKS_PASSWORD.concat().into(),
                Some(before.len()..before.len() + file.len()),
            )
        }
    };
    labelled(
        box_label("Setup password"),
        button_box(
            "delu-setup-password",
            &ui.delu_secret,
            paste_button(
                "delu-setup-password-paste",
                Workspace::dsync_password_pasted,
                cx,
            ),
        ),
        Some(help),
    )
}

/// The setup password as typed, when the box is up and holds one. A recovery
/// key put there is neither sent nor saved.
pub(super) fn typed_password(cx: &App) -> Option<String> {
    let ui = cx.global::<SyncUi>();
    let text = ui.delu_secret.read(cx).text.trim().to_owned();
    (ui.secret_wanted && !text.is_empty() && !super::recovery_page::holds_a_key(&text))
        .then_some(text)
}

/// Saves a setup password the server has taken, for that server alone. False: the keychain
/// refused. One typed by hand can be typed again; Cloudflare's cannot.
pub(super) async fn keep_password(
    secrets: &(dyn delu_ports::SecretStore + Send + Sync),
    origin: &str,
    typed: String,
) -> bool {
    let Some(server) = prefs::server_name(origin) else {
        return false;
    };
    let kept = secrets
        .set(&creation_secret_key(&server), SecretValue::new(typed))
        .await
        .is_ok();
    if kept {
        let _ = prefs::update(|p| p.note_password(&server, true));
    }
    kept
}

/// The server refused: the open sheet asks for its password.
pub(super) fn ask_password(ui: &mut SyncUi, why: Option<String>) {
    ui.secret_wanted = true;
    ui.delu_error = why;
}

/// Shows the key of a copy made ready on this device: nothing of it is on the
/// server yet.
pub(super) fn show_key(ui: &mut SyncUi, prepared: PreparedVault) {
    ui.recovery_text = prepared.recovery_key.to_string();
    ui.key_saved = None;
    ui.kept_recovery = false;
    ui.commit_tried = false;
    ui.more_paper = false;
    // Kept beside the key: "Turn on sync" takes the prepared copy while it runs.
    ui.recovery_library = prepared.session.vault_id.to_string();
    ui.prepared = Some(prepared);
    ui.delu_error = None;
    ui.sheet = DeluSheet::Recovery;
}

/// An ID in fours, as it is read and typed.
pub(super) fn in_fours(id: &str) -> String {
    let mut out = String::with_capacity(id.len() + id.len() / 4);
    for (i, c) in id.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

pub(super) fn compact() -> bool {
    metrics::current() == Layout::Compact
}

/// Whether this is a phone, which starts nothing: it joins a computer that syncs.
pub(super) fn on_a_phone_system() -> bool {
    #[cfg(test)]
    if let Some(phone) = PHONE_FOR_TEST.with(std::cell::Cell::get) {
        return phone;
    }
    cfg!(target_os = "android")
}

#[cfg(test)]
thread_local! {
    static PHONE_FOR_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_phone_for_test(value: Option<bool>) {
    PHONE_FOR_TEST.with(|c| c.set(value));
}

/// One term and what it says: beside it on a desktop, under it on a phone.
pub(super) fn pair(term: &'static str, width: f32, value: Div) -> Div {
    let term = div().flex_none().font_weight(FontWeight(600.)).child(term);
    div().w_full().flex().map(|d| {
        if compact() {
            d.flex_col().gap(px(2.)).child(term).child(value)
        } else {
            d.gap(px(12.))
                .child(term.w(px(width)))
                .child(value.flex_1().min_w_0())
        }
    })
}

/// What "Privacy and encryption" says. `cloudflare`: the server is one Delupad sets up in the
/// person's account; else it is one they connect to, which someone else may run.
pub(super) fn facts(cloudflare: bool) -> Div {
    let stored = if cloudflare {
        "On your devices and, encrypted, in your own Cloudflare account. Delupad doesn\u{2019}t store a copy and can\u{2019}t access it."
    } else {
        "On your devices and, encrypted, on your sync server. Delupad doesn\u{2019}t store a copy and can\u{2019}t access it."
    };
    let (seer, sees) = if cloudflare {
        (
            "What Cloudflare can see",
            "When each device syncs, how much data it sends, its IP address, and which Cloudflare account owns the server. It can\u{2019}t see your notes, their names or the names of your devices.",
        )
    } else {
        (
            "What the server can see",
            "When each device syncs, how much data it sends and its IP address. It can\u{2019}t see your notes, their names or the names of your devices.",
        )
    };
    let fact = |term: &'static str, text: &'static str| {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(Separator::new())
            .child(pair(term, 104., ink(text)))
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(13.))
        .child(fact("End-to-end encrypted", "Your library is encrypted on your device before it syncs. Only your devices and your recovery key can decrypt it."))
        .child(fact("Where it\u{2019}s stored", stored))
        .child(fact("What syncs", "Your notes and files, Delu\u{2019}s questions, your replies, links and voice transcripts. Version history stays on each device."))
        .child(fact(seer, sees))
}

/// A line that opens what is under it, for who wants it.
pub(super) fn more(
    id: &'static str,
    title: &'static str,
    open: bool,
    toggle: fn(&mut SyncUi),
    under: impl FnOnce() -> AnyElement,
    cx: &Context<Workspace>,
) -> AnyElement {
    let chevron = if open {
        "chevron-down"
    } else {
        "chevron-right"
    };
    let row = div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(title)
        .aria_expanded(open)
        .flex()
        .items_center()
        .gap(px(4.))
        .min_h(px(if compact() { 44. } else { 20. }))
        .cursor_pointer()
        .text_size(px(if compact() { 13.5 } else { 12.5 }))
        .font_weight(FontWeight(600.))
        .text_color(delu::color(Token::Ink2))
        .child(title)
        .child(crate::design::icon(chevron, 12., delu::color(Token::Ink2)));
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.))
        .child(
            crate::design::focus::focusable(row, 4.).on_click(cx.listener(move |_, _, _, cx| {
                toggle(cx.global_mut::<SyncUi>());
                cx.notify();
            })),
        )
        .when(open, |d| d.child(under()))
        .into_any_element()
}

/// Whether this build can set a server up at Cloudflare.
pub(super) fn cloudflare_offered() -> bool {
    super::cloudflare_ui::offered()
}

/// Whether the server that is connected half-way is one typed by hand. Before there is one:
/// whether this build would have the person type it.
pub(super) fn own_server(half: Option<&HalfWay>) -> bool {
    half.map_or_else(|| !cloudflare_offered(), |half| !half.cloudflare)
}

/// A library's folder as `HalfWay` holds it.
pub(super) fn folder_name(root: Option<&std::path::Path>) -> String {
    root.map(|root| root.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The half-way set-up of the library `library`.
pub(super) fn half_for(library: &str) -> Option<HalfWay> {
    prefs::get()
        .delu_half
        .filter(|half| half.library == library)
}

/// The server the key on screen, its file, its print and "Turn on sync" are for: while
/// setting up, the half-way one, whatever address was tried since.
pub(super) fn setup_server(cx: &App) -> String {
    let p = prefs::get();
    match &p.delu_half {
        Some(half) if !cx.global::<SyncUi>().starting_over => half.server.clone(),
        _ => p.delu_server_origin(),
    }
}

/// Writes down that a server is there. The half-way set-up before it is handed back to be
/// let go of.
pub(super) fn note_half(
    p: &mut prefs::SyncPrefs,
    server: String,
    cloudflare: bool,
    library: String,
) -> Option<HalfWay> {
    let old = take_half(p);
    p.delu_half = Some(HalfWay {
        server,
        cloudflare,
        library,
        ..HalfWay::default()
    });
    if !cloudflare {
        forget_another_made(p);
    }
    old
}

/// Takes the half-way set-up out of the settings. Its key is owed a delete until that works.
fn take_half(p: &mut prefs::SyncPrefs) -> Option<HalfWay> {
    let half = p.delu_half.take()?;
    if !half.vault.is_empty() {
        p.delu_key_owed.clone_from(&half.vault);
    }
    Some(half)
}

/// This device is tied to a synced copy, in the same save: setting up is over. The server
/// Delupad made here stays known as that, also when the copy on it was restored or joined.
pub(super) fn end_half(p: &mut prefs::SyncPrefs) -> Option<HalfWay> {
    let half = take_half(p);
    forget_another_made(p);
    half
}

/// The record of a server Delupad made goes, unless that is the server in use.
fn forget_another_made(p: &mut prefs::SyncPrefs) {
    if p.made().is_none() {
        forget_cloudflare(p);
    }
}

/// The server in use is not the one Delupad made: nothing is said of it as Cloudflare's.
fn forget_cloudflare(p: &mut prefs::SyncPrefs) {
    p.delu_made = None;
}

/// Lets go of a half-way set-up that was taken out of the settings, and of a server that is
/// gone.
pub(super) struct Releaser {
    ports: super::dsync::Ports,
    secrets: std::sync::Arc<dyn delu_ports::SecretStore + Send + Sync>,
    config: delu_sync::client::ClientConfig,
}

impl Releaser {
    /// The server Delupad made is gone, or the person had it removed: this device lets go
    /// of everything that was for it. The notes stay.
    ///
    /// Not to be called from inside a window's update: that window would be left out.
    pub(super) fn forget_server(self, address: &str, cx: &mut App) {
        let same = |other: &str| other.trim().trim_end_matches('/') == address;
        let bound = same(&prefs::get().delu_vault_origin);
        if bound {
            for window in cx.windows() {
                if let Some(window) = window.downcast::<Workspace>() {
                    let _ = window.update(cx, |w, _, cx| w.dsync_turn_off(cx));
                }
            }
        }
        let mut half = None;
        let mut vault = String::new();
        let _ = prefs::update(|p| {
            if p.delu_half.as_ref().is_some_and(|h| same(&h.server)) {
                half = take_half(p);
            }
            if bound {
                vault.clone_from(&p.delu_vault_id);
                super::dsync_ui::unbind(p);
                p.delu_paused = false;
                p.delu_old_copy.clear();
                p.delu_last_sync_secs = 0;
            }
            if same(&p.delu_server_own) {
                p.delu_server_own.clear();
            }
            if let Some(server) = prefs::server_name(address) {
                p.note_password(&server, false);
            }
            // Another server's record stays.
            if p.made_at(address).is_some() {
                forget_cloudflare(p);
            }
        });
        if cx.has_global::<SyncUi>() {
            let ui = cx.global_mut::<SyncUi>();
            ui.devices.clear();
            ui.server_update = false;
            ui.delu_error = None;
            let field = ui.delu_server_own.clone();
            if same(&field.read(cx).text) {
                field.update(cx, |f, cx| f.set_text("", cx));
            }
        }
        let secrets = self.secrets.clone();
        let password = prefs::server_name(address).map(|server| creation_secret_key(&server));
        let vault = vault.parse::<delu_crypt::VaultId>().ok();
        cx.spawn(async move |cx| {
            // `vault` is set only where the device was tied to the removed server. Asked
            // again as the keys go: a library tied since keeps them.
            let keys = vault.filter(|vault| prefs::get().delu_vault_id != vault.to_string());
            off_ui!(cx, async move {
                if let Some(key) = password {
                    let _ = secrets.delete(&key).await;
                }
                if let Some(vault) = keys
                    && let Err(e) = delu_sync::client::forget_device(secrets.as_ref(), vault).await
                {
                    crate::logging::write(&format!("Delu Sync, keys of a removed server: {e}"));
                }
                if let Some(vault) = vault {
                    let store = super::dsync::platform_state_store();
                    let _ = super::dsync::clear_vault_state(&store, vault).await;
                }
            })
            .await;
        })
        .detach();
        if let Some(half) = half {
            self.release(half, cx);
        }
        cx.refresh_windows();
    }

    /// Deletes the kept key. A copy this device does not use goes too, and the server is
    /// asked to delete what "Turn on" may have sent it. The copy in use is never asked for.
    pub(super) fn release(self, half: HalfWay, cx: &mut App) {
        let Ok(vault_id) = half.vault.parse::<delu_crypt::VaultId>() else {
            return;
        };
        let used = prefs::get().delu_vault_id == half.vault;
        let Releaser {
            ports,
            secrets,
            mut config,
        } = self;
        config.server_origin = half.server;
        cx.spawn(async move |cx| {
            let gone = off_ui!(cx, async move {
                let mut rng = platform_random();
                let Ok(mut client) = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config.clone(),
                    &mut rng,
                ) else {
                    return false;
                };
                if used {
                    return client.forget_kept(vault_id).await.is_ok();
                }
                // A server that never got the copy refuses.
                if let Ok(Some(kept)) = client.kept_prepared(vault_id).await {
                    let identity = kept.session.identity;
                    let _ = super::dsync::delete_vault(&ports, &identity, &config, vault_id).await;
                }
                client.discard_prepared(vault_id).await.is_ok()
            })
            .await;
            if gone {
                cx.update(|_| {
                    let _ = prefs::update(|p| {
                        if p.delu_key_owed == vault_id.to_string() {
                            p.delu_key_owed.clear();
                        }
                    });
                });
            }
        })
        .detach();
    }
}

/// The size of the page's own button: a finger's where the layout is for one.
pub(super) fn page_button() -> ButtonSize {
    if compact() {
        ButtonSize::SmTouch
    } else {
        ButtonSize::Sm
    }
}

fn after(words: &'static str) -> Div {
    div()
        .w_full()
        .pl(px(if compact() { 0. } else { 36. }))
        .pt(px(12.))
        .text_size(px(if compact() { 13.5 } else { 12.5 }))
        .text_color(delu::color(Token::Ink3))
        .child(words)
}

fn part(id: &'static str, title: Option<&'static str>, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        // A titled group has its hairline under the label: only an untitled one needs
        // one over it.
        .when(title.is_none(), |d| d.child(Separator::new()))
        .child(crate::settings::group(id, title, rows))
        .into_any_element()
}

fn join_row(cx: &Context<Workspace>) -> AnyElement {
    row_pub(
        "Already syncing on another device",
        "Join with an invite from that device.",
        crate::settings::button("delu-join-open", "Join\u{2026}")
            .debug_name("delu-join-open")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_join_open(cx))),
    )
}

fn restore_row(cx: &Context<Workspace>) -> AnyElement {
    row_pub(
        "Lost your devices",
        "Restore your notes with your recovery key.",
        crate::settings::button("delu-recover-open", "Restore\u{2026}")
            .debug_name("delu-recover-open")
            .on_click(cx.listener(|w, _, _, cx| w.dsync_recover_open(cx))),
    )
}

/// The page while this device has no synced copy: the three steps, or on a phone how to join
/// from a computer. `first` is what waits for the person, if anything.
pub(super) fn off_page(
    first: Vec<AnyElement>,
    library: &str,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut page = div().w_full().flex().flex_col().gap(px(32.));
    if !first.is_empty() {
        page = page.child(part("group-delu-said", None, first));
    }
    if on_a_phone_system() {
        return phone_page(page, cx);
    }
    let half = half_for(library);
    let own = own_server(half.as_ref());
    let lead = match &half {
        None => {
            let connect = Button::primary("delu-set-up")
                .debug_name("delu-set-up")
                .sized(page_button())
                .label(if own { "Connect\u{2026}" } else { "Connect" })
                .on_click(cx.listener(|w, _, _, cx| w.dsync_setup_start(cx)));
            let ui = cx.global::<SyncUi>();
            let open = ui.more_page;
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(pictures::scene(Scene::Page, false))
                .child(pictures::path(1, own, connect.into_any_element(), None))
                .child(after(if own {
                    "Synced notes are stored on the server you connect to, never on Delupad\u{2019}s servers. You can stop at any time, and your notes stay on this device."
                } else {
                    "Synced notes are stored in your own Cloudflare account, never on Delupad\u{2019}s servers. You can stop at any time, and your notes stay on this device."
                }))
                .child(div().pl(px(if compact() { 0. } else { 36. })).pt(px(12.)).child(more(
                    "delu-privacy",
                    "Privacy and encryption",
                    open,
                    |ui| ui.more_page = !ui.more_page,
                    || facts(!own).into_any_element(),
                    cx,
                )))
        }
        Some(half) => {
            let go = Button::primary("delu-continue")
                .debug_name("delu-continue")
                .sized(page_button())
                .label("Continue")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_setup_start(cx)));
            let now = (!half.kept.is_empty())
                .then_some("You\u{2019}ve saved your key. It works once sync is on.");
            // A server this device made at Cloudflare can be taken away again. One it
            // only took over may be in use elsewhere, and a typed one is not Delupad's.
            let made = half.cloudflare
                && cloudflare_offered()
                && prefs::get()
                    .made_at(&half.server)
                    .is_some_and(|made| !made.adopted);
            let way_back = if made {
                link("delu-cf-remove-half", "Remove the server\u{2026}")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_cf_remove_open(cx)))
            } else {
                link("delu-start-again", "Start again")
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_start_again(cx)))
            };
            let again = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .pl(px(if compact() { 0. } else { 36. }))
                .pt(px(12.))
                .text_size(px(if compact() { 13.5 } else { 12.5 }))
                .text_color(delu::color(Token::Ink3))
                .child("Changed your mind?")
                .child(way_back);
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(pictures::path(2, own, go.into_any_element(), now))
                .child(again)
        }
    };
    let mut ways = vec![join_row(cx)];
    // With no Cloudflare to offer, the first step is the way to a server of one's own.
    if cloudflare_offered() || half.is_some() {
        ways.push(row_pub(
            "Your own server",
            "Connect with its address and setup password.",
            crate::settings::button("delu-own-server", "Connect\u{2026}")
                .debug_name("delu-own-server")
                .on_click(cx.listener(|w, _, _, cx| w.dsync_setup_open(cx))),
        ));
    }
    ways.push(restore_row(cx));
    page.child(lead)
        .child(part("group-delu-sync", Some("Other ways to connect"), ways))
        .into_any_element()
}

fn phone_page(page: Div, cx: &mut Context<Workspace>) -> AnyElement {
    let step = |number: usize, words: &'static str, button: Option<AnyElement>| {
        div()
            .id(("delu-phone-step", number))
            .role(Role::ListItem)
            .aria_label(words)
            .w_full()
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .w(px(20.))
                    .flex_none()
                    .font_family(crate::theme::MONO_FONT)
                    .text_color(delu::color(Token::Ink3))
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .text_color(delu::color(Token::Ink))
                    .child(words)
                    .children(button),
            )
    };
    let join = Button::primary("delu-join-open")
        .debug_name("delu-join-open")
        .sized(ButtonSize::Touch)
        .w_full()
        .label("Join\u{2026}")
        .on_click(cx.listener(|w, _, _, cx| w.dsync_join_open(cx)));
    let steps = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(step(
            1,
            "Set up sync on your computer, in Settings \u{203a} Sync.",
            None,
        ))
        .child(step(
            2,
            "Press Add\u{2026} there and send yourself the invite.",
            None,
        ))
        .child(step(
            3,
            "Join with the invite.",
            Some(join.into_any_element()),
        ));
    page.child(pictures::scene(Scene::Page, true))
        .child(steps)
        .child(part("group-delu-sync", None, vec![restore_row(cx)]))
        .into_any_element()
}

impl Workspace {
    /// The page's first step, or Continue: on from wherever setting up stopped.
    pub(crate) fn dsync_setup_start(&mut self, cx: &mut Context<Self>) {
        if half_for(&folder_name(self.sync_library_root().as_deref())).is_some() {
            self.dsync_key_open(cx);
        } else if cloudflare_offered() {
            self.dsync_cf_open(cx);
        } else {
            self.dsync_setup_open(cx);
        }
    }

    /// Opens the sheet for a server of one's own.
    pub(crate) fn dsync_setup_open(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        ui.sheet = DeluSheet::Server;
        ui.secret_wanted = false;
        ui.checking = false;
        ui.delu_error = None;
        ui.consent_return = 0;
        ui.gated_server = None;
        let address = ui.delu_server_own.clone();
        address.update(cx, |f, cx| {
            f.name = Some("Address".into());
            cx.notify();
        });
        cx.notify();
    }

    /// The address changed: what was said about the old one no longer holds.
    pub(super) fn dsync_server_typed(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        if ui.sheet == DeluSheet::Server {
            ui.secret_wanted = false;
            ui.checking = false;
            ui.delu_error = None;
            ui.poll_gen += 1;
            // The password was typed for the address as it was.
            let password = ui.delu_secret.clone();
            password.update(cx, |f, cx| f.set_text("", cx));
            cx.notify();
        }
    }

    /// "Paste" beside the setup password: a phone has no ⌘V.
    fn dsync_password_pasted(&mut self, text: &str, cx: &mut Context<Self>) {
        let field = cx.global::<SyncUi>().delu_secret.clone();
        field.update(cx, |f, cx| f.set_text(text.trim(), cx));
        cx.notify();
    }

    /// The address sheet's Next: asks the server whether it would make a copy, before
    /// there is a key to show.
    pub(super) fn dsync_setup_next(&mut self, cx: &mut Context<Self>) {
        let ui = cx.global::<SyncUi>();
        if ui.sheet != DeluSheet::Server || ui.checking {
            return;
        }
        let wanted = ui.secret_wanted;
        let gated = ui.gated_server.clone();
        if gated.is_none() && !self.dsync_commit_server(cx) {
            return;
        }
        let origin = gated.unwrap_or_else(|| prefs::get().delu_server_origin());
        let typed = typed_password(cx);
        if origin.is_empty() || (wanted && typed.is_none()) {
            return;
        }
        let ui = cx.global_mut::<SyncUi>();
        ui.checking = true;
        ui.delu_error = None;
        ui.poll_gen += 1;
        let stamp = ui.poll_gen;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_asked(cx);
        let tried = typed.is_some();
        cx.spawn(async move |this, cx| {
            let server = origin.clone();
            let check = off_ui!(cx, async move {
                let check =
                    creation_check(&ports, secrets.as_ref(), &origin, typed.as_deref()).await;
                if check == CreationCheck::Open
                    && let Some(typed) = typed
                {
                    keep_password(secrets.as_ref(), &origin, typed).await;
                }
                check
            })
            .await;
            let _ = this.update(cx, |w, cx| {
                let ui = cx.global_mut::<SyncUi>();
                if ui.poll_gen != stamp {
                    return;
                }
                ui.checking = false;
                match check {
                    CreationCheck::Open => {
                        ui.secret_wanted = false;
                        let field = ui.delu_secret.clone();
                        field.update(cx, |f, cx| f.set_text("", cx));
                        w.dsync_keep_half(server, false, cx);
                        w.dsync_key_open(cx);
                    }
                    CreationCheck::Refused => {
                        ask_password(ui, tried.then(|| WRONG_PASSWORD.to_owned()));
                    }
                    CreationCheck::Unreachable => {
                        ui.secret_wanted = false;
                        ui.delu_error = Some(NO_SERVER.to_owned());
                    }
                    other => {
                        ui.secret_wanted = false;
                        ui.delu_error = other.failure().map(|why| {
                            why.sentence(&prefs::server_name(&server).unwrap_or_default())
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Notes that a server is there, for the library that is open. The key shown for another
    /// server or library goes with that one.
    pub(super) fn dsync_keep_half(
        &mut self,
        server: String,
        cloudflare: bool,
        cx: &mut Context<Self>,
    ) {
        let library = folder_name(self.sync_library_root().as_deref());
        if half_for(&library).is_none_or(|half| half.server != server) {
            let releaser = self.dsync_releaser(cx);
            let mut old = None;
            let _ = prefs::update(|p| old = note_half(p, server, cloudflare, library));
            if let Some(old) = old {
                releaser.release(old, cx);
            }
        }
        cx.notify();
    }

    /// What lets go of a half-way set-up's copy and key, also after the window is closed.
    pub(super) fn dsync_releaser(&mut self, cx: &mut Context<Self>) -> Releaser {
        Releaser {
            ports: self.dsync_ports(),
            secrets: self.dsync_secrets_arc(cx),
            config: self.dsync_config(None),
        }
    }

    /// "Start again": this device forgets the half-way set-up and shows step 1. A server
    /// made at Cloudflare stays in the account.
    pub(crate) fn dsync_start_again(&mut self, cx: &mut Context<Self>) {
        if cx.global::<SyncUi>().busy {
            return;
        }
        let releaser = self.dsync_releaser(cx);
        let mut old = None;
        let _ = prefs::update(|p| {
            old = take_half(p);
            if old.as_ref().is_some_and(|half| half.cloudflare) {
                forget_cloudflare(p);
            }
        });
        let Some(old) = old else {
            return;
        };
        let mut said = if old.cloudflare {
            "Setup was reset. The server is still in your Cloudflare account.".to_owned()
        } else {
            "Setup was reset.".to_owned()
        };
        if !old.kept.is_empty() {
            said.push_str(" The recovery key you saved won\u{2019}t work.");
        }
        releaser.release(old, cx);
        self.show_toast(&said, cx);
        cx.notify();
    }

    /// Shows the recovery key: the one kept from before, or a new one for a copy made ready
    /// on this device. It stays the same until sync is on.
    pub(crate) fn dsync_key_open(&mut self, cx: &mut Context<Self>) {
        let library = folder_name(self.sync_library_root().as_deref());
        // From the sheet that says the server is ready, the library is the one it was made for.
        let half = prefs::get()
            .delu_half
            .filter(|half| half.library == library || self.dsync_sheet_is_open(cx));
        let Some(half) = half else {
            return;
        };
        let ui = cx.global_mut::<SyncUi>();
        if ui.busy {
            return;
        }
        ui.busy = true;
        ui.delu_error = None;
        ui.starting_over = false;
        ui.poll_gen += 1;
        let stamp = ui.poll_gen;
        let ports = self.dsync_ports();
        let secrets = self.dsync_secrets_arc(cx);
        let mut config = self.dsync_config(None);
        config.server_origin = half.server.clone();
        let had = half.vault.parse::<delu_crypt::VaultId>().ok();
        // Ended by the app: the window may be closed, and the sheet shows in another.
        let app: &mut App = cx;
        app.spawn(async move |cx| {
            let result = off_ui!(cx, async move {
                let mut rng = platform_random();
                let mut client = Client::try_new(
                    ports.http.as_ref(),
                    secrets.as_ref(),
                    &ports.clock,
                    config,
                    &mut rng,
                )?;
                if let Some(vault_id) = had
                    && let Some(kept) = client.kept_prepared(vault_id).await?
                {
                    return Ok((kept, true));
                }
                let prepared = client.prepare_vault().await?;
                client.keep_prepared(&prepared).await?;
                Ok::<_, delu_sync::client::ClientError>((prepared, false))
            })
            .await;
            cx.update(|cx| {
                cx.refresh_windows();
                cx.global_mut::<SyncUi>().busy = false;
                match result {
                    Ok((prepared, old)) => {
                        // A key was saved and its copy is gone: that file opens nothing.
                        let lost = !old && !half.kept.is_empty();
                        let vault = prepared.session.vault_id.to_string();
                        let mut kept = String::new();
                        let _ = prefs::update(|p| {
                            if let Some(now) = &mut p.delu_half
                                && now.server == half.server
                                && now.library == half.library
                            {
                                if !old {
                                    now.kept.clear();
                                }
                                now.vault = vault;
                                kept.clone_from(&now.kept);
                            }
                        });
                        let ui = cx.global_mut::<SyncUi>();
                        if ui.poll_gen == stamp {
                            show_key(ui, prepared);
                            ui.key_saved = (!kept.is_empty()).then(|| SharedString::from(kept));
                            if lost {
                                ui.delu_error = Some(KEY_GONE.to_owned());
                            }
                        }
                    }
                    Err(e) => {
                        let why = super::dsync::failure_of_client(&e, false);
                        let host = prefs::server_name(&half.server).unwrap_or_default();
                        cx.global_mut::<SyncUi>().delu_error = Some(why.sentence(&host));
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The person has the key somewhere now, said as `how`.
    pub(crate) fn dsync_key_kept(&mut self, how: String, cx: &mut Context<Self>) {
        let ui = cx.global_mut::<SyncUi>();
        if ui.sheet != DeluSheet::Recovery {
            return;
        }
        if !ui.starting_over {
            let _ = prefs::update(|p| {
                if let Some(half) = &mut p.delu_half {
                    half.kept.clone_from(&how);
                }
            });
        }
        ui.key_saved = Some(how.into());
        cx.notify();
    }

    /// The address of a server of one's own.
    pub(super) fn dsync_server_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let p = prefs::get();
        let gated = ui.gated_server.clone();
        let address = if let Some(server) = &gated {
            server.clone()
        } else if p.delu_vault_origin.trim().is_empty() {
            ui.delu_server_own.read(cx).text.trim().to_owned()
        } else {
            p.delu_vault_origin.clone()
        };
        let wanted = ui.secret_wanted;
        let checking = ui.checking;
        let help = match &ui.delu_error {
            Some(why) if !wanted => alert(why.clone().into(), None),
            _ => dim("Starts with https://. If someone else runs the server, ask them for it."),
        };
        let mut body = vec![labelled(
            box_label("Address"),
            match &gated {
                // "Turn on sync" was refused: the password is for the half-way server.
                Some(server) => super::dsync_ui::sheet_fixed_box(server),
                None => sheet_server_box(ui, "delu-setup-server"),
            },
            Some(help),
        )];
        if wanted {
            body.push(password_box(ui, cx));
        }
        body.push(
            div()
                .flex()
                .child(
                    link("delu-guide", "How to run your own server")
                        .on_click(cx.listener(|_, _, _, cx| cx.open_url(GUIDE))),
                )
                .into_any_element(),
        );
        #[cfg(target_family = "wasm")]
        body.push(
            dim("This web version reaches a server on this device (localhost). A server at another address needs a web build made with that address allowed.")
                .into_any_element(),
        );
        let ready = !address.is_empty() && (!wanted || typed_password(cx).is_some());
        SheetContent {
            track: Some((1, true)),
            pinned: None,
            title: "Connect to your own server".into(),
            description: None,
            careful: false,
            wide: false,
            stays: false,
            body,
            action: Some(
                Button::primary("delu-setup-next")
                    .debug_name("delu-setup-next")
                    .label(if checking { "Checking\u{2026}" } else { "Next" })
                    .disabled(checking || !ready)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_setup_next(cx))),
            ),
        }
    }

    /// The recovery key: first as a file to save, then, once the person has it, where they
    /// keep it and "Turn on sync" ("Finish" for a new copy).
    pub(super) fn dsync_key_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        match ui.key_saved.clone() {
            None => self.dsync_save_key_sheet(cx),
            Some(how) => self.dsync_keep_key_sheet(how, cx),
        }
    }

    fn key_track(&self, cx: &App) -> Option<(usize, bool)> {
        let replacing = cx.global::<SyncUi>().starting_over;
        (!replacing).then(|| (2, own_server(prefs::get().delu_half.as_ref())))
    }

    fn dsync_save_key_sheet(&self, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let replacing = ui.starting_over;
        let error = ui.delu_error.clone();
        let key = ui.recovery_text.clone();
        let library = ui.recovery_library.clone();
        let paper_open = ui.more_paper;
        let server = setup_server(cx);
        // The key's first four groups, as a file shows its first line.
        let start: String = key.chars().take(20).collect();
        let save = Button::primary("delu-key-save")
            .debug_name("delu-key-save")
            .sized(crate::design::ButtonSize::Sm)
            .icon("download")
            .label("Save as file\u{2026}")
            .on_click(cx.listener(|w, _, window, cx| w.dsync_save_recovery(window, cx)));
        let mut buttons = div().w_full().flex().flex_wrap().gap(px(8.)).child(save);
        if crate::printing::SUPPORTED {
            buttons = buttons.child(print_button(cx));
        }
        let file = key_file(
            key_file_name(replacing),
            mono(format!("{start}\u{2026}")),
            None,
            buttons,
        );
        let mono_line = |text: String| mono(text).text_color(delu::color(Token::Ink));
        let paper = move |cx: &Context<Workspace>| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    well()
                        .debug_selector(|| "delu-key-well".into())
                        .child(pair("Server", 104., mono_line(server)))
                        .child(pair("Library ID", 104., mono_line(in_fours(&library))))
                        .child(pair(
                            "Recovery key",
                            104.,
                            mono_line(key).font_weight(FontWeight::BOLD),
                        )),
                )
                .child(
                    div().flex().child(
                        crate::settings::button("delu-key-written", "I have written it down")
                            .debug_name("delu-key-written")
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.dsync_key_kept("Written down".to_owned(), cx);
                            })),
                    ),
                )
                .into_any_element()
        };
        let under = paper_open.then(|| paper(cx));
        let mut body = vec![
            ink("If you lose all your devices, you need this key to restore your notes. Delupad can\u{2019}t recover it for you.").into_any_element(),
            file.into_any_element(),
            more(
                "delu-key-paper",
                "Write it down instead",
                paper_open,
                |ui| ui.more_paper = !ui.more_paper,
                move || under.unwrap_or_else(|| div().into_any_element()),
                cx,
            ),
        ];
        if replacing {
            body.push(replacing_line());
        }
        body.extend(error.map(|why| alert(why.into(), None).into_any_element()));
        SheetContent {
            track: self.key_track(cx),
            pinned: None,
            title: "Save your recovery key".into(),
            description: None,
            careful: replacing,
            wide: false,
            stays: false,
            body,
            action: None,
        }
    }

    fn dsync_keep_key_sheet(&self, how: SharedString, cx: &mut Context<Self>) -> SheetContent {
        let ui = cx.global::<SyncUi>();
        let kept = ui.kept_recovery;
        let busy = ui.busy;
        let replacing = ui.starting_over;
        let error = ui.delu_error.clone();
        let mut buttons = div().w_full().flex().flex_wrap().gap(px(8.)).child(
            crate::settings::button("delu-key-save", "Save another\u{2026}")
                .debug_name("delu-key-save")
                .icon("download")
                .on_click(cx.listener(|w, _, window, cx| w.dsync_save_recovery(window, cx))),
        );
        if crate::printing::SUPPORTED {
            buttons = buttons.child(print_button(cx));
        }
        let under = div()
            .debug_selector(|| "delu-key-how".into())
            .child(mono(how.to_string()));
        let tick = crate::design::icon("check", 16., delu::color(Token::Ink));
        let file = key_file(
            key_file_name(replacing),
            under,
            Some(tick.into_any_element()),
            buttons,
        );
        const SAVED: &str = "I\u{2019}ve saved a copy somewhere other than this device";
        let tick = crate::design::focus::focusable(
            div()
                .id("delu-kept")
                .debug_selector(|| "delu-kept".into())
                .role(Role::CheckBox)
                .aria_toggled(kept.into())
                .aria_label(SAVED)
                .flex()
                .items_start()
                .gap(px(10.))
                .cursor_pointer()
                .when(compact(), |d| d.min_h(px(44.)))
                .child(Checkbox::new(kept).mt(px(1.)))
                .child(ink(SAVED).flex_1().min_w_0()),
            6.,
        )
        .on_click(cx.listener(|_, _, _, cx| {
            let ui = cx.global_mut::<SyncUi>();
            ui.kept_recovery = !ui.kept_recovery;
            cx.notify();
        }));
        let mut body = vec![
            file.into_any_element(),
            ink("If you lose this device, you lose the key saved on it. Keep a copy in a password manager, on a USB drive or on paper. Anyone who has the key can read your notes.").into_any_element(),
        ];
        if replacing {
            body.push(replacing_line());
        }
        body.extend(error.map(|why| alert(why.into(), None).into_any_element()));
        let action = match (replacing, busy) {
            (false, false) => "Turn on sync",
            (false, true) => "Turning on\u{2026}",
            (true, _) => "Finish",
        };
        SheetContent {
            track: self.key_track(cx),
            pinned: Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(tick)
                    .children(self.dsync_folder_lines(
                        // The folder the half-way set-up is for, in whichever window.
                        match prefs::get().delu_half {
                            Some(half) if !replacing => Some(half.library.into()),
                            _ => self.sync_library_root(),
                        },
                    ))
                    .into_any_element(),
            ),
            title: "Keep a copy somewhere else".into(),
            description: None,
            // Start over's Finish deletes the old copy.
            careful: replacing,
            wide: false,
            stays: false,
            body,
            action: Some(
                Button::primary("delu-rec-finish")
                    .debug_name("delu-rec-finish")
                    .label(action)
                    .disabled(busy || !kept)
                    .on_click(cx.listener(|w, _, _, cx| w.dsync_recovery_finish(cx))),
            ),
        }
    }
}

fn mono(text: String) -> Div {
    div()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(12.5))
        .line_height(px(17.))
        .text_color(delu::color(Token::Ink3))
        .child(text)
}

fn well() -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .rounded(px(10.))
        .bg(crate::design::color::secondary())
        .border_1()
        .border_color(delu::color(Token::Rule2))
        .px(px(16.))
        .py(px(14.))
}

/// The key drawn as the one file it is, with what to do with it under it.
fn key_file(name: &'static str, under: Div, end: Option<AnyElement>, buttons: Div) -> Div {
    div()
        .w_full()
        .debug_selector(|| "delu-key-file".into())
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .rounded(px(10.))
        .border_1()
        .border_color(delu::color(Token::Rule2))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(crate::design::icon(
                    "file-text",
                    24.,
                    delu::color(Token::Ink),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_weight(FontWeight(650.))
                                .text_color(delu::color(Token::Ink))
                                .child(name),
                        )
                        .child(under),
                )
                .children(end),
        )
        .child(buttons)
}

fn print_button(cx: &Context<Workspace>) -> Button {
    crate::settings::button("delu-key-print", "Print")
        .debug_name("delu-key-print")
        .icon("printer")
        .on_click(cx.listener(|w, _, window, cx| w.dsync_print_recovery(window, cx)))
}

fn replacing_line() -> AnyElement {
    dim("Your old key stops working. Finish deletes the old synced copy and makes the new one.")
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{HalfWay, end_half, own_server};
    use crate::delu_sync::prefs::{Made, SyncPrefs};

    fn tied_to(address: &str) -> SyncPrefs {
        SyncPrefs {
            delu_vault_origin: address.to_owned(),
            delu_made: Some(Made {
                address: "https://delupad-sync.mika.workers.dev".to_owned(),
                ..Made::default()
            }),
            ..SyncPrefs::default()
        }
    }

    /// A restore ties this device to the same server again: Reset and Remove stay on offer.
    #[test]
    fn the_server_made_here_stays_known_after_a_restore() {
        let mut p = tied_to("https://delupad-sync.mika.workers.dev");
        end_half(&mut p);
        assert!(p.made().is_some());
    }

    #[test]
    fn a_move_to_another_server_forgets_the_one_made_here() {
        let mut p = tied_to("https://sync.example.com");
        end_half(&mut p);
        assert!(p.delu_made.is_none());
    }

    #[test]
    fn a_server_typed_by_hand_is_ones_own() {
        let typed = HalfWay {
            server: "https://sync.example.com".to_owned(),
            ..HalfWay::default()
        };
        let made = HalfWay {
            cloudflare: true,
            ..typed.clone()
        };
        assert!(own_server(Some(&typed)));
        assert!(!own_server(Some(&made)));
    }
}
