//! The in-memory note index and Obsidian-style link resolution.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use delu_annot::NoteId;
use delu_md::WikiLink;
use delu_ports::VaultPath;

/// What the index knows about one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteMeta {
    /// Where the note lives.
    pub path: VaultPath,
    /// First heading, else the file name without extension.
    pub title: String,
    /// The frontmatter `id`, if the note has been annotated.
    pub id: Option<NoteId>,
    /// Tag names (no '#'), sorted and unique.
    pub tags: Vec<String>,
    /// Alternative names from the frontmatter `aliases:` list, trimmed, sorted and unique.
    pub aliases: Vec<String>,
    /// Links to other notes, in document order.
    pub links: Vec<WikiLink>,
    /// Words in the note body.
    pub word_count: usize,
}

/// True if `id` is safe to use as a sidecar file name.
pub(crate) fn is_valid_note_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The frontmatter `aliases:` names: trimmed, without blanks, sorted and unique.
fn alias_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = delu_md::frontmatter_get_list(text, "aliases")
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

impl NoteMeta {
    fn build(path: &VaultPath, text: &str) -> Self {
        let mut tags: Vec<String> = delu_md::tags(text).into_iter().map(|t| t.name).collect();
        tags.sort();
        tags.dedup();
        Self {
            path: path.clone(),
            title: delu_md::title(text, path.stem()),
            id: delu_md::frontmatter_get(text, "id")
                .filter(|s| is_valid_note_id(s))
                .map(NoteId::from),
            tags,
            aliases: alias_names(text),
            links: delu_md::links(text),
            word_count: delu_md::word_count(text),
        }
    }
}

pub(crate) struct Entry {
    pub(crate) meta: NoteMeta,
    pub(crate) text: String,
}

