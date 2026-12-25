//! What the lines page holds while it is open: the held note, the notes beside it, and every line
//! between them with the words at both its ends. Read once, when the page opens or a kind is
//! switched; dropped with the page.

use delu_graph::{EdgeType, LineEnd, LinedNote, NoteKey, NoteLines};

use super::super::scene::Filter;
use super::text::{self, Hit, Look, Para, Part};

/// What a line of the page stands on at one end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum End {
    /// Words of the note, in one paragraph or running on into the next.
    Words(Vec<Hit>),
    Title,
}

impl End {
    pub(super) fn hits(&self) -> &[Hit] {
        match self {
            Self::Words(hits) => hits,
            Self::Title => &[],
        }
    }
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub(super) kind: Filter,
    /// For a relation with a direction: whether it goes out from the held note.
    pub(super) out: Option<bool>,
    /// The note at its other end, by its place in [`Content::notes`].
    pub(super) note: usize,
    /// The strongest of its note, drawn at rest. A row of the list has none: one line goes to
    /// the whole list.
    pub(super) main: bool,
    pub(super) held: End,
    pub(super) other: End,
}

/// A note on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sheet {
    pub(super) key: NoteKey,
    pub(super) title: String,
    pub(super) foot: String,
    pub(super) paras: Vec<Para>,
    pub(super) parts: Vec<Part>,
    /// Its lines, strongest first.
    pub(super) lines: Vec<usize>,
}

/// Everything on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Content {
    pub(super) held: Sheet,
    /// The notes shown as cards, then the rows of the list.
    pub(super) notes: Vec<Sheet>,
    pub(super) cards: usize,
    pub(super) lines: Vec<Line>,
}

/// What the library says of a note.
#[derive(Debug, Clone, Default)]
pub(super) struct Face {
    pub(super) title: String,
    pub(super) foot: String,
    /// Its Markdown; none when it cannot be read.
    pub(super) text: Option<String>,
}

/// A row shows about this many letters.
const ROW_LETTERS: usize = 47;

