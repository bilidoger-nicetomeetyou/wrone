use wrone_foundation::contracts::{AudioChunk, Language, Transcript};
use wrone_foundation::{Result, WroneError};

use crate::{AsrEngine, AsrSession};

/// Deterministic engine used by S0/S1 gates and `wrone-cli selftest`.
#[derive(Debug, Clone)]
pub struct MockAsr {
    final_text: String,
    partial_text: String,
}

impl MockAsr {
    pub fn new(final_text: impl Into<String>, partial_text: impl Into<String>) -> Self {
        Self {
            final_text: final_text.into(),
            partial_text: partial_text.into(),
        }
    }
}

impl AsrEngine for MockAsr {
    fn name(&self) -> &str {
        "mock"
    }

    fn create_session(&self) -> Result<Box<dyn AsrSession>> {
        Ok(Box::new(MockSession {
            final_text: self.final_text.clone(),
            partial_text: self.partial_text.clone(),
            accepted_chunks: 0,
            finished: false,
        }))
    }
}

struct MockSession {
    final_text: String,
    partial_text: String,
    accepted_chunks: usize,
    finished: bool,
}

impl AsrSession for MockSession {
    fn accept(&mut self, chunk: &AudioChunk) -> Result<Option<Transcript>> {
        if chunk.is_empty() {
            return Ok(None);
        }
        self.accepted_chunks += 1;
        if self.accepted_chunks == 1 {
            let mut transcript = Transcript::partial_text(self.partial_text.clone());
            transcript.language = Language::Mixed;
            Ok(Some(transcript))
        } else {
            Ok(None)
        }
    }

    fn finish(&mut self) -> Result<Transcript> {
        if self.finished {
            return Ok(Transcript::final_text(self.final_text.clone()));
        }
        if self.accepted_chunks == 0 {
            return Err(WroneError::Asr("no audio was accepted".into()));
        }
        self.finished = true;
        let mut transcript = Transcript::final_text(self.final_text.clone());
        transcript.language = Language::Mixed;
        Ok(transcript)
    }
}
