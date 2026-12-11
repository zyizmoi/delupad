//! The in-memory note index; links resolve through [`LinkIndex`], the same code the idea
//! graph uses.

use std::collections::BTreeMap;

use delu_annot::NoteId;
use delu_md::WikiLink;
use delu_ports::VaultPath;

use crate::links::LinkIndex;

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

/// The note ID for a frontmatter `id:` value. A valid one is used as it is. Any other non-empty
/// value (`my.note`, a long title) is the user's and is never overwritten: the ID is derived from
/// it instead (`h-` and its FNV-1a hash), stable across reads, so its annotations stay reachable.
fn note_id_of(raw: &str) -> Option<NoteId> {
    let raw = raw.trim();
    if raw.is_empty() {
        None
    } else if is_valid_note_id(raw) {
        Some(NoteId::from(raw))
    } else {
        Some(NoteId::new(format!(
            "h-{:016x}",
            crate::hash::fnv1a64(raw.as_bytes())
        )))
    }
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
            id: delu_md::frontmatter_get(text, "id").and_then(|s| note_id_of(&s)),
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

#[derive(Default)]
pub(crate) struct Index {
    notes: BTreeMap<VaultPath, Entry>,
    /// The notes' names, paths and aliases, and how a link finds them.
    links: LinkIndex,
}

impl Index {
    pub(crate) fn insert(&mut self, path: &VaultPath, text: String) -> &NoteMeta {
        self.remove(path);
        let meta = NoteMeta::build(path, &text);
        self.links.insert(path, &meta.aliases);
        &self
            .notes
            .entry(path.clone())
            .or_insert(Entry { meta, text })
            .meta
    }

    pub(crate) fn remove(&mut self, path: &VaultPath) -> Option<Entry> {
        let old = self.notes.remove(path)?;
        self.links.remove(path);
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

    /// Resolves a link written in `from`, as [`LinkIndex::resolve`] does.
    pub(crate) fn resolve(&self, from: &VaultPath, link: &WikiLink) -> Option<&VaultPath> {
        self.links.resolve(from, &link.target)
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
    fn an_invalid_user_id_derives_a_stable_safe_id() {
        let a = note_id_of("my.note").unwrap();
        assert!(is_valid_note_id(a.as_str()), "{a}");
        assert_eq!(Some(a), note_id_of("my.note"));
        assert_eq!(note_id_of("01ABC").unwrap().as_str(), "01ABC");
        assert_eq!(note_id_of("  "), None);
        assert_ne!(note_id_of("a/b"), note_id_of("a.b"));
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
        assert_eq!(ix.links.alias_count(), 0);
    }
}
