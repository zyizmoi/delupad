//! Slice 4 of graph-idea-nodes: authored idea edges beside note edges, gated idea
//! `SimilarTo` with note rollup, idea-level `SameQuestion`, cache format 3.

use delu_embed::HashingEmbedder;
use delu_graph::{
    BuildConfig, BuildInput, CACHE_FORMAT, Decisions, EdgeType, ExtractConfig, GraphCache,
    GraphData, Manifest, NodeData, NoteKey, NoteSource, SimilarConfig, StemResolver, build_graph,
    embed_notes, ingest,
};
use delu_ports::MemoryVault;
use futures::executor::block_on;

fn k(p: &str) -> NoteKey {
    NoteKey::new(p).expect("key")
}

fn build(notes: &[NoteSource], similar: Option<SimilarConfig>) -> delu_graph::Built {
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let emb = HashingEmbedder::new(128);
    let mut cfg = BuildConfig::default();
    if let Some(s) = similar {
        cfg.similar = s;
    }
    build_graph(
        &BuildInput {
            notes,
            resolver: &resolver,
            annotations: &[],
            key_of: &|_| None,
            decisions: &Decisions::default(),
            embedder: Some(&emb),
            now: 0,
        },
        &cfg,
    )
}

#[test]
fn link_inside_paragraph_makes_idea_and_note_edges() {
    let notes = vec![
        NoteSource::new(
            k("a.md"),
            "# A\n\nSee [[b]] for the rent argument and keep reading this paragraph carefully.\n",
        ),
        NoteSource::new(k("b.md"), "# B\n\nRent argument lives here in full.\n"),
    ];
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut g = GraphData::default();
    let _ = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    let idea_links: Vec<_> = g
        .edges()
        .iter()
        .filter(|e| {
            e.ty == EdgeType::LinksTo
                && matches!(g.node(e.from).map(|n| &n.data), Some(NodeData::Idea(_)))
        })
        .collect();
    assert_eq!(idea_links.len(), 1, "{:?}", g.edges());
    let note_links = g
        .edges()
        .iter()
        .filter(|e| e.ty == EdgeType::LinksTo && g.note(e.from).is_some())
        .count();
    assert_eq!(note_links, 1);
}

#[test]
fn tag_in_list_item_attaches_to_that_items_idea() {
    let notes = vec![NoteSource::new(
        k("a.md"),
        "# A\n\n- first item has enough words to count #parking\n- second item also has enough words here\n",
    )];
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut g = GraphData::default();
    let _ = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    let idea_tags = g
        .edges()
        .iter()
        .filter(|e| {
            e.ty == EdgeType::Tagged
                && matches!(g.node(e.from).map(|n| &n.data), Some(NodeData::Idea(_)))
        })
        .count();
    assert_eq!(idea_tags, 1, "{:?}", g.edges());
    let note_tags = g
        .edges()
        .iter()
        .filter(|e| e.ty == EdgeType::Tagged && g.note(e.from).is_some())
        .count();
    assert_eq!(note_tags, 1);
}

#[test]
fn within_note_similar_ideas_are_found() {
    let notes = vec![NoteSource::new(
        k("a.md"),
        "# A\n\nThe miller trades grain for flour at the market every week.\n\nThe miller trades grain for flour at the market every week.\n\nCompletely unrelated words about sailing ships and ocean tides today.\n",
    )];
    let built = build(&notes, None);
    let d = built.engine.data();
    let within = d
        .edges()
        .iter()
        .filter(|e| {
            e.ty == EdgeType::SimilarTo
                && matches!(d.node(e.from).map(|n| &n.data), Some(NodeData::Idea(_)))
                && matches!(d.node(e.to).map(|n| &n.data), Some(NodeData::Idea(_)))
        })
        .count();
    assert_eq!(within, 1, "{:?}", d.edges());
}

