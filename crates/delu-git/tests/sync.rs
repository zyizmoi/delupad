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
        on_clash: None,
        on_presync: None,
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

/// What Delupad keeps for this device alone, where its settings folder lies inside the library
/// (Android, `DELU_HOME`) and beside the notes anywhere.
const LOCAL: &[&str] = &[
    ".delu/library/delu-sync.json",
    ".delu/library/delu-sync-state/journal/01VAULT/seq",
    ".delu/library/preferences.json",
    ".delu/library/graph/abc/vectors.bin",
    ".delu/identity.jsonl",
    ".delu/move-records.jsonl",
    ".delu/pending/01ABC.txt",
];

/// What the last commit on the remote's `main` holds, by path.
fn in_git(remote: &TempDir) -> Vec<String> {
    let repo = git2::Repository::open_bare(remote.path()).unwrap();
    let tree = repo
        .revparse_single("main")
        .unwrap()
        .peel_to_tree()
        .unwrap();
    let mut paths = Vec::new();
    tree.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() == Some(git2::ObjectType::Blob) {
            paths.push(format!("{root}{}", entry.name().unwrap()));
        }
        git2::TreeWalkResult::Ok
    })
    .unwrap();
    paths.sort();
    paths
}

#[test]
fn the_apps_own_state_is_never_committed() {
    let remote = bare();
    let d = Device::new("laptop", &remote);
    d.write("a.md", "# A\n");
    d.write(".delu/annotations/n1.jsonl", "");
    for p in LOCAL {
        d.write(p, "mine\n");
    }
    d.sync(0);
    assert_eq!(
        in_git(&remote),
        [".delu/annotations/n1.jsonl", ".gitattributes", "a.md"]
    );
}

/// What an earlier version did: every file in the folder committed, the app's own among them, and
/// sent. Returns the commit.
fn commit_everything_and_push(d: &Device) -> git2::Oid {
    let repo = git2::Repository::open(d.dir.path()).unwrap();
    let mut index = repo.index().unwrap();
    index
        .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
        .unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let time = git2::Time::new(1_796_000_000, 0);
    let sig = git2::Signature::new("tablet", "delu-pad@localhost", &time).unwrap();
    let parent = repo.head().ok().map(|h| h.peel_to_commit().unwrap());
    let parents: Vec<&git2::Commit<'_>> = parent.iter().collect();
    let id = repo
        .commit(
            Some("HEAD"),
            &sig,
            &sig,
            "Update from tablet",
            &tree,
            &parents,
        )
        .unwrap();
    repo.find_remote("origin")
        .unwrap()
        .push(&["+refs/heads/main:refs/heads/main"], None)
        .unwrap();
    id
}

#[test]
fn state_an_earlier_version_committed_leaves_git_and_stays_on_disk() {
    let remote = bare();
    let d = Device::new("laptop", &remote);
    d.write("a.md", "# A\n");
    for p in LOCAL {
        d.write(p, "mine\n");
    }
    let old = commit_everything_and_push(&d);
    assert!(in_git(&remote).iter().any(|p| p == LOCAL[0]));
    // The app starts again, as the new version.
    let d = Device {
        vault: GitVault::open_or_init(d.dir.path(), GitConfig::new("laptop")).unwrap(),
        dir: d.dir,
    };
    d.sync(10);
    assert_eq!(in_git(&remote), [".gitattributes", "a.md"]);
    for p in LOCAL {
        assert_eq!(d.read(p), "mine\n", "{p}");
    }
    // One commit on top: nothing earlier is rewritten.
    let repo = git2::Repository::open_bare(remote.path()).unwrap();
    let head = repo
        .revparse_single("main")
        .unwrap()
        .peel_to_commit()
        .unwrap();
    assert_eq!(head.parent_ids().collect::<Vec<_>>(), [old]);
}

#[test]
fn another_devices_own_files_in_the_remote_are_never_written_here() {
    let remote = bare();
    let old = Device::new("tablet", &remote);
    old.write("a.md", "# A\n");
    for p in LOCAL {
        old.write(p, "theirs\n");
    }
    commit_everything_and_push(&old);

    // A new device with preferences of its own, and none of the rest.
    let b = Device::new("phone", &remote);
    b.write(".delu/library/preferences.json", "mine\n");
    b.sync(10);
    assert_eq!(b.read("a.md"), "# A\n");
    assert_eq!(b.read(".delu/library/preferences.json"), "mine\n");
    for p in LOCAL {
        assert!(
            !b.exists(p) || *p == ".delu/library/preferences.json",
            "{p}"
        );
    }
    assert_eq!(in_git(&remote), [".gitattributes", "a.md"]);
}

