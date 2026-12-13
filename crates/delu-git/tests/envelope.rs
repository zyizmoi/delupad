//! The git three-way merge path over the note envelope: BOM, mixed EOLs, and the UTF-16
//! refusal boundary (`text()` must stay `String::from_utf8(..).ok()`).
//!
//! The merge cases go through real temporary repositories and `merge_trees`, and every case
//! asserts its inputs are distinct, so a green run reaches `merge_markdown`.

#![cfg(not(target_arch = "wasm32"))]
// Reason: short names keep the scenario setups readable.
#![allow(clippy::many_single_char_names)]

use std::fs;
use std::path::Path;

use delu_git::{ConflictKind, Credentials, GitConfig, GitVault, Pulled, SyncBackend, SyncContext};
use tempfile::TempDir;

const DATE: &str = "2026-12-05";
const BOM: &str = "\u{feff}";

mod note_gen {
    use std::fmt::Write as _;

    pub const BOM: &str = "\u{feff}";

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Fm {
        None,
        Empty,
        Normal,
    }

    pub const FMS: [Fm; 3] = [Fm::None, Fm::Empty, Fm::Normal];

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum EolKind {
        Lf,
        Crlf,
        MixedFmLfBodyCrlf,
        MixedFmCrlfBodyLf,
    }

