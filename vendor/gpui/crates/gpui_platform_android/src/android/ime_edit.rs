//! Pure helpers of the Android IME bridge (delu): the edit a `TextInputState`
//! delivery makes, in UTF-16 units. No Android or GPUI types, so the tests here
//! build and run on the host:
//! `rustc --edition 2024 --test ime_edit.rs -o target/ime-host/ime_edit && target/ime-host/ime_edit`.
//! window.rs drives them from `dispatch_text_event`.

use std::ops::Range;

/// delu android-ime-compose-mark: the `replace_and_mark_text_in_range` call for a
/// composing delivery, or `None` to fall back to a plain replace. The replacement
/// is the whole compose span of `new_text` (UTF-16 units, like every range here);
/// the range it replaces in the handler's (previous) text is the previous compose
/// span, or the diff when composition is just starting. Handlers with a live
/// marked range replace that range and ignore the argument, so the span only
/// matters on the first composing keystroke. The diff must land inside the new
/// span: a change that also touches text outside it goes out plain, because
/// marking it would drop the outside edit.
pub(crate) fn compose_replacement(
    new_text: &str,
    prev_text_len: usize,
    prev_compose: &Option<Range<usize>>,
    new_compose: &Range<usize>,
    diff_range: &Range<usize>,
    inserted_end: usize,
    selection_start: usize,
) -> Option<(Range<usize>, String, Range<usize>)> {
    if new_compose.start > diff_range.start
        || inserted_end > new_compose.end
        || new_compose.start >= new_compose.end
        || new_compose.end > utf16_len(new_text)
    {
        return None;
    }
    let composed_utf16: Vec<u16> = new_text
        .encode_utf16()
        .skip(new_compose.start)
        .take(new_compose.end - new_compose.start)
        .collect();
    // A span that splits a surrogate pair is not a replacement anyone can apply.
    let composed = String::from_utf16(&composed_utf16).ok()?;
    let composed_len = composed_utf16.len();
    let sel = if (new_compose.start..=new_compose.end).contains(&selection_start) {
        selection_start - new_compose.start
    } else {
        composed_len
    };
    let old_range = prev_compose
        .clone()
        .filter(|r| r.start <= r.end && r.end <= prev_text_len)
        .unwrap_or_else(|| diff_range.clone());
    Some((old_range, composed, sel..sel))
}

/// delu android-ime-compose-mark: the inferred composing replacement for a
/// commit-per-letter delivery (see the call site). Returns the same triple as
/// [`compose_replacement`]: the word-so-far span in the previous text, the
/// whole word in the new text, and the caret at its end (UTF-16 units).
pub(crate) fn inferred_replacement(
    new_text: &str,
    diff_range: &Range<usize>,
    inserted: &str,
    inserted_end: usize,
    selection_start: usize,
    selection_end: usize,
) -> Option<(Range<usize>, String, Range<usize>)> {
    let word_char = |c: char| c.is_alphanumeric() || c == '\'';
    if diff_range.start != diff_range.end
        || inserted.is_empty()
        || !inserted.chars().all(word_char)
        || selection_start != selection_end
        || selection_start != inserted_end
        || inserted_end > utf16_len(new_text)
    {
        return None;
    }
    // Byte offset of inserted_end (UTF-16 units) → walk back over word chars.
    let mut end_byte = None;
    let mut units = 0usize;
    for (i, c) in new_text.char_indices() {
        if units == inserted_end {
            end_byte = Some(i);
            break;
        }
        units += c.len_utf16();
    }
    let end_byte = end_byte.or(if units == inserted_end {
        Some(new_text.len())
    } else {
        None
    })?;
    let mut start_byte = end_byte;
    for (i, c) in new_text[..end_byte].char_indices().rev() {
        if !word_char(c) {
            break;
        }
        start_byte = i;
    }
    let word_start = utf16_len(&new_text[..start_byte]);
    if word_start > diff_range.start {
        return None;
    }
    let composed = new_text[start_byte..end_byte].to_owned();
    let composed_len = utf16_len(&composed);
    Some((word_start..diff_range.start, composed, composed_len..composed_len))
}

