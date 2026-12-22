//! Loose notes: a note with no connection is never a dot on the canvas (DESIGN.md "Loose notes"). They are listed:
//! one row along the bottom of a library with no areas, a pill otherwise, and one list in the side panel.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::atoms::{c, kbd, mono};
use super::scene::Scene;
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::focus::{HoldsFocus as _, focusable};

/// The list's notes as a tab stop: up, down and Return are the page's keys (`gx_loose_key`).
const LOOSE_ROWS: &str = "gx-loose-rows";

/// A loose note as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LooseRow {
    pub(crate) path: String,
    pub(crate) title: String,
    /// The folder it lives in (its last component), empty at the top.
    pub(crate) folder: String,
    /// Last edited, Unix seconds (0 when unknown).
    pub(crate) modified: u64,
}

/// One line of the list: a group heading or a note (an index into the rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    Head(String, usize),
    Note(usize),
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Year and month (1 to 12) of Unix seconds.
fn year_month(secs: u64) -> (i64, i64) {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m)
}

/// The group a note falls in: "This week", this or last month by name, "Earlier in 2026", then the year.
pub(crate) fn group_of(modified: u64, now: u64) -> String {
    if modified == 0 {
        return "Undated".to_owned();
    }
    if now.saturating_sub(modified) < 7 * 86_400 {
        return "This week".to_owned();
    }
    let ((y, m), (ny, nm)) = (year_month(modified), year_month(now));
    let months_ago = (ny - y) * 12 + (nm - m);
    match months_ago {
        0 | 1 => MONTHS[(m - 1).clamp(0, 11) as usize].to_owned(),
        _ if y == ny => format!("Earlier in {y}"),
        _ => y.to_string(),
    }
}

/// The list's lines for rows already sorted newest first: a heading, then its notes, group by group.
pub(crate) fn lines(rows: &[LooseRow], now: u64) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(rows.len() + 8);
    let mut head: Option<(String, usize)> = None;
    for (i, r) in rows.iter().enumerate() {
        let g = group_of(r.modified, now);
        if head.as_ref().is_none_or(|h| h.0 != g) {
            out.push(Line::Head(g.clone(), 0));
            head = Some((g, out.len() - 1));
        }
        if let Some((_, at)) = &head
            && let Some(Line::Head(_, n)) = out.get_mut(*at)
        {
            *n += 1;
        }
        out.push(Line::Note(i));
    }
    out
}

/// The line that shows row `note`.
pub(crate) fn line_of(lines: &[Line], note: usize) -> usize {
    lines
        .iter()
        .position(|l| *l == Line::Note(note))
        .unwrap_or(0)
}

fn now_secs() -> u64 {
    crate::clock::unix_ms() / 1000
}

/// How many notes the bottom row shows in `width` px (250 each), leaving room for "+n more" when some are left out.
pub(crate) fn row_fit(width: f32, total: usize) -> usize {
    let all = (width / 250.).floor().max(1.) as usize;
    if total <= all {
        total
    } else {
        (((width - 112.) / 250.).floor().max(1.)) as usize
    }
}

