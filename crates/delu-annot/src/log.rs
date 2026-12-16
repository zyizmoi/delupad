//! Append-only event log (JSONL), folding and merging.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::model::{Anchor, Annotation, AnnotationId, EventId, Reply, State};
use crate::raw::{IdField, merge_jsonl};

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
    /// The note this log belongs to lives at `path` (relative to its top
    /// folder, forward slashes). Recorded when the first annotation is
    /// stored, on rename/move, and by repair adoption. Folding ignores
    /// it; older builds skip the line as unreadable. The last one by
    /// (`at`, `event_id`) is the home.
    Home {
        /// Unique event ID.
        event_id: EventId,
        /// Time, ms.
        at: i64,
        /// The note's path in its top folder.
        path: String,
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
            | Event::Home { event_id, .. }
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
            | Event::Home { at, .. }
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

/// The recorded home path of a log: the last `Home` event by
/// (`at`, `event_id`), or `None` when the log has none (older logs).
#[must_use]
pub fn home_path(events: &[Event]) -> Option<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Home { path, .. } => Some((e.at(), e.event_id(), path.as_str())),
            _ => None,
        })
        .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)))
        .map(|(_, _, p)| p)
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
            Event::Created { .. } | Event::Home { .. } => {}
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

/// Merges two JSONL logs without losing a line: union by `event_id`, sorted by (`at`, `event_id`).
/// Commutative and idempotent, so it is safe as a git `merge=union` or sync resolver.
///
/// The merge works on the raw lines (see [`merge_jsonl`]), so event types and fields this version
/// does not know, written by a newer Delu, are kept byte for byte. Lines without a usable
/// `event_id` and `at`, and lines that are not JSON, are kept too, after the others. If two lines
/// share an `event_id` with different content, the smaller one wins (deterministic).
///
/// # Errors
/// Never fails today; the `Result` is kept so a future encoding step does not change the API.
///
/// ```
/// use delu_annot::merge_logs;
/// assert_eq!(merge_logs("", "")?, "");
/// # Ok::<(), delu_annot::Error>(())
/// ```
pub fn merge_logs(a: &str, b: &str) -> Result<String, Error> {
    Ok(merge_jsonl(a, b, IdField::EventId))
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
            "{FUTURE}\n{}",
            to_jsonl_t(&[state("e2", "a", 2, State::Accepted), created("e4", "b", 3)])
        );
        let ab = merge_t(&a, &b);
        assert_eq!(ab, merge_t(&b, &a));
        assert_eq!(ab, merge_t(&ab, &ab));
        assert_eq!(ab, merge_t(&ab, &a));
        assert_eq!(merge_t(&a, &a), merge_t(&a, ""));
        assert_eq!(merge_t("", ""), "");
    }

    /// A line written by a newer Delu: an event type and fields this version does not know.
    const FUTURE: &str = r#"{"type":"highlighted","event_id":"e5","at":5,"id":"a","colour":{"h":210,"s":0.4},"tags":["x","y"],"note":"n\u00e9"}"#;
    /// Known type, extra field, odd spacing and key order: must survive byte for byte.
    const FUTURE_FIELD: &str = r#"{ "at": 4, "event_id": "e4", "type": "state_changed", "id": "a", "state": "pinned", "by_device": "phone" }"#;

    #[test]
    fn older_device_merging_a_newer_log_keeps_unknown_events_and_fields_byte_for_byte() {
        // Device B is newer and wrote events this version cannot decode.
        let b = format!(
            "{}{FUTURE_FIELD}\n{FUTURE}\n",
            to_jsonl_t(&[created("e1", "a", 1)])
        );
        // Device A is older and has its own event.
        let a = to_jsonl_t(&[created("e1", "a", 1), state("e2", "a", 2, State::Accepted)]);
        let m = merge_t(&a, &b);
        let lines: Vec<&str> = m.lines().collect();
        assert!(lines.contains(&FUTURE), "unknown event type was dropped");
        assert!(lines.contains(&FUTURE_FIELD), "unknown field was dropped");
        assert_eq!(lines.len(), 4);
        assert_eq!(m, merge_t(&b, &a));
        // merging again on either side is a no-op, so the next sync does not lose them either
        assert_eq!(merge_t(&m, &a), m);
        assert_eq!(merge_t(&m, &b), m);
    }

    #[test]
    fn unparseable_lines_are_kept_by_a_merge_too() {
        let a = format!(
            "{}half-written {{\"type\":\n",
            to_jsonl_t(&[created("e1", "a", 1)])
        );
        let m = merge_t(&a, "");
        assert!(m.contains("half-written {\"type\":\n"));
        assert_eq!(m, merge_t("", &a));
    }

    #[test]
    fn merge_same_id_conflict_is_deterministic() {
        let a = to_jsonl_t(&[state("e1", "a", 5, State::Pinned)]);
        let b = to_jsonl_t(&[state("e1", "a", 5, State::Dismissed)]);
        assert_eq!(merge_t(&a, &b), merge_t(&b, &a));
        assert_eq!(parse_jsonl(&merge_t(&a, &b)).events.len(), 1);
    }

    #[test]
    fn an_unknown_state_name_parses_as_stale_not_dropped() {
        let text = to_jsonl_t(&[created("e1", "a", 1), state("e2", "a", 2, State::Uncertain)])
            .replace("\"uncertain\"", "\"some_future_state\"");
        let parsed = parse_jsonl(&text);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert_eq!(parsed.events.len(), 2);
        assert_eq!(fold(&parsed.events)[0].state, State::Stale);
    }
}
