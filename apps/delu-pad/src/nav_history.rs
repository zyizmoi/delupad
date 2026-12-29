//! Navigation history: the places a window has shown, in order, like a
//! browser's. One history per window, [`MAX`] entries each way, ids and
//! positions only (never titles, never on disk).
//!
//! The mechanics follow Zed's `NavHistory` (vendor: only gpui is vendored; read
//! zed-industries/zed at e2f00a41, crates/workspace/src/pane.rs 472-516 and 4894-4989 for
//! `NavHistory`, `NavigationMode`, `NavigationEntry`, `push`, `pop`; workspace.rs
//! 3363-3509 for `navigate_history_impl`, `go_back`: a step to something gone is
//! skipped; crates/editor/src/items.rs 653-700 for restoring the position without recording it):
//!
//! - Leaving a place stores its position on the outgoing entry ([`NavHistory::set_pos`).
//! - A step runs in a mode (`going`): the outgoing entry goes to the opposite stack and
//!   the position of the entry reached comes back from [`NavHistory::visit`], which
//!   restores it without recording a move.
//! - Unlike Zed there is no de-duplication of earlier visits, as in a browser.
//! - Checked against the upstream files at that commit: Zed's `pop` removes an entry before it is
//!   tried, so one it skips is dropped; here a skipped entry stays (a restored note comes back).
//!   Zed's "changed nothing" test is by position (`Editor::navigate` is false when the caret is
//!   already there); here by place, since jumps inside a note are not moves yet.
//!
//! This part is pure (no GPUI), so it also builds for the web and is unit-tested.

use crate::app::Workspace;
use crate::store::EntryKey;
use gpui::*;
use std::collections::VecDeque;

actions!(nav_history, [GoBack, GoForward]);

/// Entries kept in each direction.
pub(crate) const MAX: usize = 100;
/// Rows in the history list.
pub(crate) const MENU_ROWS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Back,
    Forward,
}

/// What the main pane shows. Folder and id only: titles are looked up live, so a rename shows the
/// new name. An empty folder (an address that names none) is the one the window means by the id.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Place {
    Note(EntryKey),
    Folder(EntryKey),
    /// A note's lines to its connected notes (`delu_graph/ui/lines/`).
    Lines(EntryKey),
    /// A new note that has no file yet (`fresh_note.rs`). Its first letter makes it a `Note`
    /// (`new_note_is`); left empty, it is nowhere to go back to.
    New,
    /// The default page ("Notes").
    Default,
    Graph,
    /// The Graph's other views: each is a place of its own, so Back steps through them in order.
    Tensions,
    Table,
    Trash,
    /// All of Settings is one place; the page is the window's, so Forward reopens the page left.
    Settings,
    /// A quick list page (Today, Inbox or Pinned), opened in the main pane.
    Quick(crate::delu_shell::Quick),
}

impl Place {
    /// Whether this is one of the Graph's views.
    pub fn is_graph(&self) -> bool {
        matches!(self, Self::Graph | Self::Tensions | Self::Table)
    }
}

/// Where you were in a place.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Pos {
    /// A note: the top row and how far into it, the caret as (text unit, offset) and, when the
    /// selection is not just the caret, its anchor. Unit indexes, not block ids: ids are new on
    /// every load.
    Text {
        scroll: Option<(u32, f32)>,
        caret: Option<(u32, u32)>,
        anchor: Option<(u32, u32)>,
        /// The Connections panel as it was left on this note (slice A): open or not,
        /// its filter, its scroll and its expanded preview row, so Back from a note a
        /// preview opened restores the panel where it was. Session-only: the web
        /// mirror does not carry it, and a reload decodes `None` here.
        /// Boxed: a history entry stays small (the `entry_stays_small` test bounds it).
        panel: Option<Box<crate::delu_graph::ui::PanelPos>>,
    },
    /// The Graph (navigation spec 9.3): the note in focus, the camera (centre x, y and zoom; none
    /// while the view is fitted), which view (`Mode` code), the relation chips and the edge
    /// Show in graph highlighted, if any (slice B). A focus note that is gone opens the
    /// Graph unfocused.
    Graph {
        focus: Option<String>,
        cam: Option<[f32; 3]>,
        mode: u8,
        mask: u16,
        edge: Option<delu_graph::EdgeId>,
    },
    /// The lines page: the scroll handle's y offset in px and the kinds switched off, a bit
    /// each.
    Lines { scroll: f32, off: u16 },
}

/// One place plus its position.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Matches the web history state (spec 8).
    pub seq: u64,
    pub place: Place,
    pub pos: Option<Pos>,
}

/// A 后退 / 前进 under way: the entries to pass (the one reached included) and where it lands.
#[derive(Clone, Debug)]
struct Going {
    dir: Dir,
    steps: usize,
    to: Place,
}

#[derive(Default)]
pub struct NavHistory {
    /// Nearest last.
    back: VecDeque<Entry>,
    forward: VecDeque<Entry>,
    at: Option<Entry>,
    going: Option<Going>,
    next_seq: u64,
    /// The last `visit` was a move (a new entry), not a step or a repeat.
    moved: bool,
    /// Read back from the web mirror after a reload: the first visit of the place on screen
    /// restores its position once.
    reloaded: bool,
    /// The last `visit` landed by a step (Back/Forward/popstate), not a move: a step onto
    /// the library must not reopen the latest note over it (nav audit finding 2).
    landed_by_step: bool,
    /// The last `visit` retargeted the Graph entry to another of its views: the same
    /// entry, a new mode (finding 4). The web replaces the address instead of pushing.
    #[cfg_attr(
        not(target_family = "wasm"),
        allow(dead_code, reason = "read on the web only")
    )]
    switched: bool,
    /// A Settings page was pushed on the browser's history: the same place, an entry of its own,
    /// so the browser's Back lands on the page before it (or the phone's list) without leaving
    /// Settings (QA 48 A12, QA 49 D1). Cleared on the list and when Settings is left.
    #[cfg(target_family = "wasm")]
    settings_page_entry: bool,
    /// The app asked for the step (`history.go`), and in which direction: the popstate that
    /// follows is not the browser's own Back, so it skips the Settings page entries and keeps
    /// the one step of the close and the arrows.
    #[cfg(target_family = "wasm")]
    app_step: Option<Dir>,
}

impl NavHistory {
    fn stack(&self, dir: Dir) -> &VecDeque<Entry> {
        match dir {
            Dir::Back => &self.back,
            Dir::Forward => &self.forward,
        }
    }

    fn push_bounded(stack: &mut VecDeque<Entry>, e: Entry) {
        stack.push_back(e);
        if stack.len() > MAX {
            stack.pop_front();
        }
    }

    /// The place on screen now.
    pub fn here(&self) -> Option<&Place> {
        self.at.as_ref().map(|e| &e.place)
    }

    /// Whether the Settings page on screen was pushed from the list (or the page before it), so
    /// the phone's list button goes back to that entry instead of only drawing the list.
    #[cfg(target_family = "wasm")]
    pub fn settings_page_entry(&self) -> bool {
        self.settings_page_entry
    }

    /// A Settings page entry was pushed, or the list was reached: the phone's list button
    /// follows the browser's history only while one is behind.
    #[cfg(target_family = "wasm")]
    pub fn set_settings_page_entry(&mut self, on: bool) {
        self.settings_page_entry = on;
    }

    /// Whether the step the browser is reporting was the app's own (`cancel_step` before its
    /// `history.go`), and which way; marks it read.
    #[cfg(target_family = "wasm")]
    pub fn take_app_step(&mut self) -> Option<Dir> {
        self.app_step.take()
    }

    /// The app's step goes on through a Settings page entry: the next popstate is still the
    /// app's own, the same way.
    #[cfg(target_family = "wasm")]
    pub fn keep_app_step(&mut self, dir: Dir) {
        self.app_step = Some(dir);
    }

    /// The sequence number of the entry on screen.
    #[cfg(any(target_family = "wasm", test))]
    pub fn seq(&self) -> Option<u64> {
        self.at.as_ref().map(|e| e.seq)
    }

    /// The position of the place on screen, stored as it is left.
    pub fn set_pos(&mut self, pos: Option<Pos>) {
        if let Some(at) = &mut self.at {
            at.pos = pos;
        }
    }

    /// The Graph entry on screen's stored camera (relative), if it is a
    /// Graph entry with one: where a landing that never crossed the card
    /// zoom by steps returns to (graph-zoom slice 4).
    pub fn graph_cam(&self) -> Option<[f32; 3]> {
        match &self.at.as_ref()?.pos {
            Some(Pos::Graph { cam, .. }) => *cam,
            _ => None,
        }
    }

    /// Slice 4 landing retargets the Graph entry behind the current one (or
    /// the current entry itself, while still on it): the pre-zoom camera and
    /// the landed note as focus, keeping its mode, mask and edge. The visit
    /// that opened the note captured the zoomed camera into the Graph entry;
    /// this puts the entry right after.
    pub fn set_graph_back_pos(&mut self, cam: [f32; 3], focus: &str) {
        fn fix(e: &mut Entry, cam: [f32; 3], focus: &str) -> bool {
            if !e.place.is_graph() {
                return false;
            }
            let (mode, mask, edge) = match &e.pos {
                Some(Pos::Graph {
                    mode, mask, edge, ..
                }) => (*mode, *mask, edge.clone()),
                _ => (0, crate::delu_graph::ui::scene::ALL_ON, None),
            };
            e.pos = Some(Pos::Graph {
                focus: Some(focus.to_owned()),
                cam: Some(cam),
                mode,
                mask,
                edge,
            });
            true
        }
        if self.at.as_mut().is_some_and(|e| fix(e, cam, focus)) {
            return;
        }
        for e in self.back.iter_mut().rev() {
            if fix(e, cam, focus) {
                return;
            }
        }
    }

    /// Slice 4 landing retargets the note's history entry to its top: the
    /// scroll and caret the restore will apply whenever the editor's load
    /// lands (which can be after land_reset_editor already ran, the same
    /// race as focus). Panel state is kept.
    pub fn set_note_back_pos(&mut self, key: &EntryKey) {
        fn fix(e: &mut Entry, key: &EntryKey) -> bool {
            if !matches!(&e.place, Place::Note(k) if k == key) {
                return false;
            }
            let panel = match &e.pos {
                Some(Pos::Text { panel, .. }) => panel.clone(),
                _ => None,
            };
            e.pos = Some(Pos::Text {
                scroll: Some((0, 0.)),
                caret: Some((0, 0)),
                anchor: None,
                panel,
            });
            true
        }
        if self.at.as_mut().is_some_and(|e| fix(e, key)) {
            return;
        }
        for e in self.back.iter_mut().rev() {
            if fix(e, key) {
                return;
            }
        }
        for e in self.forward.iter_mut().rev() {
            if fix(e, key) {
                return;
            }
        }
    }

    /// `place` is on screen now. After a step to it: that step, and the position to
    /// restore. Else a move, which drops what was ahead; the same place again adds nothing.
    pub fn visit(&mut self, place: Place) -> Option<Pos> {
        self.moved = false;
        self.switched = false;
        if let Some(g) = self.going.take().filter(|g| g.to == place) {
            let (from, to) = match g.dir {
                Dir::Back => (&mut self.back, &mut self.forward),
                Dir::Forward => (&mut self.forward, &mut self.back),
            };
            if let Some(out) = self.at.take() {
                Self::push_bounded(to, out);
            }
            for _ in 1..g.steps {
                if let Some(e) = from.pop_back() {
                    Self::push_bounded(to, e);
                }
            }
            let reached = from.pop_back();
            let pos = reached.as_ref().and_then(|e| e.pos.clone());
            self.at = reached.or(Some(Entry {
                seq: self.take_seq(),
                place,
                pos: None,
            }));
            self.landed_by_step = true;
            return pos;
        }
        if self.at.as_ref().is_some_and(|e| e.place == place) {
            return if std::mem::take(&mut self.reloaded) {
                self.at.as_ref().and_then(|e| e.pos.clone())
            } else {
                None
            };
        }
        // Links and Table are two layouts of one page: a switch retargets its entry, so Back
        // leaves the Graph in one step from either (the mode rides Pos). Tensions is a page of
        // its own: Back from it returns to where the person was.
        let layout = |p: &Place| matches!(p, Place::Graph | Place::Table);
        if layout(&place) && self.at.as_ref().is_some_and(|e| layout(&e.place)) {
            self.switched = true;
            self.landed_by_step = false;
            if let Some(at) = &mut self.at {
                if let Some(Pos::Graph { mode, .. }) = &mut at.pos {
                    *mode = graph_place_mode(&place);
                }
                at.place = place;
            }
            return if std::mem::take(&mut self.reloaded) {
                self.at.as_ref().and_then(|e| e.pos.clone())
            } else {
                None
            };
        }
        self.landed_by_step = false;
        self.moved = true;
        if let Some(out) = self.at.take() {
            Self::push_bounded(&mut self.back, out);
        }
        self.forward.clear();
        self.at = Some(Entry {
            seq: self.take_seq(),
            place,
            pos: None,
        });
        None
    }

    /// The new note has its file: its entry is `place` from now on, the same step in the history.
    /// True when it is the entry on screen.
    pub fn new_note_is(&mut self, place: Place) -> bool {
        if let Some(at) = self.at.as_mut().filter(|e| e.place == Place::New) {
            at.place = place;
            self.switched = true;
            return true;
        }
        // Looked away from (Settings over it) while its words waited to be saved.
        if let Some(e) = self.back.iter_mut().rev().find(|e| e.place == Place::New) {
            e.place = place;
        }
        false
    }