impl Workspace {
    /// The loose notes, newest first (asked once per model change and library listing).
    pub(crate) fn gx_loose_rows(&self, scene: &Scene) -> Rc<Vec<LooseRow>> {
        // the scope narrows the list as it narrows the canvas (QA 51 F3): its notes are the
        // only loose ones a narrowed Graph names
        let scope = self.gx_scope_notes(scene);
        let key = (
            scene.id,
            self.entries.len(),
            scope.as_ref().map_or(0, |s| s.0),
        );
        if let Some((k, v)) = &self.gx.memo.borrow().loose
            && *k == key
        {
            return v.clone();
        }
        let by_rel: HashMap<String, &crate::store::Entry> = self
            .entries
            .iter()
            .map(|e| (e.meta.rel.to_lowercase(), e))
            .collect();
        let mut rows: Vec<LooseRow> = scene
            .loose
            .iter()
            .filter(|i| scope.as_ref().is_none_or(|(_, set)| set.contains(*i)))
            .filter_map(|&i| scene.nodes.get(i as usize))
            .map(|n| {
                let path = n.key.as_str().to_owned();
                let e = by_rel.get(&path.to_lowercase());
                let modified = e.map_or(0, |e| {
                    let m = e.meta.modified;
                    if m > 100_000_000_000 { m / 1000 } else { m }
                });
                LooseRow {
                    title: e.map_or_else(
                        || n.title.clone(),
                        |e| crate::settings::display_title(&e.title),
                    ),
                    folder: path
                        .rsplit_once('/')
                        .and_then(|(d, _)| d.rsplit('/').next())
                        .unwrap_or("")
                        .to_owned(),
                    path,
                    modified,
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.title.cmp(&b.title))
        });
        let rows = Rc::new(rows);
        self.gx.memo.borrow_mut().loose = Some((key, rows.clone()));
        rows
    }

