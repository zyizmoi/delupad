//! Integration tests for `FsVault`: the public Vault behaviour on a real folder.

use std::fs;
use std::path::{Path, PathBuf};

use delu_native::{Error, FsVault};
use delu_ports::{PathError, PortError, Vault, VaultPath};
use futures::executor::block_on;
use tempfile::TempDir;

fn setup() -> (TempDir, FsVault) {
    let dir = tempfile::tempdir().expect("temp dir");
    let vault = FsVault::open(dir.path()).expect("open vault");
    (dir, vault)
}

fn path(s: &str) -> VaultPath {
    VaultPath::new(s).expect("valid test path")
}

/// Every entry under `dir`, as '/'-separated names relative to `dir`, sorted.
fn entries(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).expect("read dir") {
            let entry = entry.expect("entry");
            let full: PathBuf = entry.path();
            let rel = full.strip_prefix(base).expect("under base");
            out.push(rel.to_string_lossy().replace('\\', "/"));
            // file_type() does not follow links, so links out of the vault are not entered.
            if entry.file_type().expect("file type").is_dir() {
                walk(base, &full, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn list_names(vault: &FsVault, prefix: &str) -> Vec<String> {
    block_on(vault.list(prefix))
        .expect("list")
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn write_then_read_and_stat() {
    let (_dir, vault) = setup();
    block_on(vault.write(&path("Essays/Parking.md"), b"hello")).expect("write");
    assert_eq!(
        block_on(vault.read(&path("Essays/Parking.md"))).expect("read"),
        b"hello"
    );
    let meta = block_on(vault.stat(&path("Essays/Parking.md"))).expect("stat");
    assert_eq!(meta.len, 5);
    assert!(meta.modified_ms > 0);
}

#[test]
fn write_replaces_the_whole_content() {
    let (dir, vault) = setup();
    block_on(vault.write(&path("a.md"), b"a much longer first version")).expect("first");
    block_on(vault.write(&path("a.md"), b"short")).expect("second");
    assert_eq!(fs::read(dir.path().join("a.md")).expect("read"), b"short");
}

#[test]
fn atomic_write_leaves_no_partial_or_temporary_files() {
    let (dir, vault) = setup();
    for text in ["one", "two", "three"] {
        block_on(vault.write(&path("notes/a.md"), text.as_bytes())).expect("write");
    }
    assert_eq!(entries(dir.path()), ["notes", "notes/a.md"]);
}

#[test]
fn failed_write_leaves_the_target_and_no_temporary_file() {
    let (dir, vault) = setup();
    fs::create_dir_all(dir.path().join("notes").join("blocked.md")).expect("mkdir");
    let result = block_on(vault.write(&path("notes/blocked.md"), b"text"));
    assert!(matches!(result, Err(PortError::Io(_))), "{result:?}");
    assert_eq!(entries(dir.path()), ["notes", "notes/blocked.md"]);
}

#[test]
fn append_creates_the_file_and_its_folders_and_keeps_order() {
    let (dir, vault) = setup();
    let log = path(".delu/annotations/01JF.jsonl");
    block_on(vault.append(&log, b"{\"n\":1}\n")).expect("first");
    block_on(vault.append(&log, b"{\"n\":2}\n")).expect("second");
    assert_eq!(
        fs::read_to_string(dir.path().join(".delu/annotations/01JF.jsonl")).expect("read"),
        "{\"n\":1}\n{\"n\":2}\n"
    );
}

#[test]
fn an_append_after_a_torn_line_starts_a_line_of_its_own() {
    let (dir, vault) = setup();
    let log = path(".delu/annotations/torn.jsonl");
    let abs = dir.path().join(".delu/annotations/torn.jsonl");
    fs::create_dir_all(abs.parent().expect("folder")).expect("mkdir");
    // A crash cut the last record half-way.
    fs::write(&abs, "{\"n\":1}\n{\"n\":2").expect("seed");
    block_on(vault.append(&log, b"{\"n\":3}\n")).expect("append");
    assert_eq!(
        fs::read_to_string(&abs).expect("read"),
        "{\"n\":1}\n{\"n\":2\n{\"n\":3}\n"
    );
    // A note is appended to as it is: no newline is added.
    let note = path("a.md");
    block_on(vault.append(&note, b"one")).expect("a");
    block_on(vault.append(&note, b" two")).expect("b");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.md")).expect("read"),
        "one two"
    );
}

#[test]
fn appends_from_several_threads_never_interleave() {
    let (dir, vault) = setup();
    let log = path("log.jsonl");
    let line = "x".repeat(200);
    std::thread::scope(|s| {
        for t in 0..8 {
            let vault = &vault;
            let log = &log;
            let line = &line;
            s.spawn(move || {
                for i in 0..100 {
                    let record = format!("{t:02}-{i:03}-{line}\n");
                    block_on(vault.append(log, record.as_bytes())).expect("append");
                }
            });
        }
    });
    let text = fs::read_to_string(dir.path().join("log.jsonl")).expect("read");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 800);
    assert!(
        lines
            .iter()
            .all(|l| l.len() == 7 + 200 && l.ends_with(&line))
    );
}

#[test]
fn rename_moves_across_folders_and_creates_the_target_folder() {
    let (_dir, vault) = setup();
    block_on(vault.write(&path("a/x.md"), b"body")).expect("write");
    block_on(vault.rename(&path("a/x.md"), &path("b/c/y.md"))).expect("rename");
    assert_eq!(
        block_on(vault.read(&path("b/c/y.md"))).expect("read"),
        b"body"
    );
    assert_eq!(
        block_on(vault.read(&path("a/x.md"))),
        Err(PortError::NotFound("a/x.md".into()))
    );
}

#[test]
fn rename_refuses_to_overwrite_and_keeps_both_files() {
    let (_dir, vault) = setup();
    block_on(vault.write(&path("a.md"), b"A")).expect("write a");
    block_on(vault.write(&path("b.md"), b"B")).expect("write b");
    assert_eq!(
        block_on(vault.rename(&path("a.md"), &path("b.md"))),
        Err(PortError::AlreadyExists("b.md".into()))
    );
    assert_eq!(block_on(vault.read(&path("a.md"))).expect("a"), b"A");
    assert_eq!(block_on(vault.read(&path("b.md"))).expect("b"), b"B");
}

#[test]
fn rename_of_a_missing_file_is_not_found() {
    let (_dir, vault) = setup();
    assert_eq!(
        block_on(vault.rename(&path("nope.md"), &path("x.md"))),
        Err(PortError::NotFound("nope.md".into()))
    );
}

#[test]
fn remove_deletes_then_reports_not_found() {
    let (_dir, vault) = setup();
    block_on(vault.write(&path("gone.md"), b"x")).expect("write");
    block_on(vault.remove(&path("gone.md"))).expect("remove");
    assert_eq!(
        block_on(vault.remove(&path("gone.md"))),
        Err(PortError::NotFound("gone.md".into()))
    );
}

#[test]
fn missing_files_are_not_found_for_read_and_stat() {
    let (_dir, vault) = setup();
    assert_eq!(
        block_on(vault.read(&path("missing.md"))),
        Err(PortError::NotFound("missing.md".into()))
    );
    assert_eq!(
        block_on(vault.stat(&path("missing.md"))),
        Err(PortError::NotFound("missing.md".into()))
    );
}

#[test]
fn list_is_recursive_sorted_and_matches_whole_segments() {
    let (_dir, vault) = setup();
    for f in ["a/x.md", "a/b/y.md", "ab.md", "z.md"] {
        block_on(vault.write(&path(f), b"")).expect("write");
    }
    assert_eq!(
        list_names(&vault, ""),
        ["a/b/y.md", "a/x.md", "ab.md", "z.md"]
    );
    assert_eq!(list_names(&vault, "a"), ["a/b/y.md", "a/x.md"]);
    assert_eq!(list_names(&vault, "a/"), ["a/b/y.md", "a/x.md"]);
    assert_eq!(list_names(&vault, "nope"), Vec::<String>::new());
    assert_eq!(list_names(&vault, "z.md"), Vec::<String>::new());
}

#[test]
fn list_skips_git_folders() {
    let (dir, vault) = setup();
    fs::create_dir_all(dir.path().join(".git").join("objects")).expect("mkdir");
    fs::write(dir.path().join(".git").join("HEAD"), "ref").expect("write");
    block_on(vault.write(&path("note.md"), b"x")).expect("write");
    assert_eq!(list_names(&vault, ""), ["note.md"]);
}

#[test]
fn list_rejects_prefixes_that_are_not_vault_paths() {
    let (_dir, vault) = setup();
    assert_eq!(
        block_on(vault.list("../outside")).map(|_| ()),
        Err(PortError::Path(PathError::DotSegment))
    );
    assert_eq!(
        block_on(vault.list("/etc")).map(|_| ()),
        Err(PortError::Path(PathError::Absolute))
    );
}

#[test]
fn open_requires_an_existing_folder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let missing = dir.path().join("no-such-vault");
    assert!(matches!(FsVault::open(&missing), Err(Error::Open { .. })));

    let file = dir.path().join("file.md");
    fs::write(&file, "x").expect("write");
    assert!(matches!(FsVault::open(&file), Err(Error::NotADirectory(_))));
}

#[test]
fn root_is_the_canonical_folder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let vault = FsVault::open(dir.path()).expect("open");
    assert_eq!(
        vault.root(),
        fs::canonicalize(dir.path()).expect("canonical")
    );
}