/// Compute the UTF-16 range in `old` and the replacement text such that
/// applying `replace_text_in_range(diff_range, inserted)` to a document
/// equal to `old` produces `new`. Operates in UTF-16 code units because
/// that's the unit `PlatformInputHandler` ranges are documented in (matches
/// macOS's `NSTextInputClient` and the Android `CharSequence` surface that
/// android-activity's `TextSpan` indexes into).
pub(crate) fn utf16_diff(old: &str, new: &str) -> (Range<usize>, String) {
    let old_u16: Vec<u16> = old.encode_utf16().collect();
    let new_u16: Vec<u16> = new.encode_utf16().collect();
    let mut prefix = old_u16
        .iter()
        .zip(new_u16.iter())
        .take_while(|(a, b)| a == b)
        .count();
    // A shared high surrogate is not a shared character: keep the whole pair in the edit,
    // or the insertion starts with a lone low surrogate and decodes to nothing.
    if prefix > 0 && (0xD800..=0xDBFF).contains(&old_u16[prefix - 1]) {
        prefix -= 1;
    }
    let mut suffix = old_u16[prefix..]
        .iter()
        .rev()
        .zip(new_u16[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if suffix > 0 && (0xDC00..=0xDFFF).contains(&old_u16[old_u16.len() - suffix]) {
        suffix -= 1;
    }
    let old_end = old_u16.len() - suffix;
    let new_end = new_u16.len() - suffix;
    let inserted = String::from_utf16(&new_u16[prefix..new_end]).unwrap_or_default();
    (prefix..old_end, inserted)
}

pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// delu 0174 android-ime-superseded-echo: the IME text a push from the editor
/// just replaced, remembered for one delivery. Deliveries are snapshots of the
/// IME's buffer taken on the UI thread and applied here on ours, and a push
/// (`setTextInputState`) lands between them: a snapshot taken before the push
/// (the IME finishing its composition on Enter, after the editor already split
/// the block and pushed the new block's empty text) can reach
/// `dispatch_text_event` after the push made that snapshot the baseline again.
/// Diffed against the pushed baseline it re-inserts the whole superseded text.
/// The first delivery after a push whose text is exactly the superseded text is
/// that echo and is dropped; any other first delivery clears the memory, so a
/// genuine edit that builds on the pushed text is never held back. One slot is
/// enough: pushes are rare (Enter splits, focus moves) and echoes follow them
/// immediately.
#[derive(Default)]
pub(crate) struct SupersededEcho(Option<String>);

impl SupersededEcho {
    /// Remember `text` (the IME baseline being replaced) for the next delivery.
    pub(crate) fn supersede(&mut self, text: String) {
        self.0 = Some(text);
    }

    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    /// One-shot check for one delivery: `true` when its text is the superseded
    /// one. Cleared either way — the echo, if it exists, is the first delivery
    /// after the push, never a later one.
    pub(crate) fn take_if_echo(&mut self, new_text: &str) -> bool {
        let echo = self.0.as_deref() == Some(new_text);
        self.0 = None;
        echo
    }
}

#[cfg(test)]
mod superseded_echo_tests {
    use super::SupersededEcho;
    use super::utf16_diff;

    /// Apply one plain delivery (`utf16_diff` + splice) to a block, the way
    /// `replace_text_in_range` lands a plain edit. Pure insertions only here.
    fn apply(block: &mut String, range: std::ops::Range<usize>, inserted: &str) {
        let mut units: Vec<u16> = block.encode_utf16().collect();
        units.splice(range, inserted.encode_utf16());
        *block = String::from_utf16(&units).unwrap_or_default();
    }

    /// The recorded Pixel 7 sequence (logcat, 15 Dec 2026): a paragraph typed
    /// by hardware keys lands letter by letter, Enter arrives as a `"\n"`
    /// insertion, the editor splits the block and pushes the new block's empty
    /// text (superseding the paragraph delivery), then the IME's
    /// finish-composing delivery of that same paragraph arrives late. Without
    /// the guard it diffs against the pushed empty baseline and inserts the
    /// whole paragraph again; with it, the saved blocks are the typed text.
    #[test]
    fn replayed_enter_echo_never_reaches_the_editor() {
        let para1 = "Alpha kestrel harbor lantern meadow velvet sparrow timber";
        let para2 = "Delta quartz ribbon saddle tapestry violet walnut yellow";
        // Blocks as the editor holds them; head = caret block index.
        let mut blocks: Vec<String> = vec![String::new()];
        let mut head = 0usize;
        // The last IME baseline dispatch_text_event diffs against.
        let mut baseline = String::new();
        let mut echo = SupersededEcho::default();

        // One delivery: subject to the guard, then diffed and applied — or, for
        // the Enter insertion, split into a fresh block (the editor's on_enter).
        let deliver = |new_text: &str,
                           blocks: &mut Vec<String>,
                           head: &mut usize,
                           baseline: &mut String,
                           echo: &mut SupersededEcho| {
            if echo.take_if_echo(new_text) {
                return;
            }
            let (range, inserted) = utf16_diff(baseline, new_text);
            if inserted == "\n" {
                blocks.push(String::new());
                *head = blocks.len() - 1;
            } else {
                apply(&mut blocks[*head], range, &inserted);
            }
            *baseline = new_text.to_owned();
        };

        for para in [para1, para2] {
            // Hardware-key commits, one letter at a time.
            let mut text = String::new();
            for ch in para.chars() {
                text.push(ch);
                deliver(&text.clone(), &mut blocks, &mut head, &mut baseline, &mut echo);
            }
            // Enter: the "\n" delivery splits the block; the editor's empty new
            // block is pushed, superseding the paragraph-with-newline text.
            let entered = format!("{para}\n");
            deliver(&entered, &mut blocks, &mut head, &mut baseline, &mut echo);
            baseline = String::new();
            echo.supersede(entered.clone());
            // The late finish-composing delivery of the same text: dropped.
            deliver(&entered, &mut blocks, &mut head, &mut baseline, &mut echo);
            assert_eq!(baseline, "", "the echo must not become the baseline");
        }
        assert_eq!(
            blocks,
            vec![para1.to_owned(), para2.to_owned(), String::new()],
            "saved text must equal typed text"
        );
    }

    #[test]
    fn only_the_first_delivery_after_a_push_can_be_the_echo() {
        let mut echo = SupersededEcho::default();
        assert!(!echo.take_if_echo("anything"));
        echo.supersede("old text".to_owned());
        // A genuine edit builds on the pushed text: not the echo, and it clears
        // the memory so a later identical text is a real edit.
        assert!(!echo.take_if_echo("new text"));
        assert!(!echo.take_if_echo("old text"));
        echo.supersede("old text".to_owned());
        assert!(echo.take_if_echo("old text"));
        assert!(!echo.take_if_echo("old text"), "one-shot");
        echo.supersede("old text".to_owned());
        echo.clear();
        assert!(!echo.take_if_echo("old text"));
    }
}

#[cfg(test)]
mod compose_replacement_tests {
    use super::compose_replacement;
    use super::inferred_replacement;

    /// The second letter of a Gboard word: the span covers "ho", the diff only
    /// the new "o". The call replaces the previous span with the whole word and
    /// keeps the caret after it (android-sweep F3b).
    #[test]
    fn second_letter_replaces_the_whole_word() {
        let got = compose_replacement(
            "say ho",
            5,
            &Some(4..5),
            &(4..6),
            &(5..5),
            6,
            6,
        );
        assert_eq!(got, Some((4..5, "ho".to_owned(), 2..2)));
    }

    #[test]
    fn first_letter_replaces_the_empty_diff() {
        let got = compose_replacement("say h", 4, &None, &(4..5), &(4..4), 5, 5);
        assert_eq!(got, Some((4..4, "h".to_owned(), 1..1)));
    }

    #[test]
    fn a_change_outside_the_span_stays_plain() {
        // The diff starts before the span: marking it would drop the outside edit.
        let got = compose_replacement("acb", 2, &None, &(2..3), &(1..1), 2, 3);
        assert_eq!(got, None);
    }

    #[test]
    fn a_span_past_the_text_stays_plain() {
        let got = compose_replacement("ab", 2, &None, &(0..9), &(2..2), 2, 2);
        assert_eq!(got, None);
    }

    #[test]
    fn a_span_splitting_a_surrogate_pair_stays_plain() {
        // "a" + lone high surrogate of U+1F600: not valid UTF-16 on its own.
        let got = compose_replacement("a\u{1F600}b", 4, &None, &(0..2), &(0..0), 2, 2);
        assert_eq!(got, None);
    }

    #[test]
    fn committed_letter_infers_the_word_so_far() {
        // "say ho" from "say h": the Gboard path (no compose span ever arrives).
        let got = inferred_replacement("say ho", &(5..5), "o", 6, 6, 6);
        assert_eq!(got, Some((4..5, "ho".to_owned(), 2..2)));
        // First letter after a space infers just itself.
        let got = inferred_replacement("say h", &(4..4), "h", 5, 5, 5);
        assert_eq!(got, Some((4..4, "h".to_owned(), 1..1)));
        // An apostrophe stays inside the word.
        let got = inferred_replacement("don't", &(3..3), "'t", 5, 5, 5);
        assert_eq!(got, Some((0..3, "don't".to_owned(), 5..5)));
    }

    #[test]
    fn non_word_or_off_caret_insertions_stay_plain() {
        // Space ends the word: no inference (the editor ends the mark instead).
        assert_eq!(inferred_replacement("say ho ", &(6..6), " ", 7, 7, 7), None);
        // A replacement (suggestion commit) is not an append.
        assert_eq!(
            inferred_replacement("say house", &(4..6), "house", 9, 9, 9),
            None
        );
        // Caret not at the insertion end (mid-word edit elsewhere).
        assert_eq!(inferred_replacement("say ho", &(5..5), "o", 6, 4, 4), None);
        // Deletion is not an insertion.
        assert_eq!(inferred_replacement("say h", &(5..6), "", 5, 5, 5), None);
    }
}

#[cfg(test)]
mod utf16_diff_tests {
    use super::{utf16_diff, utf16_len};

    #[test]
    fn an_insertion_is_the_new_units() {
        assert_eq!(utf16_diff("say", "say ho"), (3..3, " ho".to_owned()));
    }

    #[test]
    fn a_deletion_has_an_empty_insertion() {
        assert_eq!(utf16_diff("say ho", "say"), (3..6, String::new()));
    }

    #[test]
    fn a_replacement_keeps_shared_prefix_and_suffix() {
        assert_eq!(utf16_diff("a cat b", "a dog b"), (2..5, "dog".to_owned()));
    }

    #[test]
    fn ranges_count_utf16_units_past_a_surrogate_pair() {
        // U+1F600 is two UTF-16 units: the insertion after it starts at 3, not 2.
        assert_eq!(utf16_diff("a\u{1F600}", "a\u{1F600}b"), (3..3, "b".to_owned()));
        assert_eq!(utf16_len("a\u{1F600}"), 3);
    }

    #[test]
    fn a_new_emoji_next_to_an_old_one_is_inserted_whole() {
        // Both emoji share their high surrogate: the diff must still yield valid text
        // that, applied to the old text, gives the new one.
        let old = "\u{1F600}";
        let new = "\u{1F600}\u{1F601}";
        let (range, inserted) = utf16_diff(old, new);
        let mut units: Vec<u16> = old.encode_utf16().collect();
        units.splice(range, inserted.encode_utf16());
        assert_eq!(String::from_utf16(&units).ok().as_deref(), Some(new));
    }

    #[test]
    fn a_changed_emoji_is_replaced_whole_not_split() {
        // U+1F600 and U+1F601 share their high surrogate. Diffing per unit left a lone
        // low surrogate as the insertion, which decoded to "" and deleted half a pair.
        let (range, inserted) = utf16_diff("a\u{1F600}b", "a\u{1F601}b");
        assert_eq!((range, inserted.as_str()), (1..3, "\u{1F601}"));
    }

    #[test]
    fn a_changed_emoji_before_a_shared_one_is_replaced_whole() {
        // U+1F600 (D83D DE00) and U+10600 (D801 DE00) share their low surrogate: the
        // suffix must not split it.
        let (range, inserted) = utf16_diff("x\u{1F600}", "x\u{10600}");
        assert_eq!((range, inserted.as_str()), (1..3, "\u{10600}"));
    }

    #[test]
    fn identical_text_is_no_edit() {
        assert_eq!(utf16_diff("same", "same"), (4..4, String::new()));
    }
}

/// Log lines must hold no note text (CONSTITUTION Article 6: logs hold no note title or
/// text; logcat is readable over adb and lands in bug reports). Each `log::*!` call in the
/// IME bridge may name the text only through `utf16_len(..)` (repo review V02-01).
#[cfg(test)]
mod no_text_in_logs {
    /// Identifiers that hold the focused block's text or a typed insertion.
    const TEXT: &[&str] = &[
        "state.text",
        "inserted",
        "new_text",
        "prev_text",
        "editor_text",
        "composed",
    ];

    /// The argument lists of every `log::<level>!(..)` call in `source`, with each
    /// `utf16_len(..)` call removed (a length is fine to log).
    fn log_args(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = source;
        while let Some(at) = rest.find("log::") {
            rest = &rest[at + "log::".len()..];
            let Some(open) = rest.find("!(") else { break };
            if !rest[..open].chars().all(|c| c.is_ascii_lowercase()) {
                continue;
            }
            let body = &rest[open + 2..];
            let mut depth = 1usize;
            let mut end = body.len();
            for (i, c) in body.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            out.push(strip_strings(&strip_lengths(&body[..end])));
            rest = &body[end..];
        }
        out
    }

    /// `args` with the contents of string literals removed (the format text may say
    /// "inserted"; only arguments carry values).
    fn strip_strings(args: &str) -> String {
        let mut out = String::new();
        let mut in_str = false;
        let mut escaped = false;
        for c in args.chars() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_str = false;
                    out.push(c);
                }
            } else {
                if c == '"' {
                    in_str = true;
                }
                out.push(c);
            }
        }
        out
    }

    fn strip_lengths(args: &str) -> String {
        let mut out = String::new();
        let mut rest = args;
        while let Some(at) = rest.find("utf16_len(") {
            out.push_str(&rest[..at]);
            let tail = &rest[at + "utf16_len(".len()..];
            let mut depth = 1usize;
            let mut end = tail.len();
            for (i, c) in tail.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            rest = &tail[end.min(tail.len())..];
        }
        out.push_str(rest);
        out
    }

    fn assert_no_text(file: &str, source: &str) {
        let args = log_args(source);
        assert!(!args.is_empty(), "{file}: no log calls found; the scan is broken");
        for call in args {
            for name in TEXT {
                assert!(
                    !call.contains(name),
                    "{file}: a log call names {name}, which holds note text: {call}"
                );
            }
        }
    }

    #[test]
    fn the_ime_bridge_never_logs_note_text() {
        assert_no_text("window.rs", include_str!("window.rs"));
    }

    #[test]
    fn the_scan_sees_a_text_argument() {
        let leaky = "log::info!(\"t={:?}\", state.text);";
        assert_eq!(log_args(leaky), ["\"\", state.text"]);
        let named = "log::info!(\"inserted {}\", n);";
        assert_eq!(log_args(named), ["\"\", n"]);
        let fine = "log::info!(\"len {}\", utf16_len(&state.text));";
        assert!(!log_args(fine)[0].contains("state.text"));
    }
}
