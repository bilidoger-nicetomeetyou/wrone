use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::contracts::{AsrQuality, TtsQuality};
use crate::error::{Result, WroneError};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WroneConfig {
    pub audio: AudioConfig,
    pub asr: AsrConfig,
    pub llm: LlmConfig,
    pub tts: TtsConfig,
    pub hotkeys: HotkeyConfig,
    pub privacy: PrivacyConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub capture_command: String,
    pub device: Option<String>,
    pub sample_rate: u32,
    pub max_recording_seconds: u32,
    pub vad_enabled: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            capture_command: "pw-record".to_string(),
            device: None,
            sample_rate: 16_000,
            max_recording_seconds: 60,
            vad_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrConfig {
    pub backend: String,
    pub profile: String,
    pub model_dir: Option<PathBuf>,
    pub language: String,
    pub num_threads: u16,
    pub endpoint_silence_ms: u32,
    pub quality: AsrQuality,
}

impl Default for AsrConfig {
    fn default() -> Self {
        Self {
            backend: "sherpa".to_string(),
            profile: "asr-zh-en-streaming".to_string(),
            model_dir: None,
            language: "auto".to_string(),
            num_threads: 2,
            endpoint_silence_ms: 600,
            quality: AsrQuality::Balanced,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    pub enabled: bool,
    pub server_binary: PathBuf,
    pub model: Option<PathBuf>,
    pub mmproj: Option<PathBuf>,
    pub host: String,
    pub port: u16,
    pub api_key: Option<String>,
    pub timeout_ms: u64,
    pub max_tokens: u32,
    pub gpu_layers: u16,
    pub extra_args: Vec<String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            server_binary: PathBuf::from("llama-server"),
            model: None,
            mmproj: None,
            host: "127.0.0.1".to_string(),
            port: 0,
            api_key: None,
            timeout_ms: 1500,
            max_tokens: 256,
            gpu_layers: 99,
            extra_args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TtsConfig {
    pub enabled: bool,
    pub backend: String,
    pub profile: String,
    pub quality: TtsQuality,
    pub model_dir: Option<PathBuf>,
    pub voice: Option<String>,
    pub speed: f32,
    pub cache_enabled: bool,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            backend: "sherpa-kokoro".to_string(),
            profile: "tts-kokoro-zh-en".to_string(),
            quality: TtsQuality::Balanced,
            model_dir: None,
            voice: None,
            speed: 1.0,
            cache_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub toggle_dictation: String,
    pub speak_selection: String,
    pub stop_speaking: String,
    pub cancel: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            toggle_dictation: "Ctrl+Alt+Space".to_string(),
            speak_selection: "Ctrl+Alt+R".to_string(),
            stop_speaking: "Ctrl+Alt+S".to_string(),
            cancel: "Escape".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub log_transcripts: bool,
    pub retain_history: bool,
    pub history_limit: usize,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            log_transcripts: false,
            retain_history: true,
            history_limit: 100,
        }
    }
}

impl WroneConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .map_err(|err| WroneError::Config(format!("cannot read {}: {err}", path.display())))?;
        let config: Self = toml::from_str(&text)?;
        config.validate()?;
        Ok(config)
    }

    pub fn load_or_default(path: &Path) -> Result<Self> {
        if path.exists() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self)
            .map_err(|err| WroneError::Config(format!("cannot serialize config: {err}")))?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if !(8_000..=48_000).contains(&self.audio.sample_rate) {
            return Err(WroneError::Config(
                "audio.sample_rate must be between 8000 and 48000".into(),
            ));
        }
        if self.audio.max_recording_seconds == 0 || self.audio.max_recording_seconds > 600 {
            return Err(WroneError::Config(
                "audio.max_recording_seconds must be between 1 and 600".into(),
            ));
        }
        if self.llm.timeout_ms < 100 || self.llm.timeout_ms > 10_000 {
            return Err(WroneError::Config(
                "llm.timeout_ms must be between 100 and 10000".into(),
            ));
        }
        if self.llm.max_tokens == 0 || self.llm.max_tokens > 4096 {
            return Err(WroneError::Config(
                "llm.max_tokens must be between 1 and 4096".into(),
            ));
        }
        if !is_loopback_host(&self.llm.host) {
            return Err(WroneError::Config(
                "llm.host must be a loopback address (F-07)".into(),
            ));
        }
        if !(0.5..=2.0).contains(&self.tts.speed) {
            return Err(WroneError::Config(
                "tts.speed must be between 0.5 and 2.0".into(),
            ));
        }
        if self.privacy.history_limit > 10_000 {
            return Err(WroneError::Config(
                "privacy.history_limit must be <= 10000".into(),
            ));
        }
        Ok(())
    }
}

fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .map(|addr| addr.is_loopback())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        WroneConfig::default().validate().unwrap();
    }

    #[test]
    fn round_trips_through_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = WroneConfig::default();
        config.save(&path).unwrap();
        let loaded = WroneConfig::load(&path).unwrap();
        assert_eq!(config, loaded);
    }

    #[test]
    fn rejects_non_loopback_llama_server() {
        let mut config = WroneConfig::default();
        config.llm.host = "0.0.0.0".into();
        assert!(config.validate().is_err());
        config.llm.host = "localhost".into();
        config.validate().unwrap();
    }

    #[test]
    fn rejects_bad_sample_rate_and_speed() {
        let mut config = WroneConfig::default();
        config.audio.sample_rate = 1;
        assert!(config.validate().is_err());
        let mut config = WroneConfig::default();
        config.tts.speed = 3.0;
        assert!(config.validate().is_err());
    }

    #[test]
    fn tts_quality_defaults_to_balanced_and_parses_names() {
        assert_eq!(WroneConfig::default().tts.quality, TtsQuality::Balanced);
        assert_eq!(TtsQuality::parse("FAST").unwrap(), TtsQuality::Fast);
        assert_eq!(TtsQuality::parse("auto").unwrap(), TtsQuality::Auto);
        assert_eq!(
            TtsQuality::parse("ultra").unwrap_err().to_string(),
            "configuration error: unknown tts quality \"ultra\"; expected fast, balanced, high or auto"
        );
    }

    #[test]
    fn tts_quality_round_trips_through_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = WroneConfig::default();
        config.tts.quality = TtsQuality::High;
        config.save(&path).unwrap();
        let loaded = WroneConfig::load(&path).unwrap();
        assert_eq!(loaded.tts.quality, TtsQuality::High);
    }

    #[test]
    fn rejects_unknown_tts_quality() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[tts]\nquality = \"ultra\"\n").unwrap();
        assert!(WroneConfig::load(&path).is_err());
    }
}
