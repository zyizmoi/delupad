//! The idea graph's screens (docs/spec/specs/idea-visualisation.md 6, design/mockup-ideas.html): the Connections panel,
//! the Graph with its canvas, Tensions, the Proposed queue and the Table. They read the model's API
//! ([super::GraphModel]) and keep only view state here. Nothing in this tree writes a note: Confirm and undo go
//! through [crate::app::Workspace::graph_confirm] and friends.

pub(crate) mod atoms;
pub(crate) mod canvas;
pub(crate) mod card;
#[cfg(any(test, feature = "dev-seed"))]
pub(crate) mod card_spike;
pub(crate) mod compare;
pub(crate) mod compass;
pub(crate) mod excerpts;
pub(crate) mod graph_view;
pub(crate) mod lists;
pub(crate) mod loose;
pub(crate) mod more;
pub(crate) mod page;
pub(crate) mod paint;
pub(crate) mod panel;
pub(crate) mod scene;
pub(crate) mod scope;

pub(crate) use graph_view::fmt_n;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{AppContext as _, Context, ScrollHandle, Window};

use crate::app::{View, Workspace};
#[cfg(test)]
mod perf_tests;
#[cfg(test)]
mod render_tests;
use scene::{ALL_ON, Camera, Filter, Frame, ONLY_TENSIONS, PathMark, Scene};

/// What the Graph view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Graph,
    Tensions,
    Proposed,
    Table,
}

impl Mode {
    /// A number for the navigation history, which keeps where the Graph was left.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Graph => 0,
            Self::Tensions => 1,
            Self::Proposed => 2,
            Self::Table => 3,
        }
    }

    /// The view of a [`Mode::code`]; the Graph for anything else.
    pub(crate) fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Tensions,
            2 => Self::Proposed,
            3 => Self::Table,
            _ => Self::Graph,
        }
    }
}

/// What the Connections panel's filter chips keep on screen: one list, group
/// headings, and only the matching group under a chip other than All. The
/// while-you-write passages ("Near this paragraph") are Related items, not a
/// chip of their own (gallery redesign, 15 Dec 2026).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PanelFilter {
    #[default]
    All,
    Tensions,
    Related,
    Links,
}

impl PanelFilter {
    /// The chip's label (the mockup's filter chips).
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Tensions => "Tensions",
            Self::Related => "Related",
            Self::Links => "Links",
        }
    }
}

/// The chip a relation type belongs to, proposed or confirmed alike: a proposed
/// pulls-against is a tension, a proposed backs-up/expands-on/same-question is
/// related, and anything link-shaped is a link. Similar passages are related
/// (they are how the note relates; the Live chip is the while-you-write query
/// over the current paragraph, a different item with its own provenance).
pub(crate) fn panel_chip_of(ty: delu_graph::EdgeType) -> PanelFilter {
    use delu_graph::EdgeType as Ty;
    match ty {
        Ty::PullsAgainst => PanelFilter::Tensions,
        Ty::LinksTo | Ty::Embeds | Ty::RelatesTo => PanelFilter::Links,
        Ty::Supports
        | Ty::ExpandsOn
        | Ty::SameQuestion
        | Ty::SimilarTo
        | Ty::Cites
        | Ty::Tagged => PanelFilter::Related,
        _ => PanelFilter::Related,
    }
}

/// How many panel items each chip holds for one note. An item is one row or card
/// the panel lists: a confirmed relation hop, a proposal card, a shared-tag chip,
/// a linked-here line, a near-this-paragraph hit, or an elsewhere similar passage
/// (one per note across the two similar lists). `all` is the sum of the chips
/// (All is exactly their union, with no item in two chips), and the header, the
/// chips, the top bar's Links button and the Graph's side panel all read these
/// figures, so they cannot disagree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PanelCounts {
    pub all: usize,
    pub tensions: usize,
    pub related: usize,
    pub links: usize,
    /// Proposals among the above (the top bar chip's third figure).
    pub proposed: usize,
}

impl PanelCounts {
    /// This chip's figure.
    pub(crate) fn of(self, filter: PanelFilter) -> usize {
        match filter {
            PanelFilter::All => self.all,
            PanelFilter::Tensions => self.tensions,
            PanelFilter::Related => self.related,
            PanelFilter::Links => self.links,
        }
    }
}

/// One Connections row that can be previewed in place (slice A of the Connections
/// redesign): ids only, never titles or text, so a snapshot can ride the navigation
/// history (`Pos::Text.panel`) and be restored on Back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExpandedRow {
    /// A graph edge row (confirmed, tension, similar and proposed rows): the edge and
    /// the other note's library path.
    Edge {
        edge: delu_graph::EdgeId,
        other: String,
    },
    /// A Linked here line: the linking entry's id and the block ordinal in that note.
    Linked { from: String, block: u32 },
    /// A live similar passage (slice D): the other note's library path, the hit
    /// block's ordinal in it, and the passage basis (the content hash of the hit
    /// block's text). Ids and a hash only: the quote lives in `GraphUi.live_hits`.
    Live {
        note: String,
        block: u32,
        basis: u64,
    },
}

/// The row currently previewed in the panel or sheet, and whether its compare card is
/// open over it (the compare card itself lands with slice B; the flag is part of the
/// Esc ladder and of the panel snapshot from the start).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PanelPreview {
    pub(crate) row: ExpandedRow,
    pub(crate) compare: bool,
}

/// Where the Connections panel was left, taken with the note's `Pos::Text` when the
/// note is left and put back on Back: the panel or sheet open, its filter, its scroll
/// offset and the row previewed in it. Session state only — the web mirror does not
/// carry it, so a reload restores the note, scroll and caret with `panel: None`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PanelPos {
    pub(crate) open: bool,
    pub(crate) expanded: Option<PanelPreview>,
    pub(crate) filter: PanelFilter,
    pub(crate) scroll_y: f32,
}

/// One line of a path appears this often, and the whole path takes no longer than the total.
const REVEAL_STEP: std::time::Duration = std::time::Duration::from_millis(60);
const REVEAL_TOTAL: std::time::Duration = std::time::Duration::from_millis(600);

/// A pointer on a note fades the others to a faint ink over `--dur-micro`, and back when it leaves.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HoverFade {
    /// The note now under the pointer.
    pub(crate) on: Option<u32>,
    /// The note the fade is about (the last one hovered, while it fades back).
    shown: Option<u32>,
    /// The fade when it last changed direction, and when.
    from: f32,
    at: Option<web_time::Instant>,
}

impl HoverFade {
    /// How far the others have faded: 0 (full ink) to 1.
    pub(crate) fn level(&self) -> f32 {
        let Some(at) = self.at else {
            return if self.on.is_some() { 1. } else { 0. };
        };
        let e = crate::design::motion::ease_out(
            crate::design::motion::since(at).as_secs_f32()
                / crate::design::motion::MICRO.as_secs_f32(),
        );
        let to = if self.on.is_some() { 1. } else { 0. };
        self.from + (to - self.from) * e
    }

    /// Mid-fade: another frame is due.
    pub(crate) fn moving(&self) -> bool {
        self.at
            .is_some_and(|at| crate::design::motion::since(at) < crate::design::motion::MICRO)
    }

    /// The note the fade is about, while there is a fade to show.
    pub(crate) fn node(&self) -> Option<u32> {
        if self.on.is_some() || self.level() > 0. {
            self.on.or(self.shown)
        } else {
            None
        }
    }

    /// The pointer is on `node` (or on none). Returns whether it changed. At the Reduced level
    /// the fade is at once.
    pub(crate) fn set(&mut self, node: Option<u32>) -> bool {
        if node == self.on {
            return false;
        }
        self.from = self.level();
        self.on = node;
        if node.is_some() {
            self.shown = node;
        }
        self.at = Some(web_time::Instant::now());
        true
    }
}

/// Where a path is being made.
#[derive(Debug, Clone, Default)]
pub(crate) struct PathState {
    pub(crate) from: Option<String>,
    pub(crate) to: Option<String>,
    /// Waiting for the second note.
    pub(crate) picking: bool,
    /// Notes the next route must not pass through.
    pub(crate) avoid: Vec<String>,
    /// Which route of the alternatives is shown.
    pub(crate) route: usize,
    /// The route being drawn, from start to end, one line after another: which route and since when.
    pub(crate) reveal: std::cell::Cell<Option<(u64, web_time::Instant)>>,
}

/// A Confirm result waiting on the toast with Undo.
#[derive(Debug, Clone)]
pub(crate) struct UndoToast {
    pub(crate) text: String,
    pub(crate) edge: Option<delu_graph::EdgeId>,
}

