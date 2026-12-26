//! The reader's state in a window: the bridge, the margin cards and what is selected.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use web_time::Instant;

use delu_annot::{Annotation, Author, Kind, State};
use gpui::{AppContext, Bounds, Context, Entity, FocusHandle, Pixels, Subscription, Task};

use super::bridge::Bridge;
use super::kinds;
use crate::app::Workspace;
use crate::delu_mobile::metrics::MarginShape;
use crate::delu_settings::Cadence;
use crate::input::TextField;

/// Width of the card column, px (design/mockup.html: 340 less what the open card overhangs).
pub(crate) const MARGIN_W: f32 = 340.;
/// Space between the text column and the card column, px (mockup: 52 plus the leader's room).
pub(crate) const COLUMN_GAP: f32 = 52.;
/// What the margin takes beside the text column when shown: the gap and the cards.
pub(crate) const RESERVE: f32 = COLUMN_GAP + MARGIN_W;
/// Focus mode: the glyph gutter's gap beside the text column (design: 28 px; the gutter itself is 40 px wide).
pub(crate) const DELU_GAP: f32 = 28.;
/// How long a dismissed note stays as an undo strip.
pub(crate) const UNDO_SECS: u64 = 8;

/// What the comments' failure line says, if anything. The two failures are
/// not one: nothing could be loaded, or the comments are on screen and a
/// change to them could not be saved. Each site records the one that is true.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum CommentsTrouble {
    /// No line: the last open or save landed.
    #[default]
    None,
    /// Nothing was loaded (the bridge would not open): "Comments for this
    /// note could not be opened."
    NotOpened,
    /// The comments are on screen and an update could not be saved:
    /// "Changes to comments are not saved."
    NotSaved,
}

impl CommentsTrouble {
    /// The line's sentence, or None when there is nothing to say.
    pub(crate) fn sentence(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::NotOpened => Some("Comments for this note could not be opened."),
            Self::NotSaved => Some("Changes to comments are not saved."),
        }
    }

    /// The line's stable name, for the scripted UI's selectors.
    pub(crate) fn name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::NotOpened => Some("comments-open-failed"),
            Self::NotSaved => Some("comments-save-failed"),
        }
    }
}

/// Where the margin is for a pane of width `w`: beside the text, or (narrow) a panel the toggle
/// opens, or hidden behind the toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarginMode {
    /// Beside the text column.
    Beside,
    /// A panel over the right edge.
    Panel,
    /// Not shown.
    Hidden,
}

/// The margin's mode for this frame's shape (the pane's measured fit, `metrics::margin_shape`)
/// and the toggle state. A column stands beside the text; a gutter is the glyphs, and its note
/// opens as a panel or a sheet, or not at all while closed.
pub(crate) fn margin_mode(shape: MarginShape, open: bool) -> MarginMode {
    if shape == MarginShape::Column {
        MarginMode::Beside
    } else if open {
        MarginMode::Panel
    } else {
        MarginMode::Hidden
    }
}

/// What a Check me run has seen of its reply, for the status text. The text it shows is a snapshot
/// the once-a-second tick refreshes (Article 4: a number that changes at most once a second), so
/// the line never flickers however fast the cards arrive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    /// When the run started, ms on the app clock.
    pub(crate) started_ms: u64,
    /// Reasoning has arrived (the model is turning the note over).
    pub(crate) thinking: bool,
    /// The visible reply has begun.
    pub(crate) writing: bool,
    /// The local server said its model is still loading, and nothing has come from it since.
    pub(crate) loading: bool,
    /// Cards shown in the margin so far.
    pub(crate) cards: usize,
    /// What the status line shows.
    pub(crate) shown: String,
}

impl Progress {
    /// A run that just started.
    pub(crate) fn new(now_ms: u64) -> Self {
        let mut p = Self {
            started_ms: now_ms,
            ..Self::default()
        };
        p.refresh(now_ms);
        p
    }

    /// The words for the phase the run is in at `now_ms`. Only real phases: nothing here is a guess
    /// at how long the model will take, so there is no percentage.
    pub(crate) fn text(&self, now_ms: u64) -> String {
        if self.cards > 0 {
            return format!("Writing notes \u{b7} {} so far", self.cards);
        }
        if self.writing {
            return "Writing notes\u{2026}".into();
        }
        if self.thinking {
            let s = now_ms.saturating_sub(self.started_ms) / 1_000;
            return format!("Turning it over \u{b7} {s} s");
        }
        if self.loading {
            return say::LOADING.into();
        }
        "Reading the whole note\u{2026}".into()
    }

    /// Updates the shown text; true when it changed.
    pub(crate) fn refresh(&mut self, now_ms: u64) -> bool {
        let t = self.text(now_ms);
        let changed = t != self.shown;
        self.shown = t;
        changed
    }
}

/// A stop that still holds for this choice: automatic reads wait until its
/// time passes or another model, key or provider is picked. The line and
/// the helping action are read from the stop's reason; `until_ms` is when
/// automatic calls may resume (every stop has one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stopped {
    /// The plain failure line, lower case ("plan limit used up until 22 Dec").
    pub(crate) line: String,
    /// The button that helps beside it.
    pub(crate) action: delu_reader::FailureAction,
    /// When automatic calls may resume, ms on the app clock.
    pub(crate) until_ms: u64,
    /// The provider-named future reset, when it gave one (its date is
    /// already in `line` for quota failures).
    pub(crate) reset_ms: Option<u64>,
    /// Who was in use when Delu stopped (display names, empty when not
    /// captured): the message names them, on a phone too.
    pub(crate) provider: String,
    pub(crate) model: String,
    /// The model itself is gone: no other try can answer.
    pub(crate) gone: bool,
}

impl Stopped {
    /// The bar's form of a stop, or `None` for a reason this build does not
    /// know (an older or newer settings file: ignored, never guessed at).
    pub(crate) fn from_stop(stop: &delu_ai::Stop, now: u64, tz_offset_ms: i64) -> Option<Self> {
        use delu_ai::StopReason as R;
        let end = stop.end_from(now);
        let (line, action, reset_ms) = match stop.reason {
            R::Quota | R::Plan => (
                format!(
                    "plan limit used up until {}",
                    delu_reader::day_month(end, tz_offset_ms)
                ),
                delu_reader::FailureAction::ChangeModel,
                Some(end),
            ),
            R::RateLimit => (
                "the model asked Delu to slow down".to_owned(),
                delu_reader::FailureAction::TryAgain,
                Some(end),
            ),
            R::Auth => (
                "couldn't sign in to the model".to_owned(),
                delu_reader::FailureAction::ChangeModel,
                None,
            ),
            R::KeyRefused => (
                "the provider refused your key".to_owned(),
                delu_reader::FailureAction::ChangeModel,
                None,
            ),
            R::ModelGone => (
                if stop.provider.is_local() {
                    say::model_gone_here(&stop.model)
                } else {
                    format!(
                        "{} is no longer offered by {}.",
                        stop.model,
                        stop.provider.display_name()
                    )
                },
                delu_reader::FailureAction::ChangeModel,
                None,
            ),
            // Unknown, and any reason a newer build adds: ignored.
            _ => return None,
        };
        Some(Self {
            line,
            action,
            until_ms: end,
            reset_ms,
            // An app known only by its address is left out, not called "the provider".
            provider: if matches!(
                stop.provider,
                delu_ai::ProviderKind::OpenAiCompatible { .. }
            ) && stop.provider.is_local()
            {
                String::new()
            } else {
                stop.provider.display_name().to_owned()
            },
            model: stop.model.clone(),
            gone: stop.reason == R::ModelGone,
        })
    }
}

impl Stopped {
    /// The bar's form of the key store's denial: the saved key could not be opened. It is
    /// not a stop in the session's list: the hold is the key state's
    /// ([`crate::key_state`]), and this is how it shows. `until_ms` is when the hold
    /// lapses by itself if nobody acts.
    pub(crate) fn key_unreachable(provider: &str, model: &str, since_ms: u64) -> Self {
        Self {
            line: "couldn't open your saved key".to_owned(),
            action: delu_reader::FailureAction::TryAgain,
            until_ms: since_ms.saturating_add(crate::key_state::HOLD_MS),
            reset_ms: None,
            provider: provider.to_owned(),
            model: model.to_owned(),
            gone: false,
        }
    }
}

/// How long "nothing new" stays on the bar after a read that found nothing
/// (and after a gate skip): a few seconds, then the count alone. After a check
/// the person asked for it stays until the note changes or the next check
/// (`NOTHING_STAYS`): a press is never left without an answer.
pub(crate) const NOTHING_MS: u64 = 6_000;

/// `DeluReader::nothing_until` for a check the person asked for.
pub(crate) const NOTHING_STAYS: u64 = u64::MAX;

/// The stopped reason in one plain line, shared by the bar's popover and the
/// Connections panel so the same reason reads the same everywhere: the
/// plain failure line, capitalised, with its reset date when the provider
/// named one the line does not already carry.
pub(crate) fn stopped_line(s: &Stopped, tz_offset_ms: i64) -> String {
    let mut out = s.line.clone();
    if let Some(first) = out.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    if !s.provider.is_empty() {
        if s.model.is_empty() {
            out.push_str(&format!(" \u{b7} {}", s.provider));
        } else {
            out.push_str(&format!(" \u{b7} {} with {}", s.provider, s.model));
        }
    }
    if let Some(at) = s.reset_ms {
        let date = delu_reader::day_month(at, tz_offset_ms);
        if !out.ends_with(&date) {
            out.push_str(&format!(" \u{b7} resets {date}"));
        }
    }
    out
}

/// Why automatic reads are paused, as a state: the bar, the Graph and the
/// consent surfaces match on it, never on the words drawn for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Hold {
    /// Nothing holds the reader.
    #[default]
    None,
    /// The window lost focus.
    Window,
    /// Getting started is open: the flow makes no AI call (spec §5.4), so no automatic read
    /// starts until it closes (`gs_end` and `gs_end_back` evaluate again).
    Flow,
    /// The system is in low-power mode.
    LowPower,
    /// On battery, with reads only when asked.
    Battery,
    /// The daily spend cap is used up.
    DailyLimit,
    /// This hour's cap is used up (the Graph's checks only).
    HourlyLimit,
    /// A stop from the provider or the plan.
    Stopped,
    /// A remote provider is ready but where the text goes is not confirmed.
    Consent,
    /// No key or no provider.
    NoProvider,
}

impl Hold {
    /// The hold behind a reason string from the Graph's checks.
    pub(crate) fn from_reason(reason: &str) -> Option<Hold> {
        [
            Hold::LowPower,
            Hold::Battery,
            Hold::DailyLimit,
            Hold::HourlyLimit,
            Hold::Stopped,
            Hold::NoProvider,
        ]
        .into_iter()
        .find(|h| h.as_str() == reason)
    }

    /// The short form for debug output and logs.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Hold::None => "",
            Hold::Window => "window not focused",
            Hold::Flow => "getting started",
            Hold::LowPower => "low-power mode",
            Hold::Battery => "on battery",
            Hold::DailyLimit => "daily limit reached",
            Hold::HourlyLimit => "hourly limit reached",
            Hold::Stopped => "stopped",
            Hold::Consent => "consent",
            Hold::NoProvider => "no provider ready",
        }
    }
}

/// What one press dismissed or deleted, while its Undo can still take it back.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gone {
    serial: u64,
    /// Each comment the press took, with the state Undo puts it back in.
    pub(crate) was: Vec<(String, State)>,
    /// Deleted rather than dismissed: written as a deletion once the offer closes.
    pub(crate) deleted: bool,
    pub(crate) until: web_time::Instant,
}

