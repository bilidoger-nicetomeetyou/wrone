#![forbid(unsafe_code)]

//! Text-to-speech adapters.
//!
//! Default engine is Kokoro via sherpa-onnx (feature `sherpa`). A separate
//! optional Qwen3-TTS/llama-tts backend can be added later without changing
//! the core pipeline.

pub mod cache;
pub mod cached;
pub mod llama;
pub mod mock;
pub mod quality;
pub mod segment;
#[cfg(feature = "sherpa")]
pub mod sherpa;

pub use cached::CachedTts;
pub use llama::{HqConfig, LlamaTtsEngine};
pub use quality::{HqPreflightReport, QualityDecision, QualityTts, TtsTier};

use wrone_foundation::Result;
use wrone_foundation::contracts::{AudioBuffer, TtsRequest};

pub trait TtsEngine: Send + Sync {
    fn name(&self) -> &str;
    fn sample_rate(&self) -> u32;
    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer>;
}

/// Let the daemon keep a typed handle for warmup while the pipeline owns an
/// `Arc<dyn TtsEngine>` (and the quality wrapper selects the backend).
impl<T: TtsEngine + ?Sized> TtsEngine for std::sync::Arc<T> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn sample_rate(&self) -> u32 {
        (**self).sample_rate()
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        (**self).synthesize(request)
    }
}

#[cfg(test)]
mod tests {
    use super::TtsEngine;
    use super::mock::MockTts;

    #[test]
    fn mock_tts_generates_audible_length() {
        let tts = MockTts::new();
        let audio = tts
            .synthesize(&wrone_foundation::contracts::TtsRequest::new("你好"))
            .unwrap();
        assert_eq!(audio.sample_rate, 24_000);
        assert!(audio.duration_ms() >= 200);
        assert!(audio.samples.iter().any(|sample| sample.abs() > 0.01));
    }
}
