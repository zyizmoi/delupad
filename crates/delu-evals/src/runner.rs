//! Drives a client over the dataset.

use delu_ai::{
    AiAnnotation, BlockId, BlockText, CacheTtl, CritiqueResponse, EarlierBlock, Feedback, Gate,
    GateInput, JevGate, Kind, LlmClient, MicroUsd, ModelRef, NoteId, PriceTable, PromptInput,
    RunPlan, SessionKey, Thinking, ValidatedAnnotation, automatic_kinds, build_prompt,
    try_process_response, with_related_contradiction,
};
use delu_embed::{Embedder, STRONG_SIMILARITY, cosine};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::app::{AppPolicy, SignalSource};
use crate::dataset::{Case, Dataset};
use crate::report::{AppSection, GateStats, Report, UsageTotals};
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
    /// Behave as the app does (the decision gate when a [`SignalSource`] is given, no automatic
    /// steelman, contradiction when an earlier note is present, the app's post-processing).
    /// `None` is the plain eval: every kind, the raw reply.
    pub app: Option<AppPolicy>,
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
            app: None,
        }
    }
}

pub(crate) fn input_for(case: &Case, config: &RunConfig, kinds: &[Kind]) -> PromptInput {
    let p = case.paragraph();
    let block = BlockText::new(p.id.as_str(), p.text.as_str());
    PromptInput {
        model: config.model.clone(),
        enabled_kinds: kinds.to_vec(),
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
///
/// Every paid call of a run charges the same budget: the reader's replies and the decision
/// gate's ([`JevSignals::with_budget`](crate::JevSignals::with_budget)). Clones share the
/// money spent, so one cap covers both.
#[derive(Clone, Debug)]
pub struct Budget {
    cap: MicroUsd,
    prices: PriceTable,
    /// Micro-dollars spent so far by every holder of a clone.
    spent: Arc<AtomicU64>,
    /// False when the reader under test costs nothing (the mock or cassettes) and only the
    /// decision gate is paid.
    reader_priced: bool,
}

impl Budget {
    /// A cap of `cap`, priced by `prices`.
    #[must_use]
    pub fn new(cap: MicroUsd, prices: PriceTable) -> Self {
        Self {
            cap,
            prices,
            spent: Arc::new(AtomicU64::new(0)),
            reader_priced: true,
        }
    }

    /// A cap of `cap` for a run whose reader is free (the mock, or cassettes) while the decision
    /// gate makes live calls: only the gate's calls are charged.
    ///
    /// ```
    /// use delu_ai::MicroUsd;
    /// use delu_evals::Budget;
    ///
    /// let b = Budget::decision_only(MicroUsd(10));
    /// b.charge(MicroUsd(10));
    /// assert!(b.reached());
    /// ```
    #[must_use]
    pub fn decision_only(cap: MicroUsd) -> Self {
        Self {
            reader_priced: false,
            ..Self::new(cap, PriceTable::bundled())
        }
    }

    /// The cap.
    #[must_use]
    pub fn cap(&self) -> MicroUsd {
        self.cap
    }

    /// What every call charged to this budget (and its clones) has cost so far.
    #[must_use]
    pub fn spent(&self) -> MicroUsd {
        MicroUsd(self.spent.load(Ordering::Relaxed))
    }

    /// True once the money spent has reached the cap: no further paid call may start.
    #[must_use]
    pub fn reached(&self) -> bool {
        self.spent() >= self.cap
    }

    /// Adds `cost` to the money spent (saturating).
    pub fn charge(&self, cost: MicroUsd) {
        let _ = self
            .spent
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |s| {
                Some(s.saturating_add(cost.0))
            });
    }

    /// What a reader reply with `usage` of `model` costs: nothing when the reader is free, the
    /// whole cap when the table has no price for it.
    pub(crate) fn reader_cost(&self, model: &str, usage: &delu_ai::Usage) -> MicroUsd {
        if self.reader_priced {
            self.prices.cost(model, usage).unwrap_or(self.cap)
        } else {
            MicroUsd(0)
        }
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
    run_with(client, dataset, config, budget, None).await
}

/// What the gate decided for one paragraph.
struct Verdict {
    /// The kinds to ask the reader for; `None` when the gate stopped the paragraph.
    plan: Option<RunPlan>,
    failed_open: bool,
    /// The gate stopped the paragraph, and a strongly related earlier note brought it back for
    /// `contradiction`.
    rescued: bool,
}

/// The app's decision for one paragraph: gate, kinds, and the plan its reply is checked against.
async fn decide(
    case: &Case,
    config: &RunConfig,
    policy: AppPolicy,
    signals: Option<&dyn SignalSource>,
    strongly_related: bool,
) -> Verdict {
    let p = case.paragraph();
    let mut rescued = false;
    let mut kinds = automatic_kinds(&config.enabled_kinds);
    let mut failed_open = false;
    if let Some(src) = signals {
        let remote = src.signals(case).await.ok();
        failed_open = remote.is_none();
        let (note, block) = (NoteId::new("eval"), BlockId::new(p.id.as_str()));
        let mut d = JevGate::default().decide(&GateInput {
            note_id: &note,
            block_id: &block,
            text: &p.text,
            reviewed_hash: None,
            enabled_kinds: &config.enabled_kinds,
            muted_kinds: &[],
            remote: remote.as_ref(),
        });
        // Local retrieval ran before the gate: a strongly related earlier note asks for
        // contradiction whatever the decision model said (it cannot see earlier notes).
        if strongly_related {
            let stopped = !d.run;
            d = with_related_contradiction(d, &config.enabled_kinds, &[]);
            rescued = stopped && d.run;
        }
        if !d.run {
            return Verdict {
                plan: None,
                failed_open,
                rescued,
            };
        }
        kinds = automatic_kinds(&d.kinds);
    }
    if kinds.is_empty() {
        return Verdict {
            plan: None,
            failed_open,
            rescued,
        };
    }
    let mut plan = RunPlan {
        run_id: 0,
        note_id: NoteId::new("eval"),
        blocks: vec![BlockText::new(p.id.as_str(), p.text.as_str())],
        manual: false,
        kinds,
        max_per_run: config.max_per_run,
        max_per_block: policy.cap_per_block,
        min_confidence_auto: policy.min_confidence,
        min_severity_auto: policy.min_severity,
        started_at_ms: 0,
        local_limit: config.model.provider.is_local(),
        allowed: Vec::new(),
    };
    plan.request_contradiction(&config.enabled_kinds, !p.earlier.is_empty());
    Verdict {
        plan: Some(plan),
        failed_open,
        rescued,
    }
}

pub(crate) const NOTHING: &str = r#"{"annotations":[],"nothing_to_flag":true}"#;

pub(crate) fn wire(v: &ValidatedAnnotation) -> AiAnnotation {
    AiAnnotation {
        block_id: v.block_id.clone(),
        quote: v.quote.clone(),
        kind: v.kind,
        fallacy_name: v.fallacy_name,
        severity: v.severity,
        confidence: v.confidence,
        title: v.title.clone(),
        body: v.body.clone(),
        question_for_author: v.question_for_author.clone(),
        sources: v.sources.clone(),
    }
}

/// The reply as the app would show it: validated, capped, filtered by confidence and severity.
/// A reply that cannot be read stays as it is, so it still counts as unreadable.
fn app_view(case: &Case, plan: &RunPlan, raw: &str) -> String {
    let p = case.paragraph();
    let blocks = [BlockText::new(p.id.as_str(), p.text.as_str())];
    let earlier: Vec<EarlierBlock> = p
        .earlier
        .iter()
        .map(|e| EarlierBlock::new(e.note_id.as_str(), e.block_id.as_str(), e.text.as_str()))
        .collect();
    match try_process_response(plan, raw, &blocks, &earlier, &Feedback::default(), 0) {
        Ok(v) => serde_json::to_string(&CritiqueResponse {
            nothing_to_flag: v.is_empty(),
            annotations: v.iter().map(wire).collect(),
        })
        .unwrap_or_else(|_| raw.to_owned()),
        Err(_) => raw.to_owned(),
    }
}

/// Like [`run_budgeted`], and when `config.app` is set it behaves as the app does: `signals`
/// feeds the decision gate (none means every paragraph passes, as when the gate fails open),
/// only the kinds the gate asked for are sent, and the reply goes through the app's own
/// post-processing before it is scored. The report then carries an [`AppSection`].
pub async fn run_with<C: LlmClient + ?Sized>(
    client: &C,
    dataset: &Dataset,
    config: &RunConfig,
    budget: Option<&Budget>,
    signals: Option<&dyn SignalSource>,
) -> Run {
    run_with_related(client, dataset, config, budget, signals, None).await
}

/// Like [`run_with`], and with `related` set the app's local retrieval runs before the gate: a
/// paragraph whose text is at least [`STRONG_SIMILARITY`] close to an earlier note of the
/// dataset asks for `contradiction` whatever the decision model said. The earlier notes are the
/// ones the cases carry, embedded once. `None` leaves the gate as it was.
pub async fn run_with_related<C: LlmClient + ?Sized>(
    client: &C,
    dataset: &Dataset,
    config: &RunConfig,
    budget: Option<&Budget>,
    signals: Option<&dyn SignalSource>,
    related: Option<&dyn Embedder>,
) -> Run {
    let pool: Vec<Vec<f32>> = related.map_or_else(Vec::new, |e| {
        dataset
            .cases()
            .iter()
            .flat_map(|c| c.paragraph().earlier.iter().map(|n| e.embed(&n.text)))
            .collect()
    });
    let mut gate_stats = GateStats::default();
    let mut scores = Vec::with_capacity(dataset.len());
    let mut usage = UsageTotals::default();
    let mut spent = MicroUsd(0);
    let mut skipped = 0;
    for (i, case) in dataset.cases().iter().enumerate() {
        if budget.is_some_and(Budget::reached) {
            skipped = dataset.len() - i;
            break;
        }
        let mut plan = None;
        if let Some(policy) = config.app {
            let strong = related.is_some_and(|e| {
                let q = e.embed(&case.paragraph().text);
                pool.iter().any(|n| cosine(&q, n) >= STRONG_SIMILARITY)
            });
            let v = decide(case, config, policy, signals, strong).await;
            let cat = gate_stats
                .by_category
                .entry(case.paragraph().category)
                .or_default();
            cat.total += 1;
            gate_stats.failed_open += usize::from(v.failed_open);
            gate_stats.related_rescued += usize::from(v.rescued);
            let Some(p) = v.plan else {
                scores.push(score_case(case, Some(NOTHING), None));
                continue;
            };
            cat.passed += 1;
            gate_stats.contradiction_requested += usize::from(
                case.paragraph().category == crate::dataset::Category::Contradiction
                    && p.kinds.contains(&Kind::Contradiction),
            );
            plan = Some(p);
        }
        let kinds = plan.as_ref().map_or(&config.enabled_kinds, |p| &p.kinds);
        let request = build_prompt(&input_for(case, config, kinds));
        match client.complete(request).await {
            Ok(reply) => {
                if let Some(b) = budget {
                    let cost = b.reader_cost(&config.model.model, &reply.usage);
                    b.charge(cost);
                    spent = MicroUsd(spent.0.saturating_add(cost.0));
                }
                usage.add(reply.usage);
                let text = plan
                    .as_ref()
                    .map_or_else(|| reply.text.clone(), |p| app_view(case, p, &reply.text));
                scores.push(score_case(case, Some(&text), None));
            }
            Err(e) => scores.push(score_case(case, None, Some(e.to_string()))),
        }
    }
    let ran = scores.len();
    let app = config.app.map(|_| {
        let gate = signals.map(|_| gate_stats);
        AppSection::from_cases(&scores, gate)
    });
    let report = if skipped == 0 {
        Report::new(config.model.to_string(), dataset, scores, usage)
    } else {
        Report::new(config.model.to_string(), &dataset.first(ran), scores, usage)
    };
    let report = match app {
        Some(a) => report.with_app(a),
        None => report,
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
            provider: ProviderKind::Anthropic,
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
        assert_eq!(r.model, "anthropic/mock");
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
        let req = build_prompt(&input_for(
            &d.cases()[0],
            &config(),
            &config().enabled_kinds,
        ));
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

    struct Fixed(fn(&Case) -> Result<delu_ai::RemoteSignals, String>);

    impl SignalSource for Fixed {
        fn signals<'a>(
            &'a self,
            case: &'a Case,
        ) -> delu_ai::LlmFuture<'a, Result<delu_ai::RemoteSignals, String>> {
            Box::pin(async move { (self.0)(case) })
        }
    }

    fn app_config() -> RunConfig {
        let mut c = config();
        c.app = Some(AppPolicy::default());
        c.max_per_block = 1;
        c
    }

    #[test]
    fn the_gate_stops_paragraphs_and_the_report_says_how_many_passed() {
        let d = Dataset::from_jsonl(P, L).unwrap();
        let src = Fixed(|c| {
            let hot = c.paragraph().category == crate::Category::Planted;
            Ok(delu_ai::RemoteSignals {
                claim: if hot { 0.9 } else { 0.1 },
                overgeneralisation: if hot { 0.9 } else { 0.0 },
                ..delu_ai::RemoteSignals::default()
            })
        });
        let client = MockLlm::new();
        let out = block_on(run_with(&client, &d, &app_config(), None, Some(&src)));
        let gate = out
            .report
            .app
            .as_ref()
            .and_then(|a| a.gate.as_ref())
            .unwrap();
        assert_eq!(gate.by_category[&crate::Category::Planted].passed, 1);
        assert_eq!(gate.by_category[&crate::Category::Clean].passed, 0);
        assert_eq!(
            client.calls(),
            1,
            "a stopped paragraph costs no reader call"
        );
        assert_eq!(out.report.headline.recall, Some(1.0));
        assert_eq!(out.report.headline.clean_false_alarm_rate, Some(0.0));
        assert!(!out.report.app.as_ref().unwrap().by_severity.is_empty());
    }

    #[test]
    fn a_failed_decision_lets_the_paragraph_through() {
        let d = Dataset::from_jsonl(P, L).unwrap();
        let src = Fixed(|_| Err("timeout".to_owned()));
        let client = MockLlm::new();
        let out = block_on(run_with(&client, &d, &app_config(), None, Some(&src)));
        let gate = out.report.app.unwrap().gate.unwrap();
        assert_eq!((gate.failed_open, client.calls()), (2, 2));
    }

    #[test]
    fn the_app_asks_for_contradiction_when_there_is_an_earlier_note_and_never_for_steelman() {
        let p = r#"{"id":"x","category":"contradiction","split":"dev","text":"We ship in May, and nobody could ever object to that plan at all.","earlier":[{"note_id":"n1","block_id":"e1","text":"We ship in June."}]}"#;
        let l = r#"{"id":"x","expected":[{"kind":"contradiction","quote":"ship in May","source_quote":"ship in June"}]}"#;
        let d = Dataset::from_jsonl(p, l).unwrap();
        let src = Fixed(|_| {
            Ok(delu_ai::RemoteSignals {
                claim: 0.9,
                opposing_view: 0.9,
                ..delu_ai::RemoteSignals::default()
            })
        });
        let out = block_on(run_with(
            &MockLlm::new(),
            &d,
            &app_config(),
            None,
            Some(&src),
        ));
        let gate = out.report.app.unwrap().gate.unwrap();
        assert_eq!(gate.contradiction_requested, 1);
        let v = block_on(decide(
            &d.cases()[0],
            &app_config(),
            AppPolicy::default(),
            Some(&src),
            false,
        ));
        let kinds = v.plan.unwrap().kinds;
        assert!(kinds.contains(&Kind::Contradiction) && !kinds.contains(&Kind::Steelman));
    }

    #[test]
    fn a_related_earlier_note_sends_a_stopped_paragraph_on_for_contradiction() {
        let p = r#"{"id":"x","category":"contradiction","split":"dev","text":"Remote teams ship slower than office teams, and our numbers show it clearly.","earlier":[{"note_id":"n1","block_id":"e1","text":"Remote teams ship slower than office teams, and our numbers show it clearly."}]}"#;
        let l = r#"{"id":"x","expected":[{"kind":"contradiction","quote":"ship slower","source_quote":"ship slower"}]}"#;
        let d = Dataset::from_jsonl(p, l).unwrap();
        let calm = Fixed(|_| Ok(delu_ai::RemoteSignals::default()));
        let client = MockLlm::new();
        let off = block_on(run_with(&client, &d, &app_config(), None, Some(&calm)));
        assert_eq!(
            (
                client.calls(),
                off.report.app.unwrap().gate.unwrap().related_rescued
            ),
            (0, 0)
        );
        let embedder = delu_embed::HashingEmbedder::new(128);
        let out = block_on(run_with_related(
            &client,
            &d,
            &app_config(),
            None,
            Some(&calm),
            Some(&embedder),
        ));
        let gate = out.report.app.unwrap().gate.unwrap();
        assert_eq!((gate.related_rescued, gate.contradiction_requested), (1, 1));
        assert_eq!(client.calls(), 1);
    }
}
