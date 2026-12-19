//! The consent sheet, the hold it leaves, and the banner that says so (audit F6, design
//! `docs/design/privacy-ux.md` §2 and §3).
//!
//! One sheet, asked once ever for this library (ux-simplify slice 13). Until it is confirmed,
//! nothing from Delu leaves the device: automatic reads do not run, relation checks wait, and
//! voice routing keeps its local answer. The sheet still names the current provider, host and
//! model; switching provider or note, or crossing the daily cap, never asks again. The choice
//! is saved with the other local preferences, not in a note or `.delu/`.
//!
//! The layer follows the voice card's pattern: a `focus::Scope` holds the keyboard while it is
//! open, a flat scrim takes the click, and the card is deferred over the window (Zed's dialog).

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::app::Workspace;
use crate::delu_mobile::{self, Layout};
use crate::delu_settings::{Cadence, Provider, ReaderPrefs};
use crate::delu_theme::{self as delu, Token};

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// What opened the sheet, and so what runs once it is confirmed. `None` is a review or a key save:
/// there is no request waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Check me.
    CheckMe,
    /// An automatic read that became due while the hold was on.
    AutoRead,
    /// A relation check from the Graph's Check, in the window that pressed it.
    Relations(EntityId),
    #[cfg(feature = "voice")]
    /// A voice filing's "Ask your model which note".
    VoiceRoute,
    #[cfg(feature = "voice")]
    /// Delu's title suggestion for a filed voice note.
    VoiceTitle,
    #[cfg(feature = "voice")]
    /// The automatic read of the paragraphs a voice filing added (and its retry).
    VoiceRead {
        /// The voice note's id.
        id: String,
        /// What filing changed, to read the new paragraphs again.
        filed: delu_voice::Filed,
    },
    /// Argue back: the author's words, sent once the sheet is confirmed.
    Reply {
        /// The note being answered.
        id: String,
        /// The author's reply.
        body: String,
    },
}

/// One window's sheet. An App can hold several windows; each has its own pending request, cadence
/// and banner, and the sheet is drawn only in the window that opened it.
struct Sheet {
    open: bool,
    pending: Option<Action>,
    /// The choice shown in the sheet; confirming writes it to the saved cadence.
    cadence: Cadence,
    /// The provider the sheet described when it opened. The answer is once ever, but the card keeps
    /// naming these facts even if another window picks a different provider while it is up.
    provider: Provider,
    /// The banner's × hides it for this run; a new launch brings it back while the hold remains.
    banner_hidden: bool,
    /// An automatic read may open the sheet. `Not now` clears it (and saves the decline):
    /// after that only the user's own Check me or Review opens the sheet (privacy-ux §0).
    auto_open: bool,
    scope: Option<crate::design::focus::Scope>,
}

impl Sheet {
    fn new() -> Self {
        Self {
            open: false,
            pending: None,
            cadence: Cadence::default(),
            provider: Provider::default(),
            banner_hidden: false,
            auto_open: true,
            scope: None,
        }
    }
}

/// One window's state, with a weak handle so a closed window's sheet can be dropped without
/// reading (or updating) the window that closed.
struct Entry {
    id: EntityId,
    workspace: WeakEntity<Workspace>,
    sheet: Sheet,
}

/// The app's sheets, one per window.
#[derive(Default)]
pub(crate) struct ConsentUi {
    sheets: Vec<Entry>,
}

fn sheet_mut(ui: &mut ConsentUi, id: EntityId, workspace: WeakEntity<Workspace>) -> &mut Sheet {
    let at = ui.sheets.iter().position(|e| e.id == id);
    let at = at.unwrap_or_else(|| {
        ui.sheets.push(Entry {
            id,
            workspace,
            sheet: Sheet::new(),
        });
        ui.sheets.len() - 1
    });
    &mut ui.sheets[at].sheet
}

fn sheet(ui: &ConsentUi, id: EntityId) -> Option<&Sheet> {
    ui.sheets.iter().find(|e| e.id == id).map(|e| &e.sheet)
}

fn sheet_at(ui: &mut ConsentUi, id: EntityId) -> Option<&mut Sheet> {
    ui.sheets
        .iter_mut()
        .find(|e| e.id == id)
        .map(|e| &mut e.sheet)
}

impl Global for ConsentUi {}

fn ensure(cx: &mut App) {
    if !cx.has_global::<ConsentUi>() {
        cx.set_global(ConsentUi::default());
    }
}

/// Drop the sheets of windows that have closed. Runs in the layer that already draws every frame,
/// so no timer is added; the Vec stays bounded by the live windows. A weak handle upgrades only
/// while the window's Workspace exists; nothing is read or updated.
fn prune(cx: &mut App) {
    if cx.try_global::<ConsentUi>().is_some() {
        cx.global_mut::<ConsentUi>()
            .sheets
            .retain(|e| e.workspace.upgrade().is_some());
    }
}

