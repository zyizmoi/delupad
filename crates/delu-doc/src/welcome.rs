//! The welcome notes built into the binaries (apps/delu-pad/welcome, embedded by
//! crates/delu-doc/build.rs): `delu guide import` and Settings › About put them into a
//! folder of their own (`Store::import_welcome`), and "Open the tutorial" puts the tour
//! back (`Store::import_tutorial`). A new library starts from the demo seed (alpha and
//! dev) or from the tour alone (beta and release): apps/delu-pad/src/welcome.rs,
//! apps/delu-pad/demo.

include!(concat!(env!("OUT_DIR"), "/welcome.rs"));

/// The folder an import makes.
pub const FOLDER: &str = "Delupad Welcome";

/// The tutorial note: a one-page playground of the editor, the one note a first run
/// without the Demo library opens (owner, 14 Dec 2026).
pub const TOUR: &str = "A short tour of the editor";

/// What [`tour_files`] brings: the tour and the picture it embeds.
const TOUR_FILES: &[&str] = &["A short tour of the editor.md", ".assets/harbour-bench.png"];

/// The tour's files from [`FILES`]: the note and its picture, for a library that gets
/// the tutorial alone (`Store::import_tutorial`).
pub fn tour_files() -> Vec<(&'static str, &'static [u8])> {
    FILES
        .iter()
        .copied()
        .filter(|(name, _)| TOUR_FILES.contains(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{FILES, TOUR, tour_files};

    /// A `[[target]]` in `text`, each target without its `|label` or `#heading`.
    fn wikilinks(text: &str) -> Vec<&str> {
        // Text between backticks (inline code and fences) is not a link.
        let prose: Vec<&str> = text.split('`').step_by(2).collect();
        prose
            .into_iter()
            .flat_map(|p| p.split("[[").skip(1))
            .filter_map(|s| s.split("]]").next())
            .map(|t| t.split(['|', '#']).next().unwrap_or(t).trim())
            .collect()
    }

    fn stem(path: &str) -> &str {
        let name = path.rsplit('/').next().unwrap_or(path);
        name.strip_suffix(".md").unwrap_or(name)
    }

    /// Every embedded welcome note is non-empty Markdown with a title, and the
    /// links between them reach a note of the set.
    #[test]
    fn every_welcome_note_is_valid_and_links_resolve() {
        assert!(FILES.len() >= 4, "{}", FILES.len());
        let titles: Vec<&str> = FILES
            .iter()
            .map(|(n, _)| *n)
            .filter(|n| n.ends_with(".md"))
            .map(stem)
            .collect();
        for (name, bytes) in FILES {
            assert!(
                (!name.starts_with('.') || name.starts_with(".assets/"))
                    && !name[1..].contains("/."),
                "{name}"
            );
            let picture = ["png", "jpg", "jpeg", "gif", "webp"]
                .iter()
                .any(|ext| name.to_ascii_lowercase().ends_with(&format!(".{ext}")));
            if picture {
                // A picture a note embeds: bytes only, no title or links to check.
                assert!(!bytes.is_empty(), "{name} is an empty picture");
                continue;
            }
            assert!(name.ends_with(".md"), "{name} is not a Markdown note");
            let text = std::str::from_utf8(bytes).unwrap_or_default();
            assert!(!text.trim().is_empty(), "{name} is empty or not UTF-8");
            assert!(!stem(name).trim().is_empty(), "{name} has no title");
            assert!(
                text.matches("```").count().is_multiple_of(2),
                "{name}: open code fence"
            );
            for target in wikilinks(text) {
                assert!(titles.contains(&target), "{name}: link to {target} is dead");
            }
        }
        assert!(titles.contains(&"Welcome to Delupad"));
        let total: usize = FILES.iter().map(|(_, b)| b.len()).sum();
        assert!(total < 32 * 1024, "the welcome notes grew to {total} bytes");
    }

    /// The tutorial alone, in a library with no other welcome notes, has no dead
    /// links: every wikilink and picture it names is in the tour's own files.
    #[test]
    fn the_tour_alone_has_no_dead_links() {
        let files = tour_files();
        let titles: Vec<&str> = files
            .iter()
            .map(|(n, _)| *n)
            .filter(|n| n.ends_with(".md"))
            .map(stem)
            .collect();
        for (name, bytes) in &files {
            if !name.ends_with(".md") {
                continue;
            }
            let text = std::str::from_utf8(bytes).unwrap_or_default();
            for target in wikilinks(text) {
                assert!(
                    titles.contains(&target),
                    "{name}: link to {target} is dead in the tour alone"
                );
            }
            for src in text.split("](").skip(1) {
                let src = src.split([')', ' ']).next().unwrap_or(src);
                if let Some(rel) = src.strip_prefix("./") {
                    assert!(
                        files.iter().any(|(n, _)| *n == rel),
                        "{name}: picture {src} is not in the tour alone"
                    );
                } else if src.starts_with(".assets/") {
                    assert!(
                        files.iter().any(|(n, _)| *n == src),
                        "{name}: picture {src} is not in the tour alone"
                    );
                }
            }
        }
    }

    /// The tutorial alone is that note and the picture it names, nothing else: a beta
    /// first run gets exactly one note (owner, 14 Dec 2026).
    #[test]
    fn the_tour_brings_its_note_and_picture_only() {
        let files = tour_files();
        assert_eq!(
            files.iter().map(|f| f.0).collect::<Vec<_>>(),
            [".assets/harbour-bench.png", "A short tour of the editor.md"]
        );
        let note = files
            .iter()
            .find(|(name, _)| *name == "A short tour of the editor.md")
            .expect("the tour note");
        let text = std::str::from_utf8(note.1).expect("the tour is UTF-8");
        assert_eq!(note.0.strip_suffix(".md"), Some(TOUR));
        assert!(
            text.contains("harbour-bench.png"),
            "the tour no longer embeds the picture the import brings"
        );
    }
}
