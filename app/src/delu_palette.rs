//! The command palette (design/mockup.html, "Command palette"): one box for commands and notes,
//! grouped, with the keys shown on every command and a footer that teaches the keyboard. It is
//! the dialog Quiet called search, restyled; its rows share `Workspace::search_sel` with the keys.

use std::ops::Range;

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::app::Workspace;
use crate::delu_settings::kbd;
use crate::delu_theme::{self as delu, Oklch, Token};
use crate::settings::display_title;
use crate::theme;

/// What a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// The second reader reads the note now.
    CheckMe,
    /// Turn the block under the caret into a to-do.
    TurnTodo,
    /// Hide the sidebar and the margin.
    Focus,
    /// Show or hide the sidebar.
    Sidebar,
    /// Open settings.
    Settings,
    /// A new note.
    NewNote,
    /// Link the selected text.
    Link,
}

/// One command row.
pub(crate) struct Cmd {
    pub(crate) title: &'static str,
    /// Grey words after the title; also searched.
    pub(crate) sub: Option<&'static str>,
    pub(crate) icon: &'static str,
    /// Key caps on the right, one box each.
    pub(crate) keys: &'static [&'static str],
    pub(crate) act: Act,
}

/// The commands, in the order of the palette.
pub(crate) const COMMANDS: [Cmd; 8] = [
    Cmd {
        title: "Check me",
        sub: Some("Second reader reads this note now"),
        icon: "delu-glasses",
        keys: &["\u{2318}", "\u{21b5}"],
        act: Act::CheckMe,
    },
    Cmd {
        title: "Check from cursor to end",
        sub: None,
        icon: "delu-glasses",
        keys: &[],
        act: Act::CheckMe,
    },
    Cmd {
        title: "Turn block into to-do",
        sub: Some("checklist"),
        icon: "check",
        keys: &["- [ ]"],
        act: Act::TurnTodo,
    },
    Cmd {
        title: "Focus mode",
        sub: None,
        icon: "eye",
        keys: &["\u{2318}", "."],
        act: Act::Focus,
    },
    Cmd {
        title: "Toggle sidebar",
        sub: None,
        icon: "sidebar",
        keys: &["\u{2318}", "\\"],
        act: Act::Sidebar,
    },
    Cmd {
        title: "Open settings",
        sub: None,
        icon: "settings-gear",
        keys: &["\u{2318}", ","],
        act: Act::Settings,
    },
    Cmd {
        title: "Add link",
        sub: Some("to the selected text"),
        icon: "ft-link",
        keys: &[],
        act: Act::Link,
    },
    Cmd {
        title: "New note",
        sub: None,
        icon: "plus",
        keys: &["\u{2318}", "N"],
        act: Act::NewNote,
    },
];

/// A row of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// Index into [`COMMANDS`].
    Command(usize),
    /// Index into the workspace's entries.
    Note(usize),
}

/// Which child of the list holds row `ix`: group titles and the spacer closing each group count too.
pub(crate) fn child_index(rows: &[Row], ix: usize) -> usize {
    let mut child = 0;
    let mut group = None;
    for (i, row) in rows.iter().enumerate() {
        let is_cmd = matches!(row, Row::Command(_));
        if group != Some(is_cmd) {
            if group.is_some() {
                child += 1;
            }
            child += 1;
            group = Some(is_cmd);
        }
        if i == ix {
            return child;
        }
        child += 1;
    }
    child
}

/// Notes listed under a query.
const NOTES_MAX: usize = 8;
/// Palette width and distance from the top of the window.
const WIDTH: f32 = 680.;
const TOP: f32 = 132.;

pub(crate) fn ink(t: Token) -> Hsla {
    delu::color(t)
}

