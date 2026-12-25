//! The library each shipped build left, opened by this build in a real window (test audit, 18 Dec 2026,
//! proposal 7). `tests/fixtures/builds/<build>/library/` holds a small library as that build wrote it: notes
//! (beta.1 and beta.2 carry the legacy `id:` line, beta.3 a `delu-id:` line only where the note has a
//! comment), the log of a note's comments, a tension card and a reply, and the format marker.
//!
//! Opening it, and every note in it, must lose nothing (every comment and card is there, the tension reaches
//! the graph), queue no line for any note and change no note's bytes (CONSTITUTION Article 7). The
//! preferences and keychain fixtures of the same builds are opened in `build_compat.rs`.
//!
//! `cargo test -p delu-pad --bin delu-pad render_tests::build_libraries`

use super::*;

/// The fixture library of a build as (name, text) pairs for `open_files`: notes without `.md`, every
/// sidecar under its own dotted path.
fn fixture_files(build: &str) -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, rel: &str, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("the fixture folder")
            .map(|e| e.expect("an entry").path())
            .collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            let rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if path.is_dir() {
                walk(&path, &rel, out);
            } else {
                let text = std::fs::read_to_string(&path).expect("a text fixture");
                let key = rel.strip_suffix(".md").unwrap_or(&rel).to_owned();
                out.push((key, text));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/builds")
        .join(build)
        .join("library");
    let mut out = Vec::new();
    walk(&root, "", &mut out);
    out
}

#[gpui::test]
fn every_shipped_builds_library_opens_whole_and_unchanged(cx: &mut TestAppContext) {
    for build in ["beta-1", "beta-2", "beta-3", "beta-4"] {
        let files = fixture_files(build);
        let notes: Vec<&(String, String)> =
            files.iter().filter(|(k, _)| !k.starts_with('.')).collect();
        assert_eq!(notes.len(), 3, "{build}: the fixture's notes");
        let (ws, cx) = open_files(cx, &files);
        draw(cx, &ws, (1440., 900.));
        // open every note, as a person going through the library does
        let ids: Vec<(String, String)> = ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .filter(|e| e.meta.folder.is_none())
                .map(|e| (e.id.clone(), e.meta.rel.clone()))
                .collect()
        });
        assert_eq!(ids.len(), 3, "{build}: the notes the window lists");
        for (id, _) in &ids {
            ws.update_in(cx, |w, window, cx| w.open(id, window, cx));
            cx.run_until_parked();
            draw(cx, &ws, (1440., 900.));
        }
        // nothing is lost: the person's comment, Delu's tension card and the reply are all there
        ws.read_with(cx, |w, _| {
            let bridge = w.reader.bridge.as_ref().expect("the reader bridge");
            let anns = bridge.annotations("Defence.md");
            assert_eq!(
                anns.len(),
                2,
                "{build}: Defence's comment and card: {anns:?}"
            );
            let card = anns
                .iter()
                .find(|a| a.kind == delu_annot::Kind::Contradiction)
                .unwrap_or_else(|| panic!("{build}: the tension card is gone"));
            assert_eq!(card.replies.len(), 1, "{build}: the reply is gone");
            assert_eq!(card.replies[0].body, "my reply words", "{build}");
            assert!(
                anns.iter()
                    .any(|a| a.kind == delu_annot::Kind::Comment && a.body == "my own words"),
                "{build}: the person's own comment is gone"
            );
            assert!(bridge.annotations("Third.md").is_empty(), "{build}");
            let (tensions, keys) = bridge.contradictions();
            assert_eq!(tensions.len(), 1, "{build}: the tension reaches the graph");
            assert!(
                keys.values().any(|k| k.as_str() == "Why I quit.md"),
                "{build}: the source note resolves for the tension: {keys:?}"
            );
        });
        // no line was queued for any note, and no note's bytes moved
        ws.update(cx, |w, _| {
            let bridge = w.reader.bridge.as_mut().expect("the reader bridge");
            assert!(
                bridge.drain_id_writes().is_empty(),
                "{build}: opening queued an id line"
            );
        });
        cx.run_until_parked();
        for (id, rel) in &ids {
            let path = ws.read_with(cx, |w, _| {
                w.store
                    .file_path(&w.store.key(id))
                    .expect("the note's file")
            });
            let want = &notes
                .iter()
                .find(|(k, _)| format!("{k}.md") == *rel)
                .unwrap_or_else(|| panic!("{build}: {rel} is not a fixture note"))
                .1;
            assert_eq!(
                &std::fs::read_to_string(&path).expect("the note"),
                want,
                "{build}: {rel} changed by being opened (Article 7)"
            );
        }
    }
}