/// What the engine answered for the last draw. Pan, zoom and hover redraw many times a second with the model
/// unchanged, so these are asked once and dropped when the model changes (`gx_changed`).
#[derive(Default)]
pub(crate) struct Memo {
    /// Proposals and tensions in the library, for the top bar.
    counts: Option<(usize, usize)>,
    /// The tensions of the library (`None`) or of one note: the one list the chip, the page, its strip and
    /// the move keys all read.
    tensions: Option<(Option<String>, Rc<Vec<delu_graph::Tension>>)>,
    /// Connections of a note, by relation.
    connections: Option<(
        String,
        Rc<Vec<(delu_graph::EdgeType, Vec<delu_graph::Hop>)>>,
    )>,
    /// A note's direct neighbours, for the compass.
    neighbours: Option<(String, Rc<Vec<delu_graph::Hop>>)>,
    /// A note's proposals.
    proposals: Option<(String, Rc<Vec<super::core::ProposalCard>>)>,
    /// A note's shared tags (tag, sharing notes), for the panel's Related group.
    tags: Option<(String, Rc<Vec<(String, usize)>>)>,
    /// A note's shared citation sources, for the panel's Related group.
    cites: Option<(String, Rc<Vec<super::core::SharedCite>>)>,
    /// The panel's Linked here for one note, keyed by its linkers' modified stamps:
    /// @mentions plus [[wiki]] lines, the linking notes parsed once
    /// (panel.rs `gx_linked_lines`).
    linked: Option<(String, u64, Rc<Vec<crate::editor::links::Backlink>>)>,
    /// The loose notes, newest first, for the scene (by address) and the library listing (by length).
    pub(crate) loose: Option<((u64, usize, u64), Rc<Vec<loose::LooseRow>>)>,
    /// Lazy similar-edge evidence, only for rows the writer has opened. Cleared with the model.
    why: HashMap<delu_graph::EdgeId, Rc<Vec<delu_graph::QuoteView>>>,
    /// The sorted Table rows, keyed by scene, chip mask and sort.
    table: Option<(u64, u16, (usize, bool), Rc<Vec<lists::TableRow>>)>,
    /// The resolved path mark, keyed by scene, endpoints, route and avoid list:
    /// `gx_input` runs on every canvas render (every pan step), and resolving the
    /// path is a graph search. The reveal truncation is applied per call on a
    /// clone, so the cached mark stays whole. Reset with the model (`gx_changed`).
    path_mark: Option<((u64, String, String, usize, Vec<String>), Option<PathMark>)>,
    /// The resolved Show-in-graph edge mark, keyed by scene and edge id (the
    /// resolution is a linear scan of the scene's lines).
    edge_mark: Option<((u64, delu_graph::EdgeId), Option<PathMark>)>,
}

/// One armed live-similarity query (connections slice D): the caret paragraph it is
/// for, by note, block ordinal and content hash, and when the writing pause is due.
/// Session-only state; the paragraph text is the query, never written anywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveQuery {
    pub(crate) note_rel: String,
    pub(crate) block: u32,
    pub(crate) hash: u64,
    pub(crate) text: String,
    pub(crate) due_ms: u64,
    /// This paragraph already had its one query (or its gate dropped it): the hash
    /// gate for the idle counter. A changed hash re-arms through `gx_live_arm`.
    pub(crate) done: bool,
    /// Armed because the caret left this paragraph finished (delay 0), not by the
    /// pause: typing in the next paragraph does not drop it, and the run does not
    /// re-check the caret against it.
    pub(crate) finished: bool,
}

/// One live hit, grounded: the other note's passage quoted word for word (`quote`),
/// plus the block's full text (`hit_text`) the "Not related" basis is made from.
/// Bounded by the query cap (5) and the armed paragraph that produced them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveHit {
    pub(crate) key: delu_graph::NoteKey,
    pub(crate) block: u32,
    pub(crate) bytes: std::ops::Range<usize>,
    pub(crate) score: f32,
    pub(crate) quote: String,
    pub(crate) hit_text: String,
    /// The note and paragraph hash that produced this hit, captured when the hits
    /// were built. "Not related" must log against these, not against whatever text
    /// is armed now (the caret may have moved to another paragraph since).
    pub(crate) query_note: delu_graph::NoteKey,
    pub(crate) query_hash: u64,
    /// True when `quote` is the capped start of `hit_text` (an excerpt).
    pub(crate) cut: bool,
}

/// A note entered by zooming in the Graph (graph-zoom slice 4): the note's
/// path and the camera from before the card zoom began.
#[derive(Debug, Clone)]
pub(crate) struct ZoomLanded {
    pub(crate) key: String,
    pub(crate) pre_cam: Option<Camera>,
}

/// The Graph's view state, one per window.
pub(crate) struct GraphUi {
    /// The engine's answers kept between draws.
    pub(crate) memo: RefCell<Memo>,
    pub(crate) mode: Mode,
    /// The note's Connections sheet/column, only while its note is on screen.
    pub(crate) note_connections: bool,
    /// The panel's filter chip (`All` shows every group).
    pub(crate) panel_filter: PanelFilter,
    /// The Connections row previewed in place, if any (slice A): a tap on a row or a
    /// mini-graph node expands it here instead of navigating. Session-only; the panel
    /// snapshot in the navigation history carries it across an Open and back.
    pub(crate) expanded: Option<PanelPreview>,
    /// Relation chips on (bit per [Filter]).
    pub(crate) mask: u16,
    pub(crate) selected: Option<String>,
    /// The selected idea inside the selected note (slice 6), when one was picked.
    pub(crate) idea_selected: Option<delu_graph::IdeaId>,
    /// The edge Show in graph highlighted (slice B): cleared by a manual pick, by Esc
    /// with the focus, and by a rename (its derived id goes stale).
    pub(crate) focus_edge: Option<delu_graph::EdgeId>,
    /// The focus is the open note, put there by opening the Graph, not something picked: one Esc
    /// leaves, it does not first clear it.
    pub(crate) focus_auto: bool,
    /// Neighbour depth of the Graph page's canvas (the `[` and `]` keys), unrelated
    /// to the Connections panel.
    pub(crate) depth: u8,
    pub(crate) path: Option<PathState>,
    pub(crate) show_all: bool,
    pub(crate) notice_dismissed: bool,
    pub(crate) onboarding_dismissed: bool,
    /// The list of loose notes is open in the side panel, the row that has the keyboard, and its scroll.
    pub(crate) loose_open: bool,
    pub(crate) loose_sel: usize,
    pub(crate) loose_scroll: gpui::UniformListScrollHandle,
    /// Which card of Tensions or Proposed has the keyboard.
    pub(crate) card: usize,
    /// Tensions the writer pinned: they stay at the top of the page and survive a narrow scope.
    pub(crate) pinned: HashSet<delu_graph::EdgeId>,
    /// The focused row of the Table (0-based).
    pub(crate) table_row: usize,
    /// The Table's virtualised list scroll, for the visible range and arrow navigation.
    pub(crate) table_scroll: gpui::UniformListScrollHandle,
    /// The scope of Tensions and Proposed: only the open note.
    pub(crate) only_this: bool,
    /// The scope button and its menu.
    pub(crate) scope: scope::ScopeUi,
    pub(crate) more: more::MoreUi,
    pub(crate) sort: (usize, bool),
    pub(crate) peek: Option<u32>,
    /// The pointer is on the peek card, and the pending close of a card the pointer left the line of: the
    /// card stays open while the pointer travels from the line to it (as menus do).
    pub(crate) peek_hold: bool,
    pub(crate) peek_close: Option<gpui::Task<()>>,
    /// A path is being drawn: the canvas asks for frames until it is whole.
    pub(crate) revealing: std::cell::Cell<bool>,
    pub(crate) toast: Option<UndoToast>,
    /// The pending clear of the current toast. Stored (and replaced by each new
    /// toast) so an earlier toast's timer cannot clear a newer toast early.
    pub(crate) toast_task: Option<gpui::Task<()>>,
    /// The relation just confirmed and when: its line is drawn in over `--dur-medium`.
    pub(crate) drawn: Option<(delu_graph::EdgeId, web_time::Instant)>,
    /// The "Find a note" field in the top bar, made on first draw, and its subscription and focus marks.
    pub(crate) find_field: Option<gpui::Entity<crate::input::TextField>>,
    pub(crate) find_subs: Vec<gpui::Subscription>,
    // canvas plumbing
    pub(crate) scene: Option<Rc<Scene>>,
    pub(crate) cam: Rc<Cell<Option<Camera>>>,
    pub(crate) frame: Rc<RefCell<Option<Rc<Frame>>>>,
    /// The canvas view: pan, zoom and hover notify it, not the Workspace.
    pub(crate) canvas: Option<gpui::Entity<canvas::GraphCanvas>>,
    pub(crate) origin: Rc<Cell<[f32; 2]>>,
    pub(crate) size: Rc<Cell<[f32; 2]>>,
    pub(crate) scroll: ScrollHandle,
    pub(crate) list_scroll: ScrollHandle,
    /// "Open both side by side": the pair on screen, if any.
    pub(crate) compare: Option<compare::Compare>,
    /// The (left, right) pair of each card as the list last drew them, in focus order (Enter opens the focused one).
    pub(crate) pairs: Vec<(compare::Side, compare::Side)>,
    pub(crate) fit_next: bool,
    /// The model changed; the scene is rebuilt as soon as the engine answers (the last one stays on screen meanwhile).
    pub(crate) dirty: bool,
    /// Each note's local edit day, built once per change of the library (not per scene rebuild).
    pub(crate) days: RefCell<Option<(u64, std::rc::Rc<HashMap<delu_graph::NoteKey, u32>>)>>,
    /// The user panned or zoomed: a new layout no longer refits the view.
    pub(crate) touched: Rc<Cell<bool>>,
    /// The camera of the last drawn frame, relative to its layout (see `Cells::shown`).
    pub(crate) shown: Rc<Cell<Option<[f32; 3]>>>,
    /// A note was picked on the canvas: a phone shows its sheet only then.
    pub(crate) picked: bool,
    /// A note landed from the Graph by zooming in (graph-zoom slice 4):
    /// leaving it (Back, Esc, the Back swipe) plays the growth in reverse.
    pub(crate) zoom_landed: Option<ZoomLanded>,
    /// A landing the canvas reported, consumed at the next Workspace render
    /// (which has the window `open` needs).
    pub(crate) pending_land: Option<(u32, Option<Camera>, Option<delu_graph::IdeaId>)>,
    /// Cached source text of the note whose idea is selected (slice 7/S7-3): entry
    /// bodies are plain text, so idea byte ranges need the file source.
    pub(crate) idea_text: Option<(String, String)>,
    /// The phone's filter sheet is open (design/ideas/phone-graph-filters.png).
    pub(crate) filters: bool,
    /// The sheet's Scope section: None (the lists folded in), Some(false) folders, Some(true) tags.
    pub(crate) sheet_scope: Option<bool>,
    /// The page's cached views (top bar, chips, overlay, side panel, strip).
    pub(crate) page: page::PageViews,
    /// The camera Back restored, as kept in the history, and what it came to: while the camera is
    /// still that, a layout that comes out differently draws the same picture.
    pub(crate) restored: Option<([f32; 3], Camera)>,
    /// Live similarity (slice D): the hits for the armed paragraph, the armed query
    /// itself, its one pending wake, how many queries ran, and the consent card.
    /// All session-only; nothing here is written to a note.
    pub(crate) live_hits: Vec<LiveHit>,
    pub(crate) live_for: Option<LiveQuery>,
    pub(crate) live_wake: Option<gpui::Task<()>>,
    pub(crate) live_queries_run: usize,
    pub(crate) live_consent: bool,
    /// (note, paragraph hash) of the last query that actually ran: the same context
    /// text is never queried twice (owner, CPU first). Cleared on switch-off.
    pub(crate) live_queried: Option<(String, u64)>,
}

