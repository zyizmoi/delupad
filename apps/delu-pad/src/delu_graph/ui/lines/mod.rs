//! The lines page: a note with its connected notes beside it, and a line from the words of one to
//! the words of the other for every relation. A place of its own in the history.
//!
//! Nothing is read, laid out or kept for it until it opens; all of it goes with [`Page`]. It draws
//! only when something changes: at rest it asks for no frame.

mod content;
mod curve;
mod grow;
mod plan;
mod text;
mod turn;
mod view;

use std::collections::HashMap;
use std::rc::Rc;

use delu_graph::NoteKey;
use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::atoms::{btn, c, icon_btn};
use super::page::chips_h;
use super::panel::entry_by_rel;
use super::scene::{Filter, card_bits, hidden_words, word_filter};
use crate::app::{View, Workspace};
use crate::delu_theme::Token;
use crate::design::motion;
use crate::nav_history::{Dir, Place, Pos};
use crate::settings::display_title;
use crate::store::{Entry, EntryKey};
use content::{Content, Face};
use grow::{Found, Grow};
use turn::Going;
pub(crate) use turn::Turn;
use view::{Laid, Shown, Under};

/// What is pointed at: lines of the page, and the one line to the whole list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Hot {
    lines: Vec<usize>,
    list: bool,
}

impl Hot {
    fn on(&self) -> bool {
        self.list || !self.lines.is_empty()
    }
}

/// The page as it stands; dropped when it is left.
pub(crate) struct Page {
    pub(crate) held: EntryKey,
    pub(crate) scroll: ScrollHandle,
    /// The kinds switched off, a bit each ([`Filter::bit`]).
    pub(crate) off: u16,
    /// Just opened, not come back to: what starts switched off is still to be chosen.
    fresh: bool,
    /// The held note's library was asked for its graph.
    asked: bool,
    /// The Graph was being made or brought up to date when the page was read: it is read once more
    /// after.
    early: bool,
    /// The Graph has been asked to give its notes their places.
    placed: bool,
    /// Every kind the note has, and how many lines of it.
    kinds: Vec<(Filter, usize)>,
    /// What is on the page; none until it is read, and after a kind is switched.
    content: Option<Rc<Content>>,
    laid: Option<Rc<Laid>>,
    shown: Rc<Shown>,
    hot: Hot,
    /// The held note's focus, then each note's.
    keys: Vec<FocusHandle>,
    /// The note the page last scrolled to because the keyboard went there.
    followed: Option<usize>,
    /// The pane in the window.
    pane: Bounds<Pixels>,
    bar: Rc<crate::design::ScrollBar>,
    /// Opened from a card on the folder page: it grows out of the cards there and goes back
    /// into them. A page that is come back to has none.
    grow: Option<Grow>,
}

impl Page {
    fn new(held: EntryKey) -> Self {
        Self {
            held,
            scroll: ScrollHandle::new(),
            off: 0,
            fresh: true,
            asked: false,
            early: false,
            placed: false,
            kinds: Vec::new(),
            content: None,
            laid: None,
            shown: Rc::default(),
            hot: Hot::default(),
            keys: Vec::new(),
            followed: None,
            pane: Bounds::default(),
            bar: Rc::default(),
            grow: None,
        }
    }

    /// Something else is shown from now on: read again when next drawn.
    fn again(&mut self) {
        self.content = None;
        self.laid = None;
        self.hot = Hot::default();
    }
}

