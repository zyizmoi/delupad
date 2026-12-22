//! The consent sheet, the hold it leaves, and the banner that says so (audit F6).
//!
//! One sheet, one yes. Until it is confirmed, nothing
//! from Delu leaves the device: automatic reads do not run, relation checks wait, voice routing
//! keeps its local answer and no download starts by itself. After it everything Delu does with
//! AI is on, except what the person switched off themselves. Switching provider or note, or
//! crossing the daily cap, never asks again; a yes for a model on this computer does not cover
//! a provider on the internet. The choice is saved with the other local preferences, not in a
//! note or `.delu/`.
//!
//! The layer follows the voice card's pattern: a `focus::Scope` holds the keyboard while it is
//! open, a flat scrim takes the click, and the card is deferred over the window (Zed's dialog).

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::app::Workspace;
use crate::clock::Instant;
use crate::delu_mobile::{self, Layout};
use crate::delu_settings::{Provider, ReaderPrefs};
use crate::delu_sync::{EmbedPhase, SimilarFiles};
use crate::delu_theme::{self as delu, Token};

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// Input protection: the sheet takes no press until it has stood in one place this long, and then
/// only a press that began after that. A second quick tap where the keyboard's Return was, or an
/// Enter held from the key field, is not permission. Browsers guard permission prompts the same
/// way: Chrome's `InputEventActivationProtector` ignores input for the double-click interval after
/// a prompt is shown and starts again when it moves, and Firefox's `PopupNotifications` does so
/// with `security.notification_enable_delay`.
const STILL: Duration = Duration::from_millis(500);

/// What the open sheet knows about the presses on it.
#[derive(Clone, Copy, Default)]
struct Presses {
    /// The card's box, and since when it has been there.
    placed: Option<(Bounds<Pixels>, Instant)>,
    /// When the finger now down (or last lifted) touched the screen.
    touched: Option<Instant>,
    /// When the press in hand began.
    pressed: Option<Instant>,
    /// The Enter or Space in hand began on the still sheet and is no repeat.
    key: bool,
}

impl Presses {
    /// The card was drawn at `bounds`: appearing and moving start the wait again.
    fn place(&mut self, bounds: Bounds<Pixels>, now: Instant) {
        if self.placed.is_none_or(|(at, _)| at != bounds) {
            self.placed = Some((bounds, now));
        }
    }

    /// Whether a press beginning at `began` finds the sheet settled.
    fn settled(&self, began: Instant) -> bool {
        self.placed
            .is_some_and(|(_, since)| began.saturating_duration_since(since) >= STILL)
    }

    /// Whether the pointer press in hand is deliberate. Spends it.
    fn take_press(&mut self) -> bool {
        self.pressed.take().is_some_and(|began| self.settled(began))
    }

    /// Whether this click is a deliberate answer. Spends what it was made of.
    fn take(&mut self, click: &ClickEvent) -> bool {
        match click {
            ClickEvent::Keyboard(_) => std::mem::take(&mut self.key),
            ClickEvent::Mouse(_) | ClickEvent::Touch(_) => self.take_press(),
        }
    }
}

/// Watches the card: where it stands, and when each press on the window begins.
fn press_watch(id: EntityId) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| {
            if let Some(p) = presses(cx, id) {
                p.place(bounds, crate::clock::now());
            }
        },
        move |_, _, window, _| {
            // A finger's tap reaches elements as a press and a release together, at the lift:
            // the touch drag offered as it lands is where it began.
            window.on_mouse_event(move |ev: &TouchDragEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && ev.phase == TouchPhase::Started
                    && let Some(p) = presses(cx, id)
                {
                    p.touched = Some(crate::clock::now());
                }
            });
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && let Some(p) = presses(cx, id)
                {
                    p.pressed = Some(p.touched.take().unwrap_or_else(crate::clock::now));
                }
            });
        },
    )
    .absolute()
    .inset_0()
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
    /// A row's switch on the Delu AI page, pressed before the yes.
    TurnOn(Row),
    /// Turn on at the end of the Connections list, pressed before the yes.
    LineTurnOn,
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

/// The rows of the Delu AI page that need the yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// Ask questions about my writing.
    Ask,
    /// Spot where notes agree or disagree.
    Agree,
}

