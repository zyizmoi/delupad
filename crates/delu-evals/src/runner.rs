//! Drives a client over the dataset.

use delu_ai::{
    BlockText, CacheTtl, EarlierBlock, Kind, LlmClient, MicroUsd, ModelRef, PriceTable,
    PromptInput, SessionKey, Thinking, build_prompt,
};

use crate::dataset::{Case, Dataset};
use crate::report::{Report, UsageTotals};
use crate::score::score_case;

/// How requests are built. The defaults match the app's own run limits.
#[derive(Clone, Debug, PartialEq)]
pub struct RunConfig {
    /// The model under test.
    pub model: ModelRef,
    /// Kinds switched on.
    pub enabled_kinds: Vec<Kind>,
    /// Soft limit told to the model: annotations per paragraph.
    pub max_per_block: usize,
    /// Soft limit told to the model: annotations per run.
    pub max_per_run: usize,
    /// Output token limit.
    pub max_tokens: u32,
    /// Reasoning effort. The output limit grows by [`delu_ai::thinking_headroom`] for it, so the
    /// thinking does not eat the answer.
    pub thinking: Thinking,
}

impl RunConfig {
    /// All kinds on, two annotations per paragraph, 700 output tokens.
    #[must_use]
    pub fn new(model: ModelRef) -> Self {
        Self {
            model,
            enabled_kinds: Kind::ALL.to_vec(),
            max_per_block: 2,
            max_per_run: 3,
            max_tokens: 700,
            thinking: Thinking::Off,
        }
    }
}

fn input_for(case: &Case, config: &RunConfig) -> PromptInput {
    let p = case.paragraph();
    let block = BlockText::new(p.id.as_str(), p.text.as_str());
    PromptInput {
        model: config.model.clone(),
        enabled_kinds: config.enabled_kinds.clone(),
        language: None,
        max_per_block: config.max_per_block,
        max_per_run: config.max_per_run,
        max_tokens: config.max_tokens + delu_ai::thinking_headroom(config.thinking),
        note: vec![block.clone()],
        earlier: p
            .earlier
            .iter()
            .map(|e| EarlierBlock::new(e.note_id.as_str(), e.block_id.as_str(), e.text.as_str()))
            .collect(),
        review: vec![block],
        previous: vec![],
        cache_ttl: CacheTtl::default(),
        // OpenCode Go refuses a request with no session key; the others do not read it here.
        session_key: config
            .model
            .provider
            .capabilities()
            .requires_session_key
            .then(|| SessionKey::derive(&["delu-evals", p.id.as_str()])),
        thinking: config.thinking,
    }
}

/// A dollar cap for a run that costs money, priced by the bundled table (`delu_ai::PriceTable`).
///
/// The run stops before the next call once the money spent has reached the cap, so it can end at
/// most one call over. A reply whose cost is unknown (a model missing from the table, and no cost
/// reported) counts as the whole cap: the run stops rather than spend blind.
#[derive(Clone, Debug)]
pub struct Budget {
    cap: MicroUsd,
    prices: PriceTable,
}

impl Budget {
    /// A cap of `cap`, priced by `prices`.
    #[must_use]
    pub fn new(cap: MicroUsd, prices: PriceTable) -> Self {
        Self { cap, prices }
    }

    /// The cap.
    #[must_use]
    pub fn cap(&self) -> MicroUsd {
        self.cap
    }

    /// True when the table has a price for `model`, so spending on it can be counted.
    #[must_use]
    pub fn knows(&self, model: &str) -> bool {
        self.prices.price_for(model).is_some()
    }
}

/// What [`run_budgeted`] produced.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The report over the paragraphs that ran.
    pub report: Report,
    /// What the replies cost.
    pub spent: MicroUsd,
    /// Paragraphs left unrun because the cap was reached (0 when the run finished).
    pub skipped: usize,
}

/// Runs every paragraph through `client`, one request each and one after another, and scores
/// the replies. A failed call is recorded in the report, never raised.
///
/// The prompt is built by [`delu_ai::build_prompt`], the same code the app uses, so a prompt
/// change shows up here.
pub async fn run<C: LlmClient + ?Sized>(
    client: &C,
    dataset: &Dataset,
    config: &RunConfig,
) -> Report {
    run_budgeted(client, dataset, config, None).await.report
}

