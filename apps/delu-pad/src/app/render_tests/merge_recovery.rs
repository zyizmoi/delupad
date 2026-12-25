//! H1 recovery (docs/audit-data-safety, REVIEW-h1 F5): a save refused
//! because the file changed outside Delupad merges instead of writing
//! over the outside change; both sides survive in History, Undo restores
//! the editor text, peers get the merge, and a merge that cannot land
//! keeps the save-failed dialog path.
//!
//! The toast itself has no test probe (it lives in the window's toast
//! stack), so these tests drive the same calls the toast's Undo button
//! makes (`undo_merge`) and assert on the file and History.

use super::{draw, open_with_text};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext};

/// Types `text` at the end of the last text block, as typing does (the
/// autosave timer is scheduled; `sync` mirrors it to sibling windows).
fn type_more(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str, sync: bool) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel =
                delu_doc::editor::core::Selection::caret(delu_doc::editor::core::Pos::new(id, n));
            e.core.insert_text(text);
        });
        w.schedule_save(window, cx);
        if sync {
            w.sync_document(window, cx);
        }
    });
}

fn versions_texts(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.store
            .versions(&w.store.key(id))
            .iter()
            .map(|v| {
                w.store
                    .version_text(&w.store.key(id), &v.name)
                    .unwrap_or_default()
            })
            .collect()
    })
}

/// A background save refused by an outside change lands the merge
/// (`apply_saved` into `merge_refused_save`): the file holds both edits,
/// History holds the outside text (F1: this library already saved in the
/// session, so the snapshot must be forced, not throttled), and Undo
/// (expecting the written bytes, F4) restores the editor text while the
/// merged text stays in History.
#[gpui::test]
fn a_refused_background_save_merges_and_undoes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst line.\n\nSecond line.\n");
    draw(cx, &ws, (1360., 900.));
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note's file")
    });
    // A first save inside this session, so the library has already
    // snapshotted and written this note (`written` set) when the
    // outside change arrives.
    type_more(&ws, cx, "AAA", false);
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    let disk = std::fs::read_to_string(&path).expect("read");
    let outside = disk.replace("First line.", "First line, edited outside.");
    std::fs::write(&path, &outside).expect("written by another program");
    type_more(&ws, cx, "BBB", false);
    // The editor side of the merge, as the refused save computes it.
    let ours = ws.read_with(cx, |w, cx| {
        let doc = w
            .editor
            .as_ref()
            .expect("the editor")
            .read(cx)
            .core
            .doc
            .clone();
        w.store
            .with(Some(&w.store.key(&id)), |s| s.editor_text(&id, &doc))
            .expect("editor text")
    });
    ws.update_in(cx, |w, _window, cx| w.autosave(cx));
    cx.run_until_parked();
    let merged = std::fs::read_to_string(&path).expect("read");
    assert!(
        merged.contains("edited outside"),
        "outside edit kept: {merged}"
    );
    assert!(merged.contains("AAABBB"), "typed edit kept: {merged}");
    assert!(
        versions_texts(&ws, cx, &id).contains(&outside),
        "outside text in History: {:?}",
        versions_texts(&ws, cx, &id)
    );
    ws.read_with(cx, |w, _| assert!(!w.unsaved, "the merge was adopted"));
    // Undo, as the toast's action calls it: expects the written bytes.
    ws.update(cx, |w, cx| {
        w.undo_merge(&w.store.key(&id), ours, merged.clone(), cx)
    });
    cx.run_until_parked();
    let back = std::fs::read_to_string(&path).expect("read");
    assert!(back.contains("AAABBB"), "{back}");
    assert!(!back.contains("edited outside"), "undone: {back}");
    assert!(
        versions_texts(&ws, cx, &id).contains(&merged),
        "merged text in History after undo: {:?}",
        versions_texts(&ws, cx, &id)
    );
}

/// F2: a peer window still typing on the same note gets the merged
/// document installed (the save baseline is per library), so its next
/// save cannot write its pre-merge text over the merge.
#[gpui::test]
async fn a_typing_peer_window_gets_the_merge_instead_of_overwriting_it(cx: &mut TestAppContext) {
    let (a, cx) = open_with_text(cx, "# Parking\n\nFirst line.\n\nSecond line.\n");
    draw(cx, &a, (1360., 900.));
    let id = a
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    let path = a.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note's file")
    });
    let b = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b.update(cx, |w, window, cx| w.open(&id, window, cx))
        .expect("opened");
    cx.run_until_parked();
    // Typing in the first window mirrors into the second, unsaved there.
    type_more(&a, cx, "AAA", true);
    cx.run_until_parked();
    let _ = b.read_with(cx, |w, _| {
        assert!(w.unsaved, "the second window holds the edit")
    });
    let disk = std::fs::read_to_string(&path).expect("read");
    let outside = disk.replace("First line.", "First line, edited outside.");
    std::fs::write(&path, &outside).expect("written by another program");
    // The first window's save refuses and merges; the merge is installed
    // in the typing peer too.
    a.update(cx, |w, cx| assert!(w.flush(cx)));
    cx.run_until_parked();
    let shown = b
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the editor")
                .read(cx)
                .core
                .doc
                .plain_text()
        })
        .expect("peer editor");
    assert!(
        shown.contains("edited outside"),
        "peer shows the merge: {shown}"
    );
    // The peer's own save writes on top of the merge, edits intact.
    b.update(cx, |w, _window, cx| assert!(w.flush(cx)))
        .expect("flushed");
    let landed = std::fs::read_to_string(&path).expect("read");
    assert!(
        landed.contains("edited outside"),
        "merge survives peer save: {landed}"
    );
    assert!(landed.contains("AAA"), "{landed}");
}

/// When the merge cannot land (here the file is gone, so there is no disk
/// text to merge with; the stale-adopt race is covered at the store
/// level), the save keeps the save-failed path: the flush fails, the
/// dialog state is up, and discarding keeps the edits in History. The
/// exact third-write-between-read-and-lock interleave has no injection
/// point in the app, so the cannot-land return is what is driven here.
#[gpui::test]
fn a_save_that_cannot_merge_falls_back_to_the_save_failed_dialog(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst line.\n\nSecond line.\n");
    draw(cx, &ws, (1360., 900.));
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note's file")
    });
    type_more(&ws, cx, "AAA", false);
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    std::fs::remove_file(&path).expect("removed by another program");
    type_more(&ws, cx, "BBB", false);
    let saved = ws.update(cx, |w, cx| w.flush(cx));
    assert!(!saved, "nothing could be saved or merged");
    assert!(
        !path.exists(),
        "the file was not recreated by a failed save"
    );
    ws.read_with(cx, |w, _| {
        assert!(
            matches!(w.status, super::super::SaveStatus::Failed(_)),
            "the save-failed status: {:?}",
            w.status
        );
    });
    // Discarding (the dialog's other choice) keeps the edits in History.
    cx.update(|window, cx| ws.update(cx, |w, cx| w.resolve_save_failed(false, window, cx)));
    cx.run_until_parked();
    assert!(
        versions_texts(&ws, cx, &id)
            .iter()
            .any(|t| t.contains("AAABBB")),
        "discarded edits kept: {:?}",
        versions_texts(&ws, cx, &id)
    );
    ws.read_with(cx, |w, _| {
        assert!(
            matches!(w.confirm, Some(crate::app::Confirm::SaveFailed)),
            "the save-failed dialog is offered again (the file is gone)"
        );
    });
}
