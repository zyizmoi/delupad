//! Delu Pad's window shell: the sidebar, the top bar and the status bar of design/mockup.html
//! ("Desktop, writing"), drawn from Delu tokens over Delu Pad's workspace state.

use crate::app::{RowMenu, View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::store::Entry;
use crate::ui::{TipExt, TitleBarExt, icon};
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;

/// How many notes' saved `[[…]]` links the sidebar keeps for the listing's next parse: a session's
/// last saves, small next to a library; the oldest falls out first.
const SAVED_WIKI_NOTES: usize = 64;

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
    /// The cadence dropdown is open, and where its button is.
    pub(crate) cadence_open: bool,
    cadence_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The library switcher's menu is open, and where its button is (the sidebar's name, the drawer's, the phone's).
    pub(crate) lib_open: bool,
    lib_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// When "Check me" was last pressed: the pear button hops from then (design/motion.md).
    pub(crate) check_at: std::cell::Cell<Option<web_time::Instant>>,
}

/// The sidebar's three places, each a page of its own (navigation spec 5.1; audit 25): Today,
/// Inbox and Pinned are destinations, not rows that unfold into a list under the nav.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quick {
    Today,
    Inbox,
    Pinned,
}

impl Quick {
    /// The three, in the sidebar's order.
    pub const ALL: [Quick; 3] = [Quick::Today, Quick::Inbox, Quick::Pinned];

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

    /// The web history hash's name (`#/today`, navigation spec 8.2): the routes are the web's and
    /// the tests'.
    #[cfg(any(target_family = "wasm", test))]
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            Quick::Today => "today",
            Quick::Inbox => "inbox",
            Quick::Pinned => "pinned",
        }
    }

    /// The place a route's name says, if any.
    #[cfg(any(target_family = "wasm", test))]
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Quick::ALL.into_iter().find(|q| q.slug() == slug)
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

    /// Notes that link to the open one: (id, title).
    pub(crate) fn linked_notes(&self) -> &[(String, String)] {
        &self.linked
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
/// 11.3 item 5): the title keeps its whole width first ([`title_need`]); the Connections chip, the
/// cadence list, the mic, the status words and the crumb's folder are granted what room is left, in
/// that order, so the folder leaves first and the mic, the mode list and the chip go before the
/// title is cut. The right-hand controls
/// never move. Widths are measured in the frames (a headless render of
/// design/mockup-navigation.html, 4 Dec 2026), see the test below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BarPlan {
    pub folder: bool,
    /// The Connections pill with its words and the tension tile.
    pub chip: bool,
    /// The pill as its glyph, the count and the tension tile (a narrow bar, like the phone's):
    /// the count stays visible when the words cannot (idea-visualisation.md §6.13).
    pub chip_count: bool,
    /// The pill as its graph glyph alone: the step between the count and losing it, so the
    /// title is never cut to keep the chip's words (owner, 5 Dec 2026).
    pub chip_glyph: bool,
    pub words: bool,
    /// The cadence list ("After each paragraph").
    pub cadence: bool,
    /// The mic button, and whether it keeps its word ("Speak").
    pub mic: bool,
    pub mic_label: bool,
}

/// The widths of the optional right-hand controls, 0 where the bar has none to offer.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Extras {
    pub cadence: f32,
    pub mic_icon: f32,
    pub mic_label: f32,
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
/// The Connections pill with its gap (frames: "6 connections" 125 + 10): the 8 and 9 px padding,
/// the 16 px graph glyph and the text at 12.5 semibold; a tension adds the 16 px tile and its gaps.
#[cfg(test)]
pub(crate) fn chip_w(chars: usize) -> f32 {
    39. + chars as f32 * 7.4
}

/// `room`: the pane minus everything that never leaves (left side, Check me, More, the counter,
/// the gap) and the whole title. What is left goes by the design's order
/// (design/navigation/desktop-medium.png): the chip first, then the cadence list, the mic (its
/// icon, then its word), the status words and last the folder; they leave in the reverse order, so
/// Speak, the mode list and the chip are gone before the title is ever cut.
/// `chip_count`: the pill's glyph, count and tension tile, the phone's narrow shape.
#[cfg(test)]
pub(crate) fn bar_plan(
    room: f32,
    title_slack: f32,
    folder: f32,
    words_extra: f32,
    chip: f32,
    chip_count: f32,
    extras: Extras,
) -> BarPlan {
    bar_plan_for(
        room,
        title_slack,
        folder,
        words_extra,
        chip,
        chip_count,
        extras,
        false,
    )
}