impl Workspace {
    /// Shows the lines page of the note `held`: a place of its own in the history.
    pub(crate) fn lines_open(&mut self, held: &EntryKey, cx: &mut Context<Self>) {
        // from one such page to another, `show_view` sees no view change to capture
        if self.view == View::Lines {
            self.nav_capture(cx);
        }
        // a phone's drawer, where the sidebar's menu is, never stays over the page
        if self.mobile.drawer {
            self.mobile.drawer = false;
            self.mobile.notify_layer(cx);
        }
        self.graph_push_outside(cx);
        let mut page = Page::new(held.clone());
        if self.view == View::Folder && self.lines_has_card(held) && motion::animating() {
            page.grow = Some(Grow::new(!motion::playful()));
        }
        // turned round on its way to the Graph, the page is still there
        let kept =
            self.lines_comes_back(held, cx) && self.lines.as_ref().is_some_and(|p| p.held == *held);
        if !kept {
            self.lines = Some(page);
        }
        self.show_view(View::Lines, cx);
    }

    /// Whether the folder page has a card of the note `held`, as it was last drawn.
    fn lines_has_card(&self, held: &EntryKey) -> bool {
        let row = self.row_of_key(held);
        self.folder_page.grid
            && self
                .folder_page_key()
                .is_some_and(|k| k.folder() == row.folder())
            && self.folder_page.folders.card_bounds(row.id()).is_some()
    }

    /// The page comes back from the Graph it was shown in: they turn into each other again. False
    /// when it is a plain change.
    fn lines_comes_back(&mut self, held: &EntryKey, cx: &App) -> bool {
        let rel = self.entry_at(held).map(|e| e.meta.rel.clone());
        let placed = self.graph.read(cx).placed();
        let same = self.view == View::Graph
            && self.gx.mode == super::Mode::Graph
            && rel.is_some()
            && rel == self.gx.from_lines
            && rel == self.gx.selected
            && self.gx.size.get()[0] > 0.
            && motion::animating();
        if same {
            match &mut self.lines_turn {
                Some(turn) if turn.held == *held => turn.aim(false),
                turn => {
                    let plain = !motion::playful() || !placed;
                    *turn = Some(Turn::to_page(held.clone(), plain));
                }
            }
        }
        same
    }

    /// The way from the page to the Graph, which is about to show the note at `rel`. None for a plain
    /// change: with motion off, and when the Graph has no such note to show.
    fn lines_goes(&mut self, rel: &str, cx: &mut Context<Self>) -> Option<Turn> {
        let held = self.lines.as_ref()?.held.clone();
        let turn = self.lines_turn.take();
        if !motion::animating() {
            return None;
        }
        if let Some(mut turn) = turn.filter(|t| t.held == held && t.from.is_some()) {
            turn.aim(true);
            return Some(turn);
        }
        // the notes travel to where they will stay, or not at all: until then one fades into the other
        let placed = self.graph.read(cx).placed();
        if placed && self.gx.dirty {
            // nobody sees the Graph now: its notes do not set out from their old places
            self.gx.scene = None;
        }
        let scene = self.gx_scene(cx)?;
        if scene.connected() == 0 || !scene.by_path.contains_key(rel) {
            return None;
        }
        let from = self.lines.as_ref()?.stands()?;
        Some(Turn::to_graph(held, !motion::playful() || !placed, from))
    }

    /// One frame of the way between the page and the Graph, before either is drawn.
    pub(crate) fn lines_turn_frame(&mut self, window: &mut Window) {
        let Some(turn) = &mut self.lines_turn else {
            return;
        };
        let here = match self.view {
            View::Lines => !turn.graph(),
            View::Graph => turn.graph() && self.gx.mode == super::Mode::Graph,
            _ => false,
        };
        if here && turn.step(crate::clock::now(), window.viewport_size()) {
            window.request_animation_frame();
        } else {
            self.lines_turn = None;
        }
    }

    /// What stands round the Graph comes and goes as the page turns into it.
    pub(crate) fn lines_fade(&self, el: AnyElement) -> AnyElement {
        match &self.lines_turn {
            Some(turn) => motion::inert(el).seen(turn.graph_seen()).into_any_element(),
            None => el,
        }
    }