#[cfg(unix)]
mod links {
    use std::fs;
    use std::os::unix::fs::symlink;

    use delu_ports::{PortError, Vault};
    use futures::executor::block_on;

    use super::{entries, list_names, path, setup};

    fn is_escape(result: &Result<impl std::fmt::Debug, PortError>) -> bool {
        matches!(result, Err(PortError::Io(m)) if m.contains("symbolic link"))
    }

    #[test]
    fn reads_through_a_link_out_are_refused() {
        let (dir, vault) = setup();
        let outside = tempfile::tempdir().expect("outside");
        fs::write(outside.path().join("secret.md"), "keep out").expect("write");
        symlink(outside.path().join("secret.md"), dir.path().join("link.md")).expect("link");
        let result = block_on(vault.read(&path("link.md")));
        assert!(is_escape(&result), "{result:?}");
    }

    #[test]
    fn writes_through_a_folder_link_out_are_refused() {
        let (dir, vault) = setup();
        let outside = tempfile::tempdir().expect("outside");
        symlink(outside.path(), dir.path().join("out")).expect("link");
        let result = block_on(vault.write(&path("out/new.md"), b"x"));
        assert!(is_escape(&result), "{result:?}");
        assert!(!outside.path().join("new.md").exists());
    }

    #[test]
    fn appends_and_removals_through_links_out_are_refused() {
        let (dir, vault) = setup();
        let outside = tempfile::tempdir().expect("outside");
        let target = outside.path().join("kept.md");
        fs::write(&target, "keep").expect("write");
        symlink(&target, dir.path().join("link.md")).expect("link");
        assert!(is_escape(&block_on(vault.append(&path("link.md"), b"x"))));
        assert!(is_escape(&block_on(vault.remove(&path("link.md")))));
        assert_eq!(fs::read_to_string(&target).expect("read"), "keep");
    }

