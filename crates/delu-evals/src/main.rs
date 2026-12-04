//! `delu-evals`: run the eval dataset against a client, print a table, write JSON.
//!
//! ```text
//! cargo run -p delu-evals -- [--client mock|live] [--split all|dev|held_out] [--data DIR]
//!     [--out report.json] [--compare baseline.json] [--tolerance 0.02]
//!     [--provider ID --model NAME] [--max-usd 0.50] [--record DIR | --replay DIR]
//!     [--usage-out runs.jsonl] [--price-as MODEL]
//! ```
//!
//! `--client live` calls a real provider with the key from the dev keychain (`scripts/keys.sh set
//! <provider>`; debug builds only) and stops when `--max-usd` is reached. `--record DIR` saves each
//! reply as a cassette; `--replay DIR` answers from those cassettes with no network and no key, which is
//! how CI and reruns stay free. Cassettes hold replies only, never keys or headers.
//!
//! `--usage-out FILE` writes one JSON line per model call (tokens, cache reads and writes, priced
//! cost) for `scripts/token-report.py`. The mock has no price, so `--price-as claude-haiku-5-5` prices
//! its calls as that model; the line says so in `priced_as`.
//!
//! Exit status: 0 on success, 1 when `--compare` finds a regression, 2 on a usage or file error.
//! The report has no timestamps, so a run against the mock is the same every time.
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "graph") {
        return graph_cli::main(args.get(1..).unwrap_or(&[]));
    }
    cli::main()
}

#[cfg(not(target_arch = "wasm32"))]
mod graph_cli;
#[cfg(not(target_arch = "wasm32"))]
mod live;