/// Every Undo on offer. One list for the app, so two windows on a note show the same line.
#[derive(Debug, Default)]
pub(crate) struct UndoList {
    entries: Vec<Gone>,
    next: u64,
}

impl gpui::Global for UndoList {}

impl UndoList {
    /// A new offer for one press; its number closes it.
    pub(crate) fn offer(&mut self, was: Vec<(String, State)>, deleted: bool) -> u64 {
        self.next += 1;
        self.entries.push(Gone {
            serial: self.next,
            was,
            deleted,
            until: crate::clock::now() + std::time::Duration::from_secs(UNDO_SECS),
        });
        self.next
    }

    /// The offer holding comment `id`.
    pub(crate) fn of(&self, id: &str) -> Option<&Gone> {
        self.entries
            .iter()
            .find(|g| g.was.iter().any(|(i, _)| i == id))
    }

    /// Every comment with its offer, while that offer's time still runs.
    pub(crate) fn running(&self) -> impl Iterator<Item = (&str, State, &Gone)> {
        let now = crate::clock::now();
        self.entries
            .iter()
            .filter(move |g| g.until > now)
            .flat_map(|g| g.was.iter().map(move |(i, s)| (i.as_str(), *s, g)))
    }

    /// Whether any of these offers is still here (asked before a change that wakes every window).
    pub(crate) fn has_any(&self, serials: &[u64]) -> bool {
        self.entries.iter().any(|g| serials.contains(&g.serial))
    }

    /// Takes these offers off the list.
    pub(crate) fn take(&mut self, serials: &[u64]) -> Vec<Gone> {
        let (out, kept) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|g| serials.contains(&g.serial));
        self.entries = kept;
        out
    }

    /// Takes the offer holding comment `id` off the list (it was undone).
    pub(crate) fn forget(&mut self, id: &str) {
        self.entries.retain(|g| g.was.iter().all(|(i, _)| i != id));
    }
}

/// Why automatic reads are paused, in the words the bar and the Connections
/// panel share ("paused on battery"). `None` for holds with their own line
/// (consent, a lost window), with no AI and for no hold.
pub(crate) fn held_phrase(held: Hold) -> Option<&'static str> {
    match held {
        Hold::Battery => Some("paused on battery"),
        Hold::LowPower => Some("paused in low-power mode"),
        Hold::DailyLimit => Some("paused at today's limit"),
        Hold::HourlyLimit => Some("paused at this hour's limit"),
        _ => None,
    }
}

/// The one plain sentence each bar state says, shared by the bar's popover,
/// the phone's comments sheet and the consent surfaces. Code matches the
/// state, never these words.
pub(crate) mod say {
    /// A remote provider is ready, but where the text goes is not confirmed.
    pub(crate) const PERMISSION: &str = "Delu needs your permission before it sends anything.";
    /// The short bar word for the same state, where a sentence has no room.
    pub(crate) const PERMISSION_SHORT: &str = "needs your permission";
    /// The same beside the lock on a narrow bar.
    pub(crate) const PERMISSION_NARROW: &str = "permission";
    /// No AI is connected.
    pub(crate) const CONNECT: &str = "Set up an AI and Delu can read this note.";
    /// The same where the Graph panel says where to connect one.
    pub(crate) const CONNECT_IN_SETTINGS: &str = "Set up an AI in Settings \u{203a} Delu AI";
    /// The line a comment leaves beside its Undo.
    pub(crate) const DISMISSED: &str = "Dismissed";
    /// The same for a comment that was deleted.
    pub(crate) const DELETED: &str = "Deleted";
    /// Nothing has been read here yet.
    pub(crate) const NOT_READ: &str = "Delu has not read this note yet";
    /// A read is under way.
    pub(crate) const READING: &str = "Delu is reading this note.";
    /// A read landed no notes.
    pub(crate) const NOTHING: &str = "Delu read this and has nothing to ask.";
    /// The model's answer could not be read.
    pub(crate) const UNREADABLE: &str = "Delu couldn't read the answer.";
    /// "Ask questions about my writing" is switched off.
    pub(crate) const QUESTIONS_OFF: &str = "Ask questions about my writing is off.";
    /// "Spot where notes agree or disagree" is on, but comparing pairs of notes is off.
    pub(crate) const COMPARE_OFF: &str = "Comparing notes is switched off in More";

    /// A model on this computer is loading before it can read.
    pub(crate) const LOADING: &str = "Loading your local model\u{2026}";
    /// It was still loading when the read gave up.
    pub(crate) const STILL_LOADING: &str =
        "Your local model was still loading. Try again in a moment.";
    /// The model on this computer answers, too slowly.
    pub(crate) const TOO_SLOW: &str = "This model took too long. Try a smaller one.";
    /// LM Studio's server is a switch inside it.
    pub(crate) const OPEN_LM_STUDIO: &str = "Open LM Studio and turn on its local server.";
    /// No app was ever chosen or found.
    pub(crate) const OPEN_ANY_APP: &str = "Open your local model app, such as Ollama or LM Studio.";

    /// The app that runs the model on this computer does not answer.
    pub(crate) fn not_running(app: &str) -> String {
        format!("{app} isn't answering. Open it, then try again.")
    }

    /// The app is not there yet: what to open.
    pub(crate) fn open_app(app: &str) -> String {
        format!("Open {app}.")
    }

    /// The Settings status line when the app in use did not answer the look.
    pub(crate) fn closed(app: &str) -> String {
        format!("{app} isn't running. Open it.")
    }

    /// The Settings status line when the chosen model is not in the provider's list.
    pub(crate) fn not_listed(model: &str, provider: &str) -> String {
        format!("{model} is no longer in {provider}. Choose another model.")
    }

    /// The chosen model is no longer on this computer.
    pub(crate) fn model_gone_here(model: &str) -> String {
        format!("{model} isn't on this computer any more.")
    }

    /// The same, where the sentence has to say what to do.
    pub(crate) fn model_gone_here_choose(model: &str) -> String {
        format!(
            "{} Choose a model in Settings \u{203a} Delu AI.",
            model_gone_here(model)
        )
    }

    /// The waiting state: what it waits for, and when.
    pub(crate) fn will_read(now: u64, wake: Option<u64>) -> String {
        match wake {
            Some(t) if t > now => {
                format!("Delu will read this note {}.", super::in_about(now, t))
            }
            _ => "Delu will read this note in a moment.".into(),
        }
    }
}

/// The one reader state both formatters read (see `core_kind`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CoreKind {
    ReadOnly,
    Consent,
    /// Stopped, carrying the plain reason so the bar can pick its word
    /// ("model gone" for a withdrawn model, "stopped" otherwise).
    Stopped(String),
    Reading(String),
    Failure(String),
    /// A plain line the last read left on this note (couldn't read / couldn't
    /// place / everything switched off): drawn beside the note until the
    /// next read, calmly, on desktop and phone alike.
    Line(String),
    Waiting,
    Nothing,
    Idle,
}

/// The sticky plain lines: a read's own verdict, kept on the note until the
/// next read (edits and bridge rebuilds do not clear them).
fn is_sticky_line(text: &str) -> bool {
    text == "Delu found nothing it could point to"
        || text == crate::delu_settings::unreadable_line(true)
        || text == crate::delu_settings::unreadable_line(false)
}

/// The bar's one short word for a plain line: a whole plain phrase on its
/// own ("nothing switched on", "couldn't place it"), never a bare word
/// that needs the tooltip to mean anything.
fn line_word(text: &str) -> &'static str {
    if text == delu_reader::NO_KINDS_LINE {
        "nothing switched on"
    } else if text.starts_with("Delu found nothing") {
        "couldn't place it"
    } else if text.starts_with("Delu couldn't read") {
        "couldn't read"
    } else {
        "read"
    }
}

/// The helping button beside the bar's sentence, when there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SentenceAction {
    /// Open Settings (the everything-off line).
    OpenSettings,
    /// Open Settings to connect an AI (none is connected).
    SetUp,
    /// Open Settings at the model picker (a stop that needs another model).
    ChangeModel,
    /// Send the same check again (a stop that may pass).
    TryAgain,
    /// Open the consent sheet (where the text goes).
    Review,
    /// Stop the read under way.
    Stop,
}

impl SentenceAction {
    /// Whether the helping button is the surface's one main button. It never
    /// is beside a comment, whose Fair point is that button, and Stop never
    /// is anywhere: nobody is invited to stop.
    pub(crate) fn is_main(self, beside_comments: bool) -> bool {
        !beside_comments && self != Self::Stop
    }
}

/// The bar's short state beside the count: one word ("will read", "reading",
/// "nothing new", "stopped", or "failed" with the sentence in the tooltip),
/// the long form for its tooltip (or the stopped line for its popover),
/// and whether the face is the worried one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BarStatus {
    pub(crate) word: String,
    pub(crate) tip: String,
    pub(crate) worried: bool,
}

/// The one button the Delu button's small window offers (see
/// `DeluReader::status_popover`): the press that moves the state along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusAction {
    /// Ask Delu to read the note now.
    CheckMe,
    /// A read is running: stop it (its button must say so, never "Check me").
    Stop,
    /// No AI is connected: open Delu AI settings to connect one.
    OpenAiSettings,
    /// Automatic reads wait on the consent sheet: reopen it.
    ReviewConsent,
}

/// One Argue back answer on its way: its number on the note, and the sender
/// that drops its model call.
#[derive(Debug)]
pub(crate) struct ReplyCall {
    /// Tells this answer from the others on the same note.
    pub(crate) id: u64,
    /// Drops this answer's call. Stop takes it; a second answer never does.
    pub(crate) stop: Option<futures::channel::oneshot::Sender<()>>,
}

/// Argue back answers on their way for one note, as the note sees them.
#[derive(Debug, Default)]
pub(crate) struct Replying {
    /// How many answers are on their way (the author may send again).
    pub(crate) count: usize,
    /// The library folder whose bridge carries them (None for a note with no folder).
    pub(crate) top: Option<String>,
    /// One entry per answer on its way: each has its own call to drop, so a
    /// second answer never takes the first one's Stop.
    pub(crate) calls: Vec<ReplyCall>,
}

/// One model run that is out, as the note it belongs to sees it. Runs are kept per note (by the
/// note's id, which survives a rename), so a check started on one note never speaks for another.
#[derive(Debug, Default)]
pub(crate) struct Run {
    /// The phase words of a Check me or critique run (None for Argue back and the decision gate).
    pub(crate) progress: Option<Progress>,
    /// The one start instant both logged durations measure from, on the executor clock.
    pub(crate) started_at: Option<Instant>,
    /// Stops this run: the Check me button on its own note, pressed again.
    pub(crate) cancel: Option<futures::channel::oneshot::Sender<()>>,
    /// The author stopped this run by hand. A stream that ends as an
    /// error after the stop raced through as a failure (line + toast) on
    /// top of the bar's "stopped": the finish path reads this flag and
    /// says "stopped" once, with no toast (double-message fix).
    pub(crate) stopped_by_author: bool,
    /// The library folder the run's bridge covers (None for a note with no folder).
    pub(crate) top: Option<String>,
    /// The provider that started this run runs on this computer, captured at
    /// start: the run is priced by it, not by the choice when it lands.
    pub(crate) local: bool,
    /// Micro-dollars set aside for an automatic run before it was sent, given back when it lands.
    pub(crate) reserved: delu_ai::MicroUsd,
    /// When the first validated card landed, in ms after this run started (Check me only).
    pub(crate) first_card_ms: Option<u64>,
}

/// One reply in a note's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// True for the author (drawn in the prose face), false for the reader (sans).
    pub(crate) mine: bool,
    pub(crate) body: String,
    /// When it was sent, ms since the epoch.
    pub(crate) at: i64,
    /// The model that wrote it (empty for the author's own words).
    pub(crate) model: String,
}

