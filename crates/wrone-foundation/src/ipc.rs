use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::PROTOCOL_VERSION;
use crate::config::WroneConfig;
use crate::contracts::{PipelineState, PlaybackState};
use crate::error::{Result, WroneError};
use crate::models::ModelProfile;

/// Hard cap for one newline-delimited IPC packet. Requests are small; final
/// transcripts are the largest legitimate payload. Both the daemon and the
/// IBus client enforce this before allocating a full line.
pub const MAX_IPC_LINE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationMode {
    Toggle,
    PushToTalk,
    /// One sentence started from the floating IBus bar. VAD is forced; the
    /// session stops and commits at the first endpoint. Available in every
    /// focused text field, including terminal and sensitive fields.
    Single,
    /// Session started from the floating IBus bar with the continuous
    /// checkbox enabled. The microphone stays open across sentences until the
    /// user stops or clears the checkbox.
    Continuous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakSource {
    Selection,
    LastTranscript,
    Explicit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hello {
        client: String,
    },
    GetState,
    StartDictation {
        mode: DictationMode,
        /// Sensitive-field single-shot mode: the daemon must skip the LLM and
        /// history, and the engine must not send preedit. Defaults to false
        /// so older clients and persisted test fixtures keep working.
        #[serde(default)]
        raw: bool,
    },
    StopDictation,
    Cancel,
    Speak {
        text: Option<String>,
        source: SpeakSource,
    },
    StopSpeaking,
    GetConfig,
    SetConfig {
        config: Box<WroneConfig>,
    },
    ListModels,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Hello {
        server: String,
        protocol_version: u16,
    },
    State {
        state: PipelineState,
        playback: PlaybackState,
    },
    Config {
        config: Box<WroneConfig>,
    },
    /// Result of a transactional `SetConfig` (ADR-015). `applied` fields are
    /// effective immediately; `restart_required` fields were persisted but
    /// keep their old value until the daemon restarts.
    ConfigApplied {
        applied: Vec<String>,
        restart_required: Vec<String>,
        #[serde(default)]
        notices: Vec<String>,
    },
    Models {
        profiles: Vec<ModelProfile>,
    },
    Ok,
    Error {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    StateChanged {
        state: PipelineState,
    },
    PlaybackStateChanged {
        state: PlaybackState,
    },
    PartialText {
        text: String,
    },
    FinalText {
        text: String,
        used_llm: bool,
    },
    ModelProgress {
        profile: String,
        downloaded: u64,
        total: u64,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Packet {
    Request { id: Uuid, request: Request },
    Response { id: Uuid, response: Response },
    Event { event: Event },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u16,
    pub packet: Packet,
}

impl Envelope {
    pub fn request(id: Uuid, request: Request) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            packet: Packet::Request { id, request },
        }
    }

    pub fn response(id: Uuid, response: Response) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            packet: Packet::Response { id, response },
        }
    }

    pub fn event(event: Event) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            packet: Packet::Event { event },
        }
    }
}

pub fn encode_line(envelope: &Envelope) -> Result<String> {
    let mut line = serde_json::to_string(envelope)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_line(line: &str) -> Result<Envelope> {
    let envelope: Envelope = serde_json::from_str(line.trim_end())?;
    if envelope.version != PROTOCOL_VERSION {
        return Err(WroneError::Protocol(format!(
            "unsupported protocol version {} (expected {})",
            envelope.version, PROTOCOL_VERSION
        )));
    }
    Ok(envelope)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_round_trips() {
        let id = Uuid::new_v4();
        let envelope = Envelope::request(
            id,
            Request::StartDictation {
                mode: DictationMode::Toggle,
                raw: false,
            },
        );
        let line = encode_line(&envelope).unwrap();
        let decoded = decode_line(&line).unwrap();
        assert_eq!(decoded, envelope);
    }

    #[test]
    fn single_raw_mode_round_trips_as_an_additive_value() {
        let envelope = Envelope::request(
            Uuid::new_v4(),
            Request::StartDictation {
                mode: DictationMode::Single,
                raw: true,
            },
        );
        let line = encode_line(&envelope).unwrap();
        assert!(line.contains("\"single\""), "{line}");
        assert!(line.contains("\"raw\":true"), "{line}");
        assert_eq!(decode_line(&line).unwrap(), envelope);
    }

    #[test]
    fn old_start_requests_default_raw_to_false() {
        let line = r#"{"version":1,"packet":{"kind":"request","id":"00000000-0000-0000-0000-000000000001","request":{"type":"start_dictation","mode":"single"}}}"#;
        let envelope = decode_line(line).unwrap();
        let Packet::Request { request, .. } = envelope.packet else {
            panic!("expected a request");
        };
        assert_eq!(
            request,
            Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            }
        );
    }

    #[test]
    fn continuous_mode_round_trips_as_an_additive_value() {
        let envelope = Envelope::request(
            Uuid::new_v4(),
            Request::StartDictation {
                mode: DictationMode::Continuous,
                raw: false,
            },
        );
        let line = encode_line(&envelope).unwrap();
        assert!(line.contains("\"continuous\""));
        assert_eq!(decode_line(&line).unwrap(), envelope);
    }

    #[test]
    fn config_applied_round_trips_with_restart_and_notice_fields() {
        let envelope = Envelope::response(
            Uuid::new_v4(),
            Response::ConfigApplied {
                applied: vec!["tts.speed".into()],
                restart_required: vec!["audio.sample_rate".into()],
                notices: vec!["auto downgraded".into()],
            },
        );
        let line = encode_line(&envelope).unwrap();
        assert!(line.contains("\"config_applied\""), "{line}");
        assert_eq!(decode_line(&line).unwrap(), envelope);
    }

    #[test]
    fn event_round_trips() {
        let envelope = Envelope::event(Event::FinalText {
            text: "你好".into(),
            used_llm: true,
        });
        let line = encode_line(&envelope).unwrap();
        assert_eq!(decode_line(&line).unwrap(), envelope);
    }

    #[test]
    fn rejects_wrong_protocol_version() {
        let envelope = Envelope {
            version: PROTOCOL_VERSION + 1,
            packet: Packet::Request {
                id: Uuid::new_v4(),
                request: Request::GetState,
            },
        };
        let line = serde_json::to_string(&envelope).unwrap();
        assert!(matches!(decode_line(&line), Err(WroneError::Protocol(_))));
    }
}
