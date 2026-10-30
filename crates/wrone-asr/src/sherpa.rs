//! sherpa-onnx streaming adapter (enabled with the `sherpa` feature).
//!
//! The native archive is downloaded by `sherpa-onnx-sys` during build. Set
//! `SHERPA_ONNX_ARCHIVE_DIR` in CI/offline builds to a pinned, checksummed
//! archive directory.

use wrone_foundation::{Result, WroneError};

use crate::AsrEngine;
use crate::model::StreamingModelPaths;

pub struct SherpaAsr {
    paths: StreamingModelPaths,
}

impl SherpaAsr {
    pub fn new(paths: StreamingModelPaths) -> Result<Self> {
        paths.require_files()?;
        Ok(Self { paths })
    }
}

impl AsrEngine for SherpaAsr {
    fn name(&self) -> &str {
        "sherpa-onnx"
    }

    fn create_session(&self) -> Result<Box<dyn AsrSession>> {
        // Implemented by W-008. Keep the failure explicit rather than silently
        // falling back to another engine (F-02).
        Err(WroneError::Unsupported(format!(
            "sherpa streaming session is not wired yet for {}",
            self.paths.encoder.display()
        )))
    }
}
