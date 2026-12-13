//! Confirm and undo through a vault.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::float_cmp,
    clippy::assert_is_empty,
    clippy::items_after_statements
)]

use delu_graph::{
    ConfirmRequest, Decisions, EdgeId, EdgeType, GraphStore, NoteKey, Status, StemResolver,
    confirm_relation, take_back_relation,
};
use delu_ports::{MemoryVault, Vault};
use futures::executor::block_on;

fn setup(a_text: &str) -> (MemoryVault, NoteKey, NoteKey, StemResolver) {
    let vault = MemoryVault::new();
    let (a, b) = (
        NoteKey::new("Essay.md").unwrap(),
        NoteKey::new("Lots.md").unwrap(),
    );
    block_on(vault.write(a.path(), a_text.as_bytes())).unwrap();
    block_on(vault.write(b.path(), b"# Lots\n")).unwrap();
    let r = StemResolver::new([&a, &b].into_iter());
    (vault, a, b, r)
}

fn req(ty: EdgeType, a: &NoteKey, b: &NoteKey, from: &NoteKey, eid: &str) -> ConfirmRequest {
    ConfirmRequest {
        edge: EdgeId::derive(ty, a.as_str(), b.as_str(), ""),
        ty,
        a: a.clone(),
        b: b.clone(),
        from_note: from.clone(),
        eid: eid.into(),
        a_idea: None,
        b_idea: None,
        now: 10,
    }
}

fn text(v: &MemoryVault, k: &NoteKey) -> String {
    String::from_utf8(block_on(v.read(k.path())).unwrap()).unwrap()
}

#[test]
fn confirm_then_undo_restores_every_byte_and_logs_both() {
    let src = "---\r\n# keep me\r\ntags: [a]\r\n---\r\nBody\r\n";
    let (vault, a, b, r) = setup(src);
    let store = GraphStore::new(&vault);
    let done = block_on(confirm_relation(
        &vault,
        &store,
        &r,
        &req(EdgeType::Supports, &a, &b, &a, "e1"),
    ))
    .unwrap();
    assert_eq!(
        text(&vault, &a),
        "---\r\n# keep me\r\ntags: [a]\r\nsupports:\r\n  - \"[[Lots]]\"\r\n---\r\nBody\r\n"
    );
    assert_eq!(
        text(&vault, &b),
        "# Lots\n",
        "the other note is never written"
    );
    let removed = block_on(take_back_relation(
        &vault,
        &store,
        &done.event,
        done.edit.as_ref(),
        true,
        "e2",
        20,
    ))
    .unwrap();
    assert_eq!(text(&vault, &a), src);
    let d = block_on(store.decisions()).unwrap();
    assert_eq!(d.events().len(), 2);
    assert!(matches!(
        removed,
        delu_graph::RelationEvent::Removed { undo: true, .. }
    ));
    assert_eq!(d.iter().next().unwrap().status, Status::Live);
}

#[test]
fn directed_relations_write_to_a_even_when_confirmed_from_b() {
    let (vault, a, b, r) = setup("Body\n");
    let store = GraphStore::new(&vault);
    block_on(confirm_relation(
        &vault,
        &store,
        &r,
        &req(EdgeType::ExpandsOn, &a, &b, &b, "e1"),
    ))
    .unwrap();
    assert!(text(&vault, &a).contains("expands_on:\n  - \"[[Lots]]\""));
    assert_eq!(text(&vault, &b), "# Lots\n");
}

#[test]
fn undirected_relations_write_to_the_note_confirmed_from() {
    let (vault, a, b, r) = setup("Body\n");
    let store = GraphStore::new(&vault);
    block_on(confirm_relation(
        &vault,
        &store,
        &r,
        &req(EdgeType::PullsAgainst, &a, &b, &b, "e1"),
    ))
    .unwrap();
    assert_eq!(
        text(&vault, &b),
        "---\npulls_against:\n  - \"[[Essay]]\"\n---\n# Lots\n"
    );
    assert_eq!(text(&vault, &a), "Body\n");
}

#[test]
fn a_second_confirm_writes_nothing_and_undo_leaves_the_users_key() {
    let (vault, a, b, r) = setup("---\nsupports:\n  - \"[[lots]]\"\n---\n");
    let store = GraphStore::new(&vault);
    let before = text(&vault, &a);
    let done = block_on(confirm_relation(
        &vault,
        &store,
        &r,
        &req(EdgeType::Supports, &a, &b, &a, "e1"),
    ))
    .unwrap();
    assert!(done.edit.is_none());
    assert_eq!(text(&vault, &a), before);
    block_on(take_back_relation(
        &vault,
        &store,
        &done.event,
        done.edit.as_ref(),
        true,
        "e2",
        20,
    ))
    .unwrap();
    assert_eq!(
        text(&vault, &a),
        before,
        "undo never removes what the user typed"
    );
}

