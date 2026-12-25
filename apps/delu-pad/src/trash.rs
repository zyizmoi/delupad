//! 回收站 page and the confirmation dialogs (删除, 恢复, 彻底删除).
//! Deleted pages wait in the library's `trash/` for the 自动删除 days (1–30, the
//! header's dropdown); each row is a
//! deleted page together with the child pages that went with it.

use crate::app::{Confirm, ConfirmCancel, ConfirmOk, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, Dialog};
use crate::design::{MenuItem, MenuLabel, MenuSeparator, Popover};
use crate::search::doc_icon_named;
use crate::settings::display_title;
use crate::store::{EntryKey, TRASH_DAYS, TrashEntry};
use crate::theme::{self, Theme};
use crate::ui::{TipExt, TitleBarExt, icon, ui_text};
pub(crate) use crate::ui::{ToastKind, row_hover, row_line};
use gpui::{prelude::FluentBuilder, *};

pub const TRASH_MENU_W: f32 = crate::design::menu_w::SM;

struct ListedTrash {
    lists: Vec<(String, Vec<TrashEntry>)>,
    warnings: Vec<String>,
}
struct PurgedTrash {
    errors: Vec<String>,
}

/// What a finished purge has to say: its failures, each as a delete that failed, and the
/// store's warnings as their own words. A warning alone means every delete went through,
/// so it never reads as a failed one.
fn purge_report(errors: &[String], warnings: &[String]) -> (Option<String>, Option<String>) {
    let join = |lines: Vec<String>| {
        (!lines.is_empty()).then(|| lines.join(crate::settings::tr("；", "; ")))
    };
    let failed = errors
        .iter()
        .map(|e| {
            // the toast is plain and never claims nothing changed
            crate::localized_format!(
                "删除失败：{}",
                "Deleting the note failed: {}",
                crate::settings::plain_purge_error_brief(e)
            )
        })
        .collect();
    let warned = warnings
        .iter()
        .map(|w| crate::settings::plain_file_error(w))
        .collect();
    (join(failed), join(warned))
}

/// The columns beside the name (`design/navigation/desktop-trash.png`), as Today's table sets them.
const WAS_IN_W: f32 = 190.;
const GOES_IN_W: f32 = 110.;
/// Room at a row's end for Restore and "…".
const ACTIONS_W: f32 = 104.;

/// 自动删除's choices; 自定义 steps through the days between them.
const DAY_CHOICES: [u64; 5] = [1, 3, 7, 14, 30];

/// Which 回收站 menu a fading one was: a row's menu (its row, where it hung, its corner) or the
/// 自动删除 list. Kept so the menu can be drawn once more for its exit.
#[derive(Clone)]
pub(crate) enum TrashGhost {
    Row(EntryKey, Point<Pixels>, Anchor),
    Days,
}

/// A row's icon, the sidebar's for what it was: a folder's glyph, a file's
/// (Markdown, 画板, 数据表), else the page's emoji or the page glyph.
#[derive(Debug, PartialEq)]
enum RowIcon<'a> {
    Emoji(&'a str),
    Glyph(&'static str),
}

fn row_icon(t: &TrashEntry) -> RowIcon<'_> {
    match &t.icon {
        _ if t.meta.folder.is_some() => RowIcon::Glyph("folder"),
        _ if t.meta.named_by_file() => RowIcon::Glyph(crate::search::file_glyph(&t.meta)),
        Some(e) => RowIcon::Emoji(e),
        None => RowIcon::Glyph("doc"),
    }
}

/// Whole days left before a note goes for good; None on its last day.
fn days_left(deleted: u64, days: u64) -> Option<u64> {
    let left = (deleted + days * 86_400).saturating_sub(crate::time::now());
    (left >= 86_400).then(|| left.div_ceil(86_400))
}

/// The time left in a phone's row, where no column says what it is: "29 days left".
fn remaining(deleted: u64, days: u64) -> String {
    match days_left(deleted, days) {
        None => crate::settings::text("即将彻底删除").into(),
        Some(n) => crate::localized_count!(n, "还剩 {} 天", "{} day left", "{} days left", n),
    }
}

/// The time left under "Goes in": "29 days".
fn goes_in(deleted: u64, days: u64) -> String {
    match days_left(deleted, days) {
        None => crate::settings::tr("不到一天", "Under a day").into(),
        Some(n) => crate::localized_count!(n, "{} 天", "{} day", "{} days", n),
    }
}

/// The page header, as tall as the document's so the header pills sit in
/// the same place: the shared leading cluster (sidebar toggle, pair) and a 13 / 650 crumb.
pub(crate) fn page_header(
    ws: &Workspace,
    title: &'static str,
    extra_right_w: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let title_w =
        crate::delu_shell::bar_text_w(window, crate::settings::text(title), 13., FontWeight(650.));
    page_header_impl(
        ws,
        crate::shell::chrome::crumb_title_named(crate::settings::text(title), "trash-title"),
        false,
        true,
        false,
        title_w,
        extra_right_w,
        window,
        cx,
    )
}

/// `page_header` with any title element (a folder page puts its breadcrumbs there). The caller
/// styles it with [`crate::shell::chrome::crumb`]; everything to its left is the shared cluster.
/// A folder page appends its own right-hand controls (its pen among them), so no New note
/// button is added here for it. `back`: on the phone the bar carries the Back chevron, the only
/// way out it draws; a bar whose own Done is the way out says no.
pub(crate) fn page_header_with(
    ws: &Workspace,
    title: impl IntoElement,
    back: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    page_header_impl(ws, title, back, false, false, 0., 0., window, cx)
}

/// `page_header_with` for a quick page (Today/Inbox/Pinned): on the phone its bar
/// also carries the Back chevron, the way out to the place behind the page. The
/// Trash keeps its close control where it is.
pub(crate) fn quick_page_header_with(
    ws: &Workspace,
    title: impl IntoElement,
    title_w: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    page_header_impl(ws, title, true, true, true, title_w, 0., window, cx)
}

/// The shared left cluster's width as the header draws it (lead, toggle and
/// arrow pair, and the gap before the title) -- the measure the ghost's room
/// and Trash's staged fold both spend from.
fn page_header_left_w() -> f32 {
    use crate::shell::chrome;
    f32::from(chrome::lead())
        + chrome::leading_w(chrome::bar_owns_toggle(), true)
        + f32::from(chrome::gap())
}