    pub const EOLS: [EolKind; 4] = [
        EolKind::Lf,
        EolKind::Crlf,
        EolKind::MixedFmLfBodyCrlf,
        EolKind::MixedFmCrlfBodyLf,
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Dims {
        pub bom: bool,
        pub fm: Fm,
        pub eol: EolKind,
    }

    impl Dims {
        #[must_use]
        pub fn name(self) -> String {
            format!("bom={} fm={:?} eol={:?}", self.bom, self.fm, self.eol)
        }

        fn fm_eol(self) -> &'static str {
            match self.eol {
                EolKind::Lf | EolKind::MixedFmLfBodyCrlf => "\n",
                EolKind::Crlf | EolKind::MixedFmCrlfBodyLf => "\r\n",
            }
        }

        fn body_eol(self) -> &'static str {
            match self.eol {
                EolKind::Lf | EolKind::MixedFmCrlfBodyLf => "\n",
                EolKind::Crlf | EolKind::MixedFmLfBodyCrlf => "\r\n",
            }
        }
    }

    /// `head`: 0 none, 1 ours, 2 theirs, 3 both. `body`: same.
    #[must_use]
    pub fn note(d: Dims, head: u8, body: u8) -> String {
        let eol = d.fm_eol();
        let mut s = String::new();
        if d.bom {
            s.push_str(BOM);
        }
        if d.fm != Fm::None {
            s.push_str("---");
            s.push_str(eol);
            if d.fm == Fm::Normal {
                let title = if head & 1 != 0 { "TO" } else { "T" };
                let status = if head & 2 != 0 { "done" } else { "draft" };
                let _ = write!(s, "title: {title}{eol}status: {status}{eol}");
            }
            s.push_str("---");
            s.push_str(eol);
        }
        if d.fm != Fm::None {
            s.push_str(d.body_eol());
        }
        let one = if body & 1 != 0 { "OneX." } else { "One." };
        let two = if body & 2 != 0 { "TwoX." } else { "Two." };
        s.push_str(one);
        s.push(' ');
        s.push_str(two);
        s.push_str(" [[Target]]");
        s.push_str(d.body_eol());
        s.push_str("Another line.");
        s.push_str(d.body_eol());
        s
    }

    /// Every small shape crossed, with edits that make both sides differ from base and from
    /// the expected union.
    #[must_use]
    pub fn cases() -> Vec<(Dims, String, String, String, String)> {
        let mut out: Vec<(Dims, String, String, String, String)> = Vec::new();
        for bom in [false, true] {
            for fm in FMS {
                for mut eol in EOLS {
                    // Without fences only the body's EOL exists; keep one spelling per byte shape.
                    if fm == Fm::None {
                        let d = Dims { bom, fm, eol };
                        eol = if d.body_eol() == "\r\n" {
                            EolKind::Crlf
                        } else {
                            EolKind::Lf
                        };
                    }
                    let d = Dims { bom, fm, eol };
                    if out.iter().any(|(seen, ..)| *seen == d) {
                        continue;
                    }
                    let (head, body) = if fm == Fm::Normal { (3, 3) } else { (0, 3) };
                    let base = note(d, 0, 0);
                    let ours = note(d, head & 1, body & 1);
                    let theirs = note(d, head & 2, body & 2);
                    let want = note(d, head, body);
                    assert_ne!(base, ours, "{}", d.name());
                    assert_ne!(base, theirs, "{}", d.name());
                    assert_ne!(ours, theirs, "{}", d.name());
                    assert_ne!(want, ours, "{}", d.name());
                    assert_ne!(want, theirs, "{}", d.name());
                    out.push((d, base, ours, theirs, want));
                }
            }
        }
        out
    }
}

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

    fn write_bytes(&self, rel: &str, bytes: &[u8]) {
        let p = self.path(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    fn read_bytes(&self, rel: &str) -> Vec<u8> {
        fs::read(self.path(rel)).unwrap()
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn exists(&self, rel: &str) -> bool {
        self.path(rel).is_file()
    }

    fn sync(&self, now: i64) -> delu_git::SyncReport {
        self.vault.sync(&Credentials::none(), &ctx(now)).unwrap()
    }
}

#[test]
fn every_generated_case_survives_the_git_three_way_merge() {
    let cases = note_gen::cases();
    let remote = bare();
    let a = Device::new("laptop", &remote);
    for (i, (_, base, _, _, _)) in cases.iter().enumerate() {
        a.write(&format!("Notes/case_{i:02}.md"), base);
    }
    a.sync(0);

    let b = Device::new("phone", &remote);
    assert_eq!(b.sync(1).pulled, Pulled::Updated);
    for (i, (_, base, _, _, _)) in cases.iter().enumerate() {
        assert_eq!(b.read(&format!("Notes/case_{i:02}.md")), *base);
    }

    for (i, (_, _, ours, _, _)) in cases.iter().enumerate() {
        a.write(&format!("Notes/case_{i:02}.md"), ours);
    }
    a.sync(2);
    for (i, (_, _, _, theirs, _)) in cases.iter().enumerate() {
        b.write(&format!("Notes/case_{i:02}.md"), theirs);
    }
    let report = b.sync(3);
    assert_eq!(report.pulled, Pulled::Merged, "{report:?}");
    assert!(!report.needs_attention(), "{report:?}");
    for (i, (d, _, _, _, want)) in cases.iter().enumerate() {
        let rel = format!("Notes/case_{i:02}.md");
        let got = b.read(&rel);
        assert_eq!(got, *want, "{}: merged bytes", d.name());
        assert_eq!(got.matches(BOM).count(), usize::from(d.bom), "{}", d.name());
    }

    // The other device converges on the same bytes.
    let report = a.sync(4);
    assert_eq!(report.pulled, Pulled::Updated, "{report:?}");
    for (i, (d, _, _, _, want)) in cases.iter().enumerate() {
        assert_eq!(
            a.read(&format!("Notes/case_{i:02}.md")),
            *want,
            "{}: converged",
            d.name()
        );
    }
}

#[test]
fn a_utf16_note_is_left_untouched_and_kept_on_both_sides() {
    let remote = bare();
    let a = Device::new("laptop", &remote);
    let laptop_utf16 = [0xFF, 0xFE, b'O', 0x00, b'n', 0x00, b'e', 0x00];
    a.write_bytes("Notes/Utf16.md", &laptop_utf16);
    a.write("Notes/Plain.md", "# Plain\n");
    a.sync(0);

    let b = Device::new("phone", &remote);
    assert_eq!(b.sync(1).pulled, Pulled::Updated);
    assert_eq!(b.read_bytes("Notes/Utf16.md"), laptop_utf16);

    let mut phone_utf16 = laptop_utf16.to_vec();
    phone_utf16.extend_from_slice(&[b'.', 0x00]);
    b.write_bytes("Notes/Utf16.md", &phone_utf16);
    // And a different, valid edit on the laptop side of the same path.
    let mut newer_laptop = laptop_utf16.to_vec();
    newer_laptop.extend_from_slice(&[b'!', 0x00]);
    a.write_bytes("Notes/Utf16.md", &newer_laptop);
    a.sync(2);

    let report = b.sync(3);
    assert!(
        report.needs_attention(),
        "a non-UTF-8 note must be reported: {report:?}"
    );
    assert_eq!(report.merged, Vec::<String>::new());
    let notice = report
        .conflicts
        .iter()
        .find(|c| c.path == "Notes/Utf16.md")
        .expect("the UTF-16 note needs attention");
    assert_eq!(notice.kind, ConflictKind::FileEditedOnBoth);
    // Ours is not decoded or rewritten; theirs is kept as a byte-identical copy.
    assert_eq!(b.read_bytes("Notes/Utf16.md"), phone_utf16);
    let copy = notice.copy.clone().expect("a conflict copy");
    assert_eq!(b.read_bytes(&copy), newer_laptop);
    assert!(b.exists("Notes/Plain.md"));
}

#[test]
fn a_bom_only_note_merges_without_gaining_a_second_bom() {
    let remote = bare();
    let a = Device::new("laptop", &remote);
    a.write("Notes/Empty.md", BOM);
    a.sync(0);
    let b = Device::new("phone", &remote);
    b.sync(1);
    assert_eq!(b.read_bytes("Notes/Empty.md"), BOM.as_bytes());
    a.write("Notes/Empty.md", &format!("{BOM}laptop"));
    b.write("Notes/Empty.md", &format!("{BOM}phone"));
    a.sync(2);
    let report = b.sync(3);
    let got = b.read("Notes/Empty.md");
    // The whole note was edited on both sides: a conflict callout, one BOM, no duplicate.
    assert!(
        report.needs_attention() || !report.merged.is_empty(),
        "{report:?}"
    );
    assert_eq!(got.matches(BOM).count(), 1, "{got:?}");
    assert!(got.starts_with(BOM), "{got:?}");
    assert!(!got[3..].contains(BOM), "{got:?}");
}

#[test]
fn generated_inputs_are_distinct() {
    let cases = note_gen::cases();
    assert_ne!(cases.len(), 0);
    let mut triples: Vec<_> = cases
        .iter()
        .map(|(_, b, o, t, _)| (b.as_str(), o.as_str(), t.as_str()))
        .collect();
    let before = triples.len();
    triples.sort_unstable();
    triples.dedup();
    assert_eq!(before, triples.len(), "two cases share their inputs");
    assert_eq!(
        cases.len(),
        2 * (2 + 4 + 4),
        "the canonical cross product is expected"
    );
    let _ = Path::new(".");
}
