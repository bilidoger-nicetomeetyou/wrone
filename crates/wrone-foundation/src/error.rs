use thiserror::Error;

/// Typed error used across the Wrone workspace.
///
/// Modules should add context at their boundary but keep the variant stable
/// enough for the CLI and UI to render an actionable message.
#[derive(Debug, Error)]
pub enum WroneError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("TOML error: {0}")]
    Toml(#[from] toml::de::Error),

    #[error(
        "model is missing: {0}; run 'wrone models list' then 'wrone models import <profile> <source>'"
    )]
    ModelMissing(String),

    #[error("model checksum mismatch: {0}")]
    Checksum(String),

    #[error("audio error: {0}")]
    Audio(String),

    #[error("ASR error: {0}")]
    Asr(String),

    #[error("LLM error: {0}")]
    Llm(String),

    #[error("TTS error: {0}")]
    Tts(String),

    #[error("IPC error: {0}")]
    Ipc(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("operation timed out: {0}")]
    Timeout(String),

    #[error("busy: {0}")]
    Busy(String),

    #[error("cancelled: {0}")]
    Cancelled(String),

    #[error("unsupported: {0}")]
    Unsupported(String),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, WroneError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_model_error_names_the_recovery_commands() {
        let message = WroneError::ModelMissing("/tmp/asr-model".into()).to_string();
        assert!(message.contains("model is missing: /tmp/asr-model"));
        assert!(message.contains("wrone models list"), "{message}");
        assert!(message.contains("wrone models import"), "{message}");
    }
}
