//! Two or three devices syncing through a temporary bare repository on disk. No network.

#![cfg(not(target_arch = "wasm32"))]

use std::fs;
use std::path::Path;

use delu_annot::{Anchor, Annotation, Author, Event, Kind, to_jsonl};
use delu_git::{
    ConflictKind, Credentials, Error, GitConfig, GitVault, Pulled, SyncBackend, SyncContext,
};
use tempfile::TempDir;

const DATE: &str = "2026-12-04";

fn ctx(now: i64) -> SyncContext<'static> {
    SyncContext {
        now_secs: 1_796_000_000 + now,
        date: DATE,
    }
}

fn bare() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    git2::Repository::init_bare(dir.path()).unwrap();
    dir
}

struct Device {
    dir: TempDir,
    vault: GitVault,
}

impl Device {
    fn new(name: &str, remote: &TempDir) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = GitVault::open_or_init(dir.path(), GitConfig::new(name)).unwrap();
        vault.set_remote(remote.path().to_str().unwrap()).unwrap();
        Self { dir, vault }
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn exists(&self, rel: &str) -> bool {
        self.path(rel).exists()
    }

    fn sync(&self, now: i64) -> delu_git::SyncReport {
        self.vault.sync(&Credentials::none(), &ctx(now)).unwrap()
    }
}

/// A and B hold the same notes, both synced.
fn pair(files: &[(&str, &str)]) -> (TempDir, Device, Device) {
    let remote = bare();
    let a = Device::new("laptop", &remote);
    for (p, t) in files {
        a.write(p, t);
    }
    a.sync(0);
    let b = Device::new("phone", &remote);
    let report = b.sync(1);
    assert_eq!(report.pulled, Pulled::Updated);
    for (p, t) in files {
        assert_eq!(b.read(p), *t);
    }
    (remote, a, b)
}

fn event_line(id: &str, at: i64) -> String {
    let a = Annotation::new(
        id,
        "n1",
        Kind::Comment,
        Author::User,
        Anchor::from_range("hello world", 0, 5),
        at,
    );
    to_jsonl(&[Event::Created {
        event_id: format!("ev-{id}").into(),
        at,
        annotation: a,
    }])
    .unwrap()
}

const PLAN: &str = "# Plan\n\nFirst paragraph.\n\nSecond paragraph.\n";
const LOG: &str = ".delu/annotations/n1.jsonl";

#[test]
fn attributes_are_written_once_and_existing_lines_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".gitattributes"), "*.png binary").unwrap();
    GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    let text = fs::read_to_string(dir.path().join(".gitattributes")).unwrap();
    assert!(text.starts_with("*.png binary\n"), "{text}");
    assert_eq!(
        text.matches(delu_sync::gitattributes()).count(),
        1,
        "{text}"
    );

    let fresh = tempfile::tempdir().unwrap();
    GitVault::open_or_init(fresh.path(), GitConfig::new("laptop")).unwrap();
    assert_eq!(
        fs::read_to_string(fresh.path().join(".gitattributes")).unwrap(),
        delu_sync::gitattributes()
    );
}

#[test]
fn commits_cover_new_edited_and_deleted_files_but_not_temporary_ones() {
    let remote = bare();
    let d = Device::new("laptop", &remote);
    assert!(
        d.vault.commit_pending(1).unwrap().is_some(),
        "the attributes file"
    );
    assert!(d.vault.commit_pending(2).unwrap().is_none());
    d.write("a.md", "# A\n");
    d.write(".delu-tmp-123", "half written");
    d.write("Sub/b.md", "# B\n");
    assert!(d.vault.commit_pending(3).unwrap().is_some());
    assert!(d.vault.commit_pending(4).unwrap().is_none());

    d.write("a.md", "# A edited\n");
    fs::remove_file(d.path("Sub/b.md")).unwrap();
    assert!(d.vault.commit_pending(5).unwrap().is_some());
    assert!(d.vault.commit_pending(6).unwrap().is_none());

    d.sync(7);
    let other = Device::new("phone", &remote);
    other.sync(8);
    assert_eq!(other.read("a.md"), "# A edited\n");
    assert!(!other.exists("Sub/b.md"));
    assert!(!other.exists(".delu-tmp-123"));
}

