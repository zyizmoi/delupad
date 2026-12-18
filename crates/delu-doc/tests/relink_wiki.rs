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
    let want = "---\ntags: [daily]\nrelated: \"[[Renamed]]\"\n---\n# Today\n\n- plain [[Renamed]]\n- alias [[Renamed|the note]]\n- heading [[Renamed#Goals]]\n- both [[Renamed#Goals|see goals]]\n- embed ![[Renamed]]\n- section ![[Renamed#Goals]]\n- path [[Essays/Renamed]]\n- path alias [[Essays/Renamed|essay]]\n- path heading [[Essays/Renamed#Goals]]\n- shouted [[Renamed|x]] and [[Renamed]]\n- extension [[Renamed.md]]\n- other [[Notebook]] and [[Elsewhere]]\n- `[[Note]]` in code\n\n```\n[[Note]]\n```\n";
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
        "---\r\ntitle: Daily log\r\naliases: [\"[[Renamed]]\"]\r\n---\r\nSee [[Renamed|n]]\r\nand ![[Renamed]]\r\nend [[Essays/Renamed]]"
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

/// A background save took its text after the rename's rewrite has been made but before the editor
/// followed it: the file now holds more than the links apart from the editor's baseline, so the next
/// save cannot tell a rewrite from an edit by comparing them. It must still write the new link.
#[test]
fn a_late_background_save_does_not_make_the_next_save_write_the_old_link_back() {
    let mut lib = Lib::new(
        "late-job",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee [[Note]]\n"),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let n = lib.s.writes();
    let mut job = lib.s.save_writer(&today);
    job.save_editor_naming_later(&today, &typed(&doc, " one"))
        .expect("the job's save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Note]] one\n"
    );
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Renamed]] one\n"
    );
    lib.s.adopt_saved(n, &today, job);
    lib.s
        .save_editor(&today, &typed(&doc, " one two"))
        .expect("the editor's save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Renamed]] one two\n"
    );
}

/// A file of every kind of Markdown a link can be near: only the targets of the links that are links
/// (in the front matter's properties too) are rewritten. Code (indented, fenced, tilde, inline), math and HTML comments are not links, and the
/// lists, blank lines and spacing around them are the user's.
const MIXED: &str = "---\ntitle: Mixed\nrelated: \"[[Note]]\"\n---\n# Mixed\n\n- plain [[Note]]\n- spaced [[ Note ]]\n- lower [[note]]\n- extension [[Note.MD]]\n- alias [[Note|the note]] and ![[Note#Goals]]\n\nA paragraph.\n\n    code [[Note]]\n\n<!-- [[Note]] -->\n\n+ plus bullet [[Note]]\n1) paren list [[Note]]\n\n```\n[[Note]]\n```\n\n~~~\n[[Note]]\n~~~\n\nInline `[[Note]]` and math $[[Note]]$ here\n\n$$\n[[Note]]\n$$\n\n| a | b |\n| - | - |\n| [[Note\\|alias]] | [[Note]] |\n\n> quote [[Note]]\n";

const MIXED_RENAMED: &str = "---\ntitle: Mixed\nrelated: \"[[Renamed]]\"\n---\n# Mixed\n\n- plain [[Renamed]]\n- spaced [[ Renamed ]]\n- lower [[Renamed]]\n- extension [[Renamed.MD]]\n- alias [[Renamed|the note]] and ![[Renamed#Goals]]\n\nA paragraph.\n\n    code [[Note]]\n\n<!-- [[Note]] -->\n\n+ plus bullet [[Renamed]]\n1) paren list [[Renamed]]\n\n```\n[[Note]]\n```\n\n~~~\n[[Note]]\n~~~\n\nInline `[[Note]]` and math $[[Note]]$ here\n\n$$\n[[Note]]\n$$\n\n| a | b |\n| - | - |\n| [[Renamed\\|alias]] | [[Renamed]] |\n\n> quote [[Renamed]]\n";

#[test]
fn a_rename_edits_only_the_targets_of_real_links_in_mixed_markdown() {
    let mut lib = Lib::new(
        "mixed",
        &[("Essays/Note.md", NOTE), ("Journal/Mixed.md", MIXED)],
    );
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let got = lib.bytes("Journal/Mixed.md");
    assert_eq!(got, MIXED_RENAMED);
    assert_eq!(got.lines().count(), MIXED.lines().count());
}

#[test]
fn undoing_a_rename_in_mixed_markdown_gives_back_every_byte() {
    let mut lib = Lib::new(
        "mixed-undo",
        &[("Essays/Note.md", NOTE), ("Journal/Mixed.md", MIXED)],
    );
    let journal = lib.s.track_file_changes();
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let changes = journal.take();
    assert_eq!(lib.bytes("Journal/Mixed.md"), MIXED_RENAMED);
    lib.s.apply_file_history(&changes, false).expect("undo");
    assert_eq!(lib.bytes("Journal/Mixed.md"), MIXED);
    lib.s.apply_file_history(&changes, true).expect("redo");
    assert_eq!(lib.bytes("Journal/Mixed.md"), MIXED_RENAMED);
}

