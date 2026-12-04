//! Strategy, naming, gitattributes and annotation log merging.

use delu_annot::{Anchor, Annotation, Author, Event, Kind, to_jsonl};
use delu_sync::{
    MergeStrategy, classify, conflict_copy_name, gitattributes, merge_annotation_logs,
};

fn ann(id: &str, at: i64) -> String {
    let a = Annotation::new(
        id,
        "n",
        Kind::Comment,
        Author::User,
        Anchor::from_range("hello world", 0, 5),
        at,
    );
    to_jsonl(&[Event::Created {
        event_id: format!("ev-{id}").into(),
        at,
        annotation: a,
    }])
    .expect("serialise")
}

#[test]
fn annotation_merge_keeps_events_a_newer_device_wrote() {
    let future = r#"{"type":"highlighted","event_id":"e9","at":9,"colour":{"h":210},"tags":["x"]}"#;
    let newer = format!("{}\n{future}\n", ann("a", 1).trim_end());
    let older = ann("b", 2);
    let merged = merge_annotation_logs(&older, &newer).expect("merge");
    assert!(merged.lines().any(|l| l == future));
    assert_eq!(
        merge_annotation_logs(&newer, &older).expect("merge"),
        merged
    );
    assert_eq!(
        merge_annotation_logs(&merged, &newer).expect("merge"),
        merged
    );
}

#[test]
fn log_union_dedupes_by_event_id() {
    let a = format!("{}{}", ann("a1", 1), ann("a2", 2));
    let b = format!("{}{}", ann("a2", 2), ann("a3", 3));
    let merged = merge_annotation_logs(&a, &b).expect("merge");
    assert_eq!(merged.lines().count(), 3);
    assert_eq!(merge_annotation_logs(&b, &a).expect("merge"), merged);
    assert_eq!(merge_annotation_logs(&merged, &a).expect("merge"), merged);
}

#[test]
fn log_union_of_empty() {
    assert_eq!(merge_annotation_logs("", "").expect("merge"), "");
}

#[test]
fn classify_by_path() {
    assert_eq!(classify("Notes/Plan.md"), MergeStrategy::Markdown3Way);
    assert_eq!(
        classify("vault/.delu/annotations/abc.jsonl"),
        MergeStrategy::JsonlUnion
    );
    assert_eq!(classify(".delu/format.json"), MergeStrategy::EpochMax);
    assert_eq!(classify("assets/pic.png"), MergeStrategy::ConflictCopy);
    assert_eq!(classify(".delu/config.toml"), MergeStrategy::ConflictCopy);
}

#[test]
fn format_files_keep_the_larger_epoch_both_ways() {
    let (one, two) = (r#"{"epoch":1}"#, r#"{"epoch":2}"#);
    let merged = delu_sync::merge_format_files(one, two).expect("merge");
    assert_eq!(
        merged,
        delu_sync::merge_format_files(two, one).expect("merge")
    );
    assert_eq!(
        delu_annot::parse_format(&merged).map(delu_annot::Epoch::get),
        Ok(2)
    );
    assert!(delu_sync::merge_format_files("not json", one).is_err());
}

#[test]
fn copy_names() {
    assert_eq!(
        conflict_copy_name("Note.md", "laptop", "2026-12-04"),
        "Note (conflict 2026-12-04 laptop).md"
    );
    assert_eq!(
        conflict_copy_name("img/cat.final.png", "phone", "2026-12-04"),
        "img/cat.final (conflict 2026-12-04 phone).png"
    );
}

#[test]
fn gitattributes_rule() {
    assert!(
        gitattributes()
            .lines()
            .any(|l| l == ".delu/annotations/*.jsonl merge=union")
    );
}
