//! Earlier-note retrieval by meaning, with a concept-table test double instead of a model.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use delu_ai::{EnvState, MockLlm, ModelRef, ProviderKind, ReaderSettings};
use delu_core::Workspace;
use delu_embed::{Embedder, LazyEmbedder};
use delu_ports::{FixedClock, MemoryVault, SeqUlidGen, VaultPath};
use delu_reader::{BlockRef, PendingRun, ReaderSession};
use futures::FutureExt;
use futures::executor::block_on;

type Ws = Workspace<MemoryVault, FixedClock, SeqUlidGen>;
type Session = ReaderSession<MockLlm>;

const ENV: EnvState = EnvState {
    focused: true,
    on_battery: false,
    low_power: false,
};

const DRAFT: &str = "# Parking\n\nDraft one.\n\nDraft two.\n";

/// The essay paragraph under review. It shares no 4-letter word with `EARLIER`.
const NEW_CLAIM: &str = "Rules that force every flat to come with spaces for cars make homes dearer for tenants. It is worth saying again because the claim keeps coming up in every discussion I have had.";

const EARLIER: &str = "# Earlier\n\nMinimum parking mandates raise housing costs for renters.\n";

/// Words that mean the same thing share an axis, like a real model's neighbours do.
struct Concepts {
    loads: Arc<AtomicUsize>,
}

const GROUPS: [&[&str]; 5] = [
    &["parking", "spaces", "cars"],
    &["mandates", "rules", "force"],
    &["housing", "flat", "homes"],
    &["costs", "dearer", "raise"],
    &["renters", "tenants"],
];

