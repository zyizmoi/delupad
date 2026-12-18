//! The bundled first-launch library: the Demo seed (`platforms/web/delu-demo`, staged and
//! packed by `platforms/web/demo_bundle.py`) into a library of its own. A library that is
//! already there is never touched, merged into or overwritten.
#[cfg(not(target_family = "wasm"))]
use anyhow::Context as _;
#[cfg(not(target_family = "wasm"))]
use delu_doc::vfs as fs;
#[cfg(not(target_family = "wasm"))]
use delu_doc::vfs::PathExt as _;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

/// The demo seed, packed with its notes, pins and pictures — no annotation sidecars and no
/// relations log, so a fresh install shows no made-up Delu reads
/// (docs/development/demo-seed.md). Regenerate with `platforms/web/demo_bundle.py`; CI checks
/// that it still matches the notes in `platforms/web/delu-demo`.
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
const DEMO: &[u8] = include_bytes!("../demo/demo.qmdb");

/// How many notes the bundled demo seeds (its `.md` files): the self-test
/// derives its expectation from the bundle instead of hard-coding it (A05-07).
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub(crate) fn demo_note_count() -> usize {
    let mut n = 0;
    let _ = crate::bundle::unpack(DEMO, |rel, _| {
        if rel.ends_with(".md") {
            n += 1;
        }
    });
    n
}

/// Android seeds from its Java-side bundle, not `DEMO`; the self-test never
/// runs there, but the module is compiled (A05-07 wiring).
#[cfg(target_os = "android")]
pub(crate) fn demo_note_count() -> usize {
    0
}

/// Any entry but the lock file means an existing library, even if all
/// documents were deleted (`.delu/library/` keeps its index); a pending directory is
/// a first launch to finish. Other hidden files (`.DS_Store`) are not a library,
/// and neither is `logs/`: the app log's own scaffolding, which logging creates
/// before the seed check whenever `DELU_LOG_DIR` points into the library (the
/// release self-test does; counting it skipped the demo seed, sanity P2).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn seeded(root: &Path) -> std::io::Result<bool> {
    if root.join(PENDING).fs_exists() {
        return Ok(false);
    }
    let calm = root.join(crate::store::INTERNAL);
    let internal = calm.fs_is_dir()
        && fs::read_dir(&calm)?.any(|e| e.map_or(true, |e| e.file_name() != ".lock"));
    Ok(internal
        || fs::read_dir(root)?.any(|e| {
            e.map_or(true, |e| {
                let n = e.file_name().to_string_lossy().into_owned();
                (!n.starts_with('.') && n != "logs") || n == crate::store::ASSETS
            })
        }))
}

/// Where a first launch stages the library before publishing it.
#[cfg(not(target_family = "wasm"))]
const PENDING: &str = ".welcome-pending";

/// The desktop's first launch: the demo into `root`, unless it holds a library already.
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub(crate) fn initialize(root: &Path) -> anyhow::Result<()> {
    seed(root, DEMO)
}

/// The tutorial into a new or empty library at `root`: the one note a first run without
/// the Demo library starts with (owner, 14 Dec 2026), the tour and its picture in a
/// `Delupad Welcome` folder. A library that has notes is left as it is. The tour's id
/// when it is there.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn seed_tutorial(root: &Path) -> anyhow::Result<Option<String>> {
    if seeded_or_new(root)? {
        // A folder of someone else's files is never adopted for a tutorial; only a
        // library of ours gets one.
        if !crate::store::Store::is_library(root) {
            return Ok(None);
        }
    } else {
        fs::create_dir_all(root)?;
    }
    let mut store = crate::store::Store::open_at(root.to_path_buf())?;
    if store.has_documents() {
        // A library with notes keeps them: nothing is written.
        return Ok(None);
    }
    let id = store.import_tutorial(
        &delu_doc::welcome::tour_files(),
        delu_doc::welcome::FOLDER,
        delu_doc::welcome::TOUR,
    )?;
    Ok(Some(id))
}

