//! Relations you wrote, read from the notes: links, embeds, tags, citations and frontmatter keys.

use crate::{
    Edge, EdgeId, EdgeType, Evidence, GraphData, IdeaDraft, IdeaId, IdeaNode, NodeId, NoteKey,
    Origin, RelationKeys, SourceKind, SourceRef, Stated,
};
use delu_annot::{Anchor, quote_in_text};
use delu_core::{WikiLink, Workspace};
use delu_md::{BlockKind, Document, LinkKind};
use delu_ports::{Clock, IdGen, Vault};
use std::collections::{BTreeSet, HashMap};

/// A note handed to the graph: its path and its text. The graph never keeps the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSource {
    /// Where the note lives.
    pub key: NoteKey,
    /// The full Markdown, frontmatter included.
    pub text: String,
}

impl NoteSource {
    /// A note source.
    #[must_use]
    pub fn new(key: NoteKey, text: impl Into<String>) -> Self {
        Self {
            key,
            text: text.into(),
        }
    }
}

/// A link between a note the graph reads and one of another main folder, as the app's list of
/// links has it. The other note is a node with its title only: no text, so nothing is compared
/// with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideLink {
    /// The note the graph reads.
    pub here: NoteKey,
    /// The note of the other folder ([`NoteKey::outside`]).
    pub there: NoteKey,
    /// The other note's title.
    pub title: String,
    /// The link is written in `here`.
    pub outgoing: bool,
}

/// Adds the links to and from other main folders, once the notes are in. A link whose note the
/// graph does not have adds nothing.
///
/// ```
/// use delu_graph::{GraphData, NoteKey, OutsideLink, add_outside_links};
/// let mut data = GraphData::default();
/// let here = NoteKey::new("a.md")?;
/// data.add_note(here.clone(), "a", 1, 1, false);
/// let there = NoteKey::outside("Work", "b.md")?;
/// let link = OutsideLink { here, there, title: "b".into(), outgoing: true };
/// add_outside_links(&mut data, &[link.clone(), link], 0);
/// assert_eq!((data.node_count(), data.edge_count()), (2, 1));
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
pub fn add_outside_links(data: &mut GraphData, links: &[OutsideLink], now: i64) {
    for link in links {
        let Some(here) = data.note_id(&link.here) else {
            continue;
        };
        let there = data.add_note(link.there.clone(), link.title.as_str(), 0, 0, false);
        let (from, to, a, b) = if link.outgoing {
            (here, there, &link.here, &link.there)
        } else {
            (there, here, &link.there, &link.here)
        };
        let id = EdgeId::derive(EdgeType::LinksTo, a.as_str(), b.as_str(), "");
        let mut e = Edge::new(EdgeType::LinksTo, from, to, Origin::Authored, id);
        e.at = now;
        data.add_edge(e);
    }
}

/// Finds the note a link name points at.
pub trait LinkResolver {
    /// The note `name` (as written inside `[[…]]`) names, seen from note `from`.
    fn resolve_name(&self, from: &NoteKey, name: &str) -> Option<NoteKey>;
}

impl<V: Vault, C: Clock, I: IdGen> LinkResolver for Workspace<V, C, I> {
    fn resolve_name(&self, from: &NoteKey, name: &str) -> Option<NoteKey> {
        let link = WikiLink {
            target: name.to_owned(),
            heading: None,
            block: None,
            alias: None,
            embed: false,
            kind: LinkKind::Wiki,
            range: 0..0,
        };
        self.resolve(from.path(), &link)
            .map(|p| NoteKey::from(p.clone()))
    }
}

/// Link resolution over a list of notes, through [`delu_core::LinkIndex`]: the same code the
/// app's link index uses. A link finds its note by file name without `.md` (any case; the
/// shallowest, then the shortest path wins), by a path relative to the linking note
/// (`../Essays/Name.md`), from the vault root, by the tail of any path, or by a name the note had
/// before a rename or a move ([`Places`]).
///
/// ```
/// use delu_graph::{LinkResolver, NoteKey, StemResolver};
/// let keys = [NoteKey::new("a/Parking.md")?, NoteKey::new("Parking.md")?, NoteKey::new("b/Flat.md")?];
/// let r = StemResolver::new(keys.iter());
/// let from = NoteKey::new("b/Flat.md")?;
/// assert_eq!(r.resolve_name(&from, "parking"), Some(NoteKey::new("Parking.md")?));
/// assert_eq!(r.resolve_name(&from, "a/Parking"), Some(NoteKey::new("a/Parking.md")?));
/// assert_eq!(r.resolve_name(&from, "../Parking"), Some(NoteKey::new("Parking.md")?));
/// assert_eq!(r.resolve_name(&from, "Missing"), None);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct StemResolver {
    links: delu_core::LinkIndex,
}