    /// Notes and folders went to another main folder: the places that name them follow, so that
    /// Back and Forward still reach them. `now` gives the new key of one that went.
    pub(crate) fn follow(&mut self, now: &dyn Fn(&EntryKey) -> Option<EntryKey>) {
        let follow = |place: &mut Place| {
            if let Place::Note(key) | Place::Folder(key) | Place::Lines(key) = place
                && let Some(new) = now(key)
            {
                *key = new;
            }
        };
        let entries = self.back.iter_mut().chain(&mut self.forward);
        entries
            .chain(&mut self.at)
            .for_each(|e| follow(&mut e.place));
        if let Some(going) = &mut self.going {
            follow(&mut going.to);
        }
    }

    fn take_seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// Back to `place` with nothing behind it (Android's system back from a note whose history is
    /// empty, spec 6.3 case 5): the place on screen goes to Forward and Back is left as it is, so
    /// the next Back has nothing to do and the system sends the app away. A move would put the
    /// note on Back and the next Back would come straight back to it, so repeated Back would
    /// bounce between the note and the library and never leave. Never called for a place already
    /// on screen (a repeat adds nothing, as in [`Self::visit`]).
    #[cfg(any(target_os = "android", test))]
    pub fn step_back_without_entry(&mut self, place: Place) {
        if self.at.as_ref().is_some_and(|e| e.place == place) {
            return;
        }
        self.going = None;
        if let Some(out) = self.at.take() {
            Self::push_bounded(&mut self.forward, out);
        }
        self.at = Some(Entry {
            seq: self.take_seq(),
            place,
            pos: None,
        });
        self.landed_by_step = true;
        self.switched = false;
    }

    /// The entries a step in `dir` can reach, nearest first, as (steps, entry). The same place
    /// twice in a row (a gone place between them) is one entry, and the step goes past the repeats;
    /// an entry that would land where you already are is then skipped, but kept. The order matters:
    /// merging first keeps an earlier visit to a place you are on from swallowing the nearer
    /// entry of another place (Back from a folder page to the note, with an older visit to the
    /// folder behind it, must reach the note).
    pub fn reachable<'a>(
        &'a self,
        dir: Dir,
        exists: impl Fn(&Place) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, &'a Entry)> + 'a {
        let here = self.here().cloned();
        let mut all = self
            .stack(dir)
            .iter()
            .rev()
            .enumerate()
            .filter(move |(_, e)| exists(&e.place))
            .map(|(i, e)| (i + 1, e))
            .peekable();
        // the same place twice in a row (a place left and come back to, with others gone between) is one
        // entry, and a step to it goes past the repeats
        let merged = std::iter::from_fn(move || {
            let mut cur = all.next()?;
            while let Some(next) = all.next_if(|n| n.1.place == cur.1.place) {
                cur = next;
            }
            Some(cur)
        });
        // only then: a step that would land on the place already on screen is not a step
        merged.filter(move |(_, e)| Some(&e.place) != here.as_ref())
    }

    /// The place the `n`th reachable entry (0 is the nearest) holds, and the step is
    /// under way: it counts once `visit` sees it open.
    pub fn target(&mut self, dir: Dir, n: usize, exists: impl Fn(&Place) -> bool) -> Option<Place> {
        let (steps, place) = self
            .reachable(dir, exists)
            .nth(n)
            .map(|(s, e)| (s, e.place.clone()))?;
        self.going = Some(Going {
            dir,
            steps,
            to: place.clone(),
        });
        Some(place)
    }

    /// Whether the last `visit` made a new entry (the web pushes one then).
    #[cfg(target_family = "wasm")]
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Whether the last `visit` landed by a step rather than a move.
    pub fn landed_by_step(&self) -> bool {
        self.landed_by_step
    }

    /// Whether the last `visit` retargeted the Graph entry to another view (the web
    /// replaces the address then); marks it read.
    #[cfg(target_family = "wasm")]
    pub fn take_switched(&mut self) -> bool {
        std::mem::take(&mut self.switched)
    }

    /// The steps from here to the `n`th reachable entry (what the browser's `history.go` takes).
    #[cfg(target_family = "wasm")]
    pub fn steps(&self, dir: Dir, n: usize, exists: impl Fn(&Place) -> bool) -> Option<usize> {
        self.reachable(dir, exists).nth(n).map(|(s, _)| s)
    }

    /// A step to the entry with sequence number `seq` (the browser's `popstate`), wherever it is
    /// and whatever it holds. `None` when it is older than the mirror.
    #[cfg(any(target_family = "wasm", test))]
    pub fn target_seq(&mut self, seq: u64) -> Option<Place> {
        let find = |s: &VecDeque<Entry>| s.iter().rev().position(|e| e.seq == seq);
        let (dir, i) = if let Some(i) = find(&self.back) {
            (Dir::Back, i)
        } else {
            (Dir::Forward, find(&self.forward)?)
        };
        let place = self.stack(dir).iter().rev().nth(i)?.place.clone();
        self.going = Some(Going {
            dir,
            steps: i + 1,
            to: place.clone(),
        });
        Some(place)
    }

    /// Forgets a step that was asked for but is left to the browser.
    #[cfg(target_family = "wasm")]
    pub fn cancel_step(&mut self, dir: Dir) {
        self.going = None;
        self.app_step = Some(dir);
    }

    /// The nearest place in `dir`, if any.
    pub fn peek<'a>(&'a self, dir: Dir, exists: impl Fn(&Place) -> bool + 'a) -> Option<&'a Place> {
        self.reachable(dir, exists).next().map(|(_, e)| &e.place)
    }

    /// The sequence number of the nearest reachable entry (the web mirror's).
    #[cfg(test)]
    pub fn can_go(&self, dir: Dir) -> bool {
        self.peek(dir, |_| true).is_some()
    }
}

/// The mirror's format version (the web keeps the history in `sessionStorage`, spec 8.4).
#[cfg(any(target_family = "wasm", test))]
const MIRROR_VERSION: u64 = 1;

/// Where a step lands: the target place, or for Back with nothing before it the default page —
/// Back is never greyed, and the button says "Back to Notes" (QA 54 B). `None` for a Forward
/// with nothing ahead.
fn step_place(target: Option<Place>, dir: Dir, n: usize) -> Option<Place> {
    match target {
        Some(p) => Some(p),
        None if dir == Dir::Back && n == 0 => Some(Place::Default),
        None => None,
    }
}

/// The `Mode` code a Graph-family place names (`Mode::code`): the position a retargeted
/// Graph entry keeps.
fn graph_place_mode(place: &Place) -> u8 {
    match place {
        Place::Tensions => 1,
        Place::Table => 3,
        _ => 0,
    }
}

#[cfg(any(target_family = "wasm", test))]
mod mirror {
    use super::{Entry, EntryKey, MAX, NavHistory, Place, Pos};
    use serde_json::{Value, json};
    use std::collections::VecDeque;

    fn place_json(p: &Place) -> Value {
        match p {
            Place::Note(k) => json!(["n", k.id(), k.folder()]),
            Place::Folder(k) => json!(["f", k.id(), k.folder()]),
            Place::Lines(k) => json!(["l", k.id(), k.folder()]),
            // An empty page does not outlive a reload: the library is there instead.
            Place::New | Place::Default => json!(["d"]),
            Place::Graph => json!(["g"]),
            Place::Tensions => json!(["gt"]),
            Place::Table => json!(["gb"]),
            Place::Trash => json!(["t"]),
            Place::Settings => json!(["s"]),
            Place::Quick(kind) => json!([kind.code()]),
        }
    }

    fn place_from(v: &Value) -> Option<Place> {
        let a = v.as_array()?;
        let key = || {
            let folder = a.get(2).and_then(Value::as_str).unwrap_or_default();
            Some(EntryKey::new(folder, a.get(1)?.as_str()?))
        };
        Some(match a.first()?.as_str()? {
            "n" => Place::Note(key()?),
            "f" => Place::Folder(key()?),
            "l" => Place::Lines(key()?),
            "d" => Place::Default,
            "g" => Place::Graph,
            // "gp" was the queue of proposals: an old entry opens Tensions.
            "gt" | "gp" => Place::Tensions,
            "gb" => Place::Table,
            "t" => Place::Trash,
            "s" => Place::Settings,
            "td" => Place::Quick(crate::delu_shell::Quick::Today),
            "ti" => Place::Quick(crate::delu_shell::Quick::Inbox),
            "tp" => Place::Quick(crate::delu_shell::Quick::Pinned),
            _ => return None,
        })
    }

    fn pos_json(p: Option<&Pos>) -> Value {
        match p {
            None => Value::Null,
            // The panel snapshot is session state: it is not mirrored, and a reload
            // decodes `panel: None` below (note, scroll and caret still restore).
            Some(Pos::Text {
                scroll,
                caret,
                anchor,
                panel: _,
            }) => json!([
                "t",
                scroll.map(|(i, y)| json!([i, y])),
                caret.map(|(a, b)| json!([a, b])),
                anchor.map(|(a, b)| json!([a, b]))
            ]),
            Some(Pos::Graph {
                focus,
                cam,
                mode,
                mask,
                edge,
            }) => json!([
                "g",
                focus,
                cam,
                mode,
                mask,
                edge.as_ref().map(|e| e.as_str())
            ]),
            Some(Pos::Lines { scroll, off }) => json!(["l", scroll, off]),
        }
    }

    fn pos_from(v: &Value) -> Option<Pos> {
        let a = v.as_array()?;
        let n = |v: &Value, i: usize| v.as_array()?.get(i)?.as_f64();
        match a.first()?.as_str()? {
            "t" => Some(Pos::Text {
                scroll: a
                    .get(1)
                    .and_then(|s| Some((n(s, 0)? as u32, n(s, 1)? as f32))),
                caret: a
                    .get(2)
                    .and_then(|c| Some((n(c, 0)? as u32, n(c, 1)? as u32))),
                // older mirrors (and a plain caret) have no anchor
                anchor: a
                    .get(3)
                    .and_then(|c| Some((n(c, 0)? as u32, n(c, 1)? as u32))),
                panel: None,
            }),
            "g" => Some(Pos::Graph {
                focus: a.get(1).and_then(|f| f.as_str()).map(str::to_string),
                cam: a
                    .get(2)
                    .and_then(|c| Some([n(c, 0)? as f32, n(c, 1)? as f32, n(c, 2)? as f32])),
                mode: a.get(3)?.as_u64()? as u8,
                mask: a.get(4)?.as_u64()? as u16,
                // older mirrors have no sixth element: no highlighted edge
                edge: a
                    .get(5)
                    .and_then(|e| e.as_str())
                    .map(delu_graph::EdgeId::from_log),
            }),
            "l" => Some(Pos::Lines {
                scroll: a.get(1)?.as_f64()? as f32,
                off: a.get(2)?.as_u64()? as u16,
            }),
            _ => None,
        }
    }

    fn entry_json(e: &Entry) -> Value {
        json!([e.seq, place_json(&e.place), pos_json(e.pos.as_ref())])
    }

    fn entry_from(v: &Value) -> Option<Entry> {
        let a = v.as_array()?;
        Some(Entry {
            seq: a.first()?.as_u64()?,
            place: place_from(a.get(1)?)?,
            pos: a.get(2).and_then(pos_from),
        })
    }

    impl NavHistory {
        /// The history as text for `sessionStorage`: sequence numbers, places and positions
        /// only (ids, never titles), at most 2 x [`MAX`] + 1 entries.
        pub fn to_mirror(&self) -> String {
            let list = |s: &VecDeque<Entry>| s.iter().map(entry_json).collect::<Vec<_>>();
            json!({
                "v": super::MIRROR_VERSION,
                "next": self.next_seq,
                "back": list(&self.back),
                "at": self.at.as_ref().map(entry_json),
                "fwd": list(&self.forward),
            })
            .to_string()
        }

        /// The history a reload left, when it holds the entry the browser reloaded on (`seq`).
        /// Anything else (missing, damaged, another version, another entry) is `None`: the app
        /// starts a fresh mirror and the browser's `popstate` still carries each place.
        pub fn from_mirror(text: &str, seq: u64) -> Option<Self> {
            let v: Value = serde_json::from_str(text).ok()?;
            if v.get("v")?.as_u64()? != super::MIRROR_VERSION {
                return None;
            }
            let at = entry_from(v.get("at")?)?;
            if at.seq != seq {
                return None;
            }
            let list = |k: &str| -> Option<VecDeque<Entry>> {
                let a = v.get(k)?.as_array()?;
                if a.len() > MAX {
                    return None;
                }
                a.iter().map(entry_from).collect()
            };
            let (back, forward) = (list("back")?, list("fwd")?);
            let top = back
                .iter()
                .chain(&forward)
                .map(|e| e.seq)
                .chain([at.seq, v.get("next")?.as_u64()?])
                .max()?;
            Some(Self {
                back,
                forward,
                at: Some(at),
                going: None,
                next_seq: top,
                moved: false,
                reloaded: true,
                landed_by_step: false,
                switched: false,
                #[cfg(target_family = "wasm")]
                settings_page_entry: false,
                #[cfg(target_family = "wasm")]
                app_step: None,
            })
        }
    }
}

/// What the browser's `popstate` means: the direction to the entry with sequence
/// number `to` from the one on screen. `None` when it is the same one.
#[cfg(any(target_family = "wasm", test))]
#[cfg(test)]
pub fn web_direction(current: u64, to: u64) -> Option<Dir> {
    match to.cmp(&current) {
        std::cmp::Ordering::Less => Some(Dir::Back),
        std::cmp::Ordering::Greater => Some(Dir::Forward),
        std::cmp::Ordering::Equal => None,
    }
}

