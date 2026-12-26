//! The workspace's side of Delu: feeding the editor's events in, starting runs,
//! applying the author's answers, and pushing marks back into the editor.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use web_time::Instant;

use delu_annot::{AnnotationId, Kind, State};
use gpui::{AppContext, Context, Focusable, Window};
use std::ops::Range;

use super::anchor;
use super::bridge::{Action, Bridge};
use super::kinds;
use super::marks::Mark;
use super::own::{self, Existing, Portion};
use super::provider;
use super::runtime::Sensed;
use super::state::{
    Card, CommentsTrouble, Detached, Hl, NOTHING_MS, NOTHING_STAYS, UNDO_SECS, UndoList,
};
use crate::app::Workspace;
use crate::model::BlockKind;

/// The most notes mirrored for retrieval of earlier notes, and the largest one.
/// 300 left out the notes after the 300th path in a 419-file library, and with them the sources of its
/// tensions (QA 42); the web demo has 152 notes, far under either number.
const MIRROR_NOTES: usize = 500;

/// The first `n` of `items` by path: the same notes whatever order they came in (a sample that follows the
/// sidebar's order gives the graph different notes, and so different counts, from one load to the next).
fn first_in_path_order<T>(mut items: Vec<T>, path: impl Fn(&T) -> &str, n: usize) -> Vec<T> {
    items.sort_by(|a, b| path(a).cmp(path(b)));
    items.truncate(n);
    items
}
const MIRROR_BYTES: u64 = 200_000;
/// Cheap re-check while a battery or low-power hold blocks automatic runs:
/// five minutes, reading only the cached power state (the web's
/// `chargingchange` event evaluates sooner; native has no notice).
const HELD_RECHECK: Duration = Duration::from_secs(300);

/// The next local midnight after `now` (the daily cap's day end), ms epoch.
fn day_end_ms(now: u64, tz_offset_ms: i64) -> u64 {
    let local = i128::from(now) + i128::from(tz_offset_ms);
    let next = (local.div_euclid(86_400_000) + 1) * 86_400_000;
    u64::try_from(next - i128::from(tz_offset_ms)).unwrap_or(u64::MAX)
}

/// Dev-only (`debug-api`, web): one `delu-reader …` console line, so a QA run can attribute
/// a model call to the blocks a run covers and see whether a scheduled wake fired (beta.2
/// QA F1/F5). Block ids only, never note text. The macro expands to nothing outside
/// wasm+`debug-api`, so the literals and the formatting compile out of release and beta
/// binaries entirely (`guard no-dev-keys` scans the release wasm for them).
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = console, js_name = log)]
    fn reader_console_log(s: &str);
}

#[cfg(all(target_family = "wasm", feature = "debug-api"))]
macro_rules! reader_dbg {
    ($($t:tt)*) => {
        reader_console_log(&format!($($t)*))
    };
}

#[cfg(not(all(target_family = "wasm", feature = "debug-api")))]
macro_rules! reader_dbg {
    ($($t:tt)*) => {};
}

/// How many notes Delu reads at once. A fourth Check me says so plainly and stops nothing.
const MAX_RUNS: usize = 3;

/// The reader's path for a listed note: its file's name, or its id plus `.md` for a document
/// without one.
fn reader_path(e: &crate::store::Entry) -> String {
    if e.meta.rel.ends_with(".md") {
        e.meta.rel.clone()
    } else {
        format!("{}.md", e.id)
    }
}

/// What one card's half-typed reply is now, seen from this window: `base` is the draft as this
/// window last read or wrote the file, `mine` what it holds now, `disk` what the file says.
/// A window that changed nothing takes the file (another window's words, or its send or discard);
/// otherwise its own words stand, and newer words from elsewhere are never dropped: when both
/// hold different new words, the saved ones come first, then this window's.
fn merge_draft(
    base: Option<&String>,
    mine: Option<&String>,
    disk: Option<&String>,
) -> Option<String> {
    if mine == base {
        return disk.cloned();
    }
    if disk == base || disk == mine {
        return mine.cloned();
    }
    match (mine, disk) {
        (Some(mine), Some(disk)) => Some(format!("{disk} {mine}")),
        (mine, disk) => mine.or(disk).cloned(),
    }
}

/// How long typing must pause before the mirror takes the edit. Mirroring writes the whole note out
/// as Markdown and matches every block again, which on a long note costs far more than a frame; the
/// reader itself only acts after a pause (its idle timers), so nothing waits on this.
const SYNC_PAUSE: Duration = Duration::from_millis(350);
/// A pretend model latency, so "reading\u{2026}" is visible with a test double.
const TEST_LATENCY: Duration = Duration::from_millis(900);
/// A pretend pace between a test double's streamed pieces.
const TEST_STEP: Duration = Duration::from_millis(250);
/// All the pretend pacing of one test-double run. A long note streams dozens of pieces, and a flat step per
/// piece once held "Reading the whole note…" for 50 s; the double answers within this, whatever the size.
const TEST_PACE_BUDGET: Duration = Duration::from_millis(1_500);

/// Which check a resume marker is for: its library folder and the note's own id. A path will not
/// do: the same name exists in two folders, a rename changes it, and another note can take it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CheckKey {
    /// The top-level library folder (None for a note with no folder).
    top: Option<String>,
    /// The note's run key, which a rename does not change.
    note: String,
}

