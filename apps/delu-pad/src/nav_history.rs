//! Navigation history: the places a window has shown, in order, like a
//! browser's. One history per window, [`MAX`] entries each way, ids and
//! positions only (never titles, never on disk). Spec: docs/spec/specs/navigation.md.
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
//!
//! This part is pure (no GPUI), so it also builds for the web and is unit-tested.

use crate::app::Workspace;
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

/// What the main pane shows. Ids only: titles are looked up live, so a rename shows the new name.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Place {
    Note(String),
    Folder(String),
    /// The default page ("Notes").
    Default,
    Graph,
    Trash,
    /// All of Settings is one place; the page is the window's, so Forward reopens the page left.
    Settings,
}

/// Where you were in a place.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Pos {
    /// A note: the top row and how far into it, and the caret as (text unit, offset). Unit
    /// indexes, not block ids: ids are new on every load.
    Text {
        scroll: Option<(u32, f32)>,
        caret: Option<(u32, u32)>,
    },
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

    /// The sequence number of the entry on screen.
    pub fn seq(&self) -> Option<u64> {
        self.at.as_ref().map(|e| e.seq)
    }

    /// The position of the place on screen, stored as it is left.
    pub fn set_pos(&mut self, pos: Option<Pos>) {
        if let Some(at) = &mut self.at {
            at.pos = pos;
        }
    }

    /// `place` is on screen now. After a step to it: that step, and the position to
    /// restore. Else a move, which drops what was ahead; the same place again adds nothing.
    pub fn visit(&mut self, place: Place) -> Option<Pos> {
        self.moved = false;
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
            let pos = reached.as_ref().and_then(|e| e.pos);
            self.at = reached.or(Some(Entry {
                seq: self.take_seq(),
                place,
                pos: None,
            }));
            return pos;
        }
        if self.at.as_ref().is_some_and(|e| e.place == place) {
            return None;
        }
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

    fn take_seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// The entries a step in `dir` can reach, nearest first, as (steps, entry). Entries
    /// gone (`exists`) and ones that would land where you are are skipped, but kept:
    /// a restored note comes back.
    pub fn reachable<'a>(
        &'a self,
        dir: Dir,
        exists: impl Fn(&Place) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, &'a Entry)> + 'a {
        let here = self.here().cloned();
        self.stack(dir)
            .iter()
            .rev()
            .enumerate()
            .filter(move |(_, e)| Some(&e.place) != here.as_ref() && exists(&e.place))
            .map(|(i, e)| (i + 1, e))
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
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// The steps from here to the `n`th reachable entry (what the browser's `history.go` takes).
    pub fn steps(&self, dir: Dir, n: usize, exists: impl Fn(&Place) -> bool) -> Option<usize> {
        self.reachable(dir, exists).nth(n).map(|(s, _)| s)
    }

    /// A step to the entry with sequence number `seq` (the browser's `popstate`), wherever it is
    /// and whatever it holds. `None` when it is older than the mirror.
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
    pub fn cancel_step(&mut self) {
        self.going = None;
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

/// What the browser's `popstate` means: the direction to the entry with sequence
/// number `to` from the one on screen. `None` when it is the same one.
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
pub enum Route {
    Open(Place),
    /// The default page, with the toast "That note isn't in this library."
    Missing,
    /// No route: nothing to do.
    None,
}

pub fn route_from_hash(hash: &str, known: impl Fn(&str) -> bool) -> Route {
    let h = hash.trim_start_matches('#');
    if h.is_empty() {
        return Route::None;
    }
    let mut parts = h.trim_start_matches('/').splitn(2, '/');
    match (parts.next(), parts.next()) {
        (Some("n"), Some(id)) if !id.is_empty() && known(id) => {
            Route::Open(Place::Note(id.to_string()))
        }
        (Some("f"), Some(id)) if !id.is_empty() && known(id) => {
            Route::Open(Place::Folder(id.to_string()))
        }
        (Some("n" | "f"), _) => Route::Missing,
        (Some("graph"), _) => Route::Open(Place::Graph),
        (Some("trash"), None) => Route::Open(Place::Trash),
        (Some("settings"), _) => Route::Open(Place::Settings),
        (Some("today" | "inbox" | "unfiled" | "pinned"), None) => Route::Open(Place::Default),
        _ => Route::Missing,
    }
}

/// The hash for a place: ids only, never a title or a path (spec 8.2; privacy article 6).
pub fn hash_for(place: &Place, settings_page: &str) -> String {
    match place {
        Place::Note(id) => format!("#/n/{id}"),
        Place::Folder(id) => format!("#/f/{id}"),
        Place::Default => "#/".to_string(),
        Place::Graph => "#/graph".to_string(),
        Place::Trash => "#/trash".to_string(),
        Place::Settings => format!("#/settings/{settings_page}"),
    }
}

/// What Android's system back does, in order (spec 6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

impl Workspace {
    /// Whether `p` is still there to open: a note that is a note, a folder that is a folder.
    pub(crate) fn nav_exists(&self, p: &Place) -> bool {
        match p {
            Place::Note(id) => self
                .entries
                .iter()
                .any(|e| e.id == *id && e.meta.folder.is_none()),
            Place::Folder(id) => self
                .entries
                .iter()
                .any(|e| e.id == *id && e.meta.folder.is_some()),
            _ => true,
        }
    }

    /// What the main pane shows now.
    fn nav_place(&self) -> Option<Place> {
        use crate::app::View;
        match self.view {
            View::Doc => self.current.clone().map(Place::Note),
            View::Folder => self.folder_current.clone().map(Place::Folder),
            View::Default => Some(Place::Default),
            View::Trash => Some(Place::Trash),
            View::Settings => Some(Place::Settings),
            View::Graph => Some(Place::Graph),
        }
    }

    /// The window shows `nav_place`: record the move, or finish a step and restore where
    /// it was left (scroll on the first frame, caret where it was). Restoring records nothing.
    pub(crate) fn nav_here(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.nav_place() else {
            return;
        };
        let restore = self.nav.visit(place.clone());
        #[cfg(target_family = "wasm")]
        self.web_mirror(&place);
        if let (Some(Pos::Text { scroll, caret }), Place::Note(id)) = (restore, &place)
            && self.current.as_deref() == Some(id)
            && let Some(editor) = self.editor.clone()
        {
            editor.update(cx, |e, cx| {
                e.restore_top = scroll.map(|(i, y)| (i as usize, y));
                if let Some((unit, offset)) = caret
                    && let Some(u) = e.core.units().get(unit as usize).copied()
                {
                    let at = (offset as usize).min(e.core.len_of(u.id));
                    e.core.sel = delu_doc::editor::core::Selection::caret(
                        delu_doc::editor::core::Pos::new(u.id, at),
                    );
                }
                cx.notify();
            });
        }
    }

    /// Before a note is left: its scroll and caret go on its history entry.
    pub(crate) fn nav_capture(&mut self, cx: &App) {
        let Some(editor) = self
            .editor
            .as_ref()
            .filter(|_| self.view == crate::app::View::Doc)
        else {
            return;
        };
        if self.nav.here() != self.current.clone().map(Place::Note).as_ref() {
            return;
        }
        let e = editor.read(cx);
        let scroll = e.scroll_top().map(|(i, y)| (i as u32, y));
        let head = e.core.sel.head;
        let caret = e
            .core
            .units()
            .iter()
            .position(|u| u.id == head.block)
            .map(|i| (i as u32, head.offset as u32));
        self.nav.set_pos(Some(Pos::Text { scroll, caret }));
    }

    /// Whether Back leads off a full-page view with nothing before it: to the default page, so the
    /// arrow is never greyed in Settings, the Graph and Trash (owner, 4 Dec 2026).
    fn nav_full_page(&self) -> bool {
        use crate::app::View;
        matches!(self.view, View::Settings | View::Graph | View::Trash)
    }

    /// Where a step in `dir` goes, if anywhere.
    pub(crate) fn nav_dest(&self, dir: Dir) -> Option<Place> {
        self.nav
            .peek(dir, |p| self.nav_exists(p))
            .cloned()
            .or_else(|| (dir == Dir::Back && self.nav_full_page()).then_some(Place::Default))
    }

    /// The name of a place, as the sidebar names it; looked up now.
    pub(crate) fn place_title(&self, p: &Place) -> String {
        use crate::settings::display_title;
        match p {
            Place::Note(id) | Place::Folder(id) => self
                .entries
                .iter()
                .find(|e| e.id == *id)
                .map(|e| display_title(&e.title))
                .unwrap_or_default(),
            Place::Default => "Notes".into(),
            Place::Graph => "Graph".into(),
            Place::Trash => "Trash".into(),
            Place::Settings => "Settings".into(),
        }
    }

    /// The name on the Settings exit row and the phone chevron: where Back goes.
    pub(crate) fn back_name(&self) -> String {
        self.nav_dest(Dir::Back)
            .map(|p| self.place_title(&p))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Notes".into())
    }

    /// 后退 / 前进.
    pub(crate) fn go(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        self.go_nth(dir, 0, window, cx);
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
        let entries = &self.entries;
        let exists = |p: &Place| match p {
            Place::Note(id) => entries
                .iter()
                .any(|e| e.id == *id && e.meta.folder.is_none()),
            Place::Folder(id) => entries
                .iter()
                .any(|e| e.id == *id && e.meta.folder.is_some()),
            _ => true,
        };
        let target = self.nav.target(dir, n, exists);
        // the browser's history is the stack on the web: it steps, popstate tells the app
        #[cfg(target_family = "wasm")]
        if target.is_some() {
            let steps = self.nav.steps(dir, n, |p| self.nav_exists(p)).unwrap_or(1) as i32;
            self.nav.cancel_step();
            crate::web::nav::go(if dir == Dir::Back { -steps } else { steps });
            return;
        }
        let place = match target {
            Some(p) => p,
            None if dir == Dir::Back && n == 0 && self.nav_full_page() => Place::Default,
            None => return,
        };
        self.open_place(place, window, cx);
    }

    /// Shows `place`.
    fn open_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        window.set_back_enabled(true);
        match place {
            Place::Note(id) | Place::Folder(id) => self.open(&id, window, cx),
            Place::Default => self.show_view(crate::app::View::Default, cx),
            Place::Graph => self.show_view(crate::app::View::Graph, cx),
            Place::Trash => self.show_view(crate::app::View::Trash, cx),
            Place::Settings => self.show_view(crate::app::View::Settings, cx),
        }
    }
}

/// The settings page in an address: an id of the page, never text of the user's.
#[cfg(target_family = "wasm")]
fn settings_slug(p: crate::settings::Page) -> &'static str {
    use crate::settings::Page;
    match p {
        Page::General => "general",
        Page::Editor => "editor",
        Page::Appearance => "appearance",
        Page::Reader => "delu",
        Page::Graph => "graph",
        Page::Voice => "voice",
        Page::Shortcuts => "shortcuts",
        Page::Library => "library",
        Page::About => "about",
    }
}

