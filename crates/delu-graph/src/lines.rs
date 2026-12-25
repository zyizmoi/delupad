//! What the lines page shows for one note: the notes related to it, each relation between the
//! two, and the words both ends of its line stand on.
//!
//! Plain data in, plain data out, made when the page opens. A note's text is read only for the
//! passages of a similar pair and for a heading a link names, and only the quotes are kept.

use crate::petgraph_engine::PASSAGE_CHARS;
use crate::{
    Edge, EdgeId, EdgeType, Evidence, NodeId, NoteKey, NoteTexts, PetGraphEngine, passage_evidence,
};
use delu_md::BlockKind;
use std::collections::HashMap;

/// Notes that open as cards at most.
pub const LINE_CARDS: usize = 6;

/// What one end of a line stands on.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineEnd {
    /// Words of the note, verbatim, with their place (char offsets in the note's Markdown).
    Words(Evidence),
    /// A heading the link names.
    Heading {
        /// The heading's words, without markup.
        text: String,
        /// Where its line starts (its #) in the note's Markdown, in chars.
        start: usize,
    },
    /// The note as a whole: its title.
    Title,
}

impl LineEnd {
    fn is_words(&self) -> bool {
        matches!(self, Self::Words(_))
    }
}

/// One relation between the held note and the other one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLine {
    /// The edge.
    pub edge: EdgeId,
    /// The relation.
    pub ty: EdgeType,
    /// True when it runs from the held note. Never for a relation without a direction
    /// ([`EdgeType::is_directed`]).
    pub out: bool,
    /// The end in the held note.
    pub held: LineEnd,
    /// The end in the other note.
    pub other: LineEnd,
}

impl NoteLine {
    fn joins_words(&self) -> bool {
        self.held.is_words() && self.other.is_words()
    }

    /// Strongest relation first, then words at both ends, then words in the held note. The id
    /// makes the order always the same.
    fn order(&self) -> (u8, u8, &EdgeId) {
        let ends = match (self.held.is_words(), self.other.is_words()) {
            (true, true) => 0,
            (true, false) => 1,
            _ => 2,
        };
        (strength(self.ty), ends, &self.edge)
    }
}

/// A related note with every relation it has with the held one, strongest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinedNote {
    /// The note.
    pub note: NoteKey,
    /// Its relations. Empty when no edge between the two notes is shown.
    pub lines: Vec<NoteLine>,
}

impl LinedNote {
    /// True when a relation says more than that the two are linked or alike.
    fn says_something(&self) -> bool {
        self.lines.iter().any(|l| match l.ty {
            EdgeType::PullsAgainst
            | EdgeType::Supports
            | EdgeType::ExpandsOn
            | EdgeType::SameQuestion => true,
            EdgeType::SimilarTo => l.joins_words(),
            _ => false,
        })
    }

    /// Words at both ends first, then the strongest relation, then the path.
    fn order(&self) -> (bool, u8, &NoteKey) {
        (
            !self.lines.iter().any(NoteLine::joins_words),
            self.lines.first().map_or(u8::MAX, |l| strength(l.ty)),
            &self.note,
        )
    }
}

/// The held note and every note related to it, each in one of the two lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLines {
    /// The note the page is for.
    pub held: NoteKey,
    /// The notes that open as cards, at most [`LINE_CARDS`].
    pub cards: Vec<LinedNote>,
    /// The others, one row each in the list.
    pub rows: Vec<LinedNote>,
}

