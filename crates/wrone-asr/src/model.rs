use std::fs;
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
    /// Discover a streaming zipformer profile inside `dir`.
    ///
    /// sherpa-onnx release archives embed the training epoch in file names
    /// (`encoder-epoch-34-avg-19.int8.onnx`), so the exact names are not
    /// predictable. The int8 variants are preferred when present.
    pub fn from_dir(dir: &Path) -> Result<Self> {
        Ok(Self {
            encoder: pick_model(dir, "encoder", true)?,
            decoder: pick_model(dir, "decoder", false)?,
            joiner: pick_model(dir, "joiner", true)?,
            tokens: require_file(&dir.join("tokens.txt"))?,
            sample_rate: 16_000,
        })
    }

    pub fn require_files(&self) -> Result<()> {
        for path in [&self.encoder, &self.decoder, &self.joiner, &self.tokens] {
            require_file(path)?;
        }
        if self.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "streaming zipformer expects 16 kHz, got {}",
                self.sample_rate
            )));
        }
        Ok(())
    }
}

/// Offline (second-pass) model layout. SenseVoice ships a single ONNX file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineModelPaths {
    pub model: PathBuf,
    pub tokens: PathBuf,
    /// `auto`, `zh`, `en`, `ja`, `ko`, `yue`, or empty for the model default.
    pub language: Option<String>,
    pub use_itn: bool,
    pub sample_rate: u32,
}

impl OfflineModelPaths {
    pub fn from_dir(dir: &Path) -> Result<Self> {
        Ok(Self {
            model: pick_model(dir, "model", true)?,
            tokens: require_file(&dir.join("tokens.txt"))?,
            language: None,
            use_itn: true,
            sample_rate: 16_000,
        })
    }

    pub fn require_files(&self) -> Result<()> {
        for path in [&self.model, &self.tokens] {
            require_file(path)?;
        }
        if self.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "sensevoice expects 16 kHz, got {}",
                self.sample_rate
            )));
        }
        Ok(())
    }
}

fn require_file(path: &Path) -> Result<PathBuf> {
    if path.is_file() {
        Ok(path.to_path_buf())
    } else {
        Err(WroneError::ModelMissing(path.display().to_string()))
    }
}

/// Pick the best `<prefix>*<.int8>.onnx` file in `dir`.
fn pick_model(dir: &Path, prefix: &str, prefer_int8: bool) -> Result<PathBuf> {
    let entries = fs::read_dir(dir)
        .map_err(|err| WroneError::ModelMissing(format!("cannot list {}: {err}", dir.display())))?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".onnx"))
        })
        .collect();
    if candidates.is_empty() {
        return Err(WroneError::ModelMissing(format!(
            "no {prefix}*.onnx in {}",
            dir.display()
        )));
    }
    candidates.sort();
    let int8: Vec<PathBuf> = candidates
        .iter()
        .filter(|path| path.to_string_lossy().contains(".int8."))
        .cloned()
        .collect();
    let chosen = match (prefer_int8, int8.is_empty()) {
        (true, false) => int8.first().cloned(),
        (false, false) => candidates
            .iter()
            .find(|path| !path.to_string_lossy().contains(".int8."))
            .cloned()
            .or_else(|| candidates.first().cloned()),
        _ => candidates.first().cloned(),
    };
    Ok(chosen.expect("candidates is not empty"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    fn touch(dir: &Path, name: &str) {
        File::create(dir.join(name)).unwrap();
    }

    #[test]
    fn discovers_epoch_suffixed_zipformer_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        touch(dir, "encoder-epoch-34-avg-19.onnx");
        touch(dir, "encoder-epoch-34-avg-19.int8.onnx");
        touch(dir, "decoder-epoch-34-avg-19.onnx");
        touch(dir, "joiner-epoch-34-avg-19.onnx");
        touch(dir, "joiner-epoch-34-avg-19.int8.onnx");
        touch(dir, "tokens.txt");

        let paths = StreamingModelPaths::from_dir(dir).unwrap();
        assert!(paths.encoder.to_string_lossy().contains("int8"));
        assert!(paths.joiner.to_string_lossy().contains("int8"));
        assert!(!paths.decoder.to_string_lossy().contains("int8"));
        paths.require_files().unwrap();
    }

    #[test]
    fn missing_directory_is_reported() {
        let err = StreamingModelPaths::from_dir(Path::new("/definitely/missing")).unwrap_err();
        assert!(matches!(err, WroneError::ModelMissing(_)));
    }

    #[test]
    fn missing_offline_model_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let err = OfflineModelPaths::from_dir(tmp.path()).unwrap_err();
        assert!(matches!(err, WroneError::ModelMissing(_)));
    }
}
