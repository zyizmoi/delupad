//! The welcome notes built into the binaries (apps/delu-pad/welcome, embedded by
//! crates/delu-doc/build.rs): `delu guide import` and Settings › About put them into a
//! folder of their own (`Store::import_welcome`). A new library starts from the demo seed
//! instead (apps/delu-pad/src/welcome.rs, apps/delu-pad/demo).

include!(concat!(env!("OUT_DIR"), "/welcome.rs"));

/// The folder an import makes.
pub const FOLDER: &str = "Delupad Welcome";

#[cfg(test)]
mod tests {
    use super::FILES;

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
}
