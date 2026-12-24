//! One Note sheet (ux-simplify slice 5): the ⋯ menu's Note… row opens a single tabbed
//! sheet — **Details** (words, path, dates, size), **Properties** (front matter) and
//! **History** (past versions; picking one closes the sheet and opens the existing
//! history drawer/preview flow). It replaces the three sibling surfaces 文档信息 /
//! Properties / 版本历史.
//!
//! The sheet is a snapshot taken at open (`NoteSheet`), session-only: nothing is
//! persisted, and the tab resets to Details next time. One shared render: a centred
//! dialog at wide widths, a bottom sheet at Compact (the `outline_sheet.rs` pattern,
//! DESIGN sheet rule). Phone vs desktop differs only in that placement.

use crate::app::Workspace;
use crate::design::{Segment, Segmented};
use crate::docinfo::{DocInfo, char_count, doc_text, format_size, properties, word_count};
use crate::ui::{format_date, format_relative, format_time};
use crate::window_frame::RoundWindow as _;
use gpui::{prelude::FluentBuilder, *};

/// Which tab of the Note sheet is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteTab {
    #[default]
    Details,
    Properties,
    History,
}

/// One past version in the History tab: the snapshot's name (what the history drawer
/// previews), when it was kept, its given name if any, and the line counts against
/// the next older version (`None` for the earliest, as in the drawer).
#[derive(Clone, Debug)]
pub(crate) struct NoteVersion {
    pub name: String,
    pub ms: u64,
    pub label: Option<String>,
    pub delta: Option<(usize, usize)>,
}

/// The Note sheet's snapshot, taken when it opens.
#[derive(Clone, Debug)]
pub struct NoteSheet {
    pub tab: NoteTab,
    /// The note the sheet was opened on (a History pick previews its versions).
    pub id: String,
    pub info: DocInfo,
    pub props: Vec<(String, String)>,
    /// Past versions, newest first.
    pub versions: Vec<NoteVersion>,
    /// The versions' line counts are worked out: once, when History first shows (A12-07).
    pub deltas: bool,
}

