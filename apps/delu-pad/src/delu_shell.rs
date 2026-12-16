//! Delupad's window shell: the sidebar, the top bar and the status bar of design/mockup.html
//! ("Desktop, writing"), drawn from Delu tokens over Delupad's workspace state.

use crate::app::{RowMenu, View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::store::Entry;
use crate::ui::{TipExt, TitleBarExt, icon};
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
    revealed: Option<String>,
    /// Tries made to open the latest note on the empty page (guards a note that will not open).
    home_tries: u8,
    /// Notes that link to the open one (`[[…]]`), found once when the note changes: (id, title).
    pub(crate) linked: Vec<(String, String)>,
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
    pub(crate) open_seen: Option<(usize, u64)>,
    /// The library switcher's menu is open, and where its button is (the sidebar's name, the drawer's, the phone's).
    pub(crate) lib_open: bool,
    lib_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// When "Check me" was last pressed: the pear button hops from then (design/motion.md).
    pub(crate) check_at: std::cell::Cell<Option<web_time::Instant>>,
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

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// What the top bar can show beside the title when the pane is narrow (DESIGN.md 10b, navigation spec
/// 11.3 item 5): the title keeps its whole width first ([`title_need`]); the search icon is
/// reserved next (it never leaves while the sidebar is closed), then the crumb's folder,
/// the Links button and the mic, the palette field's upgrade, the New note label and last
/// the status words -- so the words fold first, then the label, then the field to its icon,
/// and the title is cut only after all of those. The right-hand controls never move.
/// Widths are measured in the frames (a headless render of
/// design/mockup-navigation.html, 4 Dec 2026), see the test below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarPlan {
    pub folder: bool,
    /// The Connections button: the graph glyph and the word "Connections", whole or not at all.
    pub links: bool,
    /// The Links button as its glyph alone, when the word does not fit:
    /// it gives way before the status words do.
    pub links_icon: bool,
    pub words: bool,
    /// The mic button, and whether it keeps its word ("Speak").
    pub mic: bool,
    pub mic_label: bool,
    /// The palette trigger (empty-states §6): field form, else icon form; only with the
    /// sidebar closed. The icon is reserved before anything optional (it never
    /// leaves: a keyboard-less user's only way into search, owner), the field is
    /// its upgrade from leftover room.
    pub palette_field: bool,
    pub palette_icon: bool,
    /// The palette field's chosen width (0 in icon form): the field gives up
    /// width down to its minimum before the New note label folds (owner,
    /// follow-up B1), then grows back with leftover room.
    pub palette_w: f32,
    /// The labelled New note button (pen + words) in the top bar: asked after the
    /// palette trigger's field and before the status words, so the words fold
    /// first and the label next, to the pen alone. The pen itself never leaves.
    pub new_label: bool,
}

/// The widths of the optional right-hand controls, 0 where the bar has none to offer.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Extras {
    pub mic_icon: f32,
    pub mic_label: f32,
    pub palette_field: f32,
    pub palette_icon: f32,
    /// The palette field's minimum total width, gap included like
    /// `palette_field` (0: no minimum; the field is asked whole, as before).
    pub palette_min: f32,
    /// The labelled New note button's word and gap beyond its pen (the pen itself
    /// is in the fixed right side, never folded).
    pub new_label: f32,
}

