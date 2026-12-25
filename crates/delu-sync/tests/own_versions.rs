//! Which of a pair's two versions a device's own earlier text shows (docs/spec/sync-clash-and-caret.md
//! §2.4). Named cases; `merge_pairs.rs` asks the same of random merges.

use delu_sync::{CLASH_ALSO, CLASH_CLOSE, CLASH_OPEN, OwnVersion, merge_markdown, own_versions};

fn pair(first: &str, second: &str) -> String {
    format!("{CLASH_OPEN}\n{first}\n{CLASH_ALSO}\n{second}\n{CLASH_CLOSE}")
}

fn own(mine: &str, theirs: &str) -> OwnVersion {
    OwnVersion {
        mine: mine.into(),
        theirs: theirs.into(),
    }
}

/// What a device that held `before` finds when `after` arrives.
fn found(before: &str, after: &str) -> Vec<OwnVersion> {
    own_versions(before, after, true)
}

#[test]
fn each_device_knows_its_own_words_in_both_name_orders() {
    let base = "# Plan\n\nThe ferry leaves at noon. The board is there.\n";
    let ours = "# Plan\n\nThe ferry leaves at dusk. The board is there.\n";
    let theirs = "# Plan\n\nThe ferry leaves at ten. The board is there.\n";
    let (mine, other) = ("The ferry leaves at dusk.", "The ferry leaves at ten.");
    for names in [("laptop", "phone"), ("phone", "laptop")] {
        let merged = merge_markdown(base, ours, theirs, names).text;
        assert_eq!(found(ours, &merged), [own(mine, other)], "{merged}");
        assert_eq!(found(theirs, &merged), [own(other, mine)], "{merged}");
    }
}

#[test]
fn a_device_that_wrote_neither_knows_neither() {
    let after = format!("{}\n", pair("Dawn.", "Dusk."));
    assert_eq!(found("Noon.\n", &after), []);
}

#[test]
fn a_device_that_holds_both_knows_neither() {
    let after = format!("{}\n", pair("Dawn.", "Dusk."));
    assert_eq!(found("Dawn.\n\nDusk.\n", &after), []);
}

#[test]
fn a_version_inside_the_other_is_told_apart() {
    let after = format!("{}\n", pair("We left.", "We left. Then it rained."));
    assert_eq!(
        found("We left.\n", &after),
        [own("We left.", "We left. Then it rained.")]
    );
    assert_eq!(
        found("We left. Then it rained.\n", &after),
        [own("We left. Then it rained.", "We left.")]
    );
}

#[test]
fn the_same_words_elsewhere_in_the_note_do_not_count() {
    // "Yes." stands in an answer the merge left alone, on both sides of it.
    let before = "Yes.\n\nNo.\n";
    let after = format!("Yes.\n\n{}\n", pair("No.", "Yes."));
    assert_eq!(found(before, &after), [own("No.", "Yes.")]);
}

#[test]
fn a_pair_that_was_there_is_not_told_again() {
    let held = format!("Dawn.\n\n{}\n", pair("Dawn.", "Dusk."));
    assert_eq!(found(&held, &held), []);
}

#[test]
fn line_endings_do_not_hide_a_version() {
    let after = format!("{}\n", pair("One\nline.", "Two\nlines."));
    assert_eq!(
        found("One\r\nline.\r\n", &after),
        [own("One\nline.", "Two\nlines.")]
    );
}

#[test]
fn a_deleted_version_is_ours_only_in_a_library_that_never_had_a_third_device() {
    let after = format!("Head.\n\n{}\n", pair("", "Rewritten."));
    // This device deleted the paragraph: its text holds neither.
    assert_eq!(
        own_versions("Head.\n", &after, true),
        [own("", "Rewritten.")]
    );
    assert_eq!(own_versions("Head.\n", &after, false), []);
    // This device wrote the words: the other one deleted them.
    for never_a_third in [true, false] {
        assert_eq!(
            own_versions("Head.\n\nRewritten.\n", &after, never_a_third),
            [own("Rewritten.", "")]
        );
    }
    // A note that was not there before says nothing.
    assert_eq!(own_versions("", &after, true), []);
}

#[test]
fn a_property_is_told_by_its_line() {
    let after =
        format!("---\nmood: calm\n---\n{CLASH_OPEN}\nmood: bright\n{CLASH_CLOSE}\n\nWords.\n");
    assert_eq!(
        found("---\nmood: calm\n---\n\nWords.\n", &after),
        [own("mood: calm", "mood: bright")]
    );
    assert_eq!(
        found("---\nmood: bright\n---\n\nmood: calm\n", &after),
        [own("mood: bright", "mood: calm")]
    );
    assert_eq!(found("---\nmood: grey\n---\n\nWords.\n", &after), []);
}
