use serde::{Deserialize, Serialize};

use crate::error::{Result, WroneError};

pub type SessionId = uuid::Uuid;

/// Language hint for ASR and post-processing. `Auto` is resolved by the ASR
/// profile; `Mixed` preserves bilingual output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Auto,
    Zh,
    En,
    Mixed,
}

/// A block of mono f32 PCM. All pipeline audio is normalized to this shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioChunk {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl AudioChunk {
    pub fn new(sample_rate: u32, samples: Vec<f32>) -> Result<Self> {
        if sample_rate == 0 {
            return Err(WroneError::Audio("sample rate must be non-zero".into()));
        }
        if samples.is_empty() {
            return Err(WroneError::Audio("audio chunk must not be empty".into()));
        }
        Ok(Self {
            sample_rate,
            samples,
        })
    }

    /// Explicit end-of-stream marker for file sources.
    pub fn empty(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            samples: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        (self.samples.len() as u64 * 1_000) / u64::from(self.sample_rate)
    }

    pub fn rms(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let sum: f32 = self.samples.iter().map(|s| s * s).sum();
        (sum / self.samples.len() as f32).sqrt()
    }

    pub fn peak(&self) -> f32 {
        self.samples
            .iter()
            .fold(0.0_f32, |acc, sample| acc.max(sample.abs()))
    }
}

/// One ASR hypothesis. Partials have `is_final == false`.
/// Quality tier for the second ASR pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AsrQuality {
    /// Streaming final only; no second pass.
    Fast,
    /// Streaming partials + one high-quality final pass (default).
    #[default]
    Balanced,
    /// Higher budget for the second pass; larger models may be used.
    High,
}

impl AsrQuality {
    pub fn final_pass_budget_ms(self) -> u64 {
        match self {
            Self::Fast => 0,
            Self::Balanced => 800,
            Self::High => 1_200,
        }
    }
}

/// Quality tier for speech synthesis (ADR-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TtsQuality {
    /// Kokoro only, lowest latency (same engine as balanced today).
    Fast,
    /// Kokoro, the default lightweight tier.
    #[default]
    Balanced,
    /// Qwen3-TTS through `llama-tts`; an unavailable backend is a hard error.
    High,
    /// Use high when preflight passes, otherwise balanced with a visible reason.
    Auto,
}

impl TtsQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::High => "high",
            Self::Auto => "auto",
        }
    }

    /// Parse a user-facing tier name. Unknown values are configuration errors,
    /// never a silent fallback (F-02, F-13).
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "fast" => Ok(Self::Fast),
            "balanced" => Ok(Self::Balanced),
            "high" => Ok(Self::High),
            "auto" => Ok(Self::Auto),
            other => Err(WroneError::Config(format!(
                "unknown tts quality {other:?}; expected fast, balanced, high or auto"
            ))),
        }
    }
}

/// Result of a second-pass ASR decode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinalPassOutcome {
    pub transcript: Transcript,
    pub used_second_pass: bool,
    pub reason: Option<String>,
}

/// A blocking high-quality decoder. Implementations run on a worker thread and
/// must respect the supplied budget (F-04, F-12).
pub trait AsrFinalizer: Send + Sync {
    fn finalize(&self, audio: &AudioChunk, budget: std::time::Duration)
    -> Result<FinalPassOutcome>;
}

/// Combined transcript after the optional second pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DictationOutcome {
    pub transcript: Transcript,
    pub used_second_pass: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub text: String,
    pub language: Language,
    pub confidence: Option<f32>,
    pub is_final: bool,
    pub start_ms: u64,
    pub end_ms: u64,
}

impl Transcript {
    pub fn final_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let end_ms = estimate_speech_ms(&text);
        Self {
            text,
            language: Language::Auto,
            confidence: None,
            is_final: true,
            start_ms: 0,
            end_ms,
        }
    }

    pub fn partial_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let end_ms = estimate_speech_ms(&text);
        Self {
            text,
            language: Language::Auto,
            confidence: None,
            is_final: false,
            start_ms: 0,
            end_ms,
        }
    }
}