fn page_header_impl(
    ws: &Workspace,
    title: impl IntoElement,
    back: bool,
    new_note: bool,
    search: bool,
    title_w: f32,
    extra_right_w: f32,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    use crate::shell::chrome::{self, Toggle};
    let phone = crate::delu_mobile::metrics::current().phone();
    // The New note ghost at the right (design-notes §11.3): the same component as
    // the document bar's, pen plus words while the pane has room for them, the
    // pen alone when it hasn't -- only with no sidebar beside the page (beside
    // it, the sidebar's row is the entry), never on the phone bar. `extra_right_w`
    // is what the caller appends after it (Trash's own controls), measured whole.
    let beside = crate::delu_mobile::sidebar_beside(ws.layout_seen, ws.sidebar_open);
    // Item 45: quick pages carry the same search trigger a note page does when
    // the sidebar is closed (field at wide panes, icon below), so Today, Inbox
    // and Pinned are never searchless. Its width is spent from the New note
    // ghost's room below.
    let gap0 = f32::from(chrome::gap());
    let show_search = search && !beside && !phone;
    let search_w = if show_search {
        let pw = f32::from(crate::window_frame::content(window).size.width)
            - if beside { ws.sidebar_w(window) } else { 0. };
        (if pw >= 1000. { 216. } else { 28. }) + gap0
    } else {
        0.
    };
    let search_el = show_search.then(|| {
        let pw = f32::from(crate::window_frame::content(window).size.width)
            - if beside { ws.sidebar_w(window) } else { 0. };
        if pw >= 1000. {
            crate::folder_page::header::palette_trigger(
                cx,
                if crate::delu_mobile::touch_targets() {
                    200.
                } else {
                    216.
                },
            )
        } else {
            crate::ui::header_icon("quick-search", "search")
                .has_popup()
                .debug_name("palette-trigger-icon")
                .tip(
                    crate::settings::tr("搜索或做任何事…", "Search or do anything…"),
                    Some(crate::shortcuts::hint("workspace::FocusSearch", "⌘ + K")),
                )
                .on_click(cx.listener(|w, _, window, cx| w.open_search(window, cx)))
                .into_any_element()
        }
    });
    let show_new = new_note && !phone && !beside;
    let new_note_el = show_new.then(|| {
        let touch = crate::delu_mobile::touch_targets();
        let bh = if touch { 44. } else { 28. };
        let pane_w = f32::from(crate::window_frame::content(window).size.width)
            - if beside { ws.sidebar_w(window) } else { 0. };
        let left_w = page_header_left_w();
        let word = crate::delu_shell::bar_text_w(
            window,
            crate::settings::tr("新建笔记", "New note"),
            if touch { 14.5 } else { 12.5 },
            FontWeight(600.),
        );
        let gap = f32::from(chrome::gap());
        // The spacer's own two gaps (title-to-spacer, spacer-to-button) stay
        // fixed when the spacer collapses, so they are spent here too.
        let room = pane_w
            - left_w
            - title_w
            - extra_right_w
            - search_w
            - f32::from(chrome::bar_pr())
            - 2. * gap
            - (bh + gap);
        if room >= word + 42. + gap {
            ws.new_note_top_labelled(bh, window, cx)
        } else {
            ws.new_note_compact("tb-new-note", bh, cx)
        }
    });
    // Trash keeps the library sidebar (navigation spec 9.4), so the toggle is the document's.
    // Beside a docked sidebar the sidebar's own header hands it over while the room moves, at the
    // same window position; at rest it draws the toggle itself when the sidebar is away.
    // The pair and the title glide by the bar's own delta, not the page's, so they start where
    // they sat with the sidebar open, land where they sit without it, and never enter the traffic
    // lights on the way (chrome::bar_move).
    let toggle = chrome::bar_owns_toggle().then_some(Toggle::Library);
    let (_, group_dx) = chrome::bar_move(toggle.is_some());
    div()
        .id("page-header")
        .debug_selector(|| "page-header".into())
        .border_b_1()
        .border_color(delu::color(Token::Rule))
        .h(px(chrome::bar_h()))
        .flex_none()
        .flex()
        .items_center()
        .gap(chrome::gap())
        // Clear of the traffic lights, like the document header.
        .pl(chrome::lead())
        .pr(chrome::bar_pr())
        .title_bar()
        .child(chrome::by(
            group_dx,
            chrome::leading(ws, toggle, !phone, true, group_dx, cx),
        ))
        // On the phone the bar has no arrow pair: the Back chevron after the toggle
        // is the way out (the note bar's `phone_back`), shown only when a place
        // sits behind this page.
        .when_some(
            (back && phone).then(|| ws.back_entry_label()).flatten(),
            |d, label| d.child(chrome::by(group_dx, chrome::phone_back(label, cx))),
        )
        .child(chrome::by(group_dx, title))
        .child(div().flex_1())
        .children(search_el)
        .children(new_note_el)
}

/// Centred empty-state illustration and caption.
/// An illustration in the app's look: `illus/dark/…` beside `illus/…` holds the dark one (light greys
/// mirrored to deep ones), so a white bin doesn't glow on a dark page.
pub(crate) fn illus_for(path: &'static str) -> SharedString {
    if crate::theme::dark()
        && let Some(name) = path.strip_prefix("illus/")
    {
        let dark = format!("illus/dark/{name}");
        if crate::assets::get(&dark).is_some() {
            return dark.into();
        }
    }
    path.into()
}

pub(crate) fn empty_state(illus: &'static str, text: &'static str) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .pb(px(64.))
        // the illustration pops in and the line fades in under it (design/motion.md, "Onboarding and empty states")
        .child(
            crate::design::motion::arrive("empty-illus", img(illus_for(illus)).size(px(120.)))
                .from(0., crate::design::motion::SHIFT_M)
                .pop(),
        )
        .child(crate::design::motion::arrive(
            "empty-text",
            div()
                .mt(px(16.))
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(Theme::text_caption())
                .child(text),
        ))
}

/// The place a trashed page is said to go back to: its parent when that page is live, else the
/// library itself (QA 45 item 5: not the generic "My documents").
fn trash_location_name(parent: Option<&crate::store::Entry>, library: &str) -> String {
    parent.map_or_else(|| library.to_owned(), |e| display_title(&e.title))
}

impl Workspace {
    /// Where a trashed page goes back to: its parent if that page is live, else the library's name.
    pub(crate) fn trash_location(&self, t: &TrashEntry) -> String {
        let parent = t
            .parent
            .as_ref()
            .and_then(|p| self.entry_at(&EntryKey::new(&t.top, p)));
        trash_location_name(parent, &self.folder_name(&t.top))
    }

