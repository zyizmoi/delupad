//! One name is one name on every device: capitals and accents are one spelling each, on a disk
//! that takes two spellings for one file and on one that does not.

use super::*;

fn plain() -> MemoryVault {
    MemoryVault::new()
}

fn folding() -> MemoryVault {
    MemoryVault::folding(delu_sync::fold)
}

/// One folding and one ordinary vault, then two of each.
fn on_every_disk(run: impl Fn(&Harness, &mut Stores)) {
    for (a, b) in [
        (folding(), plain()),
        (plain(), folding()),
        (folding(), folding()),
        (plain(), plain()),
    ] {
        let h = Harness::new();
        let mut s = Stores::new();
        (s.vault_a, s.vault_b) = (a, b);
        run(&h, &mut s);
    }
}

fn rename(vault: &MemoryVault, from: &str, to: &str) {
    futures::executor::block_on(
        vault.rename(&VaultPath::new(from).unwrap(), &VaultPath::new(to).unwrap()),
    )
    .unwrap();
}

/// Both hold `files` and nothing else, and another round of each sends nothing.
fn settled_as(pair: &mut Pair<'_>, files: &[&str]) {
    for _ in 0..2 {
        for device in [&mut pair.a, &mut pair.b] {
            let report = round(device);
            assert!(report.published.is_none(), "{report:?}");
            assert!(report.skip_reasons.is_empty(), "{report:?}");
        }
    }
    assert_eq!(files_in(pair.vault_a), files);
    assert_eq!(files_in(pair.vault_b), files);
}

#[test]
fn a_capitals_only_rename_never_leaves_the_note_missing() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["other.md", "trial.md"]);
        rename(pair.vault_a, "trial.md", "Trial.md");
        let sent = round(&mut pair.a);
        assert_eq!(sent.upload, None, "the bytes are on the server already");
        let report = round(&mut pair.b);
        assert!(report.skip_reasons.is_empty(), "{report:?}");
        assert!(report.remote_deletes.is_empty(), "{report:?}");
        assert_eq!(read_text(pair.vault_b, "Trial.md"), "the note trial.md\n");
        // The folder watcher reports both names: neither is an edit of the person's.
        let written: Vec<&str> = report.written.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(written, ["trial.md", "Trial.md"]);
        assert!(!futures::executor::block_on(pair.b.has_unsent()).unwrap());
        settled_as(&mut pair, &["Trial.md", "other.md"]);
    });
}

#[test]
fn an_edit_made_under_the_old_spelling_goes_with_the_new_one() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["trial.md"]);
        rename(pair.vault_a, "trial.md", "Trial.md");
        round(&mut pair.a);
        seed(pair.vault_b, "trial.md", b"the note trial.md\n\nMore.\n");
        let report = round(&mut pair.b);
        assert!(report.conflicts.is_empty(), "{report:?}");
        round(&mut pair.a);
        assert_eq!(
            read_text(pair.vault_a, "Trial.md"),
            "the note trial.md\n\nMore.\n"
        );
        settled_as(&mut pair, &["Trial.md"]);
    });
}

#[test]
fn a_folder_spelling_is_published_once() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["notes/a.md", "notes/deep/b.md"]);
        rename(pair.vault_a, "notes/a.md", "Notes/a.md");
        rename(pair.vault_a, "notes/deep/b.md", "Notes/deep/b.md");
        round(&mut pair.a);
        // Every file under it moved, and none of them reads as deleted.
        let report = round(&mut pair.b);
        assert!(report.remote_deletes.is_empty(), "{report:?}");
        settled_as(&mut pair, &["Notes/a.md", "Notes/deep/b.md"]);
    });
}

#[test]
fn the_same_new_note_under_two_spellings_is_one() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["a.md"]);
        seed(pair.vault_a, "Twin.md", b"the same\n");
        seed(pair.vault_b, "twin.md", b"the same\n");
        round(&mut pair.a);
        let report = round(&mut pair.b);
        assert_eq!(report.upload, None, "{report:?}");
        settled_as(&mut pair, &["Twin.md", "a.md"]);
    });
}

