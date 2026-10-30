use std::f32::consts::TAU;

use wrone_foundation::Result;
use wrone_foundation::contracts::{AudioBuffer, TtsRequest};

use crate::TtsEngine;

/// A deterministic 440 Hz-ish tone, long enough to exercise playback/stop
/// gates without shipping a model.
#[derive(Debug, Default, Clone, Copy)]
pub struct MockTts;

impl MockTts {
    pub fn new() -> Self {
        Self
    }
}

impl TtsEngine for MockTts {
    fn name(&self) -> &str {
        "mock"
    }

    fn sample_rate(&self) -> u32 {
        24_000
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        let chars = request.text.chars().count().max(1);
        let duration_seconds = (chars as f32 * 0.12).clamp(0.25, 8.0) / request.speed.max(0.5);
        let sample_rate = self.sample_rate();
        let count = (sample_rate as f32 * duration_seconds) as usize;
        let samples = (0..count)
            .map(|index| {
                let phase = TAU * 440.0 * index as f32 / sample_rate as f32;
                phase.sin() * 0.1
            })
            .collect();
        Ok(AudioBuffer {
            sample_rate,
            samples,
        })
    }
}
