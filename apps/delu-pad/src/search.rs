//! 搜索 dialog: a 540-wide white dialog with the input row, 最近浏览 / hit
//! rows and a gray footer. Locally there is one owner and no sessions or
//! spaces, so each row's extra line is just 所有者 + the opened / modified
//! times. The design's `Dialog` shell, calm row fills, monochrome page glyphs.

use crate::app::Workspace;
use crate::store::Entry;
use crate::theme::Theme;
use crate::ui::icon;
use gpui::*;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// How many documents 最近浏览 lists.
const RECENT: usize = 20;
/// Body text kept for a hit's two-line summary.
const SUMMARY_CHARS: usize = 160;
/// The summary joins its blocks with three no-break spaces.
const SUMMARY_SEP: &str = "\u{a0}\u{a0}\u{a0}";

/// Case-insensitive match position in `hay`, in `hay`'s own byte offsets.
pub(crate) fn find_ci(hay: &str, needle_lower: &str) -> Option<Range<usize>> {
    if needle_lower.is_empty() {
        return None;
    }
    find_folded(hay, &hay.to_lowercase(), needle_lower)
}

/// Every case-insensitive match of `needle_lower` in `hay`, in `hay`'s byte
/// offsets: the one folding helper (A13-03/A13-12), so list hits, snippets
/// and palette highlights agree even when lowercasing changes byte lengths.
pub(crate) fn find_all_ci(hay: &str, needle_lower: &str) -> Vec<Range<usize>> {
    if needle_lower.is_empty() {
        return vec![];
    }
    let lower = hay.to_lowercase();
    if lower.len() == hay.len() {
        return lower
            .match_indices(needle_lower)
            .map(|(i, m)| i..i + m.len())
            .filter(|r| hay.is_char_boundary(r.start) && hay.is_char_boundary(r.end))
            .collect();
    }
    let (starts, ends) = offset_map(hay, &lower);
    lower
        .match_indices(needle_lower)
        .map(|(i, m)| starts[i]..ends[i + m.len() - 1])
        .collect()
}

/// For each byte of `lower` (= `hay.to_lowercase()`), the byte range of the
/// `hay` char it came from: starts at the char's start, ends at its end. A
/// match that begins or ends inside one char's expansion (İ → i̇) maps to
/// that whole char, which keeps every mapped offset on a char boundary.
fn offset_map(hay: &str, lower: &str) -> (Vec<usize>, Vec<usize>) {
    let (mut starts, mut ends) = (vec![0usize; lower.len() + 1], vec![0usize; lower.len() + 1]);
    let mut lp = 0usize;
    for (hp, ch) in hay.char_indices() {
        let le: usize = ch.to_lowercase().map(|c| c.len_utf8()).sum();
        for k in lp..(lp + le).min(lower.len()) {
            starts[k] = hp;
            ends[k] = hp + ch.len_utf8();
        }
        lp += le;
    }
    starts[lower.len()] = hay.len();
    ends[lower.len()] = hay.len();
    (starts, ends)
}

/// [`find_ci`] with `hay.to_lowercase()` already at hand.
fn find_folded(hay: &str, lower: &str, needle_lower: &str) -> Option<Range<usize>> {
    if needle_lower.is_empty() {
        return None;
    }
    if lower.len() == hay.len() {
        let i = lower.find(needle_lower)?;
        (hay.is_char_boundary(i) && hay.is_char_boundary(i + needle_lower.len()))
            .then(|| i..i + needle_lower.len())
    } else {
        let i = lower.find(needle_lower)?;
        let (starts, ends) = offset_map(hay, lower);
        Some(starts[i]..ends[i + needle_lower.len() - 1])
    }
}

/// The 搜索 toggles at the right of the input row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SearchOptions {
    /// 区分大小写: the query is matched as typed, not lowercased.
    pub case: bool,
    /// 全词匹配: a match may not run on into the letters or digits around it.
    pub word: bool,
    /// 只搜标题: bodies are not searched.
    pub title_only: bool,
}

/// A letter, digit or `_` that 全词匹配 won't cut through. CJK ideographs,
/// kana and Hangul are written without spaces, so each stands alone.
fn wordy(c: char) -> bool {
    (c.is_alphanumeric() || c == '_')
        && !matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0x20000..=0x2fa1f)
}

