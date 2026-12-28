//! Saves of one file in order, whichever window or thread makes them (`Store::save_writer`,
//! `Store::adopt_saved`): a save never puts older text over what is already on disk, and a save
//! that landed late never brings back an older baseline.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::{Store, Superseded};
use std::path::PathBuf;

fn open_note(name: &str) -> (PathBuf, Store, String, Document) {
    let dir = delu_doc::test_dir::test_dir(&format!("delu-save-order-{name}"));
    std::fs::write(dir.join("Note.md"), "AAA\n").expect("note");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let id = s
        .list()
        .into_iter()
        .find(|e| e.meta.markdown && e.meta.folder.is_none())
        .expect("a note")
        .id;
    let doc = s.load_for_edit(&id, false).expect("load");
    (dir, s, id, doc)
}

/// `doc` with `text` typed at the end of its last paragraph.
fn typed(doc: &Document, text: &str) -> Document {
    let i = doc
        .blocks
        .iter()
        .rposition(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
        .expect("a paragraph");
    let n = doc.blocks[i].text.len();
    let mut core = Core::new(doc.clone());
    let at = core.doc.blocks[i].id;
    core.sel = Selection::caret(Pos::new(at, n));
    core.insert_text(text);
    core.doc.clone()
}

fn on_disk(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("Note.md")).expect("read")
}

/// Two windows on one file: a background save holding older text is overtaken by a newer save (another
/// window's, from the window's thread) before it writes. It must not put its text over the newer one.
#[test]
fn a_background_save_overtaken_by_a_newer_one_does_not_write() {
    let (dir, mut s, id, doc) = open_note("overtaken");
    let older = typed(&doc, "1");
    let newer = typed(&doc, "12");
    let mut job = s.save_writer(&id);
    s.save_editor(&id, &newer).expect("the newer save");
    assert!(on_disk(&dir).contains("AAA12"));
    let _ = job.save_editor_naming_later(&id, &older);
    assert!(
        on_disk(&dir).contains("AAA12"),
        "the older text came back: {:?}",
        on_disk(&dir)
    );
    drop(job);
}

/// The background save wrote first: the window's own newer save lands before
/// it (`adopt_saved`, as `flush` settles it), and the late landing never
/// brings back an older baseline. The newer save reads the disk the
/// background save wrote (F3): the gate holds that text verbatim, so the
/// library's own write is not taken for a change outside this editor.
#[test]
fn a_save_that_lands_late_keeps_the_newer_baseline() {
    let (dir, mut s, id, doc) = open_note("late");
    let older = typed(&doc, "1");
    let newer = typed(&doc, "12");
    let mut job = s.save_writer(&id);
    let n = s.writes();
    job.save_editor_naming_later(&id, &older).expect("the job");
    s.save_editor(&id, &newer).expect("the newer save");
    assert!(on_disk(&dir).contains("AAA12"));
    s.adopt_saved(n, &id, job);
    assert!(
        matches!(s.refresh_external(&id), Ok(None)),
        "the library's own save was taken for an outside edit"
    );
}

/// What a background save put in the `title:` key is Delu's, until the rename has followed: a later
/// title that the file name can hold takes the key out again.
#[test]
fn the_title_key_a_background_save_wrote_is_still_delus() {
    let (dir, mut s, id, doc) = open_note("titled");
    let mut long = doc.clone();
    long.title.text = "Fruit: Salad".to_string();
    let mut job = s.save_writer(&id);
    let n = s.writes();
    job.save_editor_naming_later(&id, &long).expect("the job");
    assert!(on_disk(&dir).contains("title:"), "{:?}", on_disk(&dir));
    s.adopt_saved(n, &id, job);
    let mut short = doc.clone();
    short.title.text = "Fruit".to_string();
    s.save_editor_naming_later(&id, &short)
        .expect("the next save");
    let text = on_disk(&dir);
    assert!(
        !text.contains("Fruit: Salad"),
        "the key Delu wrote stayed after the title moved on: {text:?}"
    );
}

/// C04-17: the overtaken save runs on its own thread, as the window's background writer does. It
/// reports `Superseded` and the newer bytes stay.
#[test]
fn an_overtaken_save_on_another_thread_is_superseded() {
    let (dir, mut s, id, doc) = open_note("threads");
    let older = typed(&doc, "1");
    let newer = typed(&doc, "12");
    let mut job = s.save_writer(&id);
    s.save_editor(&id, &newer).expect("the newer save");
    let after = on_disk(&dir);
    let job_id = id.clone();
    let superseded = std::thread::spawn(move || {
        let r = job.save_editor_naming_later(&job_id, &older);
        r.is_err_and(|e| e.downcast_ref::<Superseded>().is_some())
    })
    .join()
    .expect("the writer's thread");
    assert!(superseded, "the overtaken save says so");
    assert_eq!(on_disk(&dir), after, "the newer bytes stay");
}

