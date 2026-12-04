//! Folders name areas; they never form them. Areas come from real relations only.
use std::fmt::Write as _;

use delu_graph::{
    AreaConfig, ExtractConfig, GraphData, NoteKey, NoteSource, StemResolver, TextIndex,
    detect_areas, ingest,
};

fn areas_of(sources: &[NoteSource]) -> Vec<(String, usize)> {
    let keys: Vec<NoteKey> = sources.iter().map(|s| s.key.clone()).collect();
    let resolver = StemResolver::new(keys.iter());
    let mut data = GraphData::default();
    for s in sources {
        data.add_note(s.key.clone(), s.key.title_hint().to_string(), 10, 1, false);
    }
    let _ = ingest(sources, &resolver, &ExtractConfig::default(), 0, &mut data);
    let found = detect_areas(
        &data,
        &TextIndex::new(&[] as &[NoteSource]),
        &AreaConfig::default(),
    );
    let mut out: Vec<(String, usize)> = found
        .areas
        .iter()
        .map(|a| (a.label.clone(), a.members.len()))
        .collect();
    out.sort();
    out
}

fn ring(folders: &[&str], per: usize, cross: bool) -> Vec<NoteSource> {
    let mut sources = Vec::new();
    for (f, folder) in folders.iter().enumerate() {
        for i in 0..per {
            let mut text = format!("# Note {i}\n\nSee [[{folder}/n{}]].\n", (i + 1) % per);
            if cross && i == 0 {
                let _ = writeln!(text, "And [[{}/n0]].", folders[(f + 1) % folders.len()]);
            }
            if let Ok(key) = NoteKey::new(format!("{folder}/n{i}.md")) {
                sources.push(NoteSource::new(key, text));
            }
        }
    }
    sources
}

#[test]
fn a_folder_names_the_area_its_notes_link_into() {
    let names: Vec<String> = areas_of(&ring(&["Cities", "Sleep", "Drawing"], 5, true))
        .into_iter()
        .map(|a| a.0)
        .collect();
    assert_eq!(names, ["Cities", "Drawing", "Sleep"]);
}

#[test]
fn notes_that_share_only_a_folder_are_not_an_area() {
    // fifteen notes in three folders and not one link between them: no relation, no area
    let mut sources = Vec::new();
    for folder in ["A", "B", "C"] {
        for i in 0..5 {
            if let Ok(key) = NoteKey::new(format!("{folder}/n{i}.md")) {
                sources.push(NoteSource::new(
                    key,
                    format!("# Note {i}\n\nNothing links.\n"),
                ));
            }
        }
    }
    assert_eq!(areas_of(&sources), Vec::<(String, usize)>::new());
}
