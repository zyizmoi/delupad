//! Lossless merge of append-only JSONL logs.
//!
//! A merge must not need to understand a line to keep it. A newer Delu may write event types and
//! fields this version has never heard of; an older Delu that merges the log must hand them back
//! unchanged. So the merge works on the raw lines and reads only the two things it needs to order
//! and de-duplicate: the event id and the time `at`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// Which JSON field holds the unique event id of a log's lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IdField {
    /// `"event_id"`: the annotation sidecars (`.delu/annotations/*.jsonl`).
    EventId,
    /// `"eid"`: the graph decision log (`.delu/graph/relations.jsonl`).
    Eid,
}

#[derive(Deserialize)]
struct ProbeEventId<'a> {
    #[serde(borrow)]
    event_id: Option<Cow<'a, str>>,
    at: Option<i64>,
}

#[derive(Deserialize)]
struct ProbeEid<'a> {
    #[serde(borrow)]
    eid: Option<Cow<'a, str>>,
    at: Option<i64>,
}

/// The ordering key of a line, or `None` if the line has no usable id and time.
fn key(line: &str, field: IdField) -> Option<(i64, Cow<'_, str>)> {
    if !line.trim_start().starts_with('{') {
        return None;
    }
    let (id, at) = match field {
        IdField::EventId => {
            let p: ProbeEventId<'_> = serde_json::from_str(line).ok()?;
            (p.event_id, p.at)
        }
        IdField::Eid => {
            let p: ProbeEid<'_> = serde_json::from_str(line).ok()?;
            (p.eid, p.at)
        }
    };
    Some((at?, id?))
}

/// Merges two JSONL logs without losing or rewriting any line.
///
/// - A line with an id (`field`) and an integer `at` is keyed. Keyed lines are de-duplicated by id
///   (if two lines share an id, the smaller (`at`, line bytes) wins, the same on every device) and
///   written in (`at`, id) order.
/// - Every other non-blank line (unparseable, or without an id or time) is kept as it is,
///   de-duplicated by exact bytes, after the keyed lines in byte order.
/// - Lines are copied byte for byte: unknown event types and unknown fields survive. Only blank
///   lines are dropped, and each line ends in `\n`.
///
/// The result is the same for `(a, b)` and `(b, a)`, and merging it with either input again changes
/// nothing.
///
/// ```
/// use delu_annot::{IdField, merge_jsonl};
/// let newer = r#"{"type":"from_the_future","event_id":"e2","at":2,"x":[1,2]}"#;
/// let older = r#"{"type":"state_changed","event_id":"e1","at":1}"#;
/// let m = merge_jsonl(newer, older, IdField::EventId);
/// assert_eq!(m, format!("{older}\n{newer}\n"));
/// ```
#[must_use]
pub fn merge_jsonl(a: &str, b: &str, field: IdField) -> String {
    let mut keyed: BTreeMap<Cow<'_, str>, (i64, &str)> = BTreeMap::new();
    let mut other: BTreeSet<&str> = BTreeSet::new();
    for line in a.split_terminator('\n').chain(b.split_terminator('\n')) {
        if line.trim().is_empty() {
            continue;
        }
        match key(line, field) {
            Some((at, id)) => {
                let cand = (at, line);
                keyed
                    .entry(id)
                    .and_modify(|cur| {
                        if cand < *cur {
                            *cur = cand;
                        }
                    })
                    .or_insert(cand);
            }
            None => {
                other.insert(line);
            }
        }
    }
    let mut rows: Vec<(i64, &str, &str)> = keyed
        .iter()
        .map(|(id, (at, line))| (*at, id.as_ref(), *line))
        .collect();
    rows.sort_unstable_by(|x, y| (x.0, x.1).cmp(&(y.0, y.1)));
    let cap = rows.iter().map(|r| r.2.len() + 1).sum::<usize>()
        + other.iter().map(|l| l.len() + 1).sum::<usize>();
    let mut out = String::with_capacity(cap);
    for line in rows.iter().map(|r| r.2).chain(other.iter().copied()) {
        out.push_str(line);
        out.push('\n');
    }
    out
}
