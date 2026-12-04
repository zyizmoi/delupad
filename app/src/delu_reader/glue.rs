//! The workspace's side of the second reader: feeding the editor's events in, starting runs,
//! applying the author's answers, and pushing marks back into the editor.

use std::time::Duration;
use web_time::Instant;

use delu_ai::{EnvState, ReaderSettings};
use delu_annot::{AnnotationId, Kind, State};
use gpui::{AppContext, Context, Focusable, Window};

use super::anchor;
use super::bridge::{Action, Bridge};
use super::kinds;
use super::marks::Mark;
use super::state::{Card, Status, UNDO_SECS};
use crate::app::Workspace;
use crate::model::BlockKind;

/// The most notes mirrored for retrieval of earlier notes, and the largest one.
const MIRROR_NOTES: usize = 300;
const MIRROR_BYTES: u64 = 200_000;
/// The reader looks at the window this often (no render unless something changed).
const TICK: Duration = Duration::from_secs(2);
/// A pretend model latency, so "reading\u{2026}" is visible with the mock.
const MOCK_LATENCY: Duration = Duration::from_millis(900);

/// True when the page is hidden (web: `document.visibilityState`).
fn page_hidden() -> bool {
    #[cfg(target_family = "wasm")]
    {
        return web_sys::window().and_then(|w| w.document()).and_then(|d| js_sys::Reflect::get(&d, &"hidden".into()).ok()).and_then(|v| v.as_bool()).unwrap_or(false);
    }
    #[cfg(not(target_family = "wasm"))]
    false
}

impl Workspace {
    /// The open note as the mirror knows it: its path and Markdown.
    fn reader_note(&self, cx: &gpui::App) -> Option<(String, String)> {
        let (id, ed) = (self.current.as_ref()?, self.editor.as_ref()?);
        let e = self.entries.iter().find(|e| &e.id == id)?;
        if !e.meta.markdown || e.meta.local() || !e.meta.kind.is_doc() { return None }
        let path = if e.meta.rel.ends_with(".md") { e.meta.rel.clone() } else { format!("{id}.md") };
        let front = self.store.with(Some(id), |s| Ok(s.front_matter_of(id))).unwrap_or_default();
        let md = fdl_core::markdown::write_file(&ed.read(cx).core.doc, &front, None);
        Some((path, md))
    }

    /// The margin, laid over the editor's pane. Wide window: it sits beside the text column and
    /// the editor centres the text and the margin as one composition (the margin's width is
    /// reserved in the editor). Narrow window: hidden until the status is clicked, then a panel
    /// over the right edge.
    pub(crate) fn render_margin(&self, window: &Window) -> Option<gpui::AnyElement> {
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        use crate::delu_theme::{self as delu, Token};
        self.reader.reserve.set(0.);
        let m = self.reader.margin.clone()?;
        self.reader.path.as_ref()?;
        let w = f32::from(window.viewport_size().width) - if self.sidebar_open { self.sidebar_w(window) } else { 0. };
        // focus mode with nothing pinned: no margin at all
        if self.reader.quiet && self.reader.cards.is_empty() { return None }
        use super::state::{MarginMode, margin_mode};
        match margin_mode(w, self.reader.margin_open) {
            MarginMode::Beside => {
                self.reader.reserve.set(if self.reader.quiet { super::state::QUIET_GAP + super::state::QUIET_W } else { super::state::RESERVE });
                return Some(div().absolute().inset_0().child(m).into_any_element());
            }
            MarginMode::Hidden => return None,
            MarginMode::Panel => {}
        }
        Some(div().absolute().top_0().bottom_0().right_0().w(px(super::state::MARGIN_W + 16.))
            .bg(delu::color(Token::Paper2)).border_l_1().border_color(delu::color(Token::Rule)).child(m).into_any_element())
    }

    /// Focus mode went on or off: only pinned notes stay while it is on.
    pub(crate) fn reader_set_quiet(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.reader.quiet == on { return }
        self.reader.quiet = on;
        self.reader_refresh(cx);
    }

