//! Joyride: the guided first-run tour (docs/plans/joyride.md).
//!
//! One card at a time, anchored to a control that is already on screen. The tour
//! never calls a provider, never opens a panel, and writes nothing but the
//! per-device `joyride_seen` preference. State is per window, like the consent
//! sheet's; the card is drawn by `joyride_layer` in slice 2 onward.

use gpui::*;

use crate::app::{View, Workspace};
use crate::delu_mobile::Layout;
use crate::settings::prefs;

/// One stop in the deck. `First` and `Last` are the unanchored centred cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    First,
    Editor,
    CheckMe,
    Selection,
    Links,
    Search,
    Graph,
    Last,
}

/// The inputs the pure deck builder reads. Conditions are inputs, never live
/// reads: the caller measures the shell once, at start (docs/plans/joyride.md
/// section 3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeckOpts {
    /// A note is open in this window.
    pub note_open: bool,
    /// Notes in the library (folders excluded), for the Graph stop's floor.
    pub notes: usize,
    /// The phone layout: no Graph stop, phone copy, dock anchors.
    pub compact: bool,
    /// The wide layout with side panes: the only one that can show Graph.
    pub docked: bool,
    /// The sidebar is on screen (not hidden, not focus mode, not a drawer).
    pub sidebar_visible: bool,
    /// The Links button exists: on a phone only when its chip has content.
    pub links_present: bool,
}

/// The deck snapshot for one run of the tour. A stop whose anchor is missing
/// at draw time is skipped then (section 3.3); this snapshot is what the
/// step count counts.
pub(crate) fn deck(opts: DeckOpts) -> Vec<Stop> {
    let mut stops = vec![Stop::First];
    if opts.note_open {
        stops.extend([Stop::Editor, Stop::CheckMe, Stop::Selection]);
    }
    if opts.links_present {
        stops.push(Stop::Links);
    }
    if opts.compact || opts.sidebar_visible {
        stops.push(Stop::Search);
    }
    if opts.docked && opts.sidebar_visible && opts.notes >= 12 {
        stops.push(Stop::Graph);
    }
    stops.push(Stop::Last);
    stops
}

/// The palette key through the one hint path, so Linux reads Ctrl+K and a
/// rebound key shows the user's own.
fn palette_hint() -> &'static str {
    crate::shortcuts::hint("workspace::FocusSearch", "⌘ + K")
}

/// One card's copy: a title, and a line only where the line carries a fact
/// the screen cannot show (docs/plans/joyride.md section 4).
pub(crate) fn copy_for(stop: Stop, compact: bool) -> (String, Option<String>) {
    let line = |s: &str| Some(s.to_owned());
    match stop {
        Stop::First => ("A quick tour".into(), None),
        Stop::Editor => (
            "This page is yours to write".into(),
            Some(
                if compact {
                    "Type `#` for a heading, or tap + for the block menu."
                } else {
                    "Type `#` for a heading, or `/` for the block menu."
                }
                .to_owned(),
            ),
        ),
        Stop::CheckMe => (
            "Delu asks in the margin".into(),
            line("It never writes your words."),
        ),
        Stop::Selection => (
            if compact {
                "Long-press a word to highlight it or add a note"
            } else {
                "Select text to highlight it or add a note"
            }
            .into(),
            None,
        ),
        Stop::Links => (
            "Links shows what ties to this note".into(),
            line("Linked here, Tensions and Similar while you write."),
        ),
        Stop::Search => {
            if compact {
                ("Search notes and commands".into(), None)
            } else {
                (
                    "Search or jump to".into(),
                    Some(format!("{} runs commands too.", palette_hint())),
                )
            }
        }
        Stop::Graph => (
            "Graph is the whole library".into(),
            line("One dot per note, grouped by folder."),
        ),
        Stop::Last => (
            "That's the tour".into(),
            Some(if compact {
                "Take it again from Settings.".to_owned()
            } else {
                format!("Take it again from {} or Settings.", palette_hint())
            }),
        ),
    }
}