/// Where a `#/…` hash on the web leads (spec 8.2, 8.3). `known` says whether a
/// note or folder id is in the library. An unknown id or a malformed hash opens the default page;
/// an unknown note id also says so with a toast.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(any(target_family = "wasm", test))]
pub enum Route {
    Open(Place),
    /// The default page, with the toast "That note isn't in this library."
    Missing,
    /// No route: nothing to do.
    None,
}

#[cfg(any(target_family = "wasm", test))]
pub fn route_from_hash(hash: &str, known: impl Fn(&str) -> bool) -> Route {
    let h = hash.trim_start_matches('#');
    if h.is_empty() {
        return Route::None;
    }
    let mut parts = h.trim_start_matches('/').splitn(2, '/');
    // "id", or "id@folder" where another folder holds the same id
    let key = |s: &str| {
        let (id, folder) = s.split_once('@').unwrap_or((s, ""));
        (!id.is_empty() && known(id)).then(|| EntryKey::new(folder, id))
    };
    match (parts.next(), parts.next()) {
        (Some("n"), Some(at)) if key(at).is_some() => {
            key(at).map_or(Route::Missing, |k| Route::Open(Place::Note(k)))
        }
        (Some("f"), Some(at)) if key(at).is_some() => {
            key(at).map_or(Route::Missing, |k| Route::Open(Place::Folder(k)))
        }
        (Some("lines"), Some(at)) if key(at).is_some() => {
            key(at).map_or(Route::Missing, |k| Route::Open(Place::Lines(k)))
        }
        (Some("n" | "f" | "lines"), _) => Route::Missing,
        (Some("graph"), Some("tensions")) => Route::Open(Place::Tensions),
        (Some("graph"), Some("proposed")) => Route::Open(Place::Tensions),
        (Some("graph"), Some("table")) => Route::Open(Place::Table),
        (Some("graph"), _) => Route::Open(Place::Graph),
        (Some("trash"), None) => Route::Open(Place::Trash),
        (Some("settings"), _) => Route::Open(Place::Settings),
        // `new` is a page that was never written: it lands on the library.
        (Some("" | "new"), None) => Route::Open(Place::Default),
        (Some("today"), None) => Route::Open(Place::Quick(crate::delu_shell::Quick::Today)),
        (Some("inbox"), None) => Route::Open(Place::Quick(crate::delu_shell::Quick::Inbox)),
        (Some("pinned"), None) => Route::Open(Place::Quick(crate::delu_shell::Quick::Pinned)),
        // `unfiled` is a voice surface, not a place: it lands on the library.
        (Some("unfiled"), None) => Route::Open(Place::Default),
        (Some(_), None) => Route::Missing,
        _ => Route::Missing,
    }
}

/// The hash for a place: ids and folder keys only, never a title or a path (spec 8.2; privacy
/// article 6).
#[cfg(any(target_family = "wasm", test))]
pub fn hash_for(place: &Place, settings_page: &str) -> String {
    let at = |k: &EntryKey| match k.folder() {
        "" => k.id().to_string(),
        folder => format!("{}@{folder}", k.id()),
    };
    match place {
        Place::Note(k) => format!("#/n/{}", at(k)),
        Place::Folder(k) => format!("#/f/{}", at(k)),
        Place::Lines(k) => format!("#/lines/{}", at(k)),
        Place::New => "#/new".to_string(),
        Place::Default => "#/".to_string(),
        Place::Graph => "#/graph".to_string(),
        Place::Tensions => "#/graph/tensions".to_string(),
        Place::Table => "#/graph/table".to_string(),
        Place::Trash => "#/trash".to_string(),
        Place::Settings if settings_page.is_empty() => "#/settings".to_string(),
        Place::Settings => format!("#/settings/{settings_page}"),
        Place::Quick(kind) => format!("#/{}", kind.slug()),
    }
}

/// What Android's system back does, in order (spec 6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(target_os = "android", test))]
pub enum BackStep {
    CloseLayer,
    /// From a settings page to the Settings list (phone).
    SettingsList,
    History,
    /// A note is open with nothing before it: the library.
    Library,
    /// Nothing to do in the app: Android sends it to the background.
    Unhandled,
}

#[cfg(any(target_os = "android", test))]
pub fn back_step(
    layer_open: bool,
    settings_page_open: bool,
    can_go_back: bool,
    note_open: bool,
) -> BackStep {
    if layer_open {
        BackStep::CloseLayer
    } else if settings_page_open {
        BackStep::SettingsList
    } else if can_go_back {
        BackStep::History
    } else if note_open {
        BackStep::Library
    } else {
        BackStep::Unhandled
    }
}

/// Whether Android's system Back is the app's to handle right now (delu 0151): there is
/// in-app work for Back to do (any step but `Unhandled`, or a held text drag for Back to
/// cancel) **and** the on-screen keyboard is down. While the IME is up it keeps Back for
/// itself — it hides, and the next Back re-evaluates — and at the root the disabled
/// callback leaves Back to the system (predictive back-to-home). Derived from UI state,
/// never decided inside the handler.
#[cfg(any(target_os = "android", test))]
pub fn back_callback_enabled(step: BackStep, drag_held: bool, ime_visible: bool) -> bool {
    (step != BackStep::Unhandled || drag_held) && !ime_visible
}

/// ⌘[ / ⌘] (Ctrl+[ / Ctrl+] on Windows and Linux, where Alt+← / Alt+→ work
/// too, kept as written by `shortcuts::pc_binding`). In a board ⌘[ / ⌘] stay
/// 下移一层 / 上移一层: its context is deeper.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-[", GoBack, None),
        KeyBinding::new("cmd-]", GoForward, None),
    ]);
    if !crate::shortcuts::mac() {
        cx.bind_keys([
            KeyBinding::new("alt-left", GoBack, None),
            KeyBinding::new("alt-right", GoForward, None),
        ]);
    }
}

/// The 前往 menu.
pub fn menu() -> Menu {
    use crate::settings::tr;
    Menu {
        name: tr("前往", "Go").into(),
        items: vec![
            MenuItem::action(tr("后退", "Back"), GoBack),
            MenuItem::action(tr("前进", "Forward"), GoForward),
        ],
        disabled: false,
    }
}

/// Whether `p` is still in `entries` to open: a note that is a note, a
/// folder that is a folder. The one existence test behind `nav_exists`,
/// `step` and the arrow tooltips (A13-11).
fn place_exists(entries: &[crate::store::Entry], fresh: bool, p: &Place) -> bool {
    match p {
        Place::New => fresh,
        Place::Note(k) | Place::Lines(k) => entries
            .iter()
            .any(|e| is_at(e, k) && e.meta.folder.is_none()),
        Place::Folder(k) => entries
            .iter()
            .any(|e| is_at(e, k) && e.meta.folder.is_some()),
        _ => true,
    }
}

/// Whether `e` is the entry a place's `key` names.
fn is_at(e: &crate::store::Entry, key: &EntryKey) -> bool {
    e.id == key.id() && (key.folder().is_empty() || e.top == key.folder())
}

impl Workspace {
    /// Whether `p` is still there to open (see [`place_exists`]).
    pub(crate) fn nav_exists(&self, p: &Place) -> bool {
        place_exists(&self.entries, self.fresh_note().is_some(), p)
    }

    /// The open note's place.
    fn current_place(&self) -> Option<Place> {
        self.current
            .as_deref()
            .map(|id| Place::Note(self.store.key(id)))
            .or_else(|| self.fresh_note().map(|_| Place::New))
    }

    /// The new note has its file: its step in the history, and its address on the web, say so.
    pub(crate) fn nav_new_note_is(&mut self, place: Place, cx: &mut Context<Self>) {
        let on_screen = self.nav.new_note_is(place.clone());
        #[cfg(target_family = "wasm")]
        if on_screen {
            self.web_mirror(&place, cx);
        }
        #[cfg(not(target_family = "wasm"))]
        let _ = (on_screen, place, cx);
    }

    /// What the main pane shows now.
    fn nav_place(&self) -> Option<Place> {
        use crate::app::View;
        match self.view {
            View::Doc => self.current_place(),
            View::Folder => self
                .folder_current
                .as_deref()
                .map(|id| Place::Folder(self.store.key(id))),
            View::Default => Some(Place::Default),
            View::Trash => Some(Place::Trash),
            View::Settings => Some(Place::Settings),
            View::Graph => Some(match self.gx.mode {
                crate::delu_graph::ui::Mode::Graph => Place::Graph,
                crate::delu_graph::ui::Mode::Tensions => Place::Tensions,
                crate::delu_graph::ui::Mode::Table => Place::Table,
            }),
            View::Quick(kind) => Some(Place::Quick(kind)),
            View::Lines => self.lines.as_ref().map(|p| Place::Lines(p.held.clone())),
        }
    }

    /// The Settings state an address names, applied after the place it routes to was opened: a
    /// page, or the phone's list of pages (`#/settings`). The browser's Back from an inner page
    /// lands on that address (`web_popstate`); the app itself has one history place for Settings
    /// (QA 48 A12). Compiled for the tests too: the mapping to the screen is the same everywhere.
    #[cfg(any(target_family = "wasm", test))]
    pub(crate) fn web_apply_settings_hash(&mut self, hash: &str, cx: &mut Context<Self>) {
        if self.view != crate::app::View::Settings {
            return;
        }
        let Some(page) = settings_page_from_hash(hash) else {
            return;
        };
        match page {
            Some(page) => {
                self.settings_page = page;
                crate::delu_settings::set_phone_list(false, cx);
            }
            None => {
                crate::delu_settings::set_phone_list(
                    crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact,
                    cx,
                );
            }
        }
        // the entry now on screen names what is drawn, not the page it was opened from (`open_place`
        // mirrors the place before this runs)
        #[cfg(target_family = "wasm")]
        if let Some(seq) = self.nav.seq() {
            crate::web::nav::replace(seq, hash);
        }
        cx.notify();
    }

    /// The window shows `nav_place`: record the move, or finish a step and restore where
    /// it was left (scroll on the first frame, caret where it was; the Graph's focus and
    /// camera). Restoring records nothing.
    pub(crate) fn nav_here(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.nav_place() else {
            return;
        };
        let restore = self.nav.visit(place.clone());
        #[cfg(target_family = "wasm")]
        self.web_mirror(&place, cx);
        match (restore, &place) {
            (
                Some(Pos::Text {
                    scroll,
                    caret,
                    anchor,
                    panel,
                }),
                Place::Note(key),
            ) if self.current.as_deref() == Some(key.id()) => {
                let Some(editor) = self.editor.clone() else {
                    return;
                };
                editor.update(cx, |e, cx| {
                    e.restore_top = scroll.map(|(i, y)| (i as usize, y));
                    let at = |(unit, offset): (u32, u32)| {
                        e.core.units().get(unit as usize).map(|u| {
                            delu_doc::editor::core::Pos::new(
                                u.id,
                                (offset as usize).min(e.core.len_of(u.id)),
                            )
                        })
                    };
                    if let Some(head) = caret.and_then(at) {
                        let anchor = anchor.and_then(at).unwrap_or(head);
                        e.core.sel = delu_doc::editor::core::Selection { anchor, head };
                    }
                    cx.notify();
                });
                // The panel as it was left on this note, over whatever leaving the
                // previous surface cleared (`show_view` drops `note_connections`):
                // open, its scroll and its expanded preview row. The shown line types are
                // one set for both views and stay as they are.
                if let Some(panel) = panel {
                    self.gx.note_connections = panel.open;
                    self.gx.expanded = panel.expanded;
                    self.gx
                        .scroll
                        .set_offset(gpui::point(gpui::px(0.), gpui::px(panel.scroll_y)));
                }
            }
            (
                Some(Pos::Graph {
                    focus,
                    cam,
                    mode,
                    mask,
                    edge,
                }),
                p,
            ) if p.is_graph() => self.gx_restore(focus, cam, mode, mask, edge, cx),
            (Some(Pos::Lines { scroll, off }), Place::Lines(_)) => {
                self.lines_restore(scroll, off, cx)
            }
            _ => {}
        }
    }

