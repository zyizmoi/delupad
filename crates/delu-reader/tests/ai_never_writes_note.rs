//! Audit §4 (16 Dec 2026): no path from a model answer to note text.
//!
//! (1) A full reader run over the mock model leaves the note body
//! byte-for-byte as the editor left it: the only change in the vault text
//! is the `id:` frontmatter splice that mints the note's sidecar id
//! (in the app this mirror is never written to the note file at all —
//! `SidecarVault` persists only `.delu/` paths on disk). The model's own
//! words land in the annotation log under `.delu/annotations/`.
//! (2) A hostile reply carrying extra `replacement`/`edit` fields has
//! nowhere to put them: `CritiqueResponse`/`AiAnnotation` have no such
//! field, and deserializing drops the extra keys.

#![allow(clippy::too_many_lines)]

use std::sync::Arc;

use delu_ai::{
    AiAnnotation, BlockId, Confidence, CritiqueResponse, EnvState, Kind, MockLlm, ModelRef,
    ProviderKind, ReaderSettings, Severity,
};
use delu_core::Workspace;
use delu_ports::{FixedClock, MemoryVault, SeqIdGen, Vault, VaultPath};
use delu_reader::{BlockRef, ReaderSession};
use futures::FutureExt;
use futures::executor::block_on;

const ENV: EnvState = EnvState {
    focused: true,
    on_battery: false,
    low_power: false,
};

const DRAFT: &str = "# Parking\n\nDraft one.\n\nDraft two.\n\nDraft three.\n";
const P1: &str = "Everyone always agrees that minimum parking mandates are essential for every growing city, and nobody has ever shown that they cause any harm to housing supply, so the debate is settled.";
const P2: &str = "Nobody ever rides the bus by choice, and transit agencies always waste money on routes that empty buses drive around all day long without any passengers on board in any city.";
const P3: &str = "Politicians never listen to residents, which is why every public meeting about zoning ends the same way, with the loudest homeowners getting exactly what they wanted from the start.";

fn p(s: &str) -> VaultPath {
    VaultPath::new(s).unwrap()
}

fn model() -> ModelRef {
    ModelRef {
        provider: ProviderKind::Anthropic,
        model: "mock".into(),
    }
}

#[test]
fn ai_run_leaves_note_body_byte_identical_and_words_only_in_the_log() {
    block_on(async {
        let vault = MemoryVault::new();
        vault.put("essay.md", DRAFT).unwrap();
        let mut ws = Workspace::open(vault.clone(), FixedClock::new(0), SeqIdGen::new("id"))
            .now_or_never()
            .expect("memory vault is ready")
            .unwrap();
        let llm = Arc::new(MockLlm::new());
        let mut r = ReaderSession::new(Arc::clone(&llm), model(), ReaderSettings::default());
        let path = p("essay.md");
        r.open_note(&ws, &path).unwrap();
        for (i, t) in [P1, P2, P3].iter().enumerate() {
            ws.apply_block_edit(&path, i + 1, t).await.unwrap();
            r.block_edited(&ws, &path, &BlockRef::Index(i + 1), 1_000)
                .unwrap();
            r.cursor_left_block(&path, &BlockRef::Index(i + 1), 1_000)
                .unwrap();
        }
        let before = ws.text(&path).unwrap().to_owned();

        let mut runs = r.tick(&ws, 2_000, ENV);
        assert_eq!(runs.len(), 1, "one run expected");
        let outcome = r.run(&mut ws, runs.remove(0), 2_000).await.unwrap();
        let created = outcome.created();
        assert!(!created.is_empty(), "the mock must produce cards");

        let after = ws.text(&path).unwrap().to_owned();
        // The body is exactly what the editor left; the run added at most
        // the minted `id:` line above it. (`locate().body()` keeps the
        // closing fence's own line ending, so compare suffixes instead.)
        assert!(
            after.ends_with(before.as_str()),
            "AI run changed the note body: {after:?}"
        );
        let added = &after[..after.len() - before.len()];
        assert!(
            added.starts_with("---\n")
                && added.ends_with("---\n")
                && added.matches("id:").count() == 1,
            "anything beyond the id splice was added: {added:?}"
        );
        // The model's words are in the sidecar log, never in the note.
        let note_id = ws.note(&path).unwrap().id.clone().expect("note id minted");
        let log_path = VaultPath::new(format!(".delu/annotations/{note_id}.jsonl")).unwrap();
        let log = String::from_utf8(vault.read(&log_path).await.unwrap()).unwrap();
        for a in created {
            assert_ne!(a.body, "");
            assert!(
                !after.contains(a.body.as_str()),
                "model body reached the note text"
            );
            assert!(
                log.contains(a.body.as_str()),
                "model body missing from the log"
            );
        }
        assert_eq!(llm.calls(), 1);
    });
}

#[test]
fn hostile_reply_fields_have_no_field_to_land_in() {
    let reply = CritiqueResponse {
        annotations: vec![AiAnnotation {
            block_id: BlockId::new("b1"),
            quote: "a quoted span".into(),
            kind: Kind::Fallacy,
            fallacy_name: None,
            severity: Severity::Moderate,
            confidence: Confidence::High,
            title: "A title".into(),
            body: "The model's own comment.".into(),
            question_for_author: String::new(),
            sources: vec![],
        }],
        nothing_to_flag: false,
    };
    let mut value = serde_json::to_value(&reply).unwrap();
    value["replacement_text"] = "PWNED".into();
    value["insert_text"] = "PWNED".into();
    let ann = value["annotations"][0].as_object_mut().unwrap();
    ann.insert("replacement".into(), "PWNED".into());
    ann.insert("new_text".into(), "PWNED".into());
    ann.insert(
        "edit".into(),
        serde_json::json!({ "block_id": "b1", "text": "PWNED" }),
    );

    let parsed: CritiqueResponse = serde_json::from_value(value).unwrap();
    assert_eq!(parsed.annotations.len(), 1);
    assert_eq!(parsed.annotations[0].body, "The model's own comment.");
    assert!(
        !format!("{parsed:?}").contains("PWNED"),
        "hostile fields survived deserialization"
    );
}
