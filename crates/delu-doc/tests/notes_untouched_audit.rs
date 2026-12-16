//! Audit "My notes should never be touched outside of my own writing" (16 Dec 2026):
//! findings F1… in internal-notes/NOTES-UNTOUCHED-AUDIT.md.
//!
//! Each sample is fictional Markdown written for this audit. For every sample:
//! (a) open + save with no edit changes no byte and not the modification time;
//! (b) typing " EDITED" at the end of the plain marker paragraph changes
//! exactly those bytes and no other.
//!
//! Samples that fail carry the finding number in their `#[ignore]` reason.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{Block, RichText};
use delu_doc::store::Store;
use std::path::PathBuf;
use std::time::SystemTime;

const MARKER: &str = "EDITME paragraph.";
const TYPED: &str = " EDITED";

fn open(tag: &str, name: &str, bytes: &[u8]) -> (Store, String, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "fdl-audit-{tag}-{}-{}",
        std::process::id(),
        name.replace(['/', ' '], "_")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join(name), bytes).expect("write sample");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let id = s
        .list()
        .into_iter()
        .find(|e| {
            s.file_path(&e.id)
                .is_some_and(|p| p.file_name().is_some_and(|n| n == name))
        })
        .unwrap_or_else(|| panic!("{name} is not listed"))
        .id;
    let file = s.file_path(&id).expect("file path");
    (s, id, file, dir)
}

fn mtime(p: &PathBuf) -> SystemTime {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .expect("mtime")
}

fn check_no_edit_tagged(tag: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    let (mut s, id, file, dir) = open(&format!("noedit-{tag}"), name, bytes);
    let was_mtime = mtime(&file);
    let doc = s
        .load_for_edit(&id, false)
        .map_err(|e| format!("load: {e}"))?;
    s.save(&id, &doc).map_err(|e| format!("save: {e}"))?;
    let after = std::fs::read(&file).map_err(|e| e.to_string())?;
    let now_mtime = mtime(&file);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    if after != bytes {
        return Err(format!(
            "{name}: no-edit save changed bytes: was {:?}, now {:?}",
            String::from_utf8_lossy(bytes),
            String::from_utf8_lossy(&after)
        ));
    }
    if now_mtime != was_mtime {
        return Err(format!(
            "{name}: no-edit save rewrote the file (mtime {was_mtime:?} -> {now_mtime:?})"
        ));
    }
    Ok(())
}

fn check_one_edit_tagged(tag: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    let (mut s, id, file, dir) = open(&format!("edit-{tag}"), name, bytes);
    let doc = s
        .load_for_edit(&id, false)
        .map_err(|e| format!("load: {e}"))?;
    let Some(block) = doc
        .blocks
        .iter()
        .find(|b| b.text.text.contains(MARKER) && b.children.is_empty())
        .map(|b| (b.id, b.text.len()))
    else {
        return Err(format!("{name}: no marker paragraph in parsed doc"));
    };
    let mut core = Core::new(doc);
    core.sel = Selection::caret(Pos::new(block.0, block.1));
    core.insert_text(TYPED);
    s.save(&id, &core.doc).map_err(|e| format!("save: {e}"))?;
    let after = std::fs::read(&file).map_err(|e| e.to_string())?;
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(bytes).into_owned();
    let at = text
        .find(MARKER)
        .map(|i| i + MARKER.len())
        .ok_or_else(|| format!("{name}: marker not in sample"))?;
    let mut want = text.as_bytes().to_vec();
    want.splice(at..at, TYPED.as_bytes().iter().copied());
    if after != want {
        return Err(format!(
            "{name}: edit spread outside the marker paragraph:\n  was {:?}\n  got {:?}\n  want {:?}",
            text,
            String::from_utf8_lossy(&after),
            String::from_utf8_lossy(&want)
        ));
    }
    Ok(())
}

macro_rules! sample {
    ($name:ident, $file:expr, $bytes:expr) => {
        #[test]
        fn $name() {
            // The tag carries the sample name: samples share the file name
            // `Note.md`, and tests run in parallel.
            check_no_edit2(stringify!($name), $file, $bytes).expect("no-edit");
            check_one_edit2(stringify!($name), $file, $bytes).expect("one-edit");
        }
    };
}

fn check_no_edit2(tag: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    check_no_edit_tagged(tag, name, bytes)
}

fn check_one_edit2(tag: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    check_one_edit_tagged(tag, name, bytes)
}