/// A margin note, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Card {
    pub(crate) id: String,
    pub(crate) kind: Kind,
    pub(crate) label: &'static str,
    /// Named fallacy, humanised.
    pub(crate) fallacy: Option<String>,
    pub(crate) title: String,
    pub(crate) body: String,
    /// For a doubtful anchor ("not sure where"): the heading it currently sits under.
    pub(crate) hint: Option<String>,
    pub(crate) question: Option<String>,
    /// Earlier notes quoted by a contradiction.
    pub(crate) sources: Vec<Source>,
    pub(crate) state: State,
    pub(crate) thread: Vec<Line>,
    pub(crate) quote: String,
    /// Editor block holding the quote, if it was found.
    pub(crate) block: Option<u64>,
    pub(crate) model: String,
    /// When the note was made, ms since the epoch.
    pub(crate) at: i64,
}

/// A highlight to draw: the annotation and the text it must still hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hl {
    pub(crate) id: String,
    pub(crate) quote: String,
    /// When it was made, ms since the epoch (a new one is swept across its words once).
    pub(crate) at: i64,
    /// The anchor match was doubtful: grey dashed underline, not the kind's line.
    pub(crate) uncertain: bool,
}

/// An annotation whose text could not be found again: listed in the margin, never dropped.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Detached {
    /// The note this entry stands for (the comment when a highlight shares its words).
    pub(crate) id: String,
    /// Further notes folded into this entry (a highlight on the comment's words).
    pub(crate) also: Vec<String>,
    pub(crate) kind: Kind,
    pub(crate) label: &'static str,
    pub(crate) quote: String,
    pub(crate) body: String,
    /// Deleted with its Undo still on offer. Only in [`DeluReader::detached_gone`].
    pub(crate) gone: bool,
}

impl Detached {
    /// Every note this entry stands for: its own, then the folded-in ones.
    pub(crate) fn all_ids(&self) -> Vec<String> {
        std::iter::once(self.id.clone())
            .chain(self.also.iter().cloned())
            .collect()
    }

    pub(crate) fn from_annotation(a: &Annotation) -> Self {
        let label = match a.kind {
            Kind::Highlight => "Highlight",
            Kind::Comment => "Your note",
            k => kinds::style(k).label,
        };
        Self {
            id: a.id.to_string(),
            also: Vec::new(),
            kind: a.kind,
            label,
            quote: a.anchor.exact.clone(),
            body: if a.body.is_empty() {
                a.question_for_author.clone().unwrap_or_default()
            } else {
                a.body.clone()
            },
            gone: false,
        }
    }
}

/// An earlier note's claim, quoted on a contradiction card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    /// The earlier note's id.
    pub(crate) note_id: String,
    /// Its title ("An earlier note" when it is not in the reader's mirror; never the id).
    pub(crate) title: String,
    /// The earlier claim, verbatim.
    pub(crate) quote: String,
    /// When the earlier note was written ("14 Mar"), from its frontmatter `created`.
    pub(crate) date: Option<String>,
}

/// The source line of a card whose earlier note the reader cannot find. An id is for machines.
pub(crate) const UNKNOWN_SOURCE: &str = "An earlier note";

/// The notes' titles and dates by frontmatter id: `notes` are (title, text) pairs.
pub(crate) fn titles_by_id(
    notes: impl Iterator<Item = (String, String)>,
) -> std::collections::HashMap<String, (String, Option<String>)> {
    notes
        .filter_map(|(title, text)| {
            let id = delu_md::identity_note_id(&text)?;
            let date = delu_md::frontmatter_get(&text, "created").and_then(|d| short_date(&d));
            Some((id, (title, date)))
        })
        .collect()
}

/// "2026-03-14" as "14 Mar" (the date of an earlier note on a contradiction card).
pub(crate) fn short_date(iso: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut p = iso.trim().get(..10)?.split('-');
    let (_year, month, day) = (
        p.next()?,
        p.next()?.parse::<usize>().ok()?,
        p.next()?.parse::<u32>().ok()?,
    );
    Some(format!("{day} {}", MONTHS.get(month.checked_sub(1)?)?))
}

/// Accepted and pinned notes of the reader, not the author's own.
pub(crate) fn count_open_points(cards: &[Card]) -> usize {
    cards
        .iter()
        .filter(|c| matches!(c.state, State::Accepted | State::Pinned) && !c.is_own())
        .count()
}

/// "in 45 s", "in 3 min", "in 2 h", "in 3 d": roughly when, for the waiting
/// and stopped words. Rounds to the unit shown, never a bare guess.
pub(crate) fn in_about(now_ms: u64, at_ms: u64) -> String {
    let s = at_ms.saturating_sub(now_ms) / 1_000;
    match s {
        0..=59 => "in under a minute".into(),
        60..=3599 => format!("in {} min", (s + 30) / 60),
        3600..=86_399 => format!("in {} h", (s + 1_800) / 3_600),
        _ => format!("in {} d", (s + 43_200) / 86_400),
    }
}

/// "just now", "2 min ago", "3 h ago", "5 d ago". "just now" lasts a minute, as on every other
/// screen (`ui::when_at`, X03-02).
pub(crate) fn ago(now_ms: i64, at_ms: i64) -> String {
    let s = (now_ms - at_ms).max(0) / 1000;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86_400),
    }
}

impl Card {
    /// The card of a comment being written and not yet sent: it has no annotation, and stands
    /// in the margin (and keeps its words) only through the draft store. Never counted, and
    /// it has no Edit or Delete: the words are written in its field, and Done sends them.
    pub(crate) fn draft(place: &super::own::Place) -> Self {
        Self {
            id: place.id(),
            kind: Kind::Comment,
            label: kinds::style(Kind::Comment).label,
            fallacy: None,
            title: String::new(),
            body: String::new(),
            hint: None,
            question: None,
            sources: Vec::new(),
            state: State::Open,
            thread: Vec::new(),
            quote: place.selected.clone(),
            block: None,
            model: String::new(),
            at: 0,
        }
    }

    /// True for a comment not yet sent (see [`Card::draft`]).
    pub(crate) fn is_draft(&self) -> bool {
        super::own::is_draft_id(&self.id)
    }

    /// A note the author wrote (drawn in the author's serif, with Edit and Delete), not the reader's.
    pub(crate) fn is_own(&self) -> bool {
        self.kind.is_user()
    }

    /// The kind row's calm second label: the fallacy's name, or "not a verdict" on a steelman
    /// (BRIEF: the strongest opposing view is never a ruling).
    pub(crate) fn sub_label(&self) -> Option<String> {
        match (&self.fallacy, self.kind) {
            (Some(f), _) => Some(f.to_lowercase()),
            (None, Kind::Steelman) => Some("not a verdict".into()),
            _ => None,
        }
    }

    /// When the reader last spoke on this note: its creation, or its latest reply.
    pub(crate) fn read_at(&self) -> i64 {
        self.thread
            .iter()
            .filter(|l| !l.mine)
            .map(|l| l.at)
            .fold(self.at, i64::max)
    }

    /// The open card's meta line: "read 2 min ago · model-id" (DESIGN.md, margin cards). The time is
    /// the reader's latest word (a reply it just sent counts), the model is the one that ran; the
    /// provider prefix is left off.
    pub(crate) fn meta(&self, now: i64) -> String {
        let when = ago(now, self.read_at());
        // The model that spoke last: an Argue back answer may come from another model than the note did.
        // (the author's own notes name no model at all)
        let spoke = self
            .thread
            .iter()
            .rev()
            .find(|l| !l.mine && !l.model.is_empty());
        let model = match spoke {
            Some(l) if !self.model.is_empty() => l.model.as_str(),
            _ => self.model.as_str(),
        };
        match model.rsplit('/').next().filter(|m| !m.is_empty()) {
            Some(m) => format!("read {when} \u{b7} {m}"),
            None => format!("read {when}"),
        }
    }

    /// Builds a card from a stored annotation. `title_of` resolves a source note id.
    pub(crate) fn from_annotation(
        a: &Annotation,
        title_of: &dyn Fn(&delu_annot::NoteId) -> Option<(String, Option<String>)>,
    ) -> Self {
        let model = match &a.author {
            Author::Ai { model } => model.clone(),
            _ => String::new(),
        };
        Self {
            id: a.id.to_string(),
            kind: a.kind,
            label: kinds::style(a.kind).label,
            fallacy: a.fallacy_name.as_deref().map(kinds::humanise),
            title: a.title.clone(),
            body: a.body.clone(),
            hint: None,
            question: a
                .question_for_author
                .clone()
                .filter(|q| !q.trim().is_empty()),
            sources: a
                .sources
                .iter()
                .map(|s| {
                    let (title, date) =
                        title_of(&s.note_id).unwrap_or_else(|| (UNKNOWN_SOURCE.to_owned(), None));
                    Source {
                        note_id: s.note_id.to_string(),
                        title,
                        quote: s.quote.clone(),
                        date,
                    }
                })
                .collect(),
            state: a.state,
            thread: a
                .replies
                .iter()
                .map(|r| Line {
                    mine: matches!(r.author, Author::User),
                    body: r.body.clone(),
                    at: r.at,
                    model: match &r.author {
                        Author::Ai { model } => model.clone(),
                        _ => String::new(),
                    },
                })
                .collect(),
            quote: a.anchor.exact.clone(),
            block: None,
            model,
            at: a.created_at,
        }
    }
}

/// The key a note's runs, replies and lines live under: two folders may hold one id.
pub(crate) fn run_key(top: Option<&str>, id: &str) -> String {
    format!("{}\n{id}", top.unwrap_or_default())
}

/// The note id in a [`run_key`].
pub(crate) fn key_id(key: &str) -> &str {
    key.rsplit_once('\n').map_or(key, |(_, id)| id)
}