    /// The page's words over the Graph it turns into, while they are seen.
    pub(crate) fn lines_over(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let turn = self.lines_turn.as_ref().filter(|t| t.words() > 0.)?;
        debug_assert!(turn.graph());
        let pane = self.lines.as_ref()?.pane;
        Some(
            Self::lines_canvas(Some(pane), cx)
                .absolute()
                .inset_0()
                .into_any_element(),
        )
    }

    /// The page's notes and lines, laid out for `pane`, or for the room this has.
    fn lines_canvas(
        pane: Option<Bounds<Pixels>>,
        cx: &Context<Self>,
    ) -> Canvas<Option<AnyElement>> {
        let ws = cx.entity();
        canvas(
            move |b, window, cx| {
                let b = pane.unwrap_or(b);
                let mut el = ws.update(cx, |w, cx| w.lines_stage(b, window, cx))?;
                el.prepaint_as_root(b.origin, b.size.into(), window, cx);
                Some(el)
            },
            |_, el, window, cx| {
                if let Some(mut el) = el {
                    el.paint(window, cx);
                }
            },
        )
    }

    /// The Graph where it was, under the page that comes back.
    fn lines_graph(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let [x, y] = self.gx.origin.get().map(px);
        let [w, h] = self.gx.size.get().map(px);
        let graph = self.gx_canvas(cx);
        canvas(
            move |_, window, cx| {
                let graph = div().size_full().flex().child(graph);
                let mut el = motion::inert(graph).into_any_element();
                el.prepaint_as_root(point(x, y), size(w, h).into(), window, cx);
                el
            },
            |_, mut el, window, cx| el.paint(window, cx),
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// Where the Graph has the page's notes, while they travel.
    fn lines_going(&self, at: Point<Pixels>) -> Option<Going> {
        let t = self.lines_turn.as_ref()?.way()?;
        let content = self.lines.as_ref()?.content.as_ref()?;
        let (from, size) = (self.gx.origin.get(), self.gx.size.get());
        let dot = |key: &NoteKey| {
            let (scene, cam) = (self.gx.scene.as_ref()?, self.gx.cam.get()?);
            let i = *scene.by_path.get(key.as_str())?;
            Some(cam.to_screen(scene.pos(i as usize), size))
        };
        Some(Going {
            t,
            off: [f32::from(at.x) - from[0], f32::from(at.y) - from[1]],
            tall: size[1],
            dots: std::iter::once(&content.held)
                .chain(&content.notes)
                .map(|n| dot(&n.key))
                .collect(),
        })
    }

    /// Back from the page to the folder that has its note's card: its sheets go into their cards first,
    /// and the step follows. So does a page that was come back to, from the Graph or from a note: the
    /// cards are measured as the folder is drawn now. False when there is nothing to show, or the way
    /// back is asked for again.
    pub(crate) fn lines_shut(&mut self, cx: &mut Context<Self>) -> bool {
        let home = match self.nav_dest(Dir::Back) {
            Some(Place::Folder(k)) => self.folder_current.as_deref() == Some(k.id()),
            _ => false,
        };
        if self.view != View::Lines || !home || self.lines_turn.is_some() || !motion::animating() {
            return false;
        }
        let card = self
            .lines
            .as_ref()
            .is_some_and(|p| self.lines_has_card(&p.held));
        let Some(page) = &mut self.lines else {
            return false;
        };
        if page.grow.is_none() && page.content.is_some() && card {
            page.grow = Some(Grow::open(!motion::playful()));
        }
        let goes = page.grow.as_mut().is_some_and(Grow::shut);
        if goes {
            page.hot = Hot::default();
            cx.notify();
        }
        goes
    }

    /// Whether the card of `e` is a sheet of the page just now.
    pub(crate) fn lines_took(&self, row: &EntryKey) -> bool {
        let grow = self.lines.as_ref().and_then(|p| p.grow.as_ref());
        grow.is_some_and(|g| g.took(row))
    }

    /// One frame of the way out of the cards or back into them.
    fn lines_grow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = crate::clock::now();
        let Some(page) = &self.lines else { return };
        let rows = match (&page.grow, &page.content) {
            (Some(grow), Some(content)) if grow.read => {
                let top = page.held.folder();
                let row = |key: &NoteKey| {
                    let e = entry_by_rel(&self.entries, Some(top), key.as_str())?;
                    Some(self.row_of_key(&e.key()))
                };
                let all = std::iter::once(&content.held).chain(&content.notes);
                Some(all.map(|n| row(&n.key)).collect())
            }
            _ => None,
        };
        let Some(page) = &mut self.lines else { return };
        let read = page.content.is_some();
        let Some(grow) = &mut page.grow else { return };
        if !read {
            if grow.waits(now) {
                window.request_animation_frame();
            } else {
                page.grow = None;
            }
            return;
        }
        if let Some(rows) = rows {
            grow.fit(rows);
        }
        if grow.step(now) {
            window.request_animation_frame();
            if grow.left() {
                cx.defer_in(window, |w, window, cx| w.go_nth(Dir::Back, 0, window, cx));
            }
        }
    }

    /// Where the notes of the page stand on the folder page under it.
    fn lines_cards(&self) -> Vec<Option<Found>> {
        let grow = self.lines.as_ref().and_then(|p| p.grow.as_ref());
        let Some(grow) = grow.filter(|g| g.flight().is_some()) else {
            return Vec::new();
        };
        let at = |id: &str| self.folder_page.folders.card_bounds(id);
        let find = |row: &EntryKey| {
            if let Some((bounds, e)) = at(row.id()).zip(self.entry_at(row)) {
                let title = Some(self.card_title(e, bounds.size.width.into()));
                return Some(Found { bounds, title });
            }
            let above = self.ancestors_at(row);
            let bounds = above.iter().rev().find_map(|f| at(&f.id))?;
            Some(Found {
                bounds,
                title: None,
            })
        };
        grow.rows.iter().map(|r| find(r.as_ref()?)).collect()
    }

    /// The words that stood on the card of the `i`th sheet, the held note's first.
    fn lines_card_words(&self, i: usize, size: (f32, f32), window: &Window) -> Option<Div> {
        let grow = self.lines.as_ref()?.grow.as_ref()?;
        let e = self.entry_at(grow.rows.get(i)?.as_ref()?)?;
        Some(self.card_text(e, size, window))
    }

    /// Where the page was left, for its history entry.
    pub(crate) fn lines_pos(&self) -> Option<Pos> {
        self.lines.as_ref().map(|p| Pos::Lines {
            scroll: f32::from(p.scroll.offset().y),
            off: p.off,
        })
    }

    /// The page as it was left.
    pub(crate) fn lines_restore(&mut self, scroll: f32, off: u16, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.lines {
            page.off = off;
            page.fresh = false;
            page.again();
            page.scroll.set_offset(point(px(0.), px(scroll)));
            cx.notify();
        }
    }

    /// The Graph and the reader turn to the held note's library, as they do when a note of it
    /// opens. A note of another library that is still open behind the page goes.
    fn lines_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(top) = self.lines.as_ref().map(|p| p.held.folder().to_owned()) else {
            return;
        };
        if self.working_top().as_ref() != Some(&top) {
            self.reader_submit_editing(cx);
            self.leave_note(window, cx);
            self.store.set_active_top(&top);
        }
        self.graph_open(cx);
        self.graph_push_annotations(cx);
        self.graph.update(cx, |g, cx| g.ensure_fresh(cx));
        cx.notify();
    }

