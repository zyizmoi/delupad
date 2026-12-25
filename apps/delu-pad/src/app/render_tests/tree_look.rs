//! How the sidebar's tree reads: names in line, folders heavier than notes, the shown page's row
//! marked, and no control that does nothing.

use super::{draw, open_files};
use crate::app::{View, Workspace};
use crate::sidebar_model::{INDENT, TreeRow};
use crate::store::EntryKey;
use gpui::{
    Entity, FontWeight, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
};

const DESK: (f32, f32) = (1440., 900.);
const PHONE: (f32, f32) = (390., 844.);

/// "Main" with a note and a subfolder that has one too, and a note in no folder.
fn nested(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let files = ["Main/Inside", "Main/Sub/Deep", "Loose"]
        .map(|n| (n.to_owned(), format!("# {n}\n\nWords.\n")));
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        let folders: Vec<_> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .map(crate::store::Entry::key)
            .collect();
        w.expanded.extend(folders);
        cx.notify();
    });
    (ws, cx)
}

fn id_at(w: &Workspace, rel: &str) -> String {
    let e = w.entries.iter().find(|e| e.meta.rel == rel);
    e.unwrap_or_else(|| panic!("{rel} is listed")).id.clone()
}

/// Where the name of the entry at `rel` starts, from the window's left edge.
fn name_x(w: &Workspace, rel: &str) -> f32 {
    let labels = w.title_labels.borrow();
    let (bounds, ..) = labels.get(&id_at(w, rel)).expect("the name is drawn");
    f32::from(bounds.left())
}

fn row<'a>(w: &'a Workspace, title: &str) -> &'a TreeRow {
    let mut rows = w.sidebar_model.rows.iter();
    rows.find(|r| r.title == title).expect("a row")
}

/// Everything in one folder starts at one x, one step further in than the folder, whether it is a
/// note or a folder. A note used to start left of the folder that held it.
#[gpui::test]
fn notes_and_subfolders_line_up_one_step_inside_their_folder(cx: &mut TestAppContext) {
    let (ws, cx) = nested(cx);
    for size in [DESK, PHONE] {
        if size == PHONE {
            draw(cx, &ws, size);
            ws.update(cx, |w, cx| {
                w.show_view(View::Default, cx);
                w.mobile.drawer = false;
                w.sidebar_open = false;
            });
        }
        ws.update(cx, |w, _| w.title_labels.borrow_mut().clear());
        draw(cx, &ws, size);
        draw(cx, &ws, size);
        ws.read_with(cx, |w, _| {
            let main = name_x(w, "Main");
            assert_eq!(name_x(w, "Loose.md"), main, "{size:?}: a note in no folder");
            assert_eq!(
                name_x(w, "Main/Inside.md"),
                main + INDENT,
                "{size:?}: a note"
            );
            assert_eq!(
                name_x(w, "Main/Sub"),
                main + INDENT,
                "{size:?}: a subfolder"
            );
            assert_eq!(
                name_x(w, "Main/Sub/Deep.md"),
                main + 2. * INDENT,
                "{size:?}: a note in the subfolder"
            );
        });
    }
}

/// A folder's page marks the folder's row as a note's page marks the note's.
#[gpui::test]
fn the_shown_folder_is_marked_in_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = nested(cx);
    draw(cx, &ws, DESK);
    let main = ws.read_with(cx, |w, _| w.store.key(&id_at(w, "Main")));
    let at = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let mut rows = w.sidebar_model.rows.iter();
            let i = rows.position(|r| r.id == main.id()).expect("its row");
            w.tree_row_at(i).expect("drawn").center()
        })
    };
    let center = at(&ws, cx);
    cx.simulate_click(center, Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let center = at(&ws, cx);
    let active = cx.debug_bounds("active-row").expect("a marked row");
    assert!(active.contains(&center), "{active:?} is not Main's row");
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    draw(cx, &ws, DESK);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.shown_folder(), None, "another page")
    });
}

