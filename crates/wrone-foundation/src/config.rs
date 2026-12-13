use std::fs;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contracts::{AsrQuality, TtsQuality};
use crate::error::{Result, WroneError};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WroneConfig {
    pub audio: AudioConfig,
    pub asr: AsrConfig,
    pub llm: LlmConfig,
    pub tts: TtsConfig,
    pub privacy: PrivacyConfig,
    pub ime: ImeConfig,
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
    /// Total context window of the llama-server child. Rewrites are short, and
    /// llama.cpp otherwise allocates the model's full training context, which
    /// can consume several GB of VRAM for no benefit (N-07).
    pub ctx_size: u32,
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
            ctx_size: 4096,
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

/// IBus engine behaviour (ADR-020).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImeConfig {
    /// Toggle continuous dictation with `Super+Alt+<letter>`. The default is
    /// `Super+Alt+R`; only one ASCII letter is accepted.
    pub continuous_hotkey: String,
    /// Applications allowed to start continuous dictation. Entries match the
    /// IBus client description (`gtk4-im:<program>`), a Flatpak app ID, a Snap
    /// name or an executable basename. Terminals are rejected even when
    /// listed. An empty list denies every app.
    pub continuous_apps: Vec<String>,
}

impl Default for ImeConfig {
    fn default() -> Self {
        Self {
            continuous_hotkey: "Super+Alt+R".to_string(),
            continuous_apps: crate::apps::default_continuous_apps(),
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

    /// Persist the configuration with a 0600 permission and an atomic rename.
    ///
    /// The temporary file lives in the same directory as `path`, is fsynced
    /// before the rename, and is removed on any failure. A reader therefore
    /// observes either the previous complete file or the new complete file,
    /// never a half-written TOML document. The config can contain the local
    /// llama-server API key, so it must stay private (F-03).
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let text = toml::to_string_pretty(self)
            .map_err(|err| WroneError::Config(format!("cannot serialize config: {err}")))?;
        write_atomic(path, text.as_bytes())
    }

    /// Read a dotted key (for example `llm.timeout_ms`) from the config.
    pub fn get_value(&self, key: &str) -> Result<Value> {
        let parts = split_key(key)?;
        let root = self.to_value()?;
        lookup(&root, &parts)
            .cloned()
            .ok_or_else(|| unknown_key(key))
    }

    /// Set a dotted key from a command-line string.
    ///
    /// The value type is inferred from the current value: numbers stay
    /// numbers, booleans stay booleans, and optional fields (`null`) accept a
    /// string. The whole document is deserialized and validated before it is
    /// returned, so an invalid value never reaches [`Self::save`].
    pub fn set_value(&mut self, key: &str, raw: &str) -> Result<()> {
        let parts = split_key(key)?;
        let mut root = self.to_value()?;
        let leaf = lookup_mut(&mut root, &parts).ok_or_else(|| unknown_key(key))?;
        let updated = parse_value(key, leaf, raw)?;
        *leaf = updated;
        self.replace_from_value(key, root)
    }

    /// Clear an optional dotted key (`null` in the serialized config).
    pub fn unset_value(&mut self, key: &str) -> Result<()> {
        let parts = split_key(key)?;
        let mut root = self.to_value()?;
        let leaf = lookup_mut(&mut root, &parts).ok_or_else(|| unknown_key(key))?;
        if !leaf.is_null() {
            *leaf = Value::Null;
        }
        self.replace_from_value(key, root).map_err(|err| match err {
            WroneError::Config(message) if message.contains("invalid type: null") => {
                WroneError::Config(format!("{key} is required and cannot be unset"))
            }
            other => other,
        })
    }

    /// Flatten the config into sorted `(dotted_key, value)` pairs.
    pub fn entries(&self) -> Result<Vec<(String, Value)>> {
        let root = self.to_value()?;
        let mut out = Vec::new();
        flatten("", &root, &mut out);
        out.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(out)
    }

    fn to_value(&self) -> Result<Value> {
        serde_json::to_value(self)
            .map_err(|err| WroneError::Config(format!("cannot inspect config: {err}")))
    }

    fn replace_from_value(&mut self, key: &str, root: Value) -> Result<()> {
        let updated: Self = serde_json::from_value(root)
            .map_err(|err| WroneError::Config(format!("{key} is not a valid value: {err}")))?;
        updated.validate()?;
        *self = updated;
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
        if !(512..=32_768).contains(&self.llm.ctx_size) {
            return Err(WroneError::Config(
                "llm.ctx_size must be between 512 and 32768".into(),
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
        crate::apps::parse_hotkey_letter(&self.ime.continuous_hotkey)?;
        if self.ime.continuous_apps.len() > 64 {
            return Err(WroneError::Config(
                "ime.continuous_apps must contain at most 64 entries".into(),
            ));
        }
        for app in &self.ime.continuous_apps {
            let trimmed = app.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 128 {
                return Err(WroneError::Config(
                    "ime.continuous_apps entries must be 1..=128 characters".into(),
                ));
            }
            if trimmed.chars().any(char::is_control) {
                return Err(WroneError::Config(
                    "ime.continuous_apps entries must not contain control characters".into(),
                ));
            }
            if crate::apps::is_terminal_client(trimmed) {
                return Err(WroneError::Config(format!(
                    "ime.continuous_apps cannot contain terminal app {trimmed:?}; terminals are permanently excluded"
                )));
            }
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

fn split_key(key: &str) -> Result<Vec<&str>> {
    let parts: Vec<&str> = key.split('.').collect();
    if key.is_empty() || parts.iter().any(|part| part.is_empty()) {
        return Err(WroneError::Config(format!(
            "invalid config key {key:?}; use a dotted path like llm.timeout_ms"
        )));
    }
    Ok(parts)
}

fn unknown_key(key: &str) -> WroneError {
    WroneError::Config(format!(
        "unknown config key {key:?}; run `wrone config list` to see the valid keys"
    ))
}

fn lookup<'a>(root: &'a Value, parts: &[&str]) -> Option<&'a Value> {
    let mut current = root;
    for part in parts {
        current = current.as_object()?.get(*part)?;
    }
    Some(current)
}

fn lookup_mut<'a>(root: &'a mut Value, parts: &[&str]) -> Option<&'a mut Value> {
    let mut current = root;
    for part in parts {
        current = current.as_object_mut()?.get_mut(*part)?;
    }
    Some(current)
}

fn parse_value(key: &str, current: &Value, raw: &str) -> Result<Value> {
    let raw = raw.trim();
    match current {
        Value::Null => {
            if raw.eq_ignore_ascii_case("null") {
                Ok(Value::Null)
            } else {
                Ok(Value::String(raw.to_string()))
            }
        }
        Value::Bool(_) => raw
            .parse::<bool>()
            .map(Value::Bool)
            .map_err(|_| WroneError::Config(format!("{key} expects a boolean, got {raw:?}"))),
        Value::Number(_) => parse_number(key, current, raw),
        Value::String(_) => Ok(Value::String(raw.to_string())),
        Value::Array(_) => {
            let parsed: Value = serde_json::from_str(raw).map_err(|err| {
                WroneError::Config(format!("{key} expects a JSON array ({err}), got {raw:?}"))
            })?;
            if parsed.is_array() {
                Ok(parsed)
            } else {
                Err(WroneError::Config(format!(
                    "{key} expects a JSON array, got {raw:?}"
                )))
            }
        }
        Value::Object(_) => {
            let parsed: Value = serde_json::from_str(raw).map_err(|err| {
                WroneError::Config(format!("{key} expects JSON ({err}), got {raw:?}"))
            })?;
            if parsed.is_object() {
                Ok(parsed)
            } else {
                Err(WroneError::Config(format!(
                    "{key} expects a JSON object, got {raw:?}"
                )))
            }
        }
    }
}

fn parse_number(key: &str, current: &Value, raw: &str) -> Result<Value> {
    if current.is_f64() || raw.contains(['.', 'e', 'E']) {
        let number = raw
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .ok_or_else(|| WroneError::Config(format!("{key} expects a number, got {raw:?}")))?;
        return Ok(Value::Number(number));
    }
    if let Ok(number) = raw.parse::<i64>() {
        return Ok(Value::Number(number.into()));
    }
    if let Ok(number) = raw.parse::<u64>() {
        return Ok(Value::Number(number.into()));
    }
    Err(WroneError::Config(format!(
        "{key} expects a number, got {raw:?}"
    )))
}

fn flatten(prefix: &str, value: &Value, out: &mut Vec<(String, Value)>) {
    if let Value::Object(map) = value {
        for (key, child) in map {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            flatten(&path, child, out);
        }
    } else {
        out.push((prefix.to_string(), value.clone()));
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    let tmp = parent.join(format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    let result: Result<()> = (|| {
        let mut file = create_private(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;

    // Directory fsync makes the rename durable; some filesystems do not
    // support it, so it is best effort rather than a save failure.
    if let Ok(dir) = fs::File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

#[cfg(unix)]
fn create_private(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        WroneConfig::default().validate().unwrap();
    }

    #[test]
    fn continuous_shortcut_defaults_are_scoped() {
        let config = WroneConfig::default();
        assert_eq!(config.ime.continuous_hotkey, "Super+Alt+R");
        for app in [
            "gnome-text-editor",
            "soffice",
            "thunderbird",
            "org.gnome.TextEditor",
            "org.libreoffice.LibreOffice",
            "org.mozilla.Thunderbird",
        ] {
            assert!(
                config.ime.continuous_apps.iter().any(|entry| entry == app),
                "missing default app {app}"
            );
        }
    }

    #[test]
    fn config_rejects_invalid_hotkey_and_terminal_apps() {
        let mut config = WroneConfig::default();
        config.ime.continuous_hotkey = "Ctrl+Alt+R".into();
        assert!(config.validate().is_err());

        let mut config = WroneConfig::default();
        config.ime.continuous_hotkey = "Super+Alt+1".into();
        assert!(config.validate().is_err());

        let mut config = WroneConfig::default();
        config.ime.continuous_apps.push("ptyxis".into());
        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("terminal"), "{error}");

        let mut config = WroneConfig::default();
        config.ime.continuous_apps.push("org.gnome.Ptyxis".into());
        assert!(config.validate().is_err());

        let mut config = WroneConfig::default();
        config
            .ime
            .continuous_apps
            .push("org.gnome.Ptyxis.Devel".into());
        assert!(config.validate().is_err());

        let mut config = WroneConfig::default();
        config.ime.continuous_apps = vec!["  ".into()];
        assert!(config.validate().is_err());
    }

    #[test]
    fn continuous_keys_round_trip_through_toml() {
        let mut config = WroneConfig::default();
        config.ime.continuous_hotkey = "Super+Alt+Q".into();
        config.ime.continuous_apps = vec!["firefox".into(), "org.mozilla.Thunderbird".into()];
        let text = toml::to_string_pretty(&config).unwrap();
        let loaded: WroneConfig = toml::from_str(&text).unwrap();
        loaded.validate().unwrap();
        assert_eq!(loaded.ime, config.ime);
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
    fn security_rejects_non_loopback_llama_server() {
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
    fn llm_context_is_bounded_to_protect_vram() {
        let mut config = WroneConfig::default();
        assert_eq!(config.llm.ctx_size, 4096);
        config.llm.ctx_size = 128;
        assert!(config.validate().is_err());
        config.llm.ctx_size = 32_769;
        assert!(config.validate().is_err());
        config.llm.ctx_size = 4096;
        config.validate().unwrap();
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

    #[test]
    fn dotted_paths_infer_types_and_round_trip() {
        let mut config = WroneConfig::default();

        config.set_value("llm.timeout_ms", "900").unwrap();
        assert_eq!(config.llm.timeout_ms, 900);
        config.set_value("tts.speed", "1.25").unwrap();
        assert!((config.tts.speed - 1.25).abs() < f32::EPSILON);
        config.set_value("llm.enabled", "false").unwrap();
        assert!(!config.llm.enabled);
        config
            .set_value("audio.device", "alsa_input.usb-mic")
            .unwrap();
        assert_eq!(config.audio.device.as_deref(), Some("alsa_input.usb-mic"));
        config.set_value("asr.quality", "high").unwrap();
        assert_eq!(config.asr.quality, AsrQuality::High);
        config
            .set_value("llm.extra_args", r#"["--no-webui","--threads","4"]"#)
            .unwrap();
        assert_eq!(config.llm.extra_args, ["--no-webui", "--threads", "4"]);

        assert_eq!(
            config.get_value("llm.timeout_ms").unwrap(),
            serde_json::json!(900)
        );
        assert_eq!(config.get_value("llm.enabled").unwrap(), Value::Bool(false));
    }

    #[test]
    fn invalid_values_do_not_mutate_the_config() {
        let mut config = WroneConfig::default();
        let original = config.clone();

        assert!(config.set_value("llm.timeout_ms", "20").is_err());
        assert_eq!(config, original);

        assert!(config.set_value("llm.host", "0.0.0.0").is_err());
        assert_eq!(config, original);

        assert!(config.set_value("tts.speed", "fast").is_err());
        assert_eq!(config, original);

        assert!(config.set_value("asr.quality", "ultra").is_err());
        assert_eq!(config, original);

        assert!(config.set_value("llm.timeou", "900").is_err());
        assert_eq!(config, original);
    }

    #[test]
    fn unset_clears_optional_keys_only() {
        let mut config = WroneConfig::default();
        config.set_value("audio.device", "mic").unwrap();
        config.unset_value("audio.device").unwrap();
        assert!(config.audio.device.is_none());

        assert!(config.unset_value("llm.timeout_ms").is_err());
        assert_eq!(config.llm.timeout_ms, 1500);
        assert!(config.unset_value("asr.backend").is_err());
    }

    #[test]
    fn legacy_hotkeys_table_is_ignored_and_unknown_to_dotted_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            r#"
[hotkeys]
toggle_dictation = "Super+Space"
speak_selection = "Super+R"
stop_speaking = "Super+S"
cancel = "Escape"

[llm]
timeout_ms = 900
"#,
        )
        .unwrap();

        let mut config = WroneConfig::load(&path).unwrap();
        assert_eq!(config.llm.timeout_ms, 900);
        assert!(
            !config
                .entries()
                .unwrap()
                .iter()
                .any(|(key, _)| key.starts_with("hotkeys.")),
            "the legacy table must not appear in config list"
        );
        assert!(config.get_value("hotkeys.toggle_dictation").is_err());
        assert!(
            config
                .set_value("hotkeys.toggle_dictation", "Super+Space")
                .is_err()
        );

        // Saving drops the unknown table instead of failing on it.
        config.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("[hotkeys]"), "{saved}");
        assert_eq!(WroneConfig::load(&path).unwrap().llm.timeout_ms, 900);
    }

    #[test]
    fn entries_are_sorted_dotted_paths() {
        let config = WroneConfig::default();
        let entries = config.entries().unwrap();
        let keys: Vec<&str> = entries.iter().map(|(key, _)| key.as_str()).collect();
        assert!(keys.contains(&"audio.device"));
        assert!(keys.contains(&"llm.timeout_ms"));
        assert!(keys.contains(&"privacy.log_transcripts"));
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn save_writes_private_file_without_temp_leftovers() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.toml");
        let config = WroneConfig::default();
        config.save(&path).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let leftovers: Vec<String> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn save_tightens_permissions_of_an_existing_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o644);
        fs::set_permissions(&path, permissions).unwrap();

        WroneConfig::default().save(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn invalid_save_never_touches_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "# keep me\n").unwrap();

        let mut config = WroneConfig::default();
        config.llm.timeout_ms = 10;
        assert!(config.save(&path).is_err());

        assert_eq!(fs::read_to_string(&path).unwrap(), "# keep me\n");
    }

    #[test]
    fn failed_replacement_preserves_the_previous_complete_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut original = WroneConfig::default();
        original.llm.timeout_ms = 900;
        original.save(&path).unwrap();
        let before = fs::read(&path).unwrap();

        // Simulate a filesystem that stops accepting the replacement (for
        // example a full disk or an interrupted process): the old file must
        // stay readable and no temp file may be left behind.
        let mut permissions = fs::metadata(dir.path()).unwrap().permissions();
        permissions.set_mode(0o500);
        fs::set_permissions(dir.path(), permissions).unwrap();

        let mut replacement = WroneConfig::default();
        replacement.llm.timeout_ms = 901;
        let result = replacement.save(&path);

        let mut permissions = fs::metadata(dir.path()).unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(dir.path(), permissions).unwrap();

        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let leftovers: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn concurrent_readers_never_observe_a_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut fast = WroneConfig::default();
        fast.llm.timeout_ms = 900;
        let mut safe = WroneConfig::default();
        safe.llm.timeout_ms = 901;
        fast.save(&path).unwrap();

        let writer_path = path.clone();
        let writer = std::thread::spawn(move || {
            for iteration in 0..200 {
                let config = if iteration % 2 == 0 { &fast } else { &safe };
                config.save(&writer_path).unwrap();
            }
        });

        let mut observed = 0;
        while !writer.is_finished() || observed < 50 {
            let config = WroneConfig::load(&path).unwrap();
            assert!(matches!(config.llm.timeout_ms, 900 | 901));
            observed += 1;
        }
        writer.join().unwrap();
        assert!(observed >= 50);
    }
}
