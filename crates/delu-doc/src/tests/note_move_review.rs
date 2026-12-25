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

// Blocker: the next move writes its journal over one that is still to be finished.

/// Another program typed into the note after it was copied, and the move died with the original set
/// aside. A second window, open since before, then moves another note. The typed words must still
/// come back where a person finds them. (The disk is there the whole time.)
#[test]
fn a_second_window_does_not_forget_an_unfinished_move() {
    let (la, lb, lc) = (Lib::new("two-a"), Lib::new("two-b"), Lib::new("two-c"));
    put_file(&la, "甲.md", "first words\n");
    put_file(&la, "乙.md", "second\n");
    let (mut a, mut b, mut c) = (la.open(), lb.open(), lc.open());
    let mut second_window = la.open();
    let was = entry_at(&mut a, "甲.md");
    let second = entry_at(&mut second_window, "乙.md");
    let _ = b.list();
    stopped_with_typed_words(&la, &mut a, &mut b, &was);
    drop((a, b));
    over(&mut second_window, &mut c, &second, false).unwrap();
    drop(second_window);
    let (_a, _b) = (la.open(), lb.open());
    assert!(visible(&la, "typed meanwhile") || visible(&lb, "typed meanwhile"));
}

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

/// Beta 5 cannot read this build's record, but writes its own to the same file at its next move
/// (`write_journal`) and then removes it. An unfinished record must not be where it does that.
#[test]
fn an_unfinished_move_record_is_out_of_beta_5s_way() {
    let (la, lb) = (Lib::new("path-a"), Lib::new("path-b"));
    put_file(&la, "甲.md", "first words\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    let _ = b.list();
    stopped_with_typed_words(&la, &mut a, &mut b, &was);
    assert!(!la.0.join(".delu/move-journal.json").fs_exists());
}

/// The same for the rename record: a second window, open since before, renames another note, and the
/// links of the rename that died are never followed.
#[test]
fn a_later_rename_does_not_forget_an_unfinished_one() {
    let lib = Lib::new("two-rename");
    put_file(&lib, "Plan.md", "words\n");
    put_file(&lib, "Out.md", "[plan](Plan.md)\n");
    put_file(&lib, "Else.md", "else\n");
    put_file(&lib, "Ref.md", "[else](Else.md)\n");
    let (mut s, mut other) = (lib.open(), lib.open());
    let plan = entry_at(&mut s, "Plan.md");
    let else_ = entry_at(&mut other, "Else.md");
    stopped_at("relink", || drop(s.rename(&plan, "Road")));
    drop(s);
    other.rename(&else_, "More").unwrap();
    drop(other);
    let _ = lib.open().list();
    assert_eq!(dead_links(&lib.0), Vec::<String>::new());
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

/// A rename changes the link and not one other byte, however the link and the file are written.
#[test]
fn a_rename_changes_links_and_no_other_byte() {
    let mut wrong = vec![];
    for page in [
        "[a](to.md \"title\")\n",
        "[a](<to.md>)\n",
        "[a][r]\n\n[r]: to.md\n",
        "[a](./to.md) [b](to.md#h)\n",
        "`[a](to.md)` [b](to.md)\n",
        "```\n[a](to.md)\n```\n\n[b](to.md)\n",
        "| x |\n|---|\n| [a](to.md) |\n",
        "Title\r\n\r\n[a](to.md)\r\nlast  \r\nline\r\n",
        "\u{feff}# T\n\n[a](to.md)\n",
        "*  item\n*  [a](to.md)\n\n\n\nx_y\t\n",
        "- [ ] [a](to.md)\n\n> q [b](to.md)",
        "note[^1]\n\n[^1]: [a](to.md)\n",
        "Some _em_ and __strong__ words\nwrapped over\nthree lines [a](to.md) &copy; &amp; more.\n",
        "+ one\n+ [a](to.md)\n\n1) two [a](to.md)\n",
        "Setext\n===\n\n<!-- kept --> [a](to.md)  \nbreak\\\nagain ~~x~~ <br> end\n",
        "[b](Other.md \"words the person typed\") beside [a](to.md)\n",
        "> [!note] Head\n> [a](to.md)\n\n$$\nx_1\n$$\n",
    ] {
        let lib = Lib::new("bytes");
        put_file(&lib, "to.md", "words\n");
        put_file(&lib, "page.md", page);
        let mut s = lib.open();
        let id = entry_at(&mut s, "to.md");
        s.rename(&id, "moved").unwrap();
        // What a code span or block says is not a link.
        let want = page
            .replace("to.md", "moved.md")
            .replace("`[a](moved.md)`", "`[a](to.md)`")
            .replace("```\n[a](moved.md)", "```\n[a](to.md)");
        let got = lib.read("page.md");
        if got != want {
            wrong.push(format!("{page:?} became {got:?}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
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
