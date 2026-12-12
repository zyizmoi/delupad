//! The library's refusal of files that are not UTF-8 (`docs/design/non-utf8-warning.md` §8.8):
//! the accessor, the typed read error, the edges that are text, and that nothing writes them.

use delu_doc::not_utf8::{NOT_UTF8_BADGE, NOT_UTF8_LABEL, NotUtf8};
use delu_doc::store::Store;
use std::path::PathBuf;

/// UTF-16LE with its BOM: `FF FE` is invalid UTF-8, so the file is refused, not decoded.
fn utf16(text: &str) -> Vec<u8> {
    let mut out = vec![0xff, 0xfe];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

struct Lib {
    dir: PathBuf,
    store: Store,
}

/// Names the test libraries. The tests of one binary run in parallel, and the wall clock's
/// tick is far coarser than a test's start (the same `SystemTime::now()` comes back to many
/// calls), so a time-stamped name let two of them share one directory: one test rewrote the
/// other's `Draft.md`, and a refusal was missing in one and stale in the other (CI 3beea7eb).
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Lib {
    fn new(files: &[(&str, &[u8])]) -> Self {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("delu-not-utf8-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("library");
        for (rel, bytes) in files {
            let p = dir.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).expect("folder");
            }
            std::fs::write(&p, bytes).expect("file");
        }
        let store = Store::open_at(dir.clone()).expect("open");
        Self { dir, store }
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        std::fs::write(self.dir.join(rel), bytes).expect("write");
    }
}