/// [`bar_plan`] with the wide desktop's order: there Speak and the cadence list outrank the
/// Connections pill (design/voice/desktop-entry.png, 1440 with the library open, shows Speak and
/// no pill). Elsewhere the pill comes first, as the owner asked for narrow bars.
#[allow(clippy::too_many_arguments)]
fn bar_plan_for(
    room: f32,
    title_slack: f32,
    folder: f32,
    words_extra: f32,
    chip_full_w: f32,
    chip_count_px: f32,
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
    fn take_chip(room: &mut f32, full: f32, count: f32) -> (bool, bool, bool) {
        if full <= 0. {
            return (false, false, false);
        }
        if take(room, full) {
            return (true, false, false);
        }
        if count > 0. && take(room, count) {
            return (false, true, false);
        }
        (false, false, take(room, chip_w_icon()))
    }
    // The folder is asked first: it shows whenever it fits, the title giving up its slack
    // (what it holds beyond [`TITLE_FLOOR`]) before the folder goes (QA 45 item 1).
    let keep_folder = folder > 0. && room + title_slack.max(0.) >= folder;
    let mut room = if keep_folder { room - folder } else { room };
    let (chip, chip_count, chip_glyph);
    let (cadence, mic, mic_label);
    if mic_first {
        cadence = extras.cadence > 0. && take(&mut room, extras.cadence);
        mic = extras.mic_icon > 0. && take(&mut room, extras.mic_icon);
        mic_label = mic && extras.mic_label > 0. && take(&mut room, extras.mic_label);
        (chip, chip_count, chip_glyph) = take_chip(&mut room, chip_full_w, chip_count_px);
    } else {
        (chip, chip_count, chip_glyph) = take_chip(&mut room, chip_full_w, chip_count_px);
        cadence = extras.cadence > 0. && take(&mut room, extras.cadence);
        mic = extras.mic_icon > 0. && take(&mut room, extras.mic_icon);
        mic_label = mic && extras.mic_label > 0. && take(&mut room, extras.mic_label);
    }
    let words = take(&mut room, words_extra);
    BarPlan {
        folder: keep_folder,
        chip,
        chip_count,
        chip_glyph,
        words,
        cadence,
        mic,
        mic_label,
    }
}

/// The pill as its glyph and count, without the words: the padding, the 16 px glyph, the gap, two
/// digits and the gap before the tension tile. A test's estimate; the bar measures the number.
#[cfg(test)]
pub(crate) fn chip_count_w(digits: usize) -> f32 {
    39. + 7.4 * digits as f32
}