/// A manual Check me that an App left in flight. Android keeps a process after its Activity is
/// destroyed and builds the next App in it; the run itself cannot outlive the old App (its tasks
/// are aborted with it), so the next App may resume it once, for the same note and soon after.
#[derive(Debug)]
struct Interrupted {
    /// The note the check was reading when it started, for the log.
    path: String,
    /// When it started, ms on the app clock.
    at_ms: u64,
    /// How many times it has been resumed: one, so a phone left switching apps cannot spend on
    /// the same check at every return.
    resumes: u8,
    /// The App that started it: true while that App's Workspace lives. Only a marker whose App
    /// is gone may be resumed, so a second window never sends a check the first window is running.
    app: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Interrupted {
    /// How long after it started a resume is still the same question, not a new one.
    const WINDOW_MS: u64 = 5 * 60 * 1000;
    /// At most one resumed send per user's check.
    const MAX_RESUMES: u8 = 1;

    /// Recent enough and not already resumed.
    fn due(&self, now_ms: u64) -> bool {
        self.resumes < Self::MAX_RESUMES && now_ms.saturating_sub(self.at_ms) <= Self::WINDOW_MS
    }
}

/// The checks App instances left in flight, by library and note. Process-wide in the product:
/// the old App and the new one run on different threads, and only a process-wide cell survives.
/// Tests keep it per thread, like the look statics, so one test's opens can never spend another
/// test's marker.
#[cfg(not(test))]
static INTERRUPTED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<CheckKey, Interrupted>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(test)]
thread_local! {
    static INTERRUPTED: std::cell::RefCell<Option<std::collections::HashMap<CheckKey, Interrupted>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f` over the markers: the process-wide map, or this test thread's own.
fn with_interrupted<R>(
    f: impl FnOnce(&mut std::collections::HashMap<CheckKey, Interrupted>) -> R,
) -> R {
    #[cfg(test)]
    {
        INTERRUPTED.with(|cell| {
            let mut cell = cell.borrow_mut();
            let marks = cell.get_or_insert_with(std::collections::HashMap::new);
            f(marks)
        })
    }
    #[cfg(not(test))]
    {
        let mut marks = INTERRUPTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut marks)
    }
}

/// A manual check is on its way: remember it, so an App torn down before it lands is resumed by
/// the next App in this process. `app` is the starting App's liveness; it must still be true.
fn remember_interrupted(
    key: CheckKey,
    path: &str,
    at_ms: u64,
    resumes: u8,
    app: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    with_interrupted(|marks| {
        marks.retain(|_, m| m.due_expiry(at_ms));
        marks.insert(
            key,
            Interrupted {
                path: path.to_owned(),
                at_ms,
                resumes,
                app,
            },
        );
    });
}

impl Interrupted {
    /// Whether a marker is still within its window (an expired one is dropped on the next write).
    fn due_expiry(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.at_ms) <= Self::WINDOW_MS
    }
}

/// One note's check landed, failed or was stopped: there is nothing left to resume for it.
fn forget_interrupted(key: &CheckKey) {
    with_interrupted(|marks| {
        marks.remove(key);
    });
}

/// Spends a key's one resume and returns the marker's path to log: only when that note's marker
/// is recent, unspent, and the App that started it is gone. A live App's marker is left untouched.
fn take_resume(key: &CheckKey, now_ms: u64) -> Option<String> {
    with_interrupted(|marks| {
        let check = marks.get(key)?;
        if check.app.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        if !check.due(now_ms) {
            marks.remove(key);
            return None;
        }
        let check = marks.get_mut(key)?;
        check.resumes += 1;
        check.at_ms = now_ms;
        Some(check.path.clone())
    })
}

/// The notes with a check left for a resume (tests: one note's blocked send leaves the others).
#[cfg(test)]
pub(crate) fn interrupted_paths() -> Vec<String> {
    let mut paths: Vec<String> =
        with_interrupted(|marks| marks.values().map(|c| c.path.clone()).collect());
    paths.sort();
    paths
}

/// Whether opening a note may resume a check its App left behind. Android keeps the process
/// when its Activity is destroyed, so the next Activity can resume it. Desktop and the web
/// start a fresh process (no marker survives one), and a closed window is not an Activity the
/// system will rebuild: their trigger is inert. Tests run the Android path.
fn resume_on_open() -> bool {
    cfg!(any(target_os = "android", test))
}

/// The pause before a test double's next piece, given what was already spent on this run.
fn test_pause(spent: Duration) -> Duration {
    TEST_STEP.min(TEST_PACE_BUDGET.saturating_sub(spent))
}

/// Elapsed milliseconds on the executor clock, truncated the same way for both logged durations.
fn elapsed_ms(started: Instant, now: Instant) -> u64 {
    u64::try_from(now.saturating_duration_since(started).as_millis()).unwrap_or(u64::MAX)
}

/// The status line of a streaming run changes at most this often (Article 4).
const PROGRESS_TICK: Duration = Duration::from_secs(1);
/// How long the decision gate may take before the paragraph is let through.
const DECISION_LIMIT: Duration = Duration::from_millis(4_000);

/// A source the mirror knows by title but without a date (an editor save can drop the front matter)
/// still shows the date the library's own file has (QA 45 item 4). The library is a fallback, never
/// a replacement for a date the mirror already read.
///
/// `library` is asked only when the mirror lacks the title or the date: the first ask reads every
/// note of the library folder (X04-01), which an open must not pay for a source the mirror knows.
fn source_title(
    mirror: Option<(String, Option<String>)>,
    library: impl FnOnce() -> Option<(String, Option<String>)>,
) -> Option<(String, Option<String>)> {
    match mirror {
        Some((title, Some(date))) => Some((title, Some(date))),
        Some((title, None)) => match library() {
            Some((_, Some(date))) => Some((title, Some(date))),
            _ => Some((title, None)),
        },
        None => library(),
    }
}

impl Workspace {
    /// The open note as the mirror knows it: its path and Markdown.
    pub(crate) fn reader_note(&self, cx: &gpui::App) -> Option<(String, String)> {
        let ed = self.editor.as_ref()?;
        let e = self.current_entry()?;
        let id = &e.id;
        if !e.meta.markdown || e.meta.local() || !e.meta.kind.is_doc() {
            return None;
        }
        let path = reader_path(e);
        let front = self
            .store
            .with(Some(&self.store.key(id)), |s| Ok(s.front_matter_of(id)))
            .unwrap_or_default();
        let md = delu_doc::markdown::write_mirror(&ed.read(cx).core.doc, &front);
        Some((path, md))
    }

    /// Why Delu does not have the page on screen: the failed check, for the log, and the line
    /// that says it. Neither names a note or a file.
    fn reader_off_reason(&self) -> (&'static str, &'static str) {
        match self.current_entry() {
            _ if self.current.is_none() || self.editor.is_none() => {
                ("no note is open", "Open a note, then press Check me.")
            }
            None => (
                "the open note is not in the list",
                "This note is still loading. Try again in a moment.",
            ),
            Some(e) if e.meta.local() => (
                "the open note is outside the folders",
                "Delu does not read files outside your folders.",
            ),
            Some(e) if !e.meta.markdown => (
                "the open note is not Markdown",
                if self.can_become_markdown(&e.id) {
                    "Delu can\u{2019}t read this older note. Convert it to Markdown first."
                } else {
                    "Delu reads Markdown notes only."
                },
            ),
            Some(_) => (
                "the open note was never bound",
                "Delu could not open this note. Open it again to try.",
            ),
        }
    }

    /// Whether note `id` is one 转换为 Markdown takes: a document, and not a folder's own page.
    fn can_become_markdown(&self, id: &str) -> bool {
        self.row_of(id) == id
            && self
                .entries
                .iter()
                .any(|e| e.id == id && e.meta.kind.is_doc() && !e.meta.local())
    }

    /// Whether the open page shows the line about its old format (`old_format_line`).
    pub(crate) fn old_format_note(&self) -> Option<&crate::store::Entry> {
        if self.view != crate::app::View::Doc || self.history.is_some() || self.focus_mode.on() {
            return None;
        }
        self.current_entry()
            .filter(|e| !e.meta.markdown && !e.meta.local() && e.meta.kind.is_doc())
    }

    /// The Delu button on an old-format note: nothing to show but the line already on the
    /// page, so it is lit for a moment. False on any other page.
    fn light_old_format_line(&mut self, cx: &mut Context<Self>) -> bool {
        if self.old_format_note().is_none() {
            return false;
        }
        // A second press replaces the timer, so the moment starts over.
        self.reader.old_line_lit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::design::motion::SETTLE)
                .await;
            let _ = this.update(cx, |w, cx| {
                w.reader.old_line_lit = None;
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// Where Delu's controls would be, a note still in the old format says why they are not,
    /// and converts when the person presses the button: never by itself.
    pub(crate) fn old_format_line(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use crate::delu_graph::ui::atoms::c;
        use crate::delu_theme::Token;
        use gpui::{
            FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
            StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
        };
        let id = self.old_format_note()?.id.clone();
        let phone = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let convert = self.can_become_markdown(&id);
        let line = div()
            .id("old-note-line")
            .debug_selector(|| "old-note-line".into())
            .relative()
            .flex_none()
            .min_h(px(if phone { 56. } else { 36. }))
            .px(px(if phone { 14. } else { 20. }))
            .flex()
            .items_center()
            .gap(px(10.))
            .bg(c(Token::Paper2))
            .border_b_1()
            .border_color(c(Token::Rule))
            .font_family(crate::theme::ui_family())
            .text_size(px(if phone { 13.5 } else { 12.5 }))
            .line_height(px(17.5))
            .text_color(c(Token::Ink2))
            // under the words: the writer's highlight, for the moment after a Delu press
            .children(self.reader.old_line_lit.is_some().then(|| {
                div()
                    .debug_selector(|| "old-note-flash".into())
                    .absolute()
                    .inset_0()
                    .bg(c(Token::HlMark))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child("Delu can\u{2019}t read this older note."),
            )
            .when(convert, |d| {
                d.child(crate::design::focus::focusable(
                    div()
                        .id("old-note-convert")
                        .debug_selector(|| "old-note-convert".into())
                        .role(Role::Button)
                        .aria_label("Convert to Markdown")
                        .flex_none()
                        .h(px(if phone { 44. } else { 24. }))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(c(Token::Rule2))
                        .bg(c(Token::Raised))
                        .text_size(px(12.))
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink))
                        .cursor_pointer()
                        .child("Convert to Markdown")
                        .on_click(cx.listener(move |w, _, window, cx| {
                            let row = w.store.key(&id);
                            w.ask_convert(&row, true, window, cx)
                        })),
                    6.,
                ))
            });
        Some(line.into_any_element())
    }

    /// Check me on a page Delu does not have: said, never a press that does nothing.
    fn reader_press_off(&mut self, cx: &mut Context<Self>) {
        let (check, line) = self.reader_off_reason();
        crate::logging::write(&format!("Delu Check me: {check}"));
        self.reader_press_said(line.to_owned(), false, cx);
        cx.notify();
    }

    /// The note id a reader path belongs to: the open note's own, else the entry whose file is
    /// that path. A run's line is keyed by this id, so a rename does not move it to another note.
    fn reader_key_for(&self, path: &str) -> String {
        if self.reader.path.as_deref() == Some(path)
            && let Some(key) = self.reader.note_key()
        {
            return key.to_owned();
        }
        let id = self
            .entry_of_reader_path(path)
            .map_or(path, |e| e.id.as_str());
        super::state::run_key(self.reader.top.as_deref(), id)
    }

    /// The note at `path` in the folder the reader works in: every folder can hold a file of
    /// that name.
    fn entry_of_reader_path(&self, path: &str) -> Option<&crate::store::Entry> {
        let top = self.reader.top.as_ref();
        self.entries
            .iter()
            .find(|e| top.is_none_or(|t| *t == e.top) && reader_path(e) == path)
    }

    /// Whether the note with this id is the one on screen.
    fn note_is_open(&self, key: &str) -> bool {
        self.reader.note_key() == Some(key)
    }

    /// The margin, laid over the editor's pane. Wide window: it sits beside the text column and
    /// the editor centres the text and the margin as one composition (the margin's width is
    /// reserved in the editor). Narrow window: hidden until the status is clicked, then a panel
    /// over the right edge.
    /// The "Linked here" strip under the last block on tablets (mockup `.backl`): a hairline, the heading with
    /// the count, and one 44 px row per note that links here, with the folder it sits in at the right.
    fn linked_strip(&self, cx: &mut gpui::Context<Self>) -> Option<gpui::AnyElement> {
        use crate::delu_theme::{self as delu, Token};
        use gpui::{
            FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
            StatefulInteractiveElement, Styled, div, px,
        };
        if !crate::delu_mobile::touch_density()
            || self.shell.linked.is_empty()
            || self.view != crate::app::View::Doc
        {
            return None;
        }
        // Room under the last block so the whole strip scrolls clear of the status bar: its 30 px offset, the
        // heading and hairline (about 40), one 44 px row each, and the status bar's height again as air.
        crate::delu_mobile::metrics::set_tail_room(110. + 44. * self.shell.linked.len() as f32);
        let ed = self.editor.as_ref()?.read(cx);
        let (ml, content) = ed.margin.column.get();
        let oy = f32::from(ed.content_origin.get().y);
        let bottom = ed
            .block_bounds
            .borrow()
            .values()
            .map(|b| f32::from(b.bottom()))
            .fold(f32::MIN, f32::max);
        if bottom == f32::MIN {
            return None;
        }
        let c = delu::color;
        let folder = |key: &crate::store::EntryKey| {
            let rel = self
                .entry_at(key)
                .map(|e| e.meta.rel.clone())
                .unwrap_or_default();
            rel.rsplit_once('/')
                .and_then(|(d, _)| d.rsplit('/').next().map(str::to_owned))
                .unwrap_or_else(|| "Inbox".into())
        };
        let mut rows = div().flex().flex_col();
        for (i, (key, title)) in self.shell.linked.iter().enumerate() {
            let open = key.clone();
            rows = rows.child(
                div()
                    .id(gpui::SharedString::from(format!("linked-here-{i}")))
                    .cursor_pointer()
                    .hover(|s| s.text_color(c(Token::Ink)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, _, window, cx| {
                        cx.stop_propagation();
                        w.open_key(&open, window, cx);
                    }))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(44.))
                    .text_size(px(15.))
                    .text_color(c(Token::Ink2))
                    .child(crate::design::icon("link-chain", 18., c(Token::Ink3)))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex_none()
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(c(Token::Ink3))
                            .child(folder(key)),
                    ),
            );
        }
        Some(
            div()
                .id("linked-here")
                .occlude()
                .absolute()
                .left(px(ml))
                .top(px(bottom - oy + 30.))
                .w(px(content))
                .pt(px(14.))
                .border_t_1()
                .border_color(c(Token::Rule))
                .child(
                    div()
                        .mb(px(6.))
                        .text_size(px(13.))
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink3))
                        .child(format!("Linked \u{b7} {}", self.shell.linked.len())),
                )
                .child(rows)
                .into_any_element(),
        )
    }

    pub(crate) fn render_margin(
        &self,
        _window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<gpui::AnyElement> {
        use crate::delu_theme::{self as delu, Token};
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        crate::delu_mobile::metrics::set_tail_room(0.);
        self.reader.reserve.set(0.);
        self.reader.beside.set(false);
        // phones, tablets: the glyph gutter or the column (design-notes 11.4); the workspace computed
        // this frame's shape once, before the editor laid out, and the Connections panel is in it
        let shape = crate::delu_mobile::metrics::current_shape();
        if shape != crate::delu_mobile::metrics::MarginShape::Gutter {
            crate::delu_mobile::metrics::set_inflow(None);
        }
        // cached: the blink and the keys that change nothing the margin shows do not render it
        // A new note has no comments yet, but its text stands where the made note's will: the first
        // letter moves nothing.
        if self.fresh_note().is_some()
            && shape == crate::delu_mobile::metrics::MarginShape::Column
            && !self.reader.calm
        {
            self.reader.reserve.set(super::state::RESERVE);
        }
        let m = gpui::AnyView::from(self.reader.margin.clone()?)
            .cached(gpui::StyleRefinement::default().size_full());
        self.reader.path.as_ref()?;
        // focus mode with nothing pinned: no margin at all
        if self.reader.calm && self.reader.cards.is_empty() {
            return None;
        }
        // the glyph gutter is drawn over the pane; the editor's columns leave it room (metrics::columns)
        if shape == crate::delu_mobile::metrics::MarginShape::Gutter {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(m)
                    .children(self.linked_strip(cx))
                    .into_any_element(),
            );
        }
        use super::state::{MarginMode, margin_mode};
        match margin_mode(shape, self.reader.margin_open) {
            MarginMode::Beside => {
                // focus mode reserves nothing: the text column stays centred (design/mockup.html `.is-focus`) and the
                // 28 px gap and 40 px glyph gutter hang into the free space beside it
                self.reader.reserve.set(if self.reader.calm {
                    0.
                } else {
                    super::state::RESERVE
                });
                self.reader.beside.set(true);
                return Some(
                    div()
                        .absolute()
                        .inset_0()
                        .child(m)
                        .children(self.linked_strip(cx))
                        .into_any_element(),
                );
            }
            MarginMode::Hidden => return None,
            MarginMode::Panel => {}
        }
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(super::state::MARGIN_W + 16.))
                .bg(delu::color(Token::Paper2))
                .border_l_1()
                .border_color(delu::color(Token::Rule))
                .child(m)
                .into_any_element(),
        )
    }

    /// Focus mode went on or off: only pinned notes stay while it is on.
    pub(crate) fn reader_set_calm(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.reader.calm == on {
            return;
        }
        self.reader.calm = on;
        self.reader_rest_delu(cx);
        self.reader_refresh(cx);
    }

    /// Delu naps while the writer focuses or a gate holds the reader, and wakes after (design/motion.md
    /// section 5). A window that lost focus changes nothing: nobody is looking.
    fn reader_rest_delu(&self, cx: &mut Context<Self>) {
        if self.reader.held == super::state::Hold::Window {
            return;
        }
        let nap = self.reader.calm
            || matches!(
                self.reader.held,
                super::state::Hold::LowPower
                    | super::state::Hold::Battery
                    | super::state::Hold::DailyLimit
            );
        crate::delu_face::rest_state(nap, cx);
    }

    /// Alt+] / Alt+[: selects the next or previous note in reading order and
    /// scrolls it into view: Delu's notes first, then the detached ones at
    /// the foot of the margin (the same way in as a card: picked, the
    /// margin holding the keys, R and D answering there).
    pub(crate) fn reader_step(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<(String, Option<u64>)> = self
            .reader
            .live()
            .map(|c| (c.id.clone(), c.block))
            .chain(self.reader.detached.iter().map(|d| (d.id.clone(), None)))
            .collect();
        if ids.is_empty() {
            return;
        }
        let at = self
            .reader
            .selected
            .as_ref()
            .and_then(|s| ids.iter().position(|(i, _)| i == s));
        let n = ids.len();
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        let (id, block) = ids[next].clone();
        if self.reader.margin_open || !self.reader.beside.get() {
            self.reader.margin_open = true;
        }
        self.reader_select(Some(id), window, cx);
        if let (Some(b), Some(ed)) = (block, self.editor.clone()) {
            // the caret and a selection made for a re-attach stay put (DESIGN.md, ⌥] / ⌥[)
            ed.update(cx, |e, cx| e.reveal_block(crate::model::BlockId(b), cx));
        }
    }

    /// A contradiction's quoted earlier note was clicked: open it at the quoted block.
    pub(crate) fn reader_open_source(
        &mut self,
        note_id: &str,
        quote: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .reader
            .bridge
            .as_ref()
            .and_then(|b| b.note_path(&delu_annot::NoteId::new(note_id)))
        else {
            return;
        };
        // The card's own folder first, as with links: another may hold the same path.
        let home = self.current_entry().map(|e| e.top.clone());
        let mut named = self.entries.iter().filter(|e| e.meta.rel == path);
        let first = named.clone().find(|e| Some(&e.top) == home.as_ref());
        let Some(key) = first.or_else(|| named.next()).map(crate::store::Entry::key) else {
            return;
        };
        self.reader.jump_to = Some(quote.to_owned());
        self.open_entry(&key, window, cx);
    }

    /// After a note opened for a clicked source: scrolls to the block that holds the quote.
    fn reader_jump(&mut self, cx: &mut Context<Self>) {
        let Some(quote) = self.reader.jump_to.take() else {
            return;
        };
        let head: String = quote.chars().take(40).collect();
        let Some((block, _)) = self
            .reader_block_texts(cx)
            .into_iter()
            .find(|(_, t)| t.contains(&head))
        else {
            return;
        };
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| {
                e.scroll_to_block(crate::model::BlockId(block), cx)
            });
        }
    }

    /// Focus mode's top-right: the pinned note's glyph and "N pinned" (design/focus.png).
    pub(crate) fn reader_focus_status(&self) -> Option<gpui::AnyElement> {
        use crate::delu_theme::{self as delu, Token};
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        let pinned: Vec<&Card> = self
            .reader
            .cards
            .iter()
            .filter(|c| c.state == State::Pinned)
            .collect();
        let first = pinned.first()?;
        let hue = kinds::style(first.kind).hue();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .font_family(crate::theme::UI_FONT)
                .text_size(px(12.5))
                .text_color(delu::color(Token::Ink3))
                .child(
                    div()
                        .flex_none()
                        .size(px(20.))
                        .rounded(px(6.))
                        .bg(hue.tint)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::design::icon(
                            kinds::style(first.kind).glyph,
                            14.,
                            hue.line,
                        )),
                )
                .child(format!("{} pinned", pinned.len()))
                .into_any_element(),
        )
    }

    /// Focus mode's footer: "Delu is napping while you focus", and the word count.
    pub(crate) fn reader_focus_footer(&self, cx: &gpui::App) -> Option<gpui::AnyElement> {
        use crate::delu_theme::{self as delu, Token};
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        if !self.reader.calm || self.reader.path.is_none() {
            return None;
        }
        let words: usize = self
            .reader_block_texts(cx)
            .iter()
            .map(|(_, t)| t.split_whitespace().count())
            .sum();
        let ink3 = delu::color(Token::Ink3);
        Some(
            div()
                .absolute()
                .bottom_0()
                .right_0()
                .h(px(28.))
                .pr(px(14.))
                .flex()
                .items_center()
                .gap(px(16.))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(11.))
                .text_color(ink3)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .size(px(6.))
                                .rounded_full()
                                .bg(delu::color(Token::Ink4))
                                .mr(px(6.)),
                        )
                        .child("Delu is napping while you focus"),
                )
                .child(format!("{words} words"))
                .into_any_element(),
        )
    }

    /// The other Markdown notes of the open note's library folder, for earlier-note retrieval, the first
    /// `MIRROR_NOTES` by path.
    fn reader_siblings(&self, skip: &str) -> Vec<(String, String)> {
        let Some(top) = self.current_entry().map(|e| e.top.clone()) else {
            return vec![];
        };
        self.reader_siblings_in(&top, skip)
    }

    /// The notes of the library folder `top` other than `skip`, for the mirror.
    fn reader_siblings_in(&self, top: &str, skip: &str) -> Vec<(String, String)> {
        let wanted: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                e.top == top
                    && e.meta.markdown
                    && !e.meta.local()
                    && e.meta.folder.is_none()
                    && e.meta.kind.is_doc()
                    && e.meta.rel.ends_with(".md")
                    && e.meta.rel != skip
            })
            .collect();
        // By path, not in sidebar order: which notes the reader knows (and so which tensions and
        // connections the graph has) must not depend on how the sidebar happens to be sorted or dragged.
        first_in_path_order(wanted, |e| e.meta.rel.as_str(), MIRROR_NOTES)
            .into_iter()
            .filter_map(|e| {
                let p = self.store.file_path(&e.key())?;
                if delu_doc::vfs::metadata(&p).ok()?.len() > MIRROR_BYTES {
                    return None;
                }
                Some((e.meta.rel.clone(), delu_doc::vfs::read_to_string(&p).ok()?))
            })
            .collect()
    }

    /// The Graph was opened with no note: the reader's contradictions are what its tensions are made of, and they
    /// come from the bridge, which a note's opening makes. Without one, a window that landed on the Graph (a
    /// reload) had no tensions and fewer connections than the same library opened through a note (QA 31). The
    /// bridge covers the library the window works in; the first note opened after it finds it made.
    pub(crate) fn reader_open_library(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(top) = self.working_top() else {
            return;
        };
        if self.reader.bridge.is_some() {
            if self.reader.top.as_ref() == Some(&top) {
                return;
            }
            // Another library came to the front with no note open: its bridge takes over.
            *self.reader.lib_ids.borrow_mut() = None;
            self.reader.park_active();
        }
        let Some(root) = self.store.top_path(&top) else {
            return;
        };
        let settings = self.reader_bridge_settings();
        let opened = match self.reader.take_parked(Some(&top)) {
            Some(mut b) => {
                b.apply_settings(settings);
                Ok(b)
            }
            None => {
                let notes = self.reader_siblings_in(&top, "");
                Bridge::open(&notes, Some(root), settings)
            }
        };
        match opened {
            Ok(b) => {
                self.reader.read_only = b.access().is_read_only();
                self.reader.bridge = Some(b);
                self.reader_stamp_bridge(cx);
                self.reader.top = Some(top);
                self.sync_embed_attach();
                self.graph_push_annotations(cx);
                self.reader_maybe_repair(cx, &[]);
            }
            Err(e) => self.reader_comments_failed(CommentsTrouble::NotOpened, e.friendly(), cx),
        }
    }

    /// The library the Graph and the bridge speak of: the open note's, else the one in front.
    pub(crate) fn working_top(&self) -> Option<String> {
        self.current
            .as_ref()
            .and(self.reader.top.clone())
            .or_else(|| self.store.active_top())
    }

    /// Saves the open note's unsent texts (half-typed replies, and comments
    /// written and not yet sent) beside its comments and brings back the ones
    /// kept there: words a person typed are never lost, and never sent by
    /// themselves. Called wherever a half-typed comment is saved, after a
    /// pause in typing, when a draft goes, and when the window comes forward.
    /// Another window may hold the same note, so each draft is settled by
    /// [`merge_draft`], the open field's included.
    pub(crate) fn reader_keep_drafts(&mut self, cx: &mut gpui::App) {
        self.reader_stash_drafts(cx);
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return;
        }
        let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_ref())
        else {
            return;
        };
        let Some(note) = b.note_id_at(path) else {
            return;
        };
        let base = self.reader.drafts_saved.remove(&note).unwrap_or_default();
        // A file that cannot be read says nothing: as if no one else had written.
        let disk = b.drafts(&note).unwrap_or_else(|| base.clone());
        let cards = b.annotations(path);
        let mut ids: BTreeSet<String> = disk.keys().chain(base.keys()).cloned().collect();
        ids.extend(cards.iter().map(|a| a.id.to_string()));
        // A comment not yet sent has no card in the store: its draft is its only mark. Only the
        // ones on words of this note are its own (a note with no id keeps its drafts in memory
        // until it has one, and they must not be written into another note's file).
        let texts = self.reader_block_texts(cx);
        let plain: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
        let here = |id: &String| {
            self.reader.editing.as_ref() == Some(id)
                || own::Place::from_id(id).is_some_and(|p| {
                    anchor::locate_multi(&plain, &p.selected, &p.before, &p.after).is_some()
                })
        };
        let unsent: Vec<String> = self
            .reader
            .drafts
            .keys()
            .filter(|id| own::is_draft_id(id) && here(id))
            .cloned()
            .collect();
        ids.extend(unsent);
        let mut next = BTreeMap::new();
        let mut changed = false;
        let mut open_field = None;
        let mut open_note = None;
        for id in ids {
            let mine = self.reader.drafts.get(&id);
            let mut kept = merge_draft(base.get(&id), mine, disk.get(&id));
            // A card dismissed or deleted past its undo (in any window) is gone for good, its
            // draft with it.
            if cards
                .iter()
                .any(|a| a.id.as_str() == id && a.state == State::Dismissed)
                && cx
                    .try_global::<UndoList>()
                    .is_none_or(|l| l.running().all(|(i, ..)| i != id))
            {
                kept = None;
            }
            if kept.as_ref() != mine {
                changed = true;
                if self.reader.replying.as_ref() == Some(&id) {
                    open_field = Some(kept.clone().unwrap_or_default());
                }
                if self.reader.editing.as_ref() == Some(&id) {
                    open_note = Some(kept.clone().unwrap_or_default());
                }
                match &kept {
                    Some(text) => self.reader.drafts.insert(id.clone(), text.clone()),
                    None => self.reader.drafts.remove(&id),
                };
            }
            if let Some(text) = kept {
                next.insert(id, text);
            }
        }
        // After a write that fails, what was read is the base: these words still
        // count as new here, and the next save tries again.
        let saved = if next == disk || b.set_drafts(&note, &next) {
            next
        } else {
            disk
        };
        if !saved.is_empty() {
            self.reader.drafts_saved.insert(note, saved);
        }
        if let Some(text) = open_field {
            self.reader
                .reply_field
                .update(cx, |f, cx| f.take_text(&text, cx));
        }
        if let Some(text) = open_note {
            self.reader
                .note_field
                .update(cx, |f, cx| f.take_text(&text, cx));
        }
        if changed {
            self.reader_notify_margin(cx);
        }
    }

    /// A keystroke in the reply field or in the field of a comment not yet sent: one save when
    /// the typing pauses.
    fn reader_draft_typed(&mut self, cx: &mut Context<Self>) {
        // The words are the card's draft the moment they are typed: the field only shows them,
        // and the pause below decides when they reach the file. Whatever rebuilds the panel
        // around the field, the draft is there to read back.
        self.reader_stash_drafts(cx);
        self.reader.drafts_due = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::app::SAVE_DELAY).await;
            let _ = this.update(cx, |w, cx| w.reader_keep_drafts(cx));
        }));
    }

    /// Keeps the open fields' words as their drafts (an emptied field clears it): the reply
    /// field's under its card, and the comment field's when that comment is not yet sent. Nothing
    /// is sent by itself (a reply costs money, a comment is the person's to finish), so leaving
    /// the note keeps the words instead of sending them.
    pub(crate) fn reader_stash_drafts(&mut self, cx: &gpui::App) {
        let mut open = Vec::new();
        if let Some(id) = self.reader.replying.clone() {
            open.push((id, self.reader.reply_field.read(cx).text.to_string()));
        }
        if let Some(id) = self
            .reader
            .editing
            .clone()
            .filter(|id| own::is_draft_id(id))
        {
            open.push((id, self.reader.note_field.read(cx).text.to_string()));
        }
        for (id, text) in open {
            if text.trim().is_empty() {
                self.reader.drafts.remove(&id);
            } else {
                self.reader.drafts.insert(id, text);
            }
        }
    }

    /// Drops everything the panel derives from the open note, in one step:
    /// cards, detached, highlights and the selection/editing state that
    /// points into them. Keyed state (runs, replies, lines by note id) and
    /// window state (bridge, spend, calm) stay. Called on every open and
    /// whenever a refresh finds the panel still holding another note's
    /// state, so no list can outlive the note it belongs to. The author's
    /// own words never leave with it: an open note field is submitted by
    /// the caller first, and an open reply field is kept here.
    pub(crate) fn reader_reset_note(&mut self, cx: &mut gpui::App) {
        // Leaving the note closes the Undo offers made on it.
        self.reader_end_undos(cx);
        // The unsent comments stay in their note's draft file; a comment's draft is named by its
        // words alone, so it must not wait here for another note that holds the same words.
        self.reader_keep_drafts(cx);
        // A note with no id yet has no draft file to keep them in (its id line is written with its
        // first comment, and a draft never writes into the note): they wait here for the session.
        if self
            .reader
            .path
            .as_deref()
            .zip(self.reader.bridge.as_ref())
            .is_some_and(|(path, b)| b.note_id_at(path).is_some())
        {
            self.reader.drafts.retain(|id, _| !own::is_draft_id(id));
        }
        self.reader.cards.clear();
        self.reader.detached.clear();
        self.reader.detached_gone.clear();
        self.reader.sheet_alone = false;
        self.reader.reattach_pending.clear();
        self.reader.highlights.clear();
        self.reader.read_to = None;
        self.reader.selected = None;
        self.reader.hover = None;
        self.reader.replying = None;
        self.reader.editing = None;
        self.reader.caret_text = None;
        self.reader.caret_block = None;
        self.reader.pending_move = None;
        self.reader.move_history.clear();
        self.reader.wake_at = None;
        self.reader.gate_nothing = false;
        self.reader.nothing_until = 0;
        self.reader.status_open = false;
        self.reader.stopped_open = false;
        self.reader.old_line_lit = None;
    }

    /// True when the panel still holds another note's state (the open note
    /// is not the reader's `doc`): the state is swapped out and the caller
    /// must not act for the note on screen. Every action that writes by
    /// annotation id under `path` starts here, so a late event from the
    /// note before can never touch the wrong note's sidecar.
    pub(crate) fn reader_switched(&mut self, cx: &mut gpui::App) -> bool {
        if self.reader_holds_another() {
            self.reader_reset_note(cx);
            true
        } else {
            false
        }
    }

    /// Whether the reader's panel is another note's than the open one: a namesake in another
    /// folder is another note.
    fn reader_holds_another(&self) -> bool {
        self.reader.doc != self.current
            || self.current_entry().is_some_and(|e| {
                self.reader.doc.is_some() && self.reader.top.as_ref() != Some(&e.top)
            })
    }

    /// A document was opened: make sure the bridge covers its library folder, mirror the note,
    /// and start the margin and the timer.
    pub(crate) fn reader_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reader.sync_due = None;
        // The previous note's panel state leaves with it, before anything
        // can paint or refresh the new note from a stale list. When its
        // half-typed words could not be written they stay where they were
        // being written, and the panel does not swap under them.
        if !self.reader_submit_editing(cx) {
            return;
        }
        // The note being left gets one more try at what its last sync could
        // not write (the sidecar and mirror only, never the note).
        if let Some(b) = self.reader.bridge.as_mut() {
            b.flush_pending_changes();
        }
        // Only another note starts its panel over. The note the panel already belongs to (a
        // retry, a re-sync, a late bind) keeps what the writer has open on it: the card, a reply
        // typed on it and the keys are theirs, and the refresh below re-derives the rest.
        if self.reader_holds_another() {
            self.reader_reset_note(cx);
        }
        let Some((path, md)) = self.reader_note(cx) else {
            if self.current.is_some() {
                let (check, _) = self.reader_off_reason();
                crate::logging::write(&format!("Delu is off the open note: {check}"));
            }
            self.reader.set_note(None, None);
            self.reader.margin = None;
            return;
        };
        let top = self.current_entry().map(|e| e.top.clone());
        if self.reader.bridge.is_none() || self.reader.top != top {
            // The library's titles by id are read once per library folder, not on every open: the
            // read covers every note of the folder (X04-01).
            *self.reader.lib_ids.borrow_mut() = None;
            // A step to another library folder: keep the old bridge while a check it started is
            // out, and take back a bridge parked for this folder earlier.
            self.reader.park_active();
            let rebuilt = match self.reader.take_parked(top.as_deref()) {
                Some(mut b) => {
                    // Parked settings age: the folder may have been left for minutes.
                    b.apply_settings(self.reader_bridge_settings());
                    Ok(b)
                }
                None => {
                    let mut notes = self.reader_siblings(&path);
                    notes.push((path.clone(), md.clone()));
                    // On the web this is the in-memory library, whose changes the web storage layer saves (web/storage.rs).
                    let root = top.as_deref().and_then(|t| self.store.top_path(t));
                    // What the Delu page saved: when it reads, notes per read, kinds, battery.
                    let settings = self.reader_bridge_settings();
                    Bridge::open(&notes, root, settings)
                }
            };
            match rebuilt {
                Ok(b) => {
                    self.reader.read_only = b.access().is_read_only();
                    self.reader.bridge = Some(b);
                    self.reader_stamp_bridge(cx);
                    if let Some(id) = &self.current {
                        let key = super::state::run_key(top.as_deref(), id);
                        self.reader.clear_hint_at(&key);
                    }
                    self.reader.choice = None;
                    self.sync_embed_attach();
                }
                Err(e) => {
                    self.reader.bridge = None;
                    self.reader.read_only = false;
                    self.reader_comments_failed(CommentsTrouble::NotOpened, e.friendly(), cx);
                }
            }
            self.reader.top = top;
            self.graph_push_annotations(cx);
        }
        if let Some(b) = &mut self.reader.bridge {
            match b.sync_note(&path, &md) {
                // The comments are on screen (the refresh after this loads
                // them), so a failure here is a change not saved, not an
                // open that failed.
                Ok(_) => self.reader.comments_trouble = CommentsTrouble::None,
                Err(e) => self.reader_comments_failed(CommentsTrouble::NotSaved, e.friendly(), cx),
            }
        }
        self.reader.set_note(Some(path), self.current.clone());
        self.reader_reopen_own(cx);
        self.reader.window_active = window.is_window_active();
        self.voice_count_unfiled();
        self.reader_attach(window, cx);
        self.reader_sync_client(cx);
        self.reader_refresh(cx);
        // A read that landed nothing while this note was away starts its
        // few calm seconds now, as it does when it lands on the open note —
        // once: the stored line is consumed here, so opening this note
        // again (same folder or after visiting another) never replays it.
        if self.reader.error() == Some("read \u{b7} nothing to ask") {
            self.reader.nothing_until = super::clock::now_ms() + NOTHING_MS;
            self.reader_schedule_nothing_repaint(cx);
            if let Some(key) = self.reader.note_key().map(str::to_owned) {
                self.reader.set_line_at(&key, None);
            }
        }
        // The note's half-typed replies come back to their cards.
        self.reader_keep_drafts(cx);
        self.reader_jump(cx);
        self.reader_evaluate(cx);
        // A note opened after an App was torn down may hold the manual check that App had in
        // flight: send it once, as the startup path on Android does.
        self.reader_resume_interrupted(cx);
        self.reader_maybe_repair(cx, &[]);
    }

    /// Plans library repairs off the window thread, but only when the
    /// index-held facts say one is needed: a log with cards no note owns,
    /// or a delu-id two notes carry. Own saves never start a plan (the
    /// store's written stamps say so without a read); an outside change
    /// is checked by its changed files' delu-id against the index only.
    /// No case: no read, no write, no marker.
    pub(crate) fn reader_maybe_repair(&mut self, cx: &mut Context<Self>, changed: &[String]) {
        if self.reader.repair_in_flight || self.reader.bridge.is_none() {
            return;
        }
        let top = self.reader.top.clone();
        // Interrupted moves resolve first (their journals), then the
        // journal-less cases below.
        self.store.recover_move_journals();
        self.reader_spawn_settle(cx, true);
        // A note moved between top-level folders while the app was closed left
        // its log behind in the old top: bring each orphaned log to the one
        // note here carrying its id (exactly one in all tops, or nothing).
        let carried_here: Vec<String> = self
            .store
            .carry_orphaned_logs()
            .into_iter()
            .filter(|(k, _)| Some(k.as_str()) == top.as_deref())
            .map(|(_, did)| did)
            .collect();
        // delu-id per top-folder note, from the parsed cache; an unparsed
        // note (new or just changed) is read once, here.
        let mut delu_ids: Vec<Option<delu_annot::NoteId>> = Vec::new();
        let mut entry_of_path: std::collections::HashMap<String, crate::store::EntryKey> =
            std::collections::HashMap::new();
        let mut paths_in_order: Vec<String> = Vec::new();
        for e in &self.entries {
            if Some(e.top.as_str()) != top.as_deref()
                || !e.meta.markdown
                || e.meta.local()
                || !e.meta.kind.is_doc()
            {
                continue;
            }
            let rp = reader_path(e);
            if rp.starts_with(".delu/") {
                continue;
            }
            entry_of_path.insert(rp.clone(), e.key());
            paths_in_order.push(rp);
            let store = self.store.at(&e.key());
            match store.cached_note_id(&store.key(&e.id)) {
                Some(v) => delu_ids.push(v.map(delu_annot::NoteId::new)),
                None => match store
                    .file_path(&store.key(&e.id))
                    .and_then(|p| delu_doc::vfs::read_to_string(&p).ok())
                {
                    Some(text) => {
                        delu_ids
                            .push(delu_md::identity_note_id(&text).map(delu_annot::NoteId::new));
                    }
                    None => return, // cannot know: do nothing this round
                },
            }
        }
        // Outside changes: only the changed files, only their delu-id.
        // Our own saves match the written stamp and are not even read.
        let mut changed_texts: Vec<String> = Vec::new();
        for path in changed {
            let Some(entry) = entry_of_path.get(path) else {
                continue;
            };
            let store = self.store.at(entry);
            if store.written_stamp_matches(&store.key(entry.id())) {
                continue;
            }
            let Some(file) = store.file_path(&store.key(entry.id())) else {
                continue;
            };
            let Ok(text) = delu_doc::vfs::read_to_string(&file) else {
                continue;
            };
            let now = delu_md::identity_note_id(&text).map(delu_annot::NoteId::new);
            changed_texts.push(text);
            let Some(pos) = paths_in_order.iter().position(|x| x == path) else {
                continue;
            };
            let was = delu_ids[pos].clone();
            if was != now
                && let Some(b) = self.reader.bridge.as_mut()
            {
                b.note_outside_identity_change(was.as_ref(), now.as_ref());
            }
            delu_ids[pos] = now;
        }
        // Notes that just received their log from another top take it in now, so
        // their comments show without a reopen.
        if !carried_here.is_empty()
            && let Some(b) = self.reader.bridge.as_mut()
        {
            for (i, path) in paths_in_order.iter().enumerate() {
                let Some(did) = &delu_ids[i] else { continue };
                if !carried_here.iter().any(|c| c == did.as_str()) {
                    continue;
                }
                let Some(entry) = entry_of_path.get(path) else {
                    continue;
                };
                if let Some(file) = self.store.file_path(entry)
                    && let Ok(text) = delu_doc::vfs::read_to_string(&file)
                {
                    let _ = b.sync_note(path, &text);
                }
            }
        }
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        let logs = b.log_states();
        // Lone carriers away from their recorded home (from the index
        // already in hand): a rename then quit, or a rename outside the
        // app, is recorded by the plan below.
        let stale_homes: Vec<delu_annot::NoteId> = {
            let mut counts: std::collections::HashMap<&delu_annot::NoteId, usize> =
                std::collections::HashMap::new();
            for id in delu_ids.iter().flatten() {
                *counts.entry(id).or_default() += 1;
            }
            delu_ids
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    let id = id.as_ref()?;
                    if counts.get(id) != Some(&1) {
                        return None;
                    }
                    let home = b.home_of(id)?;
                    (home.to_lowercase() != paths_in_order[i].to_lowercase()).then(|| id.clone())
                })
                .collect()
        };
        let mut problems = Bridge::repair_problems(
            &logs,
            &delu_ids,
            &b.repair_remembered,
            &b.repair_planned,
            &stale_homes,
        );
        // An orphan log (remembered, or already planned this open) is
        // looked at again when an outside or synced change brings new
        // text: only the changed files' texts are checked for its
        // quotes, never the library. A hit clears the remember/cap for
        // that log and re-decides below.
        if !changed_texts.is_empty() {
            let owned: std::collections::HashSet<&delu_annot::NoteId> =
                delu_ids.iter().flatten().collect();
            let mut cleared = false;
            for (stem, _, has_cards, _) in &logs {
                if !has_cards || owned.contains(stem) {
                    continue;
                }
                if !b.repair_remembered.contains_key(stem) && !b.repair_planned.contains(stem) {
                    continue;
                }
                let quotes = b.orphan_quotes(stem);
                if quotes
                    .iter()
                    .any(|q| changed_texts.iter().any(|t| t.contains(q.as_str())))
                {
                    b.note_outside_identity_change(Some(stem), None);
                    cleared = true;
                }
            }
            if cleared {
                problems = Bridge::repair_problems(
                    &logs,
                    &delu_ids,
                    &b.repair_remembered,
                    &b.repair_planned,
                    &stale_homes,
                );
            }
        }
        if problems.is_empty() {
            return;
        }
        // Plan once for the whole top folder: every note read in full on
        // the background executor; any read failure aborts the pass. The
        // mirror text is the planning view when the bridge holds the
        // note: identity there is decided in `.delu` (a duplicate loser
        // has no line in the mirror though the file still carries the
        // shared one), so plans converge without touching files.
        let mut files: Vec<(delu_ports::VaultPath, std::path::PathBuf, Option<String>)> =
            Vec::new();
        for e in &self.entries {
            if Some(e.top.as_str()) != top.as_deref()
                || !e.meta.markdown
                || e.meta.local()
                || !e.meta.kind.is_doc()
            {
                continue;
            }
            let rp = reader_path(e);
            if rp.starts_with(".delu/") {
                continue;
            }
            if let Some(p) = self.store.file_path(&e.key())
                && let Ok(vp) = delu_ports::VaultPath::new(&rp)
            {
                let mirror = b.text_of(&rp).map(str::to_owned);
                files.push((vp, p, mirror));
            }
        }
        let snapshots = b.log_snapshots();
        self.reader.repair_in_flight = true;
        let planned = cx.background_executor().spawn(async move {
            let mut notes = Vec::with_capacity(files.len());
            for (vp, path, mirror) in &files {
                let modified = delu_doc::vfs::metadata(path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok())
                    .map_or(u64::MAX, |d| d.as_secs());
                let text = match mirror {
                    Some(text) => text.clone(),
                    None => match delu_doc::vfs::read_to_string(path) {
                        Ok(text) => text,
                        Err(_) => return None,
                    },
                };
                notes.push(delu_core::NoteSnapshot {
                    path: vp.clone(),
                    text,
                    modified,
                });
            }
            let plan = delu_core::plan_repairs(&notes, &snapshots);
            Some((problems, snapshots, plan))
        });
        cx.spawn(async move |this, cx| {
            let outcome = planned.await;
            let _ = this.update(cx, |this, cx| {
                this.reader.repair_in_flight = false;
                if let Some((problems, snapshots, plan)) = outcome {
                    this.reader_apply_repair(&problems, &snapshots, &plan, cx);
                }
            });
        })
        .detach();
    }

    /// Applies a finished repair plan in the bridge: log events and
    /// mirror splices only. No note file is touched (Article 7): the
    /// `delu-id:` line follows with the person's next own action in
    /// the note, through the store drain.
    pub(crate) fn reader_apply_repair(
        &mut self,
        problems: &[delu_annot::NoteId],
        snapshots: &[delu_core::LogSnapshot],
        plan: &delu_core::RepairPlan,
        cx: &mut Context<Self>,
    ) {
        let applied = match self.reader.bridge.as_mut() {
            Some(b) => {
                let n = b.apply_repair_plan(plan).unwrap_or(0);
                b.remember_unsolved(problems, snapshots, plan);
                n
            }
            None => 0,
        };
        if applied > 0 {
            self.reader_drain_id_writes();
            self.reader_refresh(cx);
        }
    }

    /// The settings a bridge receives now: what the Delu page saved. The
    /// stops in it are matched where a call would go out, never lowered here.
    fn reader_bridge_settings(&self) -> delu_ai::ReaderSettings {
        crate::settings::prefs().reader.to_settings()
    }

    /// The record of saved keys catches up with what the key store said since the last look
    /// (a request found a key gone, a refresh cleared the ChatGPT tokens, a keychain that
    /// does not exist): the one place the record is written, on the UI thread, from what
    /// `KeyState` was told. Returns whether the record changed.
    pub(crate) fn reader_settle_saved_keys(&mut self, cx: &mut Context<Self>) -> bool {
        let keys = crate::delu_settings::secrets(cx).keys().clone();
        // A hold on the key rose (a caller met a store that did not answer) or ended (a person
        // asked again, a key was saved, a sign-in landed): what shows it catches up, and the
        // graph looks again at whether its checks may go.
        if keys.take_hold_changed() {
            self.reader_refresh_stopped(cx);
            self.graph.update(cx, |g, cx| g.evaluate_checks(cx));
        }
        let changes = keys.take_changes();
        if changes.is_empty()
            || !crate::key_state::would_change(&changes, &crate::settings::prefs().reader)
        {
            return false;
        }
        self.set_pref(
            |p| {
                for change in &changes {
                    change.apply(&mut p.reader);
                }
            },
            cx,
        );
        cx.notify();
        true
    }

    /// The Delu page changed: the running session follows it (settings, cap, provider).
    pub(crate) fn reader_apply_prefs(&mut self, cx: &mut Context<Self>) {
        let prefs = crate::settings::prefs().reader;
        let settings = self.reader_bridge_settings();
        if let Some(b) = &mut self.reader.bridge {
            b.apply_settings(settings);
        }
        self.reader.spend.borrow_mut().sync_to_prefs(&prefs);
        self.reader_sync_client(cx);
        self.graph
            .update(cx, |g, cx| g.set_battery_on_ask(prefs.battery_on_ask, cx));
        self.reader_evaluate(cx);
    }

    /// The fingerprint a restored pending read must still match (provider,
    /// model, mode, consent, key): a hash, never the key itself.
    pub(crate) fn reader_stamp_now(&self, cx: &mut Context<Self>) -> String {
        let choice = crate::delu_settings::reader_choice(cx);
        let prefs = crate::settings::prefs().reader;
        let held = crate::delu_settings::consent_held(&prefs, Some(&choice));
        pending_stamp(&choice, &prefs, held)
    }

    fn reader_stamp_bridge(&mut self, cx: &mut Context<Self>) {
        let stamp = self.reader_stamp_now(cx);
        if let Some(b) = self.reader.bridge.as_mut() {
            b.set_pending_stamp(stamp);
        }
    }

    /// What the next automatic call would use, for matching stops (the
    /// effective model and the credential fingerprint, never the key).
    pub(crate) fn reader_stop_subject(&mut self, cx: &mut Context<Self>) -> delu_ai::StopSubject {
        self.reader.bridge.as_ref().map_or_else(
            || {
                let choice = crate::delu_settings::reader_choice(cx);
                delu_ai::StopSubject {
                    provider: choice.provider.kind(),
                    model: choice.model.clone(),
                    key: credential_stamp(&crate::settings::prefs().reader, &choice),
                }
            },
            super::bridge::Bridge::stop_subject,
        )
    }

    /// Shows the stop that still holds for the current choice, or none: the
    /// stop list is the only record, so a model, key or provider change is
    /// matched against it and nothing has to be cleared or lowered.
    pub(crate) fn reader_refresh_stopped(&mut self, cx: &mut Context<Self>) {
        let now = super::clock::now_ms();

        // The provider's own model list, when it answered this session: a
        // model it names again is offered again, so its gone stop ends
        // before the bar or a press reads it. No answer changes nothing.
        let ended = match self.reader_stop_subject(cx).provider {
            Some(provider) => {
                let active =
                    crate::delu_settings::effective_provider(&crate::settings::prefs().reader);
                let listed = crate::delu_settings::live_models_for(cx, active);
                match (self.reader.bridge.as_mut(), listed) {
                    (Some(b), Some(models)) => b.set_listed_models(&provider, &models),
                    _ => false,
                }
            }
            None => false,
        };
        if ended {
            let top = self.reader.top.clone();
            self.reader_persist_stops(top.as_deref(), cx);
        }
        let stop = match &self.reader.bridge {
            Some(b) => b.active_stop(now).cloned(),
            // No bridge (no note open): match the saved stops against the
            // choice itself.
            None => {
                let subject = self.reader_stop_subject(cx);
                crate::settings::prefs()
                    .reader
                    .stops
                    .iter()
                    .find(|s| s.holds(now, &subject))
                    .cloned()
            }
        };
        // The key store's refusal is the key state's hold, not an entry of the stop list: it
        // shows the same way, from the one fact every automatic caller checks.
        let shown = stop
            .as_ref()
            .and_then(|s| {
                super::state::Stopped::from_stop(s, now, super::env::tz_offset_at_ms(now))
            })
            .or_else(|| {
                let since = self.reader.key_hold.since(now)?;
                let c = self.reader.choice.as_ref()?;
                Some(super::state::Stopped::key_unreachable(
                    c.provider.name(),
                    &c.model,
                    since,
                ))
            });
        if self.reader.stopped != shown {
            self.reader.stopped = shown;
            cx.notify();
        }
        // The popover belongs to any word with a sentence (the off line, a
        // failure), not only a stop: close it only when there is nothing
        // left to say.
        if self.reader.bar_status(cx, cx.entity_id()).tip.is_empty() {
            self.reader.stopped_open = false;
        }
    }

    /// Copies the session's stops into the device-local preferences: the one
    /// record that survives a restart, pruned and capped so it stays small.
    fn reader_persist_stops(&mut self, top: Option<&str>, cx: &mut Context<Self>) {
        let Some(stops) = self.reader.bridge_for(top).map(|b| b.stops()) else {
            return;
        };
        let kept = delu_ai::retained_stops(&stops, super::clock::now_ms());
        let prefs = crate::settings::prefs().reader;
        if prefs.stops == kept {
            return;
        }
        // A model just found withdrawn: the list read before that no longer
        // answers for it (it would end the stop at once). Only a list read
        // from now on can say the model is offered again.
        for s in &kept {
            if s.reason == delu_ai::StopReason::ModelGone && !prefs.stops.contains(s) {
                crate::delu_settings::forget_listed_model(cx, &prefs, s);
            }
        }
        self.set_pref(|p| p.reader.stops = kept, cx);
    }

    /// The folders Delu skips, as the reader knows its notes. A document without a `.md`
    /// file goes by its id there, so an open one in a skipped folder is named too.
    fn reader_skipped(&self) -> Vec<String> {
        let mut folders = crate::settings::prefs().graph.ignore_folders;
        if let Some(e) = self.current_entry()
            && crate::delu_graph::prefs::in_folders(&folders, &e.meta.rel)
        {
            folders.push(reader_path(e));
        }
        folders
    }

    /// Makes the session run on the provider and model the settings name now. Cheap when nothing changed.
    pub(crate) fn reader_sync_client(&mut self, cx: &mut Context<Self>) {
        // What the key store said since the last look reaches the record first, so the choice
        // below is made from it.
        self.reader_settle_saved_keys(cx);
        let skipped = self.reader_skipped();
        if let Some(b) = self.reader.bridge.as_mut() {
            b.set_skipped_folders(skipped);
        }
        let choice = crate::delu_settings::reader_choice(cx);
        let prefs = crate::settings::prefs().reader;
        // The consent sheet's answer is part of the settings, not the client: it changes while the
        // choice stays the same.
        let held = crate::delu_settings::consent_held(&prefs, Some(&choice));
        if let Some(hold) = &self.reader.hold {
            hold.set(held);
        }
        if self.reader.consent_held != held {
            self.reader.consent_held = held;
            self.graph
                .update(cx, |g, cx| g.set_disclosure_held(held, cx));
            cx.notify();
        }
        // The stamp follows consent/mode changes even when the choice stands.
        let stamp = pending_stamp(&choice, &prefs, held);
        if let Some(b) = self.reader.bridge.as_mut() {
            b.set_pending_stamp(stamp.clone());
            // What a stop is matched against follows the choice: a changed
            // key or sign-in ends the stops raised under the old one.
            b.set_key_stamp(credential_stamp(&prefs, &choice));
        }
        // The local context cap can arrive after the client was built (the probe's
        // answer), so it follows the choice even when the client itself does not change.
        if let Some(b) = self.reader.bridge.as_mut() {
            b.set_local_context_cap(crate::delu_settings::local_context_cap(
                cx,
                &prefs,
                &choice.model,
            ));
        }
        // The spend ledger follows the provider even when the choice stands: a saved
        // local provider at launch has had no settings change to apply yet, and its
        // runs must record no dollars from the first read on.
        self.reader.spend.borrow_mut().sync_to_prefs(&prefs);
        // A saved server with no model yet (saved pick empty, no probe answer
        // this session): ask it once, so the shown default is the one used. With
        // no server saved, the ports are looked at only from the setting.
        if choice.model.is_empty() && choice.provider.is_local() && choice.local_kind.is_some() {
            self.reader_ask_saved_server(cx);
        }
        if self.reader.choice.as_ref() == Some(&choice) {
            return;
        }
        let switched = self.reader.choice.is_some();
        #[cfg(not(target_family = "wasm"))]
        let bearer: Option<provider::Bearer> = Some(std::sync::Arc::new(
            super::chatgpt::Bearer::new(crate::delu_settings::secrets(cx)),
        ));
        #[cfg(target_family = "wasm")]
        let bearer: Option<provider::Bearer> = None;
        let secrets = crate::delu_settings::secrets(cx);
        let mut built = crate::delu_egress::build(
            &choice,
            bearer.as_ref(),
            &secrets,
            crate::delu_egress::HoldFlag::new(),
        );
        // A saved pick the provider no longer lists refuses by name,
        // local or cloud (kept saved: when it comes back in the list it
        // simply works; it is never silently replaced).
        if let Some(why) = crate::delu_settings::missing_pick_line(
            choice.provider,
            &prefs.model,
            crate::delu_settings::live_models_for(cx, choice.provider).as_deref(),
        ) {
            built.refusal = Some(why);
        }
        built.hold.set(held);
        self.reader.hold = Some(built.hold.clone());
        if let Some(b) = self.reader.bridge.as_mut() {
            b.set_client(&built);
        }
        self.reader.decider = super::decide::decider(&choice, &secrets);
        if let Some(b) = self.reader.bridge.as_mut() {
            b.set_gate(
                self.reader
                    .decider
                    .as_ref()
                    .map(|d| d.gate.clone() as std::sync::Arc<dyn delu_ai::Gate>),
            );
            // A new provider must not start reading on its own (it would spend what nobody asked for).
            if switched {
                b.hold_unread();
            }
        }
        if switched {
            // The choice changed: what still holds is worked out from the
            // stops, so another provider's used-up plan says nothing here.
            self.reader_refresh_stopped(cx);
        }
        // A remembered gate refusal for this same choice silences the gate
        // again (a toggle away and back does not re-ask).
        if switched
            && crate::settings::prefs().reader.gate_refused_stamp == stamp
            && let Some(d) = self.reader.decider.as_mut()
        {
            let until = crate::settings::prefs().reader.gate_refused_until_ms;
            d.set_refused_until(until);
        }
        self.reader.key_hold = crate::key_state::KeyHold::for_choice(&secrets, &choice);
        self.graph_push_llm(
            crate::delu_graph::LlmHandle {
                key_hold: self.reader.key_hold.clone(),
                client: built.client.clone(),
                model: built.model.clone(),
                test_double: built.test_double,
                refusal: built.refusal.clone(),
                disclosure_held: self.reader.consent_held,
            },
            cx,
        );
        self.reader.llm = Some((built.client.clone(), built.model.clone()));
        self.reader.refusal = built.refusal;
        self.reader.test_double = built.test_double;
        self.reader.choice = Some(choice);
        // another provider, or none: what × hid on the list may be over
        if switched {
            self.gx_line_settle(cx);
        }
    }

    /// What the machine says right now: window focus, battery, low power.
    pub(crate) fn reader_sense(&self) -> Sensed {
        let (on_battery, low_power) = super::env::power();
        Sensed {
            focused: self.reader.window_active && super::env::page_active(),
            on_battery,
            low_power,
        }
    }

    /// Looks at the engine: starts the automatic runs that are due and every gate allows, then sets
    /// the one wake-up for the next moment something could become due. Called on edits, on the
    /// caret leaving a paragraph, on window focus and blur, power changes, settings changes, a
    /// finished run and the wake-up itself; there is no polling timer.
    pub(crate) fn reader_evaluate(&mut self, cx: &mut Context<Self>) {
        // Live similarity (slice D): arm the caret paragraph's debounced query here,
        // at the one edit-driven clock. Off, unopened and unchanged paragraphs arm
        // nothing; the run's own gates decide the rest. Local only, no model call.
        self.gx_live_arm(cx);
        // The consent sheet's held request goes first; automatic work waits for it to start.
        if self.reader.defer_auto {
            return;
        }
        self.reader_sync_due(cx);
        self.reader.wake = None;
        if self.view != crate::app::View::Doc
            || self.reader.path.is_none()
            || self.reader.bridge.is_none()
            || self.reader.read_only
            || crate::app::tab_follower()
        {
            return;
        }
        let now = super::clock::now_ms();
        // A stopped plan whose reset time passed may be tried again: the
        // next automatic run is that try, and a fresh refusal stops it anew.
        // The shown stop follows the stop list, never its own copy.
        self.reader_refresh_stopped(cx);
        let sensed = self.reader_sense();
        let prefs = crate::settings::prefs().reader;
        // Cheap: Secrets caches every keychain read (delu_settings::Cached).
        self.reader_sync_client(cx);
        use super::state::Hold;
        // No AI first: nothing else holds a reader that has none, and every surface says so.
        let held = if self.reader.refusal.is_some() {
            Hold::NoProvider
        } else if self.getting_started.open {
            Hold::Flow
        } else if !sensed.focused {
            Hold::Window
        } else if sensed.low_power == Some(true) {
            Hold::LowPower
        } else if prefs.battery_on_ask && sensed.on_battery == Some(true) {
            Hold::Battery
        } else if !self.reader.spend.borrow().allows_auto(now) {
            Hold::DailyLimit
        } else if self.reader.automatic_held(now) {
            Hold::Stopped
        } else if self.reader.consent_held {
            Hold::Consent
        } else {
            Hold::None
        };
        if self.reader.held != held {
            self.reader.held = held;
            self.reader_rest_delu(cx);
            cx.notify();
        }
        // Cache the bar's waiting words before any gate ask: a paragraph
        // finished just now already reads as waiting, not idle. Under a
        // battery hold the look hashes every pending block: skip it.
        if !matches!(held, Hold::Battery | Hold::LowPower) {
            self.reader.wake_at = self.reader.bridge.as_ref().and_then(|b| b.next_wake(now));
        }
        let gate_was = self.reader.gate_nothing;
        self.reader.gate_nothing = match (&self.reader.path, &self.reader.bridge) {
            (Some(p), Some(b)) => b
                .gate_skips(p)
                .iter()
                .any(|r| matches!(r, delu_ai::GateReason::RemoteSkip)),
            _ => false,
        };
        if held == Hold::Consent
            && !crate::delu_consent::is_open(cx, cx.entity_id())
            && crate::delu_consent::auto_allowed(cx, cx.entity_id())
            && self
                .reader
                .bridge
                .as_ref()
                .and_then(|b| b.next_wake(now))
                .is_some_and(|t| t <= now)
        {
            // The first automatic read that came due is the sheet's trigger (design §2.1); it runs
            // once after the choice. Not at launch: nothing is due before an edit.
            crate::delu_consent::request_auto(crate::delu_consent::Action::AutoRead, cx);
        }
        let mut ticked = false;
        if held == Hold::None {
            // The decision gate answers first ("speak now?"); the tick follows when it has.
            if self.reader_ask_decision(now, cx) {
                reader_dbg!("delu-reader evaluate: gate asked, returning without a wake");
                return;
            }
            let runs = self
                .reader
                .bridge
                .as_mut()
                .map(|b| b.tick_at(now, sensed.env_state()))
                .unwrap_or_default();
            ticked = true;
            for run in runs {
                self.reader_start(run, cx);
            }
        }
        // Battery / low-power holds: the cheap re-check hashes nothing, so
        // the due-time look (which hashes every pending block) is skipped
        // and the cached wake stands until the hold lifts.
        let power_held = matches!(held, Hold::Battery | Hold::LowPower);
        let next = if power_held {
            None
        } else {
            self.reader
                .bridge
                .as_ref()
                .and_then(|b| b.next_wake(super::clock::now_ms()))
        };
        // Stopped: the wake waits for the later of the pending read's due
        // time and the stop's end, never a busy recheck.
        let next = match (held, next, self.reader.stopped.as_ref().map(|s| s.until_ms)) {
            (Hold::Stopped, n, Some(u)) => Some(n.map_or(u, |t| t.max(u))),
            _ => next,
        };
        // The bar's waiting and nothing-to-ask words read this cache: the
        // engine's next wake and gate verdicts, as of this look.
        if !power_held {
            self.reader.wake_at = next;
        }
        self.reader.gate_nothing = match (&self.reader.path, &self.reader.bridge) {
            (Some(p), Some(b)) => b
                .gate_skips(p)
                .iter()
                .any(|r| matches!(r, delu_ai::GateReason::RemoteSkip)),
            _ => false,
        };
        // A fresh gate skip starts its "nothing new" seconds; a skip record
        // that merely persists does not restart them on every look.
        if self.reader.gate_nothing && !gate_was {
            self.reader.nothing_until = now + NOTHING_MS;
        }
        if self.reader.wake_at.is_some() || self.reader.gate_nothing {
            cx.notify();
        }
        let sheet_may_open = !crate::delu_consent::is_open(cx, cx.entity_id())
            && crate::delu_consent::auto_allowed(cx, cx.entity_id());
        let day_end =
            (held == Hold::DailyLimit).then(|| day_end_ms(now, super::env::tz_offset_ms()));
        let Some(delay) = wake_delay(held, next, now, ticked, sheet_may_open, day_end) else {
            reader_dbg!(
                "delu-reader evaluate: no wake (held={held:?} next={next:?} ticked={ticked})"
            );
            return;
        };
        reader_dbg!(
            "delu-reader evaluate: wake in {} ms (held={held:?} next={next:?} ticked={ticked})",
            delay.as_millis()
        );
        self.reader.wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            reader_dbg!("delu-reader wake fired after {} ms", delay.as_millis());
            let _ = this.update(cx, |w, cx| w.reader_evaluate(cx));
        }));
    }

    /// The caret moved to another paragraph: the one it left has been finished.
    fn reader_caret_moved(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.as_ref() else {
            return;
        };
        let id = ed.read(cx).core.sel.head.block.0;
        if self.reader.caret_block == Some(id) {
            return;
        }
        // Enter inside a paragraph splits it, so its old text matches no mirror block once the
        // split is synced: resolve the old paragraph's mirror index before the sync, and leave
        // by that index after it (the first half keeps the index across the split). No index
        // (the mirror lagged the typing) falls back to matching the text after the sync. A
        // stale index (the old paragraph merged away, was deleted, or its split was undone)
        // is rejected by the leave itself, on the synced mirror.
        let left_at = self.reader_left_index();
        self.reader_sync_due(cx);
        let had = self.reader.caret_block.replace(id);
        let now_text = self.reader_caret_text(cx);
        let old = std::mem::replace(&mut self.reader.caret_text, now_text);
        if had.is_some() {
            self.reader_leave_paragraph(old.clone(), left_at);
            self.reader_evaluate(cx);
            // The paragraph just left is finished: arm its live query with no pause
            // (slice D), after the evaluate above armed the new paragraph's pause.
            if let (Some(old_id), Some(path), Some(text)) = (had, self.reader.path.clone(), old)
                && let Some(ord) = self.gx_live_ordinal(old_id, cx)
            {
                let now = super::clock::now_ms();
                self.gx_live_arm_finished(now, &path, ord, &text, cx);
            }
        }
    }

    /// The caret paragraph's mirror index as it stands now, before a pending edit is synced
    /// (see `reader_caret_moved`). Resolving it parses the mirror note, so callers do it only
    /// when a leave is actually about to happen.
    fn reader_left_index(&self) -> Option<usize> {
        let old = self.reader.caret_text.as_deref()?;
        let path = self.reader.path.as_deref()?;
        self.reader.bridge.as_ref()?.block_index_of(path, old)
    }

    /// Tells the engine that the paragraph with text `old` was left (caret moved on, or the window lost focus).
    /// `at` is the paragraph's mirror index resolved before a pending edit was synced (see
    /// `reader_caret_moved`); `Bridge::leave` validates it against the synced mirror (a stale
    /// index falls back to matching the text, then to no read).
    fn reader_leave_paragraph(&mut self, old: Option<String>, at: Option<usize>) {
        if let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) {
            let _ = b.leave(&path, at, old.as_deref());
        }
    }

    /// Focus, blur, visibility or charging changed (web DOM events, window activation): a blur
    /// finishes the paragraph, then the gates are looked at again.
    pub(crate) fn reader_env_changed(&mut self, cx: &mut Context<Self>) {
        // A window coming forward is when a connection may have changed where nothing says so.
        self.similar_drive(false, cx);
        // Focus cannot change during the sync below, so read it first and resolve the index
        // (a whole-note parse) only when leaving: a focus or charging event parses nothing.
        let focused = self.reader_sense().focused;
        let left_at = if focused {
            None
        } else {
            self.reader_left_index()
        };
        self.reader_sync_due(cx);
        if !focused {
            self.reader_leave_paragraph(self.reader.caret_text.clone(), left_at);
        }
        self.graph_push_env(cx);
        self.reader_evaluate(cx);
    }

    /// The margin view for the open editor, the reply field's events and the timer (once).
    fn reader_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ed), true) = (self.editor.clone(), self.reader.path.is_some()) else {
            return;
        };
        let ws = cx.entity().downgrade();
        let reserve = self.reader.reserve.clone();
        ed.update(cx, |e, _| e.margin.reserve = reserve);
        self.reader.margin = Some(cx.new(|cx| {
            // the margin follows the text, the selection and the scroll, not the caret's blink
            let mut last = None;
            let mut last_bounds = 0;
            cx.observe(&ed, move |_, ed, cx| {
                let key = ed.read(cx).follow_key();
                // Rows a held drag shifts move the cards without moving the key.
                let bounds = super::margin::bounds_signature(ed.read(cx));
                if last.replace(key) != Some(key) || last_bounds != bounds {
                    cx.notify();
                }
                last_bounds = bounds;
            })
            .detach();
            super::margin::MarginView::new(ws, ed.clone())
        }));
        if self.reader.subs.is_empty() {
            let field = self.reader.reply_field.clone();
            let note = self.reader.note_field.clone();
            for held in [&note, &field] {
                let handle = held.focus_handle(cx);
                self.reader
                    .subs
                    .push(cx.on_focus(&handle, window, |_, window, cx| {
                        // told during a draw, which would not draw the change
                        cx.defer_in(window, |w, _, cx| w.reader_note_to_caret(cx));
                    }));
            }
            self.reader.subs.push(cx.subscribe_in(
                &note,
                window,
                |w, _, ev: &crate::input::TextFieldEvent, window, cx| match ev {
                    crate::input::TextFieldEvent::Submit => {
                        // Only a saved note hands the keys back to the note:
                        // a failed save keeps the field open, its words in
                        // it and the keys in it (the card says so, and
                        // Return there tries again).
                        if w.reader_note_submit(cx) {
                            w.reader_focus_editor(window, cx);
                        }
                    }
                    crate::input::TextFieldEvent::Cancel => {
                        w.reader_note_cancel(cx);
                        w.reader_focus_editor(window, cx);
                    }
                    // a comment not yet sent is its draft as it is typed, as a reply is
                    crate::input::TextFieldEvent::Changed
                        if w.reader.editing.as_deref().is_some_and(own::is_draft_id) =>
                    {
                        w.reader_draft_typed(cx)
                    }
                    _ => {}
                },
            ));
            self.reader.subs.push(cx.subscribe_in(
                &field,
                window,
                |w, _, ev: &crate::input::TextFieldEvent, window, cx| match ev {
                    crate::input::TextFieldEvent::Submit => w.reader_submit_reply(cx),
                    crate::input::TextFieldEvent::Changed => w.reader_draft_typed(cx),
                    crate::input::TextFieldEvent::Cancel => {
                        // Esc is the author's own discard: the draft goes too.
                        if let Some(id) = w.reader.replying.take() {
                            w.reader.drafts.remove(&id);
                            w.reader_keep_drafts(cx);
                        }
                        // the field goes, its card stays open: the keys are the card's again
                        window.focus(&w.reader.focus, cx);
                        w.reader_refresh(cx);
                        // focus mode draws no card once its reply field is gone
                        w.reader_hand_back_keys(window, cx);
                    }
                    _ => {}
                },
            ));
        }
        // The caret leaving a paragraph (the editor notifies on every selection change).
        self.reader.caret_sub = Some(cx.observe(&ed, |w, _, cx| w.reader_caret_moved(cx)));
        if self.reader.window_sub.is_none() {
            self.reader.window_sub = Some(cx.observe_window_activation(window, |w, window, cx| {
                w.reader.window_active = window.is_window_active();
                w.reader_env_changed(cx);
            }));
        }
    }

    /// The editor changed. O(the edit): the remembered text of the caret's block is refreshed now and the
    /// mirror (which writes the whole note out and matches its blocks) follows after a pause in typing, or
    /// at once when something needs it (`reader_sync_due`). Never starts a run itself.
    pub(crate) fn reader_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // also what comes from a soft keyboard, which presses no key
        crate::delu_graph::still::touched(cx);
        // Live similarity (owner, CPU first): typing resumed drops any pending
        // pause-armed query and its wake; the settle after this edit re-arms.
        self.gx_live_typing_resumed();
        if self.reader.path.is_none() || self.reader.bridge.is_none() {
            return;
        }
        // Enter splits the paragraph and the caret lands in the new block before the caret observer
        // runs: keep the text of the block the caret just left, or the paragraph just finished is
        // never reported as left and never read.
        let in_block = self
            .editor
            .as_ref()
            .map(|e| e.read(cx).core.sel.head.block.0);
        if keeps_caret_text(self.reader.caret_block, in_block) {
            self.reader.caret_text = self.reader_caret_text(cx);
        }
        self.reader.sync_due = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SYNC_PAUSE).await;
            let _ = this.update(cx, |w, cx| w.reader_sync_due(cx));
        }));
    }

    /// Brings the mirror up to date if an edit is waiting for it: the margin, the engine and the
    /// anchors then see the text on screen. Does nothing when none is.
    pub(crate) fn reader_sync_due(&mut self, cx: &mut Context<Self>) {
        if self.reader.sync_due.take().is_some() {
            self.reader_sync_edit(cx);
        }
    }

    /// Mirrors the text and tells the reader (the work of one edit, once typing paused).
    fn reader_sync_edit(&mut self, cx: &mut Context<Self>) {
        let Some((path, md)) = self.reader_note(cx) else {
            return;
        };
        if !self.reader_follow_rename(&path) {
            return;
        }
        let restore = self
            .reader
            .move_history
            .iter()
            .rposition(|(old_md, _)| old_md == &md)
            .map(|i| self.reader.move_history.remove(i));
        if let Some((_, marks)) = restore {
            self.reader_restore_move(&path, &marks);
        }
        let moved = self.reader.pending_move.is_some();
        let mut updates = self
            .reader
            .pending_move
            .as_ref()
            .map(|m| m.remapped.clone())
            .unwrap_or_default();
        if moved {
            let annotations = self
                .reader
                .bridge
                .as_ref()
                .map(|b| b.annotations(&path))
                .unwrap_or_default();
            for a in annotations {
                let id = a.id.to_string();
                if updates.iter().any(|(seen, _, _, _)| *seen == id) {
                    continue;
                }
                if let Some((before, after)) =
                    moved_context(&md, &a.anchor.exact, &a.anchor.prefix, &a.anchor.suffix)
                {
                    updates.push((id, a.anchor.exact.clone(), before, after));
                }
            }
        }
        let changed = self
            .reader
            .bridge
            .as_mut()
            .map(|b| b.sync_note_with_map(&path, &md, &updates));
        match changed {
            Some(Ok(true)) => {
                self.reader.comments_trouble = CommentsTrouble::None;
                // A failure stays on the line through later edits; only a
                // hint (or nothing) clears here.
                if let Some(key) = self.reader.note_key().map(str::to_owned) {
                    self.reader.clear_hint_at(&key);
                }
                self.reader.nothing_until = 0;
                self.reader_follow_move();
                self.reader_refresh(cx);
                self.reader_evaluate(cx);
            }
            Some(Err(e)) => {
                self.reader_comments_failed(CommentsTrouble::NotSaved, e.friendly(), cx)
            }
            Some(Ok(false)) => {
                // The mirror already held this text and the bridge landed the
                // work a past failure left pending (it errors if it could
                // not), so the line can go.
                self.reader.comments_trouble = CommentsTrouble::None;
                // The mirror already held this text, but the sync's repair
                // pass may have changed annotation states, and the panel
                // classification follows the editor text at every refresh:
                // refresh here too, so a lost quote is listed on this sync
                // instead of waiting for the next trigger (a save or a
                // reopen).
                self.reader_refresh(cx);
            }
            _ => {}
        }
    }
    /// After the mirror has the dropped text, put every quote that sat on the
    /// moved run onto the same words at their new place. The snapshot was
    /// taken before the mirror's own re-anchor could shift a quote by a byte.
    /// Keep it for one undo: when the old note text comes back, so do the marks.
    fn reader_follow_move(&mut self) {
        let Some(moved) = self.reader.pending_move.take() else {
            return;
        };
        let Some(path) = self.reader.path.clone() else {
            return;
        };
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        if moved.remapped.is_empty() {
            let Some(carried_text) = moved.new.get(moved.carried.clone()) else {
                return;
            };
            let (before, after) = (
                moved.new[..moved.carried.start].to_owned(),
                moved.new[moved.carried.end..].to_owned(),
            );
            for (id, _, _, _) in &moved.marks {
                let id = AnnotationId::new(id.as_str());
                let _ = b.reattach(&path, &id, carried_text, &before, &after);
            }
        }
        if !moved.marks.is_empty() && !moved.old_md.is_empty() {
            self.reader.move_history.push((moved.old_md, moved.marks));
            if self.reader.move_history.len() > 8 {
                self.reader.move_history.remove(0);
            }
        }
    }
    /// The old text is back: put each saved quote back on its old words.
    fn reader_restore_move(&mut self, path: &str, marks: &[(String, String, String, String)]) {
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        for (id, quote, before, after) in marks {
            let id = AnnotationId::new(id.as_str());
            let _ = b.reattach(path, &id, quote, before, after);
        }
    }

    /// The rows changed (a rename, a move, its Undo, a new listing): where the open note is now,
    /// from the one owner, the entry list. The mirror follows at once, not at the next typing
    /// pause, so comments and Connections are asked for under the path the note has. In another
    /// main folder it is another library's note, which [`Self::reader_open`] takes over.
    pub(crate) fn reader_follow_place(&mut self) {
        if self.reader.doc.is_none() || self.reader.doc != self.current {
            return;
        }
        let Some(e) = self.current_entry() else {
            return;
        };
        if self.reader.top.as_ref() == Some(&e.top) {
            let path = reader_path(e);
            self.reader_follow_rename(&path);
        } else {
            self.reader.changed_library = true;
        }
    }

    /// The open note is the one the reader has, under `path` now. The file is named after the
    /// title, so a title edit (a paragraph merged into the title, and its undo) moves the file when
    /// it is saved, between two edits: the mirror's copy moves with it, keeping its anchors.
    /// False when `path` is another note's.
    fn reader_follow_rename(&mut self, path: &str) -> bool {
        let Some(old) = self.reader.path.clone() else {
            return false;
        };
        if old == path {
            return true;
        }
        if self.reader.doc.is_none() || self.reader.doc != self.current {
            return false;
        }
        // Only the open note is listed under `path`, so what the mirror still holds there is of a
        // note since deleted or renamed away, and makes way.
        let listed_elsewhere = self
            .entries
            .iter()
            .filter(|e| self.reader.top.as_ref() == Some(&e.top))
            .any(|e| Some(&e.id) != self.current.as_ref() && reader_path(e) == path);
        let Some(b) = self.reader.bridge.as_mut() else {
            return false;
        };
        let moved = b.rename(&old, path).is_ok()
            || (!listed_elsewhere && b.release_path(path).is_ok() && b.rename(&old, path).is_ok());
        if moved {
            self.reader.path = Some(path.to_owned());
        }
        moved
    }

    fn reader_caret_text(&self, cx: &gpui::App) -> Option<String> {
        let ed = self.editor.as_ref()?.read(cx);
        let id = ed.core.sel.head.block;
        let mut out = None;
        ed.core.doc.for_each_block(|b| {
            if b.id == id {
                out = Some(b.text.plain_text())
            }
        });
        out
    }

    /// The editor's blocks in document order: (id, plain text, raw text).
    fn reader_editor_blocks(&self, cx: &gpui::App) -> Vec<(u64, String, String)> {
        let Some(ed) = self.editor.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        ed.read(cx).core.doc.for_each_block(|b| {
            out.push((b.id.0, b.text.plain_text(), b.text.text.clone()));
        });
        out
    }

    /// The blocks a scoped check reads, as (plain text, inside-of-it) windows for
    /// `Bridge::check_scoped`, and the kind they came from. `kind` is the caller's
    /// explicit scope: whole note for Check me, selection or from-the-caret for the
    /// palette's scoped commands. A selection with nothing selected falls back to
    /// from-the-caret, then the whole note.
    fn reader_scope_windows(
        &self,
        cx: &gpui::App,
        kind: CheckKind,
    ) -> (CheckKind, Option<Vec<(String, Option<String>)>>) {
        let blocks = self.reader_editor_blocks(cx);
        if blocks.is_empty() {
            return (CheckKind::Whole, None);
        }
        let mut kind = kind;
        let mut windows = None;
        if kind == CheckKind::Selection {
            windows = self.reader_selection_windows(cx, &blocks);
            if windows.is_none() {
                kind = CheckKind::FromHere;
            }
        }
        if kind == CheckKind::FromHere {
            windows = self.reader_from_here_windows(cx, &blocks);
            if windows.is_none() {
                kind = CheckKind::Whole;
            }
        }
        if kind == CheckKind::Whole {
            windows = None;
        }
        (kind, windows)
    }

    /// Selection windows: whole blocks for a block/cell selection, the selected text
    /// itself inside each touched block otherwise.
    fn reader_selection_windows(
        &self,
        cx: &gpui::App,
        blocks: &[(u64, String, String)],
    ) -> Option<Vec<(String, Option<String>)>> {
        let ed = self.editor.as_ref()?;
        let whole_between = |a: u64, b: u64| {
            let lo = blocks.iter().position(|x| x.0 == a)?;
            let hi = blocks.iter().position(|x| x.0 == b)?;
            let (lo, hi) = (lo.min(hi), lo.max(hi));
            Some(
                blocks[lo..=hi]
                    .iter()
                    .map(|x| (x.1.clone(), None))
                    .collect::<Vec<_>>(),
            )
        };
        let (block_sel, cell_sel) = {
            let e = ed.read(cx);
            (e.core.block_sel, e.core.cell_sel.is_some())
        };
        if let Some(bs) = block_sel {
            return whole_between(bs.anchor.0, bs.head.0);
        }
        if cell_sel {
            let e = ed.read(cx);
            let (s, t) = e.core.ordered();
            return whole_between(s.block.0, t.block.0);
        }
        let spans = self.reader_selection(cx);
        let mut out = Vec::new();
        for (id, range, raw) in spans {
            let Some(block) = blocks.iter().find(|x| x.0 == id) else {
                continue;
            };
            let inside = raw.get(range)?;
            if inside.trim().is_empty() {
                continue;
            }
            out.push((block.1.clone(), Some(inside.to_owned())));
        }
        (!out.is_empty()).then_some(out)
    }

    /// From-the-caret windows: the caret block from the caret on, then whole blocks.
    fn reader_from_here_windows(
        &self,
        cx: &gpui::App,
        blocks: &[(u64, String, String)],
    ) -> Option<Vec<(String, Option<String>)>> {
        let ed = self.editor.as_ref()?;
        let head = ed.read(cx).core.sel.head;
        let at = blocks.iter().position(|x| x.0 == head.block.0)?;
        let raw = &blocks[at].2;
        let mut off = head.offset.min(raw.len());
        while !raw.is_char_boundary(off) {
            off -= 1;
        }
        let inside = raw[off..].trim_start();
        let mut out = Vec::new();
        let mut rest = at + 1;
        if !inside.is_empty() {
            out.push((blocks[at].1.clone(), Some(inside.to_owned())));
        } else {
            rest = at + 1;
        }
        for b in &blocks[rest..] {
            out.push((b.1.clone(), None));
        }
        (!out.is_empty()).then_some(out)
    }

    /// Esc while this note's Check me run is out: stops it, as the button does. False when the open
    /// note has no run (another note's check is not Esc's to stop).
    pub(crate) fn reader_stop_run(&mut self) -> bool {
        let Some(run) = self.reader.run_mut() else {
            return false;
        };
        match run.cancel.take() {
            Some(stop) => {
                run.stopped_by_author = true;
                let _ = stop.send(());
                true
            }
            None => false,
        }
    }

    /// The status window's Stop: stops whatever answer is on its way for the open
    /// note -- the read, the reply to Argue back, or the press still waiting on its
    /// fresh look at the local server (the moment before a read starts). False when
    /// there is nothing that a press could stop.
    pub(crate) fn reader_stop_anything(&mut self, cx: &mut Context<Self>) -> bool {
        if self.reader_stop_run() {
            return true;
        }
        if self.reader_cancel_pending_press(cx) {
            return true;
        }
        self.reader_cancel_reply(cx)
    }

    /// Drops the Check me press waiting on the local server's fresh look: the look
    /// may still land, but it resumes nothing. False when no press of this
    /// window's is waiting.
    fn reader_cancel_pending_press(&mut self, cx: &mut Context<Self>) -> bool {
        if !cx.has_global::<crate::delu_settings::ReaderUi>() {
            return false;
        }
        let mine = cx
            .global::<crate::delu_settings::ReaderUi>()
            .press_recheck
            .as_ref()
            .is_some_and(|p| {
                p.window.upgrade().map(|w| w.entity_id()) == Some(cx.entity_id())
                    && self.reader.note_key() == Some(p.note_key.as_str())
            });
        if !mine {
            return false;
        }
        let dropped = cx
            .global_mut::<crate::delu_settings::ReaderUi>()
            .press_recheck
            .take();
        if dropped.is_some() {
            cx.notify();
        }
        dropped.is_some()
    }

    /// Stops every Argue back answer on the open note: Stop names them as one,
    /// so it takes them all. Their model calls are dropped and the reply count
    /// ends now; the author's own words are already in the thread and stay, and
    /// an answer that lands later is neither stored nor shown. False when none
    /// is out.
    fn reader_cancel_reply(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.reader.note_key().map(str::to_owned) else {
            return false;
        };
        if !self.reader.stop_replies(&key) {
            return false;
        }
        self.reader_refresh(cx);
        true
    }

    /// ⌘↵ and the Check me button: the whole note, always (BRIEF §5.2 lists it apart
    /// from "select text and ask"). The palette's scoped commands are the explicit
    /// choices; a leftover selection never narrows Check me, and its label never
    /// changes (the mockup's top bar is a fixed-width "Check me").
    pub(crate) fn reader_check_me(&mut self, cx: &mut Context<Self>) {
        self.reader_check_from(0, CheckKind::Whole, cx)
    }

    /// The palette's "Check selection": only the selected text (from-the-caret when
    /// nothing is selected).
    pub(crate) fn reader_check_selection(&mut self, cx: &mut Context<Self>) {
        self.reader_check_from(0, CheckKind::Selection, cx)
    }

    /// The palette's "Check from cursor to end".
    pub(crate) fn reader_check_from_here(&mut self, cx: &mut Context<Self>) {
        self.reader_check_from(0, CheckKind::FromHere, cx)
    }

    /// An explicit save landed (⌘S, `EditorEvent::Save`): when "Also check on manual saves"
    /// is on, read the note's dirty blocks now (F10). No other save reaches here:
    /// autosaves, sync flushes, note switches and quit never wake the reader.
    pub(crate) fn reader_after_save(&mut self, cx: &mut Context<Self>) {
        if self.preview.is_some()
            || self.view != crate::app::View::Doc
            || self.reader.path.is_none()
            || self.reader.bridge.is_none()
            || self.reader.read_only
            || self.reader.refusal.is_some()
            || !self
                .reader
                .spend
                .borrow()
                .allows_auto(super::clock::now_ms())
        {
            return;
        }
        if let Some(id) = self.current.as_deref()
            && self.open_refused_file(id).is_some()
        {
            return;
        }
        self.reader_sync_client(cx);
        // A note in a folder Delu skips asks for nothing by itself, the sheet included.
        if let Some(path) = self.reader.path.as_deref()
            && self.reader.bridge.as_ref().is_some_and(|b| b.skips(path))
        {
            return;
        }
        // H1: the on-save path is automatic — a used-up plan stops it too
        // (Check me, in `reader_check_from`, is the only exception).
        if self.reader.automatic_held(super::clock::now_ms()) {
            return;
        }
        if self.reader.consent_held {
            if crate::delu_consent::auto_allowed(cx, cx.entity_id()) {
                crate::delu_consent::request_auto(crate::delu_consent::Action::AutoRead, cx);
            }
            return;
        }
        self.reader_sync_now(cx);
        let Some(path) = self.reader.path.clone() else {
            return;
        };
        let env = self.reader_sense().env_state();
        let run = self
            .reader
            .bridge
            .as_mut()
            .and_then(|b| b.saved(&path, env).ok().flatten());
        if let Some(run) = run {
            self.reader_start(run, cx);
        }
    }

    /// Says why a press sent nothing, in one place only: on the note's line
    /// when the comments column stands beside the text where it can be
    /// read, else as a lingering toast. Never both at once.
    fn say_press_reason(&mut self, key: &str, why: String, failed: bool, cx: &mut Context<Self>) {
        if crate::delu_mobile::metrics::beside() {
            if failed {
                self.reader_trouble_at(key, why, cx);
            } else {
                self.reader.set_line_at(key, Some(why));
            }
        } else {
            self.reader_press_said(why, failed, cx);
        }
    }

    /// A press that sent nothing, said out loud: a lingering toast in every
    /// width (the note line alone was missed when the bar folded its words).
    fn reader_press_said(&mut self, why: String, failed: bool, cx: &mut Context<Self>) {
        log::warn!("reader: press sent nothing: {why}");
        let mut toast = crate::design::Toast::new(
            if failed {
                crate::ui::ToastKind::Error
            } else {
                crate::ui::ToastKind::Info
            },
            why,
        )
        .lingering();
        if failed {
            toast = toast.worried();
        }
        self.show_toast_with(toast, cx);
    }

    /// The chosen provider cannot run (no provider connected, no key, not signed in): Delu was
    /// asked and could not. The refusal also comes as a toast whose button opens Settings at
    /// the key field (the key is typed there, never read here). Check me and Argue back both
    /// say it this way.
    fn reader_refusal(&mut self, why: &str, cx: &mut Context<Self>) {
        log::warn!("reader: press refused: {why}");
        let wants_key = why.contains("key");
        let ws = cx.entity().downgrade();
        let toast = crate::design::Toast::new(crate::ui::ToastKind::Error, why.to_owned())
            .worried()
            .action(
                if wants_key {
                    "Add key"
                } else if why == crate::delu_egress::CONNECT_AI {
                    "Set up"
                } else {
                    "Open settings"
                },
                move |window, cx| {
                    let _ = ws.update(cx, |w, cx| w.open_reader_settings(wants_key, window, cx));
                },
            );
        // Nothing was sent, so no read failed: the toast says it. A saved model the server no
        // longer lists is also named on the note's line.
        if self.reader_missing_model(cx, why)
            && let Some(key) = self.reader.note_key().map(str::to_owned)
        {
            self.reader.set_line_at(&key, Some(why.to_owned()));
        }
        self.show_toast_with(toast, cx);
        cx.notify();
    }

    /// Whether `why` is the missing-saved-model refusal for the choice in
    /// use right now (its text names the saved pick the live list lacks).
    fn reader_missing_model(&self, cx: &mut Context<Self>, why: &str) -> bool {
        let prefs = crate::settings::prefs().reader;
        let active = crate::delu_settings::effective_provider(&prefs);
        active.is_local()
            && crate::delu_settings::missing_saved_model(
                &prefs.model,
                crate::delu_settings::live_models_for(cx, active).as_deref(),
            )
            .as_deref()
                == Some(why)
    }

    /// At a press refused for a saved model missing from the last answered
    /// list: ask the server once (the shared short probe) before refusing.
    /// The look's completion resumes this press (`reader_after_models_looked`);
    /// found in the same press runs the check, still missing refuses. One
    /// look per press, never polling. A press still waiting past the
    /// probe's time limit starts anew instead of waiting forever. True
    /// when the press now waits (the bar shows its busy word meanwhile).
    fn reader_missing_recheck(
        &mut self,
        why: &str,
        kind: CheckKind,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.reader_missing_model(cx, why) || !cx.has_global::<crate::delu_settings::ReaderUi>()
        {
            return false;
        }
        let prefs = crate::settings::prefs().reader;
        if crate::delu_settings::Provider::OnThisComputer.saved_custom_refused(&prefs) {
            return false;
        }
        let now = super::clock::now_ms();
        let mut expired = false;
        {
            let ui = cx.global::<crate::delu_settings::ReaderUi>();
            if let Some(p) = &ui.press_recheck {
                if p.note_key == key
                    && now.saturating_sub(p.started_ms)
                        <= crate::delu_settings::PRESS_RECHECK_LIMIT_MS
                {
                    return true;
                }
                expired = p.note_key == key;
            }
        }
        // Ask first (beginning the look when none is out; a fresh one when
        // the waiting press expired), then remember the generation that
        // will answer this press.
        self.reader_probe_saved_server(expired, cx);
        let active = crate::delu_settings::effective_provider(&prefs);
        let probe_gen = cx
            .global::<crate::delu_settings::ReaderUi>()
            .local_probe_gen;
        cx.global_mut::<crate::delu_settings::ReaderUi>()
            .press_recheck = Some(crate::delu_settings::PressRecheck {
            kind,
            probe_gen,
            started_ms: now,
            note_key: key.to_owned(),
            top: self.reader.top.clone(),
            provider: active,
            window: cx.entity().downgrade(),
        });
        // The busy word is derived from the press, so this window redraws
        // when the press runs out of its limit even if no look ever lands.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(
                    crate::delu_settings::PRESS_RECHECK_LIMIT_MS,
                ))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        true
    }

    /// A fresh look at the local server landed (probe or fetch completion):
    /// a press waiting on it resumes here, once. Its choice is rebuilt from
    /// the new list, then the press itself runs (found) or refuses (missing).
    pub(crate) fn reader_after_models_looked(&mut self, cx: &mut Context<Self>) {
        if !cx.has_global::<crate::delu_settings::ReaderUi>() {
            return;
        }
        let Some(pending) = cx
            .global_mut::<crate::delu_settings::ReaderUi>()
            .press_recheck
            .take()
        else {
            return;
        };
        // The look landed in another window: the press resumes in its own
        // window, or drops there with it.
        if pending.window.upgrade().map(|w| w.entity_id()) != Some(cx.entity_id()) {
            if let Some(owner) = pending.window.upgrade() {
                cx.global_mut::<crate::delu_settings::ReaderUi>()
                    .press_recheck = Some(pending);
                owner.update(cx, |w, cx| w.reader_after_models_looked(cx));
            }
            return;
        }
        // The provider or the note changed while the look was out: this
        // press answers none of it. Dropped, never checked elsewhere.
        let prefs_now = crate::settings::prefs().reader;
        if crate::delu_settings::effective_provider(&prefs_now) != pending.provider
            || self.reader.note_key() != Some(pending.note_key.as_str())
            || self.reader.top != pending.top
        {
            cx.notify();
            return;
        }
        let kind = pending.kind;
        self.reader_sync_client(cx);
        // The choice can stand while its refusal goes stale (the list moved
        // under it): when the saved pick is listed again, the refusal is
        // recomputed away here instead of waiting for a rebuild.
        let prefs = crate::settings::prefs().reader;
        let active = crate::delu_settings::effective_provider(&prefs);
        let found_again = active.is_local()
            && !prefs.model.is_empty()
            && crate::delu_settings::live_models_for(cx, active)
                .is_some_and(|live| live.iter().any(|m| m == &prefs.model));
        if found_again
            && self.reader.choice.as_ref() == Some(&crate::delu_settings::reader_choice(cx))
        {
            self.reader.refusal = None;
        }
        self.reader_check_from_inner(0, kind, true, cx);
    }

    /// The same, with how many times this intent has already been resumed: a person's own press
    /// is 0 (it may be resumed once), the resumed send is 1 (another re-entry starts nothing).
    fn reader_check_from(&mut self, resumes: u8, kind: CheckKind, cx: &mut Context<Self>) {
        self.reader_check_from_inner(resumes, kind, false, cx);
    }

    /// `rechecked` marks the press resumed after its one fresh look at the
    /// local server: a still-missing model refuses here, never looking again.
    fn reader_check_from_inner(
        &mut self,
        resumes: u8,
        kind: CheckKind,
        rechecked: bool,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.reader.path.is_none() {
            self.reader_press_off(cx);
            return;
        }
        // A run is out on this note: the button again stops it (long work is cancellable, Article 4).
        if self.reader_stop_run() {
            return;
        }
        let Some(key) = self.reader.note_key().map(str::to_owned) else {
            self.reader_press_off(cx);
            return;
        };
        // Three notes at most are read at once. A fourth press says so and stops nothing.
        if !self.reader.note_active(&key) && self.reader.active_notes() >= MAX_RUNS {
            let busy = delu_reader::ReaderError::Engine(delu_ai::EngineError::Busy).friendly();
            self.say_press_reason(&key, busy, false, cx);
            cx.notify();
            return;
        }
        // the press is answered on this frame: the pear button and Delu hop (design/motion.md, "Check me")
        self.shell.check_at.set(Some(crate::clock::now()));
        crate::delu_face::play(crate::delu_face::Moment::Hop, cx);
        // A vault a newer Delupad changed: read it, write nothing; the status line says why.
        if self.reader.read_only {
            self.say_press_reason(&key, delu_annot::UPDATE_NOTICE.to_owned(), true, cx);
            cx.notify();
            return;
        }
        // Make sure the mirror holds what is on screen right now.
        self.reader_sync_now(cx);
        let Some(path) = self.reader.path.clone() else {
            self.reader_press_off(cx);
            return;
        };
        self.reader_sync_client(cx);
        if crate::delu_consent::request(crate::delu_consent::Action::CheckMe, cx) {
            cx.notify();
            return;
        }
        if let Some(why) = self.reader.refusal.clone() {
            if !rechecked && self.reader_missing_recheck(&why, kind, &key, cx) {
                cx.notify();
                return;
            }
            self.reader_refusal(&why, cx);
            return;
        }
        let (_, windows) = self.reader_scope_windows(cx, kind);
        let run = self.reader.bridge.as_mut().map(|b| match windows.as_ref() {
            Some(w) => b.check_scoped(&path, w),
            None => b.check_me(&path),
        });
        self.reader_drain_reservations();
        match run {
            Some(Ok(run)) => {
                self.reader.set_line_at(&key, None);
                // The App can be torn down before the reply lands (Android destroys the Activity
                // and the next App runs in the same process); the next App resumes it once.
                if resume_on_open()
                    && !self.reader.consent_held
                    && let Some(path) = self.reader.path.as_deref()
                {
                    let check = CheckKey {
                        top: self.reader.top.clone(),
                        note: key.clone(),
                    };
                    remember_interrupted(
                        check,
                        path,
                        super::clock::now_ms(),
                        resumes,
                        self.reader.app_alive.clone(),
                    );
                }
                self.reader_start(run, cx)
            }
            // Every kind off: the press sends nothing (the engine refuses,
            // cloud and local alike). The off word is computed from the
            // settings, and its sentence opens at once: never a failure
            // header, and never a tap that does nothing.
            Some(Err(e))
                if matches!(
                    &e,
                    super::bridge::BridgeError::Reader(
                        delu_reader::ReaderError::NoKinds
                            | delu_reader::ReaderError::Engine(delu_ai::EngineError::NoKinds)
                    )
                ) =>
            {
                // In Compact the sentence rides at the top of the comments
                // sheet: open that, never a flag nothing draws.
                if self.layout_seen == crate::delu_mobile::Layout::Compact {
                    if self.reader.selected.is_none() {
                        self.reader.sheet_alone = true;
                    }
                } else {
                    self.reader.stopped_open = true;
                }
                cx.notify();
            }
            // A gone model: the press sends nothing, and the window shows
            // again (the stopped popover with Change model), instead of a
            // call that can never succeed.
            Some(Err(e))
                if matches!(
                    &e,
                    super::bridge::BridgeError::Reader(delu_reader::ReaderError::Llm(
                        delu_ai::LlmError::ModelGone { .. }
                    ))
                ) =>
            {
                // The stop is already in the session and the preferences:
                // show what still holds for this choice, and open it.
                self.reader_refresh_stopped(cx);
                // In Compact the sentence rides at the top of the comments
                // sheet: open that, never a flag nothing draws.
                if self.layout_seen == crate::delu_mobile::Layout::Compact {
                    if self.reader.selected.is_none() {
                        self.reader.sheet_alone = true;
                    }
                } else {
                    self.reader.stopped_open = true;
                }
                cx.notify();
            }
            // "not now" is said plainly; anything else is a failure, and Delu looks worried.
            // Every press that sends nothing says so on screen too, in every
            // width and long enough to read: lines alone were missed.
            Some(Err(e)) if e.is_not_now() => {
                let why = self.reader_friendly(&e);
                self.say_press_reason(&key, why, false, cx);
                cx.notify();
            }
            Some(Err(e)) => {
                if let super::bridge::BridgeError::Reader(delu_reader::ReaderError::Llm(le)) = &e {
                    self.reader_note_model_refused(le, cx);
                }
                let why = self.reader_friendly(&e);
                self.say_press_reason(&key, why, true, cx);
                cx.notify();
            }
            None => {
                // No bridge: the folder's own Delu files would not open (logged then).
                self.say_press_reason(
                    &key,
                    "Delu could not start for this folder.".into(),
                    true,
                    cx,
                );
                cx.notify();
            }
        }
        // Every press path repaints by itself: a line set here must be
        // drawn now, not on the next mouse move.
        cx.notify();
    }

    /// Repaints once when the "nothing to ask" seconds run out, so the
    /// word leaves the bar by itself instead of on the next interaction.
    fn reader_schedule_nothing_repaint(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(
                    super::state::NOTHING_MS + 75,
                ))
                .await;
            let _ = this.update(cx, |_w, cx| cx.notify());
        })
        .detach();
    }

    /// After the app starts again in the same process (Android destroyed the Activity and kept
    /// the process), or when a note with a check left by a dead App is opened again: send that
    /// note's Check me once more, when it is recent, not already resumed, and the App that started
    /// it is gone. Opening another note leaves this note's marker alone, and a note already reading
    /// is not resumed. Desktop and the web never resume on open (see `resume_on_open`).
    pub(crate) fn reader_resume_interrupted(&mut self, cx: &mut Context<Self>) {
        if !resume_on_open() {
            return;
        }
        let Some(note) = self.reader.note_key().map(str::to_owned) else {
            return;
        };
        // The run is here and being watched: nothing to resume, and the marker stays for an App
        // torn down while it runs.
        if self.reader.reading() {
            return;
        }
        let key = CheckKey {
            top: self.reader.top.clone(),
            note,
        };
        let now = super::clock::now_ms();
        if take_resume(&key, now).is_none() {
            return;
        }
        // No path in the log line (X05-04): a folder or note name can say what the note is about.
        log::info!("reader: resumed the check the last app left");
        self.reader_check_from(Interrupted::MAX_RESUMES, CheckKind::Whole, cx);
    }

    /// Sends a run to the model without holding the bridge, then applies the reply. On desktop the
    /// call waits on a background thread (the first real call also starts the JS engine).
    pub(crate) fn reader_start(&mut self, run: delu_reader::PendingRun, cx: &mut Context<Self>) {
        reader_dbg!(
            "delu-reader run start manual={} blocks={}",
            run.plan().manual,
            run.plan()
                .blocks
                .iter()
                .map(|b| b.block_id.as_str().to_owned())
                .collect::<Vec<_>>()
                .join(",")
        );
        let key = self.reader_key_for(run.path().as_str());
        let top = self.reader.top.clone();
        let check = CheckKey {
            top: top.clone(),
            note: key.clone(),
        };
        // The one path that sends a reader run: none may start while the consent sheet is open.
        if self.reader.consent_held {
            forget_interrupted(&check);
            return;
        }
        // The last gate for a folder Delu skips: only the person's own check reads it.
        if !run.plan().manual
            && self
                .reader
                .bridge_for(top.as_deref())
                .is_some_and(|b| b.skips(run.path().as_str()))
        {
            forget_interrupted(&check);
            self.reader_unstarted(run, "skipped folder");
            return;
        }
        // Every automatic path knows "stopped" here (tick and on-save above
        // already hold; this is the last gate): the run goes back unstarted
        // so its blocks stay pending, and no call is sent. Check me
        // (`manual`) is the only exception.
        if !run.plan().manual && self.reader.automatic_held(super::clock::now_ms()) {
            forget_interrupted(&check);
            self.reader_unstarted(run, "stopped");
            self.reader_evaluate(cx);
            return;
        }
        // A new read takes back what the last one said of the open note.
        if self.note_is_open(&key) {
            self.reader.nothing_until = 0;
        }
        if run.plan().manual {
            self.reader_start_streaming(run, cx);
            return;
        }
        let Some(client) = self.reader.bridge_for(top.as_deref()).map(|b| b.client()) else {
            forget_interrupted(&check);
            return;
        };
        if !self.reader.note_active(&key) && self.reader.active_notes() >= MAX_RUNS {
            self.reader_unstarted(run, "three notes are already being read");
            return;
        }
        // The room this run's cost will need, promised now: a second run started before this one
        // lands cannot pass the same cap.
        let now = super::clock::now_ms();
        let reserved = self.reader.spend.borrow_mut().reserve_auto(now);
        let Some(reserved) = reserved else {
            self.reader_unstarted(run, "daily limit reached");
            return;
        };
        // The tier's model, not the session's: the spend table and the log price the model that ran.
        let model = run.request().model.model.clone();
        let test_double = self.reader.test_double;
        let open = self.note_is_open(&key);
        self.reader.runs.insert(
            key.clone(),
            super::state::Run {
                top,
                reserved,
                local: run.request().model.provider.is_local(),
                ..super::state::Run::default()
            },
        );
        if open {
            self.reader_refresh(cx);
        }
        let finish_key = key;
        cx.spawn(async move |this, cx| {
            let t0 = super::clock::now_ms();
            #[cfg(not(target_family = "wasm"))]
            let result = {
                let r = run.clone();
                cx.background_executor()
                    .spawn(async move { r.call(&*client).await })
                    .await
            };
            #[cfg(target_family = "wasm")]
            let result = run.call(&*client).await;
            // A pretend latency, so "reading\u{2026}" is visible with a test double.
            if test_double {
                cx.background_executor().timer(TEST_LATENCY).await;
            }
            let ms = super::clock::now_ms().saturating_sub(t0);
            let _ = this.update(cx, |w, cx| {
                w.reader_finish(&finish_key, run, &model, "critique", ms, result, cx)
            });
        })
        .detach();
    }

    /// An automatic run that may not be sent (the cap or the spend is full): its engine plan is
    /// settled as failed, so the note is not left in flight, and nothing is said on any line.
    fn reader_unstarted(&mut self, run: delu_reader::PendingRun, why: &str) {
        let top = self.reader.top.clone();
        if let Some(b) = self.reader.bridge_for(top.as_deref()) {
            let _ = b.finish(run, Err(delu_ai::LlmError::Network(why.to_owned())));
        }
    }

    /// Check me: the reply is read as it arrives. Cards reach the margin one by one, each after the
    /// same checks as a whole reply, and the status line says which phase the model is in. The
    /// call ends in [`Self::reader_finish`], which adds what streaming did not show.
    fn reader_start_streaming(&mut self, run: delu_reader::PendingRun, cx: &mut Context<Self>) {
        use delu_ai::{CardStream, StreamEvent};
        use futures::StreamExt;

        let key_early = self.reader_key_for(run.path().as_str());
        let Some(client) = self.reader.bridge.as_ref().map(|b| b.client()) else {
            self.say_press_reason(
                &key_early,
                "Delu is not ready yet. Try again in a moment.".into(),
                false,
                cx,
            );
            return;
        };
        let model = run.request().model.model.clone();
        let test_double = self.reader.test_double;
        let key = self.reader_key_for(run.path().as_str());
        let started = cx.background_executor().now();
        let (cancel, cancelled) = futures::channel::oneshot::channel::<()>();
        self.reader.runs.insert(
            key.clone(),
            super::state::Run {
                progress: Some(super::state::Progress::new(super::clock::now_ms())),
                started_at: Some(started),
                cancel: Some(cancel),
                stopped_by_author: false,
                top: self.reader.top.clone(),
                local: run.request().model.provider.is_local(),
                reserved: delu_ai::MicroUsd(0),
                first_card_ms: None,
            },
        );
        self.reader_refresh(cx);
        // The status line changes at most once a second, and only while the run is out.
        let tick_key = key.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let go = this.update(cx, |w, cx| w.reader_tick_progress(&tick_key, cx));
                if !matches!(go, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<StreamEvent>();
            let call = {
                let r = run.clone();
                async move {
                    let mut sink = move |e: StreamEvent| {
                        let _ = tx.unbounded_send(e);
                    };
                    r.call_stream(&*client, &mut sink).await
                }
            };
            #[cfg(not(target_family = "wasm"))]
            let call = cx.background_executor().spawn(call);
            let outcome = {
                let phase_key = key.clone();
                let card_key = key.clone();
                // Cards are labelled from this copy, so a fallback announced mid-stream
                // (`StreamEvent::Model`) relabels what follows with the model running.
                let mut card_run = run.clone();
                let handle = async {
                    // A local model may think inside its reply, and nothing says so until a
                    // closing tag does: none of its cards are read before the whole reply.
                    let local = card_run.request().model.provider.is_local();
                    let mut cards = CardStream::new();
                    let (mut thought, mut wrote) = (false, false);
                    let mut spent = Duration::ZERO;
                    while let Some(ev) = rx.next().await {
                        // A pretend pace, so the phases and cards are visible with a test double.
                        if test_double {
                            let pause = test_pause(spent);
                            if !pause.is_zero() {
                                cx.background_executor().timer(pause).await;
                                spent += pause;
                            }
                        }
                        match ev {
                            StreamEvent::Model(m) => {
                                card_run.set_request_model(m);
                            }
                            StreamEvent::Loading => {
                                let _ = this.update(cx, |w, cx| w.reader_loading(&phase_key, cx));
                            }
                            StreamEvent::Reasoning { .. } if !thought => {
                                thought = true;
                                let _ = this.update(cx, |w, cx| {
                                    w.reader_phase(&phase_key, true, false, cx)
                                });
                            }
                            StreamEvent::Text(t) => {
                                if !wrote {
                                    wrote = true;
                                    let _ = this.update(cx, |w, cx| {
                                        w.reader_phase(&phase_key, false, true, cx)
                                    });
                                }
                                for card in cards.push(if local { "" } else { &t }) {
                                    let _ = this.update(cx, |w, cx| {
                                        w.reader_card(&card_key, &card_run, &card, cx)
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                };
                let both = futures::future::join(call, handle);
                match futures::future::select(Box::pin(both), cancelled).await {
                    futures::future::Either::Left(((result, ()), _)) => Some(result),
                    futures::future::Either::Right(_) => None,
                }
            };
            let ms = elapsed_ms(started, cx.background_executor().now());

            match outcome {
                Some(result) => {
                    let _ = this.update(cx, |w, cx| {
                        w.reader_finish(&key, run, &model, "check_me", ms, result, cx)
                    });
                }
                // The button again: dropping the call closes the connection. Whatever was shown stays.
                None => {
                    let _ = this.update(cx, |w, cx| w.reader_stopped(&key, run, cx));
                }
            }
        })
        .detach();
    }

    /// The tick of a streaming run's status line. False once the run is over.
    fn reader_tick_progress(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(run) = self.reader.runs.get_mut(key) else {
            return false;
        };
        let Some(progress) = run.progress.as_mut() else {
            return false;
        };
        let now = super::clock::now_ms();
        if progress.refresh(now) && self.note_is_open(key) {
            cx.notify();
        }
        true
    }

    /// Something Delu tried went wrong on the open note: the status line says why with the worried
    /// mark beside it (`State::troubled`), and the sidebar's Delu worries once (design/motion.md
    /// section 5). A run on another note uses [`Self::reader_trouble_at`].
    /// The line for a failed reader call: a model on this computer that stopped
    /// answering (or took too long) says so by its app's name, the one shared
    /// line the toast, the bar and the Connections panel use; every other
    /// failure keeps its own plain line.
    fn reader_friendly(&self, e: &super::bridge::BridgeError) -> String {
        crate::delu_settings::bridge_failure_line(&crate::settings::prefs().reader, e)
    }

    /// Keeps a failure line on the open note (toast, worried mark); the line
    /// itself comes from [`Self::reader_friendly`].
    fn reader_trouble(&mut self, why: String, cx: &mut Context<Self>) {
        let Some(key) = self.reader.note_key().map(str::to_owned) else {
            return;
        };
        self.reader_trouble_at(&key, why, cx);
    }

    /// A failure of the local keeping, not of a read: the author's own words
    /// could not be stored (their comment, reply, delete, re-attach), an
    /// annotation action did not land, or the mirror could not sync. The
    /// bar's "failed" word and worried face belong to a failed check, so
    /// these only log; the card or field itself shows what did not happen
    /// (the comment's card says so and Return there tries again).
    fn reader_local_failure(&mut self, why: String, cx: &mut Context<Self>) {
        crate::logging::write(&format!("Delu local keeping failed: {why}"));
        // The card or field shows what did not happen, so the window must
        // redraw to say it (the trouble line used to carry the notify,
        // through the margin's own sync).
        cx.notify();
        self.reader_notify_margin(cx);
    }

    /// Opening this note's comments failed at `trouble`, or a change to the
    /// ones on screen could not be saved: never silent, and never the
    /// failed-read face either (nothing was read; no check failed). One
    /// plain line stands where the comments are, with Try again; the log
    /// keeps the detail.
    fn reader_comments_failed(
        &mut self,
        trouble: CommentsTrouble,
        why: String,
        cx: &mut Context<Self>,
    ) {
        crate::logging::write(&format!("Delu comments failed: {why}"));
        self.reader.comments_trouble = trouble;
        cx.notify();
        self.reader_notify_margin(cx);
    }

    /// Try again from that line: reopen the library if it never opened,
    /// then the note (which re-syncs its comments). The line stays until
    /// that really lands: it is cleared by the open or save that succeeds,
    /// not by the attempt.
    pub(crate) fn reader_retry_comments_open(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reader.bridge.is_none() {
            self.reader_open_library(cx);
        }
        self.reader_open(window, cx);
    }

    /// A card action (reply, Fair point, Dismiss, delete, re-attach) could
    /// not be saved: its card says so — the same wording the comment
    /// field's line uses — and nowhere else. `field_open` when the reply
    /// field itself is the thing to retry from.
    fn reader_card_failed(
        &mut self,
        id: &str,
        field_open: bool,
        why: String,
        cx: &mut Context<Self>,
    ) {
        crate::logging::write(&format!("Delu saving a card action failed: {why}"));
        self.reader.card_failed = Some((id.to_owned(), field_open));
        cx.notify();
        self.reader_notify_margin(cx);
    }

    /// That action landed after all: its card's line goes.
    fn reader_card_saved(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .reader
            .card_failed
            .as_ref()
            .is_some_and(|(failed, _)| failed == id)
        {
            self.reader.card_failed = None;
            cx.notify();
            self.reader_notify_margin(cx);
        }
    }

    /// The same, kept on the note the failure belongs to: it is there when that note is opened.
    /// The worried face and the phone's mark change only while that note is on screen.
    fn reader_trouble_at(&mut self, key: &str, why: String, cx: &mut Context<Self>) {
        // A local model that stopped answering also un-finds its server: the
        // panel must not keep saying Found after a failed read. The next
        // panel opening (or the trigger here) looks again once.
        let prefs = crate::settings::prefs().reader;
        if prefs.provider.is_local()
            && crate::delu_settings::local_failure_line(&prefs, false)
                .is_some_and(|line| line == why)
            && cx.try_global::<crate::delu_settings::ReaderUi>().is_some()
        {
            cx.global_mut::<crate::delu_settings::ReaderUi>()
                .note_unreachable();
        }
        self.reader.set_trouble_at(key, why);
        if self.note_is_open(key) {
            crate::delu_face::play(crate::delu_face::Moment::Worry, cx);
            self.mobile_check_sync(cx);
        }
    }

    /// OpenCode Not available state (spec §4.3): a typed
    /// [`delu_ai::LlmError::ModelRefused`] for the picked free model persists the
    /// refusal, so Settings tags its picker row and shows its card — even after a
    /// restart. Decided here from the typed error, never from friendly text.
    fn reader_note_model_refused(&mut self, err: &delu_ai::LlmError, cx: &mut Context<Self>) {
        let choice = crate::delu_settings::reader_choice(cx);
        if let Some(model) =
            crate::delu_settings::opencode_refused_free_model(choice.provider, &choice.model, err)
        {
            crate::delu_settings::note_opencode_unavailable(self, cx, model);
        }
    }

    /// The phone's Check me controls follow the reader. The keyboard toolbar is a view of its own
    /// (the touch layer's), so it is told when a read starts or ends: its Delu mark thinks while a
    /// read is out and is the worried one after a failure.
    pub(crate) fn mobile_check_sync(&mut self, cx: &mut Context<Self>) {
        let ui = crate::delu_mobile::CheckUi {
            reading: self.reader.busy(),
            troubled: self.reader.troubled(),
        };
        if self.mobile.check_ui.get() == ui {
            return;
        }
        self.mobile.check_ui.set(ui);
        self.mobile.notify_layer(cx);
    }

    /// The reply moved to a new phase (Delu's face follows: it thinks while the model does).
    fn reader_phase(&mut self, key: &str, thinking: bool, writing: bool, cx: &mut Context<Self>) {
        if let Some(p) = self
            .reader
            .runs
            .get_mut(key)
            .and_then(|r| r.progress.as_mut())
        {
            p.thinking |= thinking;
            p.writing |= writing;
            p.loading = false;
        }
        if thinking && self.note_is_open(key) {
            crate::delu_face::play(crate::delu_face::Moment::Ponder, cx);
        }
    }

    /// The local server is still loading the model: the line says so until it answers.
    fn reader_loading(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(p) = self
            .reader
            .runs
            .get_mut(key)
            .and_then(|r| r.progress.as_mut())
        {
            p.loading = true;
        }
        self.reader_tick_progress(key, cx);
    }

    /// One card of the streaming reply, shown if it passes the checks.
    fn reader_card(
        &mut self,
        key: &str,
        run: &delu_reader::PendingRun,
        card: &str,
        cx: &mut Context<Self>,
    ) {
        let top = self.reader.runs.get(key).and_then(|r| r.top.clone());
        let made = match self.reader.bridge_for(top.as_deref()) {
            Some(b) => match b.finish_card(run, card) {
                Ok(made) => made,
                Err(_) => return,
            },
            None => return,
        };
        if made == 0 {
            return;
        }
        let now = cx.background_executor().now();
        let first = self
            .reader
            .runs
            .get(key)
            .and_then(|r| r.progress.as_ref())
            .is_some_and(|p| p.cards == 0);
        if first {
            let started = self.reader.runs.get(key).and_then(|r| r.started_at);
            if let (Some(run), Some(started)) = (self.reader.runs.get_mut(key), started) {
                run.first_card_ms = Some(elapsed_ms(started, now));
            }
        }
        if let Some(p) = self
            .reader
            .runs
            .get_mut(key)
            .and_then(|r| r.progress.as_mut())
        {
            p.cards += made;
        }
        let open = self.note_is_open(key);
        if self.reader.top == top {
            self.graph_push_annotations(cx);
        }
        if open {
            self.reader_refresh(cx);
            if first {
                crate::delu_face::play(crate::delu_face::Moment::Peek, cx);
            }
        }
    }

    /// The author stopped a streaming run: its notes so far stay, nothing more is asked.
    fn reader_stopped(&mut self, key: &str, run: delu_reader::PendingRun, cx: &mut Context<Self>) {
        let open = self.note_is_open(key);
        let run_ui = self.reader.runs.remove(key);
        // Priced by the provider that started the run, captured at its start.
        let was_local = run_ui.as_ref().is_some_and(|r| r.local);
        if let Some(reserved) = run_ui.as_ref().map(|r| r.reserved) {
            self.reader.spend.borrow_mut().release_auto(reserved);
        }
        // What the provider generated before the stop is billed, but the stream never said how
        // much: the cap is charged an estimate (A09-08).
        if !self.reader.test_double {
            let now = super::clock::now_ms();
            self.reader
                .spend
                .borrow_mut()
                .record_stopped(now, was_local);
            let (day, micro, runs) = self.reader.spend.borrow().snapshot(now);
            self.set_pref(
                |p| {
                    p.reader.spent_day = day;
                    p.reader.spent_micro = micro;
                    p.reader.spent_runs = runs;
                },
                cx,
            );
        }
        let run_top = run_ui.as_ref().and_then(|r| r.top.clone());
        forget_interrupted(&CheckKey {
            top: run_top.clone(),
            note: key.to_owned(),
        });
        let top = run_top.or_else(|| self.reader.top.clone());
        if let Some(b) = self.reader.bridge_for(top.as_deref()) {
            let _ = b.finish(
                run,
                Err(delu_ai::LlmError::Network("stopped by the author".into())),
            );
        }
        if open {
            self.reader.set_line_at(key, Some("stopped".into()));
            crate::delu_face::play(crate::delu_face::Moment::Settle, cx);
            self.reader_refresh(cx);
        }
        self.reader.prune_parked();
        self.reader_evaluate(cx);
    }

    fn reader_finish(
        &mut self,
        key: &str,
        run: delu_reader::PendingRun,
        model: &str,
        task: &'static str,
        ms: u64,
        result: Result<delu_ai::CompletionResponse, delu_ai::LlmError>,
        cx: &mut Context<Self>,
    ) {
        let manual = run.plan().manual;
        // A request that found the key gone, or the ChatGPT tokens cleared, has told the key
        // state: the record follows before anything below looks at it.
        self.reader_settle_saved_keys(cx);
        let open = self.note_is_open(key);
        let run_ui = self.reader.runs.remove(key);
        let stopped_by_author = run_ui.as_ref().is_some_and(|r| r.stopped_by_author);
        let streamed = run_ui.as_ref().is_some_and(|r| r.progress.is_some());
        // Priced by the provider that started the run, captured at its start.
        let was_local = run_ui.as_ref().is_some_and(|r| r.local);
        let streamed_cards = run_ui
            .as_ref()
            .and_then(|r| r.progress.as_ref())
            .map_or(0, |p| p.cards);
        let run_top = run_ui.as_ref().and_then(|r| r.top.clone());
        let first_card_ms = run_ui.as_ref().and_then(|r| r.first_card_ms);
        // A local reply's cards are read only from the whole reply, so its first one lands
        // as the call ends.
        let first_card_ms = first_card_ms.or_else(|| {
            let reply = result.as_ref().ok().filter(|_| was_local && streamed)?;
            let answer = delu_ai::strip_think_spans(&reply.text);
            (!delu_ai::CardStream::new().push(&answer).is_empty()).then_some(ms)
        });
        forget_interrupted(&CheckKey {
            top: run_top.clone(),
            note: key.to_owned(),
        });
        if let Some(reserved) = run_ui.map(|r| r.reserved) {
            self.reader.spend.borrow_mut().release_auto(reserved);
        }
        // Stopped by hand, but the stream raced the cancel and landed as
        // an error: it is a stop, said once on the note's line — never a
        // failure line plus a toast on top of the bar's "stopped".
        if stopped_by_author && result.is_err() {
            self.reader_stopped(key, run, cx);
            return;
        }
        let notes_before = self.reader.cards.len();
        // A fallback reply names the model that answered; the log and the spend ledger
        // price that model, not the requested one the caller captured at the start.
        let served = result
            .as_ref()
            .ok()
            .and_then(|r| (!r.model.is_empty()).then(|| r.model.clone()))
            .unwrap_or_else(|| model.to_owned());
        let model = served.as_str();
        self.reader_log_call(task, model, ms, first_card_ms, was_local, &result);
        // Whatever the run cost counts toward today's cap, even when its notes are discarded.
        let spent = match (&result, self.reader.test_double) {
            (Ok(r), false) => {
                let now = super::clock::now_ms();
                self.reader
                    .spend
                    .borrow_mut()
                    .record(now, model, &r.usage, was_local);
                Some(self.reader.spend.borrow().snapshot(now))
            }
            _ => None,
        };
        // A note deleted while its check was out has no line left and no result to store: the run
        // is settled as failed (nothing is written, no note file is made again).
        let live = self.entries.iter().any(|e| {
            e.id == super::state::key_id(key) && run_top.as_ref().is_none_or(|t| *t == e.top)
        });
        if let Err(e) = &result {
            self.reader_note_model_refused(e, cx);
        }
        // Only an answer or a refusal says anything about the key itself.
        match &result {
            Ok(_) => self.reader_note_key_answer(&run.request().model.provider, false, cx),
            Err(delu_ai::LlmError::KeyRefused) => {
                self.reader_note_key_answer(&run.request().model.provider, true, cx);
            }
            Err(_) => {}
        }
        let failed_call = result.as_ref().err().map(delu_reader::friendly_llm);
        // A used-up plan, a refused key or a gone model leaves a stop in the
        // session (matched against what a call would use, never a switch);
        // it is saved below and the bar reads it back.
        let mut trouble = None;
        let mut declined = false;
        let mut hint: Option<String> = None;
        let mut settled_calm = false;
        let mut calm_retry: Option<String> = None;
        let mut empty_validated: Option<usize> = None;
        let finish_did = run.plan().note_id.clone();
        // How far the note is read when the model's window took only part of it, and
        // whether what was left out is a paragraph too big to send.
        let part = run.part();
        let one_too_long = run.too_long_for_model() && part.is_some_and(|p| p.too_long == 1);
        let mut was_read = false;
        if let Some(b) = self.reader.bridge_for(run_top.as_deref()) {
            if live {
                let finished = b.finish(run, result);
                was_read = matches!(
                    finished,
                    Ok(delu_reader::RunOutcome::Empty { .. }
                        | delu_reader::RunOutcome::Created { .. })
                );
                match finished {
                    Ok(delu_reader::RunOutcome::Empty {
                        validated,
                        unlocated,
                        drops,
                    }) => {
                        let raw_dropped: usize = drops.iter().map(|(_, n)| n).sum();
                        if validated > 0 || raw_dropped > 0 {
                            // Cards shown while streaming were already stored
                            // (finish_card), so the stored count is theirs.
                            super::decide::log_drops(
                                "critique",
                                model,
                                validated,
                                unlocated,
                                streamed_cards,
                                &drops,
                            );
                        }
                        // Local only: the answer was read, but nothing in it
                        // could be pointed at (every drop is placement: the
                        // quote is in no reviewed paragraph, or several).
                        // Nothing failed: a plain line, no failure header.
                        let unplaceable = was_local
                            && ((validated == 0 && raw_dropped > 0 && drops_all_placement(&drops))
                                || (validated > 0
                                    && unlocated >= validated
                                    && (drops.is_empty() || drops_all_placement(&drops))));
                        if manual && unplaceable {
                            settled_calm = true;
                            hint = Some("Delu found nothing it could point to".into());
                            calm_retry = hint.clone();
                        } else if manual && validated == 0 && raw_dropped > 0 {
                            // The model did flag things and every card was
                            // dropped: that is unreadable, not read-and-empty.
                            // The wording follows the provider that ran this
                            // read, captured at its start (`was_local`), not
                            // the provider chosen now.
                            trouble = Some(crate::delu_settings::unreadable_line(was_local).into());
                        } else if validated == 0 && raw_dropped > 0 {
                            // Automatic twin of the branch above: the model
                            // flagged things and every card was dropped, so
                            // the paid answer must not vanish without a
                            // word. Calmly on the note's line, no toast: a
                            // background read never interrupts.
                            settled_calm = true;
                            hint = Some(crate::delu_settings::unreadable_line(was_local).into());
                        } else if validated > 0 || raw_dropped == 0 {
                            empty_validated = Some(validated);
                        }
                    }
                    // A local run the model could not fit, or could not answer
                    // usefully, settles as a plain fact on the note's line: never a
                    // failure, never a toast, never a retry. An automatic run that
                    // answered unusably stays silent, like any empty read.
                    Ok(delu_reader::RunOutcome::TooLong) => {
                        settled_calm = true;
                        hint = Some(if one_too_long {
                            crate::delu_settings::PARAGRAPH_TOO_LONG.into()
                        } else {
                            "This note is too long for this model. Try a larger model, or a shorter note."
                                .into()
                        });
                    }
                    Ok(delu_reader::RunOutcome::NothingUsable { unlocated, drops }) => {
                        if unlocated > 0 || !drops.is_empty() {
                            super::decide::log_drops(
                                "critique", model, unlocated, unlocated, 0, &drops,
                            );
                        }
                        settled_calm = true;
                        // Validated cards an unreadable-looking reply could
                        // not place anywhere are the same found-nothing, not
                        // a failed read (local only, as above).
                        let unplaceable = was_local
                            && unlocated > 0
                            && (drops.is_empty() || drops_all_placement(&drops));
                        if manual && unplaceable {
                            hint = Some("Delu found nothing it could point to".into());
                            calm_retry = hint.clone();
                        } else if manual {
                            // A press that got an unreadable answer says so like
                            // other manual failures: the note's line (until the
                            // next attempt) and the toast below. The wording
                            // follows the provider that ran this read.
                            trouble = Some(crate::delu_settings::unreadable_line(was_local).into());
                        } else if unlocated > 0 && (drops.is_empty() || drops_all_placement(&drops))
                        {
                            // Automatic twin of the manual branch: validated
                            // cards the checks could not place anywhere are a
                            // paid answer that landed nothing, so the note's
                            // line says so calmly instead of clearing. A
                            // local answer that could not be read at all
                            // (unlocated == 0) keeps the silent retry-once
                            // settle above.
                            hint = Some("Delu found nothing it could point to".into());
                        }
                    }
                    Ok(delu_reader::RunOutcome::Created { cards, drops }) => {
                        if !drops.is_empty() {
                            super::decide::log_drops(
                                "critique",
                                model,
                                cards.len(),
                                0,
                                cards.len(),
                                &drops,
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        // Every finish leaves a drops line, counts and reason
                        // only: a failure before or during the call is named
                        // here instead of vanishing from the log.
                        super::decide::log_drops(
                            task,
                            model,
                            0,
                            0,
                            streamed_cards,
                            &vec![(llm_error_label(&e), 1)],
                        );
                        // All kinds off refuses before anything was sent: it
                        // is said on the line, never as a failure.
                        if matches!(
                            &e,
                            super::bridge::BridgeError::Reader(delu_reader::ReaderError::NoKinds)
                        ) {
                            declined = true;
                            if self.layout_seen == crate::delu_mobile::Layout::Compact {
                                if self.reader.selected.is_none() {
                                    self.reader.sheet_alone = true;
                                }
                            } else {
                                self.reader.stopped_open = true;
                            }
                        } else {
                            trouble = Some(self.reader_friendly(&e));
                        }
                    }
                }
            } else {
                let _ = b.finish(
                    run,
                    Err(delu_ai::LlmError::Network("the note was deleted".into())),
                );
            }
        } else if live {
            trouble = Some("Delu could not use the note. Reopen it and try again.".to_owned());
        }
        // A read that took only part of the note says which part, instead of looking whole.
        if let Some(part) = part
            && was_read
            && trouble.is_none()
            && failed_call.is_none()
            && hint.is_none()
        {
            hint = crate::delu_settings::read_part_line(part, manual);
        }
        self.reader_refresh_settled(finish_did.as_str(), &run_top);
        if trouble.is_none()
            && !settled_calm
            && !declined
            && let Some(why) = failed_call.as_deref()
        {
            trouble = Some(why.to_owned());
        }
        self.reader_persist_stops(run_top.as_deref(), cx);
        self.reader_refresh_stopped(cx);
        // The line is the run's own note's: a failure waits for that note on return, and a note
        // that is not on screen never shows this run as its own. A read that
        // landed nothing says so on the line (until the next edit), instead
        // of the bar falling back to idle.
        match &trouble {
            Some(why) => self.reader_trouble_at(key, why.clone(), cx),
            None if hint.is_some() => {
                self.reader.set_line_at(key, hint);
            }
            // A streamed reply whose cards already landed is not "nothing":
            // the finish validates zero new cards because they streamed in.
            // The window's "nothing new" seconds belong to the note on
            // screen, but the note's own line is set either way: a model
            // that had nothing to say is said on its note, even when the
            // read lands after the writer moved on.
            None if empty_validated.is_some() && streamed_cards == 0 => {
                self.reader
                    .set_line_at(key, Some("read \u{b7} nothing to ask".into()));
                if open && manual {
                    self.reader.nothing_until = NOTHING_STAYS;
                } else if open {
                    self.reader.nothing_until = super::clock::now_ms() + NOTHING_MS;
                    self.reader_schedule_nothing_repaint(cx);
                }
            }
            // A declined run (all kinds off) already said its reason on the line.
            None if declined => {}
            None => self.reader.set_line_at(key, None),
        }
        // A manual failure is also a toast with one action the person can choose. Nothing retries
        // on its own: a background read failing while someone writes stays on its note's line.
        // Only while its note is on screen: a late failure waits on that
        // note's own line, and Try again must never check the note that
        // replaced it.
        if manual
            && open
            && let Some(why) = trouble.clone()
        {
            let ws = cx.entity().downgrade();
            let retry_key = key.to_owned();
            let toast = crate::design::Toast::new(crate::ui::ToastKind::Error, why)
                .worried()
                .action("Try again", move |window, cx| {
                    let key = retry_key.clone();
                    let _ = ws.update(cx, |w, cx| {
                        if w.note_is_open(&key) {
                            w.dismiss_soft_keyboard(window, cx);
                            w.reader_check_me(cx);
                        }
                    });
                });
            self.show_toast_with(toast, cx);
        }
        // The found-nothing line carries its own Try again, as an ordinary
        // toast: the header never said failed for it.
        if manual
            && open
            && let Some(why) = calm_retry.clone()
        {
            let ws = cx.entity().downgrade();
            let retry_key = key.to_owned();
            let toast = crate::design::Toast::new(crate::ui::ToastKind::Info, why).action(
                "Try again",
                move |window, cx| {
                    let key = retry_key.clone();
                    let _ = ws.update(cx, |w, cx| {
                        if w.note_is_open(&key) {
                            w.dismiss_soft_keyboard(window, cx);
                            w.reader_check_me(cx);
                        }
                    });
                },
            );
            self.show_toast_with(toast, cx);
        }
        let failed = trouble.is_some();
        if open {
            if !failed && streamed {
                crate::delu_face::play(crate::delu_face::Moment::Settle, cx);
            }
            if self.reader.top == run_top {
                self.graph_push_annotations(cx);
            }
            self.reader_refresh(cx);
        } else if live && self.reader.top == run_top {
            self.graph_push_annotations(cx);
        }
        if let Some((day, micro, runs)) = spent {
            self.set_pref(
                |p| {
                    p.reader.spent_day = day;
                    p.reader.spent_micro = micro;
                    p.reader.spent_runs = runs;
                },
                cx,
            );
        }
        let added = if open {
            self.reader.cards.len() > notes_before
        } else {
            false
        };
        // a read that landed a note: Delu peeks at the margin, once
        if open && added {
            crate::delu_face::play(crate::delu_face::Moment::Peek, cx);
        }
        // A check that lands nothing is a normal result and says nothing (DESIGN.md): the person
        // sees it end in the status words ("reading", then "nothing new") and Check me coming back.
        self.reader.prune_parked();
        self.reader_evaluate(cx);
    }

    /// Test seam: settle a run the engine has already dropped, to pin the failure line.
    #[cfg(test)]
    pub(crate) fn reader_finish_for_test(
        &mut self,
        key: &str,
        run: delu_reader::PendingRun,
        model: &str,
        task: &'static str,
        ms: u64,
        result: Result<delu_ai::CompletionResponse, delu_ai::LlmError>,
        cx: &mut Context<Self>,
    ) {
        self.reader_finish(key, run, model, task, ms, result, cx);
    }

    /// Test seam: put a run in flight so the engine settles it as discarded rather than lost.
    #[cfg(test)]
    pub(crate) fn seed_run_for_test(&mut self, key: &str) {
        self.reader.runs.insert(
            key.to_owned(),
            super::state::Run {
                top: self.reader.top.clone(),
                ..super::state::Run::default()
            },
        );
    }

    /// Fair point, Dismiss or Pin on a note.
    pub(crate) fn reader_act(&mut self, id: &str, action: Action, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.reader_switched(cx) {
            return;
        }
        // Whatever the answer folds away, a half-typed reply is saved first.
        self.reader_keep_drafts(cx);
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) else {
            return;
        };
        let ann = AnnotationId::new(id);
        let was = b
            .annotations(&path)
            .iter()
            .find(|a| a.id == ann)
            .map_or(State::Open, |a| a.state);
        // already gone (its Undo line is what is left of it): nothing to answer
        if was == State::Dismissed {
            return;
        }
        let card = self.reader.cards.iter().find(|c| c.id == id);
        let kind = card.map(|c| c.kind);
        // the footer pin is a toggle: on a pinned note the same press takes the pin off (QA 55)
        let action = if action == Action::Pin && card.is_some_and(|c| c.state == State::Pinned) {
            Action::Unpin
        } else {
            action
        };
        if let Err(e) = b.act(&path, &ann, action) {
            self.reader_card_failed(id, false, e.friendly(), cx);
            return;
        }
        // The bridge borrow above is done; clear inline (the refresh below redraws).
        if self
            .reader
            .card_failed
            .as_ref()
            .is_some_and(|(f, _)| f == id)
        {
            self.reader.card_failed = None;
        }
        crate::delu_face::play(
            match action {
                Action::Accept => crate::delu_face::Moment::Nod,
                Action::Dismiss => crate::delu_face::Moment::Sheepish,
                Action::Pin | Action::Unpin | Action::KeepHere => crate::delu_face::Moment::Flick,
            },
            cx,
        );
        // Fair point and Dismiss fold the card away with its reply field: the words wait as its
        // draft, saved above (a dismissed card's goes with it once the undo window ends).
        if matches!(action, Action::Accept | Action::Dismiss)
            && self.reader.replying.as_deref() == Some(id)
        {
            self.reader.replying = None;
        }
        // the other windows on the note take it in as they do an Undo offer
        if matches!(action, Action::Accept | Action::Pin | Action::KeepHere) {
            cx.default_global::<UndoList>();
        }
        // Fair point closes the card to its kind row and tick (DESIGN.md, "Accepted")
        if action == Action::Accept && self.reader.selected.as_deref() == Some(id) {
            self.reader.selected = None;
        }
        if action == Action::Dismiss {
            if let Some(k) = kind.filter(|k| b.suggest_fewer(*k)) {
                self.reader.fewer = Some(k);
            }
            self.reader_let_go(id);
            self.reader_offer_undo(vec![(id.to_owned(), was)], false, cx);
        }
        self.reader_refresh(cx);
    }

    /// A card swiped on a phone or tablet: the card's own button, and after Fair point the next
    /// open comment opens, so a run of them is cleared with one thumb (design-notes 11.6). A
    /// dismissed card keeps its place for its Undo line.
    pub(crate) fn reader_swiped(
        &mut self,
        id: &str,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // read before the answer moves anything
        let open: Vec<&Card> = self
            .reader
            .live()
            .filter(|c| c.state == State::Open || c.id == id)
            .collect();
        let next = open
            .iter()
            .position(|c| c.id == id)
            .filter(|_| open.len() > 1)
            .map(|at| open[(at + 1) % open.len()].id.clone());
        self.dismiss_soft_keyboard(window, cx);
        self.reader_act(id, action, cx);
        self.reader_hand_back_keys(window, cx);
        if action == Action::Accept
            && self.reader.card_failed.is_none()
            && let Some(next) = next
        {
            self.reader_show(next, window, cx);
        }
    }

    /// The card that was just dismissed or deleted stops being the open one — except on a phone
    /// or tablet, where its sheet or in-flow card is where the Undo line shows.
    fn reader_let_go(&mut self, id: &str) {
        let keeps_line = crate::delu_mobile::metrics::current_shape()
            == crate::delu_mobile::metrics::MarginShape::Gutter
            && self.reader.cards.iter().any(|c| c.id == id);
        if !keeps_line && self.reader.selected.as_deref() == Some(id) {
            self.reader.selected = None;
        }
    }

    /// An Undo offer was made, used or closed, in this window or another: show what it left.
    pub(crate) fn reader_undos_changed(&mut self, cx: &mut Context<Self>) {
        if let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_mut()) {
            b.take_in_comments(path);
        }
        self.reader_refresh(cx);
    }

    /// Offers Undo for one press's comments, for [`UNDO_SECS`].
    fn reader_offer_undo(
        &mut self,
        was: Vec<(String, State)>,
        deleted: bool,
        cx: &mut Context<Self>,
    ) {
        let serial = cx.default_global::<UndoList>().offer(was, deleted);
        self.reader.offered.push(serial);
        // one callback starts the line's fade-out, a second ends the offer (design/motion.md, "Margin cards")
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(UNDO_SECS) - crate::design::motion::EXIT)
                .await;
            let _ = this.update(cx, |w, cx| w.reader_refresh(cx));
            cx.background_executor()
                .timer(crate::design::motion::EXIT + Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |w, cx| {
                // the note left meanwhile has closed it already
                if !w.reader_switched(cx) {
                    w.reader_close_undos(&[serial], cx);
                    w.reader_refresh(cx);
                    w.reader_keep_drafts(cx);
                }
            });
        })
        .detach();
    }

    /// The offers are over: a dismissal simply stays, a deletion is written to the comments for
    /// good, its draft gone with it. Nothing is written into the note.
    fn reader_close_undos(&mut self, serials: &[u64], cx: &mut gpui::App) {
        if !cx
            .try_global::<UndoList>()
            .is_some_and(|l| l.has_any(serials))
        {
            return;
        }
        let over = cx.global_mut::<UndoList>().take(serials);
        let removed_data = cx.try_global::<crate::app::DataRemoved>().is_some();
        for gone in over {
            for (id, _) in &gone.was {
                if self.reader.selected.as_deref() == Some(id.as_str()) {
                    self.reader.selected = None;
                }
                // A write that fails leaves it hidden, which reads the same to the person.
                if gone.deleted
                    && !removed_data
                    && let (Some(path), Some(b)) =
                        (self.reader.path.as_deref(), self.reader.bridge.as_mut())
                    && b.remove(path, &AnnotationId::new(id.as_str())).is_ok()
                {
                    self.reader.drafts.remove(id);
                }
            }
        }
    }

    /// Ends every Undo this window offered (leaving the note, closing, quitting). Half-typed
    /// replies are kept first, those of the comments that go then leave with them.
    pub(crate) fn reader_end_undos(&mut self, cx: &mut gpui::App) {
        self.reader_keep_drafts(cx);
        let offered = std::mem::take(&mut self.reader.offered);
        if !offered.is_empty() {
            self.reader_close_undos(&offered, cx);
            self.reader_keep_drafts(cx);
        }
    }

    /// A comment or highlight of yours still hidden with no Undo on offer for it (a crash or a
    /// closed tab inside the offer: stored dismissed, never deleted) is open again: your words
    /// are never kept out of reach.
    fn reader_reopen_own(&mut self, cx: &gpui::App) {
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return;
        }
        let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_mut())
        else {
            return;
        };
        let offered = cx.try_global::<UndoList>();
        for a in b.annotations(path) {
            if a.state == State::Dismissed
                && a.kind.is_user()
                && offered.is_none_or(|l| l.of(a.id.as_str()).is_none())
            {
                // A write that fails leaves it for the next opening.
                let _ = b.restore(path, &a.id, State::Open);
            }
        }
    }

    /// Ends the offers once their note is not the page any more (Settings, the Graph, a list,
    /// the Trash): a deletion is final from there, as on opening another note.
    pub(crate) fn reader_end_undos_if_left(&mut self, cx: &mut gpui::App) {
        if !self.reader.offered.is_empty()
            && (self.view != crate::app::View::Doc || self.reader.doc != self.current)
        {
            self.reader_end_undos(cx);
        }
    }

    /// Takes a dismissal or a deletion back within the undo window.
    pub(crate) fn reader_undo(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.reader_switched(cx) {
            return;
        }
        let Some(gone) = cx.try_global::<UndoList>().and_then(|l| l.of(id)).cloned() else {
            return;
        };
        // the text the comments come back to, a pause in typing included
        self.reader_sync_due(cx);
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) else {
            return;
        };
        let mut failed = None;
        for (id, state) in &gone.was {
            if let Err(e) = b.restore(&path, &AnnotationId::new(id.as_str()), *state) {
                failed = Some((id.clone(), e.friendly()));
            }
        }
        match failed {
            // the offer stays, to be pressed again
            Some((id, why)) => self.reader_card_failed(&id, false, why, cx),
            None => cx.global_mut::<UndoList>().forget(id),
        }
        self.reader_refresh(cx);
    }

    /// "Fewer like this?": yes turns the kind off in the reader's settings.
    pub(crate) fn reader_fewer(&mut self, yes: bool, cx: &mut Context<Self>) {
        if let (true, Some(k)) = (yes, self.reader.fewer) {
            // The answer is a setting, not a session state (A09-14): the Delu page shows the kind
            // off, every window's bridge follows (set_pref -> reader_apply_prefs), and a later
            // settings change or a relaunch keeps it off.
            if crate::delu_settings::KINDS
                .iter()
                .any(|(kind, _)| *kind == k)
            {
                self.set_pref(
                    |p| {
                        p.reader.turn_off(k);
                    },
                    cx,
                );
            } else if let Some(b) = self.reader.bridge.as_mut() {
                // a kind the Delu page does not list has no setting to keep
                b.disable_kind(k);
            }
        }
        self.reader.fewer = None;
        cx.notify();
        self.reader_notify_margin(cx);
    }

    /// Opens the reply field under a note (R).
    pub(crate) fn reader_begin_reply(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        // With no AI nothing could answer: Argue back leads to Set up, not to a field.
        if self.reader.refusal.is_some()
            && crate::delu_settings::in_use_provider(&crate::settings::prefs().reader).is_none()
        {
            self.open_settings(crate::settings::Page::Reader, cx);
            return;
        }
        // The field being left keeps its words as that note's draft; the
        // field being opened shows its own draft again.
        self.reader_keep_drafts(cx);
        self.reader.selected = Some(id.to_owned());
        self.reader.replying = Some(id.to_owned());
        crate::delu_face::play(crate::delu_face::Moment::Perk, cx);
        let draft = self.reader.drafts.get(id).cloned().unwrap_or_default();
        self.reader
            .reply_field
            .update(cx, |f, cx| f.set_text(&draft, cx));
        let f = self.reader.reply_field.focus_handle(cx);
        window.focus(&f, cx);
        // a phone keyboard the drawer took down leaves the field focused without an IME; ask
        // for it inside this gesture (the palette's B4 rule; a no-op off Android/iOS)
        window.request_virtual_keyboard();
        #[cfg(test)]
        {
            self.mobile.keyboard_requests = self.mobile.keyboard_requests.wrapping_add(1);
        }
        self.reader_refresh(cx);
    }

    /// The reply field's ↩, and the touch card's send arrow (QA 50 P2-2).
    pub(crate) fn reader_submit_reply(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.reader.replying.clone() else {
            return;
        };
        let body = self.reader.reply_field.read(cx).text.to_string();
        if body.trim().is_empty() {
            return;
        }
        // Stored, the field clears itself; held for the consent sheet or refused, the words stay
        // in it and are saved.
        self.reader_reply(&id, &body, cx);
        self.reader_keep_drafts(cx);
    }

    /// Whether the note on screen holds the comment `id`.
    pub(crate) fn reader_has_card(&mut self, id: &str, cx: &mut gpui::App) -> bool {
        if self.reader_switched(cx) {
            return false;
        }
        let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_ref())
        else {
            return false;
        };
        b.annotations(path).iter().any(|a| a.id.as_str() == id)
    }

    /// Argue back: the author's words and the model's answer join the thread. These are the
    /// author's own words, so the send starts even while the note is being read and while three
    /// notes are; false only when it cannot start (no note open, no bridge, no provider can
    /// answer, or the bridge refused the words).
    pub(crate) fn reader_reply(&mut self, id: &str, body: &str, cx: &mut Context<Self>) -> bool {
        if self.reader_switched(cx) {
            return false;
        }
        let Some(path) = self.reader.path.clone() else {
            return false;
        };
        let Some(key) = self.reader.note_key().map(str::to_owned) else {
            return false;
        };
        // Nothing is sent while the sheet is unanswered; Turn on Delu runs this reply once.
        self.reader_sync_client(cx);
        if crate::delu_consent::request(
            crate::delu_consent::Action::Reply {
                id: id.to_owned(),
                body: body.to_owned(),
            },
            cx,
        ) {
            // Still the person's words until the reply is stored: kept as this card's draft,
            // whatever they answer and whatever happens to the note meanwhile.
            self.reader.drafts.insert(id.to_owned(), body.to_owned());
            self.reader_keep_drafts(cx);
            cx.notify();
            return true;
        }
        if let Some(why) = self.reader.refusal.clone() {
            // No provider can answer: say so now, as Check me does, and keep the author's
            // words in the reply field (reader_reply returning false) instead of storing
            // them against a send that can only fail later and silently.
            self.reader_refusal(&why, cx);
            return false;
        }
        let Some(b) = self.reader.bridge.as_mut() else {
            return false;
        };
        // Two phases: the author's words are stored at once, the model answers over the network.
        let pending = match b.start_reply(&path, &AnnotationId::new(id), body) {
            Ok(p) => p,
            Err(e) => {
                self.reader_card_failed(id, true, e.friendly(), cx);
                self.reader_refresh(cx);
                return false;
            }
        };
        if self
            .reader
            .card_failed
            .as_ref()
            .is_some_and(|(f, _)| f == id)
        {
            self.reader.card_failed = None;
        }
        let client = b.client();
        let test_double = self.reader.test_double;
        let (stop, stopped) = futures::channel::oneshot::channel();
        let call_id = self.reader.begin_reply(&key, self.reader.top.clone(), stop);
        self.reader.set_line_at(&key, None);
        // The words are in the note's log now: the draft has done its job, and a field still
        // holding them clears (one typed on since keeps what it holds).
        // Newer words for the same card (another window's) stay its draft.
        if self.reader.drafts.get(id).is_some_and(|d| d == body) {
            self.reader.drafts.remove(id);
        }
        if self.reader.replying.as_deref() == Some(id)
            && self.reader.reply_field.read(cx).text == body
        {
            self.reader
                .reply_field
                .update(cx, |f, cx| f.set_text("", cx));
        }
        self.reader_keep_drafts(cx);
        self.reader_refresh(cx);
        cx.spawn(async move |this, cx| {
            let t0 = super::clock::now_ms();
            let call = async {
                #[cfg(not(target_family = "wasm"))]
                {
                    let p = pending.clone();
                    cx.background_executor()
                        .spawn(async move { p.call(&*client).await })
                        .await
                }
                #[cfg(target_family = "wasm")]
                {
                    pending.call(&*client).await
                }
            };
            // The status window's Stop drops the call like a run's; the author's
            // reply is already in the thread and stays.
            let result = match futures::future::select(
                std::pin::pin!(call),
                std::pin::pin!(stopped),
            )
            .await
            {
                futures::future::Either::Left((result, _)) => Some(result),
                futures::future::Either::Right(_) => None,
            };
            let Some(result) = result else {
                // the stop already ended the reply in the UI
                let _ = this.update(cx, |w, cx| w.reader_reply_stopped(&key, call_id, cx));
                return;
            };
            if test_double {
                cx.background_executor().timer(TEST_LATENCY).await;
            }
            let ms = super::clock::now_ms().saturating_sub(t0);
            let _ = this.update(cx, |w, cx| {
                w.reader_reply_done(&key, call_id, pending, ms, result, cx)
            });
        })
        .detach();
        true
    }

    /// An answer's call ended because Stop took it: its place ends, and the line follows
    /// the note it belonged to. Nothing is stored or shown.
    fn reader_reply_stopped(&mut self, key: &str, call_id: u64, cx: &mut Context<Self>) {
        self.reader.settle_reply(key, call_id);
        if self.note_is_open(key) {
            self.reader_refresh(cx);
        }
        self.reader.prune_parked();
    }

    /// One answer landed. After Stop it is late: the call is counted (it was made) but
    /// neither stored nor shown; otherwise it joins its note's thread as before.
    fn reader_reply_done(
        &mut self,
        key: &str,
        call_id: u64,
        pending: delu_reader::PendingReply,
        ms: u64,
        result: Result<delu_ai::CompletionResponse, delu_ai::LlmError>,
        cx: &mut Context<Self>,
    ) {
        let open = self.note_is_open(key);
        let reply_top = self.reader.reply_top(key);
        let late = self.reader.settle_reply(key, call_id);
        let top = reply_top.unwrap_or_else(|| self.reader.top.clone());
        let model = result
            .as_ref()
            .ok()
            .and_then(|r| (!r.model.is_empty()).then(|| r.model.clone()))
            .unwrap_or_else(|| pending.request().model.model.clone());
        self.reader_log_call(
            "argue_back",
            &model,
            ms,
            None,
            pending.request().model.provider.is_local(),
            &result,
        );
        if let (Ok(r), false) = (&result, self.reader.test_double) {
            self.reader_spend(
                &model,
                &r.usage,
                pending.request().model.provider.is_local(),
                cx,
            );
        }
        // A late answer is counted above but never stored or shown: the person
        // stopped it, and its own words are the last thing in the thread.
        if !late {
            let ann_id = pending.annotation_id().to_string();
            let reply = self
                .reader
                .bridge_for(top.as_deref())
                .map(|b| b.finish_reply(pending, result));
            match reply {
                Some(Ok(o)) => match o.ai_error {
                    Some(e) => {
                        self.reader_note_model_refused(&e, cx);
                        let why = crate::delu_settings::llm_failure_line(
                            &crate::settings::prefs().reader,
                            &e,
                        );
                        self.reader_trouble_at(key, why, cx);
                    }
                    None => {
                        self.reader.set_line_at(key, None);
                        self.reader_card_saved(&ann_id, cx);
                    }
                },
                Some(Err(e)) => self.reader_card_failed(&ann_id, false, e.friendly(), cx),
                None => {}
            }
        }
        if open {
            self.reader_refresh(cx);
        }
        self.reader.prune_parked();
        self.reader_evaluate(cx);
    }

    /// Counts a call toward today's cap and keeps the total in the preferences.
    pub(crate) fn reader_spend(
        &mut self,
        model: &str,
        usage: &delu_ai::Usage,
        local: bool,
        cx: &mut Context<Self>,
    ) {
        let now = super::clock::now_ms();
        self.reader
            .spend
            .borrow_mut()
            .record(now, model, usage, local);
        let (day, micro, runs) = self.reader.spend.borrow().snapshot(now);
        self.set_pref(
            |p| {
                p.reader.spent_day = day;
                p.reader.spent_micro = micro;
                p.reader.spent_runs = runs;
            },
            cx,
        );
    }

    /// Adds one call to the measurement log (`__delu.usageLog()`).
    pub(crate) fn reader_log_call(
        &self,
        task: &'static str,
        model: &str,
        ms: u64,
        first_card_ms: Option<u64>,
        local: bool,
        result: &Result<delu_ai::CompletionResponse, delu_ai::LlmError>,
    ) {
        let usage = result.as_ref().map(|r| r.usage).unwrap_or_default();
        // Cards are stamped before the call ends; keep the log's invariant even with a coarse clock.
        let first_card_ms = first_card_ms.map(|f| f.min(ms));
        // `local` is the provider that ran it, captured at the run's start.
        let cost_micro = super::runtime::logged_cost(model, &usage, local);
        super::decide::log_call(super::decide::Call {
            at_ms: super::clock::now_ms(),
            task,
            model: model.to_owned(),
            ms,
            first_card_ms,
            usage,
            cost_micro,
            error: result.as_ref().err().map(ToString::to_string),
        });
    }

    /// Asks the decision model about the settled paragraphs it has not seen. True while an answer is
    /// awaited: the caller must not tick, and the answer's arrival evaluates again. Any failure lets
    /// the paragraph through (the gate fails open).
    fn reader_ask_decision(&mut self, now: u64, cx: &mut Context<Self>) -> bool {
        let Some((egress, _)) = self.reader.llm.clone() else {
            return false;
        };
        let Some(key) = self.reader.note_key().map(str::to_owned) else {
            return false;
        };
        // The gate waits for the note's own read, and adds no fourth note.
        if self.reader.runs.contains_key(&key)
            || (!self.reader.note_active(&key) && self.reader.active_notes() >= MAX_RUNS)
        {
            return false;
        }
        let (Some(path), Some(b), Some(d)) = (
            self.reader.path.clone(),
            self.reader.bridge.as_ref(),
            self.reader.decider.as_mut(),
        ) else {
            return false;
        };
        if d.busy {
            return true;
        }
        // The gate's plan limit is remembered until its reset: ask nothing
        // meanwhile and let the read run fail-open without it.
        if d.refused(now) {
            return false;
        }
        let pending: Vec<delu_ai::BlockText> = b
            .remote_blocks(&path, now)
            .into_iter()
            .filter(|t| !d.failed(t.block_id.as_str(), &t.text))
            .collect();
        if pending.is_empty() {
            return false;
        }
        d.busy = true;
        let (gate, gate_key_source) = (d.gate.clone(), d.key.clone());
        let title = path
            .rsplit('/')
            .next()
            .unwrap_or(&path)
            .trim_end_matches(".md")
            .to_owned();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut done = Vec::new();
            // The gate's key is read here, when the batch goes out; never earlier, and off the
            // UI thread (a keychain prompt must not freeze the window).
            let gate_key = match gate_key_source
                .get_in_background(cx.background_executor())
                .await
            {
                Ok(key) => key,
                Err(_) => {
                    // The key store did not answer. Nothing is asked of the gate, and nothing
                    // asks the store again by itself: the failure is the same stop a request
                    // would raise, until a person acts.
                    let _ = this.update(cx, |w, cx| w.reader_gate_key_unreachable(cx));
                    return;
                }
            };
            for t in pending {
                let t0 = super::clock::now_ms();
                let Some(gate_key) = gate_key.as_ref() else {
                    done.push(super::decide::Assessed {
                        block_id: t.block_id,
                        text: t.text,
                        outcome: delu_ai::RemoteOutcome::FailedOpen(
                            "no key for the decision model".into(),
                        ),
                        usage: None,
                        ms: 0,
                    });
                    continue;
                };
                let ask = Box::pin(gate.assess_measured(&*egress, gate_key, &t.text, &title));
                let limit = Box::pin(cx.background_executor().timer(DECISION_LIMIT));
                let (outcome, usage) = match futures::future::select(ask, limit).await {
                    futures::future::Either::Left((r, _)) => r,
                    futures::future::Either::Right(_) => (
                        delu_ai::RemoteOutcome::FailedOpen("decision model timed out".into()),
                        None,
                    ),
                };
                let ms = super::clock::now_ms().saturating_sub(t0);
                done.push(super::decide::Assessed {
                    block_id: t.block_id,
                    text: t.text,
                    outcome,
                    usage,
                    ms,
                });
            }
            let _ = this.update(cx, |w, cx| w.reader_decided(path, done, cx));
        })
        .detach();
        true
    }

    /// The decision gate could not read its key (the store did not answer). The refusal is
    /// already the key state's hold, raised by the read itself like for every other caller, so
    /// the gate is not asked again for the next paragraph and the system prompt does not come
    /// back by itself; this lets what shows the hold catch up.
    pub(crate) fn reader_gate_key_unreachable(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.reader.decider.as_mut() {
            d.busy = false;
        }
        self.reader_key_hold_changed(cx);
    }

    /// A caller met a store that did not answer (or one that was held answered): the hold
    /// is shown, and the next automatic work is looked at again.
    pub(crate) fn reader_key_hold_changed(&mut self, cx: &mut Context<Self>) {
        self.reader_settle_saved_keys(cx);
        self.reader_refresh_stopped(cx);
        self.reader_evaluate(cx);
    }

    fn reader_decided(
        &mut self,
        path: String,
        done: Vec<super::decide::Assessed>,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = self.reader.decider.as_mut() {
            d.busy = false;
        }
        let model = delu_ai::GO_DECISION_MODEL;
        for a in done {
            let usage = a
                .usage
                .as_ref()
                .map(super::decide::as_usage)
                .unwrap_or_default();
            let cost_micro = a
                .usage
                .map_or(0, |u| (u.list_cost_usd * 1_000_000.0).round() as u64);
            let error = match a.outcome {
                delu_ai::RemoteOutcome::Signals(s) => {
                    if let Some(b) = self.reader.bridge.as_mut() {
                        b.record_remote(&path, &a.block_id, delu_ai::content_hash(&a.text), s);
                    }
                    None
                }
                delu_ai::RemoteOutcome::FailedOpen(why) => {
                    let stamp = self.reader_stamp_now(cx);
                    let mut refused_until = None;
                    if let Some(d) = self.reader.decider.as_mut() {
                        d.fail(a.block_id.as_str(), &a.text);
                        d.refuse(&why, super::clock::now_ms());
                        refused_until = d.refused_until();
                    }
                    // The refusal survives a restart and a decider rebuild,
                    // device-local, under this choice's fingerprint.
                    if let Some(until) = refused_until {
                        self.set_pref(
                            |p| {
                                p.reader.gate_refused_until_ms = Some(until);
                                p.reader.gate_refused_stamp = stamp;
                            },
                            cx,
                        );
                    }
                    Some(why)
                }
                _ => None,
            };
            if !self.reader.test_double && usage.input > 0 {
                // The decision gate runs only on its cloud shapes; never local.
                self.reader_spend(model, &usage, false, cx);
            }
            super::decide::log_call(super::decide::Call {
                at_ms: super::clock::now_ms(),
                task: "gate",
                model: model.to_owned(),
                ms: a.ms,
                first_card_ms: None,
                usage,
                cost_micro,
                error,
            });
        }
        self.reader_evaluate(cx);
    }

    /// The pointer moved over an underline in the text.
    pub(crate) fn reader_hover_span(&mut self, ann: Option<String>, cx: &mut Context<Self>) {
        if self.reader.hover != ann {
            self.reader.hover = ann;
            self.reader_sync_marks(cx);
            self.reader_notify_margin(cx);
        }
    }

    /// A card was hovered or clicked.
    pub(crate) fn reader_hover_card(&mut self, ann: Option<String>, cx: &mut Context<Self>) {
        self.reader_hover_span(ann, cx);
    }

    // Who has the keys (DESIGN.md, "Card keys"). The reader has three places for them: the card
    // keys, the comment field and the reply field. Each is tracked only on what is drawn with its
    // chips or its field, so the screen decides and nothing here guesses from state. A press on a
    // card or ⌥] / ⌥[ asks for the keys; anything that shows no chips cannot keep them.

    /// Whether the keys are on a card, in a comment field or in a reply field.
    fn reader_holds_keys(&self, window: &Window, cx: &gpui::App) -> bool {
        self.reader.focus.is_focused(window)
            || matches!(
                self.writing(window, cx),
                Some(Writing::OwnNote | Writing::Reply)
            )
    }

    /// What is being typed in, of the places that get the phone's writing bar: the one answer
    /// for the bar, the room kept for it and who ⌘Z belongs to. Search, rename and the
    /// settings' fields are none of these.
    pub(crate) fn writing(&self, window: &Window, cx: &gpui::App) -> Option<Writing> {
        if self.reader.note_field.focus_handle(cx).is_focused(window) {
            Some(Writing::OwnNote)
        } else if self.reader.reply_field.focus_handle(cx).is_focused(window) {
            Some(Writing::Reply)
        } else {
            self.editor
                .as_ref()
                .is_some_and(|e| e.read(cx).touch_typing(window))
                .then_some(Writing::Note)
        }
    }

    /// The phone bar's Done, in your own note or a reply. Your note is saved, as its card's Done
    /// does. A reply is not sent (its arrow does that): its words wait as the card's draft. False
    /// when nothing was left: a save that failed keeps the field, its words and the keys.
    pub(crate) fn reader_done_writing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.writing(window, cx) {
            Some(Writing::OwnNote) => {
                if !self.reader_note_submit(cx) {
                    return false;
                }
                self.reader_focus_editor(window, cx);
                true
            }
            Some(Writing::Reply) => {
                self.reader_keep_drafts(cx);
                self.reader.replying = None;
                // the field goes, its card stays open: the keys are the card's again
                window.focus(&self.reader.focus, cx);
                self.reader_refresh(cx);
                self.reader_hand_back_keys(window, cx);
                true
            }
            Some(Writing::Note) | None => false,
        }
    }

    /// After an action that takes a card or a field away: the keys go to the text now, so a key
    /// pressed before the next frame lands there.
    pub(crate) fn reader_hand_back_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = &self.reader;
        let gone = if r.note_field.focus_handle(cx).is_focused(window) {
            r.editing.is_none()
        } else if r.reply_field.focus_handle(cx).is_focused(window) {
            r.replying.is_none()
        } else {
            // chips are drawn on a comment not dismissed, and on a Detached entry (which focus
            // mode tucks away when nothing is pinned)
            let chips = |id: &str| {
                r.cards
                    .iter()
                    .any(|c| c.id == id && c.state != State::Dismissed)
                    || (r.detached.iter().any(|d| d.id == id)
                        && (!r.calm || r.cards.iter().any(|c| c.state == State::Pinned)))
            };
            r.focus.is_focused(window) && !r.selected.as_deref().is_some_and(chips)
        };
        if gone {
            self.reader_focus_editor(window, cx);
        }
    }

    /// Gives the keys back to the text when the card or field that has them was not drawn: the net
    /// for a card that goes by itself (another window, a reload, another program). Called by the
    /// window's focus-lost listener, inside the draw that left it out; that draw asks for no
    /// other, so the caller does. False when the keys were not the reader's to give back.
    pub(crate) fn reader_settle_keys(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.view != crate::app::View::Doc || !self.reader_holds_keys(window, cx) {
            return false;
        }
        self.reader_focus_editor(window, cx);
        true
    }

    /// A press on a card or a Detached entry picks it. On the one already open it gives the
    /// card the keys back; with the keys already there it shuts it.
    pub(crate) fn reader_press_card(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shut = self.reader.selected.as_deref() == Some(id)
            && self.reader.focus.contains_focused(window, cx);
        let sheet = self.reader.sheet_alone;
        self.reader_select((!shut).then(|| id.to_owned()), window, cx);
        // unpicking an entry leaves the sheet it is listed in up
        self.reader.sheet_alone |= shut && sheet;
    }

    /// Shuts the open card for something that takes the keys over (the palette, the drawer).
    /// A card that had them lets go without going through the text, so the person's own
    /// selection stays as it was; from a comment or reply field the text still gets a caret.
    pub(crate) fn reader_shut_card_under(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        self.reader_select(None, window, cx);
    }

    /// Picks a note: opens it in the margin, highlights its span and gives its card the keys.
    /// `None` shuts the open one, the keys back in the text.
    pub(crate) fn reader_select(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reader_open_card(id, true, window, cx);
    }

    /// Opens a note with the keys in the text: a press on its underlined or highlighted words,
    /// the bar's button, the pill. Its card shows no key chips and typing goes into the note.
    pub(crate) fn reader_show(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.reader_open_card(Some(id), false, window, cx);
    }

    fn reader_open_card(
        &mut self,
        id: Option<String>,
        keys: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A comment not yet sent has no card to open: its field opens, with its words.
        if let Some(draft) = id.clone().filter(|id| own::is_draft_id(id))
            && self.reader.editing.as_ref() != Some(&draft)
            && !self.reader_switched(cx)
        {
            self.reader_edit_draft(&draft, window, cx);
            return;
        }
        // leaving a note you are writing keeps what is written (a comment not yet sent stays its
        // draft); the caret stays where it is, which after a press in the text is where it was pressed
        if self.reader.editing.is_some()
            && self.reader.editing != id
            && !self.reader_switched(cx)
            && self.reader_submit_editing(cx)
        {
            self.reader_refresh(cx);
        }
        // A Detached entry picked in the phone's sheet shows its chips there: the sheet stays.
        self.reader.sheet_alone = keys
            && self.layout_seen == crate::delu_mobile::Layout::Compact
            && (self.reader.sheet_alone || self.reader.selected.is_some())
            && id
                .as_deref()
                .is_some_and(|id| self.reader.detached.iter().any(|d| d.id == id));
        let opened = id.is_some() && self.reader.selected != id;
        self.reader.selected = id;
        // the words a note is about are never left folded away
        if let Some(block) = self
            .reader
            .live()
            .find(|c| Some(&c.id) == self.reader.selected.as_ref())
            .and_then(|c| c.block)
            && let Some(ed) = self.editor.clone()
        {
            ed.update(cx, |e, cx| {
                e.open_folds_around(crate::model::BlockId(block), cx)
            });
        }
        // a card or the phone sheet arriving is a playful moment: Delu perks up (its limiter decides)
        if opened {
            crate::delu_face::play(crate::delu_face::Moment::Perk, cx);
        }
        if self.reader.replying != self.reader.selected {
            // Choosing another card closes the reply field: its words stay
            // as that note's draft, to be shown again here.
            self.reader_keep_drafts(cx);
            self.reader.replying = None;
        }
        if self.reader.selected.is_some() {
            // a comment being written keeps the keys in its field
            let writing =
                self.reader.editing.is_some() && self.reader.editing == self.reader.selected;
            if !writing && !keys {
                self.reader_focus_editor(window, cx);
            } else if !writing {
                window.focus(&self.reader.focus, cx);
            }
        } else {
            self.reader_focus_editor(window, cx);
        }
        self.reader_sync_marks(cx);
        self.reader_notify_margin(cx);
        cx.notify();
    }

    /// Shows the bar's sentence where it can be seen: the phone's comments
    /// sheet (which carries it at the top, with or without comments), or
    /// the sentence popover beside the desktop bar.
    pub(crate) fn reader_show_sentence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_seen == crate::delu_mobile::Layout::Compact {
            // The sheet already carries the sentence at its top; only open
            // it when it is not up (a tap never closes what it was asked for).
            if self.reader.selected.is_none() && !self.reader.sheet_alone {
                self.reader_toggle_notes(window, cx);
            }
        } else if self.consent_banner_up(cx, cx.entity_id()) {
            // the banner already says it: go straight to what it offers
            crate::delu_consent::review(cx);
        } else {
            self.reader.stopped_open = true;
            cx.notify();
        }
    }

    /// The bar's Delu while the permission banner is on screen: the review
    /// opens. Comments tucked behind the margin toggle are shown instead.
    pub(crate) fn reader_permission_press(
        &mut self,
        comments_tucked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if comments_tucked && self.reader.comment_count() > 0 {
            self.reader_toggle_margin(window, cx);
        } else {
            crate::delu_consent::review(cx);
        }
    }

    /// The Delu button in the header (the status cluster). It always does
    /// something visible (PO-FINDINGS 77):
    /// - no comments on this note: open what helps next — Delu AI settings
    ///   when no provider is connected, else a popover with the last state
    ///   and Check me;
    /// - comments in a narrow window (no beside column): open the first
    ///   one, as the phone pill does; pressing again closes it;
    /// - comments beside the text: open the first one too (the column is
    ///   already standing there, so toggling it showed nothing).
    pub(crate) fn reader_toggle_margin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_soft_keyboard(window, cx);
        if self.light_old_format_line(cx) {
            return;
        }
        let first = self
            .reader
            .cards
            .iter()
            .find(|c| c.state != delu_annot::State::Dismissed)
            .map(|c| c.id.clone())
            .or_else(|| self.reader.detached.first().map(|d| d.id.clone()));
        let Some(first) = first else {
            if crate::settings::prefs().reader.provider
                == crate::delu_settings::Provider::NotConnected
            {
                self.reader.status_open = false;
                self.open_reader_settings(false, window, cx);
            } else {
                self.reader.stopped_open = false;
                self.reader.status_open = !self.reader.status_open;
                cx.notify();
            }
            return;
        };
        self.reader.status_open = false;
        // All that is left of the press would shut the card being written in: it opens nothing,
        // so the field stays open with its keys.
        if self.reader.selected.as_deref() == Some(first.as_str())
            && (self.reader.note_field.focus_handle(cx).is_focused(window)
                || self.reader.reply_field.focus_handle(cx).is_focused(window))
        {
            return;
        }
        let narrow = crate::delu_mobile::metrics::current_shape()
            != crate::delu_mobile::metrics::MarginShape::Column;
        if narrow {
            if self.reader.margin_open && self.reader.selected.as_deref() == Some(first.as_str()) {
                self.reader.margin_open = false;
                self.reader_select(None, window, cx);
            } else {
                self.reader.margin_open = true;
                self.reader_show(first, window, cx);
            }
        } else if self.reader.selected.as_deref() == Some(first.as_str()) {
            self.reader_select(None, window, cx);
        } else {
            self.reader_show(first, window, cx);
        }
        cx.notify();
    }

    /// The "N notes" pill and the count chip. Beside, in a panel or behind the toggle, they show or
    /// hide the margin; on a phone the margin is the glyph gutter, so they open the first note's
    /// sheet (or shut the open one).
    pub(crate) fn reader_toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_seen != crate::delu_mobile::Layout::Compact {
            return self.reader_toggle_margin(window, cx);
        }
        self.dismiss_soft_keyboard(window, cx);
        if self.light_old_format_line(cx) {
            return;
        }
        // The phone's comments sheet: shut the open one, else open the
        // first note's, else the sheet alone (the bar's sentence at its
        // top, the Detached list under it): every tap opens something.
        if self.reader.selected.is_some() || self.reader.sheet_alone {
            self.reader_select(None, window, cx);
        } else if let Some(first) = self
            .reader
            .cards
            .iter()
            .find(|c| c.state != State::Dismissed)
            .map(|c| c.id.clone())
        {
            self.reader_show(first, window, cx);
        } else if self.reader.detached.is_empty()
            && self.reader.comments_trouble == CommentsTrouble::None
            && self.consent_banner_up(cx, cx.entity_id())
        {
            // nothing to show and the banner says why: open the review
            crate::delu_consent::review(cx);
        } else {
            self.reader.sheet_alone = true;
            // The sheet shows no chips: the text has the keys (Esc and Back close it from there).
            self.reader_focus_editor(window, cx);
            self.reader_notify_margin(cx);
            cx.notify();
        }
    }

    /// Shuts the phone's Detached-only comments sheet. An entry in it that had the keys is no
    /// longer drawn, so the text has them.
    pub(crate) fn reader_close_detached_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reader.sheet_alone = false;
        if self.reader.selected.take().is_some() {
            self.reader_sync_marks(cx);
        }
        self.reader_hand_back_keys(window, cx);
        self.reader_notify_margin(cx);
        cx.notify();
    }

    fn reader_notify_margin(&self, cx: &mut gpui::App) {
        // Deferred: this runs from the margin's own key and click handlers, which hold it mutably.
        if let Some(m) = self.reader.margin.clone() {
            cx.defer(move |cx| m.update(cx, |_, cx| cx.notify()));
        }
    }

    /// The title and date of the note with frontmatter `id`, from the library itself, for a source the mirror's
    /// sample does not hold. Every note of the open library is read once (only the ones with an id are kept).
    /// A source may sit in a folder (`meta.folder`): the earlier notes of the demo library all do, and
    /// filtering them out left the card without its date (QA 47 item 6). `top` still keeps it to the
    /// library the reader works in.
    pub(crate) fn library_title_of(&self, id: &str) -> Option<(String, Option<String>)> {
        let mut cache = self.reader.lib_ids.borrow_mut();
        let ids = cache.get_or_insert_with(|| {
            let top = self.reader.top.as_deref();
            super::state::titles_by_id(
                self.entries
                    .iter()
                    .filter(|e| {
                        Some(e.top.as_str()) == top
                            && e.meta.markdown
                            && !e.meta.local()
                            && e.meta.kind.is_doc()
                    })
                    .filter_map(|e| {
                        let p = self.store.file_path(&e.key())?;
                        if delu_doc::vfs::metadata(&p).ok()?.len() > MIRROR_BYTES {
                            return None;
                        }
                        Some((
                            crate::settings::display_title(&e.title),
                            delu_doc::vfs::read_to_string(&p).ok()?,
                        ))
                    }),
            )
        });
        ids.get(id).cloned()
    }

    /// Splices the mirror's queued note ids into the real files (a minted
    /// id, a migrated legacy log's id, a duplicate repair loser's removal):
    /// the file's frontmatter is the durable identity, the mirror only
    /// proposes. Best-effort and silent on the status line — a failure is
    /// logged; the annotation log still holds the cards.
    /// Feeds the bridge's in-memory note-id reservations to the store, so
    /// a move records the id even before its line reaches the file.
    pub(crate) fn reader_drain_reservations(&mut self) {
        let Some(top) = self.reader.top.clone() else {
            return;
        };
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        for (path, did) in b.take_reservations() {
            self.store.reserve_note_id(&top, &path, &did);
        }
    }

    /// A finished check's appends landed in `from_top`'s log and settle
    /// carried them to where the note lives now: take them into that
    /// top's open bridge at once, so the panel shows the new cards
    /// without a restart.
    pub(crate) fn reader_refresh_settled(&mut self, did: &str, from_top: &Option<String>) {
        let Some(from) = from_top.as_deref() else {
            return;
        };
        let Some(from_dir) = self.store.top_path(from) else {
            return;
        };
        let (end, as_did) = delu_doc::store::resolve_move_chain(&from_dir, did);
        if end == from_dir {
            return;
        }
        let Some(dest_key) = self.store.top_key_for_dir(&end) else {
            return;
        };
        let Some(db) = self.reader.bridge_for(Some(&dest_key)) else {
            return;
        };
        db.refresh_log(&as_did);
        if let Some(path) = db.path_of_id(&as_did)
            && let Ok(text) = delu_doc::vfs::read_to_string(end.join(&path))
        {
            let _ = db.sync_note(&path, &text);
        }
    }

    /// Kicks the settle backlog onto the background executor: this thread
    /// only decides (plans jobs — records, carriers, stamps, the shown
    /// note first) and books results; reading, unioning and verifying
    /// log files happens out there with no store borrowed. On completion
    /// it re-plans and continues by itself until nothing is left, then
    /// stops — no timer at rest. The repair sweep (watcher batches,
    /// syncs, opens) is what kicks it.
    pub(crate) fn reader_spawn_settle(&mut self, cx: &mut Context<Self>, fresh: bool) {
        if self.reader.settling {
            if fresh {
                self.reader.settle_fresh_pending = true;
            }
            return;
        }
        // A fresh kick (a sweep: watcher batch, sync, open — or a write
        // that just landed) clears the failed set; a job that failed in
        // the last pass is then tried once more, warned once per pass.
        // The chain's own re-kick passes `false` and keeps exclusions, so
        // a persistently failing id stops the chain (plan empty) instead
        // of spinning, and the rest of the backlog still gets its turn.
        if fresh || std::mem::take(&mut self.reader.settle_fresh_pending) {
            self.reader.settle_failed.clear();
        }
        let priority = self
            .reader
            .bridge
            .as_ref()
            .zip(self.reader.path.as_deref())
            .and_then(|(b, p)| b.note_id_at(p));
        let jobs = self
            .store
            .plan_settle(priority.as_deref(), &self.reader.settle_failed);
        if jobs.is_empty() {
            return;
        }
        self.reader.settling = true;
        cx.spawn(async move |this, cx| {
            let results: Vec<(delu_doc::store::SettleJob, bool)> = cx
                .background_executor()
                .spawn(async move {
                    jobs.into_iter()
                        .map(|job| {
                            let ok = delu_doc::store::settle_job_file(&job).is_ok();
                            (job, ok)
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.reader.settling = false;
                for (job, ok) in &results {
                    if !ok {
                        this.reader.settle_failed.insert(job.did.clone());
                    }
                }
                this.store.apply_settled(&results);
                // The shown note's cards may have settled into this top.
                if let Some(path) = this.reader.path.clone()
                    && let Some(b) = this.reader.bridge.as_mut()
                    && let Some(did) = b.note_id_at(&path)
                {
                    b.refresh_log(&did);
                    if let Some(text) = b.text_of(&path).map(str::to_owned) {
                        let _ = b.sync_note(&path, &text);
                    }
                }
                this.reader_spawn_settle(cx, false);
            });
        })
        .detach();
    }

    pub(crate) fn reader_drain_id_writes(&mut self) {
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        for (path, id) in b.drain_id_writes() {
            let Some(key) = self
                .entry_of_reader_path(&path)
                .map(crate::store::Entry::key)
            else {
                continue;
            };
            let entry = key.id();
            if let Err(e) = self.store.with(Some(&key), |s| {
                s.set_note_id(entry, id.as_deref()).map(|_| ())
            }) {
                crate::logging::write(&format!("Could not set the id of note {entry}: {e:#}"));
            }
        }
    }

    /// Rebuilds the cards from the stored annotations and puts the marks into the editor.
    pub(crate) fn reader_refresh(&mut self, cx: &mut Context<Self>) {
        self.reader_drain_id_writes();
        self.comment_counts_follow(cx);
        self.mobile_check_sync(cx);
        // The panel belongs to `doc`. A refresh arriving for any other note
        // (a late result, the editor just swapped out) must not rebuild it
        // from this editor's text under that note's path: swap the state
        // out whole and stop. `reader_open` repopulates it for the new note.
        if self.reader_switched(cx) {
            return;
        }
        if let Some(entry) = self.current.clone() {
            self.share_commented(&entry, cx);
        }
        // The comments hidden with their Undo still on offer, and the state each had.
        let offered: std::collections::HashMap<String, State> = cx
            .try_global::<UndoList>()
            .into_iter()
            .flat_map(UndoList::running)
            .map(|(id, was, _)| (id.to_owned(), was))
            .collect();
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_ref()) else {
            return;
        };
        // A comment with no word yet is only the field it is being written in:
        // nowhere else (another window, a later launch) is it one.
        let mut anns = b.annotations(&path);
        anns.retain(|a| {
            a.kind != Kind::Comment
                || !a.body.is_empty()
                || self.reader.editing.as_deref() == Some(a.id.as_str())
        });
        let pending = |a: &delu_annot::Annotation| {
            a.state == State::Dismissed && offered.contains_key(a.id.as_str())
        };
        // locate each quote in the editor's own text
        let texts = self.reader_block_texts(cx);
        let plain: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
        let drafts = self.reader_draft_places();
        let anchors = Self::reader_anchors(&anns, &drafts, &plain);
        // Detached: the log says so, or the text is no longer in the editor. Listed, never dropped.
        // A hidden one is judged by the state Undo would give it back.
        let lost = |a: &delu_annot::Annotation| {
            let state = offered
                .get(a.id.as_str())
                .copied()
                .filter(|_| pending(a))
                .unwrap_or(a.state);
            state != State::Dismissed
                && (state == State::Detached || !anchors.contains_key(a.id.as_str()))
        };
        // One entry per lost piece of text: the author's highlight on their
        // comment's words is the same entry (the comment under the quote),
        // its Re-attach and Delete acting on both notes.
        self.reader.detached = {
            let mut items: Vec<Detached> = Vec::new();
            let mut keys: Vec<(String, usize, usize, bool)> = Vec::new();
            for a in anns
                .iter()
                .filter(|a| lost(a) && self.reader.editing.as_deref() != Some(a.id.as_str()))
            {
                let key = (
                    a.anchor.exact.clone(),
                    a.anchor.start,
                    a.anchor.end,
                    pending(a),
                );
                let at = if a.kind == Kind::Highlight || a.kind == Kind::Comment {
                    keys.iter().position(|k| *k == key)
                } else {
                    None
                };
                match at {
                    Some(i) if items[i].kind == Kind::Comment && a.kind == Kind::Highlight => {
                        items[i].also.push(a.id.to_string());
                    }
                    Some(i) if items[i].kind == Kind::Highlight && a.kind == Kind::Comment => {
                        let mut item = Detached::from_annotation(a);
                        item.gone = pending(a);
                        item.also.push(items[i].id.clone());
                        item.also.append(&mut items[i].also);
                        items[i] = item;
                    }
                    _ => {
                        keys.push(key);
                        let mut item = Detached::from_annotation(a);
                        item.gone = pending(a);
                        items.push(item);
                    }
                }
            }
            items
        };
        // The deleted ones leave the list (and its counts) and keep their places for their lines.
        self.reader.detached_gone = self
            .reader
            .detached
            .iter()
            .enumerate()
            .filter(|(_, d)| d.gone)
            .map(|(at, d)| (at, d.clone()))
            .collect();
        self.reader.detached.retain(|d| !d.gone);
        self.reader.highlights = anns
            .iter()
            .filter(|a| a.kind == Kind::Highlight && a.state != State::Dismissed && !lost(a))
            .map(|a| Hl {
                id: a.id.to_string(),
                quote: a.anchor.exact.clone(),
                at: a.created_at,
                uncertain: a.state == State::Uncertain,
            })
            .collect();
        // the comment whose field is open is drawn whatever became of its words
        let editing = self.reader.editing.as_deref();
        let shown = |a: &delu_annot::Annotation| {
            if a.kind.is_user() {
                a.kind == Kind::Comment
                    && (editing == Some(a.id.as_str())
                        || matches!(
                            a.state,
                            State::Open
                                | State::Stale
                                | State::Uncertain
                                | State::Accepted
                                | State::Pinned
                        )
                        || pending(a))
            } else {
                // Stale stays visible (grey, "text changed"): BRIEF §4.3 and
                // design-notes Anchoring. Hiding it made a typed edit inside
                // the quote delete the card from the margin (beta.2 QA 2).
                matches!(
                    a.state,
                    State::Open | State::Stale | State::Uncertain | State::Accepted | State::Pinned
                ) || pending(a)
            }
        };
        let mut cards: Vec<Card> = anns
            .iter()
            .filter(|a| {
                shown(a)
                    && !self
                        .reader
                        .detached
                        .iter()
                        .chain(self.reader.detached_gone.iter().map(|(_, d)| d))
                        .any(|d| d.all_ids().iter().any(|i| i == a.id.as_str()))
            })
            .map(|a| {
                Card::from_annotation(a, &|id| {
                    source_title(b.note_title(id), || self.library_title_of(id.as_str()))
                })
            })
            .collect();
        // the comments written and not yet sent: cards of the draft store, no annotation behind
        // them (and not counted); the open field's is drawn whatever became of its words
        for (id, place) in &drafts {
            if anchors.contains_key(id) || editing == Some(id.as_str()) {
                cards.push(Card::draft(place));
            }
        }
        // focus mode keeps pinned notes only, and the one being written
        if self.reader.calm {
            cards.retain(|c| {
                c.state == State::Pinned
                    || self.reader.editing.as_ref() == Some(&c.id)
                    || self.reader.replying.as_ref() == Some(&c.id)
            });
        }
        for c in &mut cards {
            c.block = anchors
                .get(&c.id)
                .and_then(|(i, _)| texts.get(*i))
                .map(|(id, _)| *id);
            if c.state == State::Uncertain {
                c.hint = Some(Self::uncertain_hint(
                    c.block.and_then(|b| self.reader_heading_above(b, cx)),
                ));
            }
        }
        // cards in reading order (by the block holding the quote start)
        let order = |c: &Card| {
            anchors
                .get(&c.id)
                .map_or((usize::MAX, usize::MAX, 1), |(i, segs)| {
                    (
                        *i,
                        segs.first().map_or(0, |(_, r)| r.start),
                        if c.kind == Kind::Comment { 0 } else { 1 },
                    )
                })
        };
        cards.sort_by_key(order);
        // Fair point given in another window closes the open card here too, as it did there.
        // Not while it is being replied to: a narrow window and a phone draw the reply field on
        // the open card alone, so the rest of the sentence would go into the note.
        let accepted_elsewhere = self.reader.selected.as_ref().is_some_and(|s| {
            if self.reader.replying.as_ref() == Some(s) {
                return false;
            }
            let was = self.reader.cards.iter().find(|c| &c.id == s);
            was.is_some_and(|c| c.state != State::Accepted)
                && cards
                    .iter()
                    .any(|c| &c.id == s && c.state == State::Accepted)
        });
        if accepted_elsewhere {
            self.reader.selected = None;
        }
        self.reader.cards = cards;
        // "read to ¶N" from the session frontier (a text position, mapped
        // into the editor's blocks now); the furthest card is only a
        // display fallback for a fresh session with stored annotations and
        // never feeds any read decision.
        let frontier_number = b.read_frontier(&path).and_then(|f| {
            // The probe is the block text up to the frontier offset, so the
            // block holding the offset is the probe's last segment (a split
            // above it renumbers the display but not the covered text).
            let probe: String = if f.offset == 0 {
                f.block_text.clone()
            } else {
                f.block_text.chars().take(f.offset).collect()
            };
            let block_idx = if f.offset == 0 {
                anchor::locate_multi(&plain, &probe, "", "").map(|(i, _)| i)
            } else {
                anchor::locate_multi(&plain, &probe, "", "")
                    .and_then(|(_, segs)| segs.last().map(|(i, _)| *i))
            };
            block_idx
                .and_then(|i| texts.get(i))
                .and_then(|(id, _)| self.reader_paragraph_number(*id, cx))
        });
        self.reader.read_to = frontier_number.or_else(|| {
            let last = self
                .reader
                .cards
                .iter()
                .filter(|c| !c.is_own())
                .filter_map(|c| c.block)
                .max_by_key(|b| texts.iter().position(|(id, _)| id == b));
            last.and_then(|bl| self.reader_paragraph_number(bl, cx))
        });
        // A picked Detached entry stays picked (no sheet shows one on a phone).
        if self.reader.selected.as_ref().is_some_and(|s| {
            !self.reader.cards.iter().any(|c| &c.id == s)
                && (self.layout_seen == crate::delu_mobile::Layout::Compact
                    || !self.reader.detached.iter().any(|d| &d.id == s))
        }) {
            self.reader.selected = None;
        }
        // Another window dismissed or deleted the card this one had open: it lets go of it too.
        let gone = |id: &str| {
            self.reader
                .cards
                .iter()
                .any(|c| c.id == id && c.state == State::Dismissed)
        };
        let replying_gone = self.reader.replying.as_deref().is_some_and(&gone);
        let editing_gone = self.reader.editing.as_deref().is_some_and(&gone);
        let selected_gone = self.reader.selected.clone().filter(|s| gone(s));
        // the words in its field are saved into the comment, so Undo brings them back with it
        if editing_gone {
            self.reader_submit_editing(cx);
        }
        if replying_gone {
            self.reader_keep_drafts(cx);
            self.reader.replying = None;
        }
        if let Some(id) = selected_gone {
            self.reader_let_go(&id);
        }
        self.reader_sync_marks_with(&texts, &anchors, cx);
        self.reader_notify_margin(cx);
        cx.notify();
    }

    /// The 1-based number of paragraph block `id` among the note's plain text blocks.
    fn reader_paragraph_number(&self, id: u64, cx: &gpui::App) -> Option<usize> {
        let ed = self.editor.as_ref()?;
        let (mut n, mut found) = (0, None);
        ed.read(cx).core.doc.for_each_block(|b| {
            if matches!(b.kind, BlockKind::Text) && !b.text.text.is_empty() {
                n += 1;
            }
            if b.id.0 == id && found.is_none() {
                found = Some(n);
            }
        });
        found.filter(|n| *n > 0)
    }

    /// The hint on a doubtful anchor's card. It names where the note sits now (the heading
    /// above the best candidate), not where it belongs: the runner-up candidate is not
    /// known here, so promising the note belongs under this heading would mislead.
    fn uncertain_hint(heading: Option<String>) -> String {
        match heading {
            Some(h) => crate::localized_format!(
                "它当前位于\u{201c}{}\u{201d}之下；相似段落另有其处。",
                "Shown under \u{201c}{}\u{201d}; a lookalike paragraph is elsewhere.",
                h
            ),
            None => crate::settings::tr("两段文字很像。", "Two paragraphs read alike.").to_string(),
        }
    }

    /// The heading above block `id` (its own text when it is one): where a doubtful
    /// anchor currently sits (BRIEF §4.3).
    fn reader_heading_above(&self, id: u64, cx: &gpui::App) -> Option<String> {
        let ed = self.editor.as_ref()?;
        let (mut heading, mut found) = (None::<String>, None::<Option<String>>);
        ed.read(cx).core.doc.for_each_block(|b| {
            if found.is_some() {
                return;
            }
            let own = matches!(b.kind, BlockKind::Heading { .. });
            if b.id.0 == id {
                found = Some(if own {
                    Some(b.text.text.trim().to_string())
                } else {
                    heading.clone()
                });
            } else if own && !b.text.text.trim().is_empty() {
                heading = Some(b.text.text.trim().to_string());
            }
        });
        found.flatten().filter(|h| !h.is_empty())
    }

    fn reader_block_texts(&self, cx: &gpui::App) -> Vec<(u64, String)> {
        let Some(ed) = &self.editor else {
            return vec![];
        };
        let mut out = vec![];
        ed.read(cx).core.doc.for_each_block(|b| {
            if !matches!(b.kind, BlockKind::Code { .. }) && !b.text.text.is_empty() {
                out.push((b.id.0, b.text.text.clone()));
            }
        });
        out
    }

    fn reader_sync_marks(&mut self, cx: &mut Context<Self>) {
        // Marks are drawn into the open editor from the panel's note: never
        // write one note's marks into another note's editor.
        if self.reader_switched(cx) {
            return;
        }
        let texts = self.reader_block_texts(cx);
        let plain: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_ref()) else {
            return;
        };
        let anchors =
            Self::reader_anchors(&b.annotations(&path), &self.reader_draft_places(), &plain);
        self.reader_sync_marks_with(&texts, &anchors, cx);
    }

    /// Where each annotation and each comment not yet sent sits in the editor's block texts.
    fn reader_anchors(
        anns: &[delu_annot::Annotation],
        drafts: &[(String, own::Place)],
        plain: &[&str],
    ) -> std::collections::HashMap<String, (usize, Vec<(usize, std::ops::Range<usize>)>)> {
        let placed = anns.iter().filter_map(|a| {
            anchor::locate_multi(plain, &a.anchor.exact, &a.anchor.prefix, &a.anchor.suffix)
                .map(|l| (a.id.to_string(), l))
        });
        let unsent = drafts.iter().filter_map(|(id, p)| {
            anchor::locate_multi(plain, &p.selected, &p.before, &p.after).map(|l| (id.clone(), l))
        });
        placed.chain(unsent).collect()
    }

    /// The comments written and not yet sent in the open note: every unsent comment of the draft
    /// store, and the one whose field is open (its words may be emptied meanwhile).
    fn reader_draft_places(&self) -> Vec<(String, own::Place)> {
        let mut ids: Vec<&String> = self
            .reader
            .drafts
            .keys()
            .filter(|id| own::is_draft_id(id))
            .collect();
        if let Some(open) = self
            .reader
            .editing
            .as_ref()
            .filter(|id| own::is_draft_id(id))
            && !ids.contains(&open)
        {
            ids.push(open);
        }
        ids.sort();
        ids.into_iter()
            .filter_map(|id| own::Place::from_id(id).map(|p| (id.clone(), p)))
            .collect()
    }

    fn reader_sync_marks_with(
        &mut self,
        texts: &[(u64, String)],
        anchors: &std::collections::HashMap<String, (usize, Vec<(usize, std::ops::Range<usize>)>)>,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = self.editor.clone() else {
            return;
        };
        let active = self.reader.active();
        let mut by_block: std::collections::HashMap<u64, Vec<Mark>> =
            std::collections::HashMap::new();
        for c in self
            .reader
            .cards
            .iter()
            .filter(|c| c.state != State::Dismissed)
        {
            let Some((_, segs)) = anchors.get(&c.id) else {
                continue;
            };
            for (i, r) in segs {
                let Some((block, text)) = texts.get(*i) else {
                    continue;
                };
                // The mark paints only where its block text still equals its
                // quote, so a segment of a split quote carries its own slice:
                // the whole quote would skip both halves (beta.2 QA 1).
                let quote = text
                    .get(r.clone())
                    .map(str::to_owned)
                    .unwrap_or_else(|| c.quote.clone());
                by_block.entry(*block).or_default().push(Mark {
                    ann: c.id.clone(),
                    range: r.clone(),
                    kind: c.kind,
                    quote,
                    at: c.at,
                    // Stale underlines grey and dashed, like Uncertain (BRIEF §4.3).
                    uncertain: matches!(c.state, State::Uncertain | State::Stale),
                });
            }
        }
        for h in &self.reader.highlights {
            let Some((_, segs)) = anchors.get(&h.id) else {
                continue;
            };
            for (i, r) in segs {
                let Some((block, text)) = texts.get(*i) else {
                    continue;
                };
                let quote = text
                    .get(r.clone())
                    .map(str::to_owned)
                    .unwrap_or_else(|| h.quote.clone());
                by_block.entry(*block).or_default().push(Mark {
                    ann: h.id.clone(),
                    range: r.clone(),
                    kind: Kind::Highlight,
                    quote,
                    at: h.at,
                    uncertain: h.uncertain,
                });
            }
        }
        let highlights = self.reader.highlights.iter();
        let told = self
            .reader
            .cards
            .iter()
            .map(|c| {
                let told = match c.sub_label() {
                    Some(more) => format!("{}, {more}", c.label),
                    None => c.label.to_owned(),
                };
                (c.id.clone(), told)
            })
            .chain(highlights.map(|h| (h.id.clone(), "highlighted".to_owned())))
            .collect();
        let selected = self.reader.selected.clone();
        // Words that carry a mark do not join the title, where no comment would find them.
        let anchored = by_block
            .iter()
            .filter_map(|(block, marks)| {
                let end = marks.iter().map(|m| m.range.end).max()?;
                Some((crate::model::BlockId(*block), end))
            })
            .collect();
        ed.update(cx, |e, cx| {
            e.core.anchored = anchored;
            e.margin.by_block = by_block;
            e.margin.told = told;
            e.margin.active = active;
            e.margin.selected = selected;
            cx.notify();
        });
    }

    /// The keys go back to the text. Coming from a card or a field, a selection becomes a caret
    /// at its end: a letter must never replace words the person is not just then replacing. A press
    /// or a selection in the text has moved the keys there already, so it is left as it is.
    fn reader_focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.reader_holds_keys(window, cx);
        let Some(ed) = &self.editor else {
            return;
        };
        let f = ed.read(cx).focus.clone();
        if back {
            self.reader_note_to_caret(cx);
        }
        window.focus(&f, cx);
    }

    /// The note's selection becomes a caret at its end. Done as a comment or reply field takes
    /// the keys, and as they come back from a card: what is typed next in the note can only be
    /// put in, never over the words the comment is on (their mark still shows them).
    fn reader_note_to_caret(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &self.editor else {
            return;
        };
        ed.update(cx, |e, cx| {
            let end = e.core.ordered().1;
            e.core.block_sel = None;
            e.core.cell_sel = None;
            e.core.clear_extras();
            e.core.sel = crate::editor::core::Selection::caret(end);
            // Vim: a caret is not a Visual selection
            e.vim_after_pointer();
            cx.notify();
        });
    }

    /// Makes the mirror hold what is on screen now.
    fn reader_sync_now(&mut self, cx: &gpui::App) {
        self.reader.sync_due = None;
        if let Some((path, md)) = self.reader_note(cx)
            && self.reader_follow_rename(&path)
            && let Some(b) = &mut self.reader.bridge
        {
            let _ = b.sync_note(&path, &md);
        }
        if let Some(key) = self.reader.note_key().map(str::to_owned) {
            self.reader.set_line_at(&key, None);
        }
    }

    /// The selection as spans of the editor's text blocks: (block, byte range, the block's text),
    /// trimmed of surrounding spaces. A caret gives one empty span.
    fn reader_selection(&self, cx: &gpui::App) -> Vec<(u64, Range<usize>, String)> {
        let Some(ed) = &self.editor else {
            return vec![];
        };
        let ed = ed.read(cx);
        let (s, e) = ed.core.ordered();
        let (mut out, mut on) = (vec![], false);
        ed.core.doc.for_each_block(|b| {
            if b.id == e.block && !on && b.id != s.block {
                return;
            }
            if b.id == s.block {
                on = true
            }
            if !on {
                return;
            }
            let t = &b.text.text;
            if !matches!(b.kind, BlockKind::Code { .. }) && !t.is_empty() {
                let (mut a, mut z) = (
                    if b.id == s.block { s.offset } else { 0 },
                    if b.id == e.block { e.offset } else { t.len() },
                );
                a = a.min(t.len());
                z = z.clamp(a, t.len());
                if a < z
                    && let Some(sel) = t.get(a..z)
                {
                    a += sel.len() - sel.trim_start().len();
                    z -= sel.len() - sel.trim_end().len();
                }
                if t.is_char_boundary(a) && t.is_char_boundary(z) {
                    out.push((b.id.0, a..z.max(a), t.clone()));
                }
            }
            if b.id == e.block {
                on = false
            }
        });
        out
    }

    /// The highlights of the open note in the editor's coordinates.
    fn reader_existing_highlights(&self, cx: &gpui::App) -> Vec<Existing> {
        let Some(ed) = &self.editor else {
            return vec![];
        };
        ed.read(cx)
            .margin
            .by_block
            .iter()
            .flat_map(|(block, ms)| {
                ms.iter()
                    .filter(|m| m.kind == Kind::Highlight)
                    .map(|m| Existing {
                        id: m.ann.clone(),
                        block: *block,
                        range: m.range.clone(),
                    })
            })
            .collect()
    }

    /// An annotation of the given kinds whose span holds the caret: (id, block, range, block text).
    fn reader_mark_at_caret(
        &self,
        kind: Kind,
        cx: &gpui::App,
    ) -> Option<(String, u64, Range<usize>, String)> {
        let ed = self.editor.as_ref()?.read(cx);
        let (s, e) = ed.core.ordered();
        if s != e {
            return None;
        }
        let ms = ed.margin.by_block.get(&s.block.0)?;
        let m = ms
            .iter()
            .find(|m| m.kind == kind && m.range.start <= s.offset && s.offset <= m.range.end)?;
        let mut text = None;
        ed.core.doc.for_each_block(|b| {
            if b.id == s.block {
                text = Some(b.text.text.clone())
            }
        });
        Some((m.ann.clone(), s.block.0, m.range.clone(), text?))
    }

    /// ⌘⇧Y and ⌘⇧K are the same action on the author's own marks. Every exit has a reason: a
    /// failure goes to the worried mark on this note, not to a status line the shell can fold away.
    pub(crate) fn reader_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reader_annotate(Kind::Highlight, window, cx);
    }

    /// ⌘⇧K: a margin note of your own on the selection, or on the highlight under the caret; on a
    /// note under the caret it opens that note for editing.
    pub(crate) fn reader_margin_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reader_annotate(Kind::Comment, window, cx);
    }

    fn reader_annotate(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        if let Some(why) = self.reader_annotate_once(kind, window, cx) {
            self.reader_trouble(why, cx);
        }
        self.reader_refresh(cx);
    }

    fn reader_annotate_once(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.reader_switched(cx) {
            return Some("The reader is not ready yet".into());
        }
        self.reader_sync_now(cx);
        // After the sync: it may have followed a rename onto the new path.
        let Some(path) = self.reader.path.clone() else {
            return Some("Open a note first".into());
        };
        let spans = self.reader_selection(cx);
        if kind == Kind::Comment
            && let Some(id) = self.reader_own_comment_on(&spans, cx)
        {
            self.reader_edit_note(&id, window, cx);
            return None;
        }
        let mut targets = spans.clone();
        if kind == Kind::Comment && targets.iter().all(|(_, r, _)| r.is_empty()) {
            targets = self
                .reader_mark_at_caret(Kind::Highlight, cx)
                .map(|(_, b, r, t)| vec![(b, r, t)])
                .unwrap_or_default();
            if targets.is_empty() {
                return Some("Select the words the note is about first".into());
            }
        }
        // A margin note anchors to one passage in one block (F11): across paragraphs there is
        // no single anchor, and one empty note per paragraph would litter the margin silently.
        if kind == Kind::Comment {
            let mut blocks: Vec<u64> = targets
                .iter()
                .filter(|(_, r, _)| !r.is_empty())
                .map(|(b, _, _)| *b)
                .collect();
            blocks.dedup();
            if blocks.len() > 1 {
                return Some("Your note sits on one passage. Select within one paragraph".into());
            }
        }
        let portions: Vec<Portion> = targets
            .iter()
            .map(|(b, r, _)| Portion {
                block: *b,
                range: r.clone(),
            })
            .collect();
        let plan = if kind == Kind::Highlight {
            own::plan_highlight(&portions, &self.reader_existing_highlights(cx))
        } else {
            own::Plan {
                add: portions,
                remove: vec![],
            }
        };
        let mut why = None;
        // A comment is only words in their field until Done: its place, no annotation.
        let mut draft = None;
        {
            // Snapshot before the bridge borrow: failure lines are shared free
            // functions because `self` is borrowed here.
            let prefs = crate::settings::prefs().reader;
            let Some(b) = self.reader.bridge.as_mut() else {
                return Some("The reader is not ready yet".into());
            };
            for id in &plan.remove {
                if let Err(e) = b.remove(&path, &AnnotationId::new(id.as_str())) {
                    why = Some(crate::delu_settings::bridge_failure_line(&prefs, &e));
                }
            }
            for p in &plan.add {
                // A plan range is not necessarily a whole selected span: an overlap adds only its
                for (range, block_text) in Self::annotation_spans(&targets, p) {
                    let (sel, before, after) = (
                        &block_text[range.clone()],
                        &block_text[..range.start],
                        &block_text[range.end..],
                    );
                    let done = if kind == Kind::Comment {
                        // Done will anchor it here: find out now whether it can be.
                        b.check_anchor(&path, sel, before, after).map(|()| {
                            draft = Some(own::Place::new(sel, before, after));
                        })
                    } else {
                        b.annotate_user(&path, kind, sel, before, after, "")
                            .map(drop)
                    };
                    if let Err(e) = done {
                        why = Some(crate::delu_settings::bridge_failure_line(&prefs, &e));
                    }
                }
            }
        }
        if let Some(place) = draft {
            // the same words again find their draft, with what was typed on them
            self.reader_edit_draft(&place.id(), window, cx);
        }
        self.reader_drain_reservations();
        why
    }

    /// The spans of `targets` covered by a plan portion: a containing span is sliced, and a portion
    /// that crosses spans becomes one annotation per span, never a skipped gap.
    fn annotation_spans<'a>(
        targets: &'a [(u64, Range<usize>, String)],
        p: &Portion,
    ) -> Vec<(Range<usize>, &'a str)> {
        let mut out = vec![];
        for (block, r, text) in targets {
            if *block != p.block {
                continue;
            }
            let (mut start, mut end) = (r.start.max(p.range.start), r.end.min(p.range.end));
            if let Some(words) = text.get(start..end) {
                start += words.len() - words.trim_start().len();
                end -= words.len() - words.trim_end().len();
                if start < end {
                    out.push((start..end, text.as_str()));
                }
            }
        }
        out
    }

    /// Your comment on the words at the caret, or on exactly the selected words, whether or not
    /// its card or underline is drawn (focus mode draws neither).
    fn reader_own_comment_on(
        &self,
        spans: &[(u64, Range<usize>, String)],
        cx: &gpui::App,
    ) -> Option<String> {
        let [(block, sel, _)] = spans else {
            return None;
        };
        let texts = self.reader_block_texts(cx);
        let plain: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
        let (path, b) = (self.reader.path.as_deref()?, self.reader.bridge.as_ref()?);
        let on = |r: &Range<usize>| {
            if sel.is_empty() {
                r.start <= sel.start && sel.start <= r.end
            } else {
                r == sel
            }
        };
        b.annotations(path)
            .iter()
            .filter(|a| a.kind == Kind::Comment && a.state != State::Dismissed)
            .find(|a| {
                anchor::locate_multi(&plain, &a.anchor.exact, &a.anchor.prefix, &a.anchor.suffix)
                    .is_some_and(|(_, segs)| {
                        segs.iter()
                            .any(|(i, r)| texts.get(*i).is_some_and(|(id, _)| id == block) && on(r))
                    })
            })
            .map(|a| a.id.to_string())
    }

    /// Opens a note of your own for rewriting.
    pub(crate) fn reader_edit_note(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // from the stored comments: focus mode keeps no card for it until its field opens
        let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_ref())
        else {
            return;
        };
        let Some(body) = b
            .annotations(path)
            .iter()
            .find(|a| a.id.as_str() == id && a.kind == Kind::Comment && a.state != State::Dismissed)
            .map(|a| a.body.clone())
        else {
            return;
        };
        self.reader_begin_edit(id, &body, window, cx);
    }

    /// Opens the field of a comment not yet sent, with the words typed on it so far.
    fn reader_edit_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.reader.drafts.get(id).cloned().unwrap_or_default();
        self.reader_begin_edit(id, &words, window, cx);
    }

    fn reader_begin_edit(
        &mut self,
        id: &str,
        body: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        self.reader_stash_drafts(cx);
        if self.reader.editing.as_deref() == Some(id) {
            // Already editing this note: the words in the field are newer
            // than the card's stored body, so keep them and just take the
            // keys back (⌘⇧K on the same note must not replace them,
            // PO-FINDINGS item 59).
            let f = self.reader.note_field.focus_handle(cx);
            window.focus(&f, cx);
            window.request_virtual_keyboard();
            return;
        }
        // Another note is being written: its half-typed words are kept in
        // their own note before the field is replaced with these. When
        // that write fails the field is not replaced: the words stay
        // where they were being written.
        if !self.reader_submit_editing(cx) {
            let f = self.reader.note_field.focus_handle(cx);
            window.focus(&f, cx);
            window.request_virtual_keyboard();
            return;
        }
        self.reader_refresh(cx);
        self.reader.editing = Some(id.to_owned());
        self.reader.selected = Some(id.to_owned());
        self.reader.replying = None;
        self.reader.edit_before = body.trim().to_owned();
        self.reader.edit_kept = self.reader.edit_before.clone();
        self.reader
            .note_field
            .update(cx, |f, cx| f.set_text(body, cx));
        self.reader_refresh(cx);
        let f = self.reader.note_field.focus_handle(cx);
        window.focus(&f, cx);
        // a phone keyboard the drawer took down leaves the field focused without an IME; ask
        // for it inside this gesture (the palette's B4 rule; a no-op off Android/iOS)
        window.request_virtual_keyboard();
    }

    /// Enter or Done in the note field: keep the words. This is the one place a new comment is
    /// made (its words, no empty one before). True when they are saved (or nothing was being
    /// written): the caller may hand the keys back to the note. False when the save failed: the
    /// field, its words and the keys stay where they are.
    pub(crate) fn reader_note_submit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.reader_switched(cx) {
            return false;
        }
        let mut id = self.reader.editing.clone();
        if let Some(draft) = id.clone().filter(|id| own::is_draft_id(id)) {
            let Some(made) = self.reader_send_comment(&draft, cx) else {
                return false;
            };
            id = made;
        } else if !self.reader_submit_editing(cx) {
            return false;
        }
        self.reader_refresh(cx);
        self.reader_caret_after_saved_note(id.as_deref(), cx);
        true
    }

    /// Done on a comment not yet sent: its words become a comment of the note, and the draft
    /// is gone. Words that were emptied send nothing and keep nothing. `Some` when it is done
    /// (the new comment's id, if one was made); `None` when the write failed: the draft, the
    /// field and its keys stay for another try.
    fn reader_send_comment(
        &mut self,
        draft: &str,
        cx: &mut Context<Self>,
    ) -> Option<Option<String>> {
        // Nothing is written under a library's removed data.
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return Some(None);
        }
        let body = self.reader.note_field.read(cx).text.trim().to_owned();
        let mut made = None;
        if !body.is_empty() {
            let Some(place) = own::Place::from_id(draft) else {
                return Some(None);
            };
            // The mirror holds what is on screen before the words are anchored in it.
            self.reader_sync_now(cx);
            let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut())
            else {
                let why =
                    crate::settings::tr("无法保存你的注释", "Could not save your note").to_owned();
                self.reader_local_failure(why.clone(), cx);
                self.reader.comment_failed = Some((draft.to_owned(), why));
                return None;
            };
            match b.annotate_user(
                &path,
                Kind::Comment,
                &place.selected,
                &place.before,
                &place.after,
                &body,
            ) {
                Ok(id) => made = Some(id.to_string()),
                Err(e) => {
                    // The comment could not be saved: the card carries the line (and a flush
                    // its dialog), the field keeps its words and the keys for another try.
                    let why = e.friendly();
                    self.reader_local_failure(why.clone(), cx);
                    self.reader.comment_failed = Some((draft.to_owned(), why));
                    return None;
                }
            }
            self.reader_drain_reservations();
        }
        self.reader.comment_failed = None;
        self.reader.editing = None;
        self.reader.drafts.remove(draft);
        self.reader.selected = made.clone();
        self.reader_keep_drafts(cx);
        Some(made)
    }

    /// After a saved note of your own, a plain caret at the end of the
    /// commented words, nothing selected: typing or Return right after a
    /// comment must not replace the words it sits on.
    fn reader_caret_after_saved_note(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else {
            return;
        };
        ed.update(cx, |e, cx| {
            let at = id.and_then(|id| {
                e.margin.by_block.iter().find_map(|(block, ms)| {
                    ms.iter()
                        .find(|m| m.ann == id)
                        .map(|m| (*block, m.range.end))
                })
            });
            let caret = match at {
                Some((block, end)) => {
                    crate::editor::core::Pos::new(crate::model::BlockId(block), end)
                }
                None => e.core.sel.head,
            };
            e.core.block_sel = None;
            e.core.cell_sel = None;
            e.core.clear_extras();
            e.core.sel = crate::editor::core::Selection::caret(caret);
            e.vim_after_pointer();
            cx.notify();
        });
    }

    /// The person is done with the field (Return, Done, another comment,
    /// leaving the note, quitting): the words of a note of theirs go into it
    /// and the field closes; the words of a comment not yet sent stay its
    /// draft (only Done sends them, [`Self::reader_note_submit`]; an emptied
    /// field keeps nothing). True when nothing is being written, or the words
    /// are safely kept. The path is the note
    /// the field belongs to, so no guard may stop it at the last moment it is
    /// still current. Callers that act at the first press (quit, close,
    /// switch, replace) must not proceed over a false. Everything else that
    /// saves calls [`Self::reader_keep_editing`].
    pub(crate) fn reader_submit_editing(&mut self, cx: &mut Context<Self>) -> bool {
        self.reader_save_editing(true, cx)
    }

    /// Writes the words into their note and leaves the field as it is, with
    /// its words, caret and keys: a window or app switch, an autosave, a sync,
    /// a reload. All of these arrive through `flush`.
    pub(crate) fn reader_keep_editing(&mut self, cx: &mut Context<Self>) -> bool {
        self.reader_save_editing(false, cx)
    }

    /// A failed write (disk full, folder gone, no permission) keeps the words
    /// in the box and returns false: `flush` reports the failed save and its
    /// dialog's Try again retries here. Only an explicit discard (Esc or
    /// Cancel in the field, Give up in the dialog) lets the words go.
    fn reader_save_editing(&mut self, close: bool, cx: &mut Context<Self>) -> bool {
        // A half-typed reply is kept at the same moments.
        self.reader_keep_drafts(cx);
        // Nothing is written back under a library's removed data.
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return true;
        }
        let Some(id) = self.reader.editing.clone() else {
            return true;
        };
        if own::is_draft_id(&id) {
            // already kept as the draft above; the field only closes
            if close {
                self.reader.editing = None;
                if self.reader.selected.as_deref() == Some(id.as_str()) {
                    self.reader.selected = None;
                }
            }
            return true;
        }
        let Some(path) = self.reader.path.clone() else {
            return false;
        };
        let body = self.reader.note_field.read(cx).text.trim().to_owned();
        // Nothing typed since the last write: nothing is written again, and
        // words another window has saved meanwhile stay. A note cleared to
        // empty keeps its stored words.
        if !body.is_empty() && body != self.reader.edit_kept {
            let Some(b) = self.reader.bridge.as_mut() else {
                let why =
                    crate::settings::tr("无法保存你的注释", "Could not save your note").to_owned();
                self.reader_local_failure(why.clone(), cx);
                self.reader.comment_failed = Some((id, why));
                return false;
            };
            let ann = AnnotationId::new(id.as_str());
            let r = b.edit(&path, &ann, &body);
            if let Err(e) = r {
                // The comment could not be saved: the card carries the
                // line (and a flush its dialog), the field keeps its
                // words and the keys for another try. No trouble line:
                // no read failed, and the bar stays as it was.
                let why = e.friendly();
                self.reader_local_failure(why.clone(), cx);
                self.reader.comment_failed = Some((id, why));
                return false;
            }
            self.reader.edit_kept = body;
        }
        if self
            .reader
            .comment_failed
            .as_ref()
            .is_some_and(|(failed, _)| *failed == id)
        {
            self.reader.comment_failed = None;
        }
        if close {
            self.reader.editing = None;
        }
        true
    }

    /// The person lets the field's words go: a comment not yet sent goes with them (its
    /// draft), an older note gets back the words it had when the field opened (a save
    /// made meanwhile may have written newer ones). A note another window has
    /// rewritten since is left as it is.
    fn reader_take_back(&mut self, id: &str, cx: &mut Context<Self>) {
        if own::is_draft_id(id) {
            self.reader.drafts.remove(id);
            self.reader_keep_drafts(cx);
            return;
        }
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) else {
            return;
        };
        let ann = AnnotationId::new(id);
        let ours = b
            .annotations(&path)
            .iter()
            .any(|a| a.id == ann && a.body == self.reader.edit_kept);
        if !ours {
            return;
        }
        if self.reader.edit_kept == self.reader.edit_before {
            return;
        }
        if let Err(e) = b.edit(&path, &ann, &self.reader.edit_before) {
            self.reader_local_failure(e.friendly(), cx);
        }
    }

    /// Lets the note field's words go, by the author's choice only (the
    /// save-failed dialog's Give up).
    pub(crate) fn reader_drop_editing(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.reader.editing.take() else {
            return;
        };
        self.reader_take_back(&id, cx);
    }

    /// Leaving without the comment whose save failed: its words go (a comment
    /// not yet sent loses its draft), and the held-back flush (quit, switch,
    /// save) may proceed.
    pub(crate) fn reader_discard_failed_comment(&mut self, cx: &mut Context<Self>) {
        let Some((id, _)) = self.reader.comment_failed.take() else {
            return;
        };
        self.reader.editing = None;
        self.reader
            .note_field
            .update(cx, |f, cx| f.set_text("", cx));
        self.reader_take_back(&id, cx);
        self.reader_refresh(cx);
    }

    /// Esc in the note field.
    pub(crate) fn reader_note_cancel(&mut self, cx: &mut Context<Self>) {
        if self.reader_switched(cx) {
            return;
        }
        let Some(id) = self.reader.editing.take() else {
            return;
        };
        if self
            .reader
            .comment_failed
            .as_ref()
            .is_some_and(|(failed, _)| *failed == id)
        {
            self.reader.comment_failed = None;
        }
        self.reader_take_back(&id, cx);
        self.reader_refresh(cx);
    }

    /// Delete on a note of yours, a highlight, or a detached one.
    pub(crate) fn reader_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        self.reader_delete_all(std::slice::from_ref(&id.to_owned()), cx);
    }

    /// Delete the notes one press takes (every note a Detached entry stands for). They are hidden
    /// at once and Undo brings them back; the deletion is written when the offer closes
    /// ([`Self::reader_close_undos`]).
    pub(crate) fn reader_delete_all(&mut self, ids: &[String], cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        // A stale card from the note before must never delete from it (or
        // from this note) while another note is open.
        if self.reader_switched(cx) {
            return;
        }
        // Undo brings a half-typed reply back: saved before the card goes.
        self.reader_keep_drafts(cx);
        let Some(path) = self.reader.path.clone() else {
            return;
        };
        let was_detached = self
            .reader
            .detached
            .iter()
            .any(|d| d.all_ids().iter().any(|x| ids.contains(x)));
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        let anns = b.annotations(&path);
        let (mut was, mut failed) = (Vec::new(), None);
        for id in ids {
            let ann = AnnotationId::new(id.as_str());
            // gone already (another window, a second press): nothing to take
            let Some(state) = anns
                .iter()
                .find(|a| a.id == ann)
                .map(|a| a.state)
                .filter(|s| *s != State::Dismissed)
            else {
                continue;
            };
            match b.set_state(&path, &ann, State::Dismissed) {
                Ok(()) => was.push((id.clone(), state)),
                Err(e) => failed = Some((id.clone(), e.friendly())),
            }
        }
        if let Some((id, why)) = failed {
            self.reader_card_failed(&id, false, why, cx);
        }
        // The entry the failure was about is gone: its line goes
        // with it instead of staying "failed" in the header.
        if was_detached
            && !was.is_empty()
            && let Some(key) = self.reader.note_key().map(str::to_owned)
        {
            self.reader.clear_trouble_at(&key);
        }
        for (id, _) in &was {
            if self
                .reader
                .card_failed
                .as_ref()
                .is_some_and(|(f, _)| f == id)
            {
                self.reader.card_failed = None;
            }
            if self.reader.editing.as_deref() == Some(id.as_str()) {
                self.reader.editing = None;
            }
            if self
                .reader
                .comment_failed
                .as_ref()
                .is_some_and(|(failed, _)| failed == id)
            {
                self.reader.comment_failed = None;
            }
            if self.reader.replying.as_deref() == Some(id.as_str()) {
                self.reader.replying = None;
            }
            self.reader_let_go(id);
        }
        if !was.is_empty() {
            self.reader_offer_undo(was, true, cx);
        }
        self.reader_refresh(cx);
    }

    /// Attach the armed Detached notes (`reattach_pending`, chosen on a
    /// phone) to the text now selected. False when nothing is armed or
    /// nothing is selected.
    pub(crate) fn reader_attach_pending(&mut self, cx: &mut Context<Self>) -> bool {
        if self.reader.reattach_pending.is_empty() {
            return false;
        }
        if self
            .reader_selection(cx)
            .iter()
            .all(|(_, r, _)| r.is_empty())
        {
            return false;
        }
        let ids = std::mem::take(&mut self.reader.reattach_pending);
        for id in &ids {
            self.reader_reattach(id, cx);
        }
        true
    }

    /// Re-attach every note a Detached entry stands for onto the selection.
    /// On a phone with nothing selected the sheet covers the writing, so
    /// the words cannot be picked under it: the sheet lets go instead,
    /// armed (`reattach_pending`), and the selection bar's Attach here
    /// finishes the attach once the words are chosen.
    pub(crate) fn reader_reattach_all(
        &mut self,
        ids: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        let compact = self.layout_seen == crate::delu_mobile::Layout::Compact;
        let no_selection = self
            .reader_selection(cx)
            .iter()
            .all(|(_, r, _)| r.is_empty());
        if compact && no_selection && !ids.is_empty() {
            self.reader.reattach_pending = ids.to_vec();
            self.reader.sheet_alone = false;
            if self.reader.selected.is_some() {
                self.reader_select(None, window, cx);
            } else {
                self.reader_focus_editor(window, cx);
            }
            self.show_toast("Select the words it belongs to", cx);
            cx.notify();
            return;
        }
        for id in ids {
            self.reader_reattach(id, cx);
        }
    }

    /// Whether the note has a text selection right now (the detached
    /// panel dims its Re-attach button while it has none, off phones).
    pub(crate) fn reader_has_selection(&self, cx: &gpui::App) -> bool {
        self.reader_selection(cx)
            .iter()
            .any(|(_, r, _)| !r.is_empty())
    }

    /// Flashes the select-words sentence inside the detached entry it
    /// belongs to (PO-FINDINGS 80: said where the eye is, in the entry —
    /// never as a bare "failed" in the header, and nothing is written to
    /// the note's line here) and redraws the margin when the beat ends.
    fn flash_detached_hint(&mut self, id: &str, cx: &mut Context<Self>) {
        let beat = crate::design::motion::BEAT;
        self.reader.detached_hint_id = Some(id.to_owned());
        self.reader.detached_hint_until = super::clock::now_ms() + beat.as_millis() as u64;
        self.reader_notify_margin(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(beat).await;
            let _ = this.update(cx, |w, cx| {
                w.reader.detached_hint_id = None;
                w.reader_notify_margin(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// "Re-attach": a detached annotation moves onto the text now selected in the note.
    pub(crate) fn reader_reattach(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.reader_switched(cx) {
            return;
        }
        self.reader_sync_now(cx);
        // After the sync: it may have followed a rename onto the new path.
        let Some(path) = self.reader.path.clone() else {
            return;
        };
        let Some((_, r, text)) = self
            .reader_selection(cx)
            .into_iter()
            .find(|(_, r, _)| !r.is_empty())
        else {
            // Nothing selected: say it in the entry itself for one motion
            // beat, then let it be. The note's line is never touched, so
            // the header never says "failed" for a missing selection.
            self.flash_detached_hint(id, cx);
            return;
        };
        let Some(b) = self.reader.bridge.as_mut() else {
            return;
        };
        if let Err(e) = b.reattach(
            &path,
            &AnnotationId::new(id),
            &text[r.clone()],
            &text[..r.start],
            &text[r.end..],
        ) {
            self.reader_card_failed(id, false, e.friendly(), cx);
        } else if self
            .reader
            .card_failed
            .as_ref()
            .is_some_and(|(f, _)| f == id)
        {
            self.reader.card_failed = None;
        }
        self.reader_refresh(cx);
    }

    /// Opens or closes the Detached list.
    pub(crate) fn reader_toggle_detached(&mut self, cx: &mut Context<Self>) {
        self.reader.detached_open = !self.reader.detached_open;
        if !self.reader.detached_open
            && self
                .reader
                .selected
                .as_ref()
                .is_some_and(|s| self.reader.detached.iter().any(|d| &d.id == s))
        {
            self.reader.selected = None;
            self.reader_sync_marks(cx);
        }
        self.reader_notify_margin(cx);
    }

    /// Debug API: selects `quote` in the editor (the first match). False when it is not there.
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "debug-api")),
        expect(
            dead_code,
            reason = "debug-api: only the browser's __delu API selects a quote"
        )
    )]
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(
            dead_code,
            reason = "web-only: called by the browser's __delu debug API"
        )
    )]
    pub(crate) fn reader_debug_select(&mut self, quote: &str, cx: &mut Context<Self>) -> bool {
        let Some(ed) = self.editor.clone() else {
            return false;
        };
        let mut found = None;
        ed.read(cx).core.doc.for_each_block(|b| {
            if found.is_none()
                && let Some(at) = b.text.text.find(quote)
            {
                found = Some((b.id, at))
            }
        });
        let Some((id, at)) = found else { return false };
        ed.update(cx, |e, cx| {
            e.core.sel = crate::editor::core::Selection {
                anchor: crate::editor::core::Pos::new(id, at),
                head: crate::editor::core::Pos::new(id, at + quote.len()),
            };
            cx.notify();
        });
        true
    }

    /// The reader's state as JSON, for the debug API and tests.
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "debug-api")),
        expect(
            dead_code,
            reason = "debug-api: only the browser's __delu API reads debug state"
        )
    )]
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(
            dead_code,
            reason = "web-only: called by the browser's __delu debug API"
        )
    )]
    pub(crate) fn reader_debug_state(&self, cx: &mut Context<Self>) -> serde_json::Value {
        let painted = self
            .editor
            .as_ref()
            .map(|e| e.read(cx).margin.painted.clone());
        let rect = |id: &str| {
            painted.as_ref().and_then(|p| p.borrow().get(id).and_then(|r| r.first().copied())).map(|b| serde_json::json!({
            "x": f32::from(b.origin.x), "y": f32::from(b.origin.y), "w": f32::from(b.size.width), "h": f32::from(b.size.height)
        }))
        };
        let notes: Vec<_> = self.reader.cards.iter().map(|c| serde_json::json!({
            "id": c.id, "kind": format!("{:?}", c.kind), "label": c.label, "fallacy": c.fallacy, "state": format!("{:?}", c.state),
            "quote": c.quote, "title": c.title, "body": c.body, "question": c.question, "block": c.block,
            "selected": self.reader.selected.as_deref() == Some(c.id.as_str()), "rect": rect(&c.id),
            "blockTop": c.block.and_then(|b| self.editor.as_ref().and_then(|e| e.read(cx).margin.last_bounds.borrow().get(&crate::model::BlockId(b)).map(|r| f32::from(r.top())))),
            "thread": c.thread.iter().map(|l| serde_json::json!({"mine": l.mine, "body": l.body})).collect::<Vec<_>>(),
            "sources": c.sources.iter().map(|s| serde_json::json!({"noteId": s.note_id, "title": s.title, "date": s.date, "quote": s.quote})).collect::<Vec<_>>(),
        })).collect();
        serde_json::json!({
            "note": self.reader.path, "status": if self.reader.busy() { "reading" } else { "idle" },
            "statusText": self.reader.status_text(cx, cx.entity_id()), "reserve": self.reader.reserve.get(), "error": self.reader.error(), "notes": notes,
                        "undo": cx.try_global::<UndoList>().into_iter().flat_map(UndoList::running).map(|(id, ..)| id.to_owned()).collect::<Vec<_>>(),
            "fewer": self.reader.fewer.map(|k| format!("{k:?}")), "marginOpen": self.reader.margin_open,
            "highlights": self.reader.highlights.iter().map(|h| serde_json::json!({"id": h.id, "quote": h.quote})).collect::<Vec<_>>(),
            "detached": self.reader.detached.iter().map(|d| serde_json::json!({"id": d.id, "kind": format!("{:?}", d.kind), "quote": d.quote, "body": d.body})).collect::<Vec<_>>(),
            "editing": self.reader.editing,
            "held": self.reader.held.as_str(), "test_double": self.reader.test_double, "refusal": self.reader.refusal,
            "provider": self.reader.choice.as_ref().map(|c| format!("{:?}", c.provider)),
            "spend": self.reader.spend.borrow().summary(super::clock::now_ms()),
        })
    }

    /// Opens the note titled `title` (debug API).
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "debug-api")),
        expect(
            dead_code,
            reason = "debug-api: only the browser's __delu API opens a note"
        )
    )]
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(
            dead_code,
            reason = "web-only: called by the browser's __delu debug API"
        )
    )]
    pub(crate) fn reader_debug_open(&mut self, title: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = self
            .entries
            .iter()
            .find(|e| e.title == title || e.meta.rel.trim_end_matches(".md") == title)
            .map(|e| e.id.clone())
        else {
            return false;
        };
        let ws = cx.entity();
        let Some(handle) = cx
            .windows()
            .into_iter()
            .find_map(|w| w.downcast::<Workspace>())
        else {
            return false;
        };
        drop(ws);
        cx.defer(move |cx| {
            let _ = handle.update(cx, |w, window, cx| w.open(&id, window, cx));
        });
        true
    }

    /// Reader notes for the debug API and tests: kind, state, quote.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "the browser's debug API does not read kind labels yet; kept with the reader debug state"
        )
    )]
    #[cfg_attr(
        not(target_family = "wasm"),
        expect(
            dead_code,
            reason = "web-only: the browser's debug state reports the reader kind"
        )
    )]
    pub(crate) fn reader_kind_label(kind: Kind) -> &'static str {
        kinds::style(kind).label
    }
}

/// "Try the free model in Settings" when a paid pick hit its limit and
/// this provider lists a free model the key could use instead. The picked
/// model's own limit is the only thing that stops Delu; a gate-only limit
/// never reaches here.
/// The waiting-conditions fingerprint for pending sidecars and the stopped
/// record: provider, model, mode, consent and a hash of the key (never the
/// key itself), so a changed key or model never inherits either.
fn pending_stamp(
    choice: &super::provider::Choice,
    prefs: &crate::delu_settings::ReaderPrefs,
    held: bool,
) -> String {
    // From the non-secret record (the key's hint): the stamp never opens the key store.
    let key_hash = if choice.keyed {
        credential_stamp(prefs, choice)
    } else {
        "none".to_owned()
    };
    format!(
        "{:?}|{}|{:?}|{}|{}|{key_hash}",
        choice.provider,
        choice.model,
        prefs.to_settings().mode,
        u8::from(held),
        u8::from(choice.builtin_key),
    )
}

/// A non-reversible fingerprint of the credential a choice runs on (never
/// the key): the hash of the saved key's hint, the signed-in account, the
/// built-in key's marker, or nothing when there is no credential. Stops are
/// matched against it, so another key or sign-in ends them by itself. It is
/// worked out from the settings' non-secret record alone: the key store is
/// never opened for it.
fn credential_stamp(
    prefs: &crate::delu_settings::ReaderPrefs,
    choice: &super::provider::Choice,
) -> String {
    if choice.chatgpt {
        return prefs
            .chatgpt_signin
            .as_ref()
            .map_or_else(|| "chatgpt".to_owned(), |s| stamp_hash(&s.account));
    }
    if choice.builtin_key {
        return stamp_hash("builtin");
    }
    if choice.keyed {
        return stamp_hash(prefs.key_hint(choice.provider).unwrap_or("saved"));
    }
    String::new()
}

fn stamp_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// When the reader looks at the engine again, given why automatic runs are held (`held`), the
/// engine's next due time and whether the consent sheet could still open by itself. `None`: no
/// timer at all, because only an event (an edit, focus, a key save, the sheet's answer) can change
/// the outcome.
fn wake_delay(
    held: super::state::Hold,
    next: Option<u64>,
    now: u64,
    ticked: bool,
    sheet_may_open: bool,
    day_end: Option<u64>,
) -> Option<Duration> {
    use super::state::Hold;
    Some(match (held, next) {
        // Battery / low power: a cheap 5-minute re-check (cached power only,
        // nothing hashed); the web also evaluates on `chargingchange`.
        (Hold::Battery | Hold::LowPower, _) => HELD_RECHECK,
        // Daily cap: sleep to the day's end, when the cap resets.
        (Hold::DailyLimit, _) => {
            Duration::from_millis(day_end.map_or(300_000, |t| t.saturating_sub(now)))
        }
        // A key save or a provider pick evaluates again (reader_apply_prefs): no recheck needed.
        // Stopped with nothing owed and no reset time: only a manual try reopens it.
        (_, None) if held != Hold::Stopped => return None,
        (Hold::NoProvider, _) => return None,
        // The flow's close evaluates again; a recheck here would be polling.
        (Hold::Flow, _) => return None,
        (Hold::Stopped, None) => return None,
        (Hold::None, Some(t)) => Duration::from_millis(t.saturating_sub(now)).max(if ticked {
            Duration::from_secs(1)
        } else {
            Duration::ZERO
        }),
        // Unfocused: the evaluate that learns of the blur has just cancelled the pending
        // wake, so schedule the due read's one-shot wake again instead of losing it
        // (beta.2 QA F5: the read waited for the next input event). If that wake fires
        // already due, no timer follows: the focus/visibility event that restores the
        // window evaluates at once (as the consent hold below relies on its answer).
        // One shot only — a recheck loop here would be polling while unfocused.
        (Hold::Window, Some(t)) if t > now => Duration::from_millis(t - now),
        // Stopped on a used-up plan: wake when the pending read falls due
        // and, with a reset time, when it passes; with neither, a successful
        // Check me (which evaluates again) is the way back.
        (Hold::Stopped, Some(t)) => Duration::from_millis(t.saturating_sub(now)),
        (Hold::Window, _) => return None,
        // Nothing ticks under the hold, so a due read stays due: waking for it again would poll.
        // The sheet is the first send, so wake once when a read falls due in the future (the
        // sheet opens then); a read due now has already asked for the sheet, and an open or
        // dismissed sheet waits for the person's answer, which evaluates again.
        (Hold::Consent, Some(t)) => {
            if !sheet_may_open || t <= now {
                return None;
            }
            Duration::from_millis(t - now)
        }
        _ => HELD_RECHECK,
    })
}

/// The text around the occurrence of `exact` in `md` that the annotation's stored `prefix` and
/// `suffix` point at, at most 32 characters each side (as an author's highlight stores it), for
/// re-anchoring an annotation after a paragraph move. The first occurrence put a quote that sat on
/// a later repeat onto the first one (A09-04).
fn moved_context(md: &str, exact: &str, prefix: &str, suffix: &str) -> Option<(String, String)> {
    let (_, at) = anchor::locate(&[md], exact, prefix, suffix)?;
    let before = md.get(..at.start)?;
    let after = md.get(at.end..)?;
    let skip = before.chars().count().saturating_sub(32);
    Some((
        before.chars().skip(skip).collect(),
        after.chars().take(32).collect(),
    ))
}

/// Whether an edit may refresh the remembered text of the caret's block: not when the caret has
/// moved to another block (Enter), whose text the caret observer still needs from the old one.
fn keeps_caret_text(remembered: Option<u64>, now: Option<u64>) -> bool {
    remembered.is_none() || remembered == now
}

#[cfg(test)]
mod merge_draft_tests {
    use super::merge_draft;

    #[test]
    fn every_order_of_two_windows() {
        // (base, mine, disk) -> kept
        for (base, mine, disk, kept) in [
            // nothing changed here: the file wins
            (None, None, None, None),
            (None, None, Some("b"), Some("b")),
            (Some("a"), Some("a"), Some("a"), Some("a")),
            (Some("a"), Some("a"), Some("a b"), Some("a b")),
            (Some("a"), Some("a"), None, None),
            // changed here only: this window wins
            (None, Some("m"), None, Some("m")),
            (Some("a"), Some("a m"), Some("a"), Some("a m")),
            (Some("a"), None, Some("a"), None),
            // both changed: no new words are lost
            (Some("a"), Some("a m"), Some("a b"), Some("a b a m")),
            (None, Some("m"), Some("b"), Some("b m")),
            (Some("a"), Some("a m"), Some("a m"), Some("a m")),
            // sent or thrown away there, typed on here
            (Some("a"), Some("a m"), None, Some("a m")),
            // sent or thrown away here, typed on there
            (Some("a"), None, Some("a b"), Some("a b")),
            (Some("a"), None, None, None),
        ] {
            let [base, mine, disk] = [base, mine, disk].map(|s| s.map(str::to_owned));
            assert_eq!(
                merge_draft(base.as_ref(), mine.as_ref(), disk.as_ref()).as_deref(),
                kept,
                "base {base:?}, mine {mine:?}, disk {disk:?}"
            );
        }
    }
}

#[cfg(test)]
mod pace_tests {
    use super::*;

    /// A test-double run's pretend pacing is bounded, however many pieces the reply streams in.
    #[test]
    fn the_test_double_pace_is_bounded_whatever_the_reply_size() {
        for pieces in [1usize, 6, 70, 5_000] {
            let mut spent = Duration::ZERO;
            for _ in 0..pieces {
                spent += test_pause(spent);
            }
            assert!(spent <= TEST_PACE_BUDGET, "{pieces} pieces took {spent:?}");
        }
        assert_eq!(test_pause(Duration::ZERO), TEST_STEP);
        assert_eq!(test_pause(TEST_PACE_BUDGET), Duration::ZERO);
    }
}

#[cfg(test)]
mod caret_tests {
    use super::keeps_caret_text;

    #[test]
    fn enter_does_not_overwrite_the_text_of_the_paragraph_just_left() {
        // typing in the same block refreshes it
        assert!(keeps_caret_text(Some(3), Some(3)));
        // the first edit of a note has nothing remembered yet
        assert!(keeps_caret_text(None, Some(3)));
        // Enter: the caret is in a new block, the old paragraph's text stays for the observer
        assert!(!keeps_caret_text(Some(3), Some(4)));
    }
}

#[cfg(test)]
mod sample_tests {
    use super::first_in_path_order;

    /// QA 31: the graph's counts changed between loads of one library because the mirror took the first notes in
    /// sidebar order. The same notes, in any order, give the same sample.
    #[test]
    fn the_mirror_sample_does_not_depend_on_the_order_notes_come_in() {
        let paths = ["b/z.md", "a.md", "c.md", "b/a.md", "Z.md"];
        let mut rev = paths.to_vec();
        rev.reverse();
        fn take(v: Vec<&str>) -> Vec<&str> {
            first_in_path_order(v, |p| p, 3)
        }
        assert_eq!(take(paths.to_vec()), ["Z.md", "a.md", "b/a.md"]);
        assert_eq!(take(rev), take(paths.to_vec()));
    }
}

#[cfg(test)]
mod interrupted_tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn k(top: &str, note: &str) -> CheckKey {
        CheckKey {
            top: Some(top.to_owned()),
            note: note.to_owned(),
        }
    }

    fn app() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(true))
    }

    /// A marker is resumed only when the App that started it is gone, only within its window, and
    /// only once; a live App's marker is left for a later App (not spent).
    #[test]
    fn a_marker_waits_for_its_app_and_spends_one_resume() {
        let marker = k("lib-one", "a");
        let alive = app();
        remember_interrupted(marker.clone(), "A.md", 10_000, 0, alive.clone());
        assert!(
            take_resume(&marker, 10_500).is_none(),
            "its App still lives"
        );
        alive.store(false, Ordering::Relaxed);
        assert_eq!(take_resume(&marker, 10_500).as_deref(), Some("A.md"));
        assert!(
            take_resume(&marker, 10_600).is_none(),
            "the one resume is spent"
        );

        let spent = k("lib-one", "b");
        let dead = app();
        dead.store(false, Ordering::Relaxed);
        remember_interrupted(spent.clone(), "B.md", 20_000, 1, dead.clone());
        assert!(
            take_resume(&spent, 20_500).is_none(),
            "a check already resumed does not go again"
        );
        let old = k("lib-one", "c");
        remember_interrupted(old.clone(), "C.md", 30_000, 0, dead);
        assert!(
            take_resume(&old, 30_001 + Interrupted::WINDOW_MS).is_none(),
            "a check from minutes ago is not resumed"
        );
    }

    /// The library and the note are the marker's identity: the same file name in two libraries,
    /// and another note under an old name, are other markers.
    #[test]
    fn another_library_or_note_never_matches() {
        let mine = k("lib-a", "note");
        let other_library = k("lib-b", "note");
        let other_note = k("lib-a", "old name");
        let dead = app();
        dead.store(false, Ordering::Relaxed);
        remember_interrupted(mine.clone(), "Note.md", 0, 0, dead);
        assert!(take_resume(&other_library, 1).is_none());
        assert!(take_resume(&other_note, 1).is_none());
        assert!(take_resume(&mine, 1).is_some(), "the marker's own note");
    }

    /// Two notes one App left in flight become resumable together when that App goes.
    #[test]
    fn two_notes_from_one_app_wait_together() {
        let (a, b) = (k("lib-two", "a"), k("lib-two", "b"));
        let app = app();
        remember_interrupted(a.clone(), "A.md", 0, 0, app.clone());
        remember_interrupted(b.clone(), "B.md", 0, 0, app.clone());
        assert!(take_resume(&a, 1).is_none() && take_resume(&b, 1).is_none());
        app.store(false, Ordering::Relaxed);
        assert!(take_resume(&a, 2).is_some());
        assert!(take_resume(&b, 2).is_some());
    }
}

#[cfg(test)]
mod source_tests {
    use super::source_title;

    #[test]
    fn a_source_the_mirror_knows_still_gets_the_library_date() {
        let name = "Why I quit tracking habits".to_owned();
        assert_eq!(
            source_title(Some((name.clone(), None)), || Some((
                name.clone(),
                Some("19 Sep".into())
            ))),
            Some((name, Some("19 Sep".into())))
        );
        // a date from the mirror is already short and correct: the library does not replace it
        assert_eq!(
            source_title(Some(("In defence".into(), Some("4 Dec".into()))), || Some(
                ("In defence".into(), Some("19 Sep".into()))
            )),
            Some(("In defence".into(), Some("4 Dec".into())))
        );
        assert_eq!(source_title(None, || None), None);
    }

    /// X04-01: the library fallback reads every note of the folder on its first ask, so a source
    /// the mirror already knows with its date must not ask it at all.
    #[test]
    fn a_source_the_mirror_dates_never_reads_the_library() {
        let asked = std::cell::Cell::new(0);
        let library = || {
            asked.set(asked.get() + 1);
            Some(("Other".to_owned(), Some("1 Jan".to_owned())))
        };
        let known = source_title(Some(("Known".into(), Some("4 Dec".into()))), library);
        assert_eq!(known, Some(("Known".into(), Some("4 Dec".into()))));
        assert_eq!(asked.get(), 0, "the library was not read");
        let _ = source_title(None, library);
        assert_eq!(asked.get(), 1, "a source the mirror lacks still asks it");
    }
}

#[cfg(test)]
mod move_tests {
    use super::moved_context;

    /// A09-04: a quote on the second "the price" stays on the second after a move elsewhere.
    #[test]
    fn a_moved_note_keeps_the_occurrence_its_context_names() {
        let md = "# N\n\nRaise the price now.\n\nOther words.\n\nLater we cut the price again.\n";
        let (before, after) = moved_context(md, "the price", "Later we cut ", " again.").unwrap();
        assert!(before.ends_with("Later we cut "), "{before:?}");
        assert!(after.starts_with(" again."), "{after:?}");
        assert!(before.chars().count() <= 32 && after.chars().count() <= 32);
        assert_eq!(moved_context(md, "absent", "", ""), None);
    }
}

/// What the keys are writing, of the places that get the phone's writing bar
/// ([`Workspace::writing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writing {
    /// The note itself: every key.
    Note,
    /// Your own margin note: a plain text field, so undo, redo and Done.
    OwnNote,
    /// A reply: a plain text field too.
    Reply,
}

/// What a Check me press reads (F11): the whole note, only the selection, or from the
/// caret to the end of the note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckKind {
    /// Every block of the note.
    Whole,
    /// Only the blocks the selection touches, quotes kept inside the selected text.
    Selection,
    /// The caret's block (quotes at or after the caret) and every block after it.
    FromHere,
}

