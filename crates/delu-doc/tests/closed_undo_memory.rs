//! The 8 MB kept notes share holds in the heap, not only in the estimate
//! (CONSTITUTION article 1). Counted with dhat, as `hot_path_alloc.rs` is.
#![allow(
    clippy::unwrap_used,
    clippy::print_stderr, // the line below is the measurement record
)]

use delu_doc::editor::closed::{CLOSED_BYTES, ClosedHistories};
use delu_doc::editor::core::{Core, EditKind};
use delu_doc::markdown::parse_file;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

#[test]
fn long_notes_left_hold_at_most_about_eight_megabytes() {
    let _profiler = dhat::Profiler::builder().testing().build();
    let text =
        "Cities copy the same [parking](https://example.com/quota) **quota** from each other. "
            .repeat(4);
    let markdown = vec![text; 300].join("\n\n");
    let mut kept = ClosedHistories::default();
    // What a first parse builds once is not counted.
    drop(parse_file(&markdown, "Long", None));
    let before = dhat::HeapStats::get().curr_bytes;
    for note in 0..6 {
        let mut core = Core::new(parse_file(&markdown, "Long", None));
        for _ in 0..30 {
            core.checkpoint(EditKind::Other);
            core.doc.title.text.push('.');
        }
        kept.keep(
            &note.to_string(),
            "lib",
            "Long",
            &markdown,
            core.take_history(),
        );
    }
    let held = dhat::HeapStats::get().curr_bytes - before;
    eprintln!("closed undo: {held} bytes held, {} counted", kept.bytes());
    assert!(kept.bytes() > CLOSED_BYTES / 2, "the notes are long enough");
    assert!(held < CLOSED_BYTES * 9 / 8, "{held} bytes held");
}
