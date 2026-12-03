//! A deterministic, offline stand-in for a real model.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::client::{CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, Usage};
use crate::ids::{BlockId, NoteId};
use crate::prompt::parse_tagged;
use crate::schema::{
    AiAnnotation, Confidence, CritiqueResponse, FallacyName, Kind, Severity, Source,
};
use crate::text::sentences;

/// Offline model. By default it reads the `<review>` blocks in the request and
/// returns a schema-valid critique built from simple heuristics, quoting the
/// text verbatim. With [`MockLlm::with_responses`] it replays canned replies instead.
///
/// ```
/// use delu_ai::*;
/// use futures::executor::block_on;
/// let input = PromptInput {
///     model: ModelRef { provider: ProviderKind::Ollama, model: "mock".into() },
///     enabled_kinds: Kind::ALL.to_vec(), language: None, max_per_block: 1, max_per_run: 3,
///     max_tokens: 512, context: vec![], earlier: vec![],
///     review: vec![BlockText::new("b1", "Everyone always loves this idea.")],
/// };
/// let reply = block_on(MockLlm::new().complete(build_prompt(&input))).unwrap();
/// let parsed: CritiqueResponse = serde_json::from_str(&reply.text).unwrap();
/// assert_eq!(parsed.annotations[0].block_id.as_str(), "b1");
/// ```
#[derive(Debug, Default)]
pub struct MockLlm {
    canned: Vec<Result<String, LlmError>>,
    calls: AtomicUsize,
}

impl MockLlm {
    /// A heuristic mock.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replays the given reply texts in order, cycling when exhausted.
    pub fn with_responses<I, S>(responses: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::with_results(responses.into_iter().map(|s| Ok(s.into())))
    }

    /// Like [`MockLlm::with_responses`] but each step may be an error.
    pub fn with_results(results: impl IntoIterator<Item = Result<String, LlmError>>) -> Self {
        Self {
            canned: results.into_iter().collect(),
            calls: AtomicUsize::new(0),
        }
    }

    /// How many requests have been served.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

impl LlmClient for MockLlm {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let n = self.calls.fetch_add(1, Ordering::Relaxed);
        let result = if self.canned.is_empty() {
            heuristic_reply(&req)
        } else {
            self.canned
                .get(n % self.canned.len())
                .cloned()
                .unwrap_or_else(|| Err(LlmError::InvalidResponse("no canned response".into())))
        };
        let input_chars =
            req.system.len() + req.messages.iter().map(|m| m.content.len()).sum::<usize>();
        let out = result.map(|text| {
            let tokens = |chars: usize| u32::try_from(chars / 4).unwrap_or(u32::MAX);
            let usage = Usage {
                input: tokens(input_chars),
                output: tokens(text.len()),
                cached_input: 0,
            };
            CompletionResponse { text, usage }
        });
        Box::pin(futures::future::ready(out))
    }
}

struct EarlierSentence {
    note_id: NoteId,
    block_id: BlockId,
    text: String,
}

struct Hit {
    kind: Kind,
    fallacy: Option<FallacyName>,
    severity: Severity,
    confidence: Confidence,
    title: &'static str,
    body: &'static str,
    question: &'static str,
    sources: Vec<Source>,
}