/// Every kind's lines, in the order of the chips. `fallback` is the kind of a note the Connections
/// list shows without a line between the two notes themselves.
pub(super) fn count(
    lines: &NoteLines,
    fallback: &dyn Fn(&NoteKey) -> Filter,
) -> Vec<(Filter, usize)> {
    let of = |n: &LinedNote| -> Vec<Filter> {
        if n.lines.is_empty() {
            vec![fallback(&n.note)]
        } else {
            n.lines.iter().map(|l| Filter::of(l.ty)).collect()
        }
    };
    let all: Vec<Filter> = lines.cards.iter().chain(&lines.rows).flat_map(of).collect();
    Filter::ALL
        .into_iter()
        .map(|f| (f, all.iter().filter(|k| **k == f).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// The page of `lines`, with each note's words read once through `face`.
pub(super) fn assemble(
    lines: &NoteLines,
    fallback: &dyn Fn(&NoteKey) -> Filter,
    face: &dyn Fn(&NoteKey) -> Face,
) -> Content {
    let read = |key: &NoteKey| {
        let face = face(key);
        let paras = face
            .text
            .as_deref()
            .map(|t| text::paras(t, &face.title))
            .unwrap_or_default();
        (face, paras)
    };
    let end = |e: &LineEnd, (face, paras): &(Face, Vec<Para>)| {
        let src = face.text.as_deref().unwrap_or_default();
        let hits = match e {
            LineEnd::Words(ev) => text::find(src, paras, ev),
            LineEnd::Heading { text, .. } => paras
                .iter()
                .position(|p| p.look == Look::Heading && p.text.trim() == text.trim())
                .map(|i| (i, 0..paras[i].text.len()))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        if hits.is_empty() {
            End::Title
        } else {
            End::Words(hits)
        }
    };
    let me = read(&lines.held);
    let mut all: Vec<Line> = Vec::new();
    let mut notes: Vec<Sheet> = Vec::new();
    let cards = lines.cards.len();
    for (i, n) in lines.cards.iter().chain(&lines.rows).enumerate() {
        let it = read(&n.note);
        let from = all.len();
        all.extend(n.lines.iter().enumerate().map(|(k, l)| Line {
            kind: Filter::of(l.ty),
            out: l.ty.is_directed().then_some(l.out),
            note: i,
            main: k == 0 && i < cards,
            held: end(&l.held, &me),
            other: end(&l.other, &it),
        }));
        if n.lines.is_empty() {
            all.push(Line {
                kind: fallback(&n.note),
                out: None,
                note: i,
                main: i < cards,
                held: End::Title,
                other: End::Title,
            });
        }
        let own = from..all.len();
        let hits: Vec<Hit> = all[own.clone()]
            .iter()
            .flat_map(|l| l.other.hits().iter().cloned())
            .collect();
        let (face, paras) = it;
        let parts = if i < cards {
            text::excerpt(&paras, &hits)
        } else {
            text::row(&paras, hits.first(), ROW_LETTERS)
                .into_iter()
                .collect()
        };
        notes.push(Sheet {
            key: n.note.clone(),
            title: face.title,
            foot: face.foot,
            paras,
            parts,
            lines: own.collect(),
        });
    }
    let hits: Vec<Hit> = all
        .iter()
        .flat_map(|l| l.held.hits().iter().cloned())
        .collect();
    let (face, paras) = me;
    Content {
        held: Sheet {
            key: lines.held.clone(),
            title: face.title,
            foot: face.foot,
            parts: text::whole(&paras, &hits),
            paras,
            lines: (0..all.len()).collect(),
        },
        notes,
        cards,
        lines: all,
    }
}

impl Content {
    /// The kinds of the list's rows, and whether all of them point the same way.
    fn listed(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|l| l.note >= self.cards)
    }

    /// The one line to the list: its kind, and its direction when all its rows share one.
    pub(super) fn list_line(&self) -> Option<(Filter, Option<bool>)> {
        let first = self.listed().next()?;
        let link = self
            .listed()
            .any(|l| matches!(l.kind, Filter::Links | Filter::Cites));
        let one = self
            .listed()
            .all(|l| l.out == first.out && l.kind != Filter::Similar);
        Some((
            if link { Filter::Links } else { Filter::Similar },
            first.out.filter(|_| one),
        ))
    }

    /// The list's title.
    pub(super) fn list_words(&self) -> String {
        let n = self.notes.len() - self.cards;
        let link = self.listed().any(|l| l.kind != Filter::Similar);
        let alike = self.listed().any(|l| l.kind == Filter::Similar);
        format!(
            "{n}{} {} {}",
            if self.cards > 0 { " more" } else { "" },
            match (link, alike) {
                (true, true) => "linked or similar",
                (false, true) => "similar",
                _ => "linked",
            },
            if n == 1 { "note" } else { "notes" },
        )
    }
}

/// The kinds that start switched off: Similar, unless it is all there is.
pub(super) fn off_at_first(kinds: &[(Filter, usize)]) -> u16 {
    if kinds.iter().any(|(f, _)| *f != Filter::Similar) {
        Filter::Similar.bit()
    } else {
        0
    }
}

/// Whether `ty` is shown with the kinds `off` switched off.
pub(super) fn shown(ty: EdgeType, off: u16) -> bool {
    off & Filter::of(ty).bit() == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_graph::{
        ExtractConfig, GraphData, NoteSource, PetGraphEngine, StemResolver, TextIndex, ingest,
        note_lines,
    };

    fn page(notes: &[(&str, &str)]) -> Content {
        let notes: Vec<NoteSource> = notes
            .iter()
            .map(|(k, t)| NoteSource::new(NoteKey::new(*k).unwrap(), *t))
            .collect();
        let mut data = GraphData::default();
        let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
        ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut data);
        let engine = PetGraphEngine::new(data);
        let others: Vec<NoteKey> = notes[1..].iter().map(|n| n.key.clone()).collect();
        let lines = note_lines(
            &notes[0].key,
            &others,
            &engine,
            &TextIndex::new(&notes),
            &|_| true,
        );
        assemble(&lines, &|_| Filter::Similar, &|k| Face {
            title: k.as_str().trim_end_matches(".md").to_owned(),
            foot: String::new(),
            text: notes
                .iter()
                .find(|n| n.key == *k && !n.text.is_empty())
                .map(|n| n.text.to_string()),
        })
    }

    #[test]
    fn a_link_joins_its_words_to_the_title_and_one_to_a_heading_to_the_heading() {
        let c = page(&[
            ("a.md", "First.\n\nSee [[b]] and [[c#Costs|the costs]].\n"),
            ("b.md", "The opening of b.\n"),
            ("c.md", "Before.\n\n## Costs\n\nTen a year.\n"),
        ]);
        let of = |note: &str| {
            let i = c.notes.iter().position(|n| n.title == note).unwrap();
            let l = c.lines.iter().find(|l| l.note == i).unwrap();
            let (p, r) = &l.held.hits()[0];
            (i, c.held.paras[*p].text[r.clone()].to_owned(), l.clone())
        };
        let (_, words, line) = of("b");
        assert_eq!((words.as_str(), &line.other), ("b", &End::Title));
        assert_eq!(
            (line.out, line.main, line.kind),
            (Some(true), true, Filter::Links)
        );
        let (i, words, line) = of("c");
        assert_eq!(words, "the costs");
        let (p, _) = &line.other.hits()[0];
        assert_eq!(c.notes[i].paras[*p].text, "Costs");
        // the heading comes with the words under it
        assert_eq!(c.notes[i].parts.len(), 2);
    }

    #[test]
    fn a_note_that_cannot_be_read_shows_its_title() {
        let c = page(&[("a.md", "See [[b]].\n"), ("b.md", "")]);
        assert_eq!(c.notes[0].title, "b");
        assert!(c.notes[0].parts.is_empty());
    }

    #[test]
    fn a_note_listed_without_a_line_of_its_own_still_has_one() {
        let c = page(&[("a.md", "Alone.\n"), ("b.md", "Also alone.\n")]);
        assert_eq!(c.lines.len(), 1);
        assert_eq!((c.lines[0].kind, c.lines[0].main), (Filter::Similar, true));
        assert_eq!(off_at_first(&[(Filter::Similar, 1)]), 0);
        assert_eq!(
            off_at_first(&[(Filter::Links, 1), (Filter::Similar, 1)]),
            Filter::Similar.bit()
        );
    }

    #[test]
    fn the_list_says_how_many_and_of_what() {
        let names: Vec<String> = (0..9).map(|i| format!("n{i}.md")).collect();
        let links: String = (0..9).map(|i| format!("[[n{i}]] ")).collect();
        let mut notes = vec![("a.md", links.as_str())];
        notes.extend(names.iter().map(|n| (n.as_str(), "Words.\n")));
        let c = page(&notes);
        assert_eq!(c.cards, 0);
        assert_eq!(c.list_words(), "9 linked notes");
        assert_eq!(c.list_line(), Some((Filter::Links, Some(true))));
        assert!(c.lines.iter().all(|l| !l.main));
    }
}
