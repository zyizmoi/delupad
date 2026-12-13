//! Data model for annotations.

use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Wraps a string as an ID.
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            /// The ID as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self::new(s)
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s)
            }
        }
    };
}

id_type!(
    /// ID of an annotation (a ULID).
    AnnotationId
);
id_type!(
    /// ID of a note (the `id:` in its frontmatter).
    NoteId
);
id_type!(
    /// ID of a block (paragraph) within a note.
    BlockId
);
id_type!(
    /// ID of a reply.
    ReplyId
);
id_type!(
    /// Unique ID of a log event; used to merge logs.
    EventId
);

/// What an annotation is. User kinds first, then AI kinds, then reserved ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Kind {
    /// User highlight.
    Highlight,
    /// User margin comment.
    Comment,
    /// AI: the best opposing point.
    Counterpoint,
    /// AI: strongest opposing view, "not a verdict".
    Steelman,
    /// AI: a logical fallacy (see `fallacy_name`).
    Fallacy,
    /// AI: an unstated assumption.
    Assumption,
    /// AI: contradicts an earlier note (see `sources`).
    Contradiction,
    /// AI: a question for the author.
    Question,
    /// AI: a claim without evidence.
    EvidenceGap,
    /// AI: ambiguous wording or claim.
    Ambiguity,
    /// Reserved for a future opt-in feature. Disabled in v1.
    Wording,
}

impl Kind {
    /// False only for reserved kinds (`Wording`).
    #[must_use]
    pub fn is_enabled(self) -> bool {
        !matches!(self, Kind::Wording)
    }

    /// True for kinds a user creates.
    #[must_use]
    pub fn is_user(self) -> bool {
        matches!(self, Kind::Highlight | Kind::Comment)
    }

    /// True for kinds the AI creates (including reserved ones).
    #[must_use]
    pub fn is_ai(self) -> bool {
        !self.is_user()
    }
}

/// Who wrote an annotation or reply. Serialised as `"by":"user"` or `"by":"ai","model":"…"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Author {
    /// The note's owner.
    User,
    /// The second reader.
    Ai {
        /// Model identifier.
        model: String,
    },
}

/// Lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum State {
    /// Visible, unresolved.
    #[default]
    Open,
    /// "Fair point".
    Accepted,
    /// Dismissed by the user.
    Dismissed,
    /// Kept across runs.
    Pinned,
    /// Anchor found but the surrounding text changed.
    Stale,
    /// Match doubtful: two places read alike, so the anchor may sit in the wrong one
    /// (BRIEF §4.3). Shown grey as "not sure where" until the author keeps it here.
    Uncertain,
    /// Anchor text not found. Kept in a list, never deleted.
    Detached,
}

// Manual, not derived: an unknown state name (written by a newer build, or read by one
// that predates a variant) must not make the whole event line malformed — in a shared
// log that would silently drop annotations when the log is rewritten. Unknown reads as
// Stale, the grey "needs attention" state every build already knows. (The reverse
// direction — an older build reading "uncertain" — still skips that line; nothing in
// this build can change that, so the log is never compacted by a build that cannot
// read every line it holds.)
impl<'de> Deserialize<'de> for State {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "open" => State::Open,
            "accepted" => State::Accepted,
            "dismissed" => State::Dismissed,
            "pinned" => State::Pinned,
            "uncertain" => State::Uncertain,
            "detached" => State::Detached,
            _ => State::Stale,
        })
    }
}

/// AI confidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Confidence {
    /// Low.
    Low,
    /// Medium.
    Medium,
    /// High.
    High,
}

/// How much an issue matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Severity {
    /// Minor.
    #[default]
    Low,
    /// Moderate.
    Medium,
    /// Serious.
    High,
}

/// A verbatim quote from a note, used to back a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceQuote {
    /// Note the quote comes from.
    pub note_id: NoteId,
    /// Block within that note.
    pub block_id: BlockId,
    /// Verbatim text.
    pub quote: String,
}

/// A reply in an annotation's thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// Unique reply ID.
    pub id: ReplyId,
    /// Author of the reply.
    #[serde(flatten)]
    pub author: Author,
    /// Reply text.
    pub body: String,
    /// Creation time, ms since the Unix epoch.
    pub at: i64,
}

/// Max chars of context kept on each side of an anchor.
pub const CONTEXT_LEN: usize = 32;

/// W3C-style text quote selector plus a position hint. Offsets are chars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    /// The quoted text.
    pub exact: String,
    /// Up to 32 chars before the quote.
    #[serde(default)]
    pub prefix: String,
    /// Up to 32 chars after the quote.
    #[serde(default)]
    pub suffix: String,
    /// Start offset (chars, inclusive).
    pub start: usize,
    /// End offset (chars, exclusive).
    pub end: usize,
    /// Hash of the enclosing block, if recorded. See [`crate::block_hash`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_hash: Option<String>,
}

impl Anchor {
    /// Builds an anchor for `start..end` (char offsets, clamped to the text).
    ///
    /// ```
    /// let a = delu_annot::Anchor::from_range("héllo wörld", 6, 11);
    /// assert_eq!(a.exact, "wörld");
    /// assert_eq!(a.prefix, "héllo ");
    /// ```
    #[must_use]
    pub fn from_range(text: &str, start: usize, end: usize) -> Anchor {
        let chars: Vec<char> = text.chars().collect();
        let end = end.min(chars.len());
        let start = start.min(end);
        let collect = |a: usize, b: usize| {
            chars
                .get(a..b)
                .unwrap_or_default()
                .iter()
                .collect::<String>()
        };
        Anchor {
            exact: collect(start, end),
            prefix: collect(start.saturating_sub(CONTEXT_LEN), start),
            suffix: collect(end, (end + CONTEXT_LEN).min(chars.len())),
            start,
            end,
            block_hash: None,
        }
    }