#[test]
fn cross_note_idea_similar_is_gated_by_note_neighbours() {
    let shared = "The shared paragraph argues that fixed monthly bills shape behaviour more than prices do.\n";
    let alpha =
        "Alpha paragraph about orchards apples cider harvest orchard ladders baskets ladders.\n";
    let gamma =
        "Gamma paragraph about harbours ferries tides harbour cranes ropes anchors ropes.\n";
    let notes = vec![
        NoteSource::new(k("a.md"), format!("# A\n\n{shared}\n{alpha}")),
        NoteSource::new(
            k("b.md"),
            format!(
                "# B\n\nDifferent opening about weekly markets trading grain flour.\n{}\n",
                alpha.trim_end()
            ),
        ),
        NoteSource::new(k("c.md"), format!("# C\n\n{shared}\n{gamma}")),
        NoteSource::new(
            k("d.md"),
            format!(
                "# D\n\nAnother opening about railway stations timetables platforms.\n{}\n",
                gamma.trim_end()
            ),
        ),
    ];
    let cfg = SimilarConfig {
        k: 1,
        per_note_cap: 5,
        min_cosine: 0.4,
        passage_min_cosine: 0.5,
        pcs_removed: 0,
        seed: 7,
        ignore_folders: vec![],
    };
    let built = build(&notes, Some(cfg));
    let d = built.engine.data();
    // The verbatim shared paragraph between a and c must NOT become an idea edge:
    // a and c are not each other's nearest note (k=1 neighbours are a-b and c-d).
    let shared_edge = d.edges().iter().any(|e| {
        e.ty == EdgeType::SimilarTo
            && matches!(d.node(e.from).map(|n| &n.data), Some(NodeData::Idea(_)))
            && e.evidence
                .iter()
                .any(|ev| ev.quote().contains("shared paragraph"))
            && !e
                .evidence
                .iter()
                .any(|ev| !ev.quote().contains("shared paragraph"))
            && e.evidence.len() == 2
            && e.evidence
                .iter()
                .all(|ev| ev.quote().contains("shared paragraph"))
    });
    // Sanity: some idea similar edge exists for the neighbour pairs.
    assert!(
        !shared_edge,
        "ungated shared-paragraph edge: {:?}",
        d.edges()
    );
    assert!(
        d.edges().iter().any(|e| {
            e.ty == EdgeType::SimilarTo
                && matches!(d.node(e.from).map(|n| &n.data), Some(NodeData::Idea(_)))
        }),
        "{:?}",
        d.edges()
    );
    // Rollup: a note-level similar edge for a neighbour pair carries idea evidence.
    let _ = &built;
}
#[test]
fn rollup_note_edge_carries_best_idea_pair_evidence() {
    let shared_sentence = "Fixed monthly bills shape behaviour more than prices do in this town.";
    let notes = vec![
        NoteSource::new(
            k("a.md"),
            format!(
                "# A\n\n{shared_sentence}\n\nOrchard ladders baskets apples cider harvest time in autumn.\n"
            ),
        ),
        NoteSource::new(
            k("b.md"),
            format!(
                "# B\n\n{shared_sentence}\n\nOrchard ladders baskets apples cider harvest time in spring.\n"
            ),
        ),
        NoteSource::new(
            k("c.md"),
            "# C\n\nRailway platforms timetables signals junctions buffers sidings.\n",
        ),
    ];
    let built = build(&notes, None);
    let d = built.engine.data();
    let note_edge = d.edges().iter().find(|e| {
        e.ty == EdgeType::SimilarTo && d.note(e.from).is_some() && d.note(e.to).is_some()
    });
    let note_edge = note_edge.expect("note similar edge");
    assert!(
        note_edge
            .evidence
            .iter()
            .any(|ev| ev.quote().contains("Fixed monthly bills")),
        "{:?}",
        note_edge.evidence
    );
}

#[test]
fn same_question_makes_idea_edge_too() {
    let notes = vec![
        NoteSource::new(
            k("a.md"),
            "# A\n\nWho pays for the kerb when parking is free for everyone?\n",
        ),
        NoteSource::new(
            k("b.md"),
            "# B\n\nWho pays for the kerb when parking is free for everyone?\n",
        ),
    ];
    let built = build(&notes, None);
    let d = built.engine.data();
    let count = d
        .edges()
        .iter()
        .filter(|e| e.ty == EdgeType::SameQuestion)
        .count();
    assert_eq!(count, 2, "{:?}", d.edges());
    assert!(
        d.edges().iter().any(|e| {
            e.ty == EdgeType::SameQuestion
                && matches!(d.node(e.from).map(|n| &n.data), Some(NodeData::Idea(_)))
                && matches!(d.node(e.to).map(|n| &n.data), Some(NodeData::Idea(_)))
        }),
        "{:?}",
        d.edges()
    );
}

#[test]
fn cache_format_2_is_a_miss_and_format_3_round_trips() {
    let vault = MemoryVault::new();
    let cache = GraphCache::new(&vault, "v1");
    let notes = vec![NoteSource::new(
        k("a.md"),
        "# A\n\nRent caps reduce housing supply in cities across the valley.\n",
    )];
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut g = GraphData::default();
    let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    let embedded = embed_notes(&HashingEmbedder::new(64), &parsed, None);
    assert!(!embedded[0].ideas.is_empty(), "idea rows embedded");
    let m3 = Manifest {
        format: CACHE_FORMAT,
        model: "mock".into(),
        dim: 64,
    };
    block_on(cache.write_vectors(&m3, &embedded)).expect("write");
    let back = block_on(cache.read_vectors(&m3)).expect("read");
    assert_eq!(back[&k("a.md")].ideas.len(), embedded[0].ideas.len());
    assert_eq!(back[&k("a.md")].ideas[0].hash, embedded[0].ideas[0].hash);
    assert_eq!(back[&k("a.md")].ideas[0].bytes, embedded[0].ideas[0].bytes);
    // The same files under a format-2 manifest are a miss, not an error.
    let m2 = Manifest {
        format: 2,
        model: "mock".into(),
        dim: 64,
    };
    let miss = block_on(cache.read_vectors(&m2)).expect("read old");
    assert!(miss.is_empty());
}