/// C04-17: the same order for a DocxXML page, whose save also checks the file against what was loaded.
#[test]
fn an_overtaken_docxml_save_does_not_write() {
    let dir = delu_doc::test_dir::test_dir("delu-save-order-docxml");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let mut page = Document::default();
    page.title.text = "Page".to_string();
    page.blocks = vec![delu_doc::model::Block::text("AAA")];
    let id = s.create_from(&page).expect("a page");
    let doc = s.load_for_edit(&id, false).expect("load");
    // Where the page's file is now (a save may rename it after its title).
    let file_of = |s: &mut Store| {
        let rel = s
            .list()
            .into_iter()
            .find(|e| e.id == id)
            .expect("listed")
            .meta
            .rel;
        dir.join(rel)
    };
    let older = typed(&doc, "1");
    let newer = typed(&doc, "12");
    let mut job = s.save_writer(&id);
    s.save_editor(&id, &newer).expect("the newer save");
    let file = file_of(&mut s);
    let after = std::fs::read_to_string(&file).expect("read");
    assert!(after.contains("AAA12"), "{after:?}");
    let r = job.save_editor_naming_later(&id, &older);
    assert!(
        r.is_err_and(|e| e.downcast_ref::<Superseded>().is_some()),
        "superseded"
    );
    assert_eq!(std::fs::read_to_string(&file).expect("read"), after);
    drop(job);
}

/// Another writer (a device that syncs, git, an editor beside Delupad) replaces what this library
/// wrote, the open editor takes that in, and then the first text is put back, byte for byte. That
/// is a change like any other: a save of what the editor holds must not write over it.
#[test]
fn our_own_older_text_put_back_from_outside_is_not_written_over() {
    let (dir, mut s, id, doc) = open_note("put-back");
    s.save_editor(&id, &typed(&doc, " ours")).expect("our save");
    let ours = on_disk(&dir);
    std::fs::write(dir.join("Note.md"), "AAA theirs\n").expect("another writer");
    let shown = s
        .refresh_external(&id)
        .expect("read")
        .expect("the editor takes it in");
    std::fs::write(dir.join("Note.md"), &ours).expect("put back");
    let saved = s.save_editor(&id, &shown);
    assert_eq!(on_disk(&dir), ours, "the text put back was written over");
    assert!(
        saved.is_err_and(|e| e.is::<delu_doc::store::ChangedOnDisk>()),
        "the save is refused, for the merge"
    );
}

/// A note whose own saved text was put back from outside after the editor had taken in another:
/// the note's folder, the store, its id, what the editor shows and the text put back.
fn put_back(name: &str) -> (PathBuf, Store, String, Document, String) {
    let (dir, mut s, id, doc) = open_note(name);
    s.save_editor(&id, &typed(&doc, " ours")).expect("our save");
    let ours = on_disk(&dir);
    std::fs::write(dir.join("Note.md"), "AAA theirs\n").expect("another writer");
    let shown = s
        .refresh_external(&id)
        .expect("read")
        .expect("the editor takes it in");
    std::fs::write(dir.join("Note.md"), &ours).expect("put back");
    (dir, s, id, shown, ours)
}

#[test]
fn a_word_typed_after_our_text_was_put_back_does_not_write_over_it() {
    let (dir, mut s, id, shown, ours) = put_back("put-back-typed");
    let saved = s.save_editor(&id, &typed(&shown, " more"));
    assert_eq!(on_disk(&dir), ours, "the text put back was written over");
    assert!(saved.is_err_and(|e| e.is::<delu_doc::store::ChangedOnDisk>()));
}

#[test]
fn a_background_save_does_not_write_over_our_text_put_back() {
    let (dir, s, id, shown, ours) = put_back("put-back-background");
    let mut job = s.save_writer(&id);
    let saved = job.save_editor_naming_later(&id, &shown);
    assert_eq!(on_disk(&dir), ours, "the text put back was written over");
    assert!(saved.is_err_and(|e| e.is::<delu_doc::store::ChangedOnDisk>()));
    drop(job);
    let mut job = s.save_writer(&id);
    let title = shown.title.text.clone();
    let saved = job.save_editor_titled(&id, &typed(&shown, " more"), &title, true);
    assert_eq!(on_disk(&dir), ours, "the text put back was written over");
    assert!(saved.is_err_and(|e| e.is::<delu_doc::store::ChangedOnDisk>()));
}

#[test]
fn the_id_line_does_not_make_our_text_put_back_the_editors_own() {
    let (dir, mut s, id, shown, _) = put_back("put-back-id");
    assert!(
        s.set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
            .expect("id line")
    );
    let saved = s.save_editor(&id, &shown);
    assert!(on_disk(&dir).contains("AAA ours"), "{:?}", on_disk(&dir));
    assert!(saved.is_err_and(|e| e.is::<delu_doc::store::ChangedOnDisk>()));
}

#[test]
fn a_merge_that_took_the_other_text_whole_forgets_our_older_save() {
    let (dir, mut s, id, doc) = open_note("put-back-merge");
    s.save_editor(&id, &typed(&doc, " ours")).expect("our save");
    let ours = on_disk(&dir);
    let theirs = "AAA theirs\n";
    std::fs::write(dir.join("Note.md"), theirs).expect("another writer");
    s.adopt_merged(&id, theirs, theirs).expect("merged");
    let shown = s.load(&id).expect("load");
    std::fs::write(dir.join("Note.md"), &ours).expect("put back");
    let saved = s.save_editor(&id, &shown);
    assert_eq!(on_disk(&dir), ours, "the text put back was written over");
    assert!(saved.is_err_and(|e| e.is::<delu_doc::store::ChangedOnDisk>()));
}