#[cfg(target_family = "wasm")]
impl Workspace {
    /// A move is a new browser history entry; the first place of the window, and a place opened
    /// from the address, replace the entry the page loaded with (spec 8.3).
    fn web_mirror(&mut self, place: &Place) {
        let Some(seq) = self.nav.seq() else { return };
        let hash = hash_for(place, settings_slug(self.settings_page));
        if std::mem::take(&mut self.web_replace) || seq == 1 {
            crate::web::nav::replace(seq, &hash);
        } else if self.nav.moved() {
            crate::web::nav::push(seq, &hash);
        }
    }

    /// The address names a place the library does not have: the default page and one toast.
    fn web_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.web_replace = true;
        self.open_place(Place::Default, window, cx);
        self.show_toast_kind(
            crate::ui::ToastKind::Info,
            "That note isn't in this library.",
            cx,
        );
    }

    /// `popstate`: the browser stepped. Our entries carry a sequence number; one older than the
    /// mirror, or an address typed by hand, is read from the hash.
    fn web_popstate(
        &mut self,
        seq: Option<u64>,
        hash: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(place) = seq.and_then(|s| self.nav.target_seq(s)) {
            self.open_place(place, window, cx);
            return;
        }
        let entries = &self.entries;
        let route = route_from_hash(hash, |id| entries.iter().any(|e| e.id == id));
        match route {
            Route::Open(p) => {
                self.web_replace = true;
                self.open_place(p, window, cx);
            }
            Route::Missing => self.web_missing(window, cx),
            Route::None => {}
        }
    }

    /// Listens for `popstate` and opens the place the address names.
    pub(crate) fn web_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let handle = window.window_handle();
        let mut app = cx.to_async();
        crate::web::nav::listen(move |seq, hash| {
            let me = me.clone();
            let _ = app.update_window(handle, move |_, window, cx| {
                let _ = me.update(cx, |w, cx| w.web_popstate(seq, &hash, window, cx));
            });
        });
        let hash = crate::web::nav::hash();
        if !hash.is_empty() {
            self.web_popstate(None, &hash, window, cx);
        }
    }
}