    /// Returns the anchor with `block_hash` set from `text` at `self.start`.
    #[must_use]
    pub fn with_block_hash(mut self, text: &str) -> Anchor {
        self.block_hash = Some(crate::block_hash(text, self.start));
        self
    }
}

/// One annotation (the folded, current state).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    /// Unique ID (ULID).
    pub id: AnnotationId,
    /// ID of the note it belongs to.
    pub note_id: NoteId,
    /// Kind.
    pub kind: Kind,
    /// Who created it.
    #[serde(flatten)]
    pub author: Author,
    /// Where it attaches.
    pub anchor: Anchor,
    /// Short title (≤8 words for AI notes).
    #[serde(default)]
    pub title: String,
    /// Body text (≤60 words for AI notes).
    #[serde(default)]
    pub body: String,
    /// AI confidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    /// Severity.
    #[serde(default)]
    pub severity: Severity,
    /// Name of the fallacy, for `Kind::Fallacy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallacy_name: Option<String>,
    /// A question put to the author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_for_author: Option<String>,
    /// Supporting quotes from notes.
    #[serde(default)]
    pub sources: Vec<SourceQuote>,
    /// Lifecycle state.
    #[serde(default)]
    pub state: State,
    /// Thread of replies.
    #[serde(default)]
    pub replies: Vec<Reply>,
    /// Creation time, ms since the Unix epoch.
    #[serde(rename = "at")]
    pub created_at: i64,
    /// Last change, ms since the Unix epoch.
    #[serde(default)]
    pub updated_at: i64,
}

impl Annotation {
    /// A new open annotation with empty text fields and default severity.
    pub fn new(
        id: impl Into<AnnotationId>,
        note_id: impl Into<NoteId>,
        kind: Kind,
        author: Author,
        anchor: Anchor,
        created_at: i64,
    ) -> Annotation {
        Annotation {
            id: id.into(),
            note_id: note_id.into(),
            kind,
            author,
            anchor,
            title: String::new(),
            body: String::new(),
            confidence: None,
            severity: Severity::default(),
            fallacy_name: None,
            question_for_author: None,
            sources: Vec::new(),
            state: State::Open,
            replies: Vec::new(),
            created_at,
            updated_at: created_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_flags() {
        assert!(!Kind::Wording.is_enabled());
        assert!(Kind::Steelman.is_enabled() && Kind::Steelman.is_ai());
        assert!(Kind::Highlight.is_user() && !Kind::Comment.is_ai());
    }

    #[test]
    fn snake_case_names() {
        assert_eq!(
            serde_json::to_string(&Kind::EvidenceGap).unwrap(),
            "\"evidence_gap\""
        );
        assert_eq!(
            serde_json::to_string(&State::Detached).unwrap(),
            "\"detached\""
        );
    }

    #[test]
    fn unknown_state_reads_as_stale_not_an_error() {
        // A newer build's state (or a typo) must not make the whole event malformed.
        assert_eq!(
            serde_json::from_str::<State>("\"some_future_state\"").unwrap(),
            State::Stale
        );
        assert_eq!(
            serde_json::from_str::<State>("\"uncertain\"").unwrap(),
            State::Uncertain
        );
        assert_eq!(
            serde_json::to_string(&State::Uncertain).unwrap(),
            "\"uncertain\""
        );
    }

    #[test]
    fn brief_example_parses() {
        let json = r#"{"id":"01JF","note_id":"n1","kind":"assumption","by":"ai","model":"claude-sonnet-5-5",
 "anchor":{"exact":"developers will build","prefix":"Scrap the mandates and ","suffix":" as their",
           "start":812,"end":857,"block_hash":"b3:9f2c"},
 "title":"Who carries the cost?","body":"This holds only if…","confidence":"high",
 "sources":[],"state":"open","at":1764806400000}"#;
        let a: Annotation = serde_json::from_str(json).unwrap();
        assert_eq!(
            a.author,
            Author::Ai {
                model: "claude-sonnet-5-5".into()
            }
        );
        assert_eq!(a.kind, Kind::Assumption);
        assert_eq!(a.confidence, Some(Confidence::High));
        assert_eq!(a.created_at, 1_764_806_400_000);
        let back = serde_json::to_value(&a).unwrap();
        assert_eq!(back["by"], "ai");
        assert_eq!(back["at"], 1_764_806_400_000_i64);
    }

    #[test]
    fn from_range_context_is_char_based() {
        let text = "aé😀bcdef";
        let a = Anchor::from_range(text, 2, 4);
        assert_eq!(a.exact, "😀b");
        assert_eq!(a.prefix, "aé");
        assert_eq!(a.suffix, "cdef");
        let clamped = Anchor::from_range(text, 5, 99);
        assert_eq!((clamped.start, clamped.end), (5, 8));
    }

    #[test]
    fn context_capped_at_32() {
        let text = "x".repeat(100);
        let a = Anchor::from_range(&text, 50, 60);
        assert_eq!(a.prefix.chars().count(), 32);
        assert_eq!(a.suffix.chars().count(), 32);
    }
}