#[test]
fn an_earlier_version_changing_its_state_never_brings_it_back() {
    let remote = bare();
    let old = Device::new("tablet", &remote);
    old.write("a.md", "# A\n");
    old.write(".delu/library/preferences.json", "theirs\n");
    commit_everything_and_push(&old);
    let b = Device::new("phone", &remote);
    b.write(".delu/library/preferences.json", "mine\n");
    b.sync(1);

    // The earlier version goes on from its own commit, and the two have diverged.
    old.write(".delu/library/preferences.json", "theirs, changed\n");
    old.write("b.md", "# B\n");
    commit_everything_and_push(&old);
    b.write("c.md", "# C\n");
    b.sync(20);
    assert_eq!(b.read(".delu/library/preferences.json"), "mine\n");
    assert_eq!(b.read("b.md"), "# B\n");
    assert_eq!(in_git(&remote), [".gitattributes", "a.md", "b.md", "c.md"]);
}

#[test]
fn a_persons_own_gitignore_still_counts_and_cannot_bring_state_in() {
    let remote = bare();
    let d = Device::new("laptop", &remote);
    d.write(".gitignore", "private/\n!.delu/library/preferences.json\n");
    d.write("private/diary.md", "not for the host\n");
    d.write(".delu/library/preferences.json", "mine\n");
    d.write("a.md", "# A\n");
    d.sync(0);
    assert_eq!(in_git(&remote), [".gitattributes", ".gitignore", "a.md"]);
}

/// The `.gitignore` of a new library says what the one list says, in git's words.
#[test]
fn the_librarys_gitignore_agrees_with_the_list() {
    const FOLDERS: &[&str] = &[
        "",
        "meta/",
        "meta/dev1/",
        "meta/dev1.tmp/",
        "trash/",
        "trash/9f2/",
        "themes/",
        "history/9f2/",
        "local/dev1/",
        "delu-sync-state/journal/",
        "graph/abc/",
    ];
    const NAMES: &[&str] = &[
        "format.json",
        ".gitignore",
        "07.json",
        "07.md",
        "index.json",
        "index.json.v5",
        "preferences.json",
        "a.corrupt-1",
        "a.tmp",
        "dev1.json.single",
        ".DS_Store",
        "Thumbs.db",
        ".delu-tmp-1-0",
        "a.md.delu-part",
    ];
    let dir = tempfile::tempdir().unwrap();
    let repo = git2::Repository::init(dir.path()).unwrap();
    // Not the ignore list of whoever runs the test.
    let none = dir.path().join("no-excludes");
    repo.config()
        .unwrap()
        .set_str("core.excludesfile", none.to_str().unwrap())
        .unwrap();
    let library = dir.path().join(".delu/library");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join(".gitignore"), delu_annot::library_gitignore()).unwrap();
    for folder in FOLDERS {
        for name in NAMES {
            let path = format!(".delu/library/{folder}{name}");
            assert_eq!(
                repo.is_path_ignored(&path).unwrap(),
                !delu_sync::is_synced(&path),
                "{path}"
            );
        }
    }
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
fn the_same_text_edited_twice_keeps_both_in_a_clash_at_the_path() {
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
    assert!(report.conflicts.is_empty(), "{report:?}");
    assert!(!report.needs_attention(), "{report:?}");

    let note = b.read("Essays/Plan.md");
    assert!(note.contains("<!-- delu-clash -->"), "{note}");
    assert!(
        note.contains("Laptop wording.") && note.contains("Phone wording."),
        "{note}"
    );
    let found = delu_sync::find_clashes(&note);
    assert_eq!(found.len(), 1, "{note}");
    assert_eq!(found[0].first, "Laptop wording.");
    assert_eq!(found[0].second, "Phone wording.");
    assert!(
        !note.contains("<<<<<<<") && !note.contains(">>>>>>>"),
        "no git markers: {note}"
    );
    assert!(!b.exists("Essays/Plan (conflict 2026-12-04 laptop).md"));

    // The laptop receives the same merged note byte for byte, and no copy exists.
    a.sync(12);
    assert_eq!(a.read("Essays/Plan.md"), note);
    assert!(!a.exists("Essays/Plan (conflict 2026-12-04 laptop).md"));
}

