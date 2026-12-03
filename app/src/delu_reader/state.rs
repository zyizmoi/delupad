//! The reader's state in a window: the bridge, the margin cards and what is selected.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use web_time::Instant;

use delu_annot::{Annotation, Author, Kind, State};
use gpui::{AppContext, Context, Entity, FocusHandle, Point, Pixels, Subscription, Task};

use super::bridge::Bridge;
use super::kinds;
use crate::app::Workspace;
use crate::input::TextField;

/// Width of the margin column, px.
pub(crate) const MARGIN_W: f32 = 296.;
/// The window is wide enough to show the margin without asking (the design's 1100 px less the sidebar).
pub(crate) const WIDE: f32 = 1000.;
/// How long a dismissed note stays as an undo strip.
pub(crate) const UNDO_SECS: u64 = 8;

/// What the reader is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    /// Waiting.
    Idle,
    /// A run is out.
    Reading,
}

/// One reply in a note's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// True for the author (drawn in the prose face), false for the reader (sans).
    pub(crate) mine: bool,
    pub(crate) body: String,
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
    pub(crate) question: Option<String>,
    /// (note title, quote) of an earlier note, for contradictions.
    pub(crate) sources: Vec<(String, String)>,
    pub(crate) state: State,
    pub(crate) thread: Vec<Line>,
    pub(crate) quote: String,
    /// Editor block holding the quote, if it was found.
    pub(crate) block: Option<u64>,
    pub(crate) model: String,
}

impl Card {
    /// Builds a card from a stored annotation. `title_of` resolves a source note id.
    pub(crate) fn from_annotation(a: &Annotation, title_of: &dyn Fn(&delu_annot::NoteId) -> Option<String>) -> Self {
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
            question: a.question_for_author.clone().filter(|q| !q.trim().is_empty()),
            sources: a.sources.iter().map(|s| (title_of(&s.note_id).unwrap_or_else(|| s.note_id.to_string()), s.quote.clone())).collect(),
            state: a.state,
            thread: a.replies.iter().map(|r| Line { mine: matches!(r.author, Author::User), body: r.body.clone() }).collect(),
            quote: a.anchor.exact.clone(),
            block: None,
            model,
        }
    }
}

/// Everything the second reader keeps for one window.
pub(crate) struct DeluReader {
    pub(crate) bridge: Option<Bridge>,
    /// Top-level library folder the bridge was built for.
    pub(crate) top: Option<String>,
    /// The open note's path in the mirror.
    pub(crate) path: Option<String>,
    pub(crate) cards: Vec<Card>,
    pub(crate) status: Status,
    pub(crate) selected: Option<String>,
    pub(crate) hover: Option<String>,
    /// The note whose reply field is open.
    pub(crate) replying: Option<String>,
    pub(crate) reply_field: Entity<TextField>,
    /// Dismissed notes still shown as an undo strip, with their deadline.
    pub(crate) undo: Vec<(String, Instant)>,
    /// A kind dismissed twice: "fewer like this?" is on offer.
    pub(crate) fewer: Option<Kind>,
    /// The margin shown although the window is narrow.
    pub(crate) margin_open: bool,
    /// Keys A / D / P / R go here.
    pub(crate) focus: FocusHandle,
    pub(crate) margin: Option<Entity<super::margin::MarginView>>,
    /// The text of the block the caret was last in (to notice it leaving).
    pub(crate) caret_text: Option<String>,
    pub(crate) error: Option<String>,
    /// Measured card heights, by id.
    pub(crate) heights: Rc<RefCell<HashMap<String, f32>>>,
    /// Margin column origin last frame.
    pub(crate) origin: Rc<Cell<Point<Pixels>>>,
    pub(crate) tick: Option<Task<()>>,
    pub(crate) subs: Vec<Subscription>,
}

impl DeluReader {
    pub(crate) fn new(cx: &mut Context<Workspace>) -> Self {
        #[cfg(target_family = "wasm")]
        super::debug::register(cx.entity().downgrade(), cx.to_async());
        Self {
            bridge: None,
            top: None,
            path: None,
            cards: Vec::new(),
            status: Status::Idle,
            selected: None,
            hover: None,
            replying: None,
            reply_field: cx.new(|cx| TextField::new("Argue back", cx)),
            undo: Vec::new(),
            fewer: None,
            margin_open: false,
            focus: cx.focus_handle(),
            margin: None,
            caret_text: None,
            error: None,
            heights: Rc::default(),
            origin: Rc::default(),
            tick: None,
            subs: Vec::new(),
        }
    }

    /// Notes that count in the status: open, accepted or pinned (not dismissed).
    pub(crate) fn live(&self) -> impl Iterator<Item = &Card> {
        self.cards.iter().filter(|c| c.state != State::Dismissed)
    }

    /// Accepted notes: the "open points".
    pub(crate) fn open_points(&self) -> usize {
        self.cards.iter().filter(|c| c.state == State::Accepted).count()
    }

    /// The status line: "idle", "reading…", "2 notes", with open points when there are any.
    pub(crate) fn status_text(&self) -> String {
        if self.status == Status::Reading {
            return "reading\u{2026}".into();
        }
        let n = self.live().count();
        let pts = self.open_points();
        match (n, pts) {
            (0, _) => "idle".into(),
            (n, 0) => format!("{n} note{}", if n == 1 { "" } else { "s" }),
            (n, p) => format!("{n} note{} \u{b7} {p} open point{}", if n == 1 { "" } else { "s" }, if p == 1 { "" } else { "s" }),
        }
    }

    /// The annotation highlighted in the text: the selected note, else the hovered one.
    pub(crate) fn active(&self) -> Option<String> {
        self.selected.clone().or_else(|| self.hover.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_annot::{Anchor, Annotation};

    #[test]
    fn card_humanises_the_fallacy_and_resolves_sources() {
        let mut a = Annotation::new("a1", "n1", Kind::Fallacy, Author::Ai { model: "mock".into() }, Anchor::from_range("Everyone hates it.", 0, 8), 0);
        a.fallacy_name = Some("hasty_generalisation".into());
        a.sources.push(delu_annot::SourceQuote { note_id: "n9".into(), block_id: "b".into(), quote: "q".into() });
        let c = Card::from_annotation(&a, &|id| (id.as_str() == "n9").then(|| "Flat hunt".to_owned()));
        assert_eq!(c.fallacy.as_deref(), Some("Hasty generalisation"));
        assert_eq!(c.sources, vec![("Flat hunt".to_owned(), "q".to_owned())]);
        assert_eq!(c.quote, "Everyone");
        assert_eq!(c.label, "Fallacy");
    }
}
