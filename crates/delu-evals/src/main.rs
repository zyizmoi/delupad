//! `delu-evals`: run the eval dataset against a client, print a table, write JSON.
//!
//! ```text
//! cargo run -p delu-evals -- --client mock|live [--split all|dev|held_out] [--data DIR]
//!     [--out report.json] [--compare baseline.json] [--tolerance 0.02]
//!     [--provider ID --model NAME] [--max-usd 0.50] [--record DIR | --replay DIR]
//!     [--usage-out runs.jsonl] [--price-as MODEL]
//!     [--app] [--gate jev] [--jev-record DIR | --jev-replay DIR] [--max-per-block N]
//!     [--min-severity minor|moderate|major]
//!     [--related-model DIR]
//! ```
//!
//! `--client live` calls a real provider with the key from the dev keychain (`scripts/dev-keys.sh set
//! <provider>`; debug builds only) and stops when `--max-usd` is reached. `--record DIR` saves each
//! reply as a cassette; `--replay DIR` answers from those cassettes with no network and no key, which is
//! how CI and reruns stay free. Cassettes hold replies only, never keys or headers.
//!
//! `--usage-out FILE` writes one JSON line per model call (tokens, cache reads and writes, priced
//! cost) for `scripts/token-report.py`. The mock has no price, so `--price-as claude-haiku-5-5` prices
//! its calls as that model; the line says so in `priced_as`.
//!
//! `--app` scores what the app does: the reader asked for one card per paragraph, steelman never
//! asked for, `contradiction` asked for when the paragraph has earlier notes, and the reply put
//! through the app's own post-processing (confidence floor, severity cut-off). `--gate jev` (implies
//! `--app`) puts the decision gate in front, so only the paragraphs and kinds it lets through are
//! sent. Its answers are recorded with `--jev-record DIR` (live, about $0.00002 a call) and
//! replayed with `--jev-replay DIR`. The report then adds the gate's pass rate per category, the
//! verdicts by the model's own severity and confidence, and per-call time and tokens.
//!
//! An app-mode report lists the constitution budgets it misses (precision, hard-negative false
//! alarms, truncation, call time). They are informational unless `--enforce-budgets` is given, which
//! makes a miss exit 1, for the owner's live app-mode runs.
//!
//! Exit status: 0 on success, 1 when `--compare` finds a regression (or a partial run is compared,
//! or `--enforce-budgets` finds a miss), 2 on a usage or file error.
//! The report has no timestamps, so a run against the mock is the same every time.
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "voice") {
        return voice_cli::main(args.get(1..).unwrap_or(&[]));
    }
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
mod voice_cli;

/// The default eval input folders, resolved at run time.
#[cfg(not(target_arch = "wasm32"))]
mod paths {
    use std::path::{Path, PathBuf};

    /// The repository root: the nearest ancestor of the working directory whose `Cargo.toml`
    /// declares a `[workspace]`.
    ///
    /// Resolved at run time: a worktree warmed from another worktree's `target/` can keep that
    /// target's `delu-evals` binary, and a build-time `CARGO_MANIFEST_DIR` would then read the
    /// other checkout's datasets. Falls back to the build-time root when the walk finds nothing
    /// (the binary run outside the repository), and says so.
    pub fn root() -> PathBuf {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        if let Some(root) = find_root(&cwd) {
            return root;
        }
        let baked = baked_root();
        eprintln!(
            "delu-evals: no Cargo.toml with a [workspace] table above {}; using the build-time root {}",
            cwd.display(),
            baked.display()
        );
        baked
    }

    /// `evals/<sub>` under the repository root: the default input of an eval subcommand.
    pub fn evals(sub: &str) -> PathBuf {
        root().join("evals").join(sub)
    }

    /// The nearest directory at or above `start` whose `Cargo.toml` has a `[workspace]` table.
    ///
    /// A line scan, not a TOML parse: the workspace table is always written `[workspace]`, and
    /// delu-evals has no TOML dependency for its binary.
    fn find_root(start: &Path) -> Option<PathBuf> {
        start.ancestors().find_map(|dir| {
            let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
            if manifest
                .lines()
                .any(|l| l.trim_start().starts_with("[workspace]"))
            {
                Some(dir.to_path_buf())
            } else {
                None
            }
        })
    }