impl Default for GraphUi {
    fn default() -> Self {
        Self {
            memo: RefCell::default(),
            loose_sel: 0,
            mode: Mode::Graph,
            note_connections: false,
            panel_filter: PanelFilter::All,
            focus_edge: None,
            expanded: None,
            mask: ALL_ON,
            selected: None,
            idea_selected: None,
            focus_auto: false,
            depth: 1,
            path: None,
            show_all: false,
            notice_dismissed: false,
            onboarding_dismissed: false,
            loose_open: false,
            card: 0,
            loose_scroll: gpui::UniformListScrollHandle::new(),
            pinned: HashSet::new(),
            table_row: 0,
            table_scroll: gpui::UniformListScrollHandle::new(),
            only_this: false,
            scope: scope::ScopeUi::default(),
            more: more::MoreUi::default(),
            days: RefCell::default(),
            sort: (1, false),
            peek: None,
            peek_hold: false,
            peek_close: None,
            revealing: std::cell::Cell::new(false),
            toast: None,
            toast_task: None,
            drawn: None,
            find_field: None,
            find_subs: Vec::new(),
            scene: None,
            cam: Rc::default(),
            frame: Rc::default(),
            origin: Rc::default(),
            size: Rc::default(),
            canvas: None,
            scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            compare: None,
            pairs: Vec::new(),
            fit_next: false,
            dirty: false,
            touched: Rc::default(),
            shown: Rc::default(),
            picked: false,
            zoom_landed: None,
            pending_land: None,
            idea_text: None,
            filters: false,
            sheet_scope: None,
            page: page::PageViews::default(),
            restored: None,
            live_hits: Vec::new(),
            live_for: None,
            live_wake: None,
            live_queries_run: 0,
            live_consent: false,
            live_queried: None,
        }
    }
}

impl GraphUi {
    /// Notes moved or renamed (old path, new path): the paths the view holds follow them at once,
    /// the selected note (the side panel's path), a path being made, and a pair on screen.
    pub(crate) fn follow_paths(&mut self, moved: &[(String, String)]) {
        let now = |p: &String| moved.iter().find(|(old, _)| old == p).map(|m| m.1.clone());
        if let Some(n) = self.selected.as_ref().and_then(now) {
            self.selected = Some(n);
        }
        // A derived edge id changes on rename: a stale Show-in-graph highlight is
        // dropped, not remapped (a wrong highlight is worse than none).
        self.focus_edge = None;
        if let Some(ps) = self.path.as_mut() {
            for p in [&mut ps.from, &mut ps.to] {
                if let Some(n) = p.as_ref().and_then(now) {
                    *p = Some(n);
                }
            }
            for p in &mut ps.avoid {
                if let Some(n) = now(p) {
                    *p = n;
                }
            }
        }
        // A previewed edge row follows its note's new path. Its edge id is derived from
        // paths and goes stale on a rename; the preview then resolves its quotes through
        // the row's other path, which this keeps true (panel.rs `gx_preview_data`).
        if let Some(preview) = self.expanded.as_mut()
            && let ExpandedRow::Edge { other, .. } = &mut preview.row
            && let Some(n) = moved
                .iter()
                .find(|(old, _)| old == other)
                .map(|m| m.1.clone())
        {
            *other = n;
        }
        *self.memo.borrow_mut() = Memo::default();
        self.dirty = true;
    }

    pub(crate) fn toggle(&mut self, f: Filter) {
        self.mask ^= f.bit();
    }

    pub(crate) fn only_tensions(&self) -> bool {
        self.mask == ONLY_TENSIONS
    }
}

/// "14 Mar" from Unix ms.
pub(crate) fn day_month(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let _ = era;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{d} {}", MONTHS[(m - 1).clamp(0, 11) as usize])
}

impl Workspace {
    /// Opens the Graph (or one of its views), centred on the open note.
    pub(crate) fn gx_open(&mut self, mode: Mode, cx: &mut Context<Self>) {
        // a step between the Graph's own views leaves its place with where it was
        if self.view == View::Graph {
            self.nav_capture(cx);
        } else if let Some(canvas) = self.gx.canvas.clone() {
            // A fresh visit starts with no excerpts held (slice 1: the cache lives on
            // the canvas and is empty while the Graph is closed).
            canvas.update(cx, |c, _| c.clear_excerpts());
        }
        self.gx.mode = mode;
        self.gx.compare = None;
        if self.gx.selected.is_none() {
            self.gx.selected = self.reader.path.clone();
            self.gx.focus_auto = self.gx.selected.is_some();
        }
        self.gx.cam.set(None);
        // a camera move left over from the last visit must not fly the new one somewhere
        if let Some(canvas) = self.gx.canvas.clone() {
            canvas.update(cx, |c, _| c.cancel_drag());
        }
        self.gx.touched.set(false);
        self.gx.shown.set(None);
        self.gx.restored = None;
        self.gx.picked = false;
        self.gx.fit_next = false;
        self.gx.card = 0;
        // a window that landed here with no note open has not given the graph its library yet
        if self.graph.read(cx).library().is_none() {
            self.graph_open(cx);
        }
        // the reader's contradictions may be newer than the graph's copy; a no-op when nothing changed
        self.graph_push_annotations(cx);
        self.graph.update(cx, |g, cx| {
            g.ensure_fresh(cx);
            g.request_layout(false, cx);
        });
        self.show_view(View::Graph, cx);
    }

