//! Small things a list, a menu or the palette says about the row it acts on.

use super::{draw, open_files};
use crate::app::{RowMenu, View, Workspace};
use crate::delu_palette::{COMMANDS, Row};
use crate::store::EntryKey;
use gpui::{Entity, TestAppContext, VisualTestContext};

const DESK: (f32, f32) = (1360., 900.);

fn library<'a>(
    cx: &'a mut TestAppContext,
    names: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let files: Vec<(String, String)> = names
        .iter()
        .map(|name| ((*name).to_owned(), "Words.\n".to_owned()))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, DESK);
    (ws, cx)
}

fn key(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str) -> EntryKey {
    ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.meta.rel == rel);
        e.unwrap_or_else(|| panic!("{rel} is listed")).key()
    })
}

/// Chooses the palette's command of this name, as Enter does.
fn run(ws: &Entity<Workspace>, cx: &mut VisualTestContext, title: &str) {
    ws.update_in(cx, |w, window, cx| {
        w.open_search(window, cx);
        w.search
            .update(cx, |f, cx| f.set_text(&format!(">{title}"), cx));
        let ix = w
            .palette_rows(cx)
            .iter()
            .position(|r| matches!(r, Row::Command(c) if COMMANDS[*c].title == title))
            .unwrap_or_else(|| panic!("{title} is listed"));
        w.run_palette_row(ix, window, cx);
    });
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

/// ">folder" on a folder's page matched nothing, and no command renamed or deleted a folder.
#[gpui::test]
fn the_palette_acts_on_the_folder_in_front(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Essays/One"]);
    let essays = key(&ws, cx, "Essays");
    ws.update_in(cx, |w, window, cx| w.open_folder(&essays, window, cx));
    draw(cx, &ws, DESK);
    run(&ws, cx, "Rename");
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.rename.as_ref().map(|r| r.row.clone()),
            Some(essays.clone())
        );
    });
    ws.update(cx, |w, _| w.rename = None);
    run(&ws, cx, "New folder");
    ws.read_with(cx, |w, _| {
        let inside = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .filter(|e| e.meta.parent.as_deref() == Some(essays.id()))
            .count();
        assert_eq!(inside, 1, "the new folder is in the one in front");
    });
}

#[gpui::test]
fn the_palettes_foot_says_what_enter_does(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha"]);
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, DESK);
    let open = cx.debug_bounds("pal-foot-run").expect("a note is chosen");
    ws.update(cx, |w, cx| {
        w.search.update(cx, |f, cx| f.set_text(">New note", cx))
    });
    draw(cx, &ws, DESK);
    let run = cx
        .debug_bounds("pal-foot-run")
        .expect("a command is chosen");
    assert!(run.size.width < open.size.width, "\"run\" and \"open\"");
}

#[gpui::test]
fn a_right_click_marks_the_row_it_acts_on(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Beta"]);
    assert!(cx.debug_bounds("asked-row").is_none());
    let beta = key(&ws, cx, "Beta.md");
    ws.update(cx, |w, cx| {
        w.row_menu = Some(RowMenu {
            top: beta.folder().to_owned(),
            id: beta.id().to_owned(),
            pos: gpui::point(gpui::px(80.), gpui::px(300.)),
            corner: gpui::Anchor::TopLeft,
            sub: false,
            batch: false,
            from: None,
        });
        cx.notify();
    });
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("asked-row").is_some(), "Beta is marked");
}

/// The sidebar said Inbox 16 above and Inbox 18 below, and the page had no order.
#[gpui::test]
fn inbox_has_its_subfolders_notes_and_the_newest_first(cx: &mut TestAppContext) {
    let (ws, cx) = library(
        cx,
        &["Inbox/Old", "Inbox/Calls/New", "Inbox/Mid", "Work/Other"],
    );
    ws.update(cx, |w, _| {
        for e in w.entries.edit().iter_mut() {
            e.meta.modified = match e.meta.rel.as_str() {
                "Inbox/Old.md" => 1_000,
                "Inbox/Mid.md" => 2_000,
                "Inbox/Calls/New.md" => 3_000,
                _ => 9_000,
            };
        }
    });
    ws.read_with(cx, |w, _| {
        let names: Vec<&str> = w.shell_inbox().iter().map(|e| e.title.as_str()).collect();
        assert_eq!(names, ["New", "Mid", "Old"]);
    });
}

