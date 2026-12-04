//! Append-only event log (JSONL), folding and merging.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::model::{Anchor, Annotation, AnnotationId, EventId, Reply, State};

/// One line of the sidecar file. Every event has a unique `event_id` and a time `at` (ms).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "events are short-lived; boxing would complicate the public API"
)]
pub enum Event {
    /// An annotation was created.
    Created {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// The new annotation.
        annotation: Annotation,
    },
    /// A reply was added.
    Replied {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// Annotation ID.
        id: AnnotationId,
        /// The reply.
        reply: Reply,
    },
    /// The state changed (dismissed, pinned, stale, …).
    StateChanged {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// Annotation ID.
        id: AnnotationId,
        /// New state.
        state: State,
    },
    /// The anchor moved.
    Reanchored {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// Annotation ID.
        id: AnnotationId,
        /// New anchor.
        anchor: Anchor,
    },
    /// The user rewrote the body of their own annotation (a margin note).
    Edited {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// Annotation ID.
        id: AnnotationId,
        /// The new body.
        body: String,
    },
    /// The annotation was deleted (explicitly by the user only).
    Deleted {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// Annotation ID.
        id: AnnotationId,
    },
}

impl Event {
    /// The unique event ID.
    #[must_use]
    pub fn event_id(&self) -> &EventId {
        match self {
            Event::Created { event_id, .. }
            | Event::Replied { event_id, .. }
            | Event::StateChanged { event_id, .. }
            | Event::Reanchored { event_id, .. }
            | Event::Edited { event_id, .. }
            | Event::Deleted { event_id, .. } => event_id,
        }
    }

    /// The event time in ms.
    #[must_use]
    pub fn at(&self) -> i64 {
        match self {
            Event::Created { at, .. }
            | Event::Replied { at, .. }
            | Event::StateChanged { at, .. }
            | Event::Reanchored { at, .. }
            | Event::Edited { at, .. }
            | Event::Deleted { at, .. } => *at,
        }
    }
}

/// A line that could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line number.
    pub line: usize,
    /// Parser message.
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Result of [`parse_jsonl`]: good events plus a report of skipped lines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParseResult {
    /// Events in file order.
    pub events: Vec<Event>,
    /// Malformed lines that were skipped.
    pub errors: Vec<ParseError>,
}

/// Serialises events, one JSON object per line, each ending in `\n`.
///
/// # Errors
/// Returns [`Error::Serialize`] if an event cannot be encoded as JSON.
///
/// ```
/// use delu_annot::{Event, State, parse_jsonl, to_jsonl};
/// let ev = Event::StateChanged { event_id: "e1".into(), at: 5, id: "a".into(), state: State::Pinned };
/// let text = to_jsonl(&[ev.clone()])?;
/// assert_eq!(parse_jsonl(&text).events, vec![ev]);
/// # Ok::<(), delu_annot::Error>(())
/// ```
pub fn to_jsonl(events: &[Event]) -> Result<String, Error> {
    let mut out = String::new();
    for e in events {
        out.push_str(&serde_json::to_string(e)?);
        out.push('\n');
    }
    Ok(out)
}

/// Parses JSONL, skipping blank and malformed lines (the latter are reported).
#[must_use]
pub fn parse_jsonl(text: &str) -> ParseResult {
    let mut res = ParseResult::default();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Event>(line) {
            Ok(e) => res.events.push(e),
            Err(err) => res.errors.push(ParseError {
                line: i + 1,
                message: err.to_string(),
            }),
        }
    }
    res
}

