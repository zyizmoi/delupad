//! Confirm and undo: the one place a note is written.
//!
//! Confirming a relation writes its key into one note's frontmatter, as your own action, and
//! logs it. The functions here take ids, a relation type and two note keys. They take no text
//! from the reader: the reason and the quotes of a proposal never reach this module.

use crate::{
    Actor, EdgeId, EdgeType, GraphError, GraphStore, LinkResolver, NoteKey, RelationEvent, Wrote,
};
use delu_md::{FrontmatterEdit, RelationKey, add_relation, frontmatter_links, remove_relation};
use delu_ports::{Vault, VaultPath};

/// What to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRequest {
    /// The edge being confirmed.
    pub edge: EdgeId,
    /// The relation. Must be one of the four that can be written.
    pub ty: EdgeType,
    /// First note; for directed relations, the one that backs up or expands on the other.
    pub a: NoteKey,
    /// Second note.
    pub b: NoteKey,
    /// The note you confirm from. Used for undirected relations; ignored for directed ones.
    pub from_note: NoteKey,
    /// A unique id for the log event.
    pub eid: String,
    /// The idea in `a` this confirmation is about, when it is about one. Logged only; the
    /// frontmatter write stays note-level.
    pub a_idea: Option<crate::IdeaRef>,
    /// The idea in `b` this confirmation is about, when it is about one.
    pub b_idea: Option<crate::IdeaRef>,
    /// Now, Unix ms.
    pub now: i64,
}

/// What a confirmation did, with what undo needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Confirmed {
    /// The event appended to the log.
    pub event: RelationEvent,
    /// The splice applied to the note, or `None` if the key already listed the target.
    pub edit: Option<FrontmatterEdit>,
}

/// The wikilink text Delu writes for a note: its file name without extension, or its path
/// without extension when the name alone would open another note.
///
/// ```
/// use delu_graph::{NoteKey, StemResolver, link_text};
/// let keys = [NoteKey::new("a/Idea.md")?, NoteKey::new("b/Idea.md")?, NoteKey::new("Essay.md")?];
/// let r = StemResolver::new(keys.iter());
/// assert_eq!(link_text(&keys[2], &r), "Essay");
/// assert_eq!(link_text(&keys[1], &r), "b/Idea");
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[must_use]
pub fn link_text(key: &NoteKey, resolver: &dyn LinkResolver) -> String {
    let stem = key.title_hint();
    if resolver.resolve_name(key, stem).as_ref() == Some(key) {
        stem.to_owned()
    } else {
        key.as_str()
            .strip_suffix(".md")
            .unwrap_or(key.as_str())
            .to_owned()
    }
}

fn relation_key(ty: EdgeType) -> Result<RelationKey, GraphError> {
    ty.frontmatter_key()
        .and_then(RelationKey::parse)
        .ok_or_else(|| GraphError::Invalid {
            what: "relation",
            why: format!("{} cannot be written to a note", ty.as_str()),
        })
}

/// Removes a frontmatter block with nothing in it, which is what is left when the only key in a
/// block Delu created is taken out again.
fn drop_empty_frontmatter(text: String) -> String {
    for empty in ["---\n---\n", "---\r\n---\r\n"] {
        if let Some(rest) = text.strip_prefix(empty) {
            return rest.to_owned();
        }
    }
    text
}

async fn read_text<V: Vault>(vault: &V, note: &NoteKey) -> Result<String, GraphError> {
    let bytes = vault.read(note.path()).await?;
    String::from_utf8(bytes).map_err(|_| GraphError::Invalid {
        what: "note",
        why: "not valid UTF-8".to_owned(),
    })
}

async fn write_text<V: Vault>(vault: &V, path: &VaultPath, text: &str) -> Result<(), GraphError> {
    vault.write(path, text.as_bytes()).await?;
    Ok(())
}

