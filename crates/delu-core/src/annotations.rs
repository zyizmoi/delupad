//! Annotation sidecar logs: load, append, and the user-facing operations.

use std::ops::Range;

use delu_annot::{
    Anchor, Annotation, AnnotationId, Author, Confidence, Event, EventId, Kind, NoteId, Reply,
    ReplyId, Severity, SourceQuote, State,
};
use delu_ports::{Clock, IdGen, PortError, Vault, VaultPath};

use crate::error::Error;
use crate::workspace::{Workspace, utf8};

/// What the caller supplies to create an annotation. IDs and time come from the workspace.
///
/// `start` and `end` are char offsets into the note text as returned by
/// [`Workspace::text`].
///
/// ```
/// use delu_core::{Author, Kind, NewAnnotation};
/// let mut n = NewAnnotation::new(Kind::Comment, Author::User, 0, 5);
/// n.body = "Check this.".into();
/// assert_eq!(n.range(), 0..5);
///
/// // An AI fallacy keeps its name, question and sources as fields, not in the body.
/// let mut f = NewAnnotation::new(Kind::Fallacy, Author::Ai { model: "mock".into() }, 0, 5);
/// f.fallacy_name = Some("hasty_generalisation".into());
/// f.question_for_author = Some("How many cases did you check?".into());
/// assert_eq!(f.fallacy_name.as_deref(), Some("hasty_generalisation"));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct NewAnnotation {
    /// What kind of annotation this is.
    pub kind: Kind,
    /// Who wrote it.
    pub author: Author,
    /// First char of the quoted text.
    pub start: usize,
    /// One past the last char of the quoted text.
    pub end: usize,
    /// Short heading.
    pub title: String,
    /// The comment.
    pub body: String,
    /// AI confidence, if any.
    pub confidence: Option<Confidence>,
    /// How much it matters.
    pub severity: Severity,
    /// Name of the fallacy, for a fallacy annotation.
    pub fallacy_name: Option<String>,
    /// A question put to the author.
    pub question_for_author: Option<String>,
    /// Verbatim quotes from other notes that back the annotation.
    pub sources: Vec<SourceQuote>,
    /// The quote as it reads, when the Markdown at `start..end` carries inline syntax. Exact,
    /// prefix and suffix replace those derived from the raw text; the anchor's format is unchanged.
    pub quote: Option<(String, String, String)>,
}

impl NewAnnotation {
    /// An annotation over chars `start..end` with empty title and body.
    #[must_use]
    pub fn new(kind: Kind, author: Author, start: usize, end: usize) -> Self {
        Self {
            kind,
            author,
            start,
            end,
            title: String::new(),
            body: String::new(),
            confidence: None,
            severity: Severity::default(),
            fallacy_name: None,
            question_for_author: None,
            sources: Vec::new(),
            quote: None,
        }
    }

