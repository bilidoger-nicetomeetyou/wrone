use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use wrone_foundation::{Result, WroneError};

/// File layout for a streaming sherpa-onnx zipformer transducer profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamingModelPaths {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
    pub sample_rate: u32,
}

impl StreamingModelPaths {
    pub fn require_files(&self) -> Result<()> {
        for path in [&self.encoder, &self.decoder, &self.joiner, &self.tokens] {
            if !path.is_file() {
                return Err(WroneError::ModelMissing(path.display().to_string()));
            }
        }
        if self.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "streaming zipformer expects 16 kHz, got {}",
                self.sample_rate
            )));
        }
        Ok(())
    }

    pub fn from_dir(dir: &Path) -> Self {
        Self {
            encoder: dir.join("encoder.int8.onnx"),
            decoder: dir.join("decoder.onnx"),
            joiner: dir.join("joiner.int8.onnx"),
            tokens: dir.join("tokens.txt"),
            sample_rate: 16_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_dir_uses_expected_names() {
        let paths = StreamingModelPaths::from_dir(Path::new("/models/asr"));
        assert_eq!(
            paths.encoder,
            PathBuf::from("/models/asr/encoder.int8.onnx")
        );
        assert_eq!(paths.tokens, PathBuf::from("/models/asr/tokens.txt"));
    }

    #[test]
    fn missing_files_are_reported() {
        let paths = StreamingModelPaths::from_dir(Path::new("/definitely/missing"));
        assert!(matches!(
            paths.require_files(),
            Err(WroneError::ModelMissing(_))
        ));
    }
}