    /// The Graph as it was left: the note in focus (unfocused when it is gone), the camera, the
    /// view and the relation chips. A restored camera counts as the user's own, so a new layout
    /// does not refit it.
    fn gx_restore(
        &mut self,
        focus: Option<String>,
        cam: Option<[f32; 3]>,
        mode: u8,
        mask: u16,
        edge: Option<delu_graph::EdgeId>,
        cx: &mut Context<Self>,
    ) {
        use crate::delu_graph::ui::{Mode, scene::Camera};
        self.gx.mode = Mode::from_code(mode);
        self.gx.mask = mask;
        self.gx.focus_edge = edge;
        // the focus is a note's path in the library (`meta.rel`), not its id
        self.gx.selected = focus.filter(|rel| {
            self.entries
                .iter()
                .any(|e| e.meta.folder.is_none() && e.meta.rel.eq_ignore_ascii_case(rel))
        });
        self.gx.focus_auto = self.gx.selected.is_some() && self.gx.selected == self.reader.path;
        let cam = cam.map(|rel| (rel, Camera::from_rel(rel, self.gx_bounds())));
        self.gx.cam.set(cam.map(|(_, c)| c));
        self.gx.restored = cam;
        self.gx.touched.set(cam.is_some());
        // The canvas entity owns the pan state and the drawn frame: drop a drag begun before the restore
        // and redraw it with the restored camera, not only the Workspace.
        if let Some(canvas) = self.gx.canvas.clone() {
            canvas.update(cx, |c, cx| {
                c.cancel_drag();
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Before a place is left: its position goes on its history entry. A note's scroll and
    /// caret and its Connections panel snapshot, or the Graph's focus and camera.
    pub(crate) fn nav_capture(&mut self, cx: &App) {
        use crate::app::View;
        match self.view {
            View::Doc => {
                let Some(editor) = self.editor.as_ref() else {
                    return;
                };
                if self.nav.here() != self.current_place().as_ref() {
                    return;
                }
                let e = editor.read(cx);
                let scroll = e.scroll_top().map(|(i, y)| (i as u32, y));
                let at = |p: delu_doc::editor::core::Pos| {
                    e.core
                        .units()
                        .iter()
                        .position(|u| u.id == p.block)
                        .map(|i| (i as u32, p.offset as u32))
                };
                let caret = at(e.core.sel.head);
                let anchor = at(e.core.sel.anchor).filter(|a| Some(*a) != caret);
                self.nav.set_pos(Some(Pos::Text {
                    scroll,
                    caret,
                    anchor,
                    panel: Some(Box::new(crate::delu_graph::ui::PanelPos {
                        open: self.gx.note_connections,
                        expanded: self.gx.expanded.clone(),
                        scroll_y: f32::from(self.gx.scroll.offset().y),
                    })),
                }));
            }
            View::Graph if self.nav.here().is_some_and(Place::is_graph) => {
                self.nav.set_pos(Some(Pos::Graph {
                    focus: self.gx.selected.clone(),
                    // not `gx.cam` alone: a layout change that lands before the capture clears an
                    // unmoved (fitted) camera, and Back would refit at another size (QA 21)
                    cam: self
                        .gx
                        .cam
                        .get()
                        .map(|c| c.to_rel(self.gx_bounds()))
                        .or(self.gx.shown.get()),
                    mode: self.gx.mode.code(),
                    mask: self.gx.mask,
                    edge: self.gx.focus_edge.clone(),
                }));
            }
            View::Lines if self.nav.here() == self.nav_place().as_ref() => {
                let pos = self.lines_pos();
                self.nav.set_pos(pos);
            }
            _ => {}
        }
    }

    /// Whether Back leads off a full-page view with nothing before it: to the default page, so the
    /// arrow is never greyed in Settings, the Graph and Trash (owner, 4 Dec 2026).
    /// Where a step in `dir` goes, if anywhere.
    pub(crate) fn nav_dest(&self, dir: Dir) -> Option<Place> {
        self.nav
            .peek(dir, |p| self.nav_exists(p))
            .cloned()
            // Back is never greyed: with nothing before, it goes to the default page, whose name
            // the button carries ("Back to Notes") on a note as on a full-page view (QA 54 B)
            .or_else(|| (dir == Dir::Back).then_some(Place::Default))
    }

    /// The name of a place, as the sidebar names it; looked up now.
    pub(crate) fn place_title(&self, p: &Place) -> String {
        use crate::settings::display_title;
        match p {
            Place::Note(key) | Place::Folder(key) => self
                .entries
                .iter()
                .find(|e| is_at(e, key))
                .map(|e| display_title(&e.title))
                .unwrap_or_default(),
            Place::Lines(key) => self
                .entries
                .iter()
                .find(|e| is_at(e, key))
                .map(|e| format!("{} \u{b7} connections", display_title(&e.title)))
                .unwrap_or_default(),
            Place::New => "New note".into(),
            Place::Default => "Notes".into(),
            Place::Graph => "Graph".into(),
            Place::Tensions => "Tensions".into(),
            Place::Table => "Table".into(),
            Place::Trash => "Trash".into(),
            Place::Settings => "Settings".into(),
            Place::Quick(kind) => kind.title().into(),
        }
    }

    /// The name on the Settings exit row and the phone chevron: where Back goes.
    pub(crate) fn back_name(&self) -> String {
        self.nav_dest(Dir::Back)
            .map(|p| self.place_title(&p))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Notes".into())
    }

    /// The words on the way out of Settings: a note is named as one, any other page is "Back" (its
    /// tip has the name).
    pub(crate) fn settings_back_label(&self) -> &'static str {
        match self.nav_dest(Dir::Back) {
            Some(Place::Note(_) | Place::New) => "Back to note",
            _ => "Back",
        }
    }

    /// The phone Back chevron's label (owner, 12 Dec 2026): `Some` only when history
    /// holds a real Back entry to step to, unlike [`Self::back_name`], whose
    /// no-history fallback names the default page. The phone draws no control at
    /// all with nothing behind it, where the desktop arrow stays greyed on the
    /// fallback. The place is named as the desktop arrow names it.
    pub(crate) fn back_entry_label(&self) -> Option<String> {
        let place = self.nav.peek(Dir::Back, |p| self.nav_exists(p))?;
        let title = self.place_title(place);
        Some(if title.is_empty() {
            "Back".into()
        } else {
            format!("Back to {title}")
        })
    }

    #[cfg_attr(
        not(any(target_os = "android", test)),
        allow(dead_code, reason = "the Android Back enablement sync reads it")
    )]
    /// Whether a text drag is held (the read-only half of `cancel_held_text_drag`): the
    /// Android Back enablement reads it without ending anything.
    fn text_drag_held(&self, cx: &App) -> bool {
        self.editor
            .clone()
            .is_some_and(|ed| ed.read(cx).text_drag_active())
    }

    /// End a held text drag, if there is one; true when there was. Every
    /// Back route calls this first: the system Back, the GoBack key/button and
    /// the browser's popstate. A thumb can leave the drag without leaving the
    /// note, and a release then has no stale drop to land.
    fn cancel_held_text_drag(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ed) = self.editor.clone() else {
            return false;
        };
        if !ed.read(cx).text_drag_active() {
            return false;
        }
        ed.update(cx, |e, cx| e.cancel_text_drag(window, cx));
        true
    }

    /// 后退 / 前进. A held text drag takes Back first: it cancels and consumes
    /// the step, so a thumb can leave the drag without leaving the note. Back then
    /// closes the top transient layer, one layer per press; only with no layer open
    /// does it step history (nav audit: Esc, system Back and Back are one ladder).
    /// The palette is exempt here: its "Go back" row is a deliberate move out of it.
    pub(crate) fn go(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        if dir == Dir::Back && self.cancel_held_text_drag(window, cx) {
            return;
        }
        if dir == Dir::Back && !self.search_open && self.back_layer_open(window, cx) {
            self.nav_close_layer(window, cx);
            return;
        }
        // From a note landed by zooming in the Graph, Back reverses the
        // growth instead of stepping plainly (graph-zoom slice 4).
        if dir == Dir::Back
            && self.gx.zoom_landed.is_some()
            && matches!(self.nav_dest(Dir::Back), Some(Place::Graph))
        {
            self.leave_zoomed_note(window, cx);
            return;
        }
        if dir == Dir::Back && self.lines_shut(cx) {
            return;
        }
        self.go_nth(dir, 0, window, cx);
    }

    /// Leaving a zoom-landed note (graph-zoom slice 4): step Back to the
    /// Graph entry (which the landing retargeted to the pre-zoom camera with
    /// this note focused), then play the growth in reverse on its canvas.
    pub(crate) fn leave_zoomed_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(zl) = self.gx.zoom_landed.take() else {
            return;
        };
        cx.defer_in(window, move |w, window, cx| {
            w.step(Dir::Back, 0, window, cx);
            w.begin_zoom_reverse(&zl, cx);
        });
    }

    /// Starts the reverse playback on the Graph canvas (slice 4): from the
    /// landing zoom centred on the note to the pre-zoom camera. Motion Off
    /// cuts (begin_reverse lands on the restored camera at once).
    fn begin_zoom_reverse(
        &mut self,
        zl: &crate::delu_graph::ui::ZoomLanded,
        cx: &mut Context<Self>,
    ) {
        let (Some(canvas), Some(scene), Some(pre)) =
            (self.gx.canvas.clone(), self.gx.scene.clone(), zl.pre_cam)
        else {
            return;
        };
        let Some(ix) = scene.by_path.get(&zl.key).copied() else {
            return;
        };
        let pos = scene.pos(ix as usize);
        let from = crate::delu_graph::ui::scene::Camera {
            x: pos[0],
            y: pos[1],
            zoom: crate::delu_graph::ui::scene::LAND_ZOOM,
        };
        canvas.update(cx, |c, cx| c.begin_reverse(&zl.key, from, pre, cx));
    }

    /// A step to the `n`th place in `dir` (the history list's rows), deferred to after
    /// the event that asked, as Zed's pane does, so a step from a key handler never re-enters.
    pub(crate) fn go_nth(
        &mut self,
        dir: Dir,
        n: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.defer_in(window, move |w, window, cx| w.step(dir, n, window, cx));
    }

    fn step(&mut self, dir: Dir, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.nav_menu = None;
        self.gx.zoom_landed = None;
        let (entries, fresh) = (&self.entries, self.fresh_note().is_some());
        let target = self.nav.target(dir, n, |p| place_exists(entries, fresh, p));
        // the browser's history is the stack on the web: it steps, popstate tells the app. With no
        // entry of ours before it, the step is the default page, an in-app move: a browser step
        // would leave the app (QA 54 B: a fresh note's Back did nothing).
        #[cfg(target_family = "wasm")]
        if target.is_some()
            && let Some(steps) = self.nav.steps(dir, n, |p| self.nav_exists(p))
        {
            self.nav.cancel_step(dir);
            let steps = steps as i32;
            crate::web::nav::go(if dir == Dir::Back { -steps } else { steps });
            return;
        }
        let Some(place) = step_place(target, dir, n) else {
            return;
        };
        if place == Place::Default && dir == Dir::Back {
            // the library, not the no-home page reopening the latest note
            self.shell_hold_home();
        }
        self.open_place(place, window, cx);
    }

    /// `key`, with the folder the window means where it names none.
    fn said(&self, key: EntryKey) -> EntryKey {
        match key.folder() {
            "" => self.store.key(key.id()),
            _ => key,
        }
    }

    /// Shows `place`.
    fn open_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            Place::Note(key) => {
                let key = self.said(key);
                self.open_key(&key, window, cx);
                // A step onto a note hands the caret back, on every platform: returning from
                // Settings, Trash, the Graph or a folder page is the same one path. On Android
                // this re-registers the editor's input handler, which brings the IME back when
                // the writer was typing before (see `focus_editor`).
                self.focus_editor(window, cx);
            }
            Place::Folder(key) => {
                let key = self.said(key);
                self.open_key(&key, window, cx);
            }
            Place::Lines(key) => {
                let key = self.said(key);
                self.lines_open(&key, cx);
            }
            // Still empty behind what was opened over it; after a browser step onto one that was
            // left, an empty page again.
            Place::New if self.fresh_note().is_some() => {
                self.show_view(crate::app::View::Doc, cx);
                self.focus_editor(window, cx);
            }
            Place::New => self.new_doc(window, cx),
            Place::Default => self.show_view(crate::app::View::Default, cx),
            // the Graph's own opening readies the model; a step then restores where it was left
            Place::Graph => self.gx_open(crate::delu_graph::ui::Mode::Graph, cx),
            Place::Tensions => self.gx_open(crate::delu_graph::ui::Mode::Tensions, cx),
            Place::Table => self.gx_open(crate::delu_graph::ui::Mode::Table, cx),
            Place::Trash => self.show_view(crate::app::View::Trash, cx),
            Place::Quick(kind) => self.show_view(crate::app::View::Quick(kind), cx),
            Place::Settings => {
                self.show_view(crate::app::View::Settings, cx);
                // Forward reopens the page that was left, not the phone's list
                crate::delu_settings::set_phone_list(false, cx);
            }
        }
    }

    /// Whether a transient layer is open: the full-screen palette, the note sheet, a menu, a
    /// dialog. Esc, the system back and the browser's Back close these before touching history
    /// (spec 5.3, 6.3). The read-only guide is a dialog at every width (owner decision, QA 53).
    #[cfg_attr(
        not(any(target_family = "wasm", target_os = "android", test)),
        allow(
            dead_code,
            reason = "the web layer entry and Android Back read it; native Back uses back_layer_open"
        )
    )]
    pub(crate) fn nav_layer_open(&self) -> bool {
        self.layer_open(true)
    }

    /// The layer terms `nav_layer_open` sees, optionally without the palette (Back's own
    /// ladder exempts it: the palette's Go back row is a deliberate move out of it).
    fn layer_open(&self, include_search: bool) -> bool {
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let on_note = self.view == crate::app::View::Doc;
        let on_graph = self.view == crate::app::View::Graph;
        (include_search && self.search_open)
            || self.getting_started.open
            || self.guide.is_some()
            || self.confirm.is_some()
            || self.export_md.is_some()
            || self.import_apps.is_some()
            || self.move_dlg.is_some()
            || self.shell.lib_open
            || self.gx.scope.open
            || self.gx.more.open
            || self.nav_menu.is_some()
            || self.doc_menu
            || self.whats_new.is_some()
            || (on_note && self.doc_sheet.is_some())
            || (on_note && self.shortcuts)
            || self.mobile.drawer
            || (on_note && connections_sheet_is_layer(self.gx.note_connections, compact))
            || (on_note && self.reader.selected.is_some() && compact)
            || (on_note && self.reader.sheet_alone && compact)
            || (on_note && self.outline_sheet && compact)
            || self.focus_mode.on()
            || (on_graph
                && (self.gx.peek.is_some()
                    || self.gx.path.is_some()
                    || self.gx.compare.is_some()
                    || self.gx.loose_open
                    || self.gx.picked))
    }

    /// Whether Back (the arrows, ⌘[, system Back) meets a layer on its way to history:
    /// the terms above without the palette, plus the Connections sheet wherever it is
    /// drawn as a sheet and the Graph's Find field while it holds the caret.
    fn back_layer_open(&self, window: &Window, cx: &App) -> bool {
        self.layer_open(false)
            || self.dsync_sheet_is_open(cx)
            || self.connections_sheet_up(window)
            || self.gx_find_focused(window, cx)
    }

    /// The top transient layer, in the order Esc spends them: what one Back closes, and the
    /// only thing that may follow a predictive Back gesture.
    fn back_layer(&self, window: &Window, cx: &Context<Self>) -> Option<BackLayer> {
        let on_note = self.view == crate::app::View::Doc;
        Some(if self.guide.is_some() {
            // the guide (priority 6): Back closes it before the dialogs and menus under it
            BackLayer::Guide
        } else if self.confirm.is_some() {
            BackLayer::Confirm
        } else if self.dsync_sheet_is_open(cx) {
            BackLayer::SyncSheet
        } else if self.export_md.is_some() || self.import_apps.is_some() {
            BackLayer::Transfer
        } else if self.move_dlg.is_some() {
            BackLayer::MoveDialog
        } else if self.shell.lib_open || self.gx.scope.open {
            // the library and Graph scope menus sit over the drawer and the page alike
            BackLayer::ShellMenu
        } else if self.gx.more.open {
            // as does the Graph's own menu
            BackLayer::GraphMenu
        } else if self.nav_menu.is_some() {
            BackLayer::NavMenu
        } else if self.search_open {
            BackLayer::Search
        } else if self.doc_menu {
            BackLayer::DocMenu
        } else if self.whats_new.is_some() {
            BackLayer::WhatsNew
        } else if self.doc_sheet.is_some() {
            BackLayer::NoteSheet
        } else if self.outline_sheet {
            BackLayer::Outline
        } else if self.shortcuts && on_note {
            BackLayer::Shortcuts
        } else if self.gs_shown(cx, cx.entity_id()) {
            BackLayer::GettingStarted
        } else if self.mobile.drawer {
            BackLayer::Drawer
        } else if self.connections_sheet_up(window) {
            // the Connections sheet is the top layer over a phone note (QA 52 F4)
            BackLayer::Connections
        } else if on_note && self.reader.sheet_alone {
            BackLayer::DetachedSheet
        } else if on_note && self.reader.selected.is_some() {
            BackLayer::Card
        } else if self.focus_mode.on() {
            // Focus mode is the bottom layer over a note: Back exits it on the note, as
            // Esc does (finding 7), once everything above it has closed.
            BackLayer::Focus
        } else if self.view == crate::app::View::Graph
            && (self.gx.peek.is_some()
                || self.gx.path.is_some()
                || self.gx.compare.is_some()
                || self.gx.loose_open
                || self.gx.picked
                || self.gx_find_focused(window, cx))
        {
            BackLayer::Graph
        } else {
            return None;
        })
    }

    /// The predictive Back gesture's progress for `layer`: `None` unless that layer is the
    /// one the gesture will close, so nothing else moves under the finger.
    pub(crate) fn back_follow(
        &self,
        layer: BackLayer,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<f32> {
        #[cfg(test)]
        let progress = self.mobile.test_back_progress;
        #[cfg(not(test))]
        let progress = window.back_progress();
        progress.filter(|_| self.back_layer(window, cx) == Some(layer))
    }

    /// Closes the top transient layer (the one [`Self::nav_layer_open`] saw): exactly
    /// one layer per call.
    pub(crate) fn nav_close_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layer) = self.back_layer(window, cx) else {
            return;
        };
        match layer {
            BackLayer::Guide => self.guide = None,
            BackLayer::Confirm => self.dismiss_confirm(cx),
            // What its way out does, which may be nothing: the press is spent either way.
            BackLayer::SyncSheet => self.dsync_dismiss(cx),
            BackLayer::Transfer => {
                self.export_md = None;
                self.import_apps = None;
                self.after_save = None;
            }
            BackLayer::MoveDialog => self.move_dlg = None,
            BackLayer::ShellMenu => {
                self.close_shell_menus(cx);
            }
            BackLayer::GraphMenu => self.gx.more.open = false,
            BackLayer::NavMenu => self.nav_menu = None,
            BackLayer::Search => self.close_search(window, cx),
            // Back on a phone's drilled-in submenu steps back one level first
            BackLayer::DocMenu => {
                if !self.doc_sub_back(cx) {
                    self.doc_menu = false;
                    self.doc_sub = None;
                }
            }
            BackLayer::WhatsNew => self.close_whats_new(cx),
            BackLayer::NoteSheet => self.close_note_sheet(cx),
            BackLayer::Outline => {
                self.outline_sheet = false;
                self.outline_refocus = true;
            }
            BackLayer::Shortcuts => self.shortcuts = false,
            // One Back closes it, without writing `seen` (only an explicit finish, Skip or
            // close does that; `gs_end_back`), except on a phone's folder page (`gs_back_out`).
            BackLayer::GettingStarted => self.gs_back_out(window, cx),
            BackLayer::Drawer => self.mobile.drawer = false,
            BackLayer::Connections => {
                self.close_connections_sheet(window, cx);
            }
            BackLayer::DetachedSheet => self.reader_close_detached_sheet(window, cx),
            BackLayer::Card => self.reader_select(None, window, cx),
            BackLayer::Focus => self.leave_focus(window, cx),
            // one step of the Graph's Esc ladder (find, compare, loose, card/path),
            // never straight out of the Graph (finding 3)
            BackLayer::Graph => {
                self.gx_escape(window, cx);
            }
        }
        cx.notify();
    }
}

