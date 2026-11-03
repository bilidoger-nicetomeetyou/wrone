//! SenseVoice high-quality second pass (enabled with the `sherpa` feature).
//!
//! The streaming zipformer produces the partial hypotheses; when dictation
//! stops, the recorded PCM is decoded again with SenseVoice. The pipeline
//! enforces the time budget on a worker thread and falls back to the streaming
//! final when the second pass is late or fails (F-12). This module never
//! touches the network (F-02).

use std::time::Instant;

use sherpa_onnx::{
    OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig,
};
use wrone_foundation::contracts::{
    AsrFinalizer, AudioChunk, FinalPassOutcome, Language, Transcript,
};
use wrone_foundation::{Result, WroneError};

use crate::model::OfflineModelPaths;

/// SenseVoice decoder used by the second ASR pass.
pub struct SenseVoiceFinalizer {
    recognizer: OfflineRecognizer,
    language: String,
}

impl SenseVoiceFinalizer {
    pub fn new(paths: &OfflineModelPaths, num_threads: i32) -> Result<Self> {
        paths.require_files()?;

        let language = paths.language.clone().unwrap_or_else(|| "auto".to_string());

        let config = OfflineRecognizerConfig {
            model_config: OfflineModelConfig {
                sense_voice: OfflineSenseVoiceModelConfig {
                    model: Some(paths.model.display().to_string()),
                    language: Some(language.clone()),
                    use_itn: paths.use_itn,
                },
                tokens: Some(paths.tokens.display().to_string()),
                num_threads: num_threads.max(1),
                provider: Some("cpu".to_string()),
                ..OfflineModelConfig::default()
            },
            ..OfflineRecognizerConfig::default()
        };

        let recognizer = OfflineRecognizer::create(&config).ok_or_else(|| {
            WroneError::Asr(format!(
                "sherpa-onnx refused the offline model in {}",
                paths.model.display()
            ))
        })?;

        tracing::info!(
            model = %paths.model.display(),
            language = %language,
            itn = paths.use_itn,
            "second-pass ASR model loaded"
        );

        Ok(Self {
            recognizer,
            language,
        })
    }

    /// Decode a complete utterance. Blocks the calling worker thread.
    pub fn transcribe(&self, audio: &AudioChunk) -> Result<Transcript> {
        if audio.is_empty() {
            return Err(WroneError::Asr("second pass received no audio".into()));
        }
        if audio.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "sensevoice requires 16 kHz audio, got {} Hz",
                audio.sample_rate
            )));
        }

        let started = Instant::now();
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(16_000, &audio.samples);
        self.recognizer.decode(&stream);
        let text = stream
            .get_result()
            .map(|result| result.text.trim().to_string())
            .unwrap_or_default();

        let mut transcript = Transcript::final_text(text);
        transcript.language = match self.language.as_str() {
            "zh" => Language::Zh,
            "en" => Language::En,
            _ => Language::Auto,
        };
        transcript.end_ms = audio.duration_ms();
        tracing::debug!(
            elapsed_ms = started.elapsed().as_millis(),
            audio_ms = audio.duration_ms(),
            "second-pass ASR decoded"
        );
        Ok(transcript)
    }
}

impl AsrFinalizer for SenseVoiceFinalizer {
    fn finalize(
        &self,
        audio: &AudioChunk,
        budget: std::time::Duration,
    ) -> Result<FinalPassOutcome> {
        let transcript = self.transcribe(audio)?;
        let empty = transcript.text.is_empty();
        Ok(FinalPassOutcome {
            transcript,
            used_second_pass: true,
            reason: if empty {
                Some(format!(
                    "second pass returned no text within {} ms",
                    budget.as_millis()
                ))
            } else {
                None
            },
        })
    }
}
