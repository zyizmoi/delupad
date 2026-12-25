//! The workspace's side of voice capture: start, stop, the engine's events, routing, filing and
//! undo. No drawing here (`ui.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_ports::{Availability, SpeechEngine, SpeechEngineKind, SpeechError};
use delu_voice::{
    Actor, KeywordRelevance, NoteKey, NoteText, Phase, RouteContext, Spot, Suggestion, Target,
    Title, VoiceEvent, VoiceNoteId, VoiceRecord, choose_spots,
};
use futures::StreamExt;
use gpui::{Context, Window};

use super::{Surface, Undo, Voice, store};
use crate::app::Workspace;

/// A voice note larger than this is never routed into (a note this big is not a place for one).
const MAX_NOTE_BYTES: u64 = 200_000;
/// Notes read for routing. The reader's mirror reads 300; routing reads the library once per voice note.
const MAX_NOTES: usize = 3_000;
/// All the notes read for one routing together: past this the rest are left out (A12-04).
const MAX_TOTAL_BYTES: u64 = 32_000_000;

/// A note routing may read: everything but its text, taken from the library's list on the UI
/// thread (no file is read there).
struct Candidate {
    key: NoteKey,
    path: PathBuf,
    title: String,
    folder: String,
    modified_ms: i64,
}

/// Reads the candidates' Markdown, off the UI thread. A note over [`MAX_NOTE_BYTES`] or one that
/// cannot be read is left out, and the reading stops at [`MAX_TOTAL_BYTES`].
fn read_candidates(cands: Vec<Candidate>) -> Vec<NoteText> {
    let mut out = Vec::new();
    let mut total = 0u64;
    for c in cands {
        let Ok(len) = delu_doc::vfs::metadata(&c.path).map(|m| m.len()) else {
            continue;
        };
        if len > MAX_NOTE_BYTES {
            continue;
        }
        if total.saturating_add(len) > MAX_TOTAL_BYTES {
            break;
        }
        let Ok(body) = delu_doc::vfs::read_to_string(&c.path) else {
            continue;
        };
        total = total.saturating_add(len);
        out.push(NoteText {
            key: c.key,
            title: c.title,
            aliases: Vec::new(),
            tags: delu_voice::tags_of(&body),
            is_journal: c.folder.starts_with("Journal"),
            folder: c.folder,
            modified_ms: c.modified_ms,
            body,
        });
    }
    out
}

/// The notes the card keeps while it is up: every title (the picker searches them), and the text
/// only of the notes it offers. A note picked later is read when it is taken (`voice_select`).
fn keep_offered(mut notes: Vec<NoteText>, s: &Suggestion) -> Vec<NoteText> {
    for n in &mut notes {
        let offered = s
            .options
            .iter()
            .any(|o| matches!(&o.target, Target::Note(k) if *k == n.key));
        if !offered {
            n.body = String::new();
        }
    }
    notes
}

pub(super) fn now_ms() -> i64 {
    i64::try_from(crate::clock::unix_ms()).unwrap_or(i64::MAX)
}

pub(super) fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// What no platform engine is available: starting says why.
#[cfg_attr(
    target_family = "wasm",
    expect(dead_code, reason = "native-only: the browser build never reaches it")
)]
struct NoEngine;

impl SpeechEngine for NoEngine {
    fn kind(&self) -> SpeechEngineKind {
        SpeechEngineKind::Mock
    }
    fn availability(&self) -> Availability {
        Availability::Unavailable(delu_ports::Unavailable::NoEngine)
    }
    fn set_wake(&mut self, _: delu_ports::SpeechWake) {}
    fn start(&mut self, _: &delu_ports::SpeechOptions) -> Result<(), SpeechError> {
        Err(SpeechError::Unavailable(delu_ports::Unavailable::NoEngine))
    }
    fn stop(&mut self) {}
    fn cancel(&mut self) {}
    fn drain(&mut self) -> Vec<delu_ports::SpeechEvent> {
        Vec::new()
    }
}

fn make_engine(voice: &mut Voice) -> Box<dyn SpeechEngine> {
    if super::fixture::requested() {
        voice.fixture = true;
        return Box::new(super::fixture::engine(voice.presses));
    }
    voice.fixture = false;
    #[cfg(target_family = "wasm")]
    {
        Box::new(super::web_engine::WebSpeech::new(
            crate::settings::prefs().voice.cloud_consent,
        ))
    }
    #[cfg(not(target_family = "wasm"))]
    {
        Box::new(NoEngine)
    }
}

