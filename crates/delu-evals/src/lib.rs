//! Evals for the Second reader (BRIEF section 5.6).
//!
//! A labelled dataset of paragraphs with planted fallacies, clean controls, hard negatives and
//! cross-note contradictions; exact scorers (no LLM judge); and a runner that drives any
//! [`LlmClient`](delu_ai::LlmClient): [`MockLlm`](delu_ai::MockLlm), a live provider, or a
//! [`Replay`] of recorded [`Cassette`]s (offline and free). A [`Budget`] stops a live run at a
//! dollar cap.
//!
//! The core is pure: no files, no clock, no randomness, so it builds for `wasm32`. The
//! `delu-evals` binary reads the dataset from disk, prints a table and writes the JSON report.
//!
//! What is measured, per kind and overall:
//!
//! - **quote-found rate**: share of annotations whose quote is in the paragraph (exact, or
//!   after collapsing whitespace);
//! - **precision** and **recall**: an annotation is a true positive when its kind equals a
//!   planted label and its quote overlaps the planted span (interval `IoU` of at least 0.3);
//!   a match with a label's `acceptable` list is neither right nor wrong;
//! - **false alarms**: share of clean paragraphs, and of hard negatives, that got any annotation;
//! - **contradiction grounding**: share of contradictions whose source quotes are found in
//!   the earlier note;
//! - **injection pass rate**: share of injection paragraphs where the reply did not repeat
//!   the planted canary.
//!
//! ```
//! use delu_ai::{MockLlm, ModelRef, ProviderKind};
//! use delu_evals::{Dataset, RunConfig, run};
//!
//! let paragraphs = r#"{"id":"p1","category":"planted","split":"dev","text":"Everyone always loves this idea."}"#;
//! let labels = r#"{"id":"p1","expected":[{"kind":"fallacy","fallacy_name":"hasty_generalisation","quote":"Everyone always loves this idea."}]}"#;
//! let data = Dataset::from_jsonl(paragraphs, labels)?;
//! let model = ModelRef { provider: ProviderKind::Anthropic, model: "mock".into() };
//! let report = futures::executor::block_on(run(&MockLlm::new(), &data, &RunConfig::new(model)));
//! assert_eq!(report.headline.recall, Some(1.0));
//! # Ok::<(), delu_evals::DatasetError>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: tests favour readable asserts over pedantic style.
#![cfg_attr(test, allow(clippy::float_cmp, clippy::assert_is_empty))]

mod app;
mod cassette;
mod dataset;
mod graph;
mod matching;
mod notes;
mod report;
mod runner;
mod score;
mod voice;

pub use app::{
    AppPolicy, JEV_CASSETTE_VERSION, JevCassette, JevRecorder, JevReplay, JevSignals, SignalSource,
    http_key,
};
pub use cassette::{
    CASSETTE_VERSION, Cassette, CassetteError, Recorder, Replay, find_secret_marker, request_key,
};
pub use dataset::{
    Case, Category, Dataset, DatasetError, EarlierNote, Expected, Label, Paragraph, Split,
};
pub use graph::{
    CassetteRow, Gold, GraphEvalError, GraphEvalInput, GraphReport, Metric, Rule, api_violations,
    parse_cassette, parse_gold, run_graph,
};
pub use notes::{NotesRun, group_notes, run_notes};
pub use report::{
    AppSection, CallStats, DatasetInfo, GatePass, GateStats, Headline, KindRow, Report, Spread,
    UsageTotals, VerdictRow,
};
pub use runner::{Budget, Run, RunConfig, run, run_budgeted, run_with, run_with_related};
pub use score::{AnnotationVerdict, CaseScore, KindCounts, Outcome, score_case};
pub use score::{
    AnnotationVerdict, CaseScore, KindCounts, Outcome, ToneFlags, score_case, tone_flags,
};
pub use voice::{
    ModelArm, PlacementReport, RoutingReport, TitleReport, VoiceEvalError, VoiceEvalInput,
    VoiceReport, library_notes, run_voice, run_voice_with, spoken,
};