/// `seeded`, with a folder that is not there yet read as not seeded.
#[cfg(not(target_family = "wasm"))]
fn seeded_or_new(root: &Path) -> std::io::Result<bool> {
    match seeded(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        other => other,
    }
}

/// Android's first launch at `root`: the Demo when this build ships it (`demo` is the
/// APK's `demo.qmdb`), else the tutorial into the new library (owner, 14 Dec 2026). A
/// library already there is never touched.
#[cfg(all(not(target_family = "wasm"), any(target_os = "android", test)))]
pub(crate) fn android_first_run(
    root: &Path,
    demo: Option<&[u8]>,
    ships_demo: bool,
) -> anyhow::Result<()> {
    if seeded_or_new(root)? {
        return Ok(());
    }
    if ships_demo {
        let Some(bytes) = demo else {
            anyhow::bail!("assets/demo.qmdb is missing from the APK");
        };
        return seed(root, bytes);
    }
    seed_tutorial(root)?;
    Ok(())
}

/// `bundle` (a `.qmdb` with the seed's `.web/seed.json` and `.web/times`) into `root` unless
/// `root` is a library already. Nothing in a library that is there is overwritten or merged
/// into; copies of the app started together on a new one seed it in turn, and one that stops
/// halfway resumes, because the library is staged and checked before it is published.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn seed(root: &Path, bundle: &[u8]) -> anyhow::Result<()> {
    fs::create_dir_all(root)?;
    if seeded(root)? {
        return Ok(());
    }
    // Copies of the app may share a library: two started together on a new
    // one seed it in turn. Released when `lock` drops.
    let calm = root.join(crate::store::INTERNAL);
    fs::create_dir_all(&calm)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(calm.join(".lock"))?;
    lock.lock()?;
    if seeded(root)? {
        return Ok(());
    }
    let pending = root.join(PENDING);
    // A first launch resumed starts the staging again.
    if pending.fs_exists() {
        fs::remove_dir_all(&pending)?;
    }
    fs::create_dir_all(&pending)?;
    let (written, times, manifest) = unpack(&pending, bundle)?;
    // The manifest the bundle carries describes the bytes it packed: a bundle cut short, or a
    // stale one, fails here instead of seeding a library with notes missing.
    let manifest: crate::seed::Manifest =
        serde_json::from_slice(&manifest).context("demo bundle: .web/seed.json")?;
    anyhow::ensure!(
        written > 0 && !manifest.files.is_empty(),
        "demo bundle: nothing to unpack"
    );
    for (rel, digest) in &manifest.files {
        let bytes = fs::read(pending.join(rel))
            .with_context(|| format!("demo bundle: {rel} is missing"))?;
        anyhow::ensure!(
            crate::seed::hash(&bytes) == *digest,
            "demo bundle: {rel} is not the bytes its seed manifest names"
        );
    }
    // The demo's last-changed times ("2 minutes ago") are ages, so the library reads as if it
    // were written over the last few weeks whatever day it was unpacked.
    let now_ms = delu_doc::time::now_ms();
    for (rel, ago_ms) in times {
        let _ = fs::set_modified(
            &pending.join(&rel),
            (now_ms / 1000).saturating_sub(ago_ms / 1000),
        );
    }
    publish(&pending, root)?;
    fs::remove_dir_all(&pending)?;
    Ok(())
}

/// The bundle's files into `staged` (`.web/` is metadata: the times, kept for `seed`, and the
/// manifest, returned to check the notes), with `@NOW-` markers made real; and the times it
/// lists, `(path, ms ago)`.
#[cfg(not(target_family = "wasm"))]
fn unpack(staged: &Path, bundle: &[u8]) -> anyhow::Result<(usize, Vec<(String, u64)>, Vec<u8>)> {
    let now = delu_doc::time::now_ms();
    let (mut written, mut times, mut manifest) = (0usize, Vec::new(), Vec::new());
    let mut error: Option<anyhow::Error> = None;
    crate::bundle::unpack(bundle, |rel, data| {
        if error.is_some() {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            if rel == ".web/times" {
                times = String::from_utf8_lossy(&data)
                    .lines()
                    .filter_map(|l| {
                        let (p, ago) = l.split_once('\t')?;
                        Some((p.to_string(), ago.trim().parse().ok()?))
                    })
                    .collect();
                return Ok(());
            }
            if rel == ".web/seed.json" {
                manifest = data;
                return Ok(());
            }
            if rel.starts_with(".web/") {
                return Ok(());
            }
            let data = if rel.starts_with(".delu/") {
                crate::bundle::relative_times(data, now)
            } else {
                data
            };
            let path = staged.join(rel);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(&path, data)?;
            written += 1;
            Ok(())
        })();
        if let Err(e) = result {
            error = Some(e);
        }
    })
    .map_err(anyhow::Error::msg)?;
    match error {
        Some(e) => Err(e),
        None => Ok((written, times, manifest)),
    }
}

