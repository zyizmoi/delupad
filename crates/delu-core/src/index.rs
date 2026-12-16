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

/// The note's identity: its `delu-id:` value when safe, else the
/// legacy beta.2 `id:` it wrote itself
/// ([`delu_md::identity_note_id`]). Reading the legacy key keeps
/// beta.2 libraries whole; writing still only ever writes `delu-id:`.
pub(crate) fn own_id(text: &str) -> Option<NoteId> {
    delu_md::identity_note_id(text).map(NoteId::from)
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
            id: own_id(text),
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
    /// Ids minted for notes whose frontmatter does not parse (an unclosed
    /// fence): the id lives here this session, never in the file, until
    /// the author fixes the frontmatter.
    unfiled: BTreeMap<VaultPath, NoteId>,
}

impl Index {
    /// How many notes carry `id` (more than one: a copy not yet repaired).
    pub(crate) fn id_count(&self, id: &NoteId) -> usize {
        self.notes
            .values()
            .filter(|e| e.meta.id.as_ref() == Some(id))
            .count()
    }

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

    /// Remembers a minted id that could not be written into `path`'s file.
    pub(crate) fn remember_unfiled(&mut self, path: &VaultPath, id: NoteId) {
        self.unfiled.insert(path.clone(), id);
    }

    /// The unfiled id remembered for `path`, if any.
    pub(crate) fn unfiled(&self, path: &VaultPath) -> Option<&NoteId> {
        self.unfiled.get(path)
    }

    /// Forgets any unfiled id for `path`.
    pub(crate) fn forget_unfiled(&mut self, path: &VaultPath) {
        self.unfiled.remove(path);
    }

    /// Forgets the unfiled id for `path` when its frontmatter parses again
    /// (the author fixed the fence; the next mint writes `delu-id:`).
    pub(crate) fn forget_unfiled_if_parses(&mut self, path: &VaultPath, text: &str) {
        if !delu_md::frontmatter_broken(text) {
            self.unfiled.remove(path);
        }
    }

    /// The path holding the unfiled id `id`, if any.
    pub(crate) fn unfiled_path(&self, id: &NoteId) -> Option<&VaultPath> {
        self.unfiled.iter().find(|(_, v)| *v == id).map(|(k, _)| k)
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
    fn only_deluid_counts_as_ours() {
        assert!(delu_md::is_our_log_id("00000000000009515GDCKH559V"));
        assert!(delu_md::is_our_log_id("mv-0123456789abcdef"));
        assert!(!delu_md::is_our_log_id("01M9XC8J7P0001N1238K0PYGFJ"));
        assert!(!delu_md::is_our_log_id("202401011200"));
        assert!(!delu_md::is_our_log_id(""));
        // A beta.2 ULID-shaped `id:` is the legacy identity it wrote;
        // any other shape is the author's own key, never read as ours.
        let beta2 = NoteMeta::build(
            &p("a.md"),
            "---\nid: 01M9XC8J7P0001N1238K0PYGFJ\n---\n# A\n",
        );
        assert_eq!(
            beta2.id.as_ref().map(NoteId::as_str),
            Some("01M9XC8J7P0001N1238K0PYGFJ")
        );
        for authored in ["id: 202401011200", "id: project-x", "id: my.note"] {
            let m = NoteMeta::build(&p("a.md"), &format!("---\n{authored}\n---\n# A\n"));
            assert_eq!(m.id, None, "{authored}");
        }
        let beside = NoteMeta::build(
            &p("a.md"),
            "---\nid: project-x\ndelu-id: 01M9XC8J7P0001N1238K0PYGFJ\n---\n# A\n",
        );
        assert_eq!(
            beside.id.as_ref().map(NoteId::as_str),
            Some("01M9XC8J7P0001N1238K0PYGFJ")
        );
        // A legacy timestamp-0 log id under delu-id is ours too.
        let legacy = NoteMeta::build(
            &p("a.md"),
            "---\ndelu-id: 00000000000009515GDCKH559V\n---\n# A\n",
        );
        assert_eq!(
            legacy.id.as_ref().map(NoteId::as_str),
            Some("00000000000009515GDCKH559V")
        );
    }

    #[test]
    fn meta_fields() {
        let mut ix = Index::default();
        let meta = ix.insert(
            &p("n.md"),
            "---\ndelu-id: 01M9XC8J7P0001N1238K0PYGFJ\n---\n# T\n\nSee [[x|y]] #one #one #two\n"
                .into(),
        );
        assert_eq!(
            meta.id.as_ref().map(NoteId::as_str),
            Some("01M9XC8J7P0001N1238K0PYGFJ")
        );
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
