//! Review of `docs/spec/note-move.md` as built: each test says what must hold, and fails where the
//! move or the rename does not keep it. `store::step` stops a move, or acts as another program.

use super::*;

/// Some file a person can see in `lib` (no dot folder) says `text`.
fn visible(lib: &Lib, text: &str) -> bool {
    seen(&lib.0).values().any(|t| t.contains(text))
}

/// Runs a move or rename that dies where `act` panics.
fn dies(act: impl FnMut(&str) + 'static, run: impl FnOnce()) {
    let _stop = Meanwhile::new(act);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err());
    OTHER_DISK.with(|o| o.set(false));
}

// Blocker: `let_go` compares the source only, never the copy it is about to make the only one.

/// To another disk, another program writes over, or deletes, the copy that just arrived, before the
/// originals are let go. The originals must stay: nothing else holds the words.
#[test]
fn originals_stay_when_the_copy_is_gone_before_they_are_let_go() {
    let mut lost = vec![];
    for removed in [false, true] {
        let (la, lb) = (Lib::new("gone-a"), Lib::new("gone-b"));
        put_file(&la, "甲.md", "only words\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        let target = lb.0.join("甲.md");
        let _meanwhile = Meanwhile::at("let go", move || {
            if removed {
                crate::vfs::remove_file(&target).unwrap();
            } else {
                crate::vfs::write(&target, "theirs\n").unwrap();
            }
        });
        let moved = over(&mut a, &mut b, &was, true);
        if !visible(&la, "only words") && !visible(&lb, "only words") {
            lost.push(format!("removed {removed}: {moved:?}"));
        }
    }
    assert_eq!(lost, Vec::<String>::new());
}

/// The same at the next start: the process died with the originals set aside, and the copy was
/// written over, or deleted, since. Recovery must not delete the originals.
#[test]
fn recovery_keeps_the_originals_when_the_copy_is_gone() {
    let mut lost = vec![];
    for removed in [false, true] {
        let (la, lb) = (Lib::new("later-a"), Lib::new("later-b"));
        put_file(&la, "甲.md", "only words\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        dies(
            |step| assert!(step != "compare", "stopped"),
            || drop(over(&mut a, &mut b, &was, true)),
        );
        drop((a, b));
        if removed {
            crate::vfs::remove_file(lb.0.join("甲.md")).unwrap();
        } else {
            crate::vfs::write(lb.0.join("甲.md"), "theirs\n").unwrap();
        }
        let (_a, _b) = (la.open(), lb.open());
        if !visible(&la, "only words") && !visible(&lb, "only words") {
            lost.push(format!("removed {removed}"));
        }
    }
    assert_eq!(lost, Vec::<String>::new());
}

/// The folders made over the copy cannot be put on disk: the originals stay.
#[cfg(unix)]
#[test]
fn originals_stay_when_the_folders_of_the_copy_cannot_be_flushed() {
    use std::os::unix::fs::PermissionsExt as _;
    let (la, lb) = (Lib::new("unflushed-a"), Lib::new("unflushed-b"));
    put_file(&la, "甲.md", "only words\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    let _ = b.list();
    let top = lb.0.clone();
    let _meanwhile = Meanwhile::at("let go", move || {
        // (written to, and its files read, but not opened itself)
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o300)).unwrap();
    });
    let _ = over(&mut a, &mut b, &was, true);
    std::fs::set_permissions(&lb.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(la.read("甲.md"), "only words\n");
}

/// The note went in, and before the move was finished another program wrote it anew there. It is not
/// taken for the note, and what the other folder says of it stays.
#[test]
fn a_note_changed_after_it_arrived_keeps_its_entry_there() {
    let mut wrong = vec![];
    for (other, at) in [(false, "left"), (true, "let go")] {
        let (la, lb) = (Lib::new("anew-a"), Lib::new("anew-b"));
        put_file(&la, "甲.md", "words\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        a.set_pinned(&was, true).unwrap();
        let _ = b.list();
        stopped_at(at, || drop(over(&mut a, &mut b, &was, other)));
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        put_file(&lb, "anew.tmp", "written anew\n");
        crate::vfs::rename(lb.0.join("anew.tmp"), lb.0.join("甲.md")).unwrap();
        let (mut a, mut b) = (la.open(), lb.open());
        let _ = a.list();
        let theirs = entry_at(&mut b, "甲.md");
        if !entry(&mut b, &theirs).unwrap().meta.pinned {
            wrong.push(format!("other disk {other}: its pin is gone"));
        }
        if lb.read("甲.md") != "written anew\n" || (other && la.read("甲.md") != "words\n") {
            wrong.push(format!("other disk {other}: words changed"));
        }
        // On one disk nothing says where the note went, so the record stays (second review). To
        // another disk the original is at its old place: the move did not happen.
        if records(&la).len() != usize::from(!other) {
            wrong.push(format!(
                "other disk {other}: records {}",
                records(&la).len()
            ));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// With no stop at all: another program makes a file at a renamed note's old name.
#[test]
fn a_new_file_at_a_renamed_notes_old_name_is_another_note() {
    let lib = Lib::new("reused-name");
    put_file(&lib, "Plan.md", "words\n");
    let mut s = lib.open();
    let id = entry_at(&mut s, "Plan.md");
    s.keep_version(&id, "earlier words\n", true, true);
    s.rename(&id, "Road").unwrap();
    put_file(&lib, "Plan.md", "a stranger\n");
    for _ in 0..2 {
        assert_eq!(entry_at(&mut s, "Road.md"), id);
        let stranger = entry_at(&mut s, "Plan.md");
        assert!(stranger != id && s.versions(&stranger).is_empty());
        assert_eq!(s.versions(&id).len(), 1);
        s = lib.open();
    }
}

// Records that wait, several of them, and the order they are finished in.

/// To another disk: another program types into the note after the copy, and the process dies with
/// the original set aside and not yet compared.
fn stopped_with_typed_words(la: &Lib, a: &mut Store, b: &mut Store, id: &str) {
    let source = la.0.join("甲.md");
    dies(
        move |step| match step {
            "let go" => assert!(append(&source, "typed meanwhile\n")),
            "compare" => panic!("stopped"),
            _ => {}
        },
        || drop(over(a, b, id, true)),
    );
}

/// The other folder is renamed, or its disk never comes back: the record waits for good. What was
/// set aside must not stay where no person looks.
#[test]
fn words_set_aside_are_found_when_the_other_folder_is_gone() {
    let (la, lb) = (Lib::new("gone-top-a"), Lib::new("gone-top-b"));
    put_file(&la, "甲.md", "first words\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    let _ = b.list();
    stopped_with_typed_words(&la, &mut a, &mut b, &was);
    drop((a, b));
    let away = lb.0.with_extension("away");
    crate::vfs::rename(&lb.0, &away).unwrap();
    let a = la.open();
    let back = la.0.join("甲.md").fs_exists() && la.read("甲.md").contains("typed meanwhile");
    let warnings = a.warnings.clone();
    drop(a);
    crate::vfs::rename(&away, &lb.0).unwrap();
    assert!(back, "hidden; said at the start: {warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("甲") && !w.contains(".delu")),
        "{warnings:?}"
    );
    // The record waited: with the folder back, both keep the words.
    let (mut a, mut b) = (la.open(), lb.open());
    let _ = (a.list(), b.list());
    assert!(la.read("甲.md").contains("typed meanwhile"));
    assert_eq!(lb.read("甲.md"), "first words\n");
    assert!(records(&la).is_empty());
}

/// A record waits for an unplugged disk, and meanwhile a new note is made at the old place. When
/// the disk is back, finishing the old move leaves the new note its History and links.
#[test]
fn a_record_that_waited_leaves_the_note_now_at_the_old_place_alone() {
    let (la, lb) = (Lib::new("waited-a"), Lib::new("waited-b"));
    put_file(&la, "甲.md", "words that moved\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    let _ = b.list();
    stopped_at("history", || drop(over(&mut a, &mut b, &was, true)));
    OTHER_DISK.with(|o| o.set(false));
    drop((a, b));
    let away = lb.0.with_extension("away");
    crate::vfs::rename(&lb.0, &away).unwrap();
    let mut a = la.open();
    put_file(&la, "甲.md", "a new note\n");
    put_file(&la, "新.md", "[new](甲.md)\n");
    let new = entry_at(&mut a, "甲.md");
    let _ = a.list();
    a.keep_version(&new, "the new note's earlier words\n", true, true);
    drop(a);
    crate::vfs::rename(&away, &lb.0).unwrap();
    let mut a = la.open();
    let new = entry_at(&mut a, "甲.md");
    let mut wrong = vec![];
    if a.versions(&new).is_empty() {
        wrong.push("lost its History".to_string());
    }
    if la.read("新.md") != "[new](甲.md)\n" {
        wrong.push(format!("the link to it became {:?}", la.read("新.md")));
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A folder's rename died while its links followed. Before it is finished, another running copy
/// renames that folder again. The links must still follow. (A move of it to another top folder is
/// left out: docs/spec/note-move.md.)
#[test]
fn a_rename_that_waits_is_finished_after_the_next_rename() {
    let lib = Lib::new("then");
    put_file(&lib, "日/甲.md", "words\n");
    put_file(&lib, "留.md", "[甲](日/甲.md)\n");
    let (mut a, mut a2) = (lib.open(), lib.open());
    let folder = entry_at(&mut a, "日");
    let _ = a2.list();
    stopped_at("relink", || drop(a.rename(&folder, "月")));
    drop(a);
    let now = entry_at(&mut a2, "月");
    a2.rename(&now, "火").unwrap();
    drop(a2);
    let _ = lib.open().list();
    assert_eq!(dead_links(&lib.0), Vec::<String>::new());
}

/// A move died before History and links followed. Before it is finished, a running copy on the
/// other folder renames the note there.
#[test]
fn a_move_that_waits_is_finished_after_the_note_is_renamed_there() {
    let (la, lb) = (Lib::new("renamed-there-a"), Lib::new("renamed-there-b"));
    put_file(&la, "甲.md", "words\n");
    put_file(&la, "留.md", "[甲](甲.md)\n");
    let (mut a, mut b, mut b2) = (la.open(), lb.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    a.keep_version(&was, "earlier words\n", true, true);
    let _ = (b.list(), b2.list());
    stopped_at("history", || drop(over(&mut a, &mut b, &was, false)));
    drop((a, b));
    let there = entry_at(&mut b2, "甲.md");
    b2.rename(&there, "丙").unwrap();
    drop(b2);
    let (_a, mut b) = (la.open(), lb.open());
    let now = entry_at(&mut b, "丙.md");
    let mut wrong = vec![];
    if b.versions(&now).is_empty() {
        wrong.push("the note has no History".to_string());
    }
    wrong.extend(dead_links(&la.0));
    assert_eq!(wrong, Vec::<String>::new());
}

// High: a new file at the old place makes recovery treat a move that happened as one that did not.

/// One disk: the note arrived, the process died, and a program that still had it open saved it again
/// at the old place. The moved note keeps its pin and History, and the link to it still opens it.
#[test]
fn a_new_file_at_the_old_place_does_not_undo_a_move_that_happened() {
    let mut wrong = vec![];
    for at in ["history", "relink", "done"] {
        let (la, lb) = (Lib::new("back-a"), Lib::new("back-b"));
        put_file(&la, "甲.md", "words of 甲\n");
        put_file(&la, "留.md", "[甲](甲.md)\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        a.keep_version(&was, "earlier words\n", true, true);
        a.set_pinned(&was, true).unwrap();
        let _ = b.list();
        stopped_at(at, || drop(over(&mut a, &mut b, &was, false)));
        drop((a, b));
        put_file(&la, "甲.md", "saved again\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let _ = a.list();
        let moved = entry_at(&mut b, "甲.md");
        let moved = entry(&mut b, &moved).unwrap();
        if !moved.meta.pinned {
            wrong.push(format!("{at}: the moved note lost its pin"));
        }
        if b.versions(&moved.id).is_empty() {
            wrong.push(format!("{at}: the moved note lost its History"));
        }
        let link = la.read("留.md");
        if link != format!("[甲]({})\n", written(&lb.0.join("甲.md"), &la.0)) {
            wrong.push(format!("{at}: the link now opens the other file: {link:?}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The same for a rename: the new file at the old name takes the pin and History, and the link goes
/// on leading to it.
#[test]
fn a_new_file_at_the_old_name_does_not_take_the_renamed_note() {
    let mut wrong = vec![];
    for at in ["order", "relink"] {
        let lib = Lib::new("old-name");
        put_file(&lib, "Plan.md", "words\n");
        put_file(&lib, "Out.md", "[plan](Plan.md)\n");
        let mut s = lib.open();
        let id = entry_at(&mut s, "Plan.md");
        s.keep_version(&id, "earlier words\n", true, true);
        s.set_pinned(&id, true).unwrap();
        stopped_at(at, || drop(s.rename(&id, "Road")));
        drop(s);
        put_file(&lib, "Plan.md", "a stranger\n");
        let mut s = lib.open();
        let road = entry_at(&mut s, "Road.md");
        let road = entry(&mut s, &road).unwrap();
        let plan = entry_at(&mut s, "Plan.md");
        let plan = entry(&mut s, &plan).unwrap();
        if !road.meta.pinned || s.versions(&road.id).is_empty() {
            wrong.push(format!(
                "{at}: renamed note pinned {}, versions {}",
                road.meta.pinned,
                s.versions(&road.id).len()
            ));
        }
        if plan.meta.pinned || !s.versions(&plan.id).is_empty() {
            wrong.push(format!(
                "{at}: stranger pinned {}, versions {}",
                plan.meta.pinned,
                s.versions(&plan.id).len()
            ));
        }
        if lib.read("Out.md") != "[plan](Road.md)\n" {
            wrong.push(format!("{at}: link {:?}", lib.read("Out.md")));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A rename died while its links followed, and another program then renamed the note again. The
/// recovery has nothing to move, and the note keeps its pin and History.
#[test]
fn a_note_renamed_again_after_a_stopped_rename_keeps_its_pin_and_history() {
    let mut wrong = vec![];
    for again in [false, true] {
        let lib = Lib::new("renamed-again");
        put_file(&lib, "Plan.md", "words\n");
        put_file(&lib, "Out.md", "[plan](Plan.md)\n");
        let mut s = lib.open();
        let id = entry_at(&mut s, "Plan.md");
        s.keep_version(&id, "earlier words\n", true, true);
        s.set_pinned(&id, true).unwrap();
        stopped_at("relink", || drop(s.rename(&id, "Road")));
        drop(s);
        let now = if again { "Street.md" } else { "Road.md" };
        if again {
            crate::vfs::rename(lib.0.join("Road.md"), lib.0.join(now)).unwrap();
        }
        let mut s = lib.open();
        let found = entry_at(&mut s, now);
        let found = entry(&mut s, &found).unwrap();
        if !found.meta.pinned || s.versions(&found.id).is_empty() {
            wrong.push(format!(
                "again {again}: pinned {}, versions {}",
                found.meta.pinned,
                s.versions(&found.id).len()
            ));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// A rename of letter case only, stopped while its links follow: the note keeps its pin and History,
/// and the link is followed.
#[cfg(target_os = "macos")]
#[test]
fn a_stopped_rename_of_letter_case_keeps_the_notes_pin_and_history() {
    let lib = Lib::new("case-only");
    put_file(&lib, "plan.md", "words\n");
    put_file(&lib, "Out.md", "[plan](plan.md)\n");
    let mut s = lib.open();
    let id = entry_at(&mut s, "plan.md");
    s.keep_version(&id, "earlier words\n", true, true);
    s.set_pinned(&id, true).unwrap();
    stopped_at("relink", || drop(s.rename(&id, "Plan")));
    drop(s);
    let mut s = lib.open();
    let now = entry_at(&mut s, "Plan.md");
    let now = entry(&mut s, &now).unwrap();
    assert!(now.meta.pinned, "pin: {now:?}");
    assert!(!s.versions(&now.id).is_empty(), "History");
    assert_eq!(lib.read("Out.md"), "[plan](Plan.md)\n");
}

/// The move died before anything arrived. Since then the note went elsewhere and another file took
/// the name the move had picked in the other folder. That file is not the note: it gets none of its
/// History, and no link is turned to it.
#[test]
fn a_stranger_at_the_target_is_not_the_note_when_the_source_is_gone() {
    let mut wrong = vec![];
    for other in [false, true] {
        let (la, lb) = (Lib::new("not-it-a"), Lib::new("not-it-b"));
        put_file(&la, "甲.md", "words of 甲\n");
        put_file(&la, "留.md", "[甲](甲.md)\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        a.keep_version(&was, "earlier words\n", true, true);
        let _ = b.list();
        stopped_at("arrive", || drop(over(&mut a, &mut b, &was, other)));
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        crate::vfs::create_dir_all(la.0.join("elsewhere")).unwrap();
        crate::vfs::rename(la.0.join("甲.md"), la.0.join("elsewhere/甲.md")).unwrap();
        put_file(&lb, "甲.md", "a stranger\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let _ = a.list();
        let theirs = entry_at(&mut b, "甲.md");
        if !b.versions(&theirs).is_empty() {
            wrong.push(format!("other disk {other}: the stranger has the History"));
        }
        let link = la.read("留.md");
        if link != "[甲](甲.md)\n" {
            wrong.push(format!("other disk {other}: the link became {link:?}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

// High: a version copied in part to the other disk counts as copied, and the original goes.

/// The process died while History was copied to another disk (`vfs::copy` is not one step): part of
/// a version is at the target. The whole version must still be there after the next start.
#[test]
fn a_history_copy_cut_short_is_copied_again() {
    let (la, lb) = (Lib::new("part-a"), Lib::new("part-b"));
    put_file(&la, "甲.md", "now\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    let whole = "words that only History holds, all of them\n";
    a.keep_version(&was, whole, true, true);
    let name = a.versions(&was)[0].name.clone();
    let _ = b.list();
    stopped_at("history", || drop(over(&mut a, &mut b, &was, true)));
    OTHER_DISK.with(|o| o.set(false));
    drop((a, b));
    let history = |lib: &Lib| lib.0.join(".delu/library/history").join(&was);
    let files: Vec<_> = crate::vfs::read_dir(history(&la))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    crate::vfs::create_dir_all(history(&lb)).unwrap();
    for file in &files {
        let bytes = crate::vfs::read(history(&la).join(file)).unwrap();
        crate::vfs::write(history(&lb).join(file), &bytes[..bytes.len() / 2]).unwrap();
    }
    let (_a, mut b) = (la.open(), lb.open());
    let id = entry_at(&mut b, "甲.md");
    assert_eq!(b.version_text(&id, &name).unwrap_or_default(), whole);
}

// Links.

/// A folder with a link that leads nowhere still moves to another disk, or says which file stops it.
#[cfg(unix)]
#[test]
fn a_folder_with_a_broken_link_moves_or_names_it() {
    let (la, lb) = (Lib::new("broken-a"), Lib::new("broken-b"));
    put_file(&la, "日/甲.md", "words\n");
    std::os::unix::fs::symlink("gone.pdf", la.0.join("日/old.pdf")).unwrap();
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "日");
    let _ = b.list();
    let moved = over(&mut a, &mut b, &was, true);
    assert_eq!(la.0.join("日/甲.md").fs_exists(), moved.is_err());
    if let Err(e) = moved {
        assert!(format!("{e:#}").contains("old.pdf"), "{e:#}");
    }
}

/// A note with a link that cannot be read is named: it is left with a dead link.
#[cfg(unix)]
#[test]
fn a_note_whose_links_cannot_be_read_is_named() {
    use std::os::unix::fs::PermissionsExt as _;
    let lib = Lib::new("no-read");
    put_file(&lib, "Plan.md", "words\n");
    put_file(&lib, "Out.md", "[plan](Plan.md)\n");
    let mut s = lib.open();
    let id = entry_at(&mut s, "Plan.md");
    let _ = s.take_warnings();
    let out = lib.0.join("Out.md");
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o000)).unwrap();
    s.rename(&id, "Road").unwrap();
    let said = s.take_warnings();
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(said.iter().any(|w| w.contains("Out.md")), "{said:?}");
}

// Coverage that was missing (these say whether it holds, not that it does not).

/// Names that differ only in letter case or Unicode form: both notes stay.
#[test]
fn a_move_beside_a_name_in_another_case_or_form_keeps_both() {
    for (ours, theirs) in [("plan.md", "Plan.md"), ("e\u{301}.md", "\u{e9}.md")] {
        for other in [false, true] {
            let (la, lb) = (Lib::new("names-a"), Lib::new("names-b"));
            put_file(&la, ours, "ours\n");
            put_file(&lb, theirs, "theirs\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let was = entry_at(&mut a, ours);
            let _ = b.list();
            let moved = over(&mut a, &mut b, &was, other);
            assert!(visible(&lb, "theirs"), "{ours} {other}: {moved:?}");
            assert!(
                visible(&la, "ours") || visible(&lb, "ours"),
                "{ours} {other}: {moved:?}"
            );
        }
    }
}

/// The move dies at any step, then the recovery dies at any step, twice in a row: the next start
/// still leaves the note once, with its History and no dead link.
#[test]
fn a_stop_during_the_recovery_loses_nothing() {
    for (other, folder) in [(false, false), (false, true), (true, false), (true, true)] {
        'moves: for n in 0.. {
            for m in 0.. {
                let case = format!("other disk {other}, folder {folder}, step {n} then {m}");
                let (la, lb) = (Lib::new("again-a"), Lib::new("again-b"));
                let rel = if folder { "日/甲.md" } else { "甲.md" };
                let up = if folder { "../" } else { "" };
                put_file(&la, rel, &format!("words of 甲\n\n[留]({up}留.md)\n"));
                put_file(&la, "留.md", &format!("[甲]({rel})\n"));
                let (mut a, mut b) = (la.open(), lb.open());
                let note = entry_at(&mut a, rel);
                a.keep_version(&note, "earlier words\n", true, true);
                let was = entry_at(&mut a, if folder { "日" } else { rel });
                let _ = b.list();
                let died = dies_at(n, || drop(over(&mut a, &mut b, &was, other)));
                OTHER_DISK.with(|o| o.set(false));
                if !died {
                    break 'moves;
                }
                drop((a, b));
                let again = dies_at(m, || drop(la.open()));
                let _ = dies_at(m, || drop(la.open()));
                let (mut a, mut b) = (la.open(), lb.open());
                let (_, _) = (a.list(), b.list());
                let copies = seen(&la.0)
                    .values()
                    .chain(seen(&lb.0).values())
                    .filter(|t| t.contains("words of 甲"))
                    .count();
                assert_eq!(copies, 1, "{case}");
                let went = lb.0.join(rel).fs_exists();
                let store = if went { &mut b } else { &mut a };
                let note = entry_at(store, rel);
                assert!(!store.versions(&note).is_empty(), "{case}: History");
                assert_eq!(dead_links(&la.0), Vec::<String>::new(), "{case}");
                assert_eq!(dead_links(&lb.0), Vec::<String>::new(), "{case}");
                if !again {
                    break;
                }
            }
        }
    }
}

// Recovery that would do too much.

/// A rename still running holds its record: another copy that opens the folder leaves it alone.
#[test]
fn a_rename_still_running_is_left_to_finish() {
    let lib = Lib::new("running");
    put_file(&lib, "甲.md", "words\n");
    put_file(&lib, "留.md", "[甲](甲.md)\n");
    let mut s = lib.open();
    let id = entry_at(&mut s, "甲.md");
    let looked = std::rc::Rc::new(std::cell::Cell::new(false));
    let (root, saw) = (lib.0.clone(), looked.clone());
    let meanwhile = Meanwhile::at("relink", move || {
        let mut other = Store::open_at(root.clone()).unwrap();
        assert_eq!(other.take_warnings(), Vec::<String>::new());
        assert_eq!(
            std::fs::read_dir(root.join(".delu/renames"))
                .unwrap()
                .count(),
            1
        );
        saw.set(true);
    });
    s.rename(&id, "乙").unwrap();
    drop(meanwhile);
    assert!(looked.get());
    assert_eq!(lib.read("留.md"), "[甲](乙.md)\n");
}

/// A stop anywhere in a move to another depth: a moved page whose links were already followed is not
/// followed again, which would turn them from where it no longer is.
#[test]
fn a_followed_page_is_not_followed_again() {
    for across in [false, true] {
        for n in 0.. {
            let case = format!("across {across}, step {n}");
            let (la, lb) = (Lib::new("twice-a"), Lib::new("twice-b"));
            put_file(&la, "内/页.md", "[留](../留.md)\n");
            put_file(&la, "留.md", "[页](内/页.md)\n");
            put_file(&la, "外/深/底.md", "words\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let was = entry_at(&mut a, "内/页.md");
            let deep = entry_at(&mut a, "外/深");
            let _ = b.list();
            let died = dies_at(n, || {
                if across {
                    drop(over(&mut a, &mut b, &was, false));
                } else {
                    drop(a.set_parent(&was, Some(&deep)));
                }
            });
            drop((a, b));
            let (mut a, mut b) = (la.open(), lb.open());
            let _ = (a.list(), b.list());
            assert_eq!(dead_links(&la.0), Vec::<String>::new(), "{case}");
            assert_eq!(dead_links(&lb.0), Vec::<String>::new(), "{case}");
            if !died {
                break;
            }
        }
    }
}

// Beta 5's record, finished by this build.

/// What beta 5 left when it died (its one file, without what this build added, at its own steps),
/// with each original still there or already deleted: no word is lost and the start is clean.
#[test]
fn a_move_record_beta_5_left_is_finished_without_losing_a_note() {
    let mut wrong = vec![];
    for (other, step, gone) in [
        (false, "carried", 0),
        (false, "arrived", 0),
        (true, "arrived", 0),
        (true, "leaving", 1),
        (true, "leaving", 2),
    ] {
        let case = format!("other disk {other}, step {step}, originals deleted {gone}");
        let (la, lb) = (Lib::new("beta-a"), Lib::new("beta-b"));
        put_file(&la, "日/甲.md", "words of 甲\n");
        put_file(&la, "日/乙.md", "words of 乙\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let folder = entry_at(&mut a, "日");
        let _ = b.list();
        // Beta 5 let the originals go last; here that is the step `let go`.
        let at = if other { "let go" } else { "history" };
        stopped_at(at, || drop(over(&mut a, &mut b, &folder, other)));
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        let dir = la.0.join(".delu/moves");
        let at = crate::vfs::read_dir(&dir)
            .unwrap()
            .flatten()
            .next()
            .unwrap()
            .path();
        let mut record: serde_json::Value =
            serde_json::from_slice(&crate::vfs::read(&at).unwrap()).unwrap();
        let fields = record.as_object_mut().unwrap();
        for added in ["moves", "sums", "pages", "back"] {
            fields.remove(added);
        }
        fields.insert("step".into(), step.into());
        crate::vfs::write(
            la.0.join(".delu/move-journal.json"),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        crate::vfs::remove_file(&at).unwrap();
        for name in ["日/甲.md", "日/乙.md"].iter().take(gone) {
            crate::vfs::remove_file(la.0.join(name)).unwrap();
        }
        let (mut a, mut b) = (la.open(), lb.open());
        let _ = (a.list(), b.list());
        for name in ["words of 甲", "words of 乙"] {
            if !visible(&la, name) && !visible(&lb, name) {
                wrong.push(format!("{case}: {name} lost"));
            }
        }
        if la.0.join(".delu/move-journal.json").fs_exists() {
            wrong.push(format!("{case}: record left"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}