/// One transient layer over the page, as [`Workspace::nav_close_layer`] spends them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BackLayer {
    Guide,
    Confirm,
    SyncSheet,
    Transfer,
    MoveDialog,
    ShellMenu,
    GraphMenu,
    NavMenu,
    Search,
    DocMenu,
    WhatsNew,
    NoteSheet,
    Outline,
    Shortcuts,
    GettingStarted,
    Drawer,
    Connections,
    DetachedSheet,
    Card,
    Focus,
    Graph,
}

/// The note's Connections sheet is a layer only over a phone note: it belongs to that surface and
/// `show_view` clears it when the note is left, so no full-page view can inherit a phantom sheet
/// (N1, Android QA 4). On a wide window it is the column beside the note, not a layer at all.
pub(crate) fn connections_sheet_is_layer(sheet_open: bool, compact: bool) -> bool {
    sheet_open && compact
}

/// The settings page in an address: an id of the page, never text of the user's.
#[cfg(target_family = "wasm")]
pub(crate) fn settings_slug(p: crate::settings::Page) -> &'static str {
    use crate::settings::Page;
    match p {
        Page::General => "general",
        Page::Appearance => "appearance",
        Page::Reader => "delu",
        Page::Sync => "sync",
        #[cfg(feature = "voice")]
        Page::Voice => "voice",
        Page::Shortcuts => "shortcuts",
        #[cfg(feature = "perf-hud")]
        Page::Developer => "developer",
        Page::About => "about",
    }
}

/// The Settings state an address names: `Some(Some(page))` for a page, `Some(None)` for the
/// list (`#/settings`), `None` when it is not a Settings address. The unknown slug is General.
#[cfg(any(target_family = "wasm", test))]
/// What a popstate onto an entry of the place on screen (a Settings page or its list) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SamePlaceStep {
    /// The address moved within the place: apply its page (or the list).
    Apply,
    /// The app's own step goes on: these entries are not places.
    Continue(Dir),
    /// The app's own step stops here: Forward reached the page that was left.
    Stop,
}

/// The step for a browser entry with the same sequence number as the place on screen (`None`
/// when the address is not a Settings one). The browser's own Back applies the address, so it
/// stops on the list or the page before it; the app's step (the close, the arrows, Esc) steps
/// past the page entries until the place changes, and Forward stops on the page left.
#[cfg(any(target_family = "wasm", test))]
pub(crate) fn same_place_step(
    hash: &str,
    app_step: Option<Dir>,
    page: crate::settings::Page,
) -> Option<SamePlaceStep> {
    let target = settings_page_from_hash(hash)?;
    Some(match app_step {
        Some(Dir::Back) => SamePlaceStep::Continue(Dir::Back),
        Some(Dir::Forward) if target != Some(page) => SamePlaceStep::Continue(Dir::Forward),
        Some(Dir::Forward) => SamePlaceStep::Stop,
        None => SamePlaceStep::Apply,
    })
}

#[cfg(any(target_family = "wasm", test))]
pub fn settings_page_from_hash(hash: &str) -> Option<Option<crate::settings::Page>> {
    use crate::settings::Page;
    let h = hash.trim_start_matches('#');
    let mut parts = h.trim_start_matches('/').splitn(2, '/');
    if parts.next() != Some("settings") {
        return None;
    }
    let page = match parts.next() {
        None | Some("") => return Some(None),
        Some("general") => Page::General,
        // The Editor and Vault and files pages are General groups now
        // (ux-simplify slice 10): their old addresses land on General.
        Some("editor" | "library") => Page::General,
        Some("appearance") => Page::Appearance,
        // The Connections and graph page is part of Delu AI now: its old address lands there.
        Some("delu" | "graph") => Page::Reader,
        // the web has no Sync page: its address lands on General
        Some("sync") if cfg!(target_family = "wasm") => Page::General,
        Some("sync") => Page::Sync,
        #[cfg(feature = "voice")]
        Some("voice") => Page::Voice,
        // a page for a keyboard: a phone has none, and its address lands on General
        Some("shortcuts") if cfg!(target_os = "android") => Page::General,
        Some("shortcuts") => Page::Shortcuts,
        #[cfg(feature = "perf-hud")]
        Some("developer") => Page::Developer,
        Some("about") => Page::About,
        Some(_) => Page::General,
    };
    Some(Some(page))
}

/// Whether the open layer gets a browser history entry of its own: the read-only
/// guide and the Getting started card at every width (the card is a layer over the
/// open note however it opened — auto-offered on first run or from Settings — so
/// the browser's Back closes only it), anything else only at phone width.
#[cfg(any(target_family = "wasm", test))]
pub(crate) fn layer_entry_want(
    layer_open: bool,
    guide: bool,
    getting_started: bool,
    compact: bool,
) -> bool {
    layer_open && (guide || getting_started || compact)
}

#[cfg(target_family = "wasm")]
impl Workspace {
    /// `place` as the address says it: the folder only where another holds the same id, so an
    /// address saved before stays the same.
    fn address(&self, place: &Place) -> Place {
        let only = |k: &EntryKey| match self.entries.iter().filter(|e| e.id == k.id()).count() {
            0 | 1 => EntryKey::new("", k.id()),
            _ => k.clone(),
        };
        match place {
            Place::Note(k) => Place::Note(only(k)),
            Place::Folder(k) => Place::Folder(only(k)),
            Place::Lines(k) => Place::Lines(only(k)),
            other => other.clone(),
        }
    }

    /// A move is a new browser history entry; the first place of the window, and a place opened
    /// from the address, replace the entry the page loaded with (spec 8.3). The mirror goes to
    /// `sessionStorage` on every change, so a reload keeps the arrows' state (spec 8.4).
    fn web_mirror(&mut self, place: &Place, cx: &App) {
        // before `web_install` read what a reload left, nothing may overwrite it
        if !self.web_ready {
            return;
        }
        let Some(seq) = self.nav.seq() else { return };
        // the phone's list of pages is an address of its own: Back from a page lands on it
        let page = if *place == Place::Settings && crate::delu_settings::phone_list_open(cx) {
            String::new()
        } else {
            settings_slug(self.settings_page).to_string()
        };
        let hash = hash_for(&self.address(place), &page);
        let switched = self.nav.take_switched();
        if std::mem::take(&mut self.web_replace) || seq == 1 || switched {
            // This replaces a layer's entry too, if one was on top; a Graph mode switch
            // retargeted the entry in place, so its address is replaced, never pushed.
            // But a replace at the address the layer entry already names (the first
            // place re-visited while its layer is up) would strip the layer flag and
            // leave Back navigating away instead of closing the layer: skip it.
            if self.web_layer && crate::web::nav::hash() == hash {
                // the layer entry on top already addresses this place
            } else {
                self.web_layer = false;
                crate::web::nav::replace(seq, &hash);
            }
        } else if self.nav.moved() {
            // a move made from a layer (a row of the palette) takes the layer's entry
            if std::mem::take(&mut self.web_layer) {
                crate::web::nav::replace(seq, &hash);
            } else {
                crate::web::nav::push(seq, &hash);
            }
        }
        crate::web::nav::mirror_save(&self.nav.to_mirror());
    }

