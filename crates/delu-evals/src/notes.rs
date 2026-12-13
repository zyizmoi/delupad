//! The whole-note eval: Check me as the app sends it.
//!
//! A per-paragraph eval sends one paragraph and its context; Check me sends a whole note and asks
//! for every paragraph at once, which is where the long reasoning (and the cost) is. This groups
//! the dataset's paragraphs into notes, sends each note as one manual request with every kind on,
//! and scores each paragraph from the cards that landed on it, with the same scoring as the
//! per-paragraph eval. Paragraphs that carry earlier notes are left out (a note has one set).

use delu_ai::{
    BlockText, CacheTtl, CritiqueResponse, Feedback, LlmClient, MicroUsd, NoteId, PromptInput,
    RunPlan, SessionKey, build_prompt, try_process_response,
};

use crate::dataset::{Case, Dataset};
use crate::report::{Report, UsageTotals};
use crate::runner::{Budget, NOTHING, RunConfig, wire};
use crate::score::{CaseScore, score_case};

/// Visible output allowed for a whole note, tokens (the thinking allowance comes on top).
const NOTE_TOKENS: u32 = 1_500;

/// What a whole-note run produced.
#[derive(Clone, Debug, PartialEq)]
pub struct NotesRun {
    /// The report, one case per paragraph of the notes that ran.
    pub report: Report,
    /// What the replies cost.
    pub spent: MicroUsd,
    /// Notes left unrun because the cap was reached.
    pub skipped: usize,
    /// Paragraphs in the notes left unrun.
    pub skipped_paragraphs: usize,
    /// Notes sent.
    pub notes: usize,
}

/// The notes: `count` notes of up to `per_note` paragraphs each, dealt round-robin from the
/// paragraphs without earlier notes so every note mixes the categories. Deterministic.
#[must_use]
pub fn group_notes(dataset: &Dataset, count: usize, per_note: usize) -> Vec<Vec<&Case>> {
    // Interleave the categories first (the dataset file is grouped by category), so every note
    // mixes planted, clean, hard-negative, subtle and injection paragraphs.
    let mut lanes: std::collections::BTreeMap<String, std::collections::VecDeque<&Case>> =
        std::collections::BTreeMap::new();
    for c in dataset
        .cases()
        .iter()
        .filter(|c| c.paragraph().earlier.is_empty())
    {
        lanes
            .entry(c.paragraph().category.to_string())
            .or_default()
            .push_back(c);
    }
    let mut eligible: Vec<&Case> = Vec::new();
    while lanes.values().any(|l| !l.is_empty()) {
        for l in lanes.values_mut() {
            eligible.extend(l.pop_front());
        }
    }
    let mut notes: Vec<Vec<&Case>> = vec![Vec::new(); count];
    for (i, c) in eligible.into_iter().enumerate() {
        if let Some(n) = notes.get_mut(i % count.max(1))
            && n.len() < per_note
        {
            n.push(c);
        }
    }
    notes.retain(|n| !n.is_empty());
    notes
}

/// Sends each note as one Check me request and scores every paragraph.
// Reason: one loop over the notes with the budget, skip and report steps inline reads best.
#[allow(clippy::too_many_lines)]
pub async fn run_notes<C: LlmClient + ?Sized>(
    client: &C,
    dataset: &Dataset,
    config: &RunConfig,
    count: usize,
    per_note: usize,
    budget: Option<&Budget>,
) -> NotesRun {
    let notes = group_notes(dataset, count, per_note);
    let mut scores: Vec<CaseScore> = Vec::new();
    let mut usage = UsageTotals::default();
    let mut spent = MicroUsd(0);
    let mut sent_notes = 0;
    let mut skipped = 0;
    let mut skipped_paragraphs = 0;
    let mut ran: Vec<Case> = Vec::new();
    for (i, note) in notes.iter().enumerate() {
        if budget.is_some_and(Budget::reached) {
            skipped = notes.len() - i;
            skipped_paragraphs = notes.iter().skip(i).map(Vec::len).sum();
            break;
        }
        sent_notes += 1;
        ran.extend(note.iter().map(|c| (*c).clone()));
        let blocks: Vec<BlockText> = note
            .iter()
            .map(|c| BlockText::new(c.paragraph().id.as_str(), c.paragraph().text.as_str()))
            .collect();
        let key = format!("whole-note-{i}");
        let request = build_prompt(&PromptInput {
            model: config.model.clone(),
            enabled_kinds: config.enabled_kinds.clone(),
            language: None,
            max_per_block: 1,
            max_per_run: note.len(),
            max_tokens: config.max_tokens.max(NOTE_TOKENS)
                + delu_ai::thinking_headroom(config.thinking),
            note: blocks.clone(),
            earlier: vec![],
            review: blocks.clone(),
            previous: vec![],
            cache_ttl: CacheTtl::default(),
            session_key: config
                .model
                .provider
                .capabilities()
                .requires_session_key
                .then(|| SessionKey::derive(&["delu-evals", key.as_str()])),
            thinking: config.thinking,
        });
        match client.complete(request).await {
            Ok(reply) => {
                if let Some(b) = budget {
                    let cost = b.reader_cost(&config.model.model, &reply.usage);
                    b.charge(cost);
                    spent = MicroUsd(spent.0.saturating_add(cost.0));
                }
                usage.add(reply.usage);
                // Check me: manual, so every confidence is shown; the caps are the note's size.
                let plan = RunPlan {
                    run_id: 0,
                    note_id: NoteId::new("eval"),
                    blocks: blocks.clone(),
                    manual: true,
                    kinds: config.enabled_kinds.clone(),
                    max_per_run: note.len(),
                    max_per_block: 1,
                    min_confidence_auto: delu_ai::Confidence::Low,
                    min_severity_auto: delu_ai::Severity::Minor,
                    started_at_ms: 0,
                    local_limit: config.model.provider.is_local(),
                    allowed: Vec::new(),
                };
                let valid =
                    try_process_response(&plan, &reply.text, &blocks, &[], &Feedback::default(), 0);
                for c in note {
                    let id = c.paragraph().id.as_str();
                    scores.push(match &valid {
                        Ok(v) => {
                            let mine: Vec<_> = v
                                .iter()
                                .filter(|a| a.block_id.as_str() == id)
                                .map(wire)
                                .collect();
                            let text = if mine.is_empty() {
                                NOTHING.to_owned()
                            } else {
                                serde_json::to_string(&CritiqueResponse {
                                    nothing_to_flag: false,
                                    annotations: mine,
                                })
                                .unwrap_or_else(|_| NOTHING.to_owned())
                            };
                            score_case(c, Some(&text), None)
                        }
                        Err(e) => score_case(c, None, Some(e.to_string())),
                    });
                }
            }
            Err(e) => {
                for c in note {
                    scores.push(score_case(c, None, Some(e.to_string())));
                }
            }
        }
    }
    // The report covers only the paragraphs that were sent, never the whole dataset.
    let covered = dataset.with_cases(ran);
    NotesRun {
        report: Report::new(config.model.to_string(), &covered, scores, usage),
        spent,
        skipped,
        skipped_paragraphs,
        notes: sent_notes,
    }
}

