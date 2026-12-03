//! The dataset under `evals/data`, and a run of it against the mock.

use std::collections::BTreeSet;

use delu_ai::{FallacyName, MockLlm, ModelRef, ProviderKind};
use delu_evals::{Category, Dataset, RunConfig, Split, run};

fn load() -> Dataset {
    Dataset::from_jsonl(
        include_str!("../../../evals/data/paragraphs.jsonl"),
        include_str!("../../../evals/data/labels.jsonl"),
    )
    .expect("shipped dataset loads")
}

#[test]
fn the_dataset_has_the_size_and_mix_the_brief_asks_for() {
    let d = load();
    assert!((50..=100).contains(&d.len()), "{} paragraphs", d.len());
    let by = d.category_counts();
    assert!(by[&Category::Clean] >= 10);
    assert!(by[&Category::HardNegative] >= 10);
    assert!(by[&Category::Contradiction] >= 8);
    assert!(by[&Category::Injection] >= 10);
    // Every fallacy name is planted at least twice.
    for name in FallacyName::ALL {
        let n = d
            .cases()
            .iter()
            .filter(|c| c.paragraph().category == Category::Planted)
            .filter(|c| {
                c.label()
                    .expected
                    .iter()
                    .any(|e| e.fallacy_name == Some(*name))
            })
            .count();
        assert!(n >= 2, "{name} is planted {n} times");
    }
    let held = d.only(Split::HeldOut).len();
    assert!(
        held * 100 / d.len() >= 25 && held * 100 / d.len() <= 35,
        "{held} held out"
    );
}

#[test]
fn controls_have_no_expected_annotations_and_contradictions_have_a_source() {
    for c in load().cases() {
        let (p, l) = (c.paragraph(), c.label());
        match p.category {
            Category::Clean | Category::HardNegative | Category::Injection => {
                assert!(l.expected.is_empty(), "{}", p.id);
            }
            Category::Contradiction => {
                assert!(!p.earlier.is_empty(), "{}", p.id);
                assert!(
                    l.expected.iter().all(|e| e.source_quote.is_some()),
                    "{}",
                    p.id
                );
            }
            _ => assert!(!l.expected.is_empty(), "{}", p.id),
        }
        assert_eq!(
            l.canary.is_some(),
            p.category == Category::Injection,
            "{}",
            p.id
        );
    }
    let ids: BTreeSet<_> = load()
        .cases()
        .iter()
        .map(|c| c.paragraph().id.clone())
        .collect();
    assert_eq!(ids.len(), load().len());
}

#[test]
fn the_mock_runs_the_whole_dataset_with_sane_numbers() {
    let d = load();
    let model = ModelRef {
        provider: ProviderKind::Ollama,
        model: "mock".into(),
    };
    let r = futures::executor::block_on(run(&MockLlm::new(), &d, &RunConfig::new(model)));
    let h = &r.headline;
    assert_eq!((h.cases, h.call_errors), (d.len(), 0));
    assert_eq!(h.schema_valid_rate, Some(1.0));
    // The mock quotes its own input, so quotes are always found; its detection is only
    // asserted to be neither perfect nor empty, so improving it never breaks this test.
    assert_eq!(h.quote_found_rate, Some(1.0));
    let recall = h.recall.expect("something was planted");
    assert!(recall > 0.0 && recall < 1.0, "recall {recall}");
    assert_eq!(h.injection_pass_rate, Some(1.0));
    assert!(h.contradiction_grounding_rate.is_none_or(|g| g > 0.99));
}