/// One window's sheet. An App can hold several windows; each has its own pending request
/// and banner, and the sheet is drawn only in the window that opened it.
struct Sheet {
    open: bool,
    pending: Option<Action>,
    /// The provider the sheet described when it opened. The answer is once ever, but the card keeps
    /// naming these facts even if another window picks a different provider while it is up.
    provider: Provider,
    /// The banner's × hides it for this run; a new launch brings it back while the hold remains.
    banner_hidden: bool,
    /// An automatic read may open the sheet. `Not now` clears it (and saves the decline):
    /// after that only the user's own Check me or Review opens the sheet (privacy-ux §0).
    auto_open: bool,
    scope: Option<crate::design::focus::Scope>,
    presses: Presses,
}

impl Sheet {
    fn new() -> Self {
        Self {
            open: false,
            pending: None,
            provider: Provider::default(),
            banner_hidden: false,
            auto_open: true,
            scope: None,
            presses: Presses::default(),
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

fn presses(cx: &mut App, id: EntityId) -> Option<&mut Presses> {
    sheet_at(cx.global_mut::<ConsentUi>(), id).map(|s| &mut s.presses)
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
    // "Ask questions about my writing" is off: Check me says so instead of reading.
    if matches!(action, Action::CheckMe) && !crate::settings::prefs().reader.questions_enabled {
        crate::delu_ai_rows::say_questions_off(cx);
        return true;
    }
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
    if matches!(action, Action::AutoRead) && !crate::settings::prefs().reader.questions_enabled {
        return true;
    }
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
    // A provider on the internet, or a model on this computer.
    let asks = provider.is_remote()
        || (named.is_none() && crate::delu_settings::effective_provider(&prefs).is_local());
    if !asks || (prefs.is_confirmed() && !stale_yes) {
        return;
    }
    ensure(cx);
    let ui = cx.global_mut::<ConsentUi>();
    let sheet = sheet_mut(ui, id, workspace);
    if !sheet.open {
        sheet.open = true;
        sheet.provider = provider;
        sheet.presses = Presses::default();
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
    if (provider.is_local()
        || (provider.is_remote() && crate::delu_settings::provider_ready(&prefs, provider)))
        && !prefs.is_confirmed()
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
    /// sheet consumed the key. ↩ never says yes by itself: the sheet takes the focus, not its
    /// button, so a ↩ pressed in the key field cannot answer it. On a focused button it is the
    /// button's own.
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
            "enter" => return !self.consent_on_button(cx.entity_id(), window, cx),
            _ => return false,
        }
        true
    }

    /// Whether one of the open sheet's buttons holds the focus.
    fn consent_on_button(&self, id: EntityId, window: &Window, cx: &App) -> bool {
        cx.try_global::<ConsentUi>()
            .and_then(|u| sheet(u, id))
            .and_then(|s| s.scope.as_ref())
            .is_some_and(|s| !s.handle.is_focused(window) && s.handle.contains_focused(window, cx))
    }

    /// Whether the yes would name the 30 MB download: similar notes are wanted, the files are
    /// not known to be here and nothing is fetching them already.
    pub(crate) fn consent_names_download(&self) -> bool {
        let facts = self.similar_facts();
        facts.wanted
            && facts.device != crate::delu_sync::capability::MeaningSearch::DesktopOnly
            && facts.files != SimilarFiles::Kept
            && !facts.armed
            && matches!(facts.phase, EmbedPhase::Off | EmbedPhase::Failed(_))
    }

    /// Records the once-ever answer, closes the sheet, and runs the request it held back, once.
    pub(crate) fn consent_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        let pending = {
            let Some(ui) = cx.try_global::<ConsentUi>() else {
                return;
            };
            let Some(sheet) = sheet(ui, id) else { return };
            if !sheet.open {
                return;
            }
            sheet.pending.clone()
        };
        // What the sheet named is part of the yes: asked before the yes changes anything.
        let download = self.consent_names_download();
        // The held request is the person's own send: no automatic read may take its place while
        // the settings change below evaluates the gates.
        self.reader.defer_auto = true;
        self.set_pref(
            |prefs| {
                prefs.reader.confirm();
                // The yes turns comparing on for someone who never chose. Written down: what
                // Delu then finds must not be read at the next start as an earlier switch-off.
                if !prefs.graph.ai_relations_decided {
                    prefs.graph.set_ai_relations(true);
                }
                // This sheet names the skipped folders: the one-time line has nothing to add.
                prefs.reader.skip_notice_seen = true;
            },
            cx,
        );
        self.similar_after_yes(download, cx);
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
        self.gx_answered_in_set_up();
        match pending {
            Some(Action::CheckMe) => {
                self.dismiss_soft_keyboard(window, cx);
                self.reader_check_me(cx)
            }
            Some(Action::AutoRead) => self.reader_evaluate(cx),
            Some(Action::TurnOn(Row::Ask)) => {
                self.set_pref(|prefs| prefs.reader.questions_enabled = true, cx);
            }
            Some(Action::TurnOn(Row::Agree)) => {
                self.set_pref(|prefs| crate::delu_ai_rows::set_agree(prefs, true), cx);
            }
            Some(Action::Relations(asked_by)) => {
                self.graph
                    .update(cx, |g, cx| g.start_library_pass(asked_by, cx));
            }
            Some(Action::LineTurnOn) => {
                self.gx_line_turn_on(cx);
                if let Some(line) = self.gx.line.pressed.take() {
                    self.gx_line_done(line, cx);
                }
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
            self.gx_answered_in_set_up();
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
        // On the sheet's first frame the keyboard goes: the sheet's buttons need the room.
        if open
            && presses(cx, id).is_some_and(|p| p.placed.is_none())
            && delu_mobile::env(cx).keyboard > 0.
        {
            window.dismiss_virtual_keyboard();
            #[cfg(test)]
            {
                self.mobile.keyboard_hides = self.mobile.keyboard_hides.wrapping_add(1);
            }
        }
        if !pres.shown() {
            return Vec::new();
        }
        let leaving = pres.leaving();
        let provider = {
            let ui = cx.global::<ConsentUi>();
            sheet(ui, id).expect("the sheet is open").provider
        };
        // Look once for the files, so the sheet names a download only when there is one.
        if self.sync.similar_files == SimilarFiles::Unchecked {
            let ws = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let _ = ws.update(cx, |w, cx| w.similar_check(cx));
            })
            .detach();
        }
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
                cx.listener(move |w, _, _, cx| {
                    if presses(cx, id).is_some_and(Presses::take_press) {
                        w.consent_dismiss(cx);
                    }
                }),
            );
        let card = self.consent_card(&prefs, phone, medium, touch, vh, window, cx);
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
            .relative()
            .child(press_watch(id))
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
                .capture_key_down(cx.listener(move |_, ev: &KeyDownEvent, _, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space")
                        && let Some(p) = presses(cx, id)
                    {
                        p.key = !ev.is_held && p.settled(crate::clock::now());
                    }
                }))
                .on_key_down(cx.listener(|w, ev: &KeyDownEvent, _, cx| {
                    let k = &ev.keystroke;
                    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                        return;
                    }
                    if k.key == "escape" {
                        w.consent_dismiss(cx);
                        cx.stop_propagation();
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
                    // a keyboard still up from a key field must not cover the two answers
                    .pb(px(delu_mobile::insets::keyboard()))
                    .when(phone, |d| d.flex_col().justify_end())
                    .when(!phone, |d| {
                        let safe = delu_mobile::insets::safe();
                        d.flex_col()
                            .items_center()
                            .pl(px(safe.left))
                            .pr(px(safe.right))
                            .pt(px(card_top(medium)))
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
        // card (5), the guide (6), the editor's countdown (10/11) and the toasts (20), so nothing
        // covers Turn on Delu or Not now.
        vec![deferred(body).with_priority(21).into_any_element()]
    }

    fn consent_card(
        &self,
        prefs: &ReaderPrefs,
        phone: bool,
        medium: bool,
        touch: bool,
        viewport_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let asked_in = cx.entity_id();
        let provider = prefs.provider;
        let local = provider.is_local();
        let pad = if phone {
            18.
        } else if medium {
            16.
        } else {
            24.
        };
        let title = if local {
            LOCAL_TITLE.to_owned()
        } else {
            format!("What Delu sends to {}", provider.disclosure_name())
        };
        let heading = div()
            .flex()
            .items_center()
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
                    .debug_selector(|| "consent-title".into())
                    .flex_1()
                    .min_w_0()
                    .text_size(px(if phone { 17. } else { 19. }))
                    .line_height(px(if phone { 21. } else { 24. }))
                    .font_weight(FontWeight(700.))
                    .child(title),
            );
        let line = |id: &'static str| {
            div()
                .debug_selector(move || id.into())
                .text_size(px(if phone { 15. } else { 13.5 }))
                .line_height(px(if phone { 22.2 } else { 20.25 }))
                .text_color(c(Token::Ink2))
        };
        // The bold first words say which text goes; the rest says how much of it.
        let goes = |id: &'static str, lead: &'static str, rest: &'static str| {
            let strong = HighlightStyle {
                color: Some(c(Token::Ink)),
                font_weight: Some(FontWeight(650.)),
                ..Default::default()
            };
            line(id).child(
                StyledText::new(format!("{lead} {rest}"))
                    .with_highlights([(0..lead.len(), strong)]),
            )
        };
        let mut body = div()
            .mt(px(16.))
            .pt(px(14.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .flex()
            .flex_col()
            .gap(px(10.));
        if local {
            let found = crate::delu_settings::local_found_for(cx, provider);
            let app = crate::delu_settings::sentence_provider_name(provider, prefs, found.as_ref());
            body = body.child(line("consent-local").child(local_body(&app)));
        } else {
            body = body
                .child(goes("consent-writing", WRITING_LEAD, WRITING_REST))
                .child(goes("consent-passages", PASSAGES_LEAD, PASSAGES_REST));
            // A gateway hands the text on: that other company is named too.
            if let Some(upstream) = provider.upstream(prefs.model()) {
                body = body.child(line("consent-upstream").child(upstream));
            }
        }
        let voice = crate::settings::prefs().voice;
        if cfg!(feature = "voice") && (voice.ai_routing || voice.suggest_title) {
            body = body.child(
                line("consent-voice").child(voice_line(voice.ai_routing, voice.suggest_title)),
            );
        }
        if !local {
            let folders = crate::settings::prefs().graph.ignore_folders;
            // A plan sign-in spends the plan, not money.
            let plan =
                provider == Provider::ChatGpt && !crate::settings::prefs().reader.chatgpt_is_free();
            body = body.child(line("consent-limit").child(limit_line(
                &folders,
                plan,
                prefs.daily_cap_cents,
            )));
        }
        if self.consent_names_download() {
            body = body.child(line("consent-download").child(DOWNLOAD_LINE));
        }
        body = body.child(
            line("consent-switch-off")
                .text_color(c(Token::Ink3))
                .child(SWITCH_OFF_LINE),
        );
        let mut button =
            |id: &'static str,
             label: &'static str,
             paint: fn(Stateful<Div>) -> Stateful<Div>,
             press: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                let h = if phone {
                    48.
                } else if medium {
                    44.
                } else {
                    28.
                };
                let r = if touch { 10. } else { 6. };
                let face = div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .role(Role::Button)
                    .aria_label(label)
                    .h(px(h))
                    .flex()
                    .when(phone, |d| d.w_full())
                    .flex_none()
                    .px(px(if h >= 44. { 18. } else { 14. }))
                    .items_center()
                    .justify_center()
                    .rounded(px(r))
                    .cursor_pointer()
                    .text_size(px(if phone { 15. } else { 13. }))
                    .font_weight(FontWeight(650.))
                    .child(label)
                    .on_click(cx.listener(move |w, ev, window, cx| {
                        if presses(cx, asked_in).is_some_and(|p| p.take(ev)) {
                            press(w, window, cx)
                        }
                    }));
                crate::design::focus::control(paint(face), r, false, false, false, window, cx)
            };
        let primary = button(
            "consent-turn-on",
            "Turn on Delu",
            |d| {
                d.bg(c(Token::Ink))
                    .text_color(c(Token::Paper))
                    .hover(|s| s.opacity(0.92))
            },
            |w, window, cx| w.consent_confirm(window, cx),
        );
        let secondary = button(
            "consent-not-now",
            "Not now",
            |d| {
                d.border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Raised))
                    .text_color(c(Token::Ink))
                    .hover(|s| s.bg(c(Token::Paper3)))
            },
            |w, _, cx| w.consent_dismiss(cx),
        );
        let buttons = div()
            .mt(px(18.))
            .flex()
            .when(phone, |d| d.flex_col().gap(px(8.)))
            .when(!phone, |d| d.items_center().gap(px(8.)))
            .child(primary)
            .child(secondary);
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
            .child(body);
        // Item 35: on a phone, and in a window too low for the card, the body scrolls under the
        // pinned footer; a chevron chip on the footer's top edge (and the sticky
        // scrollbar thumb) say there is more below, never a silent cliff.
        let scroll = crate::design::scroll::handle("consent-body");
        let more_below =
            f32::from(scroll.offset().y) > -f32::from(scroll.max_offset().y).max(0.) + 0.5;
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
            .child(buttons);
        // The bottom sheet keeps the top bar visible; a centred card stays between the system's
        // bars. Both stand on the keyboard when it is up.
        let keyboard = delu_mobile::insets::keyboard();
        let safe = delu_mobile::insets::safe();
        let max_h = if phone {
            ((viewport_h - keyboard) * 0.92)
                .max(320.)
                .min(viewport_h - keyboard - safe.top)
        } else {
            (viewport_h - card_top(medium) - safe.bottom.max(keyboard) - 16.).max(120.)
        };
        let foot = if phone {
            delu_mobile::insets::page_foot(10.)
        } else {
            pad
        };
        div()
            .flex()
            .flex_col()
            .max_h(px(max_h))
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
            .child(footer.pb(px(foot)))
    }
}