#[cfg(test)]
mod wake_tests {
    use super::*;
    use crate::delu_reader::state::Hold;

    const HOLD: Hold = Hold::Consent;

    /// A09-01: under the consent hold a paragraph that is already due stays due (nothing ticks),
    /// so a floored timer re-armed every second for as long as the window was focused. Once the
    /// sheet is open or was dismissed, or the read is already due, nothing is scheduled.
    #[test]
    fn the_consent_hold_never_polls() {
        let now = 1_000_000;
        // due now, sheet already open or Not now pressed: no timer
        assert_eq!(wake_delay(HOLD, Some(now), now, false, false, None), None);
        // due now and the sheet may open: the evaluate that found it due asked for the sheet
        assert_eq!(
            wake_delay(HOLD, Some(now - 5), now, false, true, None),
            None
        );
        // due later: one wake when it falls due, so the sheet opens then
        assert_eq!(
            wake_delay(HOLD, Some(now + 7_000), now, false, true, None),
            Some(Duration::from_millis(7_000))
        );
        // due later but the sheet may not open by itself: nothing to wake for
        assert_eq!(
            wake_delay(HOLD, Some(now + 7_000), now, false, false, None),
            None
        );
    }

    /// Stopped on a used-up plan: wake when the pending read falls due (the
    /// evaluate clamps that to the reset time); with nothing owed, only a
    /// manual try reopens it, so no timer.
    #[test]
    fn stopped_wakes_at_the_due_time_and_never_polls_without_one() {
        assert_eq!(
            wake_delay(Hold::Stopped, Some(70_000), 10_000, false, true, None),
            Some(Duration::from_millis(60_000))
        );
        assert_eq!(
            wake_delay(Hold::Stopped, None, 10_000, false, true, None),
            None
        );
    }