impl Workspace {
    /// Note…: snapshot the open note's details, front matter and versions, and open
    /// the sheet on Details. Session-only; writes nothing.
    pub fn open_note_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush(cx);
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let Some(meta) = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.meta.clone())
        else {
            return;
        };
        let doc = &ed.read(cx).core.doc;
        let text = doc_text(doc);
        let info = DocInfo {
            created: meta.created,
            modified: meta.modified,
            words: word_count(&text),
            chars: char_count(&text),
            size: self.store.size_of(&id, doc),
            path: self
                .store
                .file_path(&id)
                .or_else(|| self.store.local_path(&id)),
            shown: self.shown_path(&id, crate::local_folders::paths_readable()),
            local: meta.local(),
            place: self
                .entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| self.folder_name(&e.top))
                .unwrap_or_default(),
        };
        let props = properties(&self.store.front_matter_of(&id));
        // The same version list the history drawer shows; its line counts wait for History.
        let versions = self
            .store
            .versions(&id)
            .into_iter()
            .map(|v| NoteVersion {
                name: v.name,
                ms: v.ms,
                label: v.label,
                delta: None,
            })
            .collect();
        self.doc_sheet = Some(NoteSheet {
            tab: NoteTab::Details,
            id,
            info,
            props,
            versions,
            deltas: false,
        });
        self.doc_menu = false;
        self.doc_sub = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Shut the sheet without picking a version (✕ / scrim / Esc).
    pub(crate) fn close_note_sheet(&mut self, cx: &mut Context<Self>) {
        if self.doc_sheet.is_some() {
            self.doc_sheet = None;
            cx.notify();
        }
    }

    pub(crate) fn set_note_tab(&mut self, tab: NoteTab, cx: &mut Context<Self>) {
        if let Some(sheet) = self.doc_sheet.as_mut() {
            sheet.tab = tab;
        }
        if tab == NoteTab::History {
            self.note_sheet_deltas();
        }
        cx.notify();
    }

    /// Each version's lines added and removed against the one before it, the same counts the
    /// history drawer shows. Worked out once, the first time History shows: opening the sheet on
    /// Details diffs nothing (A12-07).
    fn note_sheet_deltas(&mut self) {
        let Some(sheet) = self.doc_sheet.as_ref().filter(|s| !s.deltas) else {
            return;
        };
        let id = sheet.id.clone();
        let names: Vec<String> = sheet.versions.iter().map(|v| v.name.clone()).collect();
        let deltas: Vec<Option<(usize, usize)>> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let older = names.get(i + 1)?;
                self.store
                    .version_diff(&id, name, Some(older))
                    .ok()
                    .map(|lines| delu_doc::diff::counts(&lines))
            })
            .collect();
        if let Some(sheet) = self.doc_sheet.as_mut() {
            for (v, d) in sheet.versions.iter_mut().zip(deltas) {
                v.delta = d;
            }
            sheet.deltas = true;
        }
    }

    /// A History pick: close the sheet and run the existing history flow — the drawer
    /// opens and the picked version is the one previewed in the page.
    pub(crate) fn pick_note_version(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.doc_sheet.take() else {
            return;
        };
        self.open_history(&sheet.id, window, cx);
        self.preview_version(name, window, cx);
    }

    /// The sheet: a centred dialog at wide widths, a bottom sheet at Compact.
    pub(crate) fn render_note_sheet(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sheet = self.doc_sheet.clone()?;
        let compact = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        let body = sheet_body(&sheet, compact, cx);
        if compact {
            return Some(compact_sheet(sheet.tab, body, window, cx));
        }
        let close = cx.listener(|w, _, _, cx| w.close_note_sheet(cx));
        let ws = cx.entity().downgrade();
        let modal = crate::design::Dialog::new("note-sheet")
            .keys(
                &self.dialog_focus,
                move |_, cx| {
                    let _ = ws.update(cx, |w, cx| w.close_note_sheet(cx));
                },
                None::<fn(&mut Window, &mut App)>,
            )
            .w(px(640.))
            .h(px(520.))
            .p_0()
            .gap_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(close)
            // it has no `title` of its own: its header is called what it says
            .aria_label(crate::settings::tr("文档信息", "Note"))
            .child(
                div()
                    .id("note-sheet")
                    .debug_selector(|| "note-sheet".into())
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(sheet_header())
                    .child(tab_bar(sheet.tab, cx))
                    .child(body),
            );
        Some(
            deferred(
                crate::design::scrim()
                    .id("note-sheet-mask")
                    .debug_selector(|| "note-sheet-mask".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| w.close_note_sheet(cx)),
                    )
                    .child(modal),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

/// The sheet's title row (the wide dialog's ✕ comes from `Dialog::closable`).
fn sheet_header() -> AnyElement {
    div()
        .flex_none()
        .h(px(56.))
        .px(px(24.))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(crate::design::color::border())
        .child(
            div()
                .text_size(px(16.))
                .line_height(px(20.))
                .child(crate::settings::tr("文档信息", "Note")),
        )
        .into_any_element()
}

/// Details / Properties / History, one segmented control in both placements.
fn tab_bar(tab: NoteTab, cx: &mut Context<Workspace>) -> AnyElement {
    let seg = |ix: usize,
               id: &'static str,
               selector: &'static str,
               label: SharedString,
               on: bool,
               pick: NoteTab,
               cx: &mut Context<Workspace>| {
        div()
            .id(("note-tab-wrap", ix))
            .debug_selector(move || selector.into())
            .flex_1()
            .child(
                Segment::new(id, label)
                    .selected(on)
                    .on_click(cx.listener(move |w, _, _, cx| w.set_note_tab(pick, cx))),
            )
    };
    div()
        .flex_none()
        .px(px(24.))
        .pt(px(16.))
        .child(
            Segmented::new()
                .named("note-sheet-tabs")
                .child(seg(
                    0,
                    "note-tab-details",
                    "note-tab-details",
                    crate::settings::tr("详情", "Details").into(),
                    tab == NoteTab::Details,
                    NoteTab::Details,
                    cx,
                ))
                .child(seg(
                    1,
                    "note-tab-properties",
                    "note-tab-properties",
                    crate::settings::tr("属性", "Properties").into(),
                    tab == NoteTab::Properties,
                    NoteTab::Properties,
                    cx,
                ))
                .child(seg(
                    2,
                    "note-tab-history",
                    "note-tab-history",
                    crate::settings::tr("版本历史", "History").into(),
                    tab == NoteTab::History,
                    NoteTab::History,
                    cx,
                )),
        )
        .into_any_element()
}

/// The open tab's content, in the sheet's one scrolling body.
fn sheet_body(sheet: &NoteSheet, compact: bool, cx: &mut Context<Workspace>) -> AnyElement {
    let inner: AnyElement = match sheet.tab {
        NoteTab::Details => details_body(&sheet.info, compact),
        NoteTab::Properties => properties_body(&sheet.props, compact),
        NoteTab::History => history_body(&sheet.versions, cx),
    };
    div()
        .id("note-sheet-list")
        .debug_selector(|| "note-sheet-list".into())
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(24.))
        .child(inner)
        .into_any_element()
}

fn details_body(info: &DocInfo, compact: bool) -> AnyElement {
    let section = |title: &'static str| {
        div()
            .text_size(px(13.))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(crate::design::color::foreground())
            .child(title)
    };
    let tile = |label: &'static str, value: String, big: bool| {
        div()
            .flex_1()
            .min_w(px(220.))
            .h(px(if big { 44. } else { 40. }))
            .pl(px(16.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded(px(crate::design::R))
            .bg(crate::design::color::muted())
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(crate::design::color::muted_foreground())
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(if big { 19. } else { 13. }))
                    .line_height(px(if big { 26. } else { 20. }))
                    .when(big, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .text_color(crate::design::color::foreground())
                    .child(value),
            )
    };
    let grid = |tiles: Vec<Div>| {
        div()
            .mt(px(12.))
            .flex()
            .flex_wrap()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .children(tiles)
    };
    div()
        .flex()
        .flex_col()
        .child(section(crate::settings::text("概览")))
        .child(grid(vec![
            tile(
                crate::settings::text("创建时间"),
                format_date(info.created),
                false,
            ),
            tile(
                crate::settings::text("最近修改"),
                format_relative(info.modified),
                false,
            ),
        ]))
        .child(
            div()
                .mt(px(24.))
                .child(section(crate::settings::text("文档统计"))),
        )
        .child(grid(vec![
            tile(
                crate::settings::text("总字数"),
                info.words.to_string(),
                true,
            ),
            tile(
                crate::settings::text("总字符数"),
                info.chars.to_string(),
                true,
            ),
            tile(crate::settings::text("大小"), format_size(info.size), true),
        ]))
        // 存储位置: the file itself, edited where it is — what 打开 means, and what 导入 copied into.
        .child(
            div()
                .mt(px(24.))
                .child(section(crate::settings::tr("存储位置", "Location"))),
        )
        .when_some(info.path.clone(), |d, path| {
            let explain = if info.local {
                crate::settings::tr(
                    "改动直接写回这个文件",
                    "Changes save straight back to this file.",
                )
                .to_string()
            } else {
                crate::localized_format!(
                    "在「{}」：改动直接写入这个文件",
                    "In “{}”: changes save straight into this file.",
                    info.place
                )
            };
            // On Compact the path gets its own full-width lines (wrapping, never
            // ellipsised) and the button sits under the explanation; wide keeps the
            // one-row card with the path ellipsised to the room beside the button.
            if compact {
                d.child(
                    div()
                        .id("note-sheet-location")
                        .debug_selector(|| "note-sheet-location".into())
                        .mt(px(12.))
                        .w_full()
                        .px(px(16.))
                        .py(px(10.))
                        .rounded(px(crate::design::R))
                        .bg(crate::design::color::muted())
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("note-sheet-path")
                                        .debug_selector(|| "note-sheet-path".into())
                                        .w_full()
                                        .text_size(px(13.))
                                        .line_height(px(20.))
                                        .text_color(crate::design::color::foreground())
                                        .child(info.shown.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(crate::design::color::muted_foreground())
                                        .child(explain),
                                ),
                        )
                        // no file manager to show it in on a phone or in a browser
                        .when(crate::local_folders::paths_readable(), |d| {
                            d.child(
                                div().flex().child(
                                    crate::design::Button::outline("note-sheet-reveal")
                                        .sized(crate::design::ButtonSize::Sm)
                                        .label(crate::local_folders::show_in_files())
                                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                                ),
                            )
                        }),
                )
            } else {
                d.child(
                    div()
                        .id("note-sheet-location")
                        .debug_selector(|| "note-sheet-location".into())
                        .mt(px(12.))
                        .w_full()
                        .px(px(16.))
                        .py(px(10.))
                        .rounded(px(crate::design::R))
                        .bg(crate::design::color::muted())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("note-sheet-path")
                                        .debug_selector(|| "note-sheet-path".into())
                                        .text_size(px(13.))
                                        .line_height(px(20.))
                                        .text_color(crate::design::color::foreground())
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(info.shown.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(crate::design::color::muted_foreground())
                                        .child(explain),
                                ),
                        )
                        // no file manager to show it in on a phone or in a browser
                        .when(crate::local_folders::paths_readable(), |d| {
                            d.child(
                                crate::design::Button::outline("note-sheet-reveal")
                                    .sized(crate::design::ButtonSize::Sm)
                                    .label(crate::local_folders::show_in_files())
                                    .on_click(move |_, _, cx| cx.reveal_path(&path)),
                            )
                        }),
                )
            }
        })
        .into_any_element()
}

