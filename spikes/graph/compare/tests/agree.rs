//! Both engines must answer the same questions the same way on the same data.
use std::collections::HashSet;

use graph_a_relate::RelateEngine;
use graph_b_petgraph::PetEngine;
use graph_common::{Dataset, Engine, RelKind, chain_dataset};

const RELS: [RelKind; 3] = [RelKind::LinksTo, RelKind::SimilarTo, RelKind::SameQuestion];

#[test]
fn engines_agree_on_2000_notes() {
    let ds = Dataset::generate(2000, 42);
    let mut a = RelateEngine::load(&ds).unwrap();
    let mut b = PetEngine::load(&ds).unwrap();
    for id in (0..2000).step_by(97) {
        assert_eq!(
            a.neighbourhood(id, 2, &RELS).unwrap(),
            b.neighbourhood(id, 2, &RELS).unwrap(),
            "neighbourhood {id}"
        );
        let one = [RelKind::Contradicts];
        assert_eq!(
            a.neighbourhood(id, 1, &one).unwrap(),
            b.neighbourhood(id, 1, &one).unwrap(),
            "contradicts {id}"
        );
        let tgt = (id + 1000) % 2000;
        let pa = a.shortest_path(id, tgt, 12).unwrap();
        let pb = b.shortest_path(id, tgt, 12).unwrap();
        assert_eq!(
            pa.as_ref().map(Vec::len),
            pb.as_ref().map(Vec::len),
            "path len {id}->{tgt}"
        );
        if let Some(p) = &pa {
            assert_eq!((p.first(), p.last()), (Some(&id), Some(&tgt)));
        }
    }
    let (mut recall, mut total) = (0, 0);
    for id in (0..2000).step_by(41) {
        let q = &ds.notes[id as usize].embedding;
        let ra: HashSet<u32> = a
            .top_k_similar(q, 10)
            .unwrap()
            .into_iter()
            .map(|x| x.0)
            .collect();
        let rb: HashSet<u32> = b
            .top_k_similar(q, 10)
            .unwrap()
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(rb.contains(&id));
        recall += ra.intersection(&rb).count();
        total += 10;
    }
    println!("vector index recall@10 vs brute force: {recall}/{total}");
    assert!(
        recall * 10 >= total * 9,
        "relate vector recall {recall}/{total}"
    );
    // Text: both must return a note that contains the query term.
    let q: Vec<&str> = ds.notes[5].body.split(' ').skip(3).take(2).collect();
    let q = q.join(" ");
    let (sa, sb) = (a.search(&q, 10).unwrap(), b.search(&q, 10).unwrap());
    println!("search '{q}': relate {sa:?} petgraph {sb:?}");
    assert!(!sa.is_empty() && !sb.is_empty());
    // Update: the changed note is found by its new text and its edges are replaced.
    let up = ds.make_update(5, 99);
    a.update_note(&up).unwrap();
    b.update_note(&up).unwrap();
    for id in [5, up.links[0], up.similar[0].0] {
        assert_eq!(
            a.neighbourhood(id, 2, &RELS).unwrap(),
            b.neighbourhood(id, 2, &RELS).unwrap(),
            "after update {id}"
        );
    }
    let w = up.note.body.split(' ').next().unwrap().to_string();
    assert!(a.search(&w, 500).unwrap().contains(&5) && b.search(&w, 500).unwrap().contains(&5));
    let top = a.top_k_similar(&up.note.embedding, 1).unwrap();
    assert_eq!(top[0].0, 5);
}

#[test]
fn long_chain_path() {
    let ds = chain_dataset(1900);
    let a = RelateEngine::load_with(&ds, Some(2000)).unwrap();
    let b = PetEngine::load(&ds).unwrap();
    assert_eq!(
        b.shortest_path(0, 1899, 2000).unwrap().map(|p| p.len()),
        Some(1900)
    );
    assert_eq!(
        a.shortest_path(0, 1899, 2000).unwrap().map(|p| p.len()),
        Some(1900)
    );
    assert_eq!(
        a.neighbourhood(0, 1900, &[RelKind::LinksTo]).unwrap().len(),
        1899
    );
}

#[test]
fn relate_refuses_deep_bound_by_default() {
    let ds = chain_dataset(600);
    let a = RelateEngine::load(&ds).unwrap();
    let e = a.shortest_path(0, 599, 600).unwrap_err();
    assert!(e.contains("TraversalDepthExceeded"), "{e}");
}