/// Everything Delu keeps for one window.
pub(crate) struct DeluReader {
    pub(crate) bridge: Option<Bridge>,
    /// Bridges of other library folders kept only while a check they started is still out (a step
    /// to another folder would otherwise drop its result). At most one per run in flight, dropped
    /// when it lands; never indexed or watched while parked.
    pub(crate) parked: Vec<(Option<String>, Bridge)>,
    /// Titles of the library's notes by their frontmatter id, read once on the first card whose source note is
    /// not in the mirror (a library bigger than the mirror's sample) and dropped when a note is opened.
    pub(crate) lib_ids:
        std::cell::RefCell<Option<std::collections::HashMap<String, (String, Option<String>)>>>,
    /// Top-level library folder the bridge was built for.
    pub(crate) top: Option<String>,
    /// The open note's path in the mirror.
    pub(crate) path: Option<String>,
    /// The id of the document `path` is the mirror's copy of. The path follows the title (a
    /// renamed note is the same note); the id does not.
    pub(crate) doc: Option<String>,
    /// [`run_key`] of `top` and `doc`.
    key: Option<String>,
    pub(crate) cards: Vec<Card>,
    /// The author's highlights in the open note.
    pub(crate) highlights: Vec<Hl>,
    /// Annotations that lost their text.
    pub(crate) detached: Vec<Detached>,
    pub(crate) detached_open: bool,
    /// The author's own note being written or rewritten.
    pub(crate) editing: Option<String>,
    /// The words that note had when its field opened, for Esc and Cancel.
    pub(crate) edit_before: String,
    /// The words last written from the field.
    pub(crate) edit_kept: String,
    /// The note being written whose save failed at a flush (quit, switch,
    /// save): its annotation id and why it could not be saved. The field keeps its words and `editing` is restored, so
    /// Try again can resubmit and Cancel leaves the half-written note
    /// open; only leaving without it clears them.
    pub(crate) comment_failed: Option<(String, String)>,
    /// What the comments' line says, if anything: opening them failed, or
    /// the ones on screen could not take a change. The margin shows one
    /// plain line where the comments are, with Try again — never the
    /// failed-read face, never a toast per event.
    pub(crate) comments_trouble: CommentsTrouble,
    /// The last card action on an annotation could not be saved (a reply,
    /// Fair point, Dismiss, delete, re-attach): its annotation id, and
    /// whether a field is open on it (then the card's line carries the
    /// retry hint, as the comment field's does).
    pub(crate) card_failed: Option<(String, bool)>,
    /// A settle pass is out on the background executor (planned here,
    /// executed there, booked here); one at a time.
    pub(crate) settling: bool,
    /// Ids whose settle job failed since the last fresh kick: left out of
    /// planning (warned once) until the next sweep can change something.
    pub(crate) settle_failed: std::collections::HashSet<String>,
    /// A fresh kick arrived while a pass was out: clear `settle_failed`
    /// when the pass lands and re-plan.
    pub(crate) settle_fresh_pending: bool,
    pub(crate) note_field: Entity<TextField>,
    /// Every model run that is out, by the id of the note it belongs to: a check keeps its own
    /// note's line, progress and Stop.
    pub(crate) runs: HashMap<String, Run>,
    /// Replies out per note: how many answers are on their way, and the library folder whose
    /// bridge carries them (several replies can be out for one note; they never take that note's
    /// reader run's place).
    pub(crate) replies: HashMap<String, Replying>,
    /// Answer ids Stop has already taken, kept until their call ends: an answer that lands
    /// after Stop is neither stored nor shown.
    pub(crate) stopped_replies: std::collections::HashSet<u64>,
    /// The last answer id given out.
    reply_seq: u64,
    /// The consent sheet is running the request it held: automatic work waits, so a due read
    /// cannot take that send's place (a reply and a due read never share a note's line).
    pub(crate) defer_auto: bool,
    /// This App's liveness, shared with the checks it leaves behind. It turns false when this
    /// reader (the window's Workspace) is dropped: only then may the next App resume them.
    pub(crate) app_alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) selected: Option<String>,
    pub(crate) hover: Option<String>,
    /// The note whose reply field is open.
    pub(crate) replying: Option<String>,
    pub(crate) reply_field: Entity<TextField>,
    /// The one owner of every unsent text: half-typed replies by card id, and comments
    /// being written by their place ([`super::own::Place`] id; no annotation exists until
    /// Done). Saved beside their note's comments (`Workspace::reader_keep_drafts`): nothing
    /// is sent by itself, so the words wait here and show again in their card.
    pub(crate) drafts: HashMap<String, String>,
    /// Per note id, the drafts as this window last read or wrote them on
    /// disk: what tells a change made here from one made in another window.
    pub(crate) drafts_saved: HashMap<String, BTreeMap<String, String>>,
    /// The pause in typing a reply that saves it; replaced at each keystroke.
    pub(crate) drafts_due: Option<gpui::Task<()>>,
    /// The Undo offers this window made ([`UndoList`]): leaving the note closes them.
    pub(crate) offered: Vec<u64>,
    /// Deleted Detached entries whose Undo is on offer, with the place each held in the list.
    pub(crate) detached_gone: Vec<(usize, Detached)>,
    /// A kind dismissed twice: "fewer like this?" is on offer.
    pub(crate) fewer: Option<Kind>,
    /// Focus mode: only pinned notes are kept (BRIEF 5.4).
    pub(crate) calm: bool,
    /// After the next note opens, scroll to the block that holds this quote (a clicked source).
    pub(crate) jump_to: Option<String>,
    /// The margin shown although the window is narrow.
    pub(crate) margin_open: bool,
    /// On a phone, the comments sheet open with no card selected: the
    /// notes pill asked for it (it carries the bar's sentence and the
    /// Detached list).
    pub(crate) sheet_alone: bool,
    /// The bottom bar's notes pill, so closing the sheet it opened can
    /// return the keys to the control that opened it.
    pub(crate) notes_pill_focus: FocusHandle,
    /// Detached notes waiting for the words to re-attach to, chosen on a
    /// phone (the sheet let go so the words can be selected; the selection
    /// bar's Attach here then carries them). Empty when nothing is armed.
    pub(crate) reattach_pending: Vec<String>,
    /// Until when (ms) the detached panel's select-words sentence flashes
    /// its ink after R (or its button) with nothing selected.
    pub(crate) detached_hint_until: u64,
    /// The detached entry that sentence belongs to: it is drawn inside
    /// that entry, where the eye already is (PO-FINDINGS 80).
    pub(crate) detached_hint_id: Option<String>,
    /// Width the margin takes beside the text this frame (0 when hidden); shared with the editor.
    pub(crate) reserve: Rc<Cell<f32>>,
    /// The margin is drawn beside the text this frame (also true in focus mode, which reserves nothing:
    /// the text stays centred and the glyph gutter hangs into the free space, as in the mockup).
    pub(crate) beside: Cell<bool>,
    /// Display number of the paragraph holding the read frontier ("read to ¶N").
    pub(crate) read_to: Option<usize>,
    /// Keys A / D / P / R go here.
    pub(crate) focus: FocusHandle,
    pub(crate) margin: Option<Entity<super::margin::MarginView>>,
    /// The text of the block the caret was last in (to notice it leaving).
    pub(crate) caret_text: Option<String>,
    /// The block the caret is in (to notice it moving to another).
    pub(crate) caret_block: Option<u64>,
    pub(crate) caret_sub: Option<Subscription>,
    pub(crate) window_sub: Option<Subscription>,
    /// The line's own words when they are not the facts (a failure, a hint, "stopped"), by note id.
    pub(crate) errors: HashMap<String, String>,
    /// The last failure that took a note's line (the worried mark while it is still the line), by id.
    pub(crate) failures: HashMap<String, String>,
    /// A newer Delupad changed this vault's data format: the reader reads, and writes nothing.
    pub(crate) read_only: bool,
    /// Measured card heights, by id.
    pub(crate) heights: Rc<RefCell<HashMap<String, f32>>>,
    /// The one scheduled wake-up (dropped and replaced each time the engine is looked at).
    pub(crate) wake: Option<Task<()>>,
    /// Set while the mirror is behind the editor: the edit's sync waits for a pause in typing
    /// (`SYNC_PAUSE`) so a keystroke does no work proportional to the whole note.
    pub(crate) sync_due: Option<Task<()>>,
    /// Paragraphs the caret left while the mirror was behind: (block, its text as it was left).
    /// The sync tells the engine about them (`reader_sync_due`).
    pub(crate) left_waiting: Vec<(u64, Option<String>)>,
    /// A background repair plan is being computed over the whole library
    /// (see glue's `reader_maybe_repair`); one at a time.
    pub(crate) repair_in_flight: bool,
    /// A drop's old/new paragraph, applied to sidecar anchors after the mirror sync.
    pub(crate) pending_move: Option<crate::editor::MovedRun>,
    /// The open note is in another main folder now: the next draw opens it there.
    pub(crate) changed_library: bool,
    /// Dropped runs and the quotes they took with them, so one undo puts the
    /// author's marks back on the words they were on. Bounded: the last 8 drags.
    pub(crate) move_history: Vec<(String, Vec<(String, String, String, String)>)>,
    /// A drop just saved its marks' old places: the next change may be its Undo, which finds
    /// them only if it is synced before anything else is typed.
    pub(crate) drop_unanswered: bool,
    pub(crate) spend: super::runtime::SharedSpend,
    /// The provider and model the session runs on now (rebuilt when the settings change).
    pub(crate) choice: Option<super::provider::Choice>,
    /// Why the chosen provider cannot run (no key, ...), shown by Check me.
    pub(crate) refusal: Option<String>,
    /// The decision gate's host (Jev), when the provider has one.
    pub(crate) decider: Option<super::decide::Decider>,
    /// True only while a test double is behind the bridge (tests); app builds sync a real
    /// client or the refusing no-provider client, so this stays false there.
    pub(crate) test_double: bool,
    /// The client and model the session runs on, for the voice choice and title calls.
    pub(crate) llm: Option<(crate::delu_egress::SharedClient, delu_ai::ModelRef)>,
    /// Why automatic runs are held right now.
    pub(crate) held: Hold,
    /// A used-up plan: automatic calls stop, Check me can still be tried.
    pub(crate) stopped: Option<Stopped>,
    /// The hold on the saved key of the choice, the key state's (see [`crate::key_state`]):
    /// automatic calls wait while a key store that did not answer stands unanswered.
    pub(crate) key_hold: crate::key_state::KeyHold,
    /// When the next automatic run could start (cached by `reader_evaluate`
    /// from the engine's `next_wake`), for the waiting words of the bar.
    pub(crate) wake_at: Option<u64>,
    /// The gate looked at the waiting paragraph and asked for nothing:
    /// the bar says so instead of idle.
    pub(crate) gate_nothing: bool,
    /// Until when "nothing new" shows after an empty read or a gate skip
    /// (ms on the app clock; 0 = not showing).
    pub(crate) nothing_until: u64,
    /// The stopped line's popover is open (the bar's status was clicked).
    pub(crate) stopped_open: bool,
    /// The status popover is open: with no comments to show, the Delu
    /// button opens the last state and Check me instead of an empty
    /// margin (PO-FINDINGS 77).
    pub(crate) status_open: bool,
    /// The old-format line is lit (`light_old_format_line`): the timer that puts it out.
    pub(crate) old_line_lit: Option<Task<()>>,
    /// Where the bar's status cluster was last drawn (the stopped popover
    /// hangs from it, measured each frame like the library menu's bounds).
    pub(crate) status_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// A remote provider is ready but this device has not confirmed where its text goes.
    pub(crate) consent_held: bool,
    /// The gate inside the provider client, shared with the graph and the voice surfaces.
    pub(crate) hold: Option<crate::delu_egress::HoldFlag>,
    /// The window is in front (GPUI activation), tracked from its events.
    pub(crate) window_active: bool,
    pub(crate) subs: Vec<Subscription>,
}