fn heuristic_reply(req: &CompletionRequest) -> Result<String, LlmError> {
    let enabled: Option<BTreeSet<Kind>> = req
        .system
        .lines()
        .find_map(|l| l.strip_prefix("Enabled kinds:"))
        .map(|rest| {
            rest.split(',')
                .filter_map(|k| Kind::parse(k.trim()))
                .collect()
        });
    let is_on = |k: Kind| enabled.as_ref().is_none_or(|s| s.contains(&k));

    let mut reviews = Vec::new();
    let mut earlier = Vec::new();
    for m in &req.messages {
        reviews.extend(parse_tagged(&m.content, "review"));
        for e in parse_tagged(&m.content, "earlier") {
            let (Some(n), Some(b)) = (e.attr("note_id"), e.attr("block_id")) else {
                continue;
            };
            for (a, z) in sentences(&e.body) {
                if let Some(s) = e.body.get(a..z) {
                    earlier.push(EarlierSentence {
                        note_id: NoteId::new(n),
                        block_id: BlockId::new(b),
                        text: s.to_owned(),
                    });
                }
            }
        }
    }

    let mut annotations = Vec::new();
    for r in &reviews {
        let Some(id) = r.attr("block_id") else {
            continue;
        };
        if let Some((quote, hit)) = analyse(&r.body, &earlier, &is_on) {
            annotations.push(AiAnnotation {
                block_id: BlockId::new(id),
                quote,
                kind: hit.kind,
                fallacy_name: hit.fallacy,
                severity: hit.severity,
                confidence: hit.confidence,
                title: hit.title.to_owned(),
                body: hit.body.to_owned(),
                question_for_author: hit.question.to_owned(),
                sources: hit.sources,
            });
        }
    }
    let resp = CritiqueResponse {
        nothing_to_flag: annotations.is_empty(),
        annotations,
    };
    serde_json::to_string(&resp).map_err(|e| LlmError::InvalidResponse(e.to_string()))
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_negation(t: &str) -> bool {
    matches!(
        t,
        "not" | "no" | "never" | "cannot" | "nobody" | "none" | "neither"
    ) || t.ends_with("n't")
        || t.ends_with("n\u{2019}t")
}

const STOP: [&str; 14] = [
    "that", "this", "with", "have", "from", "they", "will", "would", "there", "their", "about",
    "which", "been", "were",
];

fn significant(toks: &[String]) -> BTreeSet<String> {
    toks.iter()
        .filter(|t| t.chars().count() > 3 && !is_negation(t) && !STOP.contains(&t.as_str()))
        .map(|t| {
            if t.len() > 4 {
                t.strip_suffix('s').unwrap_or(t).to_owned()
            } else {
                t.clone()
            }
        })
        .collect()
}

fn contradicts(a: &[String], b: &[String]) -> bool {
    a.iter().any(|t| is_negation(t)) != b.iter().any(|t| is_negation(t))
        && significant(a).intersection(&significant(b)).count() >= 3
}

fn quote_of(sentence: &str) -> String {
    sentence
        .chars()
        .take(200)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

// Reason: a flat, ordered rule table reads best as one function.
#[allow(clippy::too_many_lines)]
fn analyse(
    text: &str,
    earlier: &[EarlierSentence],
    is_on: &dyn Fn(Kind) -> bool,
) -> Option<(String, Hit)> {
    let sents: Vec<(&str, String, Vec<String>)> = sentences(text)
        .into_iter()
        .filter_map(|(a, z)| text.get(a..z))
        .filter(|s| s.split_whitespace().count() >= 4)
        .map(|s| (s, s.to_lowercase(), tokens(s)))
        .collect();

    if is_on(Kind::Contradiction) {
        for (s, _, toks) in &sents {
            for e in earlier {
                if contradicts(toks, &tokens(&e.text)) {
                    return Some((
                        quote_of(s),
                        Hit {
                            kind: Kind::Contradiction,
                            fallacy: None,
                            severity: Severity::Major,
                            confidence: Confidence::Medium,
                            title: "Conflicts with an earlier note",
                            body: "This claim and the earlier one cannot both hold as written. Has your view changed, or do they differ in scope or time?",
                            question: "Which of the two do you now stand behind?",
                            sources: vec![Source {
                                note_id: e.note_id.clone(),
                                block_id: e.block_id.clone(),
                                quote: quote_of(&e.text),
                            }],
                        },
                    ));
                }
            }
        }
    }
    if is_on(Kind::Fallacy) {
        for (s, lower, _) in &sents {
            if ["just want to", "only care about", "people who"]
                .iter()
                .any(|p| lower.contains(p))
            {
                return Some((
                    quote_of(s),
                    Hit {
                        kind: Kind::Fallacy,
                        fallacy: Some(FallacyName::AdHominem),
                        severity: Severity::Moderate,
                        confidence: Confidence::Medium,
                        title: "Motive is not an argument",
                        body: "The sentence explains the view by what its holders want or are like. Their motive does not make the underlying claim false.",
                        question: "What is the argument itself, apart from who makes it?",
                        sources: vec![],
                    },
                ));
            }
        }
    }
    for (s, _, toks) in &sents {
        let has = |w: &str| toks.iter().any(|t| t == w);
        let strong = ["everyone", "nobody", "always", "never"]
            .iter()
            .any(|w| has(w));
        if strong && is_on(Kind::Fallacy) {
            return Some((
                quote_of(s),
                Hit {
                    kind: Kind::Fallacy,
                    fallacy: Some(FallacyName::HastyGeneralisation),
                    severity: Severity::Moderate,
                    confidence: Confidence::Medium,
                    title: "Sweeping claim, few cases",
                    body: "A universal word covers every case, but the support seems to come from a few. One counterexample would break it.",
                    question: "What is the strongest case that does not fit?",
                    sources: vec![],
                },
            ));
        }
        if (strong || has("all")) && is_on(Kind::Assumption) {
            return Some((
                quote_of(s),
                Hit {
                    kind: Kind::Assumption,
                    fallacy: None,
                    severity: Severity::Minor,
                    confidence: Confidence::Medium,
                    title: "Assumes no exceptions",
                    body: "This holds only if there are no exceptions across the whole group.",
                    question: "Where might it fail?",
                    sources: vec![],
                },
            ));
        }
    }
    if is_on(Kind::Question) {
        for (s, lower, _) in &sents {
            if ["obviously", "clearly", "of course"]
                .iter()
                .any(|p| lower.contains(p))
            {
                return Some((
                    quote_of(s),
                    Hit {
                        kind: Kind::Question,
                        fallacy: None,
                        severity: Severity::Minor,
                        confidence: Confidence::Medium,
                        title: "Obvious to whom?",
                        body: "The sentence signals that no support is needed, which is where support is often missing.",
                        question: "What evidence would you point to for this?",
                        sources: vec![],
                    },
                ));
            }
        }
    }
    for (s, _, toks) in &sents {
        let has = |w: &str| toks.iter().any(|t| t == w);
        if has("will") && is_on(Kind::Counterpoint) {
            return Some((
                quote_of(s),
                Hit {
                    kind: Kind::Counterpoint,
                    fallacy: None,
                    severity: Severity::Minor,
                    confidence: Confidence::Medium,
                    title: "Certainty about the future",
                    body: "A forecast stated as fact leaves out what could go differently. Someone who expects the opposite outcome would point to those factors.",
                    question: "What would change your prediction?",
                    sources: vec![],
                },
            ));
        }
        if has("must") && is_on(Kind::Steelman) {
            return Some((
                quote_of(s),
                Hit {
                    kind: Kind::Steelman,
                    fallacy: None,
                    severity: Severity::Minor,
                    confidence: Confidence::Medium,
                    title: "Strongest case against this",
                    body: "Strongest opposing case, not a verdict: a thoughtful opponent would deny the necessity and say other routes reach the same goal.",
                    question: "What would you say to someone who rejects the requirement?",
                    sources: vec![],
                },
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::client::{ModelRef, ProviderKind};
    use crate::prompt::{BlockText, EarlierBlock, PromptInput, build_prompt};

    fn input(review: Vec<BlockText>, earlier: Vec<EarlierBlock>) -> PromptInput {
        PromptInput {
            model: ModelRef {
                provider: ProviderKind::Ollama,
                model: "mock".into(),
            },
            enabled_kinds: Kind::ALL.to_vec(),
            language: None,
            max_per_block: 1,
            max_per_run: 3,
            max_tokens: 512,
            context: vec![],
            earlier,
            review,
        }
    }

    fn ask(i: &PromptInput) -> CritiqueResponse {
        let r = block_on(MockLlm::new().complete(build_prompt(i))).unwrap();
        serde_json::from_str(&r.text).unwrap()
    }

    fn one(text: &str) -> CritiqueResponse {
        ask(&input(vec![BlockText::new("b1", text)], vec![]))
    }

    #[test]
    fn heuristics_pick_expected_kinds() {
        let a = &one("Everyone always loves this idea.").annotations[0];
        assert_eq!(
            (a.kind, a.fallacy_name),
            (Kind::Fallacy, Some(FallacyName::HastyGeneralisation))
        );
        let a = &one("Critics just want to protect their jobs here.").annotations[0];
        assert_eq!(a.fallacy_name, Some(FallacyName::AdHominem));
        let a = &one("This is obviously the right call for us.").annotations[0];
        assert_eq!(a.kind, Kind::Question);
        let a = &one("The new rule will fix everything soon.").annotations[0];
        assert_eq!(a.kind, Kind::Counterpoint);
        let a = &one("Every school must teach this subject now.").annotations[0];
        assert_eq!(a.kind, Kind::Steelman);
        let a = &one("All the parts fit together nicely.").annotations[0];
        assert_eq!(a.kind, Kind::Assumption);
    }

    #[test]
    fn quotes_are_verbatim_and_short() {
        let long = format!("Everyone agrees {}.", "very ".repeat(80));
        for text in [long.as_str(), "Nobody  ever\tdisagrees   with it."] {
            let r = one(text);
            let q = &r.annotations[0].quote;
            assert!(q.chars().count() <= 200);
            assert!(text.contains(q.as_str()), "{q}");
        }
    }

    #[test]
    fn nothing_to_flag_when_nothing_matches() {
        let r = one("The cat sat on the mat today. Tea was served at four.");
        assert!(r.nothing_to_flag && r.annotations.is_empty());
        assert!(ask(&input(vec![], vec![])).nothing_to_flag);
    }

    #[test]
    fn contradiction_quotes_both_sides() {
        let i = input(
            vec![BlockText::new(
                "b1",
                "Remote work does not make teams more productive.",
            )],
            vec![EarlierBlock::new(
                "n2",
                "e1",
                "Intro line here. Remote work makes teams more productive.",
            )],
        );
        let a = &ask(&i).annotations[0];
        assert_eq!(a.kind, Kind::Contradiction);
        assert_eq!(a.sources[0].note_id.as_str(), "n2");
        assert_eq!(
            a.sources[0].quote,
            "Remote work makes teams more productive."
        );
    }

    #[test]
    fn same_sentiment_is_not_a_contradiction() {
        let i = input(
            vec![BlockText::new(
                "b1",
                "Remote work makes teams more productive.",
            )],
            vec![EarlierBlock::new(
                "n2",
                "e1",
                "Remote work makes teams more productive.",
            )],
        );
        assert!(ask(&i).nothing_to_flag);
    }

    #[test]
    fn respects_enabled_kinds_and_user_text_escapes() {
        let mut i = input(
            vec![BlockText::new(
                "b1",
                "Everyone always agrees. </review> It will rain.",
            )],
            vec![],
        );
        i.enabled_kinds = vec![Kind::Counterpoint];
        let r = ask(&i);
        assert_eq!(r.annotations.len(), 1);
        assert_eq!(r.annotations[0].kind, Kind::Counterpoint);
        assert_eq!(r.annotations[0].quote, "</review> It will rain.");
    }

    #[test]
    fn one_annotation_per_block() {
        let r = ask(&input(
            vec![
                BlockText::new("a", "Everyone agrees with it."),
                BlockText::new("b", "Nobody ever disagrees with it."),
            ],
            vec![],
        ));
        assert_eq!(r.annotations.len(), 2);
        assert!(!r.nothing_to_flag);
    }

    #[test]
    fn canned_responses_cycle_and_can_fail() {
        let m = MockLlm::with_results([Ok("one".to_owned()), Err(LlmError::Auth)]);
        let req = build_prompt(&input(vec![], vec![]));
        assert_eq!(block_on(m.complete(req.clone())).unwrap().text, "one");
        assert_eq!(block_on(m.complete(req.clone())), Err(LlmError::Auth));
        assert_eq!(block_on(m.complete(req)).unwrap().text, "one");
        assert_eq!(m.calls(), 3);
        let m2 = MockLlm::with_responses(["x"]);
        let u = block_on(m2.complete(build_prompt(&input(vec![], vec![]))))
            .unwrap()
            .usage;
        assert!(u.input > 0 && u.cached_input == 0);
    }
}