/// A rename made by a copy of the library off the window's thread (`tree_writer`) that the window never
/// takes over (it wrote something meanwhile) is still followed by the editor of a linking note.
#[test]
fn a_rename_by_a_copy_that_was_never_adopted_is_still_followed_by_the_editor() {
    let mut lib = Lib::new(
        "tree-writer",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee [[Note]]\n"),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    let mut writer = lib.s.tree_writer();
    writer.rename(&note, "Renamed").expect("rename by the copy");
    drop(writer);
    assert_eq!(lib.text("Journal/Today.md"), "# Today\n\nsee [[Renamed]]\n");
    lib.s
        .save_editor(&today, &typed(&doc, " more"))
        .expect("save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Renamed]] more\n"
    );
    let relinks = lib
        .s
        .follow_relinks(&today)
        .expect("the editor follows too");
    assert_eq!(
        relinks.wikis.get("Note").map(String::as_str),
        Some("Renamed")
    );
}

/// A BOM before `---` is still front matter: its links follow like any other, and the BOM stays.
#[test]
fn a_bom_before_the_front_matter_stays_and_its_links_follow() {
    let bom = "\u{feff}";
    let text = format!("{bom}---\nrelated: \"[[Note]]\"\n---\n# Today\n\nsee [[Note]]\n");
    let mut lib = Lib::new(
        "bom-front-matter",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", &text)],
    );
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        format!("{bom}---\nrelated: \"[[Renamed]]\"\n---\n# Today\n\nsee [[Renamed]]\n"),
        "only the link names change, the BOM and every other byte stay"
    );
}

/// Undo restores the bytes, so an editor still holding the note must have nothing left to follow:
/// chaining the rename with its undo must not re-case `[[note]]` as `[[Note]]`.
#[test]
fn undoing_a_rename_leaves_the_editors_link_case_alone() {
    let mut lib = Lib::new(
        "undo-case",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee [[note]]\n"),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let journal = lib.s.track_file_changes();
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let changes = journal.take();
    lib.s.apply_file_history(&changes, false).expect("undo");
    assert_eq!(lib.bytes("Journal/Today.md"), "# Today\n\nsee [[note]]\n");
    lib.s.save_editor(&today, &doc).expect("save after undo");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        "# Today\n\nsee [[note]]\n",
        "undo restored the bytes; the editor must not re-case the link"
    );
}

/// Plain Markdown file links resolve by exact path, so two renames that only differ in case must
/// still write the target's on-disk case: `note.md`, not the original `Note.md`.
#[test]
fn two_quick_renames_keep_the_exact_case_of_a_markdown_link() {
    let mut lib = Lib::new(
        "plain-link-case",
        &[
            ("Essays/Note.md", NOTE),
            (
                "Journal/Today.md",
                "# Today\n\nsee [note](../Essays/Note.md)\n",
            ),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("first rename");
    let note = lib.id("Essays/Renamed.md");
    lib.s.rename(&note, "note").expect("second rename");
    lib.s
        .save_editor(&today, &typed(&doc, " more"))
        .expect("save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [note](../Essays/note.md) more\n"
    );
}

/// Wiki resolution lower-cases with Unicode rules, so an undone rename with a non-ASCII name must
/// leave the author's letter case alone too.
#[test]
fn undoing_a_non_ascii_rename_leaves_the_editors_link_case_alone() {
    let mut lib = Lib::new(
        "unicode-case",
        &[
            ("Essays/Ärger.md", "# Ärger\n\nBody.\n"),
            ("Journal/Today.md", "# Today\n\nsee [[ärger]]\n"),
        ],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let journal = lib.s.track_file_changes();
    let note = lib.id("Essays/Ärger.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    let changes = journal.take();
    lib.s.apply_file_history(&changes, false).expect("undo");
    lib.s.save_editor(&today, &doc).expect("save after undo");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        "# Today\n\nsee [[ärger]]\n",
        "undo restored the bytes; the editor must not re-case a non-ASCII link"
    );
}

/// What a note's front matter holds besides its links: every key, comment, quote and gap stays byte for byte.
const PROPERTIES: &str = "---\ntitle:   Daily log  \ntags: [daily,  'x']\n# related: [[Note]]\nrelated: \"[[Note]]\"   # see [[Note]]\nsupports:\n  - \"[[Note|the note]]\"\n  - '[[Essays/Note#Goals]]'\n  - \"[[Elsewhere]]\"\nbare: [[Note]]\nembed: \"![[Note]]\"\nnote: [[Notebook]] is another\n---\n# Today\n\nsee [[Note]]\n";

#[test]
fn the_links_in_front_matter_follow_a_rename_and_nothing_else_there_changes() {
    let mut lib = Lib::new(
        "front-matter",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", PROPERTIES)],
    );
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        "---\ntitle:   Daily log  \ntags: [daily,  'x']\n# related: [[Note]]\nrelated: \"[[Renamed]]\"   # see [[Note]]\nsupports:\n  - \"[[Renamed|the note]]\"\n  - '[[Essays/Renamed#Goals]]'\n  - \"[[Elsewhere]]\"\nbare: [[Renamed]]\nembed: \"![[Renamed]]\"\nnote: [[Notebook]] is another\n---\n# Today\n\nsee [[Renamed]]\n",
        "a link in a comment, and one to another note, stay"
    );
}

#[test]
fn a_note_with_a_link_only_in_its_front_matter_is_found() {
    let only = "---\nrelated: \"[[Note]]\"\n---\n# Today\n\nNo link in the text.\n";
    let mut lib = Lib::new(
        "front-only",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", only)],
    );
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        only.replace("[[Note]]", "[[Renamed]]")
    );
    // and a library listed again (the link index is read from what the file says now) follows it too
    lib.s.list();
    let again = lib.id("Essays/Renamed.md");
    lib.s.rename(&again, "Third").expect("rename again");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        only.replace("[[Note]]", "[[Third]]")
    );
}

