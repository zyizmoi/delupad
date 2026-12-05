//! A rename that rewrites many notes does not hold the library's lock for all of them: a save of another
//! note made meanwhile waits for one file's rewrite at most, never for the whole rename.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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

fn interleaved(name: &str, link: &str) {
    let dir = std::env::temp_dir().join(format!("delu-relink-lock-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Journal")).expect("dir");
    std::fs::create_dir_all(dir.join("Essays")).expect("dir");
    std::fs::create_dir_all(dir.join("Other")).expect("dir");
    std::fs::write(dir.join("Essays/Note.md"), "# Note\n\nBody.\n").expect("note");
    std::fs::write(dir.join("Other/Free.md"), "# Free\n\nBody.\n").expect("free");
    for i in 0..40 {
        std::fs::write(
            dir.join(format!("Journal/Day {i}.md")),
            format!("# Day {i}\n\nsee {link}\n"),
        )
        .expect("linker");
    }
    let mut s = Store::open_at(dir.clone()).expect("open");
    let entries = s.list();
    let id = |rel: &str| {
        entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .expect("entry")
            .id
            .clone()
    };
    let (note, free) = (id("Essays/Note.md"), id("Other/Free.md"));

    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let (dir, stop, free) = (dir.clone(), stop.clone(), free.clone());
        std::thread::spawn(move || {
            let mut other = Store::open_at(dir).expect("open");
            other.list();
            let (mut worst, mut saves) = (Duration::ZERO, 0usize);
            while !stop.load(Ordering::SeqCst) {
                let doc = other.load_for_edit(&free, false).expect("load");
                let edited = typed(&doc, &format!(" {saves}"));
                let t = Instant::now();
                other.save_editor(&free, &edited).expect("save");
                worst = worst.max(t.elapsed());
                saves += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
            (worst, saves)
        })
    };
    std::thread::sleep(Duration::from_millis(50));
    let t = Instant::now();
    s.rename(&note, "Renamed").expect("rename");
    let total = t.elapsed();
    stop.store(true, Ordering::SeqCst);
    let (worst, saves) = worker.join().expect("worker");
    assert!(
        worst < total / 3,
        "a save waited {worst:?} of a rename that took {total:?}"
    );
    assert!(saves >= 4, "the other window saved {saves} times");
}

#[test]
fn a_save_made_during_a_big_rename_waits_for_a_file_not_for_the_rename() {
    interleaved("wiki", "[[Note]] and [[Note|n]]");
}

/// Standard Markdown links took the document-serialisation path, which wrote under the rename's
/// whole-library lock; they must take the same per-file ticket and short lock as wikilinks.
#[test]
fn a_save_made_during_a_big_rename_with_markdown_links_waits_for_a_file_not_for_the_rename() {
    interleaved(
        "markdown",
        "[Note](../Essays/Note.md) and [n](../Essays/Note.md#Goals)",
    );
}
