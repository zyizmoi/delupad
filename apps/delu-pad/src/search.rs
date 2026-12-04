//! 搜索 dialog: a 540-wide white dialog with the input row, 最近浏览 / hit
//! rows and a gray footer. Locally there is one owner and no sessions or
//! spaces, so each row's extra line is just 所有者 + the opened / modified
//! times. The design's `Dialog` shell, calm row fills, monochrome page glyphs.

use crate::app::Workspace;
use crate::design::{Button, ButtonSize};
use crate::settings::display_title;
use crate::store::Entry;
use crate::theme::{self, Theme};
use crate::ui::{ROW_RADIUS, TipExt, TipSide, format_visit, icon, ui_runs, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// How many documents 最近浏览 lists.
const RECENT: usize = 20;
/// Body text kept for a hit's two-line summary.
const SUMMARY_CHARS: usize = 160;
/// The summary joins its blocks with three no-break spaces.
const SUMMARY_SEP: &str = "\u{a0}\u{a0}\u{a0}";
/// Text column of a row: 540 − list padding 6 / 6 (the right one holds the
/// scrollbar) − row padding 12 / 8 − icon 24 + 10.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
const INFO_W: f32 = 474.;
/// A hit row without a summary: padding 8 / 8, title 20, extra line 2 + 20.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
const ROW_H: f32 = 58.;

/// Case-insensitive match position in `hay`, in `hay`'s own byte offsets.
pub(crate) fn find_ci(hay: &str, needle_lower: &str) -> Option<Range<usize>> {
    if needle_lower.is_empty() {
        return None;
    }
    find_folded(hay, &hay.to_lowercase(), needle_lower)
}

/// [`find_ci`] with `hay.to_lowercase()` already at hand.
fn find_folded(hay: &str, lower: &str, needle_lower: &str) -> Option<Range<usize>> {
    if lower.len() == hay.len() {
        let i = lower.find(needle_lower)?;
        (hay.is_char_boundary(i) && hay.is_char_boundary(i + needle_lower.len()))
            .then(|| i..i + needle_lower.len())
    } else {
        let i = hay.find(needle_lower)?;
        Some(i..i + needle_lower.len())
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

/// The summary as two lines at most, ending in "…" when cut. GPUI's own
/// `line_clamp` truncates at twice the width, ignoring wrap leftovers.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
pub(crate) fn summary_text(
    text: String,
    mut hits: Vec<Range<usize>>,
    width: f32,
    window: &Window,
) -> StyledText {
    let style = summary_style(window);
    let lines = |s: &str| summary_lines(s, &style, &[], width, window);
    let text = if lines(&text) <= 2 {
        text
    } else {
        let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0, ends.len());
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if lines(&format!("{}…", &text[..ends[mid]])) <= 2 {
                lo = mid
            } else {
                hi = mid
            }
        }
        let cut = ends[lo];
        hits.retain(|r| r.end <= cut);
        format!("{}…", &text[..cut])
    };
    let runs = ui_runs(&text, &style, &hits, crate::design::color::foreground());
    StyledText::new(text).with_runs(runs)
}

#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
fn summary_style(window: &Window) -> TextStyle {
    let mut style = window.text_style();
    style.font_family = theme::ui_family().into();
    style.font_size = px(12.).into();
    style.color = Theme::text_caption();
    style
}

/// How many lines `s`, with `hits` in the link colour, wraps to in a summary `width` wide.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
fn summary_lines(
    s: &str,
    style: &TextStyle,
    hits: &[Range<usize>],
    width: f32,
    window: &Window,
) -> usize {
    window
        .text_system()
        .shape_text(
            s.to_string().into(),
            px(12.),
            &ui_runs(s, style, hits, crate::design::color::foreground()),
            Some(px(width)),
            None,
        )
        .map(|ls| {
            ls.iter()
                .map(|l| l.wrap_boundaries().len() + 1)
                .sum::<usize>()
        })
        .unwrap_or(1)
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

impl Folded {
    fn new(e: &Entry) -> Self {
        let title_l = e.title.to_lowercase();
        let body_l = e.body.to_lowercase();
        Folded {
            id: e.id.clone(),
            title: e.title.clone(),
            body: e.body.clone(),
            title_l: (title_l != e.title).then_some(title_l),
            body_l: (*body_l != *e.body).then(|| body_l.into()),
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
    /// Advances of printable ASCII in the summary font (界面字体), for [`min_width`].
    #[allow(dead_code)]
    // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
    ascii: Option<(&'static str, [f32; 128])>,
}

struct Hits {
    generation: u64,
    q: String,
    options: SearchOptions,
    /// Indices into the entries: title hits, then body hits, each in list order.
    rows: Vec<usize>,
    /// The entries left out as twins of others (`SharedStore::twins`).
    twins: Vec<bool>,
    /// Each row's height in the 界面字体 it was measured in on first render.
    #[allow(dead_code)]
    // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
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
                heights: None,
            });
        }
        self.hits.as_mut().unwrap()
    }
}

/// A lower bound for the summary width of `s`: ASCII at 90% of its advance
/// (cached in `ascii`), CJK ideographs, kana and Hangul at 80% of the em,
/// the rest 0.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
fn min_width(
    ascii: &mut Option<(&'static str, [f32; 128])>,
    s: &str,
    style: &TextStyle,
    window: &Window,
) -> f32 {
    let family = theme::ui_family();
    if ascii.as_ref().is_none_or(|(f, _)| *f != family) {
        let ts = window.text_system();
        let font = ts.resolve_font(&style.font());
        *ascii = Some((
            family,
            std::array::from_fn(|c| match c as u8 {
                b' '..=b'~' => ts
                    .advance(font, px(12.), c as u8 as char)
                    .map(|s| f32::from(s.width))
                    .unwrap_or(0.),
                _ => 0.,
            }),
        ));
    }
    let adv = &ascii.as_ref().unwrap().1;
    s.chars()
        .map(|c| match c as u32 {
            c @ 0..128 => adv[c as usize] * 0.9,
            0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7a3 => 12. * 0.8,
            _ => 0.,
        })
        .sum()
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

/// A result's icon: the page's emoji, or the page glyph.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
pub(crate) fn entry_icon(e: &Entry) -> Div {
    match &e.icon {
        _ if e.meta.named_by_file() => doc_icon_named(file_glyph(&e.meta)),
        Some(em) => div()
            .flex_none()
            .size(px(24.))
            .mr(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(20.))
            .child(em.clone()),
        None => doc_icon(),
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

/// A text-glyph toggle of the input row, as 文档内查找's `.*`: a small ghost
/// button, selected while on.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
fn option_toggle(
    id: &'static str,
    glyph: &'static str,
    underline: bool,
    on: bool,
    tip: &'static str,
) -> Button {
    Button::ghost(id)
        .sized(ButtonSize::Xs)
        .selected(on)
        .w(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .when(underline, |d| d.underline())
        .label(glyph)
        .tip_label(tip.into(), TipSide::Below)
}

/// One `·`-separated part of a row's extra line.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
fn extra_segment(glyph: Option<&'static str>, text: String) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .children(glyph.map(|g| icon(g, 12., Theme::icon_muted()).mr(px(4.))))
        .child(ui_text(text))
}

/// A result's extra line: 所有者 and the opened / modified times.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
pub(crate) fn extra_line(e: &Entry) -> Div {
    let mut extra = vec![extra_segment(
        None,
        crate::settings::tr("所有者：我", "Owner: me").into(),
    )];
    if e.meta.opened > 0 {
        extra.push(extra_segment(
            Some("eye"),
            crate::localized_format!("你在 {}打开过", "Opened {}", format_visit(e.meta.opened)),
        ));
    }
    // a row with no modified time (a folder never written) says nothing rather than 1970
    if e.meta.modified > 0 {
        extra.push(extra_segment(
            Some("pen-line"),
            crate::localized_format!(
                "我在 {}修改过",
                "Modified {}",
                format_visit(e.meta.modified)
            ),
        ));
    }
    let last = extra.len() - 1;
    let extra = extra.into_iter().enumerate().flat_map(|(i, seg)| {
        let seg = if i == last {
            seg.flex_shrink_1().min_w_0().overflow_hidden()
        } else {
            seg
        };
        [(i > 0).then(|| div().flex_none().child(" · ")), Some(seg)]
            .into_iter()
            .flatten()
    });
    div()
        .mt(px(2.))
        .h(px(20.))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(12.))
        .line_height(px(20.))
        .text_color(Theme::text_caption())
        .children(extra)
}

/// A result's title (13pt semibold, hits in the link colour), summary and extra line.
#[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
pub(crate) fn result_info(
    e: &Entry,
    q: &str,
    o: SearchOptions,
    summary: Option<(String, Vec<Range<usize>>)>,
    width: f32,
    window: &Window,
) -> Div {
    let title = display_title(&e.title);
    let title_hit = find_opt(
        &title,
        &if o.case {
            String::new()
        } else {
            title.to_lowercase()
        },
        q,
        o,
        0,
    );
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Theme::text())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(ui_text(title).hit(title_hit, crate::design::color::foreground())),
        )
        .children(summary.map(|(text, hits)| {
            div()
                .text_size(px(12.))
                .line_height(px(20.))
                .child(summary_text(text, hits, width, window))
        }))
        .child(extra_line(e))
}

impl Workspace {
    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) {
            return;
        }
        self.search_open = true;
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
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        self.search_open = false;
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

    /// Flip one toggle; the list starts over at its first hit.
    #[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
    fn toggle_search_option(
        &mut self,
        flip: fn(&mut SearchOptions),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        flip(&mut self.search_cache.borrow_mut().options);
        self.search_sel = self.default_search_sel(cx);
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.search.focus_handle(cx), cx);
        cx.notify();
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

    /// Each hit row's height for `q` (not empty): the summary's line count
    /// decides it, so only rows near the view need building.
    #[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
    fn search_heights(&self, q: &str, window: &Window) -> Vec<f32> {
        let twins = self
            .store
            .twins(&self.entries, &self.store.active_top().unwrap_or_default());
        let mut cache = self.search_cache.borrow_mut();
        let cache = &mut *cache;
        if let Some((font, h)) = &cache.rows(&self.entries, q, twins).heights
            && *font == theme::ui_family()
        {
            return h.clone();
        }
        let SearchCache {
            docs,
            hits,
            ascii,
            options,
            ..
        } = cache;
        let o = *options;
        let hits = hits.as_mut().unwrap();
        let style = summary_style(window);
        let mut heights = Vec::with_capacity(hits.rows.len());
        for &i in &hits.rows {
            let d = &docs[i];
            heights.push(match snippet_text(&d.body, d.body_l(), q, o) {
                None => ROW_H,
                // Clearly wider than a line: two lines, cut by `summary_text` if longer.
                Some(text) if min_width(ascii, &text, &style, window) > INFO_W + 12. => ROW_H + 40.,
                // Else shaped as `summary_text` and the row will.
                Some(text) if summary_lines(&text, &style, &[], INFO_W, window) > 2 => ROW_H + 40.,
                Some(text) => {
                    let hits = find_all(&text, q, o);
                    ROW_H + 20. * summary_lines(&text, &style, &hits, INFO_W, window) as f32
                }
            });
        }
        hits.heights = Some((theme::ui_family(), heights.clone()));
        heights
    }

    /// Result `ix`, the entry at `i`.
    #[allow(dead_code)] // Delu Pad UI that Delu Pad no longer reaches; kept to keep upstream merges small
    fn search_row(
        &self,
        i: usize,
        ix: usize,
        q: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let e = &self.entries[i];
        let o = self.search_options();
        let summary = match self.search_cache.borrow().docs.get(i) {
            Some(d) if d.holds(e) && !o.title_only => snippet_folded(&d.body, d.body_l(), q, o),
            _ => snippet(&e.body, q, o),
        };
        // Result indices match keyboard selection.
        let row = ix;
        div()
            .id(("search-hit", ix))
            .flex_none()
            .pt(px(8.))
            .pr(px(8.))
            .pb(px(8.))
            .pl(px(12.))
            .flex()
            .items_center()
            .rounded(px(ROW_RADIUS))
            .cursor_default()
            .when(self.search_sel == Some(row), |d| d.bg(Theme::fill_hover()))
            .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                if *hovered && w.search_sel != Some(row) {
                    w.search_sel = Some(row);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |w, _, window, cx| w.pick_search(row, window, cx)))
            .child(entry_icon(e))
            .child(result_info(e, q, o, summary, INFO_W, window))
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchCache, SearchOptions, body_hit, find_all, snippet};
    use crate::store::Entry;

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