/// Replays events into the current annotations.
///
/// Events are de-duplicated by `event_id` and applied in (`at`, `event_id`) order, so the
/// result does not depend on input order. All `Created` events apply first, so clock skew can't
/// orphan a reply. Events for unknown IDs are ignored; `Deleted` removes an annotation for good.
/// Output is sorted by (`created_at`, `id`).
#[must_use]
pub fn fold(events: &[Event]) -> Vec<Annotation> {
    let mut ordered: Vec<&Event> = events.iter().collect();
    ordered.sort_by(|a, b| (a.at(), a.event_id()).cmp(&(b.at(), b.event_id())));
    let mut seen = BTreeSet::new();
    ordered.retain(|e| seen.insert(e.event_id()));
    let sorted = ordered;
    let mut map: HashMap<AnnotationId, Annotation> = HashMap::new();
    for e in &sorted {
        if let Event::Created { annotation, .. } = e {
            map.entry(annotation.id.clone())
                .or_insert_with(|| annotation.clone());
        }
    }
    let mut deleted = BTreeSet::new();
    for e in &sorted {
        match e {
            Event::Created { .. } => {}
            Event::Replied { at, id, reply, .. } => {
                if let Some(a) = map.get_mut(id)
                    && !a.replies.iter().any(|r| r.id == reply.id)
                {
                    a.replies.push(reply.clone());
                    a.updated_at = a.updated_at.max(*at);
                }
            }
            Event::StateChanged { at, id, state, .. } => {
                if let Some(a) = map.get_mut(id) {
                    a.state = *state;
                    a.updated_at = a.updated_at.max(*at);
                }
            }
            Event::Reanchored { at, id, anchor, .. } => {
                if let Some(a) = map.get_mut(id) {
                    a.anchor = anchor.clone();
                    a.updated_at = a.updated_at.max(*at);
                }
            }
            Event::Edited { at, id, body, .. } => {
                if let Some(a) = map.get_mut(id) {
                    a.body.clone_from(body);
                    a.updated_at = a.updated_at.max(*at);
                }
            }
            Event::Deleted { id, .. } => {
                deleted.insert(id.clone());
            }
        }
    }
    let mut out: Vec<Annotation> = map
        .into_values()
        .filter(|a| !deleted.contains(&a.id))
        .collect();
    for a in &mut out {
        a.replies.sort_by(|x, y| (x.at, &x.id).cmp(&(y.at, &y.id)));
    }
    out.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
    out
}