    /// Show in graph (slice B): open the Graph page with `focus` centred (the open
    /// note from the panel header, the previewed note from a preview) and `edge`
    /// highlighted when the previewed row has one. `gx_open` only fills the focus
    /// when none is set, so the pre-set note wins; the Graph page keeps its
    /// select-then-Open contract from there.
    pub(crate) fn gx_show_in_graph(
        &mut self,
        focus: Option<String>,
        edge: Option<delu_graph::EdgeId>,
        cx: &mut Context<Self>,
    ) {
        self.gx.selected = focus.or_else(|| self.reader.path.clone());
        self.gx.focus_edge = edge;
        self.gx.focus_auto = false;
        self.gx_open(Mode::Graph, cx);
        // gx_open clears the marker for a plain open; Show in graph asked for the fit
        self.gx.fit_next = true;
    }

    /// Switches the Graph's view (Links, Tensions, Proposed, Table). The view is a
    /// position on the one Graph history entry, not a place of its own: the switch
    /// retargets that entry in place (`NavHistory::visit`), so Back leaves the Graph
    /// in one step from any view; the one left keeps its focus and camera.
    pub(crate) fn gx_set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.gx.mode == mode {
            return;
        }
        if self.view == View::Graph {
            self.nav_capture(cx);
        }
        self.gx.mode = mode;
        if self.view == View::Graph {
            self.nav_here(cx);
        }
        cx.notify();
    }

    /// Esc: clear the path, then the focus, then leave the Graph.
    pub(crate) fn gx_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gx_find_cancel(window, cx) {
            return;
        }
        // Item 40: Esc closes the phone's filter sheet first, whatever the mode
        // (Table included, where Escape otherwise only resets the row).
        if self.gx.filters {
            self.gx.filters = false;
            cx.notify();
            return;
        }
        if self.gx.compare.take().is_some() {
            cx.notify();
            return;
        }
        if self.gx.loose_open {
            self.gx.loose_open = false;
            cx.notify();
            return;
        }
        let mut cleared = self.gx.peek.take().is_some() || self.gx.path.take().is_some();
        if self.gx.focus_auto {
            // the open note that the Graph centred on, not a pick: leaving is one Esc
            self.gx.focus_auto = false;
        } else {
            // the focus and its highlighted edge clear together, on one Esc
            let had_edge = self.gx.focus_edge.take().is_some();
            let had_focus = self.gx.selected.take().is_some();
            // the phone's picked-note sheet closes with the pick it shows
            self.gx.picked = false;
            cleared = cleared || had_edge || had_focus;
        }
        if cleared {
            cx.notify();
        } else {
            self.gx_close(window, cx);
        }
    }

    /// Back to the note that was open.
    pub(crate) fn gx_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gx_onboarding_done(cx);
        self.gx_drop_excerpts(cx);
        // leaves through the history, to the exact place (navigation spec 9.3)
        self.go(crate::nav_history::Dir::Back, window, cx);
    }

    /// Drops the canvas's cached excerpts (slice 1: memory only, gone on close).
    pub(crate) fn gx_drop_excerpts(&mut self, cx: &mut Context<Self>) {
        if let Some(canvas) = self.gx.canvas.clone() {
            canvas.update(cx, |c, _| c.clear_excerpts());
        }
    }

    /// The world bounds of the drawn layout (nothing before the first scene).
    pub(crate) fn gx_bounds(&self) -> [f32; 4] {
        self.gx
            .scene
            .as_ref()
            .map_or([0., 0., 1., 1.], |s| s.bounds)
    }

    /// The scene of the current build, made once per change.
    pub(crate) fn gx_scene(&mut self, cx: &mut Context<Self>) -> Option<Rc<Scene>> {
        if self.gx.scene.is_none() || self.gx.dirty {
            self.graph.update(cx, |g, cx| g.retry_pending_layout(cx));
            let g = self.graph.read(cx);
            // engine busy (a big library updating in the background): keep the last drawn state
            let Some(data) = g.data() else {
                return self.gx.scene.clone();
            };
            // a layout is on its way for the graph that was built: the notes are not where it puts them yet
            if self.gx.scene.is_some() && g.layout_holds_scene() {
                return self.gx.scene.clone();
            }
            let areas = g.areas();
            let days = {
                let generation = self.entries.generation();
                let cached = self
                    .gx
                    .days
                    .borrow()
                    .as_ref()
                    .filter(|(g, _)| *g == generation)
                    .map(|(_, d)| d.clone());
                match cached {
                    Some(d) => d,
                    None => {
                        let d = Rc::new(self.gx_note_days());
                        *self.gx.days.borrow_mut() = Some((generation, d.clone()));
                        d
                    }
                }
            };
            // a layout that moved the notes settles them from where they were (design/motion.md, "Graph")
            let s = Scene::build(data, g.positions(), &areas, |k| g.area_of(k), &days)
                .settle_from(self.gx.scene.as_deref());
            // a camera Back restored follows a layout that came out at another scale or place
            if let Some((rel, cam)) = self.gx.restored
                && self.gx.cam.get() == Some(cam)
            {
                let cam = Camera::from_rel(rel, s.bounds);
                self.gx.cam.set(Some(cam));
                self.gx.restored = Some((rel, cam));
            }
            self.gx.scene = Some(Rc::new(s));
            self.gx.dirty = false;
        }
        self.gx.scene.clone()
    }

    /// The local edit day of each note in the library, keyed as the graph keys notes.
    fn gx_note_days(&self) -> HashMap<delu_graph::NoteKey, u32> {
        let root = crate::store::Store::active_dir();
        let off = crate::time::local_offset();
        self.entries
            .iter()
            .filter(|e| e.meta.folder.is_none())
            .filter_map(|e| {
                let p = self.store.file_path(&e.id)?;
                let rel = p.strip_prefix(&root).ok()?;
                let key =
                    delu_graph::NoteKey::new(rel.to_string_lossy().replace('\\', "/")).ok()?;
                let day = ((e.meta.modified as i64 + off).div_euclid(86_400))
                    .clamp(0, i64::from(u32::MAX)) as u32;
                Some((key, day))
            })
            .collect()
    }

    /// The model changed: the scene is rebuilt on the next draw.
    pub(crate) fn gx_changed(&mut self, cx: &mut Context<Self>) {
        self.gx.dirty = true;
        *self.gx.memo.borrow_mut() = Memo::default();
        // The peek card indexes the scene by position; a rebuilt scene may have
        // reordered or shrunk since the click that set it, so it does not survive
        // a model change (the bounds checks in `gx_peek`/`gx_click` are the second line).
        self.gx.peek = None;
        self.gx.peek_close = None;
        if !self.gx.touched.get() {
            self.gx.cam.set(None);
        }
        // The title bar's Connections chip (counts, tensions, proposals) is drawn over a note too: a build that
        // finishes after the note's first paint (the first build, once the reader's contradictions arrive) must
        // redraw it, or it shows the old counts until something else repaints. One redraw per change of the graph.
        if matches!(self.view, View::Graph | View::Doc) || self.gx.note_connections {
            cx.notify();
        }
        // Readiness is a trigger the edit clock cannot give: when a build lands
        // the similarity index (the model arrived while the sheet was shut, or
        // while the writer sat still), arm the caret paragraph again so its
        // hits appear in place — and light the Links dot — with no more typing.
        if self.graph.read(cx).similar_ready() {
            self.gx_live_arm(cx);
        }
    }

    pub(crate) fn gx_select(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if let Some(p) = &path
            && let Some(ps) = self.gx.path.as_mut()
            && ps.picking
            && ps.from.as_deref() != Some(p)
        {
            ps.to = Some(p.clone());
            ps.picking = false;
        }
        if path.is_some() {
            self.gx_onboarding_done(cx);
        }
        self.gx.picked = path.is_some();
        self.gx.focus_auto = false;
        // a manual pick ends any highlight Show in graph borrowed
        self.gx.focus_edge = None;
        self.gx.selected = path;
        self.gx.peek = None;
        cx.notify();
    }

    /// The marks of the path on the canvas.
    pub(crate) fn gx_path_mark(&self, scene: &Scene, cx: &gpui::App) -> Option<PathMark> {
        let ps = self.gx.path.as_ref()?;
        let (from, to) = (ps.from.as_deref()?, ps.to.as_deref()?);
        let key = (
            scene.id,
            from.to_owned(),
            to.to_owned(),
            ps.route,
            ps.avoid.clone(),
        );
        let full: Option<Option<PathMark>> = {
            let memo = self.gx.memo.borrow();
            match &memo.path_mark {
                Some((k, m)) if *k == key => Some(m.clone()),
                _ => None,
            }
        };
        let mut m = match full {
            Some(m) => m?,
            None => {
                let resolved = self.resolve_path_mark(scene, cx, from, to);
                self.gx.memo.borrow_mut().path_mark = Some((key, resolved.clone()));
                resolved?
            }
        };
        // drawn from the start note to the end note, one line after another, 600 ms at most
        // (design/motion.md, "Graph": path reveal); every line at once at the Reduced level
        if crate::design::motion::playful() && !m.edges.is_empty() {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            (from, to, ps.route, &ps.avoid).hash(&mut h);
            let key = h.finish();
            let at = match ps.reveal.get() {
                Some((k, at)) if k == key => at,
                _ => {
                    let now = web_time::Instant::now();
                    ps.reveal.set(Some((key, now)));
                    now
                }
            };
            let per = (REVEAL_TOTAL / m.edges.len() as u32).min(REVEAL_STEP);
            let shown = (at.elapsed().as_millis() / per.as_millis().max(1)) as usize;
            if shown < m.edges.len() {
                self.gx.revealing.set(true);
                m.edges.truncate(shown);
                m.nodes.truncate(shown + 1);
            }
        }
        Some(m)
    }

    /// The whole path mark before the reveal truncation (memoised by the caller).
    fn resolve_path_mark(
        &self,
        scene: &Scene,
        cx: &gpui::App,
        from: &str,
        to: &str,
    ) -> Option<PathMark> {
        let ps = self.gx.path.as_ref()?;
        let p = self.graph.read(cx).path_avoiding(from, to, &ps.avoid)?;
        let mut m = PathMark::default();
        let push = |n: &delu_graph::Endpoint, m: &mut PathMark| {
            if let Some(ix) = n.note().and_then(|k| scene.by_path.get(k.as_str())) {
                m.nodes.push(*ix);
            }
        };
        if let Some(s) = p.steps.first() {
            push(&s.from, &mut m);
        }
        for s in &p.steps {
            push(&s.to, &mut m);
        }
        for w in m.nodes.windows(2) {
            if let Some(e) = scene.adj[w[0] as usize].iter().find(|e| {
                let e = &scene.edges[**e as usize];
                (e.a == w[0] && e.b == w[1]) || (e.a == w[1] && e.b == w[0])
            }) {
                m.edges.push(*e);
            }
        }
        Some(m)
    }

    /// The mark of one edge on the canvas: its two notes and the scene line between
    /// them, resolved through the scene's merged lines (the relations each line
    /// carries) the way `gx_path_mark` resolves a path's endpoints and lines.
    /// Memoised by scene and edge id (see `Memo::edge_mark`).
    pub(crate) fn gx_edge_mark(
        &self,
        scene: &Scene,
        edge: &delu_graph::EdgeId,
    ) -> Option<PathMark> {
        let key = (scene.id, edge.clone());
        {
            let memo = self.gx.memo.borrow();
            if let Some((k, m)) = &memo.edge_mark
                && *k == key
            {
                return m.clone();
            }
        }
        let resolved = (|| {
            let ix = scene
                .edges
                .iter()
                .position(|e| e.rels.iter().any(|(_, id, _)| id == edge))?
                as u32;
            let line = scene.edges.get(ix as usize)?;
            if !scene.adj[line.a as usize].contains(&ix)
                || !scene.adj[line.b as usize].contains(&ix)
            {
                return None;
            }
            Some(PathMark {
                nodes: vec![line.a, line.b],
                edges: vec![ix],
            })
        })();
        self.gx.memo.borrow_mut().edge_mark = Some((key, resolved.clone()));
        resolved
    }

    /// Test only: pin the top-bar counts the memo serves (the width sweeps'
    /// Proposed/Tensions mixes), as `set_touch_for_test` pins the pointer.
    #[cfg(test)]
    pub(crate) fn gx_force_counts(&self, counts: (usize, usize)) {
        self.gx.memo.borrow_mut().counts = Some(counts);
    }

    /// Proposals and tensions in the library (top bar counts), asked once per model change.
    pub(crate) fn gx_counts(&self, cx: &gpui::App) -> (usize, usize) {
        if let Some(c) = self.gx.memo.borrow().counts {
            return c;
        }
        let c = (
            self.graph.read(cx).proposals(None).len(),
            self.gx_tensions_of(None, cx).len(),
        );
        self.gx.memo.borrow_mut().counts = Some(c);
        c
    }

    /// The tensions of the library (`None`) or of the note at `scope`, asked once per model change. The chip in
    /// the top bar, the Tensions page, its strip and the arrow keys all read this one list, so they cannot
    /// disagree about how many there are.
    pub(crate) fn gx_tensions_of(
        &self,
        scope: Option<&str>,
        cx: &gpui::App,
    ) -> Rc<Vec<delu_graph::Tension>> {
        if let Some((k, v)) = &self.gx.memo.borrow().tensions
            && k.as_deref() == scope
        {
            return v.clone();
        }
        let v = Rc::new(self.graph.read(cx).tensions(scope));
        self.gx.memo.borrow_mut().tensions = Some((scope.map(str::to_owned), v.clone()));
        v
    }

    /// Why an edge exists. Similar evidence is derived once per model change, for rows actually drawn.
    pub(crate) fn gx_why(
        &self,
        id: &delu_graph::EdgeId,
        cx: &gpui::App,
    ) -> Rc<Vec<delu_graph::QuoteView>> {
        if let Some(v) = self.gx.memo.borrow().why.get(id) {
            return v.clone();
        }
        let quotes = Rc::new(self.graph.read(cx).why(id));
        let mut memo = self.gx.memo.borrow_mut();
        // Only visible rows ask; a cap keeps a long scroll session bounded until the model changes.
        if memo.why.len() >= 256 {
            memo.why.clear();
        }
        memo.why.insert(id.clone(), quotes.clone());
        quotes
    }

    /// The sorted Table rows, keyed by the scene, chip mask and sort. Rows hold ids and short
    /// strings only; quotes are fetched separately for the rows the list draws.
    pub(crate) fn gx_table_rows(&self, scene: &Scene, cx: &gpui::App) -> Rc<Vec<lists::TableRow>> {
        let key = (scene.id, self.gx.mask, self.gx.sort);
        if let Some((id, mask, sort, rows)) = &self.gx.memo.borrow().table
            && *id == scene.id
            && *mask == self.gx.mask
            && *sort == self.gx.sort
        {
            return rows.clone();
        }
        let mut rows = Vec::new();
        {
            let g = self.graph.read(cx);
            let Some(engine) = g.engine() else {
                return Rc::new(Vec::new());
            };
            for e in &scene.edges {
                if e.mask & self.gx.mask == 0 {
                    continue;
                }
                for (ty, id, proposed) in &e.rels {
                    if scene::Filter::of(*ty).bit() & self.gx.mask == 0 {
                        continue;
                    }
                    let Some(v) = engine.edge(id) else { continue };
                    let name = |ep: &delu_graph::Endpoint| match ep {
                        delu_graph::Endpoint::Note { title, .. } => title.clone(),
                        _ => String::new(),
                    };
                    let source = match v.origin {
                        delu_graph::Origin::Authored if v.key.is_some() => "your key",
                        delu_graph::Origin::Authored => "you",
                        delu_graph::Origin::Computed => "Delu",
                        _ => "Delu",
                    };
                    rows.push(lists::TableRow {
                        id: id.clone(),
                        from: name(&v.from),
                        to: name(&v.to),
                        to_path: v
                            .to
                            .note()
                            .map_or_else(String::new, |k| k.as_str().to_owned()),
                        ty: *ty,
                        proposed: *proposed,
                        source,
                        strength: matches!(
                            ty,
                            delu_graph::EdgeType::SimilarTo | delu_graph::EdgeType::SameQuestion
                        )
                        .then_some(v.weight),
                    });
                }
            }
        }
        let (col, desc) = self.gx.sort;
        rows.sort_by(|a, b| {
            let o = match col {
                0 => a.from.cmp(&b.from),
                2 => a.to.cmp(&b.to),
                3 => a.source.cmp(b.source),
                4 => a
                    .strength
                    .partial_cmp(&b.strength)
                    .unwrap_or(std::cmp::Ordering::Equal),
                _ => scene::rank(a.ty)
                    .cmp(&scene::rank(b.ty))
                    .reverse()
                    .then(a.from.cmp(&b.from)),
            };
            if desc { o.reverse() } else { o }
        });
        let rows = Rc::new(rows);
        self.gx.memo.borrow_mut().table = Some((key.0, key.1, key.2, rows.clone()));
        rows
    }

    /// A note's connections by relation, asked once per model change.
    pub(crate) fn gx_connections(
        &self,
        me: &str,
        cx: &gpui::App,
    ) -> Rc<Vec<(delu_graph::EdgeType, Vec<delu_graph::Hop>)>> {
        if let Some((k, v)) = &self.gx.memo.borrow().connections
            && k == me
        {
            return v.clone();
        }
        let v = Rc::new(self.graph.read(cx).connections(me));
        self.gx.memo.borrow_mut().connections = Some((me.to_owned(), v.clone()));
        v
    }

    /// A note's direct neighbours, asked once per model change.
    pub(crate) fn gx_neighbours1(&self, me: &str, cx: &gpui::App) -> Rc<Vec<delu_graph::Hop>> {
        if let Some((k, v)) = &self.gx.memo.borrow().neighbours
            && k == me
        {
            return v.clone();
        }
        let v = Rc::new(self.graph.read(cx).neighbours(me, 1));
        self.gx.memo.borrow_mut().neighbours = Some((me.to_owned(), v.clone()));
        v
    }

    /// A note's proposals, asked once per model change.
    pub(crate) fn gx_proposals_of(
        &self,
        me: &str,
        cx: &gpui::App,
    ) -> Rc<Vec<super::core::ProposalCard>> {
        if let Some((k, v)) = &self.gx.memo.borrow().proposals
            && k == me
        {
            return v.clone();
        }
        let v = Rc::new(self.graph.read(cx).proposals(Some(me)));
        self.gx.memo.borrow_mut().proposals = Some((me.to_owned(), v.clone()));
        v
    }

    /// A note's shared tags (tag, how many notes share it), asked once per model change.
    pub(crate) fn gx_shared_tags(&self, me: &str, cx: &gpui::App) -> Rc<Vec<(String, usize)>> {
        if let Some((k, v)) = &self.gx.memo.borrow().tags
            && k == me
        {
            return v.clone();
        }
        let g = self.graph.read(cx);
        let mut seen: Vec<(String, usize)> = Vec::new();
        if let (Some(e), Ok(k)) = (g.engine(), delu_graph::NoteKey::new(me)) {
            for (_, hubs) in e
                .shared(&k, delu_graph::EdgeType::Tagged)
                .unwrap_or_default()
            {
                for hub in hubs {
                    if let delu_graph::Endpoint::Tag { name } = hub {
                        match seen.iter_mut().find(|(n, _)| *n == name) {
                            Some(s) => s.1 += 1,
                            None => seen.push((name, 2)),
                        }
                    }
                }
            }
        }
        let v = Rc::new(seen);
        self.gx.memo.borrow_mut().tags = Some((me.to_owned(), v.clone()));
        v
    }

    /// Sources this note and another both cite, one row per source (review High).
    pub(crate) fn gx_cites(&self, me: &str, cx: &gpui::App) -> Rc<Vec<super::core::SharedCite>> {
        if let Some((k, v)) = &self.gx.memo.borrow().cites
            && k == me
        {
            return v.clone();
        }
        let v = Rc::new(self.graph.read(cx).shared_cites(me));
        self.gx.memo.borrow_mut().cites = Some((me.to_owned(), v.clone()));
        v
    }

    /// The notes that already have an entry in Related's relation groups for `me`:
    /// a proposed or confirmed supports/expands_on/same_question hop, or a related
    /// proposal. One entry per note in the group (owner, 15 Dec 2026): the
    /// suggestion wins and carries its passage, so the similar lists never name
    /// the same note again.
    pub(crate) fn gx_related_entry_notes(
        &self,
        me: &str,
        cx: &gpui::App,
    ) -> Vec<delu_graph::NoteKey> {
        let mut out: Vec<delu_graph::NoteKey> = Vec::new();
        for p in self.gx_proposals_of(me, cx).iter() {
            if panel_chip_of(p.ty) != PanelFilter::Related {
                continue;
            }
            let other = if p.left.as_str() == me {
                &p.right
            } else {
                &p.left
            };
            out.push(other.clone());
        }
        for (ty, hops) in self.gx_connections(me, cx).iter() {
            // A shared citation never suppresses a near passage from the same
            // note (review High): cites are not related entries.
            if *ty == delu_graph::EdgeType::SimilarTo
                || *ty == delu_graph::EdgeType::Cites
                || panel_chip_of(*ty) != PanelFilter::Related
            {
                continue;
            }
            for h in hops {
                if h.edge.status == delu_graph::Status::Proposed {
                    continue;
                }
                if let Some(k) = h.other.note() {
                    out.push(k.clone());
                }
            }
        }
        out
    }

    /// The near-this-paragraph hits for `me`, one per note (the best hit the
    /// query returned for it): the similar list shows no note twice, and a note
    /// with a related suggestion or relation never appears here too — the
    /// suggestion wins and carries the passage (owner, 15 Dec 2026).
    pub(crate) fn gx_near_hits(&self, me: &str, cx: &gpui::App) -> Vec<LiveHit> {
        if !self.gx.live_for.as_ref().is_some_and(|f| f.note_rel == me) {
            return Vec::new();
        }
        let taken = self.gx_related_entry_notes(me, cx);
        let mut out: Vec<LiveHit> = Vec::new();
        for hit in &self.gx.live_hits {
            if taken.iter().any(|k| k == &hit.key) {
                continue;
            }
            if !out.iter().any(|h| h.key == hit.key) {
                out.push(hit.clone());
            }
        }
        out
    }

    /// The similar passages elsewhere in the library: the confirmed Similar
    /// hops of `me`, one per other note (its first, best-ranked hop), leaving
    /// out every note the near-this-paragraph list already shows, so the one
    /// similar list (near first, then elsewhere) never names a note twice.
    pub(crate) fn gx_elsewhere(&self, me: &str, cx: &gpui::App) -> Vec<delu_graph::Hop> {
        // Only the near list's notes are left out (the one similar list never
        // repeats a note). A related suggestion for the same note as an
        // elsewhere passage is two groups, not one entry twice — the owner's
        // case (near passage + backs-up) is handled in `gx_near_hits`.
        let near_keys: Vec<delu_graph::NoteKey> = self
            .gx_near_hits(me, cx)
            .iter()
            .map(|h| h.key.clone())
            .collect();
        let mut out: Vec<delu_graph::Hop> = Vec::new();
        for (ty, hops) in self.gx_connections(me, cx).iter() {
            if *ty != delu_graph::EdgeType::SimilarTo {
                continue;
            }
            for h in hops {
                if h.edge.status == delu_graph::Status::Proposed {
                    continue;
                }
                let Some(key) = h.other.note() else {
                    continue;
                };
                if near_keys.iter().any(|k| k == key) {
                    continue;
                }
                if out.iter().any(|o| o.other.note().is_some_and(|k| k == key)) {
                    continue;
                }
                out.push(h.clone());
            }
        }
        out
    }

    /// How many panel items each chip holds for `me` (see [`PanelCounts`]): the one
    /// function the header, the chips, the top bar's Links button and the Graph's
    /// side panel read, so every count on screen is the same count.
    pub(crate) fn gx_panel_counts(&self, me: &str, cx: &gpui::App) -> PanelCounts {
        // Every count mirrors the rows `gx_groups` renders (owner, 15 Dec 2026:
        // a count must always equal the rows under it): confirmed hops only
        // (proposals count once, as their cards), similar passages as the one
        // near + elsewhere list, tags as their pills, links as the merged
        // per-note entries. Types no group renders (cites, tagged-to-a-tag)
        // count nowhere.
        let mut c = PanelCounts::default();
        let conns = self.gx_connections(me, cx);
        let hop_count = |tys: &[delu_graph::EdgeType]| -> usize {
            conns
                .iter()
                .filter(|(t, _)| tys.contains(t))
                .flat_map(|(_, hs)| hs.iter())
                .filter(|h| h.edge.status != delu_graph::Status::Proposed)
                .count()
        };
        use delu_graph::EdgeType as Ty;
        c.tensions = hop_count(&[Ty::PullsAgainst]);
        c.related = hop_count(&[Ty::SameQuestion, Ty::Supports, Ty::ExpandsOn])
            + self.gx_near_hits(me, cx).len()
            + self.gx_elsewhere(me, cx).len()
            + self.gx_shared_tags(me, cx).len()
            + self.gx_cites(me, cx).len();
        c.links = self.gx_link_entries(me, cx).len();
        let props = self.gx_proposals_of(me, cx);
        c.proposed = props.len();
        let add = |chip: PanelFilter, n: usize, c: &mut PanelCounts| match chip {
            PanelFilter::Tensions => c.tensions += n,
            PanelFilter::Related => c.related += n,
            PanelFilter::Links => c.links += n,
            _ => {}
        };
        for p in props.iter() {
            add(panel_chip_of(p.ty), 1, &mut c);
        }
        c.all = c.tensions + c.related + c.links;
        c
    }

    /// Counts for the top bar's chip: panel items, tensions among them, proposals among them.
    pub(crate) fn gx_chip(&self, cx: &gpui::App) -> Option<(usize, usize, usize)> {
        // the reader keeps the last note's path when the open note is deleted; the chip is the open note's
        self.current.as_ref()?;
        let path = self.reader.path.as_deref()?;
        let c = self.gx_panel_counts(path, cx);
        Some((c.all, c.tensions, c.proposed))
    }

    /// A key in the Graph view (spec 6.13): 1 to 8 toggle the relation chips, T only tensions, P path, A and D on the
    /// focused proposal, up and down move between cards, [ and ] the depth, Enter opens the note, Esc backs out.
    /// True when the key was used.
    pub(crate) fn gx_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // a text input has the caret: its keys are not commands (one rule for every page)
        if crate::design::focus::typing(window) {
            return false;
        }
        // ↩ on a focused button is that button's, not the page's.
        if key == "enter" && crate::design::focus::on_button(window) {
            return false;
        }
        if self.gx.loose_open
            && matches!(self.gx.mode, Mode::Graph | Mode::Table)
            && self.gx_loose_key(key, window, cx)
        {
            return true;
        }
        if self.gx.mode == Mode::Table {
            let rows = self.gx.scene.clone().map(|s| self.gx_table_rows(&s, cx));
            let n = rows.as_ref().map_or(0, |r| r.len());
            match key {
                "down" if n > 0 => {
                    self.gx.table_row = self.gx.table_row.saturating_add(1).min(n - 1);
                    self.gx
                        .table_scroll
                        .scroll_to_item(self.gx.table_row, gpui::ScrollStrategy::Nearest);
                    cx.notify();
                    return true;
                }
                "up" => {
                    self.gx.table_row = self.gx.table_row.saturating_sub(1);
                    self.gx
                        .table_scroll
                        .scroll_to_item(self.gx.table_row, gpui::ScrollStrategy::Nearest);
                    cx.notify();
                    return true;
                }
                "enter" if n > 0 => {
                    let path = rows
                        .as_ref()
                        .and_then(|r| r.get(self.gx.table_row))
                        .map_or_else(String::new, |r| r.to_path.clone());
                    if path.is_empty() {
                        return true;
                    }
                    let beside = window.modifiers().secondary(cx);
                    let id = self
                        .entries
                        .iter()
                        .find(|e| e.meta.rel.eq_ignore_ascii_case(&path))
                        .map(|e| e.id.clone());
                    if beside && let Some(id) = id {
                        self.open_beside(&id, false, window, cx);
                    } else {
                        self.gx_open_note(&path, window, cx);
                    }
                    return true;
                }
                "escape" if self.gx.table_row > 0 => {
                    self.gx.table_row = 0;
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }
        let n = if self.gx.mode == Mode::Tensions {
            self.gx_tensions_of(None, cx).len()
        } else {
            self.graph.read(cx).proposals(None).len()
        };
        match key {
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"
                if matches!(self.gx.mode, Mode::Graph | Mode::Table) =>
            {
                if let Some(f) = key
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| Filter::ALL.get(i - 1))
                {
                    self.gx.toggle(*f);
                }
            }
            "t" if matches!(self.gx.mode, Mode::Graph | Mode::Table) => {
                self.gx.mask = if self.gx.only_tensions() {
                    ALL_ON
                } else {
                    ONLY_TENSIONS
                }
            }
            "/" if matches!(self.gx.mode, Mode::Graph | Mode::Table) => {
                self.gx_find_ensure(window, cx);
                self.gx_focus_find(window, cx);
            }
            "[" => self.gx.depth = self.gx.depth.saturating_sub(1).max(1),
            "]" => self.gx.depth = (self.gx.depth + 1).min(3),
            "p" if self.gx.mode == Mode::Tensions => {
                let scope = self.gx_scope();
                let list = self.gx_tensions_of(scope.as_deref(), cx);
                if let Some(t) = list.get(self.gx.card) {
                    let id = t.edge.id.clone();
                    if !self.gx.pinned.remove(&id) {
                        self.gx.pinned.insert(id);
                    }
                }
            }
            "p" => {
                if let Some(me) = self.gx.selected.clone() {
                    self.gx.path = Some(PathState {
                        from: Some(me),
                        picking: true,
                        ..Default::default()
                    });
                }
            }
            "down" if n > 0 => self.gx.card = (self.gx.card + 1).min(n - 1),
            "up" => self.gx.card = self.gx.card.saturating_sub(1),
            "a" | "d" => {
                let scope = if self.gx.mode == Mode::Proposed {
                    None
                } else {
                    self.gx
                        .selected
                        .clone()
                        .or_else(|| self.reader.path.clone())
                };
                let list = self.graph.read(cx).proposals(scope.as_deref());
                let Some(card) = list
                    .get(if self.gx.mode == Mode::Proposed {
                        self.gx.card
                    } else {
                        0
                    })
                    .cloned()
                else {
                    return true;
                };
                if key == "a" {
                    self.gx_confirm(&card, scope.as_deref(), window, cx);
                } else {
                    self.gx_dismiss(&card.edge, window, cx);
                }
            }
            "enter" if matches!(self.gx.mode, Mode::Tensions | Mode::Proposed) => {
                if !self.gx_compare_focused(cx) {
                    return true;
                }
            }
            "enter" => {
                if let Some(me) = self.gx.selected.clone() {
                    self.gx_open_note(&me, window, cx);
                }
            }
            "u" if self.gx.toast.is_some() => self.gx_undo(window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The Find field, made on first use (it takes events from the window's focus, so it needs one).
    pub(crate) fn gx_find_ensure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<crate::input::TextField> {
        if let Some(f) = &self.gx.find_field {
            return f.clone();
        }
        let f = cx.new(|cx| {
            let mut f = crate::input::TextField::new("Find a note", cx);
            f.size = 12.5;
            f.placeholder_color = crate::design::color::placeholder();
            f
        });
        let h = gpui::Focusable::focus_handle(f.read(cx), cx);
        self.gx.find_subs = vec![
            cx.subscribe_in(
                &f,
                window,
                |w, _, ev: &crate::input::TextFieldEvent, window, cx| {
                    match ev {
                        crate::input::TextFieldEvent::Submit => w.gx_find_go(window, cx),
                        // Esc: the keys go back to the page (the field's own Cancel action takes the key first)
                        crate::input::TextFieldEvent::Cancel => {
                            w.gx_find_cancel(window, cx);
                        }
                        _ => {}
                    }
                },
            ),
            // the pill's ring follows the focus (the top bar is a cached view of the Workspace)
            cx.on_focus_in(&h, window, |_, _, cx| cx.notify()),
            cx.on_focus_out(&h, window, |_, _, _, cx| cx.notify()),
        ];
        self.gx.find_field = Some(f.clone());
        f
    }

    /// Whether the Find field holds the caret (the read-only half of `gx_find_cancel`,
    /// for the Back ladder's layer check).
    pub(crate) fn gx_find_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.gx
            .find_field
            .as_ref()
            .is_some_and(|f| f.read(cx).is_focused(window))
    }

    /// The Find field has the caret: Esc empties it and gives the keys back to the page. False when it hasn't.
    fn gx_find_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(f) = self.gx.find_field.clone() else {
            return false;
        };
        if !f.read(cx).is_focused(window) {
            return false;
        }
        f.update(cx, |f, cx| f.set_text("", cx));
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    /// "/": the caret goes to the Find field.
    pub(crate) fn gx_focus_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.gx.find_field.clone() {
            let h = gpui::Focusable::focus_handle(f.read(cx), cx);
            window.focus(&h, cx);
        }
    }

    /// Enter in the Find field: the first note whose title starts with the text (else holds it) is picked.
    fn gx_find_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(f), Some(scene)) = (self.gx.find_field.clone(), self.gx.scene.clone()) else {
            return;
        };
        let q = f.read(cx).text.trim().to_lowercase();
        let Some(path) = find_note(&scene, &q) else {
            return;
        };
        f.update(cx, |f, cx| f.set_text("", cx));
        window.focus(&self.focus, cx);
        self.gx_select(Some(path), cx);
    }

    /// Cmd+Shift+C.
    /// Shows the Connections of the open note: the panel beside it, or the Graph centred on it when no note is open.
    pub(crate) fn gx_show_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.is_some() {
            self.gx.note_connections = true;
            self.dismiss_soft_keyboard(window, cx);
            self.gx_live_arm(cx);
            cx.notify();
        } else {
            self.gx_open(Mode::Graph, cx);
        }
    }

    /// The note's chip and ⌘⇧C toggle its panel, from any view, whenever a note is open;
    /// with no note open the same command opens the Graph the panel leads to.
    /// Opening takes the soft keyboard down (the sheet needs the room) and
    /// re-arms the live query, so a readiness that landed while the sheet was
    /// shut is compared by the time the hits are read.
    pub(crate) fn gx_toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.is_some() {
            self.gx.note_connections = !self.gx.note_connections;
            if self.gx.note_connections {
                self.dismiss_soft_keyboard(window, cx);
                // Opening the panel asks for the index its live group reads, as opening the
                // Graph does: a build deferred on battery starts now (or the group honestly
                // waits) instead of the panel claiming indexing nobody is doing.
                self.graph.update(cx, |g, cx| g.ensure_fresh(cx));
                self.gx_live_arm(cx);
            }
            cx.notify();
        } else {
            self.gx_open(Mode::Graph, cx);
        }
    }
}