/// The pill with its glyph alone: its 8 and 9 px padding and the 16 px graph glyph.
pub(crate) fn chip_w_icon() -> f32 {
    33.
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
    // a "Folder/*" line shows only the children listed by name, until the folder says "Show all n"
    let only = |e: &Entry| {
        e.meta.rel.rsplit_once('/').is_some_and(|(dir, _)| {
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
    #[allow(clippy::too_many_arguments)]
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
        let special = matches!(key, "quick" | "graph" | "voice");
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
                            .when(cfg!(test) && ringed, |d| {
                                d.debug_selector(|| "sidebar-label-focused".into())
                            })
                            .child(label),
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

    /// The sidebar of the mockup: library, search, Today / Inbox / Pinned, Notes, Linked here, footer.
    pub(crate) fn render_delu_sidebar(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_sidebar_state(cx);
        // the row the keys are on, while the keyboard moved last: its ring and its buttons
        self.tree_lit = self.tree_ring(window);
        let current = if self.view == View::Doc {
            self.current.clone()
        } else {
            None
        };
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
                        "Delu Notes".to_string()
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
            .child(div().child("Search or jump to\u{2026}"))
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
        let search = crate::design::focus::control(search, 6., true, false, window, cx);

        // Today, Inbox, Pinned: destinations (navigation spec 5.1), each its own page, so the nav
        // never grows a list under itself (B2-25). The Inbox count stays.
        let mut quick_rows = div().flex_none().flex().flex_col().gap(px(1.)).px(px(8.));
        for kind in Quick::ALL {
            let n = self.sidebar_model.quick[kind.index()].len();
            let active = self.view == View::List(kind);
            quick_rows = quick_rows.child(
                self.shell_row(
                    "quick",
                    kind.title(),
                    kind.title().into(),
                    8.,
                    Some(glyph(kind.icon(), ink3).into_any_element()),
                    (kind == Quick::Inbox && n > 0).then_some(n),
                    active,
                    false,
                    None,
                    cx,
                )
                .debug_selector(move || {
                    match kind {
                        Quick::Today => "dl-quick-Today",
                        Quick::Inbox => "dl-quick-Inbox",
                        Quick::Pinned => "dl-quick-Pinned",
                    }
                    .into()
                })
                .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
                    w.show_view(View::List(kind), cx);
                })),
            );
        }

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
            .child(
                div()
                    .flex_none()
                    .font_family(crate::theme::NUMERAL_FONT)
                    .text_size(px(11.))
                    .text_color(ink3)
                    .child(
                        crate::shortcuts::keys("\u{2318}\u{21e7}G")
                            .chars()
                            .map(|c| c.to_string())
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                    .debug_selector(|| "sidebar-shortcut-graph".into()),
            )
            .on_click(cx.listener(|w, _: &ClickEvent, _, cx| {
                w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
            }));
        quick_rows = quick_rows.child(graph_row);

        // Notes and Linked here: one virtual list. The tree's rows are flattened in the model
        // (`sidebar_model.rs`), so a frame builds the rows in view and no more, whatever the library's size.
        let show_all = if current.is_some()
            && let Some((n, _, p)) = self.gx_chip(cx)
            && n + p > 0
        {
            Some(n)
        } else {
            None
        };
        let tree = self.sidebar_model.rows.clone();
        let linked_n = if current.is_some() {
            self.shell.linked.len()
        } else {
            0
        };
        let layout = crate::sidebar_model::Layout::new(
            tree.len(),
            linked_n,
            show_all.is_some(),
            self.refused.len(),
        );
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
                                // the same 29 px slot and baseline as "Linked here"; a fact, not an error
                                return div()
                                    .relative()
                                    .top(px(crate::sidebar_model::LINKED_SHIFT - 1.))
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
                            Item::Label => {
                                // text 18 px under the row above (the mockup's .sb-label), 6 above the first link
                                return div()
                                    .relative()
                                    .top(px(crate::sidebar_model::LINKED_SHIFT - 1.))
                                    .w_full()
                                    .h(px(crate::sidebar_model::ROW_H))
                                    .px(px(16.))
                                    .pb(px(4.))
                                    .flex()
                                    .items_end()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight(600.))
                                    .text_color(ink3)
                                    .child("Linked here")
                                    .into_any_element();
                            }
                            Item::Pad => return div().into_any_element(),
                            Item::Linked(k) => {
                                let Some((id, title)) = w.shell.linked.get(k) else {
                                    return div().into_any_element();
                                };
                                w.shell_row(
                                    "link",
                                    id,
                                    title.clone().into(),
                                    8.,
                                    Some(glyph("link-chain", ink3).into_any_element()),
                                    None,
                                    false,
                                    false,
                                    None,
                                    cx,
                                )
                            }
                            Item::ShowAll => w
                                .shell_row(
                                    "graph",
                                    "all-connections",
                                    "Show all connections".into(),
                                    8.,
                                    Some(glyph("dl-graph", ink3).into_any_element()),
                                    show_all,
                                    w.gx.note_connections,
                                    false,
                                    None,
                                    cx,
                                )
                                .on_click(cx.listener(|w, _: &ClickEvent, _, cx| {
                                    w.gx_show_connections(cx)
                                })),
                        };
                        // under a label the rows sit lower than their slot, as the label does
                        let shift = if layout.shifted_from().is_some_and(|s| i >= s) {
                            crate::sidebar_model::LINKED_SHIFT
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
                "Delu Notes".to_string()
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

    /// Picks when Delu reads from the top bar's menu: saved with the other Delu settings, so a reload
    /// keeps it, and the bridge follows through `reader_apply_prefs` (B2-10). A second press of a
    /// checked row closes the menu and changes nothing.
    pub(crate) fn select_cadence(
        &mut self,
        cadence: crate::delu_settings::Cadence,
        cx: &mut Context<Self>,
    ) {
        self.shell.cadence_open = false;
        // the bridge applies the saved ReaderPrefs (`set_pref` → `reader_apply_prefs`); setting it here
        // too would fight the save on a write that failed
        self.set_pref(|p| p.reader.cadence = cadence, cx);
        cx.notify();
    }

    /// Today, Inbox or Pinned: a page of its notes (navigation spec 5.1, mockup-navigation
    /// `.nv-page`): the page header with the arrows and the sidebar toggle, a 28 px title, how many
    /// notes, then one row a note — its page glyph, title, folder and when it was last written.
    /// The sidebar stays (these are not full-page surfaces), so Back is the way out.
    pub(crate) fn render_quick_page(&mut self, kind: Quick, cx: &mut Context<Self>) -> AnyElement {
        // the list is the model's, built when the library changed; build it now if nothing has
        let single = self.store.shown_tops().len() <= 1;
        self.sync_sidebar_model(single);
        let ink2 = c(Token::Ink2);
        let ink3 = c(Token::Ink3);
        let ids = self.sidebar_model.quick[kind.index()].clone();
        let n = ids.len();
        let title =
            crate::shell::chrome::title(kind.title()).debug_selector(|| "page-title".into());
        let header = crate::trash::page_header_with(self, title, cx);
        let intro = if n == 1 {
            "1 note".to_string()
        } else {
            format!("{n} notes")
        };
        let heading = div()
            .debug_selector(|| "quick-heading".into())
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
        // the columns' labels: Note, In, Edited (mockup-navigation `.nv-list .lh`)
        // a phone has no room for the folder column beside the title: Note and Edited only
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let cols = div()
            .debug_selector(|| "quick-cols".into())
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
                    .children((!compact).then(|| div().w(px(190.)).child("In")))
                    .child(div().w(px(110.)).child("Edited")),
            );
        let scroll = self.quick_scroll.clone();
        let list: AnyElement = if n == 0 {
            div()
                .px(px(40.))
                .pt(px(20.))
                .text_size(px(14.))
                .text_color(ink3)
                .child("Nothing here yet")
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .px(px(40.))
                // the rows share the labels' 880, so their columns line up with Note, In and Edited
                .child(
                    div().max_w(px(880.)).h_full().w_full().child(
                        uniform_list(
                            "quick-rows",
                            n,
                            cx.processor(move |w, range: std::ops::Range<usize>, _, cx| {
                                let ids = &ids;
                                range
                                    .map(|i| {
                                        let Some(e) = ids.get(i).and_then(|ix| w.entries.get(*ix))
                                        else {
                                            return div().into_any_element();
                                        };
                                        w.quick_note_row(e, compact, cx)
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
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(crate::design::motion::slide_x(slide, heading))
            .child(crate::design::motion::slide_x(slide, cols))
            .child(crate::design::motion::slide_x(slide, list))
            .into_any_element()
    }

    /// One row of a Today, Inbox or Pinned page: 40 px, a hairline above, the page glyph and the
    /// title, the folder it is in, and when it was last written.
    fn quick_note_row(&self, e: &Entry, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink3 = c(Token::Ink3);
        let id = e.id.clone();
        let folder = e
            .meta
            .parent
            .as_ref()
            .and_then(|p| self.entries.iter().find(|x| &x.id == p))
            .map(|x| crate::settings::display_title(&x.title))
            .unwrap_or_else(|| "Notes".to_string());
        div()
            .id(SharedString::from(format!("quick-row-{}", e.id)))
            .debug_selector(|| "quick-row".into())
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

    /// Esc on the open cadence dropdown shuts it: whether one was open.
    pub(crate) fn close_cadence_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let was = std::mem::take(&mut self.shell.cadence_open);
        if was {
            cx.notify();
        }
        was
    }

    /// The cadence dropdown under the top bar's "After each paragraph".
    pub(crate) fn shell_menus(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::design::{MenuItem, Popover};
        let mut out: Vec<AnyElement> = self.library_menu(window, cx).into_iter().collect();
        let (true, Some(b)) = (self.shell.cadence_open, self.shell.cadence_bounds.get()) else {
            return out;
        };
        // while the consent sheet holds Delu, the reader reads only on Check me (Sec B8)
        let consent_held = self.reader.consent_held;
        let cadence = if consent_held {
            crate::delu_settings::Cadence::OnAsk
        } else {
            crate::settings::prefs().reader.cadence
        };
        let close = |w: &mut Self, cx: &mut Context<Self>| {
            w.shell.cadence_open = false;
            cx.notify();
        };
        let mut menu = Popover::new("reader-cadence")
            .menu()
            .w(px(220.))
            .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
            .keyboard(crate::docmenu::on_ws(cx, close));
        for (i, c) in crate::delu_settings::Cadence::ALL.into_iter().enumerate() {
            menu = menu.child(
                MenuItem::new(SharedString::from(format!("cadence-{i}")))
                    .label(c.label())
                    .checked(cadence == c)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if consent_held {
                            // changing a held cadence is the sheet's question, never a silent edit
                            w.shell.cadence_open = false;
                            crate::delu_consent::review(cx);
                            cx.notify();
                        } else {
                            // saved with the other Delu settings; the bridge follows the save
                            w.select_cadence(c, cx);
                        }
                    })),
            );
        }
        let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
        out.push(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element(),
        );
        out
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
                    "Delu Notes".to_owned()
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

    pub(crate) fn shell_mode_label(&self) -> &'static str {
        // a held reader reads only on Check me (Sec B8); otherwise the bridge's live mode, named
        // by the one table (B2-10)
        if self.reader.consent_held {
            return crate::delu_settings::Cadence::OnAsk.label();
        }
        crate::delu_settings::Cadence::from_mode(
            self.reader
                .bridge
                .as_ref()
                .map_or(delu_ai::Mode::AfterParagraph, |b| b.mode()),
        )
        .label()
    }

    /// The top bar of the mockup: crumb on the left; the reader's state, cadence, Check me and "more" on the right.
    /// `pane_w`: the width of the page pane (the status words go when it is narrow).
    /// `check_dy`: how far down the pear button sits on this frame (`Shell::check_hop`; 0 at rest).
    pub(crate) fn delu_top_bar(
        &self,
        pane_w: f32,
        check_dy: f32,
        window: &Window,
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
        let ghost = |id: &'static str| {
            div()
                .id(id)
                .h(px(if crate::delu_mobile::touch_targets() {
                    44.
                } else {
                    28.
                }))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .flex_none()
                .cursor_default()
                .text_size(px(if crate::delu_mobile::touch_targets() {
                    14.5
                } else {
                    12.5
                }))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink2)
                .whitespace_nowrap()
                .hover(|s| s.bg(c(Token::Paper3)))
        };
        // no note open (the last one was deleted): the reader's leftovers are not shown
        let reader =
            self.current.is_some() && self.reader.path.is_some() && self.reader.bridge.is_some();
        let env = crate::delu_mobile::env(cx);
        let touch = crate::delu_mobile::touch_targets();
        let medium = env.layout == crate::delu_mobile::Layout::Overlay;
        // the frame's one shape: with the Connections panel open this is the gutter (B2-12)
        let wide = crate::delu_mobile::metrics::current_shape()
            == crate::delu_mobile::metrics::MarginShape::Column;
        let bh = if touch { 44. } else { 28. };
        let long_status = !touch || (!medium && !self.sidebar_open);
        let reading = self.reader.busy();
        let status = self.reader.status_text();
        // the worried mark while the status says that something Delu tried went wrong
        let delu_mark = crate::delu_face::mark(self.reader.troubled());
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
        let mode = self.shell_mode_label();
        let record_more = self.more_btn_bounds.clone();
        let record_mode = self.shell.cadence_bounds.clone();
        // From render time: an outside press has already shut the menu when the click arrives.
        let kbd = |color: Hsla| {
            div()
                .px(px(5.))
                .py(px(3.))
                .rounded(px(4.))
                .border_1()
                .border_color(color)
                .font_family(crate::theme::MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(10.5))
                .line_height(px(10.5))
                .text_color(color)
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
        // right-hand controls (More, Check me with its key cap, the cadence, the mic) and the gap
        let arrows_on = !self.focus_mode.on();
        // the measured left side: the shared cluster (toggle, pair) and the gap before the title
        let left = f32::from(crate::shell::chrome::lead())
            + crate::shell::chrome::leading_w(show_toggle, arrows_on)
            + f32::from(crate::shell::chrome::gap());
        // What the right side keeps in any case, and what goes as the room shortens, in the
        // design's order (design/navigation/desktop-medium.png): the mic's word, then the cadence
        // list, then the folder and the status words; the title keeps its minimum. Phones keep all.
        let compact = env.layout == crate::delu_mobile::Layout::Compact;
        // The pill shows on every bar but the phone's (its own dock carries it, B7); a narrow bar
        // keeps its glyph alone before it goes (B2-42, QA 49 A8: it was gone at 1000).
        let gx_chip = self.gx_chip(cx).filter(|_| !compact);
        let chip_text =
            gx_chip.map(|(n, t, p)| crate::plural::chip_parts(n, t, p).join(" \u{b7} "));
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
        let cadence_w = (if touch { 203. } else { 171. }) + gap;
        let mic_full = if touch { 98. } else { 88. };
        let mic_icon = if compact {
            mic_full
        } else if touch {
            44.
        } else {
            28.
        };
        // Check me, the counter and More never leave; phones keep the mic and the cadence too
        let right_base = if touch { 10. + 44. } else { 14. + 28. }
            + if reader {
                check_w
                    + COUNTER_W
                    + COUNTER_TEXT
                    + if compact {
                        mic_icon + cadence_w + 2. * gap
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
        // the crumb. It must then take no room either, or a hidden crumb costs the Connections
        // pill its words (QA 56 P3-3: at 820 the pill kept only its count).
        let folder_can_show = !medium && self.current.is_some() && !folder.is_empty();
        let crumb_w = if folder_can_show {
            // the folder, its 4 px padding, the 8 px gaps around the chevron and the chevron itself
            bar_text_w(window, &folder, size, FontWeight::NORMAL) + 40.
        } else {
            0.
        };
        let room = pane_w - left - right_base - BAR_GAP - BAR_EDGE - title_w;
        let extras = if reader && !compact {
            Extras {
                cadence: cadence_w,
                mic_icon: mic_icon + gap,
                mic_label: mic_full - mic_icon,
            }
        } else {
            Extras::default()
        };
        // At 1100 and up the title may give up its slack so the folder stays (QA 45 item 1).
        // Below that, and on touch layouts, the whole title still wins (QA 24 item 7).
        let title_slack = if !touch {
            (title_w - TITLE_FLOOR).max(0.)
        } else {
            0.
        };
        // The status words beyond the folded counter, and the chip, measured at their own size.
        let words_extra = if reader {
            let n = self.reader.live().count();
            let counter = if n == 1 {
                "1 note".to_owned()
            } else {
                format!("{n} notes")
            };
            let full = if long_status {
                format!("Delu \u{b7} {status}")
            } else {
                status.clone()
            };
            let size = if touch { 13.5 } else { 12.5 };
            (bar_text_w(window, &full, size, FontWeight(600.))
                - bar_text_w(window, &counter, size, FontWeight(600.)))
            .max(0.)
        } else {
            0.
        };
        // A held bar keeps its words where they never fold: they are a fixed cost like Check me,
        // so the chip, the folder and the extra controls give way instead (QA 50 P2-1: at 1440
        // the Connections pill took the room and "held until you choose" went with it).
        let (room, words_extra) = if held {
            (room - words_extra, 0.)
        } else {
            (room, words_extra)
        };
        // padding, the graph glyph, the contradiction tile when there are tensions, and the gaps
        let chip_tensions = gx_chip.map_or(0, |(_, t, _)| t);
        let chip_w = chip_text.as_deref().map_or(0., |t| {
            bar_text_w(window, t, 12.5, FontWeight(600.))
                + 39.
                + if chip_tensions > 0 { 22. } else { 0. }
        });
        // the phone's shape: the glyph, the count, and the tension tile (idea-visualisation §6.13)
        let chip_count = gx_chip.map_or(0., |(n, _, t)| {
            bar_text_w(window, &n.to_string(), 12.5, FontWeight(600.))
                + 33.
                + 6.
                + if t > 0 { 22. } else { 0. }
        });
        let mut plan = bar_plan_for(
            room,
            title_slack,
            crumb_w,
            words_extra,
            chip_w,
            chip_count,
            extras,
            env.layout.docked() && !touch,
        );
        if compact {
            (plan.cadence, plan.mic, plan.mic_label) = (true, true, true);
        }
        let (show_cadence, mic_label) = (plan.cadence, plan.mic_label);
        let (show_folder, show_status) = (plan.folder && folder_can_show, plan.words || held);
        // folded: the number of notes beside the mark, as the tablet frame draws it
        let counter = (!show_status)
            .then(|| self.reader.live().count())
            .filter(|n| *n > 0);
        // The Connections pill (design/mockup.html `.cchip`): 26 high, pill, --paper-3, the graph
        // glyph at its left and the contradiction tile before the tension count (B2-42). Open, it
        // keeps an inset 1.5 px --rule-3 outline so nothing moves; pressed, it sits 1 px lower.
        // Narrow bars keep the count, then the glyph alone, before the chip goes (owner,
        // 5 Dec 2026; the count is the phone's shape, idea-visualisation §6.13).
        let chip_el = gx_chip
            .filter(|_| plan.chip || plan.chip_count || plan.chip_glyph)
            .map(|(n, t, p)| {
                let on = self.gx.note_connections;
                // a new note says so too: the chip is how the Connections are reached (spec 5)
                let parts = crate::plural::chip_parts(n, t, p);
                let label = parts.join(" \u{b7} ");
                let count_only = !plan.chip && plan.chip_count;
                let glyph_only = !plan.chip && !plan.chip_count;
                let hue = crate::delu_reader::kinds::style(delu_annot::Kind::Contradiction).hue();
                let tile = || {
                    (t > 0).then(|| {
                        div()
                            .flex_none()
                            .size(px(16.))
                            .rounded(px(4.))
                            .bg(hue.tint)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("kind-contradiction", 12., hue.ink))
                    })
                };
                let text = if plan.chip {
                    Some(
                        div()
                            .debug_selector(|| "tb-conn-full".into())
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(parts[0].clone())
                            .children(tile())
                            .children(parts.get(1).cloned())
                            .children(parts.get(2).cloned()),
                    )
                } else if count_only {
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .debug_selector(|| "tb-conn-count".into())
                                    .child(n.to_string()),
                            )
                            .children(tile()),
                    )
                } else {
                    None
                };
                div()
                    .id("tb-conn")
                    .debug_selector(|| "tb-conn".into())
                    .no_drag()
                    .relative()
                    .h(px(if touch { bh } else { 26. }))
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
                    .when(glyph_only || count_only, |d| d.tip(&label, None))
                    .child(glyph("dl-graph", ink3))
                    .children(text)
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
                    .on_click(cx.listener(|w, _, _, cx| w.gx_toggle_panel(cx)))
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
            .when(reader, |d| {
                d.child(
                    div()
                        .id("reader-status")
                        .debug_selector(|| "reader-status".into())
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
                                    "1 note".to_string()
                                } else {
                                    format!("{n} notes")
                                })
                        }))
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                // folded to the counter, the name is left out: "5 notes", not "5  Delu"
                                .children((long_status && show_status).then(|| {
                                    div()
                                        .font_weight(FontWeight(600.))
                                        .text_color(ink2)
                                        .child("Delu")
                                }))
                                .children(show_status.then(|| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .when(held, |d| d.debug_selector(|| "reader-held".into()))
                                        .children(
                                            held.then(|| crate::design::icon("lock", 12., ink3)),
                                        )
                                        .child(if long_status {
                                            format!("\u{b7} {status}")
                                        } else {
                                            status.clone()
                                        })
                                })),
                        )
                        .when(!wide, |d| {
                            d.cursor_pointer()
                                .on_click(cx.listener(|w, _, _, cx| w.reader_toggle_margin(cx)))
                        }),
                )
                // the design's order: status, connections, cadence, Check me, more
                .children(chip_el)
                .children(show_cadence.then(|| {
                    ghost("reader-mode")
                        .debug_selector(|| "reader-mode".into())
                        .no_drag()
                        .relative()
                        .child(mode)
                        .child(glyph("dl-chev-d", ink3))
                        .child(
                            canvas(move |b, _, _| record_mode.set(Some(b)), |_, _, _, _| {})
                                .absolute()
                                .inset_0(),
                        )
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.shell.cadence_open = !w.shell.cadence_open;
                            cx.notify();
                        }))
                }))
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
                        .on_click(cx.listener(|w, _, _, cx| w.reader_check_me(cx)))
                        .child("Check me")
                        .children(
                            (!touch || env.layout.docked() || env.input.hardware_keyboard()).then(
                                || {
                                    kbd(c(Token::HlInk)).child(
                                        crate::shortcuts::keys("\u{2318}\u{21b5}").to_string(),
                                    )
                                },
                            ),
                        ),
                )
            })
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
                            cx.listener(move |w, _, _, cx| {
                                cx.stop_propagation();
                                w.doc_menu = !w.doc_menu;
                                w.doc_sub = None;
                                cx.notify();
                            }),
                        )
                        .on_click(crate::design::focus::keyboard_click(cx.listener(
                            move |w, _, _, cx| {
                                w.doc_menu = !w.doc_menu;
                                w.doc_sub = None;
                                cx.notify();
                            },
                        ))),
                )
            })
    }

    /// The status bar of the mockup: path and saved state on the left; reader, words and format on the right.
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
        let reader =
            self.current.is_some() && self.reader.path.is_some() && self.reader.bridge.is_some();
        let when = match self.reader.bridge.as_ref().map(|b| b.mode()) {
            Some(delu_ai::Mode::Manual) => "Delu reads when you ask",
            Some(delu_ai::Mode::Every5Min) => "Delu reads again every 5 minutes",
            _ => "Delu reads again when you finish a paragraph",
        };
        let state = if self.reader.consent_held {
            "no draft sent until you choose".to_string()
        } else if self.reader.busy() {
            "Delu is reading\u{2026}".to_string()
        } else {
            when.to_string()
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
            .when(reader, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(6.)).rounded_full().bg(c(Token::Ink4)))
                        .child(state),
                )
            })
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
pub(crate) fn chips(front: &str) -> Vec<String> {
    let clean = |s: &str| s.trim().trim_matches(['"', '\'']).trim().to_string();
    let tag = |out: &mut Vec<String>, s: &str| {
        let t = clean(s);
        let t = t.trim_start_matches('#');
        if !t.is_empty() {
            out.push(format!("#{t}"));
        }
    };
    let (mut out, mut in_tags) = (vec![], false);
    for line in front.lines() {
        let t = line.trim();
        if t.is_empty() || t == "---" {
            continue;
        }
        if let Some(v) = t.strip_prefix("status:") {
            in_tags = false;
            let v = clean(v);
            if !v.is_empty() {
                out.push(v);
            }
        } else if let Some(v) = t.strip_prefix("tags:") {
            let v = v.trim();
            in_tags = v.is_empty();
            for p in v.trim_start_matches('[').trim_end_matches(']').split(',') {
                tag(&mut out, p);
            }
        } else if in_tags {
            match t.strip_prefix('-') {
                Some(v) => tag(&mut out, v),
                None => in_tags = false,
            }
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
    }
}

impl crate::editor::view::Editor {
    /// Under the title: mono chips for status and tags, then "edited 2 min ago" (design/mockup.html).
    pub(crate) fn props_row(&self) -> Option<AnyElement> {
        let p = &self.delu_props;
        let phone = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let edited = p.edited.map(|s| {
            format!(
                "{}{}",
                if phone { "" } else { "edited " },
                crate::ui::when(s)
            )
        });
        if p.chips.is_empty() && edited.is_none() {
            return None;
        }
        Some(
            div()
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
                .into_any_element(),
        )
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

    /// The plan against the widths measured in design/navigation (a headless render of
    /// mockup-navigation.html, 4 Dec 2026): each frame's content at its pane width.
    #[test]
    fn top_bar_plan_matches_the_frames() {
        use super::*;
        // the frames have no mic button: More, Check me, the cadence, the counter, three gaps
        let desk_right = 14. + 28. + 112. + 171. + COUNTER_W + 30.;
        let room = |pane: f32, left: f32, right: f32| pane - left - right - BAR_GAP - TITLE_MIN;
        // desktop-expanded (pane 898, left 86): the status words and the folder, no chip
        let status = words_w("4 notes · 1 open point".chars().count(), false);
        assert!((status - 147.).abs() < 12., "{status}");
        let p = bar_plan(
            room(898., 86., desk_right),
            0.,
            folder_w("Essays"),
            status - COUNTER_W,
            0.,
            0.,
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                chip: false,
                chip_count: false,
                chip_glyph: false,
                words: true,
                cadence: false,
                mic: false,
                mic_label: false
            }
        );
        // desktop-note (pane 1190, left 86, "Reading notes", the chip): everything
        let w = words_w("Delu · read to ¶3 · 1 note".chars().count(), false) - COUNTER_W;
        let p = bar_plan(
            room(1190., 86., desk_right),
            0.,
            folder_w("Reading notes"),
            w,
            chip_w("6 connections".len()),
            chip_count_w(2),
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                chip: true,
                chip_count: false,
                chip_glyph: false,
                words: true,
                cadence: false,
                mic: false,
                mic_label: false
            }
        );
        // the folder is asked first (QA 45 item 1: it shows whenever it fits), then the chip, then
        // the words fold to the counter
        let p = bar_plan(
            room(910., 86., desk_right),
            0.,
            folder_w("Reading notes"),
            w,
            chip_w(13),
            chip_count_w(2),
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                // the pill's words do not fit; its count does, and the title keeps its whole width
                chip: false,
                chip_count: true,
                chip_glyph: false,
                words: false,
                cadence: false,
                mic: false,
                mic_label: false
            }
        );
        // a long status ("Delu · read to ¶10 · 5 notes · 1 open point") and the longest chip
        let long = words_w(
            "Delu · read to ¶10 · 5 notes · 1 open point"
                .chars()
                .count(),
            false,
        ) - COUNTER_W;
        let chip = chip_w("24 connections · 1 tension · 1 proposed".len());
        assert!(
            bar_plan(
                long + chip + 1.,
                0.,
                0.,
                long,
                chip,
                chip_count_w(2),
                Extras::default()
            )
            .chip
        );
        assert!(
            bar_plan(
                chip + 1.,
                0.,
                0.,
                long,
                chip,
                chip_count_w(2),
                Extras::default()
            )
            .chip
        );
        assert!(
            bar_plan(
                long + chip + 1.,
                0.,
                0.,
                long,
                chip,
                chip_count_w(2),
                Extras::default()
            )
            .words
        );
        let p = bar_plan(
            room(780., 86., desk_right),
            0.,
            folder_w("Essays"),
            status - COUNTER_W,
            0.,
            0.,
            Extras::default(),
        );
        assert_eq!(
            p,
            BarPlan {
                folder: true,
                chip: false,
                chip_count: false,
                chip_glyph: false,
                words: false,
                cadence: false,
                mic: false,
                mic_label: false
            }
        );
        // tablet-portrait-note (pane 820, left 160, right 425 with the counter): folded to the counter
        let touch_right = 10. + 44. + 99. + 203. + 44. + COUNTER_W + 24.;
        let p = bar_plan(
            room(820., 160., touch_right),
            0.,
            0.,
            words_w("4 notes".len(), true) - COUNTER_W,
            0.,
            0.,
            Extras::default(),
        );
        assert!(!p.words);
        // the measured widths of the folder and the chip
        assert!((folder_w("Essays") - 76.).abs() < 6.);
        assert!((folder_w("Reading notes") - 119.).abs() < 6.);
        assert!((chip_w("6 connections".len()) - 135.).abs() < 6.);
    }

    /// QA 45 item 1: the folder is kept while it fits, the title giving up room first.
    #[test]
    fn the_folder_is_kept_before_the_title_is_cut() {
        use super::*;
        // no room beyond the title, but the title could be cut by 100: the folder stays
        assert!(bar_plan(0., 100., 90., 40., 60., chip_count_w(2), Extras::default()).folder);
        assert!(!bar_plan(0., 80., 90., 40., 60., chip_count_w(2), Extras::default()).folder);
        // and it does not wait for the status words
        assert!(bar_plan(95., 0., 90., 40., 60., chip_count_w(2), Extras::default()).folder);
    }

    /// Owner, 5 Dec 2026: the pill loses its words first (the glyph and count stay), then the
    /// count, then it goes; all before the title is cut below its minimum.
    #[test]
    fn the_chip_loses_its_words_before_it_goes() {
        use super::*;
        let chip = chip_w("6 connections".len());
        assert!(chip > chip_w_icon());
        assert!(
            bar_plan(
                chip + 1.,
                0.,
                0.,
                0.,
                chip,
                chip_count_w(2),
                Extras::default()
            )
            .chip
        );
        // one pixel short of the words: the count, still saying how many
        let p = bar_plan(
            chip - 1.,
            0.,
            0.,
            0.,
            chip,
            chip_count_w(2),
            Extras::default(),
        );
        assert!(p.chip_count && !p.chip && !p.chip_glyph);
        let p = bar_plan(
            chip_count_w(2) - 1.,
            0.,
            0.,
            0.,
            chip,
            chip_count_w(2),
            Extras::default(),
        );
        assert!(p.chip_glyph && !p.chip && !p.chip_count);
        let p = bar_plan(
            chip_w_icon() - 1.,
            0.,
            0.,
            0.,
            chip,
            chip_count_w(2),
            Extras::default(),
        );
        assert!(!p.chip && !p.chip_count && !p.chip_glyph);
        // no connections: no pill, and no room spent on its glyph
        assert!(!bar_plan(100., 0., 0., 0., 0., 0., Extras::default()).chip_glyph);
    }

    /// QA 55 D1: at 1440 with the library open the wide bar keeps Speak (with its word) and the
    /// cadence list, and the Connections pill gives way first (design/voice/desktop-entry.png,
    /// which shows Speak and no pill at that width).
    #[test]
    fn the_wide_bar_keeps_speak_before_the_pill() {
        use super::*;
        let extras = Extras {
            cadence: 181.,
            mic_icon: 38.,
            mic_label: 60.,
        };
        let chip = chip_w("6 connections".len());
        // room for the pill and the cadence, and no more
        let room = chip + 181. + 10.;
        let wide = bar_plan_for(room, 0., 0., 0., chip, chip_count_w(2), extras, true);
        assert!(wide.cadence && wide.mic && wide.mic_label);
        assert!(!wide.chip);
        // the same room in the medium order spends it on the pill and loses Speak
        let medium = bar_plan(room, 0., 0., 0., chip, chip_count_w(2), extras);
        assert!(medium.chip && !medium.mic && !medium.mic_label);
    }

    /// QA 24 item 7: at medium widths the title is whole and Speak, the mode list and the chip go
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
            cadence: 181.,
            mic_icon: 38.,
            mic_label: 60.,
        };
        let chip = chip_w(13);
        // plenty of room: everything
        let p = bar_plan(900., 0., 80., 90., chip, chip_count_w(2), extras);
        assert!(p.chip && p.cadence && p.mic && p.mic_label && p.words && p.folder);
        // short of room: the folder, the words, the mic's word and then the mic go first, the chip last
        let p = bar_plan(
            chip + 181. + 38. + 10.,
            0.,
            0.,
            90.,
            chip,
            chip_count_w(2),
            extras,
        );
        assert!(p.chip && p.cadence && p.mic && !p.mic_label && !p.words);
        let p = bar_plan(
            chip + 181. + 10.,
            0.,
            0.,
            90.,
            chip,
            chip_count_w(2),
            extras,
        );
        assert!(p.chip && p.cadence && !p.mic);
        let p = bar_plan(chip + 10., 0., 0., 90., chip, chip_count_w(2), extras);
        assert!(p.chip && !p.cadence);
        // no room left after the whole title: only Check me, the counter and More remain
        let p = bar_plan(0., 0., 80., 90., chip, chip_count_w(2), extras);
        assert!(!p.chip && !p.cadence && !p.mic && !p.words && !p.folder);
    }
}