/// Merges two JSONL logs: union by `event_id`, sorted by (`at`, `event_id`), malformed lines
/// dropped. Commutative and idempotent, so it is safe as a git `merge=union` or sync resolver.
/// If two lines share an `event_id` with different content, the smaller one wins (deterministic).
///
/// # Errors
/// Returns [`Error::Serialize`] if an event cannot be re-encoded.
///
/// ```
/// use delu_annot::merge_logs;
/// assert_eq!(merge_logs("", "")?, "");
/// # Ok::<(), delu_annot::Error>(())
/// ```
pub fn merge_logs(a: &str, b: &str) -> Result<String, Error> {
    let mut by_id: BTreeMap<EventId, (i64, String)> = BTreeMap::new();
    for e in parse_jsonl(a)
        .events
        .into_iter()
        .chain(parse_jsonl(b).events)
    {
        let line = serde_json::to_string(&e)?;
        let cand = (e.at(), line);
        by_id
            .entry(e.event_id().clone())
            .and_modify(|cur| {
                if cand < *cur {
                    *cur = cand.clone();
                }
            })
            .or_insert(cand);
    }
    let mut rows: Vec<(i64, &EventId, &String)> = by_id
        .iter()
        .map(|(id, (at, line))| (*at, id, line))
        .collect();
    rows.sort();
    let mut out = String::new();
    for (_, _, line) in rows {
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::assert_is_empty)]
    use super::*;
    use crate::model::{Author, Kind};

    fn to_jsonl_t(e: &[Event]) -> String {
        to_jsonl(e).unwrap()
    }
    fn merge_t(a: &str, b: &str) -> String {
        merge_logs(a, b).unwrap()
    }
    fn ann(id: &str, at: i64) -> Annotation {
        Annotation::new(
            id,
            "n",
            Kind::Comment,
            Author::User,
            Anchor::from_range("hello world", 0, 5),
            at,
        )
    }
    fn created(eid: &str, id: &str, at: i64) -> Event {
        Event::Created {
            event_id: eid.into(),
            at,
            annotation: ann(id, at),
        }
    }
    fn state(eid: &str, id: &str, at: i64, s: State) -> Event {
        Event::StateChanged {
            event_id: eid.into(),
            at,
            id: id.into(),
            state: s,
        }
    }

    #[test]
    fn edited_replaces_the_body_and_survives_a_round_trip() {
        let edit = |eid: &str, at: i64, body: &str| Event::Edited {
            event_id: eid.into(),
            at,
            id: "a".into(),
            body: body.into(),
        };
        let evs = vec![
            created("e1", "a", 1),
            edit("e3", 3, "second"),
            edit("e2", 2, "first"),
        ];
        let folded = fold(&evs);
        assert_eq!(folded[0].body, "second");
        assert_eq!(folded[0].updated_at, 3);
        let parsed = parse_jsonl(&to_jsonl_t(&evs));
        assert!(parsed.errors.is_empty());
        assert_eq!(fold(&parsed.events), folded);
        // an edit of an unknown annotation is ignored
        assert_eq!(
            fold(&[
                created("e1", "a", 1),
                Event::Edited {
                    event_id: "x".into(),
                    at: 2,
                    id: "nope".into(),
                    body: "b".into()
                }
            ])
            .len(),
            1
        );
    }

    #[test]
    fn round_trip() {
        let evs = vec![created("e1", "a", 1), state("e2", "a", 2, State::Pinned)];
        let text = to_jsonl_t(&evs);
        assert_eq!(text.lines().count(), 2);
        let parsed = parse_jsonl(&text);
        assert!(parsed.errors.is_empty());
        assert_eq!(parsed.events, evs);
    }

    #[test]
    fn malformed_lines_skipped_and_reported() {
        let good = to_jsonl_t(&[created("e1", "a", 1)]);
        let text = format!("{good}not json\n\n{{\"type\":\"nope\"}}\n{good}");
        let p = parse_jsonl(&text);
        assert_eq!(p.events.len(), 2);
        assert_eq!(
            p.errors.iter().map(|e| e.line).collect::<Vec<_>>(),
            vec![2, 4]
        );
        assert!(p.errors[0].to_string().starts_with("line 2"));
    }

    #[test]
    fn fold_applies_in_time_order_regardless_of_input_order() {
        let evs = vec![
            state("e3", "a", 30, State::Dismissed),
            state("e2", "a", 20, State::Pinned),
            created("e1", "a", 10),
        ];
        let out = fold(&evs);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].state, State::Dismissed);
        assert_eq!(out[0].updated_at, 30);
    }

    #[test]
    fn fold_dedupes_replies_and_events() {
        let r = Reply {
            id: "r1".into(),
            author: Author::User,
            body: "x".into(),
            at: 5,
        };
        let rep = Event::Replied {
            event_id: "e2".into(),
            at: 5,
            id: "a".into(),
            reply: r.clone(),
        };
        let rep2 = Event::Replied {
            event_id: "e9".into(),
            at: 6,
            id: "a".into(),
            reply: r,
        };
        let out = fold(&[created("e1", "a", 1), rep.clone(), rep, rep2]);
        assert_eq!(out[0].replies.len(), 1);
    }

    #[test]
    fn fold_delete_and_orphans() {
        let evs = vec![
            created("e1", "a", 1),
            created("e2", "b", 2),
            Event::Deleted {
                event_id: "e3".into(),
                at: 3,
                id: "a".into(),
            },
            state("e4", "ghost", 4, State::Pinned),
        ];
        let out = fold(&evs);
        assert_eq!(
            out.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            vec!["b"]
        );
    }

    #[test]
    fn fold_clock_skew_keeps_reply() {
        let r = Reply {
            id: "r".into(),
            author: Author::User,
            body: "x".into(),
            at: 1,
        };
        let evs = vec![
            Event::Replied {
                event_id: "e1".into(),
                at: 1,
                id: "a".into(),
                reply: r,
            },
            created("e2", "a", 5),
        ];
        assert_eq!(fold(&evs)[0].replies.len(), 1);
    }

    #[test]
    fn merge_union_sorted() {
        let a = to_jsonl_t(&[created("e1", "a", 1), state("e3", "a", 3, State::Pinned)]);
        let b = to_jsonl_t(&[created("e1", "a", 1), state("e2", "a", 2, State::Accepted)]);
        let m = merge_t(&a, &b);
        let ids: Vec<String> = parse_jsonl(&m)
            .events
            .iter()
            .map(|e| e.event_id().to_string())
            .collect();
        assert_eq!(ids, vec!["e1", "e2", "e3"]);
    }

    #[test]
    fn merge_commutative_idempotent() {
        let a = to_jsonl_t(&[created("e1", "a", 1), state("e3", "a", 3, State::Pinned)]);
        let b = format!(
            "garbage\n{}",
            to_jsonl_t(&[state("e2", "a", 2, State::Accepted), created("e4", "b", 3)])
        );
        let ab = merge_t(&a, &b);
        assert_eq!(ab, merge_t(&b, &a));
        assert_eq!(ab, merge_t(&ab, &ab));
        assert_eq!(ab, merge_t(&ab, &a));
        assert_eq!(merge_t(&a, &a), merge_t(&a, ""));
        assert_eq!(merge_t("", ""), "");
    }

    #[test]
    fn merge_same_id_conflict_is_deterministic() {
        let a = to_jsonl_t(&[state("e1", "a", 5, State::Pinned)]);
        let b = to_jsonl_t(&[state("e1", "a", 5, State::Dismissed)]);
        assert_eq!(merge_t(&a, &b), merge_t(&b, &a));
        assert_eq!(parse_jsonl(&merge_t(&a, &b)).events.len(), 1);
    }
}