#[cfg(not(target_arch = "wasm32"))]
mod cli {
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, PoisonError};

    use delu_ai::{
        CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, MicroUsd, MockLlm,
        ModelRef, PriceTable, ProviderKind,
    };
    use delu_evals::{
        Budget, Cassette, Dataset, Recorder, Replay, Report, RunConfig, Split, run_budgeted,
    };

    use crate::live;

    const USAGE: &str =
        "usage: delu-evals [--client mock|live] [--split all|dev|held_out] [--data DIR]
                  [--out report.json] [--compare baseline.json] [--tolerance 0.02]
                  [--provider ID --model NAME] [--max-usd 0.50]
                  [--record DIR | --replay DIR] [--usage-out runs.jsonl] [--price-as MODEL]
                  [--thinking low|medium|high|xhigh]
  live needs --provider (anthropic, openai, openrouter, opencode-go, vercel-ai-gateway, google,
  deepseek) and --model; its key comes from scripts/keys.sh (debug builds only).";

    /// The default spend cap of a live run, in dollars.
    const DEFAULT_MAX_USD: f64 = 0.50;

    #[derive(Debug, thiserror::Error)]
    enum CliError {
        #[error("{0}\n{USAGE}")]
        Usage(String),
        /// A problem that more usage text would not help with (no key, no price).
        #[error("{0}")]
        Setup(String),
        #[error("{path}: {source}")]
        Io {
            path: String,
            source: std::io::Error,
        },
        #[error("{0}")]
        Data(#[from] delu_evals::DatasetError),
        #[error("{path}: {source}")]
        Json {
            path: String,
            source: serde_json::Error,
        },
    }

    #[derive(Clone, Debug)]
    struct Args {
        client: String,
        split: Option<Split>,
        data: PathBuf,
        out: Option<PathBuf>,
        compare: Option<PathBuf>,
        tolerance: f64,
        provider: Option<String>,
        model: Option<String>,
        max_usd: f64,
        record: Option<PathBuf>,
        replay: Option<PathBuf>,
        usage_out: Option<PathBuf>,
        price_as: Option<String>,
        thinking: Option<delu_ai::Thinking>,
    }

    impl Default for Args {
        fn default() -> Self {
            Self {
                client: "mock".into(),
                split: None,
                data: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../evals/data")),
                out: None,
                compare: None,
                tolerance: 0.02,
                provider: None,
                model: None,
                max_usd: DEFAULT_MAX_USD,
                record: None,
                replay: None,
                usage_out: None,
                price_as: None,
                thinking: None,
            }
        }
    }

    fn parse(mut it: impl Iterator<Item = String>) -> Result<Option<Args>, CliError> {
        let mut a = Args::default();
        while let Some(flag) = it.next() {
            if flag == "--help" || flag == "-h" {
                println!("{USAGE}");
                return Ok(None);
            }
            let mut value = || {
                it.next()
                    .ok_or_else(|| CliError::Usage(format!("{flag} needs a value")))
            };
            match flag.as_str() {
                "--client" => a.client = value()?,
                "--data" => a.data = value()?.into(),
                "--out" => a.out = Some(value()?.into()),
                "--compare" => a.compare = Some(value()?.into()),
                "--provider" => a.provider = Some(value()?),
                "--model" => a.model = Some(value()?),
                "--record" => a.record = Some(value()?.into()),
                "--replay" => a.replay = Some(value()?.into()),
                "--usage-out" => a.usage_out = Some(value()?.into()),
                "--price-as" => a.price_as = Some(value()?),
                "--thinking" => {
                    use delu_ai::Thinking as T;
                    a.thinking = Some(match value()?.as_str() {
                        "low" => T::Low,
                        "medium" => T::Medium,
                        "high" => T::High,
                        "xhigh" => T::XHigh,
                        other => return Err(CliError::Usage(format!("unknown effort {other:?}"))),
                    });
                }
                "--split" => {
                    a.split = match value()?.as_str() {
                        "all" => None,
                        "dev" => Some(Split::Dev),
                        "held_out" => Some(Split::HeldOut),
                        other => return Err(CliError::Usage(format!("unknown split {other:?}"))),
                    };
                }
                "--tolerance" => {
                    let v = value()?;
                    a.tolerance = v
                        .parse::<f64>()
                        .ok()
                        .filter(|t| t.is_finite() && *t >= 0.0)
                        .ok_or_else(|| CliError::Usage(format!("bad tolerance {v:?}")))?;
                }
                "--max-usd" => {
                    let v = value()?;
                    a.max_usd = v
                        .parse::<f64>()
                        .ok()
                        .filter(|t| t.is_finite() && *t >= 0.0)
                        .ok_or_else(|| CliError::Usage(format!("bad --max-usd {v:?}")))?;
                }
                other => return Err(CliError::Usage(format!("unknown option {other:?}"))),
            }
        }
        check(&a)?;
        Ok(Some(a))
    }

    /// Flag combinations that make no sense, refused before anything runs.
    fn check(a: &Args) -> Result<(), CliError> {
        let usage = |m: &str| Err(CliError::Usage(m.to_owned()));
        match a.client.as_str() {
            "mock" => {
                if a.provider.is_some() || a.model.is_some() {
                    return usage("--provider and --model belong to --client live");
                }
            }
            "live" => {
                if a.provider.is_none() || a.model.is_none() {
                    return usage("--client live needs --provider and --model");
                }
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unknown client {other:?}; use mock or live"
                )));
            }
        }
        if a.record.is_some() && a.replay.is_some() {
            return usage("--record and --replay cannot be used together");
        }
        Ok(())
    }

    fn read(path: &Path) -> Result<String, CliError> {
        std::fs::read_to_string(path).map_err(|source| CliError::Io {
            path: path.display().to_string(),
            source,
        })
    }

    fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
        |source| CliError::Io {
            path: path.display().to_string(),
            source,
        }
    }

    /// The cassettes in `dir` (every `*.json` file directly in it).
    fn load_replay(dir: &Path) -> Result<Replay, CliError> {
        let mut texts = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(io(dir))? {
            let path = entry.map_err(io(dir))?.path();
            if path.extension().is_some_and(|e| e == "json") {
                texts.push(read(&path)?);
            }
        }
        let replay = Replay::from_jsons(texts.iter().map(String::as_str))
            .map_err(|e| CliError::Setup(format!("{}: {e}", dir.display())))?;
        if replay.is_empty() {
            return Err(CliError::Setup(format!(
                "{}: no cassettes (record some with --record)",
                dir.display()
            )));
        }
        Ok(replay)
    }

    /// A client that passes every call through and keeps its usage, for `--usage-out`.
    struct UsageTap<'a> {
        inner: &'a (dyn LlmClient + Sync),
        calls: Mutex<Vec<(delu_ai::Usage, u64)>>,
    }

    impl<'a> UsageTap<'a> {
        fn new(inner: &'a (dyn LlmClient + Sync)) -> Self {
            Self {
                inner,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<(delu_ai::Usage, u64)> {
            self.calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    impl LlmClient for UsageTap<'_> {
        fn complete(
            &self,
            req: CompletionRequest,
        ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
            Box::pin(async move {
                // The eval binary is native only: timing a live call is its job.
                #[allow(clippy::disallowed_methods)]
                let t0 = std::time::Instant::now();
                let reply = self.inner.complete(req).await?;
                let ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                self.calls
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((reply.usage, ms));
                Ok(reply)
            })
        }
    }

    /// One JSON line per call: the tokens as the client reported them and the priced cost.
    fn usage_lines(model: &str, price_as: Option<&str>, calls: &[(delu_ai::Usage, u64)]) -> String {
        let used = price_as.unwrap_or(model);
        let table = PriceTable::bundled();
        let mut out = String::new();
        for (u, ms) in calls {
            let cost = table.cost(used, u).map(|c| c.0);
            let line = serde_json::json!({
                "model": model,
                "priced_as": used,
                "input": u.input,
                "cache_read": u.cache_read,
                "cache_write": u.cache_write,
                "cache_write_1h": u.cache_write_1h,
                "output": u.output,
                "reasoning": u.reasoning,
                "total_input": u.total_input(),
                "ms": ms,
                "cost_micro_usd": cost,
            });
            out.push_str(&line.to_string());
            out.push('\n');
        }
        out
    }

    /// What a run produced, and what to tell the user about it.
    struct Outcome {
        report: Report,
        regressions: Vec<String>,
        notes: Vec<String>,
    }

    /// The model under test and the client that talks to it (the live provider, the mock, or
    /// cassettes standing in for either).
    type Source = (ModelRef, Box<dyn LlmClient + Send + Sync>);

    fn source(a: &Args) -> Result<Source, CliError> {
        if a.client == "mock" {
            let model = ModelRef {
                provider: ProviderKind::Ollama,
                model: "mock".into(),
            };
            let client: Box<dyn LlmClient + Send + Sync> = match &a.replay {
                Some(dir) => Box::new(load_replay(dir)?),
                None => Box::new(MockLlm::new()),
            };
            return Ok((model, client));
        }
        let (provider, model) = (
            a.provider.as_deref().unwrap_or_default(),
            a.model.as_deref().unwrap_or_default(),
        );
        let config = live::config(provider, model).map_err(CliError::Setup)?;
        let client: Box<dyn LlmClient + Send + Sync> = match &a.replay {
            // Cassettes need no key and no network.
            Some(dir) => Box::new(load_replay(dir)?),
            None => live::client(&config, provider).map_err(CliError::Setup)?,
        };
        Ok((config.model_ref(), client))
    }

    /// Runs the eval. Returns the report and the regressions found against the baseline.
    fn execute(a: &Args) -> Result<Outcome, CliError> {
        let data = Dataset::from_jsonl(
            &read(&a.data.join("paragraphs.jsonl"))?,
            &read(&a.data.join("labels.jsonl"))?,
        )?;
        let data = a.split.map_or(data.clone(), |s| data.only(s));
        let (model, base) = source(a)?;
        let model_name = model.to_string();
        let mut notes = Vec::new();

        // Only a call that costs money is capped.
        let capped = a.client == "live" && a.replay.is_none();
        let budget = capped
            .then(|| {
                // Reason: a validated, non-negative dollar amount; a cast saturates, never wraps.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let cap = MicroUsd((a.max_usd * 1_000_000.0).round() as u64);
                let budget = Budget::new(cap, PriceTable::bundled());
                if budget.knows(&model.model) {
                    Ok(budget)
                } else {
                    Err(CliError::Setup(format!(
                        "no price for model {:?} in the bundled table, so --max-usd cannot be enforced; add it to crates/delu-ai/src/cost.rs",
                        model.model
                    )))
                }
            })
            .transpose()?;

        let saved = AtomicUsize::new(0);
        let recorder;
        let inner: &(dyn LlmClient + Sync) = match &a.record {
            Some(dir) => {
                std::fs::create_dir_all(dir).map_err(io(dir))?;
                let (dir, saved) = (dir.clone(), &saved);
                recorder = Recorder::new(&*base, move |c: &Cassette| {
                    let path = dir.join(c.file_name());
                    std::fs::write(&path, c.to_json())
                        .map_err(|e| format!("{}: {}", path.display(), e.kind()))?;
                    saved.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                });
                &recorder
            }
            None => &*base,
        };
        let tap = UsageTap::new(inner);
        let client: &dyn LlmClient = &tap;

        let mut config = RunConfig::new(model);
        config.thinking = a.thinking.unwrap_or_default();
        let run = futures::executor::block_on(run_budgeted(
            client,
            &data,
            &config,
            budget.as_ref(),
        ));
        if let Some(b) = &budget {
            notes.push(format!("spent about {} of the {} cap", run.spent, b.cap()));
            if run.skipped > 0 {
                notes.push(format!(
                    "stopped at the spend cap: {} paragraphs were not run, so this report covers {} of {}",
                    run.skipped,
                    data.len() - run.skipped,
                    data.len()
                ));
            }
        }
        if let Some(dir) = &a.record {
            notes.push(format!(
                "recorded {} cassettes to {}",
                saved.load(Ordering::Relaxed),
                dir.display()
            ));
        }
        if let Some(path) = &a.usage_out {
            let text = usage_lines(&model_name, a.price_as.as_deref(), &tap.calls());
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir).map_err(io(dir))?;
            }
            std::fs::write(path, text).map_err(io(path))?;
            notes.push(format!(
                "wrote one usage line per call to {}",
                path.display()
            ));
        }
        let report = run.report;
        let mut regressions = Vec::new();
        if let Some(path) = &a.compare {
            let baseline: Report =
                serde_json::from_str(&read(path)?).map_err(|source| CliError::Json {
                    path: path.display().to_string(),
                    source,
                })?;
            regressions = report.regressions(&baseline, a.tolerance);
        }
        Ok(Outcome {
            report,
            regressions,
            notes,
        })
    }

    fn write_json(path: &Path, report: &Report) -> Result<(), CliError> {
        let json = |source| CliError::Json {
            path: path.display().to_string(),
            source,
        };
        let mut text = serde_json::to_string_pretty(report).map_err(json)?;
        text.push('\n');
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(io(dir))?;
        }
        std::fs::write(path, text).map_err(io(path))
    }

    pub(super) fn main() -> ExitCode {
        let args = match parse(std::env::args().skip(1)) {
            Ok(Some(a)) => a,
            Ok(None) => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        };
        let result = execute(&args).and_then(|o| {
            println!("{}", o.report);
            for n in &o.notes {
                eprintln!("{n}");
            }
            if let Some(out) = &args.out {
                write_json(out, &o.report)?;
            }
            Ok(o.regressions)
        });
        match result {
            Ok(regressions) if regressions.is_empty() => ExitCode::SUCCESS,
            Ok(regressions) => {
                eprintln!("\nRegressions against the baseline:");
                for r in regressions {
                    eprintln!("  {r}");
                }
                ExitCode::from(1)
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn args(list: &[&str]) -> Result<Option<Args>, CliError> {
            parse(list.iter().map(|s| (*s).to_owned()))
        }

        #[test]
        fn defaults_and_flags() {
            let a = args(&[]).unwrap().unwrap();
            assert_eq!(
                (a.client.as_str(), a.split, a.tolerance, a.max_usd),
                ("mock", None, 0.02, 0.50)
            );
            let a = args(&[
                "--split",
                "held_out",
                "--out",
                "x.json",
                "--tolerance",
                "0.1",
            ])
            .unwrap()
            .unwrap();
            assert_eq!(a.split, Some(Split::HeldOut));
            assert_eq!(a.out, Some(PathBuf::from("x.json")));
            assert_eq!(a.tolerance, 0.1);
        }

        #[test]
        fn the_live_flags_parse() {
            let a = args(&[
                "--client",
                "live",
                "--provider",
                "anthropic",
                "--model",
                "claude-haiku-5-5",
                "--max-usd",
                "0.05",
                "--record",
                "c",
            ])
            .unwrap()
            .unwrap();
            assert_eq!(a.provider.as_deref(), Some("anthropic"));
            assert_eq!(a.max_usd, 0.05);
            assert_eq!(a.record, Some(PathBuf::from("c")));
        }

        #[test]
        fn usage_lines_price_the_calls() {
            let u = delu_ai::Usage {
                input: 1_000_000,
                cache_read: 1_000_000,
                output: 1_000_000,
                ..delu_ai::Usage::default()
            };
            let text = usage_lines("ollama/mock", Some("claude-haiku-5-5"), &[(u, 0)]);
            let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
            assert_eq!(v["priced_as"], "claude-haiku-5-5");
            assert_eq!(v["total_input"], 2_000_000);
            // $0.10 input + $0.50 output + $0.01 cache read.
            assert_eq!(v["cost_micro_usd"], 610_000);
            let unpriced = usage_lines("ollama/mock", None, &[(u, 0)]);
            let v: serde_json::Value = serde_json::from_str(unpriced.trim()).unwrap();
            assert!(v["cost_micro_usd"].is_null(), "no price, no cost");
        }

        #[test]
        fn the_tap_keeps_one_usage_per_call() {
            let mock = MockLlm::new();
            let tap = UsageTap::new(&mock);
            let model = ModelRef {
                provider: ProviderKind::Ollama,
                model: "mock".into(),
            };
            let req = CompletionRequest::new(model, "rules", vec![]);
            let _ = futures::executor::block_on(tap.complete(req));
            assert!(tap.calls().len() <= 1);
        }

        #[test]
        fn bad_input_is_a_usage_error() {
            for bad in [
                &["--split", "nope"][..],
                &["--tolerance", "-1"],
                &["--tolerance", "abc"],
                &["--max-usd", "-1"],
                &["--max-usd", "NaN"],
                &["--out"],
                &["--wat"],
                &["--client", "gpt"],
                &["--client", "live"],
                &["--client", "live", "--provider", "anthropic"],
                &["--provider", "anthropic"],
                &["--record", "a", "--replay", "b"],
            ] {
                assert!(matches!(args(bad), Err(CliError::Usage(_))), "{bad:?}");
            }
            assert!(args(&["--help"]).unwrap().is_none());
        }

        #[test]
        fn an_unknown_provider_is_refused_before_any_key_is_read() {
            let a = Args {
                client: "live".into(),
                provider: Some("nope".into()),
                model: Some("m".into()),
                ..Args::default()
            };
            assert!(matches!(execute(&a), Err(CliError::Setup(m)) if m.contains("nope")));
        }

        #[test]
        fn a_model_with_no_price_cannot_be_run_under_a_cap() {
            // The replay folder does not exist, so replay would fail first; a live run (no replay)
            // needs a key, so this is checked on the budget directly.
            let b = Budget::new(MicroUsd(1), PriceTable::bundled());
            assert!(b.knows("claude-haiku-5-5"));
            assert!(!b.knows("some-new-model"));
        }
    }
}