/// How many windows hold sheet state, for the pruning test.
#[cfg(test)]
pub(crate) fn sheet_count(cx: &App) -> usize {
    cx.try_global::<ConsentUi>().map_or(0, |u| u.sheets.len())
}

/// Whether this window's sheet is on screen (the root takes Esc and ↩ before the layers under it).
pub(crate) fn is_open(cx: &App, id: EntityId) -> bool {
    cx.try_global::<ConsentUi>()
        .and_then(|u| sheet(u, id))
        .is_some_and(|s| s.open)
}

/// Whether automatic work may open this window's sheet (false after `Not now`, in this
/// window and in the saved preferences: privacy-ux §0).
pub(crate) fn auto_allowed(cx: &App, id: EntityId) -> bool {
    !crate::settings::prefs().reader.consent_declined
        && cx
            .try_global::<ConsentUi>()
            .and_then(|u| sheet(u, id))
            .is_none_or(|s| s.auto_open)
}

/// The banner's ×, for the tests.
#[cfg(test)]
pub(crate) fn hide_banner(cx: &mut App, id: EntityId) {
    ensure(cx);
    if let Some(sheet) = sheet_at(cx.global_mut::<ConsentUi>(), id) {
        sheet.banner_hidden = true;
    }
}

/// Whether this window's banner was closed by its ×.
pub(crate) fn banner_hidden(cx: &App, id: EntityId) -> bool {
    cx.try_global::<ConsentUi>()
        .and_then(|u| sheet(u, id))
        .is_some_and(|s| s.banner_hidden)
}

/// The provider the open sheet names, for the tests.
#[cfg(test)]
pub(crate) fn named_provider(cx: &App, id: EntityId) -> Option<crate::delu_settings::Provider> {
    cx.try_global::<ConsentUi>()
        .and_then(|u| sheet(u, id))
        .filter(|s| s.open)
        .map(|s| s.provider)
}

/// The pending action, for the tests.
#[cfg(test)]
pub(crate) fn pending(cx: &App, id: EntityId) -> Option<Action> {
    cx.try_global::<ConsentUi>()
        .and_then(|u| sheet(u, id))
        .and_then(|s| s.pending.clone())
}

/// Opens the sheet for a request the user made (Check me, Review, Argue back, Check relations).
/// Returns true when it opened (the caller must not send).
pub(crate) fn request(action: Action, cx: &mut Context<Workspace>) -> bool {
    if !live_held(cx) {
        return false;
    }
    let id = cx.entity_id();
    let workspace = cx.entity().downgrade();
    open_app(Some(action), true, id, workspace, cx, false, None);
    true
}

/// Opens the sheet for a send that became due by itself (an automatic read, voice routing, a
/// title). After `Not now` these never reopen it. Returns true when it opened.
pub(crate) fn request_auto(action: Action, cx: &mut Context<Workspace>) -> bool {
    let id = cx.entity_id();
    if !live_held(cx) {
        return false;
    }
    // The sheet is already up (the person opened it with Review or a send of their
    // own): this request joins it as the held one, declined auto-open or not. Only
    // opening the sheet by itself is what “Not now” turns off (privacy-ux §0).
    if !is_open(cx, id) && !auto_allowed(cx, id) {
        return false;
    }
    let workspace = cx.entity().downgrade();
    open_app(Some(action), false, id, workspace, cx, false, None);
    true
}

/// Opens the sheet for the Graph's Check. It is a person's action, but a relation pass is not an
/// automatic read: the window's `Not now` is kept. Also the path for a
/// stale yes (answered an older sheet that did not name the pairs):
/// ordinary reads stay consented, pairs wait for this sheet.
pub(crate) fn request_relations(cx: &mut Context<Workspace>) -> bool {
    let stale = {
        let prefs = crate::settings::prefs().reader;
        crate::delu_settings::relations_consent_stale(
            &prefs,
            Some(&crate::delu_settings::reader_choice(cx)),
        )
    };
    if !live_held(cx) && !stale {
        return false;
    }
    let id = cx.entity_id();
    let workspace = cx.entity().downgrade();
    open_app(
        Some(Action::Relations(id)),
        false,
        id,
        workspace,
        cx,
        stale,
        None,
    );
    true
}

/// Opens the sheet for the banner's Review: no request is waiting.
pub(crate) fn review(cx: &mut Context<Workspace>) {
    if live_held(cx) {
        let id = cx.entity_id();
        let workspace = cx.entity().downgrade();
        open_app(None, true, id, workspace, cx, false, None);
    }
}

