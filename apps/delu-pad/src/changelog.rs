//! What's new: after an update, a calm card at the foot of the sidebar lists what this version
//! changed, once. The notes are Delu's own release notes (docs/releases), compiled in (no network);
//! a new library (first launch) never sees it, and a version without notes shows nothing.
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, ScrollHandle, Window, div, linear_color_stop,
    linear_gradient, px, relative,
};

use crate::design::{Button, ButtonSize, Card};
use crate::theme::Theme;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What each Delu version tells people who update to it: the "What's new" lines of that version's
/// `docs/releases/X.Y.Z.md`, copied here at release time (English only, no network). The test below
/// fails when a version's lines differ from its file. Delu Pad's notes from before the fork never show:
/// a version with no entry shows no card. 0.1.0 is the first Delu version, so nobody updates to it.
const NOTES: &[(&str, &[&str])] = &[];

static PENDING: AtomicBool = AtomicBool::new(false);
/// The library just moved to real folders: (documents, folders), until the card is closed.
static MIGRATED: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

/// The library was moved to real folders this launch: say so on the card.
pub fn migrated(r: &crate::store::MigrationReport) {
    *MIGRATED.lock().unwrap() = Some((r.docs, r.folders));
}

fn notes() -> Option<&'static [&'static str]> {
    notes_of(NOTES, VERSION)
}

fn notes_of<'a>(table: &'a [(&'a str, &'a [&'a str])], version: &str) -> Option<&'a [&'a str]> {
    table
        .iter()
        .find(|(v, _)| *v == version)
        .map(|(_, n)| *n)
        .filter(|n| !n.is_empty())
}

/// At launch, once preferences and themes are loaded: a library that existed
/// before this launch and was last opened by an older version gets the card.
/// Records this version either way, so it shows only once.
pub fn startup(existed: bool) {
    let mut p = crate::settings::prefs();
    if p.seen_version == VERSION {
        return;
    }
    let upgraded =
        existed && (p.seen_version.is_empty() || crate::update::newer(VERSION, &p.seen_version));
    PENDING.store(upgraded && notes().is_some(), Ordering::Relaxed);
    p.seen_version = VERSION.into();
    if let Err(e) = crate::settings::save(&p) {
        log::warn!("changelog: {e:#}");
    }
}

/// The card, while it has not been closed: this version's notes, and the
/// move to real folders when it happened this launch.
pub fn card(on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Option<AnyElement> {
    // the site's live demo is not an update anyone installed
    if cfg!(target_family = "wasm") {
        return None;
    }
    let notes = notes().filter(|_| PENDING.load(Ordering::Relaxed));
    let moved = *MIGRATED.lock().unwrap();
    if notes.is_none() && moved.is_none() {
        return None;
    }
    let title: String = if notes.is_some() {
        format!("Updated to {VERSION}")
    } else {
        "Your library now uses real folders".into()
    };
    // the notes are the card's body: in the dark `muted-foreground` (#a3a3a3, about 6:1 on the card)
    // rather than the caption grey, which sank to 3.7:1 there
    let body = if crate::theme::dark() {
        crate::design::color::muted_foreground()
    } else {
        Theme::text_caption()
    };
    let line = |text: String| {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .gap(px(6.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(body)
            .child(div().flex_none().child("·"))
            .child(div().flex_1().min_w_0().child(text))
    };
    // Padding, not margin: the scroll area's extent leaves a child's margin
    // out, so scrolled to the end the last line lost its bottom 6pt.
    let mut list = div()
        .pt(px(6.))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.));
    if let Some((docs, folders)) = moved {
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let place = if cfg!(target_os = "macos") {
            "Finder"
        } else if cfg!(target_os = "windows") {
            "File Explorer"
        } else {
            "your file manager"
        };
        let text = format!(
            "The library now uses real folders: {place} shows what the sidebar shows, files named by title ({docs} document{}, {folders} folder{})",
            s(docs),
            s(folders)
        );
        list = list.child(line(text));
    }
    for &text in notes.unwrap_or_default() {
        list = list.child(line(text.into()));
    }
    // The list's scroll position, kept between frames: the fade below shows while more is under it.
    thread_local! { static SCROLL: ScrollHandle = ScrollHandle::new(); }
    let scroll = SCROLL.with(|h| h.clone());
    let more =
        scroll.max_offset().y > px(0.5) && scroll.offset().y > -scroll.max_offset().y + px(0.5);
    let face = crate::design::color::card();
    // A card; at most half the sidebar, a longer list scrolls inside it.
    Some(
        Card::new("changelog")
            .flex_none()
            .max_h(relative(0.5))
            .min_w_0()
            .overflow_hidden()
            .mx(px(crate::sidebar::SB_X - 4.))
            .mb(px(2.))
            .pl(px(12.))
            .pr(px(6.))
            .pt(px(8.))
            .pb(px(10.))
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        Button::ghost("changelog-close")
                            .icon("x")
                            .sized(ButtonSize::Xs)
                            .on_click(move |e, w, cx| {
                                PENDING.store(false, Ordering::Relaxed);
                                *MIGRATED.lock().unwrap() = None;
                                on_close(e, w, cx);
                            }),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        crate::design::scroll::make_room(
                            div()
                                .id("changelog-list")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&scroll),
                            "changelog-list",
                            0.,
                        )
                        .child(list)
                        .child(crate::design::scroll::bar(
                            "changelog-list",
                            &scroll,
                            0.,
                        )),
                    )
                    // A line cut by the card's bottom edge fades out instead; gone once the list is at its end.
                    .when(more, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(24.))
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(face.opacity(0.), 0.),
                                    linear_color_stop(face, 1.),
                                )),
                        )
                    }),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The "What's new" bullets of a release notes file.
    fn whats_new(md: &str) -> Vec<String> {
        let mut inside = false;
        let mut out = Vec::new();
        for l in md.lines() {
            if let Some(h) = l.strip_prefix("## ") {
                inside = h.trim() == "What's new";
                continue;
            }
            if inside && let Some(b) = l.strip_prefix("- ") {
                out.push(b.trim().to_owned())
            }
        }
        out
    }

    #[test]
    fn calm_notes_are_gone_and_every_entry_matches_its_release_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/releases");
        for (version, lines) in NOTES {
            assert!(
                !["0.1.5", "0.1.14", "0.2.0"].contains(version),
                "{version} is a Delu Pad version"
            );
            let md = std::fs::read_to_string(dir.join(format!("{version}.md")))
                .unwrap_or_else(|e| panic!("docs/releases/{version}.md: {e}"));
            assert_eq!(
                whats_new(&md),
                *lines,
                "{version}: the card must say what docs/releases/{version}.md says"
            );
        }
    }

    #[test]
    fn a_version_without_notes_shows_no_card() {
        assert_eq!(notes_of(&[], "0.1.0"), None);
        assert_eq!(notes_of(&[("0.1.1", &[])], "0.1.1"), None);
        assert_eq!(
            notes_of(&[("0.1.1", &["Margin notes fade in."])], "0.1.1"),
            Some(&["Margin notes fade in."][..])
        );
        assert_eq!(notes_of(&[("0.1.1", &["x"])], "0.1.2"), None);
        // Nothing is compiled in for the running version until a release adds it.
        assert!(NOTES.iter().all(|(v, _)| *v != "0.2.0"));
    }

    #[test]
    fn whats_new_reads_only_its_section() {
        let md = "# 0.1.1\n\n## What's new\n\n- One.\n- Two.\n\n## Fixed\n\n- Not this.\n";
        assert_eq!(whats_new(md), ["One.", "Two."]);
    }
}