#[test]
fn undo_after_the_user_edited_elsewhere_removes_only_the_item() {
    let (vault, a, b, r) = setup("---\ntags: [a]\n---\nBody\n");
    let store = GraphStore::new(&vault);
    let done = block_on(confirm_relation(
        &vault,
        &store,
        &r,
        &req(EdgeType::Supports, &a, &b, &a, "e1"),
    ))
    .unwrap();
    let edited = text(&vault, &a).replace("Body", "Body, longer now");
    block_on(vault.write(a.path(), edited.as_bytes())).unwrap();
    block_on(take_back_relation(
        &vault,
        &store,
        &done.event,
        done.edit.as_ref(),
        true,
        "e2",
        20,
    ))
    .unwrap();
    assert_eq!(text(&vault, &a), "---\ntags: [a]\n---\nBody, longer now\n");
}

#[test]
fn remove_relation_later_logs_removed_and_is_not_proposed_again() {
    let (vault, a, b, r) = setup("Body\n");
    let store = GraphStore::new(&vault);
    let done = block_on(confirm_relation(
        &vault,
        &store,
        &r,
        &req(EdgeType::Supports, &a, &b, &a, "e1"),
    ))
    .unwrap();
    block_on(take_back_relation(
        &vault,
        &store,
        &done.event,
        None,
        false,
        "e2",
        30,
    ))
    .unwrap();
    assert_eq!(text(&vault, &a), "Body\n");
    let d: Decisions = block_on(store.decisions()).unwrap();
    assert_eq!(d.iter().next().unwrap().status, Status::Removed);
}

#[test]
fn types_that_are_derived_cannot_be_confirmed_and_bad_yaml_writes_nothing() {
    let (vault, a, b, r) = setup("---\nsupports: |\n  block\n---\n");
    let store = GraphStore::new(&vault);
    assert!(
        block_on(confirm_relation(
            &vault,
            &store,
            &r,
            &req(EdgeType::SimilarTo, &a, &b, &a, "e1")
        ))
        .is_err()
    );
    let before = text(&vault, &a);
    assert!(
        block_on(confirm_relation(
            &vault,
            &store,
            &r,
            &req(EdgeType::Supports, &a, &b, &a, "e2")
        ))
        .is_err()
    );
    assert_eq!(text(&vault, &a), before);
    assert!(
        block_on(store.load()).unwrap().events.is_empty(),
        "nothing logged on failure"
    );
    let c = NoteKey::new("Other.md").unwrap();
    assert!(
        block_on(confirm_relation(
            &vault,
            &store,
            &r,
            &req(EdgeType::SameQuestion, &a, &b, &c, "e3")
        ))
        .is_err()
    );
}

/// A vault whose log appends always fail: the note write succeeds, the log does not.
struct AppendFails(MemoryVault);

impl Vault for AppendFails {
    fn list<'a>(
        &'a self,
        prefix: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<Vec<delu_ports::VaultPath>, delu_ports::PortError>> {
        self.0.list(prefix)
    }

    fn read<'a>(
        &'a self,
        path: &'a delu_ports::VaultPath,
    ) -> delu_ports::PortFuture<'a, Result<Vec<u8>, delu_ports::PortError>> {
        self.0.read(path)
    }

    fn write<'a>(
        &'a self,
        path: &'a delu_ports::VaultPath,
        bytes: &'a [u8],
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        self.0.write(path, bytes)
    }

    fn append<'a>(
        &'a self,
        path: &'a delu_ports::VaultPath,
        _bytes: &'a [u8],
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        let _ = path;
        Box::pin(async { Err(delu_ports::PortError::Io("disk full".into())) })
    }

    fn remove<'a>(
        &'a self,
        path: &'a delu_ports::VaultPath,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        self.0.remove(path)
    }

    fn rename<'a>(
        &'a self,
        from: &'a delu_ports::VaultPath,
        to: &'a delu_ports::VaultPath,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        self.0.rename(from, to)
    }

    fn stat<'a>(
        &'a self,
        path: &'a delu_ports::VaultPath,
    ) -> delu_ports::PortFuture<'a, Result<delu_ports::Meta, delu_ports::PortError>> {
        self.0.stat(path)
    }
}

#[test]
fn a_failed_log_append_puts_the_note_back() {
    let (inner, a, b, r) = setup("---\nstatus: draft\n---\nBody\n");
    let vault = AppendFails(inner);
    let store = GraphStore::new(&vault);
    let before = String::from_utf8(block_on(vault.0.read(a.path())).unwrap()).unwrap();
    assert!(
        block_on(confirm_relation(
            &vault,
            &store,
            &r,
            &req(EdgeType::Supports, &a, &b, &a, "e1")
        ))
        .is_err()
    );
    let after = String::from_utf8(block_on(vault.0.read(a.path())).unwrap()).unwrap();
    assert_eq!(after, before, "the confirmed key was taken back out");
    let _ = (a, b);
}
