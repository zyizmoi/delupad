//! The last line of the Connections list. It follows two
//! plain facts, AI and similar notes, and holds at most one offer. A download that waits for
//! Wi-Fi by itself has a line of its own. The Graph's strip says the same words and keeps the
//! same × state.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use delu_graph::{
    AiFact, Card, CardWord, FilesFact, LastLineFacts, LinePair, Offer, SimilarFact, Sitting,
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use web_time::Instant;

use super::PanelFilter;
use super::atoms::{btn, c, icon_btn};
use crate::app::{View, Workspace};
use crate::delu_ai_rows::{SimilarRow, comparing_on};
use crate::delu_reader::state::Hold;
use crate::delu_settings::Cadence;
use crate::delu_sync::SimilarFiles;
use crate::delu_sync::capability::MeaningSearch;
use crate::delu_sync::link::Wait;
use crate::delu_theme::Token;
use crate::design::{focus, motion};
use crate::settings::Preferences;

/// How long a line that is done takes to fold away (`--dur-short`).
const FOLD: Duration = motion::SHORT;

/// How long a card that a look found something for stays lit, before the light goes.
const LIT: Duration = Duration::from_millis(1200);

/// The button of the line, for the focus to come back to it.
const BUTTON: &str = "cx-line-go";

/// What stands at the end of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EndLine {
    /// One of the cases of §5.2; × hides it for this pair of facts.
    Offer(Offer, LinePair),
    /// The download waits for Wi-Fi by itself (§6.1).
    DownloadNow,
}

impl EndLine {
    /// The sentence. "30 MB" holds together (a no-break space). With no AI it says what the
    /// Delu AI page says: a key, a ChatGPT sign-in and a local model all do.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::DownloadNow => "Finding similar notes needs a 30\u{a0}MB download.",
            Self::Offer(Offer::TurnOnSimilar { download: true }, _) => {
                "Find similar notes on this device, without AI. One 30\u{a0}MB download."
            }
            Self::Offer(Offer::TurnOnSimilar { download: false }, _) => {
                "Find similar notes on this device, without AI."
            }
            Self::Offer(Offer::SetUp, _) => {
                "Delu can spot where notes agree or disagree. Needs an AI."
            }
            Self::Offer(Offer::TurnOnBoth { download: true }, _) => {
                "Find similar notes and where they agree or disagree. One 30\u{a0}MB download."
            }
            Self::Offer(Offer::TurnOnBoth { download: false }, _) => {
                "Find similar notes and where they agree or disagree."
            }
            Self::Offer(..) => "Delu can spot where notes agree or disagree.",
        }
    }

    pub(crate) fn button(self) -> &'static str {
        match self {
            Self::DownloadNow => "Download now",
            Self::Offer(Offer::SetUp, _) => "Set up",
            Self::Offer(..) => "Turn on",
        }
    }

    /// Which case this is, for tests.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::DownloadNow => "download",
            Self::Offer(Offer::TurnOnSimilar { .. }, _) => "similar",
            Self::Offer(Offer::SetUp, _) => "set-up",
            Self::Offer(Offer::TurnOnBoth { .. }, _) => "both",
            Self::Offer(..) => "agree",
        }
    }
}

/// What the line remembers in this sitting; × is the one thing kept on disk.
#[derive(Default)]
pub(crate) struct LineState {
    /// Similar notes were switched on with no AI: Set up waits. True once a list was shown
    /// with the files there, so the next note opened brings the line.
    waits: Option<bool>,
    /// The note Set up was pressed on: on the way back, Delu looks at it once.
    set_up: Option<String>,
    /// The next list drawn takes the focus: to its line, else its last card, else its chip.
    refocus: bool,
    /// Settings' providers take the focus when the page draws.
    pub(crate) focus_providers: Cell<bool>,
    /// Back to note takes the focus when the bar draws.
    pub(crate) focus_back: Cell<bool>,
    /// Turn on waits on the one question: the line that was pressed.
    pub(crate) pressed: Option<EndLine>,
    /// A line that is done, folding away.
    leaving: Option<(Instant, EndLine)>,
    /// How tall the line was last drawn, for its fold.
    height: Rc<Cell<f32>>,
    /// The open note's connections a look just found something for, and when.
    lit: Option<(Instant, Vec<String>)>,
}