fn estimate_speech_ms(text: &str) -> u64 {
    // Deliberately conservative: 6 CJK chars/s or 2.5 latin words/s.
    let cjk = text.chars().filter(|c| !c.is_ascii()).count() as u64;
    let latin_words = text.split_whitespace().filter(|w| w.is_ascii()).count() as u64;
    std::cmp::max(
        200,
        cjk.saturating_mul(166) + latin_words.saturating_mul(400),
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AsrEvent {
    Partial(Transcript),
    Final(Transcript),
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RewriteRequest {
    pub text: String,
    pub language: Language,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RewriteResult {
    pub text: String,
    pub used_llm: bool,
    pub reason: Option<String>,
}

impl RewriteResult {
    pub fn passthrough(text: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            used_llm: false,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TtsRequest {
    pub text: String,
    pub voice: Option<String>,
    pub speed: f32,
}

impl TtsRequest {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            voice: None,
            speed: 1.0,
        }
    }
}

/// Synthesized mono audio, typically 24 kHz for Kokoro.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl AudioBuffer {
    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        (self.samples.len() as u64 * 1_000) / u64::from(self.sample_rate)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineState {
    Idle,
    Listening,
    Finalizing,
    Rewriting,
    Committing,
    Speaking,
    Error,
}

impl PipelineState {
    pub fn can_transition_to(self, next: Self) -> bool {
        use PipelineState::*;
        matches!(
            (self, next),
            (Idle, Listening)
                | (Idle, Speaking)
                | (Listening, Finalizing)
                | (Listening, Idle)
                | (Listening, Error)
                | (Finalizing, Rewriting)
                | (Finalizing, Committing)
                | (Finalizing, Listening)
                | (Finalizing, Idle)
                | (Finalizing, Error)
                | (Rewriting, Committing)
                | (Rewriting, Idle)
                | (Rewriting, Error)
                | (Committing, Listening)
                | (Committing, Idle)
                | (Committing, Error)
                | (Speaking, Idle)
                | (Speaking, Error)
                | (Error, Idle)
        )
    }

    pub fn is_busy(self) -> bool {
        !matches!(self, Self::Idle | Self::Error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    Idle,
    Synthesizing,
    Playing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    StateChanged {
        state: PipelineState,
    },
    PartialText {
        text: String,
    },
    FinalText {
        text: String,
        used_llm: bool,
    },
    PlaybackStateChanged {
        state: PlaybackState,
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

/// A source of mono PCM. Implementations must be blocking and are driven from
/// a dedicated audio thread.
pub trait AudioSource: Send {
    fn sample_rate(&self) -> u32;
    /// Block until the next chunk is available. Returning an empty vector means
    /// end-of-stream for file sources; live sources should block instead.
    fn read_chunk(&mut self) -> Result<AudioChunk>;
}

/// A sink that can play a complete buffer and be stopped promptly.
pub trait AudioSink: Send + Sync {
    fn play(&self, audio: &AudioBuffer) -> Result<Box<dyn PlaybackHandle>>;
    fn stop(&self) -> Result<()>;
}

pub trait PlaybackHandle: Send {
    fn stop(&mut self) -> Result<()>;
    fn is_playing(&self) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_chunk_rejects_empty_and_zero_rate() {
        assert!(AudioChunk::new(0, vec![0.0]).is_err());
        assert!(AudioChunk::new(16_000, vec![]).is_err());
        let chunk = AudioChunk::new(16_000, vec![0.0; 16_000]).unwrap();
        assert_eq!(chunk.duration_ms(), 1_000);
    }

    #[test]
    fn state_machine_rejects_illegal_jumps() {
        assert!(PipelineState::Idle.can_transition_to(PipelineState::Listening));
        assert!(PipelineState::Listening.can_transition_to(PipelineState::Finalizing));
        assert!(!PipelineState::Idle.can_transition_to(PipelineState::Rewriting));
        // Continuous dictation returns to Listening after each sentence and
        // after an empty final.
        assert!(PipelineState::Committing.can_transition_to(PipelineState::Listening));
        assert!(PipelineState::Finalizing.can_transition_to(PipelineState::Listening));
    }

    #[test]
    fn silence_rms_is_zero() {
        let chunk = AudioChunk::new(16_000, vec![0.0; 320]).unwrap();
        assert_eq!(chunk.rms(), 0.0);
        assert_eq!(chunk.peak(), 0.0);
    }
}
