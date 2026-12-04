//! A rename or a move rewrites every [[link]] to the note in the whole library, across its folders
//! (the way the app follows one, `Workspace::open_relative`), byte for byte but for the link target; the
//! rewrite is one undoable gesture, and an editor that still holds the old links cannot write them back.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;
use std::path::PathBuf;

struct Lib {
    dir: PathBuf,
    s: Store,
}

impl Drop for Lib {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Lib {
    /// A library of the files given, as (relative path, text); no `.obsidian`, so the library is the vault.
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("delu-relink-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        for (rel, text) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().expect("parent")).expect("folder");
            std::fs::write(p, text).expect("file");
        }
        let mut s = Store::open_at(dir.clone()).expect("open");
        s.list();
        Self { dir, s }
    }

    fn id(&mut self, rel: &str) -> String {
        self.s
            .list()
            .into_iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("no {rel} in the library"))
            .id
    }

    fn text(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    /// The file's bytes, as text (every file here is UTF-8), so a difference reads.
    fn bytes(&self, rel: &str) -> String {
        String::from_utf8(
            std::fs::read(self.dir.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}")),
        )
        .expect("utf-8")
    }
}

/// Every form of a link to `Essays/Note.md`, from a folder of its own.
const TODAY: &str = "---\ntags: [daily]\nrelated: \"[[Note]]\"\n---\n# Today\n\n- plain [[Note]]\n- alias [[Note|the note]]\n- heading [[Note#Goals]]\n- both [[Note#Goals|see goals]]\n- embed ![[Note]]\n- section ![[Note#Goals]]\n- path [[Essays/Note]]\n- path alias [[Essays/Note|essay]]\n- path heading [[Essays/Note#Goals]]\n- shouted [[NOTE|x]] and [[note]]\n- extension [[Note.md]]\n- other [[Notebook]] and [[Elsewhere]]\n- `[[Note]]` in code\n\n```\n[[Note]]\n```\n";

const NOTE: &str = "# Note\n\nThe body.\n";

fn base() -> Vec<(&'static str, &'static str)> {
    vec![("Essays/Note.md", NOTE), ("Journal/Today.md", TODAY)]
}

#[test]
fn a_rename_rewrites_every_form_of_link_in_other_folders() {
    let mut lib = Lib::new("forms", &base());
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert!(lib.dir.join("Essays/Renamed.md").is_file());
    let want = "---\ntags: [daily]\nrelated: \"[[Note]]\"\n---\n# Today\n\n- plain [[Renamed]]\n- alias [[Renamed|the note]]\n- heading [[Renamed#Goals]]\n- both [[Renamed#Goals|see goals]]\n- embed ![[Renamed]]\n- section ![[Renamed#Goals]]\n- path [[Essays/Renamed]]\n- path alias [[Essays/Renamed|essay]]\n- path heading [[Essays/Renamed#Goals]]\n- shouted [[Renamed|x]] and [[Renamed]]\n- extension [[Renamed.md]]\n- other [[Notebook]] and [[Elsewhere]]\n- `[[Note]]` in code\n\n```\n[[Note]]\n```\n";
    assert_eq!(lib.text("Journal/Today.md"), want);
}

#[test]
fn line_endings_front_matter_and_a_missing_final_newline_stay() {
    let crlf = "---\r\ntitle: Daily log\r\naliases: [\"[[Note]]\"]\r\n---\r\nSee [[Note|n]]\r\nand ![[Note]]\r\nend [[Essays/Note]]";
    let mut lib = Lib::new(
        "bytes",
        &[("Essays/Note.md", NOTE), ("Journal/Log.md", crlf)],
    );
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert_eq!(
        lib.text("Journal/Log.md"),
        "---\r\ntitle: Daily log\r\naliases: [\"[[Note]]\"]\r\n---\r\nSee [[Renamed|n]]\r\nand ![[Renamed]]\r\nend [[Essays/Renamed]]"
    );
}

#[test]
fn a_move_into_another_folder_rewrites_the_path_links_only() {
    let mut lib = Lib::new("move", &base());
    let note = lib.id("Essays/Note.md");
    let archive = lib.s.create_folder("Archive", None).expect("folder");
    lib.s.set_parent(&note, Some(&archive)).expect("move");
    assert!(lib.dir.join("Archive/Note.md").is_file());
    // A name alone still reads the same wherever the note is; the path forms follow it.
    let want = TODAY
        .replace("[[Essays/Note]]", "[[Archive/Note]]")
        .replace("[[Essays/Note|essay]]", "[[Archive/Note|essay]]")
        .replace("[[Essays/Note#Goals]]", "[[Archive/Note#Goals]]");
    assert_eq!(lib.text("Journal/Today.md"), want);
}