fn strip_md(s: &str) -> &str {
    s.strip_suffix(".md").unwrap_or(s)
}

impl StemResolver {
    /// Indexes the given notes, and the names notes had before they were renamed or moved
    /// ([`Places::aliases`]): a link written with the old name still finds its note, unless a note
    /// holds that name now.
    ///
    /// ```
    /// use delu_graph::{LinkResolver, NoteKey, Places, StemResolver};
    /// let keys = [NoteKey::new("Essays/Talent x.md")?, NoteKey::new("Other.md")?];
    /// let places = Places::default().moved([("Essays/Talent.md", "Essays/Talent x.md")]);
    /// let r = StemResolver::following(keys.iter(), &places);
    /// let from = NoteKey::new("Other.md")?;
    /// assert_eq!(r.resolve_name(&from, "Talent"), Some(keys[0].clone()));
    /// assert_eq!(r.resolve_name(&from, "Essays/Talent"), Some(keys[0].clone()));
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    pub fn following<'a>(keys: impl Iterator<Item = &'a NoteKey>, places: &crate::Places) -> Self {
        let keys: Vec<&NoteKey> = keys.collect();
        let live: HashMap<&str, &NoteKey> = keys.iter().map(|k| (k.as_str(), *k)).collect();
        // Each old path, and the file name it was known by, as a name of the note it became.
        let mut old_names: HashMap<&str, Vec<String>> = HashMap::new();
        for (was, new) in places.aliases() {
            let Some(k) = live.get(new) else { continue };
            let Ok(was) = NoteKey::new(was) else { continue };
            let names = old_names.entry(k.as_str()).or_default();
            let path = strip_md(was.as_str());
            names.push(path.to_owned());
            if was.title_hint() != path {
                names.push(was.title_hint().to_owned());
            }
        }
        let mut r = Self::default();
        for k in keys {
            let names = old_names.get(k.as_str()).map_or(&[][..], Vec::as_slice);
            r.links.insert(k.path(), names);
        }
        r
    }

    /// Indexes the given notes.
    pub fn new<'a>(keys: impl Iterator<Item = &'a NoteKey>) -> Self {
        let mut r = Self::default();
        for k in keys {
            r.links.insert(k.path(), &[]);
        }
        r
    }
}