    /// The Graph gives its notes their places while the page is looked at, once the page is at rest:
    /// "Show in graph" then has places to travel to.
    fn lines_place(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.lines else { return };
        let busy =
            page.content.is_none() || page.early || page.grow.as_ref().is_some_and(Grow::moving);
        if busy || std::mem::replace(&mut page.placed, true) {
            return;
        }
        cx.defer_in(window, |w, _, cx| w.graph.update(cx, |g, cx| g.place(cx)));
    }

    /// What the library says of the note at `rel`: beside a note of another folder, its folder too.
    fn lines_face(&self, top: &str, rel: &str, beside: Option<&Entry>) -> Face {
        let text = self.reader.bridge.as_ref().and_then(|b| b.note_text(rel));
        let Some(e) = entry_by_rel(&self.entries, Some(top), rel) else {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            return Face {
                title: name.trim_end_matches(".md").to_owned(),
                foot: String::new(),
                text,
            };
        };
        let when = crate::ui::when(e.meta.modified);
        let elsewhere = beside.is_some_and(|b| b.meta.parent != e.meta.parent);
        let foot = if elsewhere {
            // the main folder is named only where there is more than one
            let several = self.store.shown_tops().len() > 1;
            let mut path: Vec<String> = self
                .ancestors_at(&e.key())
                .into_iter()
                .filter(|f| several || crate::shared_store::top_of_row(&f.id).is_none())
                .map(|f| display_title(&f.title))
                .collect();
            if path.is_empty() {
                path.push(self.folder_name(top));
            }
            format!("{} \u{b7} {when}", path.join("/"))
        } else {
            when
        };
        Face {
            title: display_title(&e.title),
            foot,
            text,
        }
    }

