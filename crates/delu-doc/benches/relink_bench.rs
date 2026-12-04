//! A rename of a note that other notes link to, on a big library: what it costs to find the linking notes
//! (the link index, never every file's text) and rewrite them, and what undoing it costs
//! (docs/architecture/PERFORMANCE.md, "Large libraries"). Give it a copy: it writes there.
//!
//!     python3 tools/perf/gen_library.py --vault 15000 "$TMPDIR/vault"
//!     DELU_HOME=<lib> cargo bench -p delu-doc --bench relink_bench -- <lib>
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

fn main() {
    let root = std::path::PathBuf::from(
        std::env::args()
            .filter(|a| a != "--bench")
            .nth(1)
            .expect("a library folder"),
    );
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