    /// The address names a place the library does not have: the default page and one toast.
    fn web_missing(&mut self, boot: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.web_replace = true;
        self.open_place(Place::Default, window, cx);
        const SAY: &str = "That note isn't in this library.";
        if !boot {
            self.show_toast_kind(crate::ui::ToastKind::Info, SAY, cx);
            return;
        }
        // A full load: the page is still starting (the library, fonts and the note open in long
        // frames), which would use up the toast's life unseen. It comes once the first frames are
        // done, over the note that opened.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(900))
                .await;
            let _ = this.update(cx, |w, cx| {
                w.show_toast_kind(crate::ui::ToastKind::Info, SAY, cx)
            });
        })
        .detach();
    }

    /// `popstate`: the browser stepped. Our entries carry a sequence number; one older than the
    /// mirror, or an address typed by hand, is read from the hash. A layer entry (spec 8.6) is
    /// the phone's sheet, palette or drawer: stepping off it closes the layer and nothing else.
    fn web_popstate(
        &mut self,
        seq: Option<u64>,
        layer: bool,
        hash: &str,
        initial: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The browser has already stepped; a run in hand ends before the page
        // changes, so the note keeps no drop or stale frame for its next open.
        let _ = self.cancel_held_text_drag(window, cx);
        if layer {
            // a layer entry nothing is open for (a reload on it, or forward onto it): nothing to do
            return;
        }
        // The install-time application of the loaded address (`initial`) is not a
        // step off the layer entry adopted there: consuming it here would strip
        // the entry and push a second one when the card reopens after a reload.
        if !initial && std::mem::take(&mut self.web_layer) {
            // Back from a layer onto the entry under it: close it
            if seq.is_some() && seq == self.nav.seq() {
                self.nav_close_layer(window, cx);
                return;
            }
        }
        let app_step = self.nav.take_app_step();
        // A Settings page (or the phone's list) is an entry of the same place: the address moved
        // within Settings, not to another place. The browser's Back stops there (QA 48 A12,
        // QA 49 D1); the app's own step goes on through these entries, so the close and the
        // arrows keep their one step.
        if let Some(s) = seq
            && self.nav.seq() == Some(s)
            && self.view == crate::app::View::Settings
            && let Some(step) = same_place_step(hash, app_step, self.settings_page)
        {
            match step {
                SamePlaceStep::Apply => {
                    self.web_apply_settings_hash(hash, cx);
                    self.nav
                        .set_settings_page_entry(settings_page_from_hash(hash).flatten().is_some());
                }
                SamePlaceStep::Continue(dir) => {
                    self.nav.keep_app_step(dir);
                    crate::web::nav::go(if dir == Dir::Back { -1 } else { 1 });
                }
                SamePlaceStep::Stop => {
                    let _ = self.nav.target_seq(s);
                    self.open_place(Place::Settings, window, cx);
                    self.web_apply_settings_hash(hash, cx);
                }
            }
            return;
        }
        if let Some(place) = seq.and_then(|s| self.nav.target_seq(s)) {
            if place == Place::Default {
                // a step to the library, on whatever path: the no-home page must not
                // reopen the latest note as a move over it (finding 2)
                self.shell_hold_home();
            }
            // Browser Back onto the Graph from a zoom-landed note reverses
            // the growth like the app's own Back (slice 4): the entry was
            // retargeted to the pre-zoom camera at landing, so the restore
            // already sits there; begin_reverse plays back to it.
            let reverse = if place.is_graph() {
                self.gx.zoom_landed.take()
            } else {
                None
            };
            self.open_place(place, window, cx);
            self.web_apply_settings_hash(hash, cx);
            if let Some(zl) = reverse {
                cx.defer_in(window, move |w, _window, cx| {
                    w.begin_zoom_reverse(&zl, cx);
                });
            }
            return;
        }
        let entries = &self.entries;
        let route = route_from_hash(hash, |id| entries.iter().any(|e| e.id == id));
        match route {
            Route::Open(p) => {
                // the entry's sequence may be one the app's history no longer holds (a reload
                // between, a layer closed): the address still names where this lands
                if p == Place::Default && seq.is_some() {
                    self.shell_hold_home();
                }
                self.web_replace = true;
                self.open_place(p, window, cx);
                self.web_apply_settings_hash(hash, cx);
            }
            Route::Missing => self.web_missing(false, window, cx),
            Route::None => {}
        }
    }

    /// A page chosen inside Settings is an entry of the browser's history (the same place, the
    /// same seq): Back lands on the page before it, or the phone's list, without leaving
    /// Settings (QA 48 A12, QA 49 D1). A push, never a replace with a stop on Back: a client
    /// that treats Back as one index step (a browser, a test driver) sees the step it asked for.
    #[cfg(target_family = "wasm")]
    pub(crate) fn web_push_settings_page(&mut self, cx: &mut Context<Self>) {
        if self.view != crate::app::View::Settings || !self.web_ready {
            return;
        }
        let Some(seq) = self.nav.seq() else { return };
        let hash = hash_for(&Place::Settings, settings_slug(self.settings_page));
        crate::web::nav::push(seq, &hash);
        self.nav.set_settings_page_entry(true);
        cx.notify();
    }

    /// The phone's list button on a Settings page: one browser step back to the list entry when
    /// the page was pushed from it; false when the page is the place's first entry (a deep link),
    /// and the caller only draws the list.
    #[cfg(target_family = "wasm")]
    pub(crate) fn web_settings_list(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.nav.settings_page_entry() {
            return false;
        }
        crate::web::nav::go(-1);
        cx.notify();
        true
    }

    /// Each frame: a transient layer gets its own browser entry, so the browser's Back (and Android
    /// Chrome's back gesture) closes it instead of leaving the page; a layer closed another way
    /// removes that entry again. The read-only guide gets one at every width (owner decision, QA 53:
    /// Back closes the top overlay first, as Esc does); other desktop-width layers do not (spec 8.6).
    /// The Getting started card also gets one at every width: it is a card layer over the
    /// open note, and the browser's Back off its layer entry closes only the card and
    /// keeps the note route (getting-started spec §5.2; beta.2 QA F6).
    pub(crate) fn web_sync_layer(&mut self) {
        let want = layer_entry_want(
            self.nav_layer_open(),
            self.guide.is_some(),
            self.getting_started.open,
            crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact,
        );
        match (want, self.web_layer) {
            (true, false) => {
                if let Some(seq) = self.nav.seq() {
                    self.web_layer = true;
                    crate::web::nav::push_layer(seq);
                }
            }
            (false, true) => {
                self.web_layer = false;
                crate::web::nav::go(-1);
                // the `popstate` that follows is ours: it must not close a layer again
                self.web_unwinding = true;
            }
            _ => {}
        }
    }

    /// Listens for `popstate`, takes back the history a reload left, and opens the place the
    /// address names.
    pub(crate) fn web_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What the page was reloaded on: the browser's state names the entry, the mirror holds the
        // history around it. Without a match the history starts fresh from the first place shown.
        let kept = crate::web::nav::state_seq()
            .zip(crate::web::nav::mirror_load())
            .and_then(|(seq, text)| NavHistory::from_mirror(&text, seq));
        self.nav = kept.unwrap_or_default();
        self.web_ready = true;
        // A reload on a layer's entry (the Getting started card up): the entry is
        // already on top, so adopt it instead of pushing a second one each load.
        // `web_sync_layer` then unwinds it if the layer does not reopen.
        if crate::web::nav::state_layer()
            && self
                .nav
                .seq()
                .is_some_and(|s| crate::web::nav::state_seq() == Some(s))
        {
            self.web_layer = true;
        }
        let me = cx.entity().downgrade();
        let handle = window.window_handle();
        let mut app = cx.to_async();
        crate::web::nav::listen(move |seq, layer, hash| {
            let me = me.clone();
            let _ = app.update_window(handle, move |_, window, cx| {
                let _ = me.update(cx, |w, cx| {
                    // the step that removed a layer entry the app closed itself
                    if std::mem::take(&mut w.web_unwinding) {
                        return;
                    }
                    w.web_popstate(seq, layer, &hash, false, window, cx)
                });
            });
        });
        let hash = crate::web::nav::hash();
        if hash.is_empty() {
            self.nav_here(cx);
        } else {
            let entries = &self.entries;
            if route_from_hash(&hash, |id| entries.iter().any(|e| e.id == id)) == Route::Missing {
                self.web_missing(true, window, cx);
            } else {
                self.web_popstate(None, false, &hash, true, window, cx);
            }
        }
    }
}