impl LinkResolver for StemResolver {
    fn resolve_name(&self, from: &NoteKey, name: &str) -> Option<NoteKey> {
        // An empty name is a link inside the note itself (`[[#Heading]]`): not an edge.
        if name.trim().is_empty() {
            return None;
        }
        self.links
            .resolve(from.path(), name)
            .cloned()
            .map(NoteKey::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[&str]) -> Vec<NoteKey> {
        names.iter().map(|n| NoteKey::new(n).unwrap()).collect()
    }

    fn resolve(r: &StemResolver, from: &str, target: &str) -> Option<String> {
        r.resolve_name(&NoteKey::new(from).unwrap(), target)
            .map(|k| k.as_str().to_owned())
    }

    /// A Markdown link written as a path from the linking note (`../Projects/Name.md`) reaches
    /// its note, as the app's link index does; a picture or a path out of the vault does not.
    #[test]
    fn file_relative_paths_reach_their_notes() {
        let keys = keys(&[
            "Daily/2026-10-12.md",
            "Projects/The bench survey.md",
            "Ideas/Cities/A square that empties.md",
        ]);
        let r = StemResolver::new(keys.iter());
        assert_eq!(
            resolve(&r, "Daily/2026-10-12.md", "../Projects/The bench survey").as_deref(),
            Some("Projects/The bench survey.md")
        );
        assert_eq!(
            resolve(
                &r,
                "Ideas/Cities/A square that empties.md",
                "../../Projects/The bench survey"
            )
            .as_deref(),
            Some("Projects/The bench survey.md")
        );
        assert_eq!(
            resolve(
                &r,
                "Ideas/Cities/A square that empties.md",
                "../Cities/A square that empties"
            )
            .as_deref(),
            Some("Ideas/Cities/A square that empties.md"),
            "a self link resolves; the graph drops it when it makes edges"
        );
        assert_eq!(
            resolve(
                &r,
                "Projects/The bench survey.md",
                "../.assets/harbour-bench.png"
            ),
            None,
            "a picture is not a note"
        );
        assert_eq!(
            resolve(&r, "Daily/2026-10-12.md", "../../../The bench survey"),
            None,
            "a path that climbs out of the vault"
        );
    }

    /// An old name resolves through [`Places`] until a note holds it again.
    #[test]
    fn an_old_name_resolves_only_while_no_note_holds_it() {
        let notes = keys(&["Essays/Talent x.md", "Other.md"]);
        let places = crate::Places::default().moved([("Essays/Talent.md", "Essays/Talent x.md")]);
        let r = StemResolver::following(notes.iter(), &places);
        assert_eq!(
            resolve(&r, "Other.md", "Talent").as_deref(),
            Some("Essays/Talent x.md")
        );
        assert_eq!(
            resolve(&r, "Other.md", "Essays/Talent").as_deref(),
            Some("Essays/Talent x.md")
        );
        // A note with that name now wins over the old one.
        let moved_in = keys(&["Essays/Talent x.md", "Talent.md"]);
        let r = StemResolver::following(moved_in.iter(), &places);
        assert_eq!(
            resolve(&r, "Other.md", "Talent").as_deref(),
            Some("Talent.md")
        );
    }

    /// A dangling `[[…]]` gets its edge on the build after its note appears (added, or
    /// renamed onto the name), and loses it when the note is renamed away: ingestion reads
    /// the linking note's text and resolves against the notes of that build, so no cached
    /// resolution can strand it.
    #[test]
    fn a_dangling_wikilink_gets_its_edge_when_its_note_appears() {
        let src = |key: &str, text: &str| NoteSource::new(NoteKey::new(key).unwrap(), text);
        let links = |notes: &[NoteSource]| -> Vec<(String, String)> {
            let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
            let mut data = GraphData::default();
            ingest(notes, &resolver, &ExtractConfig::default(), 0, &mut data);
            data.edges()
                .iter()
                .filter(|e| {
                    e.ty == EdgeType::LinksTo
                        && data.note(e.from).is_some()
                        && data.note(e.to).is_some()
                })
                .map(|e| {
                    (
                        data.note(e.from).unwrap().key.as_str().to_owned(),
                        data.note(e.to).unwrap().key.as_str().to_owned(),
                    )
                })
                .collect()
        };
        let b = src("乙.md", "See [[丙]] and [[丁]].\n");
        assert!(links(std::slice::from_ref(&b)).is_empty(), "both dangling");
        let added = [b.clone(), src("丙.md", "# C\n")];
        assert_eq!(
            links(&added),
            vec![("乙.md".to_owned(), "丙.md".to_owned())],
            "added: resolves to the new note"
        );
        let renamed_to = [b.clone(), src("丁.md", "# D\n")];
        assert_eq!(
            links(&renamed_to),
            vec![("乙.md".to_owned(), "丁.md".to_owned())],
            "renamed onto the name: resolves"
        );
        let renamed_away = [src("乙.md", "See [[丙]].\n"), src("丁.md", "# D\n")];
        assert!(
            links(&renamed_away).is_empty(),
            "renamed away: dangles again, no edge to the new name"
        );
    }
}

/// Settings for reading relations out of notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractConfig {
    /// Frontmatter keys and the relations they stand for.
    pub relation_keys: RelationKeys,
    /// Folders whose notes are sources (a link to one is a citation).
    pub source_folders: Vec<String>,
    /// Passages with fewer words than this are not compared by meaning.
    pub min_passage_words: usize,
    /// Questions with fewer words than this are ignored.
    pub min_question_words: usize,
}

impl Default for ExtractConfig {
    fn default() -> Self {
        Self {
            relation_keys: RelationKeys::default(),
            source_folders: vec!["Reading notes".to_owned()],
            min_passage_words: 4,
            min_question_words: 5,
        }
    }
}

/// A block of prose, the unit that is compared by meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// Index of the block in the note.
    pub block: u32,
    /// Byte range of the block in the note text.
    pub bytes: std::ops::Range<usize>,
    /// The block's plain text (markup removed).
    pub text: String,
}