    /// Opens the list of loose notes in the side panel, the first row selected.
    pub(crate) fn gx_open_loose(&mut self, cx: &mut Context<Self>) {
        self.gx.loose_open = true;
        self.gx.loose_sel = 0;
        self.gx.loose_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Up, down and Enter in the list. True when the key was used.
    pub(crate) fn gx_loose_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(scene) = self.gx.scene.clone() else {
            return false;
        };
        let rows = self.gx_loose_rows(&scene);
        match key {
            "down" | "up" if !rows.is_empty() => {
                let sel = self.gx.loose_sel;
                self.gx.loose_sel = if key == "down" {
                    (sel + 1).min(rows.len() - 1)
                } else {
                    sel.saturating_sub(1)
                };
                let ls = lines(&rows, now_secs());
                self.gx
                    .loose_scroll
                    .scroll_to_item(line_of(&ls, self.gx.loose_sel), ScrollStrategy::Nearest);
                cx.notify();
                true
            }
            "enter" | "space" => match rows.get(self.gx.loose_sel) {
                Some(r) => {
                    let path = r.path.clone();
                    self.gx_open_note(&path, window, cx);
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// The list in the side panel (the shared panel width): head, one line of help, the notes by when they were edited, a foot.
    pub(crate) fn gx_loose_panel(
        &mut self,
        scene: &Scene,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keys = crate::design::focus::handle(&LOOSE_ROWS.into(), window, cx);
        let ringed = crate::design::focus::visible() && keys.is_focused(window);
        let side_w = self.gx_side_w(window);
        let rows = self.gx_loose_rows(scene);
        let ls = Rc::new(lines(&rows, now_secs()));
        let touch = self.gx_touch();
        // a phone gets a sheet over the foot of the canvas, as the selected note does; a
        // tablet on end a drawer
        let phone = self.gx_touch_phone();
        let drawer = self.gx_drawer();
        let words = |s: &'static str| s.split(' ').map(|w| div().child(w));
        let row_h = if touch { 48. } else { 36. };
        let n = rows.len();
        let list = uniform_list(
            "gx-loose-list",
            ls.len(),
            cx.processor({
                let (rows, ls) = (rows.clone(), ls.clone());
                move |w, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| w.gx_loose_line(&rows, &ls, i, row_h, ringed, cx))
                        .collect::<Vec<_>>()
                }
            }),
        )
        .track_scroll(&self.gx.loose_scroll)
        .flex_1()
        .min_h_0();
        div()
            .id("gx-loose")
            .flex()
            .flex_col()
            .flex_none()
            .min_h_0()
            .bg(c(Token::Paper))
            .debug_selector(|| "gx-loose".into())
            .when(!phone, |d| d.w(px(side_w)))
            .when(!phone && !drawer, |d| {
                d.h_full().border_l_1().border_color(c(Token::Rule))
            })
            .when(drawer, |d| {
                d.absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .shadow(crate::design::shadow::popover())
                    .occlude()
            })
            .when(phone, |d| {
                d.absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(gpui::relative(0.62))
                    .rounded_t(px(16.))
                    .border_t_1()
                    .border_color(c(Token::Rule2))
                    .shadow(crate::design::shadow::popover())
                    .occlude()
            })
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ring(12.))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight(650.))
                            .child("Loose notes"),
                    )
                    .child(
                        div()
                            .font_family(mono())
                            .text_size(px(11.))
                            .text_color(c(Token::Ink3))
                            .child(n.to_string()),
                    )
                    .child(div().flex_1())
                    .child(focusable(
                        super::atoms::icon_btn("gx-loose-x", "dl-x")
                            .debug_selector(|| "gx-loose-x".into())
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.gx.loose_open = false;
                                cx.notify();
                            })),
                        6.,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_b_1()
                    .border_color(c(Token::Rule))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(c(Token::Ink2))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(4.))
                            // word by word, so the line breaks between words on any width
                            .children(words(
                                "Not tied to anything yet. Link to one from another note (type",
                            ))
                            .child(kbd("@"))
                            .child("or")
                            .child(kbd("[["))
                            .children(words(") and it joins the"))
                            .child(
                                div()
                                    .debug_selector(|| "gx-loose-hint-end".into())
                                    .child("graph."),
                            ),
                    ),
            )
            .child(
                div()
                    .id(LOOSE_ROWS)
                    .debug_selector(|| LOOSE_ROWS.into())
                    .holds(&keys)
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list),
            )
            .child(
                div()
                    .h(px(28.))
                    .flex_none()
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(c(Token::Rule))
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(format!("{} loose \u{b7} newest first", super::fmt_n(n))),
            )
            .into_any_element()
    }

    fn gx_loose_line(
        &mut self,
        rows: &[LooseRow],
        ls: &[Line],
        i: usize,
        row_h: f32,
        ringed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &ls[i] {
            Line::Head(label, count) => div()
                .id(SharedString::from(format!("gx-lh-{i}")))
                .w_full()
                .h(px(row_h))
                .px(px(16.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.))
                .font_weight(FontWeight(600.))
                .text_color(c(Token::Ink3))
                .child(label.clone())
                .child(
                    div()
                        .debug_selector(move || format!("gx-lh-count-{i}"))
                        .font_family(mono())
                        .text_size(px(11.))
                        .font_weight(FontWeight::NORMAL)
                        .child(count.to_string()),
                )
                .into_any_element(),
            Line::Note(k) => {
                let r = &rows[*k];
                let (path, k) = (r.path.clone(), *k);
                let on = self.gx.loose_sel == k;
                let row = div()
                    .id(SharedString::from(format!("gx-lr-{k}")))
                    .w_full()
                    .h(px(row_h))
                    .px(px(8.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(c(Token::Paper3)))
                    .when(!on, |d| d.hover(|s| s.bg(c(Token::Paper2))))
                    .when(on && ringed, |d| {
                        d.relative().child(crate::design::focus::inset_ring(6.))
                    })
                    .child(ring(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(13.))
                            .font_weight(FontWeight(500.))
                            .child(r.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(mono())
                            .text_size(px(11.))
                            .text_color(c(Token::Ink3))
                            .child(r.folder.clone()),
                    )
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.gx.loose_sel = k;
                        w.gx_open_note(&path, window, cx);
                    }));
                div().w_full().px(px(8.)).child(row).into_any_element()
            }
        }
    }

    /// The row along the bottom of a library with no areas: its title, a hairline, as many of the newest as fit, "+n more".
    pub(crate) fn gx_loose_row(&self, scene: &Scene, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.gx_loose_rows(scene);
        let total = rows.len();
        let width = (self.gx.size.get()[0] - 40. - 64.).max(250.);
        let fit = row_fit(width, total);
        let open = cx.listener(|w, _, _, cx| w.gx_open_loose(cx));
        let open2 = cx.listener(|w, _, _, cx| w.gx_open_loose(cx));
        div()
            .absolute()
            .left(px(20.))
            .right(px(64.))
            .bottom(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                // as wide as its words, not the row: the ring goes round them
                div().flex().child(focusable(
                    div()
                        .id("gx-loose-title")
                        .debug_selector(|| "gx-loose-title".into())
                        .rounded(px(4.))
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .cursor_pointer()
                        .child(format!("Loose notes \u{b7} {}", super::fmt_n(total)))
                        .on_click(open),
                    4.,
                )),
            )
            .child(div().h(px(1.)).bg(c(Token::Rule)))
            .child(
                div()
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .children(rows.iter().take(fit).enumerate().map(|(i, r)| {
                        let path = r.path.clone();
                        let row = div()
                            .id(SharedString::from(format!("gx-lrow-{i}")))
                            .debug_selector(move || format!("gx-lrow-{i}"))
                            .rounded(px(6.))
                            .w(px(250.))
                            .flex_none()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pr(px(12.))
                            .cursor_pointer()
                            .hover(|s| s.bg(c(Token::Paper2)))
                            .child(ring(12.))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight(500.))
                                    .child(r.title.clone()),
                            )
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_note(&path, window, cx)
                            }));
                        focusable(row, 6.).into_any_element()
                    }))
                    .when(total > fit, |d| {
                        let more = div()
                            .id("gx-loose-more")
                            .debug_selector(|| "gx-loose-more".into())
                            .h(px(24.))
                            .px(px(10.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c(Token::Rule2))
                            .bg(c(Token::Raised))
                            .text_size(px(12.))
                            .font_weight(FontWeight(600.))
                            .text_color(c(Token::Ink2))
                            .cursor_pointer()
                            .hover(|s| s.bg(c(Token::Paper3)))
                            .child(format!("+{} more", super::fmt_n(total - fit)))
                            .on_click(open2);
                        d.child(focusable(more, 6.))
                    }),
            )
            .into_any_element()
    }
}

