//! Property tests for the lossless merge: commutative, idempotent, and no line lost.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use delu_annot::{IdField, merge_jsonl, merge_logs};

/// Tiny deterministic generator (xorshift64*), so the tests need no extra dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One random line: known events, future events with odd fields, spacing and escapes,
/// same-id variants, lines with no id, and junk.
fn line(r: &mut Rng, idf: &str) -> String {
    let id = r.below(12);
    let at = r.below(6);
    match r.below(8) {
        0 => format!(
            r#"{{"type":"state_changed","{idf}":"e{id}","at":{at},"id":"a","state":"pinned"}}"#
        ),
        1 => format!(
            r#"{{"type":"state_changed","{idf}":"e{id}","at":{at},"id":"a","state":"dismissed"}}"#
        ),
        2 => format!(
            r#"{{"type":"future_{}","{idf}":"e{id}","at":{at},"z":[1,{{"k":"\u00e9\n"}}],"n":1.50}}"#,
            r.below(3)
        ),
        3 => format!(r#"{{ "at" : {at} , "{idf}" : "e{id}" , "extra" : null }}"#),
        4 => format!(r#"{{"type":"no_id","at":{at}}}"#),
        5 => format!(r#"{{"{idf}":"e{id}","at":"not a number"}}"#),
        6 => format!("not json {}", r.below(4)),
        _ => format!("{{\"type\":\"cut{}", r.below(3)),
    }
}

fn log(r: &mut Rng, idf: &str) -> String {
    let n = r.below(10);
    let mut s = String::new();
    for _ in 0..n {
        s.push_str(&line(r, idf));
        s.push('\n');
        if r.below(7) == 0 {
            s.push('\n');
        }
    }
    if r.below(5) == 0 {
        s.push_str(&line(r, idf)); // no trailing newline
    }
    s
}

fn lines(s: &str) -> BTreeSet<&str> {
    s.split_terminator('\n')
        .filter(|l| !l.trim().is_empty())
        .collect()
}

fn check(field: IdField, idf: &str) {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..3000 {
        let (a, b, c) = (log(&mut r, idf), log(&mut r, idf), log(&mut r, idf));
        let ab = merge_jsonl(&a, &b, field);
        assert_eq!(ab, merge_jsonl(&b, &a, field), "commutative\n{a}\n--\n{b}");
        // idempotent: a canonical log merged with itself or either input is unchanged
        assert_eq!(merge_jsonl(&ab, &ab, field), ab);
        assert_eq!(merge_jsonl(&ab, &a, field), ab);
        assert_eq!(merge_jsonl(&b, &ab, field), ab);
        let canon_a = merge_jsonl(&a, "", field);
        assert_eq!(merge_jsonl(&canon_a, &canon_a, field), canon_a);
        // associative, so any sync order converges
        let left = merge_jsonl(&ab, &c, field);
        let right = merge_jsonl(&a, &merge_jsonl(&b, &c, field), field);
        assert_eq!(left, right, "associative");
        // no line lost: every input line is in the output byte for byte, unless another line
        // with the same id won
        let out = lines(&left);
        let ids: BTreeSet<String> = out.iter().filter_map(|l| id_of(l, idf)).collect();
        for l in lines(&a).into_iter().chain(lines(&b)).chain(lines(&c)) {
            let kept =
                out.contains(l) || id_of(l, idf).is_some_and(|id| ids.contains(&id) && has_time(l));
            assert!(kept, "lost line {l:?}");
        }
        // output has no blank lines and ends in a newline
        assert!(left.is_empty() || left.ends_with('\n'));
        assert!(!left.contains("\n\n"));
    }
}

fn id_of(l: &str, idf: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(l).ok()?;
    v.get(idf)?.as_str().map(str::to_owned)
}
fn has_time(l: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(l)
        .is_ok_and(|v| v.get("at").is_some_and(serde_json::Value::is_i64))
}

#[test]
fn annotation_merge_properties() {
    check(IdField::EventId, "event_id");
}

#[test]
fn graph_style_merge_properties() {
    check(IdField::Eid, "eid");
}

#[test]
fn merge_logs_is_the_event_id_merge() {
    let a = "{\"event_id\":\"e1\",\"at\":1,\"x\":1}\n";
    assert_eq!(
        merge_logs(a, "").unwrap(),
        merge_jsonl(a, "", IdField::EventId)
    );
}