/// The hold from the settings as they are now, not the reader's cached copy: a key saved in Settings
/// is real before the note behind it has drawn again.
pub(crate) fn live_held(cx: &mut App) -> bool {
    let prefs = crate::settings::prefs().reader;
    let choice = crate::delu_settings::reader_choice(cx);
    crate::delu_settings::consent_held(&prefs, Some(&choice))
}

fn open_app(
    pending: Option<Action>,
    explicit: bool,
    id: EntityId,
    workspace: WeakEntity<Workspace>,
    cx: &mut App,
    // A stale relations yes: the sheet returns although ordinary reads
    // are already consented (the caller checked the stale gate).
    stale_yes: bool,
    // The provider the sheet names: the one whose key was just saved, which may not be the
    // one in use yet. `None`: the one in use.
    named: Option<crate::delu_settings::Provider>,
) {
    let prefs = crate::settings::prefs().reader;
    let provider = named.unwrap_or(prefs.provider);
    if !provider.is_remote() || (prefs.is_confirmed() && !stale_yes) {
        return;
    }
    ensure(cx);
    let ui = cx.global_mut::<ConsentUi>();
    let sheet = sheet_mut(ui, id, workspace);
    if !sheet.open {
        sheet.open = true;
        sheet.cadence = prefs.cadence;
        sheet.provider = provider;
    }
    if pending.is_some() {
        sheet.pending = pending;
    }
    if explicit {
        // A person asked, so automatic work may ask again if they dismiss this one.
        sheet.auto_open = true;
    }
}

/// The key was saved or the sign-in finished: the sheet opens (no request yet), in
/// Getting started too (owner, 19 Dec: adding a key there asks right away, not at
/// the first Check me). The flow's card waits under it ([`Workspace::gs_shown`]) and
/// resumes on the same screen when it closes. Agreeing is the one once-ever answer, so
/// the first Check me does not ask again; closing it turns nothing on and Check me asks
/// as it does anywhere else. The flow itself still makes no AI call.
/// A key was just saved for `provider` (the one its field was opened for,
/// which may only be looked at): the consent hold follows that provider.
pub(crate) fn key_saved(
    workspace: &mut Workspace,
    cx: &mut Context<Workspace>,
    provider: crate::delu_settings::Provider,
) {
    let prefs = crate::settings::prefs().reader;
    // After “Not now” a later key save or provider change does not ask again
    // (privacy-ux §0, footnote “Asked once”): only an explicit send or Review reopens
    // the sheet. The banner's Review and Settings still do.
    if prefs.consent_declined {
        return;
    }
    if provider.is_remote()
        && !prefs.is_confirmed()
        && crate::delu_settings::provider_ready(&prefs, provider)
    {
        // The hold now has a real key behind it, so the client's own gate goes on before any sheet.
        workspace.reader_sync_client(cx);
        let id = cx.entity_id();
        let weak = cx.entity().downgrade();
        open_app(None, true, id, weak, cx, false, Some(provider));
    }
}