sample!(
    plain_control,
    "Note.md",
    b"# Title\n\nEDITME paragraph.\n\nSecond para with __bold__ and _em_ and *star*.\n"
);
sample!(
    crlf_everywhere,
    "Note.md",
    b"# Title\r\n\r\nEDITME paragraph.\r\n\r\nSecond para.\r\n"
);
sample!(
    mixed_lf_fm_crlf_body,
    "Note.md",
    b"---\nstatus: draft\n---\n\nEDITME paragraph.\r\n\r\nSecond para.\r\n"
);
sample!(
    mixed_crlf_fm_lf_body,
    "Note.md",
    b"---\r\nstatus: draft\r\n---\r\n\r\nEDITME paragraph.\n\nSecond para.\n"
);
sample!(
    mixed_body_lines,
    "Note.md",
    b"First line.\nEDITME paragraph.\n\nSecond para.\r\nStill second.\n"
);
sample!(
    bom_fm_crlf,
    "Note.md",
    "\u{feff}---\r\nstatus: draft\r\n---\r\n\r\nEDITME paragraph.\r\n\r\nBody.\r\n".as_bytes()
);
sample!(
    no_trailing_newline,
    "Note.md",
    b"EDITME paragraph.\n\n- one\n- two"
);
sample!(
    trailing_blanks_many,
    "Note.md",
    b"EDITME paragraph.\n\nLast para.\n\n\n\n"
);
sample!(
    ordered_start_at_three,
    "Note.md",
    b"EDITME paragraph.\n\n3. three\n4. four\n5. five\n"
);
sample!(
    tilde_fence_and_indented_code,
    "Note.md",
    b"EDITME paragraph.\n\n~~~\ncode <x>\n~~~\n\n    indented code\n"
);
sample!(
    hard_breaks,
    "Note.md",
    b"EDITME paragraph.\n\nline one\\\nline two  \nline three\n"
);
sample!(
    escapes,
    "Note.md",
    b"EDITME paragraph.\n\nEscaped \\*star\\* and \\[bracket\\] and a\\_b.\n"
);
sample!(
    reference_links,
    "Note.md",
    b"EDITME paragraph.\n\nSee [the site][id] and [other][].\n\n[id]: https://example.com \"Title\"\n[other]: https://example.org\n"
);
sample!(
    table_escaped_pipe,
    "Note.md",
    b"EDITME paragraph.\n\na | b\n:---: | ---:\nx\\|y | z\n"
);
sample!(
    frontmatter_comments_quotes,
    "Note.md",
    b"---\n# my note\ntitle: \"Quoted: Title\"\ntags:\n  - one\n  - two\ncustom: 042\n---\n\nEDITME paragraph.\n"
);
sample!(
    atx_close_and_setext,
    "Note.md",
    b"EDITME paragraph.\n\n## Closed heading ##\n\nSetext title\n============\n\nBody.\n"
);
sample!(
    angle_and_percent_links,
    "Note.md",
    b"EDITME paragraph.\n\n[a](<my note.md>) and [b](my%20note.md).\n"
);
sample!(
    obsidian_misc,
    "Note.md",
    b"EDITME paragraph.\n\n![[pic.png]] and ==marked== and %%hidden%% text.\n\nEnds with a block id. ^blk1\n"
);
sample!(
    emphasis_styles,
    "Note.md",
    b"EDITME paragraph.\n\n***both*** ~~gone~~ `code` ___under strong___.\n"
);
sample!(
    loose_task_list,
    "Note.md",
    b"EDITME paragraph.\n\n- [x] done\n\n- [ ] open\n\n  nested note\n"
);
// Finding F1 (fixed): typing in the paragraph directly under a heading
// (no blank line) must not make the save insert a blank line between
// heading and paragraph. Strict preserve attempts run first now.
#[test]
fn heading_no_blank_after() {
    check_no_edit2(
        "heading_no_blank_after",
        "Note.md",
        b"# Head\nEDITME paragraph.\n\nBody.\n",
    )
    .expect("no-edit");
    check_one_edit2(
        "heading_no_blank_after",
        "Note.md",
        b"# Head\nEDITME paragraph.\n\nBody.\n",
    )
    .expect("one-edit");
}
sample!(
    hr_first_body_line,
    "Note.md",
    b"---\nstatus: draft\n---\n---\n\nEDITME paragraph.\n"
);
sample!(
    image_absolute_path,
    "Note.md",
    b"EDITME paragraph.\n\n![x](/nonexistent/pic.png)\n"
);
sample!(
    math_block,
    "Note.md",
    b"EDITME paragraph.\n\n$$\nx^2 + y^2\n$$\n"
);
sample!(
    cjk_emoji_untouched,
    "Note.md",
    "EDITME paragraph.\n\n这是中文段落，with English words。\n\nFamily emoji 👨‍👩‍👧 here.\n".as_bytes()
);
sample!(
    list_interrupts_paragraph,
    "Note.md",
    b"Intro line\n- item one\n- item two\n\nEDITME paragraph.\n"
);
sample!(
    empty_frontmatter,
    "Note.md",
    b"---\n---\n\nEDITME paragraph.\n"
);
sample!(
    footnote_at_end,
    "Note.md",
    b"EDITME paragraph.\n\nA claim.[^1]\n\n[^1]: The source note.\n"
);
sample!(
    code_with_blank_lines,
    "Note.md",
    b"EDITME paragraph.\n\n```\nfirst\n\n\ntrailing spaces   \n```\n"
);
sample!(
    title_colon_author_key,
    "My Title.md",
    b"---\ntitle: \"My: Title\"\n---\n\nEDITME paragraph.\n"
);
sample!(
    wikilink_block_untouched,
    "Note.md",
    b"EDITME paragraph.\n\nSee [[Other Note#Head|the alias]] and [[Plain]].\n"
);

