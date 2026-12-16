//! One critique run: the request to send, and how a reply becomes margin annotations.

use std::future;

use delu_ai::{
    BlockText, CompletionRequest, CompletionResponse, EarlierBlock, LlmClient, LlmError, LlmFuture,
    ModelRef, RunPlan, ValidatedAnnotation,
};
use delu_annot::{Annotation, SourceQuote};
use delu_core::{Author, Confidence, Kind, NewAnnotation, Severity};
use delu_ports::VaultPath;

use crate::retrieve::Earlier;

/// A run that has been planned and has its request built, but has not been sent.
///
/// Holds no borrow of the session, so the editor can keep going while the model answers:
/// call [`PendingRun::call`] (or use the client from
/// [`ReaderSession::client`](crate::ReaderSession::client)) and hand the result to
/// [`ReaderSession::finish`](crate::ReaderSession::finish). Edits that land in between make
/// `finish` discard the reply.
#[derive(Debug, Clone)]
pub struct PendingRun {
    pub(crate) path: VaultPath,
    pub(crate) plan: RunPlan,
    pub(crate) request: CompletionRequest,
    pub(crate) snapshot: Vec<BlockText>,
    pub(crate) earlier: Vec<Earlier>,
    /// For a scoped check ("Check selection" / "Check from here"): the byte range of each
    /// reviewed block a margin note may quote from. Empty on a whole-note run (any quote
    /// in a reviewed block may show). Filtered in `finish`, after post-processing.
    pub(crate) allowed: Vec<(delu_ai::BlockId, std::ops::Range<usize>)>,
    /// The request does not fit the local model's known context, even after shrinking
    /// (no earlier passages, one paragraph under review). It is never sent: `call` and
    /// `call_stream` refuse it without touching the client, and `finish` settles the
    /// run as [`RunOutcome::TooLong`] so the paragraph is not asked about again until
    /// its text changes.
    pub(crate) too_long: bool,
    /// The run was shrunk to fit the local model's known window: it was
    /// planned for this many reviewed blocks and sent with the first one
    /// only. `None` when nothing was shrunk. The host says so on the
    /// note's line instead of letting the read look whole.
    pub(crate) shrunk_from: Option<usize>,
    /// Every kind a local model may raise is turned off: never sent, and
    /// `finish` fails it as [`ReaderError::NoKinds`](crate::ReaderError::NoKinds)
    /// so the person is told instead of a silent nothing.
    pub(crate) no_kinds: bool,
}

impl PendingRun {
    /// The note being read.
    pub fn path(&self) -> &VaultPath {
        &self.path
    }

    /// The engine's plan: run id, reviewed blocks, caps.
    pub fn plan(&self) -> &RunPlan {
        &self.plan
    }

    /// The model request, ready to send.
    pub fn request(&self) -> &CompletionRequest {
        &self.request
    }

    /// Related blocks from other notes that went into the prompt.
    pub fn earlier(&self) -> impl Iterator<Item = &EarlierBlock> {
        self.earlier.iter().map(|e| &e.block)
    }

    /// True when this run was planned but not sent because it does not fit the local
    /// model's known context (see the field). The host shows the plain line for it.
    pub fn too_long_for_model(&self) -> bool {
        self.too_long
    }

    /// How many blocks the run was planned for when the known local window
    /// shrunk it to the first one (`None` when nothing was shrunk).
    pub fn shrunk_from(&self) -> Option<usize> {
        self.shrunk_from
    }

    /// Sends the request to `llm`.
    pub fn call<'a, L: LlmClient + ?Sized>(
        &self,
        llm: &'a L,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        if self.no_kinds {
            return Box::pin(future::ready(Err(LlmError::Unsupported(
                "all kinds are off".into(),
            ))));
        }
        if self.too_long {
            return Box::pin(future::ready(Err(LlmError::Unsupported(
                "the note does not fit this model".into(),
            ))));
        }
        llm.complete(self.request.clone())
    }

    /// Renames the model this run's annotations will carry. A streaming client that
    /// fell back to another model announces it ([`delu_ai::StreamEvent::Model`]) before
    /// its first fragment; the host applies it here so cards shown while the reply
    /// streams are labelled with the model that is actually answering.
    pub fn set_request_model(&mut self, model: String) {
        self.request.model.model = model;
    }

    /// Sends the request to `llm` and reports the reply's progress to `sink` as it arrives
    /// (see [`LlmClient::complete_stream`]). The result is the same as [`PendingRun::call`].
    pub fn call_stream<'a, L: LlmClient + ?Sized>(
        &self,
        llm: &'a L,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        if self.no_kinds {
            let _ = sink;
            return Box::pin(future::ready(Err(LlmError::Unsupported(
                "all kinds are off".into(),
            ))));
        }
        if self.too_long {
            let _ = sink;
            return Box::pin(future::ready(Err(LlmError::Unsupported(
                "the note does not fit this model".into(),
            ))));
        }
        llm.complete_stream(self.request.clone(), sink)
    }

    pub(crate) fn earlier_blocks(&self) -> Vec<EarlierBlock> {
        self.earlier.iter().map(|e| e.block.clone()).collect()
    }

    /// Whether `v`'s quote lies in the range this run was scoped to (always true when the
    /// run was not scoped).
    pub(crate) fn within_scope(&self, v: &ValidatedAnnotation) -> bool {
        self.allowed.is_empty()
            || self.allowed.iter().any(|(id, range)| {
                id == &v.block_id && v.range.start() < range.end && range.start < v.range.end()
            })
    }
}

