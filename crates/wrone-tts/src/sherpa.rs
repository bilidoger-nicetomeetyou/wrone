//! Kokoro TTS adapter through sherpa-onnx (feature `sherpa`).

use std::path::PathBuf;

use wrone_foundation::contracts::{AudioBuffer, TtsRequest};
use wrone_foundation::{Result, WroneError};

use crate::TtsEngine;

#[derive(Debug, Clone)]
pub struct KokoroModelPaths {
    pub model: PathBuf,
    pub voices: PathBuf,
    pub tokens: PathBuf,
    pub data_dir: Option<PathBuf>,
    pub lexicon: Option<PathBuf>,
}

impl KokoroModelPaths {
    pub fn require_files(&self) -> Result<()> {
        for path in [&self.model, &self.voices, &self.tokens] {
            if !path.is_file() {
                return Err(WroneError::ModelMissing(path.display().to_string()));
            }
        }
        Ok(())
    }
}

pub struct SherpaKokoroTts {
    paths: KokoroModelPaths,
    sample_rate: u32,
}

impl SherpaKokoroTts {
    pub fn new(paths: KokoroModelPaths) -> Result<Self> {
        paths.require_files()?;
        Ok(Self {
            paths,
            sample_rate: 24_000,
        })
    }
}

impl TtsEngine for SherpaKokoroTts {
    fn name(&self) -> &str {
        "sherpa-kokoro"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn synthesize(&self, _request: &TtsRequest) -> Result<AudioBuffer> {
        Err(WroneError::Unsupported(format!(
            "Kokoro synthesis is not wired yet for {}",
            self.paths.model.display()
        )))
    }
}