impl Workspace {
    /// Esc and ↩ on the root, before the editor, a menu or the voice card sees them. True when the
    /// sheet consumed the key.
    pub(crate) fn consent_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_open(cx, cx.entity_id()) {
            return false;
        }
        match key {
            "escape" => self.consent_dismiss(cx),
            "enter" => self.consent_confirm(window, cx),
            _ => return false,
        }
        true
    }

    /// Records the once-ever answer, closes the sheet, and runs the request it held back, once.
    pub(crate) fn consent_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        let (pending, cadence) = {
            let Some(ui) = cx.try_global::<ConsentUi>() else {
                return;
            };
            let Some(sheet) = sheet(ui, id) else { return };
            if !sheet.open {
                return;
            }
            (sheet.pending.clone(), sheet.cadence)
        };
        // The held request is the person's own send: no automatic read may take its place while
        // the settings change below evaluates the gates.
        self.reader.defer_auto = true;
        self.set_pref(
            move |prefs| {
                prefs.reader.confirm();
                prefs.reader.cadence = cadence;
                // The yes turns comparing on for someone who never chose. Written down: what
                // Delu then finds must not be read at the next start as an earlier switch-off.
                if !prefs.graph.ai_relations_decided {
                    prefs.graph.set_ai_relations(true);
                }
            },
            cx,
        );
        // Answering the sheet changes consent: any Undo offer made
        // against the old answer ends (review round 2).
        self.end_switch_offer(cx);
        if cx.try_global::<ConsentUi>().is_some() {
            let ui = cx.global_mut::<ConsentUi>();
            if let Some(sheet) = sheet_at(ui, id) {
                sheet.open = false;
                sheet.pending = None;
            }
        }
        cx.notify();
        // The consent is part of the choice's state: the client's own gate opens before the held
        // request runs.
        self.reader_sync_client(cx);
        let held_a_run = matches!(&pending, Some(Action::CheckMe | Action::Reply { .. }));
        match pending {
            Some(Action::CheckMe) => {
                self.dismiss_soft_keyboard(window, cx);
                self.reader_check_me(cx)
            }
            Some(Action::AutoRead) => self.reader_evaluate(cx),
            Some(Action::Relations(asked_by)) => {
                self.graph
                    .update(cx, |g, cx| g.start_library_pass(asked_by, cx));
            }
            #[cfg(feature = "voice")]
            Some(Action::VoiceRoute) => self.voice_route_ai(cx),
            #[cfg(feature = "voice")]
            Some(Action::VoiceTitle) => self.voice_maybe_title(cx),
            #[cfg(feature = "voice")]
            Some(Action::VoiceRead { id, filed }) => self.voice_read_filed(&id, &filed, cx),
            Some(Action::Reply { id, body }) => {
                // The words are already kept as the card's draft. The note may have been closed
                // or changed under the sheet: then they wait there, unsent.
                if self.reader_has_card(&id, cx) {
                    self.reader_reply(&id, &body, cx);
                }
            }
            None => {}
        }
        self.reader.defer_auto = false;
        // A check or a reply evaluates again when it lands; anything else may read now.
        if !held_a_run {
            self.reader_evaluate(cx);
        }
    }

    /// Not now (also Esc, the scrim and the system back): no consent, the hold stays, the request
    /// that opened it is dropped. The sheet reopens only when the user asks again.
    pub(crate) fn consent_dismiss(&mut self, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        let mut was_open = false;
        if cx.try_global::<ConsentUi>().is_some() {
            let ui = cx.global_mut::<ConsentUi>();
            if let Some(sheet) = sheet_at(ui, id) {
                was_open = sheet.open;
                sheet.open = false;
                sheet.pending = None;
                // Automatic work never opens it again on its own; only Check me or
                // Review does (privacy-ux §0), in this window and after a restart.
                sheet.auto_open = false;
            }
        }
        if was_open {
            self.set_pref(|prefs| prefs.reader.decline(), cx);
            self.end_switch_offer(cx);
        }
        cx.notify();
    }

    /// The sheet and its scope. Drawn over the editor and Settings alike.
    pub(crate) fn consent_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        ensure(cx);
        prune(cx);
        let id = cx.entity_id();
        if !cx
            .try_global::<ConsentUi>()
            .is_some_and(|u| sheet(u, id).is_some())
        {
            return Vec::new();
        }
        let (open, scope) = {
            let ui = cx.global_mut::<ConsentUi>();
            let Some(sheet) = sheet_at(ui, id) else {
                return Vec::new();
            };
            (sheet.open, sheet.scope.take())
        };
        // The sheet and its scrim stay drawn for their exit, the way the drawer and the phone sheet
        // do: they fade (the sheet slides back down on a phone) over `--dur-exit` while the focus
        // goes back on the frame it closes (design/motion.md, "Phone bottom sheet"). Off draws it
        // gone at once and asks for no frame.
        let pres = crate::design::motion::presence("consent", id.as_u64(), open, window);
        // The scope is taken out for `sync` (it needs the window and the app at once), then put back.
        let mut scope = scope.unwrap_or_else(|| crate::design::focus::Scope::new(cx).stay());
        scope.sync(open, window, cx);
        let handle = scope.handle.clone();
        if let Some(sheet) = sheet_at(cx.global_mut::<ConsentUi>(), id) {
            sheet.scope = Some(scope);
        }
        if !pres.shown() {
            return Vec::new();
        }
        let leaving = pres.leaving();
        let (provider, cadence) = {
            let ui = cx.global::<ConsentUi>();
            let sheet = sheet(ui, id).expect("the sheet is open");
            (sheet.provider, sheet.cadence)
        };
        let mut prefs = crate::settings::prefs().reader;
        if prefs.provider != provider {
            prefs.provider = provider;
            prefs.model.clear();
        }
        let layout = delu_mobile::metrics::current();
        let phone = layout == Layout::Compact;
        let medium = layout == Layout::Overlay;
        let touch = phone || medium;
        let width = if phone {
            0.
        } else if medium {
            560.
        } else {
            520.
        };
        let (vw, vh) = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let scrim = div()
            .id("consent-scrim")
            .absolute()
            .inset_0()
            .bg(crate::delu_palette::scrim_color())
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, _, cx| w.consent_dismiss(cx)),
            );
        let card = self.consent_card(&prefs, cadence, phone, medium, touch, vh, cx);
        let card = card
            .debug_selector(|| "consent-sheet".into())
            .w(px(if phone { vw } else { width }))
            .bg(c(Token::Raised))
            .border_1()
            .border_color(c(Token::Rule2))
            .when(phone, |d| {
                d.rounded_t(px(22.))
                    .border_b_0()
                    .shadow(crate::delu_palette::pop_shadow())
            })
            .when(!phone, |d| {
                d.rounded(px(14.)).shadow(crate::delu_palette::pop_shadow())
            })
            .occlude()
            .font_family(crate::theme::ui_family())
            .text_color(c(Token::Ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let card = if phone {
            crate::design::motion::arrive("consent-arrive", card)
                .from(0., 320.)
                .over(crate::design::motion::MEDIUM)
                .leave_if(leaving)
        } else {
            crate::design::motion::arrive("consent-arrive", card)
                .over(crate::design::motion::SHORT)
                .leave_if(leaving)
        };
        let keys = crate::design::focus::trap(
            div()
                .id("consent-keys")
                .key_context("Consent")
                .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                    let k = &ev.keystroke;
                    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                        return;
                    }
                    match k.key.as_str() {
                        "escape" => {
                            w.consent_dismiss(cx);
                            cx.stop_propagation();
                        }
                        "enter" => {
                            w.consent_confirm(window, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                })),
            &handle,
        )
        .child(card);
        // The scrim fades on the same presence as the card, and the card rides over it; both are
        // gone on the same frame, so neither is left on screen a frame past the other.
        let body = div()
            .absolute()
            .inset_0()
            .child(
                crate::design::motion::arrive("consent-scrim-arrive", scrim)
                    .over(crate::design::motion::SHORT)
                    .leave_if(leaving),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .when(phone, |d| d.flex_col().justify_end())
                    .when(!phone, |d| {
                        d.flex_col()
                            .items_center()
                            .pt(px(if medium { 48. } else { 96. }))
                    })
                    .child(keys),
            );
        // On its way out the sheet is paint only: the click that closes it and any press while it
        // fades belong to the page underneath (a fading card must not answer for the place it
        // covers). The decisions themselves (Not now, Turn on Delu, the hold) were taken on the
        // frame of the press; only the fade lingers.
        let body = if leaving.is_some() {
            crate::design::motion::inert(body).into_any_element()
        } else {
            body.into_any_element()
        };
        // The consent sheet is the top modal: above the phone/tablet margin sheet (5), the folder
        // card (5), the guide (6) and the editor's countdown (10/11), under only the toasts (QA 50
        // P2-3: a margin sheet opened over it and covered Turn on Delu and Not now).
        vec![deferred(body).with_priority(12).into_any_element()]
    }

    fn consent_card(
        &self,
        prefs: &ReaderPrefs,
        cadence: Cadence,
        phone: bool,
        medium: bool,
        touch: bool,
        viewport_h: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider = prefs.provider;
        let model = prefs.model();
        let host = provider.host();
        let name = provider.disclosure_name();
        let upstream = provider.upstream(model);
        let extra: Vec<String> = if provider == Provider::ChatGpt {
            let mut v = vec!["Signing in uses auth.openai.com.".to_owned()];
            // The SIWC plan indicator rides in the provider facts (spec §4.1), except
            // on a Free identity-only sign-in, which shares no plan usage.
            if !crate::settings::prefs().reader.chatgpt_is_free() {
                v.push("Using ChatGPT plan".to_owned());
            }
            v
        } else {
            Vec::new()
        };
        let path = provider.delivery_path(model);
        let voice = crate::settings::prefs().voice;
        let voice_on = cfg!(feature = "voice") && (voice.ai_routing || voice.suggest_title);
        let what_sent = what_is_sent();
        let voice_sent = voice_line(voice.ai_routing, voice.suggest_title);
        let key_line = provider.key_line_for(crate::delu_settings::secrets(cx).kept_in());

        let pad = if phone {
            18.
        } else if medium {
            16.
        } else {
            24.
        };
        let heading = div()
            .flex()
            .items_start()
            .gap(px(14.))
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
                            .text_size(px(if phone { 17. } else { 19. }))
                            .line_height(px(if phone { 21. } else { 24. }))
                            .font_weight(FontWeight(700.))
                            .child("Before Delu starts"),
                    )
                    .child(
                        div()
                            .text_size(px(if phone { 15. } else { 13.5 }))
                            .line_height(px(if phone { 22.2 } else { 20.25 }))
                            .text_color(c(Token::Ink2))
                            .child(format!(
                                "Part of your draft goes to {name}. Nothing leaves until you choose."
                            )),
                    ),
            );
        let well = div()
            .mt(px(16.))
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
            .child(path);
        let facts = div()
            .mt(px(16.))
            .flex()
            .flex_col()
            .child(fact(phone, "Goes to", {
                let mut d = div().flex().flex_col().gap(px(2.));
                d = d.child(
                    div()
                        .debug_selector(|| "consent-goes-to-name".into())
                        .text_size(px(13.5))
                        .font_weight(FontWeight(650.))
                        .child(name),
                );
                if !host.is_empty() {
                    d = d.child(
                        div()
                            .debug_selector(|| "consent-goes-to-host".into())
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(c(Token::Ink2))
                            .child(host),
                    );
                }
                d.children(upstream.into_iter().chain(extra).map(|u| {
                    div()
                        .w_full()
                        .pt(px(4.))
                        .text_size(px(13.))
                        .line_height(px(18.85))
                        .text_color(c(Token::Ink2))
                        .child(u)
                }))
            }))
            .child(fact(
                phone,
                "What is sent",
                div()
                    .text_size(px(if phone { 15. } else { 13. }))
                    .line_height(px(if phone { 21.75 } else { 18.85 }))
                    .text_color(c(Token::Ink2))
                    .child(what_sent),
            ))
            .children(voice_on.then(|| {
                fact(
                    phone,
                    "Voice",
                    div()
                        .text_size(px(if phone { 15. } else { 13. }))
                        .line_height(px(if phone { 21.75 } else { 18.85 }))
                        .text_color(c(Token::Ink2))
                        .child(voice_sent),
                )
            }))
            .child(fact(
                phone,
                "Your key",
                div()
                    .debug_selector(|| "consent-your-key".into())
                    .text_size(px(if phone { 15. } else { 13. }))
                    .line_height(px(if phone { 21.75 } else { 18.85 }))
                    .text_color(c(Token::Ink2))
                    .child(key_line),
            ))
            .child(fact(
                phone,
                "When it reads",
                self.cadence_control(cadence, phone, medium, touch, cx),
            ));
        let enter = |id: &'static str, label: &'static str| {
            let h = if phone {
                48.
            } else if medium {
                44.
            } else {
                28.
            };
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(h))
                .flex()
                .when(phone, |d| d.w_full())
                .flex_none()
                .px(px(if h >= 44. { 18. } else { 14. }))
                .items_center()
                .justify_center()
                .rounded(px(if touch { 10. } else { 6. }))
                .cursor_pointer()
                .text_size(px(if phone { 15. } else { 13. }))
                .font_weight(FontWeight(650.))
                .child(label)
        };
        let primary = enter("consent-turn-on", "Turn on Delu")
            .bg(c(Token::Ink))
            .text_color(c(Token::Paper))
            .hover(|s| s.opacity(0.92))
            .on_click(cx.listener(|w, _, window, cx| w.consent_confirm(window, cx)));
        let secondary = enter("consent-not-now", "Not now")
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Raised))
            .text_color(c(Token::Ink))
            .hover(|s| s.bg(c(Token::Paper3)))
            .on_click(cx.listener(|w, _, _, cx| w.consent_dismiss(cx)));
        let buttons = div()
            .mt(px(18.))
            .flex()
            .when(phone, |d| d.flex_col().gap(px(8.)))
            .when(!phone, |d| d.items_center().gap(px(8.)))
            .child(primary)
            .child(secondary);
        let footnote = div()
            .mt(px(10.))
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(11.))
            .line_height(px(15.4))
            .text_color(c(Token::Ink3))
            .child("Delu never writes in your text. Asked once only: a new provider or note does not ask again.");
        let content = div()
            .flex()
            .flex_col()
            .px(px(if phone { 18. } else { pad }))
            .pt(px(if phone { 12. } else { pad }))
            .pb(px(if phone { 8. } else { pad }))
            .children(phone.then(|| {
                div()
                    .mx_auto()
                    .mb(px(12.))
                    .w(px(36.))
                    .h(px(5.))
                    .rounded_full()
                    .bg(c(Token::Rule2))
            }))
            .child(heading)
            .child(well)
            .child(facts);
        // Item 35: on a phone the body scrolls under the pinned footer;
        // a chevron chip on the footer's top edge (and the sticky
        // scrollbar thumb) say there is more below, so "Your key" and
        // the cadence rows are never a silent cliff.
        let scroll = crate::design::scroll::handle("consent-body");
        let more_below =
            phone && f32::from(scroll.offset().y) > -f32::from(scroll.max_offset().y).max(0.) + 0.5;
        let footer = div()
            .relative()
            .flex()
            .flex_col()
            .px(px(if phone { 18. } else { pad }))
            .pt(px(6.))
            .pb(px(if phone { 10. } else { pad }))
            .when(more_below, |d| {
                d.child(
                    div()
                        .debug_selector(|| "consent-more-below".into())
                        .absolute()
                        .top(px(-11.))
                        .left(px(0.))
                        .right(px(0.))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .size(px(22.))
                                .rounded_full()
                                .border_1()
                                .border_color(c(Token::Rule2))
                                .bg(c(Token::Raised))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(crate::design::icon("chevron-down", 12., c(Token::Ink2))),
                        ),
                )
            })
            .child(buttons)
            .child(footnote);
        if phone {
            let safe = delu_mobile::env(cx).safe.bottom;
            div()
                .flex()
                .flex_col()
                // the bottom sheet keeps the top bar visible and the buttons above the safe area
                .max_h(px((viewport_h * 0.92).max(320.)))
                .child(
                    div()
                        .id("consent-body")
                        .debug_selector(|| "consent-body".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .child(content)
                        .child(crate::design::scroll::bar_corners_sticky(
                            "consent-body",
                            &scroll,
                            0.,
                            0.,
                        )),
                )
                .child(footer.pb(px(safe + 10.)))
        } else {
            div().flex().flex_col().child(content).child(footer)
        }
    }

    fn cadence_control(
        &self,
        cadence: Cadence,
        phone: bool,
        medium: bool,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let pick = |c: Cadence, cx: &mut Context<Self>| {
            let id = cx.entity_id();
            ensure(cx);
            if cx.try_global::<ConsentUi>().is_some()
                && let Some(sheet) = sheet_at(cx.global_mut::<ConsentUi>(), id)
            {
                sheet.cadence = c;
            }
            cx.notify();
        };
        if phone {
            let mut col = div().w_full().flex().flex_col();
            for (i, cad) in Cadence::ALL.into_iter().enumerate() {
                let on = cadence == cad;
                col =
                    col.child(
                        div()
                            .id(SharedString::from(format!("consent-cadence-{i}")))
                            .debug_selector(move || cadence_selector(i).to_owned())
                            .h(px(48.))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .when(i > 0, |d| d.border_t_1().border_color(c(Token::Rule)))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(18.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if on { c(Token::Ink) } else { c(Token::Rule3) })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .children(on.then(|| {
                                        div().size(px(10.)).rounded_full().bg(c(Token::Ink))
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .text_color(c(Token::Ink))
                                    .child(cad.label()),
                            )
                            .on_click(cx.listener(move |_, _, _, cx| pick(cad, cx))),
                    );
            }
            col = col.child(
                div()
                    .px(px(10.))
                    .pb(px(8.))
                    .text_size(px(12.5))
                    .line_height(px(17.))
                    .text_color(c(Token::Ink3))
                    .debug_selector(|| "consent-cadence-note".into())
                    .child(cadence.consequence()),
            );
            return col;
        }
        let mut seg = div()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .border_1()
            .border_color(c(Token::Rule2))
            .rounded(px(if touch { 10. } else { 6. }))
            .bg(c(Token::Paper2));
        for (i, cad) in Cadence::ALL.into_iter().enumerate() {
            let on = cadence == cad;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("consent-cadence-{i}")))
                    .debug_selector(move || cadence_selector(i).to_owned())
                    .h(px(if medium { 44. } else { 28. }))
                    .px(px(if medium { 10. } else { 4. }))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(if touch { 8. } else { 4. }))
                    .text_size(px(if medium { 14. } else { 12. }))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(c(Token::Ink))
                    .font_weight(if on {
                        FontWeight(650.)
                    } else {
                        FontWeight::MEDIUM
                    })
                    .when(on, |d| {
                        d.bg(c(Token::Raised)).shadow(vec![BoxShadow {
                            color: hsla(0., 0., 0., 0.07),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(2.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                    })
                    .child(cad.label())
                    .on_click(cx.listener(move |_, _, _, cx| pick(cad, cx))),
            );
        }
        div().flex().flex_col().gap(px(6.)).child(seg).child(
            div()
                .text_size(px(12.5))
                .line_height(px(17.))
                .text_color(c(Token::Ink3))
                .debug_selector(|| "consent-cadence-note".into())
                .child(cadence.consequence()),
        )
    }
}

/// A static name for a cadence row (the tests find each one by it).
fn cadence_selector(i: usize) -> &'static str {
    match i {
        0 => "consent-cadence-0",
        1 => "consent-cadence-1",
        _ => "consent-cadence-2",
    }
}