fn properties_body(rows: &[(String, String)], compact: bool) -> AnyElement {
    let key_w = if compact { 110. } else { 140. };
    let mut body = div().flex().flex_col().gap(px(8.));
    if rows.is_empty() {
        body = body.child(
            div()
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(crate::design::color::muted_foreground())
                .child("This note has no front matter."),
        );
    }
    for (k, v) in rows {
        body = body.child(
            div()
                .flex()
                .gap(px(16.))
                .px(px(16.))
                .py(px(8.))
                .rounded(px(crate::design::R))
                .bg(crate::design::color::muted())
                .child(
                    div()
                        .flex_none()
                        .w(px(key_w))
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(crate::design::color::muted_foreground())
                        .child(k.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(crate::design::color::foreground())
                        .child(v.clone()),
                ),
        );
    }
    body.into_any_element()
}

/// `+12 行 −3 行`, or the note that this is the earliest snapshot — the drawer's words.
fn delta_text(delta: Option<(usize, usize)>) -> String {
    match delta {
        None => crate::settings::tr("最早的一份", "Earliest").to_string(),
        Some((0, 0)) => crate::settings::tr("与上一份同行数", "Same length").to_string(),
        Some((a, 0)) => crate::localized_format!("+{} 行", "+{} lines", a),
        Some((0, r)) => crate::localized_format!("−{} 行", "−{} lines", r),
        Some((a, r)) => crate::localized_format!("+{} 行 −{} 行", "+{} −{} lines", a, r),
    }
}

fn history_body(versions: &[NoteVersion], cx: &mut Context<Workspace>) -> AnyElement {
    if versions.is_empty() {
        return div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .pt(px(32.))
            .px(px(28.))
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::design::color::foreground())
                    .child(crate::settings::tr("还没有历史版本", "No versions yet")),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(crate::design::color::muted_foreground())
                    .text_center()
                    .child(crate::settings::tr(
                        "编辑时每 5 分钟自动保存一份。保留份数：设置 › 通用 › 版本历史。",
                        "A version is kept every 5 minutes as you edit. How many are kept: Settings › General › Version history.",
                    )),
            )
            .into_any_element();
    }
    let mut body = div().flex().flex_col().gap(px(4.));
    for (ix, v) in versions.iter().enumerate() {
        let selector: &'static str = match ix {
            0 => "note-version-0",
            1 => "note-version-1",
            2 => "note-version-2",
            3 => "note-version-3",
            4 => "note-version-4",
            5 => "note-version-5",
            6 => "note-version-6",
            7 => "note-version-7",
            8 => "note-version-8",
            9 => "note-version-9",
            _ => "note-version-n",
        };
        let name = v.name.clone();
        let secs = v.ms / 1000;
        body = body.child(
            div()
                .id(("note-version", ix))
                .debug_selector(move || selector.into())
                .flex_none()
                .h(px(52.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(12.))
                .rounded(px(crate::design::R))
                .cursor_pointer()
                .hover(|s| s.bg(crate::design::color::muted()))
                .on_click(
                    cx.listener(move |w, _, window, cx| w.pick_note_version(&name, window, cx)),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(118.))
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(crate::design::color::foreground())
                        .child(format_time(secs)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .when_some(v.label.clone(), |d, l| {
                            d.child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(crate::design::color::foreground())
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(l),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(crate::design::color::muted_foreground())
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(delta_text(v.delta)),
                        ),
                ),
        );
    }
    body.into_any_element()
}