#[test]
fn an_empty_folder_and_no_remote_are_handled() {
    let dir = tempfile::tempdir().unwrap();
    let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    let err = v.sync(&Credentials::none(), &ctx(0)).unwrap_err();
    assert!(matches!(err, Error::NoRemote), "{err}");
    assert!(matches!(v.set_remote("  "), Err(Error::BadRemote(_))));
    assert_eq!(v.remote_url(), None);

    // An empty remote and nothing to send: fine, and nothing is pushed.
    let remote = bare();
    let d = Device::new("laptop", &remote);
    fs::remove_file(d.path(".gitattributes")).unwrap();
    let report = d.sync(1);
    assert!(
        !report.pushed && report.pulled == Pulled::Nothing,
        "{report:?}"
    );
}

#[test]
fn syncing_twice_changes_nothing() {
    let (_remote, a, _b) = pair(&[("Plan.md", PLAN)]);
    let again = a.sync(5);
    assert!(!again.pushed && again.pulled == Pulled::Nothing && again.committed.is_none());
    assert!(!again.needs_attention());
}

#[test]
fn edits_to_different_blocks_merge_without_a_conflict_and_both_devices_converge() {
    let (_remote, a, b) = pair(&[("Plan.md", PLAN), ("Other.md", "# Other\n")]);
    a.write(
        "Plan.md",
        "# Plan\n\nFirst paragraph, edited on the laptop.\n\nSecond paragraph.\n",
    );
    b.write(
        "Plan.md",
        "# Plan\n\nFirst paragraph.\n\nSecond paragraph, edited on the phone.\n",
    );
    b.write("New.md", "# New\n");
    a.sync(10);
    let report = b.sync(11);
    assert_eq!(report.pulled, Pulled::Merged);
    assert!(report.pushed);
    assert_eq!(report.merged, ["Plan.md"]);
    assert!(!report.needs_attention(), "{report:?}");
    let merged = "# Plan\n\nFirst paragraph, edited on the laptop.\n\nSecond paragraph, edited on the phone.\n";
    assert_eq!(b.read("Plan.md"), merged);
    assert_eq!(b.read("New.md"), "# New\n");

    let report = a.sync(12);
    assert_eq!(report.pulled, Pulled::Updated);
    assert_eq!(a.read("Plan.md"), merged);
    assert_eq!(a.read("New.md"), "# New\n");
}

#[test]
fn format_epochs_merge_to_the_larger_one_without_a_conflict_copy() {
    let (_remote, a, b) = pair(&[("Plan.md", PLAN), (".delu/format.json", "{\"epoch\":1}\n")]);
    a.write(".delu/format.json", "{\"epoch\":2}\n");
    b.write(".delu/format.json", "{\"epoch\":1, \"x\":0}\n");
    a.sync(10);
    let report = b.sync(11);
    assert!(!report.needs_attention(), "{report:?}");
    assert_eq!(b.read(".delu/format.json"), "{\"epoch\":2}\n");
    a.sync(12);
    assert_eq!(a.read(".delu/format.json"), "{\"epoch\":2}\n");
}

