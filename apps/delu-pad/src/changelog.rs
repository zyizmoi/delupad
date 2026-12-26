//! What's new (design/mockup-whats-new.html): after an update a small card stands at the foot of
//! the sidebar until it is opened or closed, also over restarts; the notes open in a sheet, from
//! the card, Settings › About or the palette. The text is CHANGELOG.md, compiled in (no network),
//! read only when one of these asks for it.

use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::focus::HoldsFocus as _;
use crate::design::{Button, ButtonSize, motion};
use crate::settings::tr;
use delu_md::changelog::{Prose, Release, System, releases};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::LazyLock;

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");
/// How many versions the sheet holds.
const SHOWN: usize = 5;

/// What this build runs on.
const SYSTEM: System = if cfg!(target_family = "wasm") {
    System::Web
} else if cfg!(target_os = "android") {
    System::Android
} else if cfg!(target_os = "macos") {
    System::Mac
} else if cfg!(target_os = "windows") {
    System::Windows
} else {
    System::Linux
};

/// The sections a build of `version` may show, newest first: none newer than itself, and in each
/// only what `system` has.
fn released<'a>(
    changelog: &'a str,
    version: &str,
    system: System,
) -> impl Iterator<Item = Release<'a>> {
    releases(changelog, system).filter(move |r| !crate::update::newer(r.version, version))
}

/// This build's newest sections, read the first time they are shown.
fn notes() -> &'static [Release<'static>] {
    static NOTES: LazyLock<Vec<Release<'static>>> = LazyLock::new(|| {
        released(CHANGELOG, &crate::buildinfo::version(), SYSTEM)
            .take(SHOWN)
            .collect()
    });
    &NOTES
}

/// What a start makes of the version that opened the library last.
#[derive(Debug, PartialEq, Eq)]
enum AtStart {
    /// An update with something to tell: the card, and nothing stored until it is seen.
    Card,
    /// Nothing to tell: this version is stored at once.
    Record,
    /// The same version or an older one: the stored one stays.
    Nothing,
}

/// `seen` is the stored version, `version` this build's and `noted` the newest one with notes
/// that this build may show. An empty `seen` is a new install (every public build wrote it).
fn at_start(seen: &str, version: &str, noted: Option<&str>) -> AtStart {
    if seen == version {
        AtStart::Nothing
    } else if semver::Version::parse(seen).is_err() {
        AtStart::Record
    } else if !crate::update::newer(version, seen) {
        AtStart::Nothing
    } else if noted.is_some_and(|v| crate::update::newer(v, seen)) {
        AtStart::Card
    } else {
        AtStart::Record
    }
}

/// The card this run has: one for all windows.
struct News {
    /// The version it tells about.
    version: &'static str,
    /// The first two entries' bold sentences.
    lines: Vec<SharedString>,
    /// This build's version, stored once the card is seen.
    running: String,
    /// Off once it is opened or closed (it may still be fading out).
    open: bool,
}

impl Global for News {}

fn record(version: &str) {
    let mut p = crate::settings::prefs();
    version.clone_into(&mut p.seen_version);
    if let Err(e) = crate::settings::save(&p) {
        log::warn!("changelog: {e:#}");
    }
}

/// At launch, once preferences are loaded. A start with no update reads nothing.
pub fn startup(cx: &mut App) {
    startup_from(CHANGELOG, &crate::buildinfo::version(), cx);
}

/// [`startup`] for a build of `version` with `changelog` compiled in.
pub(crate) fn startup_from(changelog: &'static str, version: &str, cx: &mut App) {
    let seen = crate::settings::prefs().seen_version;
    if seen == version {
        return;
    }
    let newest = released(changelog, version, SYSTEM).next();
    match at_start(&seen, version, newest.as_ref().map(|r| r.version)) {
        AtStart::Card => {
            if let Some(release) = newest {
                cx.set_global(News {
                    version: release.version,
                    lines: release
                        .titles()
                        .take(2)
                        .map(|t| t.to_owned().into())
                        .collect(),
                    running: version.to_owned(),
                    open: true,
                });
            }
        }
        AtStart::Record => record(version),
        AtStart::Nothing => {}
    }
}

/// The notes were opened or the card closed: it is gone from every window, for good.
fn seen(cx: &mut App) {
    if !cx.try_global::<News>().is_some_and(|n| n.open) {
        return;
    }
    let news = cx.global_mut::<News>();
    news.open = false;
    let running = news.running.clone();
    record(&running);
    cx.refresh_windows();
}