    /// Whether the Graph is still being brought up to date. Just after a start it does not know the
    /// open tensions yet.
    fn lines_early(&self, cx: &App) -> bool {
        use crate::delu_graph::model::Phase;
        matches!(self.graph.read(cx).status().phase, Phase::Building { .. })
    }

    /// Reads the page: the notes and lines of the kinds that are on. It stays so then, whatever
    /// changes in the library. While the Graph has not been built yet the note is alone.
    fn lines_read(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.lines else { return };
        let (off, fresh, top) = (page.off, page.fresh, page.held.folder().to_owned());
        let Some(held) = self.entry_at(&page.held).cloned() else {
            return;
        };
        let Ok(me) = NoteKey::new(&held.meta.rel) else {
            return;
        };
        let cards = self.gx_cards(me.as_str(), cx);
        let mut texts: HashMap<NoteKey, String> = HashMap::new();
        if let Some(b) = &self.reader.bridge {
            for key in cards.iter().map(|k| k.other()).chain([&me]) {
                if let Some(text) = b.note_text(key.as_str()) {
                    texts.insert(key.clone(), text);
                }
            }
        }
        let others: Vec<NoteKey> = cards.iter().map(|k| k.other().clone()).collect();
        let fallback = |key: &NoteKey| {
            cards
                .iter()
                .find(|k| k.other() == key)
                .map_or(Filter::Links, |k| word_filter(k.word()))
        };
        let graph = self.graph.read(cx);
        let known = graph.note_lines(&me, &others, &texts, &|_| true);
        let early = known.is_none() || self.lines_early(cx);
        // what starts switched off is chosen from the kinds it has
        let unread = known.is_none();
        let alone = || delu_graph::NoteLines {
            held: me.clone(),
            cards: Vec::new(),
            rows: Vec::new(),
        };
        let all = known.unwrap_or_else(alone);
        let kinds = content::count(&all, &fallback);
        let off = if fresh {
            content::off_at_first(&kinds)
        } else {
            off
        };
        let on: Vec<NoteKey> = all
            .cards
            .iter()
            .chain(&all.rows)
            .filter(|n| {
                if n.lines.is_empty() {
                    off & fallback(&n.note).bit() == 0
                } else {
                    n.lines.iter().any(|l| content::shown(l.ty, off))
                }
            })
            .map(|n| n.note.clone())
            .collect();
        let lines = graph
            .note_lines(&me, &on, &texts, &|e| content::shown(e.ty, off))
            .unwrap_or_else(alone);
        let content = content::assemble(&lines, &fallback, &|key| {
            self.lines_face(&top, key.as_str(), (*key != me).then_some(&held))
        });
        let count = content.notes.len() + 1;
        if let Some(page) = &mut self.lines {
            page.off = off;
            page.fresh &= unread;
            page.early = early;
            page.kinds = kinds;
            if page.content.as_deref() == Some(&content) {
                return;
            }
            page.again();
            page.content = Some(Rc::new(content));
            if let Some(grow) = &mut page.grow {
                grow.read = true;
            }
            page.keys
                .resize_with(count, || cx.focus_handle().tab_stop(true));
        }
    }