#[test]
fn an_old_clash_is_not_reported_again_on_a_clean_merge() {
    // Review M2: a clash pair already in the note must not be re-reported when
    // a later round merges cleanly around it.
    let (_remote, a, b) = pair(&[("Plan.md", PLAN)]);
    a.write(
        "Plan.md",
        "# Plan\n\nLaptop wording.\n\nSecond paragraph.\n",
    );
    b.write("Plan.md", "# Plan\n\nPhone wording.\n\nSecond paragraph.\n");
    a.sync(10);
    let r1 = b.sync(11);
    assert_eq!(r1.clashes, ["Plan.md".to_string()], "{r1:?}");
    a.sync(12);
    // Round two: each side appends a different tail, cleanly around the pair.
    let mut a_text = a.read("Plan.md");
    a_text.push_str("\nA tail.\n");
    a.write("Plan.md", &a_text);
    let mut b_text = b.read("Plan.md");
    b_text.push_str("\nB tail.\n");
    b.write("Plan.md", &b_text);
    a.sync(20);
    let r2 = b.sync(21);
    assert!(r2.clashes.is_empty(), "old clash re-reported: {r2:?}");
    assert!(r2.conflicts.is_empty(), "{r2:?}");
    let note = b.read("Plan.md");
    assert!(
        note.contains("<!-- delu-clash -->"),
        "pair preserved: {note}"
    );
    assert!(
        note.contains("A tail.") && note.contains("B tail."),
        "{note}"
    );
}

#[test]
fn clash_hook_runs_before_the_note_write() {
    // Review H2: the snapshot hook fires before checkout overwrites the note:
    // inside the hook, the on-disk text is still this device's pre-sync text.
    let (_remote, a, b) = pair(&[("Plan.md", PLAN)]);
    a.write(
        "Plan.md",
        "# Plan\n\nLaptop wording.\n\nSecond paragraph.\n",
    );
    b.write("Plan.md", "# Plan\n\nPhone wording.\n\nSecond paragraph.\n");
    a.sync(10);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen2 = seen.clone();
    let bpath = b.path("Plan.md");
    let hook = move |path: &str, _our: &str, local: &[u8], _their: &str, _remote: &[u8]| {
        let on_disk = std::fs::read_to_string(&bpath).unwrap_or_default();
        seen2.borrow_mut().push((
            path.to_string(),
            String::from_utf8_lossy(local).into_owned(),
            on_disk,
        ));
    };
    let report = b
        .vault
        .sync(
            &Credentials::none(),
            &SyncContext {
                now_secs: 11,
                date: "2026-12-04",
                on_clash: Some(&hook),
                on_presync: None,
            },
        )
        .unwrap();
    assert_eq!(report.clashes, ["Plan.md".to_string()], "{report:?}");
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(
        seen[0].1, seen[0].2,
        "hook saw pre-write text: {:?}",
        seen[0]
    );
    assert_eq!(seen[0].2, "# Plan\n\nPhone wording.\n\nSecond paragraph.\n");
    assert!(b.read("Plan.md").contains("<!-- delu-clash -->"));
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
fn other_text_files_merge_by_words() {
    // §4 (review M4): UTF-8 text that is not Markdown merges by words; rows
    // both sides appended are both kept, in device-name order, with no copy.
    let (_remote, a, b) = pair(&[("img/data.csv", "x,y\n1,2\n")]);
    a.write("img/data.csv", "x,y\n1,2\n3,4\n");
    b.write("img/data.csv", "x,y\n1,2\n5,6\n");
    a.sync(10);
    let report = b.sync(11);
    assert!(report.conflicts.is_empty(), "{report:?}");
    assert_eq!(b.read("img/data.csv"), "x,y\n1,2\n3,4\n5,6\n");
    assert!(!b.exists("img/data (conflict 2026-12-04 laptop).csv"));
    a.sync(12);
    assert_eq!(a.read("img/data.csv"), "x,y\n1,2\n3,4\n5,6\n");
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
    // §3.3 (slice 1): both-created inserts at one anchor keep both texts clean,
    // so nothing needs attention yet; slice 2 clash-marks this case.
    assert!(report.conflicts.is_empty(), "{report:?}");
    a.sync(2);
    assert!(a.exists("Only B.md"));
}

#[test]
fn a_second_clash_the_same_day_replaces_the_first_at_the_path() {
    let (_remote, a, b) = pair(&[("Plan.md", PLAN)]);
    a.write("Plan.md", "# Plan\n\nLaptop one.\n\nSecond paragraph.\n");
    b.write("Plan.md", "# Plan\n\nPhone one.\n\nSecond paragraph.\n");
    a.sync(10);
    b.sync(11);
    a.sync(12);
    // Round two, on top of the clash note: both sides rewrite it differently.
    a.write("Plan.md", "# Plan\n\nLaptop two.\n");
    b.write("Plan.md", "# Plan\n\nPhone two.\n");
    a.sync(20);
    let report = b.sync(21);
    assert!(report.conflicts.is_empty(), "{report:?}");
    let note = b.read("Plan.md");
    assert!(note.contains("<!-- delu-clash -->"), "{note}");
    assert!(
        note.contains("Laptop two.") && note.contains("Phone two."),
        "{note}"
    );
    assert!(!b.exists("Plan (conflict 2026-12-04 laptop).md"));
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
        Error::Locked("x".into()),
        Error::Unfinished("x".into()),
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

#[test]
fn unencrypted_and_password_carrying_remotes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    for url in [
        "http://git.example.org/me/notes.git",
        "git://git.example.org/me/notes.git",
        "https://me:ghp_abc@github.com/me/notes.git",
    ] {
        assert!(
            matches!(v.set_remote(url), Err(Error::BadRemote(_))),
            "{url}"
        );
    }
    assert_eq!(v.remote_url(), None, "nothing was stored");
    let config = fs::read_to_string(dir.path().join(".git/config")).unwrap();
    assert!(!config.contains("ghp_abc"));
    v.set_remote("https://github.com/me/notes.git").unwrap();
    assert!(v.remote_differs("git@github.com:me/notes.git"));
    assert!(!v.remote_differs("https://github.com/me/notes.git"));
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test ages a lock file on the real filesystem; native-only test"
)]
fn a_stale_lock_is_cleared_on_open_and_a_fresh_one_kept() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Plan.md"), PLAN).unwrap();
    let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    v.commit_pending(1_796_000_000).unwrap();
    drop(v);
    let lock = dir.path().join(".git/index.lock");
    let f = fs::File::create(&lock).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3_600))
        .unwrap();
    drop(f);
    let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    assert!(!lock.exists(), "a lock an hour old was left by a crash");
    fs::write(dir.path().join("Plan.md"), "# Plan\n\nChanged.\n").unwrap();
    assert!(v.commit_pending(1_796_000_060).unwrap().is_some());

    fs::File::create(&lock).unwrap();
    let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    assert!(lock.exists(), "a fresh lock belongs to a program at work");
    fs::write(dir.path().join("Plan.md"), "# Plan\n\nAgain.\n").unwrap();
    let err = v.commit_pending(1_796_000_120).unwrap_err();
    assert!(matches!(err, Error::Locked(_)), "{err:?}");
    fs::remove_file(&lock).unwrap();
}