/// A hollow ring, the mark of a loose note.
pub(crate) fn ring(d: f32) -> Div {
    div()
        .size(px(d))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(c(Token::Rule3))
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui::* brings its own #[test]; the plain one is meant here
    use core::prelude::v1::test;

    // 2026-12-04 12:00 UTC
    const NOW: u64 = 1_796_385_600;

    fn row(title: &str, ago_days: u64) -> LooseRow {
        LooseRow {
            path: format!("{title}.md"),
            title: title.into(),
            folder: String::new(),
            modified: NOW - ago_days * 86_400,
        }
    }

    #[test]
    fn notes_are_grouped_by_when_they_were_edited() {
        assert_eq!(group_of(NOW - 86_400, NOW), "This week");
        assert_eq!(group_of(NOW - 10 * 86_400, NOW), "November");
        assert_eq!(group_of(NOW - 70 * 86_400, NOW), "Earlier in 2026");
        assert_eq!(group_of(NOW - 400 * 86_400, NOW), "2025");
        assert_eq!(group_of(0, NOW), "Undated");
    }

    #[test]
    fn lines_put_a_heading_before_each_group_and_count_it() {
        let rows = [row("a", 1), row("b", 2), row("c", 12), row("d", 80)];
        let ls = lines(&rows, NOW);
        assert_eq!(
            ls,
            [
                Line::Head("This week".into(), 2),
                Line::Note(0),
                Line::Note(1),
                Line::Head("November".into(), 1),
                Line::Note(2),
                Line::Head("Earlier in 2026".into(), 1),
                Line::Note(3),
            ]
        );
        assert_eq!(line_of(&ls, 2), 4);
    }

    #[test]
    fn the_bottom_row_fits_250_px_a_note_and_leaves_room_for_more() {
        assert_eq!(row_fit(1000., 3), 3);
        assert_eq!(row_fit(1000., 4), 4);
        assert_eq!(row_fit(1000., 405), 3);
        assert_eq!(row_fit(100., 405), 1);
    }
}