impl Workspace {
    /// ⌘⇧M, the mic button, the palette's "Speak a note": tap toggles.
    pub(crate) fn voice_toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.voice.surface {
            Surface::Listening => self.voice_stop(cx),
            Surface::Closed | Surface::Failed(_) | Surface::Consent | Surface::Unfiled => {
                self.voice_start(window, cx)
            }
            Surface::Transcribing | Surface::Card => {}
        }
    }

    /// Opens the microphone, or the sheet that says why it cannot be opened.
    pub(crate) fn voice_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        self.voice_end(cx);
        self.voice.presses += 1;
        let mut engine = make_engine(&mut self.voice);
        match engine.availability() {
            Availability::Ready => {}
            Availability::NeedsConsent(_) => {
                self.voice.engine = Some(engine);
                self.voice_surface(Surface::Consent, cx);
                return;
            }
            other => {
                self.voice_surface(Surface::Failed(super::unavailable_text(&other)), cx);
                return;
            }
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        engine.set_wake(Arc::new(move || {
            let _ = tx.unbounded_send(());
        }));
        if let Err(e) = self.voice.session.begin(engine.as_mut(), &super::options()) {
            self.voice_surface(Surface::Failed(failure_text(&e)), cx);
            return;
        }
        self.voice.engine = Some(engine);
        self.voice.open_at_press = self.reader.path.clone();
        self.voice.since = Some(crate::clock::now());
        self.voice.last_heard = None;
        self.voice.paused_total = Duration::ZERO;
        self.voice.paused_at = None;
        self.voice.level_drawn = None;
        self.voice.words_seen = 0;
        self.voice.locked = false;
        self.voice_surface(Surface::Listening, cx);
        // The engine's events arrive by wake-up, not by polling; the tick only moves the clock and
        // keeps the length cap. Both tasks die with the session (`voice_end`).
        let wake = cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update(cx, |w, cx| w.voice_pump(cx)).is_err() {
                    break;
                }
            }
        });
        let tick = self.voice_spawn_tick(cx);
        self.voice.tasks = vec![wake, tick];
    }

    /// The clock's task: "0:42" once a second and the length cap. It ends with the session, and
    /// while paused it does not exist.
    pub(super) fn voice_spawn_tick(&self, cx: &mut Context<Self>) -> gpui::Task<()> {
        let every = if self.voice.fixture {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(1)
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(every).await;
                match this.update(cx, |w, cx| w.voice_tick(cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
    }

    pub(super) fn voice_surface(&mut self, s: Surface, cx: &mut Context<Self>) {
        self.voice.surface = s;
        self.voice.entered = Some(crate::clock::now());
        cx.notify();
    }

    /// Stop: the engine finishes its last stretch, then the card.
    pub(crate) fn voice_stop(&mut self, cx: &mut Context<Self>) {
        if self.voice.surface != Surface::Listening {
            return;
        }
        if let Some(at) = self.voice.paused_at.take() {
            self.voice.paused_total += crate::clock::since(at);
        }
        if let Some(e) = self.voice.engine.as_mut() {
            self.voice.session.stop(e.as_mut());
        }
        self.voice_surface(Surface::Transcribing, cx);
        self.voice_pump(cx);
    }

    /// Esc: listening is cancelled and nothing is kept; the card goes to Later (the voice note
    /// stays in Unfiled); other surfaces just close.
    pub(crate) fn voice_dismiss(&mut self, cx: &mut Context<Self>) {
        match self.voice.surface {
            Surface::Listening | Surface::Transcribing => {
                if let Some(e) = self.voice.engine.as_mut() {
                    self.voice.session.cancel(e.as_mut());
                }
                self.voice_end(cx);
            }
            Surface::Card if self.voice.card.picker => {
                self.voice.card.picker = false;
                self.voice.search_field = None;
                self.voice.search_sub = None;
                cx.notify();
            }
            _ => self.voice_end(cx),
        }
    }

    /// Closes every voice surface and drops everything the session held: the engine, the tasks and
    /// the library as it was read for routing. Back to no work at rest.
    pub(crate) fn voice_end(&mut self, cx: &mut Context<Self>) {
        let filed = *self.voice.session.phase() == Phase::Filed;
        self.voice.tasks.clear();
        self.voice.engine = None;
        self.voice.notes = Vec::new();
        self.voice.card = super::Card::default();
        self.voice.title_field = None;
        self.voice.title_sub = None;
        self.voice.search_field = None;
        self.voice.search_sub = None;
        self.voice.rec = None;
        self.voice.hold = None;
        self.voice.hold_from = None;
        self.voice.slide = (0., 0.);
        self.voice.paused_at = None;
        self.voice.surface = Surface::Closed;
        self.voice.since = None;
        // a routing still running belongs to the session that just ended
        self.voice.route_gen = self.voice.route_gen.wrapping_add(1);
        if !filed {
            self.voice.session = delu_voice::Session::new();
        }
        self.voice_count_unfiled();
        cx.notify();
    }

    /// The engine's events arrived (or the tick fired): draw them, and finish when it has ended.
    pub(crate) fn voice_pump(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self.voice.engine.as_mut() else {
            return;
        };
        let rev = self.voice.session.words_revision();
        if self.voice.session.pump(engine.as_mut()) {
            let now = crate::clock::now();
            self.voice.last_heard = Some(now);
            // New words draw at once; the level alone at most 12 times a second (motion M2).
            let words = rev != self.voice.session.words_revision();
            let due = self
                .voice
                .level_drawn
                .is_none_or(|t| crate::clock::since(t) >= Duration::from_millis(83));
            if words || due {
                self.voice.level_drawn = Some(now);
                cx.notify();
            }
        }
        if let Phase::Failed(msg) = self.voice.session.phase().clone() {
            let text = if msg.contains("Blocked") {
                super::unavailable_text(&Availability::Unavailable(
                    delu_ports::Unavailable::Blocked,
                ))
            } else if msg.contains("NoMicrophone") {
                super::unavailable_text(&Availability::Unavailable(
                    delu_ports::Unavailable::NoMicrophone,
                ))
            } else if msg.contains("InUse") {
                super::unavailable_text(&Availability::Unavailable(delu_ports::Unavailable::InUse))
            } else if msg.contains("NoEngine") {
                // The browser refused its own recogniser (Chrome's language-not-supported, say):
                // the sentence for this device, never the type's debug name (QA 54/55 D).
                super::unavailable_text(&Availability::Unavailable(
                    delu_ports::Unavailable::NoEngine,
                ))
            } else {
                msg
            };
            self.voice.tasks.clear();
            self.voice.engine = None;
            self.voice_surface(Surface::Failed(text), cx);
            return;
        }
        if self.voice.session.has_ended()
            && matches!(
                self.voice.surface,
                Surface::Listening | Surface::Transcribing
            )
        {
            self.voice_finish(cx);
        }
    }

    /// The clock: the length cap, and the redraw of "0:42". False ends the tick task.
    pub(crate) fn voice_tick(&mut self, cx: &mut Context<Self>) -> bool {
        match self.voice.surface {
            Surface::Listening if self.voice.paused() => false,
            Surface::Listening => {
                let max = u64::from(crate::settings::prefs().voice.max_ms());
                if self.voice.elapsed().as_millis() as u64 >= max {
                    self.voice_stop(cx);
                } else {
                    self.voice_pump(cx);
                    cx.notify();
                }
                true
            }
            Surface::Transcribing => {
                self.voice_pump(cx);
                true
            }
            _ => false,
        }
    }

    /// The library's Markdown notes in the open note's top-level folder that routing may read,
    /// from the list in memory: no file is read here.
    fn voice_candidates(&mut self, cx: &mut Context<Self>) -> Vec<Candidate> {
        // what is on screen goes to disk first, so routing reads what the writer sees
        if self.unsaved {
            self.flush(cx);
        }
        let top = self.voice_top();
        let Some(top) = top else { return Vec::new() };
        let mut out = Vec::new();
        for e in self.entries.iter() {
            if out.len() >= MAX_NOTES {
                break;
            }
            if e.top != top
                || !e.meta.markdown
                || e.meta.local()
                || !e.meta.kind.is_doc()
                || !e.meta.rel.ends_with(".md")
                || e.meta.rel.starts_with('.')
            {
                continue;
            }
            let Some(path) = self.store.file_path(&e.key()) else {
                continue;
            };
            out.push(Candidate {
                key: NoteKey::new(&e.meta.rel),
                path,
                title: crate::settings::display_title(&e.title),
                folder: e
                    .meta
                    .rel
                    .rsplit_once('/')
                    .map_or("", |(d, _)| d)
                    .to_owned(),
                modified_ms: i64::try_from(e.meta.modified)
                    .unwrap_or(0)
                    .saturating_mul(1000),
            });
        }
        out
    }

    /// What routing knows about the moment: the open note, recent and past filings. The Inbox is
    /// filled in by [`Self::voice_route`] from the notes it may read.
    fn voice_ctx(
        &self,
        open: Option<String>,
        state: &delu_voice::LogState,
        now: i64,
    ) -> RouteContext {
        RouteContext {
            now_ms: now,
            open_note: open.as_deref().map(NoteKey::new),
            continuing: state.filed_since(now - 30 * 60_000),
            past: state.past_counts(now - 90 * 86_400_000),
            never: state.never_suggest(),
            inbox: None,
        }
    }

    /// Ranks the notes for the session's transcript and then opens the card. The notes are read
    /// and ranked off the UI thread (A12-04, C10-01): a large library on slow storage no longer
    /// freezes the window between Stop and the card. The result is dropped when the session has
    /// moved on (a newer routing, or the surface closed).
    fn voice_route(&mut self, ctx: RouteContext, cx: &mut Context<Self>) {
        let Some(t) = self.voice.session.transcript().cloned() else {
            return;
        };
        let cands = self.voice_candidates(cx);
        let ctx = RouteContext {
            inbox: cands
                .iter()
                .find(|c| c.key.as_str().eq_ignore_ascii_case("inbox.md"))
                .map(|c| c.key.clone()),
            ..ctx
        };
        let embedder = self.graph_embedder();
        self.voice.route_gen = self.voice.route_gen.wrapping_add(1);
        let generation = self.voice.route_gen;
        let job = move || {
            let notes = read_candidates(cands);
            let s = delu_voice::suggest(&t, &notes, &ctx, embedder.as_deref());
            (notes, s)
        };
        #[cfg(test)]
        if self.voice.route_inline {
            let (notes, s) = job();
            self.voice_ranked(generation, notes, s, cx);
            return;
        }
        let task = cx.background_executor().spawn(async move { job() });
        self.voice.tasks.push(cx.spawn(async move |this, cx| {
            let (notes, s) = task.await;
            let _ = this.update(cx, |w, cx| w.voice_ranked(generation, notes, s, cx));
        }));
    }

    /// The ranking is back: the card opens on it, unless the session has moved on.
    fn voice_ranked(
        &mut self,
        generation: u64,
        notes: Vec<NoteText>,
        mut s: Suggestion,
        cx: &mut Context<Self>,
    ) {
        if generation != self.voice.route_gen || self.voice.session.transcript().is_none() {
            return;
        }
        // the fixture's pinned story names its band: it wins over the local ranking
        if self.voice.fixture {
            super::fixture::force(&mut s, super::fixture::story(self.voice.presses));
        }
        self.voice.notes = keep_offered(notes, &s);
        self.voice.session.set_suggestion(s);
        self.voice_open_card(cx);
    }

    pub(crate) fn voice_root(&self) -> Option<std::path::PathBuf> {
        self.reader
            .top
            .as_deref()
            .and_then(|t| self.store.top_path(t))
            .or_else(|| {
                let top = self.entries.iter().next().map(|e| e.top.clone())?;
                self.store.top_path(&top)
            })
    }

    /// The engine has ended: build the transcript and save it, then rank the notes (off the UI
    /// thread) and show the card. A transcript that could not be saved says so (A12-03): its words
    /// are then only on the card.
    fn voice_finish(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self.voice.engine.take() else {
            return;
        };
        self.voice.tasks.clear();
        let root = self.voice_root();
        let (_, state) = root.as_deref().map(store::log_state).unwrap_or_default();
        let now = now_ms();
        let ctx = self.voice_ctx(self.voice.open_at_press.clone(), &state, now);
        // the transcript alone here: the notes are ranked in `voice_route`
        if self
            .voice
            .session
            .finish(engine.as_ref(), "en-GB", &[], &ctx, None)
            .is_err()
        {
            self.voice_surface(Surface::Failed("Didn't hear anything.".to_owned()), cx);
            return;
        }
        if crate::settings::prefs().voice.remove_fillers {
            self.voice.session.remove_fillers();
        }
        // nothing is lost from here: the transcript is on disk before the card is drawn
        if !self.voice_save_capture(root.as_deref(), now) {
            self.voice_trouble_toast(
                "Couldn't save these words, so they are only on this card. File them before you close it.",
                cx,
            );
        }
        if self.voice.surface == Surface::Listening {
            self.voice_surface(Surface::Transcribing, cx);
        }
        if crate::settings::prefs().voice.quick_inbox {
            self.voice.card = super::Card::default();
            self.voice_file_inbox(cx);
            return;
        }
        self.voice_route(ctx, cx);
    }

    /// Saves the session's transcript as a new voice note and logs its capture. False when it is
    /// not on disk: no library, or a write that failed.
    fn voice_save_capture(&mut self, root: Option<&Path>, now: i64) -> bool {
        let (Some(root), Some(t)) = (root, self.voice.session.transcript()) else {
            return false;
        };
        let Ok(id) = VoiceNoteId::new(&new_id()) else {
            return false;
        };
        let rec = VoiceRecord::new(id.clone(), now, t.clone());
        let saved = store::save_record(root, &rec);
        let logged = store::append(
            root,
            &VoiceEvent::Captured {
                id: new_id(),
                voice: id.as_str().to_owned(),
                engine: t.engine().id().to_owned(),
                lang: t.language().to_owned(),
                ms: t.duration_ms(),
                at: now,
            },
        );
        self.voice.rec = Some(rec);
        self.voice.record = Some(id);
        saved && logged
    }

    /// The card for the session's suggestion: the first option is taken, except when unsure.
    pub(crate) fn voice_open_card(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.voice.session.suggestion() else {
            return;
        };
        let unsure = s.band == delu_voice::Band::Unsure;
        let first = if unsure { None } else { Some(0) };
        if let Some(t) = self.voice.session.transcript() {
            let local = local_minute();
            let words = Title::from_first_words(t, local).as_str().to_owned();
            self.voice.card.first_words = words.clone();
            self.voice.card.title = words;
        }
        self.voice.card.picker = false;
        self.voice_select(first, cx);
        self.voice_surface(Surface::Card, cx);
        self.voice_route_ai(cx);
    }

    /// The routing was re-ranked (a model's answer): the band's own first pick is taken again.
    pub(super) fn voice_apply_band(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.voice.session.suggestion() else {
            return;
        };
        let first = (s.band != delu_voice::Band::Unsure).then_some(0);
        self.voice_select(first, cx);
    }

    /// The person took option `ix` themselves: from now on a late model answer is ignored.
    pub(crate) fn voice_choose(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        self.voice.card.touched = true;
        self.voice_select(ix, cx);
    }

    /// Takes option `ix` (the rows, the picker): its spots are worked out for the preview.
    pub(crate) fn voice_select(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        self.voice.card.selected = ix;
        self.voice.card.spot = 0;
        self.voice.card.spots.clear();
        self.voice.card.around = (String::new(), String::new());
        let target = ix
            .and_then(|i| {
                self.voice
                    .session
                    .suggestion()
                    .and_then(|s| s.options.get(i))
            })
            .map(|o| o.target.clone());
        if let Some(Target::Note(key)) = &target {
            self.voice_load_body(key);
        }
        if let (Some(Target::Note(key)), Some(t)) = (target, self.voice.session.transcript())
            && let Some(note) = self.voice.notes.iter().find(|n| n.key == key)
        {
            let rel = KeywordRelevance::new(t.text());
            self.voice.card.spots = choose_spots(&note.body, &rel, note.is_journal);
        }
        self.voice_around();
        self.voice_maybe_title(cx);
        cx.notify();
    }

    /// Reads the text of the note `key` when the card kept only its title (`keep_offered`): a
    /// note the person picks themselves.
    fn voice_load_body(&mut self, key: &NoteKey) {
        let Some(ix) = self
            .voice
            .notes
            .iter()
            .position(|n| n.key == *key && n.body.is_empty())
        else {
            return;
        };
        let Some(path) = self
            .entry_of(key.as_str())
            .and_then(|id| self.store.file_path(&self.store.key(&id)))
        else {
            return;
        };
        if delu_doc::vfs::metadata(&path).is_ok_and(|m| m.len() > MAX_NOTE_BYTES) {
            return;
        }
        if let (Ok(body), Some(n)) = (
            delu_doc::vfs::read_to_string(&path),
            self.voice.notes.get_mut(ix),
        ) {
            n.body = body;
        }
    }

    /// The preview follows the spot the person cycled to.
    pub(crate) fn voice_refresh_around(&mut self) {
        self.voice_around();
    }

    /// Opens the card again for the unfiled voice note `i`, with fresh suggestions.
    pub(crate) fn voice_open_unfiled(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, _)) = self.voice.unfiled.get(i).cloned() else {
            return;
        };
        let Some(root) = self.voice_root() else {
            return;
        };
        let Some(rec) = store::load_record(&root, &id) else {
            return;
        };
        let now = now_ms();
        let (_, state) = store::log_state(&root);
        let ctx = self.voice_ctx(self.reader.path.clone(), &state, now);
        // the words now, the ranking off the UI thread (`voice_route` opens the card)
        self.voice
            .session
            .adopt(rec.transcript.clone(), &[], &ctx, None);
        self.voice.rec = Some(rec);
        self.voice.notes = Vec::new();
        self.voice.record = Some(id);
        self.voice_route(ctx, cx);
    }

    /// The blocks either side of the taken spot, for the preview.
    fn voice_around(&mut self) {
        let card = &self.voice.card;
        let Some(sug) = self.voice.session.suggestion() else {
            return;
        };
        let Some(Target::Note(key)) = card
            .selected
            .and_then(|i| sug.options.get(i))
            .map(|o| o.target.clone())
        else {
            return;
        };
        let Some(note) = self.voice.notes.iter().find(|n| n.key == key) else {
            return;
        };
        let doc = delu_md::parse(&note.body);
        let blocks = doc.blocks();
        let spot = card
            .spots
            .get(card.spot)
            .map_or(Spot::EndOfNote, |s| s.spot);
        let after = match spot {
            Spot::After { block } => Some(block),
            Spot::EndOfSection { last, .. } => Some(last),
            _ => blocks.iter().rposition(|b| !b.is_id_line),
        };
        let text = |i: Option<usize>| {
            i.and_then(|i| blocks.get(i))
                .map(|b| b.text.clone())
                .unwrap_or_default()
        };
        let next = after.map(|i| i + 1).filter(|i| {
            matches!(spot, Spot::After { .. } | Spot::EndOfSection { .. }) && *i < blocks.len()
        });
        self.voice.card.around = (text(after), text(next));
    }

    /// "Put it here".
    pub(crate) fn voice_put_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opt) = self
            .voice
            .card
            .selected
            .and_then(|i| {
                self.voice
                    .session
                    .suggestion()
                    .and_then(|s| s.options.get(i))
            })
            .cloned()
        else {
            return;
        };
        match opt.target {
            Target::Note(key) => self.voice_file_into(key.as_str(), window, cx),
            Target::Inbox => self.voice_file_inbox(cx),
            Target::NewNote => self.voice_file_new(cx),
            _ => {}
        }
    }

    /// The folder notes are routed in: the open note's, else the first one's.
    fn voice_top(&self) -> Option<String> {
        self.current
            .as_deref()
            .and_then(|id| self.store.top_of(id))
            .or_else(|| self.entries.iter().next().map(|e| e.top.clone()))
    }

    /// The note at `rel` in that folder, chosen: what is done by its id goes to it.
    fn entry_of(&self, rel: &str) -> Option<String> {
        let top = self.voice_top()?;
        let entry = self
            .entries
            .iter()
            .find(|e| e.top == top && e.meta.rel == rel)?;
        self.store.choose(&entry.key());
        Some(entry.id.clone())
    }

    /// Writes `text` over note `id` exactly, checked against the text it
    /// was computed from: under the library write lock, keeping the
    /// replaced text as a version first, refusing when the file moved on
    /// since that read (L1: a direct write could overwrite a sync apply
    /// or a sibling window's save made in between). Returns the written
    /// document.
    fn voice_write_checked(
        &self,
        id: &str,
        text: &str,
        expect_current: &str,
    ) -> Option<crate::model::Document> {
        self.store
            .with(Some(&self.store.key(id)), |s| {
                s.replace_text(id, text, expect_current)
            })
            .ok()
    }

    /// The open editor (and every peer showing the note) takes the filed
    /// document: `replace_text` already left it as the library baseline,
    /// so a refresh would read it as already shown and the next save
    /// would write the pre-filing text back over it.
    fn voice_install_filed(
        &mut self,
        id: &str,
        doc: crate::model::Document,
        cx: &mut Context<Self>,
    ) {
        // Every window showing the note takes the filed text (peers
        // included, their divergent text kept as a version first):
        // replace_text made it the shared baseline, so a window left on
        // its pre-filing text would pass the H1 check on its next save
        // and write over the filing.
        self.adopt_external(&self.store.key(id), doc, cx);
    }

    /// Files the words into the note `rel` at the taken spot. The note is read from and written to
    /// its file, exactly like confirming a relation, and the editor reloads when it is the open one.
    fn voice_file_into(&mut self, rel: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.entry_of(rel) else {
            return self.voice_fail("That note is no longer in the library.", cx);
        };
        let Some(path) = self.store.file_path(&self.store.key(&id)) else {
            return self.voice_fail("That note cannot be written to.", cx);
        };
        if self.current.as_deref() == Some(id.as_str()) && !self.flush(cx) {
            return self.voice_fail("Couldn't save the note first.", cx);
        }
        let Ok(src) = delu_doc::vfs::read_to_string(&path) else {
            return self.voice_fail("That note could not be read.", cx);
        };
        let spot = self
            .voice
            .card
            .spots
            .get(self.voice.card.spot)
            .map_or(Spot::EndOfNote, |s| s.spot);
        let filed = match self.voice.session.file(&src, spot) {
            Ok(f) => f.clone(),
            Err(_) => return self.voice_fail("That spot has moved. Pick another.", cx),
        };
        let Some(doc) = self.voice_write_checked(&id, &filed.text, &src) else {
            return self.voice_fail("Couldn't write to the note.", cx);
        };
        self.voice_install_filed(&id, doc, cx);
        let title = crate::settings::display_title(
            &self
                .entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.title.clone())
                .unwrap_or_default(),
        );
        if let (Some(root), Some(v)) = (self.voice_root(), self.voice.record.clone()) {
            store::append(
                &root,
                &VoiceEvent::Filed {
                    id: new_id(),
                    voice: v.as_str().to_owned(),
                    part: 0,
                    note: rel.to_owned(),
                    spot: Some(spot),
                    range: [filed.range.start, filed.range.end],
                    hash: filed.hash.clone(),
                    quote: filed.quote.clone(),
                    by: Actor::User,
                    at: now_ms(),
                },
            );
        }
        self.voice.undo = Some(Undo {
            top: self.voice_top(),
            id: id.clone(),
            voice: self.voice.record.clone(),
            filed: filed.clone(),
        });
        let _ = window;
        self.voice_filed_toast(&format!("Added to {title}"), cx);
        self.voice_end(cx);
        self.voice_read_filed(&id, &filed, cx);
    }

    /// Delu reads what was just filed (spec §9, the `Filed` trigger): the inserted blocks only, as
    /// an automatic run that may run on battery, counts in the hourly cap and keeps the 90 s gap.
    /// A read that has to wait for the gap sleeps once until it ends.
    pub(crate) fn voice_read_filed(
        &mut self,
        id: &str,
        filed: &delu_voice::Filed,
        cx: &mut Context<Self>,
    ) {
        if !crate::settings::prefs().voice.read_after_filing
            || self.current.as_deref() != Some(id)
            || self.reader.bridge.is_none()
            || self.reader.read_only
        {
            return;
        }
        let doc = delu_md::parse(&filed.text);
        let inserted: Vec<usize> = doc
            .blocks()
            .iter()
            .filter(|b| b.range.start >= filed.range.start && b.range.start < filed.range.end)
            .map(|b| b.index)
            .collect();
        let (Some(&first), count) = (inserted.first(), inserted.len()) else {
            return;
        };
        let now = crate::delu_reader::clock::now_ms();
        if !self.reader.spend.borrow().allows_auto(now) {
            return;
        }
        let Some((path, md)) = self.reader_note(cx) else {
            return;
        };
        let env = self.reader_sense().env_state();
        self.reader_sync_client(cx);
        if crate::delu_consent::request_auto(
            crate::delu_consent::Action::VoiceRead {
                id: id.to_owned(),
                filed: filed.clone(),
            },
            cx,
        ) {
            return;
        }
        if crate::delu_consent::live_held(cx) {
            return;
        }
        let run = self.reader.bridge.as_mut().map(|b| {
            let _ = b.sync_note(&path, &md);
            b.filed(&path, first, count, env)
        });
        match run {
            Some(Ok(run)) => self.reader_start(run, cx),
            Some(Err(crate::delu_reader::bridge::BridgeError::Reader(
                delu_reader::ReaderError::Engine(delu_ai::EngineError::WaitUntil(at)),
            ))) => {
                let wait = std::time::Duration::from_millis(at.saturating_sub(now));
                let (id, filed) = (id.to_owned(), filed.clone());
                self.voice.tasks.push(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |w, cx| w.voice_read_filed(&id, &filed, cx));
                }));
            }
            _ => {}
        }
    }

    /// "Inbox": the end of Inbox.md, made on first use.
    pub(crate) fn voice_file_inbox(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.voice.session.transcript().cloned() else {
            return;
        };
        let rel = self
            .entries
            .iter()
            .find(|e| e.meta.rel.eq_ignore_ascii_case("inbox.md"))
            .map(|e| e.meta.rel.clone());
        match rel {
            Some(rel) => self.voice_file_into_inbox(&rel, cx),
            None => {
                let body = delu_voice::new_note_text(&t);
                // the library's Inbox, never the folder the open note is in (spec 7.6)
                self.voice_make_note("Inbox", &body, "Put in Inbox", true, cx);
            }
        }
    }

    fn voice_file_into_inbox(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Some(id) = self.entry_of(rel) else {
            return self.voice_fail("Inbox is no longer in the library.", cx);
        };
        let Some(path) = self.store.file_path(&self.store.key(&id)) else {
            return self.voice_fail("Inbox cannot be written to.", cx);
        };
        if self.current.as_deref() == Some(id.as_str()) && !self.flush(cx) {
            return self.voice_fail("Couldn't save the note first.", cx);
        }
        let Ok(src) = delu_doc::vfs::read_to_string(&path) else {
            return self.voice_fail("Inbox could not be read.", cx);
        };
        let filed = match self.voice.session.file(&src, Spot::EndOfNote) {
            Ok(f) => f.clone(),
            Err(_) => return self.voice_fail("Couldn't put it in Inbox.", cx),
        };
        let Some(doc) = self.voice_write_checked(&id, &filed.text, &src) else {
            return self.voice_fail("Couldn't write to Inbox.", cx);
        };
        self.voice_install_filed(&id, doc, cx);
        self.log_filed(rel, Some(Spot::EndOfNote), &filed);
        self.voice.undo = Some(Undo {
            top: self.voice_top(),
            id: id.clone(),
            voice: self.voice.record.clone(),
            filed: filed.clone(),
        });
        self.voice_filed_toast("Put in Inbox", cx);
        self.voice_end(cx);
        self.voice_read_filed(&id, &filed, cx);
    }

    fn log_filed(&self, rel: &str, spot: Option<Spot>, f: &delu_voice::Filed) {
        if let (Some(root), Some(v)) = (self.voice_root(), self.voice.record.clone()) {
            store::append(
                &root,
                &VoiceEvent::Filed {
                    id: new_id(),
                    voice: v.as_str().to_owned(),
                    part: 0,
                    note: rel.to_owned(),
                    spot,
                    range: [f.range.start, f.range.end],
                    hash: f.hash.clone(),
                    quote: f.quote.clone(),
                    by: Actor::User,
                    at: now_ms(),
                },
            );
        }
    }

    /// "New note": the title field's text names it; its body is the transcript and nothing else.
    fn voice_file_new(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.voice.session.transcript().cloned() else {
            return;
        };
        // the field's text names the file: it must be safe as a file name (spec §7.5 rule 4)
        let title = match Title::typed(&self.voice.card.title) {
            Ok(t) => t.as_str().to_owned(),
            Err(delu_voice::VoiceError::ReservedTitle) => {
                self.show_toast_kind(
                    crate::ui::ToastKind::Error,
                    "That title is a reserved name on Windows. Try another.",
                    cx,
                );
                return;
            }
            Err(_) => {
                self.show_toast_kind(
                    crate::ui::ToastKind::Error,
                    "That title can't be a file name. Take out / \\ : * ? \" < > | # ^ [ ] and a leading dot.",
                    cx,
                );
                return;
            }
        };
        let source = if title == self.voice.card.first_words {
            delu_voice::TitleSource::FirstWords
        } else {
            self.voice
                .card
                .title_source
                .unwrap_or(delu_voice::TitleSource::Typed)
        };
        if let (Some(root), Some(v)) = (self.voice_root(), self.voice.record.clone()) {
            store::append(
                &root,
                &VoiceEvent::Titled {
                    id: new_id(),
                    voice: v.as_str().to_owned(),
                    source,
                    by: Actor::User,
                    at: now_ms(),
                },
            );
        }
        let body = delu_voice::new_note_text(&t);
        self.voice_make_note(&title, &body, &format!("Made a note: {title}"), false, cx);
    }

    /// Creates a Markdown note with `body`, without opening it.
    fn voice_make_note(
        &mut self,
        title: &str,
        body: &str,
        said: &str,
        at_root: bool,
        cx: &mut Context<Self>,
    ) {
        let doc = crate::markdown::parse_file(body, title, None);
        let parent = if at_root {
            None
        } else {
            self.creation_parent()
        };
        match self.store.create_markdown_in(&doc, "", parent.as_ref()) {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                if let (Some(root), Some(v)) = (self.voice_root(), self.voice.record.clone()) {
                    let rel = self
                        .entries
                        .iter()
                        .find(|e| e.id == id)
                        .map(|e| e.meta.rel.clone())
                        .unwrap_or_default();
                    store::append(
                        &root,
                        &VoiceEvent::Filed {
                            id: new_id(),
                            voice: v.as_str().to_owned(),
                            part: 0,
                            note: rel,
                            spot: None,
                            range: [0, body.len()],
                            hash: delu_voice::hash_bytes(body),
                            quote: String::new(),
                            by: Actor::User,
                            at: now_ms(),
                        },
                    );
                }
                // A made note has no Undo: an older filing's must not ride on its toast (A12-01)
                self.voice.undo = None;
                self.voice_filed_toast(said, cx);
                self.voice_end(cx);
            }
            Err(_) => self.voice_fail("Couldn't make the note.", cx),
        }
    }

    /// The voice surface says what went wrong, with Delu worried beside it (the entry is stamped,
    /// so its mouth turns once).
    fn voice_fail(&mut self, why: &str, cx: &mut Context<Self>) {
        self.voice_surface(Surface::Failed(why.to_owned()), cx);
    }

    /// A toast in Delu's voice for something it could not do: its worried face in place of the
    /// error mark (design/motion.md section 5, "Worried").
    fn voice_trouble_toast(&mut self, said: &str, cx: &mut Context<Self>) {
        let t = crate::design::Toast::new(crate::ui::ToastKind::Error, said.to_owned()).worried();
        self.show_toast_with(t, cx);
    }

    fn voice_filed_toast(&mut self, said: &str, cx: &mut Context<Self>) {
        let me = cx.entity();
        // a filing gets Delu's glad face and its one hop (design/motion.md, "Got it")
        let mut t =
            crate::design::Toast::new(crate::ui::ToastKind::Success, said.to_owned()).glad();
        if self.voice.undo.is_some() {
            t = t.action("Undo", move |window, cx| {
                me.update(cx, |w, cx| w.voice_undo(window, cx));
            });
        }
        self.show_toast_with(t, cx);
    }

    /// Takes the filing back: exactly the inserted bytes go, if nobody edited them.
    pub(crate) fn voice_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some(undo) = self.voice.undo.take() else {
            return;
        };
        if let Some(top) = &undo.top {
            self.store
                .choose(&crate::store::EntryKey::new(top, &undo.id));
        }
        let Some(path) = self.store.file_path(&self.store.key(&undo.id)) else {
            return self.voice_trouble_toast("That note is no longer there, so I left it.", cx);
        };
        // The file is what the filing changed, so the file decides. A pending editor save is
        // written first only when the editor really has unsaved text; otherwise the open buffer
        // must not be written back over the restored file.
        if self.current.as_deref() == Some(undo.id.as_str()) && !self.flush(cx) {
            return self.voice_trouble_toast("Couldn't save the note first, so I left it.", cx);
        }
        let Ok(current) = delu_doc::vfs::read_to_string(&path) else {
            return self.voice_trouble_toast("That note could not be read, so I left it.", cx);
        };
        match delu_voice::take_back(&current, &undo.filed) {
            Ok(text) => {
                let Some(doc) = self.voice_write_checked(&undo.id, &text, &current) else {
                    return self
                        .voice_trouble_toast("Couldn't write to the note, so I left it.", cx);
                };
                // the card state only follows when the session still holds this filing
                if self.voice.session.filed() == Some(&undo.filed) {
                    let _ = self.voice.session.undo(&current);
                }
                self.voice_install_filed(&undo.id, doc, cx);
                // the voice note this Undo belongs to, not the one on screen now (A12-01)
                if let (Some(root), Some(v)) = (self.voice_root(), undo.voice.clone()) {
                    store::append(
                        &root,
                        &VoiceEvent::Undone {
                            id: new_id(),
                            voice: v.as_str().to_owned(),
                            by: Actor::User,
                            at: now_ms(),
                        },
                    );
                }
                self.voice_count_unfiled();
                self.show_toast("Undone. The note is in Unfiled.", cx);
            }
            Err(_) => self.voice_trouble_toast("You edited that paragraph, so I left it.", cx),
        }
        cx.notify();
    }

    /// Re-reads how many voice notes are unfiled (the sidebar row): from the folded log alone, so
    /// no record is read (A12-11).
    pub(crate) fn voice_count_unfiled(&mut self) {
        self.voice.unfiled_count = self.voice_root().map_or(0, |r| store::unfiled_count(&r));
    }
}