#[cfg(target_os = "android")]
impl Workspace {
    /// The system back action: one pure decision (`back_step`), then the step.
    pub(crate) fn android_back_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let handle = window.window_handle();
        let app = cx.to_async();
        window.set_back_handler(move || {
            let me = me.clone();
            let _ = app.update_window(handle, move |_, window, cx| {
                let _ = me.update(cx, |w, cx| w.android_back(window, cx));
            });
        });
    }

    fn android_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layer = self.nav_menu.is_some()
            || self.search_open
            || self.doc_menu
            || self.mode_menu
            || self.mobile.drawer
            || self.confirm.is_some();
        let note = self.view == crate::app::View::Doc;
        match back_step(layer, false, self.nav_dest(Dir::Back).is_some(), note) {
            BackStep::CloseLayer => {
                self.nav_menu = None;
                self.doc_menu = false;
                self.mode_menu = false;
                self.mobile.drawer = false;
                if self.search_open {
                    self.close_search(window, cx);
                }
                if self.confirm.is_some() {
                    self.confirm = None;
                }
                cx.notify();
            }
            BackStep::History | BackStep::SettingsList => self.go(Dir::Back, window, cx),
            // case 6 comes next: in the library the system takes the app to the background
            BackStep::Library => {
                self.show_view(crate::app::View::Default, cx);
                window.set_back_enabled(false);
            }
            BackStep::Unhandled => window.set_back_enabled(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BackStep, Dir, Entry, MAX, NavHistory, Place, Pos, Route, back_step, hash_for,
        route_from_hash, web_direction,
    };

    fn all(_: &Place) -> bool {
        true
    }
    fn n(id: &str) -> Place {
        Place::Note(id.to_string())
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
        };
        let p2 = Pos::Text {
            scroll: Some((1, 0.5)),
            caret: None,
        };
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.set_pos(Some(p1));
        h.visit(n("b"));
        h.set_pos(Some(p2));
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
        };
        let mut h = NavHistory::default();
        h.visit(n("a"));
        h.set_pos(Some(p));
        h.visit(n("b"));
        h.set_pos(Some(Pos::Text {
            scroll: None,
            caret: Some((0, 5)),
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
                caret: Some((0, 5))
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
        assert_eq!(hash_for(&n("abc"), "general"), "#/n/abc");
        assert_eq!(hash_for(&Place::Settings, "general"), "#/settings/general");
        assert_eq!(hash_for(&Place::Trash, "general"), "#/trash");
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
}
