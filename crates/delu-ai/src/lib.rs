//! Second reader: LLM client trait, critique engine, prompts.
//!
//! The offline stand-in client (`MockLlm`) sits behind the `mock` feature, which only tests and
//! CI enable (through dev-dependencies); no app build carries it.
//!
//! The crate is standalone and pure: it takes plain text, block ids and
//! timestamps in milliseconds, and never produces replacement text for a note.
//!
//! ```
//! use delu_ai::{BlockId, EnvState, NoteId, ReaderEngine, ReaderSettings};
//!
//! let mut engine = ReaderEngine::new(NoteId::new("n1"), ReaderSettings::default());
//! let b = BlockId::new("b1");
//! engine.on_block_edited(&b, &"word ".repeat(30), 0);
//! engine.on_cursor_left_block(&b, 1_000);
//! let env = EnvState { focused: true, on_battery: false, low_power: false };
//! let plan = engine.tick(2_000, env).expect("paragraph settled");
//! assert_eq!(plan.blocks.len(), 1);
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: nearly every public fn is a cheap getter or constructor; marking each
// `#[must_use]` adds noise without catching real mistakes.
#![allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
// Reason: names such as `critique_json_schema` read better re-exported flat.
#![allow(clippy::module_name_repetitions)]
// Reason: provider names (ChatGPT, OpenCode, OpenRouter, TypeSafe) appear in nearly every doc line.
#![allow(clippy::doc_markdown)]
// Reason: tests favour readable asserts over pedantic style.
#![cfg_attr(
    test,
    allow(
        clippy::needless_pass_by_value,
        clippy::assert_is_empty,
        clippy::float_cmp
    )
)]

mod cards;
mod catalogue;
mod client;
mod cost;
mod engine;
mod feedback;
mod gate;
mod ids;
mod jev;
#[cfg(feature = "mock")]
mod mock;
mod opencode;
mod postprocess;
mod prompt;
mod provider;
mod schema;
mod stop;
mod text;
mod tiers;
mod tokens;
mod usage;
mod voice;

pub use cards::{CardStream, wrap_card};
pub use catalogue::{CatalogueModel, bundled_catalogue};
pub use client::{BLOCKED_BY_PROVIDER, DATA_POLICY_REFUSED, PROMPT_TOO_LONG};
pub use client::{
    CacheTtl, CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, Message,
    ModelRef, Part, ProviderKind, Role, SessionKey, SessionKeyError, StreamEvent, StreamSink,
    Thinking,
};
pub use cost::{DailyBudget, MicroUsd, ModelPrice, PriceTable};
pub use engine::{
    BlockSpan, BlockUpdate, EngineError, EnvState, Mode, ReaderEngine, ReaderSettings, RunPlan,
};
pub use feedback::{Feedback, FeedbackAction, KindCounts, MUTE_DURATION_MS};
pub use gate::{
    Gate, GateDecision, GateInput, GateReason, HeuristicGate, RemoteSignals, allowed_kinds,
    automatic_kinds, content_hash, with_related_contradiction,
};
pub use ids::{BlockId, ByteRange, NoteId};
pub use jev::{DecisionUsage, JevGate, RemoteOutcome};
#[cfg(feature = "mock")]
pub use mock::MockLlm;
pub use opencode::{
    OPENCODE_DEFAULT_MODEL, OPENCODE_FREE_FLASH_MODEL, OPENCODE_MODELS,
    OPENCODE_PAID_FALLBACK_MODEL, OpenCodeModel, OpenCodePickerRow, opencode_go_only,
    opencode_model, opencode_not_available_copy, opencode_picker_rows, opencode_trains_on_content,
};
pub use postprocess::DropCounts;
pub use postprocess::DropReason;
pub use postprocess::{
    ProcessError, ValidatedAnnotation, extract_json, extract_json_local, process_response,
    strip_reply_thinking, strip_think_spans, try_process_response, try_process_response_counted,
};
pub use prompt::{
    BlockText, EarlierBlock, PromptInput, build_prompt, escape_untrusted, system_prompt,
};
pub use provider::{
    AuthMethod, Capabilities, ConfigError, GO_WARNING, ProviderConfig, RetryClass, WebSupport,
    backoff_ms, classify_error, host_is_loopback,
};
pub use schema::{
    AiAnnotation, Confidence, CritiqueResponse, FallacyName, Kind, Severity, Source,
    critique_json_schema,
};
pub use stop::{MAX_SAVED_STOPS, Stop, StopReason, StopSubject, retained_stops};
pub use text::strip_url_schemes;
pub use tiers::{
    ARGUE_BACK_TRUNCATED_CEILING, AiTask, CHECK_ME_TRUNCATED_CEILING, GO_DECISION_MODEL,
    GO_DEEPSEEK_MODEL, GO_DEFAULT_MODEL, GO_HY4_MODEL, LOCAL_TIER_KINDS, ModelTier, TierModel,
    TierSettings, thinking_headroom, wire_effort,
};
pub use tokens::{
    OLLAMA_MAX_NUM_CTX, estimate_prompt_tokens, estimate_request_tokens, estimate_text_tokens,
    ollama_num_ctx,
};
pub use usage::Usage;
pub use voice::{
    ChoiceAnswer, ChoiceOption, ChoiceQuestion, JevChoice, MAX_PASSAGE_CHARS, MAX_VOICE_CHARS,
    TITLE_MAX_TOKENS, TITLE_TIMEOUT_MS, TitleAnswer, ask_choice, choice_json_schema,
    choice_request, parse_choice_reply, parse_title_reply, title_model, title_request,
};