impl DeluReader {
    pub(crate) fn new(cx: &mut Context<Workspace>) -> Self {
        #[cfg(all(target_family = "wasm", feature = "debug-api"))]
        super::debug::register(cx.entity().downgrade(), cx.to_async());
        #[cfg(target_family = "wasm")]
        super::env::install_web_for(cx.entity().downgrade(), cx.to_async());
        Self {
            bridge: None,
            parked: Vec::new(),
            lib_ids: std::cell::RefCell::new(None),
            top: None,
            path: None,
            doc: None,
            key: None,
            cards: Vec::new(),
            highlights: Vec::new(),
            detached: Vec::new(),
            detached_open: true,
            sheet_alone: false,
            notes_pill_focus: cx.focus_handle().tab_stop(true),
            reattach_pending: Vec::new(),
            detached_hint_until: 0,
            detached_hint_id: None,
            editing: None,
            edit_before: String::new(),
            edit_kept: String::new(),
            comment_failed: None,
            comments_trouble: CommentsTrouble::None,
            card_failed: None,
            settling: false,
            settle_failed: std::collections::HashSet::new(),
            settle_fresh_pending: false,
            note_field: cx.new(|cx| {
                let mut f = TextField::new("Your note", cx);
                f.wrap = true;
                f.font = Some(crate::theme::PROSE_FONT);
                f.size = 15.;
                f.line_height = 21.;
                f
            }),
            runs: HashMap::new(),
            replies: HashMap::new(),
            stopped_replies: std::collections::HashSet::new(),
            reply_seq: 0,
            defer_auto: false,
            app_alive: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            selected: None,
            hover: None,
            replying: None,
            reply_field: cx.new(|cx| TextField::new("Argue back", cx)),
            drafts: HashMap::new(),
            drafts_saved: HashMap::new(),
            drafts_due: None,
            offered: Vec::new(),
            detached_gone: Vec::new(),
            fewer: None,
            calm: false,
            jump_to: None,
            margin_open: false,
            reserve: Rc::default(),
            beside: Cell::new(false),
            read_to: None,
            focus: cx.focus_handle(),
            margin: None,
            caret_text: None,
            caret_block: None,
            caret_sub: None,
            window_sub: None,
            errors: HashMap::new(),
            failures: HashMap::new(),
            read_only: false,
            heights: Rc::default(),
            wake: None,
            sync_due: None,
            left_waiting: Vec::new(),
            repair_in_flight: false,
            pending_move: None,
            changed_library: false,
            move_history: Vec::new(),
            drop_unanswered: false,
            spend: {
                let p = crate::settings::prefs().reader;
                let mut s =
                    super::runtime::Spend::new(p.daily_cap_cents, super::env::tz_offset_ms());
                s.restore(p.spent_day, p.spent_micro, p.spent_runs);
                std::rc::Rc::new(std::cell::RefCell::new(s))
            },
            choice: None,
            refusal: None,
            decider: None,
            test_double: false,
            llm: None,
            held: Hold::None,
            stopped: None,
            key_hold: crate::key_state::KeyHold::default(),
            wake_at: None,
            gate_nothing: false,
            nothing_until: 0,
            stopped_open: false,
            status_open: false,
            old_line_lit: None,
            status_bounds: Rc::new(RefCell::new(None)),
            consent_held: false,
            hold: None,
            window_active: true,
            subs: Vec::new(),
        }
    }

    /// The key the open note's runs live under ([`run_key`]).
    pub(crate) fn note_key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// The note the reader is on: its file and id, set after `top`. Its key takes the folder
    /// too, and the id rather than the path, which a rename changes.
    pub(crate) fn set_note(&mut self, path: Option<String>, doc: Option<String>) {
        self.key = doc
            .as_deref()
            .or(path.as_deref())
            .map(|d| run_key(self.top.as_deref(), d));
        self.path = path;
        self.doc = doc;
    }

    /// The open note's own run, when one is out.
    pub(crate) fn run(&self) -> Option<&Run> {
        self.runs.get(self.note_key()?)
    }

    pub(crate) fn run_mut(&mut self) -> Option<&mut Run> {
        let key = self.note_key()?.to_owned();
        self.runs.get_mut(&key)
    }

    /// True while the open note is being read by a check or an automatic run.
    pub(crate) fn reading(&self) -> bool {
        self.run().is_some()
    }

    /// Whether the open note has a reply on its way.
    fn replying_here(&self) -> bool {
        self.note_key()
            .and_then(|k| self.replies.get(k))
            .is_some_and(|r| r.count > 0)
    }

    /// Whether the open note's replies on their way can be stopped.
    fn replying_stoppable(&self) -> bool {
        self.note_key()
            .and_then(|k| self.replies.get(k))
            .is_some_and(|r| r.count > 0 && r.calls.iter().any(|c| c.stop.is_some()))
    }

    /// True while the open note has any answer on its way (a read, or an Argue back reply): the
    /// line and the phone's mark follow this.
    pub(crate) fn busy(&self) -> bool {
        self.reading() || self.replying_here()
    }

    /// Whether a note has any answer on its way.
    pub(crate) fn note_active(&self, key: &str) -> bool {
        self.runs.contains_key(key) || self.replies.get(key).is_some_and(|r| r.count > 0)
    }

    /// How many notes have an answer on its way.
    pub(crate) fn active_notes(&self) -> usize {
        let replies = self
            .replies
            .keys()
            .filter(|k| !self.runs.contains_key(*k))
            .count();
        self.runs.len() + replies
    }

    /// An Argue back answer was sent for `key` from `top`, with the sender that drops its
    /// call: its id, for this answer's own end.
    pub(crate) fn begin_reply(
        &mut self,
        key: &str,
        top: Option<String>,
        stop: futures::channel::oneshot::Sender<()>,
    ) -> u64 {
        self.reply_seq = self.reply_seq.wrapping_add(1);
        let id = self.reply_seq;
        let replying = self.replies.entry(key.to_owned()).or_default();
        replying.count += 1;
        replying.top = top;
        replying.calls.push(ReplyCall {
            id,
            stop: Some(stop),
        });
        id
    }

    /// The library folder whose bridge carries `key`'s replies, while any is out.
    pub(crate) fn reply_top(&self, key: &str) -> Option<Option<String>> {
        self.replies
            .get(key)
            .filter(|r| r.count > 0)
            .map(|r| r.top.clone())
    }

    /// Stop on the note takes every answer on its way, since the one Stop names them all:
    /// the count ends now, and each call still ends on its own. False when none was out.
    pub(crate) fn stop_replies(&mut self, key: &str) -> bool {
        let Some(replying) = self.replies.get_mut(key) else {
            return false;
        };
        let mut any = false;
        for mut call in replying.calls.drain(..) {
            if let Some(stop) = call.stop.take() {
                let _ = stop.send(());
                self.stopped_replies.insert(call.id);
                any = true;
            }
        }
        if any {
            replying.count = 0;
            self.replies.remove(key);
        }
        any
    }

    /// One answer ended: its call leaves and the count falls. True when Stop had already
    /// taken it, so a late answer is neither stored nor shown.
    pub(crate) fn settle_reply(&mut self, key: &str, id: u64) -> bool {
        if self.stopped_replies.remove(&id) {
            // Stop already took this answer out of the count: an entry there now is
            // a later send's, which this end must not touch.
            return true;
        }
        let mut done = false;
        if let Some(replying) = self.replies.get_mut(key) {
            replying.calls.retain(|c| c.id != id);
            replying.count = replying.count.saturating_sub(1);
            done = replying.count == 0;
        }
        if done {
            self.replies.remove(key);
        }
        false
    }

    /// What the open note's line says that is not the facts (a failure, a hint, "stopped").
    pub(crate) fn error(&self) -> Option<&str> {
        self.errors.get(self.note_key()?).map(String::as_str)
    }

    /// A note's line for words that are not a failure ("stopped", a hint), or none.
    pub(crate) fn set_line_at(&mut self, key: &str, text: Option<String>) {
        match text {
            Some(t) => {
                self.errors.insert(key.to_owned(), t);
            }
            None => {
                self.errors.remove(key);
                self.failures.remove(key);
            }
        }
    }

    /// Clears the note's line only when it is not saying a failure: a failed
    /// read stays visible through later edits until a new attempt starts or
    /// lands. Hints ("stopped", "read · nothing to ask") do clear; the
    /// sticky read-result lines (see [`is_sticky_line`]) stay until the next
    /// read settles the note's line anew.
    pub(crate) fn clear_hint_at(&mut self, key: &str) {
        let is_failure = self
            .errors
            .get(key)
            .is_some_and(|e| self.failures.get(key).is_some_and(|f| f == e));
        let sticky = self.errors.get(key).is_some_and(|e| is_sticky_line(e));
        if !is_failure && !sticky {
            self.errors.remove(key);
        }
    }

    /// True when automatic calls are stopped by a used-up plan at `now_ms`
    /// (no reset time given, or it has not passed yet).
    pub(crate) fn stopped_active(&self, now_ms: u64) -> bool {
        self.stopped.as_ref().is_some_and(|s| s.until_ms > now_ms)
    }

    /// Whether any automatic call must wait for a reason that is a stop or a hold on the
    /// key: asked live, so a refusal another caller (the graph, the gate) just met counts
    /// before the bar has caught up. Check me and every other press never ask this.
    pub(crate) fn automatic_held(&self, now_ms: u64) -> bool {
        self.stopped_active(now_ms) || self.key_hold.held(now_ms)
    }

    /// A failed attempt leaves its words and the worried mark on its own note's line.
    pub(crate) fn set_trouble_at(&mut self, key: &str, why: String) {
        self.failures.insert(key.to_owned(), why.clone());
        self.errors.insert(key.to_owned(), why);
    }

    /// Drops a note's failure line outright: the person resolved the thing
    /// it was about (deleting the detached comment it kept naming), so the
    /// header must not keep saying "failed" after that (PO-FINDINGS 80).
    pub(crate) fn clear_trouble_at(&mut self, key: &str) {
        self.failures.remove(key);
        self.errors.remove(key);
    }

    /// Whether a note's own line is still saying its failure (the worried mark).
    fn note_troubled(&self, key: Option<&str>) -> bool {
        is_troubled(
            self.read_only,
            self.reading(),
            key.and_then(|k| self.errors.get(k)).map(String::as_str),
            key.and_then(|k| self.failures.get(k)).map(String::as_str),
        )
    }

    /// The bridge that covers `top`: the open folder's own, or one parked for another folder
    /// whose check is still out.
    pub(crate) fn bridge_for(&mut self, top: Option<&str>) -> Option<&mut Bridge> {
        if self.top.as_deref() == top {
            return self.bridge.as_mut();
        }
        self.parked
            .iter_mut()
            .find(|(k, _)| k.as_deref() == top)
            .map(|(_, b)| b)
    }

    /// Comment logs a move has just written in `top`, read into the bridge that covers it.
    pub(crate) fn take_logs(&mut self, top: &str, ids: &[String]) {
        if let Some(b) = self.bridge_for(Some(top)) {
            for id in ids {
                b.take_log(id);
            }
        }
    }

    /// Takes back the bridge parked for `top` (its folder is shown again while its check is out).
    pub(crate) fn take_parked(&mut self, top: Option<&str>) -> Option<Bridge> {
        let at = self.parked.iter().position(|(k, _)| k.as_deref() == top)?;
        Some(self.parked.swap_remove(at).1)
    }

    /// Keeps the active bridge, if a run it started is still out, for that run's result; a bridge
    /// with nothing out is dropped as before (the sidecars hold what it stored).
    pub(crate) fn park_active(&mut self) {
        let Some(bridge) = self.bridge.take() else {
            return;
        };
        let top = self.top.clone();
        let owed = self.runs.values().any(|r| r.top == top)
            || self.replies.values().any(|r| r.count > 0 && r.top == top);
        if owed {
            self.parked.push((top, bridge));
        }
    }

    /// Drops parked bridges whose checks and replies have landed.
    pub(crate) fn prune_parked(&mut self) {
        let (runs, replies) = (&self.runs, &self.replies);
        self.parked.retain(|(top, _)| {
            runs.values().any(|r| r.top == *top)
                || replies.values().any(|r| r.count > 0 && r.top == *top)
        });
    }

    /// Delu's notes that are not dismissed: the reader's own list, for the
    /// engine and its tests. What the person sees counted anywhere (bar,
    /// pill, panel, card position) is [`ReaderState::comments`] instead:
    /// one set, yours and Delu's together, so the number never changes
    /// when you open one of your own (PO-FINDINGS 47/49/58/70).
    pub(crate) fn live(&self) -> impl Iterator<Item = &Card> {
        self.cards
            .iter()
            .filter(|c| c.state != State::Dismissed && !c.is_own())
    }

    /// Every comment standing in the margin of the open note, in document
    /// order: Delu's and your own, dismissed excluded. Detached comments
    /// are counted apart, where the Detached list shows them. A comment
    /// not yet sent (a draft) is no comment yet: it is not counted.
    pub(crate) fn comments(&self) -> impl Iterator<Item = &Card> {
        self.cards
            .iter()
            .filter(|c| c.state != State::Dismissed && !c.is_draft())
    }