/// Lines `held` up with `others`, the notes its Connections list shows
/// ([`Cards::of`](crate::Cards::of)). `keep` says which of the engine's visible edges are shown.
///
/// Every note of `others` comes back once. With more than [`LINE_CARDS`] of them, those that are
/// only linked, cited or alike become rows (one or two such notes may still be cards), and so
/// does every note past the sixth card.
///
/// ```
/// use delu_graph::{
///     ExtractConfig, GraphData, LineEnd, NoteKey, NoteSource, PetGraphEngine, StemResolver,
///     TextIndex, ingest, note_lines,
/// };
///
/// let notes = [
///     NoteSource::new(NoteKey::new("a.md")?, "See [[b#Costs]]."),
///     NoteSource::new(NoteKey::new("b.md")?, "# B\n\n## Costs\n"),
/// ];
/// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
/// let mut data = GraphData::default();
/// ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut data);
/// let engine = PetGraphEngine::new(data);
///
/// let others = [notes[1].key.clone()];
/// let page = note_lines(&notes[0].key, &others, &engine, &TextIndex::new(&notes), &|_| true);
/// let line = &page.cards[0].lines[0];
/// assert!(matches!(&line.held, LineEnd::Words(w) if w.quote() == "[[b#Costs]]"));
/// assert_eq!(line.other, LineEnd::Heading { text: "Costs".into(), start: 5 });
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[must_use]
pub fn note_lines(
    held: &NoteKey,
    others: &[NoteKey],
    engine: &PetGraphEngine,
    texts: &dyn NoteTexts,
    keep: &dyn Fn(&Edge) -> bool,
) -> NoteLines {
    let data = engine.data();
    let mut edges: HashMap<NodeId, Vec<&Edge>> = HashMap::new();
    if let Some(here) = data.note_id(held) {
        for e in data.edges() {
            if let Some(other) = e.other(here) {
                edges.entry(other).or_default().push(e);
            }
        }
    }
    let mut keys: Vec<&NoteKey> = others.iter().filter(|k| *k != held).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut notes: Vec<LinedNote> = keys
        .into_iter()
        .map(|key| {
            let lines = data
                .note_id(key)
                .and_then(|there| Some((there, edges.get(&there)?)))
                .map_or_else(Vec::new, |(there, edges)| {
                    lines_of(there, edges, engine, texts, keep)
                });
            LinedNote {
                note: key.clone(),
                lines,
            }
        })
        .collect();
    notes.sort_by(|a, b| a.order().cmp(&b.order()));

    let silent = notes.iter().filter(|n| !n.says_something()).count();
    let fold = notes.len() > LINE_CARDS && silent > 2;
    let (mut cards, mut rows) = (Vec::new(), Vec::new());
    for n in notes {
        if cards.len() < LINE_CARDS && (!fold || n.says_something()) {
            cards.push(n);
        } else {
            rows.push(n);
        }
    }
    NoteLines {
        held: held.clone(),
        cards,
        rows,
    }
}

/// The lines of one pair: `edges` are all those between the held note and `there`.
fn lines_of(
    there: NodeId,
    edges: &[&Edge],
    engine: &PetGraphEngine,
    texts: &dyn NoteTexts,
    keep: &dyn Fn(&Edge) -> bool,
) -> Vec<NoteLine> {
    // A link to a source note is a citation on the same words: one line, also when the
    // citation is not shown.
    let is_citation = |link: &Edge| {
        link.ty == EdgeType::LinksTo
            && edges.iter().any(|c| {
                c.ty == EdgeType::Cites && c.from == link.from && c.evidence == link.evidence
            })
    };
    let mut lines: Vec<NoteLine> = edges
        .iter()
        .filter(|e| e.status.is_visible() && keep(e) && !is_citation(e))
        .map(|e| {
            let from_held = e.to == there;
            let (from, to) = ends(e, engine, texts);
            let (held, other) = if from_held { (from, to) } else { (to, from) };
            NoteLine {
                edge: e.id.clone(),
                ty: e.ty,
                out: from_held && e.ty.is_directed(),
                held,
                other,
            }
        })
        .collect();
    lines.sort_by(|a, b| a.order().cmp(&b.order()));
    lines
}

/// How strongly a relation speaks, strongest first. `related:` and `up:` read as links, as in
/// the Connections list. A tag is never between two notes.
fn strength(ty: EdgeType) -> u8 {
    match ty {
        EdgeType::PullsAgainst => 0,
        EdgeType::Supports => 1,
        EdgeType::ExpandsOn => 2,
        EdgeType::SameQuestion => 3,
        EdgeType::Cites => 4,
        EdgeType::LinksTo | EdgeType::Embeds | EdgeType::RelatesTo => 5,
        EdgeType::SimilarTo | EdgeType::Tagged => 6,
    }
}

