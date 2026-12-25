//! Second review of the move and rename (docs/spec/note-move.md): the ways round the fixes of the
//! first one. Each test says what must hold, and fails where it does not.

use super::*;

/// Some file a person can see in `lib` (no dot folder) says `text`.
fn visible(lib: &Lib, text: &str) -> bool {
    seen(&lib.0).values().any(|t| t.contains(text))
}

/// What History shows for the note at `rel` of `lib`.
fn history_of(lib: &Lib, rel: &str) -> usize {
    let mut s = lib.open();
    let id = entry_at(&mut s, rel);
    s.versions(&id).len()
}

// High. `release` reads the copy, then flushes its folders, then deletes the original: the flush,
// the slowest of the three, lies between the proof and the delete.

/// Another program deletes, or writes over, the copy while its folders are being flushed. The
/// original must stay: nothing else holds the words.
#[cfg(unix)]
#[test]
fn a_copy_gone_while_its_folders_are_flushed_keeps_the_original() {
    let mut lost = vec![];
    for removed in [false, true] {
        let (la, lb) = (Lib::new("flushing-a"), Lib::new("flushing-b"));
        put_file(&la, "甲.md", "only words\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        let target = lb.0.join("甲.md");
        let _meanwhile = Meanwhile::at("flushed", move || {
            if removed {
                crate::vfs::remove_file(&target).unwrap();
            } else {
                crate::vfs::write(&target, "theirs\n").unwrap();
            }
        });
        let moved = over(&mut a, &mut b, &was, true);
        OTHER_DISK.with(|o| o.set(false));
        if !visible(&la, "only words") && !visible(&lb, "only words") {
            lost.push(format!("removed {removed}: {moved:?}"));
        }
    }
    assert_eq!(lost, Vec::<String>::new());
}

// High. A new file at a renamed note's old name still takes its id when the renamed note's file
// is not there at that moment: the ids "taken" are counted after those entries are left out.

/// A note is renamed. Its file is then away for a moment (a sync tool, a drive, a folder moved
/// out and back) while another program makes a file at the old name. That file must not get
/// the note's id, and the note, when it is back, keeps its pin and History.
#[test]
fn a_new_file_while_the_renamed_note_is_away_gets_its_own_id() {
    let (la, aside) = (Lib::new("away-a"), Lib::new("away-b"));
    put_file(&la, "a.md", "the note\n");
    let mut a = la.open();
    let was = entry_at(&mut a, "a.md");
    a.keep_version(&was, "earlier words\n", true, true);
    a.set_pinned(&was, true).unwrap();
    a.rename(&was, "b").unwrap();
    let _ = a.list();
    drop(a);
    crate::vfs::create_dir_all(&aside.0).unwrap();
    crate::vfs::rename(la.0.join("b.md"), aside.0.join("b.md")).unwrap();
    put_file(&la, "a.md", "another program's file\n");
    // Opened afresh at each look (the test-only check of the held index trips here otherwise).
    let mut wrong = vec![];
    if entry_at(&mut la.open(), "a.md") == was {
        wrong.push("the new file took the renamed note's id");
    }
    crate::vfs::rename(aside.0.join("b.md"), la.0.join("b.md")).unwrap();
    let mut a = la.open();
    let note = entry_at(&mut a, "b.md");
    if a.versions(&note).is_empty() {
        wrong.push("the renamed note lost its History");
    }
    if !entry(&mut a, &note).unwrap().meta.pinned {
        wrong.push("the renamed note lost its pin");
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

// High (the first review's H7, partly). A record finds the note in the other folder only where
// that folder's index lists it or where it was going: a note renamed there outside the app is at
// neither, the record is removed, and the History stays behind with no note.

/// The same, and the person then deletes that unknown file and empties Trash: the note's History
/// is not that file's, and stays.
#[test]
fn emptying_trash_after_a_new_file_at_an_old_name_keeps_the_notes_history() {
    let (la, aside) = (Lib::new("emptied-a"), Lib::new("emptied-b"));
    put_file(&la, "a.md", "the note\n");
    let mut a = la.open();
    let was = entry_at(&mut a, "a.md");
    a.keep_version(&was, "earlier words\n", true, true);
    a.rename(&was, "b").unwrap();
    let _ = a.list();
    drop(a);
    crate::vfs::create_dir_all(&aside.0).unwrap();
    crate::vfs::rename(la.0.join("b.md"), aside.0.join("b.md")).unwrap();
    put_file(&la, "a.md", "another program's file\n");
    // The test-only check of the held index trips on a shared id, which is not what is asked.
    crate::store::NO_HELD_CHECK.set(true);
    let mut a = la.open();
    let unknown = entry_at(&mut a, "a.md");
    a.delete(&unknown, None).unwrap();
    a.purge(&unknown).unwrap();
    drop(a);
    crate::vfs::rename(aside.0.join("b.md"), la.0.join("b.md")).unwrap();
    let mut a = la.open();
    let note = entry_at(&mut a, "b.md");
    assert!(!a.versions(&note).is_empty(), "the note lost its History");
}

/// The move died with the files over and History still to follow. The note is then renamed in the
/// other folder by the file manager (or on another computer). Its History must reach it.
#[test]
fn a_move_finished_after_a_rename_outside_the_app_keeps_its_history() {
    let mut lost = vec![];
    for other in [false, true] {
        let (la, lb) = (Lib::new("outside-rename-a"), Lib::new("outside-rename-b"));
        put_file(&la, "甲.md", "words\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        a.keep_version(&was, "earlier words\n", true, true);
        let _ = b.list();
        stopped_at("history", || drop(over(&mut a, &mut b, &was, other)));
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        crate::vfs::rename(lb.0.join("甲.md"), lb.0.join("丙.md")).unwrap();
        let _a = la.open();
        let _ = lb.open().list();
        let _a = la.open();
        if history_of(&lb, "丙.md") == 0 {
            lost.push(format!(
                "other disk {other}, records left {}",
                records(&la).len()
            ));
        }
    }
    assert_eq!(lost, Vec::<String>::new());
}

// High, the same cause: the record finds no file that is the note and the source is gone, so it
// stays, with the History.

/// On one disk, the move died after the file arrived and before the record said so. Another
/// program (or Delupad in another window) then saves the note there, by writing a new file over
/// it. A stranger saved at that name with the original gone looks just the same, so nothing says
/// the file is the note: nothing is deleted or moved on a guess, the record stays, and the person
/// is told once where the earlier versions are.
#[test]
fn a_note_saved_anew_after_it_arrived_keeps_its_history() {
    let (la, lb) = (Lib::new("saved-anew-a"), Lib::new("saved-anew-b"));
    put_file(&la, "甲.md", "words\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    a.keep_version(&was, "earlier words\n", true, true);
    let _ = b.list();
    stopped_at("left", || drop(over(&mut a, &mut b, &was, false)));
    drop((a, b));
    put_file(&lb, "甲.swap", "words\nand more\n");
    crate::vfs::rename(lb.0.join("甲.swap"), lb.0.join("甲.md")).unwrap();
    let told = |s: &Store| {
        let says = |w: &&String| w.contains("cannot tell") || w.contains("无法确定");
        s.warnings.iter().filter(says).count()
    };
    let a = la.open();
    assert_eq!(told(&a), 1, "{:?}", a.warnings);
    assert!(!a.versions(&was).is_empty(), "the versions are gone");
    drop(a);
    let _ = lb.open().list();
    let a = la.open();
    assert_eq!(told(&a), 0, "told again: {:?}", a.warnings);
    assert!(!a.versions(&was).is_empty(), "the versions are gone");
    assert_eq!(lb.read("甲.md"), "words\nand more\n");
    assert_eq!(records(&la).len(), 1, "the record is kept");
}

// High. The right file refused: the note is back at its old place, the very file the record
// marked, and it is taken for a stranger, so its History is carried to the other folder.

/// The move died with the files over. The person drags the note back in the file manager before
/// the next start. Its History stays with it.
#[test]
fn a_note_dragged_back_before_the_next_start_keeps_its_history() {
    let (la, lb) = (Lib::new("dragged-a"), Lib::new("dragged-b"));
    put_file(&la, "甲.md", "words\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    a.keep_version(&was, "earlier words\n", true, true);
    let _ = b.list();
    stopped_at("history", || drop(over(&mut a, &mut b, &was, false)));
    drop((a, b));
    crate::vfs::rename(lb.0.join("甲.md"), la.0.join("甲.md")).unwrap();
    let _a = la.open();
    let _ = lb.open().list();
    assert_eq!(la.read("甲.md"), "words\n");
    assert!(
        history_of(&la, "甲.md") > 0,
        "its History went to the other folder"
    );
}

// The first review's H3, partly: a sum is enough to take a file for the note, though the note
// itself still stands where it was.

/// The move died before anything arrived, and a file with the same bytes is made at the name it
/// picked. The note keeps its pin, its History and the link to it.
#[test]
fn a_copy_at_the_free_name_is_not_the_note_while_the_note_stands() {
    let (la, lb) = (Lib::new("same-bytes-a"), Lib::new("same-bytes-b"));
    put_file(&la, "甲.md", "words\n");
    put_file(&la, "留.md", "[甲](甲.md)\n");
    let (mut a, mut b) = (la.open(), lb.open());
    let was = entry_at(&mut a, "甲.md");
    a.keep_version(&was, "earlier words\n", true, true);
    a.set_pinned(&was, true).unwrap();
    let _ = a.list();
    let _ = b.list();
    stopped_at("arrive", || drop(over(&mut a, &mut b, &was, false)));
    drop((a, b));
    put_file(&lb, "甲.md", "words\n");
    let mut a = la.open();
    let _ = a.list();
    let note = entry_at(&mut a, "甲.md");
    let mut wrong = vec![];
    if a.versions(&note).is_empty() {
        wrong.push("its History went");
    }
    if !entry(&mut a, &note).unwrap().meta.pinned {
        wrong.push("its pin went");
    }
    if la.read("留.md") != "[甲](甲.md)\n" {
        wrong.push("the link to it was turned");
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

// High (also on main). Comments of a moved note: the old log is deleted after the copy is read
// back, but the copy was never flushed.

/// Nothing is deleted before its copy is on disk: settling a comment log flushes what it wrote
/// before it removes the source.
#[test]
fn a_moved_comment_log_is_flushed_before_the_old_one_is_deleted() {
    let lib = Lib::new("settle-flush");
    put_file(
        &lib,
        "old.jsonl",
        &format!("{}\n", carry_line("01M9XPQR080009Q59WX2PSCK4A", "words")),
    );
    let job = SettleJob {
        did: CARRY_ID.to_string(),
        src: lib.0.join("old.jsonl"),
        dst: lib.0.join("there.jsonl"),
        aside: None,
        main: None,
        aside_source: true,
        clear: true,
        union_first: true,
        stamp: (lib.0.clone(), 0, String::new()),
        tokens: vec![],
    };
    crate::flush::reset_calls();
    settle_job_file(&job).unwrap();
    assert!(!job.src.fs_exists() && job.dst.fs_exists());
    let (full, ordered) = crate::flush::calls();
    assert!(
        full + ordered > 0,
        "the old log is gone and nothing was flushed"
    );
}

// The random test: moves, renames and stops at random steps, with another program that writes,
// saves by replacing, renames and deletes in between. Every word that a person or that program
// wrote must be findable at the end.

/// splitmix64: the same run for the same seed everywhere.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// Every file under `dir`, the hidden ones too, sorted.
fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut found: Vec<PathBuf> = crate::vfs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    found.sort();
    for p in found {
        match p.fs_symlink_metadata() {
            Ok(m) if m.is_dir() => all_files(&p, out),
            Ok(_) => out.push(p),
            Err(_) => {}
        }
    }
}

struct World {
    rng: Rng,
    tops: [PathBuf; 2],
    /// The words that must still be somewhere.
    words: Vec<String>,
    made: usize,
    trace: Vec<String>,
}

impl World {
    fn rel(&self, p: &Path) -> String {
        for (i, top) in self.tops.iter().enumerate() {
            if let Ok(r) = p.strip_prefix(top) {
                return format!("{}:{}", ["a", "b"][i], r.display());
            }
        }
        p.display().to_string()
    }

    fn word(&mut self) -> String {
        self.made += 1;
        let w = format!("w{:04}x", self.made);
        self.words.push(w.clone());
        w
    }

    /// The pages a person or another program can see.
    fn pages(&self) -> Vec<PathBuf> {
        let mut out = vec![];
        for top in &self.tops {
            out.extend(
                seen(top)
                    .into_keys()
                    .filter(|p| p.extension().is_some_and(|e| e == "md")),
            );
        }
        out
    }

    /// Whether a page, or a file a move still holds, says `word`.
    fn held(&self, word: &str) -> bool {
        self.tops.iter().any(|top| {
            let mut files = vec![];
            all_files(top, &mut files);
            files.iter().any(|p| {
                let at = self.rel(p);
                (!at.contains(".delu") || at.contains(".delu/library/leaving"))
                    && crate::vfs::read_to_string(p).is_ok_and(|t| t.contains(word))
            })
        })
    }

    /// Words the other program took away itself, with no other file holding them, are its own.
    fn forgive(&mut self, was: &str) {
        let gone: Vec<String> = self
            .words
            .iter()
            .filter(|w| was.contains(w.as_str()) && !self.held(w))
            .cloned()
            .collect();
        self.words.retain(|w| !gone.contains(w));
    }

    /// One thing another program does.
    fn meddle(&mut self, step: &str) {
        let pages = self.pages();
        let at = (!pages.is_empty()).then(|| pages[self.rng.below(pages.len())].clone());
        let names = ["甲.md", "乙.md", "丙.md", "丁.md", "戊.md"];
        let name = names[self.rng.below(names.len())];
        let top = self.tops[self.rng.below(2)].clone();
        let dir = if self.rng.chance(30) && top.join("日").fs_is_dir() {
            top.join("日")
        } else {
            top
        };
        match (self.rng.below(7), at) {
            (0, Some(p)) => {
                let w = self.word();
                if append(&p, &format!("{w}\n")) {
                    self.trace
                        .push(format!("{step}: appends {w} to {}", self.rel(&p)));
                } else {
                    self.words.pop();
                }
            }
            (1, Some(p)) => {
                // Saved by writing a new file and renaming it over the old one.
                let Ok(was) = crate::vfs::read_to_string(&p) else {
                    return;
                };
                let w = self.word();
                let tmp = p.with_extension("swap");
                crate::vfs::write(&tmp, format!("{was}{w}\n")).unwrap();
                crate::vfs::rename(&tmp, &p).unwrap();
                self.trace
                    .push(format!("{step}: saves {} anew with {w}", self.rel(&p)));
            }
            (2, Some(p)) => {
                // The same, with a text of its own in place of what was there.
                let Ok(was) = crate::vfs::read_to_string(&p) else {
                    return;
                };
                let w = self.word();
                let tmp = p.with_extension("swap");
                crate::vfs::write(&tmp, format!("{w}\n")).unwrap();
                crate::vfs::rename(&tmp, &p).unwrap();
                self.trace
                    .push(format!("{step}: replaces {} by {w}", self.rel(&p)));
                self.forgive(&was);
            }
            (3, Some(p)) => {
                let to = dir.join(name);
                if to.fs_symlink_metadata().is_err() && crate::vfs::rename(&p, &to).is_ok() {
                    self.trace.push(format!(
                        "{step}: renames {} to {}",
                        self.rel(&p),
                        self.rel(&to)
                    ));
                }
            }
            (4, Some(p)) => {
                let Ok(was) = crate::vfs::read_to_string(&p) else {
                    return;
                };
                crate::vfs::remove_file(&p).unwrap();
                self.trace.push(format!("{step}: deletes {}", self.rel(&p)));
                self.forgive(&was);
            }
            (5, _) => {
                let to = dir.join(name);
                let w = self.word();
                if make(&to, &format!("{w}\n")) {
                    self.trace
                        .push(format!("{step}: makes {} with {w}", self.rel(&to)));
                } else {
                    self.words.pop();
                }
            }
            _ => {
                // It holds a file open that a move has set aside.
                let mut held = vec![];
                all_files(&self.tops[0].join(".delu/library/leaving"), &mut held);
                all_files(&self.tops[1].join(".delu/library/leaving"), &mut held);
                if let Some(p) = held.first() {
                    let w = self.word();
                    if append(p, &format!("{w}\n")) {
                        self.trace
                            .push(format!("{step}: appends {w} to {}", self.rel(p)));
                    } else {
                        self.words.pop();
                    }
                }
            }
        }
    }
}

/// Runs `run` with the other program at its steps, and maybe a stop. True: it was stopped.
fn disturbed(
    world: &std::rc::Rc<std::cell::RefCell<World>>,
    stop: Option<usize>,
    run: impl FnOnce(),
) -> bool {
    let skip = std::env::var("NOTE_MOVE_SKIP").unwrap_or_default();
    let in_world = world.clone();
    let mut n = 0;
    let _meanwhile = Meanwhile::new(move |step| {
        let mut w = in_world.borrow_mut();
        if stop == Some(n) {
            w.trace.push(format!("{step}: the app stops"));
            drop(w);
            panic!("stopped");
        }
        n += 1;
        if !skip.split(',').any(|s| s == step) && w.rng.chance(12) {
            w.meddle(step);
        }
    });
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(()) => false,
        Err(e) => {
            let said = e.downcast_ref::<&str>().copied().unwrap_or_default();
            if said != "stopped" {
                let said = e
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| said.into());
                world
                    .borrow_mut()
                    .trace
                    .push(format!("PANIC: {}", said.lines().next().unwrap_or("")));
            }
            true
        }
    }
}

/// One run. `Err`: the words that are nowhere a person can find them, and what happened.
fn random_run(seed: u64) -> std::result::Result<(), String> {
    // The test-only check of the held index (order numbers) is not a lost word.
    crate::store::NO_HELD_CHECK.set(true);
    let (la, lb) = (Lib::new("random-a"), Lib::new("random-b"));
    let world = std::rc::Rc::new(std::cell::RefCell::new(World {
        rng: Rng(seed),
        tops: [la.0.clone(), lb.0.clone()],
        words: vec![],
        made: 0,
        trace: vec![],
    }));
    for (lib, rel, link) in [
        (&la, "甲.md", "[留](留.md)"),
        (&la, "留.md", "[甲](甲.md) [乙](日/乙.md)"),
        (&la, "日/乙.md", "[甲](../甲.md)"),
        (&la, "日/丙.md", ""),
        (&lb, "看.md", ""),
    ] {
        let w = world.borrow_mut().word();
        put_file(lib, rel, &format!("{w}\n\n{link}\n"));
    }
    let ops = 1 + world.borrow_mut().rng.below(4);
    for _ in 0..ops {
        let (kind, other, stop) = {
            let mut w = world.borrow_mut();
            let kind = w.rng.below(8);
            let other = w.rng.chance(50);
            let stop = w.rng.chance(40).then(|| w.rng.below(30));
            (kind, other, stop)
        };
        let from = usize::from(world.borrow_mut().rng.chance(35));
        let libs = [&la, &lb];
        let (mut s, mut t) = (libs[from].open(), libs[1 - from].open());
        let entries: Vec<Entry> = {
            let mut e = s.list();
            let _ = t.list();
            e.sort_by(|x, y| x.meta.rel.cmp(&y.meta.rel));
            e
        };
        if entries.is_empty() {
            continue;
        }
        let pick = &entries[world.borrow_mut().rng.below(entries.len())];
        let (id, rel) = (pick.id.clone(), pick.meta.rel.clone());
        match kind {
            0..=4 => {
                world.borrow_mut().trace.push(format!(
                    "move {}:{rel}, other disk {other}",
                    ["a", "b"][from]
                ));
                let mut said = None;
                disturbed(&world, stop, || {
                    said = over(&mut s, &mut t, &id, other)
                        .err()
                        .map(|e| e.to_string());
                });
                OTHER_DISK.with(|o| o.set(false));
                if let Some(said) = said {
                    world.borrow_mut().trace.push(format!("  said: {said}"));
                }
            }
            5 => {
                let names = ["甲", "乙", "丙", "丁", "戊"];
                let to = names[world.borrow_mut().rng.below(names.len())];
                world
                    .borrow_mut()
                    .trace
                    .push(format!("rename {}:{rel} to {to}", ["a", "b"][from]));
                disturbed(&world, stop, || drop(s.rename(&id, to)));
            }
            6 => {
                let pages = world.borrow().pages();
                if !pages.is_empty() {
                    let mut w = world.borrow_mut();
                    let p = pages[w.rng.below(pages.len())].clone();
                    let word = w.word();
                    if append(&p, &format!("{word}\n")) {
                        let at = w.rel(&p);
                        w.trace.push(format!("the person types {word} in {at}"));
                    } else {
                        w.words.pop();
                    }
                }
            }
            _ => {
                // The other folder is away at the next start.
                drop((s, t));
                let away = lb.0.with_extension("away");
                if crate::vfs::rename(&lb.0, &away).is_ok() {
                    world
                        .borrow_mut()
                        .trace
                        .push("b is away; a is opened".into());
                    drop(la.open());
                    let _ = crate::vfs::remove_dir_all(&lb.0);
                    crate::vfs::rename(&away, &lb.0).unwrap();
                }
                continue;
            }
        }
        drop((s, t));
        // The other program between the app's runs, too.
        while world.borrow_mut().rng.chance(35) {
            world.borrow_mut().meddle("between");
        }
        if world.borrow_mut().rng.chance(60) {
            // The next start, itself disturbed and maybe stopped.
            let (stop, a_first) = {
                let mut w = world.borrow_mut();
                let stop = w.rng.chance(20).then(|| w.rng.below(12));
                (stop, w.rng.chance(50))
            };
            world
                .borrow_mut()
                .trace
                .push(format!("start again, a first {a_first}"));
            disturbed(&world, stop, || {
                if a_first {
                    drop((la.open(), lb.open()));
                } else {
                    drop((lb.open(), la.open()));
                }
            });
        }
    }
    for _ in 0..2 {
        for lib in [&la, &lb] {
            let _ = lib.open().list();
        }
    }
    let w = world.borrow();
    // Findable: a page a person sees, or History.
    let mut files = vec![];
    for top in &w.tops {
        all_files(top, &mut files);
    }
    let mut lost = vec![];
    for word in &w.words {
        let at: Vec<String> = files
            .iter()
            .filter(|p| crate::vfs::read_to_string(p).is_ok_and(|t| t.contains(word.as_str())))
            .map(|p| w.rel(p))
            .collect();
        let found = at
            .iter()
            .any(|p| !p.contains(".delu") || p.contains(".delu/library/history/"));
        if !found {
            lost.push(format!("{word} (only in {at:?})"));
        }
    }
    let panicked = w.trace.iter().any(|t| t.starts_with("PANIC"));
    if lost.is_empty() && !panicked {
        Ok(())
    } else {
        Err(format!(
            "seed {seed}: lost {lost:?}\n    {}",
            w.trace.join("\n    ")
        ))
    }
}

/// `NOTE_MOVE_SEEDS=from..to` runs more (`NOTE_MOVE_SKIP` names steps the other program stays
/// out of).
#[test]
fn moves_stopped_and_disturbed_at_random_keep_every_word() {
    let range = std::env::var("NOTE_MOVE_SEEDS").unwrap_or_else(|_| "0..200".into());
    let (from, to) = range.split_once("..").unwrap();
    let mut failed = vec![];
    for seed in from.parse::<u64>().unwrap()..to.parse().unwrap() {
        if let Err(e) = random_run(seed) {
            println!("{e}");
            failed.push(seed);
        }
    }
    assert!(
        failed.is_empty(),
        "{} runs lost words: {failed:?}",
        failed.len()
    );
}