/// The staged library into `root`: its notes and folders first, `.delu/` last and its
/// `format.json` after that, so a launch stopped halfway is a pending folder, never a
/// library missing part of its notes. What is already in `root` stays as it is.
#[cfg(not(target_family = "wasm"))]
fn publish(staged: &Path, root: &Path) -> std::io::Result<()> {
    let mut names = names_in(staged)?;
    names.sort_by_key(|n| n.to_string_lossy() == ".delu");
    for name in names {
        if name == ".delu" {
            publish_delu(&staged.join(".delu"), &root.join(".delu"))?;
            continue;
        }
        let dest = root.join(&name);
        if !dest.fs_exists() {
            fs::rename(staged.join(&name), dest)?;
        }
    }
    Ok(())
}

/// `.delu/`'s entries into `dest`, its `library/` (the index and metadata that make the
/// folder a library) after the rest.
#[cfg(not(target_family = "wasm"))]
fn publish_delu(staged: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    let mut names = names_in(staged)?;
    names.sort_by_key(|n| n.to_string_lossy() == "library");
    for name in names {
        if name == "library" {
            publish_library(&staged.join("library"), &dest.join("library"))?;
        } else if !dest.join(&name).fs_exists() {
            fs::rename(staged.join(&name), dest.join(&name))?;
        }
    }
    Ok(())
}