#[test]
fn an_unfinished_merge_or_a_detached_head_stops_commit_and_sync() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Plan.md"), PLAN).unwrap();
    let v = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    let first = v.commit_pending(1_796_000_000).unwrap().unwrap();
    // A merge started by hand and left with conflict markers.
    fs::write(dir.path().join(".git/MERGE_HEAD"), format!("{first}\n")).unwrap();
    fs::write(
        dir.path().join("Plan.md"),
        "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n",
    )
    .unwrap();
    assert!(matches!(
        v.commit_pending(1_796_000_060),
        Err(Error::Unfinished(_))
    ));
    assert!(matches!(
        v.sync(&Credentials::none(), &ctx(60)),
        Err(Error::Unfinished(_))
    ));
    fs::remove_file(dir.path().join(".git/MERGE_HEAD")).unwrap();
    fs::write(dir.path().join("Plan.md"), PLAN).unwrap();

    let repo = git2::Repository::open(dir.path()).unwrap();
    repo.set_head_detached(git2::Oid::from_str(&first).unwrap())
        .unwrap();
    assert!(matches!(
        v.commit_pending(1_796_000_120),
        Err(Error::Unfinished(_))
    ));
}

#[test]
fn an_unreadable_attributes_file_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".gitattributes");
    fs::write(&path, b"*.bin binary \xff\n").unwrap();
    assert!(matches!(
        GitVault::open_or_init(dir.path(), GitConfig::new("laptop")),
        Err(Error::Busy)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"*.bin binary \xff\n");
}

#[test]
fn links_are_never_checked_out_as_links() {
    let dir = tempfile::tempdir().unwrap();
    GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    let repo = git2::Repository::open(dir.path()).unwrap();
    assert_eq!(
        repo.config().unwrap().get_bool("core.symlinks").ok(),
        Some(false)
    );
}