/// The commands a query keeps (a leading ">" asks for commands only, and is not part of it).
pub(crate) fn matching_commands(q: &str) -> Vec<usize> {
    let q = q.trim_start_matches('>').trim().to_lowercase();
    (0..COMMANDS.len())
        .filter(|&i| {
            let c = &COMMANDS[i];
            q.is_empty()
                || c.title.to_lowercase().contains(&q)
                || c.sub.is_some_and(|s| s.to_lowercase().contains(&q))
        })
        .collect()
}

/// Where `q` (lowercase) occurs in `text`, ignoring case.
pub(crate) fn hits(text: &str, q: &str) -> Vec<Range<usize>> {
    if q.is_empty() {
        return vec![];
    }
    let lower = text.to_lowercase();
    // Lowercasing can change byte lengths; fall back to no highlight rather than slice wrongly.
    if lower.len() != text.len() {
        return vec![];
    }
    lower
        .match_indices(q)
        .map(|(i, m)| i..i + m.len())
        .collect()
}

/// "3 days ago", "14 Mar" or "Mar 2025": when a note was last written, as the palette says it.
pub(crate) fn when(now: u64, then: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let ago = now.saturating_sub(then);
    match ago {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", ago / 60),
        3600..=86_399 => format!("{} h ago", ago / 3600),
        86_400..=604_799 => match ago / 86_400 {
            1 => "yesterday".into(),
            d => format!("{d} days ago"),
        },
        _ => {
            let (y, mo, d, _, _) = crate::time::civil(then);
            let month = MONTHS
                .get(mo.saturating_sub(1) as usize)
                .copied()
                .unwrap_or("");
            if y == crate::time::civil(now).0 {
                format!("{d} {month}")
            } else {
                format!("{month} {y}")
            }
        }
    }
}

/// The soft shadow of transient layers (design notes: one shadow recipe): 0 16 40 -16 on ink.
pub(crate) fn pop_shadow() -> Vec<BoxShadow> {
    let (c, a) = if crate::theme::dark() {
        (Oklch::pct(5., 0.01, 80.), 0.7)
    } else {
        (Oklch::pct(21., 0.02, 70.), 0.34)
    };
    let mut color = c.to_hsla();
    color.a = a;
    vec![BoxShadow {
        color,
        offset: point(px(0.), px(16.)),
        blur_radius: px(40.),
        spread_radius: px(-16.),
        inset: false,
    }]
}

/// The flat tint behind a transient layer.
pub(crate) fn scrim_color() -> Hsla {
    let (c, a) = if crate::theme::dark() {
        (Oklch::pct(8., 0.008, 80.), 0.5)
    } else {
        (Oklch::pct(21., 0.012, 70.), 0.28)
    };
    let mut color = c.to_hsla();
    color.a = a;
    color
}

/// `text` with `marks` bold on the highlighter's fill, in the face and weight given.
fn marked(
    text: String,
    marks: &[Range<usize>],
    family: &'static str,
    weight: f32,
    color: Hsla,
    window: &Window,
) -> StyledText {
    let mut base = window.text_style();
    base.font_family = family.into();
    base.font_weight = FontWeight(weight);
    base.color = color;
    let run = |len: usize, hit: bool| {
        let mut st = base.clone();
        if hit {
            st.font_weight = FontWeight(750.);
            st.color = ink(Token::Ink);
        }
        let mut r = st.to_run(len);
        if hit {
            r.background_color = Some(ink(Token::HlMark));
        }
        r
    };
    let mut runs = vec![];
    let mut at = 0;
    for m in marks {
        if m.start < at
            || m.end > text.len()
            || !text.is_char_boundary(m.start)
            || !text.is_char_boundary(m.end)
        {
            continue;
        }
        if m.start > at {
            runs.push(run(m.start - at, false));
        }
        runs.push(run(m.end - m.start, true));
        at = m.end;
    }
    if at < text.len() {
        runs.push(run(text.len() - at, false));
    }
    StyledText::new(text).with_runs(runs)
}

