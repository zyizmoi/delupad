//! A folder's page: the one-row header (`topbar`, folder_header.rs), then one level of the
//! tree as cards or a list, in the order 显示 picks. Dressed as 所有文档: a hairline list with calm
//! hover fills, white cards and pills, native menus.

use crate::app::{RowMenu, Workspace};
#[path = "folder_header.rs"]
pub(crate) mod header;
#[path = "note_card.rs"]
mod note_card;
use crate::delu_theme::{self as delu, Token};
use crate::design::Popover;
use crate::note_name::Named;
use crate::settings::display_title;
use crate::store::{Entry, EntryKey};
use crate::theme::{self, Theme};
use crate::trash::{row_hover, row_line};
use crate::ui::{ROW_RADIUS, TipExt as _, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use note_card::Shown;
pub(crate) use note_card::TITLE_AIR as CARD_TITLE_AIR;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The corners of a note's card and of a folder's (DESIGN.md §7, "Folder and note cards").
pub(crate) const CARD_R: f32 = crate::design::radius::LG;
/// The line round a card chosen in 批量管理.
pub(crate) const CHOSEN: f32 = 2.;
/// A card's checkbox stands this far from the top left corner of its face.
pub(crate) const CHECK_AT: f32 = 12.;
/// A card's title steps this far right in 批量管理, past its checkbox.
const CHECK_ROOM: f32 = 24.;
/// A note card's title stops this far short of its margin, clear of the "…".
const CARD_TOOLS_ROOM: f32 = 24.;
/// The hover group of a card or list row: what its "…" darkens with.
pub(crate) const CARD_GROUP: &str = "page-card";

/// A card's height at its column's width, a note's and a folder's alike (a folder's tab is inside it):
/// 6:5, and never lower than 196, so a narrow card has room for as many lines (DESIGN.md §7, "Folder
/// and note cards"). The least height grows with the system's text.
fn card_height(w: f32) -> f32 {
    (w * (5. / 6.)).max(196. * crate::themes::system_text_scale())
}

/// The date's line at a note card's foot.
const CARD_DATE: f32 = 16.;

/// The air at a note card's edges, over its date and under it.
pub(crate) fn card_air(w: f32) -> (f32, f32, f32) {
    if tight_card(w) {
        (14., 6., 12.)
    } else {
        (18., 8., 14.)
    }
}

/// The height of a note card's date, with its air.
pub(crate) fn card_foot(w: f32) -> f32 {
    let (_, over, under) = card_air(w);
    over + CARD_DATE * crate::themes::system_text_scale() + under
}

/// What is left for the words of a note card, over its date.
fn card_room(w: f32, h: f32) -> f32 {
    h - card_air(w).0 - card_foot(w)
}

/// A card narrower than this, as on a phone, has less air at its edges.
pub(crate) fn tight_card(w: f32) -> bool {
    w < 200.
}

/// What a screen reader calls a note's card.
fn card_name(e: &Entry, comments: usize) -> String {
    let titled = !crate::store::is_untitled(&e.title);
    let name = display_title(if titled { &e.title } else { "" });
    match comments {
        0 => name,
        n => format!("{name}, {} from Delu", crate::plural::counted(n, "comment")),
    }
}

/// Delu's face and how many of its comments are open, in a foot `line` high: the pill is taller than
/// the date beside it and takes no room of its own, so nothing moves when it comes.
fn comment_count(id: &str, n: usize, line: f32) -> Div {
    let pill = 22. * crate::themes::system_text_scale();
    let ink = delu::color(Token::Ink);
    div()
        .debug_selector(|| format!("note-comments-{id}"))
        .flex_none()
        .h(px(pill))
        .my(px((line - pill) / 2.))
        .pl(px(7.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded_full()
        .bg(delu::color(Token::Paper3))
        .font_family(theme::ui_family())
        .font_weight(FontWeight(650.))
        .text_size(px(12.))
        .text_color(ink)
        .child(icon(crate::delu_face::mark(false), 13., ink))
        .child(n.to_string())
}

/// The buttons of a card, `top` down its face: 8 from the top and the right on a folder's card and
/// a note's alike. Under the pointer they stand on a ground of their own, over what the card shows.
pub(crate) fn card_tools(top: f32) -> Div {
    div()
        .absolute()
        .top(px(top + 8.))
        .right(px(8.))
        .flex()
        .gap(px(2.))
        .rounded(px(crate::design::radius::SM))
        .group_hover(CARD_GROUP, |s| s.bg(delu::color(Token::Raised)))
}

/// The list's one date: the one the page is sorted by, else when a note was last edited.
fn date_col(sort: PageSort) -> (&'static str, PageSort) {
    match sort {
        PageSort::Created => (crate::settings::tr("创建时间", "Created"), sort),
        PageSort::Visited => (crate::settings::tr("最近访问", "Opened"), sort),
        _ => (
            crate::settings::tr("修改时间", "Edited"),
            PageSort::Modified,
        ),
    }
}

/// The list's widths: the whole of it and the date's, as in Today and Inbox, and the "…"'s.
const LIST_W: f32 = 880.;
const DATE_W: f32 = 110.;
const MORE_W: f32 = 28.;

/// A row's height in the list: a row of Today's and Inbox's.
fn list_row_h() -> f32 {
    if !crate::delu_mobile::touch_targets() {
        40.
    } else if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
        48.
    } else {
        44.
    }
}

/// A note as its card shows it, kept while the note stays as it was.
struct Kept {
    modified: u64,
    /// For a note that lists the notes beside it: their names, and the entries' generation they were
    /// last looked up at.
    beside: Option<(u64, Vec<String>)>,
    /// For a note with a picture that was not there: the entries' generation it was last looked for at.
    /// A picture may come after its note (a sync, another app).
    lacking: Option<u64>,
    shown: Rc<Shown>,
    used: web_time::Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SortDir {
    Asc,
    Desc,
}
impl SortDir {
    fn key(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
    fn of(key: &str) -> Self {
        if key == "asc" { Self::Asc } else { Self::Desc }
    }
    fn flip(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
    fn label(self) -> &'static str {
        crate::settings::tr(
            if self == Self::Asc {
                "升序"
            } else {
                "降序"
            },
            if self == Self::Asc {
                "Ascending"
            } else {
                "Descending"
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageSort {
    Manual,
    Visited,
    Modified,
    Created,
    Title,
    Kind,
}
impl PageSort {
    fn key(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Visited => "visited",
            Self::Modified => "modified",
            Self::Created => "created",
            Self::Title => "title",
            Self::Kind => "kind",
        }
    }
    fn of(key: &str) -> Self {
        match key {
            "manual" => Self::Manual,
            "modified" => Self::Modified,
            "created" => Self::Created,
            "title" => Self::Title,
            "kind" => Self::Kind,
            "visited" => Self::Visited,
            _ => Self::Manual,
        }
    }
}
impl PageSort {
    fn label(self) -> &'static str {
        match self {
            Self::Manual => crate::settings::tr("手动排序", "Manual order"),
            Self::Visited => crate::settings::tr("最近访问时间", "Last visited"),
            Self::Modified => crate::settings::tr("最近修改时间", "Last modified"),
            Self::Created => crate::settings::tr("创建时间", "Date created"),
            Self::Title => crate::settings::tr("标题", "Title"),
            Self::Kind => crate::settings::tr("类型", "Kind"),
        }
    }
    /// The direction a column sorts by the first time it is picked.
    fn default_dir(self) -> SortDir {
        if matches!(self, Self::Title | Self::Kind) {
            SortDir::Asc
        } else {
            SortDir::Desc
        }
    }
    /// 手动排序 has no direction; the others do.
    fn directional(self) -> bool {
        self != Self::Manual
    }
}

pub struct FolderPage {
    pub grid: bool,
    pub(crate) folder_grid_scroll: UniformListScrollHandle,
    pub(crate) folder_list_scroll: UniformListScrollHandle,
    grid_scrollbar: Rc<crate::design::ScrollBar>,
    list_scrollbar: Rc<crate::design::ScrollBar>,
    pub(crate) sort: PageSort,
    sort_dir: SortDir,
    folders_first: bool,
    /// The header's 显示 menu (view and sort) is open.
    pub view_menu: bool,
    thumbs: RefCell<HashMap<EntryKey, Kept>>,
    /// Entry indices by parent folder for the notes a card lists, built once per
    /// entries generation instead of a whole-vault `Tree` per miss (A13-04).
    thumb_kids: RefCell<(u64, HashMap<String, Vec<usize>>)>,
    /// The numbers at the foot of the notes' cards.
    pub(crate) comments: crate::comment_counts::CommentCounts,
    /// Last-frame bounds of the controls the popovers hang from.
    anchors: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// Folder cards and dragging into them (`folder_card.rs`).
    pub(crate) folders: crate::folder_card::FolderCards,
    /// The level last shown, kept while the entries (`Level::key`: their
    /// `generation`) and the order stay as they were:
    /// copying and sorting a folder of 3,000 notes took most of a frame.
    level: RefCell<Option<Level>>,
    /// The list row under the pointer (its element id), so the hairlines on
    /// both sides of it hide (`ui::row_line`).
    pub(crate) list_hover: Option<SharedString>,
}

struct Level {
    key: (u64, u64),
    top: Option<String>,
    parent: Option<String>,
    order: Order,
    entries: Rc<Vec<Entry>>,
}

impl Default for FolderPage {
    fn default() -> Self {
        FolderPage {
            grid: true,
            folder_grid_scroll: Default::default(),
            folder_list_scroll: Default::default(),
            // both run down to the window's bottom corner
            grid_scrollbar: Rc::new(crate::design::ScrollBar::corners(
                0.,
                crate::design::scroll::window_r(),
            )),
            list_scrollbar: Rc::new(crate::design::ScrollBar::corners(
                0.,
                crate::design::scroll::window_r(),
            )),
            // Manual: the sidebar's order (`Meta::place`), so both lists read the same.
            sort: PageSort::Manual,
            sort_dir: SortDir::Desc,
            folders_first: false,
            view_menu: false,
            thumbs: Default::default(),
            thumb_kids: Default::default(),
            comments: Default::default(),
            anchors: Default::default(),
            folders: Default::default(),
            level: Default::default(),
            list_hover: None,
        }
    }
}

impl FolderPage {
    /// The page list's current order, for anything else that lists pages
    /// (the sidebar's tree).
    pub(crate) fn order(&self) -> Order {
        Order {
            field: self.sort,
            dir: self.sort_dir,
            folders_first: self.folders_first,
        }
    }

    /// Tracks the hovered list row; true when it changed.
    pub(crate) fn hover_row(&mut self, key: &SharedString, on: bool) -> bool {
        let was = self.list_hover.clone();
        if on {
            self.list_hover = Some(key.clone())
        } else if self.list_hover.as_ref() == Some(key) {
            self.list_hover = None
        }
        was != self.list_hover
    }

    pub(crate) fn anchor(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.anchors.borrow().get(key).copied()
    }

    /// Records the element's bounds under `key` each frame.
    pub(crate) fn track(&self, key: &'static str) -> impl IntoElement {
        let rec = self.anchors.clone();
        canvas(
            move |b, _, _| {
                rec.borrow_mut().insert(key, b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

/// The arrow on a sorted column: down for 降序, up for 升序. A chevron turned
/// over, rather than a second icon, so both directions share one glyph.
fn sort_glyph(dir: SortDir, size: f32) -> Svg {
    let g = icon("chevron-down", size, Theme::icon_muted());
    if dir == SortDir::Asc {
        g.with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))
    } else {
        g
    }
}

/// Sort a folder's page. 手动排序 is the sidebar's order; the
/// automatic ones never write it, and fall back to it (then the id) for equal
/// values, so equal pages keep the order the user arranged by hand.
pub(crate) fn sort_entries(v: &mut [Entry], order: Order) {
    v.sort_by(|a, b| order.cmp(a, b));
}

/// What a folder's page shows of `parent` (`None`: the top level), in `order`: the sidebar's
/// `Tree::with_order` sorts the same rows with the same `Order`, so the two agree (#479).
/// A folder's 正文 is the folder's own card, not one inside it.
pub(crate) fn level_of(entries: &[Entry], parent: Option<&str>, order: Order) -> Vec<Entry> {
    let notes: std::collections::HashSet<&str> =
        entries.iter().filter_map(|e| e.note.as_deref()).collect();
    let mut v: Vec<Entry> = entries
        .iter()
        .filter(|e| e.meta.parent.as_deref() == parent && !notes.contains(e.id.as_str()))
        .map(crate::tree::face)
        .collect();
    sort_entries(&mut v, order);
    v
}

/// How pages are ordered, as one value: the folder pages' setting, used there and by the
/// sidebar's tree so both lists always agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub field: PageSort,
    pub dir: SortDir,
    pub folders_first: bool,
}

impl Order {
    pub(crate) fn cmp(&self, a: &Entry, b: &Entry) -> std::cmp::Ordering {
        // 多个顶层文件夹: their rows keep folders.json's order; only what is in a top-level folder is sorted.
        let row = |e: &Entry| crate::shared_store::top_of_row(&e.id).is_some();
        if row(a) || row(b) {
            return row(b)
                .cmp(&row(a))
                .then_with(|| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
        }
        if self.field == PageSort::Manual {
            return (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
        }
        let asc = |o: std::cmp::Ordering| {
            if self.dir == SortDir::Asc {
                o
            } else {
                o.reverse()
            }
        };
        let order = match self.field {
            // As the Finder lists names: `第2章` before `第10章`, `apple` beside `Apple`.
            PageSort::Title => asc(delu_doc::natural::cmp(&a.title, &b.title)),
            PageSort::Visited => asc(visited(a).cmp(&visited(b))),
            PageSort::Modified => asc(a.meta.modified.cmp(&b.meta.modified)),
            PageSort::Created => asc(a.meta.created.cmp(&b.meta.created)),
            PageSort::Kind => asc(kind_class(a)
                .cmp(&kind_class(b))
                .then_with(|| delu_doc::natural::cmp(&a.title, &b.title))),
            PageSort::Manual => std::cmp::Ordering::Equal,
        };
        let group = if self.folders_first {
            b.meta.folder.is_some().cmp(&a.meta.folder.is_some())
        } else {
            std::cmp::Ordering::Equal
        };
        group
            .then(order)
            .then_with(|| a.meta.place().cmp(&b.meta.place()))
            .then_with(|| a.id.cmp(&b.id))
    }
}

/// 按类型: folders, documents, then Markdown. Names order equals kinds.
fn kind_class(e: &Entry) -> u8 {
    use crate::store::DocKind;
    match e.meta.kind {
        _ if e.meta.folder.is_some() => 0,
        DocKind::Doc => {
            if e.meta.markdown {
                2
            } else {
                1
            }
        }
    }
}

fn visited(e: &Entry) -> u64 {
    if let Some(t) = HELD.with_borrow(|h| {
        if h.1.is_empty() {
            None
        } else {
            h.1.get(&e.id).map(|v| v.1)
        }
    }) {
        return t;
    }
    if e.meta.opened > 0 {
        e.meta.opened
    } else {
        e.meta.modified
    }
}

thread_local! {
    /// 最近访问时间: what was just opened keeps its place in the lists on screen (飞书 and Finder
    /// keep the sidebar still), sorted by the visit it had until its folder is shown or unfolded
    /// again (`release_visits`). The generation, then id → (parent, visit sorted by).
    static HELD: RefCell<(u64, HashMap<String, (Option<String>, u64)>)> = Default::default();
}

/// Bumps whenever `HELD` changes, so the cached orders (`Level`, the sidebar's rows) are redone.
pub(crate) fn held_generation() -> u64 {
    HELD.with_borrow(|h| h.0)
}

/// `e` sorts by the visit it has now until released; one held already keeps the first.
pub(crate) fn hold(e: &Entry) {
    let t = visited(e);
    HELD.with_borrow_mut(|h| {
        if !h.1.contains_key(&e.id) {
            h.1.insert(e.id.clone(), (e.meta.parent.clone(), t));
            h.0 += 1;
        }
    });
}

/// Sort what is in `parent` (`None`: everything) by its latest visits again.
pub(crate) fn release_visits(parent: Option<&str>) {
    HELD.with_borrow_mut(|h| {
        let n = h.1.len();
        h.1.retain(|_, v| parent.is_some_and(|p| v.0.as_deref() != Some(p)));
        if h.1.len() != n {
            h.0 += 1;
        }
    });
}

/// What the list's date column says of a row.
fn date_of(e: &Entry, field: PageSort) -> String {
    crate::ui::when(match field {
        PageSort::Created => e.meta.created,
        PageSort::Visited => visited(e),
        _ => e.meta.modified,
    })
}

/// A document's icon: its emoji, or the page glyph; the same 24 slot and gap for each.
fn entry_icon(e: &Entry) -> Div {
    if e.meta.folder.is_some() && e.note.is_none() {
        return crate::search::doc_icon_named("folder");
    }
    match &e.icon {
        Some(em) if !e.meta.named_by_file() => div()
            .size(px(24.))
            .mr(px(10.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(16.))
            .child(em.clone()),
        _ => crate::search::doc_icon_named(crate::search::file_glyph(&e.meta)),
    }
}

impl Workspace {
    /// In 批量管理 a click checks or unchecks; otherwise it opens.
    /// A press on a note's card: `key` says which folder's note it shows.
    pub(crate) fn card_click_entry(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.batch.is_none() {
            return self.open_entry(key, window, cx);
        }
        if !self.in_batch_scope(key) {
            return;
        }
        if !self.toggle_check(key) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                &crate::localized_format!(
                    "一次最多选择 {} 项",
                    "Select up to {} items at a time",
                    crate::sidebar::BATCH_LIMIT
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// The row's / card's checkbox while 批量管理 is on.
    pub(crate) fn card_check(&self, e: &Entry) -> Option<crate::design::Checkbox> {
        use crate::sidebar::{BATCH_LIMIT, Check, checkbox};
        let key = e.key();
        let sel = self.batch.as_ref().filter(|_| self.in_batch_scope(&key))?;
        let on = sel.contains(&key);
        Some(checkbox(
            if on { Check::On } else { Check::Off },
            !on && sel.len() >= BATCH_LIMIT,
        ))
    }

    /// Chosen in 批量管理.
    pub(crate) fn is_chosen(&self, e: &Entry) -> bool {
        self.batch.as_ref().is_some_and(|s| s.contains(&e.key()))
    }

    /// One level of the tree as a folder's page shows it.
    /// Cards show no body, links or reminders: the entries come without them (`tree::face`).
    pub(crate) fn level_entries(&self, parent: Option<&str>) -> Rc<Vec<Entry>> {
        let (key, order) = (self.list_key(), self.folder_page.order());
        // Two folders can each hold a subfolder of one id: the page shows the one it was opened
        // from.
        let top = parent.and_then(|p| self.store.top_of(p));
        let mut level = self.folder_page.level.borrow_mut();
        if let Some(l) = level
            .as_ref()
            .filter(|l| l.key == key && l.order == order && l.parent.as_deref() == parent)
            .filter(|l| l.top == top)
        {
            return l.entries.clone();
        }
        // The sidebar and the Move dialog hide folders named by a "- Name" line in the library's
        // folder order (delu_shell::hidden_by_order); the page must not offer one they cannot reach.
        let hidden = self.shell.order();
        let entries: Rc<Vec<Entry>> = Rc::new(
            level_of(&self.entries, parent, order)
                .into_iter()
                .filter(|e| top.as_ref().is_none_or(|t| *t == e.top))
                .filter(|e| hidden.is_none_or(|o| !crate::delu_shell::hidden_by_order(o, e)))
                .collect(),
        );
        *level = Some(Level {
            key,
            top,
            parent: parent.map(str::to_string),
            order,
            entries: entries.clone(),
        });
        entries
    }

    /// Numbers the pages not yet placed by hand. `record`: as an undo step of its own (picking
    /// 手动排序); opening a folder (`open_folder`) writes it into whatever is being recorded, so
    /// ⌘Z never first undoes a renumbering nobody sees.
    pub(crate) fn prepare_manual_order(&mut self, record: bool, cx: &mut Context<Self>) -> bool {
        if self.tree_writes_pending() {
            return false;
        }
        let previous = self.store.track_file_changes();
        match self.store.initialize_manual_order() {
            Err(e) => {
                self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx);
                return false;
            }
            // Already in order: nothing written, the rows stand.
            Ok(false) => return true,
            Ok(true) => self.entries.set(self.store.list()),
        }
        if record {
            self.remember_files(
                previous,
                crate::settings::tr("初始化手动排序", "Initialize manual order"),
            );
        }
        true
    }

    pub(crate) fn manual_page_sort(&self) -> bool {
        self.folder_page.sort == PageSort::Manual
    }

    /// What the lists' cached orders depend on: the entries and the visits held (`HELD`).
    pub(crate) fn list_key(&self) -> (u64, u64) {
        (self.entries.generation(), held_generation())
    }

    /// Before `store.touch(&store.key(id))`: under 最近访问时间 the item keeps sorting by its visit until now.
    pub(crate) fn hold_visit(&self, id: &str) {
        if self.folder_page.sort != PageSort::Visited {
            return;
        }
        if let Some(e) = self.listed(id) {
            hold(e)
        }
    }

    /// A list header: clicking it sorts by that column; clicking the sorted
    /// one flips the direction. Headers without an order are not clickable.
    fn sort_head(
        &self,
        id: &'static str,
        label: &'static str,
        field: PageSort,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let sorted = self.folder_page.sort == field;
        div()
            .id(id)
            .debug_selector(move || id.into())
            // its hover fill reaches past the words, which stand over their column
            .mx(px(-4.))
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(ROW_RADIUS))
            .text_size(px(12.5))
            .line_height(px(24.))
            .font_weight(FontWeight(650.))
            .text_color(delu::color(if sorted { Token::Ink } else { Token::Ink3 }))
            .cursor_default()
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(crate::settings::label(label))
            .when(sorted, |d| {
                d.child(sort_glyph(self.folder_page.sort_dir, 12.))
            })
            .on_click(cx.listener(move |w, _, _, cx| w.sort_by(field, cx)))
    }

    /// Pick a sort field. Picking the current one flips 升序 / 降序; picking
    /// 手动排序 freezes the order shown right now, so later edits cannot
    /// reshuffle it.
    fn sort_by(&mut self, field: PageSort, cx: &mut Context<Self>) {
        if field == PageSort::Manual {
            if self.folder_page.sort != PageSort::Manual && !self.prepare_manual_order(true, cx) {
                return;
            }
            self.folder_page.sort = PageSort::Manual;
        } else if self.folder_page.sort == field {
            self.folder_page.sort_dir = self.folder_page.sort_dir.flip();
        } else {
            self.folder_page.sort = field;
            self.folder_page.sort_dir = field.default_dir();
        }
        // A sort picked shows everything in it, the latest visits too.
        release_visits(None);
        self.save_page_view(cx);
        self.folder_page
            .folder_grid_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page
            .folder_list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// What the card of `e` shows. The note's file is read once, and a few lines of it are kept for
    /// the last 128 cards seen; a frame reads nothing.
    fn thumb(&self, e: &Entry) -> Rc<Shown> {
        let generation = self.entries.generation();
        // Two folders can hold one id: each card shows its own note.
        let row = e.key();
        if let Some(kept) = self.folder_page.thumbs.borrow_mut().get_mut(&row)
            && kept.modified == e.meta.modified
        {
            let same = match &mut kept.beside {
                None => true,
                Some((at, _)) if *at == generation => true,
                Some((at, names)) => {
                    let same = *names == self.names_beside(e);
                    if same {
                        *at = generation;
                    }
                    same
                }
            };
            if same && kept.lacking.is_none_or(|at| at == generation) {
                kept.used = crate::clock::now();
                return kept.shown.clone();
            }
        }
        let _s = crate::devtools::span("thumb-miss");
        let store = self.store.at(&row);
        let key = store.key(&e.id);
        let doc = {
            let _s = crate::devtools::span("thumb-load");
            match e.note.as_deref() {
                Some(note) => self.store.load(&EntryKey::new(&e.top, note)),
                None => store.load(&key),
            }
        };
        // A failed read (mid-write by another process, still in iCloud) is not
        // remembered: the card would stay blank until the document changes.
        let Ok(doc) = doc else {
            return Rc::default();
        };
        let library = store.library_of(&key);
        let shown = Rc::new(note_card::read(&library, &doc.blocks, &|| {
            self.names_beside(e)
        }));
        let mut thumbs = self.folder_page.thumbs.borrow_mut();
        // Keep recent cards warm without retaining every document ever visited.
        if thumbs.len() >= 128 && !thumbs.contains_key(&row) {
            let oldest = thumbs
                .iter()
                .min_by_key(|(_, kept)| kept.used)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                thumbs.remove(&id);
            }
        }
        thumbs.insert(
            row,
            Kept {
                modified: e.meta.modified,
                beside: shown
                    .lists_notes
                    .then(|| (generation, self.names_beside(e))),
                lacking: shown.lacks_picture.then_some(generation),
                shown: shown.clone(),
                used: crate::clock::now(),
            },
        );
        shown
    }

    /// The names a child-page list in `e` shows, as many as a card has room for: the other pages in
    /// the document's folder, as in the open document (`sync_sub_pages`). They come from the
    /// per-generation index (A13-04), not a whole-vault tree per miss.
    fn names_beside(&self, e: &Entry) -> Vec<String> {
        // A document with children (a folder's 正文) lists them.
        let level = if e.note.is_some() {
            Some(e.id.as_str())
        } else {
            e.meta.parent.as_deref()
        };
        let kid_ix: Vec<usize> = {
            let generation = self.entries.generation();
            let mut cache = self.folder_page.thumb_kids.borrow_mut();
            if cache.0 != generation {
                let folders: std::collections::HashSet<&str> = self
                    .entries
                    .iter()
                    .filter(|x| x.meta.folder.is_some())
                    .map(|x| x.id.as_str())
                    .collect();
                let note_ids: std::collections::HashSet<&str> = self
                    .entries
                    .iter()
                    .filter_map(|x| x.note.as_deref())
                    .collect();
                let mut map: HashMap<String, Vec<usize>> = HashMap::new();
                for (i, x) in self.entries.iter().enumerate() {
                    if x.meta.local() || note_ids.contains(x.id.as_str()) {
                        continue;
                    }
                    if let Some(p) = x.meta.parent.as_deref()
                        && folders.contains(p)
                    {
                        map.entry(p.to_string()).or_default().push(i);
                    }
                }
                for v in map.values_mut() {
                    v.sort_by(|&a, &b| {
                        (self.entries[a].meta.place(), &self.entries[a].id)
                            .cmp(&(self.entries[b].meta.place(), &self.entries[b].id))
                    });
                }
                cache.0 = generation;
                cache.1 = map;
            }
            level
                .and_then(|l| cache.1.get(l))
                .map_or_else(Vec::new, |v| v.clone())
        };
        kid_ix
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|p| p.id != e.id && p.top == e.top)
            .take(note_card::LINES)
            .map(|p| {
                let icon = p.icon.as_ref().map(|i| format!("{i} "));
                format!("{}{}", icon.unwrap_or_default(), display_title(&p.title))
            })
            .collect()
    }

    /// A card's or list row's "…": opens its menu, and on a second press shuts it (the outside-press
    /// dismissal leaves that press to this click, `Popover::dismiss`).
    fn toggle_row_menu(&mut self, row: &EntryKey, key: &str, cx: &mut Context<Self>) {
        let shown = |m: &RowMenu| {
            m.id == row.id() && m.top == row.folder() && m.from.as_deref() == Some(key)
        };
        if self.row_menu.as_ref().is_some_and(shown) {
            self.row_menu = None;
            cx.notify();
            return;
        }
        let b = self.more_bounds.borrow().get(key).copied();
        let Some(b) = b else { return };
        let tall = crate::item_menu::height(&self.row_acts(row, Some(key)));
        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, Some(tall));
        self.row_menu = Some(RowMenu {
            top: row.folder().to_string(),
            id: row.id().to_string(),
            pos,
            corner,
            sub: false,
            batch: false,
            from: Some(key.to_string()),
        });
        cx.notify();
    }

    /// The "…" of a card or a list row: always there, pale until the pointer is on its card.
    pub(crate) fn card_more(
        &self,
        e: &Entry,
        key: String,
        cx: &mut Context<Self>,
    ) -> crate::design::Button {
        let row = e.key();
        let (rec, k2) = (self.more_bounds.clone(), key.clone());
        let open = self.row_menu.as_ref().is_some_and(|m| {
            m.id == e.id && m.top == e.top && m.from.as_deref() == Some(key.as_str())
        });
        let (rest, full) = (delu::color(Token::Ink4), Theme::text());
        crate::design::Button::ghost(SharedString::from(key.clone()))
            .sized(crate::design::ButtonSize::Tool)
            .relative()
            .child(
                crate::design::icon("ellipsis", 16., if open { full } else { rest })
                    .group_hover(CARD_GROUP, move |s| s.text_color(full)),
            )
            .aria_label(format!("More for {}", e.title))
            .when(!open, |b| b.tip(crate::settings::tr("更多", "More"), None))
            .has_popup()
            .selected(open)
            .child(
                canvas(
                    move |b, _, _| {
                        rec.borrow_mut().insert(key.clone(), b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |w, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                // from the keyboard this button has the keys, and gets them back
                if !matches!(ev, ClickEvent::Keyboard(_)) {
                    w.page_keys_to(row.id(), window, cx);
                }
                w.toggle_row_menu(&row, &k2, cx);
            }))
    }

    /// A newly opened folder page starts at its top.
    pub(crate) fn reset_folder_scroll(&self) {
        self.folder_page
            .folder_grid_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page
            .folder_list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }

    /// The folder pages' view and sort order are remembered (`settings.json`).
    /// Whether folder pages list by hand (手动排序) under these settings, as `load_page_view` reads them.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sorts_by_hand(s: &crate::store::Settings) -> bool {
        s.page_sort
            .as_deref()
            .map(PageSort::of)
            .unwrap_or(PageSort::Manual)
            == PageSort::Manual
    }

    pub(crate) fn load_page_view(&mut self) {
        let s = self.store.settings();
        self.folder_page.grid = !s.page_list;
        self.folder_page.folders_first = s.page_folders_first;
        // Never set: 手动排序, the sidebar's own order; one picked stays as it was saved.
        self.folder_page.sort = s
            .page_sort
            .as_deref()
            .map(PageSort::of)
            .unwrap_or(PageSort::Manual);
        release_visits(None);
        // Settings from before directions existed keep the order they used to show.
        self.folder_page.sort_dir = s
            .page_sort_dir
            .as_deref()
            .map(SortDir::of)
            .unwrap_or_else(|| self.folder_page.sort.default_dir());
        self.store
            .set_place_by_hand(self.folder_page.sort == PageSort::Manual);
    }

    pub(crate) fn save_page_view(&mut self, cx: &mut Context<Self>) {
        let mut s = self.store.settings();
        s.page_folders_first = self.folder_page.folders_first;
        (s.page_list, s.page_sort) = (
            !self.folder_page.grid,
            Some(self.folder_page.sort.key().to_string()),
        );
        s.page_sort_dir = Some(self.folder_page.sort_dir.key().to_string());
        self.store
            .set_place_by_hand(self.folder_page.sort == PageSort::Manual);
        if let Err(e) = self.store.save_settings(&s) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                crate::settings::tr("无法保存文件夹视图", "Could not save the folder view"),
                cx,
            );
            crate::logging::write(&format!("Could not save the folder view: {e}"));
        }
    }

    /// No folder open (2.8): nothing to list or sort, a way to open one.
    pub(crate) fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = crate::trash::page_header_with(
            self,
            crate::shell::chrome::title("Notes"),
            true,
            window,
            cx,
        );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(crate::design::motion::slide_x(
                crate::delu_mobile::metrics::slide(),
                self.empty_main(window, cx),
            ))
            .into_any_element()
    }

    fn page_row_lit(&self, entry: &Entry) -> bool {
        self.folder_page
            .list_hover
            .as_ref()
            .is_some_and(|h| *h == format!("page-row-{}", entry.id))
            || self
                .row_menu
                .as_ref()
                .is_some_and(|m| m.id == entry.id && m.top == entry.top)
    }

    pub(crate) fn render_page_list(
        &self,
        entries: &Rc<Vec<Entry>>,
        folder: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list_scroll = &self.folder_page.folder_list_scroll;
        self.page_nav.cols.set(1);
        let (date, by) = date_col(self.folder_page.sort);
        // The table of Today and Inbox (delu_shell::render_quick_page): its widths, its 40 px rows.
        // The line under the labels hides while the first row is lit, as the lines between rows do.
        let header = div()
            .max_w(px(LIST_W))
            .h(px(33.))
            .mt(px(8.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(8.))
            .border_b_1()
            .border_color(row_line(
                entries.first().is_some_and(|e| self.page_row_lit(e)),
            ))
            .child(div().flex_1().min_w_0().flex().child(self.sort_head(
                "page-col-title",
                crate::settings::tr("标题", "Note"),
                PageSort::Title,
                cx,
            )))
            .child(div().w(px(DATE_W)).flex_none().flex().child(self.sort_head(
                "page-col-date",
                date,
                by,
                cx,
            )))
            .child(div().w(px(MORE_W)).flex_none());
        let entries = entries.clone();
        // Nothing here: the shared empty-folder block in the rows' place
        // (`render_folder` intercepts the empty
        // folder first, so this covers any other empty listing of the page).
        let rows = if entries.is_empty() {
            div()
                .id("page-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&list_scroll.0.borrow().base_handle)
                .px(px(24.))
                .pb(px(crate::delu_mobile::insets::page_foot(24.)))
                .child(self.folder_empty_block(folder, window, cx))
                .into_any_element()
        } else {
            uniform_list(
                "page-rows",
                entries.len(),
                cx.processor(move |ws, range: std::ops::Range<usize>, _, cx| {
                    ws.folder_page.folders.clear_row_bounds();
                    range
                        .map(|i| {
                            let e = &entries[i];
                            let (id2, arm) = (e.id.clone(), e.id.clone());
                            let top2 = e.top.clone();
                            let menu_on = ws
                                .row_menu
                                .as_ref()
                                .is_some_and(|m| m.id == e.id && m.top == e.top);
                            let check = ws.card_check(e);
                            let name = crate::note_name::of(e);
                            let key = SharedString::from(format!("page-row-{}", e.id));
                            // Carried away: its place an empty row, as a card's is.
                            if ws.card_dragging(&e.id) {
                                let slot = div()
                                    .id(key)
                                    .relative()
                                    .max_w(px(LIST_W))
                                    .h(px(list_row_h()))
                                    .child(ws.record_card(&e.id))
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .rounded(px(ROW_RADIUS))
                                            .bg(Theme::fill_hover()),
                                    );
                                return div()
                                    .px(px(24.))
                                    .child(ws.card_motion(&e.id, slot.into_any_element()))
                                    .into_any_element();
                            }
                            let over = ws.card_drop_over(&e.id);
                            let row = div()
                                .id(key.clone())
                                .group(CARD_GROUP)
                                .relative()
                                .child(ws.record_card(&e.id))
                                .children(crate::devtools::anchor_probe(format!(
                                    "list:{}",
                                    display_title(&e.title)
                                )))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                                        w.arm_card_drag(&arm, ev.position, cx)
                                    }),
                                )
                                .when(over, |d| {
                                    d.bg(Theme::sidebar_drop()).rounded(px(ROW_RADIUS))
                                })
                                .max_w(px(LIST_W))
                                .h(px(list_row_h()))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .when(ws.is_chosen(e), |d| {
                                    d.bg(delu::color(Token::Paper3)).rounded(px(ROW_RADIUS))
                                })
                                .when(i > 0, |d| {
                                    d.border_t_1().border_color(row_line(
                                        ws.page_row_lit(&entries[i - 1]) || ws.page_row_lit(e),
                                    ))
                                })
                                .cursor_default()
                                .hover(row_hover)
                                .on_hover(cx.listener(move |w, on: &bool, _, cx| {
                                    if w.folder_page.hover_row(&key, *on) {
                                        cx.notify()
                                    }
                                }))
                                .when(menu_on, |d| {
                                    d.bg(Theme::fill_hover()).rounded(px(ROW_RADIUS))
                                })
                                .on_click(cx.listener({
                                    let key = e.key();
                                    move |w, _, window, cx| w.card_click_entry(&key, window, cx)
                                }))
                                .when(check.is_none(), |d| {
                                    d.on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                                            w.page_keys_to(&id2, window, cx);
                                            w.row_menu = Some(RowMenu {
                                                top: top2.clone(),
                                                id: id2.clone(),
                                                pos: ev.position,
                                                corner: Anchor::TopLeft,
                                                sub: false,
                                                batch: false,
                                                from: None,
                                            });
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .when_some(check, |d, c| d.child(c.mr(px(10.))))
                                        .child(entry_icon(e))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_size(px(13.5))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .when(name.by != Named::Title, |d| {
                                                    d.text_color(delu::color(Token::Ink3))
                                                })
                                                .child(ui_text(name.text.to_string())),
                                        )
                                        .when(e.meta.pinned, |d| {
                                            d.child(
                                                icon("pin-filled", 14., Theme::pinned()).ml(px(6.)),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(DATE_W))
                                        .flex_none()
                                        .font_family(theme::MONO_FONT)
                                        .text_size(px(11.))
                                        .text_color(delu::color(Token::Ink3))
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(date_of(e, by)),
                                )
                                .child(
                                    div().w(px(MORE_W)).flex_none().flex().justify_end().when(
                                        ws.batch.is_none(),
                                        |d| {
                                            d.child(ws.card_more(
                                                e,
                                                format!("page-more-{}", e.id),
                                                cx,
                                            ))
                                        },
                                    ),
                                );
                            div()
                                .px(px(24.))
                                .child(ws.card_motion(&e.id, row.into_any_element()))
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0()
            .pb(px(crate::delu_mobile::insets::page_foot(24.)))
            .track_scroll(list_scroll)
            .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header.mx(px(24.)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(rows)
                    .child(
                        self.folder_page
                            .list_scrollbar
                            .render(&list_scroll.0.borrow().base_handle),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_page_grid(
        &self,
        entries: &Rc<Vec<Entry>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let grid_scroll = &self.folder_page.folder_grid_scroll;
        let avail = (self.main_w(window) - 48.).max(1.);
        let entries = entries.clone();
        let mixed = entries
            .iter()
            .any(|e| e.meta.folder.is_some() && e.note.is_none());
        // Folders spill past their cell (shadow, tab, the front flaring open), so
        // a level holding them gets more air between cells, where the page has it to give.
        let gap = if mixed && avail >= 512. { 24. } else { 16. };
        let wide_cols = (((avail + gap) / (200. + gap)).floor() as usize).max(1);
        let n = if wide_cols >= 4 {
            (((avail + gap) / (240. + gap)).floor() as usize).max(4)
        } else {
            // two across on every phone
            (((avail + gap) / (160. + gap)).floor() as usize).clamp(2, 3)
        };
        let col_w = ((avail - gap * (n - 1) as f32) / n as f32).max(1.);
        let card_h = card_height(col_w);
        let rows = entries.len().div_ceil(n);
        self.page_nav.cols.set(n);
        if let Some(e) = entries.iter().find(|e| e.meta.folder.is_none()) {
            self.want_comment_counts(&e.top, cx);
        }
        let grid = uniform_list(
            "page-grid-area",
            rows,
            cx.processor(
                move |workspace, range: std::ops::Range<usize>, window, cx| {
                    workspace.folder_page.folders.clear_row_bounds();
                    let cards: Vec<AnyElement> = range
                        .map(|row| {
                            let start = row * n;
                            let end = (start + n).min(entries.len());
                            div()
                                .w_full()
                                .h(px(card_h + gap))
                                .px(px(24.))
                                .pb(px(gap))
                                .grid()
                                .grid_cols(n as u16)
                                .gap(px(gap))
                                .children(entries[start..end].iter().map(|e| {
                                    // A folder with a 正文 is a document with child pages: a document's card (#357).
                                    let card = if e.meta.folder.is_some() && e.note.is_none() {
                                        workspace.render_folder_card(e, col_w, card_h, window, cx)
                                    } else {
                                        workspace.render_doc_card(e, (col_w, card_h), window, cx)
                                    };
                                    workspace.card_motion(&e.id, card)
                                }))
                                .into_any_element()
                        })
                        .collect();
                    cards
                },
            ),
        )
        // The last row's own 16 plus 32 more: 48 below the cards at the end,
        // clear of the window's rounded corner. (32: GPUI 0.2's uniform_list
        // counted its padding twice, and the cards end where that put them.)
        // The top padding sits inside the list's clip, so a folder's papers can
        // rise above the first row without being cut off — and that clip line is
        // where a row scrolling out of sight stops. It used to sit 4pt higher,
        // the list lifted into the tab row above it, so a scrolling row drew over
        // the tabs and the buttons beside them (#238). 16 under the header (the
        // maintainer, 2026-11-26): the first row's top 64pt down the window, the list
        // view's header where it starts; rows scroll right up to the header.
        .flex_1()
        .min_h_0()
        .pt(px(16.))
        .pb(px(crate::delu_mobile::insets::page_foot(32.)))
        .track_scroll(grid_scroll);
        let scroll = grid_scroll.0.borrow().base_handle.clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(grid)
            .child(self.folder_page.grid_scrollbar.render(&scroll))
            .when(self.view == crate::app::View::Folder, |d| {
                d.child(self.card_long_press(cx))
            })
            .into_any_element()
    }

    /// A note's title and first words, `w` wide in `room`: the paper in a folder (`folder_card.rs`).
    pub(crate) fn note_paper(&self, e: &Entry, w: f32, room: f32, window: &Window) -> Div {
        self.thumb(e).face(e, (w, room), (0., 0.), false, window)
    }

    /// The words of a note's card as they stand on it, `w` by `h` the card.
    pub(crate) fn card_text(&self, e: &Entry, (w, h): (f32, f32), window: &Window) -> Div {
        let wide = w - 2. * card_air(w).0;
        self.thumb(e).face(
            e,
            (wide, card_room(w, h)),
            (0., CARD_TOOLS_ROOM),
            true,
            window,
        )
    }

    /// Where the title of a note's card stands on it, `w` the card's width: left, top and width.
    pub(crate) fn card_title(&self, e: &Entry, w: f32) -> [f32; 3] {
        let (pad, icon) = (card_air(w).0, note_card::icon_room(e));
        let wide = w - 2. * pad - icon - CARD_TOOLS_ROOM;
        [pad + icon, pad, wide.max(1.)]
    }

    /// The cards of the folder page alone, for the page that opens out of them.
    pub(crate) fn folder_cards(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let id = self.folder_current.clone().unwrap_or_default();
        let children = self.level_entries(Some(&id));
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(self.folder_refusals(&id, cx))
            .child(self.render_page_grid(&children, window, cx))
    }

    fn render_doc_card(
        &self,
        e: &Entry,
        (w, card_h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const RING: f32 = 3.;
        let id2 = e.id.clone();
        let top2 = e.top.clone();
        let on = self.is_chosen(e);
        let menu_on = self
            .row_menu
            .as_ref()
            .is_some_and(|m| m.id == e.id && m.top == e.top);
        let check = self.card_check(e);
        // 批量管理: the title steps aside for the checkbox.
        let (before, after) = match check {
            Some(_) => (CHECK_ROOM, 0.),
            None => (0., CARD_TOOLS_ROOM),
        };
        let (pad, over, under) = card_air(w);
        let date = CARD_DATE * crate::themes::system_text_scale();
        let room = card_room(w, card_h);
        let note = e.note.as_deref().unwrap_or(&e.id);
        let comments = self.folder_page.comments.of(&e.top, note);
        let foot = div()
            .debug_selector(|| format!("note-edited-{}", e.id))
            .flex_none()
            .px(px(pad))
            .pt(px(over))
            .pb(px(under))
            .font_family(theme::MONO_FONT)
            .text_size(px(11.))
            .line_height(px(CARD_DATE))
            .text_color(delu::color(Token::Ink3))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(crate::ui::when(e.meta.modified)),
            )
            .when(comments > 0, |d| {
                d.child(comment_count(&e.id, comments, date))
            });
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .pt(px(pad))
                    .px(px(pad))
                    .child(self.thumb(e).face(
                        e,
                        (w - 2. * pad, room),
                        (before, after),
                        true,
                        window,
                    )),
            )
            .child(foot);
        let arm = e.id.clone();
        // Carried away as a paper: its place stays as an empty slot of the
        // card's shape (no page, no cover), so nothing half-shows through. A card that opens out
        // into its Connections page leaves nothing at all.
        let sheet = self.lines_took(&e.key());
        let held = self.card_held(&e.key());
        let edge = crate::folder_card::EDGE;
        if sheet || self.card_dragging(&e.id) {
            return div()
                .id(SharedString::from(format!("page-card-{}", e.id)))
                .w_full()
                .min_w_0()
                .h(px(card_h))
                .relative()
                .child(self.record_card(&e.id))
                .when(!sheet, |d| {
                    d.child(
                        div()
                            .size_full()
                            .rounded(px(CARD_R))
                            .bg(Theme::fill_hover()),
                    )
                })
                .into_any_element();
        }
        div()
            .id(SharedString::from(format!("page-card-{}", e.id)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                    w.arm_card_drag(&arm, ev.position, cx)
                }),
            )
            .aria_label(card_name(e, comments))
            .child(self.record_card(&e.id))
            .children(crate::devtools::anchor_probe(format!(
                "card:{}",
                display_title(&e.title)
            )))
            .w_full()
            .min_w_0()
            .h(px(card_h))
            .relative()
            .when(held > 0. && crate::design::motion::playful(), |d| {
                d.top(px(-2. * held))
            })
            .group(CARD_GROUP)
            .flex_none()
            // A loose sheet on a folder page: a 0.5pt hairline and the faintest lift; hover
            // darkens the hairline.
            .cursor_default()
            // Inset as the folder card's shadow box is (6 a side, 10 from the top).
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .right(px(6.))
                    .top(px(10.))
                    .bottom_0()
                    .rounded(px(CARD_R))
                    .shadow(crate::design::shadow::sheet()),
            )
            .on_click(cx.listener({
                let key = e.key();
                move |w, _, window, cx| w.card_click_entry(&key, window, cx)
            }))
            .when(check.is_none(), |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                        w.page_keys_to(&id2, window, cx);
                        w.row_menu = Some(RowMenu {
                            top: top2.clone(),
                            id: id2.clone(),
                            pos: ev.position,
                            corner: Anchor::TopLeft,
                            sub: false,
                            batch: false,
                            from: None,
                        });
                        cx.notify();
                    }),
                )
            })
            .child(
                div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(px(CARD_R))
                    .bg(if on {
                        delu::color(Token::Paper3)
                    } else {
                        Theme::bg_body()
                    })
                    .child(page),
            )
            // its line; chosen in 批量管理, the ink one; held, it becomes the Connections page's
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(CARD_R))
                    .border(px(if on {
                        CHOSEN
                    } else {
                        edge + (1.5 - edge) * held
                    }))
                    .border_color(if on {
                        delu::color(Token::Ink)
                    } else {
                        Theme::line_sheet().blend(delu::color(Token::Ink3).opacity(held))
                    }),
            )
            // Hovered, or its menu open: a soft grey ring around the card.
            .child(
                div()
                    .absolute()
                    .left(px(-RING))
                    .right(px(-RING))
                    .top(px(-RING))
                    .bottom(px(-RING))
                    .when(!menu_on, |d| {
                        d.opacity(0.).group_hover(CARD_GROUP, |s| s.opacity(1.))
                    })
                    .rounded(px(CARD_R + RING))
                    .border(px(RING))
                    .border_color(Theme::ring_sheet()),
            )
            .when_some(check, |d, c| {
                d.child(
                    div()
                        .absolute()
                        .top(px(CHECK_AT))
                        .left(px(CHECK_AT))
                        .child(c),
                )
            })
            .when(self.batch.is_none(), |d| {
                d.child(card_tools(0.).child(self.card_more(e, format!("page-gmore-{}", e.id), cx)))
            })
            .into_any_element()
    }

    /// 显示设置 and the sort dropdown: the menu panel; the sort item is a
    /// native menu row.
    pub(crate) fn render_page_menus(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        if !matches!(
            self.view,
            crate::app::View::Default | crate::app::View::Folder
        ) {
            return out;
        }
        let place = |pos: Point<Pixels>, corner: Anchor, menu: Popover| {
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element()
        };
        if self.folder_page.view_menu
            && let Some(b) = self.folder_page.anchor("page-view")
        {
            let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
            out.push(place(pos, corner, self.view_menu(cx)));
        }
        out
    }
}

#[cfg(test)]
impl Workspace {
    /// The words on the card of `row`.
    pub(crate) fn card_words(&self, row: &EntryKey) -> String {
        self.entry_at(row)
            .map(|e| self.thumb(e).plain())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod sort_tests {
    // Not `use super::*`: it would bring in gpui's `test` attribute macro.
    use super::{
        Order, PageSort, SortDir, date_col, held_generation, hold, release_visits, sort_entries,
    };
    use crate::store::Entry;

    /// The list has one date: the one it is sorted by, and otherwise the last edit.
    #[test]
    fn the_lists_date_is_the_one_it_is_sorted_by() {
        assert_eq!(date_col(PageSort::Created), ("Created", PageSort::Created));
        assert_eq!(date_col(PageSort::Visited), ("Opened", PageSort::Visited));
        for sort in [
            PageSort::Modified,
            PageSort::Title,
            PageSort::Manual,
            PageSort::Kind,
        ] {
            assert_eq!(date_col(sort), ("Edited", PageSort::Modified));
        }
    }

    fn page(id: &str, title: &str, modified: u64, created: u64, order: u64, folder: bool) -> Entry {
        Entry {
            id: id.into(),
            meta: crate::store::Meta {
                modified,
                created,
                order,
                // A page inside a folder: its hand order is `order`, not
                // `top_order` (which is only for the top level).
                parent: Some("p".into()),
                folder: folder.then(|| format!("{id}-dir")),
                ..Default::default()
            },
            title: title.into(),
            icon: None,
            body: "".into(),
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(),
        }
    }

    fn ids(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn manual_unless_picked() {
        assert!(
            crate::app::Workspace::sorts_by_hand(&crate::store::Settings::default()),
            "never set: 手动排序"
        );
        let s: crate::store::Settings =
            serde_json::from_str(r#"{"home_sort":"visited","home_sort_dir":"asc"}"#).unwrap();
        assert!(
            !crate::app::Workspace::sorts_by_hand(&s),
            "a 最近访问时间 picked stays"
        );
        assert_eq!(
            (s.page_sort.as_deref(), s.page_sort_dir.as_deref()),
            (Some("visited"), Some("asc"))
        );
        for (key, sort) in [
            ("manual", PageSort::Manual),
            ("visited", PageSort::Visited),
            ("modified", PageSort::Modified),
            ("created", PageSort::Created),
            ("title", PageSort::Title),
        ] {
            assert_eq!(PageSort::of(key), sort);
            assert_eq!(sort.key(), key, "saved back as it was read");
        }
        assert_eq!(PageSort::of("something newer"), PageSort::Manual);
    }

    #[test]
    fn an_opened_page_keeps_its_place_until_shown_again() {
        let visited = Order {
            field: PageSort::Visited,
            dir: SortDir::Desc,
            folders_first: false,
        };
        let mut v = vec![
            page("a", "A", 0, 0, 1, false),
            page("b", "B", 0, 0, 2, false),
            page("c", "C", 0, 0, 3, false),
        ];
        for (e, t) in v.iter_mut().zip([30, 20, 10]) {
            e.meta.opened = t;
        }
        let mut other = page("x", "X", 0, 0, 1, false);
        other.meta.parent = Some("q".into());
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        // c is opened: held at 10 while its list is on screen.
        let g = held_generation();
        hold(&v[2]);
        hold(&other);
        assert!(held_generation() > g, "the cached orders are redone");
        v[2].meta.opened = 99;
        hold(&v[2]);
        sort_entries(&mut v, visited);
        assert_eq!(
            ids(&v),
            ["a", "b", "c"],
            "no reordering on the spot, nor after a second open"
        );
        // Another folder shown again leaves this one as it is.
        release_visits(Some("q"));
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        // Its own folder shown again (or unfolded): the latest visit.
        release_visits(Some("p"));
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["c", "a", "b"]);
        release_visits(None);
    }

    #[test]
    fn directions_apply_to_every_field() {
        let mut v = vec![
            page("a", "Banana", 20, 200, 3, false),
            page("b", "Apple", 10, 100, 2, false),
            page("c", "Cherry", 30, 300, 1, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "a", "b"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a", "c"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Created,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "a", "b"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a", "c"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "a", "b"]);
        // By title as the Finder lists names: numbers by value, any case.
        let mut v = vec![
            page("a", "第10章", 1, 1, 1, false),
            page("b", "第2章", 1, 1, 2, false),
            page("c", "banana", 1, 1, 3, false),
            page("d", "Apple", 1, 1, 4, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["d", "c", "b", "a"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["a", "b", "c", "d"]);
    }

    #[test]
    fn kinds_group_then_sort_names() {
        let mut folder = page("folder", "Same", 0, 0, 1, true);
        let doc = page("doc", "Same", 0, 0, 2, false);
        let mut md = page("md", "Same", 0, 0, 3, false);
        md.meta.markdown = true;
        // A folder's 正文 belongs with its folder, not with Markdown pages.
        folder.meta.markdown = true;
        let mut v = vec![md, doc, folder];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Kind,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["folder", "doc", "md"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Kind,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["md", "doc", "folder"]);
        // The same kind is alphabetical, not its hand order.
        let other = page("two", "图2", 0, 0, 0, false);
        let ten = page("ten", "图10", 0, 0, 0, false);
        let mut v = vec![ten, other];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Kind,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["two", "ten"]);
        assert_eq!(PageSort::of(PageSort::Kind.key()), PageSort::Kind);
        assert_eq!(PageSort::Kind.default_dir(), SortDir::Asc);
        assert!(PageSort::Kind.directional());
    }

    #[test]
    fn manual_order_is_the_sidebar_order() {
        let mut v = vec![
            page("a", "A", 10, 10, 2, false),
            page("b", "B", 99, 99, 1, false),
            // Never placed by hand: above the placed ones, newest first.
            page("c", "C", 50, 50, 0, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Manual,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "b", "a"]);
    }

    #[test]
    fn equal_values_keep_the_hand_order() {
        // Same modification time: the hand order decides, in either direction.
        let mut v = vec![
            page("a", "A", 10, 10, 2, false),
            page("b", "B", 10, 10, 1, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a"]);
        // Title has no eponymous column, but sorts the same way.
        let mut v = vec![
            page("a", "Same", 10, 10, 2, false),
            page("b", "Same", 20, 20, 1, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a"]);
    }

    #[test]
    fn folders_first_groups_only_when_asked() {
        let mut v = vec![
            page("d", "Doc", 30, 30, 2, false),
            page("f", "Folder", 20, 20, 3, true),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["d", "f"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: true,
            },
        );
        assert_eq!(ids(&v), ["f", "d"]);
        // 手动排序 never groups: it is the order the sidebar shows.
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Manual,
                dir: SortDir::Desc,
                folders_first: true,
            },
        );
        assert_eq!(ids(&v), ["d", "f"]);
    }

    #[test]
    fn top_rows_keep_their_order() {
        // 多个顶层文件夹: the rows stay in folders.json's order (`top_order`) whatever the sort.
        let row = |key: &str, title: &str, at: u64| {
            let mut e = page(&crate::shared_store::top_row(key), title, 0, 0, 0, true);
            (e.meta.parent, e.meta.top_order) = (None, Some(at));
            e
        };
        let mut v = vec![
            row("b", "Alpha", 2),
            row("a", "Zulu", 1),
            page("x", "Middle", 5, 5, 0, false),
        ];
        for field in [
            PageSort::Title,
            PageSort::Kind,
            PageSort::Modified,
            PageSort::Manual,
        ] {
            for dir in [SortDir::Asc, SortDir::Desc] {
                sort_entries(
                    &mut v,
                    Order {
                        field,
                        dir,
                        folders_first: false,
                    },
                );
                assert_eq!(ids(&v), ["top:a", "top:b", "x"]);
            }
        }
    }
}
