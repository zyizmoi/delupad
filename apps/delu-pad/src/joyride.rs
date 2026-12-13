//! Joyride: the guided first-run tour (docs/plans/joyride.md).
//!
//! One card at a time, anchored to a control that is already on screen. The tour
//! never calls a provider, never opens a panel, and writes nothing but the
//! per-device `joyride_seen` preference. State is per window, like the consent
//! sheet's; the card is drawn by `joyride_layer` in slice 2 onward.

use gpui::*;

use crate::app::{View, Workspace};
use crate::delu_mobile::Layout;
#[cfg(not(test))]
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
            line("One dot per note, grouped by how they connect."),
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

/// A control a stop can anchor to. One cell per control, written by whichever
/// shell painted it last (top bar or dock), read by the card layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Anchor {
    CheckMe,
    Links,
    Search,
    Graph,
}

/// One anchor cell: the control's bounds and the window size they were
/// painted at. A resize invalidates them (a control dropped by the new
/// layout must not keep anchoring the card from stale bounds).
pub(crate) type AnchorCell = std::rc::Rc<std::cell::Cell<Option<(Bounds<Pixels>, Size<Pixels>)>>>;

/// The anchored controls' last painted bounds.
#[derive(Default)]
pub(crate) struct AnchorCells {
    check_me: AnchorCell,
    links: AnchorCell,
    search: AnchorCell,
    graph: AnchorCell,
}

