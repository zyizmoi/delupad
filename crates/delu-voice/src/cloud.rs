//! The BYOK cloud speech request (voice-capture §6.1, §6.3): audio, a language and a model name.
//!
//! There is deliberately no prompt field, not even a glossary of note titles: a prompt could steer
//! the transcript (§6.3) and would leak titles. [`SttRequest`] holds only what is allowed, and a
//! test checks the built multipart body has no `prompt` part.

use delu_ports::{HttpMethod, HttpRequest, SecretValue};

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
    /// A language code such as `en`.
    pub language: &'a str,
    /// The transcription model.
    pub model: SttModel,
}

impl SttRequest<'_> {
    /// The multipart body: `model`, `language`, `response_format` and `file`. No `prompt`.
    pub fn multipart_body(&self, boundary: &str) -> Vec<u8> {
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
        out
    }

    /// The HTTP request, with the user's key in the header.
    pub fn build(&self, key: &SecretValue, boundary: &str) -> HttpRequest {
        HttpRequest::new(HttpMethod::Post, self.model.url())
            .header("authorization", format!("Bearer {}", key.expose()))
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(self.multipart_body(boundary))
            .timeout_ms(60_000)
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
        let body = String::from_utf8(req.multipart_body("XX")).unwrap();
        let names: Vec<&str> = body
            .split("form-data; name=\"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        assert_eq!(names, ["model", "language", "response_format", "file"]);
        assert!(!body.contains("prompt"));
        assert!(body.contains("AUDIO"));
        let http = req.build(&SecretValue::new("k"), "XX");
        assert!(http.url.contains("openai.com"));
    }
}