    #[test]
    fn quota_reset_reads_an_epoch_from_the_body() {
        let now = 1_800_000_000_000_u64;
        let e = delu_ai::LlmError::QuotaExceeded(
            "{\"error\":\"limit\",\"resets_at\":1893456000}".into(),
        );
        assert_eq!(
            delu_reader::quota_reset_ms(&e, now),
            Some(1_893_456_000_000)
        );
        let e = delu_ai::LlmError::QuotaExceeded("{\"reset_ms\":1893456000000}".into());
        assert_eq!(
            delu_reader::quota_reset_ms(&e, now),
            Some(1_893_456_000_000)
        );
        let e = delu_ai::LlmError::QuotaExceeded(
            "OpenCode Go usage limit reached (monthly, resets in 7d 7h). To keep going".into(),
        );
        assert_eq!(
            delu_reader::quota_reset_ms(&e, now),
            Some(now + 7 * 86_400_000 + 7 * 3_600_000)
        );
        let e = delu_ai::LlmError::QuotaExceeded("usage limit reached".into());
        assert_eq!(delu_reader::quota_reset_ms(&e, now), None);
        assert_eq!(
            delu_reader::quota_reset_ms(&delu_ai::LlmError::Auth, now),
            None,
            "only a quota body carries a reset"
        );
    }