impl Workspace {
    /// Every row the palette shows for the current query, commands first.
    pub(crate) fn palette_rows(&self, cx: &App) -> Vec<Row> {
        let raw = self.search.read(cx).text.trim().to_owned();
        // "#tag" lists the notes carrying that tag; ">" only commands.
        if let Some(tag) = raw.strip_prefix('#') {
            return self.tag_rows(tag).into_iter().map(Row::Note).collect();
        }
        let only_commands = raw.starts_with('>');
        let q = raw.trim_start_matches('>').trim().to_lowercase();
        let mut rows: Vec<Row> = matching_commands(&raw)
            .into_iter()
            .map(Row::Command)
            .collect();
        if !only_commands {
            let notes = if q.is_empty() {
                self.search_rows("")
            } else {
                self.search_rows(&q)
            };
            rows.extend(
                notes
                    .into_iter()
                    .take(if q.is_empty() { 5 } else { NOTES_MAX })
                    .map(Row::Note),
            );
        }
        rows
    }

    /// The notes whose tags (inline `#tag` or frontmatter) start with `tag`.
    pub(crate) fn tag_rows(&self, tag: &str) -> Vec<usize> {
        let tag = tag.trim().to_lowercase();
        (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                e.note.is_none()
                    && !e.meta.attachment()
                    && delu_md::tags(&e.body)
                        .iter()
                        .any(|t| t.name.to_lowercase().starts_with(&tag))
            })
            .take(NOTES_MAX)
            .collect()
    }

    /// Runs the row `ix`: a command or opening a note.
    pub(crate) fn run_palette_row(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.palette_rows(cx);
        match rows.get(ix).copied() {
            Some(Row::Note(i)) => self.open_found_note(i, window, cx),
            Some(Row::Command(c)) => {
                self.close_search(window, cx);
                match COMMANDS[c].act {
                    Act::CheckMe => {
                        window.dispatch_action(Box::new(crate::delu_reader::CheckMe), cx)
                    }
                    Act::TurnTodo => {
                        window.dispatch_action(Box::new(crate::editor::keymap::TurnTodo), cx)
                    }
                    Act::Focus => self.toggle_focus(window, cx),
                    Act::Sidebar => window.dispatch_action(Box::new(crate::app::ToggleSidebar), cx),
                    Act::Settings => window.dispatch_action(Box::new(crate::app::OpenSettings), cx),
                    Act::NewNote => window.dispatch_action(Box::new(crate::app::NewDoc), cx),
                    Act::Link => window.dispatch_action(Box::new(crate::editor::keymap::Link), cx),
                }
            }
            None => {}
        }
    }

    pub(crate) fn render_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.search_open {
            return None;
        }
        let raw = self.search.read(cx).text.trim().to_owned();
        let q = if raw.starts_with('#') {
            String::new()
        } else {
            raw.trim_start_matches('>').trim().to_lowercase()
        };
        let rows = self.palette_rows(cx);
        let sel = self.search_sel.filter(|s| *s < rows.len());
        let vh = f32::from(window.viewport_size().height);
        let now = crate::time::now();

        let input = div()
            .flex_none()
            .h(px(54.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(ink(Token::Rule))
            .child(crate::design::icon("search", 18., ink(Token::Ink3)))
            .child(div().flex_1().min_w_0().flex().child(self.search.clone()));

        let section = |t: &'static str| {
            div()
                .flex_none()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(4.))
                .text_size(px(12.))
                .line_height(px(16.8))
                .font_weight(FontWeight(650.))
                .text_color(ink(Token::Ink3))
                .child(t)
        };

        let mut list = div()
            .id("search-results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll)
            .flex()
            .flex_col();
        let mut group: Option<bool> = None;
        for (ix, row) in rows.iter().enumerate() {
            let is_cmd = matches!(row, Row::Command(_));
            if group != Some(is_cmd) {
                if group.is_some() {
                    list = list.child(div().flex_none().h(px(8.)));
                }
                list = list.child(section(if is_cmd { "Commands" } else { "Notes" }));
                group = Some(is_cmd);
            }
            list = list.child(self.palette_row(ix, *row, sel == Some(ix), &q, now, window, cx));
        }
        if group.is_some() {
            list = list.child(div().flex_none().h(px(8.)));
        }
        if rows.is_empty() {
            list = list.child(
                div()
                    .px(px(24.))
                    .py(px(16.))
                    .text_size(px(14.))
                    .text_color(ink(Token::Ink3))
                    .child("Nothing matches. Try fewer letters."),
            );
        }

        let foot_item = |keys: Vec<&'static str>, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .children(keys.into_iter().map(kbd))
                .child(text)
        };
        let footer = div()
            .flex_none()
            .px(px(16.))
            .py(px(9.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded_b(px(13.))
            .border_t_1()
            .border_color(ink(Token::Rule))
            .bg(ink(Token::Paper2))
            .text_size(px(12.))
            .line_height(px(16.8))
            .text_color(ink(Token::Ink3))
            .child(foot_item(vec!["\u{2191}", "\u{2193}"], "move"))
            .child(foot_item(vec!["\u{21b5}"], "run"))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(foot_item(vec![">"], "commands"))
                    .child(foot_item(vec!["#"], "tags"))
                    .child(foot_item(vec!["esc"], "close")),
            );

        let palette = div()
            .id("search-dialog")
            .w(px(WIDTH))
            .max_h(px((vh - TOP - 24.).max(200.)))
            .flex()
            .flex_col()
            .bg(ink(Token::Raised))
            .border_1()
            .border_color(ink(Token::Rule2))
            .rounded(px(14.))
            .shadow(pop_shadow())
            .font_family(theme::UI_FONT)
            .text_size(px(14.))
            .text_color(ink(Token::Ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(input)
            .child(list)
            .child(footer);

        Some(
            deferred(
                div()
                    .id("search-mask")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(scrim_color())
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(TOP))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, window, cx| w.close_search(window, cx)),
                    )
                    .child(palette),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn palette_row(
        &self,
        ix: usize,
        row: Row,
        selected: bool,
        q: &str,
        now: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = div()
            .id(("search-hit", ix))
            .flex_none()
            .mx(px(8.))
            .mb(px(1.))
            .min_h(px(40.))
            .px(px(8.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(selected, |d| d.bg(ink(Token::Paper3)))
            .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                if *hovered && w.search_sel != Some(ix) {
                    w.search_sel = Some(ix);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |w, _, window, cx| w.run_palette_row(ix, window, cx)));
        let icon_cell = |name: &str| {
            div()
                .flex_none()
                .w(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .child(crate::design::icon(name, 16., ink(Token::Ink3)))
        };
        let text = |s: String, marks: Vec<Range<usize>>| {
            marked(s, &marks, theme::UI_FONT, 400., ink(Token::Ink), window)
        };
        // the highlighter's box is the font's, not the row's: a short line box makes it so
        let tight = |d: Div| d.line_height(px(17.));
        match row {
            Row::Command(c) => {
                let cmd = &COMMANDS[c];
                let title = tight(div()).child(text(cmd.title.to_owned(), hits(cmd.title, q)));
                let sub = cmd.sub.map(|s| {
                    div()
                        .ml(px(8.))
                        .text_size(px(12.5))
                        .line_height(px(16.))
                        .text_color(ink(Token::Ink3))
                        .child(marked(
                            s.to_owned(),
                            &hits(s, q),
                            theme::UI_FONT,
                            400.,
                            ink(Token::Ink3),
                            window,
                        ))
                });
                base.child(icon_cell(cmd.icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .whitespace_nowrap()
                            .child(title)
                            .children(sub),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .children(cmd.keys.iter().map(|k| kbd(k))),
                    )
                    .into_any_element()
            }
            Row::Note(i) => {
                let Some(e) = self.entries.get(i) else {
                    return base.into_any_element();
                };
                let title = display_title(&e.title);
                let title_hits = hits(&title, q);
                let folder = e
                    .meta
                    .parent
                    .as_ref()
                    .and_then(|pid| self.entries.iter().find(|x| &x.id == pid))
                    .map(|x| display_title(&x.title).to_string());
                let snippet = title_hits
                    .is_empty()
                    .then(|| crate::search::snippet(&e.body, q, Default::default()))
                    .flatten()
                    .map(|(t, _)| {
                        let first = t.split('\u{a0}').next().unwrap_or("").trim().to_owned();
                        let cut = first.char_indices().nth(56).map_or(first.len(), |(b, _)| b);
                        if cut < first.len() {
                            format!("{}\u{2026}", &first[..cut])
                        } else {
                            first
                        }
                    });
                let sub: Option<AnyElement> = match (snippet, folder) {
                    (Some(s), _) => {
                        let h = hits(&s, q);
                        Some(
                            div()
                                .ml(px(8.))
                                .relative()
                                .top(px(4.))
                                .text_size(px(15.5))
                                .child(marked(
                                    s,
                                    &h,
                                    theme::PROSE_FONT,
                                    400.,
                                    ink(Token::Ink2),
                                    window,
                                ))
                                .into_any_element(),
                        )
                    }
                    (None, Some(f)) => Some(
                        div()
                            .ml(px(8.))
                            .text_size(px(12.5))
                            .text_color(ink(Token::Ink3))
                            .child(f)
                            .into_any_element(),
                    ),
                    (None, None) => None,
                };
                let stamp = when(now, e.meta.modified.max(e.meta.opened));
                base.child(icon_cell("doc"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(tight(div()).child(text(title, title_hits)))
                            .children(sub),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(ink(Token::Ink3))
                            .child(stamp),
                    )
                    .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` brings its own `test` attribute in through `super::*`: the std one is meant.
    use core::prelude::v1::test;

    #[test]
    fn che_finds_the_three_commands_of_the_mockup() {
        let found: Vec<&str> = matching_commands("che")
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        assert_eq!(
            found,
            [
                "Check me",
                "Check from cursor to end",
                "Turn block into to-do"
            ]
        );
    }

    #[test]
    fn rows_are_children_after_titles_and_spacers() {
        let rows = [Row::Command(0), Row::Command(1), Row::Note(0), Row::Note(1)];
        // title, c0, c1, spacer, title, n0, n1
        assert_eq!([0, 1, 2, 3].map(|i| child_index(&rows, i)), [1, 2, 5, 6]);
    }

    #[test]
    fn a_leading_angle_bracket_is_not_part_of_the_query() {
        assert_eq!(matching_commands(">che"), matching_commands("che"));
        assert_eq!(matching_commands(">").len(), COMMANDS.len());
        assert!(matching_commands("zzz").is_empty());
    }

    #[test]
    fn hits_ignore_case_and_find_every_occurrence() {
        assert_eq!(hits("Check the check", "che"), [0..3, 10..13]);
        assert!(hits("anything", "").is_empty());
        assert!(hits("none", "xyz").is_empty());
    }

    #[test]
    fn when_reads_like_the_mockup() {
        let day = 86_400;
        let now = 1_800_000_000; // Jan 2027
        assert_eq!(when(now, now - 30), "just now");
        assert_eq!(when(now, now - 5 * 60), "5 min ago");
        assert_eq!(when(now, now - 3 * 3600), "3 h ago");
        assert_eq!(when(now, now - day - 5), "yesterday");
        assert_eq!(when(now, now - 3 * day), "3 days ago");
        assert_eq!(when(now, now - 10 * day), "5 Jan");
        assert_eq!(when(now, now - 30 * day), "Dec 2026");
        assert_eq!(when(now, now - 400 * day), "Dec 2025");
    }
}