/// `m` (a match of `q`) is a whole word of `hay`: a word character at
/// either end of `q` doesn't continue into one outside.
fn whole(hay: &str, m: &Range<usize>, q: &str) -> bool {
    let joins = |inner: Option<char>, outer: Option<char>| {
        inner.is_some_and(wordy) && outer.is_some_and(wordy)
    };
    !joins(q.chars().next(), hay[..m.start].chars().next_back())
        && !joins(q.chars().next_back(), hay[m.end..].chars().next())
}

/// The first match of `q` in `hay` at or after `from`, under `o`, in `hay`'s
/// byte offsets. `lower` is `hay.to_lowercase()` (unused with `o.case`); `q`
/// is lowercase unless `o.case`.
fn find_opt(
    hay: &str,
    lower: &str,
    q: &str,
    o: SearchOptions,
    mut from: usize,
) -> Option<Range<usize>> {
    if q.is_empty() {
        return None;
    }
    loop {
        let r = if o.case {
            hay[from..].find(q).map(|i| i..i + q.len())
        } else if lower.len() == hay.len() && lower.is_char_boundary(from) {
            find_folded(&hay[from..], &lower[from..], q)
        } else {
            find_ci(&hay[from..], q)
        }?;
        let m = from + r.start..from + r.end;
        if !o.word || whole(hay, &m, q) {
            return Some(m);
        }
        from = m.start + hay[m.start..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Every match of `q` in `hay`.
fn find_all(hay: &str, q: &str, o: SearchOptions) -> Vec<Range<usize>> {
    let lower = if o.case {
        String::new()
    } else {
        hay.to_lowercase()
    };
    let mut out = vec![];
    let mut at = 0;
    while let Some(m) = find_opt(hay, &lower, q, o, at) {
        at = m.end;
        out.push(m);
    }
    out
}

/// Body text from the block holding the first match, with about 16
/// characters of context before it and the following blocks after it.
pub(crate) fn snippet(
    body: &str,
    q: &str,
    o: SearchOptions,
) -> Option<(String, Vec<Range<usize>>)> {
    if q.is_empty() || o.title_only {
        return None;
    }
    snippet_folded(
        body,
        &if o.case {
            String::new()
        } else {
            body.to_lowercase()
        },
        q,
        o,
    )
}

/// [`snippet`] with `body.to_lowercase()` already at hand.
fn snippet_folded(
    body: &str,
    lower: &str,
    q: &str,
    o: SearchOptions,
) -> Option<(String, Vec<Range<usize>>)> {
    let text = snippet_text(body, lower, q, o)?;
    let hits = find_all(&text, q, o);
    Some((text, hits))
}

/// [`snippet_folded`]'s text without the hits; none under 只搜标题.
fn snippet_text(body: &str, lower: &str, q: &str, o: SearchOptions) -> Option<String> {
    if q.is_empty() || o.title_only {
        return None;
    }
    let m = find_opt(body, lower, q, o, 0)?;
    let line_start = body[..m.start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before: Vec<(usize, char)> = body[line_start..m.start].char_indices().collect();
    let cut = if before.len() > 16 {
        line_start + before[before.len() - 16].0
    } else {
        line_start
    };
    let mut text = String::from(if cut > line_start { "…" } else { "" });
    let mut chars = 0;
    for line in body[cut..]
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
    {
        if !text.is_empty() && text != "…" {
            text.push_str(SUMMARY_SEP);
        }
        for ch in line.chars() {
            text.push(ch);
            chars += 1;
            if chars >= SUMMARY_CHARS {
                break;
            }
        }
        if chars >= SUMMARY_CHARS {
            break;
        }
    }
    Some(text)
}

/// A library document's title and body, lowercased once (`None` when that
/// changes nothing): lowercasing all of them on every keystroke, several
/// times a frame, made typing in 搜索 lag on big libraries (#332).
struct Folded {
    id: String,
    title: String,
    body: Arc<str>,
    title_l: Option<String>,
    body_l: Option<Box<str>>,
}

/// Whether lowercasing `s` would change it (per char, no allocation): the
/// already-lowercase majority of bodies needs no second copy in the cache.
fn folding_changes(s: &str) -> bool {
    s.chars().any(|c| !c.to_lowercase().eq(std::iter::once(c)))
}

impl Folded {
    fn new(e: &Entry) -> Self {
        Folded {
            id: e.id.clone(),
            title: e.title.clone(),
            body: e.body.clone(),
            title_l: folding_changes(&e.title).then(|| e.title.to_lowercase()),
            body_l: folding_changes(&e.body).then(|| e.body.to_lowercase().into()),
        }
    }
    fn title_l(&self) -> &str {
        self.title_l.as_deref().unwrap_or(&self.title)
    }
    fn body_l(&self) -> &str {
        self.body_l.as_deref().unwrap_or(&self.body)
    }
    /// Still describes `e`'s text.
    fn holds(&self, e: &Entry) -> bool {
        self.id == e.id
            && self.title == e.title
            && (Arc::ptr_eq(&self.body, &e.body) || self.body == e.body)
    }
}

/// The search index: [`Folded`] copies aligned with `Workspace::entries`,
/// checked against them on each use (they are replaced in many places), and
/// the last query's hits with their row heights.
#[derive(Default)]
pub(crate) struct SearchCache {
    docs: Vec<Folded>,
    /// Bumped whenever `docs` changes; older hits are stale.
    generation: u64,
    hits: Option<Hits>,
    /// The toggles in effect.
    pub(crate) options: SearchOptions,
}

struct Hits {
    generation: u64,
    q: String,
    options: SearchOptions,
    /// Indices into the entries: title hits, then body hits, each in list order.
    rows: Vec<usize>,
    /// The entries left out as twins of others (`SharedStore::twins`).
    twins: Vec<bool>,
    #[cfg(test)]
    heights: Option<(&'static str, Vec<f32>)>,
}

impl SearchCache {
    fn sync(&mut self, entries: &[Entry]) {
        if self.docs.len() == entries.len()
            && self.docs.iter().zip(entries).all(|(d, e)| d.holds(e))
        {
            // Same text in a new allocation: keep the new one so the next check is a pointer compare.
            for (d, e) in self.docs.iter_mut().zip(entries) {
                d.body = e.body.clone();
            }
            return;
        }
        let mut old: HashMap<String, Folded> = std::mem::take(&mut self.docs)
            .into_iter()
            .map(|d| (d.id.clone(), d))
            .collect();
        self.docs = entries
            .iter()
            .map(|e| match old.remove(&e.id) {
                Some(d) if d.holds(e) => Folded {
                    body: e.body.clone(),
                    ..d
                },
                _ => Folded::new(e),
            })
            .collect();
        self.generation += 1;
    }

    /// Drops the folded copies: the index is rebuilt lazily on the next
    /// search, so an idle session holds no second copy of every body (A13-02).
    pub(crate) fn clear(&mut self) {
        self.docs.clear();
        self.docs.shrink_to_fit();
        self.hits = None;
        self.generation += 1;
    }

    /// The hits for `q` (not empty; lowercase unless 区分大小写) among `entries`, but `twins`.
    fn rows(&mut self, entries: &[Entry], q: &str, twins: Vec<bool>) -> &mut Hits {
        self.sync(entries);
        let o = self.options;
        if !matches!(&self.hits, Some(h) if h.generation == self.generation && h.q == q && h.options == o && h.twins == twins)
        {
            // No toggle on: a plain `contains` on the lowercased text.
            let plain = o == SearchOptions::default();
            let hit = |text: &str, lower: &str| {
                if plain {
                    lower.contains(q)
                } else {
                    find_opt(text, lower, q, o, 0).is_some()
                }
            };
            let (mut rows, mut body) = (vec![], vec![]);
            for (i, d) in self.docs.iter().enumerate() {
                // A folder with a 正文 is found as that document (#357), not twice.
                if entries[i].note.is_some() || twins[i] {
                    continue;
                }
                if hit(&d.title, d.title_l()) {
                    rows.push(i)
                } else if !o.title_only && hit(&d.body, d.body_l()) {
                    body.push(i)
                }
            }
            rows.extend(body);
            self.hits = Some(Hits {
                generation: self.generation,
                q: q.into(),
                options: o,
                rows,
                twins,
                #[cfg(test)]
                heights: None,
            });
        }
        self.hits.as_mut().unwrap()
    }
}

/// `e` is a result for `q` through its body, not its title (see `SearchCache::rows`).
fn body_hit(e: &Entry, q: &str, o: SearchOptions) -> bool {
    !q.is_empty()
        && !o.title_only
        && find_opt(
            &e.title,
            &if o.case {
                String::new()
            } else {
                e.title.to_lowercase()
            },
            q,
            o,
            0,
        )
        .is_none()
}

/// The glyph of a file titled by its name: Markdown; else a page.
pub(crate) fn file_glyph(m: &crate::store::Meta) -> &'static str {
    match m.kind {
        _ if m.markdown => "doc-md",
        _ => "doc",
    }
}

/// A page without an emoji: the monochrome page glyph (the sidebar's), in
/// a 24 slot.
pub(crate) fn doc_icon() -> Div {
    doc_icon_named("doc")
}

/// A page glyph by name (`doc`, `doc-md` for a Markdown file), in a 24 slot.
pub(crate) fn doc_icon_named(name: &str) -> Div {
    div()
        .flex_none()
        .size(px(24.))
        .mr(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(name, 18., Theme::icon()))
}

impl Workspace {
    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) {
            return;
        }
        // one transient layer at a time (UI audit F14): the palette replaces an open
        // margin sheet instead of stacking over it
        if self.reader.selected.is_some() {
            self.reader_shut_card_under(window, cx);
        }
        self.search_open = true;
        // a folder row says how many notes it holds, and the sheet may never have built the counts
        self.sync_sidebar_stats();
        self.search_sel = Some(0);
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        let search = self.search.clone();
        search.update(cx, |s, cx| {
            // The palette's query reads at 18 / 24, above the 14pt rows.
            s.size = 18.;
            s.line_height = 24.;
            s.set_text("", cx)
        });
        window.focus(&search.focus_handle(cx), cx);
        // Opening the palette is an editing gesture: a keyboard the phone drawer took down as it
        // opened (or the system Back hid) leaves the field focused without an IME, and repainting
        // alone must not reopen it (B4; `gpui::EntityInputHandler`). Android and iOS need the ask
        // inside the gesture; the desktop backends make it a no-op.
        window.request_virtual_keyboard();
        #[cfg(test)]
        {
            self.mobile.keyboard_requests = self.mobile.keyboard_requests.wrapping_add(1);
        }
        // the field is not in the tree until the palette's first frame, and until then a typed key
        // would reach the note; the root listener forwards printable keys meanwhile (B3-17)
        self.search_focus_pending.set(true);
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        self.search_open = false;
        self.search_focus_pending.set(false);
        self.search_cache.borrow_mut().clear();
        // Focus goes back to the note's editor only while the note is the page. Elsewhere (Trash, Graph,
        // Settings, a folder) the editor is hidden and a key or action dispatched from it would reach no
        // handler, so the workspace root takes the focus.
        match &self.editor {
            Some(ed) if self.view == crate::app::View::Doc => {
                let f = ed.read(cx).focus.clone();
                window.focus(&f, cx);
            }
            _ => window.focus(&self.focus, cx),
        }
        cx.notify();
    }

    /// First result is selected; an empty result list has no selection.
    pub(crate) fn default_search_sel(&self, cx: &App) -> Option<usize> {
        (!self.palette_rows(cx).is_empty()).then_some(0)
    }

    pub(crate) fn pick_search(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.run_palette_row(row, window, cx)
    }

    pub(crate) fn open_found_note(
        &mut self,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (q, o) = (self.search_query(cx), self.search_options());
        let Some((id, body_hit)) = self
            .entries
            .get(i)
            .map(|e| (e.id.clone(), body_hit(e, &q, o)))
        else {
            return;
        };
        // The editor finds its first hit without regard to case.
        let q = q.to_lowercase();
        self.seed_title(&id, &id, window);
        self.close_search(window, cx);
        self.open(&id, window, cx);
        if let Some(ed) = &self.editor {
            // Found in the body: open at that hit, selected (#64). A title hit
            // opens where the document was left, as before.
            if body_hit && self.current.as_deref() == Some(id.as_str()) {
                ed.update(cx, |e, cx| e.reveal_body_hit(&q, window, cx));
            }
            {
                let f = ed.read(cx).focus.clone();
                window.focus(&f, cx);
            }
        }
    }

    pub(crate) fn move_search_sel(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.palette_rows(cx).len();
        if n == 0 {
            self.search_sel = None;
            return;
        }
        let next = match self.search_sel {
            Some(i) => (i as isize + delta).rem_euclid(n as isize) as usize,
            None if delta > 0 => 0,
            None => n - 1,
        };
        self.search_sel = Some(next);
        self.search_scroll
            .scroll_to_item(crate::delu_palette::child_index(
                &self.palette_rows(cx),
                next,
            ));
        self.notify_palette(cx);
    }

    /// Title hits first, then body hits; with no query, 最近浏览.
    #[cfg(not(target_family = "wasm"))] // only the native self-test reads it
    pub fn search_results(&self, cx: &App) -> Vec<&Entry> {
        self.search_rows(&self.search_query(cx))
            .into_iter()
            .map(|i| &self.entries[i])
            .collect()
    }

    /// The query: trimmed, and lowercased unless 区分大小写.
    fn search_query(&self, cx: &App) -> String {
        if self.search_cache.borrow().options.case {
            self.search.read(cx).text.trim().to_string()
        } else {
            self.query(cx)
        }
    }

    fn search_options(&self) -> SearchOptions {
        self.search_cache.borrow().options
    }

    /// [`Self::search_results`] as indices into `entries`.
    pub(crate) fn search_rows(&self, q: &str) -> Vec<usize> {
        // A file in two nested top-level folders is one row: the active one's (workspaces.md 2.6).
        let twins = self
            .store
            .twins(&self.entries, &self.store.active_top().unwrap_or_default());
        if q.is_empty() {
            // An attachment opened in its own window belongs to its page, not to 最近浏览.
            let mut recent: Vec<usize> = (0..self.entries.len())
                .filter(|&i| {
                    self.entries[i].note.is_none()
                        && !self.entries[i].meta.attachment()
                        && !twins[i]
                })
                .collect();
            recent.sort_by_key(|&i| {
                std::cmp::Reverse(
                    self.entries[i]
                        .meta
                        .opened
                        .max(self.entries[i].meta.modified),
                )
            });
            recent.truncate(RECENT);
            return recent;
        }
        self.search_cache
            .borrow_mut()
            .rows(&self.entries, q, twins)
            .rows
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchCache, SearchOptions, body_hit, find_all, snippet};
    use crate::store::Entry;

    /// A13-03: U+0130 lowercases to two chars (byte length grows), so offsets in
    /// the lowercased text are not offsets in the original; the match must map back.
    #[test]
    fn folding_maps_offsets_when_lowercase_changes_length() {
        let hay = "\u{130}stanbul Hello World";
        let m = super::find_ci(hay, "hello").expect("hello matches Hello");
        assert_eq!(&hay[m.clone()], "Hello");
        // Whole-word search agrees (it reads the mapped range in `hay`).
        let all = super::find_all_ci(hay, "hello");
        assert_eq!(all, vec![m]);
        // body_hit: the title (length-changing İ) does not match, the body does.
        let e = entry("a", "\u{130}stanbul", "Hello World");
        assert!(super::body_hit(&e, "hello", SearchOptions::default()));
        assert!(super::snippet("Hello World", "hello", SearchOptions::default()).is_some());
    }

    fn entry(id: &str, title: &str, body: &str) -> Entry {
        Entry {
            id: id.into(),
            meta: Default::default(),
            title: title.into(),
            icon: None,
            body: body.into(),
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(),
        }
    }

    /// The pre-#332 ranking: lowercase each title, then each body.
    fn reference(entries: &[Entry], q: &str) -> Vec<usize> {
        let mut hits: Vec<(u8, usize)> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                if e.title.to_lowercase().contains(q) {
                    Some((0, i))
                } else if e.body.to_lowercase().contains(q) {
                    Some((1, i))
                } else {
                    None
                }
            })
            .collect();
        hits.sort_by_key(|(rank, _)| *rank);
        hits.into_iter().map(|(_, i)| i).collect()
    }

    #[test]
    fn hits_rank_titles_first_in_list_order() {
        let entries = vec![
            entry("a", "Notes", "the Apple pie"),
            entry("b", "APPLE harvest", ""),
            entry("c", "Ärger", "ÄPFEL und apple"),
            entry("d", "plain", "nothing"),
            entry("e", "Apple again", "apple"),
            entry("f", "苹果", "Apple 苹果"),
        ];
        let mut cache = SearchCache::default();
        for q in ["apple", "äp", "ä", "苹果", "e", "zzz"] {
            assert_eq!(
                cache.rows(&entries, q, vec![false; entries.len()]).rows,
                reference(&entries, q),
                "{q}"
            );
        }
        assert_eq!(
            cache
                .rows(&entries, "apple", vec![false; entries.len()])
                .rows,
            [1, 4, 0, 2, 5]
        );
        // A twin through a nested top-level folder is left out, and found again once it is not one.
        let twins = vec![false, false, false, false, true, false];
        assert_eq!(cache.rows(&entries, "apple", twins).rows, [1, 0, 2, 5]);
        assert_eq!(
            cache
                .rows(&entries, "apple", vec![false; entries.len()])
                .rows,
            [1, 4, 0, 2, 5]
        );
    }

    #[test]
    fn hits_follow_library_changes() {
        let mut entries = vec![entry("a", "One", "alpha"), entry("b", "Two", "beta")];
        let mut cache = SearchCache::default();
        assert_eq!(
            cache
                .rows(&entries, "beta", vec![false; entries.len()])
                .rows,
            [1]
        );
        cache
            .rows(&entries, "beta", vec![false; entries.len()])
            .heights = Some(("", vec![58.]));
        let generation = cache.generation;
        // The same text in new allocations (a fresh `Store::list`) keeps the hits.
        let fresh: Vec<Entry> = entries
            .iter()
            .map(|e| entry(&e.id, &e.title, e.body.as_ref()))
            .collect();
        assert!(
            cache
                .rows(&fresh, "beta", vec![false; fresh.len()])
                .heights
                .is_some()
        );
        assert_eq!(cache.generation, generation);
        // An edited body, a renamed title, an added and a removed document each drop them.
        entries[0].body = "alpha beta".into();
        assert_eq!(
            cache
                .rows(&entries, "beta", vec![false; entries.len()])
                .rows,
            [0, 1]
        );
        assert!(
            cache
                .rows(&entries, "beta", vec![false; entries.len()])
                .heights
                .is_none()
        );
        entries[1].title = "Beta".into();
        assert_eq!(
            cache
                .rows(&entries, "beta", vec![false; entries.len()])
                .rows,
            [1, 0]
        );
        entries.insert(0, entry("c", "Gamma", "BETA"));
        assert_eq!(
            cache
                .rows(&entries, "beta", vec![false; entries.len()])
                .rows,
            [2, 0, 1]
        );
        entries.remove(2);
        assert_eq!(
            cache
                .rows(&entries, "beta", vec![false; entries.len()])
                .rows,
            [0, 1]
        );
        assert_eq!(
            cache
                .rows(&entries, "gamma", vec![false; entries.len()])
                .rows,
            [0]
        );
        // Reordered (sorted by modification) entries map to their new places.
        entries.reverse();
        assert_eq!(
            cache
                .rows(&entries, "gamma", vec![false; entries.len()])
                .rows,
            [1]
        );
        assert_eq!(cache.rows(&[], "gamma", vec![]).rows, Vec::<usize>::new());
    }

    #[test]
    fn body_hits_open_at_the_hit() {
        // `rows` puts a document whose title holds the query with the title hits.
        assert!(!body_hit(
            &entry("a", "APPLE harvest", "apple"),
            "apple",
            SearchOptions::default()
        ));
        assert!(body_hit(
            &entry("b", "Notes", "the Apple pie"),
            "apple",
            SearchOptions::default()
        ));
        assert!(!body_hit(
            &entry("c", "Notes", "x"),
            "",
            SearchOptions::default()
        ));
    }

    #[test]
    fn snippet_context() {
        let d = SearchOptions::default();
        let (s, r) = snippet(
            "first line\nsome long prefix text before the Needle here\nnext",
            "needle",
            d,
        )
        .unwrap();
        assert_eq!(&s[r[0].clone()], "Needle");
        assert!(s.starts_with('…'));
        assert!(s.ends_with("\u{a0}\u{a0}\u{a0}next"));
        let (s, r) = snippet("中文内容测试内容", "内容", d).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(&s[r[1].clone()], "内容");
        assert!(snippet("abc", "x", d).is_none());
    }

    const CASE: SearchOptions = SearchOptions {
        case: true,
        word: false,
        title_only: false,
    };
    const WORD: SearchOptions = SearchOptions {
        case: false,
        word: true,
        title_only: false,
    };
    const TITLE: SearchOptions = SearchOptions {
        case: false,
        word: false,
        title_only: true,
    };

    #[test]
    fn match_case_and_whole_word() {
        let all = |hay: &str, q: &str, o| {
            find_all(hay, q, o)
                .into_iter()
                .map(|r| hay[r].to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            all("Apple apple APPLE", "apple", SearchOptions::default()),
            ["Apple", "apple", "APPLE"]
        );
        assert_eq!(all("Apple apple APPLE", "Apple", CASE), ["Apple"]);
        // Whole words: not inside pineapple / apples / apple_pie; punctuation and CJK end a word.
        assert_eq!(
            all(
                "pineapple apples apple_pie (apple) 吃apple了 Apple.",
                "apple",
                WORD
            ),
            ["apple", "apple", "Apple"]
        );
        let both = SearchOptions {
            case: true,
            word: true,
            title_only: false,
        };
        assert_eq!(all("Apple apple Apples", "Apple", both), ["Apple"]);
        // A query ending in punctuation only needs the word side bounded.
        assert_eq!(all("a.b a.bc xa.b", "a.b", WORD), ["a.b"]);
        // CJK has no word breaks: a CJK query still matches inside CJK text.
        assert_eq!(all("中文内容测试内容", "内容", WORD), ["内容", "内容"]);
        // Folding that changes the byte length (İ) keeps offsets on `hay`.
        assert_eq!(all("İstanbul istanbul", "istanbul", WORD).len(), 1);
    }

    #[test]
    fn options_filter_and_rank_hits() {
        let entries = vec![
            entry("a", "Rust notes", "trust the borrow checker"),
            entry("b", "Plans", "learn rust this year"),
            entry("c", "rusty tools", "RUST"),
            entry("d", "Other", "Rust"),
        ];
        let mut cache = SearchCache::default();
        assert_eq!(
            cache
                .rows(&entries, "rust", vec![false; entries.len()])
                .rows,
            [0, 2, 1, 3]
        );
        cache.options = WORD;
        assert_eq!(
            cache
                .rows(&entries, "rust", vec![false; entries.len()])
                .rows,
            [0, 1, 2, 3]
        );
        cache.options = CASE;
        assert_eq!(
            cache
                .rows(&entries, "Rust", vec![false; entries.len()])
                .rows,
            [0, 3]
        );
        assert_eq!(
            cache
                .rows(&entries, "rust", vec![false; entries.len()])
                .rows,
            [2, 0, 1]
        );
        cache.options = TITLE;
        assert_eq!(
            cache
                .rows(&entries, "rust", vec![false; entries.len()])
                .rows,
            [0, 2]
        );
        assert!(snippet("learn rust", "rust", TITLE).is_none());
        cache.options = SearchOptions {
            case: true,
            word: true,
            title_only: true,
        };
        assert_eq!(
            cache
                .rows(&entries, "Rust", vec![false; entries.len()])
                .rows,
            [0]
        );
        // Switching back gives the plain hits again, not a stale cache.
        cache.options = SearchOptions::default();
        assert_eq!(
            cache
                .rows(&entries, "rust", vec![false; entries.len()])
                .rows,
            [0, 2, 1, 3]
        );
    }
}