#[test]
fn the_same_text_edited_twice_keeps_both_in_a_callout_and_a_copy_named_for_the_other_device() {
    let (_remote, a, b) = pair(&[("Essays/Plan.md", PLAN)]);
    a.write(
        "Essays/Plan.md",
        "# Plan\n\nLaptop wording.\n\nSecond paragraph.\n",
    );
    b.write(
        "Essays/Plan.md",
        "# Plan\n\nPhone wording.\n\nSecond paragraph.\n",
    );
    a.sync(10);
    let report = b.sync(11);
    assert_eq!(report.pulled, Pulled::Merged);
    assert!(report.needs_attention());
    let notice = &report.conflicts[0];
    assert_eq!(notice.kind, ConflictKind::SameTextEdited);
    assert_eq!(notice.path, "Essays/Plan.md");
    // Named for the device that made the other version.
    assert_eq!(
        notice.copy.as_deref(),
        Some("Essays/Plan (conflict 2026-12-04 laptop).md")
    );

    let note = b.read("Essays/Plan.md");
    assert!(note.contains("> [!conflict]"), "{note}");
    assert!(
        note.contains("Laptop wording.") && note.contains("Phone wording."),
        "{note}"
    );
    assert!(
        !note.contains("<<<<<<<") && !note.contains(">>>>>>>"),
        "no git markers: {note}"
    );
    assert_eq!(
        b.read("Essays/Plan (conflict 2026-12-04 laptop).md"),
        "# Plan\n\nLaptop wording.\n\nSecond paragraph.\n"
    );

    // The laptop receives the merged note and the copy, and nothing is lost on either side.
    a.sync(12);
    assert_eq!(a.read("Essays/Plan.md"), note);
    assert!(a.exists("Essays/Plan (conflict 2026-12-04 laptop).md"));
}

#[test]
fn annotation_logs_from_both_devices_are_unioned() {
    let base = event_line("a0", 1);
    let (_remote, a, b) = pair(&[("Plan.md", PLAN), (LOG, &base)]);
    let (la, lb) = (event_line("a1", 2), event_line("b1", 3));
    a.write(LOG, &format!("{base}{la}"));
    b.write(LOG, &format!("{base}{lb}"));
    a.sync(10);
    let report = b.sync(11);
    assert!(!report.needs_attention(), "{report:?}");
    assert_eq!(report.merged, [LOG]);
    let merged = b.read(LOG);
    assert_eq!(merged.lines().count(), 3, "{merged}");
    assert!(merged.contains("ev-a1") && merged.contains("ev-b1") && merged.contains("ev-a0"));
    a.sync(12);
    assert_eq!(a.read(LOG), merged);
}

#[test]
fn other_files_keep_both_versions() {
    let (_remote, a, b) = pair(&[("img/data.csv", "x,y\n1,2\n")]);
    a.write("img/data.csv", "x,y\n1,2\n3,4\n");
    b.write("img/data.csv", "x,y\n1,2\n5,6\n");
    a.sync(10);
    let report = b.sync(11);
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].kind, ConflictKind::FileEditedOnBoth);
    assert_eq!(b.read("img/data.csv"), "x,y\n1,2\n5,6\n");
    assert_eq!(
        b.read("img/data (conflict 2026-12-04 laptop).csv"),
        "x,y\n1,2\n3,4\n"
    );
}

#[test]
fn an_edit_beats_a_delete() {
    let (_remote, a, b) = pair(&[("Plan.md", PLAN), ("Keep.md", "# Keep\n")]);
    fs::remove_file(a.path("Plan.md")).unwrap();
    b.write(
        "Plan.md",
        "# Plan\n\nFirst paragraph, saved on the phone.\n\nSecond paragraph.\n",
    );
    a.sync(10);
    let report = b.sync(11);
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].kind, ConflictKind::EditedAndDeleted);
    assert!(b.read("Plan.md").contains("saved on the phone"));
    a.sync(12);
    assert!(
        a.read("Plan.md").contains("saved on the phone"),
        "the laptop gets the note back"
    );
}

#[test]
fn a_deletion_on_one_side_alone_is_taken() {
    let (_remote, a, b) = pair(&[("Plan.md", PLAN), ("Keep.md", "# Keep\n")]);
    fs::remove_file(a.path("Plan.md")).unwrap();
    a.sync(10);
    b.write("Keep.md", "# Keep, edited\n");
    let report = b.sync(11);
    assert_eq!(report.pulled, Pulled::Merged);
    assert!(!report.needs_attention());
    assert!(!b.exists("Plan.md"));
    assert_eq!(b.read("Keep.md"), "# Keep, edited\n");
}

