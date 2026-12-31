//! Delupad's window shell: the sidebar, the top bar and the status bar of design/mockup.html
//! ("Desktop, writing"), drawn from Delu tokens over Delupad's workspace state.

use crate::app::{RowMenu, View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::design::focus::HoldsFocus as _;
use crate::note_name::Named;
use crate::sidebar_drag::TreeLit;
use crate::store::{Entry, EntryKey};
use crate::theme::Theme;
use crate::ui::{TipExt, TitleBarExt, icon};
use crate::window_frame::RoundWindow as _;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;

/// How many notes' saved `[[…]]` links the sidebar keeps for the listing's next parse: a session's
/// last saves, small next to a library; the oldest falls out first.
const SAVED_WIKI_NOTES: usize = 64;

/// Test-only tag for the Graph row's key hint's painted glyphs.
pub(crate) const GRAPH_HINT_PROBE_TAG: u64 = 0x474b_4559_4849_4e54;

/// Window state of the shell.
#[derive(Default)]
pub(crate) struct Shell {
    /// The note whose folders were last opened in the sidebar.
    revealed: Option<EntryKey>,
    /// The library row under the pointer: its name gives way to its buttons. A hover style cannot
    /// do that: it does not lay the row out again.
    pointed: Option<EntryKey>,
    /// Tries made to open the latest note on the empty page (guards a note that will not open).
    home_tries: u8,
    /// Notes that link to the open one (`[[…]]`), found once when the note changes: (id, title).
    pub(crate) linked: Vec<(EntryKey, String)>,
    /// Notes saved since the library last listed, with their `[[…]]` links and the modified time
    /// they were saved at: a save drops the note from the listing's parse (`Store::parsed`) until
    /// the next list, so its links would otherwise leave `linked` until then. Bounded, and a note
    /// whose entry gained a newer modified time (an outside edit) is ignored for the parse's.
    saved_wiki: std::collections::VecDeque<(String, u64, Vec<String>)>,
    /// Folder order the library asks for (`.delu/folder-order`, one name a line); read once.
    order: Option<Vec<String>>,
    /// The notes `order` names, by id, with the place of their line: a note renamed since keeps its
    /// place and is not hidden by a "Folder/*" line that no longer finds its name.
    listed: std::collections::HashMap<String, usize>,
    /// The number of entries `listed` was read for (new notes are looked at again, a rename is not).
    listed_for: usize,
    /// The open folders as last restored or written to the preferences (`sidebar_model::open_key`).
    /// The main folders folded shut, the second.
    pub(crate) open_seen: Option<[(usize, u64); 2]>,
    /// The lists that still have to bring the chosen library's row to their top ([`LibraryList`] bits).
    reveal: u8,
    /// The library switcher's menu is open, and where its button is (the sidebar's name, the drawer's, the phone's).
    pub(crate) lib_open: bool,
    lib_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// When "Check me" was last pressed: the pear button hops from then (design/motion.md).
    pub(crate) check_at: std::cell::Cell<Option<web_time::Instant>>,
}

/// The lists that show the libraries: the sidebar, the tablet's pinned column, the drawer and the
/// phone's library screen.
#[derive(Clone, Copy)]
pub(crate) enum LibraryList {
    Sidebar = 1,
    Pinned = 2,
    Drawer = 4,
    Phone = 8,
}

/// The sidebar's three quick lists. Each is a fixed row (the mockup's sidebar: Today
/// with its sun, Inbox with its tray and count, Pinned) opening its page in the main
/// pane (navigation spec §7.1, §8.2). `Quick` is the index into `SidebarModel::quick`
/// (0/1/2) and the page's kind in `View::Quick` / `Place::Quick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quick {
    Today,
    Inbox,
    Pinned,
}

impl Quick {
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Quick::Today => "Today",
            Quick::Inbox => "Inbox",
            Quick::Pinned => "Pinned",
        }
    }

    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Quick::Today => "today",
            Quick::Inbox => "inbox",
            Quick::Pinned => "pin-tack",
        }
    }

    /// Its list in `SidebarModel::quick` (and the page's rows).
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Quick::Today => 0,
            Quick::Inbox => 1,
            Quick::Pinned => 2,
        }
    }

    /// Its route slug: `#/today`, `#/inbox`, `#/pinned` (navigation spec §8.2), and the
    /// test selectors' middle (`today-heading`, `pinned-row`).
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            Quick::Today => "today",
            Quick::Inbox => "inbox",
            Quick::Pinned => "pinned",
        }
    }

    /// Its two-letter code in the web history mirror (`nav_history`): the codes the
    /// Today/Inbox places carried before they became sidebar sections, kept so an old
    /// mirror still decodes to the same page. Only the mirror (web build and tests)
    /// reads it.
    #[cfg(any(target_family = "wasm", test))]
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Quick::Today => "td",
            Quick::Inbox => "ti",
            Quick::Pinned => "tp",
        }
    }
}

impl Shell {
    /// The library's folder order, once read.
    pub(crate) fn order(&self) -> Option<&[String]> {
        self.order.as_deref()
    }

    /// The notes the folder order names, by id (see `reorder`).
    pub(crate) fn listed(&self) -> &std::collections::HashMap<String, usize> {
        &self.listed
    }

    /// A save wrote `links` (the note's `[[…]]` targets, `wiki_links`) for the note `id`, now
    /// modified at `modified`: kept until the library lists again, replacing what an earlier save
    /// of it kept, and the oldest note's links go past `SAVED_WIKI_NOTES`.
    pub(crate) fn note_saved_wiki(&mut self, id: &str, modified: u64, links: Vec<String>) {
        self.saved_wiki.retain(|(i, _, _)| i.as_str() != id);
        if links.is_empty() {
            return;
        }
        self.saved_wiki.push_back((id.to_owned(), modified, links));
        while self.saved_wiki.len() > SAVED_WIKI_NOTES {
            self.saved_wiki.pop_front();
        }
    }

    /// The notes saved since the last listing whose links name `stem`, each with the modified time
    /// it was saved at: `shell_backlinks` takes one whose entry still says that time (an outside
    /// edit moves it, and the listing's parse speaks instead).
    fn saved_wiki_links(&self, stem: &str) -> std::collections::HashMap<&str, u64> {
        self.saved_wiki
            .iter()
            .filter(|(_, _, links)| {
                links
                    .iter()
                    .any(|raw| delu_doc::markdown::wiki_names_page(raw, stem))
            })
            .map(|(id, modified, _)| (id.as_str(), *modified))
            .collect()
    }

    /// How far down the pear button sits right now, px: it goes down 1, hops and lands after a
    /// press, and is 0 at rest. Asks for frames only while it moves.
    pub(crate) fn check_hop(&self, window: &mut Window) -> f32 {
        let Some(at) = self.check_at.get() else {
            return 0.;
        };
        let t = crate::design::motion::since(at).as_secs_f32()
            / crate::design::motion::BEAT.as_secs_f32();
        if t >= 1. || !crate::design::motion::playful() {
            self.check_at.set(None);
            return 0.;
        }
        window.request_animation_frame();
        // a third of Delu's hop: the button answers, it does not jump about
        crate::delu_face::pose(crate::delu_face::Moment::Hop, t, false).dy / 3.
    }
}

/// 重命名: the box a row's label turns into while it is renamed (sidebar, drawer and library rows).
pub(crate) fn rename_box(field: Entity<crate::input::TextField>) -> Div {
    div()
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(c(Token::Paper))
        .border_1()
        .border_color(c(Token::Ink3))
        .text_color(c(Token::Ink))
        .child(field)
}

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// The top bar's fold rule in one value (owner, 2026-12-16): the bar's width
/// and the natural size of everything it could draw. The plan is a pure
/// function of these numbers: it reads no window, store or theme.
///
/// Room is given out in a fixed order, and a step starts only when every step
/// before it has all it can use (narrow to wide):
/// 1. every icon, Check me and the title at its minimum: the never-folding
///    side ([`BarRoom::fixed`]) and [`BarRoom::title_min`], already out of
///    the width;
/// 2. the words "New note" ([`BarRoom::new_words`]);
/// 3. the search field at its minimum ([`BarRoom::field_min`], replacing the
///    icon already counted in `fixed`; [`BarRoom::field_icon`]);
/// 4. the search field grown to [`BarRoom::field_full`];
/// 5. the status words ([`BarRoom::words`]) and the word of Connections
///    ([`BarRoom::links`]); Speak's word comes before Connections' on the
///    wide desktop bar, as its frame shows;
/// 6. the folder name ([`BarRoom::folder`], at most [`FOLDER_MAX`] of text
///    until the title is whole) and the rest of the title
///    ([`BarRoom::title`]).
///
/// So every part only appears or grows as the width grows: nothing shrinks or
/// goes away on the way up. Sizes are each element's own; the gaps between
/// controls are all in `fixed`, counted once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BarRoom {
    /// The bar's width (the page pane's).
    pub width: f32,
    /// Everything that never folds, its paddings and one gap per control
    /// included: the leading cluster, the spacer, the palette's icon, the
    /// status mark, counter and state word, the Connections glyph, Check me,
    /// the New note pen and More.
    pub fixed: f32,
    /// The least room the title keeps ([`TITLE_MIN`]).
    pub title_min: f32,
    /// The title's natural width, measured and capped at [`TITLE_MAX`].
    pub title: f32,
    /// The folder segment's natural width: its text, its padding, the chevron
    /// and the gaps around it (0 when there is no folder).
    pub folder: f32,
    /// The labelled New note's words beyond its pen, its padding included.
    pub new_words: f32,
    /// The search field's own width at its minimum and at full, and the icon's
    /// own width it replaces.
    pub field_min: f32,
    pub field_full: f32,
    pub field_icon: f32,
    /// What stands between the search field and Delu's mark beyond the row's own gap,
    /// charged with the field: the mark is bare, so it needs the padding a boxed
    /// neighbour brings with it.
    pub field_lead: f32,
    /// The status words beyond the mark and the count.
    pub words: f32,
    /// The Connections word beyond its glyph.
    pub links: f32,
    /// The mic's icon and word (the voice build; 0 everywhere else).
    pub mic_icon: f32,
    pub mic_label: f32,
    /// On the wide desktop bar Speak is asked before Connections.
    pub mic_first: bool,
}

/// What [`bar_plan`] decided to draw. Every width is the element's own (the
/// bar adds its gaps): a folder segment of 0 is none, the field is 0 in icon
/// form, and the words are drawn only when their step ran.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BarPlan {
    /// The title drawn: never under [`TITLE_MIN`].
    pub title: f32,
    /// The folder segment drawn (0: none), the chevron and gaps included.
    pub folder: f32,
    /// The Connections word (its glyph is fixed and always drawn).
    pub links: bool,
    /// The Links button as its glyph alone, when the word does not fit.
    pub links_icon: bool,
    pub words: bool,
    /// The mic button, and whether it keeps its word ("Speak").
    pub mic: bool,
    pub mic_label: bool,
    /// The palette trigger (empty-states §6): field form, else icon form; only with the
    /// sidebar closed. The icon is fixed, the field is its upgrade.
    pub palette_field: bool,
    pub palette_icon: bool,
    /// The search field's own drawn width (0 in icon form): exactly its minimum or
    /// between the minimum and full, never the minimum plus a gap.
    pub palette_w: f32,
    /// The labelled New note button (pen + words) in the top bar. The pen itself never leaves.
    pub new_label: bool,
}

