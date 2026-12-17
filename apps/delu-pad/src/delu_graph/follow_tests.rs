//! A move outlives a restart: what was found about a note, and the person's "Not related",
//! follow it however soon the app is quit. Only `.delu` changes, never a note.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use delu_graph::{EdgeId, EdgeType, NeighbourQuery, NoteKey, Places, Status, content_hash};

use super::build::{BuildJob, basis, tests::temp};
use super::core::GraphCore;
use super::core::tests::{LOTS, Seq, build, propose};
use super::prefs::GraphPrefs;
use super::vault::WRITES;

const OLD: &str = "Lots.md";
const NEW: &str = "Kept/Lots.md";

/// The essay and the note that moves, with or without an id line each.
fn library(ids: bool) -> PathBuf {
    let dir = temp("moves");
    let head = |id: &str| {
        if ids {
            format!("---\ndelu-id: {id}\n---\n")
        } else {
            String::new()
        }
    };
    let essay = "# Essay\n\nParking mandates are a hidden tax on every renter in the city.\n";
    std::fs::write(dir.join("Essay.md"), head("essay-1") + essay).unwrap();
    std::fs::write(dir.join(OLD), head("lots-1") + LOTS).unwrap();
    dir
}

/// The app starting: a core over the folder, and no build yet.
fn started(dir: &Path) -> GraphCore {
    GraphCore::new(dir.to_path_buf(), dir.join(".cache"), "lib", Seq::boxed())
}

/// The app started and its first build done.
fn open(dir: &Path) -> GraphCore {
    let mut core = started(dir);
    build(&mut core, None);
    core
}

fn move_lots(core: &mut GraphCore, dir: &Path) {
    std::fs::create_dir_all(dir.join("Kept")).unwrap();
    std::fs::rename(dir.join(OLD), dir.join(NEW)).unwrap();
    core.moved(&[(OLD.to_owned(), NEW.to_owned())]);
}

fn edit_lots(dir: &Path) {
    let text = std::fs::read_to_string(dir.join(NEW)).unwrap();
    std::fs::write(dir.join(NEW), text + "\nA line written after the move.\n").unwrap();
}

/// Whether the graph holds the find between the essay and the note at `other`.
fn found(core: &GraphCore, other: &str) -> bool {
    let q = NeighbourQuery::new(NoteKey::new("Essay.md").unwrap());
    core.engine()
        .unwrap()
        .neighbours(&q)
        .unwrap()
        .iter()
        .any(|h| {
            h.edge.ty == EdgeType::Supports && h.other.note().is_some_and(|k| k.as_str() == other)
        })
}

fn filed(dir: &Path) -> Places {
    Places::parse(&std::fs::read_to_string(dir.join(delu_graph::PLACES_PATH)).unwrap_or_default())
}

#[test]
fn delu_a_find_follows_a_note_moved_after_a_restart() {
    for ids in [false, true] {
        for edit in [false, true] {
            // Quit inside the debounce, or after the build the move asks for.
            for rebuilt in [false, true] {
                let what = format!("ids {ids}, edit {edit}, rebuilt {rebuilt}");
                let dir = library(ids);
                propose(&mut open(&dir), EdgeType::Supports);
                let mut core = open(&dir);
                move_lots(&mut core, &dir);
                if rebuilt {
                    build(&mut core, None);
                }
                if edit {
                    edit_lots(&dir);
                }
                assert!(found(&open(&dir), NEW), "{what}");
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

#[test]
fn delu_not_related_follows_a_note_moved_after_a_restart() {
    for ids in [false, true] {
        for edit in [false, true] {
            for rebuilt in [false, true] {
                let what = format!("ids {ids}, edit {edit}, rebuilt {rebuilt}");
                let dir = library(ids);
                let (a, b) = (
                    NoteKey::new("Essay.md").unwrap(),
                    NoteKey::new(OLD).unwrap(),
                );
                let mut core = open(&dir);
                let edge = propose(&mut core, EdgeType::Supports);
                core.dismiss(&edge, 30).unwrap();
                let passages = basis(content_hash("one passage"), content_hash("another"));
                core.dismiss_passage(&a, &b, passages, 31).unwrap();

                let mut core = open(&dir);
                move_lots(&mut core, &dir);
                if rebuilt {
                    build(&mut core, None);
                }
                if edit {
                    edit_lots(&dir);
                }

                let mut core = open(&dir);
                let passage = EdgeId::derive(EdgeType::SimilarTo, "Essay.md", NEW, "");
                assert!(
                    core.passage_dismissals().iter().any(|(e, _)| *e == passage),
                    "{what}: the answer about the passage"
                );
                // The answer about the pair lapses when either note's text changes.
                if !edit {
                    assert!(!found(&core, NEW), "{what}");
                    let now = EdgeId::derive(EdgeType::Supports, "Essay.md", NEW, "");
                    assert_eq!(
                        core.petgraph()
                            .unwrap()
                            .decisions()
                            .get(&now)
                            .map(|d| d.status),
                        Some(Status::Dismissed),
                        "{what}: the answer about the pair"
                    );
                }
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

/// A build that was running when the move was told read the old names.
#[test]
fn delu_a_build_that_began_before_a_move_does_not_file_over_it() {
    let dir = library(false);
    propose(&mut open(&dir), EdgeType::Supports);
    let mut core = started(&dir);
    let spec = core.spec(
        &GraphPrefs::default(),
        None,
        (Vec::new(), HashMap::new()),
        10,
    );
    let built = BuildJob::new(spec).run();
    move_lots(&mut core, &dir);
    core.install(built);
    assert_eq!(filed(&dir).resolve(OLD), NEW);
    edit_lots(&dir);
    assert!(found(&open(&dir), NEW));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn delu_a_folder_move_is_filed_in_one_write_and_no_note_changes() {
    let dir = temp("moves-folder");
    std::fs::create_dir_all(dir.join("Folder")).unwrap();
    let text = |i: usize| format!("# N{i}\n\nNote {i} about parking. See [[N0]].\n");
    for i in 0..20 {
        std::fs::write(dir.join(format!("Folder/N{i}.md")), text(i)).unwrap();
    }
    let mut core = open(&dir);
    std::fs::create_dir_all(dir.join("Kept")).unwrap();
    std::fs::rename(dir.join("Folder"), dir.join("Kept/Folder")).unwrap();
    let moves: Vec<(String, String)> = (0..20)
        .map(|i| (format!("Folder/N{i}.md"), format!("Kept/Folder/N{i}.md")))
        .collect();
    let before = WRITES.get();
    core.moved(&moves);
    assert_eq!(WRITES.get() - before, 1);
    for (old, new) in &moves {
        assert_eq!(filed(&dir).resolve(old), new);
    }
    build(&mut core, None);
    assert_eq!(WRITES.get() - before, 1, "the build had nothing to add");
    for i in 0..20 {
        let now = std::fs::read_to_string(dir.join(format!("Kept/Folder/N{i}.md"))).unwrap();
        assert_eq!(now, text(i));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn delu_a_record_that_could_not_be_written_is_written_by_the_next_build() {
    let dir = library(false);
    let mut core = open(&dir);
    // A folder where the file goes: the write fails.
    let path = dir.join(delu_graph::PLACES_PATH);
    std::fs::create_dir_all(path.join("in-the-way")).unwrap();
    move_lots(&mut core, &dir);
    std::fs::remove_dir_all(&path).unwrap();
    build(&mut core, None);
    assert_eq!(filed(&dir).resolve(OLD), NEW);
    let _ = std::fs::remove_dir_all(dir);
}