/// The open sheet of one window.
pub(crate) struct Sheet {
    scroll: ScrollHandle,
    /// The text's: it has the keys when the sheet opens.
    text: FocusHandle,
}

/// What Settings › About says in its row: the summary of this version's notes, or which version
/// the latest are for. None when there are no notes at all.
fn about_line(notes: &[Release<'_>], version: &str) -> Option<String> {
    let latest = notes.first()?;
    let own = notes.iter().find(|r| r.version == version);
    Some(match own {
        Some(r) => r.summary.as_ref().map_or_else(
            || r.titles().collect::<Vec<_>>().join(". "),
            |s| s.text.clone(),
        ),
        None => format!(
            "This version has no notes. The latest are for {}.",
            latest.version
        ),
    })
}

/// The Settings › About row that opens the sheet.
pub(crate) fn about_row(cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let line = about_line(notes(), &crate::buildinfo::version())?;
    let title = "What\u{2019}s new";
    Some(
        crate::settings::row(
            tr(title, title),
            Some(line.into()),
            crate::settings::button("whats-new-show", tr("Show", "Show"))
                .debug_name("whats-new-show")
                .on_click(cx.listener(|w, _, _, cx| w.open_whats_new(cx))),
        )
        .into_any_element(),
    )
}

impl Workspace {
    /// The card at the foot of the sidebar, if this run has one. `touch` is the phone's and the
    /// tablet's density.
    pub(crate) fn whats_new_card(
        &self,
        touch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let news = cx.try_global::<News>()?;
        let id = window.window_handle().window_id().as_u64();
        let presence = motion::presence("whats-new", id, news.open, window);
        if !presence.shown() {
            return None;
        }
        let version = news.version;
        // a short window and large text keep their room for the notes: the title row alone
        let height = f32::from(crate::window_frame::content(window).size.height);
        let alone = height < 640. || crate::themes::system_text_scale() >= 1.5;
        let lines = if alone {
            Vec::new()
        } else {
            news.lines.clone()
        };
        let row_h = if touch { 44. } else { 28. };
        // by keyboard the button leaves with the card: the keys go to the notes list
        let keys_back = |w: &mut Workspace, ev: &ClickEvent, window: &mut Window, cx: &mut App| {
            if matches!(ev, ClickEvent::Keyboard(_)) {
                w.focus_tree(window, cx);
            }
        };
        let see_all = Button::outline("whats-new-see-all")
            // small enough that the title leads; a finger's size on touch
            .sized(if touch {
                ButtonSize::SmTouch
            } else {
                ButtonSize::Xs
            })
            .label("See all")
            .debug_name("whats-new-see-all")
            .on_click(cx.listener(move |w, ev, window, cx| {
                keys_back(w, ev, window, cx);
                w.open_whats_new(cx);
            }));
        let close = Button::ghost("whats-new-close")
            .sized(if touch {
                ButtonSize::SmTouch
            } else {
                ButtonSize::Sm
            })
            .icon("x")
            .aria_label("Close")
            .debug_name("whats-new-close")
            .on_click(cx.listener(move |w, ev, window, cx| {
                keys_back(w, ev, window, cx);
                seen(cx);
            }));
        let head = div()
            .flex()
            .items_start()
            .gap(px(4.))
            // "See all" goes under the title when it does not fit beside it; ✕ keeps its corner
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(row_h))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(4.))
                    .child(
                        div()
                            .debug_selector(|| "whats-new-title".into())
                            .flex_grow(1.)
                            .whitespace_nowrap()
                            .text_size(px(if touch { 15.5 } else { 13. }))
                            .line_height(relative(1.4))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("What\u{2019}s new"),
                    )
                    .child(see_all),
            )
            .child(close);
        let lines = lines.into_iter().enumerate().map(|(i, line)| {
            div()
                .id(("whats-new-line", i))
                .debug_selector(move || format!("whats-new-line-{i}"))
                .role(Role::Label)
                .aria_label(line.clone())
                .mt(px(if touch { 2. } else { 4. }))
                .pr(px(4.))
                .text_size(px(if touch { 14. } else { 12.5 }))
                .line_height(relative(1.4))
                .text_color(delu::color(Token::Ink2))
                .line_clamp(2)
                .text_ellipsis()
                .child(line)
        });
        let card = crate::design::Card::new("whats-new-card")
            .debug_selector(|| "whats-new-card".into())
            .role(Role::Group)
            .aria_label(format!("What\u{2019}s new in Delupad {version}"))
            .flex_none()
            .map(|d| {
                if touch {
                    d.mx(px(14.)).my(px(8.)).pl(px(14.)).pr(px(6.)).pt(px(6.))
                } else {
                    d.m(px(8.)).pl(px(12.)).pr(px(8.)).pt(px(8.))
                }
            })
            .pb(px(match (touch, alone) {
                (true, true) => 6.,
                (true, false) => 12.,
                (false, true) => 8.,
                (false, false) => 10.,
            }))
            .child(head)
            .children(lines);
        Some(match presence.leaving() {
            Some(p) => motion::paint_shift(0., 0., 1. - p, card)
                .muted()
                .into_any_element(),
            None => card.into_any_element(),
        })
    }

    /// Opens the sheet; the card has done its work.
    pub(crate) fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        if notes().is_empty() {
            return;
        }
        seen(cx);
        // a phone's drawer stays under the sheet, as under its dialogs: closing comes back to it
        self.whats_new = Some(Sheet {
            scroll: ScrollHandle::new(),
            text: cx.focus_handle().tab_stop(true),
        });
        cx.notify();
    }

    pub(crate) fn close_whats_new(&mut self, cx: &mut Context<Self>) {
        if self.whats_new.take().is_some() {
            cx.notify();
        }
    }

    /// The sheet: a centred dialog at wide widths, a bottom sheet at Compact.
    pub(crate) fn render_whats_new(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sheet = self.whats_new.as_ref()?;
        let compact = f32::from(crate::window_frame::content(window).size.width)
            < crate::delu_mobile::size_class::PHONE_MAX;
        crate::design::focus::autofocus(&sheet.text);
        let body = sheet_text(sheet, compact, window, cx);
        let title = "What\u{2019}s new";
        if compact {
            let layer = crate::note_sheet::bottom_sheet(
                crate::note_sheet::SheetIds {
                    sheet: "whats-new",
                    close: "whats-new-sheet-close",
                    mask: "whats-new-mask",
                },
                title.into(),
                vec![body],
                Workspace::close_whats_new,
                true,
                window,
                cx,
            );
            crate::design::focus::mark_dialog_layer(window);
            return Some(
                crate::design::focus::trap(
                    div()
                        .id("whats-new-layer")
                        .role(Role::Dialog)
                        .aria_label(title)
                        .absolute()
                        .inset_0(),
                    &self.dialog_focus.handle,
                )
                .child(layer)
                .into_any_element(),
            );
        }
        let close = cx.listener(|w, _, _, cx| w.close_whats_new(cx));
        let ws = cx.entity().downgrade();
        let modal = crate::design::Dialog::new("whats-new")
            .keys(
                &self.dialog_focus,
                move |_, cx| {
                    let _ = ws.update(cx, |w, cx| w.close_whats_new(cx));
                },
                None::<fn(&mut Window, &mut App)>,
            )
            .w(px(640.))
            .h(px(640.))
            .p_0()
            .gap_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(close)
            .aria_label(title)
            .child(
                div()
                    .id("whats-new")
                    .debug_selector(|| "whats-new".into())
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .h(px(56.))
                            .px(px(24.))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(crate::design::color::border())
                            .text_size(px(16.))
                            .child(title),
                    )
                    .child(body),
            );
        Some(
            deferred(
                crate::design::scrim()
                    .id("whats-new-mask")
                    .debug_selector(|| "whats-new-mask".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| w.close_whats_new(cx)),
                    )
                    .child(modal),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// The text's keys: arrows, Page Up and Down, Home and End scroll it.
    fn whats_new_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.whats_new else {
            return;
        };
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let line = px(40.);
        let page = sheet.scroll.bounds().size.height - line;
        let end = sheet.scroll.max_offset().y;
        let mut at = sheet.scroll.offset();
        let to = match ev.keystroke.key.as_str() {
            "up" => at.y + line,
            "down" => at.y - line,
            "pageup" => at.y + page,
            "pagedown" => at.y - page,
            "home" => px(0.),
            "end" => -end,
            _ => return,
        };
        at.y = to.max(-end).min(px(0.));
        sheet.scroll.set_offset(at);
        crate::app::press_list_key(cx, window, &ev.keystroke.key);
        cx.stop_propagation();
        cx.notify();
    }
}