/// A fact: a label column and its value on desktop and tablet; stacked on a phone.
fn fact(phone: bool, label: &'static str, value: impl IntoElement) -> Div {
    if phone {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(12.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink3))
                    .child(label),
            )
            .child(value)
    } else {
        div()
            .flex()
            .gap(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .child(
                div()
                    .w(px(96.))
                    .flex_none()
                    .text_size(px(12.))
                    .line_height(px(18.85))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink3))
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
    }
}

/// The banner above the note: one strip, Doc view only, while the hold remains.
impl Workspace {
    /// Whether the banner is on screen in this window. While it is, it is the
    /// one place the permission sentence is said.
    pub(crate) fn consent_banner_up(&self, cx: &App, id: EntityId) -> bool {
        self.view == crate::app::View::Doc
            && !self.reader.read_only
            && !self.focus_mode.on()
            && self.reader.consent_held
            && !banner_hidden(cx, id)
    }

    /// The sentence and helping button the bar's popover and the phone's
    /// comments sheet draw: the reader's, unless the banner already says it.
    pub(crate) fn bar_sentence(
        &self,
        cx: &App,
        window: EntityId,
    ) -> Option<(String, Option<crate::delu_reader::state::SentenceAction>)> {
        if self.consent_banner_up(cx, window) {
            return None;
        }
        self.reader.sentence(cx, window)
    }