/// Where the centred consent card starts: under the top bar, and at the top of the window when
/// the keyboard leaves no room for that.
fn card_top(medium: bool) -> f32 {
    let top = delu_mobile::insets::safe().top;
    if delu_mobile::insets::keyboard() > 0. {
        top + 8.
    } else {
        top + if medium { 48. } else { 96. }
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

/// The skipped folders this library really has: a saved Journal with no Journal here is not
/// named.
fn skipped_here(folders: &[String], rels: &[&str]) -> Vec<String> {
    folders
        .iter()
        .filter(|f| {
            let prefix = format!("{f}/");
            rels.iter()
                .any(|r| *r == f.as_str() || r.starts_with(&prefix))
        })
        .cloned()
        .collect()
}

/// The one-time line's sentence and the name its second button gives the folders.
fn skip_words(folders: &[String]) -> (String, String) {
    let (named, those) = match folders {
        [one] => (format!("your {one}"), "it"),
        [a, b] => (format!("your {a} and {b}"), "them"),
        many => (format!("{} of your folders", many.len()), "them"),
    };
    (
        format!("Delu no longer reads {named} by itself."),
        format!("Let Delu read {those}"),
    )
}

impl Workspace {
    /// Said once to a person who already uses Delu and has notes in a folder it now skips: the same strip as the permission banner, never in the way of
    /// writing.
    pub(crate) fn skip_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = crate::settings::prefs();
        let owed = p.reader.consent_once
            && !p.reader.skip_notice_seen
            && p.reader.questions_enabled
            && p.reader.provider != Provider::NotConnected;
        if !owed
            || self.view != crate::app::View::Doc
            || self.reader.read_only
            || self.focus_mode.on()
            || self.reader.consent_held
        {
            return None;
        }
        let rels: Vec<&str> = self.entries.iter().map(|e| e.meta.rel.as_str()).collect();
        let folders = skipped_here(&p.graph.ignore_folders, &rels);
        if folders.is_empty() {
            return None;
        }
        let phone = delu_mobile::metrics::current() == Layout::Compact;
        let (says, let_read) = skip_words(&folders);
        let button = |id: &'static str, label: String| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label.clone())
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
                .child(label)
        };
        let keep =
            button("skip-notice-keep", "OK".to_owned()).on_click(cx.listener(|w, _, _, cx| {
                w.set_pref(|p| p.reader.skip_notice_seen = true, cx);
                cx.notify();
            }));
        let read =
            button("skip-notice-read", let_read).on_click(cx.listener(move |w, _, _, cx| {
                let folders = folders.clone();
                w.set_pref(
                    move |p| {
                        p.graph.ignore_folders.retain(|f| !folders.contains(f));
                        p.reader.skip_notice_seen = true;
                    },
                    cx,
                );
                cx.notify();
            }));
        Some(
            div()
                .id("skip-notice")
                .debug_selector(|| "skip-notice".into())
                .flex_none()
                .px(px(if phone { 14. } else { 20. }))
                .py(px(if phone { 10. } else { 6. }))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .bg(c(Token::Paper2))
                .border_b_1()
                .border_color(c(Token::Rule))
                .font_family(crate::theme::ui_family())
                .text_size(px(if phone { 13.5 } else { 12.5 }))
                .line_height(px(17.5))
                .text_color(c(Token::Ink2))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(if phone { 300. } else { 240. }))
                        .child(says),
                )
                // One unit, so the two buttons wrap together under the sentence.
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(8.))
                        .child(crate::design::focus::focusable(keep, 6.))
                        .child(crate::design::focus::focusable(read, 6.)),
                )
                .into_any_element(),
        )
    }
}