#[test]
fn two_new_spellings_of_one_note_end_as_one() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["trial.md"]);
        rename(pair.vault_a, "trial.md", "TRIAL.md");
        rename(pair.vault_b, "trial.md", "Trial.md");
        round(&mut pair.a);
        round(&mut pair.b);
        settled_as(&mut pair, &["TRIAL.md"]);
    });
}

/// What the server has not taken is still this device's rename in the next round, not the
/// other devices' to take back.
#[test]
fn a_new_spelling_is_not_taken_back_when_sending_it_fails() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["trial.md"]);
        rename(pair.vault_a, "trial.md", "Trial.md");
        h.arm_manifest_failure();
        let _ = futures::executor::block_on(pair.a.sync_round());
        h.disarm_manifest_failure();
        h.wait_a_minute();
        round(&mut pair.a);
        assert_eq!(files_in(pair.vault_a), ["Trial.md"]);
        round(&mut pair.b);
        settled_as(&mut pair, &["Trial.md"]);
    });
}

#[test]
fn a_rename_that_cannot_be_made_skips_both_spellings_and_deletes_nothing() {
    on_every_disk(|h, s| {
        let text = format!("{NO_VERSION}\n");
        seed(&s.vault_a, "trial.md", text.as_bytes());
        let mut pair = paired(h, s);
        round(&mut pair.b);
        rename(pair.vault_a, "trial.md", "Trial.md");
        round(&mut pair.a);
        for _ in 0..2 {
            let report = round(&mut pair.b);
            assert_eq!(report.skipped_dirty, ["trial.md", "Trial.md"]);
            assert_eq!(report.skip_reasons.len(), 1, "one line for one file");
            assert_eq!(files_in(pair.vault_b), ["trial.md"]);
            assert_eq!(read_text(pair.vault_b, "trial.md"), text);
        }
        let report = round(&mut pair.a);
        assert!(report.remote_deletes.is_empty(), "{report:?}");
        assert_eq!(files_in(pair.vault_a), ["Trial.md"]);
    });
}

/// Two new notes of one name stay two, the one that syncs second with a number.
#[test]
fn twins_made_on_two_devices_both_reach_both() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["other.md"]);
        seed(pair.vault_a, "Meeting.md", b"upper\n");
        seed(pair.vault_b, "meeting.md", b"lower\n");
        round(&mut pair.a);
        let report = round(&mut pair.b);
        assert!(report.conflicts.is_empty(), "{report:?}");
        assert!(report.skip_reasons.is_empty(), "{report:?}");
        round(&mut pair.a);
        for vault in [pair.vault_a, pair.vault_b] {
            assert_eq!(read_text(vault, "Meeting.md"), "upper\n");
            assert_eq!(read_text(vault, "meeting (2).md"), "lower\n");
        }
        settled_as(&mut pair, &["Meeting.md", "meeting (2).md", "other.md"]);
    });
}

#[test]
fn twin_pictures_both_stay() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["other.md"]);
        seed(pair.vault_a, ".assets/Photo.png", &[0xff, 1]);
        seed(pair.vault_b, ".assets/photo.png", &[0xff, 2]);
        round(&mut pair.a);
        round(&mut pair.b);
        round(&mut pair.a);
        for vault in [pair.vault_a, pair.vault_b] {
            assert_eq!(read(vault, ".assets/Photo.png"), Some(vec![0xff, 1]));
            assert_eq!(read(vault, ".assets/photo (2).png"), Some(vec![0xff, 2]));
        }
        settled_as(
            &mut pair,
            &[".assets/Photo.png", ".assets/photo (2).png", "other.md"],
        );
    });
}