impl LineState {
    /// The next list drawn gives the line's button the keys.
    #[cfg(test)]
    pub(crate) fn focus_line(&mut self) {
        self.refocus = true;
    }

    /// Settings was opened by Set up, and the person has not come back yet.
    pub(crate) fn from_set_up(&self) -> bool {
        self.set_up.is_some()
    }
}

/// Whether similar notes count as on: the row is, or a download runs or waits. Files that went
/// and are not being fetched count as off, so a press is offered.
fn similar_fact(row: SimilarRow) -> SimilarFact {
    if row.on() && row != SimilarRow::Waiting {
        SimilarFact::On
    } else {
        SimilarFact::Off
    }
}

impl Workspace {
    /// Whether an AI is connected, and whether comparing is switched on: by its switches, or
    /// by Not now on the one question.
    pub(crate) fn gx_ai_fact(&self) -> AiFact {
        self.ai_fact_in(&crate::settings::prefs())
    }

    fn ai_fact_in(&self, prefs: &Preferences) -> AiFact {
        if crate::delu_settings::in_use_provider(&prefs.reader).is_none() {
            AiFact::None
        } else if !comparing_on(prefs)
            || (self.reader.consent_held && prefs.reader.consent_declined)
        {
            AiFact::Off
        } else {
            AiFact::On
        }
    }

    /// Whether Delu may compare notes now: an AI that can be asked, comparing switched on, and
    /// the yes given. [`Self::gx_ai_fact`] counts an unanswered sheet as on, for the offers.
    pub(crate) fn gx_delu_compares(&self) -> bool {
        self.gx_ai_fact() == AiFact::On && !self.reader.consent_held && !self.reader.no_ai()
    }