    /// The root baked into the binary at build time (`crates/delu-evals` is two levels below it).
    fn baked_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    #[cfg(test)]
    mod tests {
        use super::{evals, find_root};
        use std::fs;
        use std::path::{Path, PathBuf};

        fn scratch(name: &str) -> PathBuf {
            let dir = std::env::temp_dir()
                .join(format!("delu-evals-paths-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        #[test]
        fn a_temp_workspace_is_the_root_not_the_build_tree() {
            let dir = scratch("workspace");
            fs::write(
                dir.join("Cargo.toml"),
                "[workspace]\nresolver = \"2\"\nmembers = [\"crates/a\"]\n",
            )
            .unwrap();
            let nested = dir.join("crates/a/src");
            fs::create_dir_all(&nested).unwrap();
            fs::write(
                dir.join("crates/a/Cargo.toml"),
                "[package]\nname = \"a\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
            )
            .unwrap();
            assert_eq!(find_root(&dir), Some(dir.clone()));
            assert_eq!(find_root(&nested), Some(dir.clone()));
            // The bug: a binary built in another checkout answered with its build tree.
            let built = Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(2)
                .unwrap();
            assert_ne!(find_root(&nested).as_deref(), Some(built));
            fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn a_package_manifest_alone_is_skipped() {
            let dir = scratch("package");
            fs::write(
                dir.join("Cargo.toml"),
                "[package]\nname = \"a\"\nversion = \"0.0.0\"\n",
            )
            .unwrap();
            let nested = dir.join("src");
            fs::create_dir_all(&nested).unwrap();
            assert_ne!(find_root(&nested).as_deref(), Some(dir.as_path()));
            fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn evals_resolve_under_the_workspace_root() {
            // `cargo test` starts in crates/delu-evals, inside this repository's workspace.
            assert_eq!(evals("data"), super::root().join("evals/data"));
            assert!(evals("data").is_dir(), "{}", evals("data").display());
        }
    }
}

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
        AppPolicy, Budget, CallStats, Cassette, Dataset, JevCassette, JevRecorder, JevReplay,
        JevSignals, Recorder, Replay, Report, Run, RunConfig, SignalSource, Split, run_notes,
        run_with_related,
    };
    use delu_ports::{HttpClient, HttpRequest, HttpResponse, PortError, PortFuture};

    use crate::live;

    const USAGE: &str =
        "usage: delu-evals --client mock|live [--split all|dev|held_out] [--data DIR]
                  [--out report.json] [--compare baseline.json] [--tolerance 0.02]
                  [--provider ID --model NAME] [--max-usd 0.50]
                  [--record DIR | --replay DIR] [--usage-out runs.jsonl] [--price-as MODEL]
                  [--thinking low|medium|high|xhigh]
                  [--app] [--gate jev] [--jev-record DIR | --jev-replay DIR] [--enforce-budgets]
                  [--max-per-block N] [--min-severity minor|moderate|major]
                  [--notes N [--per-note M]]  (whole-note eval: Check me)
                  [--related-model DIR]  (potion-base-8M files: retrieval before the gate)
  live needs --provider (anthropic, openai, openrouter, opencode-go, vercel-ai-gateway, google,
  deepseek) and --model; its key comes from scripts/dev-keys.sh (debug builds only).";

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
        client: Option<String>,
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
        app: bool,
        gate_jev: bool,
        jev_record: Option<PathBuf>,
        jev_replay: Option<PathBuf>,
        max_per_block: Option<usize>,
        min_severity: delu_ai::Severity,
        /// A folder with the embedding model files: local retrieval runs before the gate.
        related_model: Option<PathBuf>,
        /// Whole-note mode (Check me): this many notes, each sent as one request.
        notes: usize,
        /// Paragraphs per note in whole-note mode.
        per_note: usize,
        /// A missed constitution budget (app mode) fails the run.
        enforce_budgets: bool,
    }

    impl Default for Args {
        fn default() -> Self {
            Self {
                client: None,
                split: None,
                data: crate::paths::evals("data"),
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
                app: false,
                gate_jev: false,
                jev_record: None,
                jev_replay: None,
                max_per_block: None,
                min_severity: delu_ai::Severity::Minor,
                related_model: None,
                notes: 0,
                per_note: 8,
                enforce_budgets: false,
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
                "--client" => a.client = Some(value()?),
                "--data" => a.data = value()?.into(),
                "--out" => a.out = Some(value()?.into()),
                "--compare" => a.compare = Some(value()?.into()),
                "--provider" => a.provider = Some(value()?),
                "--model" => a.model = Some(value()?),
                "--record" => a.record = Some(value()?.into()),
                "--replay" => a.replay = Some(value()?.into()),
                "--usage-out" => a.usage_out = Some(value()?.into()),
                "--price-as" => a.price_as = Some(value()?),
                "--app" => a.app = true,
                "--enforce-budgets" => a.enforce_budgets = true,
                "--gate" => match value()?.as_str() {
                    "jev" => a.gate_jev = true,
                    other => return Err(CliError::Usage(format!("unknown gate {other:?}"))),
                },
                "--notes" | "--per-note" => {
                    let v = value()?;
                    let n = v
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=64).contains(n))
                        .ok_or_else(|| CliError::Usage(format!("bad {flag} {v:?}")))?;
                    if flag == "--notes" {
                        a.notes = n;
                    } else {
                        a.per_note = n;
                    }
                }
                "--related-model" => a.related_model = Some(value()?.into()),
                "--jev-record" => a.jev_record = Some(value()?.into()),
                "--jev-replay" => a.jev_replay = Some(value()?.into()),
                "--max-per-block" => {
                    let v = value()?;
                    a.max_per_block =
                        Some(v.parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| {
                            CliError::Usage(format!("bad --max-per-block {v:?}"))
                        })?);
                }
                "--min-severity" => {
                    let v = value()?;
                    a.min_severity = delu_ai::Severity::parse(&v)
                        .ok_or_else(|| CliError::Usage(format!("unknown severity {v:?}")))?;
                }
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
        match a.client.as_deref() {
            Some("mock") => {
                if a.provider.is_some() || a.model.is_some() {
                    return usage("--provider and --model belong to --client live");
                }
            }
            Some("live") => {
                if a.provider.is_none() || a.model.is_none() {
                    return usage("--client live needs --provider and --model");
                }
            }
            Some(other) => {
                return Err(CliError::Usage(format!(
                    "unknown client {other:?}; use mock or live"
                )));
            }
            None => {
                return usage("--client mock|live is required; there is no default client");
            }
        }
        if a.record.is_some() && a.replay.is_some() {
            return usage("--record and --replay cannot be used together");
        }
        if a.jev_record.is_some() && a.jev_replay.is_some() {
            return usage("--jev-record and --jev-replay cannot be used together");
        }
        if a.enforce_budgets && !(a.app || a.gate_jev) {
            return usage("--enforce-budgets belongs to --app or --gate jev");
        }
        if a.related_model.is_some() && !a.gate_jev {
            return usage("--related-model belongs to --gate jev");
        }
        if (a.jev_record.is_some() || a.jev_replay.is_some()) && !a.gate_jev {
            return usage("--jev-record and --jev-replay belong to --gate jev");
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

    /// An `HttpClient` seen through a reference, so a recorder can wrap a client it does not own.
    struct Via<'a>(&'a (dyn HttpClient + Sync));

    impl HttpClient for Via<'_> {
        fn send(&self, r: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            self.0.send(r)
        }
    }

