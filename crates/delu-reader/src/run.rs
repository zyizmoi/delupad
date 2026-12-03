//! One critique run: the request to send, and how a reply becomes margin annotations.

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

    /// Sends the request to `llm`.
    pub fn call<'a, L: LlmClient + ?Sized>(
        &self,
        llm: &'a L,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        llm.complete(self.request.clone())
    }

    pub(crate) fn earlier_blocks(&self) -> Vec<EarlierBlock> {
        self.earlier.iter().map(|e| e.block.clone()).collect()
    }
}

/// What finishing a run produced.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RunOutcome {
    /// The run was applied. May be empty: "nothing to flag" is the normal result.
    Created(Vec<Annotation>),
    /// A reviewed block changed while the model was answering; nothing was stored.
    Discarded,
}

impl RunOutcome {
    /// The annotations created, empty for a discarded run.
    pub fn created(&self) -> &[Annotation] {
        match self {
            Self::Created(a) => a,
            Self::Discarded => &[],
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

/// The note's annotation body. The log has no fields yet for the fallacy name, the question
/// or the sources (`NewAnnotation` cannot carry them), so they are written as lines of the
/// body to survive a restart.
fn body_text(va: &ValidatedAnnotation, earlier: &[Earlier]) -> String {
    let mut parts = vec![va.body.clone()];
    if let Some(name) = va.fallacy_name {
        parts.push(format!("Fallacy: {}", name.as_str().replace('_', " ")));
    }
    if !va.question_for_author.is_empty() {
        parts.push(format!("Question: {}", va.question_for_author));
    }
    for s in &va.sources {
        let title = earlier
            .iter()
            .find(|e| e.block.note_id == s.note_id && e.block.block_id == s.block_id)
            .map_or(s.note_id.as_str(), |e| e.title.as_str());
        parts.push(format!(
            "Earlier note ({title}): \u{201c}{}\u{201d}",
            s.quote
        ));
    }
    parts.retain(|p| !p.trim().is_empty());
    parts.join("\n\n")
}

/// A validated annotation as a new stored one over the char range `start..end`.
pub(crate) fn to_new_annotation(
    va: &ValidatedAnnotation,
    earlier: &[Earlier],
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
    n.body = body_text(va, earlier);
    n.confidence = Some(to_confidence(va.confidence));
    n.severity = to_severity(va.severity);
    n
}

/// Fills the fields the log cannot store yet, on the copy handed back to the caller.
pub(crate) fn enrich(a: &mut Annotation, va: &ValidatedAnnotation) {
    a.fallacy_name = va.fallacy_name.map(|n| n.as_str().to_owned());
    a.question_for_author = Some(va.question_for_author.clone()).filter(|q| !q.is_empty());
    a.sources = source_quotes(va);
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
    fn conversion_maps_fields_and_folds_extras_into_the_body() {
        let earlier = vec![Earlier {
            block: EarlierBlock::new("old.md", "p1", "earlier claim here"),
            title: "Old note".into(),
        }];
        let n = to_new_annotation(&va(), &earlier, &model(), (3, 9));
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
        assert!(n.body.starts_with("Body.\n\n"));
        assert!(n.body.contains("Fallacy: hasty generalisation"));
        assert!(n.body.contains("Question: Why?"));
        assert!(
            n.body
                .contains("Earlier note (Old note): \u{201c}earlier claim\u{201d}")
        );
    }

    #[test]
    fn plain_annotation_body_is_just_the_body() {
        let mut v = va();
        v.fallacy_name = None;
        v.question_for_author.clear();
        v.sources.clear();
        assert_eq!(body_text(&v, &[]), "Body.");
    }

    #[test]
    fn enrich_sets_the_unstored_fields() {
        let v = va();
        let mut a = Annotation::new(
            delu_core::AnnotationId::new("a"),
            delu_core::NoteId::new("n"),
            Kind::Fallacy,
            Author::User,
            delu_annot::Anchor::from_range("hello", 0, 2),
            0,
        );
        enrich(&mut a, &v);
        assert_eq!(a.fallacy_name.as_deref(), Some("hasty_generalisation"));
        assert_eq!(a.question_for_author.as_deref(), Some("Why?"));
        assert_eq!(a.sources.len(), 1);
        assert_eq!(a.sources[0].quote, "earlier claim");
    }
}
