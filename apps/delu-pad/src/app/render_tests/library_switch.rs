//! Choosing a library: its own row comes to the top of the list, everything that names a library
//! names that one, and it is in front again at the next start. A tester on the phone saw only the
//! name change, and made five notes in the wrong library.

use super::draw;
use crate::app::{View, Workspace};
use crate::shared_store::{SharedStore, top_row};
use gpui::{Entity, TestAppContext, VisualTestContext};

/// Notes in each library: enough that either library's row can stand at the top of the list.
const NOTES: usize = 40;

/// A window over two libraries of `NOTES` notes each, "First" shown first, and their keys.
fn two_libraries(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, String, String) {
    crate::test_state::fresh(cx);
    let mk = |name: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-switch-{name}"));
        std::fs::create_dir_all(&dir).expect("temp library");
        for n in 0..NOTES {
            std::fs::write(dir.join(format!("{name} {n:02}.md")), "text\n").expect("note");
        }
        dir
    };
    let (dir_x, dir_y) = (mk("First"), mk("Second"));
    let (x, y) = cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let store = SharedStore::with_top_folders(delu_doc::top_folders::TopFolders::transient());
        let x = store.add_folder(&dir_x).expect("first");
        let y = store.add_folder(&dir_y).expect("second");
        cx.set_global(store);
        (x, y)
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    (ws, cx, x, y)
}

/// Opens the first library's first note.
fn open_a_first_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let note = ws.read_with(cx, |w, _| {
        let first = w.entries.iter().find(|e| e.meta.rel == "First 00.md");
        first.expect("listed").id.clone()
    });
    ws.update_in(cx, |w, window, cx| w.open(&note, window, cx));
    cx.run_until_parked();
}

fn choose(ws: &Entity<Workspace>, cx: &mut VisualTestContext, key: &str) {
    ws.update_in(cx, |w, window, cx| w.choose_library(key, window, cx));
    cx.run_until_parked();
}

/// Where a library's own row stands in the tree.
fn library_row(w: &Workspace, key: &str) -> usize {
    let row = top_row(key);
    let at = w.sidebar_model.rows.iter().position(|r| r.id == row);
    at.expect("the library's row")
}

/// The row at the top of the sidebar's list, as drawn.
fn sidebar_top(w: &Workspace) -> usize {
    let scroll = w.sidebar_model.scroll.0.borrow();
    let sizes = scroll.last_item_size.expect("the sidebar is drawn");
    let items = crate::sidebar_model::Layout::new(w.sidebar_model.rows.len(), 0).len();
    let row = sizes.contents.height / items as f32;
    (-scroll.base_handle.offset().y / row).round() as usize
}

#[gpui::test]
fn choosing_a_library_brings_it_to_the_top_of_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx, _, y) = two_libraries(cx);
    open_a_first_note(&ws, cx);
    draw(cx, &ws, (1200., 700.));
    choose(&ws, cx, &y);
    draw(cx, &ws, (1200., 700.));
    ws.read_with(cx, |w, _| {
        assert_eq!(sidebar_top(w), library_row(w, &y), "its row heads the list");
        assert!(
            matches!(w.view, View::Folder),
            "the first library's note gave way"
        );
        assert_eq!(w.folder_current, Some(top_row(&y)));
        assert_eq!(
            w.front_files(),
            NOTES,
            "the footer counts the library named above"
        );
        let parent = w.creation_parent().expect("New note goes into a library");
        assert_eq!(w.store.top_of(&parent).as_deref(), Some(&*y));
    });
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn choosing_a_library_on_the_phone_brings_it_to_the_top(cx: &mut TestAppContext) {
    let (ws, cx, _, y) = two_libraries(cx);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    // The phone's width before its library screen: a wider window reopens a note there.
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, (390., 844.));
    assert!(matches!(ws.read_with(cx, |w, _| w.view), View::Default));
    choose(&ws, cx, &y);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        let list = w.mobile.library_list.as_ref().expect("the library screen");
        // Today, Inbox, Pinned, Graph and the "Notes" label come before the tree.
        assert_eq!(list.logical_scroll_top().item_ix, 5 + library_row(w, &y));
        assert_eq!(w.front_files(), NOTES);
    });
}

#[gpui::test]
fn the_graph_with_no_note_open_is_the_library_in_fronts(cx: &mut TestAppContext) {
    let (ws, cx, _, y) = two_libraries(cx);
    open_a_first_note(&ws, cx);
    choose(&ws, cx, &y);
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.graph.read(cx).library(), w.store.top_path(&y).as_deref());
    });
}

#[gpui::test]
fn the_library_last_in_front_is_in_front_again_at_the_start(cx: &mut TestAppContext) {
    let (ws, cx, x, y) = two_libraries(cx);
    // A note of the first library is the one read last; then the second is chosen.
    open_a_first_note(&ws, cx);
    choose(&ws, cx, &y);
    // A start: the first library shown is in front until the remembered one is restored.
    cx.update(|_, cx| {
        cx.global::<SharedStore>().set_active_top(&x);
        crate::settings::restore_front(cx);
    });
    let (next, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    next.read_with(cx, |w, _| {
        assert_eq!(w.store.active_top().as_deref(), Some(&*y));
        let shown = w.current.clone().or_else(|| w.folder_current.clone());
        let shown = shown.expect("a page");
        assert_eq!(
            w.store.top_of(&shown).as_deref(),
            Some(&*y),
            "its page, not the last read"
        );
    });
}