/// The widest title the bar keeps whole before it takes anything else away.
const TITLE_MAX: f32 = 420.;
/// A line of the bar's own text, measured by the text system at the size and weight it is drawn
/// with. The plan's per-character figures were read from the design frames on the desktop font;
/// the web build shapes the same text with the same embedded font through another text system, and
/// the scripts' proportions are not the constants' (QA 47: a title cut at 1000 although the plan
/// said it fit). Measuring is exact on both and costs one shaped line per distinct string.
/// Bounded: the bar asks for a handful of short strings and clears the list past [`BAR_TEXT_CACHE`].
/// `size` is the size in the style: a shaped line knows nothing of the system's text size, which
/// elements are drawn at, so it is applied here (without it every "does it fit" was answered for
/// text 1.3 times narrower than what a large-text phone draws).
pub(crate) fn bar_text_w(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let size = size * crate::themes::system_text_scale();
    thread_local! {
        static WIDTHS: std::cell::RefCell<Vec<((String, u32, u16), f32)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    let key = (
        text.to_owned(),
        (size * 10.) as u32,
        (weight.0 / 50.) as u16,
    );
    if let Some(w) = WIDTHS.with_borrow(|c| c.iter().find(|(k, _)| *k == key).map(|(_, w)| *w)) {
        return w;
    }
    let mut f = font(crate::theme::ui_family());
    f.weight = weight;
    let run = TextRun {
        len: text.len(),
        font: f,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let w = f32::from(
        window
            .text_system()
            .shape_line(SharedString::from(text.to_owned()), px(size), &[run], None)
            .width,
    );
    WIDTHS.with_borrow_mut(|c| {
        if c.len() >= BAR_TEXT_CACHE {
            c.clear();
        }
        c.push((key, w));
    });
    w
}
/// How many measured strings the bar keeps.
const BAR_TEXT_CACHE: usize = 16;

/// The room a title needs: 6.6 px a character at 13 px semibold (frames: 201 for 32), 7.4 at the
/// touch size; never under [`TITLE_MIN`], never over [`TITLE_MAX`]. The frames' figures, for the
/// plan tests; the bar measures the drawn string itself ([`bar_text_w`]).
#[cfg(test)]
pub(crate) fn title_need(chars: usize, touch: bool) -> f32 {
    (chars as f32 * if touch { 7.4 } else { 6.9 }).clamp(TITLE_MIN, TITLE_MAX)
}

/// The shortest title a bar keeps uncut: the frames' "Stop making cities build parking" is 201 wide.
const TITLE_MIN: f32 = 200.;
/// The most folder name the crumb shows (px of text) until the title is whole: a longer
/// name is cut with an ellipsis and its full name rides the hover.
const FOLDER_MAX: f32 = 160.;
/// What the crumb spends around the folder's text: its 4 + 4 padding, the two 8 px gaps
/// and the 16 px chevron.
const FOLDER_CHROME: f32 = 40.;
/// The least gap the bar keeps between the crumb and the right side (the bar's 16 px spacer).
const BAR_GAP: f32 = 16.;
/// The status cluster's own gap. The count or a state word trails it too, so the same
/// again before the mark puts the search field as far from Delu's face as Connections
/// is from what follows it.
const STATUS_GAP: f32 = 8.;
/// The status folded to its counter: the mark and "12 notes".
const COUNTER_W: f32 = 48.;
/// What "12 notes" takes beyond the counter's digit: kept in the bar's fixed side so the title stays whole.
const COUNTER_TEXT: f32 = 24.;
/// The Connections button's name (its tooltip and screen-reader label): how many there are,
/// and, while it wears its dot, what the dot is for.
pub(crate) fn connections_name(count: usize, dot: bool) -> SharedString {
    let name = match count {
        0 => "Connections".to_owned(),
        1 => "1 connection".to_owned(),
        n => format!("{n} connections"),
    };
    if dot {
        format!("{name} \u{b7} a note is near this paragraph").into()
    } else {
        name.into()
    }
}

/// The accessible name of the bar's status: Delu, the state when there is one, and how
/// many comments the note holds.
pub(crate) fn status_name(state: &str, comments: usize) -> String {
    let mut name = "Delu".to_owned();
    if !state.is_empty() {
        name.push_str(", ");
        name.push_str(state);
    }
    if comments > 0 {
        name.push_str(", ");
        name.push_str(&crate::plural::counted(comments, "comment"));
    }
    name
}

/// The width of the crumb's folder and its separator: 6.6 px a character at 13 px, plus the
/// chevron and two 8 px gaps (frames: "Essays" 76, "Reading notes" 119).
#[cfg(test)]
pub(crate) fn folder_w(name: &str) -> f32 {
    6.6 * name.chars().count() as f32 + FOLDER_CHROME
}

/// Gives the bar's room out in the owner's fixed order (see [`BarRoom`]): each
/// step takes all of its cost or is left for a wider bar, and once one is
/// short no later step starts. Pure: the same numbers always give the same
/// plan, and a wider bar never takes anything back.
pub(crate) fn bar_plan(room: BarRoom) -> BarPlan {
    // Step 1 is the caller's subtraction: the never-folding side and the
    // title's minimum are out of `width` before this runs.
    //
    // The state word is not a step (owner, 2026-12-16): it takes the count's
    // slot, so wherever the count is readable the word is drawn too, and its
    // cost comes off before any step starts. A longer word than the count is
    // paid by the title's growth first: the title's own cap gives way by the
    // word's width, then the steps after it take the rest.
    let title_natural = room.title - (room.title - room.title_min).max(0.).min(room.words);
    let words = room.words > 0.;
    let mut left = room.width - room.fixed - room.title_min - room.words;
    // Whether every step so far got all it can use: a short step shuts the
    // later ones, so a part can never appear before the step above it did.
    let mut open = true;
    fn step(left: &mut f32, open: &mut bool, cost: f32) -> bool {
        if !*open {
            return false;
        }
        if cost <= 0. {
            return true;
        }
        if *left >= cost {
            *left -= cost;
            true
        } else {
            *open = false;
            false
        }
    }
    // 2: the words "New note".
    let new_label = room.new_words > 0. && step(&mut left, &mut open, room.new_words);
    // 3: the search field at its minimum (the icon is already in `fixed`).
    let mut palette_w = 0.;
    let field_cost = room.field_min + room.field_lead - room.field_icon;
    if room.field_min > 0. && step(&mut left, &mut open, field_cost) {
        palette_w = room.field_min;
        // 4: it grows to full with what is left. A part-grown field has not
        // had all it can use, so step 5 waits for a wider bar.
        if room.field_full > room.field_min {
            let grow = left.max(0.).min(room.field_full - room.field_min);
            palette_w += grow;
            left -= grow;
            if grow < room.field_full - room.field_min {
                open = false;
            }
        }
    }
    // 5: the mic's word and Connections'.
    let mic_label =
        room.mic_first && room.mic_label > 0. && step(&mut left, &mut open, room.mic_label);
    let links = room.links > 0. && step(&mut left, &mut open, room.links);
    let mic_label = mic_label
        || (!room.mic_first && room.mic_label > 0. && step(&mut left, &mut open, room.mic_label));
    // 6: the folder first, up to its cap, then the title, then the folder's rest.
    let (mut title, mut folder) = (room.title_min, 0.);
    if open {
        let cap = room.folder.min(FOLDER_CHROME + FOLDER_MAX);
        if room.folder > 0. && left >= FOLDER_CHROME {
            folder = cap.min(left);
            left -= folder;
        }
        // The title grows only once the folder is settled, so a folder
        // appearing at a wider bar can never take room the title had.
        if room.folder <= 0. || folder >= cap {
            let grow = (title_natural - room.title_min).max(0.).min(left.max(0.));
            title += grow;
        }
    }
    BarPlan {
        title,
        folder,
        links,
        links_icon: room.links > 0. && !links,
        words,
        mic: room.mic_icon > 0.,
        mic_label,
        palette_field: palette_w > 0.,
        palette_icon: room.field_icon > 0. && palette_w <= 0.,
        palette_w,
        new_label,
    }
}

/// Sidebar and top-bar rows share the mockup's 13 px UI size.
const UI: f32 = 13.;

/// Room the title gives the floating ⋯ when a row's buttons are shown: the row's own 8 px right
/// padding plus the 16 px button leaves the mockup's gap before its glyph (design/mockup.html).
const ROW_MORE_GAP: f32 = 24.;

/// Whether a line of `.delu/folder-order` names `e`: by path (with or without `.md`) or by title.
pub(crate) fn name_is(name: &str, e: &Entry) -> bool {
    name.eq_ignore_ascii_case(&e.meta.rel)
        || name.eq_ignore_ascii_case(e.meta.rel.trim_end_matches(".md"))
        || name.eq_ignore_ascii_case(&e.title)
}

/// Whether the library's folder order hides `e` (a `- Name` line). The sidebar, the Move dialog and
/// the folder pages all ask here, so a folder cannot be listed in one and missing from another.
pub(crate) fn hidden_by_order(order: &[String], e: &Entry) -> bool {
    order
        .iter()
        .any(|n| n.strip_prefix("- ").is_some_and(|name| name_is(name, e)))
}

/// The place of the line of the folder order that names `e`.
pub(crate) fn order_rank(order: &[String], e: &Entry) -> Option<usize> {
    order
        .iter()
        .position(|n| name_is(n.strip_suffix(" +").unwrap_or(n), e))
}

/// Whether a line "Dir/*" of the folder order covers direct children of `dir`.
pub(crate) fn wildcard_covers(order: &[String], dir: &str) -> bool {
    order.iter().any(|n| {
        n.strip_suffix("/*")
            .is_some_and(|d| d.eq_ignore_ascii_case(dir))
    })
}

/// Whether the folder order names `e` (by an order line or a renamed note's old name).
pub(crate) fn named_by_order(
    order: &[String],
    listed: &std::collections::HashMap<String, usize>,
    e: &Entry,
) -> bool {
    order_rank(order, e).is_some() || listed.contains_key(&e.id)
}

/// The tree's rows with every folder's children in the order the library lists (unlisted ones after, as they were).
/// `show_all`: folders whose "Show n more" was pressed, whose `Folder/*` line then hides nothing.
/// `open`: the note on screen, which no line hides.
pub(crate) fn reorder<'a>(
    rows: Vec<(&'a Entry, usize)>,
    order: &[String],
    listed: &std::collections::HashMap<String, usize>,
    show_all: &std::collections::HashSet<EntryKey>,
    open: Option<&EntryKey>,
) -> Vec<(&'a Entry, usize)> {
    let Some(base) = rows.iter().map(|r| r.1).min() else {
        return rows;
    };
    let mut groups: Vec<Vec<(&Entry, usize)>> = vec![];
    for row in rows {
        if row.1 == base || groups.is_empty() {
            groups.push(vec![]);
        }
        if let Some(g) = groups.last_mut() {
            g.push(row);
        }
    }
    let rank = |e: &Entry| {
        order_rank(order, e)
            .or_else(|| listed.get(&e.id).copied())
            .unwrap_or(usize::MAX)
    };
    // a "- Name" line hides that folder from the tree (its notes still count in the footer)
    groups.retain(|g| g.first().is_none_or(|(e, _)| !hidden_by_order(order, e)));
    // a "Folder/*" line shows only the notes listed by name, until the folder says "Show n more";
    // a subfolder always shows: it is structure, "Show n more" counts notes only, so hiding it
    // would strand a folder the sidebar never mentions (a new one under Essays, QA 39).
    let only = |e: &Entry| {
        e.meta.folder.is_none()
            && e.meta.rel.rsplit_once('/').is_some_and(|(dir, _)| {
                wildcard_covers(order, dir)
                    && rank(e) == usize::MAX
                    && !e
                        .meta
                        .parent
                        .as_deref()
                        .is_some_and(|p| show_all.contains(&EntryKey::new(&e.top, p)))
            })
            && open.is_none_or(|k| *k != e.key())
    };
    groups.retain(|g| g.first().is_none_or(|(e, _)| !only(e)));
    groups.sort_by_key(|g| g.first().map_or(usize::MAX, |(e, _)| rank(e)));
    groups
        .into_iter()
        .flat_map(|mut g| {
            let head = g.remove(0);
            let mut out = vec![head];
            out.extend(reorder(g, order, listed, show_all, open));
            out
        })
        .collect()
}

/// A folder's name in the sidebar at `depth`: a main folder, then the ones inside it. Notes are 400.
pub(crate) fn folder_weight(depth: usize) -> FontWeight {
    FontWeight(if depth == 0 { 600. } else { 500. })
}

fn glyph(name: &'static str, color: Hsla) -> Svg {
    icon(name, 16., color)
}

impl Workspace {
    /// Notes edited today (local day), newest first; the "Today" list.
    pub(crate) fn shell_today(&self) -> Vec<&Entry> {
        let now = delu_doc::time::now();
        let day = |s: u64| {
            let (y, m, d, ..) = delu_doc::time::civil(s);
            (y, m, d)
        };
        let today = day(now);
        let mut v: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                self.shell_is_note(e)
                    && e.meta.modified > 0
                    && day(e.meta.modified.min(now)) == today
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.meta.modified));
        v
    }

    /// A note, not a folder, a top-level folder row or a local file.
    pub(crate) fn shell_is_note(&self, e: &Entry) -> bool {
        e.meta.folder.is_none()
            && !e.meta.local()
            && crate::shared_store::top_of_row(&e.id).is_none()
    }

    /// Inbox: notes anywhere inside a folder called Inbox, or in no folder at all; the last edited
    /// first, as Today's.
    pub(crate) fn shell_inbox(&self) -> Vec<&Entry> {
        // an Inbox folder and every folder under one, by the main folder it is in
        let mut inbox: std::collections::HashSet<(&str, &str)> = Default::default();
        loop {
            let before = inbox.len();
            for e in self.entries.iter().filter(|e| e.meta.folder.is_some()) {
                let under = e
                    .meta
                    .parent
                    .as_deref()
                    .is_some_and(|p| inbox.contains(&(e.top.as_str(), p)));
                if under || e.title.eq_ignore_ascii_case("inbox") {
                    inbox.insert((e.top.as_str(), e.id.as_str()));
                }
            }
            if inbox.len() == before {
                break;
            }
        }
        let mut v: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                self.shell_is_note(e)
                    && e.meta.parent.as_deref().is_none_or(|p| {
                        crate::shared_store::top_of_row(p).is_some()
                            || inbox.contains(&(e.top.as_str(), p))
                    })
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.meta.modified));
        v
    }

    pub(crate) fn shell_pinned(&self) -> Vec<&Entry> {
        // 置顶's own order (a new pin on top, a moved one where it was put, an older build's pins by when),
        // not the order the entries happen to be kept in
        delu_doc::pins::sorted(self.entries.iter().filter(|e| self.shell_is_note(e)))
    }

    /// The most recently edited note: what the window opens on.
    pub(crate) fn shell_latest(&self) -> Option<crate::store::EntryKey> {
        let start = self.start_filter();
        // a library can name its first note (`.web/home`, a path in the library); used until something has been opened
        if !self.entries.iter().any(|e| e.meta.opened > 0)
            && let Some(top) = self
                .store
                .active_top()
                .and_then(|k| self.store.top_path(&k))
            && let Ok(rel) = delu_doc::vfs::read_to_string(top.join(".web/home"))
            && let Some(e) = self
                .entries
                .iter()
                .find(|e| start(e) && e.meta.rel == rel.trim())
        {
            return Some(e.key());
        }
        self.entries
            .iter()
            .filter(|e| start(e) && self.shell_is_note(e))
            .max_by_key(|e| (e.meta.opened.max(e.meta.modified), e.id.clone()))
            .map(crate::store::Entry::key)
    }

    /// The notes the start may land on: the library in front's and loose files; every note while
    /// none is remembered (`settings::restore_front`).
    pub(crate) fn start_filter(&self) -> impl Fn(&Entry) -> bool + use<> {
        let remembered = !crate::settings::with_prefs(|p| p.front_library.is_empty());
        let front = self.store.active_top().filter(|_| remembered);
        move |e| front.as_ref().is_none_or(|k| e.top == *k || e.meta.local())
    }

    /// Notes that link to the open one with `[[its name]]` or by its path, newest first. From what
    /// the library's listings parsed (`SharedStore::linking_pages`), so no file is read: it runs when the open
    /// note changes, and reading every note here cost 75-100 ms an open at 5,000 notes.
    fn shell_backlinks(&self) -> Vec<(EntryKey, String)> {
        let Some(cur) = self.current_entry() else {
            return vec![];
        };
        let Some(stem) = std::path::Path::new(&cur.meta.rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
        else {
            return vec![];
        };
        let page = self.store.top_path(&cur.top).unwrap_or_default();
        let linking = self.store.linking_pages(&stem, &page.join(&cur.meta.rel));
        let saved = self.shell.saved_wiki_links(&stem);
        let mut out: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                e.id != cur.id
                    && self.shell_is_note(e)
                    && !e.meta.local()
                    && self.store.top_of(&e.id).is_some()
            })
            .filter(|e| {
                linking.contains(&e.id) || saved.get(e.id.as_str()) == Some(&e.meta.modified)
            })
            .collect();
        out.sort_by_key(|e| std::cmp::Reverse(e.meta.modified));
        out.into_iter()
            .map(|e| (e.key(), crate::settings::display_title(&e.title)))
            .collect()
    }

    /// Docs under each folder, counted through the parent chain in one pass.
    pub(crate) fn shell_counts(&self) -> HashMap<EntryKey, usize> {
        let parent: HashMap<(&str, &str), &str> = self
            .entries
            .iter()
            .filter_map(|e| Some(((e.top.as_str(), e.id.as_str()), e.meta.parent.as_deref()?)))
            .collect();
        let mut out: HashMap<EntryKey, usize> = HashMap::new();
        for e in self.entries.iter().filter(|e| self.shell_is_note(e)) {
            let mut at = e.meta.parent.as_deref();
            let mut hops = 0;
            while let Some(p) = at {
                *out.entry(EntryKey::new(&e.top, p)).or_default() += 1;
                at = parent.get(&(e.top.as_str(), p)).copied();
                hops += 1;
                if hops > 64 {
                    break;
                }
            }
        }
        out
    }

    /// One sidebar row: 28 px, 6 radius, the mockup's gaps. `refused` is the file the row
    /// stands for when it is one the library refused (`NotUtf8File`): its title is the
    /// path in mono, its badge says why, and its click explains rather than opens.
    #[allow(
        clippy::too_many_arguments,
        reason = "one argument per row fact (id, label, pad, lead, count, state)"
    )]
    pub(crate) fn shell_row(
        &self,
        key: &str,
        // The top-level folder of the entry the row shows; empty for a row that shows none.
        top: &str,
        id: &str,
        label: SharedString,
        pad: f32,
        lead: Option<AnyElement>,
        // What stands at the row's right end: a folder's or a quick row's number, or when a note
        // with no words last changed.
        tail: Option<String>,
        active: bool,
        folder: bool,
        refused: Option<&delu_doc::not_utf8::NotUtf8File>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (open_id, menu_id) = (id.to_string(), id.to_string());
        let (open_key, menu_key) = (EntryKey::new(top, id), EntryKey::new(top, id));
        let refused_path = refused.map(|f| f.path.clone());
        let is_refused = refused.is_some();
        // Today / Inbox / Pinned and Graph are not notes: their own handler (below) answers the click
        let special = matches!(key, "quick" | "graph" | "voice" | "new-note");
        let probe = crate::devtools::row_probe(label.clone());
        // 重命名: the label turns into the field, as the classic sidebar's row does
        let field = (!special)
            .then(|| {
                self.rename
                    .as_ref()
                    .filter(|r| r.row.id() == id && r.row.folder() == top)
                    .map(|r| r.field.clone())
            })
            .flatten();
        // a library row (not Today, Graph or a Linked-here link) has the hover buttons
        let group = SharedString::from(format!("dl-row-{key}-{}", self.row_tag(top, id)));
        let count_group = (key == "doc").then(|| group.clone());
        // the row the keys are on while the keyboard moved last (`tree_keys`)
        let ringed = (key == "doc" || key == "refused") && self.tree_ringed(top, id);
        let is_doc = key == "doc";
        // the buttons stand where the number does
        let held = ringed || is_doc && self.row_popup(key, top, id) != (false, false);
        let pointed = is_doc && self.shell.pointed.as_ref() == Some(&open_key);
        // the row a menu is open for, by its buttons or a right-click
        let asked = is_doc
            && self
                .row_menu
                .as_ref()
                .is_some_and(|m| !m.batch && m.id == id && m.top == top);
        let buttons = (key == "doc" && field.is_none() && self.batch.is_none())
            .then(|| self.shell_row_buttons(group.clone(), &open_key, key, &label, folder, cx));
        // Title travels: this row's label box, recorded at prepaint for the seed.
        let label_box = (!is_refused && !special)
            .then(|| (self.title_labels.clone(), id.to_string(), label.to_string()));
        let drag_key = (is_doc && field.is_none()).then(|| open_key.clone());
        let hover_key = is_doc.then(|| open_key.clone());
        div()
            .relative()
            .group(group.clone())
            // picked up and carried onto a folder
            .when_some(drag_key, |d, row| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                        w.arm_row_drag(&row, ev.position, cx)
                    }),
                )
            })
            // tests/e2e finds a note's row by it; a caller's own selector wins
            .debug_selector(|| format!("dl-{key}-{id}"))
            .id(SharedString::from(format!("dl-{key}-{top}-{id}")))
            .when_some(hover_key, |d, row| {
                d.on_hover(cx.listener(move |w, on: &bool, _, cx| {
                    let there = w.shell.pointed.as_ref() == Some(&row);
                    if *on != there {
                        w.shell.pointed = on.then(|| row.clone());
                        cx.notify();
                    }
                }))
            })
            .h(px(28.))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(pad))
            .pr(px(8.))
            .rounded(px(6.))
            .cursor_default()
            .overflow_hidden()
            .text_size(px(if is_refused { 12. } else { UI }))
            .line_height(px(18.))
            .text_color(if active {
                c(Token::Ink)
            } else {
                c(Token::Ink2)
            })
            .when(active, |d| {
                d.bg(c(Token::Paper3)).font_weight(FontWeight(650.))
            })
            .when(cfg!(test) && active, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .debug_selector(|| "active-row".into()),
                )
            })
            .when(!active, |d| {
                d.hover(|s| s.bg(c(Token::Paper3).opacity(0.6)))
            })
            .when(asked && !active, |d| d.bg(c(Token::Paper3).opacity(0.6)))
            .when(cfg!(test) && asked, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .debug_selector(|| "asked-row".into()),
                )
            })
            .when(ringed, |d| {
                d.bg(c(Token::Paper3).opacity(0.6)).child(
                    // inside the row: its clip would cut a ring outside it
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.))
                        .border(px(crate::design::focus::RING_W))
                        .border_color(crate::design::color::focus_ring()),
                )
            })
            .children(probe)
            .children(lead)
            .child(match field {
                Some(field) => rename_box(field).flex_1().min_w_0().h(px(24.)),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    // the buttons float at the row's right end: keep the mockup's gap between the
                    // last glyph of the title and the "…"
                    .when(held || pointed, |d| d.pr(px(ROW_MORE_GAP)))
                    // the title is a path, so it is mono ("Mono is the file")
                    .when(is_refused, |d| d.font_family(crate::theme::MONO_FONT))
                    .child(
                        div()
                            .min_w_0()
                            .relative()
                            .when(cfg!(test) && ringed, |d| {
                                d.debug_selector(|| "sidebar-label-focused".into())
                            })
                            .when(cfg!(test) && pointed && !ringed, |d| {
                                d.debug_selector(|| "pointed-label".into())
                            })
                            .child(label)
                            .when_some(label_box, |d, (labels, key, text)| {
                                d.child(
                                    canvas(
                                        move |bounds, _, _| {
                                            let mut m = labels.borrow_mut();
                                            if m.len() > 512 {
                                                m.clear();
                                            }
                                            m.insert(key.clone(), (bounds, text.clone(), px(UI)));
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                            }),
                    ),
            })
            .children(match refused {
                // No fill, border, icon or radius: it takes the slot a row's count uses.
                Some(_) => Some(
                    div()
                        .flex_none()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(Token::Ink2))
                        .child(delu_doc::not_utf8::NOT_UTF8_BADGE),
                ),
                None => tail.map(|s| {
                    div()
                        .flex_none()
                        .when(held, |d| d.opacity(0.))
                        .when(cfg!(test) && !held, |d| {
                            d.debug_selector(|| "row-count".into())
                        })
                        // the hover buttons take the row's right end
                        .when_some(count_group, |d, g| d.group_hover(g, |s| s.opacity(0.)))
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(Token::Ink3))
                        .child(s)
                }),
            })
            .children(buttons)
            // the full sentence behind the compact badge (owner decision on §10.1)
            .when(is_refused, |d| {
                d.tip_label(
                    delu_doc::not_utf8::NOT_UTF8_LABEL.to_string(),
                    crate::ui::TipSide::Below,
                )
            })
            // tests find a refused row without the `devtools` feature (CI's app-test)
            .when(cfg!(test) && is_refused, |d| {
                d.debug_selector(|| "refused-row".into())
            })
            .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                if w.rename.as_ref().is_some_and(|r| r.row == open_key) {
                    return;
                }
                // A file the library cannot read opens its explanation, not a document
                if let Some(path) = &refused_path {
                    w.open_refused(path, cx);
                    return;
                }
                // the keys start from the row that was clicked; a folder keeps them (a note's
                // page takes them)
                if is_doc {
                    w.set_tree_cursor(open_key.folder(), &open_id);
                    if folder {
                        w.focus_tree(window, cx);
                    }
                }
                if folder {
                    // A folder's name opens its page and unfolds it; its chevron (above) is the
                    // fold (sidebar_drag::sidebar_click_row, navigation spec §14 Q1).
                    w.sidebar_click_row(&open_key, window, cx);
                } else if !special {
                    w.seed_title(&open_id, &open_id, window);
                    w.open_entry(&open_key, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                    // no row menu: every action in it would touch the file's name or bytes
                    if is_refused {
                        return;
                    }
                    // Rows with no entry behind them (the quick rows, Graph, New
                    // note) have no menu to draw: setting the state would only
                    // steal the keys and draw nothing, as the touch row guards.
                    if w.entry_at(&menu_key).is_none() {
                        return;
                    }
                    w.row_menu = Some(RowMenu {
                        top: menu_key.folder().to_string(),
                        id: menu_id.clone(),
                        pos: ev.position,
                        corner: Anchor::TopLeft,
                        sub: false,
                        batch: false,
                        from: None,
                    });
                    cx.notify();
                }),
            )
    }

    /// Whether the menu of a library row's "…", and of its "+", is open.
    fn row_popup(&self, key: &str, top: &str, id: &str) -> (bool, bool) {
        let tag = self.row_tag(top, id);
        let more = self.row_menu.as_ref().is_some_and(|m| {
            m.id == id
                && m.top == top
                && m.from.as_deref() == Some(format!("sidebar:{key}-{tag}").as_str())
        });
        let add = self
            .create_menu
            .as_ref()
            .is_some_and(|m| m.2.as_ref() == format!("add-{key}-{tag}").as_str());
        (more, add)
    }

    /// The buttons a library row shows on hover (and while the keys are on it or its menu is open): a folder's
    /// "+" opens the New menu hung from it, every row's "…" the row's menu. They float over the row's right end,
    /// so at rest the name runs to the edge; the hover is the style's (`group_hover`), no state and no frames.
    fn shell_row_buttons(
        &self,
        group: SharedString,
        row: &EntryKey,
        key: &str,
        name: &str,
        folder: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        use crate::design::{Button, ButtonSize};
        let (top, id) = (row.folder(), row.id());
        let tag = self.row_tag(top, id);
        let lit = self.tree_ringed(top, id);
        let from = format!("sidebar:{key}-{tag}");
        let add_slot = format!("add-{key}-{tag}");
        let (more_open, add_open) = self.row_popup(key, top, id);
        let reveal = move |b: Button, open: bool| {
            if open || lit {
                b
            } else {
                b.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            }
        };
        let record = |slot: String,
                      bounds: &std::rc::Rc<
            std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>,
        >| {
            let bounds = bounds.clone();
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert(slot.clone(), b);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        };
        let add = folder.then(|| {
            let (lookup, slot, fid) = (self.more_bounds.clone(), add_slot.clone(), id.to_string());
            let folder_key = row.clone();
            reveal(
                Button::ghost(SharedString::from(format!("dl-add-{key}-{tag}")))
                    .sized(ButtonSize::Xs)
                    .on_wash()
                    .pointer_only()
                    .relative()
                    .has_popup()
                    .selected(add_open)
                    .icon("plus")
                    .child(record(add_slot.clone(), &self.more_bounds))
                    .aria_label(format!("New in {name}"))
                    .tip("New", None)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        w.row_menu = None;
                        let Some(b) = lookup.borrow().get(&slot).copied() else {
                            return;
                        };
                        let pos = crate::design::hang(b, crate::design::Align::Start, None).0;
                        let open = w.create_menu.as_ref().is_some_and(|m| *m.2 == *slot);
                        // what is made there goes into this row's folder, not a namesake
                        w.store.choose(&folder_key);
                        w.set_create_menu(
                            if open {
                                None
                            } else {
                                Some((Some(fid.clone()), pos, slot.clone().into()))
                            },
                            cx,
                        );
                    })),
                add_open,
            )
        });
        let more = {
            let (lookup, slot, mid, mfrom) = (
                self.more_bounds.clone(),
                format!("{key}-{tag}"),
                id.to_string(),
                from.clone(),
            );
            let row = row.clone();
            reveal(
                Button::ghost(SharedString::from(format!("dl-more-{key}-{tag}")))
                    .sized(ButtonSize::Xs)
                    .on_wash()
                    .pointer_only()
                    .relative()
                    .has_popup()
                    .selected(more_open)
                    .icon("ellipsis")
                    .child(record(slot.clone(), &self.more_bounds))
                    .aria_label(format!("More for {name}"))
                    .tip("More", None)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if more_open {
                            w.row_menu = None;
                            cx.notify();
                            return;
                        }
                        let Some(b) = lookup.borrow().get(&slot).copied() else {
                            return;
                        };
                        let menu_h = crate::item_menu::height(&w.row_acts(&row, Some(&mfrom)));
                        let (pos, corner) =
                            crate::design::hang(b, crate::design::Align::Start, Some(menu_h));
                        w.row_menu = Some(RowMenu {
                            top: row.folder().to_string(),
                            id: mid.clone(),
                            pos,
                            corner,
                            sub: false,
                            batch: false,
                            from: Some(mfrom.clone()),
                        });
                        cx.notify();
                    })),
                more_open,
            )
        };
        div()
            .absolute()
            .right(px(4.))
            .top_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(2.))
            .children(add)
            .child(more)
    }

    fn shell_label(text: &str) -> Div {
        div()
            .flex_none()
            .pt(px(18.))
            .pb(px(6.))
            .px(px(16.))
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight(600.))
            .text_color(c(Token::Ink3))
            .child(text.to_string())
    }

    /// The sidebar's top strip: clear of the system's traffic lights on macOS (none on the web),
    /// with the shared sidebar toggle at the left, as the mockup's `.sb-top` draws it and at the
    /// same window position the page bar uses when the sidebar is closed.
    fn shell_sidebar_head(&self, cx: &mut Context<Self>) -> Div {
        div()
            .h(px(crate::shell::chrome::bar_h()))
            .flex_none()
            .flex()
            .items_center()
            .pr(px(6.))
            .title_bar()
            .pl(px(crate::design::chrome::leading_inset()))
            // The document's bar keeps the toggle while the room moves, pinned at this same pixel,
            // and hands it back when the room lands (owner, 6 Dec 2026). A spacer keeps the header
            // (and the touch sidebar's vault row) laid out alike either way.
            .child(self.sidebar_toggle_slot(cx))
            .child(div().flex_1())
    }

    /// The sidebar header's toggle, or its box while the page's bar owns it during a move of a
    /// docked sidebar (`chrome::bar_owns_toggle`: the bar pins it at the traffic lights' inset on
    /// every moving frame, so the toggle never slides off with the panel and never enters the
    /// lights). A drawer keeps its own toggle: the page bar behind it is out of sight.
    pub(crate) fn sidebar_toggle_slot(&self, cx: &mut Context<Self>) -> AnyElement {
        let mine = !(crate::delu_mobile::metrics::current().docked()
            && crate::shell::chrome::bar_owns_toggle());
        if mine {
            crate::shell::chrome::sidebar_toggle(self, crate::shell::chrome::Toggle::Library, cx)
        } else {
            div()
                .flex_none()
                .size(px(crate::shell::chrome::target()))
                .into_any_element()
        }
    }

    /// What the sidebar needs before it draws: the folders above the open note unfolded, its backlinks, and
    /// the library's folder order, each read once.
    pub(crate) fn sync_sidebar_state(&mut self, cx: &mut Context<Self>) {
        let _ = &cx;
        self.tree_lit = None;
        // `more_bounds` is not cleared here: a cached region does not paint again, so it would lose its anchors.
        // open the folders above the note that was just opened
        let open = self.current.as_deref().map(|id| self.store.key(id));
        if self.shell.revealed != open {
            if let Some(id) = self.current.clone() {
                self.unfold_above(&id);
            }
            self.shell.revealed = open;
            self.shell.linked = self.shell_backlinks();
        }
        if self.shell.order.is_none() && !self.entries.is_empty() {
            let top = self.store.shown_tops().first().map(|t| t.2.clone());
            let order: Vec<String> = top
                .and_then(|p| delu_doc::vfs::read_to_string(p.join(".delu/folder-order")).ok())
                .map(|t| {
                    t.lines()
                        .map(|l| l.trim().to_string())
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .collect()
                })
                .unwrap_or_default();
            // a name ending in " +" starts open
            let open: Vec<EntryKey> = self
                .entries
                .iter()
                .filter(|e| {
                    e.meta.folder.is_some()
                        && order
                            .iter()
                            .any(|n| n.strip_suffix(" +").is_some_and(|n| name_is(n, e)))
                })
                .map(Entry::key)
                .collect();
            self.expanded.extend(open);
            self.shell.order = Some(order);
            self.shell.listed_for = 0;
        }
        self.sync_open_folders(cx);
        // Notes the order names keep their place under a new name: read again only for new entries.
        if self.shell.listed_for != self.entries.len()
            && let Some(order) = self.shell.order.as_deref()
        {
            if !order.is_empty() {
                for e in self.entries.iter() {
                    if let Some(r) = order_rank(order, e) {
                        self.shell.listed.entry(e.id.clone()).or_insert(r);
                    }
                }
            }
            self.shell.listed_for = self.entries.len();
        }
    }

    /// The sidebar's open folders survive a reload (Preferences::open_folders, by path in the library, so
    /// a move or a rename keeps them). The first call opens the saved ones; after that the list is
    /// written only when the open folders changed. Main folders are open unless folded, so theirs is
    /// the list of the folded (Preferences::folded_tops).
    fn sync_open_folders(&mut self, cx: &mut Context<Self>) {
        let keys = |w: &Self| {
            [
                crate::sidebar_model::open_key(&w.expanded),
                crate::sidebar_model::open_key(&w.folded_tops),
            ]
        };
        let lib = self
            .store
            .shown_tops()
            .first()
            .map(|t| t.0.clone())
            .unwrap_or_default();
        let Some(seen) = self.shell.open_seen else {
            if !self.entries.is_empty() {
                // Each top-level folder has its own list; a list saved before that was under the
                // first one's name and held them all.
                let saved = crate::settings::prefs().open_folders;
                let of = |key: &str| saved.iter().find(|(k, _)| k == key).map(|(_, v)| v);
                let ids: Vec<EntryKey> = self
                    .entries
                    .iter()
                    .filter(|e| {
                        e.meta.folder.is_some()
                            && of(&e.top)
                                .or_else(|| of(&lib))
                                .is_some_and(|v| v.contains(&e.meta.rel))
                    })
                    .map(Entry::key)
                    .collect();
                self.expanded.extend(ids);
                // the main folder of the note just opened stays open: its row was brought into view
                let shown = self.shell.revealed.as_ref().map(|k| k.folder().to_string());
                self.folded_tops.extend(
                    crate::settings::prefs()
                        .folded_tops
                        .into_iter()
                        .filter(|top| shown.as_ref() != Some(top)),
                );
                self.shell.open_seen = Some(keys(self));
            }
            return;
        };
        let now = keys(self);
        if now == seen {
            return;
        }
        self.shell.open_seen = Some(now);
        let mut tops: Vec<String> = self.store.shown_tops().into_iter().map(|t| t.0).collect();
        if tops.is_empty() {
            tops.push(lib);
        }
        let open: Vec<(String, Vec<String>)> = tops
            .into_iter()
            .map(|top| {
                let mut rels: Vec<String> = self
                    .entries
                    .iter()
                    .filter(|e| e.top == top && e.meta.folder.is_some())
                    .filter(|e| self.expanded.contains(&e.key()))
                    .map(|e| e.meta.rel.clone())
                    .collect();
                rels.sort();
                (top, rels)
            })
            .collect();
        let mut folded: Vec<String> = self.folded_tops.iter().cloned().collect();
        folded.sort();
        let saved = crate::settings::prefs();
        if saved.folded_tops == folded && open.iter().all(|list| saved.open_folders.contains(list))
        {
            return;
        }
        let write = |p: &mut crate::settings::Preferences| {
            p.open_folders
                .retain(|(k, _)| !open.iter().any(|(top, _)| top == k));
            p.open_folders.splice(0..0, open);
            p.open_folders.truncate(16);
            p.folded_tops = folded;
        };
        // a test window keeps it in memory: it must not write the owner's settings
        #[cfg(test)]
        {
            let mut p = crate::settings::prefs();
            write(&mut p);
            crate::settings::set_prefs_for_test(p);
            let _ = &cx;
        }
        #[cfg(not(test))]
        self.set_pref(write, cx);
    }

    /// Whether an empty folder's centred block (folders.rs `folder_empty_block`) is
    /// showing: the top-bar pen stands down there (the centred block owns the
    /// page's primary action), but the sidebar button stays -- a button the
    /// owner relies on must not move or vanish.
    pub(crate) fn empty_folder_showing(&self) -> bool {
        self.view == View::Folder
            && self
                .level_entries(self.folder_current.as_deref())
                .is_empty()
    }

    /// The folder ⌘N (`new_doc`/`creation_parent`) would create in, by its title:
    /// None when it creates at the top level. The buttons name it, so a note made
    /// from a note in a folder is never a surprise folder.
    pub(crate) fn new_note_folder(&self) -> Option<String> {
        let parent = self.creation_parent()?;
        self.entry_at(&parent)
            .map(|e| crate::settings::display_title(&e.title))
    }

    /// "New note", with its folder when ⌘N would not create at the top level.
    pub(crate) fn new_note_tip(&self) -> String {
        match self.new_note_folder() {
            Some(f) => crate::localized_format!("新建笔记，位于{}", "New note in {}", f),
            None => crate::settings::tr("新建笔记", "New note").to_string(),
        }
    }

    /// The sidebar's New note row (design-notes §11.3): the first quick row under
    /// the search field, built by the same `shell_row` component and grid as
    /// Today, Inbox and Graph -- 28 high, radius 6, the same icon column -- but
    /// an action, not a page: ink text at 600 with an ink pen, no border and no
    /// fill at rest, and it never takes the selected fill. The folder ⌘N would
    /// create in is in its tooltip ("New note in Essays"), never in the label.
    /// It runs `new_doc`, the ⌘N action itself, so it creates where ⌘N does,
    /// opens the note and puts the caret in its title, and it stays put on an
    /// empty folder too, so no row ever moves. The shared focus path keeps it
    /// Tab reachable with a visible ring.
    pub(crate) fn new_note_row(
        &self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip = self.new_note_tip();
        let row = self
            .shell_row(
                "new-note",
                "",
                "new-note",
                crate::settings::tr("新建笔记", "New note").into(),
                8.,
                Some(glyph("pen-line", c(Token::Ink)).into_any_element()),
                None,
                false,
                false,
                None,
                cx,
            )
            .debug_selector(move || id.into())
            .text_color(c(Token::Ink))
            .font_weight(FontWeight(600.))
            .cursor_pointer()
            // its keys are told beside the name, as a menu row's are
            .aria_label(crate::settings::tr("新建笔记", "New note"))
            .when(crate::shortcuts::show_hints(), |d| {
                let keys = crate::shortcuts::hint("workspace::NewDoc", "⌘N");
                d.aria_description(keys).aria_keyshortcuts(keys)
            })
            .child(div().children(crate::shortcuts::show_hints().then(|| {
                crate::design::badge::key_hint_style(div())
                    .flex_none()
                    .text_color(c(Token::Ink3))
                    .child(crate::shortcuts::hint("workspace::NewDoc", "⌘N"))
                    .debug_selector(|| "sb-new-note-hint".into())
            })))
            .tip(
                &tip,
                Some(crate::shortcuts::hint("workspace::NewDoc", "⌘N")),
            )
            .on_click(cx.listener(|w, ev: &ClickEvent, window, cx| {
                w.new_note_from_button(ev.click_count(), window, cx)
            }));
        // both names: `control` sets the single key-context slot to "Button";
        // ours rides along so the row is identifiable (and tests can find it focused)
        crate::design::focus::control(row, 6., false, false, false, window, cx)
            .key_context("Button NewNoteRow")
            .into_any_element()
    }

    /// The labelled top-bar New note button (pen + words) for a wide bar with the
    /// sidebar closed (§11.3): the design's ghost button (28 high, 12.5/600, no
    /// border and no fill at rest), shown only while the plan's leftover room
    /// affords the words. Same `new_doc` action, tooltip and focus path as the
    /// compact pen; Check me stays the bar's only filled button.
    pub(crate) fn new_note_top_labelled(
        &self,
        bh: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let touch = crate::delu_mobile::touch_targets();
        let tip = self.new_note_tip();
        let btn = div()
            .id("tb-new-note")
            .debug_selector(|| "tb-new-note".into())
            .no_drag()
            .flex_none()
            .whitespace_nowrap()
            .h(px(bh))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .hover(|s| s.bg(c(Token::Paper3)))
            .text_color(c(Token::Ink))
            .text_size(px(if touch { 14.5 } else { 12.5 }))
            .font_weight(FontWeight(600.))
            .cursor_pointer()
            .tip(
                &tip,
                Some(crate::shortcuts::hint("workspace::NewDoc", "⌘N")),
            )
            .child(icon("pen-line", 16., c(Token::Ink2)))
            .child(
                div()
                    .debug_selector(|| "tb-new-note-label".into())
                    .child(crate::settings::tr("新建笔记", "New note")),
            )
            .on_click(cx.listener(|w, ev: &ClickEvent, window, cx| {
                w.new_note_from_button(ev.click_count(), window, cx)
            }));
        crate::design::focus::control(btn, 6., false, false, false, window, cx).into_any_element()
    }

    /// The compact New note button for a top bar with no sidebar beside it: the
    /// pen glyph alone, its tooltip (with the folder ⌘N would use) and its shortcut.
    /// Same `new_doc` action and shared focus path as [`Self::new_note_row`].
    pub(crate) fn new_note_compact(
        &self,
        id: &'static str,
        size_px: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip = self.new_note_tip();
        crate::ui::header_icon(id, "pen-line")
            .debug_name(id)
            .size(px(size_px))
            .aria_label(tip.clone())
            .tip(
                &tip,
                Some(crate::shortcuts::hint("workspace::NewDoc", "⌘N")),
            )
            .on_click(cx.listener(|w, ev: &ClickEvent, window, cx| {
                w.new_note_from_button(ev.click_count(), window, cx)
            }))
            .into_any_element()
    }

    /// The sidebar of the mockup: library, search, Today / Inbox / Pinned, Notes, footer.
    pub(crate) fn render_delu_sidebar(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_sidebar_state(cx);
        let tops = self.store.shown_tops();
        let active = self.store.active_top();
        let (lib_name, lib_path) = tops
            .iter()
            .find(|t| Some(&t.0) == active.as_ref())
            .or(tops.first())
            .map(|t| (t.1.clone(), t.2.clone()))
            .unwrap_or_default();
        let single = tops.len() <= 1;
        self.sync_sidebar_model(single);
        // the row the keys are on, while the keyboard moved last: its ring and its buttons
        self.sync_tree_ring(window);
        if let Some(at) = self.take_reveal(LibraryList::Sidebar) {
            self.sidebar_model
                .scroll
                .scroll_to_item_strict(at, ScrollStrategy::Top);
        }
        let files = self.front_files();
        let ink3 = c(Token::Ink3);
        let header = self.shell_sidebar_head(cx);

        // library switcher
        let vault = div()
            .id("dl-vault")
            .debug_selector(|| "dl-vault".into())
            .flex_none()
            .mx(px(8.))
            .mt(px(4.))
            .mb(px(8.))
            .px(px(8.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .cursor_default()
            .hover(|s| s.bg(c(Token::Paper3).opacity(0.6)))
            .child(crate::delu_face::face(22., window))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight(650.))
                    .text_size(px(14.))
                    .text_color(c(Token::Ink))
                    .child(if lib_name.is_empty() {
                        "notes".to_string()
                    } else {
                        lib_name.clone()
                    }),
            )
            .child(glyph("dl-chev-d", ink3).size(px(16.)));
        let vault = div()
            .relative()
            .flex_none()
            .child(self.library_trigger(vault, window, cx));

        // search
        let search = div()
            .id("dl-search")
            .debug_selector(|| "dl-search".into())
            .relative()
            .flex_none()
            .mx(px(12.))
            .mb(px(8.))
            .h(px(30.))
            .pl(px(8.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(c(Token::Rule3))
            .bg(c(Token::Paper))
            .cursor_text()
            .text_size(px(UI))
            .text_color(ink3)
            .aria_label("Search or do anything\u{2026}")
            .when(crate::shortcuts::show_hints(), |d| {
                let keys = crate::shortcuts::keys("\u{2318}K").to_string();
                d.aria_description(keys.clone()).aria_keyshortcuts(keys)
            })
            .child(glyph("dl-search", ink3))
            // the words give way, never the key hint: "Ctrl+K" is wider than "⌘K"
            .child(
                div()
                    .debug_selector(|| "dl-search-words".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child("Search or do anything\u{2026}"),
            )
            .child(
                div()
                    .debug_selector(|| "dl-search-keys".into())
                    .flex_none()
                    .px(px(5.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Paper))
                    .font_family(crate::theme::MONO_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(10.5))
                    .line_height(px(10.5))
                    .text_color(ink3)
                    .child(crate::shortcuts::keys("\u{2318}K").to_string()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, window, cx| {
                    // A press that moves or loses its release still opens the palette; the editor
                    // under the sidebar must never take the keys meant for search.
                    cx.stop_propagation();
                    window.dispatch_action(Box::new(crate::app::FocusSearch), cx);
                }),
            )
            .on_click(crate::design::focus::keyboard_click(cx.listener(
                |_, _, window, cx| window.dispatch_action(Box::new(crate::app::FocusSearch), cx),
            )));
        let search = crate::design::focus::control(search, 6., true, false, false, window, cx);

        // Today, Inbox and Pinned: fixed rows, as in the mockup's sidebar (sun, tray
        // with its count when it holds notes, pin). Each opens its list page in the
        // main pane; nothing expands in the sidebar, so Pinned and Graph below never move.
        let inbox_n = self.sidebar_model.quick[Quick::Inbox.index()].len();
        let mut quick_rows = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(1.))
            .px(px(8.))
            .child(self.new_note_row("sb-new-note", window, cx));
        for (kind, n) in [
            (Quick::Today, None),
            (Quick::Inbox, (inbox_n > 0).then_some(inbox_n)),
            (Quick::Pinned, None),
        ] {
            let row = self.quick_row(kind, n, cx);
            quick_rows = quick_rows.child(crate::design::focus::control(
                row, 6., false, false, false, window, cx,
            ));
        }

        // Unfiled voice notes: a row under Pinned, hidden at 0 (spec §7.6)
        if self.voice.unfiled_count > 0 {
            let row = self
                .shell_row(
                    "voice",
                    "",
                    "unfiled",
                    "Unfiled".into(),
                    8.,
                    Some(glyph("dl-mic", ink3).into_any_element()),
                    Some(self.voice.unfiled_count.to_string()),
                    self.voice.surface == crate::voice::Surface::Unfiled,
                    false,
                    None,
                    cx,
                )
                .on_click(cx.listener(|w, _: &ClickEvent, _, cx| w.voice_show_unfiled(cx)));
            quick_rows = quick_rows.child(crate::design::focus::control(
                row, 6., false, false, false, window, cx,
            ));
        }
        let graph_active = self.view == View::Graph;
        let graph_row = self
            .shell_row(
                "graph",
                "",
                "graph",
                "Graph".into(),
                8.,
                Some(glyph("dl-graph", ink3).into_any_element()),
                None,
                graph_active,
                false,
                None,
                cx,
            )
            .debug_selector(|| "dl-graph-row".into())
            .aria_label("Graph")
            .when(crate::shortcuts::show_hints(), |d| {
                let keys = crate::shortcuts::hint("workspace::ShowGraph", "\u{21e7}\u{2318}G");
                d.aria_description(keys).aria_keyshortcuts(keys)
            })
            .child(div().children(crate::shortcuts::show_hints().then(|| {
                crate::design::badge::key_hint_style(div())
                    .flex_none()
                    .text_color(ink3)
                    .glyph_probe_tag(crate::delu_shell::GRAPH_HINT_PROBE_TAG)
                    .child(crate::shortcuts::hint(
                        "workspace::ShowGraph",
                        "\u{21e7}\u{2318}G",
                    ))
                    .debug_selector(|| "sidebar-shortcut-graph".into())
            })))
            .on_click(cx.listener(|w, _: &ClickEvent, _, cx| {
                w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
            }));
        quick_rows = quick_rows.child(crate::design::focus::control(
            graph_row, 6., false, false, false, window, cx,
        ));

        // the tree's one Tab stop, while it has a row to land on
        let tree_stop = self
            .tree_focus
            .clone()
            .tab_stop(!self.sidebar_model.rows.is_empty() || !self.refused.is_empty());

        let all_lit = matches!(self.tree_lit(), Some(TreeLit::All));
        // Notes: one virtual list. The tree's rows are flattened in the model
        // (`sidebar_model.rs`), so a frame builds the rows in view and no more, whatever the library's size.
        let tree = self.sidebar_model.rows.clone();
        let layout = crate::sidebar_model::Layout::new(tree.len(), self.refused.len());
        let scroll = self.sidebar_model.scroll.clone();
        let list = uniform_list(
            "dl-tree",
            layout.len(),
            cx.processor(move |w, range: std::ops::Range<usize>, _, cx| {
                w.sidebar_model.built.set(range.len());
                let ink3 = c(Token::Ink3);
                let current = if w.view == View::Doc {
                    w.current.clone()
                } else {
                    None
                };
                let current_top = current.as_deref().and_then(|id| w.store.top_of(id));
                let open_folder = w.marked_folder();
                let lit = match w.tree_lit() {
                    Some(TreeLit::Rows(rows)) => rows,
                    _ => 0..0,
                };
                // the wash under a row in the folder that takes the drop
                let wash = |i: usize| {
                    // both fills have the corners: a fill is not clipped by the one behind it
                    let corners = |d: Div| {
                        d.when(i == lit.start, |d| d.rounded_t(px(6.)))
                            .when(i + 1 == lit.end, |d| d.rounded_b(px(6.)))
                    };
                    lit.contains(&i).then(|| {
                        corners(div())
                            .debug_selector(move || format!("drop-lit-{i}"))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(8.))
                            .right(px(8.))
                            .bg(Theme::sidebar_drop())
                            // the folder's own row, the one the drop names, the stronger
                            .when(i == lit.start, |d| {
                                d.child(corners(div()).size_full().bg(Theme::sidebar_drop()))
                            })
                    })
                };
                range
                    .map(|i| {
                        use crate::sidebar_model::Item;
                        let row = match layout.at(i) {
                            Item::Tree(k) => {
                                let r = &tree[k];
                                let pad = 8. + crate::sidebar_model::INDENT * r.depth as f32;
                                // the chevron's column, empty: a name starts in line with its siblings'
                                let blank = || div().flex_none().w(px(16.)).into_any_element();
                                if r.hidden.is_some() {
                                    // "Show n more": the notes a Folder/* line hides, revealed for
                                    // the session. Not a library row: no hover buttons, no menu.
                                    div()
                                        // the row's own id says which folder; the probe is one name
                                        // (a test looks up a fixed selector)
                                        .debug_selector(|| "dl-show-more".into())
                                        .id(SharedString::from(r.id.clone()))
                                        .relative()
                                        .h(px(28.))
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .pl(px(pad))
                                        .pr(px(8.))
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .text_size(px(UI))
                                        .line_height(px(18.))
                                        .text_color(ink3)
                                        .hover(|s| s.bg(c(Token::Paper3).opacity(0.6)))
                                        .child(blank())
                                        .child(r.title.clone())
                                        .when(w.tree_ringed(&r.top, &r.id), |d| {
                                            d.child(crate::design::focus::inset_ring(6.))
                                        })
                                        .on_click({
                                            let fid = EntryKey::new(
                                                &r.top,
                                                r.id.trim_start_matches("more:"),
                                            );
                                            cx.listener(move |w, _: &ClickEvent, _, cx| {
                                                w.show_all_folders.insert(fid.clone());
                                                cx.notify();
                                            })
                                        })
                                } else if r.folder {
                                    // The chevron folds and unfolds; the row's name opens the
                                    // folder page and unfolds it (sidebar_click_row, navigation spec
                                    // §14 Q1: a click on a folder in the sidebar is a move).
                                    let (fold_top, fold_id) = (r.top.clone(), r.id.clone());
                                    let active = open_folder
                                        .as_ref()
                                        .is_some_and(|k| k.id() == r.id && k.folder() == r.top);
                                    let lead = div()
                                        .id(SharedString::from(format!("fold-{}", r.id)))
                                        .aria_label(format!(
                                            "{} {}",
                                            if r.open { "Fold" } else { "Unfold" },
                                            r.title
                                        ))
                                        .when(cfg!(test), |d| {
                                            d.debug_selector(|| "folder-fold".into())
                                        })
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .child(glyph(
                                            if r.open { "dl-chev-d" } else { "dl-chev-r" },
                                            ink3,
                                        ))
                                        .on_click(cx.listener(move |w, _, window, cx| {
                                            cx.stop_propagation();
                                            let fold = EntryKey::new(&fold_top, &fold_id);
                                            w.set_unfolded(&fold, !w.unfolded(&fold));
                                            w.set_tree_cursor(&fold_top, &fold_id);
                                            w.focus_tree(window, cx);
                                            cx.notify();
                                        }))
                                        .into_any_element();
                                    w.shell_row(
                                        "doc",
                                        &r.top,
                                        &r.id,
                                        r.title.clone(),
                                        pad,
                                        Some(if r.empty { blank() } else { lead }),
                                        r.tail(),
                                        active,
                                        true,
                                        None,
                                        cx,
                                    )
                                    // a folder reads heavier than a note, a main folder heaviest
                                    .when(!active, |d| {
                                        d.text_color(c(Token::Ink))
                                            .font_weight(crate::delu_shell::folder_weight(r.depth))
                                    })
                                    .debug_selector(|| "folder-row".into())
                                } else {
                                    let active = current.as_deref() == Some(r.id.as_str())
                                        && current_top.as_deref() == Some(r.top.as_str());
                                    w.shell_row(
                                        "doc",
                                        &r.top,
                                        &r.id,
                                        r.title.clone(),
                                        pad,
                                        Some(blank()),
                                        r.tail(),
                                        active,
                                        false,
                                        None,
                                        cx,
                                    )
                                    // not a title: its first words, or none
                                    .when(!active && r.named != Named::Title, |d| {
                                        d.text_color(ink3)
                                    })
                                }
                            }
                            Item::RefusedLabel => {
                                // the same 29 px slot and baseline as the other section labels; a fact, not an error
                                return div()
                                    .relative()
                                    .top(px(crate::sidebar_model::LABEL_SHIFT - 1.))
                                    .w_full()
                                    .h(px(crate::sidebar_model::ROW_H))
                                    .pl(px(16.))
                                    .pr(px(8.))
                                    .pb(px(4.))
                                    .flex()
                                    .items_end()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight(600.))
                                    .text_color(ink3)
                                    .child(delu_doc::not_utf8::NOT_UTF8_LABEL)
                                    .child(
                                        div()
                                            .ml_auto()
                                            .font_family(crate::theme::MONO_FONT)
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(w.refused.len().to_string()),
                                    )
                                    .into_any_element();
                            }
                            Item::Refused(k) => {
                                let Some(f) = w.refused.get(k) else {
                                    return div().into_any_element();
                                };
                                let rid = crate::tree_keys::refused_key(f);
                                w.shell_row(
                                    "refused",
                                    &f.top,
                                    &rid,
                                    f.rel.clone().into(),
                                    8.,
                                    None,
                                    None,
                                    false,
                                    false,
                                    Some(f),
                                    cx,
                                )
                            }
                            Item::Pad => return div().into_any_element(),
                        };
                        // under a label the rows sit lower than their slot, as the label does
                        let shift = if layout.shifted_from().is_some_and(|s| i >= s) {
                            crate::sidebar_model::LABEL_SHIFT
                        } else {
                            0.
                        };
                        div()
                            .relative()
                            .top(px(shift))
                            .w_full()
                            .h(px(crate::sidebar_model::ROW_H))
                            .px(px(8.))
                            .pb(px(1.))
                            .children(wash(i))
                            .child(row)
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();

        // no path a person can read (a phone, a browser): the library's name stands in for it
        let path = if !crate::local_folders::paths_readable() {
            if lib_name.is_empty() {
                "notes".to_string()
            } else {
                lib_name.clone()
            }
        } else if lib_path.as_os_str().is_empty() {
            format!("~/{lib_name}")
        } else {
            crate::ui::tilde(&lib_path)
        };
        let footer = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .pb(px(10.))
            .pl(px(16.))
            .pr(px(12.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(11.))
            .text_color(ink3)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(format!(
                        "{path} \u{b7} {}",
                        crate::plural::counted(files, "note")
                    )),
            )
            .children((!self.refused.is_empty()).then(|| {
                div()
                    .flex_none()
                    .text_color(c(Token::Ink2))
                    .child(format!("\u{b7} {} not UTF-8", self.refused.len()))
            }))
            .child(
                crate::ui::header_icon("dl-settings", "sliders")
                    .size(px(28.))
                    .debug_selector(|| "sidebar-settings".into())
                    .tip(
                        "Settings",
                        Some(crate::shortcuts::hint(
                            "workspace::OpenSettings",
                            "\u{2318} + ,",
                        )),
                    )
                    .on_click(cx.listener(|w, _, _, cx| w.show_view(View::Settings, cx))),
            );

        div()
            .debug_selector(|| "sidebar-panel".into())
            .w(px(width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper2))
            .round_window_left()
            // the library pad leans towards the pointer while it moves in the sidebar, then settles
            // back; mouse moves only, so a touch never leans it (GPU UI ideas D2)
            .on_mouse_move(cx.listener(|_, ev: &MouseMoveEvent, _, cx| {
                crate::delu_face::aim(ev.position);
                // the pad's own render asks for the next frame while it leans and settles
                cx.notify();
            }))
            .child(header)
            .child(vault)
            .child(search)
            .child(quick_rows)
            .child(Self::shell_label("Notes"))
            .child(
                div()
                    .holds_blank(&tree_stop)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .children(all_lit.then(|| {
                        // the one library's top level: the whole list takes the drop
                        div()
                            .debug_selector(|| "drop-lit-all".into())
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(8.))
                            .right(px(8.))
                            .rounded(px(6.))
                            .bg(Theme::sidebar_drop())
                    }))
                    .child(list)
                    .child(crate::design::scroll::bar(
                        "doc-list",
                        &scroll.0.borrow().base_handle,
                        0.,
                    )),
            )
            .children(self.dsync_update_card(cx))
            .children(self.whats_new_card(false, window, cx))
            .child(footer)
            .into_any_element()
    }

    /// One fixed quick row: the mockup's icon for its kind (the same 16 px set and
    /// stroke as Pinned and Graph), its title, and for Inbox its count. The row opens
    /// the kind's page in the main pane; it never expands in place.
    fn quick_row(
        &self,
        kind: Quick,
        count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink3 = c(Token::Ink3);
        self.shell_row(
            "quick",
            "",
            kind.title(),
            kind.title().into(),
            8.,
            Some(glyph(kind.icon(), ink3).into_any_element()),
            count.map(|n| n.to_string()),
            self.view == View::Quick(kind),
            false,
            None,
            cx,
        )
        .debug_selector(move || format!("dl-quick-{}", kind.title()))
        .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
            w.show_view(View::Quick(kind), cx);
        }))
    }

    /// A quick list page — Today, Inbox or Pinned — of its notes (navigation spec 5.1,
    /// mockup-navigation `.nv-page`): the page header with the arrows and the sidebar
    /// toggle, a 28 px title, how many notes, then one row a note — its page glyph,
    /// title, folder and when it was last written. The sidebar stays (this is not a
    /// full-page surface), so Back is the way out.
    pub(crate) fn render_quick_page(
        &mut self,
        kind: Quick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // the list is the model's, built when the library changed; build it now if nothing has
        let single = self.store.shown_tops().len() <= 1;
        self.sync_sidebar_model(single);
        let ink2 = c(Token::Ink2);
        let ink3 = c(Token::Ink3);
        let ids = self.sidebar_model.quick[kind.index()].clone();
        let n = ids.len();
        let title =
            crate::shell::chrome::title(kind.title()).debug_selector(|| "page-title".into());
        let title_w = bar_text_w(window, kind.title(), 13., FontWeight(650.));
        let header = crate::trash::quick_page_header_with(self, title, title_w, window, cx);
        let intro = if n == 1 {
            "1 note".to_string()
        } else {
            format!("{n} notes")
        };
        let heading = div()
            .debug_selector(move || format!("{}-heading", kind.slug()))
            .flex_none()
            .px(px(40.))
            .pt(px(26.))
            .child(
                div()
                    .text_size(px(28.))
                    .line_height(px(31.))
                    .font_weight(FontWeight(750.))
                    .child(kind.title()),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(px(14.5))
                    .text_color(ink2)
                    .child(intro),
            );
        // the columns' labels: Note, Folder, Edited (mockup-navigation `.nv-list .lh`)
        // a phone has no room for the folder column beside the title: Note and Edited only
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let cols = div()
            .debug_selector(move || format!("{}-cols", kind.slug()))
            .flex_none()
            .px(px(40.))
            .pt(px(24.))
            .child(
                div()
                    .max_w(px(880.))
                    .h(px(32.))
                    .flex()
                    .items_end()
                    .gap(px(16.))
                    .px(px(8.))
                    .pb(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight(650.))
                    .text_color(ink3)
                    .child(div().flex_1().child("Note"))
                    .children((!compact).then(|| div().w(px(190.)).child("Folder")))
                    .child(div().w(px(110.)).child("Edited")),
            );
        // Item 2 (round 4): the phone buttons row (search, pen) overlays the
        // page bottom; the list stops that much short of it, so the last row
        // always scrolls clear of the buttons.
        let bottom_room = if compact {
            crate::delu_mobile::insets::page_foot(8.) + crate::delu_mobile::bottom_bar::CONTROL + 8.
        } else {
            0.
        };
        let scroll = self.quick_scroll.clone();
        let list: AnyElement = if n == 0 {
            // Inbox has an honest next step; Today and Pinned
            // have none a page button can honestly offer, so they stay text-only.
            div()
                .px(px(40.))
                .pt(px(20.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.))
                .text_size(px(14.))
                .text_color(ink3)
                .child("Nothing here yet")
                .children(matches!(kind, Quick::Inbox).then(|| {
                    crate::design::Button::ghost("quick-empty-new")
                        .debug_name("quick-empty-new")
                        .sized(crate::design::ButtonSize::Sm)
                        .label(crate::settings::tr("新建笔记", "New note"))
                        .on_click(cx.listener(|w, ev: &ClickEvent, window, cx| {
                            w.new_note_from_button(ev.click_count(), window, cx)
                        }))
                }))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .mb(px(bottom_room))
                .px(px(40.))
                // the rows share the labels' 880, so their columns line up with Note, In and Edited
                .child(
                    div().max_w(px(880.)).h_full().w_full().child(
                        uniform_list(
                            match kind {
                                Quick::Today => "today-rows",
                                Quick::Inbox => "inbox-rows",
                                Quick::Pinned => "pinned-rows",
                            },
                            n,
                            cx.processor(move |w, range: std::ops::Range<usize>, _, cx| {
                                let ids = &ids;
                                range
                                    .map(|i| {
                                        let Some(e) = ids.get(i).and_then(|ix| w.entries.get(*ix))
                                        else {
                                            return div().into_any_element();
                                        };
                                        w.quick_note_row(kind, e, compact, cx)
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&scroll)
                        .size_full(),
                    ),
                )
                .into_any_element()
        };
        let slide = crate::delu_mobile::metrics::slide();
        // Item 45 (round 3) and item 2 (round 4): on a phone the quick pages
        // carry the note dock's own search button and New note pen in their
        // places (bottom-left, the dock's padding and 8 px gap), so Today,
        // Inbox and Pinned are searchable and writable with the sidebar
        // closed, on a phone too. Wide panes already carry the header search
        // trigger. On Inbox the pen makes its note there (the current place).
        let dock_search = compact.then(|| {
            let env = crate::delu_mobile::env(cx);
            let ws = cx.entity().downgrade();
            div()
                .absolute()
                .left(px(crate::delu_mobile::bottom_bar::bar_pad(env.size.0)))
                .bottom(px(crate::delu_mobile::insets::page_foot(8.)))
                .flex()
                .gap(px(8.))
                .child(crate::delu_mobile::bottom_bar::phone_search_button(
                    crate::delu_mobile::bottom_bar::dock_width(env.size.0),
                    std::rc::Rc::new(|window: &mut Window, cx: &mut App| {
                        window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
                    }),
                ))
                .child(crate::delu_mobile::bottom_bar::phone_new_note_button(
                    self.new_note_tip(),
                    std::rc::Rc::new(move |window: &mut Window, cx: &mut App, n: usize| {
                        let _ = ws.update(cx, |w, cx| w.new_note_from_button(n, window, cx));
                    }),
                ))
                .into_any_element()
        });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(crate::design::motion::slide_x(slide, heading))
            .child(crate::design::motion::slide_x(slide, cols))
            .child(crate::design::motion::slide_x(slide, list))
            .children(dock_search)
            .into_any_element()
    }

    /// One row of a quick page: 40 px (under a finger 48 on a phone and 44 on a tablet,
    /// design-notes 11.5), a hairline above, the page glyph and the title, the folder it is in,
    /// and when it was last written.
    fn quick_note_row(
        &self,
        kind: Quick,
        e: &Entry,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink3 = c(Token::Ink3);
        let open_key = e.key();
        let name = crate::note_name::of(e);
        let folder = e
            .meta
            .parent
            .as_ref()
            .and_then(|p| self.entries.iter().find(|x| &x.id == p))
            .map(|x| crate::settings::display_title(&x.title))
            .unwrap_or_else(|| "notes".to_string());
        div()
            .id(SharedString::from(format!(
                "{}-row-{}-{}",
                kind.slug(),
                e.top,
                e.id
            )))
            .debug_selector({
                let slug = kind.slug();
                let probe_id = e.id.clone();
                move || format!("{slug}-row-{probe_id}")
            })
            .w_full()
            .h(px(match (crate::delu_mobile::touch_targets(), compact) {
                (false, _) => 40.,
                (true, false) => 44.,
                (true, true) => 48.,
            }))
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(8.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .cursor_pointer()
            .hover(|d| d.bg(c(Token::Paper3).opacity(0.6)))
            .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                w.open_entry(&open_key, window, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    // the page glyph carries its own 10 px after it (design `.nv-list .lr .t`)
                    .gap(px(0.))
                    .text_size(px(13.5))
                    .child(crate::search::doc_icon_named(crate::search::file_glyph(
                        &e.meta,
                    )))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .when(name.by != Named::Title, |d| d.text_color(ink3))
                            .child(name.text),
                    ),
            )
            .children((!compact).then(|| {
                div()
                    .w(px(190.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(ink3)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(icon("folder", 14., ink3))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(folder),
                    )
            }))
            .child(
                div()
                    .w(px(110.))
                    .flex_none()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(11.))
                    .text_color(ink3)
                    .whitespace_nowrap()
                    .child(crate::ui::when(e.meta.modified)),
            )
            .into_any_element()
    }

    /// The shell's popovers: the library switcher's menu. The cadence menu left with the
    /// margin header; Settings and the palette carry the schedule now.
    pub(crate) fn shell_menus(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.library_menu(window, cx).into_iter().collect()
    }

    /// Esc on an open library or Graph scope menu shuts it: whether one was open. These are the top layer
    /// over a drawer, so they go before the drawer does.
    pub(crate) fn close_shell_menus(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.shell.lib_open || self.gx.scope.open;
        self.shell.lib_open = false;
        self.gx.scope.open = false;
        if was {
            cx.notify();
        }
        was
    }

    /// Where the library switcher's button was drawn last (the render tests read it).
    #[cfg(test)]
    pub(crate) fn library_trigger_bounds(&self) -> Option<Bounds<Pixels>> {
        self.shell.lib_bounds.get()
    }

    /// The library name with its chevron as a menu trigger: the button's bounds are kept for the menu, and a
    /// press toggles it (a second press closes: the outside-press dismissal leaves the button alone).
    pub(crate) fn library_trigger(
        &self,
        el: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rec = self.shell.lib_bounds.clone();
        let el = el
            .relative()
            .cursor_pointer()
            .child(
                canvas(move |b, _, _| rec.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_click(cx.listener(|w, _: &ClickEvent, _, cx| {
                w.shell.lib_open = !w.shell.lib_open;
                cx.notify();
            }));
        crate::design::focus::control(el, 6., false, false, false, window, cx)
    }

    /// A library picked from the sidebar's menu: it is the one in front from here on.
    pub(crate) fn pick_library(&mut self, key: &str, cx: &mut Context<Self>) {
        self.shell.lib_open = false;
        self.store.set_active_top(key);
        // Also when it was in front already: the choice is remembered for the next start.
        cx.defer(crate::settings::top_switched);
        self.reveal_library();
        self.graph_soon(cx);
        cx.notify();
    }

    /// The menu's choice: a page of another library gives way to the chosen one's own page (saved
    /// first), so nothing on screen speaks for the library left behind.
    pub(crate) fn choose_library(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.give_way_to(key, window, cx);
        self.pick_library(key, cx);
    }

    /// Library `key` comes to the front: a page of another gives way to its own page (saved first).
    pub(crate) fn give_way_to(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let other = |id: &String| self.store.top_of(id).is_some_and(|t| t != key);
        let gives_way = match self.view {
            View::Doc => self.current.as_ref().is_some_and(other),
            View::Folder => self.folder_current.as_ref().is_some_and(other),
            // The Graph is one library's.
            View::Graph => self.store.active_top().as_deref() != Some(key),
            View::Lines => self.lines.as_ref().is_some_and(|p| p.held.folder() != key),
            _ => false,
        };
        if gives_way {
            let page = EntryKey::new(key, &crate::shared_store::top_row(key));
            self.open_folder(&page, window, cx);
        }
    }

    /// Every list brings the row of the library in front to its top when next drawn. With one
    /// library there is no such row.
    pub(crate) fn reveal_library(&mut self) {
        if self.store.shown_tops().len() > 1 {
            self.shell.reveal = u8::MAX;
        }
    }

    /// The row `list` still has to bring to its top.
    pub(crate) fn reveal_at(&self, list: LibraryList) -> Option<usize> {
        if self.shell.reveal & list as u8 == 0 {
            return None;
        }
        let row = crate::shared_store::top_row(&self.store.active_top()?);
        self.sidebar_model.rows.iter().position(|r| r.id == row)
    }

    /// [`Self::reveal_at`], done with once the library is listed (a list still loading is short).
    pub(crate) fn take_reveal(&mut self, list: LibraryList) -> Option<usize> {
        let at = self.reveal_at(list)?;
        if !self.store.loading() {
            self.shell.reveal &= !(list as u8);
        }
        Some(at)
    }

    /// The library menu under the library name: the libraries (top-level folders) with the one in front
    /// checked, then Add folder, Settings and Trash.
    fn library_menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::design::{MenuItem, MenuLabel, MenuSeparator, Popover, menu_w};
        // stays drawn for its exit (design/motion.md, "Slash menu and menus")
        let pres = crate::design::motion::presence("library-menu", 0, self.shell.lib_open, window);
        if self.shell.lib_open {
            self.library_menu_last.set(true);
        }
        if !pres.shown() {
            self.library_menu_last.set(false);
            return None;
        }
        // the sidebar is replaced by Settings' column, and leaving Settings takes no ghost along
        if self.view == View::Settings {
            return None;
        }
        let b = self.shell.lib_bounds.get()?;
        crate::design::menu::while_leaving(pres.leaving(), || {
            let close = |w: &mut Self, cx: &mut Context<Self>| {
                w.shell.lib_open = false;
                cx.notify();
            };
            let mut menu = Popover::new("library-menu")
                .debug_selector("library-menu")
                .menu()
                .w(px(menu_w::SM))
                .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
                .keyboard(crate::docmenu::on_ws(cx, close))
                .child(MenuLabel::new("Libraries"));
            let front = self.store.active_top();
            for (key, name, _, _) in self.store.shown_tops() {
                let label = if name.is_empty() {
                    "notes".to_owned()
                } else {
                    name
                };
                let on = front.as_deref() == Some(key.as_str());
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!("library-{key}")))
                        .label(label)
                        .checked(on)
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.choose_library(&key, window, cx);
                        })),
                );
            }
            menu = menu
                .child(MenuSeparator::new())
                .child(
                    MenuItem::new("library-add")
                        .icon("folder-plus")
                        .label("Add folder\u{2026}")
                        .shortcut(crate::shortcuts::hint(
                            "workspace::OpenFolder",
                            "\u{21e7}\u{2318}O",
                        ))
                        .on_click(cx.listener(|w, _, window, cx| {
                            w.shell.lib_open = false;
                            w.open_folder_dialog(window, cx);
                        })),
                )
                .child(
                    MenuItem::new("library-settings")
                        .debug_selector(|| "library-settings-row".into())
                        .icon("sliders")
                        .label("Settings")
                        .shortcut(crate::shortcuts::hint(
                            "workspace::OpenSettings",
                            "\u{2318} + ,",
                        ))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.shell.lib_open = false;
                            w.show_view(View::Settings, cx);
                        })),
                )
                .child(
                    MenuItem::new("library-tour")
                        .icon("circle-question")
                        .label("Getting started")
                        .on_click(cx.listener(|w, _, window, cx| {
                            w.shell.lib_open = false;
                            w.gs_reopen(window, cx);
                        })),
                )
                .child(
                    MenuItem::new("library-shortcuts")
                        .icon("keyboard")
                        .label("Keyboard shortcuts")
                        .shortcut(crate::shortcuts::hint(
                            "workspace::ToggleShortcuts",
                            "\u{2318} + /",
                        ))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.shell.lib_open = false;
                            w.shortcuts = true;
                            cx.notify();
                        })),
                )
                .child(
                    MenuItem::new("library-trash")
                        .icon("bin")
                        .label("Trash")
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.shell.lib_open = false;
                            w.show_view(View::Trash, cx);
                        })),
                );
            let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
            Some(
                deferred(
                    anchored()
                        .anchor(corner)
                        .position(pos)
                        .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                        .child(menu.fit(crate::design::room(pos, corner))),
                )
                .with_priority(2)
                .into_any_element(),
            )
        })
    }

    /// The window has no home page: with no note picked it opens the most recently edited one, unless the
    /// start is set to the Documents folder (Settings, General), which then shows its page.
    pub(crate) fn shell_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the phone's home is its library screen
        if self.view != View::Default
            || self.nav.landed_by_step()
            || crate::settings::prefs().start_folder
            || self.entries.is_empty()
            || self.shell.home_tries >= 3
            || crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
        {
            return;
        }
        self.shell.home_tries += 1;
        if let Some(row) = self.shell_latest() {
            self.open_key(&row, window, cx);
        }
    }

    /// A step to the library is the user's: the no-home page (see [`Self::shell_home`]) must not
    /// reopen the latest note under them (QA 54 B: a fresh note's Back looked like nothing).
    pub(crate) fn shell_hold_home(&mut self) {
        self.shell.home_tries = 3;
    }

    /// The top bar of the mockup: crumb on the left; the reader's state, Links, Check me and "more" on the right.
    /// `pane_w`: the width of the page pane (the status words go when it is narrow).
    /// `check_dy`: how far down the pear button sits on this frame (`Shell::check_hop`; 0 at rest).
    pub(crate) fn delu_top_bar(
        &self,
        pane_w: f32,
        check_dy: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let title = self
            .editor
            .as_ref()
            .map(|e| crate::settings::display_title(&e.read(cx).core.doc.title.text))
            .unwrap_or_default();
        let (folder, folder_page) = self.crumb_folder();
        let (ink, ink2, ink3) = (c(Token::Ink), c(Token::Ink2), c(Token::Ink3));
        // no note open (the last one was deleted): the reader's leftovers are not shown
        let reader =
            self.current.is_some() && self.reader.path.is_some() && self.reader.bridge.is_some();
        let env = crate::delu_mobile::env(cx);
        let touch = crate::delu_mobile::touch_targets();
        let medium = env.layout == crate::delu_mobile::Layout::Overlay;
        let bh = if touch { 44. } else { 28. };
        let long_status = !touch || (!medium && !self.sidebar_open);
        let reading = self.reader.busy();
        let status = self.reader.status_text(cx, cx.entity_id());
        // the worried mark while the status says that something Delu tried went wrong
        let bare = self.reader.bar_status(cx, cx.entity_id());
        let delu_mark = crate::delu_face::mark(bare.worried);
        // Pointing at the Delu mark says what is in use; nothing shows
        // beside Check me at rest.
        let header_sentence =
            crate::delu_settings::in_use_sentence(cx, &crate::settings::prefs().reader);
        let status = if touch && !long_status {
            status
                .split_once(" \u{b7} ")
                .filter(|(a, _)| a.starts_with("read to"))
                .map_or(status.clone(), |(_, b)| b.to_string())
        } else {
            status
        };
        // The hold is a state of the app, not a status line: the bar says it in the design's words
        // whatever the reader's status, and never folds it away (privacy-ux §3.3, QA 50 P2-1).
        // The bar has room for the short word only ("permission" beside the lock on a narrow
        // one); the sentence is in its popover.
        let held = self.reader.consent_held && reader;
        let held_short = matches!(
            env.layout,
            crate::delu_mobile::Layout::Compact | crate::delu_mobile::Layout::Overlay
        );
        let status = if held {
            if held_short {
                crate::delu_reader::state::say::PERMISSION_NARROW.to_owned()
            } else {
                crate::delu_reader::state::say::PERMISSION_SHORT.to_owned()
            }
        } else {
            status
        };
        let record_more = self.more_btn_bounds.clone();
        // From render time: an outside press has already shut the menu when the click arrives.
        let kbd = |color: Hsla| {
            crate::design::badge::key_hint_style(
                div()
                    .px(px(5.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(color)
                    .text_color(color),
            )
        };
        let show_toggle = crate::shell::chrome::bar_owns_toggle();
        // The bar's leading controls glide by the room's own edge (the pane's left edge moves the
        // whole sidebar's width, not the half a centred page glides): the breadcrumb, the pair and
        // the title land exactly where they sit once the room is in, and never enter the traffic
        // lights, instead of jumping on the landing frame (owner, 6 Dec 2026: every element moves
        // in step). The toggle is one box at `leading_inset` on every screen: the bar draws it
        // there while the room moves and hands it to the sidebar's header at the same pixel when
        // it lands (`chrome::bar_move`).
        let (toggle_dx, group_dx) = crate::shell::chrome::bar_move(true);
        // What room the bar has: the pane less what never folds, given out in
        // one fixed order by `bar_plan` (BarRoom). Every gap between controls
        // is counted here, once, and every element enters at its own size.
        let arrows_on = !self.focus_mode.on();
        let compact = env.layout == crate::delu_mobile::Layout::Compact;
        // Links shows on every bar but the phone's (its own top bar carries the same button).
        // At 700 and up it is whole (glyph, word) or the glyph alone, never gone and never
        // cut off (QA50, QA56): the glyph is a fixed cost, the word is the upgrade.
        let chip_counts = self.gx_chip(cx).filter(|_| !compact);
        let has_links = chip_counts.is_some();
        let links_count = chip_counts.map(|(all, _)| all).unwrap_or(0);
        let gap = f32::from(crate::shell::chrome::gap());
        // Measured in the render tests: 100 px at the tablet size, 131 with the key cap the
        // two-pane touch bar shows, 113 on the desktop (the frames' 112). The key cap
        // appears at 1000, so its width is reserved below that too: nothing the bar
        // draws may shrink when a later control appears.
        // The cap writes `⌘↵` on a Mac and `Ctrl+Enter` elsewhere (`shortcuts::keys`), and the
        // button is as wide as its cap: the constants are the Mac's, so the cap's own width
        // beyond the Mac's is added (nothing on a Mac), or the title would pay for it.
        let cap_extra = if touch && !env.layout.docked() {
            0.
        } else {
            (crate::design::badge::key_hint_w(window, crate::shortcuts::keys("\u{2318}\u{21b5}"))
                - crate::design::badge::key_hint_w(window, "\u{2318}\u{21b5}"))
            .max(0.)
        };
        let check_w = cap_extra
            + if touch && env.layout.docked() {
                131.
            } else if touch {
                100.
            } else {
                113.
            };
        // Without the `voice` feature the mic takes no room at all.
        let voice_on = cfg!(feature = "voice");
        let mic_full = if touch { 98. } else { 88. };
        let mic_icon = if !voice_on {
            0.
        } else if compact {
            mic_full
        } else if touch {
            44.
        } else {
            28.
        };
        // The compact New note button stands in for the sidebar's row whenever
        // no sidebar is beside the page (§11.3); its pen never leaves. On an
        // empty folder it stands down (the centred block owns the page). The
        // controls stay out for the whole of the sidebar's move, both ways: the
        // room's width changes frame by frame, and a control coming back mid-way
        // would fold the folder under a resting title (the motion tests pin it).
        let beside = crate::delu_mobile::sidebar_beside(env.layout, self.sidebar_open)
            || crate::delu_mobile::metrics::sidebar_moving();
        let show_new = !compact && !beside && !self.empty_folder_showing();
        // The search icon joins the fixed side too (owner, 2026-12-15): with the
        // sidebar closed it never leaves; the field is its upgrade.
        let show_palette = !compact && !beside;
        // Measured, not estimated: the same string is laid out by the same font at the same size
        // (QA 47: the estimate said the title fit at 1000 and the web's font cut it).
        let size = if touch { 14.5 } else { UI };
        let title_w =
            bar_text_w(window, &title, size, FontWeight(600.)).clamp(TITLE_MIN, TITLE_MAX);
        // The design's fold order (design/design-notes.md §11.3): below 1000 the folder leaves
        // the crumb, so it takes no room there.
        let note = self.current.is_some() || self.fresh_note().is_some();
        let folder_can_show = !medium && note && !folder.is_empty();
        let crumb_w = if folder_can_show {
            // the folder, its 4 px padding, the 8 px gaps around the chevron and the chevron itself
            bar_text_w(window, &folder, size, FontWeight::NORMAL) + FOLDER_CHROME
        } else {
            0.
        };
        // The state word shares the count's slot (owner, 2026-12-16): one of the
        // two is drawn, so the word is always drawn from 700 px. Only a word
        // longer than the slot asks for more, and that extra is paid by the
        // title first (bar_plan). Under 700 the mark and tooltip carry it.
        let word_shown = reader && pane_w >= 700. && !held && !bare.word.is_empty();
        let words_w = if reader {
            let size = if touch { 13.5 } else { 12.5 };
            if held {
                let n = self.reader.comment_count();
                let counter = if n == 1 {
                    "1 comment".to_owned()
                } else {
                    format!("{n} comments")
                };
                let full = if long_status {
                    format!("Delu \u{b7} {status}")
                } else {
                    status.clone()
                };
                // the 8 px gaps before and after the held words
                let extra = (bar_text_w(window, &full, size, FontWeight(600.))
                    - bar_text_w(window, &counter, size, FontWeight(600.)))
                .max(0.);
                if extra > 0. {
                    8. + STATUS_GAP + extra
                } else {
                    0.
                }
            } else if word_shown {
                // the slot after the mark and its 8 px gap is 64 px wide: a word
                // and the gap after it beyond that are the only extra
                (bar_text_w(window, &bare.word, size, FontWeight(600.)) + STATUS_GAP - 64.).max(0.)
            } else {
                0.
            }
        } else {
            0.
        };
        // One gap between each pair of controls the row draws, groups' own
        // rows included: the whole of what the flex row spends on gaps.
        let target = crate::shell::chrome::target();
        let toggle_w = if show_toggle { target } else { 0. };
        let arrows_w = if arrows_on {
            crate::shell::chrome::arrows_w()
        } else {
            0.
        };
        let status_base = if reader {
            24. + COUNTER_W + COUNTER_TEXT
        } else {
            0.
        };
        let links_base = if has_links { 33. } else { 0. };
        let more_w = if self.current.is_some() { target } else { 0. };
        // A shared note says so beside its menu; it never folds.
        let shared = self
            .current
            .clone()
            .is_some_and(|id| self.share_marked(&id, cx));
        let mark_w = if shared { target } else { 0. };
        let pen_w = if show_new { bh } else { 0. };
        let palette_icon = if show_palette { bh } else { 0. };
        let mic_base = if reader && voice_on { mic_icon } else { 0. };
        let widths = toggle_w
            + arrows_w
            + crate::shell::chrome::TITLE_GAP
            + BAR_GAP
            + palette_icon
            + status_base
            + links_base
            + mic_base
            + if reader { check_w } else { 0. }
            + pen_w
            + more_w
            + mark_w;
        let group_children = 2 + usize::from(arrows_on);
        let row_children = 2 // the group and the spacer
            + usize::from(show_toggle)
            + usize::from(show_palette)
            + usize::from(reader)
            + usize::from(has_links)
            + usize::from(mic_base > 0.)
            + usize::from(reader)
            + usize::from(show_new)
            + usize::from(shared)
            + usize::from(self.current.is_some());
        // The held words are a state of the app, not a foldable status (privacy-ux
        // §3.3): they are part of the fixed side, so they never go.
        let held_w = if held { words_w } else { 0. };
        let fixed = f32::from(crate::shell::chrome::lead())
            + f32::from(crate::shell::chrome::bar_pr())
            + widths
            + held_w
            + gap * ((row_children - 1) + (group_children - 1)) as f32;
        let word_of =
            |window: &mut Window, text: &str| bar_text_w(window, text, 12.5, FontWeight(600.));
        let new_words = if show_new {
            let word = bar_text_w(
                window,
                crate::settings::tr("新建笔记", "New note"),
                if touch { 14.5 } else { 12.5 },
                FontWeight(600.),
            );
            // the labelled button (10 + 16 + 6 + word + 10) beyond the pen
            (word + 42. - bh).max(0.)
        } else {
            0.
        };
        let links_words = if has_links {
            // the word beyond the glyph-only pill, its own 6 px gap included
            word_of(window, "Connections") + 6.
        } else {
            0.
        };
        let room = BarRoom {
            width: pane_w,
            fixed,
            title_min: TITLE_MIN,
            title: title_w,
            folder: crumb_w,
            new_words,
            field_min: if show_palette { 120. } else { 0. },
            field_full: if show_palette {
                if touch { 200. } else { 216. }
            } else {
                0.
            },
            field_icon: palette_icon,
            field_lead: if reader { STATUS_GAP } else { 0. },
            words: if held { 0. } else { words_w },
            links: links_words,
            mic_icon: mic_base,
            mic_label: if reader && voice_on {
                (mic_full - mic_icon).max(0.)
            } else {
                0.
            },
            mic_first: env.layout.docked() && !touch,
        };
        let mut plan = bar_plan(room);
        if compact && voice_on {
            plan.mic = true;
            plan.mic_label = true;
        }
        let mic_label = plan.mic_label;
        let (show_folder, show_status) = (plan.folder > 0. && folder_can_show, word_shown || held);
        let worded = show_status && (held || !bare.word.is_empty());
        // The count keeps the slot when no state word does: the word takes its
        // place (owner, 2026-12-16), and the face is the last thing left.
        let counter = reader
            .then(|| self.reader.comment_count())
            .filter(|n| *n > 0);
        // The bar's sentence popover: every word that carries one opens it
        // (a stop's reason with its helping button, the everything-off line
        // with its way to Settings, a failure or a wait with just the
        // sentence), hung from the status cluster. The sentence and its
        // button come from the one function the phone sheet draws too.
        let sentence = self.bar_sentence(cx, cx.entity_id());
        let stopped_pop: Option<AnyElement> = if self.reader.stopped_open
            && let Some((tip, action)) = sentence
        {
            self.reader.status_bounds.borrow().as_ref().map(|bounds| {
                let b = *bounds;
                let close = |w: &mut Self, cx: &mut Context<Self>| {
                    w.reader.stopped_open = false;
                    cx.notify();
                };
                let mut pop = crate::design::menu::Popover::new("reader-sentence")
                    .debug_selector("reader-sentence")
                    .padded()
                    .w(px(320.))
                    .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
                    .keyboard(crate::docmenu::on_ws(cx, close))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .text_color(ink)
                            .child(tip),
                    );
                // Stop is never the main button: nobody is invited to stop.
                let second = action.is_some_and(|a| !a.is_main(false));
                let action: Option<AnyElement> = action.map(|a| {
                    use crate::delu_reader::state::SentenceAction as A;
                    let (id, label) = match a {
                        A::OpenSettings => ("reader-off-settings", "Open settings"),
                        A::SetUp => ("reader-sentence-setup", "Set up"),
                        A::ChangeModel => ("reader-stopped-change", "Change model"),
                        A::TryAgain => ("reader-stopped-retry", "Try again"),
                        A::Review => ("reader-sentence-review", "Review"),
                        A::Stop => ("reader-sentence-stop", "Stop"),
                    };
                    let button = if a.is_main(false) {
                        crate::design::Button::primary(id)
                    } else {
                        crate::design::Button::outline(id)
                    };
                    button
                        .label(label)
                        .debug_name("reader-sentence-action")
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.reader.stopped_open = false;
                            w.dismiss_soft_keyboard(window, cx);
                            match a {
                                A::TryAgain => w.reader_check_me(cx),
                                A::Review => crate::delu_consent::review(cx),
                                A::Stop => {
                                    w.reader_stop_anything(cx);
                                }
                                _ => w.open_reader_settings(false, window, cx),
                            }
                        }))
                        .into_any_element()
                });
                if let Some(action) = action {
                    pop = pop.child(
                        div()
                            .flex()
                            .justify_end()
                            .when(second, |d| {
                                d.debug_selector(|| "reader-sentence-second".into())
                            })
                            .child(action),
                    );
                }
                let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                deferred(
                    anchored()
                        .anchor(corner)
                        .position(pos)
                        .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                        .child(pop),
                )
                .with_priority(2)
                .into_any_element()
            })
        } else {
            None
        };
        // The status popover (item 77): with no comments to show, the Delu
        // button opens the last state in words and Check me, hung from the
        // same cluster as the stopped popover.
        let status_pop: Option<AnyElement> = if bare.word != "stopped" && self.reader.status_open {
            (*self.reader.status_bounds.borrow()).map(|b| {
                let close = |w: &mut Self, cx: &mut Context<Self>| {
                    w.reader.status_open = false;
                    cx.notify();
                };
                // One plain line and the one button that moves the state
                // (PO follow-up 2): Set up when no AI is connected, Review
                // permission under the consent hold, Check me elsewhere.
                let (line, action) = self.reader.status_popover(cx, cx.entity_id());
                let mut pop = crate::design::menu::Popover::new("reader-status-pop")
                    .debug_selector("reader-status-pop")
                    .padded()
                    .w(px(320.))
                    .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
                    .keyboard(crate::docmenu::on_ws(cx, close))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .text_color(ink)
                            .child(line),
                    );
                // One button that does what it says (follow-up H1): Stop
                // while a read runs, none on a read-only note.
                let btn_row = match action {
                    Some(crate::delu_reader::state::StatusAction::OpenAiSettings) => div()
                        .flex()
                        .justify_end()
                        .child(
                            crate::design::Button::primary("reader-status-setup")
                                .label("Set up")
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.reader.status_open = false;
                                    w.dismiss_soft_keyboard(window, cx);
                                    w.open_reader_settings(false, window, cx);
                                })),
                        )
                        .into_any_element(),
                    Some(crate::delu_reader::state::StatusAction::ReviewConsent) => div()
                        .flex()
                        .justify_end()
                        .child(
                            crate::design::Button::primary("reader-status-consent")
                                .label("Review permission")
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    w.reader.status_open = false;
                                    crate::delu_consent::review(cx);
                                })),
                        )
                        .into_any_element(),
                    Some(crate::delu_reader::state::StatusAction::Stop) => div()
                        .flex()
                        .justify_end()
                        .child(
                            crate::design::Button::primary("reader-status-stop")
                                .label("Stop")
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.reader.status_open = false;
                                    w.dismiss_soft_keyboard(window, cx);
                                    w.reader_stop_anything(cx);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                    Some(_) => div()
                        .flex()
                        .justify_end()
                        .child(
                            crate::design::Button::primary("reader-status-check")
                                .label("Check me")
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.reader.status_open = false;
                                    w.dismiss_soft_keyboard(window, cx);
                                    w.reader_check_me(cx);
                                })),
                        )
                        .into_any_element(),
                    None => div().into_any_element(),
                };
                pop = pop.child(btn_row);
                let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                deferred(
                    anchored()
                        .anchor(corner)
                        .position(pos)
                        .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                        .child(pop),
                )
                .with_priority(2)
                .into_any_element()
            })
        } else {
            None
        };
        // The Connections button: 26 high, pill, --paper-3, the graph glyph and the word "Connections" —
        // no counts, no tension tile. Open, it keeps an inset 1.5 px --rule-3 outline so
        // nothing moves; pressed, it sits 1 px lower. A narrow bar drops it whole.
        // The palette trigger in the plan's form: field when the room allows, else the
        // search glyph at bar height. Absent beside the sidebar and on the phone bar.
        let palette_el: Option<AnyElement> = if plan.palette_field {
            Some(crate::folder_page::header::palette_trigger(
                cx,
                plan.palette_w,
            ))
        } else if plan.palette_icon {
            // Tab reachable like its field form (F5): the shared focus path's tab
            // stop and ring, reporting its bounds for the keys. It is the only
            // pointer way into search with the sidebar closed, so a keyboard
            // user must be able to land on it too.
            Some(
                crate::design::focus::focusable(
                    div()
                        .id("palette-trigger-icon")
                        .debug_selector(|| "palette-trigger-icon".into())
                        .no_drag()
                        .flex_none()
                        .size(px(bh))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(ink3)
                        .hover(|s| s.bg(c(Token::Paper3)))
                        .tip(
                            crate::settings::tr("搜索或做任何事…", "Search or do anything…"),
                            Some(crate::shortcuts::hint("workspace::FocusSearch", "⌘K")),
                        )
                        .on_click(cx.listener(|w, _, window, cx| w.open_search(window, cx)))
                        .child(glyph("dl-search", ink3)),
                    6.,
                )
                .report_bounds()
                .into_any_element(),
            )
        } else {
            None
        };
        let links_el = (has_links && (plan.links || plan.links_icon)).then(|| {
            let on = self.gx.note_connections;
            let icon_only = !plan.links;
            // One name in both forms, the count included when there is one:
            // the tooltip and the screen-reader label never change with
            // the fold. No count is drawn (slice D: a dot, no badge), and the
            // name says what the dot is there for.
            // One name with the panel it opens (PO-FINDINGS 6): the button
            // says "Connections", as the panel at its head does.
            let name = connections_name(links_count, self.gx_live_dot());
            let el = div()
                .id("tb-conn")
                .debug_selector(|| "tb-conn".into())
                .role(Role::Button)
                .aria_label(name.clone())
                .tip(&name, None)
                .no_drag()
                .relative()
                .h(px(if icon_only {
                    if touch { bh } else { 28. }
                } else if touch {
                    bh
                } else {
                    26.
                }))
                .when(icon_only, |d| d.min_w(px(28.)).min_h(px(28.)))
                .pl(px(8.))
                .pr(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .bg(c(Token::Paper3))
                .text_size(px(12.5))
                .font_weight(FontWeight(600.))
                .text_color(ink)
                .flex_none()
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(c(Token::Paper3)))
                .active(|s| s.top(px(1.)))
                .child(
                    div()
                        .flex_none()
                        .relative()
                        .child(glyph("dl-graph", ink3))
                        // a 6 px ink dot, no badge: on the glyph, clear of the word
                        .when(self.gx_live_dot(), |d| {
                            d.child(
                                div()
                                    .debug_selector(|| "tb-conn-live-dot".into())
                                    .absolute()
                                    .top(px(-1.))
                                    .right(px(-2.))
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(ink),
                            )
                        }),
                )
                .children(plan.links.then(|| {
                    div()
                        .debug_selector(|| "tb-conn-label".into())
                        .child("Connections")
                }))
                .when(on, |d| {
                    d.child(
                        div()
                            .debug_selector(|| "tb-conn-open".into())
                            .absolute()
                            .top(px(1.5))
                            .left(px(1.5))
                            .right(px(1.5))
                            .bottom(px(1.5))
                            .rounded_full()
                            .border_1()
                            .border_color(c(Token::Rule3)),
                    )
                })
                .on_click(cx.listener(|w, ev: &gpui::ClickEvent, window, cx| {
                    if matches!(ev, gpui::ClickEvent::Keyboard(_)) {
                        w.gx_toggle_panel_by_key(window, cx)
                    } else {
                        w.gx_toggle_panel(window, cx)
                    }
                }));
            // The same focus ring in both forms (the glyph alone is a full
            // button: tab stop, ring, 28 px target, tooltip and name).
            crate::design::focus::control(
                el,
                if touch {
                    bh / 2.
                } else if icon_only {
                    14.
                } else {
                    13.
                },
                false,
                false,
                false,
                window,
                cx,
            )
        });
        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".into())
            .h(px(crate::shell::chrome::bar_h()))
            .flex_none()
            .flex()
            .items_center()
            .gap(crate::shell::chrome::gap())
            .pr(crate::shell::chrome::bar_pr())
            .border_b_1()
            .border_color(c(Token::Rule))
            .pl(crate::shell::chrome::lead())
            .title_bar()
            .when(show_toggle, |d| {
                d.child(crate::shell::chrome::by(
                    toggle_dx,
                    crate::shell::chrome::sidebar_toggle(
                        self,
                        crate::shell::chrome::Toggle::Library,
                        cx,
                    ),
                ))
            })
            .child(crate::shell::chrome::by(
                group_dx,
                div()
                    .flex_1()
                    .min_w_0()
                    // Opening, the cluster paints right of its laid-out box while the reader
                    // status stays on the pane's right edge: the right margin gives the travel
                    // back, so the crumb ends where the status starts on every frame instead of
                    // printing over the words (Web QA 63). The close moves left and keeps the
                    // room. The title ellipsizes as the room is taken.
                    .mr(px(f32::from(group_dx).max(0.)))
                    .flex()
                    .items_center()
                    .gap(crate::shell::chrome::gap())
                    .when(arrows_on, |d| {
                        d.child(self.nav_arrows(crate::delu_mobile::touch_targets(), cx))
                    })
                    .child(div().flex_none().w(px(crate::shell::chrome::TITLE_GAP)))
                    // the shared crumb: 13 / 650 with a pointer, 14.5 at touch density, cut with an
                    // ellipsis; it takes what the right side leaves
                    .child(
                        crate::shell::chrome::crumb()
                            .debug_selector(|| "top-bar-crumb-row".into())
                            .flex_1()
                            .children(show_folder.then(|| {
                                // The plan's segment, cut with an ellipsis: the
                                // folder gives way by the rule, the title keeps
                                // its minimum, and the full name is on hover.
                                let word = crate::shell::chrome::crumb_word(folder.clone())
                                    .id("top-bar-crumb")
                                    .no_drag()
                                    .max_w(px((plan.folder - (FOLDER_CHROME - 8.)).max(0.)))
                                    .px(px(4.))
                                    .rounded(px(4.))
                                    .tip(&folder, None)
                                    .debug_selector(|| "top-bar-crumb".into());
                                let Some(page) = folder_page else {
                                    return word.into_any_element();
                                };
                                let word = word.cursor_pointer().hover(|s| s.text_color(ink));
                                crate::design::focus::focusable(word, 4.)
                                    .on_click(cx.listener(move |w, _, window, cx| {
                                        w.dismiss_soft_keyboard(window, cx);
                                        w.open_above(&page, window, cx)
                                    }))
                                    .into_any_element()
                            }))
                            .children(show_folder.then(|| glyph("dl-chev-r", ink3)))
                            .child(
                                crate::shell::chrome::crumb_title_named(title, "top-bar-title")
                                    // The plan's title, exactly: room it did not
                                    // give is room no later step may claim.
                                    .max_w(px(plan.title)),
                            ),
                    ),
            ))
            // 16 px stay between the title and the reader status
            .child(div().flex_none().w(px(BAR_GAP)))
            // Outside the reader block below: the palette entry must not vanish with the
            // reader off.
            .children(palette_el)
            .when(reader, |d| {
                // Comments tucked behind the margin toggle (no column beside the text).
                let tucked = crate::delu_mobile::metrics::current_shape()
                    != crate::delu_mobile::metrics::MarginShape::Column;
                // No AI connected: the bar says only "Delu" and its press goes
                // where an AI is connected, not to a sentence.
                let opens_sentence = !bare.tip.is_empty() && !self.reader.no_ai();
                let cluster = div()
                    .id("reader-status")
                    .debug_selector(|| "reader-status".into())
                    // Its click opens a page with a bar of its own: never the bar's press.
                    .no_drag()
                    .relative()
                    .role(Role::Button)
                    // The state and the count in one name: on screen a state
                    // word takes the count's place.
                    .aria_label(SharedString::from(status_name(
                        if held {
                            crate::delu_reader::state::say::PERMISSION_SHORT
                        } else {
                            &bare.word
                        },
                        self.reader.comment_count(),
                    )))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(STATUS_GAP))
                    .when(plan.palette_field, |d| d.ml(px(STATUS_GAP)))
                    .text_size(px(if touch { 13.5 } else { 12.5 }))
                    .text_color(ink3)
                    .whitespace_nowrap()
                    .child(match &header_sentence {
                        Some(s) => div()
                            .id("reader-mark-tip")
                            .debug_selector(|| "reader-mark-tip".into())
                            .flex_none()
                            .aria_label(SharedString::from(s.clone()))
                            .tip(s.as_str(), None)
                            .child(glyph(delu_mark, ink2))
                            .into_any_element(),
                        None => glyph(delu_mark, ink2).into_any_element(),
                    })
                    .children(
                        counter
                            .filter(|_| !self.reader.consent_held && !word_shown)
                            .map(|n| {
                                div()
                                    .debug_selector(|| "reader-count".into())
                                    .font_weight(FontWeight(600.))
                                    .text_color(ink2)
                                    .child(crate::plural::counted(n, "comment"))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .items_center()
                            .min_w_0()
                            // The count is followed by the row's gap; a word in
                            // its place keeps that much after it.
                            .when(worded, |d| d.pr(px(STATUS_GAP)))
                            .children(worded.then(|| {
                                div()
                                    .debug_selector(|| "reader-state-word".into())
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .when(held, |d| d.debug_selector(|| "reader-held".into()))
                                    .children(held.then(|| crate::design::icon("lock", 12., ink3)))
                                    // Even gaps around the dot: gap, dot, gap, word.
                                    .children((held && long_status).then(|| div().child("\u{b7}")))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .when(held, |d| {
                                                d.debug_selector(|| "reader-held-words".into())
                                            })
                                            .child(if held {
                                                status.clone()
                                            } else {
                                                bare.word.clone()
                                            }),
                                    )
                            })),
                    )
                    .when(!bare.tip.is_empty() && !held, |d| d.tip(&bare.tip, None))
                    // A word with a sentence opens it. A bare word does what
                    // the Delu button does: the first comment, or with none the
                    // status window (with no AI connected, Settings).
                    .cursor_pointer()
                    .on_click(cx.listener(move |w, _, window, cx| {
                        if !opens_sentence {
                            w.reader_toggle_margin(window, cx);
                        } else if w.consent_banner_up(cx, cx.entity_id()) {
                            // the banner already says it: act on it
                            w.reader_permission_press(tucked, window, cx);
                        } else {
                            w.reader.status_open = false;
                            w.reader.stopped_open = !w.reader.stopped_open;
                            cx.notify();
                        }
                    }))
                    .child({
                        let cell = self.reader.status_bounds.clone();
                        canvas(move |b, _, _| *cell.borrow_mut() = Some(b), |_, _, _, _| {})
                            .absolute()
                            .inset_0()
                    });
                d.child(crate::design::focus::focusable(cluster, 6.))
                    .children(stopped_pop)
                    .children(status_pop)
                    // the design's order: status, Connections, Check me, more (the schedule lives in
                    // Settings and the palette; a non-default choice rides the status words)
                    .children(links_el)
                    .children(
                        plan.mic
                            .then(|| self.voice_mic_button_in(touch, mic_label, cx)),
                    )
                    .child(crate::design::focus::focusable(
                        div()
                            .id("reader-check")
                            .debug_selector(|| "reader-check".into())
                            .no_drag()
                            .flex_none()
                            .whitespace_nowrap()
                            .relative()
                            .top(px(check_dy))
                            .h(px(bh))
                            .px(px(if touch { 14. } else { 10. }))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c(Token::HlEdge))
                            .bg(c(Token::Hl))
                            .text_color(c(Token::HlInk))
                            .text_size(px(if touch { 14.5 } else { 12.5 }))
                            .font_weight(FontWeight(650.))
                            .cursor_pointer()
                            .opacity(if reading { 0.6 } else { 1. })
                            .hover(|s| s.bg(c(Token::HlEdge)))
                            .on_click(cx.listener(|w, _, window, cx| {
                                w.dismiss_soft_keyboard(window, cx);
                                w.reader_check_me(cx)
                            }))
                            .child("Check me")
                            .children(
                                (pane_w >= 1000.
                                    && (!touch
                                        || env.layout.docked()
                                        || env.input.hardware_keyboard()))
                                .then(|| {
                                    kbd(c(Token::HlInk)).child(
                                        crate::shortcuts::keys("\u{2318}\u{21b5}").to_string(),
                                    )
                                }),
                            ),
                        6.,
                    ))
            })
            .children(show_new.then(|| {
                if plan.new_label {
                    self.new_note_top_labelled(bh, window, cx)
                } else {
                    self.new_note_compact("tb-new-note", bh, cx)
                }
            }))
            .when(shared, |d| {
                d.child(share_mark(if touch { 44. } else { 28. }, cx))
            })
            .when(self.current.is_some(), |d| {
                d.child(
                    crate::ui::header_icon("doc-more", "dots")
                        .aria_label("More")
                        .debug_selector(|| "doc-more".into())
                        .size(px(if touch { 44. } else { 28. }))
                        .relative()
                        .has_popup()
                        .selected(self.doc_menu)
                        .child(
                            canvas(move |b, _, _| record_more.set(Some(b)), |_, _, _, _| {})
                                .absolute()
                                .inset_0(),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |w, _, window, cx| {
                                cx.stop_propagation();
                                w.dismiss_soft_keyboard(window, cx);
                                w.doc_menu = !w.doc_menu;
                                w.doc_sub = None;
                                cx.notify();
                            }),
                        )
                        .on_click(crate::design::focus::keyboard_click(cx.listener(
                            move |w, _, window, cx| {
                                w.dismiss_soft_keyboard(window, cx);
                                w.doc_menu = !w.doc_menu;
                                w.doc_sub = None;
                                cx.notify();
                            },
                        ))),
                )
            })
    }

    /// The file of note `id` when it was opened where it is, outside every library.
    fn outside_file(&self, id: &str) -> Option<&std::path::Path> {
        let entry = self.listed(id)?;
        entry.meta.path.as_deref().map(std::path::Path::new)
    }

    /// The top bar's folder for the note in front, and the page a press on it opens (its row;
    /// the library's own row when the note sits at the top level). A file outside the library
    /// names the folder it is in, which has no page here.
    pub(crate) fn crumb_folder(&self) -> (String, Option<String>) {
        let current = self.current.as_deref();
        if let Some(dir) = current
            .and_then(|id| self.outside_file(id))
            .and_then(std::path::Path::parent)
        {
            let name = dir.file_name().unwrap_or(dir.as_os_str());
            return (name.to_string_lossy().into_owned(), None);
        }
        let named = |e: &crate::store::Entry| {
            (crate::settings::display_title(&e.title), Some(e.id.clone()))
        };
        // a new note that has no file yet: the folder it goes into
        if let Some(folder) = self.fresh_note().and_then(|f| f.folder())
            && crate::shared_store::top_of_row(folder.id()).is_none()
            && let Some(e) = self.entry_at(folder)
        {
            return named(e);
        }
        current
            .and_then(|id| {
                self.ancestors(id)
                    .into_iter()
                    .find(|e| crate::shared_store::top_of_row(&e.id).is_none())
                    .map(named)
            })
            .or_else(|| {
                // at the top of its library: that library, which is not always the first
                let tops = self.store.shown_tops();
                let own = match current {
                    Some(id) => self.store.top_of(id),
                    None => self.fresh_note().and_then(|_| self.store.active_top()),
                };
                tops.iter()
                    .find(|t| Some(&t.0) == own.as_ref())
                    .or(tops.first())
                    .map(|t| (t.1.clone(), self.top_crumb(&t.0)))
            })
            .unwrap_or_default()
    }

    /// Where the note in front is, as the status bar writes it.
    pub(crate) fn status_path(&self) -> String {
        self.current.as_deref().map_or_else(String::new, |id| {
            self.shown_path(id, crate::local_folders::paths_readable())
        })
    }

    /// Where note `id` is, as a person reads it: its path where `paths` are readable
    /// (`local_folders::paths_readable`), else the library's name and the file within it.
    pub(crate) fn shown_path(&self, id: &str, paths: bool) -> String {
        if let Some(file) = self.outside_file(id) {
            return match file.file_name() {
                Some(name) if !paths => name.to_string_lossy().into_owned(),
                _ => crate::ui::tilde(file),
            };
        }
        let Some(entry) = self.row_at(id).and_then(|i| self.entries.get(i)) else {
            return String::new();
        };
        let Some((key, top)) = self
            .store
            .top_of(id)
            .and_then(|k| self.store.top_path(&k).map(|top| (k, top)))
        else {
            return entry.meta.rel.clone();
        };
        let library = if paths {
            crate::ui::tilde(&top)
        } else {
            self.folder_name(&key)
        };
        format!("{library}/{}", entry.meta.rel)
    }

    /// The status bar of the mockup: path and saved state on the left, and "Not syncing" when
    /// Delu Sync waits for the person; words and format on the right.
    pub(crate) fn delu_status_bar(
        &mut self,
        safe_bottom: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ink3 = c(Token::Ink3);
        // A3: the pear breath, while it runs; the status word carries the state after.
        let pulse = self.save_pulse.and_then(|start| {
            match crate::shell::status_bar::pulse(crate::design::motion::since(start)) {
                Some(p) => {
                    window.request_animation_frame();
                    Some(p)
                }
                None => {
                    self.save_pulse = None;
                    None
                }
            }
        });
        let entry = self
            .current
            .as_deref()
            .and_then(|id| self.row_at(id))
            .and_then(|i| self.entries.get(i));
        let path = self.status_path();
        let markdown = entry.is_some_and(|e| e.meta.markdown);
        // counted once per (note, entries generation), not on every frame
        let words = entry.map_or(0, |e| {
            let key = (e.id.as_str(), self.entries.generation());
            let mut memo = self.words_memo.borrow_mut();
            if (memo.0.as_str(), memo.1) != key {
                *memo = (e.id.clone(), key.1, e.body.split_whitespace().count());
            }
            memo.2
        });
        let sync_sign = self.dsync_status_sign(cx);
        let saved = match &self.status {
            crate::app::SaveStatus::Saving => "saving\u{2026}",
            crate::app::SaveStatus::Failed(_) => "not saved",
            _ if self.unsaved => "saving\u{2026}",
            // The file is not text any more: nothing here is saved, and the note says why (§4.3).
            _ if !self.refused.is_empty()
                && self
                    .current
                    .as_deref()
                    .and_then(|id| self.open_refused_file(id))
                    .is_some() =>
            {
                "read only"
            }
            _ => "saved",
        };
        // The path and the saved state sit on the pane's left edge, which moves the whole
        // sidebar's width as the room opens or closes (the right-hand words and the count stay on
        // the window's right edge, so they do not move). Glide them by the same room every frame;
        // the box is widened leftwards so the slide is never clipped, and clipped at its right
        // end so a long path never draws over the words on the right.
        let (sb_w, side_p) = (
            crate::delu_mobile::metrics::sidebar_w(),
            crate::delu_mobile::metrics::sidebar_p(),
        );
        let room_dx = if crate::delu_mobile::metrics::beside() {
            -sb_w * side_p
        } else {
            sb_w * side_p
        };
        div()
            .relative()
            .h(px(28. + safe_bottom))
            .pb(px(safe_bottom))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .pl(px(20.))
            .pr(px(14.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(if safe_bottom > 0. { 11.5 } else { 11. }))
            .text_color(ink3)
            .whitespace_nowrap()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .ml(px(-sb_w))
                    .pl(px(sb_w))
                    .child(crate::design::motion::slide_x(
                        room_dx,
                        div()
                            .debug_selector(|| "status-path".into())
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(path),
                            )
                            .when(self.current.is_some(), |d| {
                                d.child(
                                    div()
                                        .when(cfg!(test), |d| {
                                            d.debug_selector(|| "status-saved".into())
                                        })
                                        .child(saved),
                                )
                            })
                            .children(sync_sign),
                    )),
            )
            .when(self.current.is_some(), |d| {
                d.child(
                    div()
                        .when(cfg!(test), |d| d.debug_selector(|| "status-words".into()))
                        .child(crate::plural::counted(words, "word")),
                )
            })
            .when(markdown, |d| {
                d.child(
                    div()
                        .when(cfg!(test), |d| d.debug_selector(|| "status-format".into()))
                        .child("Markdown"),
                )
            })
            .when_some(pulse, |d, p| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h(px(2.))
                        .w(relative(p.width))
                        .bg(c(Token::Hl).opacity(p.alpha))
                        .when(cfg!(test), |d| d.debug_selector(|| "save-pulse".into())),
                )
            })
    }
}