/// `.delu/library/`'s entries into `dest`, `format.json` last: a library that stops being
/// published before it is a folder of notes, never one an older build misreads.
#[cfg(not(target_family = "wasm"))]
fn publish_library(staged: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    let mut names = names_in(staged)?;
    names.sort_by_key(|n| n.to_string_lossy() == "format.json");
    for name in names {
        if !dest.join(&name).fs_exists() {
            fs::rename(staged.join(&name), dest.join(&name))?;
        }
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn names_in(dir: &Path) -> std::io::Result<Vec<std::ffi::OsString>> {
    Ok(fs::read_dir(dir)?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|e| e.file_name())
        .collect())
}

#[cfg(test)]
mod tests {
    use delu_doc::vfs::PathExt as _;

    /// A folder of its own under the temporary folder.
    fn temp(name: &str) -> std::path::PathBuf {
        delu_doc::vfs::temp_dir().join(format!("delu-demo-{name}-{}", uuid::Uuid::new_v4()))
    }

    /// The note files under `root`, folders included.
    fn docs(root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in delu_doc::vfs::read_dir(root).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if p.fs_is_dir() {
                out.extend(docs(&p));
            } else if name.ends_with(".md") {
                out.push(p);
            }
        }
        out
    }

    /// Every file under `dir` with its contents (and when it was last written), by path.
    fn tree(
        dir: &std::path::Path,
    ) -> std::collections::BTreeMap<std::path::PathBuf, (Vec<u8>, u64)> {
        let mut out = std::collections::BTreeMap::new();
        for e in delu_doc::vfs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.fs_is_dir() {
                out.extend(tree(&p));
            } else if p.file_name().unwrap() != ".lock" {
                let m = delu_doc::vfs::metadata(&p).unwrap();
                let at = m
                    .modified()
                    .unwrap()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs();
                out.insert(p.clone(), (delu_doc::vfs::read(&p).unwrap(), at));
            }
        }
        out
    }

    /// A first launch seeds the Demo library: all 152 notes, every wikilink reaching one, the
    /// folders, the two pictures and the pins, and the seed's relative times made real. The
    /// shipped seed carries no Delu annotations and no relations log: no made-up reads.
    #[test]
    fn first_launch_seeds_the_demo_library() {
        let root = temp("seed");
        super::initialize(&root).unwrap();
        let notes = docs(&root);
        assert_eq!(notes.len(), 152);
        for folder in [
            "Daily",
            "Essays",
            "Ideas",
            "Inbox",
            "Projects",
            "Reading notes",
        ] {
            assert!(root.join(folder).fs_is_dir(), "{folder} is missing");
        }
        assert!(root.join("Start here.md").fs_is_file());
        for picture in ["harbour-bench.png", "bench-counts.png"] {
            assert!(
                root.join(".assets").join(picture).fs_is_file(),
                "{picture} is missing"
            );
        }
        assert!(
            !root.join(".delu/graph/relations.jsonl").fs_exists(),
            "the shipped seed has no relations log"
        );
        assert!(
            !root.join(".delu/annotations").fs_exists(),
            "the shipped seed has no annotation sidecars"
        );
        assert!(root.join(".delu/library/meta/demoseed.json").fs_is_file());
        assert!(!root.join(super::PENDING).fs_exists());
        assert!(!root.join(".web").fs_exists());

        // Every wikilink reaches a note of the library, by path or by name, any case.
        let names: std::collections::HashSet<String> = notes
            .iter()
            .filter_map(|p| {
                p.strip_prefix(&root)
                    .ok()
                    .map(|r| r.with_extension("").to_string_lossy().to_lowercase())
            })
            .collect();
        let mut links = 0;
        for note in &notes {
            let text = delu_doc::vfs::read_to_string(note).unwrap();
            for link in delu_md::links(&text) {
                if link.kind != delu_md::LinkKind::Wiki || link.target.trim().is_empty() {
                    continue;
                }
                let target = link.target.trim().to_lowercase();
                let found = names
                    .iter()
                    .any(|n| *n == target || n.rsplit('/').next().is_some_and(|s| s == target));
                assert!(
                    found,
                    "{}: [[{}]] points at no note",
                    note.display(),
                    link.target
                );
                links += 1;
            }
        }
        // 588 links resolve; the count guards against a note edit that loses links, not against one
        // that adds them.
        assert!(links >= 588, "only {links} wikilinks resolved");

        // The pins file carries real times, not the seed's markers.
        let pins =
            delu_doc::vfs::read_to_string(root.join(".delu/library/meta/demoseed.json")).unwrap();
        assert!(!pins.contains("@NOW-"), "the pins kept their seed markers");
        // The app opens it as it is: the store lists every note, with no warning.
        let mut store = crate::store::Store::open_at(root.clone()).unwrap();
        let list = store.list();
        assert!(store.warnings.is_empty(), "{:?}", store.warnings);
        let pages = list.iter().filter(|e| e.meta.folder.is_none()).count();
        assert_eq!(pages, 152);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// A folder that already holds notes is a library: nothing is added to it, nothing in it is
    /// rewritten.
    #[test]
    fn an_existing_library_is_left_alone() {
        let root = temp("existing");
        delu_doc::vfs::create_dir_all(root.join("Mine")).unwrap();
        delu_doc::vfs::write(root.join("Mine/mine.md"), "my words").unwrap();
        delu_doc::vfs::write(root.join("Mine/other.md"), "other words").unwrap();
        let before = tree(&root);
        super::initialize(&root).unwrap();
        assert_eq!(tree(&root), before, "an existing library was written to");
        assert_eq!(docs(&root).len(), 2);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// A library whose notes were all deleted is still a library (`.delu/library/` keeps its
    /// index): it is not filled with the demo again.
    #[test]
    fn an_emptied_library_is_not_reseeded() {
        let root = temp("emptied");
        super::initialize(&root).unwrap();
        for e in delu_doc::vfs::read_dir(&root).unwrap() {
            let p = e.unwrap().path();
            if p.file_name().unwrap().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.fs_is_dir() {
                delu_doc::vfs::remove_dir_all(p).unwrap();
            } else {
                delu_doc::vfs::remove_file(p).unwrap();
            }
        }
        super::initialize(&root).unwrap();
        assert_eq!(docs(&root).len(), 0);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// The app log's own `logs/` scaffolding in the root is not a library: logging
    /// creates it before the seed check when `DELU_LOG_DIR` points into the library
    /// (the release self-test), and counting it skipped the demo seed (P2).
    #[test]
    fn log_scaffolding_alone_is_not_a_library() {
        let root = temp("logonly");
        delu_doc::vfs::create_dir_all(root.join("logs")).unwrap();
        super::initialize(&root).unwrap();
        assert_eq!(docs(&root).len(), 152);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// A demo library that is there is opened as it is: no second seed, no rewritten note.
    #[test]
    fn a_seeded_demo_is_never_reseeded() {
        let root = temp("again");
        super::initialize(&root).unwrap();
        let before = tree(&root);
        super::initialize(&root).unwrap();
        assert_eq!(tree(&root), before, "a second launch rewrote the demo");
        assert_eq!(docs(&root).len(), 152);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// Copies launched together on a new library: one seeds it, none fails.
    #[test]
    fn simultaneous_first_launches() {
        let root = temp("together");
        let runs: Vec<_> = (0..4)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || super::initialize(&root))
            })
            .collect();
        for r in runs {
            r.join().unwrap().unwrap();
        }
        assert_eq!(docs(&root).len(), 152);
        assert!(!root.join(super::PENDING).fs_exists());
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// The seeded library's notes as the Graph reads them, and the graph the app's build makes
    /// of them (no embedder, so links, relations and tags only).
    fn demo_graph(
        root: &std::path::Path,
    ) -> (delu_graph::PetGraphEngine, Vec<delu_graph::NoteSource>) {
        let sources: Vec<delu_graph::NoteSource> = docs(root)
            .into_iter()
            .map(|p| {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = delu_doc::vfs::read_to_string(&p).unwrap();
                delu_graph::NoteSource::new(delu_graph::NoteKey::new(&rel).unwrap(), text)
            })
            .collect();
        // The resolver the app's build uses: the same one, handed the same notes.
        let resolver = delu_graph::StemResolver::new(sources.iter().map(|n| &n.key));
        let built = delu_graph::build_graph(
            &delu_graph::BuildInput {
                notes: &sources,
                resolver: &resolver,
                annotations: &[],
                key_of: &|_| None,
                decisions: &delu_graph::Decisions::default(),
                embedder: None,
                now: 0,
            },
            &delu_graph::BuildConfig::default(),
        );
        (built.engine, sources)
    }

    /// The demo's Graph: the notes, their links, frontmatter relations and tags as the app's
    /// build reads them. Prints the figures; the bounds catch a seed that lost most of its
    /// connections (docs/development/demo-seed.md keeps the exact numbers).
    #[test]
    fn demo_library_graph_density() {
        use delu_graph::{GraphEngine as _, NodeData};

        let root = temp("graph");
        super::initialize(&root).unwrap();
        let (engine, _sources) = demo_graph(&root);
        let stats = engine.stats();
        let data = engine.into_parts().data;
        let nodes = data.nodes();
        let mut pairs = std::collections::HashSet::new();
        let mut cited = std::collections::HashSet::new();
        let mut tags = std::collections::HashSet::new();
        for edge in data.edges() {
            match (&nodes[edge.from.index()].data, &nodes[edge.to.index()].data) {
                (NodeData::Note(a), NodeData::Note(b)) => {
                    let (a, b) = (a.key.as_str(), b.key.as_str());
                    let pair = if a <= b { (a, b) } else { (b, a) };
                    // A note that cites a source note is a connection of its own kind; the
                    // count below is the links and relations the seed writes.
                    if edge.ty == delu_graph::EdgeType::Cites {
                        cited.insert(pair);
                    } else {
                        pairs.insert(pair);
                    }
                }
                (NodeData::Note(a), NodeData::Tag(t)) => {
                    tags.insert((a.key.to_string(), t.clone()));
                }
                _ => {}
            }
        }
        println!(
            "demo graph: {} notes, {} distinct note pairs (unordered, any kind), {} cited source \
             notes, {} note-tag pairs, edges by kind {:?}",
            stats.notes,
            pairs.len(),
            cited.len(),
            tags.len(),
            stats.edges
        );
        assert_eq!(stats.notes, 152);
        assert!(pairs.len() >= 500, "only {} note pairs", pairs.len());
        assert!(tags.len() >= 270, "only {} note-tag pairs", tags.len());
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// The seed's nine Markdown note links are written as file paths (`../Projects/The bench
    /// survey.md`): the Graph resolves each of them, and each is an edge in the graph, as the
    /// app's own link index has it.
    #[test]
    fn file_relative_markdown_links_are_graph_edges() {
        use delu_graph::{GraphEngine as _, LinkResolver as _, NodeData};

        let root = temp("links");
        super::initialize(&root).unwrap();
        let (engine, sources) = demo_graph(&root);
        let resolver = delu_graph::StemResolver::new(sources.iter().map(|n| &n.key));
        let mut markdown = 0;
        let mut edges = std::collections::HashSet::new();
        let mut unresolved = vec![];
        for source in &sources {
            for link in delu_md::links(&source.text) {
                if link.kind != delu_md::LinkKind::Markdown {
                    continue;
                }
                markdown += 1;
                match resolver.resolve_name(&source.key, &link.target) {
                    Some(to) => {
                        edges.insert((source.key.as_str().to_owned(), to.as_str().to_owned()));
                    }
                    None => unresolved.push((source.key.as_str().to_owned(), link.target)),
                }
            }
        }
        assert_eq!(markdown, 9, "the seed's Markdown note links");
        assert!(unresolved.is_empty(), "unresolved: {unresolved:?}");

        let stats = engine.stats();
        let data = engine.into_parts().data;
        let nodes = data.nodes();
        let links_to: std::collections::HashSet<(String, String)> = data
            .edges()
            .iter()
            .filter(|e| e.ty == delu_graph::EdgeType::LinksTo)
            .filter_map(
                |e| match (&nodes[e.from.index()].data, &nodes[e.to.index()].data) {
                    (NodeData::Note(a), NodeData::Note(b)) => {
                        Some((a.key.as_str().to_owned(), b.key.as_str().to_owned()))
                    }
                    _ => None,
                },
            )
            .collect();
        let missing: Vec<&(String, String)> = edges.difference(&links_to).collect();
        assert!(missing.is_empty(), "not edges in the graph: {missing:?}");
        println!(
            "demo links: {markdown} Markdown note links, {} links-to edges",
            stats
                .edges
                .get(&delu_graph::EdgeType::LinksTo)
                .copied()
                .unwrap_or(0)
        );
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// A beta first run gets exactly one note, the tutorial, and it is the one the window
    /// opens; no demo note comes with it (owner, 14 Dec 2026). The same seed serves the
    /// desktop's Getting started and Android.
    #[test]
    fn a_beta_first_run_gets_the_tour_and_not_the_demo() {
        let root = temp("beta");
        super::android_first_run(&root, Some(super::DEMO), false).unwrap();
        assert_eq!(docs(&root).len(), 1, "exactly one note");
        let mut store = crate::store::Store::open_at(root.clone()).unwrap();
        let list = store.list();
        let pages: Vec<_> = list.iter().filter(|e| e.meta.folder.is_none()).collect();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].title, delu_doc::welcome::TOUR);
        assert!(
            root.join(".assets/harbour-bench.png").fs_is_file(),
            "the tour's picture came with it"
        );
        assert!(!root.join("Start here.md").fs_exists(), "no demo note");
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// An alpha first run still gets the Demo library (owner, 13 Dec 2026).
    #[test]
    fn an_alpha_first_run_gets_the_demo() {
        let root = temp("alpha");
        super::android_first_run(&root, Some(super::DEMO), true).unwrap();
        assert_eq!(docs(&root).len(), 152, "the demo");
        assert!(root.join("Start here.md").fs_is_file());
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// The first run by channel, in one table (test audit, 18 Dec 2026, proposal 7). Alpha and a debug build
    /// start with the Demo library; beta, nightly and release start with the tour alone (owner, 13 and 14 Dec
    /// 2026). The format channel (what epoch the build may write) follows the version. The web build ships the
    /// Demo too (`ships_demo` is true on wasm32), which no native test can run: the web QA checks it. Each row
    /// runs the real first run, and a second launch changes nothing. The same things are checked one by one by
    /// `a_beta_first_run_gets_the_tour_and_not_the_demo` and `an_alpha_first_run_gets_the_demo`.
    #[test]
    fn the_first_run_by_channel() {
        use delu_annot::Channel::{Prerelease, Stable};
        // (channel, version, a debug build?, the format channel, ships the Demo?)
        let table = [
            ("alpha", "0.2.0-alpha.1", false, Prerelease, true),
            ("beta", "0.2.0-beta.3", false, Prerelease, false),
            (
                "nightly",
                "0.2.0-nightly.20261218",
                false,
                Prerelease,
                false,
            ),
            ("release", "0.2.0", false, Stable, false),
            (
                "debug build of a beta",
                "0.2.0-beta.3",
                true,
                Prerelease,
                true,
            ),
            ("debug build of a release", "0.2.0", true, Stable, true),
        ];
        for (channel, version, dev, format, demo) in table {
            assert_eq!(
                crate::buildinfo::ships_demo_for(version, dev),
                demo,
                "{channel}: ships the Demo"
            );
            assert_eq!(
                delu_annot::Channel::of_version(version),
                format,
                "{channel}: the format channel"
            );
            let root = temp("channel");
            super::android_first_run(&root, Some(super::DEMO), demo).unwrap();
            let notes = docs(&root).len();
            if demo {
                assert_eq!(notes, super::demo_note_count(), "{channel}: the Demo");
                assert!(root.join("Start here.md").fs_is_file(), "{channel}");
            } else {
                assert_eq!(notes, 1, "{channel}: the tour alone");
                assert!(
                    !root.join("Start here.md").fs_exists(),
                    "{channel}: no Demo"
                );
                let mut store = crate::store::Store::open_at(root.clone()).unwrap();
                let list = store.list();
                let pages: Vec<_> = list.iter().filter(|e| e.meta.folder.is_none()).collect();
                assert_eq!(pages.len(), 1, "{channel}");
                assert_eq!(pages[0].title, delu_doc::welcome::TOUR, "{channel}");
            }
            let before = tree(&root);
            super::android_first_run(&root, Some(super::DEMO), demo).unwrap();
            assert_eq!(
                tree(&root),
                before,
                "{channel}: a second launch changed the library"
            );
            let _ = delu_doc::vfs::remove_dir_all(&root);
        }
    }

    /// A reinstall with an existing library is left alone by the tutorial seed: no note, no
    /// folder of ours, no file rewritten.
    #[test]
    fn an_existing_library_is_untouched_by_the_tutorial() {
        let root = temp("existing-tour");
        delu_doc::vfs::create_dir_all(&root).unwrap();
        delu_doc::vfs::write(root.join("mine.md"), "my words").unwrap();
        let before = tree(&root);
        assert_eq!(super::seed_tutorial(&root).unwrap(), None);
        assert_eq!(tree(&root), before, "an existing folder was written to");
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }

    /// A library of ours with no notes yet (every note deleted) gets the tutorial too.
    #[test]
    fn an_empty_library_gets_the_tour() {
        let root = temp("empty-tour");
        crate::store::Store::open_at(root.clone()).unwrap();
        assert!(super::seed_tutorial(&root).unwrap().is_some(), "the tour");
        assert!(
            super::seed_tutorial(&root).unwrap().is_none(),
            "not a second time"
        );
        assert_eq!(docs(&root).len(), 1);
        let _ = delu_doc::vfs::remove_dir_all(&root);
    }
}