/// B1 (review round 1): layout stays note-level. The layout data built from a graph
/// with idea nodes and idea edges is exactly the data built from the same graph with
/// every idea edge dropped: ideas cannot move a note.
#[test]
fn layout_data_ignores_idea_nodes_and_edges() {
    let notes = vec![
        NoteSource::new(
            k("a.md"),
            "# A\n\nSee [[b]] for the rent argument and keep reading this paragraph carefully.\n\nAnother paragraph about orchards and cider harvests in autumn.\n",
        ),
        NoteSource::new(
            k("b.md"),
            "# B\n\nRent argument lives here in full with orchards and cider.\n\nSee [[a]] back.\n",
        ),
        NoteSource::new(
            k("c.md"),
            "# C\n\nRailway platforms timetables signals junctions buffers sidings now.\n",
        ),
    ];
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut g = GraphData::default();
    let _ = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    assert!(g.idea_count() > 0);
    let with_ideas = delu_graph::layout_data_for(&g, &|_| None, &|_| None);
    let mut stripped = g.clone();
    let note_ids: std::collections::HashSet<delu_graph::NodeId> =
        stripped.note_nodes().map(|(id, _)| id).collect();
    stripped.retain_edges(|e| note_ids.contains(&e.from) && note_ids.contains(&e.to));
    let without_ideas = delu_graph::layout_data_for(&stripped, &|_| None, &|_| None);
    assert_eq!(with_ideas.n, 3);
    assert_eq!(with_ideas, without_ideas);
    assert!(with_ideas.edges.iter().all(|&(a, b, _)| a < 3 && b < 3));
}
/// H2 (review round 1): replacing a note's ideas with the same ideas swapped must keep
/// every index entry; shrinking leaves tombstones that iterators skip.
#[test]
fn replace_note_ideas_survives_a_swap_and_a_shrink() {
    use delu_graph::{IdeaId, IdeaNode};
    let mut g = GraphData::default();
    let note = g.add_note(k("a.md"), "A", 10, 1, false);
    let mk = |hash: u64, start: u32| {
        IdeaNode::new(
            IdeaId::derive(&k("a.md"), hash, 0),
            note,
            start..start + 10,
            hash,
            u32::MAX,
            false,
        )
    };
    let (i1, i2) = (mk(11, 0), mk(22, 20));
    let (id1, id2) = (i1.id.clone(), i2.id.clone());
    g.add_idea(i1.clone());
    g.add_idea(i2.clone());
    assert_eq!(g.idea_count(), 2);
    g.replace_note_ideas(note, vec![i2.clone(), i1.clone()]);
    assert_eq!(g.idea_count(), 2, "swap lost an index entry");
    assert!(g.idea_id(&id1).is_some());
    assert!(g.idea_id(&id2).is_some());
    let order: Vec<_> = g.ideas_of(note).map(|(_, i)| i.hash).collect();
    assert_eq!(order, vec![22, 11]);
    g.replace_note_ideas(note, vec![i1]);
    assert_eq!(g.idea_count(), 1);
    assert_eq!(g.idea_id(&id2), None);
    assert_eq!(g.ideas_of(note).count(), 1);
    assert_eq!(g.idea_nodes().count(), 1);
    assert_eq!(g.idea_slot_ids(note).len(), 2, "both slots still exist");
}

/// M4 (review round 2): idea edges do not inflate note degree or the status-strip
/// edge counts; note-level counts stay exactly what they were without ideas.
#[test]
fn idea_edges_do_not_inflate_note_counts() {
    use delu_graph::GraphEngine as _;
    let notes = vec![
        NoteSource::new(
            k("a.md"),
            "# A\n\nSee [[b]] for the rent argument and keep reading this paragraph carefully.\n",
        ),
        NoteSource::new(k("b.md"), "# B\n\nRent argument lives here in full.\n"),
    ];
    let built = build(&notes, None);
    let b_view = built.engine.note(&k("b.md")).expect("note view");
    assert_eq!(
        b_view.degree, 1,
        "one note-level link, idea link not counted"
    );
    let stats = built.engine.stats();
    assert_eq!(stats.edges.get(&EdgeType::LinksTo), Some(&1));
    assert!(stats.ideas > 0, "ideas counted separately: {stats:?}");
}