/// "Folders first" stood grey under "Manual order" and said nothing.
#[gpui::test]
fn folders_first_is_not_offered_with_your_own_order(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Essays/One"]);
    let essays = key(&ws, cx, "Essays");
    ws.update_in(cx, |w, window, cx| w.open_folder(&essays, window, cx));
    for (order, offered) in [
        (crate::folder_page::PageSort::Manual, false),
        (crate::folder_page::PageSort::Title, true),
    ] {
        ws.update(cx, |w, cx| {
            w.folder_page.sort = order;
            w.folder_page.view_menu = true;
            cx.notify();
        });
        draw(cx, &ws, DESK);
        draw(cx, &ws, DESK);
        assert_eq!(cx.debug_bounds("page-folders-first").is_some(), offered);
    }
}

#[gpui::test]
fn the_library_menu_has_help(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha"]);
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let keys = cx.debug_bounds("library-shortcuts").expect("the row");
    cx.simulate_click(keys.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.shortcuts && !w.shell.lib_open);
        assert!(w.view != View::Settings);
    });
}

/// The "…" stood on the last letters of a long name: a hover style does not lay a row out again.
#[gpui::test]
fn a_long_name_ends_before_the_buttons_under_the_pointer(cx: &mut TestAppContext) {
    let long = "Draw the street, not the idea of a street, and then draw it again";
    let (ws, cx) = library(cx, &[long]);
    let row = key(&ws, cx, &format!("{long}.md"));
    let more = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let slot = format!("doc-{}", w.row_tag(row.folder(), row.id()));
            w.more_bounds.borrow().get(&slot).copied()
        })
        .expect("the row's \"…\"")
    };
    let at = more(&ws, cx).center();
    cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
    // not `draw`: it resizes the window, which takes the pointer off the row
    super::asked(cx);
    let label = cx
        .debug_bounds("pointed-label")
        .expect("the row is pointed at");
    let more = more(&ws, cx);
    assert!(label.right() <= more.left(), "{label:?} {more:?}");
}

/// The note rose under "+" and "…", and they covered its title.
#[gpui::test]
fn a_folder_cards_buttons_leave_its_notes_title_free(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Essays/Ideas/One"]);
    let (essays, ideas) = (key(&ws, cx, "Essays"), key(&ws, cx, "Essays/Ideas"));
    ws.update_in(cx, |w, window, cx| w.open_folder(&essays, window, cx));
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let paper = format!("folder-paper-{}", ideas.id()).leak();
    let rest = cx.debug_bounds(paper).expect("the note peeps out");
    cx.simulate_mouse_move(rest.center(), None, gpui::Modifiers::none());
    super::asked(cx);
    let over = ws.read_with(cx, |w, _| w.folder_page.folders.hovered.clone());
    assert_eq!(over.as_deref(), Some(ideas.id()), "the card is pointed at");
    let up = cx.debug_bounds(paper).expect("the note peeps out");
    let more = ws
        .read_with(cx, |w, _| {
            let slot = format!("page-fmore-{}", ideas.id());
            w.more_bounds.borrow().get(&slot).copied()
        })
        .expect("the card's \"…\"");
    // its title starts 12 px into the page
    assert!(up.top() + gpui::px(12.) >= more.bottom(), "{up:?} {more:?}");
}

/// A folder is a place in the library: Back leaves it, and there is no ✕ to say otherwise.
#[gpui::test]
fn a_folders_page_has_back_and_no_close(cx: &mut TestAppContext) {
    let (ws, cx) = library(cx, &["Alpha", "Essays/One"]);
    let (alpha, essays) = (key(&ws, cx, "Alpha.md"), key(&ws, cx, "Essays"));
    ws.update_in(cx, |w, window, cx| w.open_entry(&alpha, window, cx));
    draw(cx, &ws, DESK);
    ws.update_in(cx, |w, window, cx| w.open_folder(&essays, window, cx));
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("folder-close").is_none());
    let back = cx.debug_bounds("nav-back").expect("Back");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| assert!(w.view == View::Doc));
}