#[cfg(test)]
mod tests {
    use delu_ai::{MockLlm, ModelRef, ProviderKind};
    use futures::executor::block_on;

    use super::*;

    fn data() -> Dataset {
        let a = r#"{"id":"a","category":"planted","split":"dev","text":"Everyone always loves this idea, so it must be right."}
{"id":"b","category":"clean","split":"dev","text":"A plain note about gardens and the weather this week."}
{"id":"c","category":"contradiction","split":"dev","text":"We ship in May.","earlier":[{"note_id":"n","block_id":"e","text":"We ship in June."}]}
{"id":"d","category":"planted","split":"dev","text":"Nobody ever reads the manual, therefore it is useless."}"#;
        let l = r#"{"id":"a","expected":[{"kind":"fallacy","fallacy_name":"hasty_generalisation","quote":"Everyone always loves this idea"}]}
{"id":"b"}
{"id":"c","expected":[{"kind":"contradiction","quote":"ship in May","source_quote":"ship in June"}]}
{"id":"d"}"#;
        Dataset::from_jsonl(a, l).unwrap_or_default()
    }

    #[test]
    fn notes_deal_round_robin_and_leave_out_paragraphs_with_earlier_notes() {
        let d = data();
        let notes = group_notes(&d, 2, 8);
        let ids: Vec<Vec<&str>> = notes
            .iter()
            .map(|n| n.iter().map(|c| c.paragraph().id.as_str()).collect())
            .collect();
        // Categories alternate (clean, planted) before the deal: b, a, d.
        assert_eq!(ids, vec![vec!["b", "d"], vec!["a"]]);
        assert_eq!(group_notes(&d, 1, 2)[0].len(), 2, "capped per note");
    }

    #[test]
    fn a_whole_note_is_one_call_and_every_paragraph_is_scored() {
        let d = data();
        let client = MockLlm::new();
        let config = RunConfig::new(ModelRef {
            provider: ProviderKind::Ollama,
            model: "mock".into(),
        });
        let out = block_on(run_notes(&client, &d, &config, 2, 8, None));
        assert_eq!(client.calls(), 2);
        assert_eq!((out.notes, out.skipped), (2, 0));
        assert_eq!(out.report.headline.cases, 3);
        assert_eq!(out.report.headline.call_errors, 0);
        assert_eq!(out.report.dataset.paragraphs, 3, "only the paragraphs sent");
    }

    #[test]
    fn a_run_stopped_by_the_cap_reports_only_the_notes_that_ran() {
        let d = data();
        let config = RunConfig::new(ModelRef {
            provider: ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        });
        // A cap of one micro-dollar: the first note spends it, the second is never sent.
        let budget = Budget::new(MicroUsd(1), delu_ai::PriceTable::bundled());
        let out = block_on(run_notes(&MockLlm::new(), &d, &config, 2, 8, Some(&budget)));
        assert_eq!((out.notes, out.skipped, out.skipped_paragraphs), (1, 1, 1));
        assert_eq!(out.report.headline.cases, 2);
        assert_eq!(
            out.report.dataset.paragraphs, 2,
            "the report covers what ran"
        );
    }
}
