//! How the sidebar's tree reads: names in line, folders heavier than notes, the shown page's row
//! marked, and no control that does nothing.

use super::{draw, open_files};
use crate::app::{View, Workspace};
use crate::sidebar_model::{INDENT, TreeRow};
use gpui::{Entity, FontWeight, Modifiers, TestAppContext, VisualTestContext};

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

#[test]
fn a_main_folder_reads_heavier_than_a_subfolder_and_that_than_a_note() {
    use crate::delu_shell::folder_weight;
    assert!(folder_weight(0) > folder_weight(1));
    assert_eq!(folder_weight(1), folder_weight(4));
    assert!(folder_weight(1) > FontWeight::NORMAL);
}