    /// No provider ready waits for a key save or a provider pick, which evaluate again.
    #[test]
    fn no_provider_ready_sets_no_recheck() {
        assert_eq!(
            wake_delay(Hold::NoProvider, Some(5), 10, false, true, None),
            None
        );
    }

    /// Battery/low-power re-check cheaply every 5 minutes; the daily cap
    /// sleeps to the day's end instead of polling.
    #[test]
    fn power_and_spend_gates_keep_the_slow_recheck() {
        for held in [Hold::Battery, Hold::LowPower] {
            assert_eq!(
                wake_delay(held, Some(5), 10, false, true, None),
                Some(HELD_RECHECK)
            );
            assert_eq!(HELD_RECHECK, Duration::from_secs(300));
        }
        let day_end = 10 + 86_400_000;
        assert_eq!(
            wake_delay(Hold::DailyLimit, Some(5), 10, false, true, Some(day_end)),
            Some(Duration::from_millis(86_400_000))
        );
        assert_eq!(day_end_ms(10, 0), 86_400_000);
        assert_eq!(day_end_ms(86_400_000, 0), 172_800_000);
        assert_eq!(day_end_ms(0, -8 * 3_600_000), 8 * 3_600_000);
        // Window not focused: a read due later keeps its one-shot wake (the blur's own
        // evaluate must not lose it, beta.2 QA F5); one already due gets no timer at
        // all — the focus event re-evaluates, so no polling loop runs while unfocused.
        assert_eq!(
            wake_delay(Hold::Window, Some(7_000), 10, false, true, None),
            Some(Duration::from_millis(6_990))
        );
        assert_eq!(
            wake_delay(Hold::Window, Some(5), 10, false, true, None),
            None
        );
        assert_eq!(
            wake_delay(Hold::None, Some(15), 10, true, true, None),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            wake_delay(Hold::None, Some(15), 10, false, true, None),
            Some(Duration::from_millis(5))
        );
    }
}

