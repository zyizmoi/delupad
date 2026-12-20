//! A rename of a note that other notes link to, on a big library: what it costs to find the linking notes
//! (the link index, never every file's text) and rewrite them, and what undoing it costs. Give it a copy: it writes there.
//!
//!     python3 tools/perf/gen_library.py --vault 15000 "$TMPDIR/vault"
//!     DELU_HOME=<lib> cargo bench -p delu-doc --bench relink_bench -- <lib>
//!
//! With `--backlinks N <empty folder>` it makes a library of its own in which one note has N backlinks, renames
//! the note while another window saves another note every few milliseconds, and reports the rename's time and
//! the longest a save waited for the library's lock (what one rewritten file holds it for, not the rename).
use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::BlockKind;
use delu_doc::store::Store;
use std::collections::HashMap;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}

fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, out);
        } else if name.ends_with(".md") {
            out.push(p);
        }
    }
}

/// A library whose `Essays/Target.md` has `n` backlinks, in three forms, among a few KB of text each.
fn backlinks(n: usize, root: &std::path::Path) {
    let body = "Some text of a note, long enough to be a page. ".repeat(40);
    for dir in ["Essays", "Journal", "Other"] {
        std::fs::create_dir_all(root.join(dir)).expect("dir");
    }
    std::fs::write(root.join("Essays/Target.md"), "# Target\n\nThe body.\n").expect("note");
    std::fs::write(root.join("Other/Free.md"), "# Free\n\nBody.\n").expect("note");
    for i in 0..n {
        std::fs::write(
            root.join(format!("Journal/Day {i}.md")),
            format!(
                "# Day {i}\n\n{body}\n\nsee [[Target]], [[Target|the target]] and [[Target#Goals]]\n\n{body}\n"
            ),
        )
        .expect("note");
    }
    let t = Instant::now();
    let mut s = Store::open_at(root.to_path_buf()).unwrap();
    let entries = s.list();
    println!(
        "{n} backlinks; first list {:.1} ms, {} entries",
        ms(t),
        entries.len()
    );
    let id = |rel: &str| {
        entries
            .iter()
            .find(|e| e.meta.rel == rel)
            .expect("note")
            .id
            .clone()
    };
    let (target, free) = (id("Essays/Target.md"), id("Other/Free.md"));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker = {
        let (root, stop) = (root.to_path_buf(), stop.clone());
        std::thread::spawn(move || {
            let mut other = Store::open_at(root).unwrap();
            other.list();
            let mut waits: Vec<f64> = vec![];
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                let doc = other.load_for_edit(&free, false).unwrap();
                let i = doc
                    .blocks
                    .iter()
                    .rposition(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
                    .unwrap();
                let n = doc.blocks[i].text.len();
                let mut core = Core::new(doc);
                let at = core.doc.blocks[i].id;
                core.sel = Selection::caret(Pos::new(at, n));
                core.insert_text(&format!(" {}", waits.len()));
                let t = Instant::now();
                other.save_editor(&free, &core.doc).unwrap();
                waits.push(ms(t));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            waits
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    let journal = s.track_file_changes();
    let t = Instant::now();
    s.rename(&target, "Renamed by the bench").unwrap();
    let total = ms(t);
    println!("rename: {total:.0} ms ({:.1} ms a file)", total / n as f64);
    let changes = journal.take();
    // (the sidebar lists the library again after a rename, which is what a later undo finds read)
    s.list();
    let t = Instant::now();
    s.apply_file_history(&changes, false).unwrap();
    println!("undo: {:.0} ms", ms(t));
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut waits = worker.join().unwrap();
    waits.sort_by(f64::total_cmp);
    println!(
        "saves of another note meanwhile: {}, median wait {:.1} ms, longest wait {:.1} ms",
        waits.len(),
        waits[waits.len() / 2],
        waits.last().copied().unwrap_or(0.)
    );
}

fn main() {
    // Benches time the real thing: the drive flush that tests skip (delu-doc's `test-no-flush`).
    let _drive = delu_doc::flush::real();
    let mut args = std::env::args().filter(|a| a != "--bench").skip(1);
    let first = args.next().expect("a library folder");
    if first == "--backlinks" {
        let n: usize = args.next().and_then(|n| n.parse().ok()).expect("a count");
        let root = std::path::PathBuf::from(args.next().expect("an empty folder"));
        backlinks(n, &root);
        return;
    }
    let root = std::path::PathBuf::from(first);
    // Which stem is linked most (bench-only scan of the text; the store does not do this).
    let mut files = vec![];
    walk(&root, &mut files);
    let stems: std::collections::HashSet<String> = files
        .iter()
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().to_lowercase()))
        .collect();
    let mut tally: HashMap<String, usize> = HashMap::new();
    for p in &files {
        let Ok(text) = std::fs::read_to_string(p) else {
            continue;
        };
        for part in text.split("[[").skip(1) {
            let t = part.split([']', '|', '#']).next().unwrap_or("");
            let stem = t.rsplit('/').next().unwrap_or("").to_lowercase();
            if stems.contains(&stem) {
                *tally.entry(stem).or_default() += 1;
            }
        }
    }
    let (stem, links) = tally
        .iter()
        .max_by_key(|(s, n)| (**n, (*s).clone()))
        .expect("links");
    println!(
        "{} notes; most linked: {stem:?} with {links} links",
        files.len()
    );

    let t = Instant::now();
    let mut s = Store::open_top_folder(&root).unwrap();
    println!("open {:.1} ms", ms(t));
    let t = Instant::now();
    let entries = s.list();
    println!("first list {:.1} ms, {} entries", ms(t), entries.len());
    let id_of = |entries: &[delu_doc::store::Entry], stem: &str| {
        entries
            .iter()
            .filter(|e| {
                e.meta.folder.is_none()
                    && e.meta.rel.to_lowercase().ends_with(&format!("/{stem}.md"))
                    || e.meta.rel.to_lowercase() == format!("{stem}.md")
            })
            .map(|e| e.id.clone())
            .next()
            .expect("the note")
    };
    let id = id_of(&entries, stem);
    let journal = s.track_file_changes();
    let t = Instant::now();
    s.rename(&id, "Renamed by the bench").unwrap();
    println!("rename of the most linked note: {:.1} ms", ms(t));
    let changes = journal.take();
    let t = Instant::now();
    s.apply_file_history(&changes, false).unwrap();
    println!("undo: {:.1} ms", ms(t));
    // A note nothing links to (the common case): the cost of looking, nowhere to write.
    let lonely = entries
        .iter()
        .find(|e| {
            e.meta.folder.is_none()
                && e.meta.markdown
                && !tally.contains_key(
                    &e.meta
                        .rel
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .trim_end_matches(".md")
                        .to_lowercase(),
                )
        })
        .expect("an unlinked note")
        .id
        .clone();
    let t = Instant::now();
    s.rename(&lonely, "Lonely renamed").unwrap();
    println!("rename of an unlinked note: {:.1} ms", ms(t));
}