/// Puts a note back to `original` after the log append failed, but only when the file
/// still holds exactly what this call wrote (`written`): an edit made since then is
/// never overwritten. A failed restore leaves the note as it is; the caller still sees
/// the append error.
async fn restore_after_failed_append<V: Vault>(
    vault: &V,
    note: &NoteKey,
    written: &str,
    original: &str,
) {
    if let Ok(current) = read_text(vault, note).await
        && current == written
    {
        let _ = write_text(vault, note.path(), original).await;
    }
}
/// Confirms a relation: edits one note's frontmatter, then appends `confirmed` to the log.
///
/// The note written is `a` for directed relations (`supports`, `expands_on`) and `from_note` for
/// undirected ones. Only that key changes. If the key already lists the target (in any form
/// that resolves to the same note) nothing is written but the confirmation is still logged. If
/// the note's frontmatter cannot be edited safely, nothing is written or logged.
///
/// # Errors
/// [`GraphError::Invalid`] for a type that is not writable or a `from_note` that is neither note;
/// [`GraphError::Frontmatter`] if the YAML cannot be edited; [`GraphError::Port`] if the vault fails.
///
/// ```
/// use delu_graph::{ConfirmRequest, EdgeId, EdgeType, GraphStore, NoteKey, StemResolver, confirm_relation};
/// use delu_ports::{MemoryVault, Vault, VaultPath};
/// use futures::executor::block_on;
///
/// let vault = MemoryVault::new();
/// let (a, b) = (NoteKey::new("Essay.md")?, NoteKey::new("Lots.md")?);
/// block_on(vault.write(a.path(), b"---\nstatus: draft\n---\nBody\n"))?;
/// let r = StemResolver::new([&a, &b].into_iter());
/// let req = ConfirmRequest { edge: EdgeId::derive(EdgeType::Supports, "Essay.md", "Lots.md", ""),
///     ty: EdgeType::Supports, a: a.clone(), b, from_note: a.clone(), eid: "e1".into(), a_idea: None, b_idea: None, now: 5 };
/// let done = block_on(confirm_relation(&vault, &GraphStore::new(&vault), &r, &req))?;
/// assert!(done.edit.is_some());
/// let text = String::from_utf8(block_on(vault.read(a.path()))?).unwrap_or_default();
/// assert_eq!(text, "---\nstatus: draft\nsupports:\n  - \"[[Lots]]\"\n---\nBody\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub async fn confirm_relation<V: Vault>(
    vault: &V,
    store: &GraphStore<'_, V>,
    resolver: &dyn LinkResolver,
    req: &ConfirmRequest,
) -> Result<Confirmed, GraphError> {
    let key = relation_key(req.ty)?;
    let (note, other) = if req.ty.is_directed() || req.from_note == req.a {
        (&req.a, &req.b)
    } else if req.from_note == req.b {
        (&req.b, &req.a)
    } else {
        return Err(GraphError::Invalid {
            what: "from_note",
            why: "is neither note of the relation".to_owned(),
        });
    };
    let target = link_text(other, resolver);
    let text = read_text(vault, note).await?;
    let listed = frontmatter_links(&text, key.as_key())
        .iter()
        .any(|t| resolver.resolve_name(note, t).as_ref() == Some(other));
    let edit = if listed {
        None
    } else {
        add_relation(&text, key, &target)?
    };
    let written = match &edit {
        Some(edit) => {
            let out = edit.apply(&text)?;
            write_text(vault, note.path(), &out).await?;
            Some(out)
        }
        None => None,
    };
    let event = RelationEvent::Confirmed {
        eid: req.eid.clone(),
        edge: req.edge.clone(),
        ty: req.ty,
        a: req.a.clone(),
        b: req.b.clone(),
        a_idea: req.a_idea.clone(),
        b_idea: req.b_idea.clone(),
        wrote: Wrote {
            note: note.clone(),
            key: key.as_key().to_owned(),
            target,
        },
        by: Actor::User,
        at: req.now,
    };
    if let Err(e) = store.append(&event).await {
        // The note already carries the key but the log does not: put the note back so
        // the file and the log never disagree about a confirmation nobody can undo.
        if let Some(out) = &written {
            restore_after_failed_append(vault, note, out, &text).await;
        }
        return Err(e);
    }
    Ok(Confirmed { event, edit })
}

/// Takes a confirmation back and logs it. With `undo` (the toast, Cmd+Z) the relation is
/// proposed again; without it ("Remove relation") it is Removed.
///
/// If the splice from [`confirm_relation`] is still in the file exactly as written, exactly
/// those bytes go and the note is byte-identical to before. If the note changed since, only
/// the list item for the target is removed. If Confirm wrote nothing (the key was already
/// there) the note is left alone.
///
/// # Errors
/// [`GraphError::Frontmatter`] or [`GraphError::Port`].
pub async fn take_back_relation<V: Vault>(
    vault: &V,
    store: &GraphStore<'_, V>,
    confirmed: &RelationEvent,
    edit: Option<&FrontmatterEdit>,
    undo: bool,
    eid: &str,
    now: i64,
) -> Result<RelationEvent, GraphError> {
    let RelationEvent::Confirmed {
        edge,
        ty,
        a,
        b,
        wrote,
        ..
    } = confirmed
    else {
        return Err(GraphError::Invalid {
            what: "event",
            why: "only a confirmation can be taken back".to_owned(),
        });
    };
    let key = RelationKey::parse(&wrote.key).ok_or_else(|| GraphError::Invalid {
        what: "key",
        why: format!("{} is not a relation key", wrote.key),
    })?;
    let mut written_back: Option<(String, String)> = None;
    if edit.is_some() || !undo {
        let text = read_text(vault, &wrote.note).await?;
        let restored = match edit.map(|e| e.undo(&text)) {
            Some(Ok(t)) => Some(t),
            _ => match remove_relation(&text, key, &wrote.target)? {
                Some(e) => Some(drop_empty_frontmatter(e.apply(&text)?)),
                None => None,
            },
        };
        if let Some(t) = restored {
            write_text(vault, wrote.note.path(), &t).await?;
            written_back = Some((t, text));
        }
    }
    let event = RelationEvent::Removed {
        eid: eid.to_owned(),
        edge: edge.clone(),
        ty: *ty,
        a: a.clone(),
        b: b.clone(),
        a_idea: confirmed.a_idea().cloned(),
        b_idea: confirmed.b_idea().cloned(),
        by: Actor::User,
        undo,
        at: now,
    };
    if let Err(e) = store.append(&event).await {
        if let Some((written, original)) = &written_back {
            restore_after_failed_append(vault, &wrote.note, written, original).await;
        }
        return Err(e);
    }
    Ok(event)
}