/// One window's tour state. Empty (closed, no deck) draws nothing and costs
/// nothing at rest.
#[derive(Default)]
pub(crate) struct Tour {
    /// The card is up (or held under a higher layer).
    pub open: bool,
    deck: Vec<Stop>,
    ix: usize,
    /// The card's keyboard scope (kept across stops, synced by the layer).
    pub scope: Option<crate::design::focus::Scope>,
}

impl Tour {
    /// Starts a fresh run over `deck` at the first card.
    pub(crate) fn start(&mut self, deck: Vec<Stop>) {
        self.deck = deck;
        self.ix = 0;
        self.open = true;
    }

    /// The current stop, when the tour is open.
    pub(crate) fn current(&self) -> Option<Stop> {
        if self.open {
            self.deck.get(self.ix).copied()
        } else {
            None
        }
    }

    /// `(ix + 1, len)` for the meta line, counted on the snapshot.
    pub(crate) fn step(&self) -> Option<(usize, usize)> {
        self.current().map(|_| (self.ix + 1, self.deck.len()))
    }

    /// True on the last card, where Next reads Done.
    pub(crate) fn is_last(&self) -> bool {
        self.open && self.ix + 1 >= self.deck.len()
    }

    /// Advances one stop. False when already on the last card.
    pub(crate) fn next(&mut self) -> bool {
        if self.open && self.ix + 1 < self.deck.len() {
            self.ix += 1;
            true
        } else {
            false
        }
    }

    /// Steps back one stop. False on the first card.
    pub(crate) fn back(&mut self) -> bool {
        if self.open && self.ix > 0 {
            self.ix -= 1;
            true
        } else {
            false
        }
    }

    /// Ends the run without touching preferences (the Workspace wrapper
    /// writes `seen` for the finish and skip paths).
    pub(crate) fn end(&mut self) {
        self.open = false;
        self.deck.clear();
        self.ix = 0;
    }
}

impl Workspace {
    /// The deck inputs, measured once from this window.
    fn joyride_opts(&self, cx: &App) -> DeckOpts {
        let layout = crate::delu_mobile::metrics::current();
        let compact = layout == Layout::Compact;
        let note_open = self.view == View::Doc && self.current.is_some();
        let links_present = if compact {
            self.gx_chip(cx).is_some_and(|(a, b, c)| a + b + c > 0) || self.gx_live_dot()
        } else {
            note_open
        };
        DeckOpts {
            note_open,
            notes: self
                .entries
                .iter()
                .filter(|e| e.meta.folder.is_none())
                .count(),
            compact,
            docked: layout == Layout::Docked,
            sidebar_visible: self.sidebar_open && layout == Layout::Docked && !self.focus_mode.on(),
            links_present,
        }
    }

    /// Starts (or restarts) the tour here. The caller has already decided a
    /// note view is available now or one step away.
    pub(crate) fn joyride_start(&mut self, cx: &mut Context<Self>) {
        let opts = self.joyride_opts(cx);
        self.joyride.start(deck(opts));
        cx.notify();
    }