#[test]
fn a_folder_rename_rewrites_path_qualified_links() {
    let mut lib = Lib::new("folder", &base());
    let essays = lib.id("Essays");
    lib.s.rename(&essays, "Writing").expect("rename");
    assert!(lib.dir.join("Writing/Note.md").is_file());
    let want = TODAY
        .replace("[[Essays/Note]]", "[[Writing/Note]]")
        .replace("[[Essays/Note|essay]]", "[[Writing/Note|essay]]")
        .replace("[[Essays/Note#Goals]]", "[[Writing/Note#Goals]]");
    assert_eq!(lib.text("Journal/Today.md"), want);
}

#[test]
fn a_link_that_reads_as_another_note_of_the_same_name_is_left_alone() {
    let from_journal = "Plan [[Plan]] and [[Plan|p]]\n";
    let from_archive = "Plan [[Plan]]\n";
    let mut lib = Lib::new(
        "same-stem",
        &[
            ("Notes/Plan.md", "notes plan\n"),
            ("Archive/Plan.md", "archive plan\n"),
            ("Archive/Look.md", from_archive),
            ("Journal/Today.md", from_journal),
        ],
    );
    // From Journal, the shorter path is Notes/Plan.md; from Archive, its own folder comes first.
    let archive_plan = lib.id("Archive/Plan.md");
    lib.s.rename(&archive_plan, "Plan B").expect("rename");
    assert_eq!(lib.text("Journal/Today.md"), from_journal);
    assert_eq!(lib.text("Archive/Look.md"), "Plan [[Plan B]]\n");
    let notes_plan = lib.id("Notes/Plan.md");
    lib.s.rename(&notes_plan, "Roadmap").expect("rename");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "Plan [[Roadmap]] and [[Roadmap|p]]\n"
    );
    assert_eq!(lib.text("Archive/Look.md"), "Plan [[Plan B]]\n");
}

#[test]
fn a_move_that_keeps_every_link_reading_the_same_writes_nothing() {
    let mut lib = Lib::new("same", &base());
    let note = lib.id("Essays/Note.md");
    let before = lib.bytes("Journal/Today.md");
    let modified = std::fs::metadata(lib.dir.join("Journal/Today.md"))
        .and_then(|m| m.modified())
        .expect("mtime");
    // Back into the same place: nothing moves, nothing is rewritten.
    let parent = lib.id("Essays");
    lib.s.set_parent(&note, Some(&parent)).expect("same place");
    assert_eq!(lib.bytes("Journal/Today.md"), before);
    let after = std::fs::metadata(lib.dir.join("Journal/Today.md"))
        .and_then(|m| m.modified())
        .expect("mtime");
    assert_eq!(modified, after);
}