/// A disk that keeps both has two files of one name: one takes a number, and then every
/// disk can hold them.
#[test]
fn two_files_of_one_name_on_one_device_are_numbered() {
    let h = Harness::new();
    let mut s = Stores::new();
    s.vault_b = folding();
    seed(&s.vault_a, "twin.md", b"lower\n");
    seed(&s.vault_a, "Twin.md", b"upper\n");
    let mut pair = paired(&h, &mut s);
    round(&mut pair.b);
    for vault in [pair.vault_a, pair.vault_b] {
        assert_eq!(read_text(vault, "Twin.md"), "upper\n");
        assert_eq!(read_text(vault, "twin (2).md"), "lower\n");
    }
    settled_as(&mut pair, &["Twin.md", "twin (2).md"]);
}

/// Both hold the same files, and another round of each sends nothing.
fn alike(pair: &mut Pair<'_>) -> Vec<String> {
    for _ in 0..2 {
        round(&mut pair.a);
        round(&mut pair.b);
    }
    for device in [&mut pair.a, &mut pair.b] {
        let report = round(device);
        assert!(report.published.is_none(), "{report:?}");
    }
    let files = files_in(pair.vault_a);
    assert_eq!(files_in(pair.vault_b), files);
    for path in &files {
        assert_eq!(read_text(pair.vault_a, path), read_text(pair.vault_b, path));
    }
    files
}

fn delete(vault: &MemoryVault, path: &str) {
    futures::executor::block_on(vault.remove(&VaultPath::new(path).unwrap())).unwrap();
}

#[test]
fn an_edit_follows_a_rename_made_elsewhere() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["other.md", "trial.md"]);
        rename(pair.vault_a, "trial.md", "Renamed.md");
        round(&mut pair.a);
        seed(pair.vault_b, "trial.md", b"the note trial.md\nand more\n");
        assert_eq!(alike(&mut pair), ["Renamed.md", "other.md"]);
        assert!(read_text(pair.vault_a, "Renamed.md").contains("and more"));
    });
}

#[test]
fn a_note_made_again_under_its_old_name_is_another() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["other.md", "trial.md"]);
        delete(pair.vault_a, "trial.md");
        round(&mut pair.a);
        seed(pair.vault_a, "trial.md", b"a new note\n");
        round(&mut pair.a);
        seed(pair.vault_b, "trial.md", b"the note trial.md\nand more\n");
        let files = alike(&mut pair);
        assert_eq!(files.len(), 3, "{files:?}");
        let texts: Vec<String> = files.iter().map(|p| read_text(pair.vault_a, p)).collect();
        let holding = |text: &str| texts.iter().filter(|t| t.contains(text)).count();
        assert_eq!(holding("a new note"), 1, "{texts:?}");
        assert_eq!(holding("and more"), 1, "{texts:?}");
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("a new note") && t.contains("and more"))
        );
    });
}

/// Equal bytes do not join notes that only look alike: one deleted here, one new here.
#[test]
fn an_empty_note_deleted_beside_a_new_empty_one_stays_deleted() {
    on_every_disk(|h, s| {
        seed(&s.vault_a, "empty.md", b"");
        seed(&s.vault_a, "other.md", b"other\n");
        let mut pair = paired(h, s);
        round(&mut pair.b);
        delete(pair.vault_b, "empty.md");
        seed(pair.vault_b, "new.md", b"");
        assert_eq!(alike(&mut pair), ["new.md", "other.md"]);
    });
}

#[test]
fn two_new_notes_of_the_same_bytes_under_two_names_stay_two() {
    on_every_disk(|h, s| {
        let mut pair = synced_pair(h, s, &["other.md"]);
        seed(pair.vault_a, "theirs.md", b"the same\n");
        seed(pair.vault_b, "mine.md", b"the same\n");
        assert_eq!(alike(&mut pair), ["mine.md", "other.md", "theirs.md"]);
    });
}