    /// The quoted char range.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// Sidecar path for a note ID.
fn log_path(id: &NoteId) -> Result<VaultPath, Error> {
    Ok(VaultPath::new(format!(".delu/annotations/{id}.jsonl"))?)
}

/// Char offset where `old` and `new` first differ.
fn common_prefix_chars(old: &str, new: &str) -> usize {
    old.chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

impl<V: Vault, C: Clock, I: IdGen> Workspace<V, C, I> {
    /// Reads a note's annotation log. A missing log is an empty one; unreadable lines are
    /// skipped (the file is never rewritten, so nothing is lost).
    pub(crate) async fn load_events(&self, id: &NoteId) -> Result<Vec<Event>, Error> {
        Ok(self.load_log(id).await?.events)
    }

    /// Reads and parses a note's annotation log, keeping the lines that could not be read.
    async fn load_log(&self, id: &NoteId) -> Result<delu_annot::ParseResult, Error> {
        match self.vault.read(&log_path(id)?).await {
            Ok(bytes) => Ok(delu_annot::parse_jsonl(&String::from_utf8_lossy(&bytes))),
            Err(PortError::NotFound(_)) => Ok(delu_annot::ParseResult::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// The lines of a note's annotation log that could not be read (a torn write, a hand edit).
    /// They are skipped when the log is folded, so the caller can tell the user or log them
    /// instead of cards vanishing without a trace. A note without an ID has none.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`] or a port failure.
    pub async fn annotation_log_errors(
        &self,
        path: &VaultPath,
    ) -> Result<Vec<delu_annot::ParseError>, Error> {
        let note = self
            .note(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?;
        match &note.id {
            Some(id) => Ok(self.load_log(id).await?.errors),
            None => Ok(Vec::new()),
        }
    }

    /// A note ID's current annotations, whichever note carries the ID (none when no note
    /// does). The caller (a bridge adopting a legacy log whose file has no `id:` yet)
    /// finds the owner by the quotes in these anchors.
    ///
    /// # Errors
    /// A port failure.
    pub async fn annotations_by_id(&self, id: &NoteId) -> Result<Vec<Annotation>, Error> {
        Ok(delu_annot::fold(&self.load_events(id).await?))
    }

    /// Appends events to a note's log (one JSON line each).
    ///
    /// When the log does not end in a newline (a write torn by a crash, or a newline trimmed by
    /// an editor), a newline goes first, so the new events never glue onto the broken line and
    /// get skipped with it.
    pub(crate) async fn append_events(&self, id: &NoteId, events: &[Event]) -> Result<(), Error> {
        if events.is_empty() {
            return Ok(());
        }
        let path = log_path(id)?;
        let mut jsonl = delu_annot::to_jsonl(events)?;
        let torn = match self.vault.read(&path).await {
            Ok(bytes) => bytes.last().is_some_and(|b| *b != b'\n'),
            Err(PortError::NotFound(_)) => false,
            Err(e) => return Err(e.into()),
        };
        if torn {
            jsonl.insert(0, '\n');
        }
        self.vault.append(&path, jsonl.as_bytes()).await?;
        Ok(())
    }

    fn event_id(&self) -> EventId {
        EventId::new(self.ids.new_id())
    }

    /// The note's current annotations: its log folded to current state.
    ///
    /// A note without an ID has none.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`] or a port failure.
    pub async fn annotations(&self, path: &VaultPath) -> Result<Vec<Annotation>, Error> {
        let note = self
            .note(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?;
        match &note.id {
            Some(id) => Ok(delu_annot::fold(&self.load_events(id).await?)),
            None => Ok(Vec::new()),
        }
    }

    /// Returns the note's ID, minting one first if it has none.
    ///
    /// Only annotating calls this; a note nobody annotated is never touched. A new ID is
    /// written with a frontmatter edit that changes nothing else in the note.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`] or a port failure.
    pub async fn ensure_note_id(&mut self, path: &VaultPath) -> Result<NoteId, Error> {
        Ok(self.ensure_note_id_shift(path, None).await?.0)
    }

    /// The frontmatter key our id goes under for `text`: `delu-id` beside
    /// an author's own `id:` (any value), else `id`. The author's line is
    /// never changed.
    pub(crate) fn own_id_key(text: &str) -> &'static str {
        let foreign_id =
            delu_md::frontmatter_get(text, "id").is_some_and(|v| !delu_md::is_our_note_id(&v));
        if foreign_id || delu_md::frontmatter_get(text, "delu-id").is_some() {
            "delu-id"
        } else {
            "id"
        }
    }

    /// Like [`Self::ensure_note_id`], also returning how the edit moved text: the char offset
    /// of the change and how many chars were inserted (both 0 when nothing was written).
    /// `mint` supplies a deterministic id (a two-device-safe repair mint);
    /// `None` mints randomly.
    async fn ensure_note_id_shift(
        &mut self,
        path: &VaultPath,
        mint: Option<NoteId>,
    ) -> Result<(NoteId, usize, usize), Error> {
        let note = self
            .note(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?;
        if let Some(id) = &note.id {
            return Ok((id.clone(), 0, 0));
        }
        let id = mint.unwrap_or_else(|| NoteId::new(self.ids.new_id()));
        let old = utf8(path, self.vault.read(path).await?)?;
        let new = delu_md::frontmatter_set(&old, Self::own_id_key(&old), id.as_str());
        self.vault.write(path, new.as_bytes()).await?;
        let at = common_prefix_chars(&old, &new);
        let inserted = new.chars().count().saturating_sub(old.chars().count());
        self.index.insert(path, new);
        Ok((id, at, inserted))
    }

    /// Creates an annotation over a char range of the note.
    ///
    /// If the note has no ID yet, one is minted and written to the frontmatter first; the
    /// offsets in `new` refer to the text before that and are shifted to match.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::InvalidRange`] if the range is empty or outside the
    /// note, or a port failure.
    pub async fn add_annotation(
        &mut self,
        path: &VaultPath,
        new: NewAnnotation,
    ) -> Result<AnnotationId, Error> {
        let len = self
            .text(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?
            .chars()
            .count();
        if new.start >= new.end || new.end > len {
            return Err(Error::InvalidRange {
                start: new.start,
                end: new.end,
                len,
            });
        }
        let (note_id, at, inserted) = self.ensure_note_id_shift(path, None).await?;
        let shift = |o: usize| if o >= at { o + inserted } else { o };
        let text = self.text(path).unwrap_or_default();
        let mut anchor =
            Anchor::from_range(text, shift(new.start), shift(new.end)).with_block_hash(text);
        if let Some((exact, prefix, suffix)) = &new.quote {
            anchor.exact.clone_from(exact);
            anchor.prefix.clone_from(prefix);
            anchor.suffix.clone_from(suffix);
        }
        let now = self.clock.now_ms();
        let id = AnnotationId::new(self.ids.new_id());
        let mut annotation = Annotation::new(
            id.clone(),
            note_id.clone(),
            new.kind,
            new.author,
            anchor,
            now,
        );
        annotation.title = new.title;
        annotation.body = new.body;
        annotation.confidence = new.confidence;
        annotation.severity = new.severity;
        annotation.fallacy_name = new.fallacy_name;
        annotation.question_for_author = new.question_for_author;
        annotation.sources = new.sources;
        let event = Event::Created {
            event_id: self.event_id(),
            at: now,
            annotation,
        };
        self.append_events(&note_id, &[event]).await?;
        Ok(id)
    }

    /// Moves an annotation to another note, append-only: a `Created` event
    /// in the target note's log (the annotation as folded, under the target
    /// note's id — minted first when it has none) and a `Deleted` event in
    /// the source log. Nothing is rewritten or removed from either log, so
    /// a crash between the two appends leaves the card in both logs (the
    /// next repair sees its quote in two homes and leaves it) rather than
    /// losing it. Returns the target note's id.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::NoSuchAnnotation`] (the source note
    /// has no id, or the annotation is not in its log), or a port failure.
    pub async fn move_annotation(
        &mut self,
        from: &VaultPath,
        id: &AnnotationId,
        to: &VaultPath,
    ) -> Result<NoteId, Error> {
        self.move_annotation_minting(from, id, to, None).await
    }

    /// [`Self::move_annotation`] with a deterministic mint for a target
    /// note that has no id yet: two devices repairing the same synced
    /// library derive the same id, so their splices converge byte for
    /// byte instead of conflicting. `None` mints randomly.
    pub(crate) async fn move_annotation_minting(
        &mut self,
        from: &VaultPath,
        id: &AnnotationId,
        to: &VaultPath,
        mint: Option<NoteId>,
    ) -> Result<NoteId, Error> {
        let from_id = self
            .note(from)
            .and_then(|n| n.id.clone())
            .ok_or_else(|| Error::NoSuchAnnotation(id.to_string()))?;
        let to_id = self.ensure_note_id_shift(to, mint).await?.0;
        if to_id == from_id {
            return Ok(to_id);
        }
        let mut moved = delu_annot::fold(&self.load_events(&from_id).await?)
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| Error::NoSuchAnnotation(id.to_string()))?;
        moved.note_id.clone_from(&to_id);
        let now = self.clock.now_ms();
        self.append_events(
            &to_id,
            &[Event::Created {
                event_id: self.event_id(),
                at: now,
                annotation: moved,
            }],
        )
        .await?;
        self.append_events(
            &from_id,
            &[Event::Deleted {
                event_id: self.event_id(),
                at: now,
                id: id.clone(),
            }],
        )
        .await?;
        Ok(to_id)
    }

    /// Finds an annotation's note ID, checking that the annotation exists.
    async fn existing(&self, path: &VaultPath, id: &AnnotationId) -> Result<NoteId, Error> {
        let note_id = self
            .note(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?
            .id
            .clone()
            .ok_or_else(|| Error::NoSuchAnnotation(id.to_string()))?;
        let found = delu_annot::fold(&self.load_events(&note_id).await?)
            .iter()
            .any(|a| &a.id == id);
        if found {
            Ok(note_id)
        } else {
            Err(Error::NoSuchAnnotation(id.to_string()))
        }
    }

    /// Changes an annotation's state (dismiss, accept, pin, …) by appending an event.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::NoSuchAnnotation`] or a port failure.
    pub async fn set_state(
        &self,
        path: &VaultPath,
        id: &AnnotationId,
        state: State,
    ) -> Result<(), Error> {
        let note_id = self.existing(path, id).await?;
        let event = Event::StateChanged {
            event_id: self.event_id(),
            at: self.clock.now_ms(),
            id: id.clone(),
            state,
        };
        self.append_events(&note_id, &[event]).await
    }

    /// Deletes an annotation for good by appending a `Deleted` event (the user asked for it).
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::NoSuchAnnotation`] or a port failure.
    pub async fn delete_annotation(
        &self,
        path: &VaultPath,
        id: &AnnotationId,
    ) -> Result<(), Error> {
        let note_id = self.existing(path, id).await?;
        let event = Event::Deleted {
            event_id: self.event_id(),
            at: self.clock.now_ms(),
            id: id.clone(),
        };
        self.append_events(&note_id, &[event]).await
    }

    /// Rewrites the body of the user's own annotation (a margin note) with an `Edited` event.
    /// An annotation by the reader cannot be edited: the user answers it in a reply instead.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::NoSuchAnnotation`], [`Error::NotYours`] or a port failure.
    pub async fn edit_annotation(
        &self,
        path: &VaultPath,
        id: &AnnotationId,
        body: &str,
    ) -> Result<(), Error> {
        let note_id = self.existing(path, id).await?;
        let mine = delu_annot::fold(&self.load_events(&note_id).await?)
            .iter()
            .any(|a| &a.id == id && a.author == Author::User);
        if !mine {
            return Err(Error::NotYours(id.to_string()));
        }
        let event = Event::Edited {
            event_id: self.event_id(),
            at: self.clock.now_ms(),
            id: id.clone(),
            body: body.to_owned(),
        };
        self.append_events(&note_id, &[event]).await
    }

    /// Moves an annotation onto a new char range of the note (re-attach after it went
    /// detached) and opens it again. A state the user decided (dismissed, accepted, pinned)
    /// is kept: moving or undoing a text move reattaches anchors wholesale and must never
    /// resurrect a card the user dismissed (QA3). A detached or stale annotation opens, as
    /// a manual re-attach has always done.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::NoSuchAnnotation`], [`Error::InvalidRange`] or a port failure.
    pub async fn reattach_annotation(
        &self,
        path: &VaultPath,
        id: &AnnotationId,
        start: usize,
        end: usize,
    ) -> Result<(), Error> {
        let note_id = self.existing(path, id).await?;
        let text = self
            .text(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?;
        let len = text.chars().count();
        if start >= end || end > len {
            return Err(Error::InvalidRange { start, end, len });
        }
        let anchor = Anchor::from_range(text, start, end).with_block_hash(text);
        let folded = delu_annot::fold(&self.load_events(&note_id).await?);
        let current = folded.iter().find(|a| &a.id == id);
        let decided = matches!(
            current.map(|a| a.state),
            Some(State::Dismissed | State::Accepted | State::Pinned)
        );
        let last = current.map_or(0, |a| a.updated_at);
        let now = self.clock.now_ms().max(last + 1);
        let mut events = vec![Event::Reanchored {
            event_id: self.event_id(),
            at: now,
            id: id.clone(),
            anchor,
        }];
        if !decided {
            events.push(Event::StateChanged {
                event_id: self.event_id(),
                at: now,
                id: id.clone(),
                state: State::Open,
            });
        }
        self.append_events(&note_id, &events).await
    }

    /// Adds a reply to an annotation by appending an event.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], [`Error::NoSuchAnnotation`] or a port failure.
    pub async fn reply(
        &self,
        path: &VaultPath,
        id: &AnnotationId,
        author: Author,
        body: &str,
    ) -> Result<ReplyId, Error> {
        let note_id = self.existing(path, id).await?;
        let now = self.clock.now_ms();
        let reply_id = ReplyId::new(self.ids.new_id());
        let reply = Reply {
            id: reply_id.clone(),
            author,
            body: body.to_owned(),
            at: now,
        };
        let event = Event::Replied {
            event_id: self.event_id(),
            at: now,
            id: id.clone(),
            reply,
        };
        self.append_events(&note_id, &[event]).await?;
        Ok(reply_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_counts_chars() {
        assert_eq!(common_prefix_chars("héllo", "hélp"), 3);
        assert_eq!(common_prefix_chars("", "x"), 0);
        assert_eq!(common_prefix_chars("same", "same"), 4);
    }

    #[test]
    fn log_path_shape() {
        let p = log_path(&NoteId::new("01ABC")).unwrap();
        assert_eq!(p.as_str(), ".delu/annotations/01ABC.jsonl");
    }
}