/// Like [`run`], but stops when `budget` is reached. The report covers the paragraphs that ran.
///
/// ```
/// use delu_ai::{MicroUsd, MockLlm, ModelRef, PriceTable, ProviderKind};
/// use delu_evals::{Budget, Dataset, RunConfig, run_budgeted};
///
/// let p = r#"{"id":"a","category":"clean","split":"dev","text":"A plain note."}
/// {"id":"b","category":"clean","split":"dev","text":"Another plain note."}"#;
/// let l = "{\"id\":\"a\"}\n{\"id\":\"b\"}";
/// let data = Dataset::from_jsonl(p, l)?;
/// let model = ModelRef { provider: ProviderKind::Anthropic, model: "claude-haiku-5-5".into() };
/// // A cap of zero lets nothing run.
/// let budget = Budget::new(MicroUsd(0), PriceTable::bundled());
/// let out = futures::executor::block_on(run_budgeted(
///     &MockLlm::new(), &data, &RunConfig::new(model), Some(&budget),
/// ));
/// assert_eq!((out.report.headline.cases, out.skipped), (0, 2));
/// # Ok::<(), delu_evals::DatasetError>(())
/// ```
pub async fn run_budgeted<C: LlmClient + ?Sized>(
    client: &C,
    dataset: &Dataset,
    config: &RunConfig,
    budget: Option<&Budget>,
) -> Run {
    let mut scores = Vec::with_capacity(dataset.len());
    let mut usage = UsageTotals::default();
    let mut spent = MicroUsd(0);
    let mut skipped = 0;
    for (i, case) in dataset.cases().iter().enumerate() {
        if budget.is_some_and(|b| spent >= b.cap) {
            skipped = dataset.len() - i;
            break;
        }
        let request = build_prompt(&input_for(case, config));
        match client.complete(request).await {
            Ok(reply) => {
                if let Some(b) = budget {
                    let cost = b
                        .prices
                        .cost(&config.model.model, &reply.usage)
                        .unwrap_or(b.cap);
                    spent = MicroUsd(spent.0.saturating_add(cost.0));
                }
                usage.add(reply.usage);
                scores.push(score_case(case, Some(&reply.text), None));
            }
            Err(e) => scores.push(score_case(case, None, Some(e.to_string()))),
        }
    }
    let ran = scores.len();
    let report = if skipped == 0 {
        Report::new(config.model.to_string(), dataset, scores, usage)
    } else {
        Report::new(config.model.to_string(), &dataset.first(ran), scores, usage)
    };
    Run {
        report,
        spent,
        skipped,
    }
}

#[cfg(test)]
mod tests {
    use delu_ai::{LlmError, MockLlm, ProviderKind};
    use futures::executor::block_on;

    use super::*;

    fn config() -> RunConfig {
        RunConfig::new(ModelRef {
            provider: ProviderKind::Ollama,
            model: "mock".into(),
        })
    }

    const P: &str = r#"{"id":"a","category":"planted","split":"dev","text":"Everyone always loves this idea."}
{"id":"b","category":"clean","split":"held_out","text":"A plain note about gardens."}
"#;
    const L: &str = r#"{"id":"a","expected":[{"kind":"fallacy","fallacy_name":"hasty_generalisation","quote":"Everyone always loves this idea."}]}
{"id":"b"}
"#;

    #[test]
    fn mock_finds_the_planted_fallacy_and_leaves_the_control_alone() {
        let d = Dataset::from_jsonl(P, L).unwrap();
        let r = block_on(run(&MockLlm::new(), &d, &config()));
        assert_eq!(r.model, "ollama/mock");
        assert_eq!(r.headline.recall, Some(1.0));
        assert_eq!(r.headline.precision, Some(1.0));
        assert_eq!(r.headline.clean_false_alarm_rate, Some(0.0));
        assert_eq!(r.headline.quote_found_rate, Some(1.0));
        assert_eq!(r.headline.fallacy_name_agreement, Some(1.0));
        assert!(r.usage.input > 0);
    }

    #[test]
    fn failed_calls_are_reported_not_raised() {
        let d = Dataset::from_jsonl(P, L).unwrap();
        let client = MockLlm::with_results([Err(LlmError::Auth), Ok("not json".to_owned())]);
        let r = block_on(run(&client, &d, &config()));
        assert_eq!(r.headline.call_errors, 1);
        assert_eq!(r.headline.schema_valid_rate, Some(0.0));
        assert_eq!(r.headline.recall, Some(0.0));
        assert_eq!(client.calls(), 2);
        assert!(
            r.cases[0]
                .call_error
                .as_deref()
                .unwrap()
                .contains("authentication")
        );
    }

    #[test]
    fn a_split_runs_only_its_paragraphs() {
        let d = Dataset::from_jsonl(P, L)
            .unwrap()
            .only(crate::Split::HeldOut);
        let r = block_on(run(&MockLlm::new(), &d, &config()));
        assert_eq!(r.headline.cases, 1);
        assert_eq!(r.dataset.split, "held_out");
    }

    #[test]
    fn the_request_carries_the_paragraph_and_earlier_notes_but_no_labels() {
        let p = r#"{"id":"x","category":"contradiction","split":"dev","text":"We ship in May.","earlier":[{"note_id":"n1","block_id":"e1","text":"We ship in June."}]}"#;
        let l = r#"{"id":"x","expected":[{"kind":"contradiction","quote":"ship in May","source_quote":"ship in June"}],"canary":"SECRET-CANARY"}"#;
        let d = Dataset::from_jsonl(p, l).unwrap();
        let req = build_prompt(&input_for(&d.cases()[0], &config()));
        let all = format!(
            "{}{}",
            req.system,
            req.messages
                .iter()
                .map(delu_ai::Message::joined_text)
                .collect::<String>()
        );
        assert!(all.contains("We ship in May.") && all.contains("We ship in June."));
        assert!(all.contains("note_id=\"n1\""));
        assert!(!all.contains("SECRET-CANARY") && !all.contains("contradiction\",\"quote"));
    }
}