impl Drop for Lib {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_utf16_note_is_left_out_of_the_list_and_reported() {
    let mut lib = Lib::new(&[
        (
            "Good.md",
            b"# Good\n\nCities copy the same parking quota.\n",
        ),
        ("Essays/Draft.md", &utf16("# Draft\n\nHalf a thought.\n")),
    ]);
    let entries = lib.store.list();
    let titles: Vec<&str> = entries.iter().map(|e| e.title.as_str()).collect();
    assert!(titles.contains(&"Good"), "{titles:?}");
    assert!(
        !titles.contains(&"Draft"),
        "the refused file is not a note: {titles:?}"
    );
    let refused = lib.store.not_utf8();
    assert_eq!(refused.len(), 1, "{refused:?}");
    let f = &refused[0];
    assert_eq!(f.rel, "Essays/Draft.md");
    assert_eq!(f.name, "Draft.md");
    assert!(!f.id.is_empty());
    assert_eq!(f.path, lib.dir.join("Essays/Draft.md"));
    assert_eq!(
        f.bytes,
        std::fs::metadata(&f.path).unwrap().len(),
        "the size at the read"
    );
    assert!(f.modified > 0, "the stamp the dialog's facts show");
    // The bytes are exactly as another program left them.
    assert_eq!(
        std::fs::read(&f.path).unwrap(),
        utf16("# Draft\n\nHalf a thought.\n")
    );
}

#[test]
fn the_read_error_is_the_typed_not_utf8() {
    let mut lib = Lib::new(&[("Draft.md", &utf16("Draft"))]);
    let _ = lib.store.list();
    let id = lib.store.not_utf8()[0].id.clone();
    let err = lib.store.load(&id).expect_err("not text");
    assert!(
        err.downcast_ref::<NotUtf8>().is_some(),
        "what the window matches on: {err:?}"
    );
    // A missing file is its own error, not a refusal: it may come back.
    std::fs::remove_file(lib.dir.join("Draft.md")).unwrap();
    let err = lib.store.load(&id).expect_err("gone");
    assert!(err.downcast_ref::<NotUtf8>().is_none(), "{err:?}");
}

#[test]
fn a_utf8_bom_and_a_mid_file_fe_ff_are_not_refused() {
    let mut lib = Lib::new(&[
        ("Bom.md", "\u{feff}# Bom\n".as_bytes()),
        ("Mid.md", "one \u{feff} two\n".as_bytes()),
    ]);
    let entries = lib.store.list();
    let mut titles: Vec<&str> = entries.iter().map(|e| e.title.as_str()).collect();
    titles.sort();
    assert_eq!(titles, ["Bom", "Mid"]);
    assert!(lib.store.not_utf8().is_empty());
}

#[test]
fn the_refusal_clears_when_the_file_becomes_utf8() {
    let mut lib = Lib::new(&[("Draft.md", &utf16("Draft")), ("Good.md", b"# Good\n")]);
    let _ = lib.store.list();
    let refused = lib.store.not_utf8()[0].clone();
    lib.write("Draft.md", b"# Draft\n\nNow text.\n");
    let entries = lib.store.list();
    assert!(
        lib.store.not_utf8().is_empty(),
        "{:?}",
        lib.store.not_utf8()
    );
    let listed = entries
        .iter()
        .find(|e| e.id == refused.id)
        .expect("listed under its id");
    assert_eq!(listed.title, "Draft");
    assert!(lib.store.load(&refused.id).is_ok());
}

#[test]
fn mark_not_utf8_reports_an_open_that_failed() {
    let mut lib = Lib::new(&[("Parking.md", b"# Parking\n")]);
    let entries = lib.store.list();
    let id = entries[0].id.clone();
    // Another program replaced the file after the list.
    lib.write("Parking.md", &utf16("Parking"));
    let f = lib.store.mark_not_utf8(&id).expect("an indexed file");
    assert_eq!(
        (f.rel.as_str(), f.name.as_str()),
        ("Parking.md", "Parking.md")
    );
    assert_eq!(f.path, lib.dir.join("Parking.md"));
    assert_eq!(f.bytes, std::fs::metadata(&f.path).unwrap().len());
    assert_eq!(lib.store.not_utf8().len(), 1);
    assert_eq!(lib.store.not_utf8()[0], f);
    assert_eq!(lib.store.not_utf8_for(&id), Some(&f));
    // An id the index does not know has no path to report.
    assert!(lib.store.mark_not_utf8("no-such-id").is_none());
}

#[test]
fn nothing_writes_a_refused_file() {
    let mut lib = Lib::new(&[("Draft.md", &utf16("Draft"))]);
    let bytes = utf16("Draft");
    let _ = lib.store.list();
    let id = lib.store.not_utf8()[0].id.clone();
    let _ = lib.store.load(&id);
    let _ = lib.store.mark_not_utf8(&id);
    let path = lib.dir.join("Draft.md");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_binary_attachment_is_not_in_the_group() {
    let mut lib = Lib::new(&[
        (
            "pic.png",
            &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0xff, 0x00],
        ),
        ("weird.md", &[0x00, 0xff, 0xfe, 0x80]),
        ("Note.md", b"# Note\n"),
    ]);
    let entries = lib.store.list();
    assert!(entries.iter().any(|e| e.title == "Note"));
    assert!(!entries.iter().any(|e| e.title == "pic"));
    let refused = lib.store.not_utf8();
    assert_eq!(
        refused.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(),
        ["weird.md"],
        "{refused:?}"
    );
}

/// The copy on the four surfaces is one string, and it is the one the design names (§6).
#[test]
fn the_labels_are_the_ones_the_surfaces_show() {
    assert_eq!(NOT_UTF8_LABEL, "Not UTF-8 — left untouched");
    assert_eq!(NOT_UTF8_BADGE, "Not UTF-8");
}

/// C04-01: a note another app rewrote as UTF-16 while its history was open is not overwritten by a
/// restore (or a pick) that read it as empty: the call fails and the bytes stay.
#[test]
fn restore_and_replace_leave_a_file_that_became_utf16() {
    let mut lib = Lib::new(&[("Note.md", b"First.\n")]);
    let id = lib
        .store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Note.md")
        .expect("listed")
        .id;
    assert!(lib.store.save_version_now(&id).expect("version"));
    let name = lib.store.versions(&id)[0].name.clone();
    let elsewhere = utf16("Elsewhere.\n");
    lib.write("Note.md", &elsewhere);
    assert!(lib.store.restore_version(&id, &name).is_err());
    assert_eq!(
        std::fs::read(lib.dir.join("Note.md")).expect("read"),
        elsewhere
    );
    assert!(lib.store.replace_text(&id, "Picked.\n", "").is_err());
    assert_eq!(
        std::fs::read(lib.dir.join("Note.md")).expect("read"),
        elsewhere
    );
}