/// The prompt-only token estimate: a quarter of the request's characters
/// (the mock's counting). Compared with the prompt tokens a server
/// reports for a reply, a far smaller count means the server cut the
/// prompt it was sent.
pub(crate) fn prompt_estimate_tokens(req: &CompletionRequest) -> usize {
    let chars = req.system.len()
        + req
            .messages
            .iter()
            .flat_map(|m| m.content.iter())
            .map(|p| p.text.len())
            .sum::<usize>();
    chars / 4
}

/// The token estimate prepare uses against a local model's known context: the
/// prompt estimate plus the output budget. The same arithmetic Ollama's
/// per-request context sizing uses.
pub(crate) fn estimate_tokens(req: &CompletionRequest) -> usize {
    prompt_estimate_tokens(req)
        + usize::try_from(req.max_output_tokens.unwrap_or(1024)).unwrap_or(1024)
}

/// What finishing a run produced.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RunOutcome {
    /// The run was applied and stored these annotations, plus the per-rule
    /// drop counts for the cards the reply lost on the way (empty when
    /// nothing dropped).
    Created {
        /// The stored annotations.
        cards: Vec<Annotation>,
        /// Drop counts by reason (see `delu_ai::DropReason`).
        drops: delu_ai::DropCounts,
    },
    /// The run was applied but stored nothing: the model flagged nothing
    /// (`validated` is 0), or every card that passed the checks was already
    /// on the note (`validated` counts them; `unlocated` counts the ones
    /// that could not be anchored and `drops` the cards every rule dropped,
    /// by reason). A manual Check me can say which of the
    /// two it was; an automatic run stays silent either way.
    Empty {
        /// How many cards passed the checks (0 when the model flagged nothing).
        validated: usize,
        /// Of the validated cards, how many could not be anchored in the note.
        unlocated: usize,
        /// Cards the checks dropped, by rule (see `delu_ai::DropReason`).
        drops: delu_ai::DropCounts,
    },
    /// A reviewed block changed while the model was answering; nothing was stored.
    Discarded,
    /// A local model's known context cannot hold this request, even shrunk to one
    /// paragraph with no earlier passages. Nothing was sent. The reviewed blocks
    /// count as settled, so the run is not replanned until their text changes.
    TooLong,
    /// A local model answered, but the answer could not be read (broken JSON,
    /// a reply cut off at the cap), or every card that passed the checks
    /// could not be anchored in the note. Nothing was stored and no error
    /// stands, but the blocks are not counted as read: they stay unchecked
    /// for one automatic retry and settle only after the second unreadable
    /// answer (until their text changes).
    NothingUsable {
        /// Validated cards that could not be anchored anywhere in the note
        /// (0 when the reply itself was unreadable).
        unlocated: usize,
        /// Cards dropped, by rule (see `delu_ai::DropCounts`).
        drops: delu_ai::DropCounts,
    },
}

impl RunOutcome {
    /// The annotations created, empty for a discarded or empty run.
    pub fn created(&self) -> &[Annotation] {
        match self {
            Self::Created { cards, .. } => cards,
            Self::Empty { .. } | Self::Discarded | Self::TooLong | Self::NothingUsable { .. } => {
                &[]
            }
        }
    }
}

/// Model kind to stored kind.
pub(crate) fn to_kind(k: delu_ai::Kind) -> Kind {
    match k {
        delu_ai::Kind::Counterpoint => Kind::Counterpoint,
        delu_ai::Kind::Steelman => Kind::Steelman,
        delu_ai::Kind::Fallacy => Kind::Fallacy,
        delu_ai::Kind::Assumption => Kind::Assumption,
        delu_ai::Kind::Contradiction => Kind::Contradiction,
        delu_ai::Kind::Question => Kind::Question,
        delu_ai::Kind::EvidenceGap => Kind::EvidenceGap,
        delu_ai::Kind::Ambiguity => Kind::Ambiguity,
    }
}

/// Stored kind to model kind; `None` for user kinds and reserved ones.
pub(crate) fn from_kind(k: Kind) -> Option<delu_ai::Kind> {
    Some(match k {
        Kind::Counterpoint => delu_ai::Kind::Counterpoint,
        Kind::Steelman => delu_ai::Kind::Steelman,
        Kind::Fallacy => delu_ai::Kind::Fallacy,
        Kind::Assumption => delu_ai::Kind::Assumption,
        Kind::Contradiction => delu_ai::Kind::Contradiction,
        Kind::Question => delu_ai::Kind::Question,
        Kind::EvidenceGap => delu_ai::Kind::EvidenceGap,
        Kind::Ambiguity => delu_ai::Kind::Ambiguity,
        _ => return None,
    })
}

