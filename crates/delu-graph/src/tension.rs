//! Tensions: pairs of passages that cannot both be true, from the second reader's contradiction notes.
//!
//! The reader already stores each contradiction as an annotation with the quote in this note and
//! a verbatim quote from the earlier note. The graph reads those; it does not copy them anywhere,
//! so there is one source of truth. A quote that cannot be found in its note is dropped, so every
//! tension edge is grounded.

use crate::extract::ground;
use crate::{
    Edge, EdgeId, EdgeType, Evidence, GraphData, NoteKey, NoteTexts, Origin, Reason, Status, Weight,
};
use delu_annot::{Annotation, Confidence, Kind, NoteId, State};
use delu_md::Document;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Adds a [`EdgeType::PullsAgainst`] edge for every contradiction annotation whose two quotes
/// are found. `key_of` maps an annotation's note id to the note. Returns how many edges exist
/// afterwards for the annotations given.
///
/// ```
/// use delu_annot::{Anchor, Annotation, Author, Kind, SourceQuote};
/// use delu_graph::{GraphData, NoteKey, TextIndex, NoteSource, add_tensions};
///
/// let a = NoteKey::new("Essay.md")?;
/// let b = NoteKey::new("Flat hunt.md")?;
/// let texts = vec![
///     NoteSource::new(a.clone(), "I would happily rent a flat without one."),
///     NoteSource::new(b.clone(), "No off-street parking is a dealbreaker."),
/// ];
/// let mut g = GraphData::default();
/// g.add_note(a.clone(), "Essay", 8, 1, false);
/// g.add_note(b.clone(), "Flat hunt", 6, 2, false);
/// let mut ann = Annotation::new("an1", "n-essay", Kind::Contradiction,
///     Author::Ai { model: "mock".into() }, Anchor::from_range(&texts[0].text, 0, 40), 1);
/// ann.sources.push(SourceQuote { note_id: "n-flat".into(), block_id: "b0".into(),
///     quote: "No off-street parking is a dealbreaker.".into() });
/// let key_of = |id: &delu_annot::NoteId| match id.as_str() {
///     "n-essay" => Some(a.clone()),
///     "n-flat" => Some(b.clone()),
///     _ => None,
/// };
/// assert_eq!(add_tensions(&mut g, &[ann], &key_of, &TextIndex::new(&texts)), 1);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
pub fn add_tensions(
    data: &mut GraphData,
    annotations: &[Annotation],
    key_of: &dyn Fn(&NoteId) -> Option<NoteKey>,
    texts: &dyn NoteTexts,
) -> usize {
    let mut docs: HashMap<NoteKey, Document> = HashMap::new();
    let mut added = 0;
    for ann in annotations.iter().filter(|a| a.kind == Kind::Contradiction) {
        let Some(src) = ann.sources.first() else {
            continue;
        };
        let (Some(ka), Some(kb)) = (key_of(&ann.note_id), key_of(&src.note_id)) else {
            continue;
        };
        if ka == kb {
            continue;
        }
        let (Some(ta), Some(tb)) = (texts.text(&ka), texts.text(&kb)) else {
            continue;
        };
        let (Some(na), Some(nb)) = (data.note_id(&ka), data.note_id(&kb)) else {
            continue;
        };
        for (k, t) in [(&ka, ta), (&kb, tb)] {
            docs.entry(k.clone()).or_insert_with(|| delu_md::parse(t));
        }
        let (Some(da), Some(db)) = (docs.get(&ka), docs.get(&kb)) else {
            continue;
        };
        let (Some((ba, aa)), Some((bb, ab))) = (
            ground(ta, da, &ann.anchor.exact),
            ground(tb, db, &src.quote),
        ) else {
            continue;
        };
        let mut pair = [aa.exact.clone(), ab.exact.clone()];
        pair.sort();
        let mut h = Sha256::new();
        h.update(pair[0].as_bytes());
        h.update([0]);
        h.update(pair[1].as_bytes());
        let key = h.finalize().iter().take(8).fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        });
        let id = EdgeId::derive(EdgeType::PullsAgainst, ka.as_str(), kb.as_str(), &key);
        let status = match ann.state {
            State::Dismissed => Status::Dismissed,
            State::Accepted => Status::Confirmed,
            State::Stale | State::Uncertain | State::Detached => Status::Stale,
            _ => Status::Live,
        };
        // A low answer is never a relation (§3): it can stay a margin note, but it is no
        // line and no count. One the person answered is kept, so it is not asked again.
        if ann.confidence == Some(Confidence::Low)
            && !matches!(status, Status::Dismissed | Status::Confirmed)
        {
            continue;
        }
        if let Some(existing) = data.edge_mut(&id) {
            if status == Status::Dismissed {
                existing.status = status;
            }
            continue;
        }
        let mut e = Edge::new(EdgeType::PullsAgainst, na, nb, Origin::Reader, id);
        e.status = status;
        e.weight = Weight::new(match ann.confidence {
            Some(Confidence::High) => 1.0,
            Some(Confidence::Low) => 0.4,
            _ => 0.7,
        });
        e.evidence = vec![
            Evidence {
                note: ka.clone(),
                block: ba,
                anchor: aa,
                cut: false,
            },
            Evidence {
                note: kb.clone(),
                block: bb,
                anchor: ab,
                cut: false,
            },
        ];
        e.at = ann.created_at;
        e.model = match &ann.author {
            delu_annot::Author::Ai { model } => Some(model.clone()),
            _ => None,
        };
        e.basis = format!(
            "{:016x}{:016x}",
            crate::content_hash(ta),
            crate::content_hash(tb)
        );
        e.reason = ann
            .question_for_author
            .as_deref()
            .and_then(|q| Reason::new(q.lines().next().unwrap_or_default()).ok());
        added += usize::from(data.add_edge(e));
    }
    added
}
