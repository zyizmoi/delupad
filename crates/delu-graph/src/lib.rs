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
//! through the [`delu_ports`] traits. It builds for `wasm32-unknown-unknown` and
//! `aarch64-linux-android`.
//!
//! # What is chosen, and why
//!
//! - **petgraph** (0.8, `stable_graph` only) holds the graph and answers paths; the trait
//!   [`GraphEngine`] sits above it. The optional `relate` feature adds a Cypher adapter on the same
//!   trait.
//! - **Leiden** is our own (`leiden`): the one crate found (`leiden-rs`) needs `getrandom`, which
//!   does not build for the web. It is tested on Zachary's karate club and planted partitions.
//! - **Layout** is our own (`layout`): the layout crates found take no saved positions, cannot be
//!   stepped a few ticks per frame, have no two-level mode, and pull in `rand` or `rayon`.
//! - **`PageRank`** for an area's hub note is a small power iteration over arrays: petgraph's was ten
//!   times slower on the same sum.
//! - **sha2** gives edge ids; `serde` and `serde_json` the log and the tool data.
//!
//! # The three layers of data
//!
//! The notes are the truth. `.delu/graph/relations.jsonl` ([`GraphStore`]) is an append-only log of
//! decisions. The cache ([`GraphCache`]) holds vectors and positions and can be deleted at any time.

mod areas;
mod build;
mod cache;
mod confirm;
mod connections;
mod engine;
mod error;
mod excerpt;
mod extract;
mod graph;
mod ideas;
mod ids;
mod label;
mod layout;
mod leiden;
mod lines;
mod model;
mod petgraph_engine;
mod places;
mod question;
#[cfg(feature = "relate")]
mod relate_engine;
mod rng;
mod similar;
mod store;
#[cfg(feature = "testing")]
mod synthetic;
mod tension;
mod texts;
mod tools;
mod vectors;

pub use areas::{Area, AreaConfig, Areas, detect_areas};
pub use build::{BuildConfig, BuildInput, Built, build_graph, build_graph_reusing};
pub use cache::{CACHE_FORMAT, GraphCache, Manifest};
pub use confirm::{ConfirmRequest, Confirmed, confirm_relation, link_text, take_back_relation};
pub use connections::{
    AiFact, AppliedNoteChange, Candidate, Card, CardSource, CardWord, Cards, ChangeHere, Chosen,
    FilesFact, Find, FindAnswer, FindConfidence, LastLineFacts, LinePair, LinkKind, LogPick,
    MarkKey, NoteChange, NoteOp, NothingWhy, Offer, Pick, PickEffect, PickRow, Picks, SavedFind,
    Seen, SimilarFact, Sitting, Undo, UndoRefused, cards, check_candidates, hidden_edges,
    last_line, pick_effect, saved_finds,
};
pub use delu_md::RelationKey;
pub use engine::{
    AreaView, Capabilities, CypherResult, CypherValue, Direction, EdgeView, Endpoint, GraphEngine,
    GraphStats, HistoryEntry, HistoryQuery, Hop, IdeaCheck, NeighbourQuery, NoteView, Path,
    PathQuery, PathStep, QuoteView, SimilarHit, Tension, TensionQuery,
};
pub use error::GraphError;
pub use excerpt::{EXCERPT_CHARS, excerpt};
#[cfg(feature = "testing")]
pub(crate) use extract::extract_find;
pub use extract::{
    ExtractConfig, LinkResolver, NoteSource, OutsideLink, ParsedNote, Passage, Question,
    StemResolver, add_outside_links, content_hash, ingest, ingest_with_previous,
};
pub use graph::GraphData;
pub use ideas::{
    IdeaDraft, IdeaMatchReport, extract_ideas, finish_drafts, idea_label, idea_ref, match_idea_ids,
    plain_text, text_hash, u32_range,
};
pub use ids::{AreaId, EdgeId, IdeaId, MAX_REASON_CHARS, NodeId, NoteKey, Reason, Weight};
pub use label::{c_tf_idf, hub_note, hub_of, shared_keywords, term_counts, words_grounded_in};
pub use layout::{
    Layout, LayoutConfig, LayoutData, LayoutInput, LayoutPlan, Point, Power,
    Progress as LayoutProgress, compass_layout, decode_positions, encode_positions,
    layout_data_for, pack_areas, plan_layout, saved_fit_areas,
};
pub use leiden::{LeidenConfig, Partition, WeightedGraph, leiden};
pub use lines::{LINE_CARDS, LineEnd, LinedNote, NoteLine, NoteLines, note_lines};
pub use model::{
    Compass, Edge, EdgeType, Evidence, IdeaNode, IdeaRef, Node, NodeData, NoteNode, Origin,
    RelationKeys, Similarity, SourceKind, SourceRef, Stated, Status,
};
pub use petgraph_engine::{EngineParts, PetGraphEngine};
pub use places::{PLACES_PATH, PlaceNote, Places};
pub use question::{QuestionConfig, add_same_question_edges, question_pair};
#[cfg(feature = "relate")]
pub use relate_engine::{MAX_CYPHER_HOPS, RelateEngine, check_hops};
pub use similar::{
    Centring, EmbeddedBlock, EmbeddedIdea, EmbeddedNote, HubStats, IdeaSimilarityBuilder,
    PassagePair, Progress, RankMode, SimilarConfig, SimilarPair, SimilarPassage, SimilarUpdate,
    SimilarityBuilder, SimilarityIndex, add_idea_similar_edges, embed_notes, passage_evidence,
};
pub use store::{
    Actor, Decision, Decisions, GraphStore, ParsedLog, Proposal, RELATIONS_PATH, RelationEvent,
    Wrote, merge_logs, parse_log, to_log,
};
#[cfg(feature = "testing")]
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
