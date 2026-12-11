//! Obsidian-style link resolution, in one place: the note index ([`crate::index::Index`], and
//! through it the app's backlinks) and the idea graph (`delu_graph::StemResolver`) both ask
//! here, so a link means the same thing everywhere.

use crate::index::fold_case;
use delu_ports::VaultPath;
use std::collections::{BTreeSet, HashMap};

/// The notes a link can name: by file name without `.md` (any case; the shallowest, then the
/// shortest path wins), by a path relative to the linking note (`../Essays/Name.md`), from the
/// vault root, by the tail of any path, or by an alias the note also carries.
///
/// A link target that climbs out of the vault (`../../../x`) resolves to nothing; a picture or
/// other file that is not a note does too.
///
/// ```
/// use delu_core::LinkIndex;
/// use delu_ports::VaultPath;
/// let essays = VaultPath::new("Essays/Slow.md")?;
/// let bench = VaultPath::new("Projects/Bench.md")?;
/// let mut links = LinkIndex::new();
/// links.insert(&essays, &[]);
/// links.insert(&bench, &["the bench survey".to_owned()]);
/// let from = VaultPath::new("Daily/2026-10-12.md")?;
/// assert_eq!(links.resolve(&from, "../Projects/Bench.md"), Some(&bench));
/// assert_eq!(links.resolve(&from, "The bench survey"), Some(&bench));
/// assert_eq!(links.resolve(&from, "Slow"), Some(&essays));
/// assert_eq!(links.resolve(&from, "Missing"), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct LinkIndex {
    /// Lower-cased file stem -> notes with that stem.
    stems: HashMap<String, BTreeSet<VaultPath>>,
    /// Lower-cased alias -> notes that list it.
    aliases: HashMap<String, BTreeSet<VaultPath>>,
    /// Lower-cased path without ".md" -> notes (`A.md` and `a.md` fold to one key).
    paths: HashMap<String, BTreeSet<VaultPath>>,
}

fn strip_md(s: &str) -> &str {
    let n = s.len();
    if n >= 3
        && s.get(n - 3..)
            .is_some_and(|e| e.eq_ignore_ascii_case(".md"))
    {
        s.get(..n - 3).unwrap_or(s)
    } else {
        s
    }
}

fn path_key(path: &VaultPath) -> String {
    fold_case(strip_md(path.as_str()))
}

/// The shallowest, then shortest, path in `paths`.
fn nearest(paths: &BTreeSet<VaultPath>) -> Option<&VaultPath> {
    paths
        .iter()
        .min_by_key(|p| (p.depth(), p.as_str().len(), p.as_str()))
}

