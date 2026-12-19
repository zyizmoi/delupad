//! The note-identity helpers of the front-matter editor: which text names a note's annotation log
//! (CONSTITUTION Article 7: the `delu-id:` line is Delupad's, any other `id:` is the author's).
//!
//! Written for the survivors of the second mutation run (test audit, 18 Dec 2026, proposal 10): delu-md's
//! own tests never called these directly; the app's tests did, through the bridge. Each case here pins a
//! boundary a mutant of the helper crossed unnoticed.

use delu_md::{
    identity_note_id, is_our_log_id, is_safe_note_id, is_ulid_shape, legacy_note_id, own_line_id,
};

const ULID: &str = "01B2XPQR080009Q59WX2PSCK01";

fn with(lines: &str) -> String {
    format!("---\n{lines}---\n# Title\n\nBody.\n")
}

#[test]
fn a_safe_note_id_is_a_short_file_name() {
    for ok in [
        "a",
        "A-b_c",
        "01B2XPQR080009Q59WX2PSCK01",
        "mv-0123456789abcdef",
        " padded ",
    ] {
        assert!(is_safe_note_id(ok), "{ok:?}");
    }
    let longest = "a".repeat(64);
    assert!(is_safe_note_id(&longest), "64 characters");
    assert!(!is_safe_note_id(&"a".repeat(65)), "65 characters");
    for bad in ["", "   ", "a b", "a.b", "a/b", "../x", "é", "a\nb"] {
        assert!(!is_safe_note_id(bad), "{bad:?}");
    }
}

#[test]
fn only_a_log_delupad_provably_wrote_is_ours() {
    // a timestamp-0 ULID: ten zeros, then Crockford base32
    for ours in [
        "00000000000009515GDCKH559V",
        "0000000000ABCDEFGHJKMNPQRS",
        "0000000000TVWXYZ0123456789",
        " 00000000000009515GDCKH559V ",
        "mv-0123456789abcdef",
        "mv-fedcba9876543210",
        " mv-0123456789abcdef\n",
    ] {
        assert!(is_our_log_id(ours), "{ours:?}");
    }
    for theirs in [
        "",
        "01M9XC8J7P0001N1238K0PYGFJ",  // a real timestamp
        "00000000010009515GDCKH559V",  // nine zeros, then a one
        "0000000000009515GDCKH559V",   // 25 characters
        "000000000000009515GDCKH559V", // 27 characters
        "00000000000009515GDCKH559I",  // I is not Crockford
        "00000000000009515GDCKH559L",  // L is not
        "00000000000009515GDCKH559O",  // O is not
        "00000000000009515GDCKH559U",  // U is not
        "00000000000009515gdckh559v",  // lower case
        "mv-0123456789ABCDEF",         // upper-case hex
        "mv-0123456789abcde",          // 15 hex digits
        "mv-0123456789abcdef0",        // 17
        "mv-0123456789abcdeg",         // not hex
        "mv-",
        "0123456789abcdef", // no prefix
        "MV-0123456789abcdef",
        "202401011200",
    ] {
        assert!(!is_our_log_id(theirs), "{theirs:?}");
    }
}

#[test]
fn the_ulid_shape_is_26_crockford_characters_that_do_not_overflow() {
    assert!(is_ulid_shape(ULID));
    assert!(is_ulid_shape("00000000000000000000000000"), "the smallest");
    assert!(
        is_ulid_shape("7ZZZZZZZZZZZZZZZZZZZZZZZZZ"),
        "the largest the timestamp allows"
    );
    assert!(
        !is_ulid_shape("8ZZZZZZZZZZZZZZZZZZZZZZZZZ"),
        "past the timestamp bound"
    );
    assert!(!is_ulid_shape("01B2XPQR080009Q59WX2PSCK0"), "25");
    assert!(!is_ulid_shape("01B2XPQR080009Q59WX2PSCK011"), "27");
    assert!(!is_ulid_shape(""));
    // every character class: digits and A-Z without I, L, O, U
    for c in "0123456789ABCDEFGHJKMNPQRSTVWXYZ".chars() {
        assert!(
            is_ulid_shape(&format!("01B2XPQR080009Q59WX2PSCK0{c}")),
            "{c}"
        );
    }
    for c in "ILOUabcdefghijklmnopqrstuvwxyz-_ /".chars() {
        assert!(
            !is_ulid_shape(&format!("01B2XPQR080009Q59WX2PSCK0{c}")),
            "{c}"
        );
    }
    assert!(
        !is_ulid_shape(" 01B2XPQR080009Q59WX2PSCK01"),
        "no trimming here"
    );
}

#[test]
fn the_line_delupad_writes_is_delu_id_and_only_that() {
    assert_eq!(
        own_line_id(&with("delu-id: abc-123\n")).as_deref(),
        Some("abc-123")
    );
    assert_eq!(
        own_line_id(&with("delu-id: \"quoted_id\"\n")).as_deref(),
        Some("quoted_id")
    );
    // the author's own key, whatever its shape, is not ours
    assert_eq!(own_line_id(&with(&format!("id: {ULID}\n"))), None);
    assert_eq!(own_line_id(&with("id: my-key\n")), None);
    // not a file name: not an identity
    assert_eq!(own_line_id(&with("delu-id: a b\n")), None);
    assert_eq!(own_line_id(&with("delu-id: ../x\n")), None);
    assert_eq!(own_line_id(&with("delu-id:\n")), None);
    assert_eq!(own_line_id("no front matter\n"), None);
    assert_eq!(own_line_id(""), None);
}

#[test]
fn the_legacy_line_counts_only_in_the_shape_beta_2_minted() {
    assert_eq!(
        legacy_note_id(&with(&format!("id: {ULID}\n"))).as_deref(),
        Some(ULID)
    );
    assert_eq!(
        legacy_note_id(&with(&format!("id: \"{ULID}\"\n"))).as_deref(),
        Some(ULID)
    );
    assert_eq!(
        legacy_note_id(&with("id: my-key\n")),
        None,
        "the author's own key"
    );
    assert_eq!(
        legacy_note_id(&with("id: 8ZZZZZZZZZZZZZZZZZZZZZZZZZ\n")),
        None
    );
    assert_eq!(legacy_note_id(&with("id:\n")), None);
    assert_eq!(
        legacy_note_id(&with(&format!("delu-id: {ULID}\n"))),
        None,
        "the modern line is not the legacy one"
    );
    assert_eq!(legacy_note_id("no front matter\n"), None);
}

#[test]
fn a_notes_identity_is_its_delu_id_then_a_legacy_id() {
    let both = with(&format!("id: {ULID}\ndelu-id: modern-1\n"));
    assert_eq!(
        identity_note_id(&both).as_deref(),
        Some("modern-1"),
        "delu-id wins"
    );
    assert_eq!(
        identity_note_id(&with(&format!("id: {ULID}\n"))).as_deref(),
        Some(ULID)
    );
    assert_eq!(
        identity_note_id(&with("delu-id: modern-1\n")).as_deref(),
        Some("modern-1")
    );
    // an unusable delu-id falls back to the legacy line
    let unusable = with(&format!("delu-id: a b\nid: {ULID}\n"));
    assert_eq!(identity_note_id(&unusable).as_deref(), Some(ULID));
    // the author's key is nobody's identity
    assert_eq!(identity_note_id(&with("id: my-key\n")), None);
    assert_eq!(identity_note_id("no front matter\n"), None);
}
