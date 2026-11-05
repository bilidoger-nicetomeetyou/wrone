//! Pure settings-draft model shared by the GTK page and the unit tests.
//!
//! The widgets only move strings and switches in and out of this structure;
//! parsing, validation and persistence stay in ordinary Rust so they can be
//! tested without a display server or GTK development headers.

use std::path::Path;

use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::{AsrQuality, TtsQuality};
use wrone_foundation::{Result, WroneError};

pub const ASR_QUALITIES: [AsrQuality; 3] =
    [AsrQuality::Fast, AsrQuality::Balanced, AsrQuality::High];
pub const ASR_QUALITY_LABELS: [&str; 3] = ["Fast", "Balanced", "High"];

pub const TTS_QUALITIES: [TtsQuality; 4] = [
    TtsQuality::Fast,
    TtsQuality::Balanced,
    TtsQuality::High,
    TtsQuality::Auto,
];
pub const TTS_QUALITY_LABELS: [&str; 4] = ["Fast", "Balanced", "High", "Auto (visible fallback)"];

/// Editable values from the settings window, with untouched fields kept in
/// `original` so saving never drops model paths, API keys or extra arguments
/// that the page does not expose.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsDraft {
    original: WroneConfig,
    pub audio_device: String,
    pub sample_rate: String,
    pub max_recording_seconds: String,
    pub vad_enabled: bool,
    pub asr_quality: AsrQuality,
    pub asr_language: String,
    pub asr_num_threads: String,
    pub endpoint_silence_ms: String,
    pub llm_enabled: bool,
    pub tts_enabled: bool,
    pub tts_quality: TtsQuality,
    pub tts_voice: String,
    pub tts_speed: String,
    pub tts_cache_enabled: bool,
    pub toggle_dictation: String,
    pub speak_selection: String,
    pub stop_speaking: String,
    pub cancel: String,
    pub log_transcripts: bool,
    pub retain_history: bool,
    pub history_limit: String,
}

impl SettingsDraft {
    pub fn from_config(config: &WroneConfig) -> Self {
        Self {
            original: config.clone(),
            audio_device: config.audio.device.clone().unwrap_or_default(),
            sample_rate: config.audio.sample_rate.to_string(),
            max_recording_seconds: config.audio.max_recording_seconds.to_string(),
            vad_enabled: config.audio.vad_enabled,
            asr_quality: config.asr.quality,
            asr_language: config.asr.language.clone(),
            asr_num_threads: config.asr.num_threads.to_string(),
            endpoint_silence_ms: config.asr.endpoint_silence_ms.to_string(),
            llm_enabled: config.llm.enabled,
            tts_enabled: config.tts.enabled,
            tts_quality: config.tts.quality,
            tts_voice: config.tts.voice.clone().unwrap_or_default(),
            tts_speed: format!("{:.2}", config.tts.speed),
            tts_cache_enabled: config.tts.cache_enabled,
            toggle_dictation: config.hotkeys.toggle_dictation.clone(),
            speak_selection: config.hotkeys.speak_selection.clone(),
            stop_speaking: config.hotkeys.stop_speaking.clone(),
            cancel: config.hotkeys.cancel.clone(),
            log_transcripts: config.privacy.log_transcripts,
            retain_history: config.privacy.retain_history,
            history_limit: config.privacy.history_limit.to_string(),
        }
    }

    /// Read the user's configuration. A missing file means defaults; a
    /// malformed file is an error so the window never silently replaces it.
    pub fn load(path: &Path) -> Result<Self> {
        WroneConfig::load_or_default(path).map(|config| Self::from_config(&config))
    }