/// The note the Find field's text names: the first title that starts with it, else the first that has it.
fn find_note(scene: &Scene, q: &str) -> Option<String> {
    pick_title(
        scene
            .nodes
            .iter()
            .map(|n| (n.key.as_str(), n.title.as_str())),
        q,
    )
}

/// `q` is lower case; an empty one names nothing.
fn pick_title<'a>(notes: impl Iterator<Item = (&'a str, &'a str)>, q: &str) -> Option<String> {
    if q.is_empty() {
        return None;
    }
    let mut inside = None;
    for (path, title) in notes {
        let t = title.to_lowercase();
        if t.starts_with(q) {
            return Some(path.to_owned());
        }
        if inside.is_none() && t.contains(q) {
            inside = Some(path.to_owned());
        }
    }
    inside
}

#[cfg(test)]
mod follow_tests {
    use super::*;

    /// QA 34: after a folder rename the side panel names the note at its new path at once.
    #[test]
    fn the_panel_follows_a_renamed_folder() {
        let mut g = GraphUi {
            selected: Some("Essays/Boring.md".into()),
            path: Some(PathState {
                from: Some("Essays/Boring.md".into()),
                to: Some("Journal/J.md".into()),
                avoid: vec!["Essays/Other.md".into(), "Inbox/I.md".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        g.follow_paths(&[
            ("Essays/Boring.md".into(), "Essays QA/Boring.md".into()),
            ("Essays/Other.md".into(), "Essays QA/Other.md".into()),
        ]);
        assert_eq!(g.selected.as_deref(), Some("Essays QA/Boring.md"));
        let p = g.path.as_ref().unwrap();
        assert_eq!(p.from.as_deref(), Some("Essays QA/Boring.md"));
        assert_eq!(p.to.as_deref(), Some("Journal/J.md"));
        assert_eq!(p.avoid, ["Essays QA/Other.md", "Inbox/I.md"]);
        assert!(g.dirty);
    }
}

#[cfg(test)]
mod find_tests {
    use super::pick_title;

    #[test]
    fn find_prefers_a_title_that_starts_with_the_text() {
        let n = [
            ("a.md", "On Sleep"),
            ("b.md", "Sleep log"),
            ("c.md", "Ines"),
        ];
        assert_eq!(pick_title(n.into_iter(), "sleep").as_deref(), Some("b.md"));
        assert_eq!(pick_title(n.into_iter(), "ine").as_deref(), Some("c.md"));
        assert_eq!(pick_title(n.into_iter(), "n sl").as_deref(), Some("a.md"));
        assert_eq!(pick_title(n.into_iter(), "zzz"), None);
        assert_eq!(pick_title(n.into_iter(), ""), None);
    }
}

/// Slice D unit tests for the live group's state and dismissal filter. They live
/// here, not in panel.rs: a `#[test]` in panel.rs takes the crate past its recursion
/// limit while expanding (the panel's view chains are the deepest in the crate).
#[cfg(test)]
mod live_panel_tests {
    use crate::delu_graph::ui::panel::{LiveState, live_hit_dismissed, live_state, shown_quote};
    use crate::delu_sync::EmbedPhase;
    use crate::delu_sync::capability::MeaningSearch;
    use delu_graph::{EdgeType, NoteKey};

    #[test]
    fn a_cut_quote_shows_an_ellipsis_and_a_whole_one_does_not() {
        assert_eq!(
            shown_quote("the notes agree, repeat themselves and", true),
            "the notes agree, repeat themselves and\u{2026}"
        );
        assert_eq!(shown_quote("a whole passage.", false), "a whole passage.");
        assert_eq!(
            shown_quote("already marked\u{2026}", true),
            "already marked\u{2026}",
            "never two ellipses"
        );
    }

    /// The group's state is a pure read of capability, preference, phase, index
    /// readiness and hits — off by default, the browser build desktop-only.
    #[test]
    fn live_state_covers_every_group_state() {
        let off = EmbedPhase::Off;
        let state = |cap: MeaningSearch,
                     pref: bool,
                     consent: bool,
                     phase: &EmbedPhase,
                     pct: Option<u8>,
                     verifying: bool,
                     ready: bool,
                     hits: usize| {
            live_state(
                cap, pref, consent, phase, pct, verifying, ready, hits, false,
            )
        };
        let building = |cap: MeaningSearch, phase: &EmbedPhase, ready: bool, hits: usize| {
            live_state(cap, true, false, phase, None, false, ready, hits, true)
        };
        assert_eq!(
            state(
                MeaningSearch::DesktopOnly,
                true,
                false,
                &off,
                None,
                false,
                true,
                3
            ),
            LiveState::DesktopOnly
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                false,
                false,
                &off,
                None,
                false,
                false,
                0
            ),
            LiveState::Off
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                false,
                true,
                &off,
                None,
                false,
                false,
                0
            ),
            LiveState::Consent
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                true,
                false,
                &EmbedPhase::Downloading,
                None,
                false,
                false,
                0
            ),
            LiveState::Downloading(None)
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                true,
                false,
                &EmbedPhase::Downloading,
                Some(42),
                false,
                false,
                0
            ),
            LiveState::Downloading(Some(42))
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                true,
                false,
                &EmbedPhase::Downloading,
                Some(100),
                true,
                false,
                0
            ),
            LiveState::Verifying,
            "the check after the last byte is verifying, not downloading"
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                true,
                false,
                &EmbedPhase::Verifying,
                None,
                false,
                false,
                0
            ),
            LiveState::Verifying
        );
        assert_eq!(
            state(
                MeaningSearch::Ready,
                true,
                false,
                &EmbedPhase::Loading,
                None,
                false,
                true,
                2
            ),
            LiveState::Loading,
            "loading the model is its own state, never indexing"
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                true,
                false,
                &EmbedPhase::Failed("offline".into()),
                None,
                false,
                false,
                0
            ),
            LiveState::Failed("offline".into())
        );
        assert_eq!(
            state(
                MeaningSearch::Ready,
                true,
                false,
                &EmbedPhase::Ready,
                None,
                false,
                false,
                0
            ),
            LiveState::Waiting,
            "no index and no build running: waiting, never a working claim"
        );
        assert_eq!(
            building(MeaningSearch::Ready, &EmbedPhase::Ready, false, 0),
            LiveState::Indexing,
            "a build actually running is indexing"
        );
        assert_eq!(
            state(
                MeaningSearch::NeedsDownload,
                true,
                false,
                &off,
                None,
                false,
                false,
                0
            ),
            LiveState::NeedsDownload,
            "on, but the model was never downloaded and nothing is fetching it (the phone evidence: this read as Indexing for 30 minutes)"
        );
        assert_eq!(
            state(
                MeaningSearch::Ready,
                true,
                false,
                &EmbedPhase::Ready,
                None,
                false,
                true,
                0
            ),
            LiveState::Empty
        );
        assert_eq!(
            state(
                MeaningSearch::Ready,
                true,
                false,
                &EmbedPhase::Ready,
                None,
                false,
                true,
                2
            ),
            LiveState::Hits
        );
    }

    /// The query-time filter matches by derived edge and basis in either order, and
    /// by nothing weaker (a changed passage lapses it).
    #[test]
    fn live_hit_dismissed_matches_basis_in_either_order() {
        let (a, b) = (
            NoteKey::new("Essay.md").unwrap(),
            NoteKey::new("Lots.md").unwrap(),
        );
        let (query, hit) = ("the query words here", "the hit words there");
        let stored = crate::delu_graph::build::basis(
            delu_graph::content_hash(hit),
            delu_graph::content_hash(query),
        );
        let snap = vec![(
            delu_graph::EdgeId::derive(EdgeType::SimilarTo, a.as_str(), b.as_str(), ""),
            stored,
        )];
        assert!(live_hit_dismissed(&a, &b, query, hit, &snap));
        assert!(!live_hit_dismissed(
            &a,
            &b,
            query,
            "the hit words changed",
            &snap
        ));
        let other = NoteKey::new("Other.md").unwrap();
        assert!(!live_hit_dismissed(&a, &other, query, hit, &snap));
    }
}
