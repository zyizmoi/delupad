//! Finding and reading the notes of a library, for the graph. Blocking: native runs it off the UI
//! thread, the web build reads from the in-memory library a few notes per idle slice.

use std::path::Path;

/// Notes bigger than this are not read for the graph.
pub(crate) const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;

/// Every Markdown note under `root`, as paths relative to it with `/` separators, sorted. Hidden
/// folders (`.delu`, `.git`, ...) are skipped.
pub(crate) fn list_notes(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out.sort();
    out
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = delu_doc::vfs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        let child = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if kind.is_dir() {
            walk(&e.path(), &child, out);
        } else if name.to_lowercase().ends_with(".md") {
            out.push(child);
        }
    }
}

/// The text of one note, or `None` when it cannot be read as text, is too big, or is a cloud
/// placeholder that reading would block on.
pub(crate) fn read_note(root: &Path, rel: &str) -> Option<String> {
    let p = root.join(rel);
    if delu_doc::vfs::is_dataless(&p) {
        return None;
    }
    let meta = delu_doc::vfs::metadata(&p).ok()?;
    if meta.len() > MAX_NOTE_BYTES {
        return None;
    }
    delu_doc::vfs::read_to_string(&p).ok()
}

/// The first `max_bytes` of one note as text, cut on a char boundary, or `None` when it
/// cannot be read as text, is over [`MAX_NOTE_BYTES`], or is a cloud placeholder. The
/// Graph's close-zoom excerpt reads 4 KiB this way, so a large note is never read whole
/// for 160 characters.
pub(crate) fn read_note_head(root: &Path, rel: &str, max_bytes: usize) -> Option<String> {
    use std::io::Read as _;
    let p = root.join(rel);
    if delu_doc::vfs::is_dataless(&p) {
        return None;
    }
    let meta = delu_doc::vfs::metadata(&p).ok()?;
    if meta.len() > MAX_NOTE_BYTES {
        return None;
    }
    let mut buf = Vec::new();
    delu_doc::vfs::File::open(&p)
        .ok()?
        .take(max_bytes as u64)
        .read_to_end(&mut buf)
        .ok()?;
    let valid = match std::str::from_utf8(&buf) {
        Ok(s) => s.len(),
        Err(e) => e.valid_up_to(),
    };
    if valid == 0 {
        return None;
    }
    Some(std::str::from_utf8(&buf[..valid]).unwrap_or("").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delu_lists_markdown_notes_and_skips_hidden_folders() {
        let d = std::env::temp_dir().join(format!("delu-graph-lib-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("Essays")).unwrap();
        std::fs::create_dir_all(d.join(".delu/graph")).unwrap();
        std::fs::write(d.join("Essays/a.md"), "# a").unwrap();
        std::fs::write(d.join("b.MD"), "# b").unwrap();
        std::fs::write(d.join("pic.png"), "x").unwrap();
        std::fs::write(d.join(".delu/graph/n.md"), "# hidden").unwrap();
        assert_eq!(list_notes(&d), ["Essays/a.md", "b.MD"]);
        assert_eq!(read_note(&d, "Essays/a.md").as_deref(), Some("# a"));
        assert_eq!(read_note(&d, "missing.md"), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_head_never_splits_a_character_and_never_exceeds_the_cap() {
        let d = std::env::temp_dir().join(format!("delu-graph-head-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        // 3-byte CJK chars: byte 4096 falls inside a char.
        let body = "\u{4e2d}".repeat(3000);
        std::fs::write(d.join("a.md"), body).unwrap();
        let head = read_note_head(&d, "a.md", 4096).expect("a head");
        assert!(
            head.len() <= 4096 && head.len().is_multiple_of(3),
            "{}",
            head.len()
        );
        assert_eq!(read_note_head(&d, "a.md", 10).map(|s| s.len()), Some(9));
        assert_eq!(read_note_head(&d, "missing.md", 4096), None);
        // Over the 2 MiB ceiling: no excerpt.
        let big = vec![b'x'; (2 * 1024 * 1024 + 1) as usize];
        std::fs::write(d.join("big.md"), big).unwrap();
        assert_eq!(read_note_head(&d, "big.md", 4096), None);
        let _ = std::fs::remove_dir_all(d);
    }
}