    /// The Detached list as drawn: its live entries, with the deleted ones still on offer back
    /// in their places as Undo lines.
    pub(crate) fn detached_rows(&self) -> Vec<Detached> {
        let mut rows = self.detached.clone();
        for (at, d) in &self.detached_gone {
            rows.insert((*at).min(rows.len()), d.clone());
        }
        rows
    }

    /// How many comments the margin holds: the one number the bar, the
    /// phone pill, the sheet tabs and the card positions all show.
    pub(crate) fn comment_count(&self) -> usize {
        self.comments().count()
    }

    /// The "open points": notes the writer accepted or pinned (DESIGN.md, card states).
    pub(crate) fn open_points(&self) -> usize {
        count_open_points(&self.cards)
    }

    /// The one state both formatters read (the long status line and the
    /// bar's short word can never disagree): read-only, consent-held,
    /// stopped, reading, a failure, waiting, nothing-new, or idle, in
    /// that priority.
    /// Whether a Check me press in this window still waits on its one
    /// fresh look at the local server: the global press exists, is this
    /// window's and this note's, and is younger than the probe limit.
    /// Derived, never stored, so another window ending the look cannot
    /// strand this window's busy word.
    pub(crate) fn press_waiting(&self, cx: &gpui::App, window: gpui::EntityId) -> bool {
        if !cx.has_global::<crate::delu_settings::ReaderUi>() {
            return false;
        }
        let Some(p) = &cx.global::<crate::delu_settings::ReaderUi>().press_recheck else {
            return false;
        };
        p.window.upgrade().is_some_and(|w| w.entity_id() == window)
            && self.note_key() == Some(p.note_key.as_str())
            && super::clock::now_ms().saturating_sub(p.started_ms)
                <= crate::delu_settings::PRESS_RECHECK_LIMIT_MS
    }

    /// No AI is connected, or the chosen one cannot be asked.
    pub(crate) fn no_ai(&self) -> bool {
        self.held == Hold::NoProvider || self.refusal.is_some()
    }

    /// The refusal naming a saved model the connected provider no longer has.
    fn missing_model(&self) -> Option<&str> {
        self.refusal
            .as_deref()
            .filter(|why| crate::delu_settings::names_missing_model(why))
    }

    /// What to say where no AI can be asked: the missing saved model, named, else how to
    /// connect one.
    fn connect_line(&self) -> &str {
        self.missing_model().unwrap_or(say::CONNECT)
    }

    /// A failed read is tried again by itself only while nothing holds the reader and this
    /// note still has a paragraph waiting; the wake time alone is shared by every note.
    fn retry_owed(&self) -> bool {
        self.held == Hold::None
            && self.wake_at.is_some()
            && self
                .path
                .as_deref()
                .zip(self.bridge.as_ref())
                .is_some_and(|(path, b)| b.owes_read(path))
    }

    fn core_kind(&self, now: u64, waiting: bool) -> CoreKind {
        if self.read_only {
            return CoreKind::ReadOnly;
        }
        if self.consent_held {
            return CoreKind::Consent;
        }
        if self.stopped_active(now) {
            return CoreKind::Stopped(
                self.stopped
                    .as_ref()
                    .expect("stopped is active")
                    .line
                    .clone(),
            );
        }
        if let Some(run) = self.run() {
            return CoreKind::Reading(
                run.progress
                    .as_ref()
                    .map_or_else(|| "reading\u{2026}".into(), |p| p.shown.clone()),
            );
        }
        if self.replying_here() {
            return CoreKind::Reading("reading\u{2026}".into());
        }
        if waiting {
            return CoreKind::Reading("reading\u{2026}".into());
        }
        // With no AI there is nothing to wait for and nothing that can have failed: the face
        // alone (DESIGN.md), with how to connect one behind it.
        if self.no_ai() {
            return CoreKind::Waiting;
        }
        // Every kind switched off: computed from the settings, never stored
        // per note, so the word comes and goes the moment a switch moves.
        if !crate::settings::prefs().reader.any_kind_on() {
            return CoreKind::Line(delu_reader::NO_KINDS_LINE.to_owned());
        }
        // A failure stays until a new attempt. While a retry is owed and can
        // run, the read is still on its way: the word is reading, not failed.
        if self.troubled()
            && let Some(e) = self.note_key().and_then(|k| self.failures.get(k))
        {
            return if self.retry_owed() {
                CoreKind::Reading("reading\u{2026}".into())
            } else {
                CoreKind::Failure(e.to_owned())
            };
        }
        if self.wake_at.is_some() {
            return CoreKind::Waiting;
        }
        // A plain line the last read left here (never a failure: those
        // returned above). The timed nothing-to-ask line and the bare
        // stopped word are not plain lines: the first shows only while
        // its seconds run (Nothing below), the second only while stopped.
        if let Some(line) = self.error()
            && line != "read \u{b7} nothing to ask"
            && line != "stopped"
        {
            return CoreKind::Line(line.to_owned());
        }
        if now < self.nothing_until {
            return CoreKind::Nothing;
        }
        CoreKind::Idle
    }

    /// The status line after "Delu": "read to ¶5 · 4 comments · 1 open point".
    /// It always says what Delu is doing: will read (and roughly
    /// when), reading, read with nothing to ask, stopped with the reason,
    /// or a failure that stays until a new attempt lands.
    pub(crate) fn status_text(&self, cx: &gpui::App, window: gpui::EntityId) -> String {
        let now = super::clock::now_ms();
        let waiting = self.press_waiting(cx, window);
        let kind = self.core_kind(now, waiting);
        // No AI connected: say the one plain thing that helps, not an
        // internal hold (PO follow-up 2). Once comments exist the count
        // line below carries the hold as a plain suffix instead.
        if matches!(kind, CoreKind::Waiting | CoreKind::Nothing | CoreKind::Idle)
            && self.no_ai()
            && self.comment_count() == 0
        {
            return self.connect_line().into();
        }
        match kind {
            CoreKind::ReadOnly => return delu_annot::UPDATE_NOTICE.into(),
            CoreKind::Consent => return say::PERMISSION.into(),
            CoreKind::Stopped(_) => {
                let s = self.stopped.as_ref().expect("stopped is active");
                if s.gone {
                    // A gone model: no try-again promise, ever.
                    return stopped_line(s, 0);
                }
                let who = if s.provider.is_empty() {
                    String::new()
                } else if s.model.is_empty() {
                    format!(" \u{b7} {}", s.provider)
                } else {
                    format!(" \u{b7} {} with {}", s.provider, s.model)
                };
                return format!(
                    "stopped \u{b7} {}{} \u{b7} try again {} \u{b7} Check me to try",
                    s.line,
                    who,
                    in_about(now, s.until_ms)
                );
            }
            CoreKind::Reading(msg) => return msg,
            CoreKind::Failure(e) => return e,
            CoreKind::Line(line) => {
                // The plain line stands beside the counts, as a failure or
                // the nothing-new words do.
                let n = self.comment_count();
                let pts = self.open_points();
                let plural =
                    |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
                if n == 0 {
                    let mut s = line;
                    if let Some(suffix) = self.cadence_suffix() {
                        s.push_str(" \u{b7} ");
                        s.push_str(suffix);
                    }
                    if let Some(held) = self.held_suffix() {
                        s.push_str(" \u{b7} ");
                        s.push_str(held);
                    }
                    return s;
                }
                let mut parts = Vec::new();
                if let Some(p) = self.read_to {
                    parts.push(format!("read to \u{b6}{p}"));
                }
                parts.push(plural(n, "comment"));
                if pts > 0 {
                    parts.push(plural(pts, "open point"));
                }
                parts.push(line);
                return parts.join(" \u{b7} ");
            }
            CoreKind::Waiting | CoreKind::Nothing | CoreKind::Idle => {}
        }
        // Waiting: a finished paragraph is owed a read at `wake_at` (the
        // settle pause, the 90 s gap, or the hourly cap reopening; after
        // which the gate may still ask for nothing, said when it happens).
        let waiting = self.wake_at.map(|t| {
            if t > now {
                format!("will read {}", in_about(now, t))
            } else {
                "will read soon".into()
            }
        });
        // Nothing to ask: the last read landed no notes, or the gate
        // looked at the paragraph and passed it by, for a few seconds only
        // (`nothing_until`), then the count alone. Never over a wait.
        let nothing = self.wake_at.is_none() && now < self.nothing_until;
        let n = self.comment_count();
        let pts = self.open_points();
        let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
        if n == 0 {
            let mut s = match (&waiting, nothing) {
                (Some(w), _) => w.clone(),
                (None, true) => "read \u{b7} nothing to ask".into(),
                (None, false) => "idle".into(),
            };
            if let Some(suffix) = self.cadence_suffix() {
                s.push_str(" \u{b7} ");
                s.push_str(suffix);
            }
            if let Some(held) = self.held_suffix() {
                s.push_str(" \u{b7} ");
                s.push_str(held);
            }
            return s;
        }
        let mut parts = Vec::new();
        if let Some(p) = self.read_to {
            parts.push(format!("read to \u{b6}{p}"));
        }
        parts.push(plural(n, "comment"));
        if pts > 0 {
            parts.push(plural(pts, "open point"));
        }
        if let Some(w) = &waiting {
            parts.push(w.clone());
        } else if nothing {
            parts.push("read \u{b7} nothing to ask".into());
        }
        if let Some(suffix) = self.cadence_suffix() {
            parts.push(suffix.to_owned());
        }
        if let Some(held) = self.held_suffix() {
            parts.push(held.to_owned());
        }
        parts.join(" \u{b7} ")
    }

    /// Why an automatic read is paused right now, in the words the bar shows ("paused on
    /// battery"); the consent hold has its own line above, and a lost window nobody sees.
    /// Without this the bar says "idle" while Enter and ⌘S do nothing.
    fn held_suffix(&self) -> Option<&str> {
        self.missing_model().or_else(|| held_phrase(self.held))
    }

    /// The bar's short state (see [`BarStatus`]): the word beside the count,
    /// its tooltip form and the worried face. The count itself is drawn by
    /// the bar around this; with no cards the bar reads "Delu · will read".
    pub(crate) fn bar_status(&self, cx: &gpui::App, window: gpui::EntityId) -> BarStatus {
        let now = super::clock::now_ms();
        let waiting = self.press_waiting(cx, window);
        Self::bar_of(
            self.core_kind(now, waiting),
            self.stopped.as_ref(),
            now,
            self.wake_at,
            self.troubled(),
            self.no_ai().then(|| self.connect_line()),
        )
    }

    /// Whether a press can stop something: a run, a reply on its way, or the
    /// press still waiting on its fresh look at the server (the moment before
    /// a read starts, when no run exists yet).
    fn stoppable(&self, waiting: bool) -> bool {
        self.run().is_some_and(|r| r.cancel.is_some()) || self.replying_stoppable() || waiting
    }

    /// The sentence for what the bar says now and the button that helps
    /// beside it: the one source the desktop popover and the phone's
    /// comments sheet draw from. `None` when there is nothing to say.
    pub(crate) fn sentence(
        &self,
        cx: &gpui::App,
        window: gpui::EntityId,
    ) -> Option<(String, Option<SentenceAction>)> {
        let now = super::clock::now_ms();
        let waiting = self.press_waiting(cx, window);
        let kind = self.core_kind(now, waiting);
        let no_ai = self.no_ai();
        // No AI connected: the one sentence that helps, with its way there.
        if no_ai && matches!(kind, CoreKind::Waiting | CoreKind::Idle) {
            return Some((self.connect_line().into(), Some(SentenceAction::SetUp)));
        }
        let bare = Self::bar_of(
            kind.clone(),
            self.stopped.as_ref(),
            now,
            self.wake_at,
            self.troubled(),
            no_ai.then(|| self.connect_line()),
        );
        if bare.tip.is_empty() {
            return None;
        }
        let action = match &kind {
            CoreKind::Line(line) if line.as_str() == delu_reader::NO_KINDS_LINE => {
                Some(SentenceAction::OpenSettings)
            }
            CoreKind::Line(line)
                if line.as_str() == crate::delu_settings::unreadable_line(false) =>
            {
                Some(SentenceAction::TryAgain)
            }
            CoreKind::Consent => Some(SentenceAction::Review),
            CoreKind::Reading(_) => self.stoppable(waiting).then_some(SentenceAction::Stop),
            CoreKind::Stopped(_) => self.stopped.as_ref().and_then(|s| match s.action {
                delu_reader::FailureAction::ChangeModel => Some(SentenceAction::ChangeModel),
                delu_reader::FailureAction::TryAgain => Some(SentenceAction::TryAgain),
                _ => None,
            }),
            _ => None,
        };
        Some((bare.tip, action))
    }