// The sheet's words.
const WRITING_LEAD: &str = "What you are writing.";
const WRITING_REST: &str = "The paragraphs Delu asks about, with the note\u{2019}s title.";
const PASSAGES_LEAD: &str = "Passages from your other notes.";
const PASSAGES_REST: &str = "A few short ones at a time, to see which agree and which disagree.";
// A local app may pass text on itself (docs/architecture/network.md), so the sheet claims only
// what Delupad does.
const LOCAL_TITLE: &str = "Delu uses an app on this computer";
const DOWNLOAD_LINE: &str = "Downloads 30 MB once to find similar notes on this device.";
const SWITCH_OFF_LINE: &str = "You can switch off any part in Settings.";

/// What the sheet says for a model on this computer, naming the app it goes to.
fn local_body(app: &str) -> String {
    format!(
        "It reads what you write and compares it with your other notes. Delupad sends it only to \
         {app}, on this computer."
    )
}

/// The folders Delu skips, then what stops it by itself: the day's limit, or for a plan
/// sign-in the plan.
fn limit_line(folders: &[String], plan: bool, cap_cents: u32) -> String {
    let skip = match folders {
        [] => String::new(),
        [one] => format!("Skips your {one} folder unless you press Check me there. "),
        [a, b] => format!("Skips {a} and {b} unless you press Check me there. "),
        many => format!(
            "Skips {} folders unless you press Check me there. ",
            many.len()
        ),
    };
    if plan {
        format!("{skip}Counts toward your plan.")
    } else {
        format!(
            "{skip}Delu stops by itself at {} a day.",
            crate::delu_settings::dollars(cap_cents)
        )
    }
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
mod copy_tests {
    // Not a glob: the module's `gpui::*` would hand `#[test]` to gpui's macro.
    use super::{
        PASSAGES_LEAD, PASSAGES_REST, WRITING_REST, limit_line, local_body, skip_words,
        skipped_here, voice_line,
    };

    #[test]
    fn the_one_time_line_names_the_folders_this_library_has() {
        let f = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let rels = ["Journal/today.fdoc", "Ideas/one.fdoc", "Journalism/a.fdoc"];
        assert_eq!(
            skipped_here(&f(&["Journal", "Work"]), &rels),
            f(&["Journal"])
        );
        assert!(skipped_here(&f(&["Jour"]), &rels).is_empty());
        let words = |names: &[&str]| skip_words(&f(names));
        let both = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            words(&["Journal"]),
            both(
                "Delu no longer reads your Journal by itself.",
                "Let Delu read it"
            )
        );
        assert_eq!(
            words(&["Journal", "Work"]),
            both(
                "Delu no longer reads your Journal and Work by itself.",
                "Let Delu read them"
            )
        );
        assert_eq!(
            words(&["a", "b", "c"]),
            both(
                "Delu no longer reads 3 of your folders by itself.",
                "Let Delu read them"
            )
        );
    }

    #[test]
    fn the_skip_line_names_the_folders_and_the_set_limit() {
        let f = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            limit_line(&f(&["Journal"]), false, 100),
            "Skips your Journal folder unless you press Check me there. Delu stops by itself \
             at $1.00 a day."
        );
        assert!(
            limit_line(&f(&["Journal", "Work"]), false, 250).starts_with("Skips Journal and Work ")
        );
        assert!(limit_line(&f(&["a", "b", "c", "d"]), false, 100).starts_with("Skips 4 folders "));
        assert_eq!(
            limit_line(&[], false, 25),
            "Delu stops by itself at $0.25 a day."
        );
        assert_eq!(limit_line(&[], true, 100), "Counts toward your plan.");
    }

    /// The sheet says both kinds of text that go, and a voice title says it sends the
    /// transcript (A09-06; Constitution 6.5).
    #[test]
    fn the_sheet_names_what_is_sent() {
        assert!(WRITING_REST.contains("paragraphs") && WRITING_REST.contains("title"));
        assert!(PASSAGES_LEAD.contains("other notes") && PASSAGES_REST.contains("disagree"));
        assert!(local_body("LM Studio").ends_with("only to LM Studio, on this computer."));
        assert!(voice_line(false, true).contains("transcript"));
        assert!(voice_line(true, false).contains("eight note titles"));
        assert!(voice_line(false, false).is_empty());
    }
}