/// F1 probe (store level): a save after an outside change is refused and the
/// outside bytes stay. Quit/crash during `save_editor` cannot cut the file:
/// `write_atomic_with` (store.rs) writes a synced temp file, then renames.
#[test]
fn outside_change_is_never_overwritten_by_an_editor_save() {
    let bytes = b"# T\n\nEDITME paragraph.\n";
    let (mut s, id, file, dir) = open("outside", "Note.md", bytes);
    let mut doc = s.load_for_edit(&id, false).expect("load");
    doc.blocks
        .iter_mut()
        .find(|b| b.text.text.contains(MARKER))
        .expect("marker")
        .text
        .text
        .push_str(TYPED);
    let outside = b"# T\n\nChanged in another app.\n";
    std::fs::write(&file, outside).expect("outside write");
    let r = s.save_editor(&id, &doc);
    let after = std::fs::read(&file).expect("read back");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.is_err(), "editor save over an outside change must refuse");
    assert_eq!(after, outside, "the outside bytes must stay");
}

/// Damage probe: a failed atomic write (no permission to create the temp file)
/// leaves the original byte-identical, mtime included.
#[test]
fn failed_atomic_write_leaves_original_intact() {
    let dir = std::env::temp_dir().join(format!("fdl-audit-atomic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let file = dir.join("note.md");
    std::fs::write(&file, b"original\n").expect("write");
    let was = mtime(&file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).expect("ro dir");
    }
    let r = delu_doc::vfs::write_atomic(&file, b"replacement\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
    }
    let after = std::fs::read(&file).expect("read back");
    assert_eq!(after, b"original\n");
    assert_eq!(mtime(&file), was);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.is_err(), "write into a read-only folder must fail");
}

/// F4 probe: Delu's own `.xml` documents. An unedited save must leave the
/// bytes (deterministic serializer) — mtime is asserted separately below.
#[test]
fn xml_note_unedited_save_keeps_bytes() {
    let dir = std::env::temp_dir().join(format!("fdl-audit-xml-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let (id, _doc) = s.create().expect("create");
    let file = s.file_path(&id).expect("path");
    let before = std::fs::read(&file).expect("read");
    let doc = s.load(&id).expect("load");
    s.save(&id, &doc).expect("save");
    let after = std::fs::read(&file).expect("read back");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(before, after, "unedited .xml save changed bytes");
}

/// F4: an unedited `.xml` save writes nothing — bytes and modification
/// time stay (the `same` skip in `write_doc_against` covers DocxXML too).
#[test]
fn xml_note_unedited_save_keeps_mtime() {
    let dir = std::env::temp_dir().join(format!("fdl-audit-xmlmtime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let (id, _doc) = s.create().expect("create");
    let file = s.file_path(&id).expect("path");
    let was = mtime(&file);
    let doc = s.load(&id).expect("load");
    s.save(&id, &doc).expect("save");
    let now = mtime(&file);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        was, now,
        "unedited .xml save rewrote the file (mtime moved)"
    );
}

/// F4 decision: our own DocxXML format may be written whole on an edit, but
/// what was saved must read back equal — same title, same blocks.
#[test]
fn xml_edit_reads_back_equal() {
    let dir = std::env::temp_dir().join(format!("fdl-audit-xmledit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let (id, mut doc) = s.create().expect("create");
    doc.title = RichText::plain("My Xml Note");
    doc.blocks = vec![
        Block::text("First para with **bold**."),
        Block::text("Second para, plain."),
    ];
    let want_title = doc.title.text.clone();
    let want_texts: Vec<String> = doc.blocks.iter().map(|b| b.text.text.clone()).collect();
    s.save(&id, &doc).expect("save edit");
    let back = s.load(&id).expect("load back");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(back.title.text, want_title);
    let got_texts: Vec<String> = back.blocks.iter().map(|b| b.text.text.clone()).collect();
    assert_eq!(got_texts, want_texts);
    assert_eq!(back.blocks.len(), 2);
}
