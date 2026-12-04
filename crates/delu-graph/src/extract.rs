//! Relations you wrote, read from the notes: links, embeds, tags, citations and frontmatter keys.

use crate::{
    Edge, EdgeId, EdgeType, Evidence, GraphData, NodeId, NoteKey, Origin, RelationKeys, SourceKind,
    SourceRef,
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

    /// Every note of a workspace.
    #[must_use]
    pub fn from_workspace<V: Vault, C: Clock, I: IdGen>(ws: &Workspace<V, C, I>) -> Vec<Self> {
        ws.notes()
            .filter_map(|m| {
                ws.text(&m.path)
                    .map(|t| Self::new(NoteKey::from(m.path.clone()), t))
            })
            .collect()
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

/// Obsidian-style link resolution over a list of notes: file name without extension, ignoring
/// case, shallowest then shortest path wins; full paths and path tails also match.
///
/// ```
/// use delu_graph::{LinkResolver, NoteKey, StemResolver};
/// let keys = [NoteKey::new("a/Parking.md")?, NoteKey::new("Parking.md")?, NoteKey::new("b/Flat.md")?];
/// let r = StemResolver::new(keys.iter());
/// let from = NoteKey::new("b/Flat.md")?;
/// assert_eq!(r.resolve_name(&from, "parking"), Some(NoteKey::new("Parking.md")?));
/// assert_eq!(r.resolve_name(&from, "a/Parking"), Some(NoteKey::new("a/Parking.md")?));
/// assert_eq!(r.resolve_name(&from, "Missing"), None);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct StemResolver {
    by_stem: HashMap<String, Vec<NoteKey>>,
    by_path: HashMap<String, NoteKey>,
    keys: Vec<(String, NoteKey)>,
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
        let mut r = Self::new(keys);
        let live: HashMap<String, NoteKey> = r
            .keys
            .iter()
            .map(|(_, k)| (k.as_str().to_owned(), k.clone()))
            .collect();
        for (old, new) in places.aliases() {
            let Some(to) = live.get(new) else { continue };
            let Ok(old) = NoteKey::new(old) else { continue };
            let lower = strip_md(old.as_str()).to_lowercase();
            r.by_stem
                .entry(old.title_hint().to_lowercase())
                .or_insert_with(|| vec![to.clone()]);
            r.by_path.entry(lower.clone()).or_insert_with(|| to.clone());
            r.keys.push((lower, to.clone()));
        }
        r
    }

    /// Indexes the given notes.
    pub fn new<'a>(keys: impl Iterator<Item = &'a NoteKey>) -> Self {
        let mut r = Self::default();
        for k in keys {
            let lower = strip_md(k.as_str()).to_lowercase();
            r.by_stem
                .entry(k.title_hint().to_lowercase())
                .or_default()
                .push(k.clone());
            r.by_path.insert(lower.clone(), k.clone());
            r.keys.push((lower, k.clone()));
        }
        for list in r.by_stem.values_mut() {
            list.sort_by(|a, b| {
                (a.path().depth(), a.as_str().len(), a.as_str()).cmp(&(
                    b.path().depth(),
                    b.as_str().len(),
                    b.as_str(),
                ))
            });
        }
        r
    }
}

impl LinkResolver for StemResolver {
    fn resolve_name(&self, from: &NoteKey, name: &str) -> Option<NoteKey> {
        let name = strip_md(name.trim());
        if name.is_empty() {
            return None;
        }
        let lower = name.to_lowercase();
        if lower.contains('/') {
            let rel = format!("{}/{lower}", from.path().parent().to_lowercase());
            if let Some(k) = self.by_path.get(&rel).or_else(|| self.by_path.get(&lower)) {
                return Some(k.clone());
            }
            let tail = format!("/{lower}");
            return self
                .keys
                .iter()
                .filter(|(p, _)| p.ends_with(&tail))
                .map(|(_, k)| k)
                .min_by_key(|k| (k.path().depth(), k.as_str().len()))
                .cloned();
        }
        self.by_stem.get(&lower).and_then(|v| v.first()).cloned()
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
}

/// FNV-1a over the bytes of `s`: a quick change detector, not a security hash.
#[must_use]
pub fn content_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn char_range(text: &str, bytes: &std::ops::Range<usize>) -> (usize, usize) {
    let start = text.get(..bytes.start).map_or(0, |t| t.chars().count());
    let len = text.get(bytes.clone()).map_or(0, |t| t.chars().count());
    (start, start + len)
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
            if host.eq_ignore_ascii_case("doi.org") || host.eq_ignore_ascii_case("dx.doi.org") {
                dois.insert(path.to_lowercase());
            } else {
                let norm = if path.is_empty() {
                    format!("https://{}", host.to_lowercase())
                } else {
                    format!("https://{}/{path}", host.to_lowercase())
                };
                urls.insert(norm);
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
            dois.insert(doi.to_lowercase());
        }
    }
    (urls, dois)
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
        parsed.push(read_note(n, node, resolver, cfg, now, data));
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
    let mut e = Edge::new(
        ty,
        from,
        to,
        Origin::Authored,
        EdgeId::derive(ty, ids.0, ids.1, ""),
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
    data: &mut GraphData,
) -> ParsedNote {
    let text = n.text.as_str();
    let doc = delu_md::parse(text);
    let from = n.key.as_str();
    let mut seen_links: BTreeSet<(bool, NoteKey)> = BTreeSet::new();
    for link in delu_md::links(text) {
        if link.target.is_empty() || link.target.contains("://") {
            continue;
        }
        let Some(target) = resolver.resolve_name(&n.key, &link.target) else {
            continue;
        };
        if target == n.key || !seen_links.insert((link.embed, target.clone())) {
            continue;
        }
        let Some(to) = data.note_id(&target) else {
            continue;
        };
        let ty = if link.embed {
            EdgeType::Embeds
        } else {
            EdgeType::LinksTo
        };
        let (cs, ce) = char_range(text, &link.range);
        let block = doc
            .block_at(link.range.start)
            .and_then(|b| u32::try_from(b).ok())
            .unwrap_or(0);
        let ev = Evidence {
            note: n.key.clone(),
            block,
            anchor: Anchor::from_range(text, cs, ce),
        };
        data.add_edge(edge(ty, node, to, (from, target.as_str()), now, Some(ev)));
        if !link.embed && data.note(to).is_some_and(|t| t.is_source) {
            let ev = Evidence {
                note: n.key.clone(),
                block,
                anchor: Anchor::from_range(text, cs, ce),
            };
            data.add_edge(edge(
                EdgeType::Cites,
                node,
                to,
                (from, target.as_str()),
                now,
                Some(ev),
            ));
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
    let (urls, dois) = urls_and_dois(text);
    for (kind, set) in [(SourceKind::Url, urls), (SourceKind::Doi, dois)] {
        for key in set {
            let name = format!("{kind:?}:{key}").to_lowercase();
            let to = data.source_node(SourceRef { kind, key });
            data.add_edge(edge(EdgeType::Cites, node, to, (from, &name), now, None));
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
            e.key = Some(key.to_owned());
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
                    questions.push(Question { block, anchor });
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
    }
}

/// Char range of `quote` in `text` (exact or loosely matched), for building anchors.
pub(crate) fn extract_find(text: &str, quote: &str) -> Option<(usize, usize)> {
    quote_in_text(text, quote)
}