#[cfg(test)]
mod hint_tests {
    use super::*;

    #[test]
    fn uncertain_hint_names_where_the_note_sits_now() {
        assert_eq!(
            Workspace::uncertain_hint(Some("The objection I keep dodging".into())),
            "Shown under \u{201c}The objection I keep dodging\u{201d}; \
             a lookalike paragraph is elsewhere."
        );
        assert_eq!(
            Workspace::uncertain_hint(None),
            "Two paragraphs read alike."
        );
    }
}

/// Whether every counted drop is placement (the quote sits in no reviewed
/// paragraph, in several, or only outside the reviewed scope): the answer
/// was read, Delu could point at nothing in it.
fn drops_all_placement(drops: &delu_ai::DropCounts) -> bool {
    !drops.is_empty()
        && drops.iter().all(|(reason, _)| {
            matches!(
                *reason,
                "paragraph_not_found" | "quote_not_found" | "short_repeat" | "outside_scope"
            )
        })
}

/// The drops-log reason for a failed finish: a short label for the error
/// kind, never the error's own text.
fn llm_error_label(e: &super::bridge::BridgeError) -> &'static str {
    use delu_ai::LlmError;
    match e {
        super::bridge::BridgeError::Reader(re) => match re {
            delu_reader::ReaderError::NoKinds => "no_kinds",
            delu_reader::ReaderError::Skipped => "skipped_folder",
            delu_reader::ReaderError::Response(_) => "unreadable",
            delu_reader::ReaderError::Llm(LlmError::InvalidResponse(_)) => "unreadable",
            delu_reader::ReaderError::Llm(LlmError::Truncated) => "truncated",
            delu_reader::ReaderError::Llm(LlmError::Auth) => "auth",
            delu_reader::ReaderError::Llm(LlmError::KeyRefused) => "key_refused",
            delu_reader::ReaderError::Llm(LlmError::Network(_)) => "network",
            delu_reader::ReaderError::Llm(LlmError::ModelLoading) => "loading",
            delu_reader::ReaderError::Llm(LlmError::QuotaExceeded(_)) => "quota",
            delu_reader::ReaderError::Llm(LlmError::RateLimited { .. }) => "rate_limited",
            delu_reader::ReaderError::Llm(LlmError::ProviderRefused { .. }) => "provider_refused",
            delu_reader::ReaderError::Llm(LlmError::SchemaRefused) => "schema_refused",
            delu_reader::ReaderError::Llm(LlmError::ReasoningRefused) => "reasoning_refused",
            delu_reader::ReaderError::Llm(LlmError::Unavailable { .. }) => "unavailable",
            delu_reader::ReaderError::Llm(LlmError::ModelRefused { .. }) => "model_refused",
            delu_reader::ReaderError::Llm(LlmError::ModelOnline { .. }) => "model_online",
            delu_reader::ReaderError::Llm(LlmError::Unsupported(_)) => "unsupported",
            delu_reader::ReaderError::Engine(_) => "engine",
            _ => "other",
        },
        super::bridge::BridgeError::Core(_) => "core",
        super::bridge::BridgeError::Path(_) => "path",
        super::bridge::BridgeError::NotReady => "not_ready",
        super::bridge::BridgeError::NotFound => "not_found",
    }
}