/// A question sentence from a note, grounded in the note text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Index of the block it is in.
    pub block: u32,
    /// The sentence, verbatim, as an anchor.
    pub anchor: Anchor,
    /// Index into the note's ideas of the idea holding this question, when one does.
    pub idea: Option<usize>,
}

/// What reading one note produced besides edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedNote {
    /// The note.
    pub key: NoteKey,
    /// Its node.
    pub node: NodeId,
    /// Content hash.
    pub hash: u64,
    /// Prose blocks, for similarity.
    pub passages: Vec<Passage>,
    /// Question sentences.
    pub questions: Vec<Question>,
    /// Ideas inside the note, in reading order.
    pub ideas: Vec<IdeaDraft>,
    /// Node of each idea in `ideas` (`None` where the range overflowed `u32` and no node
    /// was made), aligned by index: callers need not search the graph for them.
    pub idea_nodes: Vec<Option<NodeId>>,
}

/// FNV-1a over the bytes of `s`: a quick change detector, not a security hash.
#[must_use]
pub fn content_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Byte-to-char conversion walked in document order: links arrive sorted by byte
/// offset, so counting chars from the last answer instead of from the start keeps a
/// note with many links linear instead of quadratic. A range behind the cursor
/// (should not happen from `links`) recounts from the start, as before.
struct CharCursor {
    byte: usize,
    ch: usize,
}

impl CharCursor {
    fn new() -> Self {
        Self { byte: 0, ch: 0 }
    }

    fn char_at(&mut self, text: &str, byte: usize) -> usize {
        if byte < self.byte || text.get(..byte).is_none() {
            self.byte = 0;
            self.ch = 0;
        }
        if byte > self.byte
            && let Some(slice) = text.get(self.byte..byte)
        {
            self.ch += slice.chars().count();
            self.byte = byte;
        }
        self.ch
    }

    fn range(&mut self, text: &str, bytes: &std::ops::Range<usize>) -> (usize, usize) {
        let start = self.char_at(text, bytes.start);
        let len = text.get(bytes.clone()).map_or(0, |t| t.chars().count());
        (start, start + len)
    }
}

/// Grounds a quote in a note: its anchor and the index of the block it falls in.
pub(crate) fn ground(text: &str, doc: &Document, quote: &str) -> Option<(u32, Anchor)> {
    let (s, e) = quote_in_text(text, quote)?;
    let anchor = Anchor::from_range(text, s, e);
    let byte = text.char_indices().nth(s).map_or(0, |(b, _)| b);
    let block = doc
        .block_at(byte)
        .and_then(|b| u32::try_from(b).ok())
        .unwrap_or(0);
    Some((block, anchor))
}

fn is_prose(kind: &BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Paragraph
            | BlockKind::List { .. }
            | BlockKind::Quote
            | BlockKind::Callout { .. }
    )
}

fn question_sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if matches!(c, '.' | '!' | '?' | '\n') {
            let end = i + c.len_utf8();
            if c == '?'
                && let Some(s) = text.get(start..end)
            {
                out.push(s.trim());
            }
            start = end;
        }
    }
    out
}

fn urls_and_dois(text: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut urls = BTreeSet::new();
    let mut dois = BTreeSet::new();
    for (source, _) in url_doi_spans(text) {
        match source.kind {
            SourceKind::Url => {
                urls.insert(source.key);
            }
            SourceKind::Doi => {
                dois.insert(source.key);
            }
        }
    }
    (urls, dois)
}