    /// One bar status per core kind: the short word, its sentence and the
    /// worried face. A word never stands without its sentence (the popover
    /// and the phone pill open it), walked by `every_bar_word_opens_a_sentence`.
    fn bar_of(
        kind: CoreKind,
        stopped: Option<&Stopped>,
        now: u64,
        wake: Option<u64>,
        worried: bool,
        // Said where no AI can be asked; `None` with one.
        no_ai: Option<&str>,
    ) -> BarStatus {
        match kind {
            CoreKind::ReadOnly => BarStatus {
                word: String::new(),
                tip: delu_annot::UPDATE_NOTICE.into(),
                worried: false,
            },
            // The bar renders the consent hold itself (lock + held words);
            // the short word stays empty so the pill never carries it.
            CoreKind::Consent => BarStatus {
                word: String::new(),
                tip: say::PERMISSION.into(),
                worried,
            },
            CoreKind::Stopped(_) => {
                let s = stopped.expect("stopped is active");
                BarStatus {
                    word: if s.gone {
                        "model gone".into()
                    } else {
                        "stopped".into()
                    },
                    tip: stopped_line(s, super::env::tz_offset_at_ms(s.until_ms)),
                    worried: true,
                }
            }
            CoreKind::Reading(_) => BarStatus {
                word: "reading".into(),
                tip: say::READING.into(),
                worried: false,
            },
            CoreKind::Failure(e) => BarStatus {
                word: "failed".into(),
                tip: e,
                worried: true,
            },
            CoreKind::Line(line) => BarStatus {
                word: line_word(&line).into(),
                tip: if line == crate::delu_settings::unreadable_line(false) {
                    say::UNREADABLE.into()
                } else {
                    line
                },
                worried: false,
            },
            // No AI connected: the bar says only "Delu"; the sentence that
            // helps is the tooltip's.
            CoreKind::Waiting => match no_ai {
                Some(line) => BarStatus {
                    word: String::new(),
                    tip: line.into(),
                    worried: false,
                },
                None => BarStatus {
                    word: "will read".into(),
                    tip: say::will_read(now, wake),
                    worried: false,
                },
            },
            CoreKind::Nothing => BarStatus {
                word: "nothing new".into(),
                tip: say::NOTHING.into(),
                worried: false,
            },
            CoreKind::Idle => BarStatus {
                word: String::new(),
                tip: String::new(),
                worried,
            },
        }
    }

    /// What the Delu button's small window says when there are no comments
    /// to open (PO follow-up 2): one plain line for the state Delu is in,
    /// and the one button that moves it. Check me is offered only where a
    /// press can work; with no AI connected it cannot, so the button is
    /// Set up (Delu AI settings) instead. While a read runs the button is
    /// Stop (a Check me press there would stop it anyway, glue's press
    /// path); on a read-only note there is no button, only the reason.
    pub(crate) fn status_popover(
        &self,
        cx: &gpui::App,
        window: gpui::EntityId,
    ) -> (String, Option<StatusAction>) {
        let now = super::clock::now_ms();
        let waiting = self.press_waiting(cx, window);
        let kind = self.core_kind(now, waiting);
        if matches!(kind, CoreKind::ReadOnly) {
            return (self.status_text(cx, window), None);
        }
        if self.consent_held {
            return (say::PERMISSION.into(), Some(StatusAction::ReviewConsent));
        }
        if self.no_ai() {
            return (
                self.connect_line().into(),
                Some(StatusAction::OpenAiSettings),
            );
        }
        match kind {
            // Stop only where a press can stop something.
            CoreKind::Reading(_) => (
                self.status_text(cx, window),
                self.stoppable(waiting).then_some(StatusAction::Stop),
            ),
            // By state, not by string (follow-up L1): the idle line with its
            // cadence and held suffixes becomes one plain sentence.
            CoreKind::Idle if self.comment_count() == 0 => {
                let mut line = say::NOT_READ.to_owned();
                if let Some(s) = self.cadence_suffix() {
                    line.push_str(" \u{b7} ");
                    line.push_str(s);
                }
                if let Some(h) = self.held_suffix() {
                    line.push_str(" \u{b7} ");
                    line.push_str(h);
                }
                line.push('.');
                (line, Some(StatusAction::CheckMe))
            }
            _ => (self.status_text(cx, window), Some(StatusAction::CheckMe)),
        }
    }

    /// The schedule fact the status carries only off the default, short enough to fold away
    /// rather than push the bar (the top bar measures these words and folds to the counter):
    /// "reads only when you ask" / "reads every 5 minutes". At the default nothing is said, so
    /// the absence means the default. From the bridge's live mode, by the one cadence table.
    fn cadence_suffix(&self) -> Option<&'static str> {
        // With no AI, or with questions switched off, nothing reads this note on any schedule.
        if self.no_ai() || !crate::settings::prefs().reader.questions_enabled {
            return None;
        }
        match Cadence::from_mode(self.bridge.as_ref()?.mode()) {
            Cadence::Paragraph => None,
            Cadence::FiveMinutes => Some("reads every 5 minutes"),
            Cadence::OnAsk => Some("reads only when you ask"),
        }
    }

    /// The status line is saying that something Delu tried went wrong (a failed read, a model that
    /// could not be reached, a note it could not use): the mark beside it is the worried one.
    pub(crate) fn troubled(&self) -> bool {
        self.note_troubled(self.note_key())
    }

    /// The annotation highlighted in the text: the selected note, else the hovered one.
    pub(crate) fn active(&self) -> Option<String> {
        self.selected.clone().or_else(|| self.hover.clone())
    }
}