    pub(crate) fn lines_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &mut self.lines else {
            return div().into_any_element();
        };
        let held = page.held.clone();
        if !std::mem::replace(&mut page.asked, true) {
            cx.defer_in(window, |w, window, cx| w.lines_library(window, cx));
        } else {
            let back = page.grow.as_ref().is_some_and(Grow::goes_back);
            let again = page.early && !back;
            if page.content.is_none() || again && !self.lines_early(cx) {
                self.lines_read(cx);
            }
        }
        self.lines_grow(window, cx);
        self.lines_place(window, cx);
        let main = self.main_w(window);
        let crumbs = div()
            .flex_grow(1.)
            .min_w_0()
            .overflow_hidden()
            .child(self.folder_crumbs(
                held.id(),
                main < crate::delu_mobile::size_class::BATCH_BAR_MIN,
                cx,
            ));
        let header = crate::trash::page_header_with(self, crumbs, true, window, cx)
            .children(self.lines_graph_button(cx));
        let say = |words: String| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px(px(24.))
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(c(Token::Ink3))
                .child(words)
                .into_any_element()
        };
        let content = self.lines.as_ref().and_then(|p| p.content.clone());
        let grow = self.lines.as_ref().and_then(|p| p.grow.as_ref());
        let under = grow.and_then(Grow::under);
        let turned = self.lines_turn.as_ref().map(Turn::page_seen);
        let seen = turned.or(grow.map(Grow::seen)).unwrap_or(1.);
        let plain = grow.is_some_and(Grow::plain);
        let under = under.map(|seen| {
            motion::inert(
                div()
                    .absolute()
                    .inset_0()
                    .child(self.folder_cards(window, cx)),
            )
            .seen(seen)
            .into_any_element()
        });
        let under = match turned {
            Some(_) => Some(self.lines_graph(cx)),
            None => under,
        };
        let waits = under.is_some() && content.is_none();
        // nothing is said of its connections before they are known
        let known = self.lines.as_ref().is_some_and(|p| !p.early);
        let alone =
            known && turned.is_none() && content.as_ref().is_some_and(|c| c.notes.is_empty());
        let body = if self.entry_at(&held).is_none() {
            say("This note is no longer here.".to_owned())
        } else if content.is_some() {
            let stage = Self::lines_canvas(None, cx).size_full();
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(stage)
                .when(alone, |d| d.child(self.lines_none(cx)))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let kinds = content.as_ref().and_then(|_| self.lines_kinds(cx));
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .when(plain, |d| d.opacity(seen))
            .children(kinds.map(|k| div().flex_none().when(!plain, |d| d.opacity(seen)).child(k)))
            .child(body);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(under)
                    .when(!waits, |d| d.child(page)),
            )
            .into_any_element()
    }

    /// "Show in graph", the picture alone on a phone.
    fn lines_graph_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.lines.as_ref().filter(|p| p.content.is_some())?;
        const WORDS: &str = "Show in graph";
        let button = if self.gx_touch_phone() {
            icon_btn("lines-graph", "dl-graph")
                .size(px(48.))
                .aria_label(WORDS)
        } else {
            btn("lines-graph", WORDS)
                .when(self.gx_touch(), |d| d.h(px(44.)))
                .flex_none()
        };
        Some(
            crate::design::focus::focusable(button.debug_selector(|| "lines-graph".into()), 6.)
                .on_click(cx.listener(|w, _, _, cx| w.lines_in_graph(cx)))
                .into_any_element(),
        )
    }

    /// The Graph with the held note picked. A kind of this note is on or off there as it was here;
    /// the kinds it does not have stay as the Graph had them. The Graph hides a pair with its home
    /// (Links, Similar or Tensions) or any kind it is, so those stay on for each note that is on
    /// the page: a note seen here is seen there.
    pub(crate) fn lines_in_graph(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.lines else { return };
        let Some(held) = self.entry_at(&page.held) else {
            return;
        };
        let has = page.kinds.iter().fold(0, |m, (f, _)| m | f.bit());
        let mask = self.gx.mask & !has | has & !page.off;
        let rel = held.meta.rel.clone();
        let here = page.content.clone();
        let shown = self
            .gx_cards(&rel, cx)
            .iter()
            .filter(|k| {
                here.iter()
                    .any(|c| c.notes.iter().any(|n| n.key == *k.other()))
            })
            .fold(0, |m, k| m | card_bits(k));
        self.gx.mask = mask | shown;
        let turn = self.lines_goes(&rel, cx);
        self.gx_show_in_graph(Some(rel.clone()), None, cx);
        self.gx.from_lines = Some(rel);
        self.lines_turn = turn;
    }

    /// The note alone: it has no connections, or their kinds are switched off.
    fn lines_none(&self, cx: &mut Context<Self>) -> Div {
        let page = self.lines.as_ref();
        let hidden = page
            .filter(|p| !p.kinds.is_empty())
            .and_then(|p| hidden_words(self.lines_mask(p)));
        let words = hidden
            .clone()
            .unwrap_or_else(|| "No connections yet.".to_owned());
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(crate::delu_mobile::insets::page_foot(20.)))
            .flex()
            .justify_center()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(c(Token::Ink2))
            .debug_selector(|| "lines-none".into())
            .child(words)
            .when(hidden.is_some(), |d| {
                d.child(
                    crate::design::focus::focusable(btn("lines-all", "Show all"), 6.).on_click(
                        cx.listener(|w, _, _, cx| {
                            w.lines_switch(None, cx);
                        }),
                    ),
                )
            })
    }

    /// The kinds that show, as the Graph's chips have them. A kind the note lacks is not hidden.
    fn lines_mask(&self, page: &Page) -> u16 {
        let has = page.kinds.iter().fold(0, |m, (f, _)| m | f.bit());
        super::scene::ALL_ON & !(page.off & has)
    }

    /// The row of kinds: what each line means, how many there are, and a switch for each.
    fn lines_kinds(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page = self.lines.as_ref().filter(|p| !p.kinds.is_empty())?;
        let touch = self.gx_touch();
        Some(
            div()
                .id("lines-kinds")
                .debug_selector(|| "lines-kinds".into())
                .flex_none()
                .h(px(chips_h(touch) + 8.))
                .px(px(if self.gx_touch_phone() { 12. } else { 24. }))
                .flex()
                .items_center()
                .gap(px(6.))
                .overflow_x_scroll()
                .border_b_1()
                .border_color(c(Token::Rule))
                .children(page.kinds.iter().map(|&(f, n)| {
                    let on = page.off & f.bit() == 0;
                    super::atoms::kind_chip(
                        SharedString::from(format!("lines-kind-{}", f as u16)),
                        f,
                        Some(n),
                        on,
                        true,
                        touch,
                    )
                    .on_click(cx.listener(move |w, _, _, cx| w.lines_switch(Some(f), cx)))
                }))
                .into_any_element(),
        )
    }

    /// Switches one kind on or off, or all of them on. The page stays where it is, as far as what
    /// is left on it allows.
    pub(crate) fn lines_switch(&mut self, kind: Option<Filter>, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.lines {
            match kind {
                Some(f) => page.off ^= f.bit(),
                None => page.off = 0,
            }
            page.again();
            cx.notify();
        }
    }

    /// What of the page is at `at`, a place in the window.
    fn lines_under(&self, at: Point<Pixels>) -> Under {
        let Some(page) = &self.lines else {
            return Under::default();
        };
        let (Some(content), Some(laid)) = (&page.content, &page.laid) else {
            return Under::default();
        };
        let p = at - page.pane.origin;
        laid.under(content, &page.shown, [f32::from(p.x), f32::from(p.y)])
    }

    /// Those lines stand out and the rest steps back.
    fn lines_point(&mut self, hot: Hot, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.lines
            && page.hot != hot
        {
            page.hot = hot;
            cx.notify();
        }
    }

    /// A press on the page. A pointer has shown its lines already, so it opens the note where they
    /// end; a finger's first tap shows them and its second opens.
    fn lines_click(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let under = self.lines_under(at);
        let shown = self.lines.as_ref().is_some_and(|p| p.hot == under.hot);
        if crate::delu_mobile::touch_targets() && !shown {
            self.lines_point(under.hot, cx);
            return;
        }
        match under.note {
            Some(Some(i)) => {
                let line = under.line.or_else(|| self.lines_first(i));
                self.lines_go(Some(i), line, window, cx);
            }
            Some(None) if under.line.is_some() || under.title => {
                self.lines_go(None, under.line, window, cx);
            }
            _ => {}
        }
    }

    /// The strongest line of the note `i`.
    pub(crate) fn lines_first(&self, i: usize) -> Option<usize> {
        let content = self.lines.as_ref()?.content.as_ref()?;
        content.notes.get(i)?.lines.first().copied()
    }

    /// Whether the page is on its way out of the cards or back into them.
    #[cfg(test)]
    pub(crate) fn lines_move(&self) -> bool {
        let grow = self.lines.as_ref().and_then(|p| p.grow.as_ref());
        grow.is_some_and(|g| g.under().is_some())
    }

    #[cfg(test)]
    pub(crate) fn lines_index(&self, title: &str) -> Option<usize> {
        let content = self.lines.as_ref()?.content.as_ref()?;
        content.notes.iter().position(|n| n.title == title)
    }

    /// Opens a note of the page, the held one or its `i`th, at the words of `line`. A note that has
    /// gone meanwhile opens nothing, as elsewhere.
    pub(crate) fn lines_go(
        &mut self,
        i: Option<usize>,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &self.lines else { return };
        let Some(content) = page.content.clone() else {
            return;
        };
        let sheet = match i {
            Some(i) => content.notes.get(i),
            None => Some(&content.held),
        };
        let Some(sheet) = sheet else { return };
        let row = entry_by_rel(&self.entries, Some(page.held.folder()), sheet.key.as_str());
        let Some(row) = row.map(Entry::key) else {
            return;
        };
        let words = line.and_then(|l| {
            let line = content.lines.get(l)?;
            let end = if i.is_some() { &line.other } else { &line.held };
            end.hits().first()
        });
        if !self.try_open_entry(&row, window, cx) {
            // a very long note is still being read: it opens at the words when it is there
            if self.opening.is_some() {
                self.reader.jump_to =
                    words.map(|(para, r)| sheet.paras[*para].text[r.clone()].to_owned());
            }
            return;
        }
        let (Some((para, r)), Some(ed)) = (words, self.editor.clone()) else {
            return;
        };
        let text = &sheet.paras[*para].text;
        let near = |s: &str, end: bool| -> String {
            let n = s.chars().count();
            let skip = if end { n.saturating_sub(32) } else { 0 };
            s.chars().skip(skip).take(32).collect()
        };
        let (before, after) = (near(&text[..r.start], true), near(&text[r.end..], false));
        ed.update(cx, |e, cx| {
            e.select_words(&text[r.clone()], &before, &after, cx);
        });
    }
}
