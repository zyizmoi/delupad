//! The BYOK cloud speech request (voice-capture §6.1, §6.3): audio, a language and a model name.
//!
//! There is deliberately no prompt field, not even a glossary of note titles: a prompt could steer
//! the transcript (§6.3) and would leak titles. [`SttRequest`] holds only what is allowed, and a
//! test checks the built multipart body has no `prompt` part.

use delu_ports::{HttpMethod, HttpRequest, SecretValue};

use crate::error::VoiceError;

/// A transcription model. Transcription models only: never a chat model, which can paraphrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SttModel {
    /// `gpt-4o-mini-transcribe` on `OpenAI`.
    OpenAiMiniTranscribe,
    /// `whisper-1` on `OpenAI`.
    OpenAiWhisper1,
    /// `whisper-large-v3-turbo` on Groq.
    GroqWhisperLargeV3Turbo,
}

impl SttModel {
    /// The model id on the wire.
    pub fn id(self) -> &'static str {
        match self {
            Self::OpenAiMiniTranscribe => "gpt-4o-mini-transcribe",
            Self::OpenAiWhisper1 => "whisper-1",
            Self::GroqWhisperLargeV3Turbo => "whisper-large-v3-turbo",
        }
    }

    /// The endpoint (checked for browser CORS on 4 Dec 2026, see the spike notes).
    pub fn url(self) -> &'static str {
        match self {
            Self::OpenAiMiniTranscribe | Self::OpenAiWhisper1 => {
                "https://api.openai.com/v1/audio/transcriptions"
            }
            Self::GroqWhisperLargeV3Turbo => "https://api.groq.com/openai/v1/audio/transcriptions",
        }
    }
}

/// One chunk of audio to transcribe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SttRequest<'a> {
    /// The audio bytes (an m4a, webm or wav chunk).
    pub audio: &'a [u8],
    /// The file name with its extension, so the service knows the container.
    pub file_name: &'a str,
    /// A language code such as `en` or `en-GB` (ASCII letters, digits and `-`, at most 35).
    pub language: &'a str,
    /// The transcription model.
    pub model: SttModel,
}

/// A BCP 47-shaped language tag: 1 to 35 ASCII letters, digits and hyphens. Anything else (a CR or
/// LF above all) could add a header or a part to the multipart body.
fn language_ok(language: &str) -> bool {
    (1..=35).contains(&language.len())
        && language
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// An RFC 2046 boundary (1 to 70 characters from its safe set, no trailing space) that does not
/// occur in `audio`: a boundary inside the file would end the part early.
fn boundary_ok(boundary: &str, audio: &[u8]) -> bool {
    let bytes = boundary.as_bytes();
    (1..=70).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=?".contains(b))
        && !audio.windows(bytes.len()).any(|w| w == bytes)
}

impl SttRequest<'_> {
    /// The multipart body: `model`, `language`, `response_format` and `file`. No `prompt`.
    ///
    /// # Errors
    /// [`VoiceError::BadSttRequest`] for a language that is not a plain language tag, or a
    /// boundary that is not a valid one or occurs in the audio (pick another and retry).
    pub fn multipart_body(&self, boundary: &str) -> Result<Vec<u8>, VoiceError> {
        if !language_ok(self.language) {
            return Err(VoiceError::BadSttRequest("language"));
        }
        if !boundary_ok(boundary, self.audio) {
            return Err(VoiceError::BadSttRequest("boundary"));
        }
        let mut out = Vec::with_capacity(self.audio.len() + 512);
        let mut field = |name: &str, value: &str| {
            out.extend_from_slice(
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
            );
        };
        field("model", self.model.id());
        field("language", self.language);
        field("response_format", "json");
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n",
                self.file_name.replace(['"', '\r', '\n'], "_")
            )
            .as_bytes(),
        );
        out.extend_from_slice(self.audio);
        out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        Ok(out)
    }

    /// The HTTP request, with the user's key in the header.
    ///
    /// # Errors
    /// As [`SttRequest::multipart_body`].
    pub fn build(&self, key: &SecretValue, boundary: &str) -> Result<HttpRequest, VoiceError> {
        let body = self.multipart_body(boundary)?;
        Ok(HttpRequest::new(HttpMethod::Post, self.model.url())
            .header("authorization", format!("Bearer {}", key.expose()))
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .timeout_ms(60_000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_has_the_allowed_parts_and_no_prompt() {
        let req = SttRequest {
            audio: b"AUDIO",
            file_name: "a.m4a",
            language: "en",
            model: SttModel::OpenAiMiniTranscribe,
        };
        let body = String::from_utf8(req.multipart_body("XX").unwrap()).unwrap();
        let names: Vec<&str> = body
            .split("form-data; name=\"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        assert_eq!(names, ["model", "language", "response_format", "file"]);
        assert!(!body.contains("prompt"));
        assert!(body.contains("AUDIO"));
        let http = req.build(&SecretValue::new("k"), "XX").unwrap();
        assert!(http.url.contains("openai.com"));
    }

    #[test]
    fn a_language_with_a_line_break_or_a_boundary_in_the_audio_is_refused() {
        let long_language = "e".repeat(36);
        let long_boundary = "b".repeat(71);
        let req = |language, audio| SttRequest {
            audio,
            file_name: "a.m4a",
            language,
            model: SttModel::OpenAiWhisper1,
        };
        for bad in [
            "en\r\nX-Injected: 1",
            "en\n",
            "",
            "en gb",
            "\"en\"",
            &long_language,
        ] {
            assert_eq!(
                req(bad, b"AUDIO").multipart_body("XX"),
                Err(VoiceError::BadSttRequest("language")),
                "{bad:?}"
            );
        }
        assert!(req("en-GB", b"AUDIO").multipart_body("XX").is_ok());
        assert_eq!(
            req("en", b"..--XX--..").multipart_body("XX"),
            Err(VoiceError::BadSttRequest("boundary"))
        );
        for bad in ["", "a\r\nb", "a\"b", &long_boundary] {
            assert_eq!(
                req("en", b"AUDIO").multipart_body(bad),
                Err(VoiceError::BadSttRequest("boundary")),
                "{bad:?}"
            );
        }
        assert!(
            req("en", b"AUDIO")
                .build(&SecretValue::new("k"), "a\nb")
                .is_err()
        );
    }
}
