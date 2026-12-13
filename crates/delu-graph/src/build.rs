//! Builds the whole graph from notes, annotations and decisions.

use crate::{
    AreaConfig, Decisions, EdgeId, EdgeType, EmbeddedNote, ExtractConfig, GraphData, LinkResolver,
    NodeId, NoteKey, NoteSource, NoteTexts, PetGraphEngine, QuestionConfig, SimilarConfig,
    SimilarityBuilder, Status, TextIndex, add_same_question_edges, add_tensions, detect_areas,
    embed_notes, ingest,
};
use delu_annot::{Annotation, NoteId};
use delu_embed::Embedder;
use std::collections::HashMap;

/// Every setting of a build.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuildConfig {
    /// Reading relations out of notes.
    pub extract: ExtractConfig,
    /// Similar by meaning.
    pub similar: SimilarConfig,
    /// Same question.
    pub question: QuestionConfig,
    /// Areas.
    pub areas: AreaConfig,
}

/// What a build reads.
#[allow(missing_debug_implementations)]
// Reason: it holds trait objects and closures, which have no Debug.
pub struct BuildInput<'a> {
    /// The notes.
    pub notes: &'a [NoteSource],
    /// How link names find notes.
    pub resolver: &'a dyn LinkResolver,
    /// The notes' annotations (the contradiction ones become tensions).
    pub annotations: &'a [Annotation],
    /// Maps an annotation's note id to the note.
    pub key_of: &'a dyn Fn(&NoteId) -> Option<NoteKey>,
    /// Decisions about relations (`.delu/graph/relations.jsonl`, folded).
    pub decisions: &'a Decisions,
    /// The embedder, if similar notes and same questions are on and the model is loaded.
    pub embedder: Option<&'a dyn Embedder>,
    /// The time to stamp new edges with (Unix ms).
    pub now: i64,
}

/// A finished build.
#[derive(Debug)]
pub struct Built {
    /// The engine over the graph, with decisions, areas and similarity attached.
    pub engine: PetGraphEngine,
    /// The note vectors, to reuse next time for notes that did not change.
    pub embedded: Vec<EmbeddedNote>,
}

/// Builds the graph: relations you wrote, tensions from the reader, similar notes, same
/// questions, your decisions, then areas. Runs to completion; the pieces it is made of
/// ([`SimilarityBuilder`] in particular) can also be driven a few rows at a time.
///
/// ```
/// use delu_embed::HashingEmbedder;
/// use delu_graph::{BuildConfig, BuildInput, Decisions, GraphEngine, NoteKey, NoteSource, StemResolver, build_graph};
///
/// let notes = vec![
///     NoteSource::new(NoteKey::new("Essay.md")?, "# Essay\n\nSee [[Shoup]].\n"),
///     NoteSource::new(NoteKey::new("Shoup.md")?, "# Shoup\n"),
/// ];
/// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
/// let embedder = HashingEmbedder::new(64);
/// let built = build_graph(
///     &BuildInput { notes: &notes, resolver: &resolver, annotations: &[], key_of: &|_| None,
///         decisions: &Decisions::default(), embedder: Some(&embedder), now: 0 },
///     &BuildConfig::default(),
/// );
/// assert_eq!(built.engine.stats().notes, 2);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[must_use]
pub fn build_graph(input: &BuildInput<'_>, cfg: &BuildConfig) -> Built {
    build_graph_reusing(input, cfg, None)
}

/// Like [`build_graph`], reusing the vectors of notes whose text did not change.
#[must_use]
pub fn build_graph_reusing(
    input: &BuildInput<'_>,
    cfg: &BuildConfig,
    previous: Option<&HashMap<NoteKey, EmbeddedNote>>,
) -> Built {
    let mut data = GraphData::default();
    let parsed = ingest(
        input.notes,
        input.resolver,
        &cfg.extract,
        input.now,
        &mut data,
    );
    let texts = TextIndex::new(input.notes);
    add_tensions(&mut data, input.annotations, input.key_of, &texts);
    let mut embedded = Vec::new();
    let mut similarity = None;
    if let Some(embedder) = input.embedder.filter(|e| e.available()) {
        add_same_question_edges(&mut data, embedder, &parsed, &cfg.question, input.now);
        embedded = embed_notes(embedder, &parsed, previous);
        let notes: Vec<(NodeId, EmbeddedNote)> = parsed
            .iter()
            .map(|p| p.node)
            .zip(embedded.iter().cloned())
            .collect();
        let dismissed = |a: NodeId, b: NodeId| {
            let key = |n: NodeId| data.note(n).map(|x| x.key.as_str().to_owned());
            match (key(a), key(b)) {
                (Some(ka), Some(kb)) => {
                    let id = EdgeId::derive(EdgeType::SimilarTo, &ka, &kb, "");
                    input
                        .decisions
                        .get(&id)
                        .is_some_and(|d| d.status == Status::Dismissed)
                }
                _ => false,
            }
        };
        let index = SimilarityBuilder::new(notes, embedder.dim(), cfg.similar.clone())
            .run_skipping(&dismissed);
        let hashes: HashMap<NodeId, u64> = data
            .note_nodes()
            .map(|(id, n)| (id, n.content_hash))
            .collect();
        index.add_edges(&mut data, input.now, &|a, b| {
            format!(
                "{:016x}{:016x}",
                hashes.get(&a).copied().unwrap_or(0),
                hashes.get(&b).copied().unwrap_or(0)
            )
        });
        crate::add_idea_similar_edges(
            &mut data,
            &embedded,
            &index,
            &cfg.similar,
            &|k| texts.text(k).map(str::to_owned),
            input.now,
        );
        similarity = Some(index);
    }
    input.decisions.apply(&mut data);
    let areas = detect_areas(&data, &texts, &cfg.areas);
    let mut engine = PetGraphEngine::new(data)
        .with_decisions(input.decisions.clone())
        .with_areas(areas);
    if let Some(s) = similarity {
        engine = engine.with_similarity(s);
    }
    Built { engine, embedded }
}