impl Embedder for Concepts {
    fn dim(&self) -> usize {
        GROUPS.len()
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        let lower = text.to_lowercase();
        let mut v = vec![0.0; GROUPS.len()];
        for w in lower.split(|c: char| !c.is_alphanumeric()) {
            for (i, g) in GROUPS.iter().enumerate() {
                if g.contains(&w) {
                    v[i] += 1.0;
                }
            }
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if n > 0.0 {
            for x in &mut v {
                *x /= n;
            }
        }
        v
    }

    fn available(&self) -> bool {
        self.loads.fetch_add(1, Ordering::SeqCst);
        true
    }
}

struct Broken;

impl Embedder for Broken {
    fn dim(&self) -> usize {
        0
    }
    fn embed(&self, _: &str) -> Vec<f32> {
        Vec::new()
    }
    fn available(&self) -> bool {
        false
    }
}

fn p(s: &str) -> VaultPath {
    VaultPath::new(s).unwrap()
}

fn open(files: &[(&str, &str)]) -> Ws {
    let vault = MemoryVault::new();
    for (path, text) in files {
        vault.put(path, text).unwrap();
    }
    Workspace::open(vault, FixedClock::new(0), SeqUlidGen::new())
        .now_or_never()
        .expect("memory vault is ready")
        .unwrap()
}

fn session() -> Session {
    let model = ModelRef {
        provider: ProviderKind::Anthropic,
        model: "mock".into(),
    };
    ReaderSession::new(Arc::new(MockLlm::new()), model, ReaderSettings::default())
}

/// Writes the claim into the essay and returns the run the reader would send.
async fn run_for(ws: &mut Ws, r: &mut Session, claim: &str) -> PendingRun {
    let path = p("essay.md");
    r.open_note(ws, &path).unwrap();
    ws.apply_block_edit(&path, 1, claim).await.unwrap();
    r.block_edited(ws, &path, &BlockRef::Index(1), 1_000)
        .unwrap();
    r.cursor_left_block(&path, &BlockRef::Index(1), 1_000)
        .unwrap();
    r.tick(ws, 2_000, ENV).remove(0)
}

fn notes(run: &PendingRun) -> Vec<String> {
    run.earlier().map(|e| e.note_id.to_string()).collect()
}

#[test]
fn keywords_miss_what_meaning_finds() {
    block_on(async {
        let files = [("Earlier.md", EARLIER), ("essay.md", DRAFT)];
        let mut ws = open(&files);
        let mut keyword = session();
        assert_eq!(
            notes(&run_for(&mut ws, &mut keyword, NEW_CLAIM).await),
            Vec::<String>::new()
        );

        let mut ws = open(&files);
        let mut semantic = session();
        semantic.set_embedder(Some(Arc::new(Concepts {
            loads: Arc::default(),
        })));
        assert!(semantic.uses_embeddings());
        let run = run_for(&mut ws, &mut semantic, NEW_CLAIM).await;
        assert_eq!(notes(&run), ["Earlier.md"]);
        let sent = run.earlier().next().unwrap();
        assert_eq!(sent.block_id.as_str(), "p1");
        assert!(sent.text.starts_with("Minimum parking mandates"));
    });
}

#[test]
fn unrelated_notes_and_the_note_itself_are_not_sent() {
    block_on(async {
        let mut ws = open(&[
            ("Earlier.md", EARLIER),
            (
                "garden.md",
                "# Garden\n\nTomatoes need sun and water every single day in summer.\n",
            ),
            ("essay.md", DRAFT),
        ]);
        let mut r = session();
        r.set_embedder(Some(Arc::new(Concepts {
            loads: Arc::default(),
        })));
        let run = run_for(&mut ws, &mut r, NEW_CLAIM).await;
        // The essay's own claim is the closest block to itself, but it is the note under review.
        assert_eq!(notes(&run), ["Earlier.md"]);
    });
}

#[test]
fn the_index_follows_edits_to_other_notes() {
    block_on(async {
        let mut ws = open(&[("Earlier.md", EARLIER), ("essay.md", DRAFT)]);
        let mut r = session();
        r.set_embedder(Some(Arc::new(Concepts {
            loads: Arc::default(),
        })));
        let run = run_for(&mut ws, &mut r, NEW_CLAIM).await;
        assert_eq!(notes(&run), ["Earlier.md"]);
        r.run(&mut ws, run, 2_000).await.unwrap();

        // The earlier note is rewritten elsewhere (say, in Obsidian) to talk about tomatoes.
        let rewritten = "# Earlier\n\nTomatoes need sun and water every single day in summer.\n";
        ws.external_change(&p("Earlier.md"), rewritten.as_bytes())
            .await
            .unwrap();
        let path = p("essay.md");
        let again = "A second way to put it: rules forcing cars and spaces on every flat leave tenants paying more, and that is why the whole argument deserves a fresh look in this new draft.";
        ws.apply_block_edit(&path, 1, again).await.unwrap();
        r.block_edited(&ws, &path, &BlockRef::Index(1), 300_000)
            .unwrap();
        r.cursor_left_block(&path, &BlockRef::Index(1), 300_000)
            .unwrap();
        let run = r.tick(&ws, 301_000, ENV).remove(0);
        assert_eq!(notes(&run), Vec::<String>::new());
    });
}

#[test]
fn an_embedder_that_cannot_load_falls_back_to_keywords() {
    block_on(async {
        let mut ws = open(&[("Earlier.md", EARLIER), ("essay.md", DRAFT)]);
        let mut r = session();
        r.set_embedder(Some(Arc::new(Broken)));
        assert!(!r.uses_embeddings());
        let claim = "Minimum parking mandates do not raise housing costs for renters. It is worth saying that again because the claim keeps coming up in every discussion I have had this year.";
        assert_eq!(
            notes(&run_for(&mut ws, &mut r, claim).await),
            ["Earlier.md"]
        );
    });
}

#[test]
fn a_lazy_model_loads_only_when_a_run_needs_related_notes() {
    block_on(async {
        let loads = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&loads);
        let lazy = Arc::new(LazyEmbedder::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new(Concepts {
                loads: Arc::default(),
            }) as Arc<dyn Embedder>)
        }));
        let mut r = session();
        r.set_embedder(Some(lazy.clone()));
        let mut ws = open(&[("Earlier.md", EARLIER), ("essay.md", DRAFT)]);
        r.open_note(&ws, &p("essay.md")).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 0, "nothing asked yet");

        assert_eq!(
            notes(&run_for(&mut ws, &mut r, NEW_CLAIM).await),
            ["Earlier.md"]
        );
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert!(lazy.is_loaded());

        // Switched off: back to keywords, and the model is never touched again.
        r.set_embedder(None);
        assert!(!r.uses_embeddings());
    });
}

/// A gate that asks only for fallacies, as the decision model does for an overgeneralisation.
struct FallaciesOnly;

impl delu_ai::Gate for FallaciesOnly {
    fn decide(&self, _: &delu_ai::GateInput<'_>) -> delu_ai::GateDecision {
        delu_ai::GateDecision::run(vec![delu_ai::Kind::Fallacy])
    }
}

#[test]
fn contradiction_is_requested_when_an_earlier_note_is_retrieved_whatever_the_gate_said() {
    block_on(async {
        let files = [("Earlier.md", EARLIER), ("essay.md", DRAFT)];
        let mut ws = open(&files);
        let mut s = session();
        s.set_gate(Some(Arc::new(FallaciesOnly)));
        s.set_embedder(Some(Arc::new(Concepts {
            loads: Arc::default(),
        })));
        let run = run_for(&mut ws, &mut s, NEW_CLAIM).await;
        assert_eq!(notes(&run), ["Earlier.md"]);
        assert_eq!(
            run.plan().kinds,
            vec![delu_ai::Kind::Fallacy, delu_ai::Kind::Contradiction]
        );

        // Nothing retrieved: the gate's kinds stand.
        let mut ws = open(&files);
        let mut s = session();
        s.set_gate(Some(Arc::new(FallaciesOnly)));
        let run = run_for(&mut ws, &mut s, NEW_CLAIM).await;
        assert_eq!(notes(&run), Vec::<String>::new());
        assert_eq!(run.plan().kinds, vec![delu_ai::Kind::Fallacy]);
    });
}