/// An empty folder says 0 and has no chevron: there is nothing to unfold.
#[gpui::test]
fn an_empty_folder_says_so_and_has_no_chevron(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &[("Loose".to_owned(), "# Loose\n".to_owned())]);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.store.create_folder("Temp", None).expect("made");
        w.entries.set(w.store.list());
        cx.notify();
    });
    draw(cx, &ws, DESK);
    ws.read_with(cx, |w, _| {
        assert_eq!(
            (row(w, "Temp").empty, row(w, "Temp").count),
            (true, Some(0))
        );
    });
    assert!(cx.debug_bounds("folder-row").is_some());
    assert!(cx.debug_bounds("folder-fold").is_none(), "no chevron");
}

fn click_row(cx: &mut VisualTestContext, ws: &Entity<Workspace>, row: &EntryKey, dx: Option<f32>) {
    let at = ws.read_with(cx, |w, _| {
        let mut rows = w.sidebar_model.rows.iter();
        let i = rows.position(|r| r.id == row.id() && r.top == row.folder());
        let b = w.tree_row_at(i.expect("its row")).expect("drawn");
        dx.map_or(b.center(), |dx| point(b.left() + px(dx), b.center().y))
    });
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

/// The arrow of a main folder folds it, as any folder's, and it stays folded after a reload. The
/// row always counted as open, so its arrow and the ← key did nothing.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_main_folders_arrow_folds_it_and_it_stays_folded(cx: &mut TestAppContext) {
    let (ws, cx, _dirs) = super::tree_drag::two_mains(cx);
    // the main folder that does not hold the open note, whose folders unfold for it
    let main = ws.read_with(cx, |w, _| {
        let open = w.open_note_key().map(|k| k.folder().to_string());
        let mut tops = w.store.shown_tops().into_iter().map(|t| t.0);
        let top = tops.find(|t| open.as_ref() != Some(t)).expect("another");
        EntryKey::new(&top, &crate::shared_store::top_row(&top))
    });
    let inside = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let rows = w.sidebar_model.rows.iter();
            rows.filter(|r| r.top == main.folder() && r.depth > 0)
                .count()
        })
    };
    assert!(inside(cx) > 0, "open at first");
    let arrow = Some(16.);
    click_row(cx, &ws, &main, arrow);
    assert_eq!(inside(cx), 0, "folded");
    // a reload: nothing the window remembers
    ws.update(cx, |w, cx| {
        w.folded_tops.clear();
        w.shell.open_seen = None;
        cx.notify();
    });
    draw(cx, &ws, DESK);
    assert_eq!(inside(cx), 0, "still folded");
    click_row(cx, &ws, &main, arrow);
    assert!(inside(cx) > 0, "unfolded");
    // and from the keys: the arrow left them on this row
    for (key, open) in [("left", false), ("right", true)] {
        cx.simulate_keystrokes(key);
        draw(cx, &ws, DESK);
        assert_eq!(inside(cx) > 0, open, "{key}");
    }
}

/// A click on a folder's name goes there, once or twice: only its arrow folds it.
#[gpui::test]
fn a_second_click_on_a_folders_name_leaves_it_open(cx: &mut TestAppContext) {
    let (ws, cx) = nested(cx);
    draw(cx, &ws, DESK);
    let main = ws.read_with(cx, |w, _| w.store.key(&id_at(w, "Main")));
    for _ in 0..2 {
        click_row(cx, &ws, &main, None);
        ws.read_with(cx, |w, _| {
            assert_eq!(w.shown_folder().as_ref(), Some(&main));
            assert!(w.unfolded(&main));
        });
    }
}

/// The number gives way to the buttons while the keys are on the row, as it does to the pointer.
#[gpui::test]
fn the_number_gives_way_to_the_buttons_for_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &[("Main/Inside".to_owned(), "# Inside\n".to_owned())]);
    ws.update(cx, |w, _| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
    });
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("row-count").is_some(), "Main says 1");
    ws.update_in(cx, |w, window, cx| {
        let main = w.store.key(&id_at(w, "Main"));
        w.set_tree_cursor(main.folder(), main.id());
        w.focus_tree(window, cx);
        crate::design::focus::show(window);
        cx.notify();
    });
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds("row-count").is_none(), "under the buttons");
}