    #[test]
    fn writing_through_an_inside_link_updates_the_note_and_keeps_the_link() {
        let (dir, vault) = setup();
        block_on(vault.write(&path("a.md"), b"old")).expect("write");
        symlink(dir.path().join("a.md"), dir.path().join("alias.md")).expect("link");
        block_on(vault.write(&path("alias.md"), b"new")).expect("write through link");
        assert_eq!(fs::read(dir.path().join("a.md")).expect("read"), b"new");
        let meta = fs::symlink_metadata(dir.path().join("alias.md")).expect("meta");
        assert!(meta.file_type().is_symlink(), "the link was replaced");
    }

    #[test]
    fn links_that_stay_inside_are_followed() {
        let (dir, vault) = setup();
        fs::create_dir(dir.path().join("real")).expect("mkdir");
        symlink(dir.path().join("real"), dir.path().join("alias")).expect("link");
        block_on(vault.write(&path("alias/x.md"), b"inside")).expect("write");
        assert_eq!(
            block_on(vault.read(&path("real/x.md"))).expect("read"),
            b"inside"
        );
    }

    #[test]
    fn listing_skips_links_that_leave_the_vault_and_folder_links() {
        let (dir, vault) = setup();
        let outside = tempfile::tempdir().expect("outside");
        fs::write(outside.path().join("secret.md"), "s").expect("write");
        block_on(vault.write(&path("a.md"), b"a")).expect("write");
        symlink(outside.path().join("secret.md"), dir.path().join("out.md")).expect("link");
        symlink(outside.path(), dir.path().join("outdir")).expect("link");
        symlink(dir.path().join("a.md"), dir.path().join("alias.md")).expect("link");
        assert_eq!(list_names(&vault, ""), ["a.md", "alias.md"]);
        assert_eq!(entries(dir.path()).len(), 4, "links are left in place");
    }
}

#[cfg(unix)]
#[test]
fn internal_files_are_owner_only_and_notes_keep_the_default_mode() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| fs::metadata(p).expect("meta").permissions().mode() & 0o777;
    let (dir, vault) = setup();
    block_on(vault.write(&path(".delu/voice/notes/a.json"), b"{}")).expect("write");
    block_on(vault.append(&path(".delu/log.jsonl"), b"x\n")).expect("append");
    block_on(vault.write(&path("Essays/a.md"), b"note")).expect("write note");
    assert_eq!(mode(&dir.path().join(".delu/voice/notes/a.json")), 0o600);
    assert_eq!(mode(&dir.path().join(".delu/log.jsonl")), 0o600);
    assert_eq!(mode(&dir.path().join(".delu/voice")), 0o700);
    // The note follows the umask (0644 under the usual 022), not 0600.
    assert_ne!(mode(&dir.path().join("Essays/a.md")), 0o600);
}
