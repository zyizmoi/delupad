//! 双向链接: the @文档 panel. The library side (titles) comes from the
//! workspace (`Editor::set_links`); who links here is the Connections
//! panel's Linked here section (`Workspace::linked_here`).

use std::rc::Rc;

use super::core::{Pos, Selection};
use super::overlays::at;
use super::view::Editor;
use crate::design::{MenuItem, Popover};
use crate::editor_theme::Theme;
use crate::editor_ui::{icon, ui_text};
use crate::model::{BlockId, DocLink};
use crate::settings::display_title;
use gpui::*;

#[derive(Clone, Debug, PartialEq)]
pub struct DocRef {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    /// A folder rather than a document (the library's `meta.folder`).
    pub folder: bool,
    pub modified: u64,
    pub opened: u64,
}

/// A document linking here, with the paragraphs that do.
#[derive(Clone, Debug, PartialEq)]
pub struct Backlink {
    pub id: String,
    pub lines: Vec<DocLink>,
}

#[derive(Default)]
pub struct Links {
    /// The library, the open document included.
    pub docs: Rc<Vec<DocRef>>,
    pub me: String,
    /// Bumped when a title changes (links re-shape).
    pub generation: u64,
}

/// Which picker is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionKind {
    /// `@`: a link to a note, written as a cite.
    At,
    /// `[[`: a wiki link, written `[[title]]` in the file.
    Wiki,
}

/// The open link picker: `trigger` is the byte offset of the "@" or "[[" and
/// the query is `text[start..caret]`.
#[derive(Clone, Debug)]
pub struct Mention {
    pub block: BlockId,
    pub kind: MentionKind,
    pub trigger: usize,
    pub start: usize,
    pub selected: usize,
    /// The selected words a "Link to a note" pick wraps as the label
    /// (`[[target|words]]`); `None` when the picker opened by typing.
    pub label: Option<String>,
}

/// A folder in the @ panel gets the outline folder glyph on a blue tile, drawn in the page glyph's line color.
fn folder_avatar(size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(size / 5.))
        .bg(Theme::primary_500())
        .flex()
        .items_center()
        .justify_center()
        .child(crate::ui::icon("folder", size * 0.625, Theme::bg_body()))
}

/// A picked note's title as `[[…]]` can carry it: a control character or a
/// closing bracket would end the link early, and a `|` would split the target,
/// so they become spaces (the label keeps the rest of the title).
pub(crate) fn wiki_parts(title: &str) -> (String, String) {
    let label: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| *c != ']')
        .collect();
    let target = label.replace('|', " ").trim().to_string();
    let label = label.trim().to_string();
    if target.is_empty() {
        (label.clone(), label)
    } else {
        (target, label)
    }
}