/// What the note header shows under the title: front matter chips and when it was edited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Props {
    pub(crate) chips: Vec<String>,
    /// Last edit, unix seconds.
    pub(crate) edited: Option<u64>,
    /// A new note without a file: the line keeps its room, with nothing in it.
    pub(crate) unmade: bool,
}

/// The status and tags of a Markdown front matter block, as chips ("draft", "#cities").
/// Read with delu_md's frontmatter helpers (X03-10) so comments, quotes and
/// flow lists parse the same way they do everywhere else.
pub(crate) fn chips(front: &str) -> Vec<String> {
    let wrapped;
    let front = if front.trim_start().starts_with("---") {
        front
    } else {
        wrapped = format!("---\n{front}\n---\n");
        &wrapped
    };
    let mut out = vec![];
    if let Some(status) = delu_md::frontmatter_get(front, "status") {
        let status = status.trim().to_string();
        if !status.is_empty() {
            out.push(status);
        }
    }
    for tag in delu_md::frontmatter_get_list(front, "tags").unwrap_or_default() {
        let t = tag.trim().trim_start_matches('#');
        if !t.is_empty() {
            out.push(format!("#{t}"));
        }
    }
    out
}

impl Workspace {
    /// Hands the open note's header its chips and edit time.
    pub(crate) fn shell_sync_props(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let props = Props {
            chips: chips(&self.store.front_matter_of(&self.store.key(&id))),
            edited: self
                .row_at(&id)
                .and_then(|i| self.entries.get(i))
                .map(|e| e.meta.modified)
                .filter(|m| *m > 0),
            unmade: false,
        };
        ed.update(cx, |e, cx| {
            if e.delu_props != props {
                e.delu_props = props;
                cx.notify();
            }
        });
        self.refresh_clash_info(cx);
    }
}