/// The system back of the Android build. Compiled for the tests too: the decision and the step
/// are what the emulator cases (spec 6.3) check, and a test platform's window takes the calls.
#[cfg(any(target_os = "android", test))]
impl Workspace {
    /// The system back action: one pure decision (`back_step`), then the step.
    #[cfg(target_os = "android")]
    pub(crate) fn android_back_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let handle = window.window_handle();
        let mut app = cx.to_async();
        window.set_back_handler(move || {
            let me = me.clone();
            let _ = app.update_window(handle, move |_, window, cx| {
                let _ = me.update(cx, |w, cx| w.android_back(window, cx));
            });
        });
        // delu 0152: the same sync on every insets change (IME edges), so re-enabling
        // after the keyboard hides does not wait for a frame to render.
        let me = cx.entity().downgrade();
        let handle = window.window_handle();
        let mut app = cx.to_async();
        window.set_back_sync_handler(move || {
            let me = me.clone();
            let _ = app.update_window(handle, move |_, window, cx| {
                let _ = me.update(cx, |w, cx| w.sync_android_back_enabled(window, cx));
            });
        });
        // Enablement is state (`sync_android_back_enabled`, from render and from the insets sync above): enabled
        // while Back has in-app work and the IME is down, disabled at the root and under
        // the keyboard, where the system owns Back (IME hide, predictive back-to-home).
        // The always-enabled handler this replaced existed because an unhandled legacy
        // Back key died in the IME's callback on Android 13+ (emulator-5554, API 36);
        // the dispatcher's disabled state is the proper way to hand Back over.
        self.sync_android_back_enabled(window, cx);
    }

    /// The phone's settings page, as opposed to its list of pages (back goes to the list).
    fn settings_page_open(&self, cx: &App) -> bool {
        self.view == crate::app::View::Settings
            && crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
            && !crate::delu_settings::phone_list_open(cx)
    }

    /// Whether the history holds a place to go back to. Not `nav_dest`: that answers the button,
    /// which is never greyed and falls back to the library, so it is always `Some` for Back and
    /// the system would never be told that nothing is left (the app could not be left with Back).
    fn nav_can_go_back(&self) -> bool {
        self.nav.peek(Dir::Back, |p| self.nav_exists(p)).is_some()
    }

    /// What `back_step` sees now. The Connections sheet is a layer wherever it is a sheet, which
    /// `nav_layer_open` cannot see without the window.
    pub(crate) fn android_back_step(&self, window: &Window, cx: &App) -> BackStep {
        back_step(
            self.nav_layer_open()
                || self.dsync_sheet_is_open(cx)
                || self.connections_sheet_up(window)
                || self.gx_find_focused(window, cx),
            self.settings_page_open(cx),
            self.nav_can_go_back(),
            self.view == crate::app::View::Doc,
        )
    }

    #[cfg_attr(
        not(target_os = "android"),
        allow(
            dead_code,
            reason = "the Android render sync calls it; tests cover the decision table"
        )
    )]
    /// Push the current Back enablement to the platform when it changed (delu 0151): one
    /// pure decision (`back_callback_enabled`) over the step, a held drag and the IME's
    /// inset, so the system is only ever offered Back the app would not handle. Called
    /// from install, every render, and every insets change (delu 0152: the IME edge must
    /// re-evaluate without waiting for a frame); the cached value keeps the JNI call to
    /// real changes.
    pub(crate) fn sync_android_back_enabled(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ime_visible = f32::from(window.insets().ime.bottom) > 0.;
        let want = back_callback_enabled(
            self.android_back_step(window, cx),
            self.text_drag_held(cx),
            ime_visible,
        );
        if self.mobile.back_enabled != Some(want) {
            self.mobile.back_enabled = Some(want);
            window.set_back_enabled(want);
        }
    }

    pub(crate) fn android_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The drag is the top layer: Back ends it and consumes the press before
        // a sheet closes or the library opens (QA case 14 / F7).
        if self.cancel_held_text_drag(window, cx) {
            return;
        }
        match self.android_back_step(window, cx) {
            BackStep::CloseLayer => self.nav_close_layer(window, cx),
            BackStep::SettingsList => {
                crate::delu_settings::set_phone_list(true, cx);
                cx.notify();
            }
            BackStep::History => self.go(Dir::Back, window, cx),
            BackStep::Library => {
                // A step, not a move: the note goes to Forward and Back stays empty, so the next
                // press leaves the app. The position is captured while the note is still the
                // place on screen.
                self.nav_capture(cx);
                self.shell_hold_home();
                self.nav.step_back_without_entry(Place::Default);
                self.show_view(crate::app::View::Default, cx);
            }
            BackStep::Unhandled => {
                #[cfg(target_os = "android")]
                crate::android::leave_app();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BackStep, Dir, Entry, MAX, NavHistory, Place, Pos, Route, SamePlaceStep, back_step,
        hash_for, route_from_hash, same_place_step, step_place, web_direction,
    };
    use crate::store::EntryKey;

    #[test]
    fn the_same_place_twice_in_a_row_is_one_entry_in_the_list() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.visit(n("b"));
        h.visit(n("a"));
        h.visit(n("c"));
        // b is gone: a, then a again, are one row, and a step to it goes past both
        let rows: Vec<(usize, Place)> = h
            .reachable(Dir::Back, |p| *p != n("b"))
            .map(|(s, e)| (s, e.place.clone()))
            .collect();
        assert_eq!(rows, vec![(3, n("a"))]);
    }

    /// Slice 4 landing: the note's entry behind takes the top as its restored
    /// scroll/caret, so the restore (whenever the editor load applies it)
    /// shows the first screen the card drew.
    #[test]
    fn landing_retargets_the_note_entry_to_the_top() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.set_pos(Some(Pos::Text {
            scroll: Some((9, 12.)),
            caret: Some((9, 4)),
            anchor: Some((9, 1)),
            panel: None,
        }));
        h.visit(Place::Graph);
        h.set_note_back_pos(&EntryKey::new("", "a"));
        let pos = h
            .back
            .iter()
            .rev()
            .find(|e| e.place == n("a"))
            .and_then(|e| e.pos.clone());
        assert!(
            matches!(
                pos,
                Some(Pos::Text {
                    scroll: Some((0, 0.)),
                    caret: Some((0, 0)),
                    anchor: None,
                    ..
                })
            ),
            "{pos:?}"
        );
        // The Graph entry on screen is untouched.
        assert_eq!(h.here(), Some(&Place::Graph));
    }

    /// QA 54 B: Back with nothing before it lands on the default page (the library the button
    /// names); Forward with nothing ahead does nothing.
    #[test]
    fn back_with_nothing_before_lands_on_the_library() {
        assert_eq!(step_place(None, Dir::Back, 0), Some(Place::Default));
        assert_eq!(step_place(None, Dir::Forward, 0), None);
        assert_eq!(step_place(None, Dir::Back, 1), None);
        let p = n("a");
        assert_eq!(step_place(Some(p.clone()), Dir::Back, 0), Some(p));
    }

    /// Beta.2 recheck: the auto-offered first-run card gets the same browser layer
    /// entry as the card opened from Settings, at every width, so the browser's
    /// Back closes only the card. Other desktop-width layers still get none.
    #[test]
    fn the_getting_started_card_gets_a_layer_entry_at_every_width() {
        use super::layer_entry_want;
        assert!(layer_entry_want(true, false, true, false), "desktop card");
        assert!(layer_entry_want(true, false, true, true), "phone card");
        assert!(layer_entry_want(true, true, false, false), "guide");
        assert!(layer_entry_want(true, false, false, true), "phone layer");
        assert!(
            !layer_entry_want(true, false, false, false),
            "desktop layer"
        );
        assert!(
            !layer_entry_want(false, false, true, false),
            "no layer open"
        );
    }

    /// QA 49 D1: the browser's Back from an inner Settings page lands on the page before it (or
    /// the phone's list), one browser step, and leaves Settings only on the next Back. The app's
    /// own Back, Forward, close and Esc keep their one place step through the page entries.
    #[test]
    fn a_settings_page_entry_is_a_browser_step_but_not_a_place_step() {
        use crate::settings::Page;
        // the browser's Back: the address on the entry is applied
        assert_eq!(
            same_place_step("#/settings", None, Page::Shortcuts),
            Some(SamePlaceStep::Apply)
        );
        assert_eq!(
            same_place_step("#/settings/general", None, Page::Shortcuts),
            Some(SamePlaceStep::Apply)
        );
        // the app's Back steps past every page entry until the place changes
        assert_eq!(
            same_place_step("#/settings/general", Some(Dir::Back), Page::Shortcuts),
            Some(SamePlaceStep::Continue(Dir::Back))
        );
        // the app's Forward reopens the page that was left, and stops there
        assert_eq!(
            same_place_step("#/settings/shortcuts", Some(Dir::Forward), Page::Shortcuts),
            Some(SamePlaceStep::Stop)
        );
        // an earlier page, or the list, is stepped over on the way
        assert_eq!(
            same_place_step("#/settings/general", Some(Dir::Forward), Page::Shortcuts),
            Some(SamePlaceStep::Continue(Dir::Forward))
        );
        assert_eq!(
            same_place_step("#/settings", Some(Dir::Forward), Page::Shortcuts),
            Some(SamePlaceStep::Continue(Dir::Forward))
        );
        // another place's address is not a Settings entry
        assert_eq!(same_place_step("#/n/x", None, Page::Shortcuts), None);
    }

    #[test]
    fn a_late_timer_is_not_a_hold() {
        use crate::nav_ui::held_for;
        use std::time::Duration;
        assert!(held_for(Duration::from_millis(600)));
        assert!(held_for(Duration::from_millis(700)));
        assert!(
            !held_for(Duration::from_millis(1000)),
            "the app stalled: a click"
        );
        assert!(!held_for(Duration::from_millis(100)));
    }

    fn all(_: &Place) -> bool {
        true
    }
    fn n(id: &str) -> Place {
        Place::Note(EntryKey::new("", id))
    }
    fn visit_all(h: &mut NavHistory, ids: &[&str]) {
        for id in ids {
            h.visit(n(id));
        }
    }
    /// A step as the app does it: target, then the place opens and reports itself.
    fn step(
        h: &mut NavHistory,
        dir: Dir,
        k: usize,
        live: impl Fn(&Place) -> bool,
    ) -> Option<Place> {
        let to = h.target(dir, k, live)?;
        h.visit(to.clone());
        Some(to)
    }

    /// A new note's step becomes the note's once it has a file; left empty it is passed over.
    #[test]
    fn a_new_notes_step_becomes_the_note() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.visit(Place::New);
        assert!(h.new_note_is(n("b")), "it is on screen");
        assert_eq!(h.here(), Some(&n("b")));
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("a")), "one step");

        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.visit(Place::New);
        h.visit(n("c"));
        assert_eq!(
            h.target(Dir::Back, 0, |p| *p != Place::New),
            Some(n("a")),
            "an empty page that was left is not a place"
        );
    }

    #[test]
    fn back_and_forward_walk_the_visits() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b", "c"]);
        assert!(!h.can_go(Dir::Forward));
        assert_eq!(step(&mut h, Dir::Back, 0, all), Some(n("b")));
        assert_eq!(step(&mut h, Dir::Back, 0, all), Some(n("a")));
        assert!(!h.can_go(Dir::Back));
        assert_eq!(h.target(Dir::Back, 0, all), None);
        assert_eq!(step(&mut h, Dir::Forward, 0, all), Some(n("b")));
        assert_eq!(step(&mut h, Dir::Forward, 0, all), Some(n("c")));
        assert!(!h.can_go(Dir::Forward));
        h.visit(n("c"));
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("b")));
    }

    #[test]
    fn a_new_page_drops_what_was_ahead() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b", "c"]);
        step(&mut h, Dir::Back, 0, all);
        h.visit(n("d"));
        assert!(!h.can_go(Dir::Forward));
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("b")));
    }

    /// A step that never opened (the save before it failed, or something else opened instead)
    /// is a plain visit; both stacks stay as a move leaves them.
    #[test]
    fn a_step_counts_only_once_open() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b"]);
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("a")));
        h.visit(n("x"));
        assert!(!h.can_go(Dir::Forward));
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("b")));
    }

    #[test]
    fn failed_open_changes_neither_stack() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b"]);
        h.target(Dir::Back, 0, all);
        // nothing opens: the pending step is simply forgotten by the next one
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("a")));
        assert_eq!(h.here(), Some(&n("b")));
        assert!(!h.can_go(Dir::Forward));
    }

    #[test]
    fn leaving_records_the_position_and_back_restores_it() {
        let p1 = Pos::Text {
            scroll: Some((7, 12.)),
            caret: Some((3, 4)),
            anchor: Some((2, 9)),
            panel: None,
        };
        let p2 = Pos::Text {
            scroll: Some((1, 0.5)),
            caret: None,
            anchor: None,
            panel: None,
        };
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.set_pos(Some(p1.clone()));
        h.visit(n("b"));
        h.set_pos(Some(p2.clone()));
        h.visit(n("a")); // a second visit to a, with its own position
        h.set_pos(None);
        h.visit(n("c"));
        // back to a (second visit), then b: each at its own position
        let to = h.target(Dir::Back, 0, all).unwrap();
        assert_eq!(h.visit(to), None);
        let to = h.target(Dir::Back, 0, all).unwrap();
        assert_eq!(h.visit(to), Some(p2));
        let to = h.target(Dir::Back, 0, all).unwrap();
        assert_eq!(h.visit(to), Some(p1));
    }

    #[test]
    fn restoring_does_not_push_and_forward_round_trips_position() {
        let p = Pos::Text {
            scroll: Some((2, 3.)),
            caret: Some((1, 1)),
            anchor: Some((0, 4)),
            panel: None,
        };
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.set_pos(Some(p.clone()));
        h.visit(n("b"));
        h.set_pos(Some(Pos::Text {
            scroll: None,
            caret: Some((0, 5)),
            anchor: None,
            panel: None,
        }));
        let to = h.target(Dir::Back, 0, all).unwrap();
        assert_eq!(h.visit(to), Some(p));
        // one entry each way, the step added none
        assert_eq!(h.back.len(), 0);
        assert_eq!(h.forward.len(), 1);
        let to = h.target(Dir::Forward, 0, all).unwrap();
        assert_eq!(
            h.visit(to),
            Some(Pos::Text {
                scroll: None,
                caret: Some((0, 5)),
                anchor: None,
                panel: None,
            })
        );
    }

    #[test]
    fn a_b_a_keeps_three_entries_but_an_immediate_repeat_adds_nothing() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b", "a", "a"]);
        assert_eq!(h.back.len(), 2);
    }

    #[test]
    fn documents_gone_are_skipped_but_kept() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b", "c"]);
        let live = |p: &Place| *p != n("b");
        assert_eq!(step(&mut h, Dir::Back, 0, live), Some(n("a")));
        // b was passed over: it moved with the step and is still in the stacks
        assert_eq!(h.forward.len(), 2);
        assert_eq!(step(&mut h, Dir::Forward, 0, live), Some(n("c")));
        // restored: Back reaches b again
        assert_eq!(h.target(Dir::Back, 0, all), Some(n("b")));
        // a place twice in a row once the gone one goes collapses
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b", "a", "c"]);
        let live = |p: &Place| *p != n("b");
        assert_eq!(step(&mut h, Dir::Back, 0, live), Some(n("a")));
        assert_eq!(h.target(Dir::Back, 0, live), None);
        assert_eq!(h.target(Dir::Forward, 0, live), Some(n("c")));
    }

    #[test]
    fn a_rename_keeps_entries_valid() {
        // entries hold ids, so a rename changes nothing in the stacks
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b"]);
        assert_eq!(h.peek(Dir::Back, all), Some(&n("a")));
    }

    #[test]
    fn settings_is_one_entry_whatever_its_page() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.visit(Place::Settings);
        h.visit(Place::Settings);
        h.visit(Place::Settings);
        assert_eq!(h.back.len(), 1);
        assert_eq!(step(&mut h, Dir::Back, 0, all), Some(n("a")));
        assert_eq!(step(&mut h, Dir::Forward, 0, all), Some(Place::Settings));
    }

    #[test]
    fn history_is_bounded_both_ways() {
        let mut h = NavHistory::default();
        for i in 0..250 {
            h.visit(n(&i.to_string()));
        }
        assert_eq!(h.back.len(), MAX);
        let mut count = 0;
        while step(&mut h, Dir::Back, 0, all).is_some() {
            count += 1;
        }
        assert_eq!(count, MAX);
        assert!(h.forward.len() <= MAX);
    }

    #[test]
    fn a_jump_of_k_steps_equals_k_single_steps() {
        let ids = ["a", "b", "c", "d", "e"];
        let mut one = NavHistory::default();
        let mut jump = NavHistory::default();
        visit_all(&mut one, &ids);
        visit_all(&mut jump, &ids);
        for _ in 0..3 {
            step(&mut one, Dir::Back, 0, all);
        }
        assert_eq!(step(&mut jump, Dir::Back, 2, all), Some(n("b")));
        assert_eq!(one.here(), jump.here());
        let a: Vec<_> = one.forward.iter().map(|e| e.place.clone()).collect();
        let b: Vec<_> = jump.forward.iter().map(|e| e.place.clone()).collect();
        assert_eq!(a, b);
        let a: Vec<_> = one.back.iter().map(|e| e.place.clone()).collect();
        let b: Vec<_> = jump.back.iter().map(|e| e.place.clone()).collect();
        assert_eq!(a, b);
    }

    #[test]
    fn the_list_is_nearest_first() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b", "c", "d"]);
        let l: Vec<_> = h
            .reachable(Dir::Back, all)
            .map(|(_, e)| e.place.clone())
            .collect();
        assert_eq!(l, vec![n("c"), n("b"), n("a")]);
    }

    #[test]
    fn entry_stays_small() {
        assert!(std::mem::size_of::<Entry>() <= 128);
        // 2 x 100 entries: far under 32 KB with short ids
        assert!(2 * MAX * (std::mem::size_of::<Entry>() + 24) < 32 * 1024);
    }

    #[test]
    fn web_steps_follow_the_sequence() {
        assert_eq!(web_direction(5, 3), Some(Dir::Back));
        assert_eq!(web_direction(5, 9), Some(Dir::Forward));
        assert_eq!(web_direction(5, 5), None);
        // a state older than the mirror's bound is still a Back
        assert_eq!(web_direction(500, 1), Some(Dir::Back));
    }

    #[test]
    fn hashes_hold_ids_never_titles() {
        let known = |id: &str| id == "abc";
        assert_eq!(route_from_hash("#/n/abc", known), Route::Open(n("abc")));
        assert_eq!(route_from_hash("#/n/zzz", known), Route::Missing);
        assert_eq!(route_from_hash("#/n/", known), Route::Missing);
        assert_eq!(route_from_hash("#/bogus", known), Route::Missing);
        assert_eq!(route_from_hash("", known), Route::None);
        assert_eq!(route_from_hash("#/graph", known), Route::Open(Place::Graph));
        // the Proposed view is gone: its old address shows the tensions
        assert_eq!(
            route_from_hash("#/graph/proposed", known),
            Route::Open(Place::Tensions)
        );
        assert_eq!(hash_for(&n("abc"), "general"), "#/n/abc");
        assert_eq!(hash_for(&Place::Settings, "general"), "#/settings/general");
        assert_eq!(hash_for(&Place::Trash, "general"), "#/trash");
    }

    fn graph_pos(focus: Option<&str>) -> Pos {
        Pos::Graph {
            focus: focus.map(str::to_string),
            cam: Some([1.5, -2., 3.25]),
            mode: 3,
            mask: 0b101,
            edge: None,
        }
    }

    /// Spec 12.1 (8): focus and camera are position, not moves; Back into the Graph restores them.
    #[test]
    fn the_graph_keeps_its_focus_and_camera() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.visit(Place::Graph);
        // focusing, panning: the position of the entry, never an entry of their own
        h.set_pos(Some(graph_pos(Some("a"))));
        h.visit(n("b")); // opened a note from the Graph
        assert_eq!(h.back.len(), 2);
        let to = h.target(Dir::Back, 0, all).unwrap();
        assert_eq!(to, Place::Graph);
        assert_eq!(h.visit(to), Some(graph_pos(Some("a"))));
        assert_eq!(h.back.len(), 1);
    }

    /// The Graph's two layouts share one entry, Tensions has its own, and a popstate-style
    /// step onto the boot Default lands by step, so the no-home page must not reopen the
    /// latest note over it.
    #[test]
    fn graph_layouts_share_one_entry_and_a_seq_step_lands_by_step() {
        let mut h = NavHistory::default();
        h.visit(Place::Default);
        h.visit(n("a"));
        h.visit(Place::Graph);
        let seq = h.seq().expect("the Graph entry");
        h.visit(Place::Table);
        assert_eq!(h.seq(), Some(seq), "a layout switch took a new sequence");
        assert_eq!(h.here(), Some(&Place::Table));
        assert_eq!(
            h.peek(Dir::Back, all),
            Some(&n("a")),
            "Back stops at the layouts"
        );
        h.visit(Place::Tensions);
        assert_eq!(
            h.peek(Dir::Back, all),
            Some(&Place::Table),
            "Back from Tensions returns to the Graph as it was"
        );
        h.visit(Place::Table);
        let to = h.target_seq(1).expect("the boot entry");
        assert_eq!(to, Place::Default);
        assert_eq!(h.visit(to), None);
        assert!(
            h.landed_by_step(),
            "the seq step was not recorded as a step"
        );
        assert_eq!(h.peek(Dir::Forward, all), Some(&n("a")));
    }

    #[test]
    fn mirror_round_trips_places_and_positions() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.set_pos(Some(Pos::Text {
            scroll: Some((7, 12.5)),
            caret: Some((3, 4)),
            anchor: Some((2, 9)),
            panel: None,
        }));
        h.visit(Place::Graph);
        h.set_pos(Some(graph_pos(None)));
        h.visit(Place::Settings);
        h.visit(Place::Folder(EntryKey::new("", "f")));
        h.visit(Place::Trash);
        h.visit(Place::Default);
        let _ = step(&mut h, Dir::Back, 0, all);
        let seq = h.seq().unwrap();
        let text = h.to_mirror();
        let back = NavHistory::from_mirror(&text, seq).expect("reads back");
        assert_eq!(back.here(), h.here());
        assert_eq!(back.back, h.back);
        assert_eq!(back.forward, h.forward);
        // the next entry gets a number no entry has
        let mut back = back;
        back.visit(n("z"));
        assert!(back.seq().unwrap() > seq);
        // a reload restores the position of the place on screen once
        let mut again = NavHistory::from_mirror(&text, seq).unwrap();
        let here = again.here().cloned().unwrap();
        let got = again.visit(here.clone());
        assert_eq!(got, h.at.as_ref().and_then(|e| e.pos.clone()));
        assert_eq!(again.visit(here), None);
    }

    #[test]
    fn a_mirror_without_an_anchor_reads_the_caret_only() {
        // the shape written before selections were kept: ["t", scroll, caret]
        let text = r#"{"v":1,"next":1,"back":[],"at":[1,["n","a"],["t",null,[1,2]]],"fwd":[]}"#;
        let mut h = NavHistory::from_mirror(text, 1).expect("an older mirror reads");
        let here = h.here().cloned().expect("the place on screen");
        assert_eq!(
            h.visit(here),
            Some(Pos::Text {
                scroll: None,
                caret: Some((1, 2)),
                anchor: None,
                panel: None,
            })
        );
    }

    #[test]
    fn mirror_without_the_current_entry_or_damaged_is_none() {
        let mut h = NavHistory::default();
        visit_all(&mut h, &["a", "b"]);
        let seq = h.seq().unwrap();
        let text = h.to_mirror();
        assert!(NavHistory::from_mirror(&text, seq + 5).is_none());
        assert!(NavHistory::from_mirror("", seq).is_none());
        assert!(NavHistory::from_mirror("{\"v\":9}", seq).is_none());
        assert!(NavHistory::from_mirror("[1,2", seq).is_none());
        // too many entries for the bound
        let long: Vec<String> = (0..=MAX).map(|i| format!("[{i},[\"d\"],null]")).collect();
        let big = format!(
            "{{\"v\":1,\"next\":300,\"back\":[{}],\"at\":[999,[\"d\"],null],\"fwd\":[]}}",
            long.join(",")
        );
        assert!(NavHistory::from_mirror(&big, 999).is_none());
    }

    /// The mirror stays small: a full history in `sessionStorage` is far under its quota.
    #[test]
    fn mirror_of_a_full_history_is_small() {
        let mut h = NavHistory::default();
        for i in 0..250 {
            h.visit(n(&format!("{i:032x}")));
        }
        let text = h.to_mirror();
        assert!(text.len() < 16 * 1024, "{}", text.len());
    }

    /// QA 48 A12: an inner Settings page and the list are two addresses, so the browser's Back
    /// has a stop between a page and the place it was opened from. `#/` is the default page.
    #[test]
    fn a_settings_address_names_a_page_or_the_list() {
        use crate::settings::Page;
        // Editor and Vault and files are General groups now (ux-simplify
        // slice 10): their old addresses land on General, About stays a page.
        assert_eq!(
            super::settings_page_from_hash("#/settings/editor"),
            Some(Some(Page::General))
        );
        assert_eq!(
            super::settings_page_from_hash("#/settings/library"),
            Some(Some(Page::General))
        );
        assert_eq!(
            super::settings_page_from_hash("#/settings/about"),
            Some(Some(Page::About))
        );
        assert_eq!(
            super::settings_page_from_hash("#/settings/delu"),
            Some(Some(Page::Reader))
        );
        // The old Connections and graph address opens the page that holds it now.
        assert_eq!(
            super::settings_page_from_hash("#/settings/graph"),
            Some(Some(Page::Reader))
        );
        assert_eq!(super::settings_page_from_hash("#/settings"), Some(None));
        assert_eq!(super::settings_page_from_hash("#/settings/"), Some(None));
        assert_eq!(super::settings_page_from_hash("#/n/abc"), None);
        assert_eq!(hash_for(&Place::Settings, "general"), "#/settings/general");
        assert_eq!(hash_for(&Place::Settings, ""), "#/settings");
        assert_eq!(
            route_from_hash("#/", |_| false),
            Route::Open(Place::Default)
        );
    }

    #[test]
    fn the_lines_page_has_an_address_and_keeps_its_place_over_a_reload() {
        let key = EntryKey::new("", "a");
        let place = Place::Lines(key.clone());
        assert_eq!(hash_for(&place, ""), "#/lines/a");
        assert_eq!(
            route_from_hash("#/lines/a", |id| id == "a"),
            Route::Open(place.clone())
        );
        assert_eq!(route_from_hash("#/lines/b", |id| id == "a"), Route::Missing);
        assert!(
            !super::place_exists(&[], false, &place),
            "a gone note's page is passed over"
        );

        let mut h = NavHistory::default();
        h.visit(place.clone());
        let pos = Pos::Lines {
            scroll: -120.,
            off: 5,
        };
        h.set_pos(Some(pos.clone()));
        let seq = h.seq().expect("an entry");
        let mut back = NavHistory::from_mirror(&h.to_mirror(), seq).expect("the mirror");
        assert_eq!(back.visit(place), Some(pos));
    }

    #[test]
    fn android_back_order() {
        use BackStep::*;
        // (layer, settings page, can go back, note open)
        let table = [
            ((true, true, true, true), CloseLayer),
            ((false, true, true, true), SettingsList),
            ((false, false, true, true), History),
            ((false, false, false, true), Library),
            ((false, false, false, false), Unhandled),
        ];
        for ((l, s, b, o), want) in table {
            assert_eq!(back_step(l, s, b, o), want);
        }
    }

    #[test]
    fn back_callback_enabled_only_with_in_app_work_and_the_ime_down() {
        use super::back_callback_enabled;
        use BackStep::*;
        // (step, drag held, IME visible) -> the callback is enabled (delu 0151). The IME
        // always wins Back for itself; at the root nothing is enabled, so the system runs
        // predictive back-to-home instead of the app trapping the press.
        let table = [
            ((CloseLayer, false, false), true),
            ((CloseLayer, false, true), false),
            ((CloseLayer, true, true), false),
            ((SettingsList, false, false), true),
            ((History, false, false), true),
            ((History, false, true), false),
            ((Library, false, false), true),
            ((Library, true, false), true),
            ((Unhandled, false, false), false),
            ((Unhandled, true, false), true),
            ((Unhandled, true, true), false),
            ((Unhandled, false, true), false),
        ];
        for ((step, drag, ime), want) in table {
            assert_eq!(
                back_callback_enabled(step, drag, ime),
                want,
                "{step:?} drag={drag} ime={ime}"
            );
        }
    }

    /// The IME edge (delu 0152): with a note on screen, enablement must flip off the
    /// moment the keyboard rises and back on the moment it hides — the second Back in a
    /// quick Back, Back must land in the app (the library step), not fall through to the
    /// system. The sync that pushes these edges runs on insets changes as well as renders;
    /// this pins the decision at each edge of the transition.
    #[test]
    fn back_enablement_flips_at_the_ime_edge() {
        use super::back_callback_enabled;
        use BackStep::*;
        // Keyboard rises over a note: Back is the IME's (hide it), ours goes off.
        assert!(!back_callback_enabled(Library, false, true));
        assert!(!back_callback_enabled(CloseLayer, false, true));
        // Keyboard hides: the very next Back is ours again, at every step.
        assert!(back_callback_enabled(Library, false, false));
        assert!(back_callback_enabled(CloseLayer, false, false));
        assert!(back_callback_enabled(History, false, false));
        // And at the root the edge changes nothing: still the system's.
        assert!(!back_callback_enabled(Unhandled, false, false));
    }

    #[test]
    fn the_connections_sheet_closes_before_history_on_a_phone() {
        use super::connections_sheet_is_layer;
        // The panel is a sheet over the note only in the phone layout.
        assert!(connections_sheet_is_layer(true, true));
        assert!(!connections_sheet_is_layer(true, false));
        assert!(!connections_sheet_is_layer(false, true));
        // With the sheet open, Back closes it (CloseLayer) instead of leaving the note.
        let sheet = connections_sheet_is_layer(true, true);
        assert_eq!(back_step(sheet, false, true, true), BackStep::CloseLayer);
        // The column beside a wide note is part of the page: Back takes history.
        let column = connections_sheet_is_layer(true, false);
        assert_eq!(back_step(column, false, true, true), BackStep::History);
    }

    /// One Android system-back press, as `Workspace::android_back` dispatches the decision.
    /// The note on screen is the place on screen.
    fn android_press(h: &mut NavHistory, layer: &mut bool, settings_page: &mut bool) -> BackStep {
        let note_open = matches!(h.here(), Some(Place::Note(_)));
        let step = back_step(*layer, *settings_page, h.can_go(Dir::Back), note_open);
        match step {
            BackStep::CloseLayer => *layer = false,
            BackStep::SettingsList => *settings_page = false,
            BackStep::History => {
                let place = h
                    .target(Dir::Back, 0, |_| true)
                    .expect("the decision promised a place");
                h.visit(place);
            }
            BackStep::Library => {
                h.step_back_without_entry(Place::Default);
                h.visit(Place::Default);
            }
            BackStep::Unhandled => {}
        }
        step
    }

    /// Spec 6.3 case 5 then 6: from a note whose history is empty, Back goes to the library as a
    /// step, not a move. The back stack stays empty (the bug: the move put the note on it, and
    /// the next Back came back), Forward holds the note, and the next press is unhandled, so the
    /// system sends the app to the launcher.
    #[test]
    fn android_back_out_of_a_note_with_nothing_behind_ends_in_leave() {
        let mut h = NavHistory::default();
        h.visit(n("a"));
        assert!(!h.can_go(Dir::Back));
        assert_eq!(
            back_step(false, false, h.can_go(Dir::Back), true),
            BackStep::Library
        );
        h.step_back_without_entry(Place::Default);
        h.visit(Place::Default); // what `nav_here` does after the view changes
        assert_eq!(h.here(), Some(&Place::Default));
        assert!(!h.can_go(Dir::Back), "Back grew the back stack");
        assert_eq!(
            h.peek(Dir::Forward, |_| true),
            Some(&n("a")),
            "Forward returns to the note"
        );
        assert_eq!(
            back_step(false, false, h.can_go(Dir::Back), false),
            BackStep::Unhandled,
            "nothing is left: the system leaves"
        );
    }

    /// The same, from any history: repeated Back never adds a back entry and always ends in
    /// "leave" within the entries it started with (one step each, then the note's library step
    /// and the unhandled press).
    #[test]
    fn repeated_android_back_never_grows_the_back_stack_and_ends_in_leave() {
        let cases: Vec<Vec<Place>> = vec![
            vec![],
            vec![n("a")],
            vec![Place::Default, n("a")],
            vec![Place::Default, n("a"), n("b"), n("c")],
            vec![n("a"), Place::Default, n("b")],
        ];
        for places in &cases {
            let mut h = NavHistory::default();
            for p in places {
                h.visit(p.clone());
            }
            let (mut layer, mut settings_page) = (false, false);
            let start = h.back.len();
            let mut presses = 0;
            loop {
                let step = android_press(&mut h, &mut layer, &mut settings_page);
                presses += 1;
                assert!(
                    h.back.len() <= start,
                    "{places:?}: press {presses} grew the back stack from {start}"
                );
                if step == BackStep::Unhandled {
                    break;
                }
                assert!(
                    presses <= start + 2,
                    "{places:?}: no leave after {presses} presses"
                );
            }
            // one history step each, then the library step and the unhandled press at most
            assert!(
                presses <= start + 2,
                "{places:?}: {presses} presses for {start} entries"
            );
        }
    }
}
