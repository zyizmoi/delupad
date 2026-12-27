//! A device that joins with a copy of the library has every app file too, some of them older.
//! It adds no files of the app's own making, and a note never waits for the app's files.

use super::*;

const SHARD: &str = ".delu/library/meta/laptop/05.json";
const DEVICE: &str = ".delu/library/meta/laptop/device.json";

fn shard(path: &str, stamp: u64) -> String {
    format!("{{\"v\":1,\"items\":{{\"n\":{{\"path\":[\"{path}\",{stamp}]}}}}}}")
}

#[test]
fn joining_with_an_older_copy_makes_no_second_file() {
    let h = Harness::new();
    let mut s = Stores::new();
    let synced = [
        ("a.md", "one\n".to_owned()),
        (SHARD, shard("new.md", 2)),
        (DEVICE, r#"{"id":"laptop","name":"Laptop"}"#.to_owned()),
        (".delu/library/.gitignore", "/*\n".to_owned()),
        (
            ".delu/graph/places.json",
            r#"{"aliases":{"a.md":"b.md"}}"#.to_owned(),
        ),
        (".delu/folder-order", "a\nb\n".to_owned()),
    ];
    let older = [
        ("a.md", "one\n".to_owned()),
        (SHARD, shard("old.md", 1)),
        (DEVICE, r#"{"id":"laptop","name":"Old"}"#.to_owned()),
        (".delu/library/.gitignore", "*\n".to_owned()),
        (
            ".delu/graph/places.json",
            r#"{"aliases":{"c.md":"d.md"}}"#.to_owned(),
        ),
        (".delu/folder-order", "b\nmine\n".to_owned()),
    ];
    for (path, text) in &synced {
        seed(&s.vault_a, path, text.as_bytes());
    }
    for (path, text) in &older {
        seed(&s.vault_b, path, text.as_bytes());
    }
    let mut pair = paired(&h, &mut s);
    let report = round(&mut pair.b);
    assert!(report.skip_reasons.is_empty(), "{:?}", report.skip_reasons);
    // Only what joins two versions is sent: the shard, the device and the rules are theirs.
    assert_eq!(report.upload.map(|u| u.total), Some(2));
    round(&mut pair.a);

    for vault in [pair.vault_a, pair.vault_b] {
        assert_eq!(files_in(vault).len(), synced.len(), "{:?}", files_in(vault));
        for (path, text) in &synced[..4] {
            assert_eq!(&read_text(vault, path), text, "{path}");
        }
        let places = read_text(vault, ".delu/graph/places.json");
        assert!(
            places.contains("b.md") && places.contains("d.md"),
            "{places}"
        );
        assert_eq!(read_text(vault, ".delu/folder-order"), "a\nb\nmine\n");
    }
}

/// Writes `count` of the app's own files, each one of a kind.
fn own_files(vault: &MemoryVault, count: usize) {
    for n in 0..count {
        let path = format!(".delu/drafts/{n:03}");
        seed(vault, &path, format!("draft {n}\n").as_bytes());
    }
}

fn own_count(vault: &MemoryVault) -> usize {
    files_in(vault)
        .iter()
        .filter(|p| p.starts_with(".delu/drafts/"))
        .count()
}

#[test]
fn a_note_does_not_wait_for_the_apps_own_files() {
    let h = Harness::new();
    let mut s = Stores::new();
    let mut pair = synced_pair(&h, &mut s, &["a.md"]);
    own_files(pair.vault_a, 120);
    seed(pair.vault_a, "z.md", b"written meanwhile\n");

    let report = round(&mut pair.a);
    assert!(report.more);
    assert_eq!(report.upload.map(|u| u.total), Some(51));
    round(&mut pair.b);
    assert_eq!(read_text(pair.vault_b, "z.md"), "written meanwhile\n");
    assert_eq!(own_count(pair.vault_b), 50);

    // The server takes 120 files a minute from a library.
    h.wait_a_minute();
    assert!(round(&mut pair.a).more);
    let last = round(&mut pair.a);
    assert!(!last.more);
    assert!(last.published.is_some());
    assert_eq!(last.upload.map(|u| u.total), Some(20));
    round(&mut pair.b);
    assert_eq!(own_count(pair.vault_b), 120);
    assert_eq!(
        own_count(pair.vault_a),
        120,
        "a file that waits is not deleted"
    );
}

#[test]
fn a_rename_goes_whole_while_own_files_wait() {
    let h = Harness::new();
    let mut s = Stores::new();
    let mut pair = synced_pair(&h, &mut s, &["a.md"]);
    own_files(pair.vault_a, 80);
    let text = read(pair.vault_a, "a.md").expect("the note");
    futures::executor::block_on(pair.vault_a.rename(
        &VaultPath::new("a.md").unwrap(),
        &VaultPath::new("renamed.md").unwrap(),
    ))
    .unwrap();

    assert!(round(&mut pair.a).more);
    let report = round(&mut pair.b);
    // A person gets the note under its new name in one step, and no notice of a deletion.
    assert!(report.remote_deletes.is_empty(), "a rename is no delete");
    assert_eq!(read(pair.vault_b, "a.md"), None);
    assert_eq!(read(pair.vault_b, "renamed.md"), Some(text));
}