/// The sheet's one scrolling body: the versions, newest first.
fn sheet_text(
    sheet: &Sheet,
    compact: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let ringed = crate::design::focus::visible() && sheet.text.is_focused(window);
    let versions: Vec<Div> = notes()
        .iter()
        .enumerate()
        .map(|(i, r)| version(i, r, cx))
        .collect();
    let text = div()
        .id("whats-new-text")
        .debug_selector(|| "whats-new-text".into())
        // the keys come as it opens; a press on the text takes none
        .holds(&sheet.text)
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&sheet.scroll)
        .px(px(24.))
        .pt(px(if compact { 8. } else { 20. }))
        .pb(px(28.))
        .on_key_down(cx.listener(Workspace::whats_new_key))
        .child(crate::design::focus::follow(&sheet.scroll))
        .child(div().max_w(px(560.)).flex().flex_col().children(versions));
    div()
        .flex_1()
        .min_h_0()
        .relative()
        .child(text)
        .child(crate::design::scroll::bar("whats-new", &sheet.scroll, 0.))
        .when(ringed, |d| d.child(crate::design::focus::inset_ring(6.)))
        .into_any_element()
}

/// A heading a screen reader can jump to.
fn heading(id: impl Into<ElementId>, level: usize, name: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(level)
        .aria_label(name.into())
}