/// `doc` with `text` typed at the end of its last paragraph.
fn typed(doc: &Document, text: &str) -> Document {
    let i = doc
        .blocks
        .iter()
        .rposition(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
        .expect("a paragraph");
    let n = doc.blocks[i].text.len();
    let mut core = Core::new(doc.clone());
    let at = core.doc.blocks[i].id;
    core.sel = Selection::caret(Pos::new(at, n));
    core.insert_text(text);
    core.doc.clone()
}

fn open_in_a_window(lib: &mut Lib, rel: &str) -> (String, Document) {
    let id = lib.id(rel);
    let doc = lib.s.load_for_edit(&id, false).expect("load");
    (id, doc)
}

/// A second window has the linking note open and types in it, still holding the old link: its save
/// must not write the old link back over the rewrite, and what it typed must not be lost.
#[test]
fn an_open_editor_saving_old_links_does_not_undo_the_rewrite() {
    let mut lib = Lib::new(
        "open-save",
        &[
            ("Essays/Note.md", NOTE),
            (
                "Journal/Today.md",
                "# Today\n\nsee [[Note|the note]] and ![[Note]]\n",
            ),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let stale = typed(&doc, " more");
    lib.s.save_editor(&today, &stale).expect("save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Renamed|the note]] and ![[Renamed]] more\n"
    );
}

/// The background save of the other window took its text before the rename and lands after it.
#[test]
fn a_background_save_from_before_the_rename_cannot_write_the_old_links_back() {
    let mut lib = Lib::new(
        "open-job",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee [[Note]]\n"),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let mut job = lib.s.save_writer(&today);
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let _ = job.save_editor_naming_later(&today, &typed(&doc, " more"));
    assert_eq!(lib.text("Journal/Today.md"), "# Today\n\nsee [[Renamed]]\n");
}

/// A window that holds the note clean takes the rewritten file in.
#[test]
fn a_clean_open_editor_takes_the_rewritten_links() {
    let mut lib = Lib::new(
        "open-clean",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee [[Note]]\n"),
        ],
    );
    let (today, _doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let doc = lib
        .s
        .refresh_external(&today)
        .expect("refresh")
        .expect("the file changed");
    assert!(
        doc.links().iter().any(|l| l == "delu-wiki:Renamed"),
        "{:?}",
        doc.links()
    );
}

fn undo_and_redo(name: &str, gesture: impl Fn(&mut Lib)) {
    let mut lib = Lib::new(name, &base());
    let tree = ["Journal/Today.md", "Essays/Note.md"];
    let before: Vec<String> = tree.iter().map(|r| lib.bytes(r)).collect();
    let journal = lib.s.track_file_changes();
    gesture(&mut lib);
    let changes = journal.take();
    assert!(!changes.is_empty(), "the gesture was not journaled");
    let after = lib.bytes("Journal/Today.md");
    assert_ne!(after, before[0], "the gesture rewrote nothing");
    lib.s.apply_file_history(&changes, false).expect("undo");
    for (rel, bytes) in tree.iter().zip(&before) {
        assert_eq!(&lib.bytes(rel), bytes, "{rel} after undo");
    }
    lib.s.apply_file_history(&changes, true).expect("redo");
    assert_eq!(lib.bytes("Journal/Today.md"), after, "after redo");
}

#[test]
fn undoing_a_rename_gives_back_every_file_byte_for_byte() {
    undo_and_redo("undo-rename", |lib| {
        let note = lib.id("Essays/Note.md");
        lib.s.rename(&note, "Renamed").expect("rename");
    });
}

#[test]
fn undoing_a_folder_move_gives_back_every_file_byte_for_byte() {
    undo_and_redo("undo-move", |lib| {
        let note = lib.id("Essays/Note.md");
        let archive = lib.s.create_folder("Archive", None).expect("folder");
        lib.s.set_parent(&note, Some(&archive)).expect("move");
    });
}

#[test]
fn undoing_a_folder_rename_gives_back_every_file_byte_for_byte() {
    undo_and_redo("undo-folder", |lib| {
        let essays = lib.id("Essays");
        lib.s.rename(&essays, "Writing").expect("rename");
    });
}

/// The undo of a rename never overwrites what was typed in a linking note afterwards.
#[test]
fn an_undo_leaves_a_note_edited_since_alone_beyond_its_links() {
    let mut lib = Lib::new("undo-edited", &base());
    let journal = lib.s.track_file_changes();
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let changes = journal.take();
    let edited = lib
        .text("Journal/Today.md")
        .replace("# Today", "# Today, edited");
    std::fs::write(lib.dir.join("Journal/Today.md"), &edited).expect("edit");
    lib.s.apply_file_history(&changes, false).expect("undo");
    let text = lib.text("Journal/Today.md");
    assert!(
        text.contains("# Today, edited"),
        "the edit was lost: {text}"
    );
    assert!(
        text.contains("- plain [[Note]]"),
        "the link did not come back: {text}"
    );
}

/// The editor that missed the rewrite is told what to follow, once, whether the file was rewritten
/// under it or a save of its own wrote the new links for it; what it typed stays.
#[test]
fn an_editor_that_missed_the_rewrite_follows_it_once() {
    let mut lib = Lib::new(
        "follow",
        &[
            ("Essays/Note.md", NOTE),
            (
                "Journal/Today.md",
                "# Today\n\nsee [[Note#Goals|goals]] and [[Note]] and ![[Note]]\n",
            ),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let relinks = lib
        .s
        .follow_relinks(&today)
        .expect("the rewrite is followed");
    assert_eq!(
        relinks.wikis.get("Note").map(String::as_str),
        Some("Renamed")
    );
    assert_eq!(
        relinks.url("delu-wiki:Note#Goals|goals").as_deref(),
        Some("delu-wiki:Renamed#Goals|goals")
    );
    assert!(lib.s.follow_relinks(&today).is_none(), "told once");
    let mut core = Core::new(typed(&doc, " more"));
    assert!(core.relink(&relinks));
    lib.s.save_editor(&today, &core.doc).expect("save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Renamed#Goals|goals]] and [[Renamed]] and ![[Renamed]] more\n"
    );
}

#[test]
fn a_save_that_wrote_the_new_links_still_tells_the_editor() {
    let mut lib = Lib::new(
        "follow-save",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee [[Note]]\n"),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    lib.s
        .save_editor(&today, &typed(&doc, " more"))
        .expect("save");
    let relinks = lib
        .s
        .follow_relinks(&today)
        .expect("the editor is still to follow");
    assert_eq!(
        relinks.wikis.get("Note").map(String::as_str),
        Some("Renamed")
    );
    assert!(lib.s.follow_relinks(&today).is_none());
}