/// The widest title the bar keeps whole before it takes anything else away.
const TITLE_MAX: f32 = 420.;
/// A line of the bar's own text, measured by the text system at the size and weight it is drawn
/// with. The plan's per-character figures were read from the design frames on the desktop font;
/// the web build shapes the same text with the same embedded font through another text system, and
/// the scripts' proportions are not the constants' (QA 47: a title cut at 1000 although the plan
/// said it fit). Measuring is exact on both and costs one shaped line per distinct string.
/// Bounded: the bar asks for a handful of short strings and clears the list past [`BAR_TEXT_CACHE`].
pub(crate) fn bar_text_w(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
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
/// What the bar's flex row spends that the plan's fixed widths do not name: the 6 px gaps
/// between the controls beside the one [`BAR_GAP`] counts, the checker's 1 px border and the
/// controls' rounding. Measured against the laid-out frames in
/// `the_top_bars_title_is_whole_at_900_to_1440`; it is a reserve, so a little too much only drops
/// an optional control earlier, while too little cuts the title.
const BAR_EDGE: f32 = 40.;

/// The room a title needs: 6.6 px a character at 13 px semibold (frames: 201 for 32), 7.4 at the
/// touch size; never under [`TITLE_MIN`], never over [`TITLE_MAX`]. The frames' figures, for the
/// plan tests; the bar measures the drawn string itself ([`bar_text_w`]).
#[cfg(test)]
pub(crate) fn title_need(chars: usize, touch: bool) -> f32 {
    (chars as f32 * if touch { 7.4 } else { 6.9 }).clamp(TITLE_MIN, TITLE_MAX)
}

/// The least the title is cut to, to keep the crumb's folder beside it.
const TITLE_FLOOR: f32 = 120.;
/// The shortest title a bar keeps uncut: the frames' "Stop making cities build parking" is 201 wide.
const TITLE_MIN: f32 = 200.;
/// The least gap the bar keeps between the crumb and the right side (the bar's 16 px spacer).
const BAR_GAP: f32 = 16.;
/// The status folded to its counter: the mark and "12 notes".
const COUNTER_W: f32 = 48.;
/// What "12 notes" takes beyond the counter's digit: kept in the bar's fixed side so the title stays whole.
const COUNTER_TEXT: f32 = 24.;
/// The width of the crumb's folder and its separator: 6.6 px a character at 13 px, plus the
/// chevron and two 8 px gaps (frames: "Essays" 76, "Reading notes" 119).
#[cfg(test)]
pub(crate) fn folder_w(name: &str) -> f32 {
    6.6 * name.chars().count() as f32 + 32.
}
/// The status words: the mark, its gap and 5.6 px a character at 12.5 px (frames: 147 for
/// "4 notes · 1 open point", 162 for "Delu · read to ¶3 · 1 note"); touch text is 14.5 px.
#[cfg(test)]
pub(crate) fn words_w(chars: usize, touch: bool) -> f32 {
    26. + chars as f32 * if touch { 6.5 } else { 5.6 }
}
/// The Connections button with its gap: the 8 and 9 px padding, the 16 px graph glyph, the gap and
/// the word "Connections" at 12.5 semibold. A test's estimate; the bar measures the word itself.
#[cfg(test)]
pub(crate) fn links_w() -> f32 {
    39. + "Connections".len() as f32 * 7.4
}

/// `room`: the pane minus everything that never leaves (left side, Check me, More, the counter,
/// the gap) and the whole title. What is left goes in [`bar_plan_for`]'s order: the search
/// icon reserved, the folder, Links, the mic (its icon, then its word), the palette field's
/// upgrade, the New note label, and the status words last; they leave in reverse, so the
/// title is cut only after the words, the label and the field have folded.
#[cfg(test)]
pub(crate) fn bar_plan(
    room: f32,
    title_slack: f32,
    folder: f32,
    words_extra: f32,
    links: f32,
    extras: Extras,
) -> BarPlan {
    bar_plan_for(
        room,
        title_slack,
        folder,
        words_extra,
        links,
        if links > 0. { 39. } else { 0. },
        extras,
        false,
    )
}

/// [`bar_plan`] with the wide desktop's order: there Speak outranks the
/// Links button (design/voice/desktop-entry.png, 1440 with the library open, shows Speak and
/// no Links button). Elsewhere Links comes first, as the owner asked for narrow bars.
#[allow(
    clippy::too_many_arguments,
    reason = "each bar input is a measured layout fact"
)]
fn bar_plan_for(
    mut room: f32,
    title_slack: f32,
    folder: f32,
    words_extra: f32,
    links_w: f32,
    links_icon_w: f32,
    extras: Extras,
    mic_first: bool,
) -> BarPlan {
    fn take(room: &mut f32, w: f32) -> bool {
        let ok = *room >= w;
        if ok {
            *room -= w;
        }
        ok
    }
    // The search icon never leaves while the sidebar is closed (owner,
    // 2026-12-15): its width is in the fixed right side the caller measured
    // (`room` here is already past it, and 0 beside the sidebar, where the
    // sidebar's own field is the entry), so it is simply there; what the plan
    // spends room on is its upgrade to the field form, asked below.
    let search_icon = extras.palette_icon > 0.;
    // The folder is asked next: it shows whenever it fits, the title giving up its slack
    // (what it holds beyond [`TITLE_FLOOR`]) before the folder goes (QA 45 item 1).
    let keep_folder = folder > 0. && room + title_slack.max(0.) >= folder;
    if keep_folder {
        room -= folder;
    }
    let links;
    let mut links_icon = false;
    let (mic, mic_label);
    if mic_first {
        mic = extras.mic_icon > 0. && take(&mut room, extras.mic_icon);
        mic_label = mic && extras.mic_label > 0. && take(&mut room, extras.mic_label);
        links = links_w > 0. && take(&mut room, links_w);
        if !links && links_w > 0. {
            // A zero icon width means the caller already charged it as a
            // fixed cost (the button itself never folds): show the glyph.
            links_icon = links_icon_w <= 0. || take(&mut room, links_icon_w);
        }
    } else {
        links = links_w > 0. && take(&mut room, links_w);
        if !links && links_w > 0. {
            links_icon = links_icon_w <= 0. || take(&mut room, links_icon_w);
        }
        mic = extras.mic_icon > 0. && take(&mut room, extras.mic_icon);
        mic_label = mic && extras.mic_label > 0. && take(&mut room, extras.mic_label);
    }
    // The fold order from here (owner, B1): the status words fold first,
    // then the palette field gives up width down to its minimum before the
    // labelled New note folds to its pen, then the field to its icon -- so
    // the asks run field-to-its-minimum, label, field growth back to full,
    // then words last. Below the minimum the order is unchanged (the label
    // ask runs, then the icon). With no minimum asked, the whole field is
    // asked at the minimum's place, as before. (Before the mic left the
    // bar, its spend ahead of the words folded them for free and the icon
    // always fit; with it gone the words took the icon's room instead.)
    let field_full = extras.palette_field;
    let field_min = extras.palette_min.min(field_full);
    let ask_min = if field_min > 0. {
        field_min
    } else {
        field_full
    };
    let mut palette_w = 0.;
    if search_icon && ask_min > 0. && take(&mut room, (ask_min - extras.palette_icon).max(0.)) {
        palette_w = ask_min;
    }
    let palette_field = palette_w > 0.;
    let palette_icon = search_icon && !palette_field;
    let new_label = extras.new_label > 0. && take(&mut room, extras.new_label);
    // The field grows back before the words are asked, so the folds run
    // words, field width, label, icon (B1).
    if palette_field && field_min > 0. && field_full > field_min {
        let grow = room.min(field_full - field_min);
        palette_w += grow;
        room -= grow;
    }
    // Zero-cost words (already charged as a fixed cost by the caller) show
    // even when the spends above took the room below nothing.
    let words = words_extra <= 0. || take(&mut room, words_extra);
    BarPlan {
        folder: keep_folder,
        links,
        links_icon,
        words,
        mic,
        mic_label,
        palette_field,
        palette_icon,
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
/// `show_all`: folders whose "Show all n" was pressed, whose `Folder/*` line then hides nothing.
pub(crate) fn reorder<'a>(
    rows: Vec<(&'a Entry, usize)>,
    order: &[String],
    listed: &std::collections::HashMap<String, usize>,
    show_all: &std::collections::HashSet<String>,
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
    // a "Folder/*" line shows only the notes listed by name, until the folder says "Show all n";
    // a subfolder always shows: it is structure, "Show all n" counts notes only, so hiding it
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
                        .is_some_and(|p| show_all.contains(p))
            })
    };
    groups.retain(|g| g.first().is_none_or(|(e, _)| !only(e)));
    groups.sort_by_key(|g| g.first().map_or(usize::MAX, |(e, _)| rank(e)));
    groups
        .into_iter()
        .flat_map(|mut g| {
            let head = g.remove(0);
            let mut out = vec![head];
            out.extend(reorder(g, order, listed, show_all));
            out
        })
        .collect()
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

    /// Inbox: notes in a folder called Inbox, or in no folder at all.
    pub(crate) fn shell_inbox(&self) -> Vec<&Entry> {
        let inbox: Vec<&str> = self
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some() && e.title.eq_ignore_ascii_case("inbox"))
            .map(|e| e.id.as_str())
            .collect();
        self.entries
            .iter()
            .filter(|e| {
                self.shell_is_note(e)
                    && match e.meta.parent.as_deref() {
                        None => true,
                        Some(p) => {
                            crate::shared_store::top_of_row(p).is_some() || inbox.contains(&p)
                        }
                    }
            })
            .collect()
    }

    pub(crate) fn shell_pinned(&self) -> Vec<&Entry> {
        // 置顶's own order (a new pin on top, a moved one where it was put, an older build's pins by when),
        // not the order the entries happen to be kept in
        delu_doc::pins::sorted(self.entries.iter().filter(|e| self.shell_is_note(e)))
    }

    /// The most recently edited note: what the window opens on.
    pub(crate) fn shell_latest(&self) -> Option<String> {
        // a library can name its first note (`.web/home`, a path in the library); used until something has been opened
        if !self.entries.iter().any(|e| e.meta.opened > 0)
            && let Some(top) = self.store.shown_tops().first()
            && let Ok(rel) = delu_doc::vfs::read_to_string(top.2.join(".web/home"))
            && let Some(e) = self.entries.iter().find(|e| e.meta.rel == rel.trim())
        {
            return Some(e.id.clone());
        }
        self.entries
            .iter()
            .filter(|e| self.shell_is_note(e))
            .max_by_key(|e| (e.meta.opened.max(e.meta.modified), e.id.clone()))
            .map(|e| e.id.clone())
    }

    /// Notes that link to the open one with `[[its name]]`, newest first. From what the library's
    /// listings parsed (`SharedStore::wiki_backlinks`), so no file is read: it runs when the open
    /// note changes, and reading every note here cost 75-100 ms an open at 5,000 notes.
    fn shell_backlinks(&self) -> Vec<(String, String)> {
        let Some(cur) = self
            .current
            .as_ref()
            .and_then(|id| self.entries.iter().find(|e| &e.id == id))
        else {
            return vec![];
        };
        let Some(stem) = std::path::Path::new(&cur.meta.rel)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
        else {
            return vec![];
        };
        let linking = self.store.wiki_backlinks(&stem);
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
            .map(|e| (e.id.clone(), crate::settings::display_title(&e.title)))
            .collect()
    }

    /// Docs under each folder, counted through the parent chain in one pass.
    pub(crate) fn shell_counts(&self) -> HashMap<String, usize> {
        let parent: HashMap<&str, &str> = self
            .entries
            .iter()
            .filter_map(|e| Some((e.id.as_str(), e.meta.parent.as_deref()?)))
            .collect();
        let mut out: HashMap<String, usize> = HashMap::new();
        for e in self.entries.iter().filter(|e| self.shell_is_note(e)) {
            let mut at = e.meta.parent.as_deref();
            let mut hops = 0;
            while let Some(p) = at {
                *out.entry(p.to_string()).or_default() += 1;
                at = parent.get(p).copied();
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
        id: &str,
        label: SharedString,
        pad: f32,
        lead: Option<AnyElement>,
        count: Option<usize>,
        active: bool,
        folder: bool,
        refused: Option<&delu_doc::not_utf8::NotUtf8File>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (open_id, menu_id) = (id.to_string(), id.to_string());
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
                    .filter(|r| r.id == id)
                    .map(|r| r.field.clone())
            })
            .flatten();
        // a library row (not Today, Graph or a Linked-here link) has the hover buttons
        let group = SharedString::from(format!("dl-row-{key}-{id}"));
        let count_group = (key == "doc").then(|| group.clone());
        // the row the keys are on while the keyboard moved last (`tree_keys`)
        let ringed = (key == "doc" || key == "refused") && self.tree_lit.as_deref() == Some(id);
        let is_doc = key == "doc";
        let buttons = (key == "doc" && field.is_none() && self.batch.is_none())
            .then(|| self.shell_row_buttons(group.clone(), id, key, folder, cx));
        // Title travels: this row's label box, recorded at prepaint for the seed.
        let label_box = (!is_refused && !special)
            .then(|| (self.title_labels.clone(), id.to_string(), label.to_string()));
        div()
            .relative()
            .group(group.clone())
            .id(SharedString::from(format!("dl-{key}-{id}")))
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
            .when(!active, |d| {
                d.hover(|s| s.bg(c(Token::Paper3).opacity(0.6)))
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
                Some(field) => div()
                    .flex_1()
                    .min_w_0()
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(c(Token::Paper))
                    .border_1()
                    .border_color(c(Token::Ink3))
                    .text_color(c(Token::Ink))
                    .child(field),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    // the hover/ringed buttons float at the row's right end: keep the mockup's gap
                    // between the last glyph of the title and the "..."
                    .when(is_doc, |d| {
                        d.group_hover(group.clone(), |s| s.pr(px(ROW_MORE_GAP)))
                    })
                    .when(ringed, |d| d.pr(px(ROW_MORE_GAP)))
                    // the title is a path, so it is mono ("Mono is the file")
                    .when(is_refused, |d| d.font_family(crate::theme::MONO_FONT))
                    .child(
                        div()
                            .min_w_0()
                            .relative()
                            .when(cfg!(test) && ringed, |d| {
                                d.debug_selector(|| "sidebar-label-focused".into())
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
                None => count.map(|n| {
                    div()
                        .flex_none()
                        // the hover buttons take the row's right end
                        .when_some(count_group, |d, g| d.group_hover(g, |s| s.opacity(0.)))
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(Token::Ink3))
                        .child(n.to_string())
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
                if w.rename.as_ref().is_some_and(|r| r.id == open_id) {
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
                    w.tree_cursor = Some(open_id.clone());
                    if folder {
                        window.focus(&w.focus, cx);
                    }
                }
                if folder {
                    // A folder's name opens its page and unfolds it; its chevron (above) is the
                    // fold (sidebar_drag::sidebar_click, navigation spec §14 Q1).
                    w.sidebar_click(&open_id, window, cx);
                } else if !special {
                    w.seed_title(&open_id, &open_id, window);
                    w.open(&open_id, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                    // no row menu: every action in it would touch the file's name or bytes
                    if is_refused {
                        return;
                    }
                    // Rows with no entry behind them (the quick rows, Graph, New
                    // note) have no menu to draw: setting the state would only
                    // steal the keys and draw nothing, as the touch row guards.
                    if !w.entries.iter().any(|e| e.id == menu_id) {
                        return;
                    }
                    w.row_menu = Some(RowMenu {
                        id: menu_id.clone(),
                        pos: ev.position,
                        corner: Anchor::TopLeft,
                        sub: false,
                        batch: false,
                        from: None,
                    });
                    window.focus(&w.focus, cx);
                    cx.notify();
                }),
            )
    }

    /// The buttons a library row shows on hover (and while the keys are on it or its menu is open): a folder's
    /// "+" opens the New menu hung from it, every row's "…" the row's menu. They float over the row's right end,
    /// so at rest the name runs to the edge; the hover is the style's (`group_hover`), no state and no frames.
    fn shell_row_buttons(
        &self,
        group: SharedString,
        id: &str,
        key: &str,
        folder: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        use crate::design::{Button, ButtonSize};
        let lit = self.tree_lit.as_deref() == Some(id);
        let from = format!("sidebar:{key}-{id}");
        let more_open = self
            .row_menu
            .as_ref()
            .is_some_and(|m| m.id == id && m.from.as_ref() == Some(&from));
        let add_slot = format!("add-{key}-{id}");
        let add_open = self
            .create_menu
            .as_ref()
            .is_some_and(|m| m.2.as_ref() == add_slot.as_str());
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
            reveal(
                Button::ghost(SharedString::from(format!("dl-add-{key}-{id}")))
                    .sized(ButtonSize::Xs)
                    .on_wash()
                    .relative()
                    .has_popup()
                    .selected(add_open)
                    .icon("plus")
                    .child(record(add_slot.clone(), &self.more_bounds))
                    .tip("New", None)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        w.row_menu = None;
                        let Some(b) = lookup.borrow().get(&slot).copied() else {
                            return;
                        };
                        let pos = crate::design::hang(b, crate::design::Align::Start, None).0;
                        let open = w.create_menu.as_ref().is_some_and(|m| *m.2 == *slot);
                        w.set_create_menu(
                            if open {
                                None
                            } else {
                                Some((Some(fid.clone()), pos, slot.clone().into()))
                            },
                            window,
                            cx,
                        );
                    })),
                add_open,
            )
        });
        let more = {
            let (lookup, slot, mid, mfrom) = (
                self.more_bounds.clone(),
                format!("{key}-{id}"),
                id.to_string(),
                from.clone(),
            );
            reveal(
                Button::ghost(SharedString::from(format!("dl-more-{key}-{id}")))
                    .sized(ButtonSize::Xs)
                    .on_wash()
                    .relative()
                    .has_popup()
                    .selected(more_open)
                    .icon("ellipsis")
                    .child(record(slot.clone(), &self.more_bounds))
                    .tip("More", None)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        if more_open {
                            w.row_menu = None;
                            cx.notify();
                            return;
                        }
                        let Some(b) = lookup.borrow().get(&slot).copied() else {
                            return;
                        };
                        let menu_h = crate::sidebar::row_menu_height(
                            crate::sidebar::ROW_ITEMS + usize::from(w.takes_children(&mid)),
                            crate::sidebar::ROW_DIVIDERS,
                        );
                        let (pos, corner) =
                            crate::design::hang(b, crate::design::Align::Start, Some(menu_h));
                        w.row_menu = Some(RowMenu {
                            id: mid.clone(),
                            pos,
                            corner,
                            sub: false,
                            batch: false,
                            from: Some(mfrom.clone()),
                        });
                        window.focus(&w.focus, cx);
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
        if self.shell.revealed != self.current {
            if let Some(id) = self.current.clone() {
                let up: Vec<String> = self.ancestors(&id).iter().map(|e| e.id.clone()).collect();
                self.expanded.extend(up);
            }
            self.shell.revealed = self.current.clone();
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
            let open: Vec<String> = self
                .entries
                .iter()
                .filter(|e| {
                    e.meta.folder.is_some()
                        && order
                            .iter()
                            .any(|n| n.strip_suffix(" +").is_some_and(|n| name_is(n, e)))
                })
                .map(|e| e.id.clone())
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
    /// written only when the open folders changed.
    fn sync_open_folders(&mut self, cx: &mut Context<Self>) {
        let lib = self
            .store
            .shown_tops()
            .first()
            .map(|t| t.0.clone())
            .unwrap_or_default();
        let Some(seen) = self.shell.open_seen else {
            if !self.entries.is_empty() {
                let saved = crate::settings::prefs()
                    .open_folders
                    .into_iter()
                    .find(|(k, _)| *k == lib)
                    .map(|(_, v)| v)
                    .unwrap_or_default();
                let ids: Vec<String> = self
                    .entries
                    .iter()
                    .filter(|e| e.meta.folder.is_some() && saved.contains(&e.meta.rel))
                    .map(|e| e.id.clone())
                    .collect();
                self.expanded.extend(ids);
                self.shell.open_seen = Some(crate::sidebar_model::open_key(&self.expanded));
            }
            return;
        };
        let now = crate::sidebar_model::open_key(&self.expanded);
        if now == seen {
            return;
        }
        self.shell.open_seen = Some(now);
        let mut open: Vec<String> = self
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some() && self.expanded.contains(&e.id))
            .map(|e| e.meta.rel.clone())
            .collect();
        open.sort();
        if crate::settings::prefs()
            .open_folders
            .iter()
            .find(|(k, _)| *k == lib)
            .is_some_and(|(_, v)| *v == open)
        {
            return;
        }
        let write = |p: &mut crate::settings::Preferences| {
            p.open_folders.retain(|(k, _)| *k != lib);
            p.open_folders.insert(0, (lib, open));
            p.open_folders.truncate(8);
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
        self.entries
            .iter()
            .find(|e| e.id == parent)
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
        // the row the keys are on, while the keyboard moved last: its ring and its buttons
        self.tree_lit = self.tree_ring(window);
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
        let files = self.sidebar_model.files;
        let ink3 = c(Token::Ink3);
        let header = self.shell_sidebar_head(cx);

        // library switcher
        let vault = div()
            .id("dl-vault")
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
            .child(self.library_trigger(vault, cx));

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
            .child(glyph("dl-search", ink3))
            .child(div().child("Search or do anything\u{2026}"))
            .child(
                div()
                    .ml_auto()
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
            .child(self.new_note_row("sb-new-note", window, cx))
            .child(self.quick_row(Quick::Today, None, cx))
            .child(self.quick_row(Quick::Inbox, (inbox_n > 0).then_some(inbox_n), cx))
            .child(self.quick_row(Quick::Pinned, None, cx));

        // Unfiled voice notes: a row under Pinned, hidden at 0 (spec §7.6)
        if self.voice.unfiled_count > 0 {
            quick_rows = quick_rows.child(
                self.shell_row(
                    "voice",
                    "unfiled",
                    "Unfiled".into(),
                    8.,
                    Some(glyph("dl-mic", ink3).into_any_element()),
                    Some(self.voice.unfiled_count),
                    self.voice.surface == crate::voice::Surface::Unfiled,
                    false,
                    None,
                    cx,
                )
                .on_click(cx.listener(|w, _: &ClickEvent, _, cx| w.voice_show_unfiled(cx))),
            );
        }
        let graph_active = self.view == View::Graph;
        let graph_row = self
            .shell_row(
                "graph",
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
        quick_rows = quick_rows.child(graph_row);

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
                range
                    .map(|i| {
                        use crate::sidebar_model::Item;
                        let row = match layout.at(i) {
                            Item::Tree(k) => {
                                let r = &tree[k];
                                if let Some(n) = r.hidden {
                                    // "Show all n": the notes a Folder/* line hides, revealed for
                                    // the session. Not a library row: no hover buttons, no menu.
                                    return div()
                                        // the row's own id says which folder; the probe is one name
                                        // (a test looks up a fixed selector)
                                        .debug_selector(|| "dl-show-all".into())
                                        .id(SharedString::from(r.id.clone()))
                                        .h(px(28.))
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .pl(px(30. + 14. * r.depth.saturating_sub(1) as f32))
                                        .pr(px(8.))
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .text_size(px(UI))
                                        .line_height(px(18.))
                                        .text_color(ink3)
                                        .hover(|s| s.bg(c(Token::Paper3).opacity(0.6)))
                                        .child(format!("Show all {n}"))
                                        .on_click({
                                            let fid = r.id.trim_start_matches("more:").to_string();
                                            cx.listener(move |w, _: &ClickEvent, _, cx| {
                                                w.show_all_folders.insert(fid.clone());
                                                cx.notify();
                                            })
                                        })
                                        .into_any_element();
                                }
                                if r.folder {
                                    // The chevron folds and unfolds; the row's name opens the
                                    // folder page and unfolds it (sidebar_click, navigation spec
                                    // §14 Q1: a click on a folder in the sidebar is a move).
                                    let fold_id = r.id.clone();
                                    let lead = div()
                                        .id(SharedString::from(format!("fold-{}", r.id)))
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
                                            if !w.expanded.remove(&fold_id) {
                                                w.expanded.insert(fold_id.clone());
                                            }
                                            w.tree_cursor = Some(fold_id.clone());
                                            window.focus(&w.focus, cx);
                                            cx.notify();
                                        }))
                                        .into_any_element();
                                    w.shell_row(
                                        "doc",
                                        &r.id,
                                        r.title.clone(),
                                        8. + 14. * r.depth as f32,
                                        Some(lead),
                                        r.count,
                                        false,
                                        true,
                                        None,
                                        cx,
                                    )
                                    .debug_selector(|| "folder-row".into())
                                } else {
                                    let active = current.as_deref() == Some(r.id.as_str());
                                    w.shell_row(
                                        "doc",
                                        &r.id,
                                        r.title.clone(),
                                        30. + 14. * r.depth.saturating_sub(1) as f32,
                                        None,
                                        None,
                                        active,
                                        false,
                                        None,
                                        cx,
                                    )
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
                            .child(row)
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();

        // the browser has no folder to show: the library's name stands in for the path
        #[cfg(target_family = "wasm")]
        let path = {
            let _ = &lib_path;
            if lib_name.is_empty() {
                "notes".to_string()
            } else {
                lib_name.clone()
            }
        };
        #[cfg(not(target_family = "wasm"))]
        let path = if lib_path.as_os_str().is_empty() {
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
                        crate::plural::counted(files, "file")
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
                    .tip("Settings", None)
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
            .child(div().relative().flex_1().min_h_0().child(list).child(
                crate::design::scroll::bar("doc-list", &scroll.0.borrow().base_handle, 0.),
            ))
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
            kind.title(),
            kind.title().into(),
            8.,
            Some(glyph(kind.icon(), ink3).into_any_element()),
            count,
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
            let safe = crate::delu_mobile::env(cx).safe.bottom;
            (safe - 2.).max(8.) + crate::delu_mobile::bottom_bar::CONTROL + 8.
        } else {
            0.
        };
        let scroll = self.quick_scroll.clone();
        let list: AnyElement = if n == 0 {
            // Inbox has an honest next step (specs/empty-states.md §5); Today and Pinned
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
                .bottom(px((env.safe.bottom - 2.).max(8.)))
                .flex()
                .gap(px(8.))
                .child(crate::delu_mobile::bottom_bar::phone_search_button(
                    env.size.0,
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

    /// One row of a quick page: 40 px, a hairline above, the page glyph and the title,
    /// the folder it is in, and when it was last written.
    fn quick_note_row(
        &self,
        kind: Quick,
        e: &Entry,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink3 = c(Token::Ink3);
        let id = e.id.clone();
        let folder = e
            .meta
            .parent
            .as_ref()
            .and_then(|p| self.entries.iter().find(|x| &x.id == p))
            .map(|x| crate::settings::display_title(&x.title))
            .unwrap_or_else(|| "notes".to_string());
        div()
            .id(SharedString::from(format!("{}-row-{}", kind.slug(), e.id)))
            .debug_selector({
                let slug = kind.slug();
                let probe_id = e.id.clone();
                move || format!("{slug}-row-{probe_id}")
            })
            .w_full()
            .h(px(40.))
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(8.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .cursor_pointer()
            .hover(|d| d.bg(c(Token::Paper3).opacity(0.6)))
            .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                w.open(&id, window, cx);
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
                            .child(crate::settings::display_title(&e.title)),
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
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let rec = self.shell.lib_bounds.clone();
        el.relative()
            .cursor_pointer()
            .child(
                canvas(move |b, _, _| rec.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_click(cx.listener(|w, _: &ClickEvent, _, cx| {
                w.shell.lib_open = !w.shell.lib_open;
                cx.notify();
            }))
    }

    /// The library menu under the library name: the libraries (top-level folders) with the one in front
    /// checked, then Add folder and Settings.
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
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.shell.lib_open = false;
                            if w.store.set_active_top(&key) {
                                cx.defer(crate::settings::top_switched);
                            }
                            cx.notify();
                        })),
                );
            }
            // key hints only on a device that has a keyboard in play (B3): nowhere on a phone's
            // touch screen, Ctrl+ rather than ⌘ where there is one
            let hints = crate::shortcuts::show_hints();
            menu = menu
                .child(MenuSeparator::new())
                .child(
                    MenuItem::new("library-add")
                        .icon("folder-plus")
                        .label("Add folder\u{2026}")
                        .when(hints, |d| {
                            d.shortcut(crate::shortcuts::hint(
                                "workspace::OpenFolder",
                                "\u{21e7}\u{2318}O",
                            ))
                        })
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
                        .when(hints, |d| {
                            d.shortcut(crate::shortcuts::hint(
                                "workspace::OpenSettings",
                                "\u{2318} + ,",
                            ))
                        })
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.shell.lib_open = false;
                            w.show_view(View::Settings, cx);
                        })),
                );
            let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
            Some(
                deferred(
                    anchored()
                        .anchor(corner)
                        .position(pos)
                        .snap_to_window_with_margin(px(8.))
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
        if let Some(id) = self.shell_latest() {
            self.open(&id, window, cx);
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
        // the crumb's folder and the page it opens (its row; the library's own row when the
        // note sits at the top level)
        let (folder, folder_page): (String, Option<String>) = self
            .current
            .as_deref()
            .and_then(|id| {
                self.ancestors(id)
                    .into_iter()
                    .find(|e| crate::shared_store::top_of_row(&e.id).is_none())
                    .map(|e| (crate::settings::display_title(&e.title), Some(e.id.clone())))
            })
            .or_else(|| {
                self.store
                    .shown_tops()
                    .first()
                    .map(|t| (t.1.clone(), self.top_crumb(&t.0)))
            })
            .unwrap_or_default();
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
        // "Delu · held until you choose" on the desktop bar, the lock and "held" on the tablet's.
        let held = self.reader.consent_held && reader;
        let held_short = matches!(
            env.layout,
            crate::delu_mobile::Layout::Compact | crate::delu_mobile::Layout::Overlay
        );
        let status = if held {
            if held_short {
                "held".to_owned()
            } else {
                "held until you choose".to_owned()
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
        // what room the bar has beside the title: the left side as it is laid out below, the
        // right-hand controls (More, Check me with its key cap, the mic) and the gap
        let mut arrows_on = !self.focus_mode.on();
        // the measured left side: the shared cluster (toggle, pair) and the gap before the title
        let mut left = f32::from(crate::shell::chrome::lead())
            + crate::shell::chrome::leading_w(show_toggle, arrows_on)
            + f32::from(crate::shell::chrome::gap());
        // What the right side keeps in any case, and what goes as the room shortens, in the
        // design's order (design/navigation/desktop-medium.png): the mic's word, then Links,
        // then the folder and the status words; the title keeps its minimum. Phones keep all.
        let compact = env.layout == crate::delu_mobile::Layout::Compact;
        // Links shows on every bar but the phone's (its own top bar carries the same button).
        // At 700 and up it is whole (glyph, word, count) or the glyph alone, never gone
        // and never cut off (QA50, QA56): the glyph is a fixed cost, the word and count
        // are the upgrade the plan asks for.
        let chip_counts = self.gx_chip(cx).filter(|_| !compact);
        let has_links = chip_counts.is_some();
        let links_count = chip_counts.map(|(all, _, _)| all).unwrap_or(0);
        let gap = if touch { 6. } else { 10. };
        // Measured in the render tests: 100 px at the tablet size, 131 with the key cap the
        // two-pane touch bar shows, 113 on the desktop (the frames' 112).
        let check_w = if touch && env.layout.docked() {
            131.
        } else if touch {
            100.
        } else {
            113.
        };
        // Without the `voice` feature the mic takes no room at all: no icon width is
        // reserved on any bar, so Links and the title keep the space it used.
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
        // no sidebar is beside the page (§11.3); like Check me its pen never
        // leaves, so its width is part of the fixed right side the plan spends
        // from. On an empty folder it stands down (the centred block owns the
        // page there); the sidebar row stays.
        let show_new = !compact
            && !crate::delu_mobile::sidebar_beside(env.layout, self.sidebar_open)
            && !self.empty_folder_showing();
        let new_note_w = if show_new { bh + gap } else { 0. };
        // The search icon joins the fixed right side too (owner, 2026-12-15): with
        // the sidebar closed it never leaves, so its width is spent here, before
        // the plan -- at 600 the plan's own room is already gone, and an icon
        // charged to it would vanish exactly where it is needed most.
        let show_palette =
            !compact && !crate::delu_mobile::sidebar_beside(env.layout, self.sidebar_open);
        let palette_icon_w = if show_palette { bh + gap } else { 0. };
        // Check me, the counter and More never leave; phones keep the mic too (with `voice`)
        let right_base = if touch { 10. + 44. } else { 14. + 28. }
            + new_note_w
            + palette_icon_w
            + if reader {
                check_w
                    + COUNTER_W
                    + COUNTER_TEXT
                    + if compact && voice_on {
                        mic_icon + gap
                    } else if compact {
                        0.
                    } else {
                        2. * gap
                    }
            } else {
                0.
            };
        // Measured, not estimated: the same string is laid out by the same font at the same size
        // (QA 47: the estimate said the title fit at 1000 and the web's font cut it).
        let size = if touch { 14.5 } else { UI };
        let title_w =
            bar_text_w(window, &title, size, FontWeight(600.)).clamp(TITLE_MIN, TITLE_MAX);
        // The design's fold order (design/design-notes.md §11.3): below 1000 the folder leaves
        // the crumb. It must then take no room either, or a hidden crumb costs the Links
        // button its place (QA 56 P3-3: at 820 the pill kept only its count).
        let folder_can_show = !medium && self.current.is_some() && !folder.is_empty();
        let crumb_w = if folder_can_show {
            // the folder, its 4 px padding, the 8 px gaps around the chevron and the chevron itself
            bar_text_w(window, &folder, size, FontWeight::NORMAL) + 40.
        } else {
            0.
        };
        // Tight room: the arrows fold before the title is cut or the Links
        // glyph is pushed out (neither may leave at 700 and up): their width
        // goes back to the left side's room either way. Judged on the window
        // width, not the pane's, so the sidebar's slide cannot flip it
        // mid-animation and jump the title.
        if arrows_on
            && left
                + right_base
                + title_w
                + BAR_GAP
                + BAR_EDGE
                + if has_links && window.viewport_size().width >= px(700.) {
                    39.
                } else {
                    0.
                }
                > f32::from(window.viewport_size().width)
        {
            arrows_on = false;
            left -= crate::shell::chrome::leading_w(show_toggle, true)
                - crate::shell::chrome::leading_w(show_toggle, false);
        }
        let room = pane_w - left - right_base - BAR_GAP - BAR_EDGE - title_w;
        let mut extras = if reader && !compact && voice_on {
            Extras {
                mic_icon: mic_icon + gap,
                mic_label: mic_full - mic_icon,
                ..Default::default()
            }
        } else {
            Extras::default()
        };
        // The palette trigger (docs/spec/specs/empty-states.md §6): only with the sidebar
        // closed (beside the page, its field is the one labelled entry), never on the phone
        // bar. Its icon's width is in the fixed right side above; the field is a
        // leftover-room upgrade the plan asks for before the label and the words.
        if show_palette {
            extras.palette_field = (if touch { 200. } else { 216. }) + gap;
            extras.palette_icon = bh + gap;
            // The field's minimum (B1): icon, padding and the start of the
            // placeholder; it ellipsizes beyond that (min_w_0 in the trigger).
            extras.palette_min = 120. + gap;
        }
        // The labelled New note's words beyond its pen (pen + gap + padding +
        // word, measured): asked after the palette field and before the status
        // words, so the words fold first and the label next.
        if show_new {
            let word = bar_text_w(
                window,
                crate::settings::tr("新建笔记", "New note"),
                if touch { 14.5 } else { 12.5 },
                FontWeight(600.),
            );
            extras.new_label = word + 42. + gap;
        }
        // At 1100 and up the title may give up its slack so the folder stays (QA 45 item 1).
        // Below that, and on touch layouts, the whole title still wins (QA 24 item 7).
        let title_slack = if !touch {
            (title_w - TITLE_FLOOR).max(0.)
        } else {
            0.
        };
        // The status words beyond the counter, measured at their own size. The
        // counter is always reserved (COUNTER_W in the room), so the fold drops
        // the state word first and the count stays; a held bar's words never
        // fold (the fixed cost applied below).
        let words_extra = if reader {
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
                (bar_text_w(window, &full, size, FontWeight(600.))
                    - bar_text_w(window, &counter, size, FontWeight(600.)))
                .max(0.)
            } else if bare.word.is_empty() {
                0.
            } else {
                let extra = if self.reader.comment_count() > 0 {
                    format!("\u{b7} {}", bare.word)
                } else if long_status {
                    format!("Delu \u{b7} {}", bare.word)
                } else {
                    bare.word.clone()
                };
                bar_text_w(window, &extra, size, FontWeight(600.))
            }
        } else {
            0.
        };
        // The status words never fold away (held or not) at desktop widths:
        // they are a fixed cost like Check me, so Links (to its glyph), the
        // folder and the extra controls give way instead — below the widths
        // where they folded, "reading"/"nothing new"/"failed"/"stopped"
        // could not be read at all (QA 50 P2-1, then the narrow-window
        // reports). A phone-width pane (< 700) keeps its own fold.
        let (room, words_extra) = if held || window.viewport_size().width >= px(700.) {
            (room - words_extra, 0.)
        } else {
            (room, words_extra)
        };
        // The Connections button measured: padding, the graph glyph, the gap and the word.
        // (No count is drawn: slice D decided a dot, no badge. The number
        // lives only in the button's name and tooltip.)
        let links_w = if has_links {
            bar_text_w(window, "Connections", 12.5, FontWeight(600.)) + 39.
        } else {
            0.
        };
        // The Links glyph is a fixed cost too at desktop widths (charged
        // here, asked at zero in the plan; the word is the upgrade, charged
        // on top): the button itself never folds. Below 700 the phone fold
        // keeps its own way.
        let charged_icon = has_links && window.viewport_size().width >= px(700.);
        let room = if charged_icon {
            room - links_w.min(39.)
        } else {
            room
        };
        let mut plan = bar_plan_for(
            room,
            title_slack,
            crumb_w,
            words_extra,
            if charged_icon {
                (links_w - 39.).max(0.)
            } else {
                links_w
            },
            if charged_icon { 0. } else { 39. },
            extras,
            env.layout.docked() && !touch,
        );
        if compact && voice_on {
            plan.mic = true;
            plan.mic_label = true;
        }
        let mic_label = plan.mic_label;
        let (show_folder, show_status) = (plan.folder && folder_can_show, plan.words || held);
        // The count always stands beside the mark, state word or no: the fold
        // drops the word, never the count, and the face is the last thing left.
        let counter = reader
            .then(|| self.reader.comment_count())
            .filter(|n| *n > 0);
        // The stopped line's popover: the reason in one plain line (the shared
        // words) and the button that helps, hung from the status cluster.
        let stopped_pop: Option<AnyElement> = if bare.word == "stopped" && self.reader.stopped_open
        {
            self.reader.stopped.as_ref().and_then(|s| {
                let b = (*self.reader.status_bounds.borrow())?;
                let close = |w: &mut Self, cx: &mut Context<Self>| {
                    w.reader.stopped_open = false;
                    cx.notify();
                };
                let change_model = s.action == delu_reader::FailureAction::ChangeModel;
                let mut pop = crate::design::menu::Popover::new("reader-stopped")
                    .debug_selector("reader-stopped")
                    .padded()
                    .w(px(320.))
                    .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
                    .keyboard(crate::docmenu::on_ws(cx, close))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .text_color(ink)
                            .child(crate::delu_reader::state::stopped_line(
                                s,
                                crate::delu_reader::env::tz_offset_at_ms(s.until_ms),
                            )),
                    );
                pop = pop.child(div().flex().justify_end().child(if change_model {
                    crate::design::Button::primary("reader-stopped-change")
                        .label("Change model")
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.reader.stopped_open = false;
                            w.dismiss_soft_keyboard(window, cx);
                            w.open_reader_settings(false, window, cx);
                        }))
                } else {
                    crate::design::Button::primary("reader-stopped-retry")
                        .label("Try again")
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.reader.stopped_open = false;
                            w.dismiss_soft_keyboard(window, cx);
                            w.reader_check_me(cx);
                        }))
                }));
                let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                Some(
                    deferred(
                        anchored()
                            .anchor(corner)
                            .position(pos)
                            .snap_to_window_with_margin(px(8.))
                            .child(pop),
                    )
                    .with_priority(2)
                    .into_any_element(),
                )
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
                                    w.reader_stop_run();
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
                        .snap_to_window_with_margin(px(8.))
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
            // the fold. No count is drawn (slice D: a dot, no badge).
            // One name with the panel it opens (PO-FINDINGS 6): the button
            // says "Connections", as the panel at its head does.
            let name: SharedString = match links_count {
                0 => "Connections".into(),
                1 => "1 connection".into(),
                n => format!("{n} connections").into(),
            };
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
                .child(glyph("dl-graph", ink3))
                .children(plan.links.then(|| {
                    div()
                        .debug_selector(|| "tb-conn-label".into())
                        .child("Connections")
                }))
                .when(self.gx_live_dot(), |d| {
                    // Slice D: the silent signal — a 6 px ink dot, no badge. Item 14:
                    // inset far enough to sit inside the pill's round end at both
                    // bar heights (26 px desktop, the taller touch bar), not on it.
                    let inset = if touch { 8. } else { 5. };
                    d.child(
                        div()
                            .debug_selector(|| "tb-conn-live-dot".into())
                            .absolute()
                            .top(px(inset))
                            .right(px(inset))
                            .w(px(6.))
                            .h(px(6.))
                            .rounded_full()
                            .bg(ink),
                    )
                })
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
                .on_click(cx.listener(|w, _, window, cx| w.gx_toggle_panel(window, cx)));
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
                                crate::shell::chrome::crumb_word(folder.clone())
                                    .id("top-bar-crumb")
                                    .no_drag()
                                    .px(px(4.))
                                    .rounded(px(4.))
                                    .debug_selector(|| "top-bar-crumb".into())
                                    .when_some(folder_page, |d, page| {
                                        d.cursor_pointer().hover(|s| s.text_color(ink)).on_click(
                                            cx.listener(move |w, _, window, cx| {
                                                w.dismiss_soft_keyboard(window, cx);
                                                w.open(&page, window, cx)
                                            }),
                                        )
                                    })
                            }))
                            .children(show_folder.then(|| glyph("dl-chev-r", ink3)))
                            .child(crate::shell::chrome::crumb_title_named(
                                title,
                                "top-bar-title",
                            )),
                    ),
            ))
            // 16 px stay between the title and the reader status
            .child(div().flex_none().w(px(BAR_GAP)))
            // Outside the reader block below: the palette entry must not vanish with the
            // reader off (specs/empty-states.md §6).
            .children(palette_el)
            .when(reader, |d| {
                d.child(
                    div()
                        .id("reader-status")
                        .debug_selector(|| "reader-status".into())
                        .relative()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(if touch { 13.5 } else { 12.5 }))
                        .text_color(ink3)
                        .whitespace_nowrap()
                        .child(glyph(delu_mark, ink2))
                        .children(counter.filter(|_| !self.reader.consent_held).map(|n| {
                            div()
                                .font_weight(FontWeight(600.))
                                .text_color(ink2)
                                .child(if n == 1 {
                                    "1 comment".to_string()
                                } else {
                                    format!("{n} comments")
                                })
                        }))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .items_center()
                                .min_w_0()
                                // with cards the count carries the line ("9 comments · waiting");
                                // the name shows only with no cards ("Delu · waiting")
                                .children(
                                    (long_status && show_status && counter.is_none() && !held)
                                        .then(|| {
                                            div()
                                                .font_weight(FontWeight(600.))
                                                .text_color(ink2)
                                                .child("Delu")
                                        }),
                                )
                                .children((show_status && (held || !bare.word.is_empty())).then(
                                    || {
                                        div()
                                            .debug_selector(|| "reader-state-word".into())
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .when(held, |d| {
                                                d.debug_selector(|| "reader-held".into())
                                            })
                                            .children(
                                                held.then(|| {
                                                    crate::design::icon("lock", 12., ink3)
                                                }),
                                            )
                                            // Even gaps around the dot: gap, dot, gap, word.
                                            .children(
                                                (if held {
                                                    long_status
                                                } else {
                                                    counter.is_some() || long_status
                                                })
                                                .then(|| div().child("\u{b7}")),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(if held {
                                                        status.clone()
                                                    } else {
                                                        bare.word.clone()
                                                    }),
                                            )
                                    },
                                )),
                        )
                        .when(!bare.tip.is_empty() && !held, |d| d.tip(&bare.tip, None))
                        .when(bare.word != "stopped", |d| {
                            d.cursor_pointer().on_click(
                                cx.listener(|w, _, window, cx| w.reader_toggle_margin(window, cx)),
                            )
                        })
                        .when(bare.word == "stopped", |d| {
                            d.cursor_pointer().on_click(cx.listener(|w, _, _, cx| {
                                w.reader.status_open = false;
                                w.reader.stopped_open = !w.reader.stopped_open;
                                cx.notify();
                            }))
                        })
                        .child({
                            let cell = self.reader.status_bounds.clone();
                            canvas(move |b, _, _| *cell.borrow_mut() = Some(b), |_, _, _, _| {})
                                .absolute()
                                .inset_0()
                        }),
                )
                .children(stopped_pop)
                .children(status_pop)
                // the design's order: status, Connections, Check me, more (the schedule lives in
                // Settings and the palette; a non-default choice rides the status words)
                .children(links_el)
                .children(
                    plan.mic
                        .then(|| self.voice_mic_button_in(touch, mic_label, cx)),
                )
                .child(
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
                                kbd(c(Token::HlInk))
                                    .child(crate::shortcuts::keys("\u{2318}\u{21b5}").to_string())
                            }),
                        ),
                )
            })
            .children(show_new.then(|| {
                if plan.new_label {
                    self.new_note_top_labelled(bh, window, cx)
                } else {
                    self.new_note_compact("tb-new-note", bh, cx)
                }
            }))
            .when(self.current.is_some(), |d| {
                d.child(
                    crate::ui::header_icon("doc-more", "dots")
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

    /// The status bar of the mockup: path and saved state on the left; words and format on the right.
    pub(crate) fn delu_status_bar(
        &mut self,
        safe_bottom: f32,
        window: &mut Window,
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
            .as_ref()
            .and_then(|id| self.entries.iter().find(|e| &e.id == id));
        let top = self
            .current
            .as_deref()
            .and_then(|id| self.store.top_of(id))
            .and_then(|k| self.store.top_path(&k));
        let path = match (top, entry) {
            (Some(t), Some(e)) => format!("{}/{}", crate::ui::tilde(&t), e.meta.rel),
            (_, Some(e)) => e.meta.rel.clone(),
            _ => String::new(),
        };
        // counted once per (note, entries generation), not on every frame
        let words = entry.map_or(0, |e| {
            let key = (e.id.as_str(), self.entries.generation());
            let mut memo = self.words_memo.borrow_mut();
            if (memo.0.as_str(), memo.1) != key {
                *memo = (e.id.clone(), key.1, e.body.split_whitespace().count());
            }
            memo.2
        });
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
                            }),
                    )),
            )
            .when(self.current.is_some(), |d| {
                d.child(
                    div()
                        .when(cfg!(test), |d| d.debug_selector(|| "status-words".into()))
                        .child(crate::plural::counted(words, "word")),
                )
                .child(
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
            chips: chips(&self.store.front_matter_of(&id)),
            edited: self
                .entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.meta.modified)
                .filter(|m| *m > 0),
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
        if p.chips.is_empty() && edited.is_none() && property.is_none() {
            return None;
        }
        let chips = div()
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
            .children(edited.map(|e| div().child(e)));
        let mut col = div().flex().flex_col().w_full().child(chips);
        if let Some(prop) = &property {
            // A property pair's other value draws here, in the properties
            // area, not at the fence (mockup-sync-clash frame 7, round-1
            // review M4).
            col = col.child(
                div()
                    .mt(px(10.))
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(c(Token::Rule2))
                    .flex()
                    .flex_col()
                    .child(self.clash_label_el(
                        prop.ordinal,
                        &prop.pair_ids,
                        if self.clash_info.is_proven(prop.ordinal) {
                            crate::editor::view::LabelWhich::Other
                        } else {
                            crate::editor::view::LabelWhich::VersionB
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .font_family(crate::editor_theme::body_font())
                            .text_size(px(16.5))
                            .line_height(px(25.))
                            .text_color(c(Token::Ink2))
                            .child(prop.value.clone()),
                    ),
            );
        }
        Some(col.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::chips;

    /// QA 21: a note renamed by its title is still listed in the sidebar after a reload, where the
    /// `Essays/*` line of `.delu/folder-order` shows only the children it names.
    #[test]
    fn a_renamed_note_stays_in_the_sidebar_after_a_reload() {
        use delu_doc::store::Store;
        let dir = std::env::temp_dir().join(format!("delu-shell-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        let shown = super::reorder(rows, &order, &Default::default(), &Default::default());
        let names: Vec<&str> = shown.iter().map(|r| r.0.meta.rel.as_str()).collect();
        assert!(shown.iter().any(|r| r.0.id == id), "{names:?}");
        assert_eq!(names, ["Essays/Alpha.md", "Essays/Gamma.md"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// QA 39: a subfolder made under a folder whose `Folder/*` line lists only some notes stays
    /// in the sidebar: the line curates notes ("Show all n" counts them), it does not hide
    /// structure the user just made.
    #[test]
    fn a_new_subfolder_stays_in_the_sidebar_under_a_folder_line() {
        use delu_doc::store::Store;
        let dir = std::env::temp_dir().join(format!("delu-shell-subfolder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        let shown = super::reorder(rows, &order, &Default::default(), &Default::default());
        let names: Vec<&str> = shown.iter().map(|r| r.0.meta.rel.as_str()).collect();
        assert!(names.contains(&"Essays/Sub"), "{names:?}");
        assert!(names.contains(&"Essays/Alpha.md"), "{names:?}");
        assert!(!names.contains(&"Essays/Beta.md"), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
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

    /// The plan against the widths measured in design/navigation (a headless render of
    /// mockup-navigation.html, 4 Dec 2026): each frame's content at its pane width. The
    /// schedule control has left the bar, so the frames'
    /// 171 px cadence reserve is gone from the right side below.
    #[test]
    fn top_bar_plan_matches_the_frames() {
        use super::*;
        // the frames have no mic button: More, Check me, the counter, two gaps
        let desk_right = 14. + 28. + 112. + COUNTER_W + 20.;
        let room = |pane: f32, left: f32, right: f32| pane - left - right - BAR_GAP - TITLE_MIN;
        // desktop-expanded (pane 898, left 86): the status words and the folder, no Links
        let status = words_w("4 notes · 1 open point".chars().count(), false);
        assert!((status - 147.).abs() < 12., "{status}");
        let p = bar_plan(
            room(898., 86., desk_right),
            0.,
            folder_w("Essays"),
            status - COUNTER_W,
            0.,
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                links: false,
                links_icon: false,
                words: true,
                mic: false,
                mic_label: false,
                palette_field: false,
                palette_icon: false,
                palette_w: 0.,
                new_label: false,
            }
        );
        // desktop-note (pane 1190, left 86, "Reading notes", Links): everything
        let w = words_w("Delu · read to ¶3 · 1 note".chars().count(), false) - COUNTER_W;
        let p = bar_plan(
            room(1190., 86., desk_right),
            0.,
            folder_w("Reading notes"),
            w,
            links_w(),
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                links: true,
                links_icon: false,
                words: true,
                mic: false,
                mic_label: false,
                palette_field: false,
                palette_icon: false,
                palette_w: 0.,
                new_label: false,
            }
        );
        // the folder is asked first (QA 45 item 1: it shows whenever it fits), then Links,
        // then the words fold to the counter. At 910 the frame folded the words to keep the
        // cadence list; with the list gone from the bar, everything fits.
        let p = bar_plan(
            room(910., 86., desk_right),
            0.,
            folder_w("Reading notes"),
            w,
            links_w(),
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                links: true,
                links_icon: false,
                words: true,
                mic: false,
                mic_label: false,
                palette_field: false,
                palette_icon: false,
                palette_w: 0.,
                new_label: false,
            }
        );
        // a long status ("Delu · read to ¶10 · 5 notes · 1 open point") beside Links
        let long = words_w(
            "Delu · read to ¶10 · 5 notes · 1 open point"
                .chars()
                .count(),
            false,
        ) - COUNTER_W;
        let links = links_w();
        assert!(bar_plan(long + links + 1., 0., 0., long, links, Extras::default()).links);
        assert!(bar_plan(links + 1., 0., 0., long, links, Extras::default()).links);
        assert!(bar_plan(long + links + 1., 0., 0., long, links, Extras::default()).words);
        let p = bar_plan(
            room(780., 86., desk_right),
            0.,
            folder_w("Essays"),
            status - COUNTER_W,
            0.,
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                links: false,
                links_icon: false,
                words: true,
                mic: false,
                mic_label: false,
                palette_field: false,
                palette_icon: false,
                palette_w: 0.,
                new_label: false,
            }
        );
        // tablet-portrait-note (pane 820, left 160, right with the counter; the cadence
        // list's 203 is gone from this bar too, so the words now fit beside the counter)
        let touch_right = 10. + 44. + 99. + 44. + COUNTER_W + 24.;
        let p = bar_plan(
            room(820., 160., touch_right),
            0.,
            0.,
            words_w("4 notes".len(), true) - COUNTER_W,
            0.,
            Extras::default(),
        );
        assert!(p.words);
        // the measured widths of the folder and Links
        assert!((folder_w("Essays") - 76.).abs() < 6.);
        assert!((folder_w("Reading notes") - 119.).abs() < 6.);
        assert!((links_w() - 120.).abs() < 6.);
    }

    /// The owner's fold order (2026-12-15, width stage added by follow-up B1):
    /// the status words fold first, then the palette field gives up width
    /// down to its minimum (150 here) before the labelled New note folds to
    /// its pen, then the field to its icon -- and the icon itself never
    /// leaves while the sidebar is closed: its width is in the caller's
    /// fixed right side, so `room` here is already past it and the icon
    /// shows at any room. The asks run field-to-minimum (150-38=112 spend),
    /// label (110), the field growing back to 226, then words (90); each
    /// step's boundary is pinned below.
    #[test]
    fn the_status_words_fold_first_then_the_field_shrinks_then_new_note_then_the_icon() {
        use super::*;
        let links = links_w();
        let extras = Extras {
            palette_field: 226.,
            palette_icon: 38.,
            palette_min: 150.,
            new_label: 110.,
            ..Default::default()
        };
        let words = 90.;
        // Room for Links, the field at its minimum and the label, but not
        // the words: the label stays (B1) and the field sits at its minimum.
        let p = bar_plan(links + 112. + 110., 0., 0., words, links, extras);
        assert!(
            p.links && p.palette_field && p.palette_w == 150. && p.new_label && !p.words,
            "{p:?}"
        );
        // each cumulative step, one pixel short and at the step
        let p = bar_plan(0., 0., 0., words, 0., extras);
        assert!(
            p.palette_icon && !p.palette_field && p.palette_w == 0. && !p.new_label && !p.words,
            "{p:?}"
        );
        // Below the minimum the label ask still runs (old order): at 111 the
        // field is the icon and the label fits.
        let p = bar_plan(111., 0., 0., words, 0., extras);
        assert!(p.palette_icon && p.new_label && !p.words, "{p:?}");
        let p = bar_plan(112., 0., 0., words, 0., extras);
        assert!(
            p.palette_field && p.palette_w == 150. && !p.new_label,
            "{p:?}"
        );
        assert!(!bar_plan(221., 0., 0., words, 0., extras).new_label);
        let p = bar_plan(222., 0., 0., words, 0., extras);
        assert!(p.new_label && !p.words && p.palette_w == 150., "{p:?}");
        // The field grows back before the words are asked: at 311 it is
        // already full, and the words wait for the full sum (388).
        let p = bar_plan(311., 0., 0., words, 0., extras);
        assert!(!p.words && p.palette_w == 226., "{p:?}");
        assert!(!bar_plan(387., 0., 0., words, 0., extras).words);
        let p = bar_plan(388., 0., 0., words, 0., extras);
        assert!(p.words && p.palette_w == 226., "{p:?}");
        assert_eq!(bar_plan(900., 0., 0., words, 0., extras).palette_w, 226.);
        // below the minimum the old order stands: the field ask fails at its
        // minimum, then label (110 > room), then words (90 <= room)
        let p = bar_plan(100., 0., 0., words, 0., extras);
        assert!(p.palette_icon && !p.new_label && p.words, "{p:?}");
        // the icon survives even when the folder and Links would eat everything else
        let p = bar_plan(0., 0., 1000., words, 500., extras);
        assert!(p.palette_icon && !p.folder && !p.links && !p.words, "{p:?}");
    }

    /// QA 45 item 1: the folder is kept while it fits, the title giving up room first.
    #[test]
    fn the_folder_is_kept_before_the_title_is_cut() {
        use super::*;
        // no room beyond the title, but the title could be cut by 100: the folder stays
        assert!(bar_plan(0., 100., 90., 40., 60., Extras::default()).folder);
        assert!(!bar_plan(0., 80., 90., 40., 60., Extras::default()).folder);
        // and it does not wait for the status words
        assert!(bar_plan(95., 0., 90., 40., 60., Extras::default()).folder);
    }

    /// Links is whole or gone: one button, glyph and word together, with no count-only or
    /// glyph-only fallback; all before the title is cut below its minimum.
    #[test]
    fn the_links_button_is_whole_or_gone() {
        use super::*;
        let links = links_w();
        assert!(bar_plan(links + 1., 0., 0., 0., links, Extras::default()).links);
        // one pixel short of the whole button: it goes, rather than shrinking
        assert!(!bar_plan(links - 1., 0., 0., 0., links, Extras::default()).links);
        assert!(!bar_plan(1., 0., 0., 0., links, Extras::default()).links);
        // no Links (no open note): no button, and no room spent on it
        assert!(!bar_plan(100., 0., 0., 0., 0., Extras::default()).links);
    }

    /// QA 55 D1: at 1440 with the library open the wide bar keeps Speak (with its word)
    /// and the Links button gives way first (design/voice/desktop-entry.png,
    /// which shows Speak and no Links button at that width).
    #[test]
    fn the_wide_bar_keeps_speak_before_links() {
        use super::*;
        let extras = Extras {
            mic_icon: 38.,
            mic_label: 60.,
            ..Default::default()
        };
        let links = links_w();
        // room for Speak with its word and Links, and one pixel less
        let room = links + 38. + 60. - 1.;
        let wide = bar_plan_for(room, 0., 0., 0., links, 39., extras, true);
        assert!(wide.mic && wide.mic_label);
        assert!(!wide.links);
        // the same room in the medium order spends it on Links and loses Speak's word
        let medium = bar_plan(room, 0., 0., 0., links, extras);
        assert!(medium.links && medium.mic && !medium.mic_label);
    }

    /// QA 24 item 7: at medium widths the title is whole and Speak and Links go
    /// before it is cut (design/navigation/desktop-medium.png).
    #[test]
    fn the_title_is_kept_whole_before_the_optional_controls() {
        use super::*;
        let title = title_need(
            "A street is a room without a ceiling".chars().count(),
            false,
        );
        assert!(title > TITLE_MIN && title <= TITLE_MAX, "{title}");
        let extras = Extras {
            mic_icon: 38.,
            mic_label: 60.,
            ..Default::default()
        };
        let links = links_w();
        // plenty of room: everything
        let p = bar_plan(900., 0., 80., 90., links, extras);
        assert!(p.links && p.mic && p.mic_label && p.words && p.folder);
        // short of room: the words, the mic's word and then the mic go first, Links last
        let p = bar_plan(links + 38. + 10., 0., 0., 90., links, extras);
        assert!(p.links && p.mic && !p.mic_label && !p.words);
        let p = bar_plan(links + 10., 0., 0., 90., links, extras);
        assert!(p.links && !p.mic);
        let p = bar_plan(links - 1., 0., 0., 90., links, extras);
        assert!(!p.links);
        // no room left after the whole title: only Check me, the counter and More remain
        let p = bar_plan(0., 0., 80., 90., links, extras);
        assert!(!p.links && !p.mic && !p.words && !p.folder);
    }
}