/// Every URL and DOI in the text with the byte span it sits at, normalised the way
/// [`urls_and_dois`] normalises them.
fn url_doi_spans(text: &str) -> Vec<(SourceRef, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        let mut from = 0;
        while let Some(off) = lower.get(from..).and_then(|t| t.find(scheme)) {
            let start = from + off;
            let rest = text.get(start..).unwrap_or("");
            let end = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, ')' | '>' | ']' | '"' | '\'' | '<')
                })
                .unwrap_or(rest.len());
            let raw = rest
                .get(..end)
                .unwrap_or("")
                .trim_end_matches(['.', ',', ';', ':', '!', '?']);
            from = start + scheme.len();
            let url = raw.split('#').next().unwrap_or("").trim_end_matches('/');
            let after = url.get(scheme.len()..).unwrap_or("");
            if after.len() < 4 || !after.contains('.') {
                continue;
            }
            let (host, path) = after.split_once('/').unwrap_or((after, ""));
            let span = start..start + raw.len();
            if host.eq_ignore_ascii_case("doi.org") || host.eq_ignore_ascii_case("dx.doi.org") {
                out.push((
                    SourceRef {
                        kind: SourceKind::Doi,
                        key: path.to_lowercase(),
                    },
                    span,
                ));
            } else {
                let norm = if path.is_empty() {
                    format!("https://{}", host.to_lowercase())
                } else {
                    format!("https://{}/{path}", host.to_lowercase())
                };
                out.push((
                    SourceRef {
                        kind: SourceKind::Url,
                        key: norm,
                    },
                    span,
                ));
            }
        }
    }
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(off) = text.get(from..).and_then(|t| t.find("10.")) {
        let start = from + off;
        from = start + 3;
        let before_ok = start == 0
            || bytes
                .get(start - 1)
                .is_some_and(|b| !b.is_ascii_alphanumeric());
        let rest = text.get(start..).unwrap_or("");
        let digits = rest
            .get(3..)
            .unwrap_or("")
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        if !before_ok
            || !(4..=9).contains(&digits)
            || rest.as_bytes().get(3 + digits) != Some(&b'/')
        {
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>' | ')' | ']'))
            .unwrap_or(rest.len());
        let doi = rest
            .get(..end)
            .unwrap_or("")
            .trim_end_matches(['.', ',', ';', ':']);
        if doi.len() > 3 + digits + 1 {
            out.push((
                SourceRef {
                    kind: SourceKind::Doi,
                    key: doi.to_lowercase(),
                },
                start..start + doi.len(),
            ));
        }
    }
    out
}

/// Reads every note, adds its node and the relations you wrote to `data`, and returns the
/// passages and questions for the steps that compare meaning.
///
/// ```
/// use delu_graph::{ExtractConfig, GraphData, NoteKey, NoteSource, StemResolver, ingest};
///
/// let notes = vec![
///     NoteSource::new(NoteKey::new("Essay.md")?, "---\nsupports:\n  - \"[[Shoup]]\"\n---\n# Essay\n\nSee [[Shoup]] #parking\n"),
///     NoteSource::new(NoteKey::new("Shoup.md")?, "# Shoup\n"),
/// ];
/// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
/// let mut g = GraphData::default();
/// let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
/// assert_eq!(parsed.len(), 2);
/// assert!(g.edge_count() >= 3, "link, relation and tag");
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
pub fn ingest(
    notes: &[NoteSource],
    resolver: &dyn LinkResolver,
    cfg: &ExtractConfig,
    now: i64,
    data: &mut GraphData,
) -> Vec<ParsedNote> {
    ingest_with_previous(
        notes,
        resolver,
        cfg,
        now,
        data,
        &std::collections::HashMap::new(),
    )
}

/// Like [`ingest`], but idea ids of a changed note are matched against the refs of its
/// previous extraction (graph-idea-nodes 3.2), so an edit inside an idea keeps its id by
/// anchor instead of minting a new one. Notes absent from `previous` derive ids fresh.
pub fn ingest_with_previous(
    notes: &[NoteSource],
    resolver: &dyn LinkResolver,
    cfg: &ExtractConfig,
    now: i64,
    data: &mut GraphData,
    previous: &std::collections::HashMap<NoteKey, Vec<crate::IdeaRef>>,
) -> Vec<ParsedNote> {
    let mut nodes = Vec::with_capacity(notes.len());
    for n in notes {
        let title = delu_md::title(&n.text, n.key.title_hint());
        let is_source = delu_md::frontmatter_get(&n.text, "type").is_some_and(|t| t == "source")
            || cfg.source_folders.iter().any(|f| n.key.path().is_within(f));
        let id = data.add_note(
            n.key.clone(),
            title,
            delu_md::word_count(&n.text),
            content_hash(&n.text),
            is_source,
        );
        nodes.push(id);
    }
    let mut parsed = Vec::with_capacity(notes.len());
    for (n, node) in notes.iter().zip(nodes) {
        let prev = previous.get(&n.key).map_or(&[][..], Vec::as_slice);
        parsed.push(read_note(n, node, resolver, cfg, now, prev, data));
    }
    parsed
}