    /// Alt+] / Alt+[: selects the next or previous AI note in reading order and scrolls it into view.
    pub(crate) fn reader_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<(String, Option<u64>)> = self.reader.live().map(|c| (c.id.clone(), c.block)).collect();
        if ids.is_empty() { return }
        let at = self.reader.selected.as_ref().and_then(|s| ids.iter().position(|(i, _)| i == s));
        let n = ids.len();
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        let (id, block) = ids[next].clone();
        if self.reader.margin_open || self.reader.reserve.get() == 0. { self.reader.margin_open = true; }
        self.reader_select(Some(id), window, cx);
        if let (Some(b), Some(ed)) = (block, self.editor.clone()) {
            ed.update(cx, |e, cx| e.scroll_to_block(crate::model::BlockId(b), cx));
            // the caret moved with the scroll; keys A / D / P / R still go to the margin
            window.focus(&self.reader.focus, cx);
        }
    }

    /// A contradiction's quoted earlier note was clicked: open it at the quoted block.
    pub(crate) fn reader_open_source(&mut self, note_id: &str, quote: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.reader.bridge.as_ref().and_then(|b| b.note_path(&delu_annot::NoteId::new(note_id))) else { return };
        let Some(id) = self.entries.iter().find(|e| e.meta.rel == path).map(|e| e.id.clone()) else { return };
        self.reader.jump_to = Some(quote.to_owned());
        self.open(&id, window, cx);
    }

    /// After a note opened for a clicked source: scrolls to the block that holds the quote.
    fn reader_jump(&mut self, cx: &mut Context<Self>) {
        let Some(quote) = self.reader.jump_to.take() else { return };
        let head: String = quote.chars().take(40).collect();
        let Some((block, _)) = self.reader_block_texts(cx).into_iter().find(|(_, t)| t.contains(&head)) else { return };
        if let Some(ed) = self.editor.clone() { ed.update(cx, |e, cx| e.scroll_to_block(crate::model::BlockId(block), cx)); }
    }

    /// Focus mode's top-right: the pinned note's glyph and "N pinned" (design/focus.png).
    pub(crate) fn reader_focus_status(&self) -> Option<gpui::AnyElement> {
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        use crate::delu_theme::{self as delu, Token};
        let pinned: Vec<&Card> = self.reader.cards.iter().filter(|c| c.state == State::Pinned).collect();
        let first = pinned.first()?;
        let hue = kinds::style(first.kind).hue();
        Some(div().flex().items_center().gap(px(8.)).font_family(crate::theme::UI_FONT).text_size(px(12.5)).text_color(delu::color(Token::Ink3))
            .child(div().flex_none().size(px(20.)).rounded(px(6.)).bg(hue.tint).flex().items_center().justify_center().child(crate::design::icon(kinds::style(first.kind).glyph, 14., hue.line)))
            .child(format!("{} pinned", pinned.len())).into_any_element())
    }

    /// Focus mode's footer: "reader is quiet in focus", and the word count.
    pub(crate) fn reader_focus_footer(&self, cx: &gpui::App) -> Option<gpui::AnyElement> {
        use gpui::{IntoElement, ParentElement, Styled, div, px};
        use crate::delu_theme::{self as delu, Token};
        if !self.reader.quiet || self.reader.path.is_none() { return None }
        let words: usize = self.reader_block_texts(cx).iter().map(|(_, t)| t.split_whitespace().count()).sum();
        let ink3 = delu::color(Token::Ink3);
        Some(div().absolute().bottom_0().right_0().h(px(28.)).pr(px(14.)).flex().items_center().gap(px(16.)).font_family(crate::theme::MONO_FONT).text_size(px(11.)).text_color(ink3)
            .child(div().flex().items_center().child(div().size(px(6.)).rounded_full().bg(delu::color(Token::Ink4)).mr(px(6.))).child("reader is quiet in focus"))
            .child(format!("{words} words")).into_any_element())
    }

    /// The top bar's part: "Second reader \u{b7} status" and the Check me button.
    pub(crate) fn reader_top_bar(&self, pane_w: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use gpui::prelude::FluentBuilder;
        use gpui::{InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px};
        use crate::delu_theme::{self as delu, Token};
        if self.reader.path.is_none() || self.reader.bridge.is_none() { return vec![] }
        let wide = pane_w >= super::state::WIDE;
        let status = format!("\u{b7} {}", self.reader.status_text());
        let reading = self.reader.status == Status::Reading;
        let ink3 = delu::color(Token::Ink3);
        let status_el = div().id("reader-status").flex().items_center().gap(px(6.)).mr(px(12.)).whitespace_nowrap()
            .font_family(crate::theme::UI_FONT).text_size(px(13.)).line_height(px(20.))
            .child(div().font_weight(gpui::FontWeight::MEDIUM).text_color(delu::color(Token::Ink)).child("Second reader"))
            .child(div().text_color(ink3).child(status))
            .when(!wide, |d| d.cursor_pointer().on_click(cx.listener(|w, _, _, cx| w.reader_toggle_margin(cx))));
        let check = div().id("reader-check").flex().items_center().gap(px(8.)).h(px(30.)).px(px(12.)).mr(px(8.)).rounded(px(6.))
            .border_1().border_color(delu::color(Token::HlEdge)).bg(delu::color(Token::Hl)).text_color(delu::color(Token::HlInk))
            .font_family(crate::theme::UI_FONT).text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).cursor_pointer()
            .opacity(if reading { 0.6 } else { 1. })
            .on_click(cx.listener(|w, _, _, cx| w.reader_check_me(cx)))
            .child("Check me")
            .child(crate::design::Kbd::new("\u{2318}\u{21b5}"));
        // narrow window: the margin hides behind a toggle
        let toggle = (!wide).then(|| {
            let on = self.reader.margin_open;
            div().id("reader-margin-toggle").flex().items_center().h(px(30.)).px(px(10.)).mr(px(8.)).rounded(px(6.)).border_1()
                .border_color(delu::color(if on { Token::Ink3 } else { Token::Rule }))
                .bg(delu::color(if on { Token::Well } else { Token::Paper }))
                .text_color(delu::color(Token::Ink)).font_family(crate::theme::UI_FONT).text_size(px(13.)).cursor_pointer()
                .on_click(cx.listener(|w, _, _, cx| w.reader_toggle_margin(cx)))
                .child(if on { "Hide notes" } else { "Show notes" }).into_any_element()
        });
        let mut out = vec![status_el.into_any_element()];
        out.extend(toggle);
        out.push(check.into_any_element());
        out
    }

    /// The other Markdown notes of the open note's library folder, for earlier-note retrieval.
    fn reader_siblings(&self, skip: &str) -> Vec<(String, String)> {
        let Some(top) = self.current.as_ref().and_then(|id| self.entries.iter().find(|e| &e.id == id)).map(|e| e.top.clone()) else { return vec![] };
        self.entries.iter()
            .filter(|e| e.top == top && e.meta.markdown && !e.meta.local() && e.meta.folder.is_none() && e.meta.kind.is_doc() && e.meta.rel.ends_with(".md") && e.meta.rel != skip)
            .take(MIRROR_NOTES)
            .filter_map(|e| {
                let p = self.store.file_path(&e.id)?;
                if fdl_core::vfs::metadata(&p).ok()?.len() > MIRROR_BYTES { return None }
                Some((e.meta.rel.clone(), fdl_core::vfs::read_to_string(&p).ok()?))
            })
            .collect()
    }

    /// A document was opened: make sure the bridge covers its library folder, mirror the note,
    /// and start the margin and the timer.
    pub(crate) fn reader_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, md)) = self.reader_note(cx) else {
            self.reader.path = None;
            self.reader.cards.clear();
            self.reader.margin = None;
            return;
        };
        let top = self.current.as_ref().and_then(|id| self.entries.iter().find(|e| &e.id == id)).map(|e| e.top.clone());
        if self.reader.bridge.is_none() || self.reader.top != top {
            let mut notes = self.reader_siblings(&path);
            notes.push((path.clone(), md.clone()));
            // On the web this is the in-memory library, whose changes the web storage layer saves (web/storage.rs).
            let root = top.as_deref().and_then(|t| self.store.top_path(t));
            // The mock has a lot to say about an essay: a few more notes per run than the default.
            let settings = ReaderSettings { max_per_run: 6, ..ReaderSettings::default() };
            match Bridge::open(&notes, root, settings) {
                Ok(b) => { self.reader.bridge = Some(b); self.reader.error = None; }
                Err(e) => { self.reader.bridge = None; self.reader.error = Some(e.to_string()); }
            }
            self.reader.top = top;
        }
        if let Some(b) = &mut self.reader.bridge
            && let Err(e) = b.sync_note(&path, &md) { self.reader.error = Some(e.to_string()); }
        self.reader.path = Some(path);
        self.reader.selected = None;
        self.reader.hover = None;
        self.reader.replying = None;
        self.reader.undo.clear();
        self.reader.caret_text = None;
        self.reader_attach(window, cx);
        self.reader_refresh(cx);
        self.reader_jump(cx);
    }

    /// The margin view for the open editor, the reply field's events and the timer (once).
    fn reader_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ed), true) = (self.editor.clone(), self.reader.path.is_some()) else { return };
        let ws = cx.entity().downgrade();
        let reserve = self.reader.reserve.clone();
        ed.update(cx, |e, _| e.margin.reserve = reserve);
        self.reader.margin = Some(cx.new(|cx| {
            cx.observe(&ed, |_, _, cx| cx.notify()).detach();
            super::margin::MarginView::new(ws, ed.clone())
        }));
        if self.reader.subs.is_empty() {
            let field = self.reader.reply_field.clone();
            self.reader.subs.push(cx.subscribe(&field, |w, _, ev: &crate::input::TextFieldEvent, cx| match ev {
                crate::input::TextFieldEvent::Submit => w.reader_submit_reply(cx),
                crate::input::TextFieldEvent::Cancel => { w.reader.replying = None; w.reader_refresh(cx); }
                _ => {}
            }));
        }
        if self.reader.tick.is_none() {
            self.reader.tick = Some(cx.spawn_in(window, async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                if this.update_in(cx, |w, window, cx| w.reader_tick(window, cx)).is_err() { break }
            }));
        }
    }

    /// The editor changed: mirror the text and tell the reader. Never starts a run itself.
    pub(crate) fn reader_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, md)) = self.reader_note(cx) else { return };
        if self.reader.path.as_deref() != Some(path.as_str()) { return }
        let changed = self.reader.bridge.as_mut().map(|b| b.sync_note(&path, &md));
        match changed {
            Some(Ok(true)) => { self.reader.caret_text = self.reader_caret_text(cx); self.reader_refresh(cx); }
            Some(Err(e)) => self.reader.error = Some(e.to_string()),
            _ => {}
        }
    }

    fn reader_caret_text(&self, cx: &gpui::App) -> Option<String> {
        let ed = self.editor.as_ref()?.read(cx);
        let id = ed.core.sel.head.block;
        let mut out = None;
        ed.core.doc.for_each_block(|b| if b.id == id { out = Some(b.text.plain_text()) });
        out
    }

    /// Every couple of seconds while the window is in front: notice the caret leaving a block,
    /// and start whatever run the engine says is due.
    fn reader_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || page_hidden() || self.view != crate::app::View::Doc { return }
        let Some(path) = self.reader.path.clone() else { return };
        let now_text = self.reader_caret_text(cx);
        if now_text != self.reader.caret_text {
            if let (Some(old), Some(b)) = (self.reader.caret_text.take(), self.reader.bridge.as_mut()) {
                let _ = b.cursor_left(&path, &old);
            }
            self.reader.caret_text = now_text;
        }
        let env = EnvState { focused: true, on_battery: false, low_power: false };
        let runs = self.reader.bridge.as_mut().map(|b| b.tick(env)).unwrap_or_default();
        for run in runs { self.reader_start(run, cx); }
    }

    /// ⌘↵ and the Check me button.
    pub(crate) fn reader_check_me(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.reader.path.clone() else { return };
        // Make sure the mirror holds what is on screen right now.
        if let Some((_, md)) = self.reader_note(cx)
            && let Some(b) = &mut self.reader.bridge { let _ = b.sync_note(&path, &md); }
        let run = self.reader.bridge.as_mut().map(|b| b.check_me(&path));
        match run {
            Some(Ok(run)) => { self.reader.error = None; self.reader_start(run, cx) }
            Some(Err(e)) => { self.reader.error = Some(e.to_string()); cx.notify(); }
            None => {}
        }
    }

    /// Sends a run to the (mock) model without holding the bridge, then applies the reply.
    fn reader_start(&mut self, run: delu_reader::PendingRun, cx: &mut Context<Self>) {
        let Some(client) = self.reader.bridge.as_ref().map(Bridge::client) else { return };
        self.reader.status = Status::Reading;
        self.reader_refresh(cx);
        cx.spawn(async move |this, cx| {
            let result = run.call(&*client).await;
            cx.background_executor().timer(MOCK_LATENCY).await;
            let _ = this.update(cx, |w, cx| w.reader_finish(run, result, cx));
        }).detach();
    }

    fn reader_finish(&mut self, run: delu_reader::PendingRun, result: Result<delu_ai::CompletionResponse, delu_ai::LlmError>, cx: &mut Context<Self>) {
        self.reader.status = Status::Idle;
        if let Some(b) = &mut self.reader.bridge {
            match b.finish(run, result) {
                Ok(_) => self.reader.error = None,
                Err(e) => self.reader.error = Some(e.to_string()),
            }
        }
        self.reader_refresh(cx);
    }

    /// Fair point, Dismiss or Pin on a note.
    pub(crate) fn reader_act(&mut self, id: &str, action: Action, cx: &mut Context<Self>) {
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) else { return };
        let ann = AnnotationId::new(id);
        let kind = self.reader.cards.iter().find(|c| c.id == id).map(|c| c.kind);
        if let Err(e) = b.act(&path, &ann, action) { self.reader.error = Some(e.to_string()); return }
        if action == Action::Dismiss {
            self.reader.undo.push((id.to_owned(), Instant::now() + Duration::from_secs(UNDO_SECS)));
            if self.reader.selected.as_deref() == Some(id) { self.reader.selected = None; }
            if let Some(k) = kind.filter(|k| b.suggest_fewer(*k)) { self.reader.fewer = Some(k); }
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(UNDO_SECS) + Duration::from_millis(300)).await;
                let _ = this.update(cx, |w, cx| w.reader_refresh(cx));
            }).detach();
        }
        self.reader_refresh(cx);
    }

    /// Takes a dismissal back within the undo window.
    pub(crate) fn reader_undo(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) else { return };
        if b.reopen(&path, &AnnotationId::new(id)).is_ok() { self.reader.undo.retain(|(i, _)| i != id); }
        self.reader_refresh(cx);
    }

    /// "Fewer like this?": yes turns the kind off in the reader's settings.
    pub(crate) fn reader_fewer(&mut self, yes: bool, cx: &mut Context<Self>) {
        if let (true, Some(k), Some(b)) = (yes, self.reader.fewer, self.reader.bridge.as_mut()) { b.disable_kind(k); }
        self.reader.fewer = None;
        cx.notify();
        self.reader_notify_margin(cx);
    }

    /// Opens the reply field under a note (R).
    pub(crate) fn reader_begin_reply(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.reader.selected = Some(id.to_owned());
        self.reader.replying = Some(id.to_owned());
        self.reader.reply_field.update(cx, |f, cx| f.set_text("", cx));
        let f = self.reader.reply_field.focus_handle(cx);
        window.focus(&f, cx);
        self.reader_refresh(cx);
    }

    fn reader_submit_reply(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.reader.replying.clone() else { return };
        let body = self.reader.reply_field.read(cx).text.to_string();
        if body.trim().is_empty() { return }
        self.reader_reply(&id, &body, cx);
        self.reader.reply_field.update(cx, |f, cx| f.set_text("", cx));
    }

    /// Argue back: the author's words and the mock reader's answer join the thread.
    pub(crate) fn reader_reply(&mut self, id: &str, body: &str, cx: &mut Context<Self>) {
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_mut()) else { return };
        if let Err(e) = b.reply(&path, &AnnotationId::new(id), body) { self.reader.error = Some(e.to_string()); }
        self.reader_refresh(cx);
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

    /// Selects a note (opens it in the margin, highlights its span).
    pub(crate) fn reader_select(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.reader.selected = id;
        if self.reader.replying != self.reader.selected { self.reader.replying = None; }
        if self.reader.selected.is_some() {
            window.focus(&self.reader.focus, cx);
        } else if let Some(ed) = &self.editor {
            let f = ed.read(cx).focus.clone();
            window.focus(&f, cx);
        }
        self.reader_sync_marks(cx);
        self.reader_notify_margin(cx);
        cx.notify();
    }

    /// The margin column toggle for narrow windows.
    pub(crate) fn reader_toggle_margin(&mut self, cx: &mut Context<Self>) {
        self.reader.margin_open = !self.reader.margin_open;
        cx.notify();
    }

    fn reader_notify_margin(&self, cx: &mut Context<Self>) {
        // Deferred: this runs from the margin's own key and click handlers, which hold it mutably.
        if let Some(m) = self.reader.margin.clone() { cx.defer(move |cx| m.update(cx, |_, cx| cx.notify())); }
    }

    /// Rebuilds the cards from the stored annotations and puts the marks into the editor.
    pub(crate) fn reader_refresh(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.reader.undo.retain(|(_, until)| *until > now);
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_ref()) else { return };
        let undo: Vec<String> = self.reader.undo.iter().map(|(i, _)| i.clone()).collect();
        let mut cards: Vec<Card> = b.annotations(&path).iter()
            .filter(|a| a.kind.is_ai())
            .filter(|a| matches!(a.state, State::Open | State::Accepted | State::Pinned) || undo.contains(&a.id.to_string()))
            .map(|a| Card::from_annotation(a, &|id| b.note_title(id)))
            .collect();
        // focus mode keeps pinned notes only
        if self.reader.quiet { cards.retain(|c| c.state == State::Pinned); }
        // locate each quote in the editor's own text
        let texts = self.reader_block_texts(cx);
        let plain: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
        let anchors: std::collections::HashMap<String, (usize, std::ops::Range<usize>)> = b.annotations(&path).iter()
            .filter_map(|a| anchor::locate(&plain, &a.anchor.exact, &a.anchor.prefix, &a.anchor.suffix).map(|l| (a.id.to_string(), l)))
            .collect();
        for c in &mut cards { c.block = anchors.get(&c.id).and_then(|(i, _)| texts.get(*i)).map(|(id, _)| *id); }
        // cards in reading order
        let order = |c: &Card| anchors.get(&c.id).map_or((usize::MAX, 0), |(i, r)| (*i, r.start));
        cards.sort_by_key(order);
        self.reader.cards = cards;
        // "read to ¶N": paragraphs are the plain text blocks, counted from the top
        let last = self.reader.cards.iter().filter_map(|c| c.block).max_by_key(|b| texts.iter().position(|(id, _)| id == b));
        self.reader.read_to = last.and_then(|b| self.reader_paragraph_number(b, cx));
        if self.reader.selected.as_ref().is_some_and(|s| !self.reader.cards.iter().any(|c| &c.id == s)) { self.reader.selected = None; }
        self.reader_sync_marks_with(&texts, &anchors, cx);
        self.reader_notify_margin(cx);
        cx.notify();
    }

    /// The 1-based number of paragraph block `id` among the note's plain text blocks.
    fn reader_paragraph_number(&self, id: u64, cx: &gpui::App) -> Option<usize> {
        let ed = self.editor.as_ref()?;
        let (mut n, mut found) = (0, None);
        ed.read(cx).core.doc.for_each_block(|b| {
            if matches!(b.kind, BlockKind::Text) && !b.text.text.is_empty() { n += 1; }
            if b.id.0 == id && found.is_none() { found = Some(n); }
        });
        found.filter(|n| *n > 0)
    }

    fn reader_block_texts(&self, cx: &gpui::App) -> Vec<(u64, String)> {
        let Some(ed) = &self.editor else { return vec![] };
        let mut out = vec![];
        ed.read(cx).core.doc.for_each_block(|b| {
            if !matches!(b.kind, BlockKind::Code { .. }) && !b.text.text.is_empty() { out.push((b.id.0, b.text.text.clone())); }
        });
        out
    }

    fn reader_sync_marks(&mut self, cx: &mut Context<Self>) {
        let texts = self.reader_block_texts(cx);
        let plain: Vec<&str> = texts.iter().map(|(_, t)| t.as_str()).collect();
        let (Some(path), Some(b)) = (self.reader.path.clone(), self.reader.bridge.as_ref()) else { return };
        let anchors = b.annotations(&path).iter()
            .filter_map(|a| anchor::locate(&plain, &a.anchor.exact, &a.anchor.prefix, &a.anchor.suffix).map(|l| (a.id.to_string(), l)))
            .collect();
        self.reader_sync_marks_with(&texts, &anchors, cx);
    }

    fn reader_sync_marks_with(&mut self, texts: &[(u64, String)], anchors: &std::collections::HashMap<String, (usize, std::ops::Range<usize>)>, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else { return };
        let active = self.reader.active();
        let mut by_block: std::collections::HashMap<u64, Vec<Mark>> = std::collections::HashMap::new();
        for c in self.reader.cards.iter().filter(|c| c.state != State::Dismissed) {
            let Some((i, r)) = anchors.get(&c.id) else { continue };
            let Some((block, _)) = texts.get(*i) else { continue };
            by_block.entry(*block).or_default().push(Mark { ann: c.id.clone(), range: r.clone(), kind: c.kind, quote: c.quote.clone(), at: c.at });
        }
        // delu_mobile hook: the writer's own highlights and notes are filled in pear (marks.rs)
        if let (Some(path), Some(b)) = (self.reader.path.as_deref(), self.reader.bridge.as_ref()) {
            for a in b.annotations(path).iter().filter(|a| a.kind.is_user() && a.state != State::Dismissed) {
                let Some((i, r)) = anchors.get(&a.id.to_string()) else { continue };
                let Some((block, _)) = texts.get(*i) else { continue };
                by_block.entry(*block).or_default().push(Mark { ann: a.id.to_string(), range: r.clone(), kind: a.kind, quote: a.anchor.exact.clone(), at: a.created_at });
            }
        }
        let selected = self.reader.selected.clone();
        ed.update(cx, |e, cx| { e.margin.by_block = by_block; e.margin.active = active; e.margin.selected = selected; cx.notify(); });
    }

    /// The reader's state as JSON, for the debug API and tests.
    pub(crate) fn reader_debug_state(&self, cx: &gpui::App) -> serde_json::Value {
        let painted = self.editor.as_ref().map(|e| e.read(cx).margin.painted.clone());
        let rect = |id: &str| painted.as_ref().and_then(|p| p.borrow().get(id).and_then(|r| r.first().copied())).map(|b| serde_json::json!({
            "x": f32::from(b.origin.x), "y": f32::from(b.origin.y), "w": f32::from(b.size.width), "h": f32::from(b.size.height)
        }));
        let notes: Vec<_> = self.reader.cards.iter().map(|c| serde_json::json!({
            "id": c.id, "kind": format!("{:?}", c.kind), "label": c.label, "fallacy": c.fallacy, "state": format!("{:?}", c.state),
            "quote": c.quote, "title": c.title, "body": c.body, "question": c.question, "block": c.block,
            "selected": self.reader.selected.as_deref() == Some(c.id.as_str()), "rect": rect(&c.id),
            "blockTop": c.block.and_then(|b| self.editor.as_ref().and_then(|e| e.read(cx).margin.last_bounds.borrow().get(&crate::model::BlockId(b)).map(|r| f32::from(r.top())))),
            "thread": c.thread.iter().map(|l| serde_json::json!({"mine": l.mine, "body": l.body})).collect::<Vec<_>>(),
            "sources": c.sources.iter().map(|s| serde_json::json!({"noteId": s.note_id, "title": s.title, "date": s.date, "quote": s.quote})).collect::<Vec<_>>(),
        })).collect();
        serde_json::json!({
            "note": self.reader.path, "status": if self.reader.status == Status::Reading { "reading" } else { "idle" },
            "statusText": self.reader.status_text(), "reserve": self.reader.reserve.get(), "error": self.reader.error, "notes": notes,
                        "undo": self.reader.undo.iter().map(|(i, _)| i.clone()).collect::<Vec<_>>(),
            "fewer": self.reader.fewer.map(|k| format!("{k:?}")), "marginOpen": self.reader.margin_open,
        })
    }

    /// Opens the note titled `title` (debug API).
    pub(crate) fn reader_debug_open(&mut self, title: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.entries.iter().find(|e| e.title == title || e.meta.rel.trim_end_matches(".md") == title).map(|e| e.id.clone()) else { return false };
        let ws = cx.entity();
        let Some(handle) = cx.windows().into_iter().find_map(|w| w.downcast::<Workspace>()) else { return false };
        drop(ws);
        cx.defer(move |cx| { let _ = handle.update(cx, |w, window, cx| w.open(&id, window, cx)); });
        true
    }

    /// Reader notes for the debug API and tests: kind, state, quote.
    pub(crate) fn reader_kind_label(kind: Kind) -> &'static str { kinds::style(kind).label }
}