impl crate::editor::view::Editor {
    /// Under the title: mono chips for status and tags, then "edited 2 min ago" (design/mockup.html).
    pub(crate) fn props_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = &self.delu_props;
        let phone = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let edited = p.edited.map(|s| {
            format!(
                "{}{}",
                if phone { "" } else { "edited " },
                crate::ui::when(s)
            )
        });
        let property = self.clash_info.property.clone();
        if p.chips.is_empty() && edited.is_none() && property.is_none() && !p.unmade {
            return None;
        }
        let chips = div()
            .debug_selector(|| "note-props".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .pt(px(
                crate::delu_mobile::metrics::header_pad().map_or(10., |p| p.2)
            ))
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(11.5))
            .line_height(px(16.))
            .text_color(c(Token::Ink3))
            .children(p.chips.iter().map(|t| {
                div()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(c(Token::Rule))
                    .text_color(c(Token::Ink2))
                    .child(t.clone())
            }))
            .children(edited.map(|e| div().child(e)))
            .children(p.unmade.then(|| div().h(px(16.))));
        let mut col = div().flex().flex_col().w_full().child(chips);
        if let Some(prop) = &property {
            let block = self.property_clash().map(|(id, _)| id);
            let ringed = block.is_some_and(|id| self.clash_ringed(id));
            // A property pair draws here, in the properties area, not at the fence: this
            // device's value on its row, the other one hung under it (mockup-sync-clash
            // frame 7).
            // Each value is read in the order of the screen, with whose it is.
            let said = |id: &'static str, whose: &str, line: &str| {
                let value = line.split_once(':').map_or(line, |(_, v)| v).trim();
                div()
                    .id(id)
                    .role(Role::Label)
                    .aria_label(format!("{}{whose}: {value}", prop.key))
                    .font_family(crate::editor_theme::body_font())
                    .text_size(px(16.5))
                    .line_height(px(25.))
                    .child(value.to_string())
            };
            // Whose value comes first is not known: one label over both, as in the body.
            let known = self.clash_info.pair(prop.ordinal).known();
            let label = self.clash_label_el(prop.ordinal, ringed, cx);
            let (top, over) = if known {
                (None, Some(label))
            } else {
                (Some(label), None)
            };
            let other = div()
                .relative()
                .mt(px(10.))
                .pl(px(12.))
                .border_l_2()
                .border_color(c(if ringed { Token::Ink3 } else { Token::Rule2 }))
                .flex()
                .flex_col()
                .children(ringed.then(|| crate::editor::clash_ring("clash-ring", 7., 9.)))
                .children(over)
                .child(
                    said("clash-property-other", ", the other version", &prop.value)
                        .text_color(c(Token::Ink2)),
                );
            let key = div()
                .flex_none()
                .min_w(px(48.))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(11.5))
                .line_height(px(25.))
                .text_color(c(Token::Ink3))
                .child(prop.key.clone());
            let values = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .children(top)
                .child(
                    said(
                        "clash-property-own",
                        if known { ", yours" } else { "" },
                        &prop.own,
                    )
                    .debug_selector(|| "clash-property-own".into())
                    .text_color(c(Token::Ink)),
                )
                .child(other);
            col = col.child(
                div()
                    .mt(px(10.))
                    .px(px(14.))
                    .py(px(12.))
                    .flex()
                    .gap(px(12.))
                    .bg(c(Token::Well))
                    .border_1()
                    .border_color(c(Token::Rule))
                    .rounded(px(8.))
                    .child(key)
                    .child(values),
            );
        }
        Some(col.into_any_element())
    }
}

