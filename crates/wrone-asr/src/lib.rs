#![forbid(unsafe_code)]

//! Streaming ASR adapters.
//!
//! `sherpa-onnx` is feature-gated so the headless workspace and mock gates
//! build without downloading native archives. The production binary enables
//! `--features sherpa`.

pub mod mock;
pub mod model;
#[cfg(feature = "sherpa")]
pub mod sensevoice;
#[cfg(feature = "sherpa")]
pub mod sherpa;

#[cfg(feature = "sherpa")]
pub use sensevoice::SenseVoiceFinalizer;
#[cfg(feature = "sherpa")]
pub use sherpa::{SherpaStreamingAsr, StreamingOptions};

use wrone_foundation::Result;
use wrone_foundation::contracts::{AudioChunk, Transcript};

pub trait AsrEngine: Send + Sync {
    fn name(&self) -> &str;
    fn create_session(&self) -> Result<Box<dyn AsrSession>>;
}

pub trait AsrSession: Send {
    /// Feed one chunk and return the latest hypothesis when it changed.
    fn accept(&mut self, chunk: &AudioChunk) -> Result<Option<Transcript>>;
    /// Finalize the stream. Must be idempotent.
    fn finish(&mut self) -> Result<Transcript>;
}

#[cfg(test)]
mod tests {
    use super::mock::MockAsr;
    use super::*;
    use wrone_foundation::contracts::AudioChunk;

    #[test]
    fn mock_engine_emits_partial_then_final() {
        let engine = MockAsr::new("你好世界", "你好");
        let mut session = engine.create_session().unwrap();
        let chunk = AudioChunk::new(16_000, vec![0.1; 320]).unwrap();
        let partial = session.accept(&chunk).unwrap().unwrap();
        assert!(!partial.is_final);
        assert_eq!(partial.text, "你好");
        let final_result = session.finish().unwrap();
        assert!(final_result.is_final);
        assert_eq!(final_result.text, "你好世界");
    }
}