    pub(crate) fn consent_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The banner's × is per window even before a sheet exists.
        ensure(cx);
        let id = cx.entity_id();
        if !cx
            .try_global::<ConsentUi>()
            .is_some_and(|u| sheet(u, id).is_some())
        {
            let workspace = cx.entity().downgrade();
            sheet_mut(cx.global_mut::<ConsentUi>(), id, workspace);
        }
        if !self.consent_banner_up(cx, id) {
            return None;
        }
        let phone = delu_mobile::metrics::current() == Layout::Compact;
        let text = crate::delu_reader::state::say::PERMISSION;
        Some(
            div()
                .id("consent-banner")
                .debug_selector(|| "consent-banner".into())
                .flex_none()
                .h(px(if phone { 56. } else { 36. }))
                .px(px(if phone { 14. } else { 20. }))
                .flex()
                .items_center()
                .gap(px(10.))
                .bg(c(Token::Paper2))
                .border_b_1()
                .border_color(c(Token::Rule))
                .font_family(crate::theme::ui_family())
                .text_size(px(if phone { 13.5 } else { 12.5 }))
                .line_height(px(17.5))
                .text_color(c(Token::Ink2))
                .child(div().flex_1().min_w_0().child(text))
                .child(crate::design::focus::focusable(
                    div()
                        .id("consent-banner-review")
                        .debug_selector(|| "consent-banner-review".into())
                        .role(Role::Button)
                        .aria_label("Review")
                        .relative()
                        .flex_none()
                        .h(px(if phone { 32. } else { 24. }))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(c(Token::Rule2))
                        .bg(c(Token::Raised))
                        .text_size(px(12.))
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink))
                        .cursor_pointer()
                        .child("Review")
                        .on_click(cx.listener(|_, _, _, cx| crate::delu_consent::review(cx))),
                    6.,
                ))
                .child(
                    div()
                        .id("consent-banner-hide")
                        .flex_none()
                        .size(px(if phone { 44. } else { 24. }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(c(Token::Ink3))
                        .child("\u{d7}")
                        .on_click(cx.listener(|_, _, _, cx| {
                            let id = cx.entity_id();
                            if cx.try_global::<ConsentUi>().is_some()
                                && let Some(sheet) = sheet_at(cx.global_mut::<ConsentUi>(), id)
                            {
                                sheet.banner_hidden = true;
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }
}

/// The sheet's "What is sent" row: every kind of send that consent opens, not only the reads
/// (A09-06; Article 6.5). Voice sends have their own row ([`voice_line`]).
fn what_is_sent() -> String {
    "The paragraphs Delu reads, with the note\u{2019}s title. For contradictions: up to five \
     passages from earlier notes, 800 characters each. Check relations in the Graph: passages \
     from pairs of your notes."
        .to_owned()
}

/// The sheet's "Voice" row for the voice sends that are on: filing asks with the words and note
/// titles, a suggested title sends the transcript.
fn voice_line(routing: bool, titles: bool) -> String {
    match (routing, titles) {
        (true, true) => {
            "Voice notes filed with \u{201c}Ask your model which note\u{201d} send your \
             words and up to eight note titles. A suggested title sends the transcript."
                .to_owned()
        }
        (true, false) => "Voice notes filed with \u{201c}Ask your model which note\u{201d} send \
             your words and up to eight note titles."
            .to_owned(),
        (false, true) => "A suggested title for a voice note sends its transcript.".to_owned(),
        (false, false) => String::new(),
    }
}

#[cfg(test)]
mod what_is_sent_tests {
    use super::{voice_line, what_is_sent};

    /// A09-06: the sheet names the relation checks and the title that go with a read, not only
    /// the paragraphs, and a voice title says it sends the transcript.
    #[test]
    fn the_sheet_names_every_send_consent_opens() {
        let s = what_is_sent();
        assert!(s.contains("paragraphs Delu reads"), "{s}");
        assert!(s.contains("title"), "{s}");
        assert!(s.contains("Check relations"), "{s}");
        assert!(voice_line(false, true).contains("transcript"));
        assert!(voice_line(true, false).contains("eight note titles"));
        assert!(voice_line(false, false).is_empty());
    }
}