/// The header's mark of a note that has a link; it opens the Share panel.
pub(crate) fn share_mark(size: f32, cx: &mut Context<Workspace>) -> crate::design::Button {
    crate::ui::header_icon("share-mark", "link-chain")
        .debug_selector(|| "share-mark".into())
        .size(px(size))
        .on_click(cx.listener(|w, _, window, cx| w.open_share_panel(window, cx)))
}

#[cfg(test)]
mod tests {
    /// A bar asks whether its words fit before it draws them: the answer is for the
    /// system's text size, which the drawn text takes.
    #[gpui::test]
    fn a_measured_line_is_the_size_it_is_drawn_at(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| {
            let measure = |window: &gpui::Window| {
                super::bar_text_w(window, "Tensions", 13., gpui::FontWeight(600.))
            };
            crate::themes::set_system_text_scale(1.);
            let small = measure(window);
            crate::themes::set_system_text_scale(1.3);
            let large = measure(window);
            crate::themes::set_system_text_scale(1.);
            assert!(large > small * 1.25, "{small} {large}");
        });
    }

    use super::{chips, connections_name, status_name};

    /// The dot never stands unexplained: the button's name says what it is for.
    #[test]
    fn the_connections_name_explains_its_dot() {
        assert_eq!(connections_name(0, false), "Connections");
        assert_eq!(connections_name(1, false), "1 connection");
        assert_eq!(
            connections_name(12, true),
            "12 connections \u{b7} a note is near this paragraph"
        );
    }

    /// QA 21: a note renamed by its title is still listed in the sidebar after a reload, where the
    /// `Essays/*` line of `.delu/folder-order` shows only the children it names.
    #[test]
    fn a_renamed_note_stays_in_the_sidebar_after_a_reload() {
        use delu_doc::store::Store;
        let dir = delu_doc::test_dir::test_dir("delu-shell-order");
        for (rel, text) in [
            ("Essays/Alpha.md", "alpha\n"),
            ("Essays/Beta.md", "beta\n"),
            (
                ".delu/folder-order",
                "Essays/*\nEssays/Alpha\nEssays/Beta\n",
            ),
        ] {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let id = {
            let mut s = Store::open_at(dir.clone()).unwrap();
            let id = s
                .list()
                .iter()
                .find(|e| e.meta.rel == "Essays/Beta.md")
                .map(|e| e.id.clone())
                .unwrap();
            s.rename(&id, "Gamma").unwrap();
            id
        };
        // the reload: a new store, the order read again, nothing remembered by id
        let mut s = Store::open_at(dir.clone()).unwrap();
        let entries = s.list();
        let order: Vec<String> = std::fs::read_to_string(dir.join(".delu/folder-order"))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let rows: Vec<_> = entries
            .iter()
            .filter(|e| e.meta.folder.is_none())
            .map(|e| (e, 1))
            .collect();
        let shown = super::reorder(rows, &order, &Default::default(), &Default::default(), None);
        let names: Vec<&str> = shown.iter().map(|r| r.0.meta.rel.as_str()).collect();
        assert!(shown.iter().any(|r| r.0.id == id), "{names:?}");
        assert_eq!(names, ["Essays/Alpha.md", "Essays/Gamma.md"]);
    }

    /// QA 39: a subfolder made under a folder whose `Folder/*` line lists only some notes stays
    /// in the sidebar: the line curates notes ("Show n more" counts them), it does not hide
    /// structure the user just made.
    #[test]
    fn a_new_subfolder_stays_in_the_sidebar_under_a_folder_line() {
        use delu_doc::store::Store;
        let dir = delu_doc::test_dir::test_dir("delu-shell-subfolder");
        for (rel, text) in [
            ("Essays/Alpha.md", "alpha\n"),
            ("Essays/Beta.md", "beta\n"),
            (".delu/folder-order", "Essays/*\nEssays/Alpha\n"),
        ] {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        {
            let mut s = Store::open_at(dir.clone()).unwrap();
            let essays = s
                .list()
                .iter()
                .find(|e| e.meta.folder.is_some() && e.meta.rel == "Essays")
                .map(|e| e.id.clone())
                .unwrap();
            s.create_folder("Sub", Some(&essays)).unwrap();
        }
        // the reload: a new store, the order read again, nothing remembered by id
        let mut s = Store::open_at(dir.clone()).unwrap();
        let entries = s.list();
        let order: Vec<String> = std::fs::read_to_string(dir.join(".delu/folder-order"))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let mut rows: Vec<_> = entries
            .iter()
            .map(|e| (e, e.meta.rel.matches('/').count() + 1))
            .collect();
        rows.sort_by_key(|(e, d)| (*d, e.meta.rel.clone()));
        let shown = super::reorder(rows, &order, &Default::default(), &Default::default(), None);
        let names: Vec<&str> = shown.iter().map(|r| r.0.meta.rel.as_str()).collect();
        assert!(names.contains(&"Essays/Sub"), "{names:?}");
        assert!(names.contains(&"Essays/Alpha.md"), "{names:?}");
        assert!(!names.contains(&"Essays/Beta.md"), "{names:?}");
    }

    /// A note saved since the library's last listing keeps its `[[…]]` links for "Linked here",
    /// and a later save replaces them; one with no links keeps none.
    #[test]
    fn a_saved_notes_links_hold_until_the_next_listing() {
        let mut shell = super::Shell::default();
        shell.note_saved_wiki("b", 7, vec!["Target".into(), "Other|alias".into()]);
        assert_eq!(shell.saved_wiki_links("Target").get("b"), Some(&7));
        assert_eq!(shell.saved_wiki_links("Other").get("b"), Some(&7));
        assert!(shell.saved_wiki_links("Other#Heading").is_empty());
        assert!(shell.saved_wiki_links("Elsewhere").is_empty());
        // A later save replaces what the note's links were; one with no links keeps none.
        shell.note_saved_wiki("b", 9, vec!["Elsewhere".into()]);
        assert!(shell.saved_wiki_links("Target").is_empty());
        assert_eq!(shell.saved_wiki_links("Elsewhere").get("b"), Some(&9));
        shell.note_saved_wiki("b", 10, vec![]);
        assert!(shell.saved_wiki_links("Elsewhere").is_empty());
        // Bounded: the oldest note's links fall out first.
        for i in 0..super::SAVED_WIKI_NOTES + 4 {
            shell.note_saved_wiki(&format!("n{i}"), 1, vec!["Target".into()]);
        }
        let saved = shell.saved_wiki_links("Target");
        assert!(!saved.contains_key("n0"));
        let last = format!("n{}", super::SAVED_WIKI_NOTES + 3);
        assert!(saved.contains_key(last.as_str()));
    }

    #[test]
    fn front_matter_gives_status_and_tags() {
        assert_eq!(
            chips("---\nstatus: draft\ntags: [cities, housing]\n---\n"),
            ["draft", "#cities", "#housing"]
        );
        assert_eq!(chips("tags:\n  - a\n  - \"#b\"\nother: x\n"), ["#a", "#b"]);
        assert!(chips("title: x\n").is_empty());
    }

    /// X03-10: trailing comments and quoted commas are delu_md's business,
    /// not a hand-rolled line split's.
    #[test]
    fn chips_ignore_comments_and_respect_quotes() {
        assert_eq!(
            chips("---\nstatus: draft #wip\ntags: [a, b] # note\n---\n"),
            ["draft", "#a", "#b"]
        );
        assert_eq!(
            chips("---\ntags:\n  - \"cities, old\" # gone\n  - housing\n---\n"),
            ["#cities, old", "#housing"]
        );
    }

    #[test]
    fn the_status_name_carries_the_state_and_the_count() {
        assert_eq!(status_name("", 0), "Delu");
        assert_eq!(status_name("", 1), "Delu, 1 comment");
        assert_eq!(status_name("reading", 5), "Delu, reading, 5 comments");
        assert_eq!(
            status_name("needs your permission", 0),
            "Delu, needs your permission"
        );
    }

    /// The plan's own order: each step starts only when the one before it has
    /// all it can use. One pixel short of a step leaves it and every later
    /// step unstarted; at the step it starts whole.
    #[test]
    fn the_bar_plan_gives_room_in_one_order() {
        use super::*;
        let base = BarRoom {
            width: TITLE_MIN,
            title_min: TITLE_MIN,
            title: 300.,
            folder: 100.,
            new_words: 50.,
            field_min: 120.,
            field_full: 200.,
            field_icon: 20.,
            links: 30.,
            ..Default::default()
        };
        let at = |width: f32| bar_plan(BarRoom { width, ..base });
        // 1: the title's minimum, alone.
        let p = at(TITLE_MIN);
        assert_eq!(
            (
                p.title,
                p.folder,
                p.new_label,
                p.palette_w,
                p.words,
                p.links
            ),
            (TITLE_MIN, 0., false, 0., false, false),
            "{p:?}"
        );
        // 2: the New note words, all or nothing.
        assert!(!at(TITLE_MIN + 49.).new_label);
        assert!(at(TITLE_MIN + 50.).new_label);
        // 3: the field at its minimum replaces the icon (120 - 20 = 100 more).
        let p = at(TITLE_MIN + 50. + 99.);
        assert!(!p.palette_field && p.palette_icon, "{p:?}");
        let p = at(TITLE_MIN + 50. + 100.);
        assert!(p.palette_field && p.palette_w == 120., "{p:?}");
        // 4: it grows to 200 (80 more) before any word starts.
        let p = at(TITLE_MIN + 50. + 100. + 79.);
        assert!(p.palette_w == 199. && !p.links, "{p:?}");
        assert_eq!(at(TITLE_MIN + 50. + 100. + 80.).palette_w, 200.);
        // 5: the Connections word (30).
        assert!(!at(TITLE_MIN + 50. + 100. + 80. + 29.).links);
        let p = at(TITLE_MIN + 50. + 100. + 80. + 30.);
        assert!(p.links, "{p:?}");
        // 6: the folder takes the rest up to its cap, then the title grows.
        assert_eq!(at(TITLE_MIN + 50. + 100. + 80. + 30. + 99.).folder, 99.);
        let p = at(TITLE_MIN + 50. + 100. + 80. + 30. + 200.);
        assert_eq!((p.folder, p.title), (100., 300.), "{p:?}");
        // The state word is no step: it is drawn from the bar's first pixel, and a
        // longer word is paid by the title's growth before the steps after it.
        let worded = |width: f32, words: f32| {
            bar_plan(BarRoom {
                width,
                words,
                ..base
            })
        };
        let p = worded(TITLE_MIN, 40.);
        assert!(p.words && p.title == TITLE_MIN, "{p:?}");
        let p = worded(TITLE_MIN + 50., 60.);
        assert!(
            p.words && !p.new_label,
            "the word comes before the New note words: {p:?}"
        );
        let roomy = BarRoom {
            width: 600.,
            title_min: TITLE_MIN,
            title: 300.,
            ..Default::default()
        };
        assert_eq!(
            bar_plan(BarRoom {
                words: 60.,
                ..roomy
            })
            .title,
            240.
        );
        assert_eq!(bar_plan(roomy).title, 300.);
        // A bar narrower than its fixed side keeps the title's minimum too.
        let p = bar_plan(BarRoom {
            width: 100.,
            fixed: 500.,
            title_min: TITLE_MIN,
            title: 300.,
            ..Default::default()
        });
        assert_eq!(p.title, TITLE_MIN);
    }

    /// The owner's one rule on every window: walk 360 to 1800, 1 px at a time,
    /// across folders, titles, fields and states. No part may go down as the
    /// window grows, the spends must fit, and the title never drops under its
    /// minimum.
    #[test]
    fn every_part_only_grows_with_the_window() {
        use super::*;
        let titles = [title_need(32, false), title_need(120, false)];
        let folders = [0., folder_w("Essays"), folder_w(&"f".repeat(60))];
        let fields = [(0., 0., 0.), (120., 216., 28.)];
        // no word, the four state words at a plausible drawn width, and Connections
        // beside them: the plan must only grow for each
        let word_options = [
            (0., 0.),
            (34., 0.),
            (42., 0.),
            (44., 0.),
            (60., 0.),
            (44., 90.),
        ];
        let new_words = 70.;
        for title in titles {
            for folder in folders {
                for (field_min, field_full, field_icon) in fields {
                    for (words, links) in word_options {
                        let mut last = BarPlan {
                            title: TITLE_MIN,
                            ..Default::default()
                        };
                        for width in (360..=1800).map(|w| w as f32) {
                            let p = bar_plan(BarRoom {
                                width,
                                title_min: TITLE_MIN,
                                title,
                                folder,
                                new_words,
                                field_min,
                                field_full,
                                field_icon,
                                words,
                                links,
                                ..Default::default()
                            });
                            assert!(
                                p.title >= last.title,
                                "{width}: title {} under {}",
                                p.title,
                                last.title
                            );
                            assert!(
                                p.folder >= last.folder,
                                "{width}: folder {} under {}",
                                p.folder,
                                last.folder
                            );
                            assert!(
                                p.palette_w >= last.palette_w,
                                "{width}: field {} under {}",
                                p.palette_w,
                                last.palette_w
                            );
                            assert!(
                                !last.new_label || p.new_label,
                                "{width}: the New note words went"
                            );
                            assert!(!last.words || p.words, "{width}: the words went");
                            assert!(!last.links || p.links, "{width}: Connections went");
                            assert!(p.title >= TITLE_MIN, "{width}: title {}", p.title);
                            let spent = p.title
                                + p.folder
                                + if p.new_label { new_words } else { 0. }
                                + if p.palette_field {
                                    p.palette_w - field_icon
                                } else {
                                    0.
                                }
                                + if p.words { words } else { 0. }
                                + if p.links { links } else { 0. };
                            assert!(spent <= width, "{width}: spent {spent}");
                            last = p;
                        }
                    }
                }
            }
        }
    }

    /// The owner's guarantee: at 1440 and 1280 with the sidebar closed, the
    /// words "New note" are there with any folder name.
    #[test]
    fn new_note_words_stay_at_1440_and_1280_with_any_folder() {
        use super::*;
        for width in [1280., 1440.] {
            for folder in [folder_w("Essays"), folder_w(&"f".repeat(60))] {
                let p = bar_plan(BarRoom {
                    width,
                    fixed: 560.,
                    title_min: TITLE_MIN,
                    title: 400.,
                    folder,
                    new_words: 80.,
                    field_min: 120.,
                    field_full: 216.,
                    field_icon: 28.,
                    words: 120.,
                    links: 90.,
                    ..Default::default()
                });
                assert!(p.new_label, "{width}, folder {folder}: {p:?}");
            }
        }
    }

    /// The folder is cut at 160 px of text (200 with the chevron and gaps) at
    /// every width -- a fixed cap keeps the bar's motion still when the sidebar's
    /// controls come and go -- and it can never take the New note words' room.
    #[test]
    fn the_folder_is_cut_at_160() {
        use super::*;
        let base = BarRoom {
            width: 0.,
            title_min: TITLE_MIN,
            title: 300.,
            folder: 500.,
            new_words: 70.,
            ..Default::default()
        };
        // The words come first: with room for them and less than the chevron,
        // the folder waits.
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 70. + 39.,
            ..base
        });
        assert!(p.new_label && p.folder == 0., "{p:?}");
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 70. + 200.,
            ..base
        });
        assert_eq!(p.folder, 200., "the cap holds");
        // Once the folder has its cap, the title takes its slack.
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 70. + 200. + 150.,
            ..base
        });
        assert_eq!((p.title, p.folder), (300., 200.), "{p:?}");
    }

    /// The field is drawn at its own width: 120 at the minimum, 216 at full,
    /// never a gap more (the bar adds the gaps itself).
    #[test]
    fn the_search_field_is_drawn_at_its_own_width() {
        use super::*;
        let base = BarRoom {
            width: 0.,
            title_min: TITLE_MIN,
            title: 200.,
            field_min: 120.,
            field_full: 216.,
            field_icon: 28.,
            ..Default::default()
        };
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 92.,
            ..base
        });
        assert!(p.palette_field && p.palette_w == 120., "{p:?}");
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 92. + 50.,
            ..base
        });
        assert!(p.palette_field && p.palette_w == 170., "{p:?}");
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 92. + 96.,
            ..base
        });
        assert!(p.palette_field && p.palette_w == 216., "{p:?}");
        // An icon and nothing more: no field, no word.
        let p = bar_plan(BarRoom {
            width: TITLE_MIN,
            title_min: TITLE_MIN,
            title: 200.,
            field_icon: 28.,
            field_min: 120.,
            field_full: 216.,
            ..Default::default()
        });
        assert!(
            p.palette_icon && !p.palette_field && p.palette_w == 0.,
            "{p:?}"
        );
    }

    /// The Connections word is whole or gone; its glyph never leaves (it is fixed).
    #[test]
    fn the_links_word_is_whole_or_gone() {
        use super::*;
        let base = BarRoom {
            width: 0.,
            title_min: TITLE_MIN,
            title: 200.,
            links: 90.,
            ..Default::default()
        };
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 89.,
            ..base
        });
        assert!(!p.links && p.links_icon, "{p:?}");
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 90.,
            ..base
        });
        assert!(p.links && !p.links_icon, "{p:?}");
        let p = bar_plan(BarRoom {
            width: TITLE_MIN,
            links: 0.,
            ..base
        });
        assert!(!p.links && !p.links_icon, "{p:?}");
    }

    /// QA 55 D1: at 1440 with the library open the wide bar keeps Speak (with its word)
    /// and the Connections word gives way first (design/voice/desktop-entry.png).
    #[test]
    fn the_wide_bar_keeps_speak_before_links() {
        use super::*;
        let base = BarRoom {
            width: 0.,
            title_min: TITLE_MIN,
            title: 200.,
            mic_icon: 38.,
            mic_label: 60.,
            links: 90.,
            mic_first: true,
            ..Default::default()
        };
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 60. + 90.,
            ..base
        });
        assert!(p.mic && p.mic_label && p.links, "{p:?}");
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 60. + 89.,
            ..base
        });
        assert!(p.mic && p.mic_label && !p.links, "{p:?}");
        // the medium order spends it on Connections and loses Speak's word
        let p = bar_plan(BarRoom {
            width: TITLE_MIN + 60. + 89.,
            mic_first: false,
            ..base
        });
        assert!(p.links && !p.mic_label, "{p:?}");
    }
}