/// What the two ends of an edge stand on: its `from` end, then its `to` end.
fn ends(e: &Edge, engine: &PetGraphEngine, texts: &dyn NoteTexts) -> (LineEnd, LineEnd) {
    let titles = (LineEnd::Title, LineEnd::Title);
    let data = engine.data();
    let (Some(from), Some(to)) = (data.note(e.from), data.note(e.to)) else {
        return titles;
    };
    // A line in a note's header is about the two notes as wholes.
    if !e.stated.is_empty() {
        return titles;
    }
    if matches!(e.ty, EdgeType::LinksTo | EdgeType::Embeds | EdgeType::Cites) {
        return match e.evidence.first() {
            Some(link) => (
                LineEnd::Words(link.clone()),
                named_heading(link.quote(), &to.key, texts).unwrap_or(LineEnd::Title),
            ),
            None => titles,
        };
    }
    let found = if e.ty == EdgeType::SimilarTo && e.evidence.is_empty() {
        alike_passages(e, (&from.key, &to.key), engine, texts)
    } else {
        None
    };
    let quotes = found.as_ref().map_or(e.evidence.as_slice(), |f| &f[..]);
    let end = |note: &NoteKey| {
        quotes
            .iter()
            .find(|q| q.note == *note && !q.quote().is_empty())
            .map_or(LineEnd::Title, |q| LineEnd::Words(q.clone()))
    };
    (end(&from.key), end(&to.key))
}

/// The passages that make two notes alike, as [`GraphEngine::evidence`](crate::GraphEngine::evidence)
/// finds them, with their places.
fn alike_passages(
    e: &Edge,
    (from, to): (&NoteKey, &NoteKey),
    engine: &PetGraphEngine,
    texts: &dyn NoteTexts,
) -> Option<[Evidence; 2]> {
    let pair = engine.similarity()?.passage_pair(e.from, e.to)?;
    let quote = |note: &NoteKey, bytes, block| {
        passage_evidence(note, texts.text(note)?, bytes, block, PASSAGE_CHARS)
    };
    Some([
        quote(from, &pair.a_bytes, pair.a_block)?,
        quote(to, &pair.b_bytes, pair.b_block)?,
    ])
}

