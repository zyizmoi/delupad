//! Last review of the note move (docs/spec/note-move.md). Each test says what must hold.

use super::*;

/// The text of every version History shows for the note at `rel` of `lib`.
fn history(lib: &Lib, rel: &str) -> Vec<String> {
    let mut s = lib.open();
    let id = entry_at(&mut s, rel);
    kept(&s, &id)
}

fn has(versions: &[String], text: &str) -> bool {
    versions.iter().any(|t| t.contains(text))
}

/// Two libraries, `甲.md` in the first with a version kept; its move is stopped before `step`.
fn stopped_move(name: &str, step: &'static str, other: bool) -> (Lib, Lib, String) {
    let (la, lb) = (
        Lib::new(&format!("{name}-a")),
        Lib::new(&format!("{name}-b")),
    );
    put_file(&la, "甲.md", "words\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    a.keep_version(&was, "earlier words\n", true, true);
    let _ = b.list();
    stopped_at(step, || drop(over(&mut a, &mut b, &was, other)));
    OTHER_DISK.with(|o| o.set(false));
    (la, lb, was)
}

/// The move died with History already over. The person drags the note back: its History must come.
#[test]
fn dragged_back_after_history_went_over() {
    let (la, lb, _) = stopped_move("back-late", "leave", false);
    crate::vfs::rename(lb.0.join("甲.md"), la.0.join("甲.md")).unwrap();
    let a = la.open();
    let warned = a.warnings.clone();
    drop(a);
    let _ = lb.open().list();
    let _ = la.open();
    let got = history(&la, "甲.md");
    assert!(
        has(&got, "earlier words"),
        "History at the note: {got:?}; records {}; said {warned:?}",
        records(&la).len()
    );
}

/// The move died after `left`. The note is renamed in the other folder and a new page takes its
/// old name there. The History is the renamed note's.
#[test]
fn a_new_page_at_the_name_after_left_does_not_take_the_history() {
    let (la, lb, _) = stopped_move("left-stranger", "history", false);
    crate::vfs::rename(lb.0.join("甲.md"), lb.0.join("乙.md")).unwrap();
    put_file(&lb, "甲.md", "another page\n");
    let _ = la.open();
    let _ = lb.open().list();
    let (note, stranger) = (history(&lb, "乙.md"), history(&lb, "甲.md"));
    assert!(
        has(&note, "earlier words") && !has(&stranger, "earlier words"),
        "note {note:?}; stranger {stranger:?}"
    );
}

/// The same record left waiting (the note was taken out of both folders, so nothing can be told).
/// A page made at that name later is not the note.
#[test]
fn a_page_made_long_after_a_record_that_waits_does_not_take_the_history() {
    let (la, lb, was) = stopped_move("left-later", "history", false);
    crate::vfs::rename(
        lb.0.join("甲.md"),
        la.0.parent().unwrap().join("elsewhere.md"),
    )
    .unwrap();
    let _ = la.open();
    let _ = lb.open().list();
    assert_eq!(records(&la).len(), 1, "the record waits");
    put_file(&lb, "甲.md", "a page made weeks later\n");
    let _ = lb.open().list();
    let _ = la.open();
    let got = history(&lb, "甲.md");
    assert!(
        !has(&got, "earlier words"),
        "the new page shows {got:?}; still kept at the source: {:?}",
        la.open().versions(&was).len()
    );
}

/// To another disk, the move died with the original deleted and `left` not yet written. Another
/// program makes a file at the old name. The History is the moved note's.
#[test]
fn a_new_file_at_the_old_place_before_left_does_not_keep_the_history() {
    let (la, lb, _) = stopped_move("unleft", "left", true);
    put_file(&la, "甲.md", "another program's file\n");
    let _ = la.open();
    let _ = lb.open().list();
    let (note, stranger) = (history(&lb, "甲.md"), history(&la, "甲.md"));
    assert!(
        has(&note, "earlier words") && !has(&stranger, "earlier words"),
        "note {note:?}; stranger {stranger:?}"
    );
}

/// The other folder holds an id for a note whose file is away for a moment (renamed there first, so
/// the id comes from the old name). A note of that old name moved in must not take the id.
#[test]
fn a_note_moved_in_does_not_take_an_id_of_a_note_that_is_away() {
    let (la, lb) = (Lib::new("away-id-a"), Lib::new("away-id-b"));
    put_file(&la, "甲.md", "from a\n");
    put_file(&lb, "甲.md", "from b\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    let theirs = entry_at(&mut b, "甲.md");
    b.keep_version(&theirs, "b earlier words\n", true, true);
    b.rename(&theirs, "乙").unwrap();
    let _ = b.list();
    drop(b);
    let aside = lb.0.parent().unwrap().join("aside.md");
    crate::vfs::rename(lb.0.join("乙.md"), &aside).unwrap();
    let mut b = lb.open();
    let _ = b.list();
    over(&mut a, &mut b, &was, false).unwrap();
    drop((a, b));
    crate::vfs::rename(&aside, lb.0.join("乙.md")).unwrap();
    let (back, moved) = (history(&lb, "乙.md"), history(&lb, "甲.md"));
    assert!(
        has(&back, "b earlier words") && !has(&moved, "b earlier words"),
        "the note that was away {back:?}; the one moved in {moved:?}"
    );
}