#[test]
fn two_vaults_that_started_apart_merge_as_if_both_added_everything() {
    let remote = bare();
    let a = Device::new("laptop", &remote);
    a.write("Plan.md", "# Plan\n\nLaptop.\n");
    a.write("Only A.md", "# A\n");
    a.sync(0);
    let b = Device::new("phone", &remote);
    b.write("Plan.md", "# Plan\n\nPhone.\n");
    b.write("Only B.md", "# B\n");
    let report = b.sync(1);
    assert_eq!(report.pulled, Pulled::Merged);
    assert!(b.exists("Only A.md") && b.exists("Only B.md"));
    let note = b.read("Plan.md");
    assert!(
        note.contains("Laptop.") && note.contains("Phone."),
        "{note}"
    );
    assert!(report.needs_attention());
    a.sync(2);
    assert!(a.exists("Only B.md"));
}

#[test]
fn a_second_conflict_the_same_day_does_not_overwrite_the_first_copy() {
    let (_remote, a, b) = pair(&[("Plan.md", PLAN)]);
    a.write("Plan.md", "# Plan\n\nLaptop one.\n\nSecond paragraph.\n");
    b.write("Plan.md", "# Plan\n\nPhone one.\n\nSecond paragraph.\n");
    a.sync(10);
    b.sync(11);
    a.sync(12);
    // Round two, on top of the callout.
    a.write("Plan.md", "# Plan\n\nLaptop two.\n");
    b.write("Plan.md", "# Plan\n\nPhone two.\n");
    a.sync(20);
    let report = b.sync(21);
    let copy = report.conflicts[0].copy.clone().unwrap();
    assert_ne!(copy, "Plan (conflict 2026-12-04 laptop).md", "{report:?}");
    assert!(b.exists("Plan (conflict 2026-12-04 laptop).md") && b.exists(&copy));
}

#[test]
fn conflict_copies_from_other_tools_are_listed() {
    let remote = bare();
    let d = Device::new("laptop", &remote);
    d.write("Plan.md", PLAN);
    d.write("Plan.sync-conflict-20261204-101500-ABCDEFG.md", PLAN);
    d.write("Notes (Ann's conflicted copy 2026-12-04).md", PLAN);
    d.write("Fine.md", PLAN);
    assert!(
        d.vault.conflict_copies().unwrap().is_empty(),
        "nothing committed yet"
    );
    d.vault.commit_pending(1).unwrap();
    assert_eq!(
        d.vault.conflict_copies().unwrap(),
        [
            "Notes (Ann's conflicted copy 2026-12-04).md",
            "Plan.sync-conflict-20261204-101500-ABCDEFG.md"
        ]
    );
}

#[test]
fn a_bad_remote_reports_a_plain_message() {
    let dir = tempfile::tempdir().unwrap();
    let d = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    d.set_remote(Path::new("/no/such/remote").to_str().unwrap())
        .unwrap();
    let err = d.sync(&Credentials::none(), &ctx(0)).unwrap_err();
    assert!(!matches!(err, Error::NoRemote), "{err}");
    assert!(
        err.user_message().contains("notes are safe"),
        "{}",
        err.user_message()
    );
}

#[test]
fn user_messages_never_use_git_words() {
    let errors = [
        Error::Auth,
        Error::Network("x".into()),
        Error::NoRemote,
        Error::Rejected,
        Error::Busy,
        Error::Path("x".into()),
        Error::BadRemote("x".into()),
    ];
    for e in errors {
        let m = e.user_message().to_lowercase();
        for word in [
            "git", "commit", "merge", "rebase", "branch", "push", "pull", "conflict", "remote",
        ] {
            assert!(!m.contains(word), "{word} in {m:?}");
        }
    }
}