/// The people-facing sentence for an engine that would not start.
pub(super) fn failure_text(e: &SpeechError) -> String {
    match e {
        SpeechError::Unavailable(u) => super::unavailable_text(&Availability::Unavailable(*u)),
        other => other.to_string(),
    }
}

/// The time to the minute, for "Voice note 4 Dec 14.32": local time in the browser; UTC in a
/// native build, which has no time zone source here (and no engine yet, so only a voice note
/// captured on the web and opened from Unfiled reaches it).
pub(super) fn local_minute() -> delu_voice::LocalMinute {
    #[cfg(target_family = "wasm")]
    {
        let d = js_sys::Date::new_0();
        delu_voice::LocalMinute {
            day: d.get_date() as u8,
            month: d.get_month() as u8 + 1,
            hour: d.get_hours() as u8,
            minute: d.get_minutes() as u8,
        }
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let secs = now_ms() / 1000;
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        // civil date from days since 1970-01-01 (Howard Hinnant's algorithm), UTC
        let z = days + 719_468;
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        delu_voice::LocalMinute {
            day,
            month,
            hour: (rem / 3600) as u8,
            minute: ((rem % 3600) / 60) as u8,
        }
    }
}

#[cfg(test)]
impl Workspace {
    /// Opens the routing card for `words`, as if a mock engine had heard them and stopped.
    pub(crate) fn voice_test_card(&mut self, words: &str, cx: &mut Context<Self>) {
        let mut e = delu_ports::MockSpeechEngine::speaking(words, 5);
        self.voice
            .session
            .begin(&mut e, &super::options())
            .expect("the mock starts");
        e.advance(120_000);
        self.voice.session.stop(&mut e);
        self.voice.engine = Some(Box::new(e));
        self.voice.surface = Surface::Transcribing;
        self.voice.route_inline = true;
        self.voice_pump(cx);
    }
}