impl Drop for DeluReader {
    fn drop(&mut self) {
        // The App is gone. A check it left in flight may be resumed by the next App in this
        // process (Android destroys the Activity and keeps the process); until this line, an
        // App alive elsewhere never resumes it.
        self.app_alive
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

/// [`State::troubled`] over plain values: the line shows `error`, and it is the failure, and
/// nothing else has the line (a read under way, a read-only vault's notice).
fn is_troubled(read_only: bool, reading: bool, error: Option<&str>, failure: Option<&str>) -> bool {
    !read_only && !reading && error.is_some() && error == failure
}

#[cfg(test)]
impl DeluReader {
    /// Every bar state, for the phone sheet's walk. The match below is
    /// exhaustive on purpose: a new state does not compile without a case,
    /// so none can be added without the sheet carrying its sentence.
    pub(crate) fn all_core_kinds_for_test() -> Vec<CoreKind> {
        let all = vec![
            CoreKind::ReadOnly,
            CoreKind::Consent,
            CoreKind::Stopped("plan limit used up".into()),
            CoreKind::Reading("reading\u{2026}".into()),
            CoreKind::Failure("Delu couldn't reach the model.".into()),
            CoreKind::Line(delu_reader::NO_KINDS_LINE.into()),
            CoreKind::Line("Delu couldn't read the answer. Try again.".into()),
            CoreKind::Waiting,
            CoreKind::Nothing,
            CoreKind::Idle,
        ];
        for kind in &all {
            match kind {
                CoreKind::ReadOnly
                | CoreKind::Consent
                | CoreKind::Stopped(_)
                | CoreKind::Reading(_)
                | CoreKind::Failure(_)
                | CoreKind::Line(_)
                | CoreKind::Waiting
                | CoreKind::Nothing
                | CoreKind::Idle => {}
            }
        }
        all
    }

    /// Makes the reader report `kind` now: only the fields `core_kind`
    /// reads, cleared first so one case cannot leak into the next.
    pub(crate) fn set_core_kind_for_test(&mut self, kind: &CoreKind) {
        let now = super::clock::now_ms();
        let key = self.note_key().map(str::to_owned).unwrap_or_default();
        self.read_only = false;
        self.consent_held = false;
        // An AI is connected: with none, the bar says nothing of any state.
        self.refusal = None;
        self.held = Hold::None;
        self.stopped = None;
        self.runs.clear();
        self.replies.clear();
        self.wake_at = None;
        self.nothing_until = 0;
        self.errors.remove(&key);
        self.failures.remove(&key);
        match kind {
            CoreKind::ReadOnly => self.read_only = true,
            CoreKind::Consent => self.consent_held = true,
            CoreKind::Stopped(line) => {
                self.stopped = Some(Stopped {
                    line: line.clone(),
                    action: delu_reader::FailureAction::ChangeModel,
                    until_ms: now + 60_000,
                    reset_ms: None,
                    provider: String::new(),
                    model: String::new(),
                    gone: false,
                });
            }
            CoreKind::Reading(_) => {
                self.runs.insert(
                    key.clone(),
                    Run {
                        progress: Some(Progress::new(now)),
                        cancel: Some(futures::channel::oneshot::channel().0),
                        ..Run::default()
                    },
                );
            }
            CoreKind::Failure(e) => self.set_trouble_at(&key, e.clone()),
            CoreKind::Line(l) => self.set_line_at(&key, Some(l.clone())),
            CoreKind::Waiting => self.wake_at = Some(now + 60_000),
            CoreKind::Nothing => self.nothing_until = now + 60_000,
            CoreKind::Idle => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_annot::{Anchor, Annotation};

    #[test]
    fn stopped_line_and_short_date_read_plainly() {
        let s = Stopped {
            line: "plan limit reached".into(),
            action: delu_reader::FailureAction::ChangeModel,
            until_ms: 1_797_897_600_000,
            reset_ms: Some(1_797_897_600_000),
            provider: "Anthropic".into(),
            model: "Claude Sonnet 5.5".into(),
            gone: false,
        };
        assert_eq!(
            stopped_line(&s, 0),
            "Plan limit reached \u{b7} Anthropic with Claude Sonnet 5.5 \u{b7} resets 22 Dec"
        );
        // The same instant reads 21 Dec at UTC-8.
        assert_eq!(
            stopped_line(&s, -8 * 3_600_000),
            "Plan limit reached \u{b7} Anthropic with Claude Sonnet 5.5 \u{b7} resets 21 Dec"
        );
        let bare = Stopped {
            line: "plan limit reached".into(),
            action: delu_reader::FailureAction::ChangeModel,
            until_ms: 0,
            reset_ms: None,
            provider: String::new(),
            model: String::new(),
            gone: false,
        };
        assert_eq!(stopped_line(&bare, 0), "Plan limit reached");
        assert_eq!(held_phrase(Hold::Battery), Some("paused on battery"));
        assert_eq!(
            held_phrase(Hold::DailyLimit),
            Some("paused at today's limit")
        );
        assert_eq!(
            held_phrase(Hold::HourlyLimit),
            Some("paused at this hour's limit")
        );
        // With no AI nothing is paused: the bar shows the face alone.
        assert_eq!(held_phrase(Hold::NoProvider), None);
        assert_eq!(held_phrase(Hold::Stopped), None);
    }

    /// Every word the bar can say carries its sentence: the popover and the
    /// phone pill open it, so a new word must bring one. This walks them all.
    #[test]
    fn every_bar_word_opens_a_sentence() {
        let stopped = Stopped {
            line: "plan limit used up".into(),
            action: delu_reader::FailureAction::ChangeModel,
            until_ms: 1_797_897_600_000,
            reset_ms: None,
            provider: String::new(),
            model: String::new(),
            gone: false,
        };
        let kinds = [
            CoreKind::ReadOnly,
            CoreKind::Consent,
            CoreKind::Stopped("plan limit used up".into()),
            CoreKind::Reading("reading\u{2026}".into()),
            CoreKind::Failure("Something went wrong.".into()),
            CoreKind::Line(delu_reader::NO_KINDS_LINE.into()),
            CoreKind::Line("Delu couldn't read the answer. Try again.".into()),
            CoreKind::Line("Delu found nothing it could point to".into()),
            CoreKind::Waiting,
            CoreKind::Nothing,
            CoreKind::Idle,
        ];
        for kind in kinds {
            let what = format!("{kind:?}");
            let bare = DeluReader::bar_of(kind, Some(&stopped), 0, Some(60_000), false, None);
            assert!(
                bare.word.is_empty() || !bare.tip.is_empty(),
                "the word {:?} ({what}) has no sentence to open",
                bare.word
            );
        }
    }

    #[test]
    fn the_mark_is_worried_only_while_the_status_says_the_failure() {
        let f = Some("Delu couldn't reach the model. Check your connection and try again.");
        assert!(is_troubled(false, false, f, f));
        // a hint or "stopped" took the line: not a failure
        assert!(!is_troubled(false, false, Some("stopped"), f));
        // nothing wrong (before any failure, and after one was cleared)
        assert!(!is_troubled(false, false, None, None));
        assert!(!is_troubled(false, false, None, f));
        // reading again, and a read-only vault's notice, have the line
        assert!(!is_troubled(false, true, f, f));
        assert!(!is_troubled(true, false, f, f));
    }

    #[test]
    fn card_humanises_the_fallacy_and_resolves_sources() {
        let mut a = Annotation::new(
            "a1",
            "n1",
            Kind::Fallacy,
            Author::Ai {
                model: "mock".into(),
            },
            Anchor::from_range("Everyone hates it.", 0, 8),
            0,
        );
        a.fallacy_name = Some("hasty_generalisation".into());
        a.sources.push(delu_annot::SourceQuote {
            note_id: "n9".into(),
            block_id: "b".into(),
            quote: "q".into(),
        });
        let c = Card::from_annotation(&a, &|id| {
            (id.as_str() == "n9").then(|| ("Flat hunt".to_owned(), Some("14 Mar".to_owned())))
        });
        assert_eq!(c.fallacy.as_deref(), Some("Hasty generalisation"));
        assert_eq!(
            c.sources,
            vec![Source {
                note_id: "n9".into(),
                title: "Flat hunt".into(),
                quote: "q".into(),
                date: Some("14 Mar".into())
            }]
        );
        assert_eq!(c.quote, "Everyone");
        assert_eq!(c.label, "Fallacy");
    }

    #[test]
    fn a_source_the_mirror_lacks_never_shows_its_id() {
        let mut a = Annotation::new(
            "a",
            "n1",
            Kind::Contradiction,
            Author::Ai {
                model: "mock".into(),
            },
            Anchor::from_range("Everyone hates it.", 0, 8),
            0,
        );
        a.sources.push(delu_annot::SourceQuote {
            note_id: "01JET5W3CQ8M2K4N6P7R9S0TW5".into(),
            block_id: "b".into(),
            quote: "q".into(),
        });
        let c = Card::from_annotation(&a, &|_| None);
        assert_eq!(c.sources[0].title, UNKNOWN_SOURCE);
        assert!(!c.sources[0].title.contains("01JET"));
    }

    #[test]
    fn accepted_and_pinned_notes_are_the_open_points() {
        let mk = |state| {
            let mut a = Annotation::new(
                "a",
                "n",
                Kind::Counterpoint,
                Author::Ai { model: "m".into() },
                Anchor::from_range("Some words here.", 0, 4),
                0,
            );
            a.state = state;
            Card::from_annotation(&a, &|_| None)
        };
        let cards = [
            mk(State::Open),
            mk(State::Accepted),
            mk(State::Pinned),
            mk(State::Dismissed),
        ];
        assert_eq!(count_open_points(&cards), 2);
        assert_eq!(count_open_points(&cards[..1]), 0);
    }

    #[test]
    fn the_meta_line_names_the_latest_read_and_the_model_that_ran() {
        let mut a = Annotation::new(
            "a",
            "n",
            Kind::Counterpoint,
            Author::Ai {
                model: "ollama/llama3.1:8b".into(),
            },
            Anchor::from_range("Some words here.", 0, 4),
            0,
        );
        a.created_at = 0;
        let c = Card::from_annotation(&a, &|_| None);
        assert_eq!(c.meta(2 * 3_600_000), "read 2 h ago \u{b7} llama3.1:8b");
        a.replies.push(delu_annot::Reply {
            id: delu_annot::ReplyId::new("r1"),
            author: Author::Ai {
                model: "ollama/llama3.1:8b".into(),
            },
            body: "ok".into(),
            at: 2 * 3_600_000 - 5_000,
        });
        let c = Card::from_annotation(&a, &|_| None);
        assert_eq!(c.meta(2 * 3_600_000), "read just now \u{b7} llama3.1:8b");
        a.author = Author::User;
        assert_eq!(
            Card::from_annotation(&a, &|_| None).meta(0),
            "read just now"
        );
    }

    #[test]
    fn a_seeded_read_with_no_model_names_only_the_time() {
        let mut a = Annotation::new(
            "a",
            "n",
            Kind::Counterpoint,
            Author::Ai {
                model: String::new(),
            },
            Anchor::from_range("Some words here.", 0, 4),
            0,
        );
        a.created_at = 0;
        assert_eq!(
            Card::from_annotation(&a, &|_| None).meta(6 * 86_400_000),
            "read 6 d ago"
        );
    }

    #[test]
    fn the_meta_line_names_the_model_that_answered_last() {
        let mut a = Annotation::new(
            "a",
            "n",
            Kind::Counterpoint,
            Author::Ai {
                model: "claude-sonnet-4-5".into(),
            },
            Anchor::from_range("Some words here.", 0, 4),
            0,
        );
        a.replies.push(delu_annot::Reply {
            id: delu_annot::ReplyId::new("r1"),
            author: Author::Ai {
                model: "opencode-go/deepseek-v4.1-flash".into(),
            },
            body: "ok".into(),
            at: 1_000,
        });
        a.replies.push(delu_annot::Reply {
            id: delu_annot::ReplyId::new("r2"),
            author: Author::User,
            body: "no".into(),
            at: 2_000,
        });
        let c = Card::from_annotation(&a, &|_| None);
        assert_eq!(c.meta(2_000), "read just now \u{b7} deepseek-v4.1-flash");
    }

    #[test]
    fn a_steelman_is_labelled_not_a_verdict() {
        let mk = |kind| {
            let mut a = Annotation::new(
                "a",
                "n",
                kind,
                Author::Ai { model: "m".into() },
                Anchor::from_range("Some words here.", 0, 4),
                0,
            );
            if kind == Kind::Fallacy {
                a.fallacy_name = Some("straw_man".into());
            }
            Card::from_annotation(&a, &|_| None)
        };
        assert_eq!(
            mk(Kind::Steelman).sub_label().as_deref(),
            Some("not a verdict")
        );
        assert_eq!(mk(Kind::Fallacy).sub_label().as_deref(), Some("straw man"));
        assert_eq!(mk(Kind::Counterpoint).sub_label(), None);
    }

    #[test]
    fn dates_read_as_day_and_month() {
        assert_eq!(short_date("2026-03-14").as_deref(), Some("14 Mar"));
        assert_eq!(short_date("2026-12-05T10:00:00Z").as_deref(), Some("5 Dec"));
        assert_eq!(short_date("2026-13-01"), None);
        assert_eq!(short_date("soon"), None);
    }

    #[test]
    fn the_margin_follows_the_measured_shape() {
        // a column stands beside the text, open or closed
        assert_eq!(margin_mode(MarginShape::Column, false), MarginMode::Beside);
        assert_eq!(margin_mode(MarginShape::Column, true), MarginMode::Beside);
        // a gutter opens its note over the page only when asked
        assert_eq!(margin_mode(MarginShape::Gutter, false), MarginMode::Hidden);
        assert_eq!(margin_mode(MarginShape::Gutter, true), MarginMode::Panel);
    }

    #[test]
    fn progress_reads_in_real_phases_and_never_guesses() {
        let mut p = Progress::new(1_000);
        assert_eq!(p.shown, "Reading the whole note\u{2026}");
        let mut loading = Progress::new(0);
        loading.loading = true;
        loading.refresh(0);
        assert_eq!(loading.shown, "Loading your local model\u{2026}");
        loading.thinking = true;
        loading.refresh(1_000);
        assert_eq!(
            loading.shown, "Turning it over \u{b7} 1 s",
            "it has started"
        );
        p.thinking = true;
        assert!(p.refresh(24_400));
        assert_eq!(p.shown, "Turning it over \u{b7} 23 s");
        assert!(!p.refresh(24_900), "the same second reads the same");
        p.writing = true;
        p.refresh(30_000);
        assert_eq!(p.shown, "Writing notes\u{2026}");
        p.cards = 2;
        p.refresh(31_000);
        assert_eq!(p.shown, "Writing notes \u{b7} 2 so far");
        assert!(!p.shown.contains('%'));
    }

    #[test]
    fn times_read_as_the_mockup_has_them() {
        assert_eq!(ago(10_000, 9_000), "just now");
        assert_eq!(ago(130_000, 10_000), "2 min ago");
        assert_eq!(ago(3 * 3_600_000, 0), "3 h ago");
        assert_eq!(ago(5 * 86_400_000, 0), "5 d ago");
        assert_eq!(ago(0, 5_000), "just now");
        // the same minute as ui::when_at
        assert_eq!(ago(50_000, 0), "just now");
        assert_eq!(ago(60_000, 0), "1 min ago");
    }

    #[test]
    fn a_persons_own_id_lines_do_not_change_card_titles() {
        let plain = titles_by_id(
            [(
                "A".to_owned(),
                "---\ndelu-id: abc1\ncreated: 2026-03-14\n---\n# A\n".to_owned(),
            )]
            .into_iter(),
        );
        let authored = titles_by_id(
            [
                (
                    "A".to_owned(),
                    "---\nid: project-x\ndelu-id: abc1\ncreated: 2026-03-14\n---\n# A\n".to_owned(),
                ),
                (
                    "B".to_owned(),
                    "---\nid: 202401011200\ncreated: 2026-03-15\n---\n# B\n".to_owned(),
                ),
            ]
            .into_iter(),
        );
        assert_eq!(plain, authored);
    }

    #[test]
    fn a_source_outside_the_mirror_is_found_by_its_id() {
        let ids = titles_by_id(
            [
                (
                    "Why I quit tracking habits".to_owned(),
                    "---\ndelu-id: 01JET5W3CQ8M2K4N6P7R9S0TW5\ncreated: 2026-03-14\n---\n# Why\n"
                        .to_owned(),
                ),
                ("No id".to_owned(), "# No id\n".to_owned()),
            ]
            .into_iter(),
        );
        assert_eq!(ids.len(), 1);
        assert_eq!(
            ids["01JET5W3CQ8M2K4N6P7R9S0TW5"],
            (
                "Why I quit tracking habits".to_owned(),
                Some("14 Mar".to_owned())
            )
        );
    }
}
