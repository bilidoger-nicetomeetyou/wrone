//! Managed `llama-server` sidecar (enabled with the `llama` feature).
//!
//! W-010 implements process lifecycle, loopback binding, random port, API key,
//! health check and graceful shutdown. The stub keeps the contract explicit
//! until that card lands.

use wrone_foundation::{Result, WroneError};

#[derive(Debug, Clone)]
pub struct LlamaServerConfig {
    pub binary: std::path::PathBuf,
    pub model: std::path::PathBuf,
    pub mmproj: Option<std::path::PathBuf>,
    pub host: String,
    pub port: u16,
    pub api_key: String,
    pub gpu_layers: u16,
    pub extra_args: Vec<String>,
}

pub struct LlamaServer {
    _config: LlamaServerConfig,
}

impl LlamaServer {
    pub fn start(config: LlamaServerConfig) -> Result<Self> {
        let _ = (&config.binary, &config.model, &config.host, config.port);
        Err(WroneError::Unsupported(
            "llama-server lifecycle is not wired yet (W-010)".into(),
        ))
    }
}
