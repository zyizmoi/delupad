//! The Settings › Voice choices (docs/spec/specs/voice-capture.md §12.4). Everything that costs
//! power, tokens or privacy is off by default.

use serde::{Deserialize, Serialize};

#[cfg_attr(
    not(feature = "voice"),
    allow(
        dead_code,
        reason = "only the Voice settings page offers these lengths"
    )
)]
/// Longest voice note the picker offers, in minutes (spec §5.5).
pub(crate) const LENGTHS: [u8; 4] = [2, 5, 10, 30];

/// What the person chose for voice capture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoicePrefs {
    /// "Put voice notes straight into Inbox": the card is skipped (spec §7.6). Off by default.
    pub quick_inbox: bool,
    /// Keep the recording after the text is ready. Off by default; the web build never keeps audio.
    pub keep_audio: bool,
    /// "Leave out um and uh": a fixed local word list (spec §6.3). Off by default.
    pub remove_fillers: bool,
    /// Delu may suggest a title for a new note (spec §7.5).
    pub suggest_title: bool,
    /// Ask your model which note it belongs in, when AI is on (spec §7.3).
    pub ai_routing: bool,
    /// The browser's own cloud recognition was agreed to on this device (spec §6.2).
    pub cloud_consent: bool,
    /// Delu reads the filed text like a settled paragraph (spec §9). On by default.
    pub read_after_filing: bool,
    /// Longest voice note, in minutes: 2, 5, 10 or 30.
    pub max_minutes: u8,
    /// Values this build does not know (written by a newer build, or by the `voice`
    /// build while this one has it compiled out): kept verbatim so a save round-trips
    /// them instead of dropping a saved voice choice.
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        Self {
            quick_inbox: false,
            keep_audio: false,
            remove_fillers: false,
            suggest_title: true,
            ai_routing: true,
            cloud_consent: false,
            read_after_filing: true,
            max_minutes: 10,
            extra: std::collections::BTreeMap::new(),
        }
    }
}

impl VoicePrefs {
    #[cfg_attr(
        not(feature = "voice"),
        allow(dead_code, reason = "only a voice session starts with this cap")
    )]
    /// The length cap in milliseconds.
    pub(crate) fn max_ms(&self) -> u32 {
        u32::from(self.max_minutes.clamp(1, 30)) * 60_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_and_cost_choices_start_off() {
        let p = VoicePrefs::default();
        assert!(!p.quick_inbox && !p.keep_audio && !p.remove_fillers && !p.cloud_consent);
        assert_eq!(p.max_ms(), 600_000);
    }

    #[test]
    fn an_old_settings_file_reads_with_defaults() {
        let p: VoicePrefs = serde_json::from_str("{}").expect("reads");
        assert_eq!(p, VoicePrefs::default());
        let p: VoicePrefs = serde_json::from_str(r#"{"quick_inbox":true}"#).expect("reads");
        assert!(p.quick_inbox && p.suggest_title);
    }

    #[test]
    fn unknown_voice_values_survive_a_round_trip() {
        let p: VoicePrefs =
            serde_json::from_str(r#"{"quick_inbox":true,"future_flag":7,"nested":{"a":1}}"#)
                .expect("reads");
        let s = serde_json::to_string(&p).expect("writes");
        let q: VoicePrefs = serde_json::from_str(&s).expect("rereads");
        assert_eq!(p, q);
        assert!(s.contains("future_flag"), "the unknown value is kept: {s}");
    }
}
