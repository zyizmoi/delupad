//! What the person wrote in a comment comes back from the files byte for byte, and a damaged
//! line costs that line alone.
#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use std::collections::HashMap;

use delu_annot::{
    Anchor, Annotation, Author, Event, EvidenceRecord, Kind, Reply, SourceQuote, State,
    parse_evidence_index, parse_jsonl, render_evidence_index, to_jsonl,
};
use proptest::prelude::*;

/// Any text: line breaks of every kind, quotes, control characters.
fn text() -> impl Strategy<Value = String> {
    prop_oneof![any::<String>(), "[\n\r\t\u{2028}\u{feff}\\\"{}a ]{0,12}",]
}

fn author() -> impl Strategy<Value = Author> {
    prop_oneof![
        Just(Author::User),
        text().prop_map(|model| Author::Ai { model }),
    ]
}

fn state() -> impl Strategy<Value = State> {
    prop::sample::select(vec![
        State::Open,
        State::Accepted,
        State::Dismissed,
        State::Pinned,
        State::Stale,
        State::Uncertain,
        State::Detached,
    ])
}

fn anchor() -> impl Strategy<Value = Anchor> {
    (
        text(),
        text(),
        text(),
        any::<(usize, usize)>(),
        prop::option::of(text()),
    )
        .prop_map(|(exact, prefix, suffix, (start, end), block_hash)| Anchor {
            exact,
            prefix,
            suffix,
            start,
            end,
            block_hash,
        })
}

fn reply() -> impl Strategy<Value = Reply> {
    (text(), author(), text(), any::<i64>()).prop_map(|(id, author, body, at)| Reply {
        id: id.into(),
        author,
        body,
        at,
    })
}

fn annotation() -> impl Strategy<Value = Annotation> {
    (
        (text(), text(), author(), anchor(), any::<i64>()),
        (text(), text(), prop::option::of(text()), state()),
        prop::collection::vec(reply(), 0..3),
        prop::collection::vec((text(), text(), text()), 0..2),
    )
        .prop_map(
            |((id, note, author, anchor, at), (title, body, question, state), replies, sources)| {
                let mut a = Annotation::new(id, note, Kind::Comment, author, anchor, at);
                a.title = title;
                a.body = body;
                a.question_for_author = question;
                a.state = state;
                a.replies = replies;
                a.sources = sources
                    .into_iter()
                    .map(|(note, block, quote)| SourceQuote {
                        note_id: note.into(),
                        block_id: block.into(),
                        quote,
                    })
                    .collect();
                a
            },
        )
}

fn event() -> impl Strategy<Value = Event> {
    let at = || (text(), any::<i64>());
    prop_oneof![
        (at(), annotation()).prop_map(|((e, at), annotation)| Event::Created {
            event_id: e.into(),
            at,
            annotation,
        }),
        (at(), text(), reply()).prop_map(|((e, at), id, reply)| Event::Replied {
            event_id: e.into(),
            at,
            id: id.into(),
            reply,
        }),
        (at(), text(), state()).prop_map(|((e, at), id, state)| Event::StateChanged {
            event_id: e.into(),
            at,
            id: id.into(),
            state,
        }),
        (at(), text(), anchor()).prop_map(|((e, at), id, anchor)| Event::Reanchored {
            event_id: e.into(),
            at,
            id: id.into(),
            anchor,
        }),
        (at(), text(), text()).prop_map(|((e, at), id, body)| Event::Edited {
            event_id: e.into(),
            at,
            id: id.into(),
            body,
        }),
        (at(), text()).prop_map(|((e, at), path)| Event::Home {
            event_id: e.into(),
            at,
            path,
        }),
        (at(), text()).prop_map(|((e, at), id)| Event::Deleted {
            event_id: e.into(),
            at,
            id: id.into(),
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_comment_log_reads_back_what_was_written(events in prop::collection::vec(event(), 0..5)) {
        let text = to_jsonl(&events).unwrap();
        prop_assert_eq!(text.matches('\n').count(), events.len(), "one line each");
        let read = parse_jsonl(&text);
        prop_assert!(read.errors.is_empty(), "{:?}", read.errors);
        prop_assert_eq!(read.events, events);
    }

    /// A line torn by a power cut, or overwritten with junk, takes no other comment with it.
    #[test]
    fn a_damaged_line_costs_that_line_alone(
        events in prop::collection::vec(event(), 1..5),
        which in any::<prop::sample::Index>(),
        cut in any::<prop::sample::Index>(),
        junk in "[^\n]{0,20}",
    ) {
        let text = to_jsonl(&events).unwrap();
        let mut lines: Vec<&str> = text.lines().collect();
        let which = which.index(lines.len());
        let line = lines[which];
        let mut at = cut.index(line.len());
        while !line.is_char_boundary(at) {
            at -= 1;
        }
        // A cut object never reads; the junk behind it keeps it from being valid by chance.
        let damaged = format!("{}\u{1}{junk}", &line[..at]);
        lines[which] = &damaged;
        let read = parse_jsonl(&lines.join("\n"));
        let mut kept = events.clone();
        kept.remove(which);
        prop_assert_eq!(read.events, kept);
    }

    #[test]
    fn an_evidence_index_reads_back_what_was_written(
        map in prop::collection::hash_map(
            text(),
            (text(), any::<(u64, u64, u64)>(), text()).prop_map(
                |(home, (dev, ino, created_nanos), fingerprint)| EvidenceRecord {
                    home,
                    dev,
                    ino,
                    created_nanos,
                    fingerprint,
                },
            ),
            0..5,
        ),
        noise in any::<String>(),
    ) {
        let text = render_evidence_index(&map);
        prop_assert_eq!(&parse_evidence_index(&text), &map);
        // Junk before the lines is skipped.
        let read: HashMap<_, _> = parse_evidence_index(&format!("{}\n{text}", noise.replace('{', "")));
        prop_assert_eq!(read, map);
    }
}