/// The Compact placement: the same header, tabs and body as a sheet rising from the
/// bottom edge (the outline sheet's pattern).
fn compact_sheet(
    tab: NoteTab,
    body: AnyElement,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let content = vec![tab_bar(tab, cx), body];
    bottom_sheet(
        SheetIds {
            sheet: "note-sheet",
            close: "note-sheet-close",
            mask: "note-sheet-mask",
        },
        crate::settings::tr("文档信息", "Note").into(),
        content,
        Workspace::close_note_sheet,
        true,
        window,
        cx,
    )
}

/// What tests find a bottom sheet's parts by.
#[derive(Clone, Copy)]
pub(crate) struct SheetIds {
    pub sheet: &'static str,
    pub close: &'static str,
    pub mask: &'static str,
}

/// A titled sheet rising from the bottom edge, with a ✕ and a veil that closes it. `tall`: it
/// takes the height of a sheet that scrolls, rather than its content's.
pub(crate) fn bottom_sheet(
    ids: SheetIds,
    title: SharedString,
    content: Vec<AnyElement>,
    on_close: fn(&mut Workspace, &mut Context<Workspace>),
    tall: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let vh = f32::from(crate::window_frame::content(window).size.height);
    let vw = f32::from(crate::window_frame::content(window).size.width);
    let inner = div()
        .id(ids.sheet)
        .debug_selector(move || ids.sheet.into())
        .relative()
        .w(px(vw))
        .max_h(px(vh * 0.85))
        .when(tall, |d| d.h(px(vh * 0.85)))
        .flex()
        .flex_col()
        .bg(crate::design::color::popover())
        .border_t_1()
        .border_color(crate::design::color::border())
        .rounded_t(px(crate::delu_mobile::sheet::RADIUS))
        .round_window_bottom()
        .shadow(crate::design::shadow::popover())
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w(px(36.))
                .h(px(5.))
                .rounded(px(3.))
                .bg(crate::design::color::border())
                .mx_auto()
                .mt(px(8.))
                .mb(px(2.)),
        )
        .child(
            div()
                .flex_none()
                .h(px(48.))
                .px(px(24.))
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_size(px(16.)).line_height(px(20.)).child(title))
                .child(
                    crate::design::Button::ghost(ids.close)
                        .debug_selector(move || ids.close.into())
                        .sized(crate::design::ButtonSize::Sm)
                        .icon("x")
                        .aria_label("Close")
                        .on_click(cx.listener(move |w, _, _, cx| on_close(w, cx))),
                ),
        )
        .children(content)
        .child(
            div()
                .flex_none()
                .h(px(crate::delu_mobile::insets::foot(12.))),
        );
    let scrim = div()
        .id(ids.mask)
        .debug_selector(move || ids.mask.into())
        .absolute()
        .inset_0()
        .occlude()
        .bg(crate::design::color::overlay())
        .round_window()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |w, _, _, cx| on_close(w, cx)),
        );
    div()
        .absolute()
        .inset_0()
        .child(scrim)
        .child(
            deferred(
                anchored()
                    .position(crate::window_frame::at(window, 0., vh))
                    .anchor(Anchor::BottomLeft)
                    .child(inner),
            )
            .with_priority(3),
        )
        .into_any_element()
}
