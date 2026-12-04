//! Areas follow the folders a library keeps its notes in, and take their names.
use delu_graph::{
    AreaConfig, ExtractConfig, GraphData, NoteKey, NoteSource, StemResolver, TextIndex,
    detect_areas, ingest,
};

#[test]
fn folders_name_and_shape_areas_even_when_links_cross_them() {
    let (folders, per) = (["Cities", "Sleep", "Drawing"], 5);
    let mut sources = Vec::new();
    for (f, folder) in folders.iter().enumerate() {
        for i in 0..per {
            // one link to a neighbour in the folder and one into the next folder
            let text = format!(
                "# Note {i}\n\nSee [[{folder}/n{}]] and [[{}/n{i}]].\n",
                (i + 1) % per,
                folders[(f + 1) % folders.len()],
            );
            if let Ok(key) = NoteKey::new(&format!("{folder}/n{i}.md")) {
                sources.push(NoteSource::new(key, text));
            }
        }
    }
    let keys: Vec<NoteKey> = sources.iter().map(|s| s.key.clone()).collect();
    let resolver = StemResolver::new(keys.iter());
    let mut data = GraphData::default();
    for s in &sources {
        data.add_note(s.key.clone(), s.key.title_hint().to_string(), 10, 1, false);
    }
    let _ = ingest(&sources, &resolver, &ExtractConfig::default(), 0, &mut data);
    let areas = detect_areas(
        &data,
        &TextIndex::new(&[] as &[NoteSource]),
        &AreaConfig::default(),
    );
    let mut names: Vec<&str> = areas.areas.iter().map(|a| a.label.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Cities", "Drawing", "Sleep"]);
}
