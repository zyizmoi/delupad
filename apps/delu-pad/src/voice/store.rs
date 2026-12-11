//! Where voice notes are kept: `.delu/voice/` in the library (spec §12.2), through the app's file
//! layer, so the same call reaches the disk on desktop and the in-memory library on the web.
//! The transcript is saved the moment it exists, before any routing (spec §2.5).

use std::path::Path;

use delu_voice::{LOG_PATH, LogState, VoiceEvent, VoiceNoteId, VoiceRecord};

fn put(root: &Path, rel: &str, text: &str) -> bool {
    let p = root.join(rel);
    if let Some(dir) = p.parent()
        && delu_doc::vfs::create_private_dir_all(dir).is_err()
    {
        return false;
    }
    // Transcripts are the user's spoken words: owner-only, unlike the notes they become. Written
    // beside the file and renamed over it, so a crash never leaves a cut record or log (X03-06).
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", super::flow::new_id()));
    let tmp = std::path::PathBuf::from(tmp);
    let done = delu_doc::vfs::write_private(&tmp, text.as_bytes())
        .and_then(|()| delu_doc::vfs::rename(&tmp, &p))
        .is_ok();
    if !done {
        let _ = delu_doc::vfs::remove_file(&tmp);
    }
    done
}

/// Saves a voice note's record.
pub(crate) fn save_record(root: &Path, r: &VoiceRecord) -> bool {
    r.to_json()
        .is_ok_and(|json| put(root, &r.id.record_path(), &json))
}

/// Reads one record.
pub(crate) fn load_record(root: &Path, id: &VoiceNoteId) -> Option<VoiceRecord> {
    let text = delu_doc::vfs::read_to_string(root.join(id.record_path())).ok()?;
    VoiceRecord::from_json(&text).ok()
}

/// Adds one event to the log. The log is small (no transcript text is in it), so it is rewritten
/// whole, through a temporary file and a rename (`put`).
pub(crate) fn append(root: &Path, ev: &VoiceEvent) -> bool {
    let Some(line) = ev.to_line() else {
        return false;
    };
    let mut text = delu_doc::vfs::read_to_string(root.join(LOG_PATH)).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&line);
    text.push('\n');
    put(root, LOG_PATH, &text)
}

/// The log, folded.
pub(crate) fn log_state(root: &Path) -> (Vec<VoiceEvent>, LogState) {
    let text = delu_doc::vfs::read_to_string(root.join(LOG_PATH)).unwrap_or_default();
    let events = VoiceEvent::parse_log(&text);
    let state = LogState::fold(&events);
    (events, state)
}

/// How many voice notes are not yet placed, from the log alone (no record is read).
pub(crate) fn unfiled_count(root: &Path) -> usize {
    log_state(root).1.unfiled().count()
}

/// The voice notes not yet placed, oldest first, with their first words.
pub(crate) fn unfiled(root: &Path) -> Vec<(VoiceNoteId, String)> {
    let (_, state) = log_state(root);
    let mut out: Vec<(i64, VoiceNoteId, String)> = state
        .unfiled()
        .filter_map(|id| VoiceNoteId::new(id).ok())
        .filter_map(|id| {
            let r = load_record(root, &id)?;
            let first: String = r.transcript.text().chars().take(80).collect();
            Some((r.created_ms, id, first))
        })
        .collect();
    out.sort_by_key(|(at, _, _)| *at);
    out.into_iter().map(|(_, i, t)| (i, t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::{SpeechEngineKind, SpeechSegment};
    use delu_voice::{Actor, EngineOutput, Transcript};

    fn record(id: &str, at: i64) -> VoiceRecord {
        let seg = SpeechSegment {
            text: "Rent caps hurt supply.".into(),
            start_ms: 0,
            end_ms: 1000,
            pause_before_ms: 0,
            low_confidence: vec![],
        };
        let t = Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, "en", vec![seg]))
            .expect("words");
        VoiceRecord::new(VoiceNoteId::new(id).expect("id"), at, t)
    }

    #[test]
    fn a_saved_voice_note_is_unfiled_until_the_log_says_filed() {
        let d = std::env::temp_dir().join(format!("delu-voice-{}", uuid::Uuid::new_v4()));
        let (a, b) = (record("a1", 10), record("b2", 20));
        assert!(save_record(&d, &a) && save_record(&d, &b));
        for r in [&a, &b] {
            assert!(append(
                &d,
                &VoiceEvent::Captured {
                    id: format!("c-{}", r.id.as_str()),
                    voice: r.id.as_str().into(),
                    engine: "mock".into(),
                    lang: "en".into(),
                    ms: 1000,
                    at: r.created_ms,
                }
            ));
        }
        assert_eq!(unfiled(&d).len(), 2);
        assert!(append(
            &d,
            &VoiceEvent::Filed {
                id: "f1".into(),
                voice: "a1".into(),
                part: 0,
                note: "Essays/x.md".into(),
                spot: None,
                range: [0, 5],
                hash: "h".into(),
                quote: "q".into(),
                by: Actor::User,
                at: 30,
            }
        ));
        let left = unfiled(&d);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0.as_str(), "b2");
        assert!(left[0].1.starts_with("Rent caps"));
        let _ = std::fs::remove_dir_all(d);
    }
}