/// A paragraph with its bold words, and its link under it.
fn prose(id: SharedString, p: &Prose<'static>, cx: &mut Context<Workspace>) -> Div {
    let bold = HighlightStyle {
        color: Some(delu::color(Token::Ink)),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let link = p.link.map(|link| {
        div().flex().child(
            Button::link(SharedString::from(format!("{id}-link")))
                .sized(if crate::delu_mobile::touch_density() {
                    ButtonSize::SmTouch
                } else {
                    ButtonSize::Xs
                })
                // a label, not a child: a button with neither label nor glyph is drawn as a square
                .label(link.label)
                .max_w_full()
                .whitespace_normal()
                .debug_selector(|| "whats-new-link".into())
                .on_click(cx.listener(move |_, _, _, cx| {
                    crate::editor::link::open(cx, link.url);
                })),
        )
    });
    let words = (!p.text.is_empty()).then(|| {
        let text = SharedString::from(p.text.clone());
        div()
            .id(id)
            .role(Role::Label)
            .aria_label(text.clone())
            .child(StyledText::new(text).with_highlights(p.bold.iter().map(|r| (r.clone(), bold))))
    });
    div().flex().flex_col().children(words).children(link)
}

/// One version's section.
fn version(i: usize, r: &'static Release<'static>, cx: &mut Context<Workspace>) -> Div {
    let ink3 = delu::color(Token::Ink3);
    let rule = delu::color(Token::Rule);
    let date = r.date.to_string();
    let head = heading(
        ("whats-new-version", i),
        2,
        format!("{}, {date}", r.version),
    )
    .debug_selector(move || format!("whats-new-version-{i}"))
    .flex()
    .flex_wrap()
    .items_baseline()
    .gap_x(px(10.))
    .text_size(px(20.))
    .line_height(relative(1.3))
    .font_weight(FontWeight::SEMIBOLD)
    .child(r.version)
    .child(
        div()
            .font_family(crate::theme::MONO_FONT)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(12.))
            .text_color(ink3)
            // GPUI aligns the boxes' lower edges, not the letters: up to the version's baseline
            .relative()
            .top(px(-2.5))
            .child(date),
    );
    let summary = r.summary.as_ref().map(|p| {
        prose(format!("whats-new-summary-{i}").into(), p, cx)
            .mt(px(6.))
            .text_size(px(15.))
            .line_height(relative(1.5))
            .text_color(delu::color(Token::Ink2))
    });
    let mut section = div()
        .flex()
        .flex_col()
        .when(i > 0, |d| {
            d.mt(px(32.)).pt(px(28.)).border_t_1().border_color(rule)
        })
        .child(head)
        .children(summary);
    for (g, group) in r.groups.iter().enumerate() {
        let name = group.kind.name();
        section = section.child(
            heading(("whats-new-group", i * 8 + g), 3, name)
                .mt(px(28.))
                .pb(px(6.))
                .border_b_1()
                .border_color(rule)
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink3)
                .child(name),
        );
        for (e, entry) in group.entries.iter().enumerate() {
            let at = format!("{i}-{g}-{e}");
            let title = SharedString::from(entry.title.clone());
            section = section.child(
                div()
                    .mt(px(14.))
                    .flex()
                    .flex_col()
                    .text_size(px(14.))
                    .line_height(relative(1.45))
                    .child(
                        heading(
                            SharedString::from(format!("whats-new-title-{at}")),
                            4,
                            title.clone(),
                        )
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(delu::color(Token::Ink))
                        .child(title),
                    )
                    .child(
                        prose(format!("whats-new-body-{at}").into(), &entry.body, cx)
                            .mt(px(2.))
                            .text_color(delu::color(Token::Ink2)),
                    ),
            );
        }
    }
    let note = r.note.as_ref().map(|p| {
        prose(format!("whats-new-note-{i}").into(), p, cx)
            .mt(px(28.))
            .pt(px(14.))
            .border_t_1()
            .border_color(rule)
            .text_size(px(14.))
            .line_height(relative(1.45))
            .text_color(ink3)
    });
    section.children(note)
}