/// Lower-cases without changing the number of chars (so char offsets stay valid).
pub(crate) fn fold_case(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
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

/// The shallowest, then shortest, path in `paths`.
fn nearest(paths: &BTreeSet<VaultPath>) -> Option<&VaultPath> {
    paths
        .iter()
        .min_by_key(|p| (p.depth(), p.as_str().len(), p.as_str()))
}

#[derive(Default)]
pub(crate) struct Index {
    notes: BTreeMap<VaultPath, Entry>,
    /// Lower-cased file stem -> notes with that stem.
    by_stem: HashMap<String, BTreeSet<VaultPath>>,
    /// Lower-cased frontmatter alias -> notes that list it.
    by_alias: HashMap<String, BTreeSet<VaultPath>>,
    /// Lower-cased path without ".md" -> note.
    by_key: HashMap<String, VaultPath>,
}

fn path_key(path: &VaultPath) -> String {
    fold_case(strip_md(path.as_str()))
}

impl Index {
    pub(crate) fn insert(&mut self, path: &VaultPath, text: String) -> &NoteMeta {
        self.remove(path);
        self.by_stem
            .entry(fold_case(path.stem()))
            .or_default()
            .insert(path.clone());
        self.by_key.insert(path_key(path), path.clone());
        let meta = NoteMeta::build(path, &text);
        for alias in &meta.aliases {
            self.by_alias
                .entry(fold_case(alias))
                .or_default()
                .insert(path.clone());
        }
        &self
            .notes
            .entry(path.clone())
            .or_insert(Entry { meta, text })
            .meta
    }

    pub(crate) fn remove(&mut self, path: &VaultPath) -> Option<Entry> {
        let old = self.notes.remove(path)?;
        let stem = fold_case(path.stem());
        if let Some(set) = self.by_stem.get_mut(&stem) {
            set.remove(path);
            if set.is_empty() {
                self.by_stem.remove(&stem);
            }
        }
        self.by_key.remove(&path_key(path));
        for alias in &old.meta.aliases {
            let key = fold_case(alias);
            if let Some(set) = self.by_alias.get_mut(&key) {
                set.remove(path);
                if set.is_empty() {
                    self.by_alias.remove(&key);
                }
            }
        }
        Some(old)
    }

    pub(crate) fn get(&self, path: &VaultPath) -> Option<&Entry> {
        self.notes.get(path)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.notes.values()
    }

    pub(crate) fn len(&self) -> usize {
        self.notes.len()
    }

    /// Resolves a link written in `from`.
    ///
    /// Names match the file name without extension, ignoring case; if several notes share it
    /// the shallowest, then shortest path wins. Links with a '/' are tried relative to the
    /// linking note's folder, then from the vault root, then as the tail of any path. Only when
    /// no note has the name does a frontmatter alias match, with the same tie-break.
    pub(crate) fn resolve(&self, from: &VaultPath, link: &WikiLink) -> Option<&VaultPath> {
        let target = link.target.trim();
        if target.is_empty() {
            return self.notes.get_key_value(from).map(|(k, _)| k);
        }
        let target = strip_md(target.trim_start_matches('/'));
        let by_name = if target.contains('/') {
            self.resolve_path(from, target)
        } else {
            self.by_stem.get(&fold_case(target)).and_then(nearest)
        };
        by_name.or_else(|| self.by_alias.get(&fold_case(target)).and_then(nearest))
    }

    fn resolve_path(&self, from: &VaultPath, target: &str) -> Option<&VaultPath> {
        let relative = normalize(from.parent(), target);
        let rooted = normalize("", target);
        for key in [relative, rooted].into_iter().flatten() {
            if let Some(p) = self.by_key.get(&fold_case(&key)) {
                return Some(p);
            }
        }
        let tail = format!("/{}", fold_case(target));
        self.by_key
            .iter()
            .filter(|(k, _)| k.ends_with(&tail))
            .map(|(_, p)| p)
            .min_by_key(|p| (p.depth(), p.as_str().len(), p.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> VaultPath {
        VaultPath::new(s).unwrap()
    }

    fn link(t: &str) -> WikiLink {
        delu_md::links(&format!("[[{t}]]")).remove(0)
    }

    fn index(files: &[&str]) -> Index {
        let mut ix = Index::default();
        for f in files {
            ix.insert(&p(f), String::new());
        }
        ix
    }

    #[test]
    fn name_is_case_insensitive_and_shortest_wins() {
        let ix = index(&["deep/er/Zoning.md", "ideas/Zoning.md", "zoning.md"]);
        let r = |t: &str| ix.resolve(&p("x.md"), &link(t)).map(ToString::to_string);
        assert_eq!(r("ZONING").as_deref(), Some("zoning.md"));
        assert_eq!(r("zoning.md").as_deref(), Some("zoning.md"));
        assert_eq!(r("missing"), None);
    }

    #[test]
    fn path_links() {
        let ix = index(&["a/b/c.md", "x/c.md", "top.md"]);
        let from = p("a/b/n.md");
        let r = |t: &str| ix.resolve(&from, &link(t)).map(ToString::to_string);
        assert_eq!(r("a/b/c").as_deref(), Some("a/b/c.md"));
        assert_eq!(r("x/C").as_deref(), Some("x/c.md"));
        assert_eq!(r("b/c").as_deref(), Some("a/b/c.md"), "tail match");
        assert_eq!(r("../../top").as_deref(), Some("top.md"));
        assert_eq!(r("../../x/c").as_deref(), Some("x/c.md"));
        assert_eq!(r("../../../x/c"), None, "climbs out of the vault");
        assert_eq!(r("nope/c"), None);
    }

    #[test]
    fn same_note_link_resolves_to_self() {
        let ix = index(&["a.md"]);
        let l = delu_md::links("[[#Heading]]").remove(0);
        assert_eq!(ix.resolve(&p("a.md"), &l), Some(&p("a.md")));
        assert_eq!(ix.resolve(&p("gone.md"), &l), None);
    }

    #[test]
    fn insert_and_remove_keep_lookup_tables_in_step() {
        let mut ix = index(&["a/n.md", "n.md"]);
        assert_eq!(ix.len(), 2);
        ix.remove(&p("n.md"));
        assert_eq!(ix.resolve(&p("z.md"), &link("n")), Some(&p("a/n.md")));
        ix.remove(&p("a/n.md"));
        assert_eq!(ix.resolve(&p("z.md"), &link("n")), None);
        ix.insert(&p("n.md"), "# Title\n".into());
        ix.insert(&p("n.md"), "# Other\n".into());
        assert_eq!(ix.len(), 1);
        assert_eq!(
            ix.get(&p("n.md")).map(|e| e.meta.title.as_str()),
            Some("Other")
        );
    }

    #[test]
    fn id_validation() {
        assert!(is_valid_note_id("01JF3K-abc_9"));
        assert!(!is_valid_note_id("../x"));
        assert!(!is_valid_note_id(""));
        assert!(!is_valid_note_id("a b"));
    }

    #[test]
    fn meta_fields() {
        let mut ix = Index::default();
        let meta = ix.insert(
            &p("n.md"),
            "---\nid: abc\n---\n# T\n\nSee [[x|y]] #one #one #two\n".into(),
        );
        assert_eq!(meta.id.as_ref().map(NoteId::as_str), Some("abc"));
        assert_eq!(meta.title, "T");
        assert_eq!(meta.tags, ["one", "two"]);
        assert_eq!(meta.links.len(), 1);
        assert!(meta.word_count > 0);
    }

    fn put(ix: &mut Index, path: &str, text: &str) {
        ix.insert(&p(path), text.to_owned());
    }

    #[test]
    fn aliases_are_trimmed_sorted_and_unique() {
        let mut ix = Index::default();
        let meta = ix.insert(
            &p("n.md"),
            "---\naliases:\n  - \" B \"\n  - A\n  - A\n  - \"\"\n---\n".into(),
        );
        assert_eq!(meta.aliases, ["A", "B"]);
    }

    #[test]
    fn name_beats_alias_and_alias_ties_go_shallowest() {
        let mut ix = Index::default();
        put(&mut ix, "Zoning.md", "# Zoning\n");
        put(
            &mut ix,
            "Essay.md",
            "---\naliases: [Parking, zoning]\n---\n",
        );
        put(&mut ix, "Work/Roadmap.md", "---\naliases:\n  - Plan\n---\n");
        put(
            &mut ix,
            "Archive/2020/Old.md",
            "---\naliases:\n  - \"Plan\"\n  - Old plan\n---\n",
        );
        let r = |t: &str| ix.resolve(&p("x.md"), &link(t)).map(ToString::to_string);
        assert_eq!(r("PARKING").as_deref(), Some("Essay.md"), "alias, any case");
        assert_eq!(
            r("zoning").as_deref(),
            Some("Zoning.md"),
            "name beats alias"
        );
        assert_eq!(
            r("Plan").as_deref(),
            Some("Work/Roadmap.md"),
            "shallowest alias"
        );
        assert_eq!(r("old plan").as_deref(), Some("Archive/2020/Old.md"));
        assert_eq!(r("missing"), None);
    }

    #[test]
    fn alias_table_follows_inserts_and_removals() {
        let mut ix = Index::default();
        put(&mut ix, "A.md", "---\naliases: [Shared]\n---\n");
        put(&mut ix, "B/B.md", "---\naliases: [Shared]\n---\n");
        let r = |ix: &Index| {
            ix.resolve(&p("x.md"), &link("shared"))
                .map(ToString::to_string)
        };
        assert_eq!(r(&ix).as_deref(), Some("A.md"));
        ix.remove(&p("A.md"));
        assert_eq!(r(&ix).as_deref(), Some("B/B.md"));
        // Re-indexing without the alias drops it from the table.
        put(&mut ix, "B/B.md", "# No alias now\n");
        assert_eq!(r(&ix), None);
        assert!(ix.by_alias.is_empty());
    }
}