    /// Replay: forget the tour was seen, then start it. From Settings the
    /// note is one Back away; from the palette the note is usually already
    /// open. With no note to return to, the cleared `seen` lets the
    /// auto-start pick the tour up on the next note open (section 3.5).
    pub(crate) fn joyride_replay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_pref(|p| p.joyride_seen = false, cx);
        if self.view == View::Settings {
            self.go(crate::nav_history::Dir::Back, window, cx);
        }
        if self.view == View::Doc && self.current.is_some() {
            self.joyride_start(cx);
        }
    }

    /// Ends the tour, writing the device's seen flag: the only two writers
    /// are Done on the last card and any dismiss (Skip, Esc, system Back).
    pub(crate) fn joyride_end(&mut self, cx: &mut Context<Self>) {
        self.joyride.end();
        self.set_pref(|p| p.joyride_seen = true, cx);
        cx.notify();
    }

    /// The auto-start gate (section 3.1): an unseen device, a note on screen,
    /// and no higher layer over it. Checked inside the render pass the app
    /// already does; no timer exists.
    pub(crate) fn joyride_maybe_start(&mut self, cx: &mut Context<Self>) {
        if self.joyride.open || prefs().joyride_seen {
            return;
        }
        if self.view != View::Doc || self.current.is_none() || self.editor.is_none() {
            return;
        }
        if crate::delu_consent::is_open(cx, cx.entity_id())
            || self.guide.is_some()
            || self.search_open
            || self.doc_menu
            || self.confirm.is_some()
            || self.nav_menu.is_some()
            || self.outline_sheet
            || self.mobile.drawer
        {
            return;
        }
        self.joyride_start(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joyride_seen_defaults_false_and_round_trips() {
        let old: crate::settings::Preferences = serde_json::from_str("{}").unwrap();
        assert!(!old.joyride_seen, "a fresh device has not seen the tour");
        let mut p = old.clone();
        p.joyride_seen = true;
        let back: crate::settings::Preferences =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(
            back.joyride_seen,
            "and the seen flag round-trips through preferences.json"
        );
    }

    #[test]
    fn joyride_deck_has_six_stops_at_twelve_notes_and_five_below() {
        let base = DeckOpts {
            note_open: true,
            notes: 12,
            compact: false,
            docked: true,
            sidebar_visible: true,
            links_present: true,
        };
        let twelve = deck(base);
        assert_eq!(twelve.len(), 8, "first and last cards plus six stops");
        assert!(twelve.contains(&Stop::Graph));
        let eleven = deck(DeckOpts { notes: 11, ..base });
        assert_eq!(eleven.len(), 7, "Graph drops out below twelve notes");
        assert!(!eleven.contains(&Stop::Graph));
    }

    #[test]
    fn joyride_deck_skips_a_stop_whose_anchor_is_missing_and_recounts() {
        // No Links button (a phone chip with nothing in it) and no sidebar:
        // both stops leave the snapshot, and the count is the snapshot.
        let d = deck(DeckOpts {
            note_open: true,
            notes: 30,
            compact: true,
            docked: false,
            sidebar_visible: false,
            links_present: false,
        });
        assert!(!d.contains(&Stop::Links));
        assert!(!d.contains(&Stop::Graph), "no Graph stop on a phone");
        assert!(
            d.contains(&Stop::Search),
            "the dock search button is always there"
        );
        assert_eq!(d.first(), Some(&Stop::First));
        assert_eq!(d.last(), Some(&Stop::Last));
    }

    #[test]
    fn joyride_copy_lines_carry_only_facts() {
        // The approved deck (spec section 4): title-only where the meta and
        // controls already speak, one sentence where a fact is needed.
        assert_eq!(copy_for(Stop::First, false).0, "A quick tour");
        assert_eq!(copy_for(Stop::First, false).1, None);
        assert_eq!(copy_for(Stop::First, true).1, None);
        assert_eq!(
            copy_for(Stop::CheckMe, false).1.as_deref(),
            Some("It never writes your words.")
        );
        assert_eq!(copy_for(Stop::Selection, false).1, None);
        assert_eq!(
            copy_for(Stop::Selection, true).0,
            "Long-press a word to highlight it or add a note"
        );
        assert_eq!(
            copy_for(Stop::Links, false).1.as_deref(),
            Some("Linked here, Tensions and Similar while you write.")
        );
        assert_eq!(copy_for(Stop::Search, true).0, "Search notes and commands");
        assert_eq!(copy_for(Stop::Search, true).1, None);
        assert_eq!(
            copy_for(Stop::Last, true).1.as_deref(),
            Some("Take it again from Settings.")
        );
        for stop in [
            Stop::First,
            Stop::Editor,
            Stop::CheckMe,
            Stop::Selection,
            Stop::Links,
            Stop::Search,
            Stop::Graph,
            Stop::Last,
        ] {
            for compact in [false, true] {
                let (title, line) = copy_for(stop, compact);
                assert!(
                    !title.ends_with('.') && !title.contains('—') && !title.contains('!'),
                    "{stop:?} compact={compact}: title {title:?}"
                );
                if let Some(line) = line {
                    assert!(
                        line.ends_with('.') && !line.contains('—') && !line.contains('!'),
                        "{stop:?} compact={compact}: line {line:?}"
                    );
                }
            }
        }
    }
}