/// The heading of `note` that a link names, found the way following the link finds it: by its
/// anchor (a repeated one gets -1, -2 …) or by its words, letter case aside.
fn named_heading(link: &str, note: &NoteKey, texts: &dyn NoteTexts) -> Option<LineEnd> {
    let named = delu_md::links(link).into_iter().next()?.heading?;
    let named = named.trim().to_lowercase();
    if named.is_empty() {
        return None;
    }
    let text = texts.text(note)?;
    let doc = delu_md::parse(text);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let heading = doc.blocks().iter().find(|b| {
        if !matches!(b.kind, BlockKind::Heading { .. }) {
            return false;
        }
        let words = b.text.trim().to_lowercase();
        let mut anchor: String = words
            .chars()
            .map(|c| if c == ' ' { '-' } else { c })
            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        let times = seen.entry(anchor.clone()).or_default();
        if *times > 0 {
            anchor = format!("{anchor}-{times}");
        }
        *times += 1;
        anchor == named || words == named || words.replace(' ', "-") == named
    })?;
    Some(LineEnd::Heading {
        text: heading.text.trim().to_owned(),
        start: text.get(..heading.range.start)?.chars().count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EmbeddedNote, ExtractConfig, GraphData, NoteSource, Origin, SimilarConfig, SimilarityIndex,
        Status, StemResolver, TextIndex, embed_notes, ingest,
    };
    use delu_embed::HashingEmbedder;
    use std::cell::RefCell;

    fn key(name: &str) -> NoteKey {
        NoteKey::new(name).unwrap()
    }

    fn sources(notes: &[(&str, &str)]) -> Vec<NoteSource> {
        notes
            .iter()
            .map(|(k, t)| NoteSource::new(key(k), *t))
            .collect()
    }

    fn read(notes: &[NoteSource]) -> GraphData {
        let mut data = GraphData::default();
        let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
        ingest(notes, &resolver, &ExtractConfig::default(), 0, &mut data);
        data
    }

    /// The page of the first note with all the others, as the notes themselves relate them.
    fn page(notes: &[(&str, &str)]) -> NoteLines {
        let notes = sources(notes);
        let engine = PetGraphEngine::new(read(&notes));
        lined(&engine, &notes)
    }

    fn lined(engine: &PetGraphEngine, notes: &[NoteSource]) -> NoteLines {
        let others: Vec<NoteKey> = notes[1..].iter().map(|n| n.key.clone()).collect();
        let texts = TextIndex::new(notes);
        note_lines(&notes[0].key, &others, engine, &texts, &|_| true)
    }

    fn quote(note: &NoteSource, words: &str) -> Evidence {
        let doc = delu_md::parse(&note.text);
        let (block, anchor) = crate::extract::ground(&note.text, &doc, words).unwrap();
        Evidence {
            note: note.key.clone(),
            block,
            anchor,
            cut: false,
        }
    }

    /// Adds a relation between two notes with these quotes.
    fn relate(data: &mut GraphData, ty: EdgeType, a: &NoteKey, b: &NoteKey, quotes: Vec<Evidence>) {
        let (from, to) = (data.note_id(a).unwrap(), data.note_id(b).unwrap());
        let id = EdgeId::derive(ty, a.as_str(), b.as_str(), "");
        let mut e = Edge::new(ty, from, to, Origin::Reader, id);
        e.evidence = quotes;
        assert!(data.add_edge(e));
    }

    /// The words of an end, checked against the note they are in.
    fn words<'a>(end: &'a LineEnd, note: &NoteSource) -> &'a str {
        let LineEnd::Words(ev) = end else {
            panic!("no words: {end:?}");
        };
        assert_eq!(ev.note, note.key);
        let (start, end) = (ev.anchor.start, ev.anchor.end);
        let there: String = note.text.chars().skip(start).take(end - start).collect();
        assert_eq!(there, ev.quote(), "the place is in chars");
        ev.quote()
    }

    fn types(note: &LinedNote) -> Vec<EdgeType> {
        note.lines.iter().map(|l| l.ty).collect()
    }

    #[test]
    fn a_link_runs_from_its_words_to_the_title() {
        let notes = [("a.md", "Été — voir [[b|le café]].\n"), ("b.md", "# B\n")];
        let page = page(&notes);
        assert_eq!(page.held, key("a.md"));
        let line = &page.cards[0].lines[0];
        assert_eq!((line.ty, line.out), (EdgeType::LinksTo, true));
        assert_eq!(words(&line.held, &sources(&notes)[0]), "[[b|le café]]");
        assert_eq!(line.other, LineEnd::Title);
    }

    #[test]
    fn a_link_written_in_the_other_note_has_its_words_there() {
        let notes = [("a.md", "# A\n"), ("b.md", "See [the note](a.md).\n")];
        let page = page(&notes);
        let line = &page.cards[0].lines[0];
        assert!(!line.out);
        assert_eq!(line.held, LineEnd::Title);
        assert_eq!(words(&line.other, &sources(&notes)[1]), "[the note](a.md)");
    }

    #[test]
    fn a_link_to_a_heading_ends_at_the_heading() {
        let other = "---\ntitle: É\n---\n# É\n\n## Coûts *réels*\n\nx\n\n## Notes\n\n## Notes\n";
        let end = |link: &str| {
            let text = format!("See {link}.\n");
            let page = page(&[("a.md", text.as_str()), ("b.md", other)]);
            page.cards[0].lines[0].other.clone()
        };
        let at = |from: usize, mark: &str| {
            let byte = from + other[from..].find(mark).unwrap();
            other[..byte].chars().count()
        };
        let costs = LineEnd::Heading {
            text: "Coûts réels".into(),
            start: at(0, "## Coûts"),
        };
        assert_eq!(end("[[b#coûts réels]]"), costs);
        assert_eq!(end("[it](b.md#co%C3%BBts-r%C3%A9els)"), costs);
        let first = other.find("## Notes").unwrap();
        let notes = |start| LineEnd::Heading {
            text: "Notes".into(),
            start,
        };
        assert_eq!(end("[[b#Notes]]"), notes(at(0, "## Notes")));
        assert_eq!(end("[[b#notes-1]]"), notes(at(first + 1, "## Notes")));
    }

    #[test]
    fn a_heading_that_is_gone_leaves_the_title() {
        for link in ["[[b#Costs]]", "[[b#]]", "[[b#^block]]"] {
            let text = format!("See {link}.\n");
            let page = page(&[("a.md", text.as_str()), ("b.md", "# B\n\nCosts\n")]);
            let line = &page.cards[0].lines[0];
            assert!(line.held.is_words(), "{link}");
            assert_eq!(line.other, LineEnd::Title, "{link}");
        }
    }

    #[test]
    fn an_embed_is_a_line_like_a_link() {
        let notes = [("a.md", "![[b#Part]]\n"), ("b.md", "# B\n\n## Part\n")];
        let page = page(&notes);
        let line = &page.cards[0].lines[0];
        assert_eq!(line.ty, EdgeType::Embeds);
        assert_eq!(words(&line.held, &sources(&notes)[0]), "![[b#Part]]");
        assert!(matches!(&line.other, LineEnd::Heading { text, .. } if text == "Part"));
    }

    #[test]
    fn a_link_to_a_source_is_one_citation() {
        let notes = sources(&[
            ("a.md", "As [[Shoup]] says.\n"),
            ("Reading notes/Shoup.md", "# Shoup\n"),
        ]);
        let engine = PetGraphEngine::new(read(&notes));
        let page = lined(&engine, &notes);
        assert_eq!(types(&page.cards[0]), [EdgeType::Cites]);
        assert_eq!(words(&page.cards[0].lines[0].held, &notes[0]), "[[Shoup]]");
        // With citations out of view it does not come back as a link.
        let others = [notes[1].key.clone()];
        let texts = TextIndex::new(&notes);
        let page = note_lines(&notes[0].key, &others, &engine, &texts, &|e| {
            e.ty != EdgeType::Cites
        });
        assert_eq!(page.cards[0].lines.len(), 0);
    }

    #[test]
    fn a_relation_in_a_header_joins_the_titles() {
        let page = page(&[
            ("a.md", "---\nsupports: \"[[b]]\"\n---\nText.\n"),
            ("b.md", "---\nrelated: \"[[a]]\"\n---\nText.\n"),
        ]);
        let note = &page.cards[0];
        assert_eq!(types(note), [EdgeType::Supports, EdgeType::RelatesTo]);
        assert_eq!((note.lines[0].out, note.lines[1].out), (true, false));
        for line in &note.lines {
            assert_eq!(
                (&line.held, &line.other),
                (&LineEnd::Title, &LineEnd::Title)
            );
        }
    }

    #[test]
    fn a_find_joins_the_words_of_both_notes_whichever_is_held() {
        let notes = sources(&[
            ("a.md", "Où ? Parking is free.\n"),
            ("b.md", "Évidemment, parking is paid by all.\n"),
        ]);
        let mut data = read(&notes);
        let quotes = vec![
            quote(&notes[1], "parking is paid by all"),
            quote(&notes[0], "Parking is free."),
        ];
        relate(
            &mut data,
            EdgeType::PullsAgainst,
            &notes[1].key,
            &notes[0].key,
            quotes,
        );
        let engine = PetGraphEngine::new(data);
        let texts = TextIndex::new(&notes);
        for (held, other) in [(0, 1), (1, 0)] {
            let others = [notes[other].key.clone()];
            let page = note_lines(&notes[held].key, &others, &engine, &texts, &|_| true);
            let line = &page.cards[0].lines[0];
            assert!(!line.out, "a disagreement has no direction");
            let got = [
                words(&line.held, &notes[held]),
                words(&line.other, &notes[other]),
            ];
            let want = ["Parking is free.", "parking is paid by all"];
            assert_eq!(got, [want[held], want[other]]);
        }
    }

    #[test]
    fn similar_notes_join_their_passages_or_else_their_titles() {
        let notes = sources(&[
            (
                "a.md",
                "# Été\n\nThe cost of each space is folded into rents and paid by everyone in the city.\n",
            ),
            (
                "b.md",
                "# Où\n\nFree parking is a subsidy paid by everyone through the rents of the city.\n",
            ),
            (
                "c.md",
                "A bicycle recipe needs flour, a saddle and a sourdough starter.\n",
            ),
        ]);
        let mut data = GraphData::default();
        let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
        let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut data);
        let embedded = embed_notes(&HashingEmbedder::new(64), &parsed, None);
        let rows: Vec<(NodeId, EmbeddedNote)> =
            parsed.iter().map(|p| p.node).zip(embedded).collect();
        let config = SimilarConfig {
            pcs_removed: 0,
            min_cosine: 0.0,
            ..SimilarConfig::default()
        };
        let index = SimilarityIndex::build(rows, 64, config);
        index.add_edges(&mut data, 0, &|_, _| String::new());
        let engine = PetGraphEngine::new(data.clone()).with_similarity(index);
        let line = |engine: &PetGraphEngine, texts: &dyn NoteTexts| {
            let others = [notes[1].key.clone()];
            let page = note_lines(&notes[0].key, &others, engine, texts, &|_| true);
            page.cards[0].lines[0].clone()
        };
        let texts = TextIndex::new(&notes);
        let found = line(&engine, &texts);
        assert_eq!((found.ty, found.out), (EdgeType::SimilarTo, false));
        assert!(words(&found.held, &notes[0]).contains("folded into rents"));
        assert!(words(&found.other, &notes[1]).contains("a subsidy"));

        let titles = (LineEnd::Title, LineEnd::Title);
        // One text is gone, or there is no index to ask.
        let one = line(&engine, &TextIndex::new(&notes[..1]));
        assert_eq!((one.held, one.other), titles);
        let none = line(&PetGraphEngine::new(data), &texts);
        assert_eq!((none.held, none.other), titles);
    }

    #[test]
    fn a_note_has_one_card_with_its_relations_strongest_first() {
        let notes = sources(&[
            ("a.md", "Free parking. See [[b]] and ![[b]].\n"),
            ("b.md", "Paid parking. Back to [[a]].\n"),
        ]);
        let mut data = read(&notes);
        let (a, b) = (&notes[0].key, &notes[1].key);
        let both = || {
            vec![
                quote(&notes[0], "Free parking."),
                quote(&notes[1], "Paid parking."),
            ]
        };
        relate(&mut data, EdgeType::SimilarTo, a, b, both());
        relate(&mut data, EdgeType::SameQuestion, a, b, Vec::new());
        relate(&mut data, EdgeType::ExpandsOn, b, a, Vec::new());
        relate(&mut data, EdgeType::Supports, a, b, Vec::new());
        relate(&mut data, EdgeType::Supports, b, a, both());
        relate(&mut data, EdgeType::PullsAgainst, a, b, Vec::new());
        let page = lined(&PetGraphEngine::new(data), &notes);
        assert_eq!((page.cards.len(), page.rows.len()), (1, 0));
        let lines = &page.cards[0].lines;
        let said: Vec<EdgeType> = lines[..5].iter().map(|l| l.ty).collect();
        assert_eq!(
            said,
            [
                EdgeType::PullsAgainst,
                EdgeType::Supports,
                EdgeType::Supports,
                EdgeType::ExpandsOn,
                EdgeType::SameQuestion,
            ]
        );
        assert!(lines[1].joins_words(), "words at both ends come first");
        // The link and the embed of the held note, then the link back, then Similar.
        assert!(lines[5].held.is_words() && lines[6].held.is_words());
        assert_eq!((lines[7].ty, lines[7].out), (EdgeType::LinksTo, false));
        assert_eq!(lines[8].ty, EdgeType::SimilarTo);
        assert_eq!(lines.len(), 9);
    }

    /// A held note with `said` notes that expand on it and `linked` notes that only link to it.
    fn crowd(said: usize, linked: usize) -> (PetGraphEngine, Vec<NoteKey>) {
        let mut data = GraphData::default();
        let held = key("held.md");
        data.add_note(held.clone(), "Held", 1, 0, false);
        let mut others = Vec::new();
        for (n, name, ty) in [
            (said, "said", EdgeType::ExpandsOn),
            (linked, "linked", EdgeType::LinksTo),
        ] {
            for i in 0..n {
                let k = key(&format!("{name} {i:02}.md"));
                data.add_note(k.clone(), "", 1, 0, false);
                relate(&mut data, ty, &k, &held, Vec::new());
                others.push(k);
            }
        }
        (PetGraphEngine::new(data), others)
    }

    fn names(notes: &[LinedNote]) -> Vec<&NoteKey> {
        notes.iter().map(|n| &n.note).collect()
    }

    #[test]
    fn at_most_six_notes_open_as_cards_and_none_is_dropped() {
        let texts: HashMap<NoteKey, String> = HashMap::new();
        for (said, linked, cards) in [
            (0, 3, 3),
            (0, 6, 6),
            // Two notes that say nothing are no list: they fill the cards that are left.
            (5, 2, 6),
            (4, 3, 4),
            (7, 0, 6),
            (8, 3, 6),
            (2, 24, 2),
            (0, 26, 0),
        ] {
            let (engine, others) = crowd(said, linked);
            let page = note_lines(&key("held.md"), &others, &engine, &texts, &|_| true);
            assert_eq!(page.cards.len(), cards, "{said} said, {linked} linked");
            // `others` is already in the order of the page: those that say something first.
            let mut all = names(&page.cards);
            all.extend(names(&page.rows));
            assert_eq!(all, others.iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn notes_with_words_at_both_ends_get_the_cards_first() {
        let (engine, others) = crowd(7, 0);
        let mut data = engine.data().clone();
        let text = NoteSource::new(key("held.md"), "Words.");
        let last = NoteSource::new(others[6].clone(), "Words.");
        let quotes = vec![quote(&text, "Words."), quote(&last, "Words.")];
        relate(&mut data, EdgeType::SimilarTo, &text.key, &last.key, quotes);
        let engine = PetGraphEngine::new(data);
        let texts: HashMap<NoteKey, String> = HashMap::new();
        let page = note_lines(&text.key, &others, &engine, &texts, &|_| true);
        assert_eq!(names(&page.cards)[0], &others[6]);
        assert_eq!(names(&page.rows), [&others[5]]);
    }

    #[test]
    fn edges_that_are_not_shown_draw_nothing_and_their_note_stays() {
        let (engine, others) = crowd(1, 1);
        let texts: HashMap<NoteKey, String> = HashMap::new();
        let held = key("held.md");
        let page = note_lines(&held, &others, &engine, &texts, &|e| {
            e.ty != EdgeType::ExpandsOn
        });
        assert_eq!(names(&page.cards), [&others[1], &others[0]]);
        assert_eq!(page.cards[1].lines.len(), 0);

        let mut hidden = engine;
        let id = hidden.data().edges()[1].id.clone();
        hidden.set_statuses(&[(id, Status::Dismissed)]);
        let page = note_lines(&held, &others, &hidden, &texts, &|_| true);
        assert_eq!(names(&page.cards), [&others[0], &others[1]]);
        assert_eq!(page.cards[1].lines.len(), 0);
    }

    #[test]
    fn a_missing_note_or_text_gives_a_title() {
        let notes = sources(&[("a.md", "See [[b#Costs]].\n"), ("b.md", "## Costs\n")]);
        let engine = PetGraphEngine::new(read(&notes));
        let texts: HashMap<NoteKey, String> = HashMap::new();
        let others = [key("b.md"), key("gone.md"), key("b.md"), key("a.md")];
        let page = note_lines(&key("a.md"), &others, &engine, &texts, &|_| true);
        assert_eq!(names(&page.cards), [&key("b.md"), &key("gone.md")]);
        assert_eq!(page.cards[0].lines[0].other, LineEnd::Title);
        assert_eq!(page.cards[1].lines.len(), 0);
        let page = note_lines(&key("gone.md"), &others, &engine, &texts, &|_| true);
        assert_eq!(page.cards.len(), 2);
        assert!(page.cards.iter().all(|n| n.lines.is_empty()));
    }

    #[test]
    fn only_a_text_that_is_needed_is_read() {
        struct Asked<'a>(TextIndex<'a>, RefCell<Vec<NoteKey>>);
        impl NoteTexts for Asked<'_> {
            fn text(&self, key: &NoteKey) -> Option<&str> {
                self.1.borrow_mut().push(key.clone());
                self.0.text(key)
            }
        }
        let notes = sources(&[
            ("a.md", "---\nsupports: \"[[b]]\"\n---\n[[b]] [[c#Costs]]\n"),
            ("b.md", "# B\n"),
            ("c.md", "## Costs\n"),
        ]);
        let engine = PetGraphEngine::new(read(&notes));
        let texts = Asked(TextIndex::new(&notes), RefCell::default());
        let others = [key("b.md"), key("c.md")];
        let page = note_lines(&key("a.md"), &others, &engine, &texts, &|_| true);
        assert_eq!(page.cards.len(), 2);
        assert_eq!(texts.1.into_inner(), [key("c.md")]);
    }

    /// The relations two notes can have besides a line in a header.
    const KINDS: [EdgeType; 8] = [
        EdgeType::PullsAgainst,
        EdgeType::Supports,
        EdgeType::ExpandsOn,
        EdgeType::SameQuestion,
        EdgeType::Cites,
        EdgeType::LinksTo,
        EdgeType::Embeds,
        EdgeType::SimilarTo,
    ];

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

        /// Whatever the notes and their relations: every note once, at most six cards, the
        /// strongest first, and the same page whatever order the notes are given in.
        #[test]
        fn every_note_comes_once_and_the_strongest_first(
            relations in proptest::collection::vec(
                (0..20_usize, 0..KINDS.len(), proptest::prelude::any::<bool>()),
                0..60,
            ),
        ) {
            let held = NoteSource::new(key("held.md"), "Words.");
            let mut data = GraphData::default();
            data.add_note(held.key.clone(), "", 1, 0, false);
            let mut others = Vec::new();
            for (i, ty, quoted) in relations {
                let note = NoteSource::new(key(&format!("{i}.md")), "Words.");
                let to = data.add_note(note.key.clone(), "", 1, 0, false);
                let from = data.note_id(&held.key).unwrap();
                let ty = KINDS[ty];
                let id = EdgeId::derive(ty, "held.md", note.key.as_str(), "");
                let mut e = Edge::new(ty, from, to, Origin::Reader, id);
                if quoted {
                    e.evidence = vec![quote(&held, "Words."), quote(&note, "Words.")];
                }
                data.add_edge(e);
                others.push(note.key);
            }
            let engine = PetGraphEngine::new(data);
            let texts: HashMap<NoteKey, String> = HashMap::new();
            let page = note_lines(&held.key, &others, &engine, &texts, &|_| true);
            proptest::prop_assert!(page.cards.len() <= LINE_CARDS);
            let all: Vec<&LinedNote> = page.cards.iter().chain(&page.rows).collect();
            proptest::prop_assert!(all.is_sorted_by_key(|n| n.order()));
            for n in &all {
                proptest::prop_assert!(n.lines.is_sorted_by_key(|l| strength(l.ty)));
            }
            let mut got: Vec<&NoteKey> = all.iter().map(|n| &n.note).collect();
            got.sort();
            others.sort();
            others.dedup();
            proptest::prop_assert_eq!(got, others.iter().collect::<Vec<_>>());
            others.reverse();
            let again = note_lines(&held.key, &others, &engine, &texts, &|_| true);
            proptest::prop_assert_eq!(page, again);
        }
    }
}
