//! Filing is a byte-exact splice, and it can be taken back (voice-capture §8.4 to §8.6).
//!
//! [`file_voice_note`] takes a [`Transcript`] and nothing a model wrote. Every byte of the note
//! outside the inserted range is unchanged, and [`take_back`] restores the original bytes exactly.

use std::ops::Range;

use delu_md::{escape_line_start, parse};
use serde::{Deserialize, Serialize};

use crate::error::VoiceError;
use crate::place::{Spot, after_block};
use crate::transcript::Transcript;

/// How many characters of the voice note are kept to find its block again (§8.8).
pub const QUOTE_CHARS: usize = 120;

/// What filing changed, enough to find it again and to take it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filed {
    /// The note's new text.
    pub text: String,
    /// The inserted bytes, in `text`.
    pub range: Range<usize>,
    /// A hash of the inserted bytes, checked before taking them back.
    pub hash: String,
    /// The start of the inserted words, to re-find the block after edits.
    pub quote: String,
    /// The index (in the new note's top-level blocks) of the first inserted block.
    pub first_block: Option<usize>,
}

/// A 64-bit FNV-1a hash as `f1:<hex>`. It guards against edits, not against an attacker.
pub fn hash_bytes(bytes: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("f1:{h:016x}")
}

/// The Markdown written for a transcript: its paragraphs, each with a marker at a line start
/// defused, separated by one blank line. No heading, date, tag or mark.
pub fn voice_markdown(t: &Transcript) -> String {
    t.paragraphs()
        .map(escape_line_start)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Adds the transcript to `src` at `spot`.
///
/// # Errors
/// [`VoiceError::StaleSpot`] when the spot names a block the note does not have;
/// [`VoiceError::Markdown`] when the splice fails.
///
/// ```
/// use delu_ports::{SpeechEngineKind, SpeechSegment};
/// use delu_voice::{EngineOutput, Spot, Transcript, file_voice_note, take_back};
/// let seg = SpeechSegment { text: "Rent caps hurt supply.".into(), start_ms: 0, end_ms: 1, pause_before_ms: 0, low_confidence: vec![] };
/// let t = Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, "en", vec![seg]))?;
/// let src = "# Rent\n\nFirst.\n";
/// let filed = file_voice_note(src, &t, Spot::After { block: 1 })?;
/// assert_eq!(filed.text, "# Rent\n\nFirst.\n\nRent caps hurt supply.\n");
/// assert_eq!(take_back(&filed.text, &filed)?, src);
/// # Ok::<(), delu_voice::VoiceError>(())
/// ```
pub fn file_voice_note(src: &str, t: &Transcript, spot: Spot) -> Result<Filed, VoiceError> {
    let md = voice_markdown(t);
    let doc = parse(src);
    let text = match after_block(spot) {
        Some(i) => {
            if doc.block(i).is_none() {
                return Err(VoiceError::StaleSpot);
            }
            doc.insert_block_after(src, i, &md)?
        }
        None => doc.insert_at_end(src, &md)?,
    };
    let range = inserted_range(src, &text);
    let first_block = parse(&text)
        .block_at(range.start + inserted_lead(&text, &range))
        .or_else(|| {
            // The insertion starts with line breaks; the block begins after them.
            parse(&text)
                .blocks()
                .iter()
                .find(|b| b.range.start >= range.start)
                .map(|b| b.index)
        });
    Ok(Filed {
        hash: hash_bytes(text.get(range.clone()).unwrap_or("")),
        quote: crate::words_quote(t.text()),
        range,
        text,
        first_block,
    })
}

fn inserted_lead(text: &str, range: &Range<usize>) -> usize {
    text.get(range.clone())
        .map_or(0, |s| s.len() - s.trim_start_matches(['\r', '\n']).len())
}

/// The new file for a voice note filed as a new note: the transcript and nothing else.
pub fn new_note_text(t: &Transcript) -> String {
    format!("{}\n", voice_markdown(t))
}

/// The inserted range: where `after` first differs from `before`, as long as the growth.
fn inserted_range(before: &str, after: &str) -> Range<usize> {
    let grew = after.len().saturating_sub(before.len());
    let prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    // Land on a character boundary of both texts.
    let mut start = prefix.min(before.len());
    while start > 0 && !(before.is_char_boundary(start) && after.is_char_boundary(start)) {
        start -= 1;
    }
    start..start + grew
}

/// Removes exactly the bytes [`file_voice_note`] inserted.
///
/// # Errors
/// [`VoiceError::ChangedSince`] when the bytes at the recorded range are not the ones inserted.
pub fn take_back(src: &str, filed: &Filed) -> Result<String, VoiceError> {
    let inserted = src
        .get(filed.range.clone())
        .ok_or(VoiceError::ChangedSince)?;
    if hash_bytes(inserted) != filed.hash {
        return Err(VoiceError::ChangedSince);
    }
    let head = src
        .get(..filed.range.start)
        .ok_or(VoiceError::ChangedSince)?;
    let tail = src.get(filed.range.end..).ok_or(VoiceError::ChangedSince)?;
    Ok(format!("{head}{tail}"))
}

#[cfg(test)]
mod tests {
    use delu_ports::{SpeechEngineKind, SpeechSegment};

    #[test]
    fn hash_bytes_is_fnv1a_64() {
        // The published FNV-1a 64 vectors: stored hashes depend on the exact algorithm.
        assert_eq!(super::hash_bytes(""), "f1:cbf29ce484222325");
        assert_eq!(super::hash_bytes("a"), "f1:af63dc4c8601ec8c");
        assert_eq!(super::hash_bytes("foobar"), "f1:85944171f73967e8");
    }

    use super::*;
    use crate::transcript::EngineOutput;

    fn voice(text: &str) -> Transcript {
        let seg = SpeechSegment {
            text: text.into(),
            start_ms: 0,
            end_ms: 1,
            pause_before_ms: 0,
            low_confidence: vec![],
        };
        Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, "en", vec![seg])).unwrap()
    }

    fn untouched_outside(before: &str, f: &Filed) -> bool {
        format!("{}{}", &f.text[..f.range.start], &f.text[f.range.end..]) == before
    }

    #[test]
    fn every_byte_outside_the_range_is_unchanged_and_take_back_restores_it() {
        let notes = [
            "# A\n\nFirst.\n\nSecond.\n",
            "---\ntitle: X\n---\n\nBody.\n",
            "no trailing newline",
            "",
            "---\ntitle: X\n---\n",
            "# A\r\n\r\nFirst.\r\n\r\nSecond.\r\n",
            "\u{feff}# Bom\n\nText.\n",
            "- a\n- b\n\ntail\n\n\n",
            "e\u{301}\u{301} caf\u{e9}\n\ndone\n",
        ];
        for src in notes {
            let n = parse(src).blocks().len();
            let mut spots = vec![Spot::EndOfNote];
            spots.extend((0..n).map(|b| Spot::After { block: b }));
            for spot in spots {
                let f = file_voice_note(src, &voice("Rent caps hurt supply."), spot).unwrap();
                assert!(untouched_outside(src, &f), "{src:?} {spot:?}");
                assert_eq!(take_back(&f.text, &f).unwrap(), src, "{src:?} {spot:?}");
            }
        }
    }

    #[test]
    fn the_insertion_keeps_the_notes_line_endings() {
        let f = file_voice_note("# A\r\n\r\nOne.\r\n", &voice("Two."), Spot::EndOfNote).unwrap();
        assert_eq!(f.text, "# A\r\n\r\nOne.\r\n\r\nTwo.\r\n");
    }

    #[test]
    fn spoken_markers_stay_paragraphs() {
        let f = file_voice_note(
            "# A\n\nOne.\n",
            &voice("1. we need the data"),
            Spot::EndOfNote,
        )
        .unwrap();
        assert!(f.text.ends_with("1\\. we need the data\n"));
        let doc = parse(&f.text);
        assert!(matches!(
            doc.blocks().last().unwrap().kind,
            delu_md::BlockKind::Paragraph
        ));
        assert_eq!(f.first_block, Some(2));
    }

    #[test]
    fn a_spot_in_a_changed_note_is_stale() {
        assert_eq!(
            file_voice_note("one\n", &voice("x"), Spot::After { block: 9 }),
            Err(VoiceError::StaleSpot)
        );
    }

    #[test]
    fn take_back_refuses_after_an_edit_inside() {
        let src = "# A\n\nOne.\n";
        let f = file_voice_note(src, &voice("Two words."), Spot::EndOfNote).unwrap();
        let edited = f.text.replace("Two words.", "Two words, edited.");
        assert_eq!(take_back(&edited, &f), Err(VoiceError::ChangedSince));
    }

    #[test]
    fn a_new_note_holds_the_words_and_nothing_else() {
        assert_eq!(new_note_text(&voice("Just this.")), "Just this.\n");
    }
}