    pub(crate) fn render_trash(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // 清空回收站: a labelled button, only when there is something to empty.
        let empty = (!self.trash.is_empty()).then(|| {
            Button::outline("trash-empty")
                .sized(ButtonSize::Tool)
                .no_drag()
                .debug_name("trash-empty")
                .mr(px(8.))
                .icon("bin")
                .label(crate::settings::text("清空回收站"))
                .on_click(cx.listener(|w, _, _, cx| {
                    w.trash_menu = None;
                    w.confirm = Some(Confirm::EmptyTrash);
                    cx.notify();
                }))
        });
        // 自动删除: how long a page waits, a dropdown beside 清空回收站 (#410).
        let days = self.store.trash_days();
        let open = self.trash_days_menu;
        // The fold (F7), widths derived from the Tool ghost's own parts
        // (design/button.rs: padding 8, icon-side padding 6, gap 4, glyph 16,
        // text at the geo size): full label (+38 with its margin), short label
        // (same +38), then the chevron alone (38 with the empty label's gap).
        // What is always kept beside it: the pen, search (28) and close
        // (chrome::target()), and the empty button when there is trash.
        let phone_pre = self.layout_seen == crate::delu_mobile::Layout::Compact;
        let auto_full: String = crate::localized_count!(
            days,
            "{} 天后自动删除",
            "Delete after {} day",
            "Delete after {} days",
            days
        );
        let auto_short: String = crate::localized_count!(days, "{} 天", "{} day", "{} days", days);
        let text_sz = crate::design::geo().text;
        let measure = |window: &mut Window, s: &str| {
            crate::delu_shell::bar_text_w(window, s, text_sz, FontWeight(600.))
        };
        let (auto_label, auto_w) = if phone_pre {
            (auto_full.clone(), measure(window, &auto_full) + 38.)
        } else {
            let gap = f32::from(crate::shell::chrome::gap());
            let beside = crate::delu_mobile::sidebar_beside(self.layout_seen, self.sidebar_open);
            let pane_w = f32::from(crate::window_frame::content(window).size.width)
                - if beside { self.sidebar_w(window) } else { 0. };
            let title_w = crate::delu_shell::bar_text_w(
                window,
                crate::settings::text("Trash"),
                13.,
                FontWeight(650.),
            );
            let empty_w = if self.trash.is_empty() {
                0.
            } else {
                measure(window, crate::settings::text("清空回收站")) + 42.
            };
            let search_w = 28.;
            let close_w = crate::shell::chrome::target();
            let right_gaps = (3. + if self.trash.is_empty() { 0. } else { 1. }) * gap;
            let touch = crate::delu_mobile::touch_targets();
            let bh = if touch { 44. } else { 28. };
            let avail = pane_w
                - page_header_left_w()
                - title_w
                - 2. * gap
                - f32::from(crate::shell::chrome::bar_pr())
                - (bh + gap)
                - empty_w
                - search_w
                - close_w
                - right_gaps;
            let full_w = measure(window, &auto_full) + 38.;
            let short_w = measure(window, &auto_short) + 38.;
            if avail >= full_w {
                (auto_full.clone(), full_w)
            } else if avail >= short_w {
                (auto_short.clone(), short_w)
            } else {
                (String::new(), 38.)
            }
        };
        let auto_icon_only = auto_label.is_empty();
        let auto = Button::ghost("trash-days")
            .no_drag()
            .mr(px(4.))
            .has_popup()
            .selected(open)
            .debug_name("trash-auto")
            .aria_label(auto_full.clone())
            .label(auto_label)
            .icon_end("chevron-down")
            .relative()
            .child(self.folder_page.track("trash-days"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, _, _, cx| {
                    cx.stop_propagation();
                    w.trash_menu = None;
                    w.trash_days_menu = !w.trash_days_menu;
                    cx.notify();
                }),
            )
            .on_click(crate::design::focus::keyboard_click(cx.listener(
                move |w, _, _, cx| {
                    w.trash_menu = None;
                    w.trash_days_menu = !w.trash_days_menu;
                    cx.notify();
                },
            )));
        let auto = if auto_icon_only {
            auto.tip(&auto_full, None)
        } else {
            auto
        };
        // a phone has no room for the two labelled buttons in the header: they sit in a row below it
        let phone = self.layout_seen == crate::delu_mobile::Layout::Compact;
        let search = div()
            .flex_none()
            .debug_selector(|| "trash-search-box".into())
            .child(
                crate::ui::header_icon("trash-search", "search")
                    .has_popup()
                    .aria_label("Search")
                    .tip_label(
                        crate::shortcuts::keys(crate::settings::text("搜索(⌘ + J)")).into(),
                        crate::ui::TipSide::Below,
                    )
                    .on_click(cx.listener(|_, _, window, cx| {
                        window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
                    })),
            );
        let auto = div()
            .flex_none()
            .debug_selector(|| "trash-days-box".into())
            .child(auto);
        let close = self.surface_close("trash-close", cx);
        // What the header appends after the New note ghost (auto-delete in its
        // chosen form, the empty button, search, close, and the gaps between
        // them), measured from the same parts as the fold above: the ghost's
        // label folds to the pen before any of these would crowd it.
        let extra_right_w = if phone {
            0.
        } else {
            let gap = f32::from(crate::shell::chrome::gap());
            let empty_w = if self.trash.is_empty() {
                0.
            } else {
                measure(window, crate::settings::text("清空回收站")) + 42.
            };
            let right_gaps = (3. + if self.trash.is_empty() { 0. } else { 1. }) * gap;
            auto_w + empty_w + 28. + crate::shell::chrome::target() + right_gaps
        };
        let (header, tools) = if phone {
            (
                page_header(self, "Trash", extra_right_w, window, cx)
                    .child(search)
                    .child(close),
                Some(
                    div()
                        .id("trash-tools")
                        .debug_selector(|| "trash-tools".into())
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .px(px(12.))
                        .pb(px(4.))
                        .child(auto)
                        .children(empty),
                ),
            )
        } else {
            (
                page_header(self, "Trash", extra_right_w, window, cx)
                    .child(auto)
                    .children(empty)
                    .child(search)
                    .child(close),
                None,
            )
        };
        let mut page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .children(tools);
        let slide = crate::delu_mobile::metrics::slide();
        // the page's name and what it is for, as Today and Inbox have them
        let c = delu::color;
        let heading = div()
            .debug_selector(|| "trash-heading".into())
            .flex_none()
            .px(px(40.))
            .pt(px(if phone { 10. } else { 26. }))
            .child(
                div()
                    .text_size(px(28.))
                    .line_height(px(31.))
                    .font_weight(FontWeight(750.))
                    .child(crate::settings::text("Trash")),
            )
            .child(
                div()
                    .mt(px(6.))
                    .max_w(px(880.))
                    .text_size(px(14.5))
                    .line_height(px(21.))
                    .text_color(c(Token::Ink2))
                    .child(crate::localized_count!(
                        days,
                        "删除的笔记会在这里保留 {} 天。恢复后回到原处。",
                        "Notes you delete wait here for {} day. Restore one and it goes back where it was.",
                        "Notes you delete wait here for {} days. Restore one and it goes back where it was.",
                        days
                    )),
            );
        page = page.child(crate::design::motion::slide_x(slide, heading));
        if self.trash.is_empty() {
            return page
                .child(crate::design::motion::slide_x(
                    slide,
                    empty_state(
                        "illus/empty-trash.svg",
                        crate::settings::text("回收站暂无内容"),
                    ),
                ))
                .into_any_element();
        }
        // The rows' element names: the note's id, and its folder too for one two rows have.
        let mut seen = std::collections::HashSet::new();
        let twice: std::collections::HashSet<&str> = self
            .trash
            .iter()
            .filter(|t| !seen.insert(t.id.as_str()))
            .map(|t| t.id.as_str())
            .collect();
        let tags: Vec<String> = self
            .trash
            .iter()
            .map(|t| {
                if twice.contains(t.id.as_str()) {
                    format!("{}-{}", t.top, t.id)
                } else {
                    t.id.clone()
                }
            })
            .collect();
        let held = |t: &TrashEntry| {
            self.trash_menu
                .as_ref()
                .is_some_and(|(m, _, _)| *m == t.key())
        };
        let ink3 = c(Token::Ink3);
        let label = |s: &'static str| crate::settings::label(s);
        let table_header = div().flex_none().px(px(40.)).pt(px(24.)).child(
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(label(crate::settings::tr("笔记", "Note"))),
                )
                .child(
                    div()
                        .w(px(WAS_IN_W))
                        .flex_none()
                        .child(label(crate::settings::tr("原位置", "Was in"))),
                )
                .child(
                    div()
                        .w(px(GOES_IN_W))
                        .flex_none()
                        .child(label(crate::settings::tr("剩余时间", "Goes in"))),
                )
                .child(div().w(px(ACTIONS_W)).flex_none()),
        );
        let scroll = crate::design::scroll::handle("trash-list");
        let mut rows = div().max_w(px(880.)).w_full().flex().flex_col();
        for (i, t) in self.trash.iter().enumerate() {
            let (row, row2, row3) = (t.key(), t.key(), t.key());
            let menu_open = held(t);
            let title = display_title(&t.title);
            let slot = format!("trash-more-{}", tags[i]);
            let (record, lookup, slot2) = (
                self.more_bounds.clone(),
                self.more_bounds.clone(),
                slot.clone(),
            );
            let more = Button::ghost(SharedString::from(slot.clone()))
                .sized(ButtonSize::Xs)
                .icon("ellipsis")
                .aria_label(format!("More for {title}"))
                .has_popup()
                .selected(menu_open)
                .relative()
                .child(
                    canvas(
                        move |b, _, _| {
                            record.borrow_mut().insert(slot.clone(), b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    // hung from the measured button, never the pointer
                    let Some(b) = lookup.borrow().get(&slot2).copied() else {
                        return;
                    };
                    let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
                    // a second press on the same "…" closes its menu
                    let same = w.trash_menu.as_ref().is_some_and(|(m, _, _)| *m == row);
                    w.trash_menu = (!same).then(|| (row.clone(), pos, corner));
                    cx.notify();
                }));
            // the pointer's short way back; the keyboard and a finger have it in the "…"
            let group = SharedString::from(format!("trash-row-group-{}", tags[i]));
            let restore = div()
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(
                    Button::outline(SharedString::from(format!("trash-restore-{}", tags[i])))
                        .debug_name("trash-restore")
                        .sized(ButtonSize::Xs)
                        .pointer_only()
                        .label(crate::settings::text("恢复"))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            cx.stop_propagation();
                            w.trash_menu = None;
                            w.confirm = Some(Confirm::Restore(row3.clone()));
                            cx.notify();
                        })),
                );
            let key = SharedString::from(format!("trash-row-{}", tags[i]));
            let one_line = || {
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
            };
            rows = rows.child(
                div()
                    // tests/e2e right-clicks the row
                    .debug_selector(|| key.to_string())
                    .id(key.clone())
                    .group(group)
                    .w_full()
                    .map(|d| match (phone, crate::delu_mobile::touch_targets()) {
                        (true, _) => d.min_h(px(64.)).py(px(6.)),
                        (false, true) => d.h(px(44.)),
                        (false, false) => d.h(px(40.)),
                    })
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .px(px(8.))
                    .border_t_1()
                    .border_color(c(Token::Rule))
                    .when(menu_open, |d| d.bg(c(Token::Paper3)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                            w.trash_menu = Some((row2.clone(), ev.position, Anchor::TopLeft));
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .child(match row_icon(t) {
                                RowIcon::Emoji(e) => div()
                                    .size(px(24.))
                                    .mr(px(10.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.))
                                    .child(e.to_string()),
                                RowIcon::Glyph(g) => doc_icon_named(g),
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        one_line()
                                            .text_size(px(if phone { 15. } else { 13.5 }))
                                            .line_height(px(22.))
                                            .child(ui_text(title)),
                                    )
                                    // a phone stacks the row: the title, then when it was deleted, where it
                                    // goes back to and when it goes
                                    .when(phone, |d| {
                                        d.child(
                                            one_line()
                                                .text_size(px(12.))
                                                .line_height(px(18.))
                                                .text_color(ink3)
                                                .child(ui_text(format!(
                                                    "{} \u{b7} {} \u{b7} {}",
                                                    crate::ui::when(t.deleted),
                                                    self.trash_location(t),
                                                    remaining(t.deleted, days)
                                                ))),
                                        )
                                    }),
                            ),
                    )
                    .when(!phone, |d| {
                        d.child(
                            div()
                                .w(px(WAS_IN_W))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(13.))
                                .text_color(ink3)
                                .child(icon("folder", 14., ink3))
                                .child(one_line().child(ui_text(self.trash_location(t)))),
                        )
                        .child(
                            div()
                                .debug_selector(|| "trash-goes-in".into())
                                .w(px(GOES_IN_W))
                                .flex_none()
                                .font_family(crate::theme::MONO_FONT)
                                .text_size(px(11.))
                                .text_color(ink3)
                                .whitespace_nowrap()
                                .child(goes_in(t.deleted, days)),
                        )
                    })
                    .child(
                        div()
                            .when(!phone, |d| d.w(px(ACTIONS_W)))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(6.))
                            .when(!crate::delu_mobile::touch_targets(), |d| d.child(restore))
                            .child(more),
                    ),
            );
        }
        let list = div()
            .id("trash-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px(px(40.))
            .pb(px(crate::delu_mobile::insets::page_foot(24.)))
            .child(rows);
        // the shared scrollbar, down to the window's corner (the rows keep 40 from the side: room enough)
        page = page
            .when(!phone, |p| {
                p.child(crate::design::motion::slide_x(slide, table_header))
            })
            .child(crate::design::motion::slide_x(
                slide,
                list.child(crate::design::scroll::bar_corners(
                    "trash-list",
                    &scroll,
                    0.,
                    crate::design::scroll::window_r(),
                )),
            ));
        page.into_any_element()
    }

    pub(crate) fn render_trash_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // stays drawn for its exit (design/motion.md, "Slash menu and menus"): the live menu, the
        // copy from its last open frame, nothing once the fade is over
        let live = if self.trash_days_menu {
            Some(TrashGhost::Days)
        } else {
            self.trash_menu
                .clone()
                .map(|(id, pos, corner)| TrashGhost::Row(id, pos, corner))
        };
        let (data, exit) = crate::design::menu::show_while_leaving(
            &self.trash_menu_last,
            live.as_ref(),
            "trash-menu",
            window,
        );
        let m = data?;
        // the Trash page is what the menu belongs to; leaving it takes no ghost along
        if self.view != crate::app::View::Trash {
            return None;
        }
        crate::design::menu::while_leaving(exit, || {
            let (row, pos, corner) = match m {
                TrashGhost::Days => return self.render_trash_days_menu(cx),
                TrashGhost::Row(row, pos, corner) => (row, pos, corner),
            };
            let item = |key: &'static str, ic: &'static str, label: &'static str, danger: bool| {
                crate::design::MenuItem::new(key)
                    .icon(ic)
                    .label(crate::settings::label(label))
                    .destructive(danger)
            };
            // as the row's own "…" is named (`render_trash`)
            let twice = self.trash.iter().filter(|t| t.id == row.id()).count() > 1;
            let tag = if twice {
                format!("{}-{}", row.folder(), row.id())
            } else {
                row.id().to_string()
            };
            let (a, b) = (row.clone(), row);
            let menu = crate::design::Popover::new("trash-menu")
                .debug_selector("trash-menu")
                .menu()
                // At least TRASH_MENU_W, wider when a label needs it (English
                // "Delete permanently" ran into the edge).
                .w(px(TRASH_MENU_W))
                .dismiss(
                    &[self
                        .more_bounds
                        .borrow()
                        .get(&format!("trash-more-{tag}"))
                        .copied()],
                    crate::docmenu::on_ws(cx, |w, cx| {
                        w.trash_menu = None;
                        cx.notify();
                    }),
                )
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                    w.trash_menu = None;
                    cx.notify();
                }))
                .child(
                    item(
                        "tm-restore",
                        "restore",
                        crate::settings::text("恢复"),
                        false,
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.trash_menu = None;
                        w.confirm = Some(Confirm::Restore(a.clone()));
                        cx.notify();
                    })),
                )
                .child(
                    item("tm-purge", "bin", crate::settings::text("彻底删除"), true).on_click(
                        cx.listener(move |w, _, _, cx| {
                            w.trash_menu = None;
                            w.confirm = Some(Confirm::Purge(b.clone()));
                            cx.notify();
                        }),
                    ),
                );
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

    /// 自动删除's menu: the usual days, then 自定义 a day at a time (1–30).
    fn render_trash_days_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self
            .view
            .eq(&crate::app::View::Trash)
            .then(|| self.folder_page.anchor("trash-days"))
            .flatten()?;
        let days = self.store.trash_days();
        let set = |n: u64, close: bool| {
            cx.listener(
                move |w: &mut Workspace,
                      _: &ClickEvent,
                      _: &mut Window,
                      cx: &mut Context<Workspace>| {
                    if w.tab_refuses(cx) {
                        return;
                    }
                    if w.store.set_trash_days(n).is_err() {
                        w.show_toast(
                            crate::settings::tr("设置保存失败", "Saving the setting failed"),
                            cx,
                        );
                    }
                    if close {
                        w.trash_days_menu = false;
                    }
                    w.trash = w.store.list_trash();
                    cx.notify();
                },
            )
        };
        let mut menu = Popover::new("trash-days-menu")
            .debug_selector("trash-days-menu")
            .menu()
            .w(px(crate::design::menu_w::SM))
            .dismiss(
                &[self.folder_page.anchor("trash-days")],
                crate::docmenu::on_ws(cx, |w, cx| {
                    w.trash_days_menu = false;
                    cx.notify();
                }),
            )
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                w.trash_days_menu = false;
                cx.notify();
            }))
            .child(MenuLabel::new(crate::settings::tr(
                "自动删除",
                "Auto-delete",
            )));
        for n in DAY_CHOICES {
            menu = menu.child(
                MenuItem::new(SharedString::from(format!("trash-days-{n}")))
                    .checked(days == n)
                    .label(crate::localized_count!(
                        n,
                        "{} 天后",
                        "After {} day",
                        "After {} days",
                        n
                    ))
                    .on_click(set(n, true)),
            );
        }
        let step = |id: &'static str, ic: &'static str, n: u64, on: bool| {
            Button::ghost(id)
                .sized(ButtonSize::Xs)
                .icon(ic)
                .aria_label(if ic == "minus" {
                    "Fewer days"
                } else {
                    "More days"
                })
                .disabled(!on)
                .on_click(set(n, false))
        };
        let custom = div()
            .pl(px(12.))
            .pr(px(4.))
            .h(px(32.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(theme::ui_font()))
                    .child(crate::settings::tr("自定义", "Custom")),
            )
            .child(step(
                "trash-days-minus",
                "minus",
                days.saturating_sub(1).max(1),
                days > 1,
            ))
            .child(
                div()
                    .w(px(56.))
                    .flex()
                    .justify_center()
                    .text_size(px(theme::ui_font()))
                    .child(crate::localized_count!(
                        days, "{} 天", "{} day", "{} days", days
                    )),
            )
            .child(step(
                "trash-days-plus",
                "plus",
                (days + 1).min(TRASH_DAYS),
                days < TRASH_DAYS,
            ));
        menu = menu.child(MenuSeparator::new()).child(custom);
        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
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
    }

    /// Restores exactly this Trash row, into its own folder.
    pub(crate) fn restore_row(&mut self, row: &EntryKey, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        // As `purge_trash`: a restore waits behind a file task or pending tree
        // writes instead of blocking the window thread on their lock (A07-06).
        if self.store.file_task_busy() || self.file_history.busy {
            return;
        }
        let later = row.clone();
        if self.after_tree_writes(move |w, _, cx| w.restore_row(&later, cx)) {
            return;
        }
        let file_before = self.store.track_file_changes();
        match self.store.restore(row) {
            Ok(moved) => {
                let t = crate::design::Toast::new(
                    crate::ui::ToastKind::Success,
                    crate::settings::text("恢复成功"),
                );
                // a page whose folder is gone came back to 我的文档
                self.show_toast_with(
                    if moved {
                        t.description(crate::settings::tr(
                            "原位置已删除的文档放在了“我的文档”",
                            "Notes whose folder is gone are in My library",
                        ))
                    } else {
                        t
                    },
                    cx,
                );
            }
            Err(e) => {
                let detail = crate::settings::plain_file_error(
                    &e.chain()
                        .map(|cause| cause.to_string())
                        .collect::<Vec<_>>()
                        .join(": "),
                );
                let msg = crate::localized_format!(
                    "恢复失败：{}",
                    "Restoring the note failed: {}",
                    detail
                );
                self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
                self.status = crate::app::SaveStatus::Failed(msg);
            }
        }
        self.entries.set(self.store.list());
        self.sort();
        self.sync_sub_pages(cx);
        self.trash = self.store.list_trash();
        self.show_store_warnings(cx);
        self.remember_files(file_before, crate::settings::tr("恢复", "Restore"));
    }

    pub(crate) fn purge_row(&mut self, row: &EntryKey, cx: &mut Context<Self>) {
        let success = crate::settings::text("已彻底删除");
        self.purge_trash(vec![row.clone()], success, cx);
    }

    /// 清空回收站: purges every trashed page; stops at the first failure.
    pub(crate) fn empty_trash(&mut self, cx: &mut Context<Self>) {
        let rows = self.trash.iter().map(TrashEntry::key).collect();
        let success = crate::settings::text("已清空回收站");
        self.purge_trash(rows, success, cx);
    }

    fn purge_trash(&mut self, rows: Vec<EntryKey>, success: &'static str, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.store.file_task_busy() || self.file_history.busy || rows.is_empty() {
            return;
        }
        let later = rows.clone();
        if self.after_tree_writes(move |w, _, cx| w.purge_trash(later, success, cx)) {
            return;
        }
        let Some(task_guard) = self.store.begin_file_task() else {
            return;
        };
        // Each top-level folder's 回收站 is its own: one writer, and one write, per top-level folder.
        // A row whose folder's writer cannot be made is skipped: it stays and the miss is
        // reported, never a success for a page that was not deleted (A07-05).
        let mut writers: Vec<(String, crate::store::Store, Vec<String>)> = vec![];
        let mut skipped_count = 0usize;
        let mut queued = std::collections::HashSet::new();
        for row in rows {
            let (key, id) = (row.folder().to_string(), row.id().to_string());
            match writers.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, _, v)) => v.push(id),
                None => match self.store.top_writer(&key) {
                    Some(w) => writers.push((key, w, vec![id])),
                    None => {
                        log::warn!("trash purge: {id}: its folder cannot be written");
                        skipped_count += 1;
                        continue;
                    }
                },
            }
            queued.insert(row);
        }
        let skipped_msg = (skipped_count > 0).then(|| {
            crate::localized_count!(
                skipped_count,
                "{skipped_count} 个回收站条目找不到所属文件夹，没有删除",
                "{skipped_count} trash entry could not be found and was not deleted",
                "{skipped_count} trash entries could not be found and were not deleted"
            )
        });
        let task = cx.background_executor().spawn(async move {
            let (mut errors, mut lists, mut warnings) = (vec![], vec![], vec![]);
            for (key, mut writer, gone) in writers {
                // The 回收站's index is written once, not once a page.
                if let Err(e) = writer.purge_many(&gone) {
                    log::warn!(
                        "trash purge: {}",
                        crate::settings::purge_log_line(&gone, &e)
                    );
                    errors.push(e.to_string());
                }
                let said = writer.take_warnings();
                if !said.is_empty() {
                    // by id only: a warning's words can name folders
                    log::warn!("trash purge: {}: the store warned", gone.join(", "));
                }
                warnings.extend(said);
                lists.push((key, writer.list_trash()));
            }
            (PurgedTrash { errors }, ListedTrash { lists, warnings })
        });
        // The queued rows go now; the 回收站 read back afterwards replaces this.
        // A skipped id's row stays until a later pass can delete it (A07-05).
        self.trash.retain(|t| !queued.contains(&t.key()));
        self.trash_menu = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _task_guard = task_guard;
            let (done, listed) = task.await;
            let _ = this.update(cx, |w, cx| {
                for (key, trash) in listed.lists {
                    w.trash = w.store.merge_trash(&key, trash);
                }
                let mut errors = done.errors;
                errors.extend(skipped_msg);
                let (failed, warned) = purge_report(&errors, &listed.warnings);
                match (failed, warned) {
                    (None, None) => w.show_toast(success, cx),
                    // every delete went through: say so, and what the store said after
                    (None, Some(warned)) => w.show_toast_with(
                        crate::design::Toast::new(crate::ui::ToastKind::Success, success)
                            .description(warned),
                        cx,
                    ),
                    (Some(mut msg), warned) => {
                        if let Some(warned) = warned {
                            msg.push_str(crate::settings::tr("；", "; "));
                            msg.push_str(&warned);
                        }
                        w.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
                        w.status = crate::app::SaveStatus::Failed(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the unused-asset sweep (#237) reads besides the library: the
    /// sources every open editor holds — this window's and the others',
    /// quick notes included — that the disk does not (unsaved text, the
    /// snapshots Undo can still bring back, those kept for notes left too),
    /// and the files opened on their own,
    /// whose pasted pictures are copied into the library's assets too, and the other open libraries.
    pub(crate) fn sweep_inputs(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> (
        Vec<String>,
        Vec<std::path::PathBuf>,
        Vec<std::path::PathBuf>,
    ) {
        let mut live: Vec<String> = self
            .editor
            .as_ref()
            .map(|e| e.read(cx).core.asset_refs())
            .unwrap_or_default();
        live.extend(self.closed_undo.asset_refs());
        // This window is being updated: reading it again would panic.
        let me = window.window_handle().window_id();
        for w in cx
            .windows()
            .into_iter()
            .filter(|w| w.window_id() != me)
            .filter_map(|w| w.downcast::<Workspace>())
        {
            let Ok(ws) = w.entity(cx) else { continue };
            let ws = ws.read(cx);
            live.extend(ws.closed_undo.asset_refs());
            if let Some(e) = &ws.editor {
                live.extend(e.read(cx).core.asset_refs());
            }
        }
        let outside = self
            .entries
            .iter()
            .filter_map(|e| e.meta.path.as_ref().map(std::path::PathBuf::from))
            .collect();
        // The other open libraries: their notes may point into this one (`unused_assets_at`).
        let front = crate::store::Store::active_dir();
        let others = self
            .store
            .shown_tops()
            .into_iter()
            .map(|t| t.2)
            .filter(|path| *path != front)
            .collect();
        (live, outside, others)
    }

    pub(crate) fn sweep_failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        log::warn!("unused assets: {e:#}");
        self.show_toast_with(
            crate::design::Toast::new(
                ToastKind::Error,
                crate::settings::tr("读取文档库失败", "Reading the library failed"),
            )
            .description(crate::localized_format!(
                "文件都保持原样：{}",
                "Every file stays as it was: {}",
                crate::settings::plain_file_error_brief(&format!("{e:#}"))
            )),
            cx,
        );
    }

    /// 设置 › 文档库 › 未使用资源 (#237): take away the listed files that are
    /// still unused. The sweep runs again first, off the UI thread: a page
    /// restored or a picture brought back by Undo since the list was made
    /// keeps its file.
    pub(crate) fn remove_unused_assets(
        &mut self,
        names: Vec<(String, u64)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let root = crate::store::Store::active_dir();
        let (live, outside, others) = self.sweep_inputs(window, cx);
        cx.spawn(async move |this, cx| {
            let gone = cx
                .background_executor()
                .spawn(async move {
                    let still =
                        crate::store::Store::unused_assets_at(root.clone(), live, outside, others)?;
                    let names: Vec<String> = names
                        .into_iter()
                        .map(|(n, _)| n)
                        .filter(|n| still.iter().any(|(s, _)| s == n))
                        .collect();
                    anyhow::Ok(crate::store::Store::remove_unused_assets(&root, &names))
                })
                .await;
            let _ = this.update(cx, |w, cx| match gone {
                Ok(0) => {
                    w.show_toast_kind(ToastKind::Info, crate::settings::text("资源都在使用中"), cx)
                }
                Ok(n) => w.show_toast_kind(
                    ToastKind::Success,
                    &crate::localized_format!(
                        "已移出 {} 个未使用资源",
                        "Moved {} unused assets out of the asset folder",
                        n
                    ),
                    cx,
                ),
                Err(e) => w.sweep_failed(&e, cx),
            });
        })
        .detach();
    }

    fn show_store_warnings(&mut self, cx: &mut Context<Self>) {
        self.show_store_warnings_from(&self.store.take_warnings(), cx);
    }

    pub(crate) fn show_store_warnings_from(&mut self, warnings: &[String], cx: &mut Context<Self>) {
        if !warnings.is_empty() {
            let msg = warnings
                .iter()
                .map(|s| crate::settings::diagnostic(s))
                .collect::<Vec<_>>()
                .join(crate::settings::tr("；", "; "));
            self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
            self.status = crate::app::SaveStatus::Failed(msg);
        }
    }

    /// The action button, and ↩ while the dialog is up.
    pub(crate) fn confirm_ok(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.take() else { return };
        match c {
            Confirm::Delete { rows, batch } => {
                if batch {
                    self.batch = None;
                }
                self.delete_rows(&rows, window, cx);
            }
            Confirm::Restore(row) => self.restore_row(&row, cx),
            Confirm::Purge(row) => self.purge_row(&row, cx),
            Confirm::EmptyTrash => self.empty_trash(cx),
            Confirm::RemoveUnused(files) => self.remove_unused_assets(files, window, cx),
            Confirm::SaveFailed => self.resolve_save_failed(true, window, cx),
            Confirm::CommentSaveFailed => self.resolve_comment_failed(true, window, cx),
            Confirm::Migrate(_) => self.migrate_library(window, cx),
            Confirm::RemoveFolder(key, _) => self.remove_folder(&key, window, cx),
            Confirm::Convert { row, markdown, .. } => self.convert_doc(&row, markdown, window, cx),
            Confirm::AddFolder(ask) => self.add_asked_folder(ask, window, cx),
            #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
            Confirm::RemoveData(ask) => self.remove_data(ask, cx),
            #[cfg(not(target_family = "wasm"))]
            Confirm::RemoveShareServer {
                unreachable: true,
                asked,
                ..
            } => self.share_remove_server(&asked, cx),
            #[cfg(not(target_family = "wasm"))]
            Confirm::RemoveShareServer { live, .. } => self.share_stop_and_remove(live, cx),
            #[cfg(not(target_family = "wasm"))]
            Confirm::StopAllLinks => self.share_stop_all(cx),
            #[cfg(not(target_family = "wasm"))]
            Confirm::ResetSharing => self.share_reset(cx),
        }
        cx.notify();
    }

    /// 取消 and Esc: close the dialog, and drop what was waiting on a save.
    pub(crate) fn dismiss_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm = None;
        self.after_save = None;
        cx.notify();
    }

    /// A dialog takes focus as it opens, so ↩ can't reach the document
    /// beneath, and gives it back where it was once it closes (unless what
    /// the dialog did moved it on).
    pub(crate) fn sync_confirm_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.confirm.is_some(), self.confirm_return.is_some()) {
            (true, false) => {
                self.confirm_return =
                    Some(crate::design::focus::holder(window, cx).map(|f| f.downgrade()));
                window.focus(&self.confirm_focus, cx);
                // then the button ↩ answers (`autofocus`: 取消 on a delete, else the action)
                crate::design::focus::enter_later(&self.confirm_focus, window);
            }
            (false, true) => {
                let back = self
                    .confirm_return
                    .take()
                    .flatten()
                    .and_then(|f| f.upgrade());
                if !self.confirm_focus.contains_focused(window, cx) {
                    return;
                }
                match back.or_else(|| self.editor.as_ref().map(|e| e.read(cx).focus.clone())) {
                    Some(f) => window.focus(&f, cx),
                    None => window.focus(&self.focus, cx),
                }
            }
            _ => {}
        }
    }

    /// The confirmation dialog: a `Dialog` with its title, one line of body,
    /// 取消 and the action button on the right.
    pub(crate) fn render_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let title_of = |row: &EntryKey| {
            self.entry_at(row)
                .map(|e| display_title(&e.title))
                .unwrap_or_default()
        };
        // Links that a delete would stop, one each.
        let links = match c {
            Confirm::Delete { rows, .. } => self
                .share_in(rows, cx)
                .into_iter()
                .map(|(_, link)| link)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            _ => 0,
        };
        let (title, body, action, danger) = match c {
            Confirm::Delete { rows, batch } => (
                if *batch || rows.len() > 1 { crate::localized_count!(rows.len(), "是否删除所选的 {} 项？", "Delete the {} selected item?", "Delete the {} selected items?", rows.len()) } else { crate::localized_format!("是否删除： {}？", "Delete {}?", title_of(&rows[0])) },
                {
                    // A folder goes with what is in it: say how much (备忘录's 「其中的 N 条笔记也会删除」).
                    let m: usize = rows.iter().map(|k| crate::tree::Tree::new(&self.entries_in(k.folder())).docs_inside(&[k.id().to_string()])).sum();
                    let days = self.store.trash_days();
                    let body = if m > 0 { crate::localized_count!(m, "包括其中的 {} 篇文档。删除的内容将进入回收站，{} 天后自动彻底删除", "This includes the {} note inside. Moved to Trash, then deleted for good after {} days.", "This includes the {} notes inside. Moved to Trash, then deleted for good after {} days.", m, days) }
                    else { crate::localized_format!("删除的内容将进入回收站，{} 天后自动彻底删除", "Moved to Trash, then deleted for good after {} days.", days) };
                    // A folder that is (or holds) a top-level folder of its own (workspaces.md 2.6): it leaves the sidebar too.
                    let dirs: Vec<std::path::PathBuf> = rows.iter().filter(|k| self.entry_at(k).is_some_and(|e| e.meta.folder.is_some())).filter_map(|k| self.store.folder_dir(Some(k))).collect();
                    // Said first: it is the part that Undo does not bring back.
                    let body = match links {
                        0 => body,
                        1 if rows.len() == 1 && m == 0 => format!("This note has a link. Deleting it stops the link; if you are offline, it stops when you are online again. Undo brings the note back, not the link. {body}"),
                        1 => format!("1 of these notes has a link. Deleting it stops the link; if you are offline, it stops when you are online again. Undo brings the note back, not the link. {body}"),
                        n => format!("{n} of these notes have links. Deleting them stops the links; if you are offline, they stop when you are online again. Undo brings the notes back, not the links. {body}"),
                    };
                    match self.store.tops_within(&dirs).as_slice() {
                        [] => body,
                        [(_, name)] => format!("{} {}", crate::localized_format!("「{}」也是侧栏里的一个顶层文件夹，会一起从侧栏移除。", "“{}” is also a top-level folder in the sidebar and leaves it too.", name), body),
                        more => format!("{} {}", crate::localized_count!(more.len(), "其中有 {} 个也是侧栏里的顶层文件夹，会一起从侧栏移除。", "{} of them is also a top-level folder in the sidebar and leaves it too.", "{} of them are also top-level folders in the sidebar and leave it too.", more.len()), body),
                    }
                },
                match links {
                    0 => crate::settings::text("删除"),
                    1 => "Delete and stop link",
                    _ => "Delete and stop links",
                },
                true,
            ),
            Confirm::Restore(_) => (crate::settings::text("确认恢复？").to_string(), crate::settings::text("确认后将恢复至原位置").to_string(), crate::settings::text("恢复"), false),
            Confirm::EmptyTrash => (
                crate::settings::text("确认清空回收站？").to_string(),
                // Item 34: one item reads plainly without its count ("The 1 item").
                if self.trash.len() == 1 {
                    crate::localized_format!("回收站中的该项将被彻底删除，无法恢复。", "The item in Trash will be deleted for good. This cannot be undone.")
                } else {
                    crate::localized_count!(self.trash.len(), "回收站中的 {} 项将被彻底删除，无法恢复", "The {} items in Trash will be deleted for good. This cannot be undone.", "The {} items in Trash will be deleted for good. This cannot be undone.", self.trash.len())
                },
                crate::settings::text("清空"),
                true,
            ),
            Confirm::Purge(_) => (crate::settings::text("确认彻底删除？").to_string(), crate::settings::text("彻底删除后，该页面及其子页面将无法恢复").to_string(), crate::settings::text("删除"), true),
            Confirm::RemoveUnused(files) => (
                crate::settings::text("清理未使用资源").to_string(),
                crate::localized_format!("{} 个文件（{}）将移到文档库的 .delu/library/removed-assets 文件夹，{} 天后自动删除；在此之前可以从那里拖回 .assets。", "{} files ({}) will be moved to .delu/library/removed-assets in the library and deleted after {} days; until then they can be dragged back to .assets.",
                    files.len(), crate::docinfo::format_size(files.iter().map(|(_, n)| n).sum()), crate::store::TRASH_DAYS),
                crate::settings::text("移出"),
                true,
            ),
            Confirm::Migrate(reason) => {
                use crate::store::{ConsentReason, DeviceHint, SyncService};
                let why = match reason {
                    ConsentReason::Synced(SyncService::Provider(p)) => crate::localized_format!("文档库在 {p} 同步的文件夹里。", "The library is in a folder synced by {p}. "),
                    ConsentReason::Synced(_) => crate::settings::tr("文档库在 iCloud 云盘里。", "The library is in iCloud Drive. ").to_string(),
                    ConsentReason::OtherDevice(DeviceHint::MissingFile(p)) => crate::localized_format!("这个文档库可能也在别的电脑上使用（单独打开过的文件 {p} 不在这台电脑上）。", "This library may also be used on another computer (a file opened on its own, {p}, isn't on this one). "),
                    ConsentReason::OtherDevice(DeviceHint::SyncCopy(n)) => crate::localized_format!("这个文档库可能也在别的电脑上使用（同步留下了 {n}）。", "This library may also be used on another computer (sync left {n} behind). "),
                    ConsentReason::Restored => crate::settings::tr("你之前把文档库恢复成了原来的存放方式。", "You went back to the old layout before. ").to_string(),
                };
                (
                    crate::settings::tr("把文档库改为真实文件夹？", "Move the library to real folders?").to_string(),
                    why + if cfg!(target_os = "macos") { crate::settings::tr(
                        "改完后，在访达里看到的文件夹和文件就是侧栏里的样子，文件以标题命名。别的电脑上的旧版 Delupad 打不开改过的文档库，请先把它们更新到最新版本。原来的文件会在文档库的 .delu/library 文件夹里保留 30 天。",
                        "Afterwards, Finder shows the same folders and files as the sidebar, each file named by its title. Older versions of Delupad on other computers can't open the moved library, so update them first. The old files are kept in the library's .delu/library folder for 30 days.") }
                    else if cfg!(target_os = "windows") { crate::settings::tr(
                        "改完后，在文件资源管理器里看到的文件夹和文件就是侧栏里的样子，文件以标题命名。别的电脑上的旧版 Delupad 打不开改过的文档库，请先把它们更新到最新版本。原来的文件会在文档库的 .delu/library 文件夹里保留 30 天。",
                        "Afterwards, File Explorer shows the same folders and files as the sidebar, each file named by its title. Older versions of Delupad on other computers can't open the moved library, so update them first. The old files are kept in the library's .delu/library folder for 30 days.") }
                    else { crate::settings::tr(
                        "改完后，在文件管理器里看到的文件夹和文件就是侧栏里的样子，文件以标题命名。别的电脑上的旧版 Delupad 打不开改过的文档库，请先把它们更新到最新版本。原来的文件会在文档库的 .delu/library 文件夹里保留 30 天。",
                        "Afterwards, your file manager shows the same folders and files as the sidebar, each file named by its title. Older versions of Delupad on other computers can't open the moved library, so update them first. The old files are kept in the library's .delu/library folder for 30 days.") },
                    crate::settings::tr("改用文件夹", "Move"),
                    false,
                )
            }
            Confirm::RemoveFolder(_, name) => (
                crate::localized_format!("从侧栏移除「{}」？", "Remove “{}” from the sidebar?", name),
                crate::settings::tr("只是从侧栏去掉，文件夹里的文件不会删除。以后重新打开这个文件夹，置顶、历史版本和回收站都还在。", "It only leaves the sidebar; nothing in the folder is deleted. Open the folder again later and its pins, history and Trash are still there.").to_string(),
                crate::settings::tr("移除", "Remove"),
                false,
            ),
            Confirm::Convert { markdown, losses, .. } => (
                if *markdown { crate::settings::tr("转换为 Markdown？", "Convert to Markdown?") } else { crate::settings::tr("转换为 Delupad 文档？", "Convert to a Delupad note?") }.to_string(),
                crate::localized_format!("转换后会丢失：{}。原文件会移到回收站，可以从那里恢复。", "Converting drops {}. The original file goes to the Trash, where you can restore it.",
                    losses.iter().map(|l| crate::docmenu::loss_label(*l)).collect::<Vec<_>>().join(crate::settings::tr("、", ", "))),
                crate::settings::tr("转换", "Convert"),
                false,
            ),
            Confirm::AddFolder(ask) => {
                let name = ask[0].0.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let why = match ask[0].1 {
                    delu_doc::shown::Survey::Big => crate::localized_format!("这个文件夹里有 {} 多个文件。", "This folder holds more than {} files. ", crate::loading::grouped(delu_doc::shown::SURVEY_LIMIT)),
                    _ => crate::settings::tr("这个文件夹看起来是代码项目。", "This folder looks like a code project. ").to_string(),
                };
                (
                    crate::localized_format!("添加「{}」？", "Add “{}”?", name),
                    why + crate::settings::tr("Delupad 只显示其中的 Markdown 文件和 Delupad 文档，不进入依赖、构建产物和 .gitignore 忽略的文件夹；添加后，文件夹里会多一个隐藏的 .delu/library 文件夹。",
                        "Delupad shows only its Markdown files and Delupad notes, and skips dependencies, build output and what .gitignore leaves out. Adding it puts a hidden .delu/library folder inside."),
                    crate::settings::tr("添加", "Add"),
                    false,
                )
            }
            #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
            Confirm::RemoveData(_) => (
                crate::settings::tr("移除 Delupad 的数据？", "Remove Delupad's data?").to_string(),
                crate::settings::tr(
                    "设置和偏好、保存的登录和密钥、下载的搜索模型都会删除，然后 Delupad 退出。勾选下方选项还会移除笔记旁的 .delu 文件夹。",
                    "This deletes your settings and preferences, saved sign-ins and keys, and the downloaded files for similar notes, then quits Delupad. Tick the option below to also remove the .delu folders beside your notes.",
                )
                .to_string(),
                crate::settings::tr("移除", "Remove"),
                true,
            ),
            Confirm::SaveFailed => (
                crate::settings::text("文档保存失败").to_string(),
                // Reload keeps the given-up words in History, except a file outside the library's.
                if self.current_has_history() {
                    crate::localized_format!("{}。可以重试或另存副本；重新载入将载入磁盘内容，未保存的修改保留在版本历史中。", "{}. Retry or save a copy. Reload loads the note from disk and keeps your unsaved words in History.", self.save_error())
                } else {
                    crate::localized_format!("{}。可以重试或另存副本；重新载入将放弃未保存的修改并载入磁盘内容。", "{}. Retry or save a copy. Reload discards unsaved changes and loads the note from disk.", self.save_error())
                },
                crate::settings::text("重试"),
                false,
            ),
            Confirm::CommentSaveFailed => (
                crate::settings::tr("此评论无法保存", "Could not save this comment").to_string(),
                crate::localized_format!("此评论无法保存：{}。你的笔记文本不受影响。", "This comment could not be saved: {}. Your note text is not affected.", self.comment_save_error()),
                crate::settings::text("重试"),
                false,
            ),
            #[cfg(not(target_family = "wasm"))]
            Confirm::RemoveShareServer { live, unreachable: false, .. } => (
                "Remove the server?".to_string(),
                match live {
                    1 => "1 link is live on it. Adding the same server again brings the list back.".to_string(),
                    n => format!("{n} links are live on it. Adding the same server again brings the list back."),
                },
                // Named with its number below.
                "",
                false,
            ),
            #[cfg(not(target_family = "wasm"))]
            Confirm::RemoveShareServer { unreachable: true, .. } => (
                "Remove the server?".to_string(),
                "It cannot be reached, so its links cannot be stopped now. Remove it and they stay live.".to_string(),
                "Remove and leave links live",
                true,
            ),
            #[cfg(not(target_family = "wasm"))]
            Confirm::StopAllLinks => (
                "Stop all links?".to_string(),
                "Nobody can open them after this. You cannot undo it.".to_string(),
                "Stop all",
                true,
            ),
            #[cfg(not(target_family = "wasm"))]
            Confirm::ResetSharing => (
                "Reset sharing?".to_string(),
                self.share_reset_says(cx),
                "Reset",
                true,
            ),
        };
        let action: SharedString = match c {
            #[cfg(not(target_family = "wasm"))]
            Confirm::RemoveShareServer {
                live: 1,
                unreachable: false,
                ..
            } => "Stop 1 link and remove".into(),
            #[cfg(not(target_family = "wasm"))]
            Confirm::RemoveShareServer {
                live,
                unreachable: false,
                ..
            } => format!("Stop {live} links and remove").into(),
            _ => action.into(),
        };
        // The wide sheets: a long body (a save error, a migration, the data removal).
        #[cfg(any(target_family = "wasm", target_os = "android"))]
        let wide = matches!(
            c,
            Confirm::SaveFailed | Confirm::CommentSaveFailed | Confirm::Migrate(_)
        );
        #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
        let wide = matches!(
            c,
            Confirm::SaveFailed
                | Confirm::CommentSaveFailed
                | Confirm::Migrate(_)
                | Confirm::RemoveData(_)
                | Confirm::RemoveShareServer {
                    unreachable: false,
                    ..
                }
        );
        // The focus goes to the button ↩ answers (`autofocus`): 取消 on one that deletes or empties (Radix's
        // AlertDialog focuses Cancel), so a stray ↩ never throws anything away; the action on the others.
        let ok = if danger {
            Button::destructive("confirm-ok")
        } else {
            Button::primary("confirm-ok")
        }
        .label(action)
        .debug_name("confirm-ok")
        .relative()
        .children(crate::devtools::anchor_probe("confirm-ok"))
        .when(!danger, |b| b.autofocus());
        // The dialog holds focus while it is up (`sync_confirm_focus`): ↩ and Esc are its own keys, Tab stays inside;
        // ↩ on a button Tab moved to clicks that one.
        let dialog = Dialog::alert("confirm-dialog")
            .key_context("Confirm")
            .map(|d| crate::design::focus::trap(d, &self.confirm_focus))
            .on_action(cx.listener(move |w, _: &ConfirmOk, window, cx| {
                if crate::design::focus::on_button(window) {
                    cx.propagate()
                } else if danger {
                    w.dismiss_confirm(cx)
                } else {
                    w.confirm_ok(window, cx)
                }
            }))
            .on_action(cx.listener(|w, _: &ConfirmCancel, _, cx| w.dismiss_confirm(cx)))
            .w(px(if wide { 520. } else { 400. }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .title(title)
            .description(body)
            .footer(
                // Buttons that do not fit the card (long labels, a small window) take a second row.
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::outline("confirm-cancel")
                            .debug_name("confirm-cancel")
                            .label(if matches!(c, Confirm::Migrate(_)) {
                                crate::settings::tr("稍后", "Later")
                            } else {
                                crate::settings::text("取消")
                            })
                            .when(danger, |b| b.autofocus())
                            .on_click(cx.listener(|w, _, _, cx| {
                                // 稍后 asks again in a week, not at every launch.
                                if matches!(w.confirm, Some(Confirm::Migrate(_))) {
                                    crate::settings::migrate_later();
                                }
                                w.dismiss_confirm(cx);
                            })),
                    )
                    .when(matches!(c, Confirm::CommentSaveFailed), |d| {
                        d.child(
                            Button::destructive("confirm-discard-comment")
                                .label(crate::settings::tr(
                                    "不保存此评论离开",
                                    "Leave without this comment",
                                ))
                                .on_click(cx.listener(|w, _, window, cx| {
                                    w.confirm = None;
                                    w.resolve_comment_failed(false, window, cx);
                                })),
                        )
                    })
                    .when(matches!(c, Confirm::SaveFailed), |d| {
                        d.child(
                            Button::outline("confirm-save-copy")
                                .label(crate::settings::tr("另存副本", "Save a copy"))
                                .on_click(cx.listener(|w, _, window, cx| {
                                    w.save_failed_copy(window, cx);
                                })),
                        )
                        .child(
                            Button::destructive("confirm-discard")
                                .label(crate::settings::tr("重新载入", "Reload"))
                                .on_click(cx.listener(|w, _, window, cx| {
                                    w.confirm = None;
                                    w.resolve_save_failed(false, window, cx);
                                })),
                        )
                    })
                    .map(|d| {
                        #[cfg(not(target_family = "wasm"))]
                        let d = d.when(
                            matches!(
                                c,
                                Confirm::RemoveShareServer {
                                    unreachable: false,
                                    ..
                                }
                            ),
                            |d| {
                                d.child(
                                    Button::outline("confirm-leave-links")
                                        .debug_name("confirm-leave-links")
                                        .label("Remove and leave links live")
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.confirm = None;
                                            w.share_remove_server(&[], cx);
                                        })),
                                )
                            },
                        );
                        d
                    })
                    .child(ok.on_click(cx.listener(|w, _, window, cx| w.confirm_ok(window, cx)))),
            );
        #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
        let dialog = if let Confirm::RemoveData(ask) = c {
            dialog.child(remove_data_details(ask, cx))
        } else {
            dialog
        };
        Some(
            deferred(
                crate::design::scrim()
                    .id("confirm-mask")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

/// The RemoveData sheet's body: what stays (the real note folders), the recovery warning and
/// the unchecked `.delu` option. Clicking the option toggles it in the open confirm.
#[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
fn remove_data_details(ask: &crate::remove_data::Ask, cx: &mut Context<Workspace>) -> AnyElement {
    use crate::design::Checkbox;
    use crate::settings::tr;

    let plan = &ask.plan;
    let path_line = |path: &std::path::Path, selector: String| {
        div()
            .when(cfg!(test), move |d| {
                d.debug_selector(move || selector.clone())
            })
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(12.))
            .text_color(crate::design::color::muted_foreground())
            .child(path.display().to_string())
    };
    let mut d = div().flex().flex_col().gap(px(8.));
    d = d.child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("你的笔记留在原处：", "Your notes stay where they are:")),
    );
    for (ix, note) in plan.note_folders.iter().enumerate() {
        d = d.child(path_line(note, format!("remove-data-note-{ix}")));
    }
    if !plan.kept_inside.is_empty() {
        d = d.child(
            div()
                .text_color(crate::design::color::destructive())
                .child(tr(
                    "应用数据文件夹里的笔记会保留：",
                    "Notes inside the app data folder are kept:",
                )),
        );
        for (ix, note) in plan.kept_inside.iter().enumerate() {
            d = d.child(path_line(note, format!("remove-data-kept-{ix}")));
        }
    }
    if plan.recovery_copies > 0 {
        d = d.child(div().text_color(crate::design::color::destructive()).child(
            crate::localized_count!(
                plan.recovery_copies,
                "恢复文件夹里还有 {} 份未保存的文字，会一起删除。",
                "The recovery folder holds {} unsaved copy; its text is removed too.",
                "The recovery folder holds {} unsaved copies; their text is removed too.",
                plan.recovery_copies
            ),
        ));
    }
    if !plan.sidecar_dirs.is_empty() {
        d = d.child(
            div()
                .id("remove-data-sidecars")
                .when(cfg!(test), |d| {
                    d.debug_selector(|| "remove-data-sidecars".into())
                })
                .flex()
                .items_start()
                .gap(px(8.))
                .cursor_pointer()
                .when(crate::delu_mobile::touch_targets(), |d| d.min_h(px(44.)))
                .child(Checkbox::new(ask.sidecars))
                .child(div().flex_1().min_w_0().child(tr(
                    "同时移除笔记旁 .delu 文件夹里的 Delu 评论、Graph 数据、历史记录、索引和设置，以及 Delupad 回收站",
                    "Also remove Delu's comments, Graph data, history, index and settings, and the Delupad Trash beside your notes (.delu folders)",
                )))
                .on_click(cx.listener(|w, _, _, cx| {
                    if let Some(Confirm::RemoveData(ask)) = &mut w.confirm {
                        ask.sidecars = !ask.sidecars;
                        cx.notify();
                    }
                })),
        );
    }
    // at a large text size it is taller than a phone: it scrolls, and the buttons stay in reach
    d.id("remove-data-details")
        .min_h_0()
        .overflow_y_scroll()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{RowIcon, TrashEntry, row_icon};
    use crate::store::Meta;

    fn entry(meta: Meta, icon: Option<&str>) -> TrashEntry {
        TrashEntry {
            id: "x".into(),
            title: "t".into(),
            icon: icon.map(Into::into),
            deleted: 0,
            parent: None,
            meta,
            top: String::new(),
        }
    }

    #[test]
    fn rows_show_what_they_were() {
        let folder = Meta {
            folder: Some("夹".into()),
            ..Default::default()
        };
        assert_eq!(row_icon(&entry(folder, None)), RowIcon::Glyph("folder"));
        assert_eq!(
            row_icon(&entry(Meta::default(), None)),
            RowIcon::Glyph("doc")
        );
        assert_eq!(
            row_icon(&entry(Meta::default(), Some("🌱"))),
            RowIcon::Emoji("🌱")
        );
        assert_eq!(
            row_icon(&entry(
                Meta {
                    markdown: true,
                    ..Default::default()
                },
                None
            )),
            RowIcon::Glyph("doc-md")
        );
    }

    /// Item 34: a trashed page says how long it has left.
    #[test]
    fn remaining_says_days_left() {
        let now = crate::time::now();
        assert_eq!(super::remaining(now - 86_400, 30), "29 days left");
        assert_eq!(super::remaining(now, 30), "30 days left");
        // the column's heading says "Goes in" already
        assert_eq!(super::goes_in(now, 30), "30 days");
        assert_eq!(super::goes_in(now - 29 * 86_400, 30), "1 day");
        assert_eq!(super::goes_in(now - 30 * 86_400, 30), "Under a day");
    }

    #[test]
    fn a_root_page_is_said_to_go_back_to_the_library() {
        assert_eq!(
            super::trash_location_name(None, "Field Notes"),
            "Field Notes"
        );
    }
}

#[cfg(test)]
mod purge_report_tests {
    use super::purge_report;

    #[test]
    fn a_warning_after_a_purge_is_not_a_failed_delete() {
        let warning = "Trash index was damaged and restored from backup.".to_owned();
        let (failed, warned) = purge_report(&[], std::slice::from_ref(&warning));
        assert_eq!(failed, None);
        assert_eq!(warned, Some(warning));
        let (failed, warned) = purge_report(&["Permission denied (os error 13)".to_owned()], &[]);
        assert!(
            failed.is_some_and(|f| f.starts_with("Deleting the note failed: ")),
            "a failed delete still says so"
        );
        assert_eq!(warned, None);
    }
}