    /// The line under an empty Tensions page: when Delu looks, or nothing where it will not.
    pub(crate) fn gx_tensions_promise(&self) -> &'static str {
        let paused = !matches!(self.reader.held, Hold::None | Hold::Window | Hold::Flow);
        if !self.gx_delu_compares() || paused {
            return "";
        }
        match crate::settings::prefs().reader.cadence {
            Cadence::OnAsk => "Delu looks for them when you ask.",
            Cadence::Paragraph | Cadence::FiveMinutes => "Delu looks for them while you write.",
        }
    }

    /// The one line that stands at the end of the list now, if any.
    pub(crate) fn gx_end_line(&self) -> Option<EndLine> {
        // Asked once a draw: every fact below reads this one copy.
        let prefs = crate::settings::prefs();
        let similar = self.similar_facts_in(&prefs);
        let row = similar.row();
        if row == SimilarRow::Desktop {
            return None;
        }
        let fact = similar_fact(row);
        let on = fact == SimilarFact::On;
        let ai = self.ai_fact_in(&prefs);
        if ai == AiFact::On && on {
            return (row == SimilarRow::Held(Wait::Wifi)).then_some(EndLine::DownloadNow);
        }
        let files = if similar.device == MeaningSearch::Ready || similar.files == SimilarFiles::Kept
        {
            Some(FilesFact::There)
        } else {
            (similar.files == SimilarFiles::Missing).then_some(FilesFact::Missing)
        };
        let coming = matches!(
            row,
            SimilarRow::Fetching
                | SimilarRow::Held(_)
                | SimilarRow::Failed
                | SimilarRow::On { download: true }
        );
        // With no AI there is nothing to press while the files are on their way. Files that
        // are here and only loading are not on their way.
        if ai == AiFact::None
            && on
            && (files == Some(FilesFact::Missing) || (files.is_none() && coming))
        {
            return None;
        }
        // An offer that switches similar notes on names the size, and Set up waits for files
        // that may not be there: both wait for the look at the device.
        let files = match files {
            Some(files) => files,
            None if on && ai != AiFact::None => FilesFact::There,
            None => return None,
        };
        let pair = LinePair::new(ai, fact)?;
        let sitting = if ai == AiFact::None && self.gx.line.waits.is_some() {
            Sitting::JustTurnedOn
        } else {
            Sitting::Fresh
        };
        delu_graph::last_line(&LastLineFacts {
            ai,
            similar: fact,
            files,
            dismissed: prefs.agree_hint,
            sitting,
        })
        .map(|offer| EndLine::Offer(offer, pair))
    }

    /// The press of the line's button.
    pub(crate) fn gx_press_line(&mut self, line: EndLine, cx: &mut Context<Self>) {
        match line {
            EndLine::Offer(Offer::SetUp, _) => return self.gx_set_up(cx),
            // The one yes comes first whenever an AI is connected; Not now changes nothing.
            EndLine::Offer(..)
                if self.gx_ai_fact() != AiFact::None
                    && crate::delu_consent::request(
                        crate::delu_consent::Action::LineTurnOn,
                        cx,
                    ) =>
            {
                self.gx.line.pressed = Some(line);
                return;
            }
            EndLine::Offer(..) => self.gx_line_turn_on(cx),
            EndLine::DownloadNow => self.set_similar_row(true, cx),
        }
        self.gx_line_done(line, cx);
    }

    /// Turn on does what its line says: similar notes, and with an AI the agree row and its
    /// compare switch, then one look at this note. A kind switched off in More stays off.
    pub(crate) fn gx_line_turn_on(&mut self, cx: &mut Context<Self>) {
        let ai = self.gx_ai_fact() != AiFact::None;
        if ai {
            // asked first: the switches below start whatever is due
            self.gx_look_once(cx);
        }
        if similar_fact(self.similar_facts().row()) == SimilarFact::Off {
            self.set_similar_row(true, cx);
        }
        if ai && !comparing_on(&crate::settings::prefs()) {
            self.set_pref(
                |p| {
                    p.reader.tensions_row = true;
                    p.graph.set_ai_relations(true);
                },
                cx,
            );
        }
    }

    /// One look at this note's pairs that were not compared yet, because the person just
    /// asked: it waits for similar notes where they are still on their way. On the Graph no
    /// note is meant.
    fn gx_look_once(&mut self, cx: &mut Context<Self>) {
        if self.view == View::Doc
            && let Some(path) = self.reader.path.clone()
        {
            self.graph.update(cx, |g, cx| g.look_at(&path, cx));
        }
    }

    /// The press was on the Graph's strip: the list, opened later, takes no focus for it.
    pub(crate) fn gx_line_not_in_list(&mut self) {
        self.gx.line.refocus = false;
        self.gx.line.leaving = None;
    }

    /// ×: hidden for the present pair of facts, also after a restart, and nothing else
    /// steps forward in its place.
    pub(crate) fn gx_hide_line(&mut self, line: EndLine, cx: &mut Context<Self>) {
        if let EndLine::Offer(_, pair) = line {
            self.set_pref(|p| p.agree_hint = Some(pair), cx);
        }
        self.gx_line_done(line, cx);
    }

    pub(crate) fn gx_line_done(&mut self, line: EndLine, cx: &mut Context<Self>) {
        self.gx.line.leaving = motion::animating().then(|| (motion::now(), line));
        self.gx.line.refocus = true;
        cx.notify();
    }

    /// A change in either fact ends what × hid. Called where a fact can change.
    pub(crate) fn gx_line_settle(&mut self, cx: &mut Context<Self>) {
        let Some(hidden) = crate::settings::prefs().agree_hint else {
            return;
        };
        let ai = self.gx_ai_fact();
        if LinePair::new(ai, similar_fact(self.similar_facts().row())) != Some(hidden) {
            self.set_pref(|p| p.agree_hint = None, cx);
        }
    }

    /// Similar notes were switched on: with no AI the next offer waits.
    pub(crate) fn gx_similar_switched_on(&mut self) {
        if self.gx_ai_fact() == AiFact::None {
            self.gx.line.waits = Some(false);
        }
    }

    /// A list is on screen: with the files there, the person has seen what the download got.
    pub(crate) fn gx_list_shown(&mut self) {
        let similar = self.similar_facts();
        if self.gx.line.waits == Some(false)
            && (similar.device == MeaningSearch::Ready || similar.files == SimilarFiles::Kept)
        {
            self.gx.line.waits = Some(true);
        }
    }

    /// A note is opened, the same one again too.
    pub(crate) fn gx_note_opened(&mut self) {
        if self.gx.line.waits == Some(true) {
            self.gx.line.waits = None;
        }
    }

    /// Back from Settings to the note. After Set up, Delu starts with this note.
    pub(crate) fn gx_back_from_settings(&mut self, cx: &mut Context<Self>) {
        self.gx_note_opened();
        let Some(note) = self.gx.line.set_up.take() else {
            return;
        };
        if self.reader.path.as_deref() != Some(note.as_str()) {
            return;
        }
        self.gx.line.refocus = true;
        if self.gx_ai_fact() == AiFact::On && !self.reader.consent_held {
            self.gx_look_once(cx);
        }
    }

    /// The look found something: those cards of the open note are lit where they stand. The
    /// list does not scroll and nothing announces it.
    pub(crate) fn gx_found(&mut self, pairs: &[(String, String)], cx: &mut Context<Self>) {
        let Some(me) = self.reader.path.clone() else {
            return;
        };
        let others = pairs
            .iter()
            .filter_map(|(a, b)| {
                if *a == me {
                    Some(b.clone())
                } else {
                    (*b == me).then(|| a.clone())
                }
            })
            .collect();
        self.gx.line.lit = Some((motion::now(), others));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIT).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    /// How lit this card is, 1 to 0: full for 1.2 s, then gone in 240 ms (reduced motion: at
    /// once). Only an agreement or a disagreement is a find.
    pub(crate) fn gx_light(&self, card: &Card, window: &mut Window) -> f32 {
        let Some((at, others)) = &self.gx.line.lit else {
            return 0.;
        };
        if !matches!(card.word(), CardWord::Agrees | CardWord::Disagrees)
            || !others.iter().any(|o| o == card.other().as_str())
        {
            return 0.;
        }
        let since = motion::since(*at);
        if since < LIT {
            return 1.;
        }
        let left = 1. - (since - LIT).as_secs_f32() / motion::MEDIUM.as_secs_f32();
        if left <= 0. || !motion::animating() {
            return 0.;
        }
        window.request_animation_frame();
        left
    }

    /// Set up: Settings, Delu AI, at the providers (§5.3).
    fn gx_set_up(&mut self, cx: &mut Context<Self>) {
        // there is a note to come back to only where Set up stood beside one
        self.gx.line.set_up = self.reader.path.clone().filter(|_| self.view == View::Doc);
        self.gx.line.focus_providers.set(true);
        self.open_settings(crate::settings::Page::Reader, cx);
    }

    /// The one yes or Not now was answered on the way through Set up: Back to note has the keys.
    pub(crate) fn gx_answered_in_set_up(&mut self) {
        if self.view == View::Settings && self.gx.line.set_up.is_some() {
            self.gx.line.focus_back.set(true);
        }
    }

    /// The end of the list: the line that stands, and the one just done folding away.
    pub(crate) fn gx_end_of_list(
        &mut self,
        me: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.gx_list_shown();
        let line = self.gx_end_line();
        let mut out = Vec::new();
        if let Some((at, gone)) = self.gx.line.leaving {
            let t = motion::since(at).as_secs_f32() / FOLD.as_secs_f32();
            if t >= 1. || !motion::animating() {
                self.gx.line.leaving = None;
            } else if line.is_none() {
                window.request_animation_frame();
                let h = self.gx.line.height.get() * (1. - motion::ease_out(t));
                out.push(
                    div()
                        .debug_selector(|| "cx-line-leaving".into())
                        .h(px(h))
                        .flex_none()
                        .overflow_hidden()
                        .opacity(1. - t)
                        .child(line_box(gone, false))
                        .into_any_element(),
                );
            }
        }
        if let Some(line) = line {
            out.push(self.gx_end_line_row(line, window, cx));
        }
        if std::mem::take(&mut self.gx.line.refocus) {
            self.gx_focus_end(me, line.is_some(), window, cx);
        }
        out
    }

    fn gx_end_line_row(
        &mut self,
        line: EndLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = self.gx.line.height.clone();
        let go = btn(BUTTON, line.button())
            .flex_none()
            // a finger's target on a phone, as Undo in the same sheet is
            .when(crate::delu_mobile::touch_targets(), |d| d.h(px(48.)))
            .debug_selector(|| BUTTON.into())
            .on_click(cx.listener(move |w, _, _, cx| w.gx_press_line(line, cx)));
        let go = focus::control(go, 6., true, false, false, window, cx);
        let hide = matches!(line, EndLine::Offer(..)).then(|| {
            let touch = crate::delu_mobile::touch_targets();
            let hide = icon_btn("cx-line-hide", "dl-x")
                .flex_none()
                .when(touch, |d| d.size(px(48.)))
                .aria_label("Hide this line")
                .debug_selector(|| "cx-line-hide".into())
                .on_click(cx.listener(move |w, _, _, cx| w.gx_hide_line(line, cx)));
            focus::control(hide, 6., false, false, false, window, cx)
        });
        line_box(line, true)
            .relative()
            .child(
                canvas(
                    move |b, _, _| height.set(f32::from(b.size.height)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(go)
            .children(hide)
            .into_any_element()
    }

    /// The pressed button is gone: the focus goes to the line if one stands, else the last
    /// card's relation line, else the chosen chip.
    fn gx_focus_end(&mut self, me: &str, line: bool, window: &mut Window, cx: &mut Context<Self>) {
        let last_card = || {
            let other = self.gx_visible_order(me, cx).pop()?;
            self.gx
                .card_focus
                .iter()
                .find(|(at, _)| at.0 == super::note_cards::Spot::List && at.2 == other)
                .map(|(_, handle)| handle.clone())
        };
        let to = if line {
            focus::handle(&BUTTON.into(), window, cx)
        } else if let Some(card) = last_card() {
            card
        } else {
            let chip = PanelFilter::of_mask(self.gx.mask).unwrap_or(PanelFilter::All);
            focus::handle(&chip.id(), window, cx)
        };
        window.on_next_frame(move |window, cx| window.focus(&to, cx));
    }
}

/// The line's box: a hairline above, the sentence, wrapped and never cut; the button and ×
/// are added after it.
fn line_box(line: EndLine, standing: bool) -> Div {
    div()
        .when(standing, |d| {
            d.debug_selector(move || format!("cx-line-{}", line.name()))
        })
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .mt(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(c(Token::Rule))
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(c(Token::Ink2))
        .child(div().flex_1().min_w_0().child(line.words()))
}

#[cfg(test)]
mod tests {
    use super::EndLine;
    use delu_graph::{AiFact, LinePair, Offer, SimilarFact};

    fn offer(o: Offer) -> EndLine {
        let pair = LinePair::new(AiFact::None, SimilarFact::Off);
        EndLine::Offer(
            o,
            pair.unwrap_or_else(|| unreachable!("a pair with a line")),
        )
    }

    /// Plain words, the size said once and only while the files are missing, and the 30 MB
    /// never called a model.
    #[test]
    fn the_words_of_every_line() {
        let every = [
            offer(Offer::TurnOnSimilar { download: true }),
            offer(Offer::TurnOnSimilar { download: false }),
            offer(Offer::SetUp),
            offer(Offer::TurnOnBoth { download: true }),
            offer(Offer::TurnOnBoth { download: false }),
            offer(Offer::TurnOnAgree),
            EndLine::DownloadNow,
        ];
        let named: Vec<usize> = every
            .iter()
            .map(|l| l.words().matches("30\u{a0}MB").count())
            .collect();
        assert_eq!(named, [1, 0, 0, 1, 0, 0, 1]);
        for line in every {
            let words = line.words();
            assert!(!words.contains('\u{2014}'), "{words}");
            // the 30 MB files are never called a model
            assert!(!words.contains("model"), "{words}");
        }
        // with no AI set up, the line says that one is needed
        let words = offer(Offer::SetUp).words();
        assert!(words.contains("an AI"), "{words}");
    }
}