    /// Build a complete configuration by applying the editable fields to the
    /// original document, then run the same validation the daemon uses.
    pub fn to_config(&self) -> Result<WroneConfig> {
        let mut config = self.original.clone();
        config.audio.device = non_empty(&self.audio_device);
        config.audio.sample_rate = parse_u32("audio.sample_rate", &self.sample_rate)?;
        config.audio.max_recording_seconds =
            parse_u32("audio.max_recording_seconds", &self.max_recording_seconds)?;
        config.audio.vad_enabled = self.vad_enabled;
        config.asr.quality = self.asr_quality;
        config.asr.language = self.asr_language.trim().to_string();
        config.asr.num_threads = parse_u16("asr.num_threads", &self.asr_num_threads)?;
        config.asr.endpoint_silence_ms =
            parse_u32("asr.endpoint_silence_ms", &self.endpoint_silence_ms)?;
        config.llm.enabled = self.llm_enabled;
        config.tts.enabled = self.tts_enabled;
        config.tts.quality = self.tts_quality;
        config.tts.voice = non_empty(&self.tts_voice);
        config.tts.speed = parse_f32("tts.speed", &self.tts_speed)?;
        config.tts.cache_enabled = self.tts_cache_enabled;
        config.hotkeys.toggle_dictation = self.toggle_dictation.trim().to_string();
        config.hotkeys.speak_selection = self.speak_selection.trim().to_string();
        config.hotkeys.stop_speaking = self.stop_speaking.trim().to_string();
        config.hotkeys.cancel = self.cancel.trim().to_string();
        config.privacy.log_transcripts = self.log_transcripts;
        config.privacy.retain_history = self.retain_history;
        config.privacy.history_limit = parse_usize("privacy.history_limit", &self.history_limit)?;
        config.validate()?;
        Ok(config)
    }

    /// Validate and atomically persist the configuration. Returns the config
    /// that was written so callers can display a summary.
    pub fn save(&self, path: &Path) -> Result<WroneConfig> {
        let config = self.to_config()?;
        config.save(path)?;
        Ok(config)
    }
}

pub fn asr_quality_index(quality: AsrQuality) -> u32 {
    ASR_QUALITIES
        .iter()
        .position(|candidate| *candidate == quality)
        .unwrap_or(1) as u32
}

pub fn asr_quality_at(index: u32) -> AsrQuality {
    ASR_QUALITIES
        .get(index as usize)
        .copied()
        .unwrap_or(AsrQuality::Balanced)
}

pub fn tts_quality_index(quality: TtsQuality) -> u32 {
    TTS_QUALITIES
        .iter()
        .position(|candidate| *candidate == quality)
        .unwrap_or(1) as u32
}

