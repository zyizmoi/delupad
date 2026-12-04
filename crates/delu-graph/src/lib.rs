#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: layout, similarity and clustering are numeric code over indexes, counts and unit vectors.
// Every count is far below 2^23 where it becomes a float, and every index fits u32 by construction
// (node ids are u32). Splitting the long algorithm functions would scatter their shared state.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::items_after_statements,
    clippy::implicit_hasher
)]
//! The idea graph: a typed graph of your notes, built on your device, with no UI.
//!
//! Every note is a node; every relation has a type, a direction, an origin and evidence taken
//! verbatim from your notes. Nothing here writes your text: no API returns replacement text for
//! a note, and the only text the AI adds is a one-line [`Reason`] that is shown, never saved
//! into a note.
//!
//! No threads, clock, files or randomness: time, ids and seeds are inputs, and all storage goes
//! through the [`delu_ports`] traits. It builds for `wasm32-unknown-unknown`.

mod areas;
mod build;
mod cache;
mod confirm;
mod engine;
mod error;
mod extract;
mod graph;
mod ids;
mod label;
mod layout;
mod leiden;
mod model;
mod petgraph_engine;
mod question;
mod rng;
mod similar;
mod store;
mod synthetic;
mod tension;
mod texts;
mod tools;
mod vectors;

pub use areas::{Area, AreaConfig, Areas, detect_areas};
pub use build::{BuildConfig, BuildInput, Built, build_graph, build_graph_reusing};
pub use cache::{CACHE_FORMAT, GraphCache, Manifest};
pub use confirm::{ConfirmRequest, Confirmed, confirm_relation, link_text, take_back_relation};
pub use engine::{
    AreaView, Capabilities, CypherResult, CypherValue, Direction, EdgeView, Endpoint, GraphEngine,
    GraphStats, HistoryEntry, HistoryQuery, Hop, NeighbourQuery, NoteView, Path, PathQuery,
    PathStep, QuoteView, SimilarHit, Tension, TensionQuery,
};
pub use error::GraphError;
pub(crate) use extract::extract_find;
pub use extract::{
    ExtractConfig, LinkResolver, NoteSource, ParsedNote, Passage, Question, StemResolver,
    content_hash, ingest,
};
pub use graph::GraphData;
pub use ids::{AreaId, EdgeId, MAX_REASON_CHARS, NodeId, NoteKey, Reason, Weight};
pub use label::{c_tf_idf, hub_note, hub_of, shared_keywords, term_counts, words_grounded_in};
pub use layout::{
    Layout, LayoutConfig, LayoutInput, LayoutPlan, Point, Power, Progress as LayoutProgress,
    compass_layout, decode_positions, encode_positions, plan_layout,
};
pub use leiden::{LeidenConfig, Partition, WeightedGraph, leiden};
pub use model::{
    Compass, Edge, EdgeType, Evidence, Node, NodeData, NoteNode, Origin, RelationKeys, Similarity,
    SourceKind, SourceRef, Status,
};
pub use petgraph_engine::PetGraphEngine;
pub use question::{QuestionConfig, add_same_question_edges, question_pair};
pub use similar::{
    Centring, EmbeddedBlock, EmbeddedNote, HubStats, PassagePair, Progress, RankMode,
    SimilarConfig, SimilarPair, SimilarityBuilder, SimilarityIndex, embed_notes, passage_evidence,
};
pub use store::{
    Actor, Decision, Decisions, GraphStore, ParsedLog, Proposal, RELATIONS_PATH, RelationEvent,
    Wrote, merge_logs, parse_log, to_log,
};
pub use synthetic::{
    SyntheticVault, synthetic_key, synthetic_key_of, synthetic_note_id, synthetic_vault,
};
pub use tension::add_tensions;
pub use texts::{NoteTexts, TextIndex};
pub use tools::{
    CheckOutcome, DEFAULT_HOURLY_CAP, Denied, Dropped, MAX_CYPHER_ROWS, MAX_QUOTE_CHARS,
    MAX_TOOL_CALLS_PER_CHECK, MockRelationChecker, RawRelation, RelationGate, ToolBox, ToolRequest,
    ToolResponse, check_read_only, check_relation,
};