#[test]
fn front_matter_links_follow_a_move_into_another_folder_by_path_only() {
    let text = "---\nby_name: \"[[Note]]\"\nby_path: \"[[Essays/Note]]\"\n---\n# Today\n\nsee [[Essays/Note|n]]\n";
    let mut lib = Lib::new(
        "front-move",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", text)],
    );
    let note = lib.id("Essays/Note.md");
    let archive = lib.s.create_folder("Archive", None).expect("folder");
    lib.s.set_parent(&note, Some(&archive)).expect("move");
    assert_eq!(
        lib.bytes("Journal/Today.md"),
        "---\nby_name: \"[[Note]]\"\nby_path: \"[[Archive/Note]]\"\n---\n# Today\n\nsee [[Archive/Note|n]]\n"
    );
}

/// The links of every note follow each rename of the note, however many and by whichever copy of the library
/// made them: the window's own, or the copies that write off its thread (`tree_writer`), none of which
/// tells the others what it rewrote.
fn rename_chain(by_copy: bool) {
    let linking = "---\nrelated: \"[[Note]]\"\n---\n# Today\n\nsee [[Note|n]] and ![[note]]\n";
    let mut lib = Lib::new(
        if by_copy { "chain-copies" } else { "chain-own" },
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", linking),
            ("Journal/Other.md", "# Other\n\n[[Essays/Note]]\n"),
        ],
    );
    let note = lib.id("Essays/Note.md");
    let rename = |lib: &mut Lib, to: &str| {
        if by_copy {
            let mut w = lib.s.tree_writer();
            w.rename(&note, to).expect("rename by a copy");
        } else {
            lib.s.rename(&note, to).expect("rename");
        }
    };
    for (to, link) in [("B", "B"), ("C", "C"), ("Note", "Note"), ("D", "D")] {
        rename(&mut lib, to);
        assert_eq!(
            lib.bytes("Journal/Today.md"),
            linking
                .replace("[[Note", &format!("[[{link}"))
                .replace("![[note]]", &format!("![[{link}]]")),
            "after the rename to {to}"
        );
        assert_eq!(
            lib.bytes("Journal/Other.md"),
            format!("# Other\n\n[[Essays/{link}]]\n"),
            "after the rename to {to}"
        );
    }
}

#[test]
fn every_rename_of_the_same_note_takes_its_links_along() {
    rename_chain(false);
}

#[test]
fn every_rename_of_the_same_note_by_a_library_copy_takes_its_links_along() {
    rename_chain(true);
}

#[test]
fn a_note_changed_from_outside_since_the_last_listing_is_followed_too() {
    let mut lib = Lib::new(
        "outside-edit",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Today.md", "# Today\n\nsee nothing\n"),
        ],
    );
    let note = lib.id("Essays/Note.md");
    // another program adds a link; the library has not listed since
    std::fs::write(
        lib.dir.join("Journal/Today.md"),
        "# Today\n\nsee [[Note]] now, and more\n",
    )
    .expect("outside edit");
    lib.s.rename(&note, "Renamed").expect("rename");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "# Today\n\nsee [[Renamed]] now, and more\n"
    );
}