impl Editor {
    /// Hands the editor the library's titles as a shared list: the same `Rc` again is
    /// known unchanged without comparing every entry, and the live-title map
    /// indexes into it instead of copying every title (X04-09).
    pub fn set_links_shared(&mut self, me: String, docs: Rc<Vec<DocRef>>, cx: &mut Context<Self>) {
        let l = &mut self.links;
        if l.me != me {
            *l = Links {
                generation: l.generation,
                ..Links::default()
            };
            l.me = me;
        }
        if !Rc::ptr_eq(&l.docs, &docs) && *l.docs != *docs {
            let by_id = docs
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.clone(), i))
                .collect();
            super::text::DOC_TITLES.with(|t| {
                *t.borrow_mut() = super::text::DocTitles {
                    docs: docs.clone(),
                    by_id,
                }
            });
            l.docs = docs;
            l.generation += 1;
        }
        cx.notify();
    }

    // ---- @ panel

    pub(super) fn maybe_open_mention(&mut self, kind: MentionKind, trigger_len: usize) {
        let h = self.core.sel.head;
        if h.block == crate::editor::core::TITLE
            || self.core.is_code(h.block)
            || h.offset < trigger_len
        {
            return;
        }
        if !self.core.kind_of(h.block).is_some_and(|k| k.has_text()) {
            return;
        }
        let text = self
            .core
            .text_of(h.block)
            .map(|t| t.text.as_str())
            .unwrap_or("");
        let trigger = h.offset - trigger_len;
        let typed = text.get(trigger..h.offset);
        let ok = match kind {
            MentionKind::At => matches!(typed, Some("@") | Some("＠")),
            MentionKind::Wiki => typed == Some("[["),
        };
        if !ok {
            return;
        }
        self.mention = Some(Mention {
            block: h.block,
            kind,
            trigger,
            start: h.offset,
            selected: 0,
            label: None,
        });
        self.mention_scroll.set_offset(Point::default());
    }

    /// The `[[query]]` just finished (or an open wiki picker's query): the
    /// block, the span to replace, and the text it shows. Only a complete
    /// `[[…]]` closes with no newline inside it.
    pub(super) fn wiki_closed_span(&self) -> Option<(BlockId, std::ops::Range<usize>, String)> {
        let head = self.core.sel.head;
        let text = self.core.text_of(head.block)?.text.clone();
        let (trigger, caret) = match self
            .mention
            .as_ref()
            .filter(|m| m.kind == MentionKind::Wiki && m.block == head.block)
        {
            Some(m) => (m.trigger, head.offset),
            None => (text.get(..head.offset)?.rfind("[[")?, head.offset),
        };
        let inner = text.get(trigger + 2..caret)?.strip_suffix("]]")?;
        (!inner.is_empty() && !inner.contains(['\n', '\r']))
            .then(|| (head.block, trigger..caret, inner.to_string()))
    }

    /// Turn a finished `[[query]]` into a chip, or leave the text raw. True when
    /// a chip was made.
    pub(super) fn chipify_wiki(&mut self) -> bool {
        let Some((block, range, query)) = self.wiki_closed_span() else {
            return false;
        };
        let (target, label) = wiki_parts(&query);
        self.mention = None;
        self.core
            .insert_wikilink(block, range, &target, &label)
            .is_some()
    }

    pub(super) fn sync_mention(&mut self) {
        let Some(m) = self.mention.clone() else {
            return;
        };
        let sel = self.core.sel;
        let text = self
            .core
            .text_of(m.block)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        let query = text
            .get(m.start..sel.head.offset.max(m.start))
            .unwrap_or("");
        let prefix_ok = match m.kind {
            // A typed "@", or a picker opened by a button (nothing typed, or a selection kept).
            MentionKind::At => {
                matches!(text.get(m.trigger..m.start), Some("" | "@" | "＠")) || m.label.is_some()
            }
            MentionKind::Wiki => text.get(m.trigger..m.start) == Some("[["),
        };
        let closed = m.kind == MentionKind::Wiki && query.contains("]]");
        let close = !sel.is_collapsed()
            || self.core.in_block_mode()
            || sel.head.block != m.block
            || sel.head.offset < m.start
            || sel.head.offset > text.len()
            || !prefix_ok
            || closed
            || query.contains('\n')
            || query.chars().count() > 40
            || (query.ends_with(' ') && self.mention_results().is_empty());
        if close {
            self.mention = None;
            return;
        }
        let n = self.mention_results().len();
        if let Some(m) = &mut self.mention {
            m.selected = m.selected.min(n.saturating_sub(1));
        }
    }

    fn mention_query(&self) -> String {
        let Some(m) = &self.mention else {
            return String::new();
        };
        let text = self
            .core
            .text_of(m.block)
            .map(|t| t.text.as_str())
            .unwrap_or("");
        let raw = text.get(m.start..self.core.sel.head.offset).unwrap_or("");
        // A closing `]]` ends the link, not the search: the rows stay while
        // the closing bracket is typed.
        let raw = match m.kind {
            MentionKind::At => raw,
            MentionKind::Wiki => raw.split(']').next().unwrap_or(""),
        };
        raw.trim().to_string()
    }

    /// Matching documents: the most recently opened first, or title matches.
    fn mention_results(&self) -> Vec<DocRef> {
        let q = self.mention_query().to_lowercase();
        let folders = self
            .mention
            .as_ref()
            .is_some_and(|m| m.kind == MentionKind::At);
        // Filtered and ordered by reference; only the 20 shown are cloned (A03-14).
        let mut out: Vec<&DocRef> = self
            .links
            .docs
            .iter()
            // A wiki link names a note; the @ panel links folders too.
            .filter(|d| d.id != self.links.me && (folders || !d.folder))
            .filter(|d| q.is_empty() || display_title(&d.title).to_lowercase().contains(&q))
            .collect();
        if q.is_empty() {
            out.sort_by(|a, b| b.opened.cmp(&a.opened).then(b.modified.cmp(&a.modified)));
        } else {
            out.sort_by_key(|e| std::cmp::Reverse(e.modified));
        }
        out.into_iter().take(20).cloned().collect()
    }

    /// Keys while the link picker is open. Returns true when consumed.
    pub(super) fn mention_key(
        &mut self,
        up: Option<bool>,
        enter: bool,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(m) = self.mention.clone() else {
            return false;
        };
        if close {
            self.mention = None;
            // Cancelling a selection-opened picker puts the selection back.
            if m.label.is_some() {
                self.core.sel = Selection {
                    anchor: Pos::new(m.block, m.trigger),
                    head: Pos::new(m.block, m.start),
                };
            }
            cx.notify();
            return true;
        }
        let results = self.mention_results();
        if let Some(up) = up {
            let n = results.len().max(1);
            let v = if up {
                (m.selected + n - 1) % n
            } else {
                (m.selected + 1) % n
            };
            if let Some(m) = &mut self.mention {
                m.selected = v;
            }
            self.mention_scroll.scroll_to_item(v);
            cx.notify();
            return true;
        }
        if enter {
            match results.get(m.selected) {
                Some(d) => self.pick_mention(d.clone(), window, cx),
                None => {
                    self.mention = None;
                    // A raw `[[query]]` with no match still becomes a chip.
                    if m.kind == MentionKind::Wiki {
                        self.chipify_wiki();
                    }
                }
            }
            cx.notify();
            return true;
        }
        false
    }

    fn pick_mention(&mut self, d: DocRef, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.mention.take() else { return };
        let head = self.core.sel.head;
        match m.kind {
            // One write path: a note pick is a wikilink however the picker
            // opened (`@`, `[[`, slash, selection bar, palette). A folder
            // pick (the `@` panel only) stays a document link, which is
            // what opens the folder.
            MentionKind::At if d.folder => {
                self.core.sel = Selection {
                    anchor: Pos::new(m.block, m.trigger),
                    head,
                };
                let link = crate::model::InlineDocLink {
                    id: d.id,
                    title: display_title(&d.title).to_string(),
                };
                if self.core.insert_doc_link(&link).is_none() {
                    self.core.sel = Selection::caret(head);
                }
            }
            _ => {
                let title = display_title(&d.title).to_string();
                let (target, title_label) = wiki_parts(&title);
                // What was typed to find the note goes with the pick.
                let label = m.label.unwrap_or(title_label);
                if self
                    .core
                    .insert_wikilink(m.block, m.trigger..head.offset, &target, &label)
                    .is_none()
                {
                    self.core.sel = Selection::caret(head);
                }
            }
        }
        self.changed(window, cx);
    }

    /// "Link to a note" from the slash menu, the keyboard bar, the selection bars and the
    /// palette: the picker at the caret. It types nothing, so closed without a choice it leaves
    /// the note as it was. Over a one-block selection the selection is kept as the link's label.
    /// A multi-block selection links from its start instead of wrapping lines it cannot label.
    pub fn open_note_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (start, end) = self.core.ordered();
        if start.block == crate::editor::core::TITLE
            || self.core.is_code(start.block)
            || !self.core.kind_of(start.block).is_some_and(|k| k.has_text())
        {
            return;
        }
        window.focus(&self.focus, cx);
        // The word still being composed on a phone keyboard stays the person's.
        self.unmark_text(window, cx);
        let words = if start != end && start.block == end.block {
            self.core
                .text_of(start.block)
                .and_then(|t| t.text.get(start.offset..end.offset).map(str::to_string))
                .filter(|w| !w.is_empty() && !w.contains(['\n', '\r']))
        } else {
            None
        };
        let caret = if words.is_some() { end } else { start };
        self.core.sel = Selection::caret(caret);
        self.mention = Some(Mention {
            block: start.block,
            kind: MentionKind::At,
            trigger: start.offset,
            start: caret.offset,
            selected: 0,
            label: words,
        });
        self.mention_scroll.set_offset(Point::default());
        self.changed(window, cx);
    }

    /// 280 wide, the documents as 48px options, in the editor's list
    /// popover (grey row highlight).
    pub(super) fn mention_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let m = self.mention.as_ref()?;
        let (p, lh) = self.point_of(Pos::new(m.block, m.trigger))?;
        let q = self.mention_query();
        let results = self.mention_results();
        let pad = crate::design::menu::PAD;
        let mut list = crate::design::scroll::make_room(
            div()
                .id("mention-list")
                .max_h(px(366.))
                .overflow_y_scroll()
                .track_scroll(&self.mention_scroll)
                .py(px(pad))
                .flex()
                .flex_col(),
            "mention-list",
            pad,
        )
        .child(crate::design::scroll::bar(
            "mention-list",
            &self.mention_scroll,
            crate::design::geo().menu_r,
        ));
        // Both triggers get the named header: whichever the writer typed,
        // the picker says what it does and shows the other trigger. Header
        // and footer sit outside the scroller, so they never scroll away.
        let header = div()
            .px(px(12.))
            .pt(px(4.))
            .pb(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(Theme::text_caption())
            .child(ui_text(crate::settings::text("Link to a note")))
            .child(
                div()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(11.))
                    .child("@ or [["),
            );
        if results.is_empty() {
            list = list.child(
                div()
                    .p(px(16.))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(Theme::text_caption())
                    .child(ui_text(crate::settings::text(
                        "没有匹配结果，换个关键词试试吧",
                    ))),
            );
        }
        for (k, d) in results.into_iter().enumerate() {
            let title = display_title(&d.title).to_string();
            let mut runs = vec![];
            let lower = title.to_lowercase();
            if let Some(at) = (!q.is_empty())
                .then(|| lower.find(&q.to_lowercase()))
                .flatten()
                .filter(|&a| title.is_char_boundary(a) && title.is_char_boundary(a + q.len()))
            {
                runs.push((0..at, Theme::text()));
                runs.push((at..at + q.len(), Theme::primary_500()));
                runs.push((at + q.len()..title.len(), Theme::text()));
            } else {
                runs.push((0..title.len(), Theme::text()));
            }
            let font = window.text_style().font();
            let hl: Vec<TextRun> = runs
                .into_iter()
                .filter(|(r, _)| !r.is_empty())
                .map(|(r, c)| TextRun {
                    len: r.len(),
                    font: font.clone(),
                    color: c,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                })
                .collect();
            let avatar = if d.folder {
                folder_avatar(32.).into_any_element()
            } else {
                match &d.icon {
                    Some(e) => div()
                        .size(px(32.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(24.))
                        .child(e.clone())
                        .into_any_element(),
                    None => div()
                        .relative()
                        .flex_none()
                        .size(px(32.))
                        .child(icon("doc-blue", 32., Theme::primary_500()).absolute())
                        .child(icon("doc-blue-lines", 32., Theme::bg_body()).absolute())
                        .into_any_element(),
                }
            };
            let pick = d.clone();
            list = list.child(
                MenuItem::new(("mention", k))
                    .h(px(48.))
                    .selected(k == m.selected)
                    .leading(avatar)
                    .on_mouse_move(cx.listener(move |e, _: &MouseMoveEvent, _, cx| {
                        if let Some(m) = &mut e.mention
                            && m.selected != k
                        {
                            m.selected = k;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            e.pick_mention(pick.clone(), window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .text_color(Theme::text())
                                    .truncate()
                                    .child(StyledText::new(title).with_runs(hl)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(Theme::text_placeholder())
                                    .truncate()
                                    .child(ui_text(crate::localized_format!(
                                        "最近修改：{}",
                                        "Last modified: {}",
                                        crate::editor_ui::format_ago(d.modified)
                                    ))),
                            ),
                    ),
            );
        }
        let footer = div()
            .px(px(12.))
            .pt(px(7.))
            .pb(px(5.))
            .border_t_1()
            .border_color(Theme::line_divider())
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(Theme::text_caption())
            .child(ui_text(crate::settings::text(
                if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
                    "Tap a note to link to it · tap outside to cancel"
                } else {
                    "Click a note, or press Enter, to link to it · Esc to cancel"
                },
            )));
        let editor = cx.weak_entity();
        let el = Popover::new("mention-box")
            .dismiss(&[], move |_, cx| {
                let _ = editor.update(cx, |e, cx| {
                    e.mention = None;
                    cx.notify();
                });
            })
            .w(px(280.) + crate::design::scroll::room("mention-list", pad))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(list)
                    .child(footer),
            );
        let vh = f32::from(crate::window_frame::content(window).bottom());
        let below = point(p.x, p.y + lh);
        Some(if vh - f32::from(below.y) < 440. {
            at(self.rel(p), Anchor::BottomLeft, el)
        } else {
            at(self.rel(below), Anchor::TopLeft, el)
        })
    }
}