#[cfg(test)]
mod tests {
    // named, not `*`: gpui's prelude has a `test` of its own
    use super::{AtStart, CHANGELOG, System, about_line, at_start, released};
    use delu_md::changelog::releases;

    const FILE: &str = "## 0.3.0 - 2027-03-01\n\nNewest.\n\n\
        ## 0.2.0 - 2027-02-01\n\nTwo.\n\n\
        ## 0.1.0 - 2027-01-01\n\nOne.\n";

    #[test]
    fn a_card_is_only_for_an_update_with_notes() {
        use AtStart::{Card, Nothing, Record};
        for (seen, version, noted, want, why) in [
            ("", "0.2.0", Some("0.2.0"), Record, "a first install"),
            ("0.2.0", "0.2.0", Some("0.2.0"), Nothing, "the same version"),
            ("0.1.0", "0.2.0", Some("0.2.0"), Card, "an update"),
            ("0.1.0", "0.3.0", Some("0.3.0"), Card, "several versions"),
            ("0.1.0", "0.2.0", None, Record, "no notes at all"),
            (
                "0.2.0",
                "0.2.1",
                Some("0.2.0"),
                Record,
                "a version without notes",
            ),
            (
                "0.1.0",
                "0.2.1",
                Some("0.2.0"),
                Card,
                "notes only in between",
            ),
            ("0.3.0", "0.2.0", Some("0.2.0"), Nothing, "an older version"),
            (
                "0.2.0-beta.5",
                "0.2.0",
                Some("0.2.0"),
                Card,
                "the release after a beta",
            ),
            (
                "by hand",
                "0.2.0",
                Some("0.2.0"),
                Record,
                "a version that is none",
            ),
        ] {
            assert_eq!(at_start(seen, version, noted), want, "{why}");
        }
    }

    #[test]
    fn no_section_newer_than_the_build_is_shown() {
        let shown: Vec<_> = released(FILE, "0.2.0", System::Mac)
            .map(|r| r.version)
            .collect();
        assert_eq!(shown, ["0.2.0", "0.1.0"]);
    }

    /// The real file, as the phone and the browser read it.
    #[test]
    fn a_phone_and_a_browser_are_not_told_of_what_only_computers_have() {
        let told = |system| {
            released(CHANGELOG, "0.3.0-beta.1", system)
                .flat_map(|r| r.titles().map(str::to_owned).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let local = "Use AI on your own computer";
        for system in [System::Android, System::Web] {
            let titles = told(system);
            assert!(!titles.iter().any(|t| t == local), "{system:?}");
            assert!(!titles.iter().any(|t| t.starts_with("Mac:")), "{system:?}");
        }
        assert!(told(System::Mac).iter().any(|t| t == local));
    }

    #[test]
    fn about_says_the_summary_or_whose_notes_are_the_latest() {
        let notes: Vec<_> = releases(FILE, System::Mac).collect();
        assert_eq!(about_line(&notes, "0.2.0").as_deref(), Some("Two."));
        assert_eq!(
            about_line(&notes, "0.3.1").as_deref(),
            Some("This version has no notes. The latest are for 0.3.0.")
        );
        assert_eq!(about_line(&[], "0.3.1"), None);
    }
}