fn to_severity(s: delu_ai::Severity) -> Severity {
    match s {
        delu_ai::Severity::Minor => Severity::Low,
        delu_ai::Severity::Moderate => Severity::Medium,
        delu_ai::Severity::Major => Severity::High,
    }
}

fn to_confidence(c: delu_ai::Confidence) -> Confidence {
    match c {
        delu_ai::Confidence::Low => Confidence::Low,
        delu_ai::Confidence::Medium => Confidence::Medium,
        delu_ai::Confidence::High => Confidence::High,
    }
}

fn source_quotes(va: &ValidatedAnnotation) -> Vec<SourceQuote> {
    va.sources
        .iter()
        .map(|s| SourceQuote {
            note_id: delu_core::NoteId::new(s.note_id.as_str()),
            block_id: delu_annot::BlockId::new(s.block_id.as_str()),
            quote: s.quote.clone(),
        })
        .collect()
}

/// A validated annotation as a new stored one over the char range `start..end`.
///
/// Every field goes to the log as a field of its own, so the body holds only the model's text.
pub(crate) fn to_new_annotation(
    va: &ValidatedAnnotation,
    model: &ModelRef,
    (start, end): (usize, usize),
) -> NewAnnotation {
    let mut n = NewAnnotation::new(
        to_kind(va.kind),
        Author::Ai {
            model: model.to_string(),
        },
        start,
        end,
    );
    n.title.clone_from(&va.title);
    n.body.clone_from(&va.body);
    n.confidence = Some(to_confidence(va.confidence));
    n.severity = to_severity(va.severity);
    n.fallacy_name = va.fallacy_name.map(|f| f.as_str().to_owned());
    n.question_for_author = Some(&va.question_for_author)
        .filter(|q| !q.is_empty())
        .cloned();
    n.sources = source_quotes(va);
    n
}

#[cfg(test)]
mod tests {
    use delu_ai::{BlockId, ByteRange, FallacyName, ProviderKind, Source};

    use super::*;

    fn va() -> ValidatedAnnotation {
        ValidatedAnnotation {
            run_id: 1,
            block_id: BlockId::new("b1"),
            quote: "q".into(),
            range: ByteRange::new(0, 1).unwrap(),
            kind: delu_ai::Kind::Fallacy,
            fallacy_name: Some(FallacyName::HastyGeneralisation),
            severity: delu_ai::Severity::Moderate,
            confidence: delu_ai::Confidence::High,
            title: "T".into(),
            body: "Body.".into(),
            question_for_author: "Why?".into(),
            sources: vec![Source {
                note_id: delu_ai::NoteId::new("old.md"),
                block_id: BlockId::new("p1"),
                quote: "earlier claim".into(),
            }],
            fingerprint: "fp".into(),
            created_at_ms: 0,
        }
    }

    fn model() -> ModelRef {
        ModelRef {
            provider: ProviderKind::Ollama,
            model: "mock".into(),
        }
    }

    #[test]
    fn mapping_covers_every_kind_both_ways() {
        for k in delu_ai::Kind::ALL {
            assert_eq!(from_kind(to_kind(*k)), Some(*k));
        }
        assert_eq!(from_kind(Kind::Highlight), None);
        assert_eq!(from_kind(Kind::Comment), None);
        assert_eq!(from_kind(Kind::Wording), None);
    }

    #[test]
    fn conversion_maps_every_field_and_keeps_the_body_plain() {
        let n = to_new_annotation(&va(), &model(), (3, 9));
        assert_eq!((n.kind, n.start, n.end), (Kind::Fallacy, 3, 9));
        assert_eq!(
            n.author,
            Author::Ai {
                model: "ollama/mock".into()
            }
        );
        assert_eq!(
            (n.severity, n.confidence),
            (Severity::Medium, Some(Confidence::High))
        );
        assert_eq!(n.title, "T");
        assert_eq!(n.body, "Body.");
        assert_eq!(n.fallacy_name.as_deref(), Some("hasty_generalisation"));
        assert_eq!(n.question_for_author.as_deref(), Some("Why?"));
        assert_eq!(
            n.sources,
            vec![SourceQuote {
                note_id: delu_annot::NoteId::new("old.md"),
                block_id: delu_annot::BlockId::new("p1"),
                quote: "earlier claim".into(),
            }]
        );
    }

    #[test]
    fn plain_annotation_sets_no_extra_fields() {
        let mut v = va();
        v.fallacy_name = None;
        v.question_for_author.clear();
        v.sources.clear();
        let n = to_new_annotation(&v, &model(), (0, 1));
        assert_eq!(n.body, "Body.");
        assert_eq!((n.fallacy_name, n.question_for_author), (None, None));
        assert!(n.sources.is_empty());
    }
}