pub fn tts_quality_at(index: u32) -> TtsQuality {
    TTS_QUALITIES
        .get(index as usize)
        .copied()
        .unwrap_or(TtsQuality::Balanced)
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn parse_u32(field: &str, raw: &str) -> Result<u32> {
    raw.trim()
        .parse::<u32>()
        .map_err(|_| WroneError::Config(format!("{field} must be a whole number, got {raw:?}")))
}

fn parse_u16(field: &str, raw: &str) -> Result<u16> {
    raw.trim()
        .parse::<u16>()
        .map_err(|_| WroneError::Config(format!("{field} must be a whole number, got {raw:?}")))
}

fn parse_usize(field: &str, raw: &str) -> Result<usize> {
    raw.trim()
        .parse::<usize>()
        .map_err(|_| WroneError::Config(format!("{field} must be a whole number, got {raw:?}")))
}

fn parse_f32(field: &str, raw: &str) -> Result<f32> {
    raw.trim()
        .parse::<f32>()
        .map_err(|_| WroneError::Config(format!("{field} must be a number, got {raw:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn config_with_hidden_fields() -> WroneConfig {
        let mut config = WroneConfig::default();
        config.asr.model_dir = Some(PathBuf::from("/models/asr"));
        config.llm.model = Some(PathBuf::from("/models/llm.gguf"));
        config.llm.mmproj = Some(PathBuf::from("/models/mmproj.gguf"));
        config.llm.api_key = Some("secret".into());
        config.llm.port = 4321;
        config.llm.extra_args = vec!["--no-webui".into()];
        config
    }

    #[test]
    fn round_trips_editable_fields_and_preserves_hidden_ones() {
        let original = config_with_hidden_fields();
        let mut draft = SettingsDraft::from_config(&original);
        draft.audio_device = "alsa_input.usb-mic".into();
        draft.sample_rate = "48000".into();
        draft.max_recording_seconds = "30".into();
        draft.vad_enabled = false;
        draft.asr_quality = AsrQuality::High;
        draft.asr_language = "zh".into();
        draft.asr_num_threads = "4".into();
        draft.endpoint_silence_ms = "800".into();
        draft.llm_enabled = false;
        draft.tts_enabled = false;
        draft.tts_quality = TtsQuality::Auto;
        draft.tts_voice = "zh".into();
        draft.tts_speed = "1.25".into();
        draft.tts_cache_enabled = false;
        draft.toggle_dictation = "Super+Space".into();
        draft.log_transcripts = true;
        draft.retain_history = false;
        draft.history_limit = "25".into();

        let updated = draft.to_config().unwrap();
        assert_eq!(updated.audio.device.as_deref(), Some("alsa_input.usb-mic"));
        assert_eq!(updated.audio.sample_rate, 48_000);
        assert_eq!(updated.audio.max_recording_seconds, 30);
        assert!(!updated.audio.vad_enabled);
        assert_eq!(updated.asr.quality, AsrQuality::High);
        assert_eq!(updated.asr.language, "zh");
        assert_eq!(updated.asr.num_threads, 4);
        assert_eq!(updated.asr.endpoint_silence_ms, 800);
        assert!(!updated.llm.enabled);
        assert!(!updated.tts.enabled);
        assert_eq!(updated.tts.quality, TtsQuality::Auto);
        assert_eq!(updated.tts.voice.as_deref(), Some("zh"));
        assert!((updated.tts.speed - 1.25).abs() < f32::EPSILON);
        assert!(!updated.tts.cache_enabled);
        assert_eq!(updated.hotkeys.toggle_dictation, "Super+Space");
        assert!(updated.privacy.log_transcripts);
        assert!(!updated.privacy.retain_history);
        assert_eq!(updated.privacy.history_limit, 25);

        // Fields the page does not expose survive a save.
        assert_eq!(updated.asr.model_dir, original.asr.model_dir);
        assert_eq!(updated.llm.model, original.llm.model);
        assert_eq!(updated.llm.mmproj, original.llm.mmproj);
        assert_eq!(updated.llm.api_key, original.llm.api_key);
        assert_eq!(updated.llm.port, original.llm.port);
        assert_eq!(updated.llm.extra_args, original.llm.extra_args);
    }

    #[test]
    fn empty_optional_text_becomes_none() {
        let mut draft = SettingsDraft::from_config(&WroneConfig::default());
        draft.audio_device = "   ".into();
        draft.tts_voice = String::new();
        let config = draft.to_config().unwrap();
        assert_eq!(config.audio.device, None);
        assert_eq!(config.tts.voice, None);
    }

    #[test]
    fn rejects_non_numeric_and_out_of_range_values() {
        let mut draft = SettingsDraft::from_config(&WroneConfig::default());
        draft.sample_rate = "sixteen".into();
        assert!(
            draft
                .to_config()
                .unwrap_err()
                .to_string()
                .contains("whole number")
        );

        draft.sample_rate = "44100".into();
        draft.tts_speed = "9.0".into();
        assert!(
            draft
                .to_config()
                .unwrap_err()
                .to_string()
                .contains("tts.speed")
        );

        draft.tts_speed = "1.0".into();
        draft.history_limit = "10001".into();
        assert!(
            draft
                .to_config()
                .unwrap_err()
                .to_string()
                .contains("history_limit")
        );
    }

    #[test]
    fn loads_defaults_when_the_file_is_absent_and_refuses_broken_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let draft = SettingsDraft::load(&path).unwrap();
        assert_eq!(draft.to_config().unwrap(), WroneConfig::default());

        std::fs::write(&path, "[tts]\nquality = \"ultra\"\n").unwrap();
        let err = SettingsDraft::load(&path).unwrap_err().to_string();
        assert!(err.contains("ultra"), "{err}");
        assert!(err.contains("unknown variant"), "{err}");
    }

    #[test]
    fn save_writes_a_loadable_private_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut draft = SettingsDraft::from_config(&config_with_hidden_fields());
        draft.tts_quality = TtsQuality::High;
        let saved = draft.save(&path).unwrap();
        assert_eq!(saved.tts.quality, TtsQuality::High);

        let loaded = WroneConfig::load(&path).unwrap();
        assert_eq!(loaded, saved);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn quality_helpers_cover_every_variant() {
        for (index, quality) in ASR_QUALITIES.iter().enumerate() {
            assert_eq!(asr_quality_index(*quality), index as u32);
            assert_eq!(asr_quality_at(index as u32), *quality);
        }
        for (index, quality) in TTS_QUALITIES.iter().enumerate() {
            assert_eq!(tts_quality_index(*quality), index as u32);
            assert_eq!(tts_quality_at(index as u32), *quality);
        }
        assert_eq!(asr_quality_at(99), AsrQuality::Balanced);
        assert_eq!(tts_quality_at(99), TtsQuality::Balanced);
        assert_eq!(ASR_QUALITIES.len(), ASR_QUALITY_LABELS.len());
        assert_eq!(TTS_QUALITIES.len(), TTS_QUALITY_LABELS.len());
    }
}
