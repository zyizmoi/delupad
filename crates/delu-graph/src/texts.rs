//! Where the graph reads note text from when it needs a quote.

use crate::{NoteKey, NoteSource};
use std::collections::HashMap;

/// Gives the text of a note by key. The graph never keeps note text itself.
pub trait NoteTexts {
    /// The full Markdown of `key`, if it is known.
    fn text(&self, key: &NoteKey) -> Option<&str>;
}

impl NoteTexts for HashMap<NoteKey, String> {
    fn text(&self, key: &NoteKey) -> Option<&str> {
        self.get(key).map(String::as_str)
    }
}

/// An index over a slice of [`NoteSource`]s.
///
/// ```
/// use delu_graph::{NoteKey, NoteSource, NoteTexts, TextIndex};
/// let notes = vec![NoteSource::new(NoteKey::new("a.md")?, "Hello")];
/// let idx = TextIndex::new(&notes);
/// assert_eq!(idx.text(&NoteKey::new("a.md")?), Some("Hello"));
/// assert_eq!(idx.text(&NoteKey::new("b.md")?), None);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone)]
pub struct TextIndex<'a> {
    by_key: HashMap<&'a NoteKey, &'a str>,
}

impl<'a> TextIndex<'a> {
    /// Indexes the sources.
    #[must_use]
    pub fn new(sources: &'a [NoteSource]) -> Self {
        Self {
            by_key: sources.iter().map(|s| (&s.key, s.text.as_str())).collect(),
        }
    }
}

impl NoteTexts for TextIndex<'_> {
    fn text(&self, key: &NoteKey) -> Option<&str> {
        self.by_key.get(key).copied()
    }
}