/// A paint marker recording its bounds into an anchor cell (the pattern the
/// phone dock's Check me pill already uses for the keyboard toolbar).
pub(crate) fn anchor_marker(cell: AnchorCell) -> AnyElement {
    canvas(
        move |b, window, _| cell.set(Some((b, window.viewport_size()))),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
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
    /// Stop 3 borrowed this selection (desktop); restored on exit.
    sel_active: bool,
    saved_sel: Option<delu_doc::editor::core::Selection>,
    /// The editor `saved_sel` was borrowed from: restored only into that
    /// same editor, never into a note opened while the tour was up (A13-07).
    saved_editor: Option<EntityId>,
    /// The first body block, measured at start for the editor anchors.
    first_block: Option<delu_doc::model::BlockId>,
    /// The last drawn card (stop, step ix, step len, x, y, width), for the exit fade.
    last_card: Option<(Stop, usize, usize, f32, f32, f32)>,
    /// Painted bounds of the anchored controls, recorded by canvas markers
    /// in their own builders (the dock's Check me pattern): present in
    /// release builds, unlike `debug_bounds`.
    anchors: AnchorCells,
}

impl Tour {
    /// Starts a fresh run over `deck` at the first card.
    pub(crate) fn start(&mut self, deck: Vec<Stop>) {
        self.deck = deck;
        self.ix = 0;
        self.open = true;
        self.sel_active = false;
        self.saved_sel = None;
        self.saved_editor = None;
        self.last_card = None;
    }

    /// The bounds cell a control's builder records into with
    /// [`anchor_marker`].
    pub(crate) fn anchor_cell(&self, anchor: Anchor) -> AnchorCell {
        match anchor {
            Anchor::CheckMe => self.anchors.check_me.clone(),
            Anchor::Links => self.anchors.links.clone(),
            Anchor::Search => self.anchors.search.clone(),
            Anchor::Graph => self.anchors.graph.clone(),
        }
    }

    /// The anchor's bounds when they were painted at the window's current
    /// size (see [`AnchorCell`]).
    pub(crate) fn anchor_bounds(&self, anchor: Anchor, window: &Window) -> Option<Bounds<Pixels>> {
        let (bounds, size) = self.anchor_cell(anchor).get()?;
        (size == window.viewport_size()).then_some(bounds)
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
        let first_block = self.editor.as_ref().and_then(|ed| {
            let e = ed.read(cx);
            let units = e.core.units();
            let text_of = |id| e.core.text_of(id).map(|t| t.text.clone());
            // The first text block with a sentence in it: headings and
            // titles are not where a selection teaches anything.
            units
                .iter()
                .skip(1)
                .find(|u| text_of(u.id).is_some_and(|t| t.contains('.')))
                .or_else(|| {
                    units
                        .iter()
                        .skip(1)
                        .find(|u| text_of(u.id).is_some_and(|t| !t.trim().is_empty()))
                })
                .or_else(|| units.get(1).or_else(|| units.first()))
                .map(|u| u.id)
        });
        // A previous run's borrowed selection goes back first: `start`
        // clears the saved copy, and discarding it would strand the caret.
        self.joyride_restore_selection(cx);
        self.joyride.start(deck(opts));
        self.joyride.first_block = first_block;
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
        self.joyride_restore_selection(cx);
        self.joyride.end();
        self.set_pref(|p| p.joyride_seen = true, cx);
        cx.notify();
    }

    /// Stop 3's temporary selection (desktop): saves the caret and selects
    /// the first sentence of the first body block, so the subject is on
    /// screen. Restored when the stop is left by any path. On a phone this
    /// never runs: a forced selection raises the keyboard over the card.
    fn joyride_sync_selection(&mut self, cx: &mut Context<Self>) {
        use delu_doc::editor::core::{Pos, Selection};
        let compact = crate::delu_mobile::metrics::current() == Layout::Compact;
        let on_selection = self.joyride.current() == Some(Stop::Selection);
        if on_selection && !compact && !self.joyride.sel_active {
            let Some(ed) = self.editor.clone() else {
                return;
            };
            let Some(id) = self.joyride.first_block else {
                return;
            };
            let saved = {
                let s = ed.read(cx).core.sel;
                Selection {
                    anchor: s.anchor,
                    head: s.head,
                }
            };
            let end = {
                let core = &ed.read(cx).core;
                core.text_of(id).map(|t| {
                    let text = &t.text;
                    let mut end = text.find('.').map_or(text.len(), |i| i + 1);
                    if end > 96 {
                        end = 96;
                    }
                    while end > 0 && !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    end
                })
            };
            let Some(end) = end.filter(|candidate| *candidate > 0) else {
                return;
            };
            self.joyride.saved_sel = Some(saved);
            self.joyride.saved_editor = Some(ed.entity_id());
            self.joyride.sel_active = true;
            ed.update(cx, |e, cx| {
                e.core.sel = Selection {
                    anchor: Pos::new(id, 0),
                    head: Pos::new(id, end),
                };
                cx.notify();
            });
        } else if !on_selection && self.joyride.sel_active {
            self.joyride_restore_selection(cx);
        }
    }

    /// Gives the borrowed selection back, exactly as it was found — only
    /// into the editor it was borrowed from. If the user opened another
    /// note meanwhile, the saved selection is dropped, not restored into
    /// the wrong note (A13-07).
    fn joyride_restore_selection(&mut self, cx: &mut Context<Self>) {
        if !self.joyride.sel_active {
            return;
        }
        self.joyride.sel_active = false;
        let saved = self.joyride.saved_sel.take();
        let from = self.joyride.saved_editor.take();
        if let (Some(ed), Some(saved)) = (self.editor.clone(), saved)
            && from == Some(ed.entity_id())
        {
            ed.update(cx, |e, cx| {
                e.core.sel = saved;
                cx.notify();
            });
        }
    }

    /// Next (or Done on the last card, which ends the tour and writes seen).
    pub(crate) fn joyride_next(&mut self, cx: &mut Context<Self>) {
        if self.joyride.is_last() {
            self.joyride_end(cx);
            return;
        }
        if self.joyride.next() {
            self.joyride_sync_selection(cx);
            cx.notify();
        }
    }

    /// Back one stop.
    pub(crate) fn joyride_back(&mut self, cx: &mut Context<Self>) {
        if self.joyride.back() {
            self.joyride_sync_selection(cx);
            cx.notify();
        }
    }

    /// Skip (the ghost button): ends the tour and writes seen.
    pub(crate) fn joyride_skip_click(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.joyride_end(cx);
    }

    /// Next / Done (the primary button).
    pub(crate) fn joyride_next_click(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.joyride_next(cx);
    }

    /// Back (the outline button).
    pub(crate) fn joyride_back_click(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.joyride_back(cx);
    }

    /// The chrome-cut views the card stays inside: the editor pane (below
    /// the top bar, above the dock, bottom cut at the on-screen keyboard)
    /// and the text column when the card fits there. Anchors in the column
    /// use the column view; sidebar and top bar anchors use the pane, so
    /// their cards sit beside them instead of across the page. The touch
    /// layer builds the same views for the selection bar.
    fn joyride_views(
        &self,
        cx: &App,
        card_w: f32,
    ) -> Option<(
        crate::delu_mobile::selection::BarView,
        crate::delu_mobile::selection::BarView,
        f32,
        f32,
    )> {
        use crate::delu_mobile::selection::{BarView, EDGE};
        let e = self.editor.as_ref()?.read(cx);
        let vp = e.page.viewport_bounds();
        let (col_left, col_right) = e.text_column();
        let env = crate::delu_mobile::env(cx);
        let top = f32::from(vp.top());
        let bottom = f32::from(vp.bottom()).min(env.size.1 - env.keyboard);
        let pane = BarView {
            left: f32::from(vp.left()),
            right: f32::from(vp.right()),
            top,
            bottom,
        };
        let column = if col_right - col_left >= card_w + 2. * EDGE {
            BarView {
                left: col_left,
                right: col_right,
                top,
                bottom,
            }
        } else {
            pane
        };
        Some((pane, column, col_left, col_right))
    }

    /// The anchor rectangle for a stop, from last frame's painted bounds:
    /// canvas-recorded cells for chrome controls, the editor's paint cache
    /// for the selected block, and the top of the text column for the
    /// editor stop. Nothing here needs a debug build.
    fn joyride_anchor(&self, stop: Stop, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
        let compact = crate::delu_mobile::metrics::current() == Layout::Compact;
        let first_block = |cx: &App| {
            let e = self.editor.as_ref()?.read(cx);
            let vp = e.page.viewport_bounds();
            let (col_left, col_right) = e.text_column();
            Some(Bounds::new(
                point(px(col_left), vp.top()),
                size(px((col_right - col_left).min(260.)), px(40.)),
            ))
        };
        match stop {
            Stop::First | Stop::Last => None,
            Stop::Editor => first_block(cx),
            Stop::CheckMe => self.joyride.anchor_bounds(Anchor::CheckMe, window),
            Stop::Selection => {
                if compact {
                    return first_block(cx);
                }
                let from_block = self.joyride.first_block.and_then(|id| {
                    self.editor
                        .as_ref()
                        .and_then(|ed| ed.read(cx).painted_block_bounds(id))
                });
                from_block.or_else(|| first_block(cx))
            }
            Stop::Links => self.joyride.anchor_bounds(Anchor::Links, window),
            Stop::Search => self.joyride.anchor_bounds(Anchor::Search, window),
            Stop::Graph => self.joyride.anchor_bounds(Anchor::Graph, window),
        }
    }

    /// The card for one stop: a `design::Popover` surface (raised, rule-2
    /// edge, pop shadow) holding the title, its one fact line when it earns
    /// one, and the step controls from `crate::design` buttons.
    fn joyride_card(
        &self,
        stop: Stop,
        ix: usize,
        len: usize,
        compact: bool,
        btn_h: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::delu_theme::{self as delu, Token};
        let (title, line) = copy_for(stop, compact);
        let has_line = line.is_some();
        let text = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .debug_selector(|| "joyride-title".into())
                    .text_size(px(16.))
                    .line_height(px(21.))
                    .font_weight(FontWeight(650.))
                    .text_color(delu::color(Token::Ink))
                    .child(title),
            )
            .children(line.map(|l| {
                div()
                    .text_size(px(13.5))
                    .line_height(px(19.))
                    .text_color(delu::color(Token::Ink2))
                    .child(l)
            }));
        let mut row = div().flex().items_center().gap(px(8.));
        row = row.child(
            div()
                .flex_none()
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(11.))
                .text_color(delu::color(Token::Ink3))
                .mr_auto()
                .child(format!("{ix} of {len}")),
        );
        row = row.child(tour_button(
            cx,
            "joyride-skip",
            "Skip tour",
            1,
            btn_h,
            false,
            Workspace::joyride_skip_click,
        ));
        if ix > 1 {
            row = row.child(tour_button(
                cx,
                "joyride-back",
                "Back",
                2,
                btn_h,
                false,
                Workspace::joyride_back_click,
            ));
        }
        row = row.child(tour_button(
            cx,
            "joyride-next",
            if ix >= len { "Done" } else { "Next" },
            0,
            btn_h,
            true,
            Workspace::joyride_next_click,
        ));
        crate::design::Popover::new("joyride-card")
            .debug_selector("joyride-card")
            .child(
                div()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(if has_line { 16. } else { 8. }))
                    .child(text)
                    .child(row),
            )
            .into_any_element()
    }

    /// Whether the card is on screen: tour open on a note, with no higher
    /// layer over it (consent, guide, palette, menus, drawer). Shared by the
    /// layer (draw or hide) and the root key handler (keys or editor).
    pub(crate) fn joyride_shown(&self, cx: &App, id: EntityId) -> bool {
        self.joyride.open
            && self.view == View::Doc
            && self.editor.is_some()
            && !crate::delu_consent::is_open(cx, id)
            && self.guide.is_none()
            && !self.search_open
            && !self.doc_menu
            && self.confirm.is_none()
            && self.nav_menu.is_none()
            && !self.outline_sheet
            && !self.mobile.drawer
    }

    /// The card's keys at the window root (the consent sheet's pattern):
    /// tour keys win over the editor even if focus raced to the caret, so
    /// Enter/arrows/Esc always drive the card while it is shown. Enter on a
    /// focused button stays that button's (GPUI clicks it); the card-local
    /// handler in the layer covers the same keys when focus is inside.
    pub(crate) fn joyride_key(
        &mut self,
        key: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.joyride_shown(cx, cx.entity_id()) {
            return false;
        }
        match key {
            "escape" => {
                self.joyride_end(cx);
                true
            }
            "right" => {
                self.joyride_next(cx);
                true
            }
            "left" => {
                self.joyride_back(cx);
                true
            }
            "enter" => {
                // Enter is Next while the card is shown (the consent sheet's
                // pattern: its Enter confirms). Skip and Back keep their
                // keyboard path through Esc and the arrows; Space still
                // activates a focused button through GPUI.
                self.joyride_next(cx);
                true
            }
            // Tab keeps walking the card's controls (the focus trap).
            "tab" => false,
            // Every other plain key is swallowed while the card is shown:
            // focus may have raced to the caret, and no keystroke may reach
            // the note behind the tour.
            _ => true,
        }
    }

    /// The tour's deferred layer (priority 11: under the consent sheet at
    /// 12, over the guide at 6). Drawn only while a note is on screen and no
    /// higher layer covers it; hidden, never dismissed, under consent.
    pub(crate) fn joyride_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use crate::delu_mobile::selection::place_card;
        self.joyride_maybe_start(cx);
        let layout = crate::delu_mobile::metrics::current();
        let compact = layout == Layout::Compact;
        let shown = self.joyride_shown(cx, cx.entity_id());
        let pres =
            crate::design::motion::presence("joyride", cx.entity_id().as_u64(), shown, window);
        let leaving = pres.leaving();
        let mut scope = self
            .joyride
            .scope
            .take()
            .unwrap_or_else(|| crate::design::focus::Scope::new(cx));
        scope.sync(shown, window, cx);
        let handle = scope.handle.clone();
        self.joyride.scope = Some(scope);
        if !pres.shown() {
            return Vec::new();
        }
        let btn_h = if compact {
            48.
        } else if layout == Layout::Overlay {
            44.
        } else {
            28.
        };
        // Resolve (stop, x, y, width, step) fresh, or replay the last drawn
        // card through its exit fade.
        let (stop, ix, len, x, y, w) = if leaving.is_some() {
            let Some((stop, ix, len, x, y, w)) = self.joyride.last_card else {
                return Vec::new();
            };
            (stop, ix, len, x, y, w)
        } else {
            let desired_w = if compact { 360. } else { 320. };
            let Some((pane, column, col_left, col_right)) = self.joyride_views(cx, desired_w)
            else {
                return Vec::new();
            };
            let pane_w = (pane.right - pane.left).max(0.);
            let w = desired_w.min((pane_w - 16.).max(240.));
            let mut placed = None;
            for _ in 0..16 {
                let Some(stop) = self.joyride.current() else {
                    break;
                };
                let (title, line) = copy_for(stop, compact);
                let h = card_height(&title, line.as_deref(), w, btn_h);
                let anchor = self.joyride_anchor(stop, window, cx);
                let view = match anchor {
                    Some(b)
                        if f32::from(b.center().x) >= col_left
                            && f32::from(b.center().x) <= col_right =>
                    {
                        column
                    }
                    _ => pane,
                };
                let spot = match (stop, anchor) {
                    (Stop::First | Stop::Last, _) => Some((
                        pane.left + ((pane_w - w) / 2.).max(8.),
                        pane.top
                            + (((pane.bottom - pane.top) - h) / 2.)
                                .clamp(8., (pane.bottom - pane.top - h - 8.).max(8.)),
                    )),
                    (_, Some(b)) => {
                        let p = place_card(
                            f32::from(b.top()),
                            f32::from(b.bottom()),
                            f32::from(b.center().y),
                            f32::from(b.center().x),
                            w,
                            h,
                            12.,
                            view,
                        );
                        // An anchor centred below the chrome-cut view while
                        // the on-screen keyboard is up (a dock button under
                        // the keyboard) is missing for tour purposes: skip,
                        // never point at chrome the user cannot see. With the
                        // keyboard down the dock sits below the editor
                        // viewport by design, and top bar anchors sit above
                        // it: both are legitimate, and the card is clamped
                        // back inside the view either way.
                        let keyboard_up = crate::delu_mobile::env(cx).input.soft_keyboard();
                        let outside = keyboard_up && f32::from(b.center().y) > view.bottom;
                        let hits_anchor = p.x < f32::from(b.right())
                            && p.x + w > f32::from(b.left())
                            && p.y < f32::from(b.bottom())
                            && p.y + h > f32::from(b.top());
                        if outside || hits_anchor {
                            None
                        } else {
                            let lo = view.top + 8.;
                            let hi = (view.bottom - 8. - h).max(lo);
                            Some((p.x, p.y.clamp(lo, hi)))
                        }
                    }
                    (_, None) => None,
                };
                match spot {
                    Some((x, y)) => {
                        let (ix, len) = self.joyride.step().unwrap_or((0, 0));
                        placed = Some((stop, ix, len, x, y, w));
                        break;
                    }
                    None => {
                        // Missing anchor (or pinned over its own control):
                        // skip this stop silently and recount.
                        if !self.joyride.next() {
                            break;
                        }
                    }
                }
            }
            let Some(placed) = placed else {
                return Vec::new();
            };
            self.joyride_sync_selection(cx);
            self.joyride.last_card = Some(placed);
            placed
        };
        let card = self.joyride_card(stop, ix, len, compact, btn_h, cx);
        let card = crate::design::motion::arrive("joyride-card-arrive", card)
            .from(0., 4.)
            .over(crate::design::motion::LONG)
            .leave_if(leaving);
        let keys = crate::design::focus::trap(
            div()
                .id("joyride-keys")
                .key_context("Joyride")
                .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                    let k = &ev.keystroke;
                    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                        return;
                    }
                    match k.key.as_str() {
                        "escape" => {
                            w.joyride_end(cx);
                            cx.stop_propagation();
                        }
                        "right" => {
                            w.joyride_next(cx);
                            cx.stop_propagation();
                        }
                        "left" => {
                            w.joyride_back(cx);
                            cx.stop_propagation();
                        }
                        // On a button, Enter is that button's (GPUI clicks it);
                        // anywhere else in the card it is Next. (The root
                        // handler covers the same keys capture-first.)
                        "enter" if !crate::design::focus::on_button(window) => {
                            w.joyride_next(cx);
                            cx.stop_propagation();
                        }
                        "tab" => {}
                        _ => cx.stop_propagation(),
                    }
                }))
                .child(card),
            &handle,
        );
        let body = div().absolute().left(px(x)).top(px(y)).w(px(w)).child(keys);
        let body = if leaving.is_some() {
            crate::design::motion::inert(body).into_any_element()
        } else {
            body.into_any_element()
        };
        vec![deferred(body).with_priority(11).into_any_element()]
    }

    /// The auto-start gate (section 3.1): an unseen device, a note on screen,
    /// and no higher layer over it. Checked inside the render pass the app
    /// already does; no timer exists. In tests it never fires on its own
    /// (the tour would draw over every test window and take its keys and
    /// Back steps); joyride's own tests start the tour explicitly.
    pub(crate) fn joyride_maybe_start(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        let _ = cx;
        #[cfg(not(test))]
        {
            // Getting started supersedes the tour's auto-start; the tour comes out next.
            if true {
                return;
            }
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
}

/// Estimated wrapped lines for `text` at an average character width.
fn est_lines(text: &str, inner_w: f32, char_w: f32) -> f32 {
    ((text.chars().count() as f32 * char_w) / inner_w.max(1.))
        .ceil()
        .max(1.)
}

/// The card's height before it is drawn (the Popover's 16 px padding and
/// 16 px gap, the title and line at their faces, the button row), plus a
/// slack line: placement happens from the estimate, so err generous.
fn card_height(title: &str, line: Option<&str>, w: f32, btn_h: f32) -> f32 {
    let inner = (w - 32.).max(120.);
    let mut h = 32. + est_lines(title, inner, 7.8) * 21.;
    if let Some(line) = line {
        h += 4. + est_lines(line, inner, 6.1) * 19.5;
    }
    h + 16. + btn_h + 6.
}

/// One card control: a `crate::design` button (tab stop, focus ring,
/// autofocus) inside a touch-height hit row (48 on a phone, 44 on touch
/// tablets, the button's own 28 with a pointer). `variant`: 0 primary,
/// 1 ghost, 2 outline.
fn tour_button(
    cx: &mut Context<Workspace>,
    id: &'static str,
    label: &'static str,
    variant: u8,
    h: f32,
    autofocus: bool,
    act: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) -> AnyElement {
    use crate::design::{Button, ButtonSize};
    let btn = match variant {
        0 => Button::primary(id),
        1 => Button::ghost(id),
        _ => Button::outline(id),
    };
    let btn = btn.label(label).sized(if h >= 44. {
        ButtonSize::Lg
    } else {
        ButtonSize::Default
    });
    let btn = if autofocus { btn.autofocus() } else { btn };
    let btn = btn.on_click(cx.listener(move |w, _, window, cx| {
        cx.stop_propagation();
        act(w, window, cx);
    }));
    div()
        .id(SharedString::from(format!("{id}-hit")))
        .debug_selector(move || id.to_owned())
        .h(px(h))
        .flex()
        .items_center()
        .flex_none()
        .on_click(cx.listener(move |w, _, window, cx| act(w, window, cx)))
        .child(btn)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // No glob import here: super::* would pull gpui::test into scope,
    // where it shadows the builtin #[test] and expands forever.
    use super::{DeckOpts, Stop, copy_for, deck};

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

    #[test]
    fn dark_and_light_cards_use_the_theme_tokens() {
        // The card surface is the design system's Popover, whose ground is
        // Token::Raised in both looks (delu_theme pins the dark value); the
        // pop shadow and edge are the component's, per DESIGN section 5.
        assert_eq!(
            crate::design::color::popover(),
            crate::delu_theme::color(crate::delu_theme::Token::Raised)
        );
    }
}