fn edge(
    ty: EdgeType,
    from: NodeId,
    to: NodeId,
    ids: (&str, &str),
    now: i64,
    evidence: Option<Evidence>,
) -> Edge {
    authored_edge(ty, from, to, ids, "", now, evidence)
}

/// An authored edge whose id is scoped by `key` (an idea id for idea-level edges), so the
/// note-level edge and each idea-level edge keep distinct ids; collapsing the note restores
/// the note-level picture exactly.
fn authored_edge(
    ty: EdgeType,
    from: NodeId,
    to: NodeId,
    ids: (&str, &str),
    key: &str,
    now: i64,
    evidence: Option<Evidence>,
) -> Edge {
    let mut e = Edge::new(
        ty,
        from,
        to,
        Origin::Authored,
        EdgeId::derive(ty, ids.0, ids.1, key),
    );
    e.at = now;
    e.evidence.extend(evidence);
    e
}

#[allow(clippy::too_many_lines)]
// Reason: one pass over a note that emits every kind of authored edge reads best in one place.
fn read_note(
    n: &NoteSource,
    node: NodeId,
    resolver: &dyn LinkResolver,
    cfg: &ExtractConfig,
    now: i64,
    previous_ideas: &[crate::IdeaRef],
    data: &mut GraphData,
) -> ParsedNote {
    let text = n.text.as_str();
    let doc = delu_md::parse(text);
    let from = n.key.as_str();
    // Ideas first: authored edges below are also made at idea level when the link, tag or
    // citation sits inside an idea's range (graph-idea-nodes 4.2).
    let mut ideas = crate::extract_ideas(text, &doc);
    crate::finish_drafts(text, &mut ideas);
    let idea_ids: Vec<IdeaId> = if previous_ideas.is_empty() {
        ideas
            .iter()
            .map(|d| IdeaId::derive(&n.key, d.hash, d.occurrence))
            .collect()
    } else {
        crate::match_idea_ids(&n.key, previous_ideas, text, &ideas).0
    };
    let mut idea_nodes: Vec<Option<NodeId>> = Vec::with_capacity(ideas.len());
    for (d, id) in ideas.iter().zip(&idea_ids) {
        let added = crate::u32_range(&d.bytes).map(|bytes| {
            data.add_idea(IdeaNode {
                id: id.clone(),
                note: node,
                bytes,
                hash: d.hash,
                heading_block: d.heading_block,
                list_item: d.list_item,
            })
        });
        idea_nodes.push(added);
    }
    let idea_at = |pos: usize| -> Option<(usize, NodeId)> {
        ideas
            .iter()
            .zip(&idea_nodes)
            .enumerate()
            .find_map(|(i, (d, nid))| {
                (d.bytes.start <= pos && pos < d.bytes.end)
                    .then_some(i)
                    .zip(*nid)
            })
    };
    let draft_chars: Vec<(usize, usize)> = ideas
        .iter()
        .map(|d| {
            let s = text.get(..d.bytes.start).map_or(0, |t| t.chars().count());
            let len = text.get(d.bytes.clone()).map_or(0, |t| t.chars().count());
            (s, s + len)
        })
        .collect();
    let mut seen_links: BTreeSet<(bool, NoteKey)> = BTreeSet::new();
    let mut cursor = CharCursor::new();
    for link in delu_md::links(text) {
        if link.target.is_empty() || link.target.contains("://") {
            continue;
        }
        let Some(target) = resolver.resolve_name(&n.key, &link.target) else {
            continue;
        };
        if target == n.key {
            continue;
        }
        let first = seen_links.insert((link.embed, target.clone()));
        let Some(to) = data.note_id(&target) else {
            continue;
        };
        let ty = if link.embed {
            EdgeType::Embeds
        } else {
            EdgeType::LinksTo
        };
        let (cs, ce) = cursor.range(text, &link.range);
        let block = doc
            .block_at(link.range.start)
            .and_then(|b| u32::try_from(b).ok())
            .unwrap_or(0);
        let mk_ev = || Evidence {
            note: n.key.clone(),
            block,
            anchor: Anchor::from_range(text, cs, ce),
            cut: false,
        };
        if first {
            data.add_edge(edge(
                ty,
                node,
                to,
                (from, target.as_str()),
                now,
                Some(mk_ev()),
            ));
            if !link.embed && data.note(to).is_some_and(|t| t.is_source) {
                data.add_edge(edge(
                    EdgeType::Cites,
                    node,
                    to,
                    (from, target.as_str()),
                    now,
                    Some(mk_ev()),
                ));
            }
        }
        if let Some((i, inode)) = idea_at(link.range.start) {
            let key = idea_ids.get(i).map_or("", |x| x.as_str());
            data.add_edge(authored_edge(
                ty,
                inode,
                to,
                (from, target.as_str()),
                key,
                now,
                Some(mk_ev()),
            ));
            if !link.embed && data.note(to).is_some_and(|t| t.is_source) {
                data.add_edge(authored_edge(
                    EdgeType::Cites,
                    inode,
                    to,
                    (from, target.as_str()),
                    key,
                    now,
                    Some(mk_ev()),
                ));
            }
        }
    }
    let tags: BTreeSet<String> = delu_md::tags(text).into_iter().map(|t| t.name).collect();
    for t in &tags {
        let to = data.tag_node(t);
        data.add_edge(edge(
            EdgeType::Tagged,
            node,
            to,
            (from, &format!("#{t}")),
            now,
            None,
        ));
    }
    for tag in delu_md::tags(text) {
        if tag.in_frontmatter {
            continue;
        }
        if let Some((i, inode)) = idea_at(tag.range.start) {
            let key = idea_ids.get(i).map_or("", |x| x.as_str());
            let to = data.tag_node(&tag.name);
            data.add_edge(authored_edge(
                EdgeType::Tagged,
                inode,
                to,
                (from, &format!("#{tag}", tag = tag.name)),
                key,
                now,
                None,
            ));
        }
    }
    let (urls, dois) = urls_and_dois(text);
    for (kind, set) in [(SourceKind::Url, urls), (SourceKind::Doi, dois)] {
        for key in set {
            let name = format!("{kind:?}:{key}").to_lowercase();
            let to = data.source_node(SourceRef { kind, key });
            data.add_edge(edge(EdgeType::Cites, node, to, (from, &name), now, None));
        }
    }
    for (source, span) in url_doi_spans(text) {
        if let Some((i, inode)) = idea_at(span.start) {
            let key = idea_ids.get(i).map_or("", |x| x.as_str());
            let name = format!("{:?}:{}", source.kind, source.key).to_lowercase();
            let to = data.source_node(source);
            data.add_edge(authored_edge(
                EdgeType::Cites,
                inode,
                to,
                (from, &name),
                key,
                now,
                None,
            ));
        }
    }
    for (key, ty) in cfg.relation_keys.iter() {
        for name in delu_md::frontmatter_links(text, key) {
            let Some(target) = resolver.resolve_name(&n.key, &name) else {
                continue;
            };
            if target == n.key {
                continue;
            }
            let Some(to) = data.note_id(&target) else {
                continue;
            };
            let mut e = edge(ty, node, to, (from, target.as_str()), now, None);
            e.stated.push(Stated {
                note: node,
                key: key.to_owned(),
            });
            data.add_edge(e);
        }
    }
    let mut passages = Vec::new();
    let mut questions = Vec::new();
    for b in doc.blocks() {
        let block = u32::try_from(b.index).unwrap_or(u32::MAX);
        if !is_prose(&b.kind) || b.is_id_line {
            continue;
        }
        if delu_md::word_count(&b.text) >= cfg.min_passage_words {
            passages.push(Passage {
                block,
                bytes: b.range.clone(),
                text: b.text.clone(),
            });
        }
        if matches!(b.kind, BlockKind::Paragraph | BlockKind::List { .. }) {
            for s in question_sentences(&b.text) {
                if delu_md::word_count(s) >= cfg.min_question_words
                    && let Some((_, anchor)) = ground(text, &doc, s)
                {
                    let idea = draft_chars
                        .iter()
                        .position(|&(cs, ce)| cs <= anchor.start && anchor.start < ce);
                    questions.push(Question {
                        block,
                        anchor,
                        idea,
                    });
                }
            }
        }
    }
    ParsedNote {
        key: n.key.clone(),
        node,
        hash: content_hash(text),
        passages,
        questions,
        ideas,
        idea_nodes,
    }
}

/// Char range of `quote` in `text` (exact or loosely matched), for building anchors.
/// Only the synthetic fixture anchors quotes with it.
#[cfg(feature = "testing")]
pub(crate) fn extract_find(text: &str, quote: &str) -> Option<(usize, usize)> {
    quote_in_text(text, quote)
}