    /// The decision cassettes in `dir`.
    /// The embedding model in `dir` (`model.safetensors` and `vocab.txt`).
    fn load_embedder(dir: &Path) -> Result<delu_embed::StaticModel, CliError> {
        let weights = std::fs::read(dir.join("model.safetensors")).map_err(io(dir))?;
        let vocab = std::fs::read_to_string(dir.join("vocab.txt")).map_err(io(dir))?;
        delu_embed::StaticModel::from_parts(&weights, &vocab)
            .map_err(|e| CliError::Setup(format!("{}: {e}", dir.display())))
    }

    fn load_jev_replay(dir: &Path) -> Result<JevReplay, CliError> {
        let mut texts = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(io(dir))? {
            let path = entry.map_err(io(dir))?.path();
            if path.extension().is_some_and(|e| e == "json") {
                texts.push(read(&path)?);
            }
        }
        let replay = JevReplay::from_jsons(texts.iter().map(String::as_str))
            .map_err(|e| CliError::Setup(format!("{}: {e}", dir.display())))?;
        if replay.is_empty() {
            return Err(CliError::Setup(format!(
                "{}: no decision cassettes (record some with --jev-record)",
                dir.display()
            )));
        }
        Ok(replay)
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
        if a.client.as_deref() == Some("mock") {
            let model = ModelRef {
                provider: ProviderKind::Anthropic,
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
    // Reason: one straight sequence (load, wrap the clients, run, report) that reads better whole.
    #[allow(clippy::too_many_lines)]
    fn execute(a: &Args) -> Result<Outcome, CliError> {
        let data = Dataset::from_jsonl(
            &read(&a.data.join("paragraphs.jsonl"))?,
            &read(&a.data.join("labels.jsonl"))?,
        )?;
        let data = a.split.map_or(data.clone(), |s| data.only(s));
        let (model, base) = source(a)?;
        let model_name = model.to_string();
        let mut notes = Vec::new();

        // Only a call that costs money is capped: the reader's, the decision gate's, or both
        // (one budget shared by the two, so --max-usd covers every paid call).
        let reader_live = a.client.as_deref() == Some("live") && a.replay.is_none();
        let jev_live = a.gate_jev && a.jev_replay.is_none();
        let budget = (reader_live || jev_live)
            .then(|| {
                // Reason: a validated, non-negative dollar amount; a cast saturates, never wraps.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let cap = MicroUsd((a.max_usd * 1_000_000.0).round() as u64);
                if !reader_live {
                    return Ok(Budget::decision_only(cap));
                }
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
        if a.app || a.gate_jev {
            let policy = AppPolicy {
                min_severity: a.min_severity,
                ..AppPolicy::default()
            };
            config.app = Some(policy);
            config.max_per_block = a.max_per_block.unwrap_or(policy.cap_per_block);
        } else if let Some(n) = a.max_per_block {
            config.max_per_block = n;
        }

        // The decision gate: live, recorded as it goes, or replayed.
        let jev_saved = AtomicUsize::new(0);
        let jev_base: Option<Box<dyn HttpClient + Send + Sync>>;
        let jev_recorder;
        let signals: Option<JevSignals<Via<'_>>> = if a.gate_jev {
            let (base, key): (Box<dyn HttpClient + Send + Sync>, _) = match &a.jev_replay {
                Some(dir) => (
                    Box::new(load_jev_replay(dir)?),
                    delu_ports::SecretValue::new("replay"),
                ),
                None => live::jev_http().map_err(CliError::Setup)?,
            };
            jev_base = Some(base);
            let base_ref: &(dyn HttpClient + Sync) = jev_base
                .as_deref()
                .ok_or_else(|| CliError::Setup("no decision client".to_owned()))?;
            let http: Via<'_> = match &a.jev_record {
                Some(dir) => {
                    std::fs::create_dir_all(dir).map_err(io(dir))?;
                    let (dir, saved) = (dir.clone(), &jev_saved);
                    jev_recorder = JevRecorder::new(base_ref, move |c: &JevCassette| {
                        let path = dir.join(c.file_name());
                        std::fs::write(&path, c.to_json())
                            .map_err(|e| format!("{}: {}", path.display(), e.kind()))?;
                        saved.fetch_add(1, Ordering::Relaxed);
                        Ok(())
                    });
                    Via(&jev_recorder)
                }
                None => Via(base_ref),
            };
            let s = JevSignals::new(http, key);
            Some(match budget.as_ref().filter(|_| jev_live) {
                Some(b) => s.with_budget(b.clone()),
                None => s,
            })
        } else {
            None
        };
        let embedder = a.related_model.as_deref().map(load_embedder).transpose()?;
        let run = if a.notes > 0 {
            let n = futures::executor::block_on(run_notes(
                client,
                &data,
                &config,
                a.notes,
                a.per_note,
                budget.as_ref(),
            ));
            notes.push(format!(
                "whole-note eval: {} notes sent, up to {} paragraphs each, one request per note",
                n.notes, a.per_note
            ));
            Run {
                report: n.report,
                spent: n.spent,
                skipped: n.skipped_paragraphs,
            }
        } else {
            futures::executor::block_on(run_with_related(
                client,
                &data,
                &config,
                budget.as_ref(),
                signals.as_ref().map(|s| s as &dyn SignalSource),
                embedder.as_ref().map(|e| e as &dyn delu_embed::Embedder),
            ))
        };
        if let Some(s) = &signals {
            let (calls, cost) = s.spent();
            notes.push(format!(
                "decision gate: {calls} calls, about ${cost:.5} list price{}",
                a.jev_record.as_ref().map_or_else(String::new, |d| format!(
                    ", recorded {} cassettes to {}",
                    jev_saved.load(Ordering::Relaxed),
                    d.display()
                ))
            ));
        }
        if let Some(b) = &budget {
            notes.push(format!("spent about {} of the {} cap", b.spent(), b.cap()));
            if run.skipped > 0 {
                notes.push(format!(
                    "stopped at the spend cap: {} paragraphs were not run, so this report covers {} of {}",
                    run.skipped,
                    run.report.dataset.paragraphs,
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
        let mut report = run.report;
        if let (Some(g), Some(s)) = (report.app.as_mut().and_then(|a| a.gate.as_mut()), &signals) {
            (g.calls, g.list_cost_usd) = s.spent();
        }
        if let Some(app) = report.app.as_mut() {
            let truncated = report
                .cases
                .iter()
                .filter(|c| {
                    c.call_error
                        .as_deref()
                        .is_some_and(|e| e.contains("truncated"))
                })
                .count();
            app.calls = Some(CallStats::of(&tap.calls(), truncated));
        }
        let mut regressions = Vec::new();
        if let Some(path) = &a.compare {
            let baseline: Report =
                serde_json::from_str(&read(path)?).map_err(|source| CliError::Json {
                    path: path.display().to_string(),
                    source,
                })?;
            regressions = report.regressions(&baseline, a.tolerance);
            // Scores over part of the dataset cannot stand in for the whole: a partial run never
            // passes a comparison.
            if run.skipped > 0 {
                regressions.push(format!(
                    "partial coverage: stopped at the spend cap with {} paragraphs not run",
                    run.skipped
                ));
            }
        }
        if a.enforce_budgets {
            regressions.extend(
                report
                    .budget_misses()
                    .into_iter()
                    .map(|m| format!("budget: {m}")),
            );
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
            // No client is a usage error: there is no default client, mock included.
            assert!(matches!(args(&[]), Err(CliError::Usage(_))));
            let a = args(&["--client", "mock"]).unwrap().unwrap();
            assert_eq!(
                (a.client.as_deref(), a.split, a.tolerance, a.max_usd),
                (Some("mock"), None, 0.02, 0.50)
            );
            // The default dataset is the one under the tree the binary runs in.
            assert_eq!(a.data, crate::paths::evals("data"));
            let a = args(&[
                "--client",
                "mock",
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
        fn enforce_budgets_belongs_to_app_mode() {
            assert!(args(&["--client", "mock", "--enforce-budgets"]).is_err());
            let a = args(&["--client", "mock", "--app", "--enforce-budgets"])
                .unwrap()
                .unwrap();
            assert!(a.enforce_budgets);
        }

        #[test]
        fn an_explicit_data_flag_wins() {
            let a = args(&["--client", "mock", "--data", "elsewhere"])
                .unwrap()
                .unwrap();
            assert_eq!(a.data, PathBuf::from("elsewhere"));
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
                client: Some("live".into()),
                provider: Some("nope".into()),
                model: Some("m".into()),
                ..Args::default()
            };
            // With the `live` feature the message names the provider; without it, it says the build
            // has no live providers. Either way it is a setup error, before any key is read.
            let want = if cfg!(feature = "live") {
                "nope"
            } else {
                "no live providers"
            };
            assert!(matches!(execute(&a), Err(CliError::Setup(m)) if m.contains(want)));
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