/// The note renamed is the one open in the window: its title typed there renames its file (`save_editor`),
/// time after time, and every rename takes the links along.
#[test]
fn the_target_open_in_a_window_does_not_stop_its_links_following_each_rename() {
    let linking = "---\nrelated: \"[[Note]]\"\n---\n# Today\n\nsee [[Note]]\n";
    let mut lib = Lib::new(
        "target-open",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", linking)],
    );
    let (note, mut doc) = open_in_a_window(&mut lib, "Essays/Note.md");
    for to in ["One", "Two", "Note"] {
        doc.title = delu_doc::model::RichText::plain(to);
        lib.s.save_editor(&note, &doc).expect("the open note saves");
        assert!(
            lib.dir.join(format!("Essays/{to}.md")).is_file(),
            "the file takes the title {to}"
        );
        assert_eq!(
            lib.text("Journal/Today.md"),
            linking.replace("[[Note]]", &format!("[[{to}]]")),
            "after the rename to {to}"
        );
    }
}

#[test]
fn an_open_linking_note_saves_without_writing_its_old_front_matter_link_back() {
    let linking = "---\nrelated: \"[[Note]]\"\n---\n# Today\n\nsee [[Note]]\n";
    let mut lib = Lib::new(
        "front-open",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", linking)],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    lib.s
        .save_editor(&today, &typed(&doc, " more"))
        .expect("save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "---\nrelated: \"[[Renamed]]\"\n---\n# Today\n\nsee [[Renamed]] more\n"
    );
}

#[test]
fn a_rename_with_only_front_matter_links_leaves_an_open_linking_note_saving_cleanly() {
    let linking = "---\nrelated: \"[[Note]]\"\n---\n# Today\n\nNo link in the text.\n";
    let mut lib = Lib::new(
        "front-open-only",
        &[("Essays/Note.md", NOTE), ("Journal/Today.md", linking)],
    );
    let (today, doc) = open_in_a_window(&mut lib, "Journal/Today.md");
    let note = lib.id("Essays/Note.md");
    lib.s.rename(&note, "Renamed").expect("rename");
    lib.s
        .save_editor(&today, &typed(&doc, " more"))
        .expect("save");
    assert_eq!(
        lib.text("Journal/Today.md"),
        "---\nrelated: \"[[Renamed]]\"\n---\n# Today\n\nNo link in the text. more\n"
    );
}

/// "Linked here" reads the link index as it is on disk now: a link another program added or took out since
/// the last listing counts at once, and a link in a note's front matter counts like one in its text.
#[test]
fn linked_here_follows_an_outside_edit_without_a_listing() {
    let mut lib = Lib::new(
        "linked-here",
        &[
            ("Essays/Note.md", NOTE),
            ("Journal/Text.md", "# Text\n\nsee [[Note]]\n"),
            (
                "Journal/Front.md",
                "---\nrelated: \"[[Note|the note]]\"\n---\n# Front\n\nno link here\n",
            ),
            ("Journal/Later.md", "# Later\n\nnothing yet\n"),
            ("Journal/Gone.md", "# Gone\n\nsee [[Note]]\n"),
        ],
    );
    let ids: Vec<String> = ["Text", "Front", "Later", "Gone"]
        .iter()
        .map(|n| lib.id(&format!("Journal/{n}.md")))
        .collect();
    let [text, front, later, gone] = [&ids[0], &ids[1], &ids[2], &ids[3]];
    let linked = |lib: &Lib| {
        let mut got: Vec<String> = lib
            .s
            .wiki_backlinks("Note")
            .into_iter()
            .map(str::to_string)
            .collect();
        got.sort();
        got
    };
    let sorted = |mut v: Vec<&String>| -> Vec<String> {
        v.sort();
        v.into_iter().cloned().collect()
    };
    assert_eq!(linked(&lib), sorted(vec![text, front, gone]));
    // another program adds a link to one note, takes it out of another, and moves the one in front matter
    std::fs::write(
        lib.dir.join("Journal/Later.md"),
        "# Later\n\nnow [[Note]] is here, and more\n",
    )
    .expect("outside edit");
    std::fs::write(
        lib.dir.join("Journal/Gone.md"),
        "# Gone\n\nno link any more, and more\n",
    )
    .expect("outside edit");
    std::fs::write(
        lib.dir.join("Journal/Front.md"),
        "---\nrelated: \"[[Elsewhere]]\"\n---\n# Front\n\nno link here\n",
    )
    .expect("outside edit");
    assert_eq!(linked(&lib), sorted(vec![text, later]));
    // and a link only in a front matter counts, once the library lists it
    std::fs::write(
        lib.dir.join("Journal/Gone.md"),
        "---\nsupports:\n  - \"[[Note]]\"\n---\n# Gone\n",
    )
    .expect("outside edit");
    assert_eq!(linked(&lib), sorted(vec![text, later, gone]));
    lib.s.list();
    assert_eq!(linked(&lib), sorted(vec![text, later, gone]));
}