/// `dir` + `rel`, resolving '.' and '..'. `None` if it climbs out of the vault.
fn normalize(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

impl LinkIndex {
    /// An index with no notes yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `path`, replacing what it had before: its file name, its full path, and each of
    /// `aliases` (a frontmatter `aliases:` name, or one the note had before a rename or a move).
    /// Blank aliases are ignored; a note with no aliases passes `&[]`.
    pub fn insert(&mut self, path: &VaultPath, aliases: &[String]) {
        self.remove(path);
        self.stems
            .entry(fold_case(path.stem()))
            .or_default()
            .insert(path.clone());
        self.paths
            .entry(path_key(path))
            .or_default()
            .insert(path.clone());
        for alias in aliases {
            let name = alias.trim();
            if !name.is_empty() {
                self.aliases
                    .entry(fold_case(name))
                    .or_default()
                    .insert(path.clone());
            }
        }
    }

    /// Removes `path` and its aliases, if it was there.
    pub fn remove(&mut self, path: &VaultPath) {
        let key = path_key(path);
        if let Some(set) = self.paths.get_mut(&key) {
            set.remove(path);
            if set.is_empty() {
                self.paths.remove(&key);
            }
        }
        let stem = fold_case(path.stem());
        if let Some(set) = self.stems.get_mut(&stem) {
            set.remove(path);
        }
        if self.stems.get(&stem).is_some_and(BTreeSet::is_empty) {
            self.stems.remove(&stem);
        }
        for set in self.aliases.values_mut() {
            set.remove(path);
        }
        self.aliases.retain(|_, set| !set.is_empty());
    }

    /// The note `target` names, seen from `from`: a path relative to the linking note
    /// (`../Essays/Name.md`), a path from the vault root, the tail of a path, a file name without
    /// `.md` (any case), or an alias. An empty target is the note itself. `None` when no note has
    /// the name, and for a path that climbs out of the vault.
    #[must_use]
    pub fn resolve(&self, from: &VaultPath, target: &str) -> Option<&VaultPath> {
        let target = target.trim();
        if target.is_empty() {
            return self
                .paths
                .get(&path_key(from))
                .and_then(|set| set.get(from));
        }
        let target = strip_md(target.trim_start_matches('/'));
        let by_name = if target.contains('/') {
            self.resolve_path(from, target)
        } else {
            self.stems.get(&fold_case(target)).and_then(nearest)
        };
        by_name.or_else(|| self.aliases.get(&fold_case(target)).and_then(nearest))
    }

    fn resolve_path(&self, from: &VaultPath, target: &str) -> Option<&VaultPath> {
        let relative = normalize(from.parent(), target);
        let rooted = normalize("", target);
        for key in [relative, rooted].into_iter().flatten() {
            if let Some(p) = self.paths.get(&fold_case(&key)).and_then(nearest) {
                return Some(p);
            }
        }
        let tail = format!("/{}", fold_case(target));
        self.paths
            .iter()
            .filter(|(k, _)| k.ends_with(&tail))
            .flat_map(|(_, set)| set.iter())
            .min_by_key(|p| (p.depth(), p.as_str().len(), p.as_str()))
    }

    /// How many aliases are registered (tests: no alias outlives its note).
    #[cfg(test)]
    pub(crate) fn alias_count(&self) -> usize {
        self.aliases.values().map(BTreeSet::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> VaultPath {
        VaultPath::new(s).unwrap()
    }

    fn index(files: &[&str]) -> LinkIndex {
        let mut links = LinkIndex::new();
        for f in files {
            links.insert(&p(f), &[]);
        }
        links
    }

    #[test]
    fn paths_that_differ_only_in_case_both_resolve_and_survive_a_removal() {
        let mut links = index(&["A/Note.md", "a/note.md"]);
        let from = p("x.md");
        assert!(links.resolve(&from, "a/note").is_some());
        links.remove(&p("a/note.md"));
        assert_eq!(
            links
                .resolve(&from, "a/note")
                .map(ToString::to_string)
                .as_deref(),
            Some("A/Note.md"),
            "the other one still resolves"
        );
        assert_eq!(links.resolve(&p("A/Note.md"), ""), Some(&p("A/Note.md")));
    }

    #[test]
    fn file_relative_paths_resolve_from_the_linking_note() {
        let links = index(&[
            "Daily/2026-10-12.md",
            "Projects/The bench survey.md",
            "Ideas/Cities/The bench test.md",
            "Ideas/Cities/A square that empties.md",
            "top.md",
        ]);
        let from = p("Ideas/Cities/A square that empties.md");
        let r = |t: &str| links.resolve(&from, t).map(ToString::to_string);
        assert_eq!(
            r("../../Projects/The bench survey.md").as_deref(),
            Some("Projects/The bench survey.md")
        );
        assert_eq!(
            r("../../Projects/The bench survey").as_deref(),
            Some("Projects/The bench survey.md"),
            "without .md"
        );
        assert_eq!(
            r("../Cities/The bench test").as_deref(),
            Some("Ideas/Cities/The bench test.md")
        );
        assert_eq!(
            r("./A square that empties").as_deref(),
            Some("Ideas/Cities/A square that empties.md"),
            "the note itself; the graph drops a self link when it makes edges"
        );
        assert_eq!(r("../../top").as_deref(), Some("top.md"));
        assert_eq!(r("../../../top"), None, "climbs out of the vault");
    }

    #[test]
    fn a_relative_path_beats_a_tail_match() {
        let links = index(&["a/b/Note.md", "b/Note.md", "c/d/Note.md"]);
        let from = p("a/x.md");
        assert_eq!(
            links
                .resolve(&from, "b/Note")
                .map(ToString::to_string)
                .as_deref(),
            Some("a/b/Note.md"),
            "relative to the linking note's folder"
        );
        assert_eq!(
            links
                .resolve(&p("z.md"), "b/Note")
                .map(ToString::to_string)
                .as_deref(),
            Some("b/Note.md"),
            "rooted, then the shallowest tail"
        );
    }

    #[test]
    fn pictures_and_paths_outside_the_vault_are_not_notes() {
        let links = index(&["Projects/The bench survey.md"]);
        let from = p("Projects/The bench survey.md");
        assert_eq!(links.resolve(&from, "../.assets/harbour-bench.png"), None);
        assert_eq!(links.resolve(&from, "../Nowhere.md"), None);
    }

    #[test]
    fn aliases_follow_their_note() {
        let mut links = LinkIndex::new();
        links.insert(&p("A.md"), &["Shared".to_owned(), " A name ".to_owned()]);
        links.insert(&p("B/B.md"), &["Shared".to_owned()]);
        // The shallowest alias wins, as a name would.
        assert_eq!(links.resolve(&p("x.md"), "shared"), Some(&p("A.md")));
        assert_eq!(links.resolve(&p("x.md"), "a name"), Some(&p("A.md")));
        links.remove(&p("A.md"));
        assert_eq!(links.resolve(&p("x.md"), "shared"), Some(&p("B/B.md")));
        links.insert(&p("B/B.md"), &[]);
        assert_eq!(links.resolve(&p("x.md"), "shared"), None);
        assert_eq!(links.alias_count(), 0);
    }

    #[test]
    fn a_name_beats_an_alias() {
        let mut links = LinkIndex::new();
        links.insert(&p("Zoning.md"), &[]);
        links.insert(&p("Essay.md"), &["zoning".to_owned()]);
        assert_eq!(
            links.resolve(&p("x.md"), "ZONING"),
            Some(&p("Zoning.md")),
            "a note's own name beats another note's alias"
        );
    }

    #[test]
    fn an_empty_target_is_the_note_itself() {
        let links = index(&["a.md"]);
        assert_eq!(links.resolve(&p("a.md"), ""), Some(&p("a.md")));
        assert_eq!(links.resolve(&p("gone.md"), "  "), None);
    }

    #[test]
    fn the_tables_follow_inserts_and_removals() {
        let mut links = index(&["a/n.md", "n.md"]);
        links.remove(&p("n.md"));
        assert_eq!(links.resolve(&p("z.md"), "n"), Some(&p("a/n.md")));
        links.remove(&p("a/n.md"));
        assert_eq!(links.resolve(&p("z.md"), "n"), None);
        links.remove(&p("a/n.md"));
        assert_eq!(links.resolve(&p("z.md"), "n"), None, "removed twice");
    }
}
