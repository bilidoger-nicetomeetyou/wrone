//! sherpa-onnx streaming adapter (enabled with the `sherpa` feature).
//!
//! The native libraries are linked from `SHERPA_ONNX_LIB_DIR`; the vendored
//! `sherpa-onnx-sys` build script never downloads anything (F-02, F-07).
//!
//! One [`SherpaStreamingAsr`] loads the zipformer transducer once and clones an
//! `Arc` into every session, so a new dictation does not pay model-loading
//! latency again. Decoding happens on the caller's worker thread, never on the
//! IBus/D-Bus/UI thread (F-04).

use std::sync::Arc;
use std::time::Duration;

use sherpa_onnx::{
    OnlineModelConfig, OnlineRecognizer, OnlineRecognizerConfig, OnlineStream,
    OnlineTransducerModelConfig,
};
use wrone_foundation::contracts::{AudioChunk, Language, Transcript};
use wrone_foundation::{Result, WroneError};

use crate::model::StreamingModelPaths;
use crate::{AsrEngine, AsrSession};

/// Tunables for the streaming recognizer.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamingOptions {
    pub num_threads: i32,
    /// `greedy_search` (lowest latency) or `modified_beam_search`.
    pub decoding_method: String,
    pub max_active_paths: i32,
    pub enable_endpoint: bool,
    pub rule1_min_trailing_silence: f32,
    pub rule2_min_trailing_silence: f32,
    pub rule3_min_utterance_length: f32,
}

impl Default for StreamingOptions {
    fn default() -> Self {
        Self {
            num_threads: 2,
            decoding_method: "greedy_search".to_string(),
            max_active_paths: 4,
            // Endpoint detection is reported to the caller; the VAD in
            // `wrone-audio` owns the actual stop decision.
            enable_endpoint: false,
            rule1_min_trailing_silence: 2.4,
            rule2_min_trailing_silence: 1.2,
            rule3_min_utterance_length: 20.0,
        }
    }
}

/// Shared, reusable streaming recognizer.
pub struct SherpaStreamingAsr {
    recognizer: Arc<OnlineRecognizer>,
    options: StreamingOptions,
}

impl SherpaStreamingAsr {
    pub fn new(paths: &StreamingModelPaths, options: StreamingOptions) -> Result<Self> {
        paths.require_files()?;

        let config = OnlineRecognizerConfig {
            model_config: OnlineModelConfig {
                transducer: OnlineTransducerModelConfig {
                    encoder: Some(paths.encoder.display().to_string()),
                    decoder: Some(paths.decoder.display().to_string()),
                    joiner: Some(paths.joiner.display().to_string()),
                },
                tokens: Some(paths.tokens.display().to_string()),
                num_threads: options.num_threads.max(1),
                provider: Some("cpu".to_string()),
                ..OnlineModelConfig::default()
            },
            decoding_method: Some(options.decoding_method.clone()),
            max_active_paths: options.max_active_paths.max(1),
            enable_endpoint: options.enable_endpoint,
            rule1_min_trailing_silence: options.rule1_min_trailing_silence,
            rule2_min_trailing_silence: options.rule2_min_trailing_silence,
            rule3_min_utterance_length: options.rule3_min_utterance_length,
            ..OnlineRecognizerConfig::default()
        };

        let recognizer = OnlineRecognizer::create(&config).ok_or_else(|| {
            WroneError::Asr(format!(
                "sherpa-onnx refused the streaming model in {}",
                paths.encoder.display()
            ))
        })?;

        tracing::info!(
            encoder = %paths.encoder.display(),
            threads = options.num_threads,
            decoding = %options.decoding_method,
            "streaming ASR model loaded"
        );

        Ok(Self {
            recognizer: Arc::new(recognizer),
            options,
        })
    }

    pub fn options(&self) -> &StreamingOptions {
        &self.options
    }
}

impl AsrEngine for SherpaStreamingAsr {
    fn name(&self) -> &str {
        "sherpa-onnx-zipformer-streaming"
    }

    fn create_session(&self) -> Result<Box<dyn AsrSession>> {
        Ok(Box::new(SherpaStreamingSession {
            recognizer: Arc::clone(&self.recognizer),
            stream: self.recognizer.create_stream(),
            last_text: String::new(),
            fed_samples: 0,
            final_transcript: None,
        }))
    }
}

struct SherpaStreamingSession {
    recognizer: Arc<OnlineRecognizer>,
    stream: OnlineStream,
    last_text: String,
    fed_samples: u64,
    final_transcript: Option<Transcript>,
}

impl SherpaStreamingSession {
    fn decode_ready(&self) {
        while self.recognizer.is_ready(&self.stream) {
            self.recognizer.decode(&self.stream);
        }
    }

    fn hypothesis(&self) -> Option<String> {
        self.recognizer
            .get_result(&self.stream)
            .map(|result| result.text.trim().to_string())
            .filter(|text| !text.is_empty())
    }

    fn elapsed_ms(&self, sample_rate: u32) -> u64 {
        self.fed_samples * 1_000 / u64::from(sample_rate.max(1))
    }
}

impl AsrSession for SherpaStreamingSession {
    fn accept(&mut self, chunk: &AudioChunk) -> Result<Option<Transcript>> {
        if chunk.is_empty() {
            return Ok(None);
        }
        if chunk.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "streaming zipformer requires 16 kHz audio, got {} Hz",
                chunk.sample_rate
            )));
        }

        self.stream.accept_waveform(16_000, &chunk.samples);
        self.fed_samples += chunk.samples.len() as u64;
        self.decode_ready();

        let Some(text) = self.hypothesis() else {
            return Ok(None);
        };
        if text == self.last_text {
            return Ok(None);
        }
        self.last_text = text.clone();

        let mut transcript = Transcript::partial_text(text);
        transcript.language = Language::Auto;
        transcript.end_ms = self.elapsed_ms(16_000);
        Ok(Some(transcript))
    }

    fn finish(&mut self) -> Result<Transcript> {
        if let Some(transcript) = &self.final_transcript {
            return Ok(transcript.clone());
        }

        self.stream.input_finished();
        self.decode_ready();

        let mut transcript = Transcript::final_text(self.hypothesis().unwrap_or_default());
        transcript.language = Language::Auto;
        transcript.end_ms = self.elapsed_ms(16_000);
        tracing::debug!(
            bytes = self.fed_samples * 4,
            end_ms = transcript.end_ms,
            chars = transcript.text.chars().count(),
            "streaming ASR finished"
        );
        // F-03: never log transcript text.
        self.final_transcript = Some(transcript.clone());
        Ok(transcript)
    }
}

/// Helper used by the CLI and evidence scripts: transcribe one buffer.
pub fn transcribe_buffer(
    engine: &dyn AsrEngine,
    samples: &[f32],
    sample_rate: u32,
) -> Result<Transcript> {
    let mut session = engine.create_session()?;
    session.accept(&AudioChunk::new(sample_rate, samples.to_vec())?)?;
    session.finish()
}

/// Build the default options from the configured endpoint silence.
pub fn options_from_config(num_threads: u16, endpoint_silence_ms: u32) -> StreamingOptions {
    let silence = Duration::from_millis(u64::from(endpoint_silence_ms)).as_secs_f32();
    StreamingOptions {
        num_threads: i32::from(num_threads.max(1)),
        enable_endpoint: endpoint_silence_ms > 0,
        rule2_min_trailing_silence: silence.max(0.4),
        ..StreamingOptions::default()
    }
}