/// After a new folder is named the ring is on its row, wherever the keys were before.
#[gpui::test]
fn the_ring_is_on_a_new_folder_once_it_is_named(cx: &mut TestAppContext) {
    let (ws, cx) = nested(cx);
    draw(cx, &ws, DESK);
    let made = ws.update_in(cx, |w, window, cx| {
        let main = w.store.key(&id_at(w, "Main"));
        w.set_tree_cursor(main.folder(), main.id());
        w.new_folder(None, window, cx);
        w.rename.as_ref().expect("its name is asked").row.clone()
    });
    draw(cx, &ws, DESK);
    cx.simulate_input("Plans");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.tree_lit.as_deref(), Some(made.id()));
        assert_eq!(row(w, "Plans").id, made.id());
    });
}

/// Esc in a card's menu that the pointer opened leaves the keys on the card. They went to the row
/// of the sidebar that had them before.
#[gpui::test]
fn esc_in_a_cards_menu_leaves_the_keys_on_the_card(cx: &mut TestAppContext) {
    let (ws, cx) = nested(cx);
    draw(cx, &ws, DESK);
    let main = ws.read_with(cx, |w, _| w.store.key(&id_at(w, "Main")));
    click_row(cx, &ws, &main, None);
    let (card, at) = ws.read_with(cx, |w, _| {
        let id = id_at(w, "Main/Inside.md");
        let slots = w.folder_page.folders.slots.borrow();
        let b = *slots.get(&id).expect("the card is drawn");
        (id, b.center())
    });
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    draw(cx, &ws, DESK);
    assert!(ws.read_with(cx, |w, _| w.row_menu.is_some()), "the menu");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    ws.read_with(cx, |w, _| {
        assert!(w.row_menu.is_none());
        assert_eq!(w.page_nav.lit.borrow().as_deref(), Some(card.as_str()));
        assert_eq!(w.tree_lit, None, "no ring in the sidebar");
    });
}

/// The ring round a folder in a page's path is drawn whole. The path clipped it to a bracket.
#[gpui::test]
fn the_ring_in_a_folders_path_is_whole(cx: &mut TestAppContext) {
    let (ws, cx) = nested(cx);
    draw(cx, &ws, DESK);
    let sub = ws.read_with(cx, |w, _| w.store.key(&id_at(w, "Main/Sub")));
    click_row(cx, &ws, &sub, None);
    let title = cx.debug_bounds("folder-crumb-title").expect("the path");
    for _ in 0..40 {
        cx.simulate_keystrokes("tab");
        draw(cx, &ws, DESK);
        let in_path = cx.debug_bounds("focus-ring").is_some_and(|r| {
            r.right() <= title.left() + px(4.)
                && (r.center().y - title.center().y).abs() < px(4.)
                && r.left() > px(248.)
        });
        if !in_path {
            continue;
        }
        let ring = crate::design::color::focus_ring();
        // one ring is painted as strips, each the whole ring behind a mask of its own
        let strips = cx.update(|window, _| {
            let quads = window.painted_quads().into_iter();
            quads
                .filter(|q| q.border_color == ring && q.border_widths.top.0 > 0.)
                .map(|q| (q.bounds, q.bounds.intersect(&q.content_mask.bounds)))
                .collect::<Vec<_>>()
        });
        let whole = strips.first().expect("the ring is painted").0;
        assert!(strips.iter().all(|(ring, _)| *ring == whole), "one ring");
        let seen = strips.iter().map(|(_, seen)| *seen);
        let seen = seen.reduce(|a, b| a.union(&b));
        assert_eq!(seen, Some(whole), "the ring is cut off");
        return;
    }
    panic!("Tab never reached the path");
}

#[test]
fn a_main_folder_reads_heavier_than_a_subfolder_and_that_than_a_note() {
    use crate::delu_shell::folder_weight;
    assert!(folder_weight(0) > folder_weight(1));
    assert_eq!(folder_weight(1), folder_weight(4));
    assert!(folder_weight(1) > FontWeight::NORMAL);
}
